//! #EXP-2231 (`packages/domain-contract/fixtures/device-sandbox.json`, TS
//! reference `src/device-sandbox.ts`): the sandbox for shared team devices.
//! The pure rules the launcher (who runs sandboxed, what a sandboxed session
//! may reach) and the screens (the badge, the toggle) share, replayed below
//! against every case list of the fixture.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::LazyLock;

use serde::Deserialize;

const FIXTURE_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/device-sandbox.json");

/// `copy.badge`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxBadgeCopy {
    pub sandboxed: String,
    pub full_access: String,
    pub unavailable: String,
}

/// `copy`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSandboxCopy {
    pub toggle: String,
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
    pub unavailable: String,
    pub computer_use_off: String,
    pub no_token: String,
    pub rollout_title: String,
    pub rollout_body: String,
}

/// The fixture's constants the clients read.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSandboxSpec {
    pub doctor_key: String,
    pub doctor_group: String,
    pub max_hosts: usize,
    /// Dirs under the owner's HOME a sandboxed session reads (bin dirs only).
    pub toolchains: Vec<String>,
    pub copy: DeviceSandboxCopy,
}

pub static DEVICE_SANDBOX: LazyLock<DeviceSandboxSpec> =
    LazyLock::new(|| serde_json::from_str(FIXTURE_JSON).expect("device-sandbox.json parses"));

/// `copy.unavailable` for a device.
pub fn unavailable_message(device: &str) -> String {
    DEVICE_SANDBOX.copy.unavailable.replace("{device}", device)
}

/// `copy.sessionChip` for a device.
pub fn session_chip(device: &str) -> String {
    DEVICE_SANDBOX.copy.session_chip.replace("{device}", device)
}

/// `sandboxedCases`: whether a session starting on a device runs in its
/// sandbox.
pub fn is_sandboxed(sandbox: bool, tree_is_owner: bool) -> bool {
    sandbox && !tree_is_owner
}

/// THE DAEMON's own decision from the synced rows: the session's stored
/// flag, or the device's sandbox for a tree that is not its owner's. An
/// unknown owner or tree user counts as a teammate's (fails closed).
pub fn runs_sandboxed(session_sandboxed: bool, device_sandbox: bool, root_user_id: Option<&str>, device_owner_id: Option<&str>) -> bool {
    let tree_is_owner = matches!((root_user_id, device_owner_id), (Some(root), Some(owner)) if !root.is_empty() && root == owner);
    session_sandboxed || is_sandboxed(device_sandbox, tree_is_owner)
}

/// `firstShareCases`: `devices.setShared`, the sandbox after a share change.
pub fn after_share(decided: bool, sandbox: bool, adds: bool) -> (bool, bool) {
    if !adds || decided {
        return (sandbox, decided);
    }
    (true, true)
}

/// `toggleCases`: who may move it to `sandbox`. `caller` = `deviceOwner` |
/// `teamOwner` | `member` | `agentKey`.
pub fn may_toggle_sandbox(caller: &str, sandbox: bool) -> bool {
    match caller {
        "deviceOwner" => true,
        "teamOwner" => sandbox,
        _ => false,
    }
}

/// `availableCases`: Linux, once the daemon's probe reads ok.
pub fn sandbox_available(platform: Option<&str>, doctor: Option<&str>) -> bool {
    platform == Some("linux") && doctor == Some("ok")
}

/// The doctor item's state in a device's `doctor` report (None = none).
pub fn sandbox_doctor_state(doctor: Option<&serde_json::Value>) -> Option<String> {
    doctor?
        .get("items")?
        .as_array()?
        .iter()
        .find(|item| item.get("key").and_then(|key| key.as_str()) == Some(DEVICE_SANDBOX.doctor_key.as_str()))?
        .get("state")?
        .as_str()
        .map(str::to_string)
}

/// What a start on a device does (`startCases`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxStart {
    Sandboxed,
    Full,
    Refused,
}

