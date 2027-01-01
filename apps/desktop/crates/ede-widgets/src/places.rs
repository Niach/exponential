//! #EDE-314: the weather widget's place search, offline: GeoNames'
//! `cities15000` (CC BY 4.0), trimmed to name, country, admin1, latitude,
//! longitude and population and shipped with eDE
//! (`apps/ede/data/geonames-cities15000.tsv`). Searching it sends nothing
//! anywhere.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub name: String,
    /// ISO 3166 alpha-2.
    pub country: String,
    /// The first-level division (state, Land, province), may be empty.
    pub admin1: String,
    pub latitude: f64,
    pub longitude: f64,
    pub population: u64,
}

impl Place {
    /// `Vienna, AT`, `Vienna, Virginia, US`: the division only when it is
    /// not the city's own name.
    pub fn label(&self) -> String {
        if self.admin1.is_empty() || self.admin1 == self.name {
            format!("{}, {}", self.name, self.country)
        } else {
            format!("{}, {}, {}", self.name, self.admin1, self.country)
        }
    }
}

/// `system:weather`'s `place`, as a widget's params carry it.
impl Place {
    pub fn key(&self) -> String {
        format!("{}|{}|{}|{}|{}", self.name, self.country, self.admin1, self.latitude, self.longitude)
    }

    pub fn of_key(key: &str) -> Option<Place> {
        let f: Vec<&str> = key.split('|').collect();
        let [name, country, admin1, latitude, longitude] = f.as_slice() else { return None };
        let degrees = |text: &str, most: f64| text.parse::<f64>().ok().filter(|d| d.abs() <= most);
        Some(Place { name: name.to_string(), country: country.to_string(), admin1: admin1.to_string(), latitude: degrees(latitude, 90.0)?, longitude: degrees(longitude, 180.0)?, population: 0 })
    }
}

/// The bundled list, most populous first (the file's order).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Places {
    places: Vec<Place>,
    /// [`fold`]ed names, in step with `places`.
    keys: Vec<String>,
}

impl Places {
    /// The TSV: `#` comment lines, then `name, country, admin1, lat, lon,
    /// population` per line. Malformed lines are skipped.
    pub fn parse(text: &str) -> Places {
        let places: Vec<Place> = text
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .filter_map(|line| {
                let f: Vec<&str> = line.split('\t').collect();
                let [name, country, admin1, lat, lon, population] = f.as_slice() else { return None };
                Some(Place {
                    name: name.to_string(),
                    country: country.to_string(),
                    admin1: admin1.to_string(),
                    latitude: lat.parse().ok()?,
                    longitude: lon.parse().ok()?,
                    population: population.parse().unwrap_or(0),
                })
            })
            .collect();
        let keys = places.iter().map(|p| fold(&p.name)).collect();
        Places { places, keys }
    }

    pub fn len(&self) -> usize {
        self.places.len()
    }

    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// Up to `limit` places whose name starts with the query (without case
    /// or accents: `wien`, `munchen`), exact names first, then by
    /// population. `Vienna, US` or `Vienna, Virginia` narrows by country
    /// code or division.
    pub fn search(&self, query: &str, limit: usize) -> Vec<&Place> {
        let mut parts = query.split(',').map(str::trim);
        let name = fold(parts.next().unwrap_or(""));
        if name.is_empty() {
            return Vec::new();
        }
        let within = parts.next().map(fold).filter(|s| !s.is_empty());
        let hits = self.places.iter().zip(&self.keys).filter(|(p, key)| {
            key.starts_with(&name) && within.as_ref().is_none_or(|w| fold(&p.country) == *w || fold(&p.admin1).starts_with(w.as_str()))
        });
        let (mut exact, mut rest): (Vec<_>, Vec<_>) = hits.partition(|(_, key)| **key == name);
        exact.append(&mut rest);
        exact.into_iter().take(limit).map(|(p, _)| p).collect()
    }
}

/// Lower case without the common Latin accents (`München` → `munchen`).
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'ď' | 'đ' => 'd',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => 'i',
            'ł' | 'ľ' | 'ĺ' => 'l',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => 'o',
            'ŕ' | 'ř' => 'r',
            'ś' | 'š' | 'ş' | 'ș' => 's',
            'ť' | 'ţ' | 'ț' => 't',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            c => c,
        })
        .collect::<String>()
        .replace('ß', "ss")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# GeoNames sample\nVienna\tAT\tVienna\t48.2085\t16.3721\t1691468\nMünchen\tDE\tBavaria\t48.1374\t11.5755\t1260391\nWiener Neustadt\tAT\tLower Austria\t47.8049\t16.232\t50025\nVienna\tUS\tVirginia\t38.9012\t-77.2653\t16522\nbroken line\n";

    #[test]
    fn search() {
        let places = Places::parse(SAMPLE);
        assert_eq!(places.len(), 4);
        let labels = |q: &str| places.search(q, 5).iter().map(|p| p.label()).collect::<Vec<_>>();
        assert_eq!(labels("vienna"), ["Vienna, AT", "Vienna, Virginia, US"]);
        assert_eq!(labels("Vienna, us"), ["Vienna, Virginia, US"]);
        assert_eq!(labels("vienna, virg"), ["Vienna, Virginia, US"]);
        assert_eq!(labels("munchen"), ["München, Bavaria, DE"]);
        assert_eq!(labels("WIEN"), ["Wiener Neustadt, Lower Austria, AT"]);
        assert!(labels("  ").is_empty());
        assert_eq!(places.search("v", 1).len(), 1);
        let vienna = places.search("vienna", 1)[0];
        assert_eq!(vienna.key(), "Vienna|AT|Vienna|48.2085|16.3721");
        assert_eq!(Place::of_key(&vienna.key()), Some(Place { population: 0, ..vienna.clone() }));
        assert_eq!(Place::of_key("Vienna|AT|Vienna|NaN|16"), None);
        assert_eq!(Place::of_key(""), None);
    }

    /// The list eDE ships parses whole and finds what people type.
    #[test]
    fn the_bundled_list() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../ede/data/geonames-cities15000.tsv");
        let places = Places::parse(&std::fs::read_to_string(path).unwrap());
        assert!(places.len() > 25_000, "{}", places.len());
        assert_eq!(places.search("vienna", 1)[0].label(), "Vienna, AT");
        assert_eq!(places.search("Graz", 1)[0].country, "AT");
        assert_eq!(places.search("linz, upper", 1)[0].label(), "Linz, Upper Austria, AT");
        for p in places.search("a", 50) {
            assert!(format!("{}", p.latitude).split('.').nth(1).is_none_or(|d| d.len() <= 4));
        }
    }
}
