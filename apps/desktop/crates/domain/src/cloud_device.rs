//! #EXP-2362 (`packages/domain-contract/fixtures/cloud-device.json`, TS
//! reference `src/cloud-device.ts`): cloud devices. The pure rules of a cloud
//! device's lifecycle (system events, actions and their refusals), its limits
//! and accounting, and what its page draws (state badge, Usage rows, the
//! limit Alert, the create progress, the gear menu), replayed below against
//! the fixture's case lists. The constants and copy are read from the
//! fixture itself, so they never drift.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use chrono::{DateTime, Datelike, Months, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

const FIXTURE_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/cloud-device.json");

const HOUR: u64 = 3600;
const GB: u64 = 1_000_000_000;

/// `tiers.<tier>`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudTierSpec {
    pub label: String,
    pub vcpu: u32,
    pub vcpu_burst: u32,
    pub ram_gb: u32,
    pub disk_gb: u64,
    pub active_hours: u64,
    pub sessions: u32,
    pub egress_mbit: u32,
    pub egress_month_gb: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CloudRefusalSpec {
    pub code: String,
    pub copy: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CloudStepSpec {
    pub key: String,
    pub label: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CloudMenuSpec {
    pub key: String,
    pub label: String,
    pub destructive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct CloudBadge {
    pub label: String,
    pub tone: String,
}

/// `copy`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudDeviceCopy {
    pub title: String,
    pub usage: String,
    pub active_hours: String,
    pub disk: String,
    pub sessions: String,
    pub hours_value: String,
    pub disk_value: String,
    pub sessions_value: String,
    pub hours_used_up: String,
    pub upgrade: String,
    pub own_account: String,
    pub queued: String,
    pub reset_title: String,
    pub reset_body: String,
    pub reset_confirm: String,
    pub delete_title: String,
    pub delete_body: String,
    pub delete_confirm: String,
    pub create: String,
    pub tier_spec: String,
    pub first_prompt: String,
}

/// `starter` (#EXP-2372): the starter hosted repository.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudStarterSpec {
    pub name: String,
    pub default_branch: String,
    pub remote: String,
}

/// `restoreRetry`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreRetrySpec {
    pub backoff_minutes: Vec<u32>,
}

/// The fixture's constants the clients read.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudDeviceSpec {
    pub states: Vec<String>,
    pub tiers: BTreeMap<String, CloudTierSpec>,
    pub throttle_mbit: u32,
    pub idle_suspend_minutes: i64,
    pub install_token_minutes: u32,
    pub host_lost_minutes: u32,
    pub restore_retry: RestoreRetrySpec,
    pub transitions: BTreeMap<String, BTreeMap<String, String>>,
    pub actions: BTreeMap<String, Vec<String>>,
    pub action_targets: BTreeMap<String, String>,
    pub boots_from: BTreeMap<String, Vec<String>>,
    pub refusals: BTreeMap<String, CloudRefusalSpec>,
    pub wake_triggers: Vec<String>,
    pub create_steps: Vec<CloudStepSpec>,
    pub menu: Vec<CloudMenuSpec>,
    pub badges: BTreeMap<String, CloudBadge>,
    pub kind_icons: BTreeMap<String, String>,
    pub copy: CloudDeviceCopy,
    pub starter: CloudStarterSpec,
    pub default_tier: String,
    pub specimen: CloudSpecimen,
}

/// #EXP-2369: THE seam's record, what every cloud-device surface reads
/// (TS `CloudDeviceView`): live = [`view_of_row`] over the synced
/// `cloud_devices` row, the specimens = the fixture's `specimen`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudDeviceView {
    pub tier: String,
    pub state: String,
    pub queued: bool,
    pub step: Option<String>,
    pub active_seconds: u64,
    pub disk_bytes: u64,
    pub busy_sessions: u32,
    pub period_end: String,
}

impl CloudDeviceView {
    pub fn usage_rows(&self) -> Vec<UsageRow> {
        usage_rows(&self.tier, self.active_seconds, self.disk_bytes, self.busy_sessions)
    }

    pub fn limit_alert(&self) -> Option<LimitAlert> {
        limit_alert(&self.tier, self.active_seconds, &self.period_end)
    }

    pub fn state_badge(&self) -> Option<CloudBadge> {
        state_badge(&self.state, self.queued)
    }

    pub fn create_progress(&self) -> CreateProgress {
        create_progress(&self.state, self.step.as_deref(), self.queued)
    }

    pub fn menu_items(&self) -> Vec<CloudMenuItem> {
        menu_items(&self.state)
    }

    /// `tiers[tier].label` (the header's tier badge).
    pub fn tier_label(&self) -> &'static str {
        tier(&self.tier).label.as_str()
    }

    /// Which card the device-setup block shows for it (`first_prompt` =
    /// [`first_prompt`] over its row).
    pub fn card(&self, first_prompt: bool) -> CreateCard {
        create_card(Some(&self.state), self.step.as_deref(), first_prompt)
    }
}