impl SandboxStart {
    pub fn id(self) -> &'static str {
        match self {
            SandboxStart::Sandboxed => "sandboxed",
            SandboxStart::Full => "full",
            SandboxStart::Refused => "refused",
        }
    }
}

pub fn sandbox_start(sandbox: bool, tree_is_owner: bool, available: bool) -> SandboxStart {
    if !is_sandboxed(sandbox, tree_is_owner) {
        return SandboxStart::Full;
    }
    if available { SandboxStart::Sandboxed } else { SandboxStart::Refused }
}

/// `computerUseCases`: a sandboxed session never gets computer use.
pub fn sandbox_computer_use(sandboxed: bool, asked: bool) -> bool {
    !sandboxed && asked
}

/// THE badge of a device row (`badgeCases`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxBadge {
    Sandboxed,
    FullAccess,
    Unavailable,
}

impl SandboxBadge {
    pub fn id(self) -> &'static str {
        match self {
            SandboxBadge::Sandboxed => "sandboxed",
            SandboxBadge::FullAccess => "fullAccess",
            SandboxBadge::Unavailable => "unavailable",
        }
    }

    /// The Badge's tone: `neutral` | `warning`.
    pub fn tone(self) -> &'static str {
        match self {
            SandboxBadge::Sandboxed => "neutral",
            SandboxBadge::FullAccess | SandboxBadge::Unavailable => "warning",
        }
    }

    pub fn label(self) -> &'static str {
        let copy = &DEVICE_SANDBOX.copy.badge;
        match self {
            SandboxBadge::Sandboxed => &copy.sandboxed,
            SandboxBadge::FullAccess => &copy.full_access,
            SandboxBadge::Unavailable => &copy.unavailable,
        }
    }
}

pub fn sandbox_badge(shared: bool, sandbox: bool, available: bool) -> Option<SandboxBadge> {
    if !shared {
        return None;
    }
    if !sandbox {
        return Some(SandboxBadge::FullAccess);
    }
    Some(if available { SandboxBadge::Sandboxed } else { SandboxBadge::Unavailable })
}

/// An address the owner may never open to the sandbox: loopback,
/// unspecified, link-local / metadata, the tailnet (100.64.0.0/10, and
/// Tailscale's fd7a::/16), multicast.
pub fn forbidden(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => forbidden_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return forbidden_v4(v4);
            }
            let s = v6.segments();
            v6.is_unspecified() || v6.is_loopback() || (s[0] & 0xffc0) == 0xfe80 || (s[0] & 0xff00) == 0xff00 || s[0] == 0xfd7a
        }
    }
}

fn forbidden_v4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 0 || a == 127 || (a == 169 && b == 254) || (a == 100 && (64..128).contains(&b)) || a >= 224
}

/// `hostCases`: one `sandbox_hosts` entry, `host:port` (IPv6 in brackets),
/// normalised (lowercased), or None when it is refused.
pub fn valid_host(entry: &str) -> Option<String> {
    let text = entry.trim().to_ascii_lowercase();
    let (host, port) = text.rsplit_once(':')?;
    if port.is_empty() || port.len() > 5 || !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port: u32 = port.parse().ok()?;
    if !(1..=65535).contains(&port) {
        return None;
    }
    if let Some(inner) = host.strip_prefix('[') {
        let inner = inner.strip_suffix(']')?;
        if inner.is_empty() || !inner.bytes().all(|b| b.is_ascii_hexdigit() || b == b':') {
            return None;
        }
        let ip: Ipv6Addr = inner.parse().ok()?;
        return (!forbidden(IpAddr::V6(ip))).then_some(text);
    }
    if host.is_empty() || !host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-') {
        return None;
    }
    if let Some(ip) = parse_v4(host) {
        return (!forbidden(IpAddr::V4(ip))).then_some(text);
    }
    if host == "localhost" || host.ends_with(".localhost") || host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return None;
    }
    Some(text)
}

