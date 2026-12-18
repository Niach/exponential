//! #EXP-2231 (`packages/domain-contract/fixtures/device-sandbox.json`, TS
//! reference `src/device-sandbox.ts`): the sandbox for shared team devices.
//! The pure rules the desktop's screens read (THE badge of a shared device,
//! the Sandbox group of Device settings, the allowed hosts, who may move the
//! switch), replayed below against the fixture's case lists.

use std::sync::LazyLock;

use serde::Deserialize;

use crate::rows::DeviceRow;

const FIXTURE_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/device-sandbox.json");

/// `copy.badge`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxBadgeCopy {
    pub sandboxed: String,
    pub full_access: String,
    pub unavailable: String,
}

/// `copy` (the strings the clients draw).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSandboxCopy {
    pub toggle: String,
    /// The doctor row's label (never the switch's).
    pub doctor_label: String,
    pub hosts: String,
    pub hosts_placeholder: String,
    pub host_invalid: String,
    pub badge: SandboxBadgeCopy,
    pub session_chip: String,
    pub off_title: String,
    pub off_body: String,
    pub off_confirm: String,
    pub share_title: String,
    pub share_body: String,
    pub share_confirm: String,
    /// The refusal of a teammate's start where the sandbox is unavailable
    /// (`{device}`): the daemon's start error too.
    pub unavailable: String,
    pub computer_use_off: String,
    /// A login without an access token, refused in the sandbox.
    pub no_token: String,
}

/// The fixture's constants the clients read.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSandboxSpec {
    pub doctor_key: String,
    pub max_hosts: usize,
    pub copy: DeviceSandboxCopy,
}

pub static DEVICE_SANDBOX: LazyLock<DeviceSandboxSpec> =
    LazyLock::new(|| serde_json::from_str(FIXTURE_JSON).expect("device-sandbox.json parses"));

/// The whole fixture (the specimens' captions are its case names).
pub static DEVICE_SANDBOX_FIXTURE: LazyLock<serde_json::Value> =
    LazyLock::new(|| serde_json::from_str(FIXTURE_JSON).expect("device-sandbox.json parses"));

/// THE badge of a shared device (`badgeCases`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SandboxBadge {
    Sandboxed,
    FullAccess,
    Unavailable,
}

impl SandboxBadge {
    /// The fixture's key (`expected`).
    pub fn key(self) -> &'static str {
        match self {
            Self::Sandboxed => "sandboxed",
            Self::FullAccess => "fullAccess",
            Self::Unavailable => "unavailable",
        }
    }

    /// `copy.badge.*`.
    pub fn label(self) -> &'static str {
        let copy = &DEVICE_SANDBOX.copy.badge;
        match self {
            Self::Sandboxed => &copy.sandboxed,
            Self::FullAccess => &copy.full_access,
            Self::Unavailable => &copy.unavailable,
        }
    }

    /// The tone: quiet when sandboxed, the warning tone else.
    pub fn warning(self) -> bool {
        self != Self::Sandboxed
    }
}

/// `sandboxedCases`: whether a session starting on a device runs in its sandbox.
pub fn is_sandboxed(sandbox: bool, tree_is_owner: bool) -> bool {
    sandbox && !tree_is_owner
}

/// `toggleCases`: who may move the switch to `sandbox`.
/// `caller` = `deviceOwner` | `teamOwner` | `member` | `agentKey`.
pub fn may_toggle_sandbox(caller: &str, sandbox: bool) -> bool {
    caller == "deviceOwner" || (caller == "teamOwner" && sandbox)
}

/// `availableCases`: Linux, once the daemon's probe reads ok.
pub fn sandbox_available(platform: Option<&str>, doctor: Option<&str>) -> bool {
    platform == Some("linux") && doctor == Some("ok")
}

/// The doctor item's state in a device's `doctor` report (`None` = none).
pub fn sandbox_doctor_state(doctor: Option<&serde_json::Value>) -> Option<String> {
    doctor?["items"]
        .as_array()?
        .iter()
        .find(|item| item["key"].as_str() == Some(DEVICE_SANDBOX.doctor_key.as_str()))
        .and_then(|item| item["state"].as_str())
        .map(str::to_string)
}

/// `badgeCases`: the badge of a device row (`None` = unshared, none).
pub fn sandbox_badge(shared: bool, sandbox: bool, available: bool) -> Option<SandboxBadge> {
    if !shared {
        return None;
    }
    Some(match (sandbox, available) {
        (false, _) => SandboxBadge::FullAccess,
        (true, true) => SandboxBadge::Sandboxed,
        (true, false) => SandboxBadge::Unavailable,
    })
}