/// #EXP-2369: the LIVE view of a synced `cloud_devices` row: its own tier,
/// state, queued and step, `active_seconds` / `disk_bytes` (negative or
/// missing = 0), `periodEnd(period_start)` (the row's `created_at` while no
/// period was written), and `busy_sessions` counted by [`busy_sessions`].
pub fn view_of_row(row: &crate::rows::CloudDeviceRow, busy_sessions: u32) -> CloudDeviceView {
    let count = |value: Option<i64>| value.unwrap_or(0).max(0) as u64;
    let start = row.period_start.as_deref().or(row.created_at.as_deref()).unwrap_or("");
    CloudDeviceView {
        tier: row.tier.clone(),
        state: row.state.clone(),
        queued: row.queued,
        step: row.step.clone(),
        active_seconds: count(row.active_seconds),
        disk_bytes: count(row.disk_bytes),
        busy_sessions,
        period_end: period_end(start),
    }
}

/// A cloud device's busy sessions, as the server's scheduler counts them:
/// the sessions on its `devices.device_id` (the text id) that have not
/// ended and are busy (a running turn) or run background tasks.
pub fn busy_sessions<'a>(sessions: impl IntoIterator<Item = &'a crate::rows::SessionRow>, device_id: &str) -> u32 {
    sessions
        .into_iter()
        .filter(|s| s.device_id.as_deref() == Some(device_id))
        .filter(|s| s.status.as_deref() != Some("ended"))
        .filter(|s| s.busy || s.background)
        .count() as u32
}

/// The fixture's `specimen` views (`create` = no device: the create card).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSpecimen {
    pub create: Option<CloudDeviceView>,
    pub progress: Option<CloudDeviceView>,
    pub queued: Option<CloudDeviceView>,
    pub page: Option<CloudDeviceView>,
    pub limit: Option<CloudDeviceView>,
    pub cloning: Option<CloudDeviceView>,
    pub first_prompt: Option<CloudDeviceView>,
    pub starter_remote: String,
}

pub static CLOUD_DEVICE: LazyLock<CloudDeviceSpec> =
    LazyLock::new(|| serde_json::from_str(FIXTURE_JSON).expect("cloud-device.json parses"));

fn tier(key: &str) -> &'static CloudTierSpec {
    CLOUD_DEVICE.tiers.get(key).unwrap_or_else(|| &CLOUD_DEVICE.tiers["s"])
}

fn allowed(table: &BTreeMap<String, Vec<String>>, action: &str, state: &str) -> bool {
    table.get(action).is_some_and(|states| states.iter().any(|s| s == state))
}

/// RFC 3339 or the Postgres spelling the shapes deliver
/// (`2026-11-29 17:59:18.729658+00`, see `crate::instant`).
fn parse(iso: &str) -> DateTime<Utc> {
    crate::instant::parse_instant(iso).and_then(DateTime::from_timestamp_millis).unwrap_or_default()
}

/// A system event's next state (`None` = ignored).
pub fn transition(state: &str, event: &str) -> Option<String> {
    CLOUD_DEVICE.transitions.get(state)?.get(event).cloned()
}

/// After the `failures`-th failed restore of a host-lost device: retry after
/// the backoff, or (past the list) the device fails.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "verdict", rename_all = "camelCase")]
pub enum RestoreVerdict {
    Retry {
        #[serde(rename = "afterMinutes")]
        after_minutes: u32,
    },
    Failed,
}

/// `failures` below 1 counts as the first.
pub fn restore_retry(failures: u32) -> RestoreVerdict {
    let backoff = &CLOUD_DEVICE.restore_retry.backoff_minutes;
    match backoff.get(failures.max(1) as usize - 1) {
        Some(&after_minutes) => RestoreVerdict::Retry { after_minutes },
        None => RestoreVerdict::Failed,
    }
}

/// `cloudAction`'s input.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudActionInput {
    pub action: String,
    pub caller: String,
    pub state: Option<String>,
    pub entitled: bool,
    pub hours_left: bool,
    pub capacity: bool,
    pub period_end: String,
}

/// Its next state, or THE refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloudActionResult {
    Ok { state: String, queued: bool },
    Refused { refusal: String, code: String, message: String },
}

fn refuse(refusal: &str, input: &CloudActionInput) -> CloudActionResult {
    let spec = &CLOUD_DEVICE.refusals[refusal];
    let message = spec
        .copy
        .replace("{date}", &resets_label(&input.period_end))
        .replace("{state}", input.state.as_deref().unwrap_or(""));
    CloudActionResult::Refused { refusal: refusal.into(), code: spec.code.clone(), message }
}