/// A dotted quad as the TS reference reads one (no leading-zero rules).
fn parse_v4(text: &str) -> Option<Ipv4Addr> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() != 4 || parts.iter().any(|part| part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let octets: Vec<u8> = parts.iter().map(|part| part.parse::<u16>().ok().filter(|n| *n <= 255).map(|n| n as u8)).collect::<Option<_>>()?;
    Some(Ipv4Addr::new(octets[0], octets[1], octets[2], octets[3]))
}

fn parse_ip(text: &str) -> Option<IpAddr> {
    parse_v4(text).map(IpAddr::V4).or_else(|| text.parse::<Ipv6Addr>().ok().map(IpAddr::V6))
}

/// An entry's host (brackets off) and port; None for an invalid entry.
pub fn host_port(entry: &str) -> Option<(String, u16)> {
    let valid = valid_host(entry)?;
    let (host, port) = valid.rsplit_once(':')?;
    Some((host.trim_start_matches('[').trim_end_matches(']').to_string(), port.parse().ok()?))
}

/// `addressCases`: whether a connection from inside the sandbox to
/// `ip:port` is one the owner allowed: an entry's address or a name it
/// resolved to at launch, never a forbidden address.
pub fn host_allowed(ip: &str, port: u16, hosts: &[String], resolved: &BTreeMap<String, Vec<String>>) -> bool {
    let Some(parsed) = parse_ip(ip) else { return false };
    if forbidden(parsed) {
        return false;
    }
    hosts.iter().filter_map(|entry| host_port(entry)).any(|(host, at)| {
        at == port && (parse_ip(&host) == Some(parsed) || resolved.get(&host).is_some_and(|ips| ips.iter().any(|one| parse_ip(one) == Some(parsed))))
    })
}

