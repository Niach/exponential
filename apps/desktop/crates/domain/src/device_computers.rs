//! #ARC-44: the person's own computers and their agent accounts
//! ([`crate::agent_accounts`]) from Exponential's `devices` shape, for a
//! client without the desktop's sync store (the ARC phone app). The caller
//! does the requests; [`DeviceRows`] merges their bodies and makes the rows.
//!
//! The shape also holds teammates' shared devices and member spaces: only
//! the signed-in person's own computers come out. It carries no device key;
//! that comes from `devices.mine` (`publicKey` by `deviceId`).

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::agent_accounts::{AccountRow, ComputerKind, ComputerRow, Health, Usage, Window};
use crate::instant::parse_instant;
use crate::rows::DeviceRow;

/// The columns read here; the others are not kept.
const COLUMNS: [&str; 10] = [
    "id",
    "user_id",
    "device_id",
    "label",
    "kind",
    "last_seen_at",
    "signed_out",
    "agent_accounts",
    "agent_usage",
    "space_host_id",
];

/// A device key as the server and [`ComputerRow::key`] spell it: lowercase
/// hex.
pub fn device_key(key: &[u8; 32]) -> String {
    key.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The merged rows of the `devices` shape.
#[derive(Clone, Debug, Default)]
pub struct DeviceRows {
    user_id: String,
    /// By the shape's row key.
    rows: BTreeMap<String, Map<String, Value>>,
}

impl DeviceRows {
    /// For the signed-in person `user_id`.
    pub fn new(user_id: impl Into<String>) -> DeviceRows {
        DeviceRows { user_id: user_id.into(), rows: BTreeMap::new() }
    }

    /// Merges one response body, an array of messages. An insert or update
    /// changes the fields it carries (updates carry only the changed ones);
    /// `must-refetch` drops every row. Other controls (`snapshot-end`,
    /// `up-to-date`) and anything unreadable change nothing.
    pub fn apply(&mut self, body: &Value) {
        for message in body.as_array().into_iter().flatten() {
            let headers = &message["headers"];
            if headers["control"] == "must-refetch" {
                self.clear();
                continue;
            }
            let Some(key) = message["key"].as_str() else { continue };
            match headers["operation"].as_str() {
                Some("insert" | "update") => {
                    let Some(value) = message["value"].as_object() else { continue };
                    let row = self.rows.entry(key.to_string()).or_default();
                    for column in COLUMNS {
                        if let Some(field) = value.get(column) {
                            row.insert(column.to_string(), field.clone());
                        }
                    }
                }
                Some("delete") => {
                    self.rows.remove(key);
                }
                _ => {}
            }
        }
    }

    /// Drops every row: the shape starts over (a 409).
    pub fn clear(&mut self) {
        self.rows.clear();
    }

    /// The person's own computers, the ones that are on first, then by name.
    /// `keys` = `devices.mine`'s `publicKey` by `deviceId`; a computer
    /// without one gets an empty key, which matches nothing.
    pub fn computers(&self, keys: &BTreeMap<String, String>, now_ms: i64) -> Vec<ComputerRow> {
        let mut computers: Vec<ComputerRow> = self.own().filter_map(|row| computer(&row, keys, now_ms)).collect();
        computers.sort_by_cached_key(|c| (!c.online, c.label.to_lowercase(), c.device_id.clone()));
        computers
    }

    /// When a sign-in last landed in a login of `agent` on the computer
    /// `device_id` (unix ms).
    pub fn last_login_ms(&self, device_id: &str, agent: &str) -> Option<i64> {
        let row = self.own().find(|row| row.device_id.as_deref() == Some(device_id))?;
        profiles(&row, agent).filter_map(|profile| parse_instant(profile["lastLoginAt"].as_str()?)).max()
    }

    /// The person's own devices that are computers: no teammate's, no member
    /// space, no phone.
    fn own(&self) -> impl Iterator<Item = DeviceRow> + '_ {
        self.rows
            .values()
            .filter_map(|row| serde_json::from_value::<DeviceRow>(Value::Object(row.clone())).ok())
            .filter(|row| row.user_id.as_deref() == Some(self.user_id.as_str()) && !row.is_space() && !row.is_phone())
    }
}