/// What an action does to a member's cloud device.
pub fn cloud_action(input: &CloudActionInput) -> CloudActionResult {
    let action = input.action.as_str();
    if action == "create" {
        if !input.entitled {
            return refuse("noEntitlement", input);
        }
        if input.state.as_deref().is_some_and(|s| s != "deleted") {
            return refuse("alreadyExists", input);
        }
        if !input.hours_left {
            return refuse("hoursUsedUp", input);
        }
        return CloudActionResult::Ok { state: "creating".into(), queued: !input.capacity };
    }
    let state = match input.state.as_deref() {
        None | Some("deleted") => return refuse("notFound", input),
        Some(state) => state,
    };
    if action != "wake" && input.caller != "owner" {
        return refuse("wrongOwner", input);
    }
    if !allowed(&CLOUD_DEVICE.actions, action, state) {
        return refuse("invalidState", input);
    }
    if matches!(action, "wake" | "restart" | "reset") {
        if !input.entitled {
            return refuse("noEntitlement", input);
        }
        if !input.hours_left {
            return refuse("hoursUsedUp", input);
        }
        if !input.capacity && allowed(&CLOUD_DEVICE.boots_from, action, state) {
            return refuse("capacity", input);
        }
    }
    let next = if action == "wake" {
        if state == "suspended" { "running".to_string() } else { state.to_string() }
    } else {
        CLOUD_DEVICE.action_targets[action].clone()
    };
    CloudActionResult::Ok { state: next, queued: false }
}

/// Whether a trigger wakes a suspended device (only a session send).
pub fn wakes(trigger: &str) -> bool {
    CLOUD_DEVICE.wake_triggers.iter().any(|t| t == trigger)
}

pub fn hours_used_up(tier_key: &str, active_seconds: u64) -> bool {
    active_seconds >= tier(tier_key).active_hours * HOUR
}

/// Why a running device suspends now (`None` = it keeps running).
pub fn suspend_due(
    state: &str,
    tier_key: &str,
    busy_sessions: u32,
    last_active_at: &str,
    now: &str,
    active_seconds: u64,
) -> Option<&'static str> {
    if state != "running" || busy_sessions > 0 {
        return None;
    }
    if hours_used_up(tier_key, active_seconds) {
        return Some("hoursUsedUp");
    }
    let idle = parse(now) - parse(last_active_at);
    (idle.num_milliseconds() >= CLOUD_DEVICE.idle_suspend_minutes * 60_000).then_some("idle")
}

/// A session start: `start` now or `queue` in the device queue.
pub fn session_start(tier_key: &str, busy_sessions: u32) -> &'static str {
    if busy_sessions < tier(tier_key).sessions { "start" } else { "queue" }
}

/// One state span of the device (`to: None` = still in it).
#[derive(Debug, Clone, Deserialize)]
pub struct CloudSpan {
    pub state: String,
    pub from: String,
    pub to: Option<String>,
}

/// Whole seconds in `running` within [period_start, now].
pub fn active_seconds(spans: &[CloudSpan], period_start: &str, now: &str) -> u64 {
    let start = parse(period_start).timestamp_millis();
    let end = parse(now).timestamp_millis();
    let mut ms: i64 = 0;
    for span in spans.iter().filter(|s| s.state == "running") {
        let from = parse(&span.from).timestamp_millis().max(start);
        let to = span.to.as_deref().map_or(end, |to| parse(to).timestamp_millis()).min(end);
        if to > from {
            ms += to - from;
        }
    }
    (ms / 1000) as u64
}

/// The period's end: one calendar month later in UTC, the day clamped.
pub fn period_end(period_start: &str) -> String {
    let start = parse(period_start);
    let end = start.checked_add_months(Months::new(1)).unwrap_or(start);
    end.to_rfc3339_opts(SecondsFormat::Secs, true)
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// `{date}` of the reset: `MMM d`, English, UTC.
pub fn resets_label(date: &str) -> String {
    let d = parse(date);
    format!("{} {}", MONTHS[d.month0() as usize], d.day())
}

/// The VM's egress limit now (Mbit/s).
pub fn egress_mbit(tier_key: &str, bytes: u64) -> u32 {
    let t = tier(tier_key);
    if bytes >= t.egress_month_gb * GB { CLOUD_DEVICE.throttle_mbit } else { t.egress_mbit }
}

/// Tenths, floored: one decimal below 10, whole from 10.
fn amount(tenths: u64) -> String {
    if tenths < 100 && tenths % 10 != 0 { format!("{}.{}", tenths / 10, tenths % 10) } else { format!("{}", tenths / 10) }
}

/// One Usage row (a Meter).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct UsageRow {
    pub key: String,
    pub label: String,
    pub value: String,
    pub fraction: f64,
    pub tone: String,
}

