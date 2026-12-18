//! EXP-481: the Device settings dialog — the desktop twin of the web's
//! `device-settings-dialog.tsx`, opened from a machines row's settings gear
//! (EXP-909: the row's ONE control).
//!
//! EXP-694: the dialog AUTOSAVES, mirroring the web one — there is no Save
//! button anywhere. The name settles for [`NAME_SAVE_DEBOUNCE`] (or commits
//! on blur/Enter); every picker and switch writes on change, the way the
//! default-device toggle always has. One write runs at a time, so a change
//! made mid-flight parks in `queued` and replays off the CONTROLS when the
//! executor frees up. Each section keeps its own write path:
//!
//! | Section        | Write path                                            |
//! |----------------|-------------------------------------------------------|
//! | Name           | `devices.rename` (registry row — works offline)       |
//! | Icon           | `devices.setIcon` (EXP-924: the identity row's picker,|
//! |                | shown optimistically until the shape echoes it)       |
//! | Default        | `devices.setDefault` (EXP-622, own devices only)     |
//! | Sharing        | `devices.setShared` (server-kind own devices only;    |
//! |                | FEED-33: one toggle per team, straight through)       |
//! | Agent defaults | `setLaunchDefaults` (UNCONDITIONAL — a UI edit is     |
//! |                | last-write-wins on both); the OWN device ALSO saves   |
//! |                | settings.json first through [`CodingHub::save_settings`] |
//! | Update         | `devices.requestUpdate` (EXP-909: server devices only,|
//! |                | FEED-36's "Update now…" confirms) — NOT an autosave   |
//! | Remove         | `devices.remove` behind a confirm (EXP-909); the      |
//! |                | dialog closes behind it                               |
//!
//! EXP-1020: ONE layout on the four clients, and ONE column. There is no
//! worktrees section here any more — a machine's worktrees are a LOCAL
//! surface, Settings → Worktrees, which is also the only place that cleans
//! them; the remote `worktree_remove` / `worktree_prune` queue went with it.
//! #EXP-2519: "Remove device" is the page's Danger zone (devices-list.json
//! `dangerZone`), the same band + row as team General's Delete team.
//!
//! Data comes from the SYNCED `devices` collection (never relay presence):
//! defaults stay editable while the machine is offline ("Applies when the
//! device comes online."). EXP-490: the dialog mirrors the LIVE baseline
//! while open — the drafted sections (name and, since EXP-696, the defaults
//! controls) re-seed only while the user has NOT diverged from the previous
//! baseline, so a background delta never stomps a draft; the default-device
//! and sharing switches hold no draft and render straight off the row. A
//! queued agent-CLI update is polled (`devices.getCommand`) until terminal —
//! a failure renders its device-reported message inline.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, px, size, App, AppContext as _, Div, Entity, IntoElement, ParentElement, Render,
    ScrollHandle, SharedString, Styled, Subscription, Task, Window,
};
use gpui_component::{
    button::{ButtonVariant, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState},
    v_flex, ActiveTheme as _, Disableable as _, ElementExt as _, Icon,
};
use sync::Store;

use coding::device_doctor::{DoctorAction, DoctorState};
use coding::CodingAgent;

use crate::coding_flow::CodingHub;
use crate::controls::{glass_input, WebControl as _};
use crate::device_readiness;
use crate::coding_selects::{
    agent_icon, choice_select, effort_choices_for, selected, ChoiceSelect,
};
use crate::icons::registry;
use crate::launch_options::{AgentDefaultsGroup, AgentPill, DefaultsToggle};
use crate::native_dialog::{self, AlertSpec};
use crate::queries;
use crate::surface;

/// EXP-862: the dialog's height CAP, never a fixed height: the window FITS
/// its form (Name, Default device, Sharing, the agent defaults, Remove
/// device) up to this, or 85% of the opener on a short screen, and the stack
/// scrolls inside beyond it ([`DeviceSettingsView::fit_window`]).
const CONTENT_H: f32 = 640.;

/// Queued-command poll cadence while the dialog is open (offline machines
/// keep their commands queued server-side — poll slowly).
const COMMAND_POLL_ONLINE: Duration = Duration::from_secs(2);
const COMMAND_POLL_OFFLINE: Duration = Duration::from_secs(8);

/// EXP-694: the dialog AUTOSAVES — there is no Save button anywhere. Typing
/// settles for this long before the rename goes out (the web dialog's 800ms
/// twin); a blur commits it immediately. Everything else (the pickers, the
/// switches, the sharing row) writes straight through on change.
const NAME_SAVE_DEBOUNCE: Duration = Duration::from_millis(800);

/// Whether a synced devices row reads ONLINE: `last_seen_at` within the
/// contract window of `now_ms`. Negative ages (clock skew — the server
/// stamped ahead of this client's clock) clamp online; unparseable stamps
/// read OFFLINE (fail-closed — an unstartable claim is the safe direction).
pub(crate) fn row_is_online(last_seen_at: Option<&str>, now_ms: i64) -> bool {
    let Some(seen) = last_seen_at.and_then(crate::comments::parse_epoch) else {
        return false;
    };
    now_ms - seen * 1_000 < domain::contract::DEVICE_ONLINE_WINDOW_MS
}

/// EXP-862 — write a value into one of the dialog's hidden selects the way a
/// PICK does, autosave included.
///
/// The agents the defaults editor covers: runnable ∪ signed-out ∪
/// already-configured, in `CodingAgent::ALL` order; an offline/quiet machine
/// falls back to the full set so its defaults stay editable (web parity).
pub(crate) fn editor_agents(
    agents: &[String],
    unauthed: &[String],
    configured: &[String],
) -> Vec<CodingAgent> {
    let known: Vec<CodingAgent> = CodingAgent::ALL
        .into_iter()
        .filter(|agent| {
            agents.iter().any(|id| id == agent.id())
                || unauthed.iter().any(|id| id == agent.id())
                || configured.iter().any(|id| id == agent.id())
        })
        .collect();
    if known.is_empty() {
        CodingAgent::ALL.to_vec()
    } else {
        known
    }
}

/// Open the dialog for a synced devices row (own devices only — the
/// machines menu never offers Edit on teammates' rows).
pub fn open(window: &mut Window, cx: &mut App, device_row_id: String) {
    // #EXP-2549 (settings-nav.json `dialog` OPENING): a device's gear opens
    // the Settings dialog on its page (this device's = This device ›
    // General, another's = `device:<id>`).
    crate::navigation::navigate(window, cx, crate::navigation::Screen::DeviceSettings { device_id: device_row_id });
}

/// One queued command the dialog tracks until terminal.
struct TrackedCommand {
    id: String,
    /// `"login {agent}"` for an EXP-484 sign-in, or `"update {agent}"` for
    /// an agent CLI update —
    /// the inline error/result slot.
    key: String,
}

/// EXP-694: what a section's OPTIMISTIC dedupe advance has to be undone to
/// when its write never lands. The autosave advances the baseline before the
/// tRPC call resolves (so a pick made mid-flight still writes last-wins); a
/// failure has to put it back, or re-committing the SAME value dedupes itself
/// away and the write is never retried. One slot is enough: `run_section`
/// runs exactly one write at a time.
enum SectionRollback {
    Label(String),
    Defaults(Box<coding::Settings>),
    /// EXP-924: the optimistic icon pick. There is nothing to put BACK — the
    /// swatch simply falls off the pick and renders the synced row again.
    Icon,
}

/// EXP-484/694: what THIS install's agent CLIs last reported — the hub's live
/// snapshot, with the doctor's probe standing in before the first collection
/// (a machine with agents installed is never blank). Shared with Settings →
/// Agents, which renders the same account/usage rows for the local machine.
pub(crate) fn own_agent_status(
    cx: &mut App,
) -> (
    coding::agent_accounts::AgentAccounts,
    coding::agent_usage::AgentUsageMap,
) {
    if let Some(demo) = dev_agent_status() {
        return (demo.accounts, demo.usage);
    }
    let hub = CodingHub::global(cx);
    let hub = hub.read(cx);
    let status = hub.agent_status.clone().unwrap_or_default();
    let mut accounts = status.accounts;
    if accounts.is_empty() {
        if let Some(report) = hub.doctor.report.as_ref() {
            accounts = report.agent_accounts(&coding::agent_accounts::now_iso());
        }
    }
    (accounts, status.usage)
}

/// DEV-ONLY `EXP_DEV_AGENT_ACCOUNT` (EXP-698) — stand DEMO agent accounts
/// and demo usage windows in place of whatever this machine actually probed.
///
/// Settings → Agents renders the LOCAL install's own account row, so the
/// shots pipeline (`packages/view-catalog`) was baking the operator's real
/// address and real rate-limit numbers into a committed screenshot. With the
/// variable set the pane never consults the hub at all: no keychain read, no
/// usage fetch, nothing personal to leak. Unset (every real build) this is a
/// no-op.
///
/// EXP-951: the same payload is what this machine REPORTS while the variable
/// is set — `devices.register` ([`crate::steer_wiring`]) and every heartbeat
/// ([`crate::device_sync`]) send it instead of the probe, so the capture
/// host's synced row (the Agents screen's "This device") carries demo logins
/// too, not the operator's.
///
/// EXP-733: the numbers are the SAME ones the stand-in desktop of the shots
/// pipeline reports for the demo machine's synced row
/// (`apps/web/scripts/screenshot-demo.ts` `DEMO_AGENT_STATUS`) — all three
/// agents, so the pane's Codex tab photographs the same machine the
/// web/mobile machine-settings shots do. Each reset carries a few seconds of
/// pad past the label it is meant to print, so the shutter (which fires some
/// seconds after launch) still reads `3h 32m` rather than the minute below.
pub(crate) fn dev_agent_status() -> Option<coding::agent_usage::AgentStatusPayload> {
    use coding::agent_accounts::{AgentAccount, AgentAccounts};
    use coding::agent_usage::{AgentStatusPayload, AgentUsage, AgentUsageMap, UsageWindow};

    let email = std::env::var("EXP_DEV_AGENT_ACCOUNT")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())?;
    let now = chrono::Utc::now();
    let stamp = now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    const COUNTDOWN_PAD_SECONDS: i64 = 45;
    let resets_in = |seconds: i64| {
        Some(
            (now + chrono::Duration::seconds(seconds + COUNTDOWN_PAD_SECONDS))
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        )
    };
    let window = |key: &str, label: &str, percent: u8, resets: i64| UsageWindow {
        key: key.to_string(),
        label: label.to_string(),
        percent,
        resets_at: resets_in(resets),
    };
    // The three windows the pane groups: the 5h session, the weekly
    // all-models bucket and one per-model bucket under it.
    let claude_windows = || {
        vec![
            window("session", "5h", 73, 3 * 3_600 + 32 * 60),
            window("weekly", "Week", 24, 30 * 3_600),
            window("model:fable", "Fable", 38, 30 * 3_600),
        ]
    };

    let mut accounts = AgentAccounts::new();
    let mut usage = AgentUsageMap::new();
    let mut report = |agent: CodingAgent, account_email: Option<String>, plan: &str, windows: Vec<UsageWindow>| {
        let agent_usage = AgentUsage {
            fetched_at: stamp.clone(),
            stale: false,
            windows,
        };
        // Logins are profile rows only: one per agent, the last used one.
        let profile = coding::AgentProfileEntry {
            id: "dede0001".to_string(),
            signed_in: true,
            email: account_email.clone(),
            plan: Some(plan.to_string()),
            active: true,
            checked_at: stamp.clone(),
            health: Some(coding::Health::Ok.as_str().to_string()),
            usage: Some(agent_usage.clone()),
            ..coding::AgentProfileEntry::default()
        };
        accounts.insert(
            agent.id().to_string(),
            AgentAccount {
                signed_in: true,
                email: account_email,
                plan: Some(plan.to_string()),
                checked_at: stamp.clone(),
                profiles: vec![profile],
                ..AgentAccount::default()
            },
        );
        usage.insert(agent.id().to_string(), agent_usage);
    };
    report(CodingAgent::Claude, Some(email.clone()), "max", claude_windows());
    report(
        CodingAgent::Codex,
        Some(email),
        "plus",
        vec![
            window("session", "5h", 41, 2 * 3_600 + 5 * 60),
            window("weekly", "Week", 57, 4 * 86_400 + 9 * 3_600),
        ],
    );
    Some(AgentStatusPayload { accounts, usage })
}

/// EXP-484: tolerant parse of a `{ agent: T }` jsonb column. Entries that do
/// not parse are DROPPED — a client must never brick on a newer (or a
/// corrupt) device's payload.
pub(crate) fn parse_agent_map<T: serde::de::DeserializeOwned>(
    value: Option<&serde_json::Value>,
) -> std::collections::BTreeMap<String, T> {
    let mut out = std::collections::BTreeMap::new();
    let Some(object) = value.and_then(|value| value.as_object()) else {
        return out;
    };
    for (agent, entry) in object {
        if let Ok(parsed) = serde_json::from_value::<T>(entry.clone()) {
            out.insert(agent.clone(), parsed);
        }
    }
    out
}

/// EXP-1236 / NEW-59: the Computer use band's tail while the switch is on:
/// the Computer use model row (`model`, over claude's models), then the Work
/// screen row (`fixtures/work-screen.json`: the same picker row, directly
/// under it; `work_screen` = its picker key over `screens`), as the readiness
/// block's picker rows (`settings::readiness::TAIL_SLOTS`, #EXP-1771 genUI
/// Selects). Shared with the settings bench.
pub(crate) fn computer_use_tail(model: String, work_screen: String, screens: &[domain::work_screen::WorkScreenOption]) -> Vec<device_readiness::TailPicker> {
    let models = crate::coding_selects::model_choices_for(CodingAgent::Claude).iter().map(|(label, value)| (label.to_string(), value.to_string())).collect();
    let screens = screens.iter().map(|option| (option.label.clone(), crate::coding_selects::work_screen_value(option.value.as_deref()).to_string())).collect();
    vec![device_readiness::TailPicker { value: model, options: models }, device_readiness::TailPicker { value: work_screen, options: screens }]
}

