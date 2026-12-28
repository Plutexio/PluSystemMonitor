//! Where in the world an address is, and whose network it's in. All of it is
//! looked up in data on this computer (`assets/network`, and the city
//! database if it was downloaded): no address is ever sent anywhere.

use std::collections::HashMap;
use std::io::Read;
use std::net::IpAddr;
use std::sync::{LazyLock, RwLock};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::city_db::CityDatabase;

const WORLD: &str = include_str!("../assets/network/world.json");
const RANGES: &[u8] = include_bytes!("../assets/network/ranges.bin.z");

static SHARED: LazyLock<Geo> = LazyLock::new(Geo::load);

/// The one copy everything looks addresses up in. The first call unpacks it,
/// which takes a moment; `Geography.prepare` does that ahead of time.
pub fn shared() -> &'static Geo {
    &SHARED
}

/// The map as QML draws it: `{ width, height, countries: [{ code, name, path, x, y, … }] }`.
pub fn world_json() -> &'static str {
    WORLD
}

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    /// The same for everything shown as one spot on the map.
    pub key: String,
    /// Two letters.
    pub country_code: String,
    pub country: String,
    /// Empty when only the country is known; the spot is its middle then.
    pub city: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Found {
    pub place: Option<Place>,
    /// The network's owner, e.g. "Cloudflare"; empty when unknown.
    pub network: String,
}

pub struct Geo {
    countries: HashMap<String, Country>,
    ranges: Ranges,
    cities: RwLock<Option<CityDatabase>>,
}

#[derive(Deserialize)]
struct World {
    countries: Vec<Country>,
}

#[derive(Deserialize)]
struct Country {
    code: String,
    name: String,
    /// Where its name would go on a map.
    latitude: f64,
    longitude: f64,
}

impl Geo {
    fn load() -> Self {
        let world: World = serde_json::from_str(WORLD).expect("the bundled map is well-formed");
        Self {
            countries: world
                .countries
                .into_iter()
                .filter(|c| !c.code.is_empty())
                .map(|c| (c.code.clone(), c))
                .collect(),
            ranges: Ranges::unpack(RANGES).expect("the bundled ranges are well-formed"),
            cities: RwLock::new(CityDatabase::open_installed()),
        }
    }

    /// Takes a new city database into use, or none.
    pub fn set_cities(&self, cities: Option<CityDatabase>) {
        *self.cities.write().unwrap() = cities;
    }

    pub fn has_cities(&self) -> bool {
        self.cities.read().unwrap().is_some()
    }

    pub fn find(&self, address: IpAddr) -> Found {
        let address = address.to_canonical();
        if is_private(address) {
            return Found::default();
        }
        let (country, network) = self.ranges.find(address);
        let place = self.city(address).or_else(|| self.country_place(country));
        Found {
            place,
            network: network.to_owned(),
        }
    }

    fn city(&self, address: IpAddr) -> Option<Place> {
        let cities = self.cities.read().unwrap();
        let city = cities.as_ref()?.find(address)?;
        let country = self.countries.get(&city.country_code);
        Some(Place {
            // A city's districts are one spot; without a name, what's within
            // some ten kilometres.
            key: if city.name.is_empty() {
                format!("{:.1},{:.1}", city.latitude, city.longitude)
            } else {
                format!("{}/{}", city.country_code, city.name)
            },
            country: country.map_or(city.country_code.clone(), |c| c.name.clone()),
            country_code: city.country_code,
            city: city.name,
            latitude: city.latitude,
            longitude: city.longitude,
        })
    }

    fn country_place(&self, code: &str) -> Option<Place> {
        let country = self.countries.get(code)?;
        Some(Place {
            key: code.to_owned(),
            country_code: code.to_owned(),
            country: country.name.clone(),
            city: String::new(),
            latitude: country.latitude,
            longitude: country.longitude,
        })
    }
}

/// Addresses that aren't out on the internet: the local network, VPNs like
/// Tailscale (100.64.0.0/10), and those that address no single machine.
pub fn is_private(address: IpAddr) -> bool {
    match address.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || a == 100 && (64..128).contains(&b)
                || a >= 224
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip.is_multicast()
        }
    }
}