fn row(key: &str, label: &str, value: String, used: f64, limit: f64) -> UsageRow {
    let fraction = ((used / limit).min(1.0) * 100.0).round() / 100.0;
    let tone = if fraction >= 1.0 {
        "danger"
    } else if fraction >= 0.8 {
        "warning"
    } else {
        "neutral"
    };
    UsageRow { key: key.into(), label: label.into(), value, fraction, tone: tone.into() }
}

fn fill(template: &str, used: &str, limit: impl std::fmt::Display) -> String {
    template.replace("{used}", used).replace("{limit}", &limit.to_string())
}

/// The device page's Usage rows: Active hours, Disk, Sessions.
pub fn usage_rows(tier_key: &str, active_seconds: u64, disk_bytes: u64, busy_sessions: u32) -> Vec<UsageRow> {
    let t = tier(tier_key);
    let c = &CLOUD_DEVICE.copy;
    vec![
        row(
            "activeHours",
            &c.active_hours,
            fill(&c.hours_value, &amount(active_seconds / 360), t.active_hours),
            active_seconds as f64,
            (t.active_hours * HOUR) as f64,
        ),
        row(
            "disk",
            &c.disk,
            fill(&c.disk_value, &amount(disk_bytes / 100_000_000), t.disk_gb),
            disk_bytes as f64,
            (t.disk_gb * GB) as f64,
        ),
        row(
            "sessions",
            &c.sessions,
            fill(&c.sessions_value, &busy_sessions.to_string(), t.sessions),
            busy_sessions as f64,
            t.sessions as f64,
        ),
    ]
}

/// An Alert action.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AlertAction {
    pub key: String,
    pub label: String,
}

/// The inline Alert once the period's hours are used up.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LimitAlert {
    pub title: String,
    pub actions: Vec<AlertAction>,
}

pub fn limit_alert(tier_key: &str, active_seconds: u64, period_end: &str) -> Option<LimitAlert> {
    if !hours_used_up(tier_key, active_seconds) {
        return None;
    }
    let c = &CLOUD_DEVICE.copy;
    let own = AlertAction { key: "ownAccount".into(), label: c.own_account.clone() };
    let actions = if tier_key == "s" { vec![AlertAction { key: "upgrade".into(), label: c.upgrade.clone() }, own] } else { vec![own] };
    Some(LimitAlert { title: c.hours_used_up.replace("{date}", &resets_label(period_end)), actions })
}

/// The header's state badge (`None` = none).
pub fn state_badge(state: &str, queued: bool) -> Option<CloudBadge> {
    if state == "deleted" {
        return None;
    }
    let key = if state == "creating" && queued { "queued" } else { state };
    CLOUD_DEVICE.badges.get(key).cloned()
}

/// One step of the create (and reset) card.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ProgressStep {
    pub key: String,
    pub label: String,
    pub status: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CreateProgress {
    pub value: f64,
    pub steps: Vec<ProgressStep>,
}

pub fn create_progress(state: &str, step: Option<&str>, queued: bool) -> CreateProgress {
    let all = &CLOUD_DEVICE.create_steps;
    // A running device on a step (signing in, cloning the starter
    // repository) shows that step; without one it is all done.
    let at = if state == "running" && step.is_none() { all.len() } else { all.iter().position(|s| Some(s.key.as_str()) == step).unwrap_or(0) };
    let steps = all
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let status = if i < at {
                "done"
            } else if i > at {
                "pending"
            } else if state == "failed" {
                "error"
            } else {
                "running"
            };
            let detail = (i == at && s.key == "reserving" && queued).then(|| CLOUD_DEVICE.copy.queued.clone());
            ProgressStep { key: s.key.clone(), label: s.label.clone(), status: status.into(), detail }
        })
        .collect();
    CreateProgress { value: at as f64 / all.len() as f64, steps }
}

/// One gear-menu item.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CloudMenuItem {
    pub key: String,
    pub label: String,
    pub destructive: bool,
    pub enabled: bool,
}

pub fn menu_items(state: &str) -> Vec<CloudMenuItem> {
    if state == "deleted" {
        return Vec::new();
    }
    CLOUD_DEVICE
        .menu
        .iter()
        .map(|m| CloudMenuItem {
            key: m.key.clone(),
            label: m.label.clone(),
            destructive: m.destructive,
            enabled: allowed(&CLOUD_DEVICE.actions, &m.key, state),
        })
        .collect()
}

/// A device's default icon by kind (no icon picked).
pub fn kind_icon(kind: &str) -> &'static str {
    CLOUD_DEVICE.kind_icons.get(kind).unwrap_or(&CLOUD_DEVICE.kind_icons["desktop"]).as_str()
}

/// One tier row of the create card.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TierRow {
    pub key: String,
    pub label: String,
    pub spec: String,
    pub selected: bool,
}