fn computer(row: &DeviceRow, keys: &BTreeMap<String, String>, now_ms: i64) -> Option<ComputerRow> {
    let device_id = row.device_id.clone()?;
    let last_seen_ms = row.last_seen_at.as_deref().and_then(parse_instant);
    Some(ComputerRow {
        kind: ComputerKind::Computer,
        key: keys.get(&device_id).cloned().unwrap_or_default(),
        label: row.label.clone().unwrap_or_default(),
        // `deviceRowIsOnline` ×4; no readable stamp = off, signed out = off (#EXP-2873).
        online: !row.is_signed_out() && last_seen_ms.is_some_and(|seen| now_ms - seen < crate::contract::DEVICE_ONLINE_WINDOW_MS),
        last_seen_ms,
        // `sortDeviceLogins`: the contract's agents in its order, then the
        // computer's own order.
        accounts: crate::contract::CODING_AGENT_VALUES
            .iter()
            .flat_map(|agent| profiles(row, agent).filter_map(|profile| account(row, agent, profile)))
            .collect(),
        device_id: Some(device_id),
    })
}

/// The logins of `agent` (`agentAccounts[agent].profiles`); the fields above
/// them only repeat the last used one.
fn profiles<'a>(row: &'a DeviceRow, agent: &str) -> impl Iterator<Item = &'a Value> {
    row.agent_account(agent).and_then(|account| account["profiles"].as_array()).into_iter().flatten()
}

/// `deviceLoginRows` (web `agent-usage.ts`): one login.
fn account(row: &DeviceRow, agent: &str, profile: &Value) -> Option<AccountRow> {
    let text = |key: &str| profile[key].as_str().filter(|text| !text.is_empty()).map(str::to_string);
    let signed_in = profile["signedIn"] == true;
    // An older computer reports the last used login's numbers only beside
    // the logins.
    let beside = || row.agent_usage_for(agent).filter(|_| profile["active"] == true);
    Some(AccountRow {
        agent: agent.to_string(),
        profile_id: text("id")?,
        email: text("email"),
        plan: text("plan"),
        health: match text("health") {
            Some(health) => Health::parse(&health),
            None if signed_in => Health::Ok,
            None => Health::SignedOut,
        },
        usage: usage(&profile["usage"]).or_else(|| usage(beside()?)),
        // Not reported.
        linked: false,
    })
}