/// Which country and network each address range belongs to. The format is
/// described in `assets/network/README.md`.
struct Ranges {
    codes: Vec<String>,
    networks: Vec<String>,
    v4: Table,
    v6: Table,
}

struct Table {
    /// Sorted; a range goes on until the next one starts.
    starts: Vec<u64>,
    /// 1-based into `codes` and `networks`; 0 is none.
    countries: Vec<u8>,
    networks: Vec<u32>,
}

impl Ranges {
    fn unpack(packed: &[u8]) -> Result<Self> {
        let mut data = Vec::new();
        flate2::read::ZlibDecoder::new(packed).read_to_end(&mut data)?;
        let mut rest = data.as_slice();
        let mut section = || -> Result<&[u8]> {
            let (length, tail) = rest.split_first_chunk().context("truncated")?;
            let (body, tail) = tail
                .split_at_checked(u32::from_le_bytes(*length) as usize)
                .context("truncated")?;
            rest = tail;
            Ok(body)
        };
        let codes = std::str::from_utf8(section()?)?
            .as_bytes()
            .chunks(2)
            .map(|code| String::from_utf8_lossy(code).into_owned())
            .collect();
        let _numbers = section()?;
        let networks = std::str::from_utf8(section()?)?
            .split('\n')
            .map(str::to_owned)
            .collect();
        let mut table = || Table::unpack(section()?, section()?, section()?);
        Ok(Self {
            codes,
            networks,
            v4: table()?,
            v6: table()?,
        })
    }

    /// The country's code and the network's name, either possibly empty.
    fn find(&self, address: IpAddr) -> (&str, &str) {
        let (table, number) = match address {
            IpAddr::V4(ip) => (&self.v4, u64::from(ip.to_bits())),
            IpAddr::V6(ip) => (&self.v6, (ip.to_bits() >> 64) as u64),
        };
        let Some(at) = table
            .starts
            .partition_point(|&s| s <= number)
            .checked_sub(1)
        else {
            return ("", "");
        };
        let name = |names: &'_ [String], index: usize| -> Option<usize> {
            index.checked_sub(1).filter(|&i| i < names.len())
        };
        (
            name(&self.codes, table.countries[at].into()).map_or("", |i| &self.codes[i]),
            name(&self.networks, table.networks[at] as usize).map_or("", |i| &self.networks[i]),
        )
    }
}

impl Table {
    fn unpack(starts: &[u8], countries: &[u8], networks: &[u8]) -> Result<Self> {
        let mut last = 0u64;
        let starts: Vec<u64> = varints(starts)
            .map(|distance| {
                last = last.wrapping_add(distance);
                last
            })
            .collect();
        let networks: Vec<u32> = varints(networks).map(|n| n as u32).collect();
        if starts.len() != countries.len() || starts.len() != networks.len() {
            bail!("columns of different lengths");
        }
        Ok(Self {
            starts,
            countries: countries.to_vec(),
            networks,
        })
    }
}

/// LEB128
fn varints(mut data: &[u8]) -> impl Iterator<Item = u64> + '_ {
    std::iter::from_fn(move || {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = data.split_first()?;
            data = rest;
            value |= u64::from(byte & 127) << shift;
            if byte < 128 {
                break;
            }
        }
        Some(value)
    })
}

// The map's projection (Natural Earth), as in assets/network/generate.py,
// which draws the countries with it.
const WIDTH: f64 = 1000.0;
const NORTH: f64 = 84.0;

fn stretch(latitude: f64) -> (f64, f64) {
    let p = latitude.to_radians();
    let p2 = p * p;
    let p4 = p2 * p2;
    let x = 0.8707 - 0.131979 * p2 + p4 * (-0.013791 + p4 * (0.003971 * p2 - 0.001529 * p4));
    let y = p * (1.007226 + p2 * (0.015085 + p4 * (-0.044475 + 0.028874 * p2 - 0.005916 * p4)));
    (x, y)
}

fn scale() -> f64 {
    WIDTH / (2.0 * std::f64::consts::PI * stretch(0.0).0)
}

