//! EXP-481: the Device settings dialog — the desktop twin of the web's
//! `device-settings-dialog.tsx`, opened from a machines row's settings gear
//! (EXP-909: the row's ONE control).
//!
//! #EDE-359: the page is ONE genUI document ([`crate::settings::device_doc`])
//! the IDE draws in its view and eDE's This Device module draws from the
//! holder bus ([`DeviceSettingsView::headless`]); its confirms ask in the
//! window that draws it ([`native_dialog::confirm`]).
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

use gpui::{div, App, AppContext as _, Entity, IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, Task, Window};
use gpui_component::button::ButtonVariant;
use sync::Store;

use coding::device_doctor::{DoctorAction, DoctorGroup, DoctorState};
use coding::CodingAgent;

use crate::coding_flow::CodingHub;
use crate::device_readiness;
use crate::icons::registry;
use crate::native_dialog::{self, AlertSpec};
use crate::queries;
use crate::settings::device_doc;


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
    /// #EDE-359: eDE's Settings › Computer Use: the readiness block's
    /// Computer use section alone (its switch, model and work screen).
    ComputerUse,
}

pub struct DeviceSettingsView {
    device_row_id: String,
    /// The steer device id (the tRPC target) — snapshotted at seed.
    device_id: String,
    /// This install's own device row (defaults edit locally through the hub).
    own: bool,
    /// #EDE-359: the name field's draft (the document's `/pane/name`).
    name_draft: String,
    /// EXP-924: the glyph picked here but not yet echoed back by the
    /// `devices` shape — the picker's optimistic value. `None` = the row's
    /// (resolved) icon.
    icon_pick: Option<&'static str>,
    // -- the launch-defaults drafts (the document's pickers) --
    claude_model: String,
    claude_effort: String,
    codex_model: String,
    codex_effort: String,
    /// EXP-1005: `Settings.auto_rotate_accounts` (claude-only).
    claude_auto_rotate: bool,
    /// EXP-1196: `Settings.computer_use` — the DEVICE's switch, saved with
    /// the launch defaults it syncs in.
    computer_use: bool,
    /// EXP-1236: `Settings.computer_use_model`, the picker row under the
    /// switch while it is on.
    computer_use_model: String,
    /// NEW-59: `Settings.computer_use_display_id` (`None` = Auto), the Work
    /// screen row under the model row; its options follow the machine's
    /// reported displays.
    work_screen: Option<String>,
    work_screen_options: Vec<domain::work_screen::WorkScreenOption>,
    /// #EXP-2524: `Settings.genui_model` (None = Off) and
    /// `Settings.genui_fallback` (None = the default).
    genui_model: Option<String>,
    genui_fallback: Option<String>,
    agent_tab: CodingAgent,
    editor_agents: Vec<CodingAgent>,
    /// The current baseline as a Settings value (drafts overlay it): kept
    /// LIVE by [`Self::resync`]. EXP-694 autosave keys off drafted != seeded.
    seeded: coding::Settings,
    /// The row label at the last (re)seed — the "has the user diverged?"
    /// reference for the name field.
    seeded_label: String,
    /// EXP-694: the label the autosave last SENT.
    last_saved_label: String,
    /// The pending debounced rename (dropping it cancels).
    name_save: Option<Task<()>>,
    // -- section state --
    busy_section: Option<&'static str>,
    /// EXP-694: the dedupe baseline the in-flight section advanced past.
    rollback: Option<(&'static str, SectionRollback)>,
    /// EXP-694: sections whose autosave arrived mid-write, replayed after.
    queued: Vec<&'static str>,
    /// EXP-696 (OWN device only): the `defaults_wire` value the row write
    /// still owes the server after the local save.
    pending_push: Option<serde_json::Value>,
    /// #EDE-359: a default toggle that arrived mid-write (the latest wins).
    pending_default: Option<bool>,
    /// #EDE-359: team shares that arrived mid-write, in order.
    pending_sharing: Vec<(String, bool)>,
    /// #EDE-375: the account the last section write started on: what was
    /// parked behind it is that account's, and is dropped when another
    /// account is signed in by the time it would go out.
    parked_for: Option<String>,
    /// The sections whose last write failed (FEED-79: each was a toast).
    section_errors: HashMap<String, SharedString>,
    /// A finished command's device-reported SUCCESS message, per key.
    section_notes: HashMap<String, SharedString>,
    tracked: Vec<TrackedCommand>,
    polling: bool,
    /// EXP-909: the instance's `CLIENT_LATEST_VERSION_CLI`, fetched once.
    latest_cli: Option<String>,
    latest_requested: bool,
    /// A `devices.requestUpdate` in flight.
    update_busy: bool,
    /// A `devices.remove` in flight.
    remove_busy: bool,
    /// #EXP-1804: the machine's CI runner section (runner-settings.json).
    runner: Entity<crate::ci_run::RunnerSection>,
    /// #EXP-2248: the machine's Models block (device-models.json).
    models: Entity<crate::device_models::ModelsSection>,
    /// #EXP-2231 (device-sandbox.json): the Sandbox group under Sharing.
    sandbox: Entity<crate::device_sandbox::SandboxSection>,
    /// #EXP-2161: a `devices.setAssistantTeam` in flight, and the members
    /// running their Assistant here (Sharing's `copy.members`).
    assistants_busy: bool,
    members: Entity<crate::member_spaces::MemberSpacesList>,
    /// EXP-909: the remove landed — the page goes back.
    removed: bool,
    /// #EXP-2549: what of the page this view draws.
    part: DevicePart,
    /// #EDE-359: the page's ONE document, drawn by the IDE's view (`None`:
    /// headless, eDE's This Device module draws it), and the window it
    /// asks in.
    view: Option<Entity<eui_gpui::view::SurfaceView>>,
    window: Option<gpui::AnyWindowHandle>,
    root: serde_json::Value,
    data: serde_json::Map<String, serde_json::Value>,
    /// Where a headless page goes once the device is removed.
    on_removed: Option<Rc<dyn Fn(&mut App)>>,
    _subscriptions: Vec<Subscription>,
}

/// The surface id of a device page's document.
pub(crate) const SURFACE_ID: &str = "device-settings";

/// The lanes' elapsed times move this often while the page shows.
const LANES_TICK: Duration = Duration::from_secs(10);

impl DeviceSettingsView {
    /// #EDE-359: the page with no window (eDE's This Device module draws
    /// its document); `on_removed` runs once the device is removed.
    pub(crate) fn headless(device_row_id: String, part: DevicePart, on_removed: Rc<dyn Fn(&mut App)>, cx: &mut gpui::Context<Self>) -> Self {
        let mut view = Self::build(device_row_id, part, cx);
        view.on_removed = Some(on_removed);
        view.sync(cx);
        view
    }

