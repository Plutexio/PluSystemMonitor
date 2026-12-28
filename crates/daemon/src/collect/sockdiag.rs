//! The kernel's list of sockets, over netlink (`sock_diag(7)`), the way `ss`
//! gets it. Needs no privileges, and tells for every TCP connection how many
//! bytes it carried.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use plusysmon_protocol::network::Transport;

const SOCK_DIAG_BY_FAMILY: u16 = 20;
const INET_DIAG_INFO: u16 = 2;
/// Multicast groups that announce sockets as they are destroyed.
const GROUP_TCP4_DESTROY: u32 = 1;
const GROUP_TCP6_DESTROY: u32 = 3;

const NLMSG_HEADER: usize = 16;
/// `struct inet_diag_msg`
const DIAG_MSG: usize = 72;

const ESTABLISHED: u8 = 1;
const LISTEN: u8 = 10;
/// Every state with a peer and a full socket behind it: established,
/// SYN_SENT, FIN_WAIT1, FIN_WAIT2, CLOSE_WAIT, LAST_ACK and CLOSING.
const CONNECTED_STATES: u32 =
    1 << ESTABLISHED | 1 << 2 | 1 << 4 | 1 << 5 | 1 << 8 | 1 << 9 | 1 << 11;

/// A socket as the kernel describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Socket {
    pub cookie: u64,
    pub transport: Transport,
    pub local: IpAddr,
    pub local_port: u16,
    pub remote: IpAddr,
    pub remote_port: u16,
    pub uid: u32,
    /// 0 once no process holds it anymore.
    pub inode: u32,
    pub tcp: Option<TcpInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TcpInfo {
    /// Payload the other side sent, and payload it confirmed getting.
    pub received: u64,
    pub sent: u64,
    /// 0 before the first round trip.
    pub rtt_us: u32,
}

impl Socket {
    /// Whether both ends are on this machine.
    pub fn is_internal(&self) -> bool {
        self.remote.is_loopback() || self.remote == self.local || self.remote.is_unspecified()
    }
}

pub struct SockDiag {
    requests: OwnedFd,
    /// Hears of TCP sockets being destroyed, with their final counts. `None`
    /// where the kernel doesn't offer that.
    destroyed: Option<OwnedFd>,
    buffer: Vec<u8>,
    sequence: u32,
}

impl SockDiag {
    pub fn new() -> io::Result<Self> {
        let requests = netlink_socket(0)?;
        // A kernel that stops answering mustn't stop the daemon.
        let timeout = libc::timeval {
            tv_sec: 2,
            tv_usec: 0,
        };
        // SAFETY: the option's value is a timeval, passed with its size.
        unsafe {
            libc::setsockopt(
                requests.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_RCVTIMEO,
                (&raw const timeout).cast(),
                size_of::<libc::timeval>() as u32,
            );
        }
        let groups = 1 << (GROUP_TCP4_DESTROY - 1) | 1 << (GROUP_TCP6_DESTROY - 1);
        Ok(Self {
            requests,
            destroyed: netlink_socket(groups).ok(),
            buffer: vec![0; 64 * 1024],
            sequence: 0,
        })
    }

    /// Every TCP connection.
    pub fn tcp(&mut self, mut each: impl FnMut(Socket)) -> io::Result<()> {
        for family in [libc::AF_INET, libc::AF_INET6] {
            self.dump(family, libc::IPPROTO_TCP, CONNECTED_STATES, &mut each)?;
        }
        Ok(())
    }

    /// Every UDP socket that has settled on one peer.
    pub fn udp(&mut self, mut each: impl FnMut(Socket)) -> io::Result<()> {
        for family in [libc::AF_INET, libc::AF_INET6] {
            self.dump(family, libc::IPPROTO_UDP, 1 << ESTABLISHED, &mut each)?;
        }
        Ok(())
    }

    /// The ports TCP connections can come in on.
    pub fn listening_ports(&mut self, mut each: impl FnMut(u16)) -> io::Result<()> {
        for family in [libc::AF_INET, libc::AF_INET6] {
            self.dump(family, libc::IPPROTO_TCP, 1 << LISTEN, &mut |s| {
                each(s.local_port)
            })?;
        }
        Ok(())
    }