/// Degrees to a point on the map.
pub fn project(latitude: f64, longitude: f64) -> (f64, f64) {
    let (x, y) = stretch(latitude);
    (
        WIDTH / 2.0 + longitude.to_radians() * x * scale(),
        (stretch(NORTH).1 - y) * scale(),
    )
}

/// A point on the map back to degrees (latitude, longitude).
pub fn unproject(x: f64, y: f64) -> (f64, f64) {
    let target = stretch(NORTH).1 - y / scale();
    // The projection keeps north up, so halving finds the latitude.
    let (mut south, mut north) = (-90.0, 90.0);
    for _ in 0..40 {
        let middle = (south + north) / 2.0;
        if stretch(middle).1 < target {
            south = middle;
        } else {
            north = middle;
        }
    }
    let latitude = (south + north) / 2.0;
    let longitude = ((x - WIDTH / 2.0) / scale() / stretch(latitude).0).to_degrees();
    (latitude, longitude.clamp(-180.0, 180.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn knows_countries_and_networks() {
        let geo = Geo::load();
        geo.set_cities(None);
        let google = geo.find(ip("8.8.8.8"));
        assert_eq!(google.network, "Google");
        let place = google.place.unwrap();
        assert_eq!(
            (place.key.as_str(), place.country.as_str()),
            ("US", "United States")
        );
        assert_eq!(place.city, "");
        assert_eq!(geo.find(ip("2606:4700:4700::1111")).network, "Cloudflare");
        // Orange Polska, by way of an IPv6 socket.
        let polish = geo.find(ip("::ffff:80.48.0.1"));
        assert_eq!(polish.place.unwrap().country_code, "PL");
        // The very ends of the tables.
        geo.find(ip("0.0.0.1"));
        geo.find(ip("223.255.255.255"));
        geo.find(ip("3fff:ffff::1"));
    }

    #[test]
    fn private_addresses_are_nowhere() {
        for private in [
            "192.168.1.1",
            "10.1.2.3",
            "172.20.0.1",
            "169.254.1.1",
            "100.100.3.4",
            "224.0.0.251",
            "255.255.255.255",
            "127.0.0.1",
            "fe80::1",
            "fd7a:115c::1",
            "ff02::fb",
            "::1",
            "::ffff:192.168.0.1",
        ] {
            assert!(is_private(ip(private)), "{private}");
            assert_eq!(shared().find(ip(private)), Found::default());
        }
        for public in [
            "8.8.8.8",
            "100.63.0.1",
            "100.128.0.1",
            "172.32.0.1",
            "2a00:1450::1",
        ] {
            assert!(!is_private(ip(public)), "{public}");
        }
    }

    #[test]
    fn every_country_with_addresses_is_on_the_map() {
        let geo = shared();
        let missing: Vec<&String> = geo
            .ranges
            .codes
            .iter()
            .filter(|code| !geo.countries.contains_key(*code))
            .collect();
        // Tiny or uninhabited, and Natural Earth leaves them out at this scale.
        assert!(missing.len() < 20, "{missing:?}");
    }

    #[test]
    fn projects_like_the_map() {
        // The map's own label positions, projected by generate.py.
        #[derive(Deserialize)]
        struct Label {
            latitude: f64,
            longitude: f64,
            x: f64,
            y: f64,
        }
        #[derive(Deserialize)]
        struct Labels {
            countries: Vec<Label>,
        }
        let world: Labels = serde_json::from_str(WORLD).unwrap();
        for label in world.countries {
            let (x, y) = project(label.latitude, label.longitude);
            assert!((x - label.x).abs() < 0.11 && (y - label.y).abs() < 0.11);
            let (latitude, longitude) = unproject(x, y);
            assert!((latitude - label.latitude).abs() < 1e-6);
            assert!((longitude - label.longitude).abs() < 1e-6);
        }
    }

    #[test]
    fn refuses_damaged_ranges() {
        assert!(Ranges::unpack(&[1, 2, 3]).is_err());
        assert!(Ranges::unpack(&RANGES[..RANGES.len() / 2]).is_err());
        assert!(Table::unpack(&[1, 1], &[0], &[0, 0]).is_err());
        assert_eq!(varints(&[5, 0x80, 1, 0xff]).collect::<Vec<_>>(), [5, 128]);
    }
}
