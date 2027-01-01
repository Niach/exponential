//! LOCAL link messages (kind 0x05): plaintext CBOR maps between the phone
//! and the ARC only, `"t"` first. Unknown `"t"` values are ignored.
//!
//! - phone → ARC: `trust {keys: [bstr 32]}`, `endpoint {key: bstr 32, name:
//!   text}`, `time {unix: uint, tz: int (minutes)}`, `cert {cert: bstr, user:
//!   bstr 32}`, `revoked {revs: [bstr]}` (#ARC-5 certificates and
//!   revocations, opaque here; `docs/registry.md`), `display.clear {}`
//! - ARC → phone: `battery {pct: uint, charging: bool}`, `status {endpoint:
//!   bstr 32 | null, sealed: bool, reason?: text}`, `display.refresh
//!   {input?: uint, w?: uint, h?: uint, round?: bool, icons?: uint}` (`input`:
//!   amendments 15; `w`, `h`, `round`: amendments 17, [`Screen`]; `icons`:
//!   amendments 22)
//! - amendments 12 (#ARC-21): ARC → phone `settings {…}` (the full
//!   snapshot, after `endpoint` and on every change), phone → ARC
//!   `settings.set {key: value, …}` (partial; the ARC answers with a fresh
//!   `settings`). Keys: [`Settings`]; unknown keys are ignored.
//! - amendments 32 (#AOS-5), apps that run on the ARC itself: phone → ARC
//!   `apps {}`, `app.begin {m: bstr, sig: bstr 64}` ([`crate::app`]),
//!   `app.part {off: uint, b: bstr}`; ARC → phone `apps.list {apps: [{id: text,
//!   v: uint, h: bstr 8}], free: uint, max: uint, on?: 1}`, `app.next {off: uint}`,
//!   `app.done {ok: bool, why?: text}`

use ciborium::Value;

use crate::cbor::{self, entry, text, uint};
use crate::{Error, Result};

/// `status.reason` values of scan to connect (amendments 11).
pub mod reason {
    /// The PAIR proof doesn't match.
    pub const PAIR_PROOF: &str = "pair_proof";
    /// The QR's secret was used or expired.
    pub const PAIR_EXPIRED: &str = "pair_expired";
    /// Another user's phone owns this ARC (two-key reset to start fresh).
    pub const OWNED: &str = "owned";
}

/// The ARC's screen (amendments 17): its size in device px and whether it is
/// a circle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Screen {
    pub w: u16,
    pub h: u16,
    pub round: bool,
}

impl Screen {
    /// The smallest and the largest edge.
    pub const MIN: u16 = 128;
    pub const MAX: u16 = 1024;

    /// Both edges in range, and a round screen is square.
    pub fn is_valid(&self) -> bool {
        let edges = Self::MIN..=Self::MAX;
        edges.contains(&self.w) && edges.contains(&self.h) && (!self.round || self.w == self.h)
    }