/// [`host_allowed`] for addresses already parsed (the launcher's resolved
/// allowlist).
pub fn address_allowed(ip: IpAddr, port: u16, allowed: &[(IpAddr, u16)]) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    };
    !forbidden(ip) && allowed.contains(&(ip, port))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(FIXTURE_JSON).unwrap()
    }

    fn cases(name: &str) -> Vec<Value> {
        let list = fixture()[name].as_array().unwrap_or_else(|| panic!("{name}")).clone();
        assert!(!list.is_empty(), "{name} is empty");
        list
    }

    fn b(case: &Value, key: &str) -> bool {
        case[key].as_bool().unwrap_or_else(|| panic!("{key} in {case}"))
    }

    #[test]
    fn the_spec_parses() {
        assert_eq!(DEVICE_SANDBOX.doctor_key, "sandbox");
        assert_eq!(DEVICE_SANDBOX.doctor_group, "storage");
        assert_eq!(DEVICE_SANDBOX.copy.toggle, "Sandbox");
        assert!(DEVICE_SANDBOX.toolchains.iter().all(|dir| dir != ".cargo"));
        assert_eq!(unavailable_message("nas"), "nas can't sandbox teammates' sessions. Its owner can allow full access.");
        assert_eq!(session_chip("nas"), "Sandboxed on nas");
    }

    #[test]
    fn sandboxed_cases() {
        for case in cases("sandboxedCases") {
            assert_eq!(is_sandboxed(b(&case, "sandbox"), b(&case, "treeIsOwner")), b(&case, "expected"), "{}", case["name"]);
            // The daemon's own decision agrees on an unflagged row.
            let root = if b(&case, "treeIsOwner") { "owner" } else { "mate" };
            assert_eq!(runs_sandboxed(false, b(&case, "sandbox"), Some(root), Some("owner")), b(&case, "expected"), "{}", case["name"]);
        }
        // The stored flag is kept for the session's life; unknown = a teammate's.
        assert!(runs_sandboxed(true, false, Some("owner"), Some("owner")));
        assert!(runs_sandboxed(false, true, None, Some("owner")));
        assert!(runs_sandboxed(false, true, Some("owner"), None));
    }

    #[test]
    fn first_share_cases() {
        for case in cases("firstShareCases") {
            let (sandbox, decided) = after_share(b(&case, "decided"), b(&case, "sandbox"), b(&case, "adds"));
            let expected = &case["expected"];
            assert_eq!((sandbox, decided), (b(expected, "sandbox"), b(expected, "decided")), "{}", case["name"]);
        }
    }

    #[test]
    fn toggle_cases() {
        for case in cases("toggleCases") {
            assert_eq!(may_toggle_sandbox(case["caller"].as_str().unwrap(), b(&case, "sandbox")), b(&case, "expected"), "{}", case["name"]);
        }
    }

    #[test]
    fn host_cases() {
        for case in cases("hostCases") {
            let got = valid_host(case["host"].as_str().unwrap());
            assert_eq!(got.is_some(), b(&case, "expected"), "{}", case["name"]);
            if let Some(stored) = case["stored"].as_str() {
                assert_eq!(got.as_deref(), Some(stored), "{}", case["name"]);
            }
        }
    }

    #[test]
    fn address_cases() {
        for case in cases("addressCases") {
            let hosts: Vec<String> = case["hosts"].as_array().unwrap().iter().map(|h| h.as_str().unwrap().to_string()).collect();
            let resolved: BTreeMap<String, Vec<String>> = case["resolved"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(name, ips)| (name.clone(), ips.as_array().unwrap().iter().map(|ip| ip.as_str().unwrap().to_string()).collect()))
                .collect();
            let ip = case["ip"].as_str().unwrap();
            let port = case["port"].as_u64().unwrap() as u16;
            assert_eq!(host_allowed(ip, port, &hosts, &resolved), b(&case, "expected"), "{}", case["name"]);
        }
    }

    #[test]
    fn available_cases() {
        for case in cases("availableCases") {
            assert_eq!(sandbox_available(case["platform"].as_str(), case["doctor"].as_str()), b(&case, "expected"), "{}", case["name"]);
        }
        let doctor = serde_json::json!({"items": [{"key": "member_space", "state": "missing"}, {"key": "sandbox", "state": "ok"}]});
        assert_eq!(sandbox_doctor_state(Some(&doctor)).as_deref(), Some("ok"));
        assert_eq!(sandbox_doctor_state(None), None);
    }

    #[test]
    fn start_cases() {
        for case in cases("startCases") {
            let got = sandbox_start(b(&case, "sandbox"), b(&case, "treeIsOwner"), b(&case, "available"));
            assert_eq!(got.id(), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn computer_use_cases() {
        for case in cases("computerUseCases") {
            assert_eq!(sandbox_computer_use(b(&case, "sandboxed"), b(&case, "asked")), b(&case, "expected"), "{}", case["name"]);
        }
    }

    #[test]
    fn badge_cases() {
        for case in cases("badgeCases") {
            let got = sandbox_badge(b(&case, "shared"), b(&case, "sandbox"), b(&case, "available"));
            assert_eq!(got.map(SandboxBadge::id), case["expected"].as_str(), "{}", case["name"]);
            assert_eq!(got.map(SandboxBadge::tone), case["tone"].as_str(), "{}", case["name"]);
        }
        assert_eq!(SandboxBadge::Unavailable.label(), "Sandbox unavailable");
    }

    /// Every case list of the fixture is replayed above.
    #[test]
    fn every_case_list_is_replayed() {
        let replayed = [
            "sandboxedCases", "firstShareCases", "toggleCases", "hostCases", "addressCases", "availableCases", "startCases",
            "computerUseCases", "badgeCases",
        ];
        for (key, _) in fixture().as_object().unwrap().iter().filter(|(key, _)| key.ends_with("Cases")) {
            assert!(replayed.contains(&key.as_str()), "{key} has no replay");
        }
    }
}