/// THE badge of a synced row as `me` sees it: a row of another account is
/// shared by definition (the viewer sees it through a team).
pub fn device_badge(row: &DeviceRow, me: &str) -> Option<SandboxBadge> {
    let shared = row.is_shared() || row.user_id.as_deref().is_some_and(|owner| owner != me);
    let doctor = sandbox_doctor_state(row.doctor.as_ref());
    sandbox_badge(shared, row.sandbox, sandbox_available(row.platform.as_deref(), doctor.as_deref()))
}

/// `devices.setShared` adding a team asks first while nobody decided the
/// sandbox; `sandbox_decided_at` is server-only, so "never decided" is
/// approximated as: no team shared yet AND the sandbox off (web
/// `shareNeedsSandboxConfirm`).
pub fn share_needs_confirm(row: Option<&DeviceRow>, shared: bool) -> bool {
    shared && row.is_some_and(|row| row.shared_team_ids.is_empty() && !row.sandbox)
}

/// `copy.sessionChip` for `device`.
pub fn session_chip(device: &str) -> String {
    DEVICE_SANDBOX.copy.session_chip.replace("{device}", device)
}

/// `copy.shareTitle` for `team`.
pub fn share_title(team: &str) -> String {
    DEVICE_SANDBOX.copy.share_title.replace("{team}", team)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ip {
    V4([u8; 4]),
    V6([u16; 8]),
}

fn parse_ip(text: &str) -> Option<Ip> {
    let octets: Vec<&str> = text.split('.').collect();
    if octets.len() == 4 && octets.iter().all(|o| !o.is_empty() && o.len() <= 3 && o.bytes().all(|b| b.is_ascii_digit())) {
        let mut out = [0u8; 4];
        for (slot, octet) in out.iter_mut().zip(&octets) {
            *slot = octet.parse::<u16>().ok().filter(|v| *v <= 255)? as u8;
        }
        return Some(Ip::V4(out));
    }
    if !text.contains(':') || !text.bytes().all(|b| b.is_ascii_hexdigit() || b == b':') {
        return None;
    }
    let mut halves = text.split("::");
    let head = halves.next().unwrap_or_default();
    let tail = halves.next();
    if halves.next().is_some() {
        return None;
    }
    let part = |s: &str| -> Vec<String> { if s.is_empty() { Vec::new() } else { s.split(':').map(str::to_string).collect() } };
    let (left, right) = (part(head), tail.map(part).unwrap_or_default());
    let groups: Vec<String> = match tail {
        None if left.len() == 8 => left,
        None => return None,
        Some(_) => {
            let fill = 8usize.checked_sub(left.len() + right.len())?;
            left.into_iter().chain(std::iter::repeat_n("0".to_string(), fill)).chain(right).collect()
        }
    };
    if groups.len() != 8 || groups.iter().any(|g| g.is_empty() || g.len() > 4) {
        return None;
    }
    let mut out = [0u16; 8];
    for (slot, group) in out.iter_mut().zip(&groups) {
        *slot = u16::from_str_radix(group, 16).ok()?;
    }
    Some(Ip::V6(out))
}

/// An address the owner may never open to the sandbox: loopback,
/// unspecified, link-local / metadata, the tailnet (100.64.0.0/10),
/// multicast.
fn forbidden(ip: Ip) -> bool {
    match ip {
        Ip::V4([a, b, ..]) => a == 0 || a == 127 || (a == 169 && b == 254) || (a == 100 && (64..128).contains(&b)) || a >= 224,
        Ip::V6(s) => {
            if s[..7].iter().all(|g| *g == 0) && (s[7] == 0 || s[7] == 1) {
                return true;
            }
            if s[..5].iter().all(|g| *g == 0) && s[5] == 0xffff {
                return forbidden(Ip::V4([(s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8]));
            }
            (s[0] & 0xffc0) == 0xfe80 || (s[0] & 0xff00) == 0xff00 || s[0] == 0xfd7a
        }
    }
}

/// `hostCases`: one `sandbox_hosts` entry, `host:port` (IPv6 in brackets),
/// normalised, or `None` when it is refused.
pub fn valid_host(entry: &str) -> Option<String> {
    let text = entry.trim().to_lowercase();
    let at = text.rfind(':')?;
    let (host_part, port) = (&text[..at], &text[at + 1..]);
    if port.is_empty() || port.len() > 5 || !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port: u32 = port.parse().ok()?;
    if !(1..=65535).contains(&port) {
        return None;
    }
    let bracketed = host_part.starts_with('[');
    let host = if bracketed {
        let inner = host_part.strip_prefix('[')?.strip_suffix(']')?;
        if inner.is_empty() || !inner.bytes().all(|b| b.is_ascii_hexdigit() || b == b':') {
            return None;
        }
        inner
    } else {
        if host_part.is_empty() || !host_part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-') {
            return None;
        }
        host_part
    };
    let ip = parse_ip(host);
    if bracketed && !matches!(ip, Some(Ip::V6(_))) {
        return None;
    }
    if let Some(ip) = ip {
        return (!forbidden(ip)).then_some(text);
    }
    if host == "localhost" || host.ends_with(".localhost") || host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return None;
    }
    Some(text)
}