    /// #EXP-2549: `part` of the page (the Settings dialog's This device ›
    /// General / CI runner, or another device's whole page).
    pub(crate) fn new_part(device_row_id: String, part: DevicePart, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let mut view = Self::build(device_row_id, part, cx);
        view.mount(window, cx);
        view
    }

    /// #EXP-2027: the whole page.
    pub(crate) fn new_page(device_row_id: String, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        Self::new_part(device_row_id, DevicePart::All, window, cx)
    }

    fn build(device_row_id: String, part: DevicePart, cx: &mut gpui::Context<Self>) -> Self {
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
        let own = device_id == steer::persistent_device_id(&crate::session::AuthContext::global(cx).data_dir);
        let (seeded, editor_agents) = Self::baseline_for(&row, own, cx);
        let displays = Self::displays_for(Some(&row), own, cx);
        let space_offered = Self::space_offered_for(Some(&row), own, cx);
        let work_screen_options = domain::work_screen::work_screen_options(&displays, seeded.computer_use_display_id.as_deref(), space_offered);

        let mut subscriptions = vec![
            // EXP-490: a devices delta mirrors the new baseline while open.
            cx.observe(&collections.devices, |this: &mut Self, _, cx| {
                this.resync(cx);
                cx.notify();
            }),
        ];
        if let Some(teams) = Some(collections.teams.clone()) {
            subscriptions.push(cx.observe(&teams, |_: &mut Self, _, cx| cx.notify()));
        }
        if own {
            // The own device's baseline is the hub settings (fresher than
            // the row): the live-update feed for the own-device page.
            let hub = CodingHub::global(cx);
            subscriptions.push(cx.observe(&hub, |this: &mut Self, _, cx| {
                this.resync(cx);
                cx.notify();
            }));
        }
        // EXP-694: the debounce's other half — a rename typed inside the
        // 800ms goes out as the page is released.
        cx.on_release(|this, cx| this.flush_pending_name(cx)).detach();
        let runner = cx.new(crate::ci_run::RunnerSection::headless);
        let models = cx.new(crate::device_models::ModelsSection::headless);
        let sandbox = cx.new(crate::device_sandbox::SandboxSection::headless);
        let members = cx.new(|_| crate::member_spaces::MemberSpacesList::empty());
        subscriptions.push(cx.observe(&runner, |_: &mut Self, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&models, |_: &mut Self, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&sandbox, |_: &mut Self, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&members, |_: &mut Self, _, cx| cx.notify()));
        // #EXP-2582: the lanes' elapsed times move.
        cx.spawn(async move |this: gpui::WeakEntity<Self>, cx| loop {
            cx.background_executor().timer(LANES_TICK).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
        })
        .detach();
        let label = row.label.clone().unwrap_or_default();
        Self {
            device_row_id,
            device_id,
            own,
            name_draft: label.clone(),
            icon_pick: None,
            claude_model: seeded.claude_model.clone(),
            claude_effort: seeded.claude_effort.clone(),
            codex_model: seeded.codex_model.clone(),
            codex_effort: seeded.codex_effort.clone(),
            claude_auto_rotate: seeded.auto_rotate_accounts,
            computer_use: seeded.computer_use,
            computer_use_model: seeded.computer_use_model.clone(),
            work_screen: seeded.computer_use_display_id.clone(),
            work_screen_options,
            genui_model: seeded.genui_model.clone(),
            genui_fallback: seeded.genui_fallback.clone(),
            agent_tab: seeded.default_agent,
            editor_agents,
            seeded_label: label.clone(),
            last_saved_label: label,
            name_save: None,
            seeded,
            busy_section: None,
            rollback: None,
            queued: Vec::new(),
            pending_push: None,
            pending_default: None,
            pending_sharing: Vec::new(),
            parked_for: None,
            section_errors: HashMap::new(),
            section_notes: HashMap::new(),
            tracked: Vec::new(),
            polling: false,
            latest_cli: None,
            latest_requested: false,
            update_busy: false,
            remove_busy: false,
            runner,
            models,
            sandbox,
            assistants_busy: false,
            members,
            removed: false,
            part,
            view: None,
            window: None,
            root: serde_json::Value::Null,
            data: serde_json::Map::new(),
            on_removed: None,
            _subscriptions: subscriptions,
        }
    }

