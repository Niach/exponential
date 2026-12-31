//! #EDE-293: the device applet (`applet-device.express`): this machine's
//! connection to Exponential as the server sees it, and Reconnect.
//!
//! - Online is the server's truth, the rule every client reads: the own
//!   device row's `last_seen_at` within `contract.device.onlineWindowSeconds`
//!   ([`domain::contract::DEVICE_ONLINE_WINDOW_MS`]). The row comes off the
//!   holder's store (#EDE-238, the `devices` shape it syncs); the shell syncs
//!   nothing. A holder whose sync or beat stopped leaves the row's stamp to
//!   age, so the applet turns Offline on its own.
//! - The own device is the computer's daemon (#AOS-1: `cli-device-id` of the
//!   data dir, the id its device loop beats with; the holder is no device).
//! - Reconnect is a holder command over the session bus
//!   ([`api::holder::Command::Reconnect`]): the holder's offline watchdog
//!   reconnects now (`ui::connection_watchdog::reconnect_now`).

use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

/// The popup document (taskbar `applet_device`).
pub const POPUP: &str = "applet-device";

/// How long the button shows the reconnect as pending without the row
/// turning Online.
pub const PENDING_FOR: Duration = Duration::from_secs(15);

/// What the applet draws.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Device {
    /// A signed-in account whose store holds this device's row.
    pub known: bool,
    pub label: String,
    /// `last_seen_at` as epoch ms.
    pub last_seen_ms: Option<i64>,
    /// #EXP-2873: its sign-in was ended: offline.
    pub signed_out: bool,
}

impl Device {
    /// The server's rule: a beat within the online window (a stamp ahead of
    /// this clock reads online; none reads offline).
    pub fn online(&self, now_ms: i64) -> bool {
        !self.signed_out && self.last_seen_ms.is_some_and(|seen| now_ms - seen < domain::contract::DEVICE_ONLINE_WINDOW_MS)
    }
}

/// The own row among the store's `devices` rows (`device_id` = the
/// holder's install id).
pub fn from_rows(rows: &[Map<String, Value>], device_id: &str) -> Device {
    let Some(row) = rows.iter().find(|row| row.get("device_id").and_then(Value::as_str) == Some(device_id)) else {
        return Device::default();
    };
    let label = row.get("label").and_then(Value::as_str).unwrap_or_default().to_string();
    let last_seen_ms = row.get("last_seen_at").and_then(Value::as_str).and_then(parse_ms);
    let signed_out = row.get("signed_out").is_some_and(|out| out.as_bool() == Some(true) || matches!(out.as_str(), Some("t" | "true")));
    Device { known: true, label, last_seen_ms, signed_out }
}

/// A Postgres or RFC 3339 timestamp (`2026-12-15 01:11:08.123+00`) as epoch ms.
fn parse_ms(stamp: &str) -> Option<i64> {
    let t = stamp.trim().replacen(' ', "T", 1);
    [t.clone(), format!("{t}:00"), format!("{t}Z")]
        .iter()
        .find_map(|candidate| chrono::DateTime::parse_from_rfc3339(candidate).ok())
        .map(|at| at.timestamp_millis())
}

/// The own device in the account's store (`None`: no store yet).
pub fn read(store: &sync::store::ShapeStore, device_id: &str) -> Option<Device> {
    let spec = sync::shapes::shape_by_name("devices")?;
    let rows = store.read_all(spec).ok()?;
    Some(from_rows(&rows, device_id))
}

/// `/device`: the applet's and its taskbar button's data (`pending` = a Reconnect not answered by an
/// Online row yet; `arc` = an ARC is paired here).
pub fn feed(device: &Device, now_ms: i64, pending: bool, arc: bool) -> Value {
    let online = device.online(now_ms);
    let seen = match (online, device.last_seen_ms) {
        (false, Some(seen)) => domain::coding_readiness::ago(now_ms, seen),
        _ => String::new(),
    };
    json!({
        // The taskbar's button shows once the device is known, and without
        // an account for a paired ARC: its row alone then (#EXP-2939).
        "show": device.known || arc,
        "known": device.known,
        "tooltip": if !device.known { "ARC" } else if online { "Online" } else { "Offline" },
        "label": if device.label.is_empty() { "This device" } else { device.label.as_str() },
        "online": online,
        "status": if online { "Online" } else { "Offline" },
        "seen": seen,
        "icon": icon(device, now_ms),
        "pending": pending && !online,
    })
}