    /// All three keys, valid, or nothing.
    fn decode(m: &[(Value, Value)]) -> Option<Screen> {
        let edge = |k: &str| match cbor::get(m, k) {
            Some(Value::Integer(i)) => u16::try_from(*i).ok(),
            _ => None,
        };
        let round = match cbor::get(m, "round") {
            Some(Value::Bool(b)) => *b,
            _ => return None,
        };
        let screen = Screen {
            w: edge("w")?,
            h: edge("h")?,
            round,
        };
        screen.is_valid().then_some(screen)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Local {
    /// The endpoint ed25519 keys the ARC trusts (until #ARC-5 certificates).
    Trust {
        keys: Vec<[u8; 32]>,
    },
    /// The endpoint the user picked. `check` (amendments 16): the phone saw
    /// it come back on the relay; the ARC pings it and re-handshakes when
    /// it doesn't answer.
    Endpoint {
        key: [u8; 32],
        name: String,
        check: bool,
    },
    /// Wall clock: unix seconds and the UTC offset in minutes.
    Time {
        unix: u64,
        tz: i32,
    },
    /// The ARC's own #ARC-5 certificate and the user it pins.
    Cert {
        cert: Vec<u8>,
        user: [u8; 32],
    },
    /// Signed #ARC-5 revocations; the ARC keeps them permanently.
    Revoked {
        revs: Vec<Vec<u8>>,
    },
    Battery {
        pct: u8,
        charging: bool,
    },
    /// The endpoint the ARC has a session with (`None` = none) and whether
    /// that session is established; `reason` = why the endpoint was
    /// refused (only with `sealed: false`): `cert_layout` | `cert_user` |
    /// `cert_key` | `cert_sig` | `cert_caps` | `cert_expired` | `revoked` |
    /// `untrusted`, and from amendments 11 [`reason::PAIR_PROOF`] |
    /// [`reason::PAIR_EXPIRED`] | [`reason::OWNED`] (phones show unknown
    /// values as "refused").
    Status {
        endpoint: Option<[u8; 32]>,
        sealed: bool,
        reason: Option<String>,
    },
    /// ARC → phone `display.refresh {input?, w?, h?, round?, icons?}`: the ARC lost display state or
    /// has a new session; the endpoint answers with a DISPLAY keyframe, or
    /// with `display.clear` when it has no surface. `input` ≥ 1 (amendments
    /// 15) = the ARC takes input tables; an older ARC sends none. `screen`
    /// (amendments 17) = what to lay surfaces out for; `None` = 466 × 466
    /// round. `icons` (amendments 22) = how many icons its pack has; `None` =
    /// the first pack's 329.
    DisplayRefresh {
        input: Option<u32>,
        screen: Option<Screen>,
        icons: Option<u16>,
    },
    /// Phone → ARC `display.clear {}`: drop the current surface.
    DisplayClear,
    /// ARC → phone `settings {…}`: every setting the ARC has.
    Settings(Settings),
    /// Phone → ARC `settings.set {…}`: the keys to change.
    SettingsSet(Settings),
    /// Phone → ARC `apps {}`: which apps do you have? No answer = an older ARC.
    Apps,
    /// ARC → phone `apps.list {…}`: `free` = how many more fit, `max` = the
    /// largest file in bytes, `on` (amendments 35) = the ARC has a computer's
    /// apps in its own list ([`crate::sealed::Event::AppsOn`]).
    AppsList {
        apps: Vec<ArcApp>,
        free: u32,
        max: u32,
        on: bool,
    },
    /// Phone → ARC `app.begin {m, sig}`: a signed order ([`crate::app`]).
    AppBegin {
        m: Vec<u8>,
        sig: [u8; 64],
    },
    /// ARC → phone `app.next {off}`: send the file from here.
    AppNext {
        off: u32,
    },
    /// Phone → ARC `app.part {off, b}`: at most [`crate::app::MAX_PART`] bytes.
    AppPart {
        off: u32,
        b: Vec<u8>,
    },
    /// ARC → phone `app.done {ok, why?}`: the order is carried out, or refused
    /// with `why`: `sig` | `old` | `size` | `full` | `hash` | `bad`.
    AppDone {
        refused: Option<String>,
    },
    /// An unknown `"t"`: ignore it.
    Unknown(String),
}

/// An app in the ARC's `apps.list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArcApp {
    pub id: String,
    pub version: u32,
    /// The first 8 bytes of the file's SHA-256.
    pub hash: [u8; 8],
}

impl Local {
    pub fn t(&self) -> &str {
        match self {
            Local::Trust { .. } => "trust",
            Local::Endpoint { .. } => "endpoint",
            Local::Time { .. } => "time",
            Local::Cert { .. } => "cert",
            Local::Revoked { .. } => "revoked",
            Local::Battery { .. } => "battery",
            Local::Status { .. } => "status",
            Local::DisplayRefresh { .. } => "display.refresh",
            Local::DisplayClear => "display.clear",
            Local::Settings(_) => "settings",
            Local::SettingsSet(_) => "settings.set",
            Local::Apps => "apps",
            Local::AppsList { .. } => "apps.list",
            Local::AppBegin { .. } => "app.begin",
            Local::AppNext { .. } => "app.next",
            Local::AppPart { .. } => "app.part",
            Local::AppDone { .. } => "app.done",
            Local::Unknown(t) => t,
        }
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut m = vec![entry("t", text(self.t()))];
        match self {
            Local::Trust { keys } => m.push(entry(
                "keys",
                Value::Array(keys.iter().map(|k| Value::Bytes(k.to_vec())).collect()),
            )),
            Local::Endpoint { key, name, check } => {
                cbor::check_text(name)?;
                m.push(entry("key", Value::Bytes(key.to_vec())));
                m.push(entry("name", text(name)));
                if *check {
                    m.push(entry("check", uint(1)));
                }
            }
            Local::Time { unix, tz } => {
                m.push(entry("unix", uint(*unix)));
                m.push(entry("tz", Value::Integer((*tz).into())));
            }
            Local::Cert { cert, user } => {
                m.push(entry("cert", Value::Bytes(cert.clone())));
                m.push(entry("user", Value::Bytes(user.to_vec())));
            }
            Local::Revoked { revs } => m.push(entry(
                "revs",
                Value::Array(revs.iter().map(|r| Value::Bytes(r.clone())).collect()),
            )),
            Local::Battery { pct, charging } => {
                m.push(entry("pct", uint(*pct as u64)));
                m.push(entry("charging", Value::Bool(*charging)));
            }
            Local::Status {
                endpoint,
                sealed,
                reason,
            } => {
                m.push(entry(
                    "endpoint",
                    endpoint.map_or(Value::Null, |k| Value::Bytes(k.to_vec())),
                ));
                m.push(entry("sealed", Value::Bool(*sealed)));
                if let Some(r) = reason {
                    cbor::check_text(r)?;
                    m.push(entry("reason", text(r)));
                }
            }
            Local::DisplayRefresh { input, screen, icons } => {
                if let Some(input) = input {
                    m.push(entry("input", uint(*input as u64)));
                }
                if let Some(s) = screen {
                    if !s.is_valid() {
                        return Err(Error::Malformed("display.refresh screen"));
                    }
                    m.push(entry("w", uint(s.w as u64)));
                    m.push(entry("h", uint(s.h as u64)));
                    m.push(entry("round", Value::Bool(s.round)));
                }
                if let Some(icons) = icons {
                    m.push(entry("icons", uint(*icons as u64)));
                }
            }
            Local::DisplayClear | Local::Apps => {}
            Local::Settings(s) | Local::SettingsSet(s) => s.encode_into(&mut m)?,
            Local::AppsList { apps, free, max, on } => {
                let app = |a: &ArcApp| {
                    Value::Map(vec![
                        entry("id", text(&a.id)),
                        entry("v", uint(a.version as u64)),
                        entry("h", Value::Bytes(a.hash.to_vec())),
                    ])
                };
                m.push(entry("apps", Value::Array(apps.iter().map(app).collect())));
                m.push(entry("free", uint(*free as u64)));
                m.push(entry("max", uint(*max as u64)));
                if *on {
                    m.push(entry("on", uint(1)));
                }
            }
            Local::AppBegin { m: order, sig } => {
                m.push(entry("m", Value::Bytes(order.clone())));
                m.push(entry("sig", Value::Bytes(sig.to_vec())));
            }
            Local::AppNext { off } => m.push(entry("off", uint(*off as u64))),
            Local::AppPart { off, b } => {
                if b.is_empty() || b.len() > crate::app::MAX_PART {
                    return Err(Error::TooLarge(b.len()));
                }
                m.push(entry("off", uint(*off as u64)));
                m.push(entry("b", Value::Bytes(b.clone())));
            }
            Local::AppDone { refused } => {
                m.push(entry("ok", Value::Bool(refused.is_none())));
                if let Some(why) = refused {
                    cbor::check_text(why)?;
                    m.push(entry("why", text(why)));
                }
            }
            Local::Unknown(_) => return Err(Error::Malformed("unknown local")),
        }
        Ok(cbor::to_bytes(&Value::Map(m)))
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        const W: &str = "local";
        let v = cbor::from_bytes(b, W)?;
        let m = cbor::map(&v, W)?;
        let t = cbor::get(m, "t").and_then(Value::as_text).ok_or(Error::Malformed(W))?;
        Ok(match t {
            "trust" => match cbor::get(m, "keys") {
                Some(Value::Array(a)) => Local::Trust {
                    keys: a.iter().map(|k| cbor::key32(k, W)).collect::<Result<_>>()?,
                },
                _ => return Err(Error::Malformed(W)),
            },
            "endpoint" => Local::Endpoint {
                key: cbor::key32(cbor::get(m, "key").ok_or(Error::Malformed(W))?, W)?,
                name: cbor::req_text(m, "name", W)?,
                check: matches!(cbor::get(m, "check"), Some(Value::Integer(i)) if u64::try_from(*i).is_ok_and(|c| c >= 1)),
            },
            "time" => Local::Time {
                unix: cbor::req_uint(m, "unix", W)?,
                tz: match cbor::get(m, "tz") {
                    Some(Value::Integer(i)) => i32::try_from(*i).map_err(|_| Error::Malformed(W))?,
                    _ => return Err(Error::Malformed(W)),
                },
            },
            "cert" => Local::Cert {
                cert: match cbor::get(m, "cert") {
                    Some(Value::Bytes(c)) => c.clone(),
                    _ => return Err(Error::Malformed(W)),
                },
                user: cbor::key32(cbor::get(m, "user").ok_or(Error::Malformed(W))?, W)?,
            },
            "revoked" => match cbor::get(m, "revs") {
                Some(Value::Array(a)) => Local::Revoked {
                    revs: a
                        .iter()
                        .map(|r| match r {
                            Value::Bytes(b) => Ok(b.clone()),
                            _ => Err(Error::Malformed(W)),
                        })
                        .collect::<Result<_>>()?,
                },
                _ => return Err(Error::Malformed(W)),
            },
            "battery" => Local::Battery {
                pct: u8::try_from(cbor::req_uint(m, "pct", W)?).map_err(|_| Error::Malformed(W))?,
                charging: cbor::req_bool(m, "charging", W)?,
            },
            "status" => Local::Status {
                endpoint: match cbor::get(m, "endpoint") {
                    None | Some(Value::Null) => None,
                    Some(k) => Some(cbor::key32(k, W)?),
                },
                sealed: cbor::req_bool(m, "sealed", W)?,
                reason: cbor::opt_text(m, "reason", W)?,
            },
            // A value this version can't read counts as none: the ARC still
            // needs its keyframe.
            "display.refresh" => Local::DisplayRefresh {
                input: cbor::opt_uint(m, "input", W)
                    .ok()
                    .flatten()
                    .map(|n| u32::try_from(n).unwrap_or(u32::MAX)),
                screen: Screen::decode(m),
                icons: cbor::opt_uint(m, "icons", W)
                    .ok()
                    .flatten()
                    .map(|n| u16::try_from(n).unwrap_or(u16::MAX)),
            },
            "display.clear" => Local::DisplayClear,
            "settings" => Local::Settings(Settings::decode(m)),
            "settings.set" => Local::SettingsSet(Settings::decode(m)),
            "apps" => Local::Apps,
            "apps.list" => Local::AppsList {
                apps: match cbor::get(m, "apps") {
                    Some(Value::Array(a)) => a.iter().map(ArcApp::decode).collect::<Result<_>>()?,
                    _ => return Err(Error::Malformed(W)),
                },
                free: req_u32(m, "free")?,
                max: req_u32(m, "max")?,
                on: matches!(cbor::opt_uint(m, "on", W), Ok(Some(n)) if n > 0),
            },
            "app.begin" => Local::AppBegin {
                m: req_bytes(m, "m")?,
                sig: req_bytes(m, "sig")?.try_into().map_err(|_| Error::Malformed(W))?,
            },
            "app.next" => Local::AppNext { off: req_u32(m, "off")? },
            "app.part" => Local::AppPart {
                off: req_u32(m, "off")?,
                b: req_bytes(m, "b")?,
            },
            "app.done" => Local::AppDone {
                refused: match cbor::req_bool(m, "ok", W)? {
                    true => None,
                    false => Some(cbor::opt_text(m, "why", W)?.unwrap_or_default()),
                },
            },
            t => Local::Unknown(t.to_owned()),
        })
    }
}

impl ArcApp {
    fn decode(v: &Value) -> Result<ArcApp> {
        let m = cbor::map(v, "local")?;
        Ok(ArcApp {
            id: cbor::req_text(m, "id", "local")?,
            version: req_u32(m, "v")?,
            hash: req_bytes(m, "h")?.try_into().map_err(|_| Error::Malformed("local"))?,
        })
    }
}

fn req_u32(m: &[(Value, Value)], k: &str) -> Result<u32> {
    u32::try_from(cbor::req_uint(m, k, "local")?).map_err(|_| Error::Malformed("local"))
}

fn req_bytes(m: &[(Value, Value)], k: &str) -> Result<Vec<u8>> {
    match cbor::get(m, k) {
        Some(Value::Bytes(b)) => Ok(b.clone()),
        _ => Err(Error::Malformed("local")),
    }
}

/// The ARC's settings (amendments 12), each optional: a `settings`
/// snapshot carries every key the ARC has, a `settings.set` only the keys to
/// change. Encoded in this order after `"t"`. Decoding ignores unknown keys
/// and drops a known key whose value has the wrong type or range, so one
/// bad value never loses the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// `auto` | `de` | `en`: the language spoken and heard; one per ARC,
    /// `auto` by default (`auto` = the language of each turn).
    pub lang: Option<String>,
    /// The selected voice's id (the list lives on the endpoints).
    pub voice: Option<String>,
    /// 0–100.
    pub brightness: Option<u8>,
    /// 0–100.
    pub sound: Option<u8>,
    pub haptics: Option<bool>,
    pub avatar: Option<String>,
    /// The looks this ARC can draw (#ARC-64), snapshot only: the ARC's own
    /// list, never set by the phone. Missing on older ARCs.
    pub avatars: Option<Vec<String>>,
}

