//! The optional city database: DB-IP's free one (CC BY 4.0), which places
//! addresses to the city rather than the country. At over 100 MB it isn't
//! bundled; it's downloaded only when the user asks for it.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use maxminddb::{Mmap, Reader, geoip2};

const URL: &str = "https://download.db-ip.com/free/dbip-city-lite-";
/// Several times what it is today; anything bigger isn't it.
const MAX_BYTES: u64 = 1 << 30;

pub struct CityDatabase {
    reader: Reader<Mmap>,
}

#[derive(Debug, PartialEq)]
pub struct City {
    pub name: String,
    pub country_code: String,
    pub latitude: f64,
    pub longitude: f64,
}

pub fn path() -> Option<PathBuf> {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")))?;
    Some(data_home.join("plusysmon/geo/dbip-city-lite.mmdb"))
}

impl CityDatabase {
    /// The one downloaded earlier, if it's there and fine.
    pub fn open_installed() -> Option<Self> {
        let path = path().filter(|path| path.exists())?;
        Self::open(&path)
            .inspect_err(|e| eprintln!("plusysmon: ignoring {}: {e:#}", path.display()))
            .ok()
    }

    fn open(path: &Path) -> Result<Self> {
        // SAFETY: the file must not change while mapped. It never does: a
        // new download is renamed over it, which leaves the old one intact
        // for whoever still has it open.
        let reader = unsafe { Reader::open_mmap(path) }?;
        let kind = &reader.metadata().database_type;
        if !kind.contains("City") {
            bail!("this is a {kind} database, not one of cities");
        }
        Ok(Self { reader })
    }

    /// When it was made, seconds since the Unix epoch.
    #[cfg(test)]
    fn built(&self) -> u64 {
        self.reader.metadata().build_epoch
    }

    pub fn find(&self, address: IpAddr) -> Option<City> {
        let record: geoip2::City = self.reader.lookup(address).ok()?.decode().ok()??;
        let (latitude, longitude) = record.location.latitude.zip(record.location.longitude)?;
        // Without a country these are placeholders (0, 0).
        let country_code = record.country.iso_code?.to_owned();
        let name = record.city.names.english.unwrap_or_default();
        Some(City {
            // "Frankfurt am Main (Innenstadt I)": the district is more than we need.
            name: name.split(" (").next().unwrap_or_default().to_owned(),
            country_code,
            latitude,
            longitude,
        })
    }
}

