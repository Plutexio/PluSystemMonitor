//! Bytes through the machine's network interfaces, from /proc/net/dev.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::Instant;

use plusysmon_protocol::network::{InterfaceSample, NetworkSample, Traffic};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Counters {
    pub received: u64,
    pub sent: u64,
}

#[derive(Default)]
pub struct Interfaces {
    previous: HashMap<String, Counters>,
    last_sample: Option<Instant>,
}

impl Interfaces {
    pub fn sample(&mut self) -> Option<NetworkSample> {
        let now = Instant::now();
        let elapsed = self
            .last_sample
            .map(|last| (now - last).as_secs_f64())
            .unwrap_or(0.0);
        let current = outward()?;
        self.last_sample = Some(now);
        let sample = summarise(&current, &self.previous, elapsed);
        self.previous = current.into_iter().collect();
        Some(sample)
    }
}

/// The interfaces that lead out of the machine, and what they carried so far.
pub fn outward() -> Option<Vec<(String, Counters)>> {
    let table = fs::read_to_string("/proc/net/dev").ok()?;
    let all: Vec<(String, Counters)> = parse(&table).filter(|(name, _)| name != "lo").collect();
    let is_hardware = |name: &str| {
        Path::new("/sys/class/net")
            .join(name)
            .join("device")
            .exists()
    };
    let hardware: Vec<_> = all
        .iter()
        .filter(|(name, _)| is_hardware(name))
        .cloned()
        .collect();
    if !hardware.is_empty() {
        return Some(hardware);
    }
    // A container has only virtual ones; there the default route's is it.
    let route = fs::read_to_string("/proc/net/route").unwrap_or_default();
    let default = default_route(&route);
    Some(
        all.into_iter()
            .filter(|(name, _)| Some(name.as_str()) == default)
            .collect(),
    )
}

fn summarise(
    current: &[(String, Counters)],
    previous: &HashMap<String, Counters>,
    elapsed: f64,
) -> NetworkSample {
    let rate = |now: u64, before: u64| {
        if elapsed > 0.0 {
            // An interface that was reset starts over from 0.
            (now.saturating_sub(before) as f64 / elapsed) as u64
        } else {
            0
        }
    };
    let mut sample = NetworkSample::default();
    for (name, now) in current {
        // One that just appeared has no rate yet.
        let before = previous.get(name).unwrap_or(now);
        let traffic = Traffic {
            rx_rate: rate(now.received, before.received),
            tx_rate: rate(now.sent, before.sent),
            rx_total: now.received,
            tx_total: now.sent,
        };
        sample.traffic.rx_rate += traffic.rx_rate;
        sample.traffic.tx_rate += traffic.tx_rate;
        sample.traffic.rx_total += traffic.rx_total;
        sample.traffic.tx_total += traffic.tx_total;
        sample.interfaces.push(InterfaceSample {
            name: name.clone(),
            traffic,
        });
    }
    sample
}

/// Two header lines, then "  eth0: <8 receive fields> <8 transmit fields>";
/// a large count may touch the colon.
fn parse(table: &str) -> impl Iterator<Item = (String, Counters)> + '_ {
    table.lines().filter_map(|line| {
        let (name, numbers) = line.split_once(':')?;
        let mut numbers = numbers.split_whitespace();
        Some((
            name.trim().to_owned(),
            Counters {
                received: numbers.next()?.parse().ok()?,
                sent: numbers.nth(7)?.parse().ok()?,
            },
        ))
    })
}

fn default_route(routes: &str) -> Option<&str> {
    routes.lines().skip(1).find_map(|line| {
        let mut fields = line.split_whitespace();
        let name = fields.next()?;
        (fields.next()? == "00000000").then_some(name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 2366570041  671625    0    0    0     0          0         0 2366570041  671625    0    0    0     0       0          0
wlp59s0:794189502  649844    0    0    0     0          0         0 48284138  220390    0    0    0     0       0          0
";

    #[test]
    fn parses_the_table() {
        let all: Vec<_> = parse(TABLE).collect();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].0, "wlp59s0");
        assert_eq!(all[1].1.received, 794_189_502);
        assert_eq!(all[1].1.sent, 48_284_138);
    }

    #[test]
    fn sums_interfaces_and_survives_resets() {
        let at = |received, sent| Counters { received, sent };
        let previous = HashMap::from([
            ("eth0".to_owned(), at(1000, 100)),
            ("wlan0".to_owned(), at(9000, 9000)),
        ]);
        let current = [
            ("eth0".to_owned(), at(5000, 300)),
            // Went down and up again.
            ("wlan0".to_owned(), at(10, 10)),
            // Just plugged in, with a past.
            ("usb0".to_owned(), at(777, 0)),
        ];
        let sample = summarise(&current, &previous, 2.0);
        assert_eq!(sample.traffic.rx_rate, 2000);
        assert_eq!(sample.traffic.tx_rate, 100);
        assert_eq!(sample.traffic.rx_total, 5787);
        assert_eq!(sample.interfaces[2].traffic.rx_rate, 0);
        assert_eq!(summarise(&current, &previous, 0.0).traffic.rx_rate, 0);
    }

    #[test]
    fn finds_the_default_route() {
        let routes = "Iface\tDestination\tGateway\neth0\t0011AC\t0\neth1\t00000000\t0101A8C0\n";
        assert_eq!(default_route(routes), Some("eth1"));
        assert_eq!(default_route("Iface\n"), None);
    }
}