/// The tiers in the fixture's order (S then M): smallest first.
fn tier_keys() -> Vec<&'static String> {
    let mut keys: Vec<&String> = CLOUD_DEVICE.tiers.keys().collect();
    keys.sort_by_key(|key| (CLOUD_DEVICE.tiers[*key].vcpu, CLOUD_DEVICE.tiers[*key].active_hours));
    keys
}

/// The create card's tier rows: S then M, the picked (else default) one
/// ticked.
pub fn tier_rows(selected: Option<&str>) -> Vec<TierRow> {
    let pick = selected.unwrap_or(CLOUD_DEVICE.default_tier.as_str());
    tier_keys()
        .into_iter()
        .map(|key| {
            let t = &CLOUD_DEVICE.tiers[key];
            let spec = CLOUD_DEVICE
                .copy
                .tier_spec
                .replace("{vcpu}", &t.vcpu.to_string())
                .replace("{ramGb}", &t.ram_gb.to_string())
                .replace("{diskGb}", &t.disk_gb.to_string());
            TierRow { key: key.clone(), label: t.label.clone(), spec, selected: key == pick }
        })
        .collect()
}

/// Which card the device-setup block shows for the person's cloud device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateCard {
    Create,
    Progress,
    FirstPrompt,
    None,
}

impl CreateCard {
    pub fn key(self) -> &'static str {
        match self {
            CreateCard::Create => "create",
            CreateCard::Progress => "progress",
            CreateCard::FirstPrompt => "firstPrompt",
            CreateCard::None => "none",
        }
    }
}

/// `first_prompt` = [`first_prompt`] (#EXP-2372).
pub fn create_card(state: Option<&str>, step: Option<&str>, first_prompt: bool) -> CreateCard {
    match state {
        None | Some("deleted") => CreateCard::Create,
        Some("creating" | "resetting") => CreateCard::Progress,
        Some("failed" | "running") if step.is_some() => CreateCard::Progress,
        Some("running" | "suspended") if first_prompt => CreateCard::FirstPrompt,
        _ => CreateCard::None,
    }
}

/// Which inline Alert the dock's limit slot over the composer draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionAlertKind {
    Cloud,
    Weekly,
}

/// At a session (`sessionAlertCases`, TS `sessionAlert`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionAlert {
    pub alert: Option<SessionAlertKind>,
    pub send_disabled: bool,
}

/// The session's cloud device (`None` = not a cloud device): ONE Alert, the
/// cloud one wins over the weekly one; any Alert disables Send.
pub fn session_alert(cloud: Option<(&str, u64, &str)>, weekly_alert: bool) -> SessionAlert {
    let alert = if cloud.is_some_and(|(tier, active, end)| limit_alert(tier, active, end).is_some()) {
        Some(SessionAlertKind::Cloud)
    } else if weekly_alert {
        Some(SessionAlertKind::Weekly)
    } else {
        None
    };
    SessionAlert { alert, send_disabled: alert.is_some() }
}

/// A device row in a list or sidebar (`presenceCases`, TS `devicePresence`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DevicePresence {
    pub online: bool,
    pub muted: bool,
    pub badge: Option<CloudBadge>,
    /// #EXP-2473: a device picker offers it (a send wakes a suspended one;
    /// a failed one is not).
    pub pickable: bool,
}

/// `cloud` = (state, queued) of its cloud_devices row (`None` = not a cloud
/// device): a cloud device that is not running shows its state badge, never
/// online or offline; it stays pickable while a send can wake it
/// (`actions.wake`).
pub fn device_presence(online: bool, cloud: Option<(&str, bool)>) -> DevicePresence {
    match cloud {
        Some((state, queued)) if state != "running" => {
            DevicePresence {
                online: false,
                muted: false,
                badge: state_badge(state, queued),
                pickable: allowed(&CLOUD_DEVICE.actions, "wake", state),
            }
        }
        _ => DevicePresence { online, muted: !online, badge: None, pickable: online },
    }
}

// ── #EXP-2372: zero-setup onboarding ─────────────────────────────────────

/// The card offers the first prompt: a starter repository and no session on
/// the device yet (ended ones count).
pub fn first_prompt(starter_repository_id: Option<&str>, sessions: u32) -> bool {
    starter_repository_id.is_some() && sessions == 0
}

/// The create step after a boot, the guest's register, its clone (server).
pub fn next_step(step: Option<&str>, event: &str, starter_team: bool) -> Option<String> {
    let next = match (event, step) {
        ("booted", Some("reserving" | "booting")) => Some("signingIn"),
        ("registered", Some("signingIn")) => starter_team.then_some("repository"),
        ("cloned", Some("repository")) => None,
        _ => step,
    };
    next.map(str::to_string)
}

/// The starter repository's remote in a team.
pub fn starter_remote(team_slug: &str) -> String {
    CLOUD_DEVICE.starter.remote.replace("{team}", team_slug)
}