    /// The IDE's view of the document (the Settings dialog's layer; the
    /// Settings search filters it).
    fn mount(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let host: Rc<dyn eui_gpui::host::HostPlugin> = Rc::new(PageHost { page: cx.entity().downgrade(), inner: crate::exponential_ui_host::IdePlugin { media_origin: String::new(), uploads: None } });
        self.view = Some(crate::ci_run::mount_host(SURFACE_ID, host, window, cx));
        self.window = Some(window.window_handle());
        self.sync(cx);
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
        self.parked_for = queries::active_account(cx).map(|account| account.id);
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
        self.forget_parked_unless(queries::active_account(cx).map(|account| account.id));
        // #EDE-359: a parked section with nothing left to write starts no
        // write, so the next one goes at once (else it would wait forever).
        while !self.queued.is_empty() && self.busy_section.is_none() {
            self.drain_one(cx);
        }
    }

    /// #EDE-375: drops the parked writes when `account` is not the one
    /// they were made on (a sign-out, another account): a share parked for
    /// the old account's team never goes out with the new account's client.
    fn forget_parked_unless(&mut self, account: Option<String>) {
        if self.queued.is_empty() || self.parked_for == account {
            return;
        }
        log::info!("[device settings] the account changed: {} parked writes dropped", self.queued.len());
        self.queued.clear();
        self.pending_sharing.clear();
        self.pending_default = None;
        self.pending_push = None;
    }

    fn drain_one(&mut self, cx: &mut gpui::Context<Self>) {
        match self.queued.remove(0) {
            "name" => self.save_name(cx),
            "icon" => self.commit_icon(cx),
            "defaults" => self.save_defaults(cx),
            "default" => {
                if let Some(on) = self.pending_default.take() {
                    self.save_default(on, cx);
                }
            }
            "sharing" => {
                if !self.pending_sharing.is_empty() {
                    let (team_id, shared) = self.pending_sharing.remove(0);
                    if !self.pending_sharing.is_empty() {
                        self.queue_section("sharing");
                    }
                    self.save_sharing(team_id, shared, cx);
                }
            }
            _ => {}
        }
    }

