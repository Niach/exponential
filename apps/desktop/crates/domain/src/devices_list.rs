//! #EXP-1643: THE account panel's pure half, the desktop mirror of
//! `packages/domain-contract/src/devices-list.ts` (`openDeviceAccount`,
//! `DEVICE_CARD`). The spec is `fixtures/devices-list.json` (its `$comment`);
//! the tests below replay `accountPanelCases` whole. The rest of the page's
//! derivation lives with its card in `crates/ui/src/machines.rs`.

/// `card.deviceIconSize`: the device's own icon leading the card.
pub const CARD_DEVICE_ICON_SIZE: f32 = 20.;
/// `card.panelGap`: above and below the panel's hairline.
pub const CARD_PANEL_GAP: f32 = 12.;

/// #EXP-2519 `dangerZone`: the device settings page's Danger zone band.
pub const DANGER_ZONE_BAND: &str = "Danger zone";
/// `dangerZone.text`: its row's muted sentence.
pub const DANGER_ZONE_TEXT: &str = "Remove this device until someone signs in on it again.";
/// `dangerZone.button`: the row's destructive button.
pub const DANGER_ZONE_BUTTON: &str = "Remove device";

/// The login a card's panel shows. `remembered`: `None` = this device was never
/// touched on this client, `Some(None)` = closed by hand, `Some(Some(key))` =
/// the login opened last.
pub fn open_device_account<'a>(
    login_keys: &[&'a str],
    remembered: Option<Option<&str>>,
) -> Option<&'a str> {
    let remembered = match remembered {
        Some(None) => return None,
        Some(Some(key)) => Some(key),
        None => None,
    };
    if let Some(found) = remembered.and_then(|key| login_keys.iter().find(|login| **login == key)) {
        return Some(found);
    }
    match login_keys {
        [only] => Some(only),
        _ => None,
    }
}

// --- #EXP-2873: A SIGNED-OUT DEVICE (`signedOut`) ---

/// `signedOut.copy.own` / `.team`: the status line.
pub const SIGNED_OUT_OWN: &str = "Sign in again";
pub const SIGNED_OUT_TEAM: &str = "Signed out";
/// `signedOut.copy.session`: the sign-in page's line.
pub const SIGNED_OUT_SESSION: &str = "Your session expired. Please sign in again.";
/// `signedOut.copy.alert`.
pub const SIGNED_OUT_TITLE: &str = "This device was signed out";
pub const SIGNED_OUT_SERVER: &str = "Run this on the device to sign in again:";
pub const SIGNED_OUT_APP: &str = "Open Exponential on the device and sign in again.";
pub const SIGNED_OUT_CLOUD: &str = "Reset signs it in again, but everything on its disk is lost.";
pub const SIGNED_OUT_COMMAND: &str = "exponential login --instance {origin}";

/// The status line of a signed-out device (`None` = the usual line).
pub fn signed_out_line(signed_out: bool, mine: bool) -> Option<&'static str> {
    signed_out.then_some(if mine { SIGNED_OUT_OWN } else { SIGNED_OUT_TEAM })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedOutAlert {
    pub title: &'static str,
    pub body: &'static str,
    /// To run on the device, with a copy button.
    pub command: Option<String>,
}

/// The own device page's alert, by the device's kind (`cloud` = a cloud device).
pub fn signed_out_alert(kind: &str, origin: &str) -> SignedOutAlert {
    let (body, command) = match kind {
        "server" => (SIGNED_OUT_SERVER, Some(SIGNED_OUT_COMMAND.replace("{origin}", origin))),
        "cloud" => (SIGNED_OUT_CLOUD, None),
        _ => (SIGNED_OUT_APP, None),
    };
    SignedOutAlert { title: SIGNED_OUT_TITLE, body, command }
}

// --- #EXP-2582: THE SATURATED BADGE and THE LANES SECTION (`saturated`, `lanes`) ---

/// `saturated.doctorKey`: the doctor row that makes a card Saturated.
pub const SATURATED_DOCTOR_KEY: &str = "saturated";
/// `saturated.copy.label`.
pub const SATURATED_LABEL: &str = "Saturated";
/// `saturated.badge`.
pub const SATURATED_VARIANT: &str = "destructive";
pub const SATURATED_ICON: &str = "triangle-alert";

/// A genUI Badge's text, variant and icon (`None` = no icon).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardBadge {
    pub text: &'static str,
    pub variant: &'static str,
    pub icon: Option<&'static str>,
}

/// The item keys of a synced `devices.doctor` value.
pub fn doctor_keys(doctor: Option<&serde_json::Value>) -> Vec<&str> {
    doctor
        .and_then(|doctor| doctor.get("items"))
        .and_then(|items| items.as_array())
        .map(|items| items.iter().filter_map(|item| item.get("key")?.as_str()).collect())
        .unwrap_or_default()
}