    /// The TCP sockets destroyed since the last call. When there were more
    /// than the kernel's buffer holds, some go missing.
    pub fn take_destroyed(&mut self, mut each: impl FnMut(Socket)) {
        let Some(socket) = &self.destroyed else {
            return;
        };
        // Bounded, so a machine that closes connections faster than we read
        // can't hold us here.
        for _ in 0..20_000 {
            match receive(socket, &mut self.buffer, libc::MSG_DONTWAIT) {
                Ok(length) => {
                    let _ = messages(&self.buffer[..length], |message| {
                        if let Message::Socket(body) = message
                            && let Some(socket) = parse(body, Transport::Tcp)
                        {
                            each(socket);
                        }
                    });
                }
                // Overflowed; what's still in the buffer can be read.
                Err(e) if e.raw_os_error() == Some(libc::ENOBUFS) => continue,
                Err(_) => return,
            }
        }
    }

    fn dump(
        &mut self,
        family: i32,
        protocol: i32,
        states: u32,
        each: &mut impl FnMut(Socket),
    ) -> io::Result<()> {
        self.sequence = self.sequence.wrapping_add(1);
        let transport = if protocol == libc::IPPROTO_UDP {
            Transport::Udp
        } else {
            Transport::Tcp
        };
        let request = dump_request(family as u8, protocol as u8, states, self.sequence);
        // SAFETY: the pointer and length describe `request`.
        let sent = unsafe {
            libc::send(
                self.requests.as_raw_fd(),
                request.as_ptr().cast(),
                request.len(),
                0,
            )
        };
        if sent < 0 {
            return Err(io::Error::last_os_error());
        }
        loop {
            let length = receive(&self.requests, &mut self.buffer, 0)?;
            let sequence = self.sequence;
            // An answer to an earlier request that timed out.
            if length >= NLMSG_HEADER && u32_at(&self.buffer, 8) != Some(sequence) {
                continue;
            }
            let mut result = None;
            messages(&self.buffer[..length], |message| match message {
                Message::Socket(body) => {
                    if let Some(socket) = parse(body, transport) {
                        each(socket);
                    }
                }
                Message::Done => result = Some(Ok(())),
                // IPv6 or a protocol's diag module may be missing: no such sockets.
                Message::Error(libc::ENOENT) => result = Some(Ok(())),
                Message::Error(code) => result = Some(Err(io::Error::from_raw_os_error(code))),
            })?;
            if let Some(result) = result {
                return result;
            }
        }
    }
}

fn netlink_socket(groups: u32) -> io::Result<OwnedFd> {
    // SAFETY: plain socket creation; the descriptor is owned right away, and
    // the address is a properly initialised sockaddr_nl of the given size.
    unsafe {
        let fd = libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_RAW | libc::SOCK_CLOEXEC,
            libc::NETLINK_SOCK_DIAG,
        );
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let socket = OwnedFd::from_raw_fd(fd);
        let mut address: libc::sockaddr_nl = std::mem::zeroed();
        address.nl_family = libc::AF_NETLINK as u16;
        address.nl_groups = groups;
        let bound = libc::bind(
            fd,
            (&raw const address).cast(),
            size_of::<libc::sockaddr_nl>() as u32,
        );
        if bound < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(socket)
    }
}

