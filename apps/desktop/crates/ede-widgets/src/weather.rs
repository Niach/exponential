//! #EDE-314: the weather widget's forecast, behind [`ForecastProvider`] so
//! the service can be swapped. The one shipped is MET Norway's
//! Locationforecast ([`MetNorway`]: no key, NLOD 2.0 / CC BY 4.0, commercial
//! use allowed, credited "Data from MET Norway"). Pure: the provider builds
//! the request and reads the response; the shell does the HTTP. Places come
//! from the bundled GeoNames list ([`crate::places`]), never a network
//! geocoder.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::places::Place;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Weather {
    pub city: String,
    pub celsius: f32,
    /// The provider's condition (MET's `symbol_code`, `partlycloudy_day`).
    pub symbol: String,
    pub text: String,
    /// "sun", "cloud" or "droplet".
    pub icon: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wind_kmh: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WeatherError {
    /// No answer: no network yet, a name that does not resolve.
    Offline(String),
    /// Not JSON.
    Json(String),
    /// A required field is absent or of the wrong type.
    Missing(&'static str),
    /// 429: too many requests; nothing is fetched before `retry_at` (ms).
    RateLimited { retry_at: u64 },
    /// 403: the request was refused (User-Agent, coordinates).
    Forbidden,
    /// Any other status.
    Status(u16),
    /// 304 with nothing cached to keep.
    NotModifiedWithoutCache,
}

impl std::fmt::Display for WeatherError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Offline(e) => write!(f, "no answer: {e}"),
            Self::Json(e) => write!(f, "invalid weather response: {e}"),
            Self::Missing(field) => write!(f, "weather response lacks {field}"),
            Self::RateLimited { .. } => write!(f, "weather service asks to slow down"),
            Self::Forbidden => write!(f, "weather service refused the request"),
            Self::Status(status) => write!(f, "weather service answered {status}"),
            Self::NotModifiedWithoutCache => write!(f, "weather not modified, but nothing cached"),
        }
    }
}

impl std::error::Error for WeatherError {}

/// One GET for the shell to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

/// What came back. Header names in any case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Response {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// The last forecast and what the service said about caching it; kept by
/// the shell between fetches (and across restarts).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cached {
    pub weather: Weather,
    /// `Last-Modified`, sent back verbatim as `If-Modified-Since`.
    pub last_modified: Option<String>,
    /// `Expires` (ms): never asked again before it.
    pub expires_at: Option<u64>,
    pub fetched_at: u64,
    /// 203: the service marked this version deprecated (to log and warn).
    #[serde(default)]
    pub deprecated: bool,
}

/// A forecast service: the request for a place and the reading of its
/// answer. `cached` = the last answer for the same place.
pub trait ForecastProvider {
    fn request(&self, place: &Place, cached: Option<&Cached>) -> Request;
    fn read(&self, place: &Place, response: &Response, cached: Option<&Cached>, now: u64) -> Result<Cached, WeatherError>;
}

/// The least time between two fetches of the same place, whatever
/// `Expires` says (MET: 30 minutes in the Nordics, longer elsewhere, where
/// `Expires` says so).
pub const MIN_REFETCH_MS: u64 = 30 * 60_000;
/// After a 429 without `Retry-After`.
pub const RATE_LIMIT_BACKOFF_MS: u64 = 60 * 60_000;

/// The next try after `misses` fetches in a row without an answer (a
/// computer back from sleep has no network for a moment): 15 s, doubling to
/// ten minutes.
pub fn retry_ms(misses: u32) -> u64 {
    (15_000u64 << misses.saturating_sub(1).min(6)).min(10 * 60_000)
}

/// When the next fetch may happen: not before `Expires`, not within
/// [`MIN_REFETCH_MS`] of the last one, plus `jitter_ms` (the caller's random
/// minutes, so installs do not ask on the same second).
pub fn not_before(cached: &Cached, jitter_ms: u64) -> u64 {
    cached.expires_at.unwrap_or(0).max(cached.fetched_at.saturating_add(MIN_REFETCH_MS)).saturating_add(jitter_ms)
}