/// The card's Saturated badge: an online device whose doctor carries the `saturated` row.
pub fn saturated_badge(online: bool, doctor_keys: &[&str]) -> Option<CardBadge> {
    (online && doctor_keys.contains(&SATURATED_DOCTOR_KEY)).then_some(CardBadge {
        text: SATURATED_LABEL,
        variant: SATURATED_VARIANT,
        icon: Some(SATURATED_ICON),
    })
}

/// `lanes.copy`.
pub const LANES_TITLE: &str = "Lanes";
pub const LANES_RUNNING: &str = "Running";
pub const LANES_WAITING: &str = "waiting {duration}";
pub const LANES_FREE: &str = "Free";

/// One entry of a device's `doctor.lanes` (device-doctor.json).
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaneEntry {
    pub class: String,
    pub state: String,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub since: Option<String>,
    #[serde(default)]
    pub place: Option<u32>,
}

/// `doctor.lanes` of a synced doctor value, lenient (an unreadable entry is
/// dropped; no array = `None`).
pub fn lane_entries(doctor: Option<&serde_json::Value>) -> Option<Vec<LaneEntry>> {
    let lanes = doctor?.get("lanes")?.as_array()?;
    Some(lanes.iter().filter_map(|lane| serde_json::from_value(lane.clone()).ok()).collect())
}

/// One row of the Lanes section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneRow {
    pub title: String,
    pub subtitle: String,
    pub icon: &'static str,
    pub meta: Option<String>,
    /// (text, variant).
    pub badge: Option<(String, &'static str)>,
}

/// `{s}s` under a minute, `{m}m` under an hour, else `{h}h` (+ ` {m}m`).
pub fn lane_duration(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    if seconds < 60 {
        return format!("{seconds}s");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes}m");
    }
    let (hours, rest) = (minutes / 60, minutes % 60);
    if rest > 0 { format!("{hours}h {rest}m") } else { format!("{hours}h") }
}

/// 1st, 2nd, 3rd, 4th … 11th, 12th, 13th, 21st.
pub fn lane_ordinal(n: u32) -> String {
    let suffix = match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

fn lane_free_icon(class: &str) -> &'static str {
    match class {
        "ios" | "android" => "smartphone",
        _ => "cpu",
    }
}

