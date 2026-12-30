//! #AOS-3: what the `system` port's `agent`, `devices` and `arc` show: the
//! agent the person set up here, this computer, the ARCs connected to it and
//! the account's other devices, and how full a connected ARC's battery is. All read from what the daemon and the
//! holder keep; nothing is asked for.

use std::path::Path;

use eagent::{accounts::profiles, CodingAgent};
use ede_widgets::feed;
use serde_json::{Map, Value};

use crate::device_applet;

const ONLINE: &str = "Online";
const OFFLINE: &str = "Offline";
/// This computer without an account: nobody says it is online.
const READY: &str = "Ready";

#[derive(Debug, Clone, PartialEq)]
struct Device {
    id: String,
    title: String,
    state: &'static str,
    battery: Option<Battery>,
}

/// An ARC's battery, as it last said it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Battery {
    pct: u64,
    charging: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Computer {
    agent: Option<CodingAgent>,
    devices: Vec<Device>,
}

/// The signed-in account's part: its synced `devices` rows, the person's id
/// and this computer's own device id.
pub struct Account<'a> {
    pub rows: &'a [Map<String, Value>],
    pub user: &'a str,
    pub device: &'a str,
}

impl Computer {
    /// Read from the daemon's data directory (small files).
    pub fn read(data_dir: &Path, account: Option<Account>, now_ms: i64) -> Computer {
        Computer { agent: agent(data_dir), devices: devices(arcs(data_dir), account, now_ms) }
    }

    /// The goldens'.
    pub fn demo() -> Computer {
        let device = |id: &str, title: &str, state| Device { id: id.into(), title: title.into(), state, battery: None };
        let arc = Device { battery: Some(Battery { pct: 87, charging: false }), ..device("arc", "ARC-7B21", ONLINE) };
        Computer { agent: Some(CodingAgent::Claude), devices: vec![device("here", "This computer", ONLINE), arc, device("d2", "MacBook", OFFLINE)] }
    }

    /// The Ask widget's title and icon.
    pub fn ask(&self) -> (&'static str, &'static str) {
        match self.agent {
            Some(CodingAgent::Claude) => ("Ask Claude", "brand-claude"),
            Some(CodingAgent::Codex) => ("Ask Codex", "brand-codex"),
            None => ("Ask the Assistant", "brand-exponential"),
        }
    }

    pub fn agent_reading(&self) -> Value {
        let (title, icon) = self.ask();
        feed::reading_of(title, icon, Some(title.to_string()), Vec::new(), Vec::new())
    }

    pub fn devices_reading(&self) -> Value {
        let rows: Vec<Value> = self.devices.iter().map(|d| feed::row(d.id.as_str(), d.title.as_str(), d.state, Vec::new())).collect();
        feed::reading_of("Devices", "nav-devices", Some(rows.len().to_string()), Vec::new(), rows)
    }

    /// The first connected ARC's battery; empty while none is connected.
    pub fn arc_reading(&self) -> Value {
        let arc = self.devices.iter().find_map(|d| Some((d, d.battery?)));
        let icon = if arc.is_some_and(|(_, b)| b.charging) { "ede-battery-charging" } else { "ede-battery" };
        feed::reading_of(arc.map_or("ARC", |(d, _)| d.title.as_str()), icon, arc.map(|(_, b)| format!("{}%", b.pct)), Vec::new(), Vec::new())
    }
}

fn json_file(path: &Path) -> Value {
    std::fs::read(path).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or(Value::Null)
}

/// The agent used last here (`settings.json` `defaultAgent`), else another
/// one with a login on this computer.
fn agent(data_dir: &Path) -> Option<CodingAgent> {
    let last = json_file(&data_dir.join("settings.json"))["defaultAgent"].as_str().and_then(CodingAgent::parse);
    last.into_iter().chain(CodingAgent::ALL).find(|agent| !profiles::list(data_dir, *agent).is_empty())
}

/// The connected ARCs by name (backend-arc `here.json`, one store per pairing).
fn arcs(data_dir: &Path) -> Vec<Device> {
    let stores = std::fs::read_dir(data_dir.join("arc")).into_iter().flatten().flatten();
    let mut arcs: Vec<Device> = stores
        .flat_map(|store| {
            let here = json_file(&store.path().join("here.json"));
            let connected: Vec<String> = here["arcs"].as_object().into_iter().flatten().map(|(device, _)| device.clone()).collect();
            connected.into_iter().map(move |device| {
                let battery = &here["batteries"][&device];
                let battery = battery["pct"].as_u64().map(|pct| Battery { pct, charging: battery["charging"] == true });
                Device { title: here["names"][&device].as_str().unwrap_or("ARC").to_string(), id: device, state: ONLINE, battery }
            })
        })
        .collect();
    arcs.sort_by(|a, b| (&a.title, &a.id).cmp(&(&b.title, &b.id)));
    arcs.dedup_by(|a, b| a.id == b.id);
    arcs
}