/// Downloads the latest database and puts it in place. `progress` gets the
/// compressed bytes so far (some 60 MB in all). `cancel` stops it.
pub fn download(cancel: &AtomicBool, progress: impl Fn(u64)) -> Result<CityDatabase> {
    let path = path().context("cannot determine the data directory")?;
    let dir = path.parent().context("no folder to put it in")?;
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let tmp = path.with_extension("tmp");
    let result = (|| {
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let (year, month) = year_and_month(now);
        let previous = if month == 1 {
            (year - 1, 12)
        } else {
            (year, month - 1)
        };
        // A month's database comes out some time on its first day.
        if let Err(e) = fetch((year, month), &tmp, cancel, &progress) {
            if cancel.load(Ordering::Relaxed) {
                return Err(e);
            }
            fetch(previous, &tmp, cancel, &progress).map_err(|_| e)?;
        }
        CityDatabase::open(&tmp).context("the download is damaged")?;
        fs::rename(&tmp, &path).with_context(|| format!("writing {}", path.display()))?;
        CityDatabase::open(&path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub fn remove() -> Result<()> {
    match path().map(fs::remove_file) {
        Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// curl does the downloading, as it does for install.sh.
fn fetch(
    (year, month): (u64, u64),
    to: &Path,
    cancel: &AtomicBool,
    progress: &impl Fn(u64),
) -> Result<()> {
    let mut curl = Command::new("curl")
        .args(["-fsSL", "--proto", "=https", "--connect-timeout", "20"])
        // Stalled for a minute is as good as gone.
        .args(["--speed-limit", "1", "--speed-time", "60"])
        .arg(format!("{URL}{year}-{month:02}.mmdb.gz"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("running curl")?;
    let source = Counted {
        inner: curl.stdout.take().context("curl has no output")?,
        bytes: 0,
        cancel,
        progress,
    };
    let unpacked = unpack(source, to);
    if unpacked.is_err() {
        // It may still be sending what nobody reads anymore.
        let _ = curl.kill();
    }
    let output = curl.wait_with_output()?;
    if cancel.load(Ordering::Relaxed) {
        bail!("cancelled");
    }
    if !output.status.success() && output.status.code().is_some() {
        let message = String::from_utf8_lossy(&output.stderr);
        bail!("{}", message.trim().trim_start_matches("curl: "));
    }
    unpacked
}

fn unpack(source: impl Read, to: &Path) -> Result<()> {
    let mut file =
        BufWriter::new(File::create(to).with_context(|| format!("writing {}", to.display()))?);
    let mut unpacked = flate2::read::GzDecoder::new(source).take(MAX_BYTES);
    io::copy(&mut unpacked, &mut file).context("unpacking")?;
    if unpacked.limit() == 0 {
        bail!("far bigger than expected");
    }
    file.flush()?;
    file.get_ref().sync_all()?;
    Ok(())
}

struct Counted<'a, R, P> {
    inner: R,
    bytes: u64,
    cancel: &'a AtomicBool,
    progress: P,
}

impl<R: Read, P: Fn(u64)> Read for Counted<'_, R, P> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other("cancelled"));
        }
        let length = self.inner.read(buffer)?;
        let before = self.bytes >> 20;
        self.bytes += length as u64;
        // Every megabyte is often enough.
        if self.bytes >> 20 != before {
            (self.progress)(self.bytes);
        }
        Ok(length)
    }
}

/// The calendar month (UTC) of a Unix time.
fn year_and_month(seconds: u64) -> (u64, u64) {
    // Howard Hinnant's civil_from_days, for days since 1970.
    let days = seconds / 86_400 + 719_468;
    let era = days / 146_097;
    let day = days % 146_097;
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + u64::from(month <= 2), month)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn knows_the_month() {
        assert_eq!(year_and_month(0), (1970, 1));
        assert_eq!(year_and_month(951_782_400), (2000, 2)); // 29 February
        assert_eq!(year_and_month(951_868_800), (2000, 3));
        assert_eq!(year_and_month(1_798_761_599), (2026, 12)); // 31 December, 23:59:59
        assert_eq!(year_and_month(1_798_761_600), (2027, 1));
    }

    fn gzipped(data: &[u8]) -> Vec<u8> {
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        packed.write_all(data).unwrap();
        packed.finish().unwrap()
    }

    #[test]
    fn unpacks_and_reports_progress() {
        let file = std::env::temp_dir().join(format!("plusysmon-city-{}", std::process::id()));
        // Noise, so it doesn't shrink.
        let mut seed = 1u32;
        let data: Vec<u8> = std::iter::repeat_with(|| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        })
        .take(3 << 20)
        .collect();
        let packed = gzipped(&data);
        let cancel = AtomicBool::new(false);
        let seen = Cell::new(0);
        let source = Counted {
            inner: packed.as_slice(),
            bytes: 0,
            cancel: &cancel,
            progress: |bytes| seen.set(bytes),
        };
        unpack(source, &file).unwrap();
        assert!(fs::read(&file).unwrap() == data);
        assert!(seen.get() >= 3 << 20);

        // Cut off half way.
        assert!(unpack(&packed[..packed.len() / 2], &file).is_err());
        cancel.store(true, Ordering::Relaxed);
        let source = Counted {
            inner: packed.as_slice(),
            bytes: 0,
            cancel: &cancel,
            progress: |_| panic!("cancelled"),
        };
        assert!(unpack(source, &file).is_err());
        // Not a database.
        fs::write(&file, b"nonsense").unwrap();
        assert!(CityDatabase::open(&file).is_err());
        fs::remove_file(&file).unwrap();
    }

    /// `XDG_DATA_HOME=<scratch dir> cargo test -p plusysmon live_city_download
    /// -- --ignored --nocapture` downloads the real thing (60 MB).
    #[test]
    #[ignore]
    fn live_city_download() {
        let cities = download(&AtomicBool::new(false), |bytes| {
            if bytes >> 20 & 15 == 0 {
                println!("{} MB", bytes >> 20);
            }
        })
        .unwrap();
        println!("built {:?}", year_and_month(cities.built()));
        for address in [
            "8.8.8.8",
            "1.1.1.1",
            "193.0.6.139",
            "80.48.0.1",
            "2a00:1450:4001::1",
        ] {
            println!("{address}: {:?}", cities.find(address.parse().unwrap()));
        }
    }
}
