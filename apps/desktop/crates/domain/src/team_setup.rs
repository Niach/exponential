//! #EXP-2277 / #EXP-2298 (`packages/domain-contract/fixtures/team-setup.json`,
//! TS reference `src/team-setup.ts`): the pure rules of the ONE team-setup
//! flow (first sign-up, New team, join) the desktop wizard runs, replayed
//! below against the fixture's case lists.

use std::sync::LazyLock;

use crate::device_sandbox::{sandbox_available, sandbox_badge, SandboxBadge};

const FIXTURE_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/team-setup.json");

/// The whole fixture (copy, steps, frame constants).
pub static TEAM_SETUP: LazyLock<serde_json::Value> =
    LazyLock::new(|| serde_json::from_str(FIXTURE_JSON).expect("team-setup.json parses"));

/// `copy.<dotted.path>` (panics on a missing key: the fixture is the spec).
pub fn copy(path: &str) -> &'static str {
    let mut node = &TEAM_SETUP["copy"];
    for key in path.split('.') {
        node = &node[key];
    }
    node.as_str().unwrap_or_else(|| panic!("team-setup copy.{path} missing"))
}

/// `copy.<path>` with `{name}` placeholders filled.
pub fn copy_with(path: &str, vars: &[(&str, &str)]) -> String {
    vars.iter()
        .fold(copy(path).to_string(), |text, (name, value)| text.replace(&format!("{{{name}}}"), value))
}

/// `testIds.<key>`.
pub fn test_id(key: &str) -> &'static str {
    TEAM_SETUP["testIds"][key].as_str().unwrap_or_else(|| panic!("team-setup testIds.{key} missing"))
}

/// `maxSuggestions`.
pub fn max_suggestions() -> usize {
    TEAM_SETUP["maxSuggestions"].as_u64().unwrap_or(8) as usize
}

/// `frame.maxWidth`.
pub fn frame_max_width() -> f32 {
    TEAM_SETUP["frame"]["maxWidth"].as_f64().unwrap_or(560.) as f32
}

/// `teamImage.markSize`.
pub fn team_image_mark_size() -> f32 {
    TEAM_SETUP["teamImage"]["markSize"].as_f64().unwrap_or(40.) as f32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetupEntry {
    First,
    NewTeam,
    Join,
}

impl SetupEntry {
    pub fn key(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::NewTeam => "newTeam",
            Self::Join => "join",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "first" => Some(Self::First),
            "newTeam" => Some(Self::NewTeam),
            "join" => Some(Self::Join),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetupStep {
    Welcome,
    Team,
    Board,
    People,
    Devices,
    Done,
    Join,
}

impl SetupStep {
    pub fn key(self) -> &'static str {
        match self {
            Self::Welcome => "welcome",
            Self::Team => "team",
            Self::Board => "board",
            Self::People => "people",
            Self::Devices => "devices",
            Self::Done => "done",
            Self::Join => "join",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "welcome" => Self::Welcome,
            "team" => Self::Team,
            "board" => Self::Board,
            "people" => Self::People,
            "devices" => Self::Devices,
            "done" => Self::Done,
            "join" => Self::Join,
            _ => return None,
        })
    }

    /// `copy.stepLabels.<step>` (only the stepper's steps have one).
    pub fn label(self) -> &'static str {
        copy(&format!("stepLabels.{}", self.key()))
    }

    /// `skippable`.
    pub fn skippable(self) -> bool {
        TEAM_SETUP["skippable"].as_array().is_some_and(|steps| steps.iter().any(|s| s.as_str() == Some(self.key())))
    }
}

/// The entry signals (`entryCases`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EntrySignals {
    pub pending_invite: bool,
    pub has_team: bool,
    pub owns_team: bool,
    pub onboarded: bool,
}

/// Which flow runs (`None` = open the team). `newTeam` is never derived.
pub fn setup_entry(signals: EntrySignals) -> Option<SetupEntry> {
    if signals.pending_invite {
        return Some(SetupEntry::Join);
    }
    if !signals.has_team {
        return Some(SetupEntry::First);
    }
    if signals.onboarded {
        return None;
    }
    Some(if signals.owns_team { SetupEntry::First } else { SetupEntry::Join })
}

fn steps_of(table: &str, entry: SetupEntry) -> Vec<SetupStep> {
    TEAM_SETUP[table][entry.key()]
        .as_array()
        .map(|steps| steps.iter().filter_map(|s| s.as_str().and_then(SetupStep::from_key)).collect())
        .unwrap_or_default()
}

/// `steps[entry]`.
pub fn setup_steps(entry: SetupEntry) -> Vec<SetupStep> {
    steps_of("steps", entry)
}

/// `stepper[entry]` (welcome and done are not in it).
pub fn stepper_steps(entry: SetupEntry) -> Vec<SetupStep> {
    steps_of("stepper", entry)
}