fn icon(device: &Device, now_ms: i64) -> &'static str {
    if !device.known || device.online(now_ms) {
        "ui-device"
    } else {
        "ui-device-offline"
    }
}

/// Whether an ARC is paired with this computer (the daemon's
/// `backends.json`), read again only when that file changed.
#[derive(Debug, Default)]
pub struct Arc {
    read: Option<std::time::SystemTime>,
    paired: bool,
}

impl Arc {
    pub fn look(&mut self, data_dir: &std::path::Path) -> bool {
        let file = data_dir.join("backends.json");
        let changed = std::fs::metadata(&file).and_then(|meta| meta.modified()).ok();
        if changed != self.read {
            self.read = changed;
            let registry: Value = std::fs::read(&file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
            self.paired = registry["backends"].as_array().is_some_and(|backends| backends.iter().any(|entry| entry["kind"] == "arc"));
        }
        self.paired
    }
}

/// A press of the applet (`ede_device {action, id?, on?}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    Reconnect,
    /// #EXP-2939: the switch of the row `id`.
    Switch { id: String, on: bool },
}

pub fn press(args: &Value) -> Option<Press> {
    match args.get("action").and_then(Value::as_str) {
        Some("reconnect") => Some(Press::Reconnect),
        Some("switch") => Some(Press::Switch { id: args["id"].as_str()?.to_string(), on: args["on"].as_bool()? }),
        _ => None,
    }
}

/// The pending Reconnect: since when, until the row reads Online or
/// [`PENDING_FOR`] passed.
#[derive(Debug, Default)]
pub struct Pending(Option<Instant>);

impl Pending {
    pub fn start(&mut self, now: Instant) {
        self.0 = Some(now);
    }

    /// Whether it is still pending; an Online device or the end of
    /// [`PENDING_FOR`] ends it.
    pub fn look(&mut self, now: Instant, online: bool) -> bool {
        if online || self.0.is_some_and(|at| now.duration_since(at) >= PENDING_FOR) {
            self.0 = None;
        }
        self.0.is_some()
    }
}

/// Asks the holder to reconnect, off the main loop; `done` gets whether a
/// holder took it.
pub fn reconnect(done: impl FnOnce(bool) + Send + 'static) {
    let spawned = std::thread::Builder::new().name("ede-shell-reconnect".into()).spawn(move || {
        let taken = crate::accounts::holder_command(api::holder::Command::Reconnect);
        tracing::info!(taken, "device: reconnect asked");
        done(taken);
    });
    if let Err(e) = spawned {
        tracing::warn!("device: reconnect: {e}");
    }
}