/// A login's reported numbers; `None` without a window. The computers name
/// the 5-hour window `session` and the week `weekly`; every other window
/// (`model:*`, `credits`) counts only for the peak.
fn usage(value: &Value) -> Option<Usage> {
    let windows: Vec<(&str, Window)> = value["windows"]
        .as_array()?
        .iter()
        .filter_map(|window| {
            let percent = window["percent"].as_f64()?.round().clamp(0., 100.) as u8;
            let resets_at_ms = window["resetsAt"].as_str().and_then(parse_instant);
            Some((window["key"].as_str()?, Window { percent, resets_at_ms }))
        })
        .collect();
    let named = |name: &str| windows.iter().find(|(key, _)| *key == name).map(|(_, window)| *window);
    let fetched = value["fetchedAt"].as_str().and_then(parse_instant);
    Some(Usage {
        fetched_at_ms: fetched.unwrap_or_default(),
        // Numbers of an unknown age are never current.
        stale: value["stale"] == true || fetched.is_none(),
        five_hour: named("session"),
        weekly: named("weekly"),
        peak_percent: windows.iter().map(|(_, window)| window.percent).max()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_accounts::{attention, attention_text, severity, Severity, FRESH_MS};
    use serde_json::json;

    const ME: &str = "me";
    const SEEN: &str = "2026-12-22 08:00:00.123+00";

    fn at(iso: &str) -> i64 {
        parse_instant(iso).unwrap()
    }

    fn insert(id: &str, value: Value) -> Value {
        json!({"headers": {"operation": "insert"}, "key": format!("\"public\".\"devices\"/\"{id}\""), "value": value})
    }

    fn update(id: &str, value: Value) -> Value {
        json!({"headers": {"operation": "update"}, "key": format!("\"public\".\"devices\"/\"{id}\""), "value": value})
    }

    fn control(name: &str) -> Value {
        json!({"headers": {"control": name}})
    }

    /// A row as the shape sends it: every value text, jsonb included.
    fn row(id: &str, user: &str, label: &str, accounts: Value) -> Value {
        json!({
            "id": id, "user_id": user, "device_id": format!("dev-{id}"), "label": label, "kind": "server",
            "last_seen_at": SEEN, "agent_accounts": accounts.to_string(), "agent_usage": null, "space_host_id": null,
            "shared_team_ids": "{}", "active_sessions": "0", "caps": "[]",
        })
    }

    fn labels(rows: &DeviceRows, now_ms: i64) -> Vec<String> {
        rows.computers(&BTreeMap::new(), now_ms).into_iter().map(|c| c.label).collect()
    }

    #[test]
    fn bodies_are_merged() {
        let now = at(SEEN);
        let mut rows = DeviceRows::new(ME);
        // The first answer can be only this.
        rows.apply(&json!([control("snapshot-end")]));
        rows.apply(&json!([]));
        assert!(labels(&rows, now).is_empty());
        let claude = json!({"claude": {"profiles": [{"id": "a", "signedIn": true, "email": "a@x.at"}]}});
        rows.apply(&json!([insert("1", row("1", ME, "mint", claude)), insert("2", row("2", ME, "mac", json!({})))]));
        rows.apply(&json!([control("up-to-date")]));
        assert_eq!(labels(&rows, now), ["mac", "mint"]);

        // Only the changed fields: the rest stays.
        rows.apply(&json!([update("1", json!({"id": "1", "last_seen_at": "2026-12-22 08:05:00+00"}))]));
        let later = at("2026-12-22T08:05:10Z");
        let computers = rows.computers(&BTreeMap::new(), later);
        assert_eq!((computers[0].label.as_str(), computers[0].online), ("mint", true), "the one that is on leads");
        assert_eq!(computers[0].accounts[0].email.as_deref(), Some("a@x.at"));
        assert_eq!(computers[0].last_seen_ms, Some(at("2026-12-22T08:05:00Z")));
        assert_eq!((computers[1].label.as_str(), computers[1].online), ("mac", false));
        rows.apply(&json!([update("1", json!({"id": "1", "signed_out": true}))]));
        assert!(rows.computers(&BTreeMap::new(), later).iter().all(|c| !c.online), "a signed-out device is off");
        rows.apply(&json!([update("1", json!({"id": "1", "signed_out": false}))]));
        // A field set to null is a change too.
        rows.apply(&json!([update("1", json!({"id": "1", "agent_accounts": null}))]));
        assert!(rows.computers(&BTreeMap::new(), later)[0].accounts.is_empty());

        rows.apply(&json!([{"headers": {"operation": "delete"}, "key": "\"public\".\"devices\"/\"2\""}]));
        assert_eq!(labels(&rows, now), ["mint"]);
        rows.apply(&json!([control("must-refetch")]));
        assert!(labels(&rows, now).is_empty());
        // Nothing readable changes nothing.
        rows.apply(&json!({"message": "no"}));
        rows.apply(&json!([{"headers": {}}, 7, {"headers": {"operation": "insert"}, "key": "k"}]));
        assert!(labels(&rows, now).is_empty());
    }

    #[test]
    fn only_the_persons_own_computers() {
        let now = at(SEEN);
        let mut shared = row("2", "teammate", "theirs", json!({}));
        shared["shared_team_ids"] = json!("{t1}");
        let mut space = row("3", ME, "space", json!({}));
        space["space_host_id"] = json!("2");
        let mut phone = row("4", ME, "phone", json!({}));
        phone["kind"] = json!("phone");
        let mut rows = DeviceRows::new(ME);
        rows.apply(&json!([
            insert("1", row("1", ME, "mint", json!({}))),
            insert("2", shared),
            insert("3", space),
            insert("4", phone),
            // Of a row this client never got: whose it is, is unknown.
            update("5", json!({"id": "5", "label": "part"})),
        ]));
        assert_eq!(labels(&rows, now), ["mint"]);
        assert!(labels(&DeviceRows::new("teammate"), now).is_empty());
    }

    #[test]
    fn the_key_and_the_online_window() {
        let key = device_key(&[0xab; 32]);
        assert_eq!(key, "ab".repeat(32));
        let mut rows = DeviceRows::new(ME);
        rows.apply(&json!([insert("1", row("1", ME, "mint", json!({}))), insert("2", row("2", ME, "app", json!({})))]));
        let keys = BTreeMap::from([("dev-1".to_string(), key.clone())]);
        let window = crate::contract::DEVICE_ONLINE_WINDOW_MS;
        let computers = rows.computers(&keys, at(SEEN) + window - 1);
        assert!(computers.iter().all(|c| c.online));
        assert_eq!((computers[0].key.as_str(), computers[0].device_id.as_deref()), ("", Some("dev-2")), "no key known");
        assert_eq!((computers[1].key.as_str(), computers[1].device_id.as_deref()), (key.as_str(), Some("dev-1")));
        assert!(rows.computers(&keys, at(SEEN) + window).iter().all(|c| !c.online));
    }

    #[test]
    fn logins_as_the_other_clients_read_them() {
        let accounts = json!({
            "codex": {"signedIn": true, "email": "top@x.at", "profiles": [
                {"id": "c", "signedIn": true, "plan": "api key", "active": true, "lastLoginAt": "2026-12-20T10:00:00.000Z"},
                {"id": "d", "signedIn": true, "health": "from the future", "lastLoginAt": "2026-12-21T10:00:00.000Z"}]},
            "retired": {"profiles": [{"id": "z", "signedIn": true}]},
            "claude": {"profiles": [
                {"id": "a", "signedIn": false, "email": "a@x.at"},
                null,
                {"signedIn": true},
                {"id": "b", "signedIn": true, "health": "needs_relogin", "unmonitored": true}]},
        });
        let mut value = row("1", ME, "mint", accounts);
        let beside = json!({"codex": {"fetchedAt": "2026-12-22T08:00:00.000Z", "windows": [{"key": "session", "percent": 12.6}]}});
        value["agent_usage"] = json!(beside.to_string());
        let mut rows = DeviceRows::new(ME);
        rows.apply(&json!([insert("1", value)]));
        let computers = rows.computers(&BTreeMap::new(), at(SEEN));
        let got: Vec<_> = computers[0].accounts.iter().map(|a| (a.agent.as_str(), a.profile_id.as_str(), a.health)).collect();
        assert_eq!(
            got,
            [
                ("claude", "a", Health::SignedOut),
                ("claude", "b", Health::NeedsRelogin),
                ("codex", "c", Health::Ok),
                ("codex", "d", Health::Unknown),
            ]
        );
        let accounts = &computers[0].accounts;
        assert_eq!(accounts[2].label().as_deref(), Some("api key"));
        assert_eq!(accounts[2].usage.as_ref().unwrap().five_hour.unwrap().percent, 13, "the numbers beside the logins");
        assert!(accounts[3].unmonitored(), "they are the last used login's alone");
        assert_eq!(rows.last_login_ms("dev-1", "codex"), Some(at("2026-12-21T10:00:00Z")));
        assert_eq!(rows.last_login_ms("dev-1", "claude"), None);
        assert_eq!(rows.last_login_ms("dev-9", "codex"), None);
    }

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/devices-list.json")).unwrap()
    }

    /// devices-list.json `accountRow.usage.cases`: the `session` and
    /// `weekly` windows, their tone, their reset, and `dimmed`.
    #[test]
    fn the_usage_windows_replay_the_devices_list_fixture() {
        let fixture = fixture();
        let cases = fixture["accountRow"]["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = &case["name"];
            let accounts = json!({"claude": {"profiles": [{"id": "a", "signedIn": true, "usage": case["usage"]}]}});
            let mut rows = DeviceRows::new(ME);
            rows.apply(&json!([insert("1", row("1", ME, "mint", accounts))]));
            let now = at(case["now"].as_str().unwrap());
            let usage = rows.computers(&BTreeMap::new(), now)[0].accounts[0].usage.clone().unwrap();
            assert_eq!(usage.fresh(now), case["dimmed"] == false, "{name}");
            for (key, window) in [("session", usage.five_hour), ("weekly", usage.weekly)] {
                let want = case["expect"].as_array().unwrap().iter().find(|w| w["key"] == key);
                let got = window.map(|w| {
                    let tone = match severity(w.percent) {
                        Severity::Normal => "normal",
                        Severity::Warning => "warning",
                        Severity::Danger => "danger",
                    };
                    (json!(w.percent), json!(tone), w.resets_at_ms.is_some())
                });
                assert_eq!(got, want.map(|w| (w["percent"].clone(), w["tone"].clone(), !w["caption"].is_null())), "{name}: {key}");
            }
            let peak = case["usage"]["windows"].as_array().unwrap().iter().map(|w| w["percent"].as_u64().unwrap()).max();
            assert_eq!(Some(usage.peak_percent as u64), peak, "{name}");
        }
    }

    /// devices-list.json `cases`: their logins, reported through the shape,
    /// need the same things in the same order.
    #[test]
    fn the_login_items_replay_the_devices_list_fixture() {
        for case in fixture()["cases"].as_array().unwrap() {
            let now = case["input"]["now"].as_str().unwrap();
            let mut accounts = json!({});
            for login in case["input"]["logins"].as_array().unwrap() {
                let agent = login["agent"].as_str().unwrap();
                let mut profile = json!({"id": login["profileId"], "email": login["label"], "health": login["health"], "signedIn": login["health"] != "signed_out"});
                if login["limitHit"] == true {
                    profile["usage"] = json!({"fetchedAt": now, "windows": [{"key": "model:fable", "percent": 100}]});
                }
                if accounts[agent].is_null() {
                    accounts[agent] = json!({"profiles": []});
                }
                accounts[agent]["profiles"].as_array_mut().unwrap().push(profile);
            }
            let mut rows = DeviceRows::new(ME);
            rows.apply(&json!([insert("1", row("1", ME, "mint", accounts))]));
            let computers = rows.computers(&BTreeMap::new(), at(now));
            let got: Vec<String> =
                attention(&computers[0].accounts, at(now)).into_iter().map(|(a, s)| attention_text(&a.label().unwrap(), s)).collect();
            let want: Vec<&str> = case["expect"]["attention"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| item["kind"] == "login")
                .map(|item| item["text"].as_str().unwrap())
                .collect();
            assert_eq!(got, want, "{}", case["name"]);
        }
    }

    #[test]
    fn numbers_of_an_unknown_age_call_no_limit() {
        let full = |fetched: Value| usage(&json!({"fetchedAt": fetched, "windows": [{"key": "weekly", "percent": 140}]})).unwrap();
        assert!(!full(Value::Null).fresh(0));
        assert!(!full(json!("soon")).fresh(0));
        let dated = full(json!("2026-12-22T08:00:00Z"));
        assert!(dated.fresh(at("2026-12-22T08:00:00Z") + FRESH_MS));
        assert_eq!(dated.peak_percent, 100);
        assert_eq!(usage(&json!({"windows": []})), None, "no window: nothing collected");
    }
}