/// #EXP-2524: the genUI block's pick event (a `change` of either Select).
pub(crate) const EVENT_GENUI_PICK: &str = "deviceGenuiPick";

fn genui_options(options: &[domain::genui_model::Choice]) -> Vec<serde_json::Value> {
    options
        .iter()
        .map(|option| {
            let mut node = serde_json::json!({"label": option.label, "value": option.value, "disabled": option.disabled});
            if let Some(description) = &option.description {
                node["description"] = serde_json::json!(description);
            }
            node
        })
        .collect()
}

/// #EXP-2524 (genui-model.json LAYOUT): the genUI block as ONE document,
/// drawn directly after the readiness block's Computer use band: a Section
/// with the block's icon, the notice as an Alert, the model as ONE `row`
/// Select (the Computer use model row's component), the fallback as one more
/// `row` Select while the model is on.
pub(crate) fn genui_tree(view: &domain::genui_model::View) -> serde_json::Value {
    use domain::genui_model::test_id;
    let mut children = Vec::new();
    if let Some(notice) = &view.notice {
        children.push(serde_json::json!({
            "id": test_id("notice"),
            "component": "Alert",
            "props": {"type": notice.kind, "title": notice.title, "message": notice.message},
        }));
    }
    let select = |id: &str, slot: &str, label: &str, description: Option<&str>, value: &str, disabled: bool, options: &[domain::genui_model::Choice]| {
        let mut props = serde_json::json!({
            "triggerVariant": "row", "label": label, "name": slot, "value": value, "disabled": disabled,
            "options": genui_options(options), "popupMinWidth": eui_core::layout::SELECT_ROW_POPUP_WIDTH,
        });
        if let Some(description) = description {
            props["description"] = serde_json::json!(description);
        }
        serde_json::json!({"id": id, "component": "Select", "props": props,
            "on": {"change": {"event": {"name": EVENT_GENUI_PICK, "context": {"slot": slot}}}}})
    };
    let model = &view.model;
    children.push(select(test_id("model"), "model", &model.label, None, &model.value, model.disabled, &model.options));
    if let Some(fallback) = &view.fallback {
        children.push(select(test_id("fallback"), "fallback", &fallback.title, Some(&fallback.subtitle), &fallback.value, fallback.disabled, &fallback.options));
    }
    serde_json::json!({"id": test_id("section"), "component": "Section", "props": {"title": view.title, "icon": view.icon}, "children": children})
}

/// #EXP-2524: a pick of [`genui_tree`]'s Selects onto the two drafts (the
/// model's Off = absent; the fallback stores what was picked). `false` = not
/// a pick (another event, or the Select's open/close `change` without a
/// value).
pub(crate) fn apply_genui_pick(
    name: &str,
    context: &serde_json::Value,
    payload: Option<&serde_json::Value>,
    model: &mut Option<String>,
    fallback: &mut Option<String>,
) -> bool {
    if name != EVENT_GENUI_PICK {
        return false;
    }
    let Some(value) = payload.and_then(|payload| payload.get("value")).and_then(|value| value.as_str()) else {
        return false;
    };
    match context.get("slot").and_then(|slot| slot.as_str()) {
        Some("model") => *model = (value != domain::genui_model::off()).then(|| value.to_string()),
        Some("fallback") => *fallback = Some(value.to_string()),
        _ => return false,
    }
    true
}

/// A REMOTE row's defaults baseline: its `launch_defaults` clamped onto a
/// default Settings (remote_admin's apply, the same clamp the device itself
/// runs). S-3: no plan-mode default.
fn remote_baseline(launch_defaults: Option<&serde_json::Value>) -> coding::Settings {
    let mut seeded = coding::Settings::default();
    if let Some(value) = launch_defaults {
        if let Ok(patch) = serde_json::from_value::<coding::DefaultsPatch>(value.clone()) {
            coding::apply_defaults_patch(&mut seeded, &patch);
        }
    }
    seeded
}

/// #EXP-2549 (settings-nav.json `dialog` `this-device`): which part of a
/// device's settings page a [`DeviceSettingsView`] draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DevicePart {
    /// The whole page (another own device, the old page).
    All,
    /// This device › General: everything but the CI runner and Models.
    General,
    /// This device › CI runner: the runner section alone.
    Runner,
}

pub struct DeviceSettingsView {
    device_row_id: String,
    /// The steer device id (the tRPC target) — snapshotted at seed.
    device_id: String,
    /// This install's own device row (defaults edit locally through the hub).
    own: bool,
    name_input: Entity<InputState>,
    /// EXP-924: the glyph picked in this dialog but not yet echoed back by the
    /// `devices` shape — the swatch's optimistic value. `None` = show the
    /// row's (resolved) icon.
    icon_pick: Option<&'static str>,
    // -- per-agent defaults drafts (the AgentsPane control set, minus paths) --
    model_select: ChoiceSelect,
    effort_select: ChoiceSelect,
    codex_model_select: ChoiceSelect,
    codex_effort_select: ChoiceSelect,
    /// EXP-1005: `Settings.auto_rotate_accounts` (claude-only).
    claude_auto_rotate: bool,
    /// EXP-1196: `Settings.computer_use` — the DEVICE's switch (no agent
    /// tab owns it), saved with the launch defaults it syncs in.
    computer_use: bool,
    /// EXP-1236: `Settings.computer_use_model` — the alias the run's
    /// screen-driving subagents run on; the picker row under the switch,
    /// shown only while it is on, saved through the same defaults write.
    computer_use_model_select: ChoiceSelect,
    /// NEW-59: `Settings.computer_use_display_id` — the Work screen picker row
    /// under the model row (same group, same picker row, only while the
    /// switch is on). Its options follow the machine's reported displays
    /// (`doctor.displays`); [`Self::work_screen_options`] = the listed ones.
    work_screen_select: ChoiceSelect,
    work_screen_options: Vec<domain::work_screen::WorkScreenOption>,
    /// #EXP-2524: `Settings.genui_model` (None = Off) and
    /// `Settings.genui_fallback` (None = the default), saved with the launch
    /// defaults like `computer_use`.
    genui_model: Option<String>,
    genui_fallback: Option<String>,
    /// #EXP-2524: the genUI block's document ([`genui_tree`]).
    genui_view: Entity<eui_gpui::view::SurfaceView>,
    genui_last: serde_json::Value,
    agent_tab: CodingAgent,
    editor_agents: Vec<CodingAgent>,
    /// The current baseline as a Settings value (drafts overlay it): the
    /// clamped launch_defaults column, kept LIVE by [`Self::resync`]. EXP-694
    /// autosave keys off drafted != seeded — a programmatic control rewrite
    /// (a resync, a rebuilt select) can therefore never echo back as a write.
    seeded: coding::Settings,
    /// The row label at the last (re)seed — the "has the user diverged?"
    /// reference for the name input.
    seeded_label: String,
    /// EXP-694: the label the autosave last SENT — the dedupe that keeps a
    /// debounce landing next to a blur (or a resync echo) from writing the
    /// same value twice.
    last_saved_label: String,
    /// The pending debounced rename (dropping it cancels — the shell's
    /// `queue_save_*` idiom).
    name_save: Option<Task<()>>,
    // -- section state --
    busy_section: Option<&'static str>,
    /// EXP-694: the dedupe baseline the in-flight section advanced past, under
    /// the section it belongs to — restored when THAT section's write fails,
    /// so the same value stays retryable.
    rollback: Option<(&'static str, SectionRollback)>,
    /// EXP-694: sections whose autosave arrived while another write was in
    /// flight ([`Self::run_section`] runs one at a time) — replayed when it
    /// lands, so no change is ever silently dropped.
    queued: Vec<&'static str>,
    /// EXP-696 (OWN device only): the `defaults_wire` value the row write
    /// still owes the server after the local save. Held here rather than
    /// re-derived on replay because the own-device baseline is adopted
    /// immediately — a replay reading the controls would short-circuit as
    /// "nothing drafted" and drop the write.
    pending_push: Option<serde_json::Value>,
    /// The sections whose last write failed (FEED-79: each failure was a
    /// toast). Kept because a standing failure re-arms the next commit.
    section_errors: HashMap<String, SharedString>,
    /// A finished command's device-reported SUCCESS message, per key — the
    /// per-agent Update rows show theirs ("Claude Code updated: …") where a
    /// worktree removal shows nothing (its row simply vanishes).
    section_notes: HashMap<String, SharedString>,
    tracked: Vec<TrackedCommand>,
    polling: bool,
    /// EXP-909: what the Update section compares this device's version
    /// against — the instance's informational `CLIENT_LATEST_VERSION_CLI`,
    /// fetched ONCE per dialog (instance config, not device state).
    latest_cli: Option<String>,
    /// The one-shot guard for [`Self::ensure_latest_loaded`].
    latest_requested: bool,
    /// A `devices.requestUpdate` in flight — the synced `update_requested_at`
    /// takes the state over the moment the write lands.
    update_busy: bool,
    /// A `devices.remove` in flight.
    remove_busy: bool,
    /// #EXP-1770: this machine's readiness block (the shared document).
    readiness: Entity<crate::settings::readiness::ReadinessBlock>,
    /// #EXP-1804: the machine's CI runner section (runner-settings.json).
    runner: Entity<crate::ci_run::RunnerSection>,
    /// #EXP-2248: the machine's Models block (device-models.json), after the
    /// runner section.
    models: Entity<crate::device_models::ModelsSection>,
    /// #EXP-2582: the device's job queue (devices-list.json `lanes`).
    lanes: Entity<crate::device_lanes::LanesSection>,
    /// #EXP-2231 (device-sandbox.json): the Sandbox group under Sharing.
    sandbox: Entity<crate::device_sandbox::SandboxSection>,
    /// #EXP-2161: a `devices.setAssistantTeam` in flight, and the members
    /// running their Assistant here (Sharing's `copy.members`).
    assistants_busy: bool,
    members: Entity<crate::member_spaces::MemberSpacesList>,
    /// EXP-909: the remove landed — the row this dialog configures is gone,
    /// so the dialog closes on the next frame.
    removed: bool,
    /// The stack's scroll position (view state, so a re-render — every
    /// autosave, every heartbeat resync — keeps it).
    settings_scroll: ScrollHandle,
    /// The fit cap ([`CONTENT_H`] or 85% of the opener).
    max_height: gpui::Pixels,
    /// The form's measured height and the scroll pane's, for
    /// [`Self::fit_window`].
    content_h: Rc<std::cell::Cell<gpui::Pixels>>,
    body_h: Rc<std::cell::Cell<gpui::Pixels>>,
    /// The content height the window was last fitted to.
    fitted: Option<gpui::Pixels>,
    /// #EXP-2027 (sidebar-tree.json): the body hosted as a PAGE in the
    /// content card ([`crate::device_page::DeviceSettingsPage`]): no window
    /// fit, no scroll pane of its own, a Remove goes back instead of closing.
    page: bool,
    /// #EXP-2549: what of the page this view draws (the Settings dialog
    /// splits THIS device's page into General and CI runner).
    part: DevicePart,
    _subscriptions: Vec<Subscription>,
}

impl DeviceSettingsView {
    fn new(device_row_id: String, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let collections = Store::global(cx).collections().clone();
        let row = collections
            .devices
            .read(cx)
            .get(&device_row_id)
            .cloned()
            .unwrap_or_else(|| domain::rows::DeviceRow {
                id: device_row_id.clone(),
                user_id: None,
                device_id: None,
                label: None,
                kind: None,
                icon: None,
                platform: None,
                version: None,
                agents: None,
                caps: None,
                unauthed_agents: None,
                acp_agents: None,
                launch_defaults: None,
                launch_defaults_updated_at: None,
                agent_accounts: None,
                agent_usage: None,
                agent_usage_at: None,
                doctor: None,
                active_sessions: None,
                last_seen_at: None,
                shared_team_ids: Vec::new(),
                assistant_team_ids: Vec::new(),
                space_host_id: None,
                space_team_id: None,
                is_default: None,
                update_requested_at: None,
                runner: None,
                models: None,
                sandbox: false,
                sandbox_hosts: Vec::new(),
                created_at: None,
                updated_at: None,
            });
        let device_id = row.device_id.clone().unwrap_or_default();
        let own = device_id
            == steer::persistent_device_id(&crate::session::AuthContext::global(cx).data_dir);

        let (seeded, editor_agents) = Self::baseline_for(&row, own, cx);

        let name_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Machine name");
            state.set_value(row.label.clone().unwrap_or_default(), window, cx);
            state
        });
        // ONE model select component for every model row (all four
        // models, no default row).
        let model_select = crate::coding_selects::model_select(CodingAgent::Claude, &seeded.claude_model, window, cx);
        let effort_select = choice_select(
            effort_choices_for(CodingAgent::Claude),
            &seeded.claude_effort,
            window,
            cx,
        );
        let codex_model_select = crate::coding_selects::model_select(CodingAgent::Codex, &seeded.codex_model, window, cx);
        let codex_effort_select = choice_select(
            effort_choices_for(CodingAgent::Codex),
            &seeded.codex_effort,
            window,
            cx,
        );
        let computer_use_model_select =
            crate::coding_selects::model_select(CodingAgent::Claude, &seeded.computer_use_model, window, cx);
        let work_screen_displays = Self::displays_for(Some(&row), own, cx);
        let space_offered = Self::space_offered_for(Some(&row), own, cx);
        let work_screen_options = domain::work_screen::work_screen_options(
            &work_screen_displays,
            seeded.computer_use_display_id.as_deref(),
            space_offered,
        );
        let work_screen_select = crate::coding_selects::work_screen_select(
            &work_screen_displays,
            seeded.computer_use_display_id.as_deref(),
            space_offered,
            window,
            cx,
        );