/// `copy.unavailable` for `device`.
pub fn unavailable(device: &str) -> String {
    DEVICE_SANDBOX.copy.unavailable.replace("{device}", device)
}

/// `startCases`: what a start on a device does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxStart {
    Sandboxed,
    Refused,
    Full,
}

impl SandboxStart {
    pub fn key(self) -> &'static str {
        match self {
            Self::Sandboxed => "sandboxed",
            Self::Refused => "refused",
            Self::Full => "full",
        }
    }
}

pub fn sandbox_start(sandbox: bool, tree_is_owner: bool, available: bool) -> SandboxStart {
    match (is_sandboxed(sandbox, tree_is_owner), available) {
        (false, _) => SandboxStart::Full,
        (true, true) => SandboxStart::Sandboxed,
        (true, false) => SandboxStart::Refused,
    }
}

fn ip_of(ip: std::net::IpAddr) -> Ip {
    match ip {
        std::net::IpAddr::V4(v4) => Ip::V4(v4.octets()),
        std::net::IpAddr::V6(v6) => Ip::V6(v6.segments()),
    }
}

/// `addressCases` (TS `hostAllowed`): whether a connection from inside the
/// sandbox to `ip:port` is one the owner allowed: an entry's address or a
/// name it resolved to at launch (`resolved`), never a forbidden address.
pub fn host_allowed(
    ip: std::net::IpAddr,
    port: u16,
    hosts: &[String],
    resolved: &std::collections::HashMap<String, Vec<std::net::IpAddr>>,
) -> bool {
    if forbidden(ip_of(ip)) {
        return false;
    }
    hosts.iter().any(|entry| {
        let Some(valid) = valid_host(entry) else { return false };
        let Some(at) = valid.rfind(':') else { return false };
        if valid[at + 1..].parse::<u16>().ok() != Some(port) {
            return false;
        }
        let host = valid[..at].trim_start_matches('[').trim_end_matches(']');
        parse_ip(host).is_some_and(|parsed| parsed == ip_of(ip)) || resolved.get(host).is_some_and(|ips| ips.contains(&ip))
    })
}