/// `EDE_SHELL_DEMO_DEVICE=offline` (the goldens): the demo's device four
/// minutes past its last beat; otherwise online.
pub fn demo(now_ms: i64) -> Device {
    let offline = std::env::var("EDE_SHELL_DEMO_DEVICE").is_ok_and(|v| v == "offline");
    let seen = if offline { now_ms - 4 * 60_000 } else { now_ms - 10_000 };
    // The one without an account.
    if crate::computer_rows::demo_arc_only() {
        return Device::default();
    }
    Device { known: true, label: "mint".into(), last_seen_ms: Some(seen), signed_out: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_765_760_000_000;

    fn row(device_id: &str, label: &str, seen: Option<&str>) -> Map<String, Value> {
        let mut row = json!({"id": format!("row-{device_id}"), "device_id": device_id, "label": label}).as_object().unwrap().clone();
        if let Some(seen) = seen {
            row.insert("last_seen_at".into(), json!(seen));
        }
        row
    }

    fn stamp(ms: i64) -> String {
        chrono::DateTime::from_timestamp_millis(ms).unwrap().format("%Y-%m-%d %H:%M:%S%.3f+00").to_string()
    }

    #[test]
    fn online_is_the_servers_window_on_the_own_row() {
        let window = domain::contract::DEVICE_ONLINE_WINDOW_MS;
        let rows = vec![
            row("other", "server", Some(&stamp(NOW))),
            row("mine", "mint", Some(&stamp(NOW - window + 1_000))),
        ];
        let device = from_rows(&rows, "mine");
        assert_eq!(device.label, "mint");
        assert!(device.known && device.online(NOW), "a beat within the window");
        assert!(!device.online(NOW + 2_000), "the stamp aged past the window: offline with no new row");
        assert!(!from_rows(&rows, "missing").known, "no own row: the applet is hidden");
        assert!(!from_rows(&[row("mine", "mint", None)], "mine").online(NOW), "never seen: offline");
        assert!(from_rows(&[row("mine", "mint", Some(&stamp(NOW + 5_000)))], "mine").online(NOW), "a stamp ahead of this clock reads online");
        let mut ended = row("mine", "mint", Some(&stamp(NOW)));
        ended.insert("signed_out".into(), json!("true"));
        assert!(!from_rows(&[ended], "mine").online(NOW), "signed out: offline");
    }

    #[test]
    fn both_timestamp_forms_parse() {
        assert_eq!(parse_ms("1970-01-01 00:00:01+00"), Some(1_000));
        assert_eq!(parse_ms("1970-01-01T00:00:01.500Z"), Some(1_500));
        assert_eq!(parse_ms("1970-01-01 01:00:00+01:00"), Some(0));
        assert_eq!(parse_ms("not a time"), None);
    }

    #[test]
    fn the_feed_says_offline_with_its_age_and_the_icon_follows() {
        let device = Device { known: true, label: "mint".into(), last_seen_ms: Some(NOW - 4 * 60_000), signed_out: false };
        let feed = feed(&device, NOW, true, false);
        assert_eq!((feed["status"].as_str(), feed["seen"].as_str(), feed["icon"].as_str()), (Some("Offline"), Some("4 min ago"), Some("ui-device-offline")));
        assert_eq!(feed["pending"], true);
        let back = Device { last_seen_ms: Some(NOW), ..device };
        let feed = super::feed(&back, NOW, true, false);
        assert_eq!((feed["status"].as_str(), feed["seen"].as_str(), feed["icon"].as_str()), (Some("Online"), Some(""), Some("ui-device")));
        assert_eq!(feed["pending"], false, "online ends the pending reconnect");
        assert_eq!(feed["show"], true);
        assert_eq!(super::feed(&Device::default(), NOW, false, false)["show"], false, "no own row: no button");
        let arc = super::feed(&Device::default(), NOW, false, true);
        assert_eq!((&arc["show"], &arc["known"], arc["tooltip"].as_str()), (&json!(true), &json!(false), Some("ARC")), "no account, a paired ARC");
    }

    #[test]
    fn pending_ends_online_or_after_its_time() {
        let t0 = Instant::now();
        let mut pending = Pending::default();
        assert!(!pending.look(t0, false));
        pending.start(t0);
        assert!(pending.look(t0 + Duration::from_secs(1), false));
        assert!(!pending.look(t0 + PENDING_FOR, false), "gave up");
        pending.start(t0);
        assert!(!pending.look(t0 + Duration::from_secs(1), true), "online");
    }

    #[test]
    fn an_arc_is_seen_once_paired() {
        let dir = tempfile::tempdir().unwrap();
        let mut arc = Arc::default();
        assert!(!arc.look(dir.path()));
        std::fs::write(dir.path().join("backends.json"), r#"{"backends": [{"id": "main", "kind": "exponential"}, {"id": "arc", "kind": "arc"}]}"#).unwrap();
        assert!(arc.look(dir.path()) && arc.look(dir.path()));
        std::fs::remove_file(dir.path().join("backends.json")).unwrap();
        assert!(!arc.look(dir.path()));
    }

    #[test]
    fn reconnect_and_a_rows_switch_are_presses() {
        assert_eq!(press(&json!({"action": "reconnect"})), Some(Press::Reconnect));
        assert_eq!(press(&json!({"action": "switch", "id": "ci", "on": false})), Some(Press::Switch { id: "ci".into(), on: false }));
        assert_eq!(press(&json!({"action": "switch", "id": "ci"})), None);
        assert_eq!(press(&json!({"action": "restart"})), None);
        assert_eq!(press(&json!({})), None);
    }
}