        let mut subscriptions = vec![
            // EXP-490: a devices delta re-renders AND mirrors the new
            // baseline into the controls while the dialog is open.
            cx.observe_in(&collections.devices, window, |this: &mut Self, _, window, cx| {
                this.resync(window, cx);
                cx.notify();
            }),
        ];
        if own {
            // The own device's baseline is the hub settings (fresher than the
            // row) — and device_sync now converges those in ~a tick, so this
            // is the live-update feed for the own-device dialog.
            let hub = CodingHub::global(cx);
            subscriptions.push(cx.observe_in(
                &hub,
                window,
                |this: &mut Self, _, window, cx| {
                    this.resync(window, cx);
                    cx.notify();
                },
            ));
        }
        for select in [
            &model_select,
            &effort_select,
            &codex_model_select,
            &codex_effort_select,
            &computer_use_model_select,
            &work_screen_select,
        ] {
            // EXP-694 autosave: a picked value IS the save (the guard in
            // `save_defaults` swallows the programmatic rewrites).
            subscriptions.push(cx.observe(select, |this: &mut Self, _, cx| {
                this.save_defaults(cx);
                cx.notify();
            }));
        }
        // EXP-694: the name saves debounced while typing and immediately on
        // blur / Enter — no Save button.
        subscriptions.push(cx.subscribe(&name_input, |this: &mut Self, _, event: &InputEvent, cx| {
            match event {
                InputEvent::Change => this.queue_name_save(cx),
                InputEvent::Blur | InputEvent::PressEnter { .. } => {
                    this.name_save = None;
                    this.save_name(cx);
                }
                InputEvent::Focus => {}
            }
        }));
        // EXP-694: the debounce's other half. The dialog is a native window —
        // Escape, the titlebar ✕ and the opener-died sweep all just
        // `remove_window`, and none of them fires a blur — so a rename typed
        // inside the 800ms would be dropped on the floor. Flush it as the view
        // is released (the web dialog's unmount flush / iOS's `.onDisappear`).
        cx.on_release(|this, cx| this.flush_pending_name(cx)).detach();
        // #EXP-2524: the genUI block's picks set the drafts and save.
        let genui_view = {
            let weak = cx.entity().downgrade();
            let on_action: Rc<dyn Fn(eui_gpui::host::ActionEvent, &mut App)> = Rc::new(move |event, cx| {
                let _ = weak.update(cx, |this, cx| this.on_genui_event(&event, cx));
            });
            crate::ci_run::mount("device-genui", on_action, window, cx)
        };