    /// EXP-694: hold the rename until the typing settles ([`NAME_SAVE_DEBOUNCE`]);
    /// a newer keystroke replaces (and so cancels) the pending task.
    fn queue_name_save(&mut self, cx: &mut gpui::Context<Self>) {
        self.name_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NAME_SAVE_DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| this.save_name(cx));
        }));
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
        // #EDE-359: a share that lands mid-write (eDE's page, two quick
        // presses) parks instead of being dropped.
        if self.busy_section.is_some() {
            self.pending_sharing.push((team_id, shared));
            self.queue_section("sharing");
            return;
        }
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
        // #EDE-359: a toggle that lands mid-write parks (the latest wins)
        // instead of being dropped.
        if self.busy_section.is_some() {
            self.pending_default = Some(is_default);
            self.queue_section("default");
            return;
        }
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

    /// NEW-59: re-list the Work screen options when the reported displays
    /// (or the pick a gone display keeps listed, or #EXP-1514 the space
    /// offer) moved.
    fn refresh_work_screen(&mut self, row: Option<&domain::rows::DeviceRow>, cx: &mut gpui::Context<Self>) {
        let displays = Self::displays_for(row, self.own, cx);
        let space_offered = Self::space_offered_for(row, self.own, cx);
        self.work_screen_options = domain::work_screen::work_screen_options(&displays, self.work_screen.as_deref(), space_offered);
    }

    /// EXP-490: mirror the live baseline into the open page — the name and
    /// (EXP-696) the defaults drafts re-seed only while the person has NOT
    /// diverged from the previous baseline, so a background delta never
    /// stomps a draft. (The default and sharing switches hold no draft.)
    fn resync(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(row) = self.row(cx) else {
            return; // row deleted — nothing to mirror
        };
        // EXP-924: the optimistic pick stands until the row says the same.
        if self.icon_pick.is_some() && self.icon_pick == Some(crate::icons::device_icon_name(row.icon.as_deref(), row.is_server())) {
            self.icon_pick = None;
        }
        let label = row.label.clone().unwrap_or_default();
        if label != self.seeded_label {
            if self.name_draft.trim() == self.seeded_label.trim() {
                self.name_draft = label.clone();
                self.last_saved_label = label.clone();
            }
            self.seeded_label = label;
        }
        // NEW-59: the reported displays move with the doctor.
        self.refresh_work_screen(Some(&row), cx);
        let (baseline, editor_agents) = Self::baseline_for(&row, self.own, cx);
        if baseline == self.seeded && editor_agents == self.editor_agents {
            return;
        }
        self.editor_agents = editor_agents;
        // EXP-696: a standing draft the new baseline doesn't match stays
        // (and `seeded` stays, so its next commit still goes out).
        let drafted = self.drafted(cx);
        if drafted != self.seeded && drafted != baseline {
            if !self.editor_agents.contains(&self.agent_tab) {
                self.agent_tab = drafted.default_agent;
            }
            cx.notify();
            return;
        }
        self.claude_model = baseline.claude_model.clone();
        self.claude_effort = baseline.claude_effort.clone();
        self.codex_model = baseline.codex_model.clone();
        self.codex_effort = baseline.codex_effort.clone();
        self.computer_use_model = baseline.computer_use_model.clone();
        self.claude_auto_rotate = baseline.auto_rotate_accounts;
        self.computer_use = baseline.computer_use;
        self.genui_model = baseline.genui_model.clone();
        self.genui_fallback = baseline.genui_fallback.clone();
        self.work_screen = baseline.computer_use_display_id.clone();
        self.refresh_work_screen(Some(&row), cx);
        if !self.editor_agents.contains(&self.agent_tab) {
            self.agent_tab = baseline.default_agent;
        }
        self.seeded = baseline;
        cx.notify();
    }

    /// The drafted launch defaults: the seed baseline with the drafts
    /// overlaid (only launch-default fields matter downstream).
    fn drafted(&self, _cx: &App) -> coding::Settings {
        // EXP-1158: `default_agent` is the machine's LAST USED agent — only
        // the device writes it, so the draft carries the baseline's.
        let mut drafted = self.seeded.clone();
        drafted.claude_model = self.claude_model.clone();
        drafted.claude_effort = self.claude_effort.clone();
        drafted.codex_model = self.codex_model.clone();
        drafted.codex_effort = self.codex_effort.clone();
        drafted.auto_rotate_accounts = self.claude_auto_rotate;
        drafted.computer_use = self.computer_use;
        drafted.computer_use_model = self.computer_use_model.clone();
        drafted.computer_use_display_id = self.work_screen.clone();
        drafted.genui_model = self.genui_model.clone();
        drafted.genui_fallback = self.genui_fallback.clone();
        drafted
    }

    /// EXP-1236 / NEW-59: the Computer use band's model and Work screen rows,
    /// only while the switch is on.
    fn computer_use_rows(&self) -> Vec<device_readiness::TailPicker> {
        if !self.computer_use {
            return Vec::new();
        }
        computer_use_tail(self.computer_use_model.clone(), crate::coding_selects::work_screen_value(self.work_screen.as_deref()).to_string(), &self.work_screen_options)
    }

    /// EXP-694: pay out what the debounce still owes as the page goes away
    /// (taking the task keeps it single-shot).
    fn flush_pending_name(&mut self, cx: &mut App) {
        if self.name_save.take().is_none() {
            return;
        }
        let label = self.name_draft.trim().to_string();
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
        let label = self.name_draft.trim().to_string();
        // A blank name is not a rename, and neither is the value already sent.
        if label.is_empty() || label == self.last_saved_label {
            return;
        }
        if self.busy_section.is_some() {
            self.queue_section("name");
            return;
        }
        let previous = std::mem::replace(&mut self.last_saved_label, label.clone());
        self.rollback = Some(("name", SectionRollback::Label(previous)));
        let device_id = self.device_id.clone();
        self.run_section("name", move |trpc| api::devices::rename(trpc, &device_id, &label), cx);
    }

    /// FEED-36: "Update now…" ends the machine's live sessions, so it
    /// confirms first (the web `MyMachines` twin, copy unchanged).
    fn prompt_update_now(&mut self, label: String, live_sessions: i64, window: Option<&mut Window>, cx: &mut gpui::Context<Self>) {
        let view = cx.entity().downgrade();
        let spec = AlertSpec::new(
            format!("Update \"{label}\" now?"),
            format!(
                "Ends the {live_sessions} live session(s) on this machine (repo-backed sessions can be \
                 resumed from their session page) and restarts it on the new version."
            ),
            "Update now",
        )
        .ok_variant(ButtonVariant::Danger);
        native_dialog::confirm(window, cx, spec, move |cx| {
            let _ = view.update(cx, |this, cx| this.request_update(true, cx));
        });
    }

    /// Remove behind a confirm (the prompts fixture's `remove-device`).
    fn prompt_remove(&mut self, label: String, window: Option<&mut Window>, cx: &mut gpui::Context<Self>) {
        let view = cx.entity().downgrade();
        let spec = AlertSpec::from_prompt("Remove device", &domain::prompts::remove_device(&label));
        native_dialog::confirm(window, cx, spec, move |cx| {
            let _ = view.update(cx, |this, cx| this.remove_device(cx));
        });
    }

    fn label(&self, row: Option<&domain::rows::DeviceRow>) -> String {
        row.and_then(|row| row.label.clone()).filter(|label| !label.trim().is_empty()).unwrap_or_else(|| self.device_id.clone())
    }

    // -- the document's events ----------------------------------------------------

    /// A typed name: saved after [`NAME_SAVE_DEBOUNCE`], at once on blur or
    /// Enter (EXP-694).
    pub(crate) fn input(&mut self, event: &eui_gpui::host::InputEvent, cx: &mut gpui::Context<Self>) {
        if event.name != device_doc::NAME {
            return;
        }
        self.name_draft = event.value.as_str().unwrap_or_default().to_string();
        if event.kind == eui_gpui::host::InputKind::Commit {
            self.name_save = None;
            self.save_name(cx);
        } else {
            self.queue_name_save(cx);
        }
    }

    /// An action of the document; `window` = the IDE's (`None`: headless,
    /// a confirm asks on the page).
    pub(crate) fn action(&mut self, event: eui_gpui::host::ActionEvent, window: Option<&mut Window>, cx: &mut gpui::Context<Self>) {
        let payload = event.payload.clone().unwrap_or(serde_json::Value::Null);
        let value = payload.get("value").and_then(serde_json::Value::as_str).map(str::to_string);
        let checked = payload.get("checked").and_then(serde_json::Value::as_bool);
        let context = |key: &str| event.context.get(key).and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
        let row = self.row(cx);
        match event.name.as_str() {
            device_doc::ICON => {
                if let Some(icon) = value.and_then(|value| registry::DEVICE_ICONS.iter().copied().find(|name| *name == value)) {
                    self.save_icon(icon, cx);
                }
            }
            device_doc::DEFAULT => {
                if let Some(on) = checked {
                    self.save_default(on, cx);
                }
            }
            device_doc::SHARE => {
                let Some(on) = checked else { return };
                let team_id = context("team");
                // #EXP-2231 (device-sandbox.json): the first share turns the
                // sandbox on, so it asks first.
                if domain::device_sandbox::share_needs_confirm(row.as_ref(), on) {
                    let view = cx.entity().downgrade();
                    native_dialog::confirm(window, cx, crate::device_sandbox::share_alert(&context("name"), |_| {}), move |cx| {
                        let team_id = team_id.clone();
                        let _ = view.update(cx, |this, cx| this.save_sharing(team_id, true, cx));
                    });
                    return;
                }
                self.save_sharing(team_id, on, cx);
            }
            device_doc::ASSISTANTS => {
                let Some(on) = checked else { return };
                let team_id = context("team");
                if on {
                    let view = cx.entity().downgrade();
                    native_dialog::confirm(window, cx, crate::member_spaces::opt_in_alert(|_| {}), move |cx| {
                        let team_id = team_id.clone();
                        let _ = view.update(cx, |this, cx| this.save_assistant_team(team_id, true, cx));
                    });
                } else {
                    self.save_assistant_team(team_id, false, cx);
                }
            }
            device_doc::MEMBER_REMOVE => {
                let space = context("space");
                self.members.update(cx, |members, cx| members.remove(space, cx));
            }
            device_doc::SANDBOX => {
                if let Some(on) = checked {
                    self.sandbox.update(cx, |sandbox, cx| sandbox.switched(on, window, cx));
                }
            }
            device_doc::AGENT_TAB => {
                if let Some(agent) = value.as_deref().and_then(CodingAgent::parse) {
                    self.agent_tab = agent;
                }
            }
            device_doc::MODEL | device_doc::EFFORT => {
                let Some(value) = value else { return };
                let slot = match (self.agent_tab, event.name.as_str()) {
                    (CodingAgent::Claude, device_doc::MODEL) => &mut self.claude_model,
                    (CodingAgent::Claude, _) => &mut self.claude_effort,
                    (CodingAgent::Codex, device_doc::MODEL) => &mut self.codex_model,
                    (CodingAgent::Codex, _) => &mut self.codex_effort,
                };
                *slot = value;
                self.save_defaults(cx);
            }
            device_doc::AUTO_ROTATE => {
                if let Some(on) = checked {
                    self.claude_auto_rotate = on;
                    self.save_defaults(cx);
                }
            }
            device_doc::UPDATE => self.request_update(false, cx),
            device_doc::UPDATE_NOW => {
                let live = row.as_ref().and_then(|row| row.active_sessions).unwrap_or(0).max(0);
                self.prompt_update_now(self.label(row.as_ref()), live, window, cx);
            }
            device_doc::REMOVE => self.prompt_remove(self.label(row.as_ref()), window, cx),
            EVENT_GENUI_PICK => self.on_genui_event(&event, cx),
            name if crate::settings::readiness::EVENTS.contains(&name) => {
                let Some(readiness) = crate::settings::readiness::event(name, &event.context, &payload) else { return };
                self.readiness_event(readiness, row.as_ref(), window, cx);
            }
            name if name.starts_with("runner-") => {
                let actor = self.runner.read(cx).part().actor();
                actor(event, cx);
            }
            name if name.starts_with("device-model-") => {
                let actor = self.models.read(cx).part().actor();
                actor(event, cx);
            }
            crate::device_sandbox::HOSTS_EVENT => {
                let actor = self.sandbox.read(cx).hosts_part().actor();
                actor(event, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// The readiness block's rows: a pill, the Computer use switch, a pick
    /// in its model / Work screen rows.
    fn readiness_event(&mut self, event: crate::settings::readiness::Event, row: Option<&domain::rows::DeviceRow>, window: Option<&mut Window>, cx: &mut gpui::Context<Self>) {
        use crate::settings::readiness::Event;
        match event {
            Event::Action { key, action } => {
                if !self.own && action == DoctorAction::Update {
                    // Tracked here so the outcome lands under the row.
                    if let Some(agent) = device_readiness::agent_for(&key) {
                        self.queue_agent_update(agent, cx);
                    }
                    return;
                }
                // #EDE-359: a headless page draws no pill that needs the
                // app's windows ([`Self::readiness_state`]).
                if self.own {
                    device_readiness::run_local_action_in(&key, action, cx);
                    return;
                }
                let Some(window) = window else {
                    log::info!("[ui] device page: {key} {action:?} needs the app's window");
                    return;
                };
                {
                    let label = SharedString::from(self.label(row));
                    device_readiness::run_remote_action(self.device_id.clone(), label, &key, action, window, cx);
                }
            }
            Event::Toggle(on) => {
                // #EXP-2805 (c): this machine's switch turned on here is the
                // person's own (the OS prompt confirms it).
                if on && self.own {
                    coding::computer_switch::person_switched_on();
                }
                self.computer_use = on;
                self.save_defaults(cx);
            }
            Event::Pick { slot, value } => {
                if slot == 0 {
                    self.computer_use_model = value;
                } else {
                    self.work_screen = domain::work_screen::work_screen_picked_id(&value);
                }
                self.save_defaults(cx);
            }
            _ => {}
        }
    }

    // -- the document ----------------------------------------------------------

    /// The readiness block's rows (`/block`), `None` = no block (this
    /// machine before its first doctor run).
    fn readiness_state(&self, row: Option<&domain::rows::DeviceRow>, cx: &mut App) -> Option<serde_json::Value> {
        use crate::settings::readiness::{project, Facts, Shape};
        let busy = if self.own {
            device_readiness::local_busy(cx)
        } else {
            self.tracked.iter().filter_map(|command| command.key.strip_prefix("update ").map(str::to_string)).collect()
        };
        let mut notes = HashMap::new();
        for agent in CodingAgent::ALL {
            if let Some(message) = self.section_notes.get(&format!("update {}", agent.id())) {
                notes.insert(agent.id().to_string(), message.to_string());
            }
        }
        let tail = self.computer_use_rows();
        let paths = HashMap::new();
        let facts = Facts { busy: &busy, toggle: true, notes: &notes, paths: &paths, tail: &tail };
        let doctor = if self.own {
            CodingHub::global(cx).read(cx).doctor.device.clone()?
        } else {
            match device_readiness::parse(row.and_then(|row| row.doctor.as_ref())) {
                Some(doctor) => doctor,
                // An older build (no doctor): the bare Computer use switch row.
                None => return Some(project(Shape::Single(&device_readiness::bare_switch_row(self.computer_use)), &facts)),
            }
        };
        let mut sections = device_readiness::sections(&doctor, self.own, Some(self.computer_use));
        if self.view.is_none() {
            // #EDE-359: Sign in runs in the app's own windows (a login tab,
            // the remote sign-in dialog); a headless page has none to open,
            // so its row reads only (never a dead pill).
            for row in sections.iter_mut().flat_map(|section| section.rows.iter_mut()) {
                if row.pill.is_some_and(|pill| pill.action == DoctorAction::SignIn) {
                    row.pill = None;
                }
            }
        }
        if self.part == DevicePart::ComputerUse {
            sections.retain(|section| section.group == DoctorGroup::ComputerUse);
        }
        Some(project(Shape::Sections(&sections), &facts))
    }

    /// The Update section (EXP-909: server devices only).
    fn update_doc(&mut self, row: Option<&domain::rows::DeviceRow>, online: bool, cx: &mut gpui::Context<Self>) -> device_doc::Update {
        self.ensure_latest_loaded(cx);
        let version = row.and_then(|row| row.version.clone());
        let outdated = crate::machines::update_available(version.as_deref(), self.latest_cli.as_deref());
        let requested = row.is_some_and(|row| row.update_requested_at.is_some());
        let updating = requested || self.update_busy;
        // EXP-411: parked behind live sessions = "Queued".
        let live_sessions = row.and_then(|row| row.active_sessions).unwrap_or(0).max(0);
        let queued = requested && live_sessions > 0;
        let can_update = (online && outdated) || updating;
        device_doc::Update {
            version,
            available: outdated.then(|| self.latest_cli.clone().unwrap_or_default()),
            button: can_update.then_some((if queued { "Queued" } else if updating { "Updating…" } else { "Update" }, updating)),
            tooltip: if queued { QUEUED_UPDATE_TOOLTIP } else { "Ask the daemon to self-update (it restarts when idle)" },
            now: queued && row.is_some(),
            queued_caption: queued.then_some(QUEUED_UPDATE_TOOLTIP),
            amber: device_doc::amber(),
        }
    }

    /// Builds the document as the row and the drafts read now, and shows it
    /// (the IDE's view, or the headless page's copy).
    pub(crate) fn sync(&mut self, cx: &mut gpui::Context<Self>) {
        if self.view.is_none() {
            self.leave_if_removed(None, cx);
        }
        let row = self.row(cx);
        let online = self.online(cx);
        let mine = row.as_ref().and_then(|row| row.user_id.clone()).is_some_and(|user_id| queries::active_account(cx).is_some_and(|me| me.user_id == user_id));
        let mut data = serde_json::Map::new();
        data.insert("pane".into(), serde_json::json!({"name": self.name_draft}));
        let mut input = device_doc::PageInput::default();
        let runner_input = row.clone().map(|device| crate::ci_run::RunnerInput { device, owner: mine, specimen: false });
        let runner = |this: &mut Self, input: Option<crate::ci_run::RunnerInput>, data: &mut serde_json::Map<String, serde_json::Value>, cx: &mut gpui::Context<Self>| {
            let input = input?;
            this.runner.update(cx, |runner, cx| {
                runner.set_input(input, cx);
                runner.sync(cx);
            });
            let runner = this.runner.read(cx);
            data.extend(runner.part().data().clone());
            Some(runner.part().tree().clone())
        };
        if self.part == DevicePart::Runner {
            // #EXP-2549: This device › CI runner = the runner section alone.
            input.runner = runner(self, runner_input, &mut data, cx);
        } else if self.part == DevicePart::ComputerUse {
            // #EDE-359: Settings › Computer Use = its readiness section alone.
            if let Some(block) = self.readiness_state(row.as_ref(), cx) {
                input.readiness = true;
                data.insert("block".into(), block);
            }
        } else {
            let server = row.as_ref().is_some_and(|row| row.is_server());
            let cloud = row.as_ref().is_some_and(|row| crate::cloud_device::CloudDeviceSource::view(row, cx).is_some());
            // #EXP-2369: a cloud device wears the cloud glyph, never pickable.
            let icon = if cloud { crate::cloud_device::kind_glyph_name().to_string() } else { self.icon_name(row.as_ref()).to_string() };
            input.identity = Some((icon, mine && !cloud));
            input.default = Some(row.as_ref().and_then(|row| row.is_default).unwrap_or(false));
            input.saving = ["name", "icon", "default"].iter().any(|section| self.busy_section == Some(*section));
            if server {
                // #EXP-2161: the members list follows this row and its opt-ins.
                let (row_id, version) = (row.as_ref().map(|row| row.id.clone()), row.as_ref().map(|row| row.assistant_team_ids.join(",")).unwrap_or_default());
                self.members.update(cx, |members, cx| members.set_device(row_id, version, cx));
                input.sharing = Some(self.sharing_doc(row.as_ref(), cx));
                // #EXP-2231: the Sandbox group, right under Sharing.
                if let Some(row) = row.as_ref().filter(|row| row.device_id.is_some()) {
                    let sandbox_input = crate::device_sandbox::SandboxInput {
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
                    input.sandbox = self.sandbox.update(cx, |sandbox, cx| {
                        sandbox.set_input(sandbox_input, cx);
                        sandbox.doc(cx)
                    });
                    if let Some((_, hosts)) = input.sandbox.as_ref().and_then(|sandbox| sandbox.hosts.as_ref()) {
                        data.extend(hosts.clone());
                    }
                }
            }
            // EXP-1196: the readiness block (its Computer use band carries
            // the device's switch, saved with the launch defaults).
            if let Some(block) = self.readiness_state(row.as_ref(), cx) {
                input.readiness = true;
                data.insert("block".into(), block);
            }
            // #EXP-2524: the genUI block after the Computer use band.
            let ctx = self.genui_context(row.as_ref(), online, mine, cx);
            input.genui = Some(genui_tree(&domain::genui_model::genui_model_view(&ctx)));
            // #EXP-2582: the job queue.
            let doctor = if self.own {
                CodingHub::global(cx).read(cx).doctor.device.as_ref().and_then(|doctor| serde_json::to_value(doctor).ok())
            } else {
                row.as_ref().and_then(|row| row.doctor.clone())
            };
            input.lanes = crate::device_lanes::lanes_tree(domain::devices_list::lane_entries(doctor.as_ref()).as_deref(), chrono::Utc::now().timestamp_millis());
            // The agent defaults: the tab falls back with its body.
            let agents = self.editor_agents.clone();
            let tab = if agents.contains(&self.agent_tab) { self.agent_tab } else { agents.first().copied().unwrap_or(self.agent_tab) };
            let (model, effort) = match tab {
                CodingAgent::Claude => (self.claude_model.clone(), self.claude_effort.clone()),
                CodingAgent::Codex => (self.codex_model.clone(), self.codex_effort.clone()),
            };
            let defaults = device_doc::Defaults {
                agents: &agents,
                tab,
                model: &model,
                effort: &effort,
                auto_rotate: (tab == CodingAgent::Claude).then_some(self.claude_auto_rotate),
                offline: !online,
                saving: self.busy_section == Some("defaults"),
            };
            if self.part == DevicePart::All {
                input.runner = runner(self, runner_input, &mut data, cx);
                // #EXP-2248: the Models section after the runner's.
                if let Some(row) = row.clone() {
                    let source = crate::device_models::ModelsSource::Remote { row, owner: mine, online };
                    let shows = self.models.update(cx, |models, cx| {
                        models.set_source(source, cx);
                        models.sync(cx)
                    });
                    if shows {
                        input.models = Some(self.models.read(cx).part().tree().clone());
                    }
                }
            }
            // EXP-909: Update and Remove are the LAST two sections ×4.
            if server {
                input.update = Some(self.update_doc(row.as_ref(), online, cx));
            }
            input.danger = row.is_some().then_some(self.remove_busy);
            input.defaults = Some(defaults);
            let root = device_doc::document(&input, self.on_removed.is_some(), cx);
            self.show(root, data, cx);
            return;
        }
        let root = device_doc::document(&input, self.on_removed.is_some(), cx);
        self.show(root, data, cx);
    }

    /// FEED-33: one switch per team the member belongs to; #EXP-2161 the
    /// members' Assistants opt-in under each shared one, then the members.
    fn sharing_doc(&mut self, row: Option<&domain::rows::DeviceRow>, cx: &mut gpui::Context<Self>) -> device_doc::Sharing {
        let teams = Store::global(cx).collections().teams_sorted(cx);
        let busy = self.busy_section.is_some();
        let doctor = device_readiness::parse(row.and_then(|row| row.doctor.as_ref()));
        let kind = row.and_then(|row| row.kind.clone()).unwrap_or_default();
        let teams = teams
            .into_iter()
            .map(|team| {
                let checked = row.is_some_and(|row| row.is_shared_with(&team.id));
                let opt_in = (checked && !self.device_id.is_empty()).then(|| {
                    let on = row.is_some_and(|row| row.is_assistant_team(&team.id));
                    let (disabled, detail) = crate::member_spaces::opt_in_row(on, &kind, doctor.as_ref());
                    device_doc::OptIn { checked: on, disabled: disabled || self.assistants_busy, detail: detail.filter(|_| disabled) }
                });
                device_doc::ShareTeam { id: team.id.clone(), name: team.name.to_string(), checked, disabled: busy, opt_in }
            })
            .collect();
        let (members, removing) = self.members.update(cx, |members, _| members.shown());
        device_doc::Sharing {
            teams,
            members: members.into_iter().map(|(space_id, name)| device_doc::Member { space_id, name }).collect(),
            removing,
            saving: self.busy_section == Some("sharing"),
        }
    }

    /// Shows `root` and `data` where they changed.
    fn show(&mut self, root: serde_json::Value, data: serde_json::Map<String, serde_json::Value>, cx: &mut gpui::Context<Self>) {
        let mut changed = false;
        if root != self.root {
            if let Some(view) = &self.view {
                let mut last = self.root.clone();
                crate::ci_run::show(view, &mut last, root.clone(), cx);
            }
            self.root = root;
            changed = true;
        }
        for (key, value) in &data {
            if self.data.get(key) == Some(value) {
                continue;
            }
            if let Some(view) = &self.view {
                crate::ci_run::set_data(view, &format!("/{key}"), value.clone(), cx);
            }
            changed = true;
        }
        if changed || data.len() != self.data.len() {
            self.data = data;
            if self.view.is_none() {
                // #EDE-359: a headless page's publisher observes it.
                cx.notify();
            }
        }
    }

    /// #EDE-359: the document as a page of the holder bus carries it.
    pub(crate) fn document(&self) -> serde_json::Value {
        serde_json::json!({"surfaceId": SURFACE_ID, "root": self.root, "data": self.data})
    }

    /// EXP-909: once the remove landed, back to where the person came from.
    fn leave_if_removed(&mut self, window: Option<&mut Window>, cx: &mut gpui::Context<Self>) {
        if !std::mem::take(&mut self.removed) {
            return;
        }
        match (window, self.on_removed.clone()) {
            (Some(window), _) => window.defer(cx, |window, cx| crate::navigation::go_back(window, cx)),
            (None, Some(on_removed)) => on_removed(cx),
            (None, None) => {}
        }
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

/// FEED-33: the caption under the Sharing group.
pub(crate) const SHARE_CAPTION: &str = "Teammates of a shared team can start sessions on this device.";

/// FEED-36: the caption under a QUEUED update (EXP-1489: the next pause
/// between turns, at most 10 minutes). Web `QUEUED_UPDATE_TOOLTIP`, ×4.
const QUEUED_UPDATE_TOOLTIP: &str = "Live sessions hold this update for at most 10 minutes — \
     the device then restarts itself and every session continues.";

impl Render for DeviceSettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "DeviceSettingsView").entered();
        self.leave_if_removed(Some(window), cx);
        self.sync(cx);
        match &self.view {
            Some(view) if !self.root.is_null() => div().w_full().min_w_0().child(view.clone()).into_any_element(),
            _ => crate::settings::settings_skeleton("device-skeleton", cx),
        }
    }
}

/// The document's events go to the page (in its window, the IDE's).
struct PageHost {
    page: gpui::WeakEntity<DeviceSettingsView>,
    inner: crate::exponential_ui_host::IdePlugin,
}

impl eui_gpui::host::HostPlugin for PageHost {
    fn icon(&self, name: &str) -> Option<SharedString> {
        eui_gpui::host::HostPlugin::icon(&self.inner, name)
    }

    fn on_unknown(&self, node: &eui_core::surface::PlacedNode) {
        self.inner.on_unknown(node)
    }

    fn on_action(&self, event: &eui_gpui::host::ActionEvent, cx: &mut App) {
        let (page, event) = (self.page.clone(), event.clone());
        cx.defer(move |cx| {
            let Some(window) = page.upgrade().and_then(|page| page.read(cx).window) else { return };
            let _ = window.update(cx, |_, window, cx| {
                let _ = page.update(cx, |page, cx| page.action(event, Some(window), cx));
            });
        });
    }

    fn on_input(&self, event: &eui_gpui::host::InputEvent, cx: &mut App) {
        let (page, event) = (self.page.clone(), event.clone());
        cx.defer(move |cx| {
            let _ = page.update(cx, |page, cx| page.input(&event, cx));
        });
    }
}

/// #EDE-359: a headless page's events (eDE's This Device module).
#[cfg(target_os = "linux")]
pub(crate) fn headless_event(page: &Entity<DeviceSettingsView>, event: api::bus::DocEvent, cx: &mut App) {
    match crate::ede_docs::action_event(SURFACE_ID, event) {
        Ok(action) => page.update(cx, |page, cx| {
            page.action(action, None, cx);
            page.leave_if_removed(None, cx);
            page.sync(cx);
        }),
        Err(input) => page.update(cx, |page, cx| {
            page.input(&input, cx);
            page.sync(cx);
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EDE-375: writes parked on one account are dropped once another is
    /// signed in; on the same account they still go out.
    #[test]
    #[cfg(target_os = "linux")]
    fn parked_writes_of_another_account_are_dropped() {
        let mut cx = crate::shell_bench::headless();
        let view = cx.update(|cx| {
            crate::init(cx);
            let store = sync::Store::open(cx, None, None);
            cx.set_global(store);
            crate::settings_bench::seeded_device(cx);
            cx.new(|cx| DeviceSettingsView::headless("row-1".into(), DevicePart::General, Rc::new(|_| {}), cx))
        });
        cx.run_until_parked();
        let park = |view: &Entity<DeviceSettingsView>, account: &str, cx: &mut gpui::HeadlessAppContext| {
            cx.update(|cx| {
                view.update(cx, |this, cx| {
                    this.busy_section = None;
                    this.parked_for = Some(account.to_string());
                    this.pending_sharing = vec![("t1".into(), true)];
                    this.queued = vec!["sharing"];
                    this.drain_queued(cx);
                    (this.busy_section, this.queued.len(), this.pending_sharing.len())
                })
            })
        };
        assert_eq!(park(&view, "another-account", &mut cx), (None, 0, 0), "nothing of the old account's goes out");
        assert_eq!(park(&view, "acc", &mut cx), (Some("sharing"), 0, 0), "the same account's share goes out");
        std::mem::forget((view, cx));
    }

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