/// The allowed hosts as stored: each through [`valid_host`], duplicates
/// dropped, at most `maxHosts`; `true` = an entry was refused (shown
/// inline, never sent; web `sandboxHostsFrom`).
pub fn sandbox_hosts_from(entries: &[String]) -> (Vec<String>, bool) {
    let mut hosts: Vec<String> = Vec::new();
    let mut refused = false;
    for entry in entries {
        match valid_host(entry) {
            None => refused = true,
            Some(host) if !hosts.contains(&host) && hosts.len() < DEVICE_SANDBOX.max_hosts => hosts.push(host),
            Some(_) => {}
        }
    }
    (hosts, refused)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> serde_json::Value {
        serde_json::from_str(FIXTURE_JSON).unwrap()
    }

    #[test]
    fn the_copy_parses() {
        assert_eq!(DEVICE_SANDBOX.copy.toggle, "Sandbox");
        assert_eq!(DEVICE_SANDBOX.copy.doctor_label, "Sandbox support");
        assert_eq!(SandboxBadge::FullAccess.label(), "Not sandboxed");
        assert_eq!(session_chip("mint"), "Sandboxed on mint");
        assert_eq!(share_title("Acme"), "Share with Acme?");
    }

    #[test]
    fn sandboxed_cases() {
        for case in fixture()["sandboxedCases"].as_array().unwrap() {
            let got = is_sandboxed(case["sandbox"].as_bool().unwrap(), case["treeIsOwner"].as_bool().unwrap());
            assert_eq!(got, case["expected"].as_bool().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn toggle_cases() {
        for case in fixture()["toggleCases"].as_array().unwrap() {
            let got = may_toggle_sandbox(case["caller"].as_str().unwrap(), case["sandbox"].as_bool().unwrap());
            assert_eq!(got, case["expected"].as_bool().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn available_cases() {
        for case in fixture()["availableCases"].as_array().unwrap() {
            let got = sandbox_available(case["platform"].as_str(), case["doctor"].as_str());
            assert_eq!(got, case["expected"].as_bool().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn badge_cases() {
        for case in fixture()["badgeCases"].as_array().unwrap() {
            let got = sandbox_badge(case["shared"].as_bool().unwrap(), case["sandbox"].as_bool().unwrap(), case["available"].as_bool().unwrap());
            assert_eq!(got.map(SandboxBadge::key), case["expected"].as_str(), "{}", case["name"]);
            let tone = got.map(|badge| if badge.warning() { "warning" } else { "neutral" });
            assert_eq!(tone, case["tone"].as_str(), "{}", case["name"]);
        }
    }

    #[test]
    fn host_cases() {
        for case in fixture()["hostCases"].as_array().unwrap() {
            let host = case["host"].as_str().unwrap();
            let got = valid_host(host);
            assert_eq!(got.is_some(), case["expected"].as_bool().unwrap(), "{}", case["name"]);
            if let Some(stored) = case["stored"].as_str() {
                assert_eq!(got.as_deref(), Some(stored), "{}", case["name"]);
            }
        }
    }

    #[test]
    fn address_cases() {
        for case in fixture()["addressCases"].as_array().unwrap() {
            let hosts: Vec<String> = case["hosts"].as_array().unwrap().iter().map(|h| h.as_str().unwrap().to_string()).collect();
            let resolved = case["resolved"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(name, ips)| (name.clone(), ips.as_array().unwrap().iter().map(|ip| ip.as_str().unwrap().parse().unwrap()).collect()))
                .collect();
            let ip = case["ip"].as_str().unwrap().parse().unwrap();
            let got = host_allowed(ip, case["port"].as_u64().unwrap() as u16, &hosts, &resolved);
            assert_eq!(got, case["expected"].as_bool().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn start_cases() {
        for case in fixture()["startCases"].as_array().unwrap() {
            let got = sandbox_start(case["sandbox"].as_bool().unwrap(), case["treeIsOwner"].as_bool().unwrap(), case["available"].as_bool().unwrap());
            assert_eq!(got.key(), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
        assert_eq!(unavailable("mint"), "mint can't sandbox teammates' sessions. Its owner can allow full access.");
    }

    #[test]
    fn hosts_are_stored_normalised_and_deduplicated() {
        let entries = ["NAS.Home:443", "nas.home:443", "127.0.0.1:22", "registry.lan:5000"].map(String::from);
        assert_eq!(sandbox_hosts_from(&entries), (vec!["nas.home:443".to_string(), "registry.lan:5000".to_string()], true));
    }

    #[test]
    fn a_row_reads_its_badge() {
        let row = |value: serde_json::Value| -> DeviceRow { serde_json::from_value(value).unwrap() };
        let doctor = serde_json::json!({"items": [{"key": "sandbox", "state": "ok"}]});
        let mine = row(serde_json::json!({"id": "d", "user_id": "me", "platform": "linux", "doctor": doctor, "sandbox": true, "shared_team_ids": "{t1}"}));
        assert_eq!(device_badge(&mine, "me"), Some(SandboxBadge::Sandboxed));
        assert_eq!(device_badge(&mine, "mira"), Some(SandboxBadge::Sandboxed));
        let private = row(serde_json::json!({"id": "d", "user_id": "me", "sandbox": true}));
        assert_eq!(device_badge(&private, "me"), None);
        let mac = row(serde_json::json!({"id": "d", "user_id": "mira", "platform": "macos", "sandbox": true}));
        assert_eq!(device_badge(&mac, "me"), Some(SandboxBadge::Unavailable));
        let off = row(serde_json::json!({"id": "d", "user_id": "mira", "sandbox": "false", "sandbox_hosts": "{a.lan:1}"}));
        assert_eq!(device_badge(&off, "me"), Some(SandboxBadge::FullAccess));
        assert_eq!(off.sandbox_hosts, vec!["a.lan:1"]);
        assert!(!share_needs_confirm(Some(&private), true));
        assert!(share_needs_confirm(Some(&row(serde_json::json!({"id": "d"}))), true));
        assert!(!share_needs_confirm(Some(&mine), true));
    }
}