        Self {
            device_row_id,
            device_id,
            own,
            name_input,
            icon_pick: None,
            model_select,
            effort_select,
            codex_model_select,
            codex_effort_select,
            claude_auto_rotate: seeded.auto_rotate_accounts,
            computer_use: seeded.computer_use,
            computer_use_model_select,
            work_screen_select,
            work_screen_options,
            genui_model: seeded.genui_model.clone(),
            genui_fallback: seeded.genui_fallback.clone(),
            genui_view,
            genui_last: serde_json::Value::Null,
            agent_tab: seeded.default_agent,
            editor_agents,
            seeded_label: row.label.clone().unwrap_or_default(),
            last_saved_label: row.label.clone().unwrap_or_default(),
            name_save: None,
            seeded,
            busy_section: None,
            rollback: None,
            queued: Vec::new(),
            pending_push: None,
            section_errors: HashMap::new(),
            section_notes: HashMap::new(),
            tracked: Vec::new(),
            polling: false,
            latest_cli: None,
            latest_requested: false,
            update_busy: false,
            remove_busy: false,
            readiness: cx.new(|cx| crate::settings::readiness::ReadinessBlock::new("device-readiness", window, cx)),
            runner: cx.new(|cx| crate::ci_run::RunnerSection::new("device-runner", window, cx)),
            models: cx.new(|cx| crate::device_models::ModelsSection::new("device-models", window, cx)),
            lanes: cx.new(|cx| crate::device_lanes::LanesSection::new("device-lanes", window, cx)),
            sandbox: cx.new(|cx| crate::device_sandbox::SandboxSection::new("device-sandbox-hosts", window, cx)),
            assistants_busy: false,
            members: cx.new(|cx| crate::member_spaces::MemberSpacesList::new(window, cx)),
            removed: false,
            settings_scroll: ScrollHandle::new(),
            max_height: px(CONTENT_H),
            content_h: Rc::default(),
            body_h: Rc::default(),
            fitted: None,
            page: false,
            part: DevicePart::All,
            _subscriptions: subscriptions,
        }
    }

    /// #EXP-2549: `part` of the page (the Settings dialog's This device ›
    /// General / CI runner, or another device's whole page).
    pub(crate) fn new_part(device_row_id: String, part: DevicePart, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let mut view = Self::new_page(device_row_id, window, cx);
        view.part = part;
        view
    }

    /// #EXP-2027: the same body for the device settings PAGE.
    pub(crate) fn new_page(device_row_id: String, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let mut view = Self::new(device_row_id, window, cx);
        view.page = true;
        view
    }

    // -- data ------------------------------------------------------------------

    fn row(&self, cx: &App) -> Option<domain::rows::DeviceRow> {
        Store::global(cx)
            .collections()
            .devices
            .read(cx)
            .get(&self.device_row_id)
            .cloned()
    }

    fn online(&self, cx: &App) -> bool {
        self.row(cx)
            .map(|row| {
                row_is_online(
                    row.last_seen_at.as_deref(),
                    chrono::Utc::now().timestamp_millis(),
                )
            })
            .unwrap_or(false)
    }

    /// The dialog's defaults baseline for a row: the server-authoritative
    /// launch_defaults clamped onto a default Settings (remote_admin's apply,
    /// the same clamp the device itself runs). Own devices read the LIVE hub
    /// settings instead: the file is right here and fresher than the row.
    fn baseline_for(
        row: &domain::rows::DeviceRow,
        own: bool,
        cx: &mut App,
    ) -> (coding::Settings, Vec<CodingAgent>) {
        let mut seeded = if own {
            CodingHub::global(cx).read(cx).settings.clone()
        } else {
            remote_baseline(row.launch_defaults.as_ref())
        };
        // #FEED-164 TWINS UPGRADE: an old twin id reads as the twin it named.
        if let Some(stored) = seeded.computer_use_display_id.clone() {
            let displays = Self::displays_for(Some(row), own, cx);
            let ids: Vec<&str> = displays.iter().map(|display| display.id.as_str()).collect();
            if let Some(id) = coding::computer::picked_display_id(&ids, &stored) {
                seeded.computer_use_display_id = Some(id.to_string());
            }
        }
        let configured: Vec<String> = row
            .launch_defaults
            .as_ref()
            .and_then(|value| value.get("agents"))
            .and_then(|agents| agents.as_object())
            .map(|agents| agents.keys().cloned().collect())
            .unwrap_or_default();
        let editor_agents =
            editor_agents(&row.agent_ids(), &row.unauthed_agent_ids(), &configured);
        if !editor_agents.contains(&seeded.default_agent) {
            seeded.default_agent = editor_agents.first().copied().unwrap_or_default();
        }
        (seeded, editor_agents)
    }

    /// NEW-59: the machine's doctor: own = the live local doctor, remote =
    /// the synced row's.
    fn doctor_for(
        row: Option<&domain::rows::DeviceRow>,
        own: bool,
        cx: &mut App,
    ) -> Option<coding::device_doctor::DeviceDoctor> {
        if own {
            CodingHub::global(cx).read(cx).doctor.device.clone()
        } else {
            device_readiness::parse(row.and_then(|row| row.doctor.as_ref()))
        }
    }

    /// #EXP-1514: whether the machine offers an agent space (its doctor's
    /// `agent_space` row is `ok`), what lists the space in the Work screen
    /// picker.
    fn space_offered_for(row: Option<&domain::rows::DeviceRow>, own: bool, cx: &mut App) -> bool {
        Self::doctor_for(row, own, cx).is_some_and(|doctor| {
            domain::work_screen::space_offered(
                doctor.items.iter().map(|item| (item.key.as_str(), item.state == DoctorState::Ok)),
            )
        })
    }

    /// NEW-59: the machine's reported displays (`doctor.displays`).
    fn displays_for(
        row: Option<&domain::rows::DeviceRow>,
        own: bool,
        cx: &mut App,
    ) -> Vec<domain::work_screen::WorkScreenDisplay> {
        Self::doctor_for(row, own, cx)
            .map(|doctor| {
                doctor
                    .displays
                    .iter()
                    // #FEED-161: a build before ids reports no pickable id.
                    .filter(|display| !display.id.is_empty())
                    .map(|display| domain::work_screen::WorkScreenDisplay {
                        id: display.id.clone(),
                        number: display.number,
                        width: display.width,
                        height: display.height,
                        primary: display.primary,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// NEW-59: re-list the Work screen options when the reported displays
    /// (or the pick a gone display keeps listed, or #EXP-1514 the space
    /// offer) moved, and select `pick`.
    fn refresh_work_screen(
        &mut self,
        row: Option<&domain::rows::DeviceRow>,
        pick: Option<&str>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let displays = Self::displays_for(row, self.own, cx);
        let space_offered = Self::space_offered_for(row, self.own, cx);
        let options = domain::work_screen::work_screen_options(&displays, pick, space_offered);
        let value = crate::coding_selects::work_screen_value(pick);
        let listed = self.work_screen_select.read(cx).selected_value().cloned();
        if options == self.work_screen_options && listed.as_ref() == Some(&value) {
            return;
        }
        let items = crate::coding_selects::work_screen_items(&displays, pick, space_offered);
        self.work_screen_options = options;
        self.work_screen_select.update(cx, |select, cx| {
            select.set_items(items, window, cx);
            select.set_selected_value(&value, window, cx);
        });
    }

    /// EXP-490: mirror the live baseline into the open dialog — the name
    /// input and (EXP-696) the defaults controls re-seed only while the user
    /// has NOT diverged from the previous baseline, so a background delta can
    /// never stomp a draft. (FEED-33: the sharing switches render straight
    /// off the row, like the default-device toggle, so they need no seed.)
    ///
    /// EXP-696: the defaults half used to rewrite UNCONDITIONALLY. On the
    /// OWN device that fires on every `CodingHub` notify — a doctor re-run,
    /// an agent-usage probe, a settings save from another pane — and each
    /// one replayed the old baseline over the user's in-flight pick, so an
    /// edit to the machine you are sitting at appeared not to stick. The
    /// divergence guard here is the same one the two sections above have
    /// always had.
    fn resync(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(row) = self.row(cx) else {
            return; // row deleted — nothing to mirror
        };

        // EXP-924: the optimistic pick stands only until the row says the
        // same thing — the write landed, so the swatch renders the SYNCED
        // value from here on (a failed write drops the pick instead).
        if self.icon_pick.is_some()
            && self.icon_pick == Some(crate::icons::device_icon_name(
                row.icon.as_deref(),
                row.is_server(),
            ))
        {
            self.icon_pick = None;
        }

        let label = row.label.clone().unwrap_or_default();
        if label != self.seeded_label {
            if self.name_input.read(cx).value().trim() == self.seeded_label.trim() {
                self.name_input
                    .update(cx, |input, cx| input.set_value(label.clone(), window, cx));
                self.last_saved_label = label.clone();
            }
            self.seeded_label = label;
        }

        // NEW-59: the reported displays move with the doctor, not the
        // baseline: re-list them around the current pick first.
        let pick = crate::coding_selects::selected_work_screen(&self.work_screen_select, cx);
        self.refresh_work_screen(Some(&row), pick.as_deref(), window, cx);

        let (baseline, editor_agents) = Self::baseline_for(&row, self.own, cx);
        if baseline == self.seeded && editor_agents == self.editor_agents {
            return;
        }
        // The tab strip follows the machine's advertisement either way — it
        // is presentation, not a draft.
        self.editor_agents = editor_agents;
        // EXP-696: the user has an unsaved (or failed-and-retryable) pick on
        // screen that the incoming baseline does not already match — leave
        // it, exactly as the name input does.
        // `self.seeded` is deliberately NOT advanced: the standing draft
        // stays different from the baseline, so its next commit still goes
        // out. (A draft that HAPPENS to equal the new baseline falls through
        // and simply adopts it.)
        let drafted = self.drafted(cx);
        if drafted != self.seeded && drafted != baseline {
            if !self.editor_agents.contains(&self.agent_tab) {
                self.agent_tab = drafted.default_agent;
            }
            cx.notify();
            return;
        }
        for (select, value) in [
            (&self.model_select, baseline.claude_model.clone()),
            (&self.effort_select, baseline.claude_effort.clone()),
            (&self.codex_model_select, baseline.codex_model.clone()),
            (&self.codex_effort_select, baseline.codex_effort.clone()),
            (
                &self.computer_use_model_select,
                baseline.computer_use_model.clone(),
            ),
        ] {
            select.update(cx, |select, cx| {
                select.set_selected_value(&SharedString::from(value), window, cx)
            });
        }
        self.claude_auto_rotate = baseline.auto_rotate_accounts;
        self.computer_use = baseline.computer_use;
        self.genui_model = baseline.genui_model.clone();
        self.genui_fallback = baseline.genui_fallback.clone();
        self.refresh_work_screen(Some(&row), baseline.computer_use_display_id.as_deref(), window, cx);
        if !self.editor_agents.contains(&self.agent_tab) {
            self.agent_tab = baseline.default_agent;
        }
        self.seeded = baseline;
        cx.notify();
    }

    /// The drafted launch defaults: the seed baseline with the control
    /// values overlaid (only launch-default fields matter downstream).
    fn drafted(&self, cx: &App) -> coding::Settings {
        // EXP-1158: `default_agent` is the machine's LAST USED agent — only
        // the device writes it, so the draft carries the baseline's.
        let mut drafted = self.seeded.clone();
        drafted.claude_model = selected(&self.model_select, cx);
        drafted.claude_effort = selected(&self.effort_select, cx);
        drafted.codex_model = selected(&self.codex_model_select, cx);
        drafted.codex_effort = selected(&self.codex_effort_select, cx);
        drafted.auto_rotate_accounts = self.claude_auto_rotate;
        drafted.computer_use = self.computer_use;
        drafted.computer_use_model = selected(&self.computer_use_model_select, cx);
        drafted.computer_use_display_id =
            crate::coding_selects::selected_work_screen(&self.work_screen_select, cx);
        drafted.genui_model = self.genui_model.clone();
        drafted.genui_fallback = self.genui_fallback.clone();
        drafted
    }

    /// #EXP-2524: a pick in the genUI block lands in its draft and saves
    /// through the launch defaults (EXP-694 autosave), like the Computer use
    /// switch; the Selects' open/close `change` (no value) is ignored.
    fn on_genui_event(&mut self, event: &eui_gpui::host::ActionEvent, cx: &mut gpui::Context<Self>) {
        if apply_genui_pick(&event.name, &event.context, event.payload.as_ref(), &mut self.genui_model, &mut self.genui_fallback) {
            self.save_defaults(cx);
            cx.notify();
        }
    }

    /// #EXP-2524: the genUI block's context for this dialog's machine.
    fn genui_context(
        &self,
        row: Option<&domain::rows::DeviceRow>,
        online: bool,
        mine: bool,
        cx: &mut App,
    ) -> domain::genui_model::Context {
        let claude_signed_in = if self.own {
            serde_json::to_value(own_agent_status(cx).0)
                .is_ok_and(|accounts| domain::genui_model::claude_signed_in(Some(&accounts)))
        } else {
            domain::genui_model::claude_signed_in(row.and_then(|row| row.agent_accounts.as_ref()))
        };
        domain::genui_model::Context {
            settings: domain::genui_model::GenuiSettings {
                genui_model: self.genui_model.clone(),
                genui_fallback: self.genui_fallback.clone(),
            },
            // #EXP-2302: the owner sees the device's private `ui` models
            // (its own report on this machine) and the peer rows.
            models: if self.own {
                crate::device_models::ModelsSection::own_report(cx)
                    .or_else(|| domain::device_models::DeviceModels::parse(row.and_then(|row| row.models.as_ref())))
            } else if mine {
                row.and_then(|row| crate::private_models::merged(row, true, cx))
            } else {
                domain::device_models::DeviceModels::parse(row.and_then(|row| row.models.as_ref()))
            },
            peers: mine.then(|| {
                crate::private_models::refresh(cx);
                crate::private_models::peers(row.and_then(|row| row.device_id.as_deref()), cx)
            }),
            claude_signed_in,
            local: self.own,
            owner: mine,
            online,
            capable: self.own
                || row.is_some_and(|row| row.cap_ids().iter().any(|cap| cap == coding::doctor::GENUI_MODEL_CAP)),
            device: row
                .and_then(|row| row.label.clone())
                .filter(|label| !label.trim().is_empty())
                .unwrap_or_else(|| self.device_id.clone()),
        }
    }

    /// #EXP-2524: the genUI block (genui-model.json LAYOUT), directly after
    /// the readiness block's Computer use band.
    fn render_genui(
        &mut self,
        row: Option<&domain::rows::DeviceRow>,
        online: bool,
        mine: bool,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::AnyElement {
        let ctx = self.genui_context(row, online, mine, cx);
        let tree = genui_tree(&domain::genui_model::genui_model_view(&ctx));
        crate::ci_run::show(&self.genui_view, &mut self.genui_last, tree, cx);
        div().w_full().min_w_0().child(self.genui_view.clone()).into_any_element()
    }

    /// EXP-1236: the Computer use model picker row — under the readiness
    /// block's Computer use band (the switch and its permission rows) — and
    /// NEW-59 the Work screen picker row under it, drawn only while the
    /// switch is on. The selects' observers save a pick through the launch
    /// defaults, like the switch.
    fn computer_use_rows(&self, cx: &App) -> Vec<device_readiness::TailPicker> {
        if !self.computer_use {
            return Vec::new();
        }
        computer_use_tail(selected(&self.computer_use_model_select, cx), selected(&self.work_screen_select, cx), &self.work_screen_options)
    }

    /// #EXP-1771: a pick in one of [`Self::computer_use_rows`] lands in its
    /// select, whose observer saves it (EXP-694 autosave).
    fn computer_use_pick(cx: &gpui::Context<Self>) -> device_readiness::PickHandler {
        let view = cx.entity().downgrade();
        Rc::new(move |slot, value, window, cx| {
            let _ = view.update(cx, |this, cx| {
                let select = if slot == 0 { this.computer_use_model_select.clone() } else { this.work_screen_select.clone() };
                select.update(cx, |select, cx| {
                    select.set_selected_value(&SharedString::from(value), window, cx);
                    cx.notify();
                });
            });
        })
    }

    fn set_error(&mut self, key: impl Into<String>, message: Option<SharedString>, cx: &mut App) {
        let key = key.into();
        match message {
            // FEED-79: a failed section write is the error toast, titled by
            // what the section does.
            Some(message) => {
                let (verb, thing) = section_failure(&key);
                crate::action_error::failed_action(verb, &thing, Some(message.to_string()), cx);
                self.section_errors.insert(key, message);
            }
            None => {
                self.section_errors.remove(&key);
            }
        }
    }

    /// Put back the dedupe baseline this section advanced optimistically — a
    /// write that never went out (or came back failed) must leave the value
    /// retryable (the web `runSection`'s catch twin). A slot belonging to
    /// another section is left alone: its own write is still in flight.
    fn roll_back(&mut self, section: &'static str) {
        if self.rollback.as_ref().map(|(owner, _)| *owner) != Some(section) {
            return;
        }
        match self.rollback.take() {
            Some((_, SectionRollback::Label(label))) => self.last_saved_label = label,
            Some((_, SectionRollback::Defaults(seeded))) => self.seeded = *seeded,
            Some((_, SectionRollback::Icon)) => self.icon_pick = None,
            None => {}
        }
    }

    /// Run one section's mutation on the background executor; inline error
    /// on failure (per-section commit — the web `runSection` twin).
    fn run_section(
        &mut self,
        section: &'static str,
        op: impl FnOnce(&api::TrpcClient) -> Result<(), api::ApiError> + Send + 'static,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.busy_section.is_some() {
            self.roll_back(section);
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            self.roll_back(section);
            return;
        };
        self.busy_section = Some(section);
        self.set_error(section, None, cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { op(&trpc) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy_section = None;
                match result {
                    // Landed — the optimistic baseline IS the truth now.
                    Ok(()) => {
                        if this.rollback.as_ref().map(|(owner, _)| *owner) == Some(section) {
                            this.rollback = None;
                        }
                    }
                    Err(err) => {
                        this.set_error(section, Some(err.user_message().into()), cx);
                        this.roll_back(section);
                    }
                }
                this.drain_queued(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// EXP-694: park a section whose autosave arrived mid-write (once — the
    /// replay reads the CONTROLS, so the latest value goes out either way).
    fn queue_section(&mut self, section: &'static str) {
        if !self.queued.contains(&section) {
            self.queued.push(section);
        }
    }

    /// Replay the oldest parked section now that the executor is free; its
    /// own completion drains the next one.
    fn drain_queued(&mut self, cx: &mut gpui::Context<Self>) {
        if self.queued.is_empty() {
            return;
        }
        match self.queued.remove(0) {
            "name" => self.save_name(cx),
            "icon" => self.commit_icon(cx),
            "defaults" => self.save_defaults(cx),
            _ => {}
        }
    }

    // -- section commits -------------------------------------------------------

    /// EXP-694: hold the rename until the typing settles ([`NAME_SAVE_DEBOUNCE`]);
    /// a newer keystroke replaces (and so cancels) the pending task.
    fn queue_name_save(&mut self, cx: &mut gpui::Context<Self>) {
        self.name_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NAME_SAVE_DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| this.save_name(cx));
        }));
    }

    /// EXP-694: pay out what the debounce still owes as the dialog goes away.
    /// TAKING the task first is what keeps this single-shot and race-free: a
    /// blur/Enter commit already cleared it, a landed debounce already
    /// advanced `last_saved_label`, and either way nothing is written twice.
    /// There is no view left to report to, so the write goes out bare.
    fn flush_pending_name(&mut self, cx: &mut App) {
        if self.name_save.take().is_none() {
            return;
        }
        let label = self.name_input.read(cx).value().trim().to_string();
        if label.is_empty() || label == self.last_saved_label {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        let device_id = self.device_id.clone();
        cx.background_executor()
            .spawn(async move {
                let _ = api::devices::rename(&trpc, &device_id, &label);
            })
            .detach();
    }

    fn save_name(&mut self, cx: &mut gpui::Context<Self>) {
        let label = self.name_input.read(cx).value().trim().to_string();
        // A blank name is not a rename, and neither is the value already sent
        // (a blur landing right behind the debounce).
        if label.is_empty() || label == self.last_saved_label {
            return;
        }
        if self.busy_section.is_some() {
            self.queue_section("name");
            return;
        }
        // Advance the dedupe now (a pick made mid-flight still writes
        // last-wins) but keep what it replaced: a failed write puts it back.
        let previous = std::mem::replace(&mut self.last_saved_label, label.clone());
        self.rollback = Some(("name", SectionRollback::Label(previous)));
        let device_id = self.device_id.clone();
        self.run_section(
            "name",
            move |trpc| api::devices::rename(trpc, &device_id, &label),
            cx,
        );
    }

    /// EXP-924: the glyph the picker shows as SELECTED — the optimistic pick
    /// while a write is in flight, otherwise the row's RESOLVED icon (the ONE
    /// resolver: a machine that never picked shows its kind default, not an
    /// empty swatch).
    fn icon_name(&self, row: Option<&domain::rows::DeviceRow>) -> &'static str {
        self.icon_pick.unwrap_or_else(|| {
            crate::icons::device_icon_name(
                row.and_then(|row| row.icon.as_deref()),
                row.is_some_and(|row| row.is_server()),
            )
        })
    }

    /// EXP-924: pick this machine's glyph — a straight-through write like the
    /// default toggle, shown OPTIMISTICALLY because the swatch has nothing
    /// else to render until the Electric echo lands.
    fn save_icon(&mut self, icon: &'static str, cx: &mut gpui::Context<Self>) {
        let row = self.row(cx);
        if icon == self.icon_name(row.as_ref()) {
            return;
        }
        self.icon_pick = Some(icon);
        self.commit_icon(cx);
    }

    /// Send the standing pick. Also the replay path ([`Self::drain_queued`]):
    /// the pick lives in `icon_pick`, so a write parked behind another
    /// section still sends the LATEST glyph when the executor frees up.
    fn commit_icon(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(icon) = self.icon_pick else {
            return;
        };
        if self.busy_section.is_some() {
            self.queue_section("icon");
            cx.notify();
            return;
        }
        // A write that never goes out (or comes back failed) drops the pick
        // and the swatch falls back to the synced row.
        self.rollback = Some(("icon", SectionRollback::Icon));
        let device_id = self.device_id.clone();
        self.run_section(
            "icon",
            move |trpc| api::devices::set_icon(trpc, &device_id, Some(icon)),
            cx,
        );
    }

    /// FEED-33: share/unshare this SERVER machine with ONE team. Written
    /// straight through like the default toggle (no draft): the switches
    /// render off the row's `shared_team_ids`, so the Electric echo is what
    /// flips them and a failed write simply leaves them where the row is.
    /// The switches are disabled while a section write is in flight, so a
    /// second toggle never lands on a busy executor.
    fn save_sharing(&mut self, team_id: String, shared: bool, cx: &mut gpui::Context<Self>) {
        let device_id = self.device_id.clone();
        self.run_section(
            "sharing",
            move |trpc| api::devices::set_shared(trpc, &device_id, &team_id, shared),
            cx,
        );
    }

    /// #EXP-2161 (member-space.json THE OPT-IN): let `team_id`'s members run
    /// their Assistant here, or stop it. Straight through like the share
    /// switches: the row's `assistant_team_ids` echo flips the switch.
    fn save_assistant_team(&mut self, team_id: String, allowed: bool, cx: &mut gpui::Context<Self>) {
        if self.assistants_busy {
            return;
        }
        self.assistants_busy = true;
        cx.notify();
        let view = cx.entity().downgrade();
        crate::member_spaces::set_assistant_team(
            self.device_id.clone(),
            team_id,
            allowed,
            move |cx| {
                let _ = view.update(cx, |this, cx| {
                    this.assistants_busy = false;
                    cx.notify();
                });
            },
            cx,
        );
    }

    /// EXP-622: flag/unflag this machine as the caller's default — the row
    /// every device picker prefills. Written straight through (a single
    /// toggle, no draft); the server clears the flag on the caller's other
    /// machines and the switch re-renders off the row's Electric echo.
    fn save_default(&mut self, is_default: bool, cx: &mut gpui::Context<Self>) {
        let device_id = self.device_id.clone();
        self.run_section(
            "default",
            move |trpc| api::devices::set_default(trpc, &device_id, is_default),
            cx,
        );
    }

    /// EXP-694: the defaults AUTOSAVE — every select and switch writes
    /// straight through, the way the default-device toggle always has. The
    /// baseline guard is what makes that safe: a rewrite the dialog itself
    /// performed (a resync, a rebuilt select) drafts back to the baseline and
    /// writes nothing.
    fn save_defaults(&mut self, cx: &mut gpui::Context<Self>) {
        let drafted = self.drafted(cx);
        // A failed write stays retryable: the own-device path's hub already
        // holds the value in memory (so the baseline reads clean), which
        // makes the standing error the thing that re-arms the next commit.
        if drafted == self.seeded && !self.section_errors.contains_key("defaults") {
            // EXP-696: nothing new drafted, but the own-device row write may
            // still be parked behind another section — pay it out.
            self.flush_defaults_push(cx);
            return;
        }
        if self.own {
            // Adopt the draft as the baseline right away: the hub observer
            // confirms it a tick later.
            self.seeded = drafted.clone();
            // Own device: the file is right here — save through the hub
            // (which re-runs the doctor, re-advertises, and pushes the
            // server copy via device_sync).
            let hub = CodingHub::global(cx);
            let mut settings = hub.read(cx).settings.clone();
            // EXP-746: the overlay is field-by-field, not a struct
            // assignment — the CLI paths and the Tools pane's fields must
            // survive a save from here. EXP-1020: it is `coding`'s ONE
            // definition now, shared with the Agents pane. It used to be a
            // hand-copied list, and the fields added after it was written
            // (the since-retired subagent model) were saved
            // everywhere EXCEPT on this machine's own row.
            coding::overlay_launch_defaults(&mut settings, &drafted);
            self.set_error(
                "defaults",
                CodingHub::save_settings(&hub, settings, cx)
                    .err()
                    .map(SharedString::from),
                cx,
            );
            // EXP-696: the devices ROW is authoritative (settings.json is the
            // copy that converges to it), and the local save alone only
            // queues a CAS push through the heartbeat — one whose
            // `expectedUpdatedAt` a concurrent web/mobile edit turns into a
            // conflict the device resolves by ADOPTING the server copy, i.e.
            // by silently reverting what was just typed here. This is a UI
            // edit like the remote branch below, so it takes the same
            // unconditional last-write-wins path. It cannot fight
            // `device_sync::apply_server_defaults`: it writes exactly what
            // settings.json now holds, so a later apply is a value-identical
            // no-op that only restamps the marker.
            // #EXP-2805 (c): the switch as it works on this machine (a
            // switch-on waits for the OS prompt, the hub's push follows it).
            // While the switch waits for the person's password nothing is
            // pushed here: an unconditional push would move the row's stamp
            // past the marker and the next beat would apply the server's
            // off over the waiting ask; the hub save's CAS push (marker
            // updated) carries it instead.
            self.pending_push = (coding::computer_switch::current(drafted.computer_use)
                != coding::computer_switch::Switch::NeedsConfirm)
                .then(|| coding::local_defaults_wire(&drafted))
                .flatten()
                .map(|wire| serde_json::to_value(wire).expect("defaults serialize cannot fail"));
            self.flush_defaults_push(cx);
            cx.notify();
            return;
        }
        // Remote device: one write at a time — a pick made mid-flight parks
        // and replays off the CONTROLS, so the last one always lands.
        if self.busy_section.is_some() {
            self.queue_section("defaults");
            return;
        }
        let previous = std::mem::replace(&mut self.seeded, drafted.clone());
        self.rollback = Some(("defaults", SectionRollback::Defaults(Box::new(previous))));
        // Remote device: unconditional owner edit of the server copy — the
        // machine converges on its next heartbeat/nudge.
        let wire = serde_json::to_value(coding::defaults_wire(&drafted))
            .expect("defaults serialize cannot fail");
        let device_id = self.device_id.clone();
        self.run_section(
            "defaults",
            move |trpc| {
                api::devices::set_launch_defaults(
                    trpc,
                    &device_id,
                    &wire,
                    api::devices::ExpectedStamp::Unconditional,
                )
                .map(|_| ())
            },
            cx,
        );
    }

    /// EXP-696: send the OWN device's launch defaults up to its (authoritative)
    /// row. Serialized through [`Self::run_section`] like every other write —
    /// a value drafted mid-flight parks in `pending_push` and replays when the
    /// executor frees up, so two quick picks can never land out of order.
    fn flush_defaults_push(&mut self, cx: &mut gpui::Context<Self>) {
        if self.pending_push.is_none() {
            return;
        }
        if self.busy_section.is_some() {
            self.queue_section("defaults");
            return;
        }
        let Some(wire) = self.pending_push.take() else {
            return;
        };
        let device_id = self.device_id.clone();
        self.run_section(
            "defaults",
            move |trpc| {
                api::devices::set_launch_defaults(
                    trpc,
                    &device_id,
                    &wire,
                    api::devices::ExpectedStamp::Unconditional,
                )
                .map(|_| ())
            },
            cx,
        );
    }

    // -- device commands -------------------------------------------------------

    /// Queue an `agent_update` for `agent` on this machine — the agent CLI's
    /// own self-updater, run remotely (the web dialog's twin). Tracked under
    /// `update {agent}` so the outcome message lands under that row.
    fn queue_agent_update(&mut self, agent: CodingAgent, cx: &mut gpui::Context<Self>) {
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        let key = format!("update {}", agent.id());
        let device_id = self.device_id.clone();
        self.set_error(key.clone(), None, cx);
        self.section_notes.remove(&key);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    api::devices::create_agent_update_command(&trpc, &device_id, agent.id())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(created) => {
                        this.tracked.push(TrackedCommand {
                            id: created.id,
                            key,
                        });
                        this.ensure_polling(cx);
                    }
                    Err(err) => this.set_error(key, Some(err.user_message().into()), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Poll queued commands until terminal — the durable outcome (a worktree
    /// vanishing) additionally streams in via sync when the machine
    /// re-reports. Retires itself when nothing is tracked; dialog close
    /// drops the entity and ends the loop.
    fn ensure_polling(&mut self, cx: &mut gpui::Context<Self>) {
        if self.polling {
            return;
        }
        self.polling = true;
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(delay) = this.update(cx, |this, cx| {
                    if this.online(cx) {
                        COMMAND_POLL_ONLINE
                    } else {
                        COMMAND_POLL_OFFLINE
                    }
                }) else {
                    return;
                };
                cx.background_executor().timer(delay).await;
                let Ok(Some((trpc, ids))) = this.update(cx, |this, cx| {
                    if this.tracked.is_empty() {
                        this.polling = false;
                        return None;
                    }
                    let ids: Vec<(String, String)> = this
                        .tracked
                        .iter()
                        .map(|command| (command.id.clone(), command.key.clone()))
                        .collect();
                    queries::trpc_client(cx).map(|trpc| (trpc, ids))
                }) else {
                    return;
                };
                let results = cx
                    .background_executor()
                    .spawn(async move {
                        ids.into_iter()
                            .map(|(id, key)| {
                                let row = api::devices::get_command(&trpc, &id);
                                (id, key, row)
                            })
                            .collect::<Vec<_>>()
                    })
                    .await;
                let live = this.update(cx, |this, cx| {
                    for (id, key, row) in results {
                        match row {
                            Ok(row) if row.is_terminal() => {
                                this.tracked.retain(|command| command.id != id);
                                if row.status == "failed" {
                                    this.set_error(
                                        key,
                                        Some(SharedString::from(row.result.unwrap_or_else(
                                            || "The device reported a failure.".to_string(),
                                        ))),
                                        cx,
                                    );
                                } else if key.starts_with("update ") {
                                    // The version move is the outcome — the
                                    // row's version line follows on the next
                                    // heartbeat; the message says it now.
                                    if let Some(result) = row.result.filter(|r| !r.is_empty()) {
                                        this.section_notes.insert(key, SharedString::from(result));
                                    }
                                }
                            }
                            // Pending / transient error — keep polling.
                            _ => {}
                        }
                    }
                    cx.notify();
                });
                if live.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    // -- EXP-909: Update + Remove ---------------------------------------------
    // The two controls the device ROW used to carry (its ⋯ menu): a row has
    // ONE control now, the gear that opens this dialog, so the predicates and
    // the confirm copy moved here unchanged.

    /// `devices.latestVersions` — the informational `CLIENT_LATEST_VERSION_*`
    /// pair behind the amber nudge, fetched once per dialog. A failure just
    /// means no nudge (the Update button itself gates on the device's own
    /// report), which beats a render-driven retry storm.
    fn ensure_latest_loaded(&mut self, cx: &mut gpui::Context<Self>) {
        if self.latest_requested {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            return; // no client yet — a later render tries again
        };
        self.latest_requested = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api::devices::latest_versions(&trpc) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(latest) => this.latest_cli = latest.cli,
                    Err(err) => log::warn!("[ui] devices.latestVersions failed: {err}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `devices.requestUpdate` — the daemon picks the flag up off its next
    /// heartbeat. FEED-36: `end_sessions` is "Update now…", which ends the
    /// live sessions holding a queued update instead of waiting them out.
    fn request_update(&mut self, end_sessions: bool, cx: &mut gpui::Context<Self>) {
        if self.update_busy {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        let device_id = self.device_id.clone();
        self.update_busy = true;
        self.set_error("update", None, cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    api::devices::request_update(&trpc, &device_id, end_sessions)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.update_busy = false;
                if let Err(err) = result {
                    log::warn!("[ui] devices.requestUpdate failed: {err}");
                    this.set_error("update", Some(SharedString::from(format!("{err}"))), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// FEED-36: "Update now…" ends the machine's live sessions, so it
    /// confirms first (the web `MyMachines` twin, copy unchanged).
    fn prompt_update_now(
        &mut self,
        label: String,
        live_sessions: i64,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let view = cx.entity().downgrade();
        let spec = AlertSpec::new(
            format!("Update \"{label}\" now?"),
            format!(
                "Ends the {live_sessions} live session(s) on this machine (repo-backed sessions can be \
                 resumed from their session page) and restarts it on the new version."
            ),
            "Update now",
        )
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, cx| {
            if let Some(view) = view.upgrade() {
                view.update(cx, |this, cx| this.request_update(true, cx));
            }
            true
        });
        native_dialog::open_alert(window, cx, spec);
    }

    /// Remove behind a confirm (the prompts fixture's `remove-device`).
    fn prompt_remove(&mut self, label: String, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let view = cx.entity().downgrade();
        let spec = AlertSpec::from_prompt("Remove device", &domain::prompts::remove_device(&label))
        .on_ok(move |_, cx| {
            if let Some(view) = view.upgrade() {
                view.update(cx, |this, cx| this.remove_device(cx));
            }
            true
        });
        native_dialog::open_alert(window, cx, spec);
    }

    /// `devices.remove`. The dialog's own window is not reachable from the
    /// confirm's `on_ok` (that runs inside the ALERT window), so the close
    /// rides a flag [`Render`] acts on — the row this dialog edits is gone.
    fn remove_device(&mut self, cx: &mut gpui::Context<Self>) {
        if self.remove_busy {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        let device_id = self.device_id.clone();
        self.remove_busy = true;
        self.set_error("remove", None, cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api::devices::remove(&trpc, &device_id) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.remove_busy = false;
                match result {
                    Ok(()) => this.removed = true,
                    Err(err) => {
                        log::warn!("[ui] devices.remove failed: {err}");
                        this.set_error("remove", Some(SharedString::from(format!("{err}"))), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // -- render pieces ---------------------------------------------------------


    /// EXP-694: one switch row of a grouped stack — the label leading, the
    /// `Switch` trailing, on the shared 16/12 row rhythm.
    fn toggle_row(
        id: &'static str,
        label: &'static str,
        checked: bool,
        on_click: impl Fn(&mut Self, &bool, &mut gpui::Context<Self>) + 'static,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        surface::glass_toggle_row(
            label,
            None,
            crate::controls::web_switch(id)
                .checked(checked)
                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                    on_click(this, checked, cx);
                    cx.notify();
                }))
                .into_any_element(),
            cx,
        )
    }

    /// The per-agent defaults as the SHARED grouped picker
    /// ([`AgentDefaultsGroup`], the same component the Start-coding cluster
    /// and Settings → Agents render): the embedded agent tabs row, Model, the
    /// agent's effort label, its toggles, then that agent's account + usage
    /// rows — one inset-grouped stack, no capsule strip, no Save button
    /// (EXP-694: every control writes through).
    fn render_defaults_section(
        &mut self,
        online: bool,
        cx: &mut gpui::Context<Self>,
    ) -> Option<gpui::Div> {
        let tab_agents = self.editor_agents.clone();
        // The picked tab can drop out of the editor's set between heartbeats
        // (a probe failed, a CLI went away): fall back to the first tab for
        // the PILL AND THE BODY together, never one without the other.
        let agent_tab = if tab_agents.contains(&self.agent_tab) {
            self.agent_tab
        } else {
            tab_agents.first().copied().unwrap_or(self.agent_tab)
        };
        let active_ix = tab_agents
            .iter()
            .position(|agent| *agent == agent_tab)
            .unwrap_or(0);
        let clicked = tab_agents.clone();
        let pills: Vec<AgentPill> = tab_agents
            .iter()
            .map(|agent| AgentPill {
                label: SharedString::from(agent.label()),
                icon: Some(agent_icon(*agent)),
            })
            .collect();
        let (model, effort) = match agent_tab {
            CodingAgent::Claude => (self.model_select.clone(), self.effort_select.clone()),
            CodingAgent::Codex => (self.codex_model_select.clone(), self.codex_effort_select.clone()),
        };
        // #EXP-2549: filter mode keeps the group when one of its rows
        // matches (each counted).
        let filtering = crate::settings::filter::active();
        if filtering {
            let mut labels = vec!["Model", "Effort"];
            if agent_tab == CodingAgent::Claude {
                labels.push("Auto-rotate accounts");
            }
            let matched = labels.into_iter().filter(|label| crate::settings::filter::row(label, None)).count();
            if matched == 0 {
                return None;
            }
        }
        let mut group = AgentDefaultsGroup::new(
            "device-defaults",
            agent_tab,
            pills,
            Some(active_ix),
            move |this: &mut Self, ix, _window, cx| {
                if let Some(agent) = clicked.get(ix).copied() {
                    this.agent_tab = agent;
                    cx.notify();
                }
            },
            model,
            effort,
        );
        if agent_tab == CodingAgent::Claude {
            group = group
                // EXP-1005: start on the login with the most headroom and
                // move a rate-limited run to another one between turns.
                .toggle(DefaultsToggle::new(
                    "device-claude-auto-rotate",
                    "Auto-rotate accounts",
                    self.claude_auto_rotate,
                    |this: &mut Self, on, cx| {
                        this.claude_auto_rotate = on;
                        this.save_defaults(cx);
                    },
                ));
        }
        // EXP-1158: no account row — every start runs on the login last
        // used on that machine.
        let mut body = v_flex().w_full().gap_2().child(group.render(cx));
        if !online && !filtering {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Applies when the device comes online."),
            );
        }
        // EXP-1259 D8: the inline status (spinner + "Saving").
        if self.busy_section == Some("defaults") && !filtering {
            body = body.child(crate::feedback::inline_status(crate::feedback::WORD_SAVING, true, cx));
        }
        Some(body)
    }

    /// FEED-33: the Sharing group — one switch per team the signed-in user
    /// belongs to, checked when the row's `shared_team_ids` names it. A
    /// machine can be shared with several teams at once, so this is a set of
    /// toggles rather than a picker. The rows read straight off the live
    /// row; a write in flight disables the whole set (one section write at a
    /// time).
    fn render_sharing_section(
        &self,
        row: Option<&domain::rows::DeviceRow>,
        cx: &mut gpui::Context<Self>,
    ) -> Option<Div> {
        let muted = cx.theme().muted_foreground;
        let teams = Store::global(cx).collections().teams_sorted(cx);
        let filtering = crate::settings::filter::active();
        if teams.is_empty() {
            return (!filtering).then(|| div().text_xs().text_color(muted).child("Join a team to share this device."));
        }
        let busy = self.busy_section.is_some();
        // #EXP-2161: the opt-in row reads this machine's doctor item.
        let doctor = device_readiness::parse(row.and_then(|row| row.doctor.as_ref()));
        let kind = row.and_then(|row| row.kind.clone()).unwrap_or_default();
        let view = cx.entity().downgrade();
        let rows: Vec<Div> = teams
            .into_iter()
            .flat_map(|team| {
                let checked = row.is_some_and(|row| row.is_shared_with(&team.id));
                let team_id = team.id.clone();
                let team_name = team.name.to_string();
                // #EXP-2161 (member-space.json UI ×4): under each SHARED
                // team's switch, members' Assistants; on confirms first.
                let opt_in_shown = checked && !self.device_id.is_empty() && {
                    let detail = crate::member_spaces::opt_in_row(row.is_some_and(|row| row.is_assistant_team(&team.id)), &kind, doctor.as_ref()).1;
                    crate::settings::filter::row(&domain::member_space::MEMBER_SPACE.copy.opt_in, detail.as_deref())
                };
                // #EXP-2549: filter mode keeps a team's switch when it matches.
                let share_shown = crate::settings::filter::row(&team.name, Some(SHARE_CAPTION));
                let opt_in = opt_in_shown.then(|| {
                    let on = row.is_some_and(|row| row.is_assistant_team(&team.id));
                    let (disabled, detail) = crate::member_spaces::opt_in_row(on, &kind, doctor.as_ref());
                    let (view, team_id) = (view.clone(), team.id.clone());
                    crate::member_spaces::opt_in_toggle(
                        SharedString::from(format!("device-settings-assistants-{}", team.id)),
                        on,
                        disabled || self.assistants_busy,
                        detail,
                        move |next, window, cx| {
                            let (view, team_id) = (view.clone(), team_id.clone());
                            if *next {
                                crate::member_spaces::confirm_opt_in(
                                    move |cx| {
                                        let team_id = team_id.clone();
                                        let _ = view.update(cx, |this, cx| this.save_assistant_team(team_id, true, cx));
                                    },
                                    window,
                                    cx,
                                );
                            } else {
                                let _ = view.update(cx, |this, cx| this.save_assistant_team(team_id, false, cx));
                            }
                        },
                        cx,
                    )
                });
                let share = surface::glass_toggle_row(
                    team.name.clone(),
                    None,
                    crate::controls::web_switch(SharedString::from(format!(
                        "device-share-{}",
                        team.id
                    )))
                    .checked(checked)
                        .disabled(busy)
                        .on_click(cx.listener(move |this, checked: &bool, window, cx| {
                            // #EXP-2231 (device-sandbox.json): the first
                            // share turns the sandbox on, so it asks first.
                            if domain::device_sandbox::share_needs_confirm(this.row(cx).as_ref(), *checked) {
                                let (view, team_id) = (cx.entity().downgrade(), team_id.clone());
                                let alert = crate::device_sandbox::share_alert(&team_name, move |cx| {
                                    let team_id = team_id.clone();
                                    let _ = view.update(cx, |this, cx| this.save_sharing(team_id, true, cx));
                                });
                                native_dialog::open_alert(window, cx, alert);
                                return;
                            }
                            this.save_sharing(team_id.clone(), *checked, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                    cx,
                );
                share_shown.then_some(share).into_iter().chain(opt_in)
            })
            .collect();
        if filtering {
            return (!rows.is_empty()).then(|| v_flex().w_full().gap_1().child(surface::glass_group_rows(rows)));
        }
        Some(
            v_flex()
                .w_full()
                .gap_1()
                .child(surface::glass_group_rows(rows))
                .child(div().text_xs().text_color(muted).child(SHARE_CAPTION))
                // #EXP-2161: `copy.members`, one row per member with a space here.
                .child(self.members.clone()),
        )
    }
}

/// FEED-33: the caption under the Sharing group.
const SHARE_CAPTION: &str = "Teammates of a shared team can start sessions on this device.";

/// FEED-36: the caption under a QUEUED update — the daemon's own rules for
/// getting there (EXP-1489: the next pause between turns, at most 10 minutes). Web
/// `QUEUED_UPDATE_TOOLTIP`, ×4.
const QUEUED_UPDATE_TOOLTIP: &str = "Live sessions hold this update for at most 10 minutes — \
     the device then restarts itself and every session continues.";

impl DeviceSettingsView {
    /// EXP-909: the Update section — SERVER devices only (a desktop app
    /// updates itself), with the row's predicates unchanged: EXP-420 offers
    /// the request only when a newer CLI release really exists (or one is
    /// already in flight), FEED-36 parks it behind live sessions as "Queued"
    /// and offers "Update now…" on a daemon that advertises the cap. Up to
    /// date or offline, the row is the version alone.
    fn render_update_section(
        &mut self,
        row: Option<&domain::rows::DeviceRow>,
        online: bool,
        server: bool,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        // EXP-1196: the agent CLI updates moved into the readiness block (a
        // row's Update action); this section is the DAEMON's alone — and a
        // desktop updates itself.
        if !server {
            return div();
        }
        let filtering = crate::settings::filter::active();
        self.ensure_latest_loaded(cx);
        let muted = cx.theme().muted_foreground;
        let amber = theme::tokens::YELLOW.to_hsla();
        let label = row
            .and_then(|row| row.label.clone())
            .unwrap_or_else(|| self.device_id.clone());
        let version = row.and_then(|row| row.version.clone());
        let latest = self.latest_cli.clone();
        let outdated = crate::machines::update_available(version.as_deref(), latest.as_deref());
        let requested = row.is_some_and(|row| row.update_requested_at.is_some());
        let updating = requested || self.update_busy;
        // EXP-411: the request is parked behind live sessions on the device —
        // "Queued" instead of an indefinite "Updating…".
        let live_sessions = row.and_then(|row| row.active_sessions).unwrap_or(0).max(0);
        let queued = requested && live_sessions > 0;
        let can_update = (online && outdated) || updating;
        let can_update_now = queued && row.is_some();

        let mut controls = h_flex().flex_shrink_0().items_center().gap_1();
        if can_update {
            let tooltip: SharedString = if queued {
                QUEUED_UPDATE_TOOLTIP.into()
            } else {
                "Ask the daemon to self-update (it restarts when idle)".into()
            };
            controls = controls.child(
                gpui_component::button::Button::new("device-update")
                    .ghost()
                    .web_sm()
                    .icon(Icon::new(registry::UI_UPDATE))
                    .label(if queued {
                        "Queued"
                    } else if updating {
                        "Updating…"
                    } else {
                        "Update"
                    })
                    .loading(updating && !queued)
                    .text_color(if outdated { amber } else { muted })
                    .disabled(updating)
                    .tooltip(tooltip)
                    .on_click(cx.listener(|this, _, _, cx| this.request_update(false, cx))),
            );
        }
        if can_update_now {
            let confirm_label = label.clone();
            controls = controls.child(
                // EXP-1554: web's neutral action Pill — `danger` is now THE
                // filled destructive button, never a pill paint.
                surface::glass_pill_button("device-update-now", surface::PillSize::Sm, cx)
                    .label("Update now…")
                    .tooltip("End this device's live sessions and restart it on the new version now.")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.prompt_update_now(confirm_label.clone(), live_sessions, window, cx);
                    })),
            );
        }

        let mut version_line = v_flex().flex_1().min_w_0().gap_0p5().child(
            div()
                .w_full()
                .min_w_0()
                .truncate()
                .text_sm()
                .child(match version.clone() {
                    Some(version) => SharedString::from(format!("v{version}")),
                    None => SharedString::from("Version unknown"),
                }),
        );
        if outdated {
            version_line = version_line.child(
                div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(amber)
                    .child(SharedString::from(format!(
                        "Update available: v{}",
                        latest.unwrap_or_default()
                    ))),
            );
        }

        // #EXP-2549: filter mode keeps the row when its text matches.
        if filtering {
            let version_text = version.as_ref().map(|version| format!("v{version}")).unwrap_or_else(|| "Version unknown".into());
            let action = if !can_update { "" } else if queued { "Queued" } else if updating { "Updating…" } else { "Update" };
            if !crate::settings::filter::row("Update", Some(&format!("{version_text} {action}"))) {
                return div();
            }
        }
        let rows = vec![surface::glass_row_shell()
            .min_w_0()
            .gap_2()
            .child(version_line)
            .child(controls)];
        let mut body = v_flex()
            .w_full()
            .gap_2()
            .child(surface::glass_section_header("Update", None, cx))
            .child(surface::glass_group_rows(rows));
        if queued && !filtering {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(amber)
                    .child(QUEUED_UPDATE_TOOLTIP),
            );
        }
        body
    }

    /// EXP-1196: the readiness block for this dialog's machine — `None`
    /// when there is none to draw (another machine on an older build, or
    /// this one before its first doctor run lands). #EXP-1770: the shared
    /// readiness document.
    fn render_readiness(
        &mut self,
        row: Option<&domain::rows::DeviceRow>,
        cx: &mut gpui::Context<Self>,
    ) -> Option<gpui::AnyElement> {
        use crate::settings::readiness::Shape;
        let local = self.own;
        let doctor = if local {
            CodingHub::global(cx).read(cx).doctor.device.clone()?
        } else {
            match device_readiness::parse(row.and_then(|row| row.doctor.as_ref())) {
                Some(doctor) => doctor,
                // An older build (no doctor): no block, but the bare
                // Computer use switch row stays reachable.
                None => {
                    let view = cx.entity().downgrade();
                    let props = device_readiness::BlockProps {
                        on_toggle: Some(Rc::new(move |on, _window, cx| {
                            if on && local {
                                coding::computer_switch::person_switched_on();
                            }
                            let _ = view.update(cx, |this, cx| {
                                this.computer_use = on;
                                this.save_defaults(cx);
                                cx.notify();
                            });
                        })),
                        computer_use_tail: self.computer_use_rows(cx),
                        on_pick: Some(Self::computer_use_pick(cx)),
                        ..device_readiness::BlockProps::default()
                    };
                    let row = device_readiness::bare_switch_row(self.computer_use);
                    self.readiness.update(cx, |block, cx| block.show(Shape::Single(&row), props, cx));
                    return Some(self.readiness.clone().into_any_element());
                }
            }
        };
        let view = cx.entity().downgrade();
        let toggle_view = view.clone();
        let mut props = if local {
            device_readiness::local_props(cx)
        } else {
            let device_id = self.device_id.clone();
            let label: SharedString = row
                .and_then(|row| row.label.clone())
                .filter(|label| !label.trim().is_empty())
                .unwrap_or_else(|| self.device_id.clone())
                .into();
            device_readiness::BlockProps {
                on_action: Some(Rc::new(move |key, action, window, cx| match action {
                    // Tracked here so the outcome lands under the row.
                    DoctorAction::Update => {
                        if let Some(agent) = device_readiness::agent_for(key) {
                            let _ = view.update(cx, |this, cx| this.queue_agent_update(agent, cx));
                        }
                    }
                    _ => device_readiness::run_remote_action(
                        device_id.clone(),
                        label.clone(),
                        key,
                        action,
                        window,
                        cx,
                    ),
                })),
                busy: self
                    .tracked
                    .iter()
                    .filter_map(|command| command.key.strip_prefix("update ").map(str::to_string))
                    .collect(),
                ..device_readiness::BlockProps::default()
            }
        };
        // The switch writes `Settings.computer_use` through the dialog's
        // launch-defaults save (own: the hub + the row; remote: the row).
        props.on_toggle = Some(Rc::new(move |on, _window, cx| {
            // #EXP-2805 (c): this machine's switch turned on here is the
            // person's own (the OS prompt confirms it).
            if on && local {
                coding::computer_switch::person_switched_on();
            }
            let _ = toggle_view.update(cx, |this, cx| {
                this.computer_use = on;
                this.save_defaults(cx);
                cx.notify();
            });
        }));
        props.computer_use_tail = self.computer_use_rows(cx);
        props.on_pick = Some(Self::computer_use_pick(cx));
        for agent in CodingAgent::ALL {
            if let Some(message) = self.section_notes.get(&format!("update {}", agent.id())) {
                props.notes.insert(agent.id().to_string(), message.to_string());
            }
        }
        let sections = device_readiness::sections(&doctor, local, Some(self.computer_use));
        self.readiness.update(cx, |block, cx| block.show(Shape::Sections(&sections), props, cx));
        Some(self.readiness.clone().into_any_element())
    }

    /// EXP-909: the Remove section — the row's old "Remove…" entry, confirm
    /// copy unchanged. The dialog closes behind a successful remove: the row
    /// it configures is gone. #EXP-2519 (devices-list.json `dangerZone`):
    /// the app's Danger zone ×4 (team General's Delete team): the band with
    /// its label in the danger red over ONE group row, the muted sentence +
    /// THE small destructive button trailing (web `Button destructive xs`).
    fn render_remove_section(
        &self,
        row: Option<&domain::rows::DeviceRow>,
        cx: &mut gpui::Context<Self>,
    ) -> Option<Div> {
        use domain::devices_list::{DANGER_ZONE_BAND, DANGER_ZONE_BUTTON, DANGER_ZONE_TEXT};
        // #EXP-2549: filter mode keeps the Danger zone when its row matches.
        if !crate::settings::filter::row(DANGER_ZONE_BUTTON, Some(DANGER_ZONE_TEXT)) {
            return None;
        }
        let label = row
            .and_then(|row| row.label.clone())
            .unwrap_or_else(|| self.device_id.clone());
        let theme = cx.theme();
        let band_label = div()
            .min_w_0()
            .truncate()
            .text_sm()
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(theme.danger)
            .child(DANGER_ZONE_BAND);
        let sentence = div()
            .flex_1()
            .min_w_0()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(DANGER_ZONE_TEXT);
        let button = gpui_component::button::Button::new("device-remove")
            .accessibility_label(DANGER_ZONE_BUTTON)
            .danger()
            .web_xs()
            .flex_shrink_0()
            .icon(Icon::new(registry::UI_DELETE))
            .label(DANGER_ZONE_BUTTON)
            .disabled(self.remove_busy)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.prompt_remove(label.clone(), window, cx);
            }));
        Some(
            v_flex()
                .w_full()
                .child(surface::glass_section_band(Some(band_label.into_any_element()), "", None, cx))
                .child(surface::glass_group_rows(vec![surface::glass_row_shell()
                    .min_w_0()
                    .justify_between()
                    .child(sentence)
                    .child(button)])),
        )
    }
}

/// FEED-79: what a failed section write was doing — the toast's
/// `Couldn't <verb> <thing>`.
fn section_failure(key: &str) -> (&'static str, String) {
    match key {
        "name" => ("rename", "the device".into()),
        "icon" => ("save", "the icon".into()),
        "sharing" | "default" => ("update", "the device".into()),
        "defaults" => ("save", "the agent defaults".into()),
        "update" => ("queue", "the update".into()),
        "remove" => ("remove", "the device".into()),
        key => match key.strip_prefix("update ").and_then(CodingAgent::parse) {
            Some(agent) => ("update", agent.label().into()),
            None => ("update", "the device".into()),
        },
    }
}

impl DeviceSettingsView {
    /// Size the WINDOW to the form (the trigger dialog's fit): its measured
    /// content plus the chrome around the scroll pane, capped at
    /// [`Self::max_height`]. Refits only when the content height moved (a
    /// section growing or shrinking), so a manual drag holds otherwise; never
    /// touches a maximized or fullscreen window.
    fn fit_window(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let content = self.content_h.get();
        let body = self.body_h.get();
        if content <= px(0.) || body <= px(0.) || self.fitted == Some(content) {
            return;
        }
        self.fitted = Some(content);
        // EXP-1557: the in-window dialog's content box, not the window.
        let Some(current) = crate::native_dialog::dialog_size(window, cx) else {
            return;
        };
        let chrome = (current.height - body).max(px(0.));
        let target = (content + chrome).min(self.max_height.max(px(360.)));
        if (target - current.height).abs() <= px(1.) {
            return;
        }
        native_dialog::resize_dialog_keeping_top(window, cx, size(current.width, target));
    }
}

impl Render for DeviceSettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "DeviceSettingsView").entered();
        if !self.page {
            self.fit_window(window, cx);
        }
        let view_id = cx.entity_id();
        let (content_slot, body_slot) = (self.content_h.clone(), self.body_h.clone());
        let row = self.row(cx);
        let online = self.online(cx);
        // #EXP-2549: This device › CI runner = the runner section alone.
        if self.part == DevicePart::Runner {
            let mine = row.as_ref().and_then(|row| row.user_id.clone()).is_some_and(|user_id| queries::active_account(cx).is_some_and(|me| me.user_id == user_id));
            return match row {
                Some(device) => {
                    let input = crate::ci_run::RunnerInput { device, owner: mine, specimen: false };
                    self.runner.update(cx, |runner, cx| runner.set_input(input, cx));
                    div().w_full().min_w_0().child(self.runner.clone()).into_any_element()
                }
                None => crate::settings::settings_skeleton("device-runner-skeleton", cx),
            };
        }
        // EXP-909: Remove lives in this dialog now — once it lands, the row
        // this dialog configures is gone and the dialog goes with it. The
        // close DEFERS, so calling it from a render is safe (and the confirm's
        // `on_ok` runs inside the alert window, which cannot close this one).
        if self.removed {
            if self.page {
                // #EXP-2027: the page has no window to close: back to where
                // the person came from, once.
                self.removed = false;
                window.defer(cx, |window, cx| crate::navigation::go_back(window, cx));
            } else {
                native_dialog::close_dialog_window(window, cx);
            }
        }
        let muted = cx.theme().muted_foreground;
        let server = row
            .as_ref()
            .map(|row| row.is_server())
            .unwrap_or(false);

        // EXP-694: the device's own fields as THREE inset-grouped cards on the
        // shared 8px group rhythm — the name typed into its row (autosaved, no
        // Save button), the default-device switch (EXP-622: a straight-through
        // write, which is now what every control here does), and the sharing
        // switches (FEED-33: one per team). One card per section, exactly as
        // the Android/iOS/web dialogs render them.
        let is_default = row.as_ref().and_then(|row| row.is_default).unwrap_or(false);
        // EXP-924: the identity row every form on this client shares (board,
        // action) — the icon picker, then the bare name field. Only the row's
        // OWNER may write either, so a row that is not mine (or not synced at
        // all) shows the glyph without a picker hung off it.
        let icon_name = self.icon_name(row.as_ref());
        let mine = row
            .as_ref()
            .and_then(|row| row.user_id.clone())
            .is_some_and(|user_id| {
                queries::active_account(cx).is_some_and(|me| me.user_id == user_id)
            });
        // #EXP-2369 (cloud-device.json `kindIcons`): a cloud device wears the
        // cloud glyph, never pickable (`cloud` is never in `deviceIcon`).
        let cloud = row
            .as_ref()
            .is_some_and(|row| crate::cloud_device::CloudDeviceSource::view(row, cx).is_some());
        let icon_control = if mine && !cloud {
            let view = cx.entity().clone();
            crate::board_form::icon_picker(
                "device-settings",
                registry::DEVICE_ICONS,
                Some(icon_name),
                None,
                false,
                move |name, _, cx| {
                    let Some(name) = name else { return };
                    view.update(cx, |this, cx| {
                        this.save_icon(name, cx);
                        cx.notify();
                    });
                },
                cx,
            )
            .into_any_element()
        } else {
            // Not mine to change (or a cloud device): the glyph alone, on the same 32px control
            // rung the picker's trigger occupies, so the row keeps its rhythm.
            h_flex()
                .flex_shrink_0()
                .size(px(crate::controls::CTL_MD_H))
                .justify_center()
                .child(
                    Icon::new(if cloud {
                        crate::cloud_device::kind_glyph()
                    } else {
                        crate::icons::device_icon(Some(icon_name), server)
                    })
                    .text_color(muted),
                )
                .into_any_element()
        };
        let identity_row = surface::glass_row_shell()
            .gap_2()
            .child(icon_control)
            .child(
                div().flex_1().min_w_0().child(
                    surface::glass_row_input(glass_input(&self.name_input, window, cx))
                        .text_left(),
                ),
            );
        // #EXP-2549: in the Settings search (filter mode) only the rows that
        // match show.
        let filtering = crate::settings::filter::active();
        let mut body = v_flex().w_full().gap_2();
        if crate::settings::filter::row("Machine name", None) {
            body = body.child(surface::glass_group_rows(vec![identity_row]));
        }
        if crate::settings::filter::row("Default device", None) {
            body = body.child(surface::glass_group_rows(vec![Self::toggle_row(
                "device-default",
                "Default device",
                is_default,
                move |this, checked, cx| this.save_default(*checked, cx),
                cx,
            )]));
        }
        if server {
            // #EXP-2161: the members list follows this row and its opt-ins.
            let (row_id, version) = (row.as_ref().map(|row| row.id.clone()), row.as_ref().map(|row| row.assistant_team_ids.join(",")).unwrap_or_default());
            self.members.update(cx, |members, cx| members.set_device(row_id, version, cx));
            if let Some(sharing) = self.render_sharing_section(row.as_ref(), cx) {
                body = body.child(sharing);
            }
            // #EXP-2231 (device-sandbox.json UI ×4): the Sandbox group,
            // right under Sharing.
            if let Some(row) = row.as_ref().filter(|row| row.device_id.is_some()) {
                let input = crate::device_sandbox::SandboxInput {
                    device_id: row.device_id.clone().unwrap_or_default(),
                    row_id: Some(row.id.clone()),
                    checked: row.sandbox,
                    badge: crate::device_sandbox::row_badge(row, cx),
                    hosts: row.sandbox_hosts.clone(),
                    owner: mine,
                    team_owner: false,
                    specimen: false,
                    refused: false,
                };
                self.sandbox.update(cx, |sandbox, cx| sandbox.set_input(input, cx));
                if crate::device_sandbox::shows_in_filter(row.sandbox) {
                    body = body.child(self.sandbox.clone());
                }
            }
        }
        // The autosave says nothing while it succeeds; a write in flight or a
        // failed one reports under the group it belongs to.
        for section in ["name", "icon", "default", "sharing"] {
            if self.busy_section == Some(section) && !filtering {
                body = body.child(crate::feedback::inline_status(crate::feedback::WORD_SAVING, true, cx));
            }
        }

        // Every group in the dialog sits on the SAME 8px rhythm (the ×4
        // parity look).
        // EXP-1196: the device readiness block for THIS row's machine (the
        // live local doctor for our own row, the synced `doctor` for any
        // other; an older build's NULL draws only the bare Computer use
        // switch row). Its Computer use band
        // carries the device's switch, saved with the launch defaults it
        // syncs in; its rows carry the agent Update / Sign in actions.
        let body = match self.render_readiness(row.as_ref(), cx) {
            Some(block) => body.child(block),
            None => body,
        };
        // #EXP-2524 (genui-model.json LAYOUT): the genUI block directly
        // after the Computer use band (the readiness block's last group).
        let body = body.child(self.render_genui(row.as_ref(), online, mine, cx));
        // #EXP-2582 (devices-list.json `lanes`): the job queue after them
        // (the local doctor for our own row, the synced one for another).
        let doctor = if self.own {
            CodingHub::global(cx).read(cx).doctor.device.as_ref().and_then(|doctor| serde_json::to_value(doctor).ok())
        } else {
            row.as_ref().and_then(|row| row.doctor.clone())
        };
        let shows = self.lanes.update(cx, |lanes, cx| {
            lanes.set_doctor(doctor.as_ref(), cx);
            lanes.shows()
        });
        let body = if shows { body.child(self.lanes.clone()) } else { body };
        let mut body = match self.render_defaults_section(online, cx) {
            Some(defaults) => body.child(defaults),
            None => body,
        };
        // #EXP-1804: the CI runner section (runner-settings.json): the owner
        // writes `ci.setRunner`; a teammate's shared machine reads it.
        if let Some(row) = row.clone().filter(|_| self.part == DevicePart::All) {
            // #EXP-2248: the Models section's source (drawn after the runner).
            let models_source = crate::device_models::ModelsSource::Remote { row: row.clone(), owner: mine, online };
            let input = crate::ci_run::RunnerInput { device: row, owner: mine, specimen: false };
            self.runner.update(cx, |runner, cx| runner.set_input(input, cx));
            body = body.child(self.runner.clone());
            // #EXP-2248 (device-models.json LAYOUT): the Models section right
            // after the runner's, from the synced `devices.models` (NULL =
            // never reported = no section); the owner's actions queue
            // `devices.modelCommand`.
            let shows = self.models.update(cx, |models, cx| {
                models.set_source(models_source, cx);
                models.shows()
            });
            if shows {
                body = body.child(self.models.clone());
            }
        }
        // EXP-909: Update and Remove are the LAST two sections ×4 — the
        // device row carries one control now (the gear that opened this), so
        // these are the only place left that updates or removes a machine.
        // Desktops update themselves: the daemon row is the server's; the
        // agent CLI rows (claude/codex self-update) show for both kinds.
        body = body.child(self.render_update_section(row.as_ref(), online, server, cx));
        let body = match self.render_remove_section(row.as_ref(), cx) {
            Some(remove) => body.child(remove),
            None => body,
        };

        // EXP-1020: ONE column. The second one (EXP-762/798) existed to park
        // the worktrees beside the settings, and a machine's worktrees are a
        // LOCAL surface now — Settings → Worktrees.
        // #EXP-2027: the page's scaffold scrolls; the body goes in as it is.
        if self.page {
            return div().w_full().min_w_0().child(body).into_any_element();
        }
        let body = div().w_full().child(body.pr_2().pb_2()).on_prepaint(move |bounds, _, cx| {
            if content_slot.get() != bounds.size.height {
                content_slot.set(bounds.size.height);
                cx.notify(view_id);
            }
        });

        // EXP-762: ONE scroll pane (EXP-1020 dropped the second column). The
        // dialog is `self_scrolling` (see [`open`]) so this root gets a
        // DEFINITE height and the pane resolves to the visible height, and
        // the pane's scroll area is a BLOCK container: nothing inside can be
        // flex-squeezed the way the shell's `overflow_y_scrollbar` wrapper
        // squeezed the overflow-clipped agent card (a taffy scroll container
        // has an automatic minimum size of ZERO, so it was the one thing in
        // the column that could give — and the rows at its foot were what got
        // cut).
        v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .child(
                crate::scroll_pane::v_scroll_pane("device-settings-settings", &self.settings_scroll, body)
                    .on_prepaint(move |bounds, _, cx| {
                        if body_slot.get() != bounds.size.height {
                            body_slot.set(bounds.size.height);
                            cx.notify(view_id);
                        }
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn online_window_clamps_negative_ages_and_fails_closed() {
        let now_ms: i64 = 1_754_900_000_000; // arbitrary fixed instant
        let iso = |offset_secs: i64| {
            chrono::DateTime::from_timestamp(now_ms / 1_000 + offset_secs, 0)
                .unwrap()
                .to_rfc3339()
        };
        // Fresh beat = online; a stamp past the window = offline.
        assert!(row_is_online(Some(&iso(-30)), now_ms));
        assert!(!row_is_online(Some(&iso(-120)), now_ms));
        // The boundary sits at the contract window.
        let window_secs = domain::contract::DEVICE_ONLINE_WINDOW_MS / 1_000;
        assert!(row_is_online(Some(&iso(-(window_secs - 1))), now_ms));
        assert!(!row_is_online(Some(&iso(-(window_secs + 1))), now_ms));
        // Server clock ahead of ours (negative age) clamps ONLINE.
        assert!(row_is_online(Some(&iso(300)), now_ms));
        // Unparseable / absent stamps fail closed.
        assert!(!row_is_online(Some("garbage"), now_ms));
        assert!(!row_is_online(None, now_ms));
    }

    /// #FEED-161: the Work screen row reads the row's `computerUseDisplayId`
    /// and its items carry the picker keys (#FEED-164: `auto`, `id:` + the
    /// display id); a stored id the
    /// machine no longer reports stays pickable as Not connected.
    #[test]
    fn the_work_screen_row_picks_by_display_id() {
        let seeded = super::remote_baseline(Some(&serde_json::json!({ "computerUseDisplayId": "uuid-c" })));
        assert_eq!(seeded.computer_use_display_id.as_deref(), Some("uuid-c"));
        assert_eq!(super::remote_baseline(Some(&serde_json::json!({}))).computer_use_display_id, None);
        let displays = crate::coding_selects::demo_displays();
        let items = crate::coding_selects::work_screen_items(&displays, seeded.computer_use_display_id.as_deref(), false);
        let values: Vec<&str> = items.iter().map(|item| item.value.as_ref()).collect();
        assert_eq!(values, ["auto", "id:uuid-a", "id:uuid-b", "id:uuid-c"]);
        assert_eq!(items[3].label.as_ref(), "Not connected");
        assert_eq!(crate::coding_selects::work_screen_value(Some("uuid-b")).as_ref(), "id:uuid-b");
        assert_eq!(crate::coding_selects::work_screen_value(None).as_ref(), "auto");
        assert_eq!(domain::work_screen::work_screen_picked_id("id:uuid-b").as_deref(), Some("uuid-b"));
        assert_eq!(domain::work_screen::work_screen_picked_id("auto"), None);
    }

    /// #EXP-1514: while the machine offers an agent space Auto says it lands
    /// there and Agent space only follows it (the space's picker key); a
    /// stored space stays listed where no space is offered, never as Not
    /// connected, and the select's pick reads back as the space's value.
    #[test]
    fn the_work_screen_row_lists_the_agent_space() {
        let displays = crate::coding_selects::demo_displays();
        let listed = |stored: Option<&str>, offered: bool| {
            crate::coding_selects::work_screen_items(&displays, stored, offered)
                .into_iter()
                .map(|item| (item.value.to_string(), item.label.to_string()))
                .collect::<Vec<_>>()
        };
        let offered = listed(None, true);
        assert_eq!(offered[0], ("auto".into(), "Auto · Agent space".into()));
        assert_eq!(offered[1], ("space".into(), "Agent space · separate desktop, not a barrier".into()));
        assert_eq!(offered.len(), 4);
        assert_eq!(listed(None, false).iter().map(|(value, _)| value.as_str()).collect::<Vec<_>>(), ["auto", "id:uuid-a", "id:uuid-b"]);
        let kept = listed(Some("space"), false);
        assert_eq!(kept[1], ("space".into(), "Agent space · separate desktop, not a barrier".into()));
        assert!(kept.iter().all(|(_, label)| label != "Not connected"));
        let seeded = super::remote_baseline(Some(&serde_json::json!({ "computerUseDisplayId": "space" })));
        assert_eq!(seeded.computer_use_display_id.as_deref(), Some("space"));
        assert_eq!(crate::coding_selects::work_screen_value(Some("space")).as_ref(), "space");
        assert_eq!(domain::work_screen::work_screen_picked_id("space").as_deref(), Some("space"));
    }

    fn genui_case_tree(name: &str) -> serde_json::Value {
        let case = domain::genui_model::GENUI_MODEL["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["name"].as_str() == Some(name))
            .unwrap_or_else(|| panic!("{name}"));
        let ctx: domain::genui_model::Context = serde_json::from_value(case["ctx"].clone()).unwrap();
        let tree = super::genui_tree(&domain::genui_model::genui_model_view(&ctx));
        serde_json::from_value::<eui_core::NestedNode>(tree.clone()).expect("the document parses");
        tree
    }

    /// #EXP-2524: the genUI block is one Section of row Selects with the
    /// fixture's test ids; the fallback row shows only while the model is on.
    #[test]
    fn the_genui_block_draws_the_fixture_view() {
        let off = genui_case_tree("the IDE's own device, nothing set: Off, no fallback row");
        assert_eq!((off["id"].as_str(), off["component"].as_str()), (Some("device-genui"), Some("Section")));
        assert_eq!((off["props"]["title"].as_str(), off["props"]["icon"].as_str()), (Some("genUI"), Some("sparkles")));
        let children = off["children"].as_array().unwrap();
        assert_eq!(children.len(), 1, "Off: no notice, no fallback row");
        assert_eq!(children[0]["id"], "device-genui-model");
        assert_eq!(children[0]["component"], "Select");
        assert_eq!(children[0]["props"]["triggerVariant"], "row");
        assert_eq!(children[0]["props"]["label"], "genUI model");
        assert_eq!(children[0]["props"]["value"], "off");

        let on = genui_case_tree("owner, Claude Haiku: the fallback row shows the default");
        let children = on["children"].as_array().unwrap();
        let ids: Vec<&str> = children.iter().map(|child| child["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["device-genui-model", "device-genui-fallback"]);
        assert_eq!(children[1]["props"]["label"], "If it's unavailable");
        assert_eq!(children[1]["props"]["description"], "Model busy, not loaded, or a screen fails the checks twice");
        assert_eq!(children[1]["props"]["value"], "haiku");

        let shared = genui_case_tree("a teammate's shared device: read-only notice, both controls disabled");
        let children = shared["children"].as_array().unwrap();
        assert_eq!(children[0]["id"], "device-genui-notice");
        assert_eq!(children[0]["component"], "Alert");
        assert!(children[1..].iter().all(|select| select["props"]["disabled"] == true));

        let no_login = genui_case_tree("no Claude login: hosted choices disabled with the reason, the stored pick stays");
        let haiku = no_login["children"]
            .as_array()
            .unwrap()
            .iter()
            .find(|child| child["id"] == "device-genui-model")
            .and_then(|select| select["props"]["options"].as_array().unwrap().iter().find(|option| option["value"] == "haiku").cloned())
            .unwrap();
        assert_eq!(haiku["disabled"], true);
        assert!(haiku["description"].as_str().unwrap().starts_with("Sign in to Claude on "));
    }

    /// #EXP-2524: a pick sets the drafts (the model's Off = absent) and
    /// rides the launch-defaults wire; the Select's open/close `change`
    /// (no value) and other events change nothing.
    #[test]
    fn a_genui_pick_updates_the_draft() {
        let mut seeded = super::remote_baseline(Some(&serde_json::json!({ "genuiModel": "haiku" })));
        assert_eq!((seeded.genui_model.as_deref(), seeded.genui_fallback.as_deref()), (Some("haiku"), None));
        let (mut model, mut fallback) = (seeded.genui_model.clone(), seeded.genui_fallback.clone());
        let pick = |slot: &str| serde_json::json!({ "slot": slot });
        assert!(!super::apply_genui_pick(super::EVENT_GENUI_PICK, &pick("model"), Some(&serde_json::json!({ "open": true })), &mut model, &mut fallback));
        assert!(!super::apply_genui_pick("readinessPick", &pick("model"), Some(&serde_json::json!({ "value": "sonnet" })), &mut model, &mut fallback));
        assert_eq!(model.as_deref(), Some("haiku"));
        assert!(super::apply_genui_pick(super::EVENT_GENUI_PICK, &pick("fallback"), Some(&serde_json::json!({ "value": "off" })), &mut model, &mut fallback));
        assert!(super::apply_genui_pick(super::EVENT_GENUI_PICK, &pick("model"), Some(&serde_json::json!({ "value": "sonnet" })), &mut model, &mut fallback));
        (seeded.genui_model, seeded.genui_fallback) = (model.clone(), fallback.clone());
        let wire = serde_json::to_value(coding::defaults_wire(&seeded)).unwrap();
        assert_eq!((wire["genuiModel"].as_str(), wire["genuiFallback"].as_str()), (Some("sonnet"), Some("off")));
        assert!(super::apply_genui_pick(super::EVENT_GENUI_PICK, &pick("model"), Some(&serde_json::json!({ "value": "off" })), &mut model, &mut fallback));
        assert_eq!(model, None, "Off is never stored");
    }

    /// EXP-765: the code field is offered for a REMOTE machine only — the own
    /// machine's login tab is right there to type into.

    #[test]
    fn parse_agent_map_tolerates_garbage() {
        let value = serde_json::json!({
            "claude": {
                "signedIn": true,
                "email": "dev@acme.test",
                "plan": "max",
                "checkedAt": "2026-08-28T10:00:00.000Z",
            },
            // Unknown fields ride along unread.
            "codex": { "signedIn": false, "checkedAt": "x", "future": 1 },
            // Wrong shape entirely — dropped, not fatal.
            "gemini": "signed in",
        });
        let accounts =
            parse_agent_map::<coding::agent_accounts::AgentAccount>(Some(&value));
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts["claude"].email.as_deref(), Some("dev@acme.test"));
        assert!(!accounts["codex"].signed_in);
        assert!(!accounts.contains_key("gemini"));
        // A missing / non-object column is simply nothing to render.
        assert!(parse_agent_map::<coding::agent_accounts::AgentAccount>(None).is_empty());
        assert!(parse_agent_map::<coding::agent_accounts::AgentAccount>(Some(
            &serde_json::json!("nope")
        ))
        .is_empty());
    }

    #[test]
    fn editor_agents_union_falls_back_to_the_full_set() {
        // Runnable ∪ signed-out ∪ configured, in ALL order, deduped.
        let agents = editor_agents(
            &["codex".to_string()],
            &["claude".to_string()],
            &["codex".to_string()],
        );
        assert_eq!(agents, vec![CodingAgent::Claude, CodingAgent::Codex]);
        // Unknown ids are ignored, an empty union edits every agent.
        let agents = editor_agents(&["cursor".to_string()], &[], &[]);
        assert_eq!(agents, CodingAgent::ALL.to_vec());
        let agents = editor_agents(&[], &[], &[]);
        assert_eq!(agents, CodingAgent::ALL.to_vec());
    }
}