/// The `lang` values.
pub const LANGS: [&str; 3] = ["auto", "de", "en"];

impl Settings {
    pub fn is_empty(&self) -> bool {
        *self == Settings::default()
    }

    /// `other`'s keys over these (a `settings.set` applied).
    pub fn merge(&mut self, other: &Settings) {
        macro_rules! take {
            ($($f:ident),*) => { $(if other.$f.is_some() { self.$f = other.$f.clone(); })* };
        }
        take!(lang, voice, brightness, sound, haptics, avatar, avatars);
    }

    fn encode_into(&self, m: &mut Vec<(Value, Value)>) -> Result<()> {
        for (k, v) in [("lang", &self.lang), ("voice", &self.voice)] {
            if let Some(v) = v {
                cbor::check_text(v)?;
                m.push(entry(k, text(v)));
            }
        }
        for (k, v) in [("brightness", self.brightness), ("sound", self.sound)] {
            if let Some(v) = v {
                if v > 100 {
                    return Err(Error::Malformed("settings range"));
                }
                m.push(entry(k, uint(v as u64)));
            }
        }
        if let Some(h) = self.haptics {
            m.push(entry("haptics", Value::Bool(h)));
        }
        if let Some(a) = &self.avatar {
            cbor::check_text(a)?;
            m.push(entry("avatar", text(a)));
        }
        if let Some(list) = &self.avatars {
            for a in list {
                cbor::check_text(a)?;
            }
            m.push(entry("avatars", Value::Array(list.iter().map(|a| text(a)).collect())));
        }
        Ok(())
    }