fn receive(socket: &OwnedFd, buffer: &mut [u8], flags: i32) -> io::Result<usize> {
    loop {
        // SAFETY: the pointer and length describe `buffer`.
        let length = unsafe {
            libc::recv(
                socket.as_raw_fd(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                flags,
            )
        };
        if length >= 0 {
            return Ok(length as usize);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// `struct nlmsghdr` and `struct inet_diag_req_v2`.
fn dump_request(family: u8, protocol: u8, states: u32, sequence: u32) -> [u8; 72] {
    let mut request = [0; 72];
    request[0..4].copy_from_slice(&72u32.to_ne_bytes());
    request[4..6].copy_from_slice(&SOCK_DIAG_BY_FAMILY.to_ne_bytes());
    let flags = (libc::NLM_F_REQUEST | libc::NLM_F_DUMP) as u16;
    request[6..8].copy_from_slice(&flags.to_ne_bytes());
    request[8..12].copy_from_slice(&sequence.to_ne_bytes());
    request[16] = family;
    request[17] = protocol;
    request[18] = 1 << (INET_DIAG_INFO - 1);
    request[20..24].copy_from_slice(&states.to_ne_bytes());
    request
}

enum Message<'a> {
    Socket(&'a [u8]),
    Done,
    /// A positive errno.
    Error(i32),
}

/// Splits a datagram into its netlink messages.
fn messages<'a>(mut data: &'a [u8], mut each: impl FnMut(Message<'a>)) -> io::Result<()> {
    while data.len() >= NLMSG_HEADER {
        let length = u32_at(data, 0).unwrap_or(0) as usize;
        if length < NLMSG_HEADER || length > data.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "malformed netlink message",
            ));
        }
        let body = &data[NLMSG_HEADER..length];
        match u16_at(data, 4).map(i32::from) {
            Some(libc::NLMSG_DONE) => each(Message::Done),
            Some(libc::NLMSG_ERROR) => {
                let code = u32_at(body, 0).unwrap_or(0) as i32;
                each(Message::Error(code.wrapping_neg()));
            }
            Some(kind) if kind == i32::from(SOCK_DIAG_BY_FAMILY) => each(Message::Socket(body)),
            _ => {}
        }
        data = data.get(align(length)..).unwrap_or_default();
    }
    Ok(())
}

/// `struct inet_diag_msg` and the attributes after it.
fn parse(body: &[u8], transport: Transport) -> Option<Socket> {
    if body.len() < DIAG_MSG {
        return None;
    }
    let family = i32::from(body[0]);
    let port = |at: usize| u16::from_be_bytes([body[at], body[at + 1]]);
    let address = |at: usize| match family {
        libc::AF_INET => {
            let octets: [u8; 4] = body[at..at + 4].try_into().ok()?;
            Some(IpAddr::V4(Ipv4Addr::from(octets)))
        }
        libc::AF_INET6 => {
            let octets: [u8; 16] = body[at..at + 16].try_into().ok()?;
            // IPv4 through an IPv6 socket (::ffff:1.2.3.4) is still IPv4.
            Some(IpAddr::V6(Ipv6Addr::from(octets)).to_canonical())
        }
        _ => None,
    };
    let mut tcp = None;
    let mut attributes = &body[DIAG_MSG..];
    while attributes.len() >= 4 {
        let length = u16_at(attributes, 0)? as usize;
        if length < 4 || length > attributes.len() {
            break;
        }
        if u16_at(attributes, 2) == Some(INET_DIAG_INFO) && transport == Transport::Tcp {
            tcp = parse_tcp_info(&attributes[4..length]);
        }
        attributes = attributes.get(align(length)..).unwrap_or_default();
    }
    Some(Socket {
        cookie: u64::from(u32_at(body, 44)?) | u64::from(u32_at(body, 48)?) << 32,
        transport,
        local: address(8)?,
        local_port: port(4),
        remote: address(24)?,
        remote_port: port(6),
        uid: u32_at(body, 64)?,
        inode: u32_at(body, 68)?,
        tcp,
    })
}

/// The fields we need from `struct tcp_info`, which only ever grows at the end.
fn parse_tcp_info(info: &[u8]) -> Option<TcpInfo> {
    Some(TcpInfo {
        rtt_us: u32_at(info, 68)?,
        // Counts the SYN as a byte.
        sent: u64_at(info, 120)?.saturating_sub(1),
        received: u64_at(info, 128)?,
    })
}

fn align(length: usize) -> usize {
    (length + 3) & !3
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_ne_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_ne_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream, UdpSocket};
    use std::os::unix::fs::MetadataExt;
    use std::time::{Duration, Instant};

    fn find(diag: &mut SockDiag, port: u16) -> Option<Socket> {
        let mut found = None;
        diag.tcp(|s| {
            if s.local_port == port {
                found = Some(s);
            }
        })
        .unwrap();
        found
    }

    #[test]
    fn counts_the_bytes_of_a_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server_port = listener.local_addr().unwrap().port();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut server, _) = listener.accept().unwrap();
        client.write_all(&[7; 5000]).unwrap();
        server.read_exact(&mut [0; 5000]).unwrap();
        server.write_all(&[7; 300]).unwrap();
        client.read_exact(&mut [0; 300]).unwrap();

        let mut diag = SockDiag::new().unwrap();
        let port = client.local_addr().unwrap().port();
        let socket = find(&mut diag, port).unwrap();
        assert_eq!(socket.remote_port, server_port);
        assert_eq!(socket.remote, "127.0.0.1".parse::<IpAddr>().unwrap());
        assert!(socket.is_internal());
        let tcp = socket.tcp.unwrap();
        assert_eq!((tcp.sent, tcp.received), (5000, 300));
        assert!(tcp.rtt_us > 0);
        // The inode is what /proc/<pid>/fd leads to, and it's ours.
        let link = std::fs::metadata(format!("/proc/self/fd/{}", client.as_raw_fd())).unwrap();
        assert_eq!(u64::from(socket.inode), link.ino());
        // SAFETY: getuid cannot fail.
        assert_eq!(socket.uid, unsafe { libc::getuid() });

        let mut listening = Vec::new();
        diag.listening_ports(|port| listening.push(port)).unwrap();
        assert!(listening.contains(&server_port));
        assert!(!listening.contains(&port));
    }

    #[test]
    fn hears_of_closed_connections() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut diag = SockDiag::new().unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        client.write_all(&[7; 1234]).unwrap();
        let port = client.local_addr().unwrap().port();
        let cookie = find(&mut diag, port).unwrap().cookie;
        // The side that closes first lingers; have that be the server.
        let mut server = server;
        server.read_exact(&mut [0; 1234]).unwrap();
        drop(server);
        std::thread::sleep(Duration::from_millis(20));
        drop(client);

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut last = None;
        while last.is_none() && Instant::now() < deadline {
            diag.take_destroyed(|s| {
                if s.cookie == cookie {
                    last = s.tcp;
                }
            });
            std::thread::sleep(Duration::from_millis(10));
        }
        // The FIN counts as one.
        let sent = last.expect("no word of the closed socket").sent;
        assert!((1234..=1235).contains(&sent), "{sent}");
    }

    #[test]
    fn lists_connected_udp_sockets_only() {
        let unconnected = UdpSocket::bind("127.0.0.1:0").unwrap();
        let connected = UdpSocket::bind("127.0.0.1:0").unwrap();
        connected
            .connect(unconnected.local_addr().unwrap())
            .unwrap();
        let mut ports = Vec::new();
        SockDiag::new()
            .unwrap()
            .udp(|s| {
                assert!(s.tcp.is_none());
                ports.push(s.local_port);
            })
            .unwrap();
        assert!(ports.contains(&connected.local_addr().unwrap().port()));
        assert!(!ports.contains(&unconnected.local_addr().unwrap().port()));
    }

    #[test]
    fn unwraps_mapped_addresses() {
        let mut body = [0; DIAG_MSG];
        body[0] = libc::AF_INET6 as u8;
        body[4..6].copy_from_slice(&443u16.to_be_bytes());
        body[8..24].copy_from_slice(&"::ffff:10.0.0.1".parse::<Ipv6Addr>().unwrap().octets());
        body[24..40].copy_from_slice(&"2001:db8::5".parse::<Ipv6Addr>().unwrap().octets());
        let socket = parse(&body, Transport::Tcp).unwrap();
        assert_eq!(socket.local.to_string(), "10.0.0.1");
        assert_eq!(socket.remote.to_string(), "2001:db8::5");
        assert_eq!(socket.local_port, 443);
        assert!(socket.tcp.is_none());
    }

    #[test]
    fn survives_garbage() {
        assert!(parse(&[0; 10], Transport::Tcp).is_none());
        assert!(parse_tcp_info(&[0; 100]).is_none());
        // A length that runs past the end, and one too short to be a header.
        for length in [500u32, 3] {
            let mut data = [0; 40];
            data[0..4].copy_from_slice(&length.to_ne_bytes());
            assert!(messages(&data, |_| panic!("no message here")).is_err());
        }
        // An attribute longer than the message.
        let mut body = [0; DIAG_MSG + 4];
        body[0] = libc::AF_INET as u8;
        body[DIAG_MSG..DIAG_MSG + 2].copy_from_slice(&99u16.to_ne_bytes());
        assert!(parse(&body, Transport::Tcp).unwrap().tcp.is_none());
    }
}