/// The resume signals (`resumeCases`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ResumeSignals {
    pub has_board: bool,
    pub has_people: bool,
    pub has_devices: bool,
}

/// The step a wizard opened on an existing team starts at.
pub fn resume_step(entry: SetupEntry, signals: ResumeSignals) -> SetupStep {
    let steps = setup_steps(entry);
    let anchor = if entry == SetupEntry::Join { SetupStep::Join } else { SetupStep::Team };
    let from = steps.iter().position(|s| *s == anchor).map_or(0, |at| at + 1);
    steps[from..]
        .iter()
        .copied()
        .find(|step| {
            let done = match step {
                SetupStep::Board => signals.has_board,
                SetupStep::People => signals.has_people,
                SetupStep::Devices => signals.has_devices,
                SetupStep::Done => true,
                _ => false,
            };
            !done
        })
        .unwrap_or(SetupStep::Done)
}

/// The muted URL tail under the name field.
pub fn slug_preview(name: &str) -> String {
    let mut slug = String::new();
    let mut dash = false;
    for ch in name.to_lowercase().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            if dash && !slug.is_empty() {
                slug.push('-');
            }
            dash = false;
            slug.push(ch);
        } else {
            dash = true;
        }
    }
    if slug.is_empty() {
        "team".to_string()
    } else {
        slug
    }
}

/// Whether a new team offers the copy-from switch (`copyFromCases`).
pub fn offers_copy_from(linked_repositories: usize, shared_devices: usize) -> bool {
    linked_repositories > 0 || shared_devices > 0
}

fn valid_email(email: &str) -> bool {
    let bad = |c: char| c.is_whitespace() || c == '@' || c == ',' || c == ';';
    let Some((local, domain)) = email.split_once('@') else { return false };
    if local.is_empty() || local.chars().any(bad) || domain.chars().any(bad) {
        return false;
    }
    // `[^…]+\.[^…]+`: some dot with text on both sides (regex backtracks
    // to any dot).
    domain.char_indices().any(|(at, c)| c == '.' && at > 0 && at + 1 < domain.len())
}

/// Typed or pasted text → new chips (lowercased, valid, unique; `emailCases`).
pub fn parse_invite_emails(input: &str, existing: &[String]) -> Vec<String> {
    let mut seen: Vec<String> = existing.iter().map(|e| e.to_lowercase()).collect();
    let mut out = Vec::new();
    for raw in input.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let email = raw.trim().to_lowercase();
        if email.is_empty() || !valid_email(&email) || seen.contains(&email) {
            continue;
        }
        seen.push(email.clone());
        out.push(email);
    }
    out
}

/// The primary button of a step (`labelCases`).
pub fn primary_label(step: SetupStep, count: usize) -> String {
    let n = count.to_string();
    match (step, count) {
        (SetupStep::Team, _) => copy("team.create").to_string(),
        (SetupStep::Board, _) => copy("board.create").to_string(),
        (SetupStep::People | SetupStep::Devices, 0) => copy("continue").to_string(),
        (SetupStep::People, 1) => copy("people.sendOne").to_string(),
        (SetupStep::People, _) => copy_with("people.sendMany", &[("n", &n)]),
        (SetupStep::Devices, 1) => copy("devices.shareOne").to_string(),
        (SetupStep::Devices, _) => copy_with("devices.shareMany", &[("n", &n)]),
        _ => copy("continue").to_string(),
    }
}

/// The people step's buttons (`peopleNavCases`, #EXP-2973).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeopleNav {
    pub primary: Option<String>,
    pub skip: bool,
}

/// The empty form only skips; a copied link counts as inviting, so it just
/// continues.
pub fn people_nav(count: usize, link_copied: bool) -> PeopleNav {
    if count == 0 && !link_copied {
        return PeopleNav { primary: None, skip: true };
    }
    PeopleNav { primary: Some(primary_label(SetupStep::People, count)), skip: count > 0 }
}

/// One of the person's devices, as the devices step reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupDevice {
    pub device_id: String,
    pub label: String,
    pub kind: String,
    pub platform: Option<String>,
    pub online: bool,
    pub shared_team_ids: Vec<String>,
    pub sandbox: bool,
    pub sandbox_decided: bool,
    /// The daemon's sandbox probe reads ok.
    pub sandbox_ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupDeviceRow {
    pub device_id: String,
    pub label: String,
    pub checked: bool,
    pub badge: Option<SandboxBadge>,
}

/// Whether a device is shared with `team_id` by default (this team, or the
/// copy-from source).
pub fn default_ticked(device: &SetupDevice, team_id: &str, source_team_id: Option<&str>) -> bool {
    device.shared_team_ids.iter().any(|t| t == team_id)
        || source_team_id.is_some_and(|source| device.shared_team_ids.iter().any(|t| t == source))
}