/// MET Norway's Locationforecast 2.0, `compact`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetNorway {
    /// `https://api.met.no/weatherapi/locationforecast/2.0` unless a caching
    /// proxy stands in front of it.
    pub base_url: String,
    /// eDE's version, for the identifying User-Agent their terms require.
    pub version: String,
}

pub const MET_BASE_URL: &str = "https://api.met.no/weatherapi/locationforecast/2.0";

impl MetNorway {
    pub fn new(version: &str) -> Self {
        MetNorway { base_url: MET_BASE_URL.into(), version: version.into() }
    }

    /// `eDE/<version> https://exponential.at`: the product and its site,
    /// never a person.
    pub fn user_agent(&self) -> String {
        format!("eDE/{} https://exponential.at", self.version)
    }
}

/// At most 4 decimals, as MET's terms ask (5 or more is refused), with no
/// trailing zeros.
pub fn coordinate(value: f64) -> String {
    let s = format!("{:.4}", (value * 10_000.0).round() / 10_000.0);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

impl ForecastProvider for MetNorway {
    fn request(&self, place: &Place, cached: Option<&Cached>) -> Request {
        let mut headers = vec![("User-Agent".to_string(), self.user_agent()), ("Accept-Encoding".to_string(), "gzip, deflate".to_string())];
        if let Some(lm) = cached.and_then(|c| c.last_modified.clone()) {
            headers.push(("If-Modified-Since".to_string(), lm));
        }
        Request { url: format!("{}/compact?lat={}&lon={}", self.base_url.trim_end_matches('/'), coordinate(place.latitude), coordinate(place.longitude)), headers }
    }

    fn read(&self, place: &Place, response: &Response, cached: Option<&Cached>, now: u64) -> Result<Cached, WeatherError> {
        let expires_at = response.header("Expires").and_then(http_date_ms);
        match response.status {
            200 | 203 => {
                let weather = parse_compact(&response.body, &place.name)?;
                Ok(Cached { weather, last_modified: response.header("Last-Modified").map(str::to_string), expires_at, fetched_at: now, deprecated: response.status == 203 })
            }
            304 => {
                let mut kept = cached.cloned().ok_or(WeatherError::NotModifiedWithoutCache)?;
                kept.expires_at = expires_at.or(kept.expires_at);
                kept.fetched_at = now;
                Ok(kept)
            }
            429 => {
                let after = response.header("Retry-After").and_then(|v| v.trim().parse::<u64>().ok()).map(|s| s * 1000).unwrap_or(RATE_LIMIT_BACKOFF_MS);
                Err(WeatherError::RateLimited { retry_at: now.saturating_add(after) })
            }
            403 => Err(WeatherError::Forbidden),
            status => Err(WeatherError::Status(status)),
        }
    }
}

/// The `compact` response's first time step: the temperature and wind now,
/// the next hour's symbol (the next six hours' when the hour has none).
pub fn parse_compact(text: &str, city: &str) -> Result<Weather, WeatherError> {
    let v: Value = serde_json::from_str(text).map_err(|e| WeatherError::Json(e.to_string()))?;
    let step = v.pointer("/properties/timeseries/0/data").ok_or(WeatherError::Missing("timeseries"))?;
    let details = step.pointer("/instant/details").ok_or(WeatherError::Missing("instant"))?;
    let celsius = details.get("air_temperature").and_then(Value::as_f64).ok_or(WeatherError::Missing("air_temperature"))?;
    let symbol = ["next_1_hours", "next_6_hours", "next_12_hours"]
        .iter()
        .find_map(|k| step.get(*k).and_then(|n| n.pointer("/summary/symbol_code")).and_then(Value::as_str))
        .ok_or(WeatherError::Missing("symbol_code"))?;
    let (text, icon) = symbol_text(symbol);
    Ok(Weather {
        city: city.to_string(),
        celsius: celsius as f32,
        symbol: symbol.to_string(),
        text: text.to_string(),
        icon: icon.to_string(),
        wind_kmh: details.get("wind_speed").and_then(Value::as_f64).map(|ms| (ms * 3.6) as f32),
    })
}

/// MET's `symbol_code` (its weather icons' names, `_day`/`_night`/
/// `_polartwilight` variants) → text and one of "sun", "cloud", "droplet".
pub fn symbol_text(symbol: &str) -> (&'static str, &'static str) {
    let base = symbol.split('_').next().unwrap_or(symbol);
    let thunder = base.contains("thunder");
    match base {
        "clearsky" => ("Clear", "sun"),
        "fair" => ("Fair", "sun"),
        "partlycloudy" => ("Partly cloudy", "cloud"),
        "cloudy" => ("Cloudy", "cloud"),
        "fog" => ("Fog", "cloud"),
        _ if thunder => ("Thunderstorm", "droplet"),
        _ if base.contains("sleet") => ("Sleet", "droplet"),
        _ if base.contains("snow") => ("Snow", "cloud"),
        _ if base.contains("showers") => ("Rain showers", "droplet"),
        "lightrain" => ("Light rain", "droplet"),
        "heavyrain" => ("Heavy rain", "droplet"),
        _ if base.contains("rain") => ("Rain", "droplet"),
        _ => ("Unknown", "cloud"),
    }
}

/// An HTTP date (`Tue, 15 Dec 2026 07:04:21 GMT`) as ms since the epoch.
pub fn http_date_ms(text: &str) -> Option<u64> {
    let parts: Vec<&str> = text.split_whitespace().collect();
    let [_, day, month, year, time, zone] = parts.as_slice() else { return None };
    if *zone != "GMT" && *zone != "UTC" {
        return None;
    }
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].iter().position(|m| m == month)? as i64 + 1;
    let (day, year): (i64, i64) = (day.parse().ok()?, year.parse().ok()?);
    let hms: Vec<i64> = time.split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [h, m, s] = hms.as_slice() else { return None };
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + h * 3600 + m * 60 + s;
    u64::try_from(secs).ok().map(|s| s * 1000)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Locationforecast 2.0 `compact` for Vienna as recorded on 2026-12-15
    /// (Last-Modified 05:33:47 GMT, Expires 06:04:31 GMT), trimmed to its
    /// first three time steps.
    pub const COMPACT: &str = include_str!("../tests/fixtures/met_compact.json");

    pub fn vienna() -> Place {
        Place { name: "Vienna".into(), country: "AT".into(), admin1: "Vienna".into(), latitude: 48.20849, longitude: 16.37208, population: 1_691_468 }
    }

    fn ok(status: u16, body: &str, headers: &[(&str, &str)]) -> Response {
        Response { status, headers: headers.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), body: body.into() }
    }

    #[test]
    fn a_fetch_without_an_answer_is_tried_again_soon() {
        assert_eq!([1, 2, 3, 6, 7, 40].map(retry_ms), [15_000, 30_000, 60_000, 480_000, 600_000, 600_000]);
    }

    #[test]
    fn the_request_identifies_rounds_and_revalidates() {
        let met = MetNorway::new("0.2.33");
        let r = met.request(&vienna(), None);
        assert_eq!(r.url, "https://api.met.no/weatherapi/locationforecast/2.0/compact?lat=48.2085&lon=16.3721");
        assert_eq!(r.headers[0], ("User-Agent".into(), "eDE/0.2.33 https://exponential.at".into()));
        assert!(!r.headers.iter().any(|(n, _)| n == "If-Modified-Since"));
        let cached = met.read(&vienna(), &ok(200, COMPACT, &[("last-modified", "Tue, 15 Dec 2026 05:33:47 GMT"), ("expires", "Tue, 15 Dec 2026 06:04:31 GMT")]), None, 1).unwrap();
        let again = met.request(&vienna(), Some(&cached));
        assert!(again.headers.contains(&("If-Modified-Since".into(), "Tue, 15 Dec 2026 05:33:47 GMT".into())));
        let proxied = MetNorway { base_url: "https://weather.example/met/".into(), ..met };
        assert!(proxied.request(&vienna(), None).url.starts_with("https://weather.example/met/compact?"));
        assert_eq!((coordinate(-0.00001), coordinate(10.0), coordinate(-77.26531)), ("0".into(), "10".into(), "-77.2653".into()));
    }

    #[test]
    fn reads_the_recorded_answer() {
        let met = MetNorway::new("0.2.33");
        let c = met.read(&vienna(), &ok(200, COMPACT, &[("Expires", "Tue, 15 Dec 2026 06:04:31 GMT")]), None, 5).unwrap();
        assert_eq!(c.weather, Weather { city: "Vienna".into(), celsius: 4.8, symbol: "rain".into(), text: "Rain".into(), icon: "droplet".into(), wind_kmh: Some((5.9f64 * 3.6) as f32) });
        assert_eq!(c.expires_at, Some(1_797_314_671_000));
        assert!(!c.deprecated);
        assert!(met.read(&vienna(), &ok(203, COMPACT, &[]), None, 5).unwrap().deprecated);
    }

    #[test]
    fn caching_and_errors() {
        let met = MetNorway::new("1");
        let first = met.read(&vienna(), &ok(200, COMPACT, &[("Expires", "Tue, 15 Dec 2026 06:04:31 GMT")]), None, 0).unwrap();
        // Expires is later than 30 minutes after the fetch: it wins.
        assert_eq!(not_before(&first, 0), 1_797_314_671_000);
        let soon = Cached { expires_at: Some(10), fetched_at: 1_000, ..first.clone() };
        assert_eq!(not_before(&soon, 7), 1_000 + MIN_REFETCH_MS + 7);
        let kept = met.read(&vienna(), &ok(304, "", &[("Expires", "Tue, 15 Dec 2026 08:00:00 GMT")]), Some(&first), 99).unwrap();
        assert_eq!((kept.weather.clone(), kept.fetched_at, kept.expires_at), (first.weather.clone(), 99, http_date_ms("Tue, 15 Dec 2026 08:00:00 GMT")));
        assert_eq!(met.read(&vienna(), &ok(304, "", &[]), None, 0), Err(WeatherError::NotModifiedWithoutCache));
        assert_eq!(met.read(&vienna(), &ok(429, "", &[("Retry-After", "120")]), None, 1_000), Err(WeatherError::RateLimited { retry_at: 121_000 }));
        assert_eq!(met.read(&vienna(), &ok(429, "", &[]), None, 0), Err(WeatherError::RateLimited { retry_at: RATE_LIMIT_BACKOFF_MS }));
        assert_eq!(met.read(&vienna(), &ok(403, "", &[]), None, 0), Err(WeatherError::Forbidden));
        assert_eq!(met.read(&vienna(), &ok(500, "", &[]), None, 0), Err(WeatherError::Status(500)));
        assert!(matches!(met.read(&vienna(), &ok(200, "<html>", &[]), None, 0), Err(WeatherError::Json(_))));
        assert_eq!(parse_compact(r#"{"properties":{"timeseries":[]}}"#, "x"), Err(WeatherError::Missing("timeseries")));
    }

    #[test]
    fn symbols() {
        let cases = [
            ("clearsky_day", "Clear", "sun"),
            ("fair_night", "Fair", "sun"),
            ("partlycloudy_polartwilight", "Partly cloudy", "cloud"),
            ("fog", "Fog", "cloud"),
            ("lightrain", "Light rain", "droplet"),
            ("heavyrainshowers_day", "Rain showers", "droplet"),
            ("lightssleetshowersandthunder_day", "Thunderstorm", "droplet"),
            ("sleet", "Sleet", "droplet"),
            ("heavysnow", "Snow", "cloud"),
            ("rain", "Rain", "droplet"),
            ("mystery", "Unknown", "cloud"),
        ];
        for (symbol, text, icon) in cases {
            assert_eq!(symbol_text(symbol), (text, icon), "{symbol}");
        }
    }

    #[test]
    fn http_dates() {
        assert_eq!(http_date_ms("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(http_date_ms("Tue, 15 Dec 2026 06:04:31 GMT"), Some(1_797_314_671_000));
        assert_eq!(http_date_ms("Sun, 29 Feb 2032 12:00:00 GMT"), Some(1_961_668_800_000));
        assert_eq!(http_date_ms("yesterday"), None);
    }
}