/// This computer, its ARCs, then the person's others, the online ones first.
fn devices(arcs: Vec<Device>, account: Option<Account>, now_ms: i64) -> Vec<Device> {
    let state = |online| if online { ONLINE } else { OFFLINE };
    let own = account.as_ref().map(|a| device_applet::from_rows(a.rows, a.device)).filter(|own| own.known);
    let mut all = vec![Device { id: "here".into(), title: "This computer".into(), state: own.map_or(READY, |own| state(own.online(now_ms))), battery: None }];
    all.extend(arcs);
    let mut others: Vec<Device> = account
        .iter()
        .flat_map(|a| a.rows.iter().filter(|row| row.get("user_id").and_then(Value::as_str) == Some(a.user)).filter_map(|row| Some((row.get("device_id")?.as_str()?, row))).filter(|(id, _)| *id != a.device))
        .map(|(id, row)| (id, device_applet::from_rows(std::slice::from_ref(row), id)))
        .map(|(id, device)| Device { id: id.to_string(), state: state(device.online(now_ms)), title: device.label, battery: None })
        .collect();
    others.sort_by(|a, b| (a.state == OFFLINE, &a.title).cmp(&(b.state == OFFLINE, &b.title)));
    all.extend(others);
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_765_760_000_000;

    #[test]
    fn the_agent_is_the_one_with_a_login_the_last_used_first() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Computer::read(dir.path(), None, NOW).ask().0, "Ask the Assistant", "none set up");
        let login = |agent| {
            let index = profiles::ProfileIndex { profiles: vec![profiles::AgentProfile::own("0000000a", "")], ..Default::default() };
            std::fs::create_dir_all(profiles::agent_root(dir.path(), agent).join("0000000a")).unwrap();
            profiles::write_index(dir.path(), agent, &index).unwrap();
        };
        login(CodingAgent::Codex);
        assert_eq!(Computer::read(dir.path(), None, NOW).ask().0, "Ask Codex");
        login(CodingAgent::Claude);
        assert_eq!(Computer::read(dir.path(), None, NOW).ask().0, "Ask Claude");
        std::fs::write(dir.path().join("settings.json"), r#"{"defaultAgent": "codex"}"#).unwrap();
        assert_eq!(Computer::read(dir.path(), None, NOW).ask().0, "Ask Codex");
    }

    #[test]
    fn the_devices_are_this_computer_its_arcs_and_the_persons_others() {
        let dir = tempfile::tempdir().unwrap();
        let shown = |c: Computer| -> Vec<(String, &'static str)> { c.devices.into_iter().map(|d| (d.title, d.state)).collect() };
        assert_eq!(shown(Computer::read(dir.path(), None, NOW)), [("This computer".to_string(), READY)]);
        std::fs::create_dir_all(dir.path().join("arc/ab")).unwrap();
        std::fs::write(dir.path().join("arc/ab/here.json"), json!({"arcs": {"01": "ff", "02": "ff"}, "names": {"01": "ARC-7B21"}}).to_string()).unwrap();
        let row = |id: &str, user: &str, label: &str, seen: &str| json!({"device_id": id, "user_id": user, "label": label, "last_seen_at": seen}).as_object().cloned().unwrap();
        let fresh = chrono::DateTime::from_timestamp_millis(NOW - 1000).unwrap().to_rfc3339();
        let rows = [row("d1", "me", "mint", &fresh), row("d2", "me", "Old", "2020-01-01T00:00:00Z"), row("d3", "me", "Phone", &fresh), row("d4", "you", "Shared", &fresh)];
        let read = Computer::read(dir.path(), Some(Account { rows: &rows, user: "me", device: "d1" }), NOW);
        let expect = [("This computer", ONLINE), ("ARC", ONLINE), ("ARC-7B21", ONLINE), ("Phone", ONLINE), ("Old", OFFLINE)];
        assert_eq!(shown(read), expect.map(|(title, state)| (title.to_string(), state)));
    }

    #[test]
    fn a_connected_arcs_battery_shows() {
        let dir = tempfile::tempdir().unwrap();
        let shown = || {
            let reading = Computer::read(dir.path(), None, NOW).arc_reading();
            (reading["empty"] == true, reading["value"].as_str().unwrap().to_string(), reading["icon"].as_str().unwrap().to_string())
        };
        assert!(shown().0, "none is connected");
        std::fs::create_dir_all(dir.path().join("arc/ab")).unwrap();
        let here = |batteries: Value| std::fs::write(dir.path().join("arc/ab/here.json"), json!({"arcs": {"01": "ff"}, "batteries": batteries}).to_string()).unwrap();
        here(json!({}));
        assert!(shown().0, "it said nothing yet");
        here(json!({"01": {"pct": 87, "charging": false}}));
        assert_eq!(shown(), (false, "87%".into(), "ede-battery".into()));
        here(json!({"01": {"pct": 88, "charging": true}}));
        assert_eq!(shown(), (false, "88%".into(), "ede-battery-charging".into()));
    }
}
