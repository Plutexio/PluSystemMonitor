//! Roughly where the machine is, from its time zone: every zone is named
//! after a city, and the time zone database knows where that is. Nothing is
//! asked over the network.

use std::fs;
use std::path::Path;

use plusysmon_protocol::network::Location;

const ZONEINFO: &str = "/usr/share/zoneinfo";

pub fn find() -> Option<Location> {
    let zone = zone_name()?;
    // "zone.tab" is the older of the two, but it has every country's own zones.
    ["zone.tab", "zone1970.tab"].iter().find_map(|table| {
        let table = fs::read_to_string(Path::new(ZONEINFO).join(table)).ok()?;
        look_up(&table, &zone)
    })
}

fn zone_name() -> Option<String> {
    if let Ok(zone) = std::env::var("TZ") {
        let zone = zone.trim_start_matches(':');
        if zone.contains('/') && !zone.starts_with('/') {
            return Some(zone.to_owned());
        }
    }
    if let Ok(target) = fs::read_link("/etc/localtime") {
        let target = target.to_string_lossy().into_owned();
        if let Some((_, zone)) = target.split_once("zoneinfo/") {
            return Some(zone.to_owned());
        }
    }
    // Debian writes it down when /etc/localtime is a copy.
    let zone = fs::read_to_string("/etc/timezone").ok()?;
    Some(zone.trim().to_owned())
}

/// Lines of "PL<tab>+5215+02100<tab>Europe/Warsaw<tab>comment".
fn look_up(table: &str, zone: &str) -> Option<Location> {
    table
        .lines()
        .filter(|line| !line.starts_with('#'))
        .find_map(|line| {
            let mut fields = line.split('\t').skip(1);
            let place = fields.next()?;
            if fields.next()? != zone {
                return None;
            }
            let split = place.rfind(['+', '-']).filter(|&at| at > 0)?;
            Some(Location {
                name: zone.rsplit('/').next()?.replace('_', " "),
                latitude: degrees(&place[..split], 2)?,
                longitude: degrees(&place[split..], 3)?,
            })
        })
}

/// ISO 6709: "+5215" or "-0000731", with `whole` digits of degrees, then
/// minutes and maybe seconds.
fn degrees(text: &str, whole: usize) -> Option<f64> {
    let sign = if text.starts_with('-') { -1.0 } else { 1.0 };
    let digits = text.get(1..)?;
    let number = |from: usize, to: usize| digits.get(from..to)?.parse::<f64>().ok();
    let seconds = number(whole + 2, whole + 4).unwrap_or(0.0);
    Some(sign * (number(0, whole)? + number(whole, whole + 2)? / 60.0 + seconds / 3600.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "# comment\n\
        PL\t+5215+02100\tEurope/Warsaw\n\
        US\t+404251-0740023\tAmerica/New_York\tEastern (most areas)\n\
        ZA\t-2615+02800\tAfrica/Johannesburg\n";

    #[test]
    fn finds_cities() {
        let warsaw = look_up(TABLE, "Europe/Warsaw").unwrap();
        assert_eq!(warsaw.name, "Warsaw");
        assert!((warsaw.latitude - 52.25).abs() < 1e-9);
        assert!((warsaw.longitude - 21.0).abs() < 1e-9);
        let new_york = look_up(TABLE, "America/New_York").unwrap();
        assert_eq!(new_york.name, "New York");
        assert!((new_york.latitude - 40.714).abs() < 0.001);
        assert!((new_york.longitude + 74.006).abs() < 0.001);
        assert!(look_up(TABLE, "Africa/Johannesburg").unwrap().latitude < 0.0);
        // Servers often run on UTC, which is nowhere.
        assert_eq!(look_up(TABLE, "UTC"), None);
    }

    #[test]
    fn refuses_nonsense() {
        assert_eq!(look_up("XX\t+52\tA/B\n", "A/B"), None);
        assert_eq!(look_up("XX\t+5x15+02100\tA/B\n", "A/B"), None);
    }
}