/// The Lanes section's job count and rows (jobs in the device's order, then
/// the free classes); `now_ms` = this client's clock.
pub fn lane_rows(lanes: Option<&[LaneEntry]>, now_ms: i64) -> (usize, Vec<LaneRow>) {
    let Some(lanes) = lanes else { return (0, Vec::new()) };
    let elapsed = |entry: &LaneEntry| {
        let since = entry
            .since
            .as_deref()
            .and_then(|since| chrono::DateTime::parse_from_rfc3339(since).ok())
            .map_or(now_ms, |at| at.timestamp_millis());
        lane_duration(now_ms - since)
    };
    let (jobs, free): (Vec<&LaneEntry>, Vec<&LaneEntry>) = lanes.iter().partition(|entry| entry.state != "free");
    let rows = jobs
        .iter()
        .chain(free.iter())
        .map(|entry| match entry.state.as_str() {
            "running" => LaneRow {
                title: entry.class.clone(),
                subtitle: entry.owner.clone().unwrap_or_default(),
                icon: "cpu",
                meta: Some(elapsed(entry)),
                badge: Some((LANES_RUNNING.to_string(), "secondary")),
            },
            "waiting" => LaneRow {
                title: entry.class.clone(),
                subtitle: entry.owner.clone().unwrap_or_default(),
                icon: "hourglass",
                meta: Some(LANES_WAITING.replace("{duration}", &elapsed(entry))),
                badge: Some((lane_ordinal(entry.place.unwrap_or(1)), "outline")),
            },
            _ => LaneRow { title: entry.class.clone(), subtitle: LANES_FREE.to_string(), icon: lane_free_icon(&entry.class), meta: None, badge: None },
        })
        .collect();
    (jobs.len(), rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> serde_json::Value {
        serde_json::from_str(include_str!(
            "../../../../../packages/domain-contract/fixtures/devices-list.json"
        ))
        .expect("devices-list.json parses")
    }

    #[test]
    fn devices_list_open_account_replays_the_fixture() {
        let fixture = fixture();
        let cases = fixture["accountPanelCases"].as_array().expect("accountPanelCases");
        assert!(!cases.is_empty());
        for case in cases {
            let name = case["name"].as_str().expect("name");
            let keys: Vec<&str> = case["loginKeys"]
                .as_array()
                .expect("loginKeys")
                .iter()
                .map(|key| key.as_str().expect("key"))
                .collect();
            // Absent = never touched, null = closed by hand.
            let remembered = case.get("remembered").map(|value| value.as_str());
            assert_eq!(
                open_device_account(&keys, remembered),
                case["expect"].as_str(),
                "{name}"
            );
        }
    }

    #[test]
    fn devices_list_card_geometry_matches_the_fixture() {
        let fixture = fixture();
        let card = &fixture["card"];
        assert_eq!(card["deviceIconSize"].as_f64(), Some(CARD_DEVICE_ICON_SIZE as f64));
        assert_eq!(card["panelGap"].as_f64(), Some(CARD_PANEL_GAP as f64));
    }

    #[test]
    fn devices_list_danger_zone_copy_matches_the_fixture() {
        let fixture = fixture();
        let zone = &fixture["dangerZone"];
        assert_eq!(zone["band"].as_str(), Some(DANGER_ZONE_BAND));
        assert_eq!(zone["text"].as_str(), Some(DANGER_ZONE_TEXT));
        assert_eq!(zone["button"].as_str(), Some(DANGER_ZONE_BUTTON));
    }

    /// #EXP-2582: `saturated.cases` and `lanes.cases` replay whole, and the
    /// copy above is the fixture's.
    #[test]
    fn devices_list_signed_out_replays_the_fixture() {
        let fixture = fixture();
        let signed_out = &fixture["signedOut"];
        assert_eq!(signed_out["copy"]["session"], SIGNED_OUT_SESSION);
        assert_eq!(signed_out["copy"]["alert"]["command"], SIGNED_OUT_COMMAND);
        let lines = signed_out["lineCases"].as_array().expect("lineCases");
        let alerts = signed_out["alertCases"].as_array().expect("alertCases");
        assert!(!lines.is_empty() && !alerts.is_empty());
        for case in lines {
            let line = signed_out_line(case["signedOut"].as_bool().unwrap(), case["mine"].as_bool().unwrap());
            assert_eq!(line, case["expect"].as_str(), "{}", case["name"]);
        }
        for case in alerts {
            let alert = signed_out_alert(case["kind"].as_str().unwrap(), case["origin"].as_str().unwrap_or_default());
            let got = serde_json::json!({"title": alert.title, "body": alert.body, "command": alert.command});
            assert_eq!(got, case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn devices_list_saturated_and_lanes_replay_the_fixture() {
        let fixture = fixture();
        let saturated = &fixture["saturated"];
        assert_eq!(saturated["doctorKey"], SATURATED_DOCTOR_KEY);
        assert_eq!(saturated["copy"]["label"], SATURATED_LABEL);
        for case in saturated["cases"].as_array().expect("saturated.cases") {
            let keys: Vec<&str> = case["input"]["doctorKeys"].as_array().unwrap().iter().map(|k| k.as_str().unwrap()).collect();
            let badge = saturated_badge(case["input"]["online"].as_bool().unwrap(), &keys)
                .map(|b| serde_json::json!({"text": b.text, "variant": b.variant, "icon": b.icon}));
            assert_eq!(badge.unwrap_or(serde_json::Value::Null), case["badge"], "{}", case["name"]);
        }
        let lanes = &fixture["lanes"];
        assert_eq!(lanes["copy"]["title"], LANES_TITLE);
        assert_eq!(lanes["copy"]["running"], LANES_RUNNING);
        assert_eq!(lanes["copy"]["waiting"], LANES_WAITING);
        assert_eq!(lanes["copy"]["free"], LANES_FREE);
        for (class, icon) in lanes["icons"]["free"].as_object().unwrap() {
            assert_eq!(lane_free_icon(class), icon.as_str().unwrap());
        }
        assert_eq!(lanes["icons"]["running"], "cpu");
        assert_eq!(lanes["icons"]["waiting"], "hourglass");
        for case in lanes["cases"].as_array().expect("lanes.cases") {
            let doctor = serde_json::json!({"items": [], "lanes": case["input"]["lanes"]});
            let entries = lane_entries(Some(&doctor));
            let now = chrono::DateTime::parse_from_rfc3339(case["input"]["now"].as_str().unwrap()).unwrap().timestamp_millis();
            let (count, rows) = lane_rows(entries.as_deref(), now);
            let rows: Vec<serde_json::Value> = rows
                .into_iter()
                .map(|row| {
                    serde_json::json!({
                        "title": row.title, "subtitle": row.subtitle, "icon": row.icon, "meta": row.meta,
                        "badge": row.badge.map(|(text, variant)| serde_json::json!({"text": text, "variant": variant})),
                    })
                })
                .collect();
            assert_eq!(serde_json::json!({"count": count, "rows": rows}), case["expect"], "{}", case["name"]);
        }
    }
}