/// The onboarding's plan step (#EXP-2286's Creem trial): shown only when a
/// trial is offered to a person without a plan; nothing offers one yet.
pub fn plan_step(entitled: bool, trial_offered: bool) -> bool {
    trial_offered && !entitled
}

/// A sign-in can be queued: online, or a suspended cloud device (the
/// `agent_login` queue wakes it).
pub fn login_reachable(online: bool, cloud_state: Option<&str>) -> bool {
    online || cloud_state == Some("suspended")
}

/// The sessions (ended included) that ran on a device's text id: the
/// `sessions` input of [`first_prompt`].
pub fn device_sessions<'a>(sessions: impl IntoIterator<Item = &'a crate::rows::SessionRow>, device_id: &str) -> u32 {
    sessions.into_iter().filter(|s| s.device_id.as_deref() == Some(device_id)).count() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn a_synced_row_maps_to_its_view() {
        let row: crate::rows::CloudDeviceRow = serde_json::from_value(serde_json::json!({
            "id": "c1", "user_id": "u1", "device_row_id": "d1", "tier": "m", "state": "running",
            "queued": "false", "step": null, "period_start": "2026-01-31T10:00:00Z",
            "active_seconds": "7200", "egress_bytes": 5, "disk_bytes": 3_200_000_000i64,
            "starter_repository_id": "r-hello",
        }))
        .unwrap();
        assert_eq!(row.starter_repository_id.as_deref(), Some("r-hello"));
        let view = view_of_row(&row, 2);
        assert_eq!(
            view,
            CloudDeviceView {
                tier: "m".into(),
                state: "running".into(),
                queued: false,
                step: None,
                active_seconds: 7200,
                disk_bytes: 3_200_000_000,
                busy_sessions: 2,
                period_end: "2026-02-28T10:00:00Z".into(),
            }
        );
        assert_eq!(view.usage_rows()[2].value, "2 of 3");
        assert_eq!(view.card(false), CreateCard::None);

        let creating: crate::rows::CloudDeviceRow = serde_json::from_value(serde_json::json!({
            "id": "c2", "tier": "s", "state": "creating", "queued": true, "step": "reserving",
            "active_seconds": -4, "created_at": "2026-03-15T00:00:00Z",
        }))
        .unwrap();
        let view = view_of_row(&creating, 0);
        assert_eq!((view.active_seconds, view.disk_bytes, view.queued), (0, 0, true));
        assert_eq!(view.period_end, "2026-04-15T00:00:00Z");
        assert_eq!(view.card(false), CreateCard::Progress);

        // The shape's Postgres spelling (not RFC 3339) reads the same.
        let pg: crate::rows::CloudDeviceRow = serde_json::from_value(serde_json::json!({
            "id": "c3", "tier": "s", "state": "suspended", "period_start": "2026-11-29 17:59:18.729658+00",
        }))
        .unwrap();
        assert_eq!(view_of_row(&pg, 0).period_end, "2026-12-29T17:59:18Z");
    }

    #[test]
    fn busy_sessions_count_like_the_scheduler() {
        let session = |id: &str, device: &str, status: &str, busy: bool, background: bool| -> crate::rows::SessionRow {
            serde_json::from_value(serde_json::json!({
                "id": id, "device_id": device, "status": status, "busy": busy, "background": background,
            }))
            .unwrap()
        };
        let sessions = [
            session("a", "vm-1", "active", true, false),
            session("b", "vm-1", "active", false, true),
            session("c", "vm-1", "active", false, false),
            session("d", "vm-1", "ended", true, false),
            session("e", "vm-2", "active", true, false),
        ];
        assert_eq!(busy_sessions(&sessions, "vm-1"), 2);
        assert_eq!(busy_sessions(&sessions, "vm-3"), 0);
    }

    fn fixture() -> Value {
        serde_json::from_str(FIXTURE_JSON).unwrap()
    }

    fn cases(key: &str) -> Vec<Value> {
        let all = fixture()[key].as_array().unwrap().clone();
        assert!(!all.is_empty(), "{key}");
        all
    }

    fn s(v: &Value) -> &str {
        v.as_str().unwrap()
    }

    fn name(c: &Value) -> &str {
        c["name"].as_str().unwrap()
    }

    #[test]
    fn the_spec_parses() {
        assert_eq!(CLOUD_DEVICE.tiers["s"].active_hours, 60);
        assert_eq!(CLOUD_DEVICE.tiers["m"].sessions, 3);
        assert_eq!(CLOUD_DEVICE.copy.hours_used_up, "Active hours used up · resets {date}");
        assert_eq!(CLOUD_DEVICE.states.len(), CLOUD_DEVICE.transitions.len());
        assert!(crate::contract::DEVICE_KIND_VALUES.contains(&"cloud"));
    }

    #[test]
    fn transition_cases() {
        for c in cases("transitionCases") {
            assert_eq!(transition(s(&c["state"]), s(&c["event"])).as_deref(), c["expected"].as_str(), "{}", name(&c));
        }
    }

    #[test]
    fn restore_cases() {
        for c in cases("restoreCases") {
            let want: RestoreVerdict = serde_json::from_value(c["expected"].clone()).unwrap();
            assert_eq!(restore_retry(c["failures"].as_u64().unwrap() as u32), want, "{}", name(&c));
        }
    }

    #[test]
    fn action_cases() {
        for c in cases("actionCases") {
            let input: CloudActionInput = serde_json::from_value(c.clone()).unwrap();
            let e = &c["expected"];
            let want = if e["ok"].as_bool().unwrap() {
                CloudActionResult::Ok { state: s(&e["state"]).into(), queued: e["queued"].as_bool().unwrap() }
            } else {
                CloudActionResult::Refused { refusal: s(&e["refusal"]).into(), code: s(&e["code"]).into(), message: s(&e["message"]).into() }
            };
            assert_eq!(cloud_action(&input), want, "{}", name(&c));
        }
    }

    #[test]
    fn wake_cases() {
        for c in cases("wakeCases") {
            assert_eq!(wakes(s(&c["trigger"])), c["expected"].as_bool().unwrap(), "{}", name(&c));
        }
    }

    #[test]
    fn suspend_cases() {
        for c in cases("suspendCases") {
            let got = suspend_due(
                s(&c["state"]),
                s(&c["tier"]),
                c["busySessions"].as_u64().unwrap() as u32,
                s(&c["lastActiveAt"]),
                s(&c["now"]),
                c["activeSeconds"].as_u64().unwrap(),
            );
            assert_eq!(got, c["expected"].as_str(), "{}", name(&c));
        }
    }

    #[test]
    fn session_cases() {
        for c in cases("sessionCases") {
            assert_eq!(session_start(s(&c["tier"]), c["busySessions"].as_u64().unwrap() as u32), s(&c["expected"]), "{}", name(&c));
        }
    }

    #[test]
    fn active_cases() {
        for c in cases("activeCases") {
            let spans: Vec<CloudSpan> = serde_json::from_value(c["spans"].clone()).unwrap();
            assert_eq!(active_seconds(&spans, s(&c["periodStart"]), s(&c["now"])), c["expected"].as_u64().unwrap(), "{}", name(&c));
        }
    }

    #[test]
    fn period_and_label_cases() {
        for c in cases("periodCases") {
            assert_eq!(period_end(s(&c["periodStart"])), s(&c["expected"]), "{}", name(&c));
        }
        for c in cases("labelCases") {
            assert_eq!(resets_label(s(&c["date"])), s(&c["expected"]), "{}", name(&c));
        }
    }

    #[test]
    fn egress_cases() {
        for c in cases("egressCases") {
            assert_eq!(egress_mbit(s(&c["tier"]), c["bytes"].as_u64().unwrap()) as u64, c["expected"].as_u64().unwrap(), "{}", name(&c));
        }
    }

    #[test]
    fn usage_cases() {
        for c in cases("usageCases") {
            let want: Vec<UsageRow> = serde_json::from_value(c["expected"].clone()).unwrap();
            let got = usage_rows(
                s(&c["tier"]),
                c["activeSeconds"].as_u64().unwrap(),
                c["diskBytes"].as_u64().unwrap(),
                c["busySessions"].as_u64().unwrap() as u32,
            );
            assert_eq!(got, want, "{}", name(&c));
        }
    }

    #[test]
    fn alert_cases() {
        for c in cases("alertCases") {
            let want: Option<LimitAlert> = serde_json::from_value(c["expected"].clone()).unwrap();
            assert_eq!(limit_alert(s(&c["tier"]), c["activeSeconds"].as_u64().unwrap(), s(&c["periodEnd"])), want, "{}", name(&c));
        }
    }

    #[test]
    fn badge_cases() {
        for c in cases("badgeCases") {
            let want: Option<CloudBadge> = serde_json::from_value(c["expected"].clone()).unwrap();
            assert_eq!(state_badge(s(&c["state"]), c["queued"].as_bool().unwrap()), want, "{}", name(&c));
        }
    }

    #[test]
    fn progress_cases() {
        for c in cases("progressCases") {
            let want: CreateProgress = serde_json::from_value(c["expected"].clone()).unwrap();
            assert_eq!(create_progress(s(&c["state"]), c["step"].as_str(), c["queued"].as_bool().unwrap()), want, "{}", name(&c));
        }
    }

    #[test]
    fn menu_cases() {
        for c in cases("menuCases") {
            let want: Vec<CloudMenuItem> = serde_json::from_value(c["expected"].clone()).unwrap();
            assert_eq!(menu_items(s(&c["state"])), want, "{}", name(&c));
        }
    }

    #[test]
    fn tier_row_cases() {
        for c in cases("tierRowCases") {
            let want: Vec<TierRow> = serde_json::from_value(c["expected"].clone()).unwrap();
            assert_eq!(tier_rows(c["selected"].as_str()), want, "{}", name(&c));
        }
    }

    #[test]
    fn card_cases() {
        for c in cases("cardCases") {
            let got = create_card(c["state"].as_str(), c["step"].as_str(), c["firstPrompt"].as_bool().unwrap());
            assert_eq!(got.key(), s(&c["expected"]), "{}", name(&c));
        }
    }

    #[test]
    fn first_prompt_cases() {
        for c in cases("firstPromptCases") {
            let got = first_prompt(c["starterRepositoryId"].as_str(), c["sessions"].as_u64().unwrap() as u32);
            assert_eq!(got, c["expected"].as_bool().unwrap(), "{}", name(&c));
        }
    }

    #[test]
    fn step_cases() {
        for c in cases("stepCases") {
            let got = next_step(c["step"].as_str(), s(&c["event"]), c["starterTeam"].as_bool().unwrap());
            assert_eq!(got.as_deref(), c["expected"].as_str(), "{}", name(&c));
        }
    }

    #[test]
    fn starter_cases() {
        for c in cases("starterCases") {
            assert_eq!(starter_remote(s(&c["team"])), s(&c["expected"]), "{}", name(&c));
        }
        assert_eq!((CLOUD_DEVICE.starter.name.as_str(), CLOUD_DEVICE.starter.default_branch.as_str()), ("hello", "main"));
    }

    #[test]
    fn plan_cases() {
        for c in cases("planCases") {
            let got = plan_step(c["entitled"].as_bool().unwrap(), c["trialOffered"].as_bool().unwrap());
            assert_eq!(got, c["expected"].as_bool().unwrap(), "{}", name(&c));
        }
    }

    #[test]
    fn login_cases() {
        for c in cases("loginCases") {
            let got = login_reachable(c["online"].as_bool().unwrap(), c["cloudState"].as_str());
            assert_eq!(got, c["expected"].as_bool().unwrap(), "{}", name(&c));
        }
    }

    #[test]
    fn device_sessions_count_ended_ones() {
        let session = |id: &str, device: &str, status: &str| -> crate::rows::SessionRow {
            serde_json::from_value(serde_json::json!({ "id": id, "device_id": device, "status": status })).unwrap()
        };
        let sessions = [session("a", "vm-1", "ended"), session("b", "vm-2", "active")];
        assert_eq!(device_sessions(&sessions, "vm-1"), 1);
        assert_eq!(device_sessions(&sessions, "vm-3"), 0);
        assert!(!first_prompt(Some("r"), device_sessions(&sessions, "vm-1")));
    }

    #[test]
    fn the_specimen_views_parse() {
        let sp = &CLOUD_DEVICE.specimen;
        assert!(sp.create.is_none());
        assert_eq!(sp.progress.as_ref().unwrap().card(false), CreateCard::Progress);
        assert_eq!(sp.cloning.as_ref().unwrap().card(false), CreateCard::Progress);
        assert_eq!(sp.first_prompt.as_ref().unwrap().card(true), CreateCard::FirstPrompt);
        assert_eq!(sp.starter_remote, starter_remote("acme"));
        assert_eq!(sp.queued.as_ref().unwrap().state_badge().unwrap().label, CLOUD_DEVICE.badges["queued"].label);
        assert_eq!(sp.page.as_ref().unwrap().card(false), CreateCard::None);
        assert!(sp.page.as_ref().unwrap().limit_alert().is_none());
        assert!(sp.limit.as_ref().unwrap().limit_alert().is_some());
        assert_eq!(CLOUD_DEVICE.default_tier, "s");
    }

    #[test]
    fn session_alert_cases() {
        for c in cases("sessionAlertCases") {
            let want: SessionAlert = serde_json::from_value(c["expected"].clone()).unwrap();
            let cloud = c["cloud"].as_object().map(|o| (s(&o["tier"]), o["activeSeconds"].as_u64().unwrap(), s(&o["periodEnd"])));
            assert_eq!(session_alert(cloud, c["weeklyAlert"].as_bool().unwrap()), want, "{}", name(&c));
        }
    }

    #[test]
    fn presence_cases() {
        for c in cases("presenceCases") {
            let want: DevicePresence = serde_json::from_value(c["expected"].clone()).unwrap();
            let cloud = c["cloud"].as_object().map(|o| (s(&o["state"]), o["queued"].as_bool().unwrap()));
            assert_eq!(device_presence(c["online"].as_bool().unwrap(), cloud), want, "{}", name(&c));
        }
    }

    #[test]
    fn kind_cases() {
        for c in cases("kindCases") {
            assert_eq!(kind_icon(s(&c["kind"])), s(&c["expected"]), "{}", name(&c));
        }
    }
}