/// The devices step's rows (`deviceCases`). `ticked` = the person's current
/// choice (`None` = the defaults).
pub fn device_rows(
    team_id: &str,
    source_team_id: Option<&str>,
    devices: &[SetupDevice],
    ticked: Option<&[String]>,
) -> Vec<SetupDeviceRow> {
    let mut list: Vec<&SetupDevice> = devices.iter().filter(|d| d.kind == "server").collect();
    list.sort_by(|a, b| b.online.cmp(&a.online).then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase())));
    list.into_iter()
        .map(|d| {
            let checked = match ticked {
                Some(ticked) => ticked.iter().any(|id| *id == d.device_id),
                None => default_ticked(d, team_id, source_team_id),
            };
            // device-sandbox `afterShare`: adding a never-decided device
            // turns its sandbox on.
            let sandbox = if checked && !d.sandbox_decided { true } else { d.sandbox };
            let available = sandbox_available(d.platform.as_deref(), d.sandbox_ready.then_some("ok"));
            SetupDeviceRow {
                device_id: d.device_id.clone(),
                label: d.label.clone(),
                checked,
                badge: sandbox_badge(checked, sandbox, available),
            }
        })
        .collect()
}

/// What the run set up (the done step's input).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SetupResult {
    pub team: String,
    /// `(prefix, repository)`.
    pub board: Option<(String, Option<String>)>,
    pub invites: usize,
    /// `(label, badge)`.
    pub devices: Vec<(String, Option<SandboxBadge>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoneRow {
    pub title: String,
    pub subtitle: Option<String>,
}

/// The done step's `Set up` rows (`doneCases`).
pub fn done_rows(entry: SetupEntry, result: &SetupResult) -> Vec<DoneRow> {
    let mut rows = Vec::new();
    if entry == SetupEntry::Join {
        rows.push(DoneRow { title: copy_with("done.joined", &[("team", &result.team)]), subtitle: None });
    }
    if let Some((prefix, repository)) = &result.board {
        rows.push(DoneRow { title: copy_with("done.board", &[("prefix", prefix)]), subtitle: repository.clone() });
    }
    if result.invites > 0 {
        let title = if result.invites == 1 {
            copy("done.invitesOne").to_string()
        } else {
            copy_with("done.invitesMany", &[("n", &result.invites.to_string())])
        };
        rows.push(DoneRow { title, subtitle: None });
    }
    match result.devices.as_slice() {
        [] => {}
        [(label, badge)] => rows.push(DoneRow {
            title: copy_with("done.devicesOne", &[("device", label)]),
            subtitle: (*badge == Some(SandboxBadge::Sandboxed)).then(|| copy("done.sandboxed").to_string()),
        }),
        many => rows.push(DoneRow {
            title: copy_with("done.devicesMany", &[("n", &many.len().to_string())]),
            subtitle: None,
        }),
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cases(key: &str) -> &'static Vec<serde_json::Value> {
        TEAM_SETUP[key].as_array().unwrap()
    }

    fn strs(value: &serde_json::Value) -> Vec<String> {
        value.as_array().map(|a| a.iter().map(|s| s.as_str().unwrap().to_string()).collect()).unwrap_or_default()
    }

    #[test]
    fn entry_cases() {
        for case in cases("entryCases") {
            let s = &case["signals"];
            let got = setup_entry(EntrySignals {
                pending_invite: s["pendingInvite"].as_bool().unwrap(),
                has_team: s["hasTeam"].as_bool().unwrap(),
                owns_team: s["ownsTeam"].as_bool().unwrap(),
                onboarded: s["onboarded"].as_bool().unwrap(),
            });
            assert_eq!(got.map_or("none", SetupEntry::key), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn steps_and_stepper() {
        for entry in [SetupEntry::First, SetupEntry::NewTeam, SetupEntry::Join] {
            let keys: Vec<&str> = setup_steps(entry).into_iter().map(SetupStep::key).collect();
            assert_eq!(keys, strs(&TEAM_SETUP["steps"][entry.key()]));
            let keys: Vec<&str> = stepper_steps(entry).into_iter().map(SetupStep::key).collect();
            assert_eq!(keys, strs(&TEAM_SETUP["stepper"][entry.key()]));
        }
        assert!(SetupStep::Board.skippable() && !SetupStep::Team.skippable());
        assert_eq!(SetupStep::Devices.label(), "Devices");
    }

    #[test]
    fn resume_cases() {
        for case in cases("resumeCases") {
            let s = &case["signals"];
            let got = resume_step(
                SetupEntry::from_key(case["entry"].as_str().unwrap()).unwrap(),
                ResumeSignals {
                    has_board: s["hasBoard"].as_bool().unwrap(),
                    has_people: s["hasPeople"].as_bool().unwrap(),
                    has_devices: s["hasDevices"].as_bool().unwrap(),
                },
            );
            assert_eq!(got.key(), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn slug_cases() {
        for case in cases("slugCases") {
            assert_eq!(slug_preview(case["input"].as_str().unwrap()), case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn copy_from_cases() {
        for case in cases("copyFromCases") {
            let got = offers_copy_from(case["linkedRepositories"].as_u64().unwrap() as usize, case["sharedDevices"].as_u64().unwrap() as usize);
            assert_eq!(got, case["expected"].as_bool().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn email_cases() {
        for case in cases("emailCases") {
            let got = parse_invite_emails(case["input"].as_str().unwrap(), &strs(&case["existing"]));
            assert_eq!(got, strs(&case["expected"]), "{}", case["name"]);
        }
    }

    #[test]
    fn label_cases() {
        for case in cases("labelCases") {
            let step = SetupStep::from_key(case["step"].as_str().unwrap()).unwrap();
            let got = primary_label(step, case["count"].as_u64().unwrap() as usize);
            assert_eq!(got, case["expected"].as_str().unwrap(), "{}", case["name"]);
        }
    }

    #[test]
    fn people_nav_cases() {
        for case in cases("peopleNavCases") {
            let got = people_nav(case["count"].as_u64().unwrap() as usize, case["linkCopied"].as_bool().unwrap());
            let expected = PeopleNav { primary: case["expected"]["primary"].as_str().map(String::from), skip: case["expected"]["skip"].as_bool().unwrap() };
            assert_eq!(got, expected, "{}", case["name"]);
        }
    }

    #[test]
    fn device_cases() {
        for case in cases("deviceCases") {
            let devices: Vec<SetupDevice> = case["devices"]
                .as_array()
                .unwrap()
                .iter()
                .map(|d| SetupDevice {
                    device_id: d["deviceId"].as_str().unwrap().into(),
                    label: d["label"].as_str().unwrap().into(),
                    kind: d["kind"].as_str().unwrap().into(),
                    platform: d["platform"].as_str().map(String::from),
                    online: d["online"].as_bool().unwrap(),
                    shared_team_ids: strs(&d["sharedTeamIds"]),
                    sandbox: d["sandbox"].as_bool().unwrap(),
                    sandbox_decided: d["sandboxDecided"].as_bool().unwrap(),
                    sandbox_ready: d["sandboxReady"].as_bool().unwrap(),
                })
                .collect();
            let ticked = case.get("ticked").map(strs);
            let got = device_rows(case["teamId"].as_str().unwrap(), case["sourceTeamId"].as_str(), &devices, ticked.as_deref());
            let expected = case["expected"].as_array().unwrap();
            assert_eq!(got.len(), expected.len(), "{}", case["name"]);
            for (row, want) in got.iter().zip(expected) {
                assert_eq!(row.device_id, want["deviceId"].as_str().unwrap(), "{}", case["name"]);
                assert_eq!(row.checked, want["checked"].as_bool().unwrap(), "{}", case["name"]);
                assert_eq!(row.badge.map(SandboxBadge::key), want["badge"].as_str(), "{}", case["name"]);
            }
        }
    }

    #[test]
    fn done_cases() {
        for case in cases("doneCases") {
            let r = &case["result"];
            let result = SetupResult {
                team: r["team"].as_str().unwrap().into(),
                board: r["board"].as_object().map(|b| {
                    (b["prefix"].as_str().unwrap().to_string(), b["repository"].as_str().map(String::from))
                }),
                invites: r["invites"].as_u64().unwrap() as usize,
                devices: r["devices"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|d| {
                        let badge = match d["badge"].as_str() {
                            Some("sandboxed") => Some(SandboxBadge::Sandboxed),
                            Some("fullAccess") => Some(SandboxBadge::FullAccess),
                            Some("unavailable") => Some(SandboxBadge::Unavailable),
                            _ => None,
                        };
                        (d["label"].as_str().unwrap().to_string(), badge)
                    })
                    .collect(),
            };
            let got = done_rows(SetupEntry::from_key(case["entry"].as_str().unwrap()).unwrap(), &result);
            let expected: Vec<DoneRow> = case["expected"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| DoneRow {
                    title: row["title"].as_str().unwrap().into(),
                    subtitle: row["subtitle"].as_str().map(String::from),
                })
                .collect();
            assert_eq!(got, expected, "{}", case["name"]);
        }
    }

    #[test]
    fn copy_reads() {
        assert_eq!(copy("skip"), "Skip for now");
        assert_eq!(copy_with("done.open", &[("team", "Acme")]), "Open Acme");
        assert_eq!(test_id("advance"), "onboarding-advance");
        assert_eq!(frame_max_width(), 560.);
    }
}