    fn decode(m: &[(Value, Value)]) -> Settings {
        let txt = |k: &str| match cbor::get(m, k) {
            Some(Value::Text(s)) if s.len() <= cbor::MAX_TEXT => Some(s.clone()),
            _ => None,
        };
        let pct = |k: &str| match cbor::get(m, k) {
            Some(Value::Integer(i)) => u8::try_from(*i).ok().filter(|v| *v <= 100),
            _ => None,
        };
        Settings {
            lang: txt("lang"),
            voice: txt("voice"),
            brightness: pct("brightness"),
            sound: pct("sound"),
            haptics: match cbor::get(m, "haptics") {
                Some(Value::Bool(b)) => Some(*b),
                _ => None,
            },
            avatar: txt("avatar"),
            // Only the texts of a list; anything else drops the key.
            avatars: match cbor::get(m, "avatars") {
                Some(Value::Array(list)) => Some(
                    list.iter()
                        .filter_map(|v| match v {
                            Value::Text(s) if s.len() <= cbor::MAX_TEXT => Some(s.clone()),
                            _ => None,
                        })
                        .collect(),
                ),
                _ => None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_refresh_input_is_optional_and_lenient() {
        let plain = Local::DisplayRefresh {
            input: None,
            screen: None,
            icons: None,
        }
        .encode()
        .unwrap();
        assert_eq!(plain, b"\xa1\x61t\x6fdisplay.refresh");
        for (input, want) in [(uint(1), Some(1)), (uint(u64::MAX), Some(u32::MAX)), (text("x"), None)] {
            let raw = cbor::to_bytes(&Value::Map(vec![
                entry("t", text("display.refresh")),
                entry("input", input),
            ]));
            assert_eq!(
                Local::decode(&raw).unwrap(),
                Local::DisplayRefresh {
                    input: want,
                    screen: None,
                    icons: None,
                }
            );
        }
    }

    /// Amendments 22: how many icons the ARC has, last on the wire; a value
    /// that is no number costs nothing else.
    #[test]
    fn display_refresh_icons() {
        let l = Local::DisplayRefresh {
            input: Some(1),
            screen: None,
            icons: Some(354),
        };
        let b = l.encode().unwrap();
        assert_eq!(b, b"\xa3\x61t\x6fdisplay.refresh\x65input\x01\x65icons\x19\x01\x62");
        assert_eq!(Local::decode(&b).unwrap(), l);
        for (icons, want) in [(uint(u64::MAX), Some(u16::MAX)), (text("x"), None)] {
            let raw = cbor::to_bytes(&Value::Map(vec![
                entry("t", text("display.refresh")),
                entry("input", uint(1)),
                entry("icons", icons),
            ]));
            assert_eq!(
                Local::decode(&raw).unwrap(),
                Local::DisplayRefresh {
                    input: Some(1),
                    screen: None,
                    icons: want,
                }
            );
        }
    }

    /// Amendments 17: the screen counts whole or not at all, and a bad one
    /// costs neither the message nor its `input`.
    #[test]
    fn display_refresh_screen_is_all_or_nothing() {
        let decode = |keys: Vec<(&str, Value)>| {
            let mut m = vec![entry("t", text("display.refresh")), entry("input", uint(1))];
            m.extend(keys.into_iter().map(|(k, v)| entry(k, v)));
            match Local::decode(&cbor::to_bytes(&Value::Map(m))).unwrap() {
                Local::DisplayRefresh {
                    input: Some(1), screen, ..
                } => screen,
                l => panic!("{l:?}"),
            }
        };
        let full =
            |w: u64, h: u64, round: bool| decode(vec![("w", uint(w)), ("h", uint(h)), ("round", Value::Bool(round))]);
        for (w, h, round) in [
            (466, 466, true),
            (368, 448, false),
            (128, 1024, false),
            (1024, 1024, true),
        ] {
            let s = Screen { w, h, round };
            assert_eq!(full(w as u64, h as u64, round), Some(s));
            let b = Local::DisplayRefresh {
                input: Some(1),
                screen: Some(s),
                icons: None,
            }
            .encode()
            .unwrap();
            // In the order t, input, w, h, round.
            let at = |k: &[u8]| b.windows(k.len()).position(|x| x == k).unwrap();
            assert!(at(b"\x65input") < at(b"\x61w") && at(b"\x61w") < at(b"\x61h") && at(b"\x61h") < at(b"\x65round"));
        }
        for (w, h, round) in [
            (368, 448, true),
            (127, 448, false),
            (368, 1025, false),
            (0, 0, true),
            (65_536 + 466, 466, false),
            (u64::MAX, 466, false),
        ] {
            assert_eq!(full(w, h, round), None, "{w} {h} {round}");
        }
        let (w, h, round) = (("w", uint(368)), ("h", uint(448)), ("round", Value::Bool(false)));
        assert_eq!(decode(vec![h.clone(), round.clone()]), None);
        assert_eq!(decode(vec![w.clone(), round.clone()]), None);
        assert_eq!(decode(vec![w.clone(), h.clone()]), None);
        for bad in [
            text("368"),
            Value::Float(368.0),
            Value::Integer((-368).into()),
            Value::Null,
        ] {
            assert_eq!(decode(vec![("w", bad), h.clone(), round.clone()]), None);
        }
        assert_eq!(decode(vec![w, h, ("round", uint(0))]), None);

        assert!(Local::DisplayRefresh {
            input: Some(1),
            screen: Some(Screen {
                w: 368,
                h: 448,
                round: true
            }),
            icons: None,
        }
        .encode()
        .is_err());
    }

    #[test]
    fn settings_round_trip_and_leniency() {
        let s = Settings {
            lang: Some("auto".into()),
            voice: Some("0123456789abcdef".into()),
            brightness: Some(80),
            sound: Some(60),
            haptics: Some(true),
            avatar: Some("kite".into()),
            avatars: Some(vec!["orb".into(), "clawd".into(), "moss".into()]),
        };
        let b = Local::Settings(s.clone()).encode().unwrap();
        assert_eq!(Local::decode(&b).unwrap(), Local::Settings(s.clone()));
        let set = Settings {
            lang: Some("de".into()),
            ..Default::default()
        };
        let b = Local::SettingsSet(set.clone()).encode().unwrap();
        assert_eq!(Local::decode(&b).unwrap(), Local::SettingsSet(set.clone()));
        let mut merged = s.clone();
        merged.merge(&set);
        assert_eq!(merged.lang.as_deref(), Some("de"));
        assert_eq!(merged.voice, s.voice);

        // Unknown keys and bad values are dropped, the rest kept.
        let raw = cbor::to_bytes(&Value::Map(vec![
            entry("t", text("settings.set")),
            entry("brightness", uint(150)),
            entry("sound", text("loud")),
            entry("haptics", Value::Bool(false)),
            entry("wallpaper", text("x")),
        ]));
        assert_eq!(
            Local::decode(&raw).unwrap(),
            Local::SettingsSet(Settings {
                haptics: Some(false),
                ..Default::default()
            })
        );
        assert!(Local::Settings(Settings {
            sound: Some(101),
            ..Default::default()
        })
        .encode()
        .is_err());
    }
}
