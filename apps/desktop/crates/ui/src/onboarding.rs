//! First-run onboarding (EXP-367/EXP-725, #EXP-2298) — rendered by the
//! Shell INSTEAD of the rail+dock whenever a step applies (like the login
//! surface; the rail is the trunk-sync lifecycle driver, so no clone is
//! attempted until the wizard finishes).
//!
//! #EXP-2298: the account steps are the ONE team-setup flow of
//! `packages/domain-contract/fixtures/team-setup.json` ([`TeamSetupView`]):
//! `first` (welcome, team, board, people, devices, done) for a person
//! without a team or a resumed owner, `join` for a claimed email invite or
//! the welcome page's Join, and `newTeam` from the team switcher's New team
//! ([`start_new_team`]). A run, once open, OUTRANKS the account state; its
//! end (the done step's Open, or New team's close) stamps onboarding
//! complete (server + the local mirror in accounts.json).
//!
//! The standalone devices step (`WizardStep::Devices`) stays: on every fresh
//! install of an already-onboarded account, and back at startup while coding
//! is unusable (EXP-409) — the per-device `tools_setup_seen` gate,
//! independent of the account. It is the ONE hard gate (EXP-369): without
//! git its button is disabled. `EXP_SKIP_ONBOARDING=1` bypasses the whole
//! wizard (dev/CI machines without agent CLIs) but never a New team.

use domain::team_setup::{self as team_setup_spec, setup_entry, EntrySignals, SetupEntry, SetupStep};
use gpui::{
    div, px, App, AppContext as _, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement, Render, StatefulInteractiveElement as _, Styled, Subscription, Window,
};
use gpui_component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Icon};
use sync::Store;

use crate::coding_flow::CodingHub;
use crate::icons::registry;
use crate::queries;
use crate::session::AuthContext;
use crate::settings::doctor_section::DoctorPanel;
use crate::team_setup::{SetupClosed, SetupOutcome, TeamSetupView};

/// EXP-725 — the wizard COPY, one place per platform and byte-identical
/// across all four. Source of truth:
/// `apps/web/src/components/onboarding/onboarding-copy.ts`; the web test
/// `onboarding-copy.test.ts` reads THIS file off disk and asserts every
/// literal appears here verbatim.
///
/// Rules that drift test depends on: ONE single-line literal per constant, no
/// escapes, no `"` inside a string. Step-1 (team choice/create/join) copy is
/// NOT part of the shared set and stays inline below.
#[allow(dead_code)]
pub(crate) mod copy {
    pub const BOARD_TITLE: &str = "Create your first board";
    pub const BOARD_SUBTITLE: &str = "Boards hold your issues. Connect a GitHub repository to code on them. Everything can be changed later.";
    /// The embedded `CreateBoardDialogView` owns its own submit
    /// button, so the wizard never renders this one — it lives here because
    /// the shared contract (and its drift test) covers it.
    #[allow(dead_code)]
    pub const BOARD_CREATE: &str = "Create board";

    pub const INVITE_TITLE: &str = "Invite your teammates";
    /// Undrawn (web parity: the Invite step carries its title alone); kept
    /// for the ×4 copy drift test.
    #[allow(dead_code)]
    pub const INVITE_SUBTITLE: &str = "Teammates share boards, reviews and the inbox. You can also invite people later from team settings.";
    pub const INVITE_GENERATE: &str = "Generate invite link";
    pub const INVITE_COPY: &str = "Copy link";
    /// The `Clipboard` control paints its own copied state; the literal is
    /// still part of the shared contract.
    #[allow(dead_code)]
    pub const INVITE_COPIED: &str = "Copied";

    // EXP-1196: the desktop's devices step is "Set up this device" (the
    // device-doctor fixture's copy) with the readiness block alone; these
    // stay because the shared copy contract (and its drift test) covers them.
    #[allow(dead_code)]
    pub const DEVICES_TITLE: &str = "Set up your devices";
    #[allow(dead_code)]
    pub const DEVICES_YOURS: &str = "Your devices";
    #[allow(dead_code)]
    pub const DEVICES_NONE: &str = "No devices yet. Sign in on the desktop app or a server and it shows up here.";

    pub const SKIP: &str = "Skip for now";
    pub const CONTINUE: &str = "Continue";
}

/// Mirror the server's onboarding stamp into accounts.json (one-way; warm
/// starts never re-fetch the session, so this is the only local source of
/// the gate between logins). Safe to call repeatedly.
pub(crate) fn stamp_local_onboarding(cx: &mut App) {
    let Some(account) = queries::active_account(cx) else {
        return;
    };
    if account.onboarding_completed_at.is_some() {
        return;
    }
    let now = chrono::Utc::now().to_rfc3339();
    if let Some(auth) = cx.try_global::<AuthContext>() {
        auth.auth.set_onboarding_completed(&account.id, &now);
    }
}

/// The wizard's current step. `Syncing` = account steps apply but the teams
/// shape hasn't landed — render a quiet loading surface, NEVER a flash of
/// "no team" (§4.1: empty-because-loading is not empty).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WizardStep {
    Syncing,
    /// #EXP-2298: the team-setup flow (team-setup.json) runs `entry`.
    Setup(SetupEntry),
    /// The standalone per-device tools gate (fresh install of an onboarded
    /// account, or the EXP-409 re-entry).
    Devices,
}

/// Pure step resolution (unit-tested below). `run` = the entry of the
/// team-setup run already open in this window: it OUTRANKS the account
/// state (creating the board, accepting an invite and New team all happen
/// with the account already onboarded, and the run still has its later
/// steps). `signals` = team-setup.json's entry signals, read only while the
/// account's onboarding is pending.
pub(crate) fn resolve_step(
    account_pending: bool,
    teams_ready: bool,
    signals: EntrySignals,
    run: Option<SetupEntry>,
    tools_pending: bool,
) -> Option<WizardStep> {
    if let Some(entry) = run {
        return Some(WizardStep::Setup(entry));
    }
    if account_pending {
        if !teams_ready {
            return Some(WizardStep::Syncing);
        }
        if let Some(entry) = setup_entry(EntrySignals { onboarded: false, ..signals }) {
            return Some(WizardStep::Setup(entry));
        }
    }
    if tools_pending {
        return Some(WizardStep::Devices);
    }
    None
}

/// DEV-ONLY (§11.4 headless verification, the EXP_DEV_* family): the step a
/// capture run opens the wizard on, without synthetic input.
/// `EXP_DEV_ONBOARDING=choice|create|join|invite|devices` (the shots
/// pipeline's names; `invite` = the people step) or a team-setup.json step
/// key. Anything else (and unset) keeps the ordinary start. Never document
/// for users.
fn dev_onboarding() -> Option<SetupStep> {
    dev_onboarding_step(&std::env::var("EXP_DEV_ONBOARDING").ok()?)
}

/// [`dev_onboarding`]'s parse, pure (its test sets no process env).
fn dev_onboarding_step(value: &str) -> Option<SetupStep> {
    match value.trim() {
        "choice" => Some(SetupStep::Welcome),
        "create" => Some(SetupStep::Team),
        "invite" => Some(SetupStep::People),
        other => SetupStep::from_key(other),
    }
}

/// `EXP_SKIP_ONBOARDING=1` (benches, captures): the wizard stays away.
/// #EXP-2637: a test asks per thread ([`skip_for_test`]), never with
/// `set_var`, which every parallel test of the process would see.
fn skip_requested() -> bool {
    #[cfg(test)]
    if SKIP.with(std::cell::Cell::get) {
        return true;
    }
    std::env::var("EXP_SKIP_ONBOARDING").as_deref() == Ok("1")
}

#[cfg(test)]
thread_local! {
    static SKIP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`skip_requested`] for this test thread only.
#[cfg(test)]
pub(crate) fn skip_for_test(on: bool) {
    SKIP.with(|skip| skip.set(on));
}

/// #EXP-2298: a run asked for in a window — New team (the team switcher,
/// the team picker, the zero-team empty state; the team the person came
/// from is the copy-from source) or a pending invite (the
/// `exponential://invite/<token>` deep link = `join`).
#[derive(Clone, Debug)]
enum SetupRequest {
    NewTeam(Option<String>),
    Join(String),
}

#[derive(Default)]
struct SetupRequests(Vec<(Option<gpui::WindowId>, SetupRequest)>);
impl gpui::Global for SetupRequests {}

/// `window_id` `None` = the first window that can take it (a cold start's
/// deep link arrives before the window opens).
fn request(window_id: Option<gpui::WindowId>, cx: &mut App, request: SetupRequest) {
    let requests = &mut cx.default_global::<SetupRequests>().0;
    // A second invite link before the sign-in replaces the first.
    if matches!(request, SetupRequest::Join(_)) {
        requests.retain(|(_, queued)| !matches!(queued, SetupRequest::Join(_)));
    }
    requests.push((window_id, request));
    cx.refresh_windows();
}

/// Open New team in `window` (the `CreateTeam` action's handler).
pub(crate) fn start_new_team(window: &mut Window, cx: &mut App) {
    let nav = crate::navigation::nav_for_window(window, cx);
    let source = crate::navigation::screen_team_id(&nav, cx);
    request(Some(window.window_handle().window_id()), cx, SetupRequest::NewTeam(source));
}

/// Open the join flow on a pending invite `token` in the window; signed out,
/// it opens once the window's sign-in is through (the Shell draws the wizard
/// only while signed in, the request stays queued).
pub(crate) fn start_join(window_id: Option<gpui::WindowId>, cx: &mut App, token: String) {
    request(window_id, cx, SetupRequest::Join(token));
}

/// Headless window pictures: the tools step (which comes back while this
/// machine's agents are signed out) never covers the shell.
#[cfg(test)]
pub(crate) struct BenchSkipsToolsStep;
#[cfg(test)]
impl gpui::Global for BenchSkipsToolsStep {}

pub struct OnboardingView {
    /// The account the session latches belong to — reset on account switch.
    account_id: Option<String>,
    /// This view's window (New team requests are per window).
    window_id: gpui::WindowId,
    /// Session latch: the account steps finished (the run ended) — never
    /// re-enter without waiting for the persistence round-trips.
    account_steps_done: bool,
    /// Session latch for the tools step (persisted as `tools_setup_seen`).
    tools_step_done: bool,
    /// The open team-setup run.
    run: Option<(SetupEntry, Entity<TeamSetupView>)>,
    /// DEV-ONLY start step, re-read on every account switch.
    dev: Option<SetupStep>,
    doctor: Option<Entity<DoctorPanel>>,
    _subscriptions: Vec<Subscription>,
}

impl OnboardingView {
    pub fn new(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let store = Store::global(cx).clone();
        let mut subscriptions = store.observe_collections(cx);
        // Session flips (sign-in/out, account switch) re-evaluate the gate;
        // the account-latch reset rides the same observer.
        subscriptions.push(cx.observe(&store.state(), |this: &mut Self, _, cx| {
            this.sync_account(cx);
            cx.notify();
        }));
        // Settings/doctor changes (tools_setup_seen, report landing).
        let hub = CodingHub::global(cx);
        subscriptions.push(cx.observe(&hub, |_, _, cx| cx.notify()));
        cx.default_global::<SetupRequests>();
        subscriptions.push(cx.observe_global::<SetupRequests>(|_, cx| cx.notify()));

        let mut this = Self {
            account_id: None,
            window_id: window.window_handle().window_id(),
            account_steps_done: false,
            tools_step_done: false,
            run: None,
            dev: dev_onboarding(),
            doctor: None,
            _subscriptions: subscriptions,
        };
        this.sync_account(cx);
        this
    }

    /// Reset the per-account latches (and the open run) when the signed-in
    /// account changes.
    fn sync_account(&mut self, cx: &mut gpui::Context<Self>) {
        let current = queries::active_account(cx).map(|account| account.id);
        if current != self.account_id {
            self.account_id = current;
            self.account_steps_done = false;
            self.tools_step_done = false;
            self.run = None;
            self.dev = dev_onboarding();
        }
    }

    /// Whether the Shell must render the wizard instead of the app.
    /// Read-only — safe from the Shell's render path.
    pub fn is_active(&self, cx: &App) -> bool {
        if self.run.is_none() && skip_requested() && !self.new_team_requested(cx) {
            return false;
        }
        // #EDE-227: eDE's component shows no onboarding (the shell's
        // Connect and Settings are the desktop's).
        if crate::ede_component::is_component() {
            return false;
        }
        self.new_team_requested(cx) || self.desired_step(cx).is_some()
    }

    fn new_team_requested(&self, cx: &App) -> bool {
        cx.try_global::<SetupRequests>().is_some_and(|requests| requests.0.iter().any(|(id, _)| id.is_none_or(|id| id == self.window_id)))
    }

    fn account_pending(&self, cx: &App) -> bool {
        !self.account_steps_done
            && queries::active_account(cx)
                .is_some_and(|account| account.onboarding_completed_at.is_none())
    }

    fn tools_pending(&self, cx: &App) -> bool {
        if self.tools_step_done {
            return false;
        }
        // Headless pictures run on machines whose agents are signed out.
        #[cfg(test)]
        if cx.has_global::<BenchSkipsToolsStep>() {
            return false;
        }
        let Some(hub) = CodingHub::global_ref(cx) else {
            return false;
        };
        let hub = hub.read(cx);
        if !hub.settings.tools_setup_seen {
            return true;
        }
        // EXP-409: even after the first-run latch, the tools step comes BACK
        // at startup while coding is fully unusable — no git, or no runnable
        // agent (not installed OR installed-but-signed-out both count).
        // Gated on a LANDED report so the wizard never flashes while the
        // first probe is still running; "Set up later" dismisses it for the
        // session.
        hub.doctor
            .report
            .as_ref()
            .is_some_and(|report| !report.git.ok || !report.any_agent_ok())
    }

    /// team-setup.json's entry signals from the synced collections, and the
    /// team a resumed run opens on (an owned team for `first`, else the
    /// oldest).
    fn entry_signals(&self, cx: &App) -> (EntrySignals, Option<String>, Option<String>) {
        let collections = Store::global(cx).collections();
        let teams = collections.teams_sorted(cx);
        let me = queries::active_account(cx).map(|account| account.user_id).unwrap_or_default();
        let owned = teams.iter().find(|team| {
            collections
                .team_members
                .read(cx)
                .iter()
                .any(|m| m.team_id == team.id && m.user_id == me && m.role.as_deref() == Some("owner"))
        });
        let signals = EntrySignals {
            pending_invite: false,
            has_team: !teams.is_empty(),
            owns_team: owned.is_some(),
            onboarded: false,
        };
        (signals, owned.map(|team| team.id.clone()), teams.first().map(|team| team.id.clone()))
    }

    fn desired_step(&self, cx: &App) -> Option<WizardStep> {
        // Not signed in → the Shell renders the login surface, not us.
        queries::active_account(cx)?;
        let collections = Store::global(cx).collections();
        let teams_ready = collections.teams.read(cx).is_ready();
        let (signals, _, _) = self.entry_signals(cx);
        resolve_step(
            self.account_pending(cx),
            teams_ready,
            signals,
            self.run.as_ref().map(|(entry, _)| *entry),
            self.tools_pending(cx),
        )
    }

    /// Open the run for `entry` (on its existing team when resumed).
    fn start_run(&mut self, entry: SetupEntry, source: Option<String>, token: Option<String>, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let (signals, owned, oldest) = self.entry_signals(cx);
        let team_id = match entry {
            SetupEntry::NewTeam => None,
            SetupEntry::Join if token.is_some() => None,
            SetupEntry::First if signals.has_team => owned.or(oldest),
            SetupEntry::Join if signals.has_team => oldest,
            _ => None,
        };
        let dev = self.dev.take();
        let view = cx.new(|cx| {
            let mut view = TeamSetupView::new(entry, team_id, token, source, window, cx);
            if let Some(step) = dev {
                view.jump(step, cx);
            }
            view
        });
        self._subscriptions.push(cx.subscribe(&view, |this: &mut Self, _, closed: &SetupClosed, cx| {
            this.close_run(closed.0.clone(), cx);
        }));
        self.run = Some((entry, view));
    }

    /// The run ended: open its team, stamp onboarding (team-setup.json: the
    /// done step's open completes it too, so a skipped board never re-opens
    /// the wizard), and close the device gate the run's devices step covered.
    fn close_run(&mut self, outcome: SetupOutcome, cx: &mut gpui::Context<Self>) {
        let Some((entry, _)) = self.run.take() else { return };
        if let SetupOutcome::Open { team_id } = outcome {
            if let Some(team_id) = team_id {
                crate::navigation::remember_team(cx, team_id);
            }
            self.complete_account_steps(cx);
            if entry != SetupEntry::NewTeam {
                self.complete_tools_step(cx);
            }
        }
        cx.notify();
    }

    /// The account steps are satisfied (the run ended): latch, mirror the
    /// stamp locally, and fire the idempotent server mutation best-effort.
    fn complete_account_steps(&mut self, cx: &mut gpui::Context<Self>) {
        let already = self.account_steps_done;
        self.account_steps_done = true;
        stamp_local_onboarding(cx);
        if let Some(trpc) = queries::trpc_client(cx) {
            cx.background_executor()
                .spawn(async move {
                    if let Err(err) = api::onboarding::complete(&trpc) {
                        log::warn!("[ui] onboarding.complete failed (best-effort): {err}");
                    }
                })
                .detach();
        }
        if !already {
            cx.notify();
        }
    }

    /// Continue / "Set up later" on the tools step: latch + persist the
    /// per-device flag through the hub (merge-preserving save).
    fn complete_tools_step(&mut self, cx: &mut gpui::Context<Self>) {
        if self.tools_step_done {
            return;
        }
        self.tools_step_done = true;
        let hub = CodingHub::global(cx);
        let mut settings = hub.read(cx).settings.clone();
        if !settings.tools_setup_seen {
            settings.tools_setup_seen = true;
            let _ = CodingHub::save_settings(&hub, settings, cx);
        }
        cx.notify();
    }

    /// EXP-1196 — "Set up this device": THIS device's readiness block and
    /// nothing else (the standalone gate).
    fn devices_page(
        &mut self,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::AnyElement {
        if self.doctor.is_none() {
            self.doctor =
                Some(cx.new(|cx| DoctorPanel::new(window, cx).without_recheck()));
        }
        self.doctor
            .clone()
            .expect("created above")
            .into_any_element()
    }

    /// The standalone tools gate's card (EXP-1196): the readiness block
    /// scrolls inside a window-fitting card, its footer pinned under it.
    fn render_devices_gate(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> gpui::AnyElement {
        let body = self.devices_page(window, cx);
        let (report, device, running) = CodingHub::global_ref(cx)
            .map(|hub| {
                let hub = hub.read(cx);
                (hub.doctor.report.clone(), hub.doctor.device.clone(), hub.doctor.running)
            })
            .unwrap_or((None, None, false));
        // EXP-369: git is a HARD gate — nothing the IDE does with a
        // repository works without it. A missing agent CLI only blocks
        // coding, so it keeps the skip. EXP-1196: the footer is exactly the
        // two pills; the first one is a filled Continue once an agent is
        // runnable.
        let git_ok = report.as_ref().is_some_and(|report| report.git.ok);
        let ready = crate::device_readiness::first_run_ready(device.as_ref());
        let advance = if ready {
            crate::surface::glass_pill_button_primary("onboarding-tools-continue", crate::surface::PillSize::Sm)
                .label(crate::device_readiness::CONTINUE)
        } else {
            crate::surface::glass_pill_button("onboarding-tools-continue", crate::surface::PillSize::Sm, cx)
                .label(crate::device_readiness::SKIP)
                .disabled(!git_ok)
        };
        let footer = h_flex()
            .items_center()
            .justify_end()
            .gap_2()
            .child(advance.on_click(cx.listener(|this, _, _, cx| this.complete_tools_step(cx))))
            .child(crate::settings::doctor_section::recheck_button("onboarding-tools-recheck", running, cx));
        let head = v_flex()
            .p_6()
            .items_center()
            .gap_1p5()
            .text_center()
            .child(
                div()
                    .size(px(48.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(cx.theme().primary.opacity(0.1))
                    .child(Icon::new(registry::NAV_DEVICES).size(px(24.)).text_color(cx.theme().primary)),
            )
            .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(crate::device_readiness::LOCAL_TITLE));
        let column = v_flex().w_full().max_w(px(672.)).max_h_full().min_h_0().px_6().child(
            crate::surface::glass_group()
                .max_h_full()
                .min_h_0()
                .child(head)
                .child(crate::surface::glass_row_divider(
                    div().id("onboarding-devices-scroll").flex_1().min_h_0().overflow_y_scroll().p_6().child(body),
                ))
                .child(crate::surface::glass_row_divider(div().px_6().py_4().child(footer))),
        );
        div()
            .size_full()
            .py_8()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .text_color(cx.theme().foreground)
            .child(column.min_h_0())
            .children(signed_in_footer(cx))
            .into_any_element()
    }
}

impl Render for OnboardingView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "OnboardingView").entered();
        self.sync_account(cx);

        // A run asked for in this window opens (one at a time). An invite
        // replaces a run without a team (the welcome page); one that has its
        // team finishes first, the invite waits for it.
        let request = cx.try_global::<SetupRequests>().and_then(|requests| requests.0.iter().position(|(id, _)| id.is_none_or(|id| id == self.window_id)));
        if let Some(at) = request {
            let joins = matches!(cx.global::<SetupRequests>().0[at].1, SetupRequest::Join(_));
            let replaces = self.run.as_ref().is_none_or(|(_, view)| joins && !view.read(cx).has_team());
            if replaces || !joins {
                let (_, request) = cx.global_mut::<SetupRequests>().0.remove(at);
                if replaces {
                    match request {
                        SetupRequest::NewTeam(source) => self.start_run(SetupEntry::NewTeam, source, None, window, cx),
                        SetupRequest::Join(token) => self.start_run(SetupEntry::Join, None, Some(token), window, cx),
                    }
                }
            }
        }

        let Some(step) = self.desired_step(cx) else {
            // Inactive — the Shell should not be rendering us; stay blank
            // for the one frame until it re-evaluates.
            return div().into_any_element();
        };

        match step {
            // EXP-1259 D8: the team list's rows as placeholders.
            WizardStep::Syncing => {
                let skeleton = crate::feedback::skeleton_rows(
                    "onboarding-teams-skeleton",
                    crate::feedback::SKELETON_ROWS,
                    crate::settings::SETTINGS_ROW_H,
                    cx,
                );
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(v_flex().w_full().max_w(px(team_setup_spec::frame_max_width())).px_6().child(skeleton))
                    .into_any_element()
            }
            WizardStep::Devices => self.render_devices_gate(window, cx),
            WizardStep::Setup(entry) => {
                if self.run.is_none() {
                    self.start_run(entry, None, None, window, cx);
                }
                let run = self.run.as_ref().map(|(_, view)| view.clone()).expect("started above");
                // FRAME: the centred column (the wizard owns the window like
                // the first run); it scrolls when a step runs taller than
                // the window. The signed-in footer under every step.
                div()
                    .id("onboarding-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .text_color(cx.theme().foreground)
                    .child(
                        // min-height, not height: a step taller than the
                        // window grows the scroll extent instead of being
                        // centred past the top edge.
                        div().w_full().min_h_full().flex().items_center().justify_center().child(
                            v_flex()
                                .w_full()
                                .max_w(px(team_setup_spec::frame_max_width() + 48.))
                                .px_6()
                                .my_8()
                                .items_center()
                                .child(run)
                                .children(signed_in_footer(cx)),
                        ),
                    )
                    .into_any_element()
            }
        }
    }
}

/// The web wizard's `SignedInFooter` ×4: muted "Signed in as {email} · Sign
/// out", the last word a link. `None` without an active account (nobody to
/// sign out).
fn signed_in_footer(cx: &App) -> Option<gpui::AnyElement> {
    let email = queries::active_account(cx)?.email;
    let muted = cx.theme().muted_foreground;
    let foreground = cx.theme().foreground;
    Some(
        h_flex()
            .mt_4()
            .w_full()
            .justify_center()
            .items_center()
            .gap_1()
            .text_xs()
            .text_color(muted)
            .child(div().min_w_0().truncate().child(signed_in_label(&email)))
            .child(div().flex_shrink_0().child("·"))
            .child(
                div()
                    .id("onboarding-sign-out")
                    .role(gpui::Role::Button)
                    .aria_label(SIGN_OUT)
                    .flex_shrink_0()
                    .cursor_pointer()
                    .hover(move |style| style.text_color(foreground))
                    .child(SIGN_OUT)
                    .on_click(|_, _, cx| drop(crate::sign_out_active(cx))),
            )
            .into_any_element(),
    )
}

const SIGN_OUT: &str = "Sign out";

fn signed_in_label(email: &str) -> String {
    format!("Signed in as {email}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The footer copy ×4 (web `wizard.test.tsx`).
    #[test]
    fn signed_in_footer_copy() {
        assert_eq!(signed_in_label("who@example.com"), "Signed in as who@example.com");
        assert_eq!(SIGN_OUT, "Sign out");
    }

    fn signals(has_team: bool, owns_team: bool) -> EntrySignals {
        EntrySignals { pending_invite: false, has_team, owns_team, onboarded: false }
    }

    /// EXP-367/#EXP-2298: the step machine — a skeleton while the teams
    /// shape loads (NEVER a "no team" flash), then team-setup.json's entry,
    /// an open run outranking the account, and finally the per-device
    /// tools gate, independent of the account's state.
    #[test]
    fn step_resolution() {
        // Fresh account, teams still syncing → hold.
        assert_eq!(resolve_step(true, false, signals(false, false), None, true), Some(WizardStep::Syncing));
        // No team → first.
        assert_eq!(resolve_step(true, true, signals(false, false), None, true), Some(WizardStep::Setup(SetupEntry::First)));
        // An owner not onboarded resumes first; a claimed invite joins.
        assert_eq!(resolve_step(true, true, signals(true, true), None, false), Some(WizardStep::Setup(SetupEntry::First)));
        assert_eq!(resolve_step(true, true, signals(true, false), None, false), Some(WizardStep::Setup(SetupEntry::Join)));
        // An open run wins over a completed account (the board create
        // already stamped it server-side) and over the tools gate.
        assert_eq!(resolve_step(false, true, signals(true, true), Some(SetupEntry::First), true), Some(WizardStep::Setup(SetupEntry::First)));
        assert_eq!(resolve_step(false, true, signals(true, true), Some(SetupEntry::NewTeam), false), Some(WizardStep::Setup(SetupEntry::NewTeam)));
        // Onboarded account, fresh install → only the tools gate (teams
        // readiness is irrelevant — nothing account-shaped is pending).
        assert_eq!(resolve_step(false, false, signals(false, false), None, true), Some(WizardStep::Devices));
        // Everything satisfied → inactive.
        assert_eq!(resolve_step(false, true, signals(true, true), None, false), None);
    }

    /// EXP-642/#EXP-2298: the DEV-ONLY start step — unset/garbage keeps the
    /// ordinary start; the shots pipeline's names map onto the steps.
    #[test]
    fn dev_onboarding_reads_the_env_override() {
        // #EXP-2637: the parse alone; a `set_var` here leaked into every
        // parallel test of the process.
        assert_eq!(dev_onboarding_step(""), None);
        for (value, expected) in [
            ("choice", Some(SetupStep::Welcome)),
            ("create", Some(SetupStep::Team)),
            ("join", Some(SetupStep::Join)),
            ("invite", Some(SetupStep::People)),
            ("devices", Some(SetupStep::Devices)),
            ("done", Some(SetupStep::Done)),
            ("nonsense", None),
        ] {
            assert_eq!(dev_onboarding_step(value), expected, "{value}");
        }
    }

    /// EXP-725: the shared copy is what the other three clients render — the
    /// web drift test reads these literals out of this file, so a rename or a
    /// reflow here breaks it deliberately. Guard the two rules it depends on.
    #[test]
    fn shared_copy_is_single_line_and_unescaped() {
        for (name, value) in [
            ("BOARD_TITLE", copy::BOARD_TITLE),
            ("BOARD_SUBTITLE", copy::BOARD_SUBTITLE),
            ("BOARD_CREATE", copy::BOARD_CREATE),
            ("INVITE_TITLE", copy::INVITE_TITLE),
            ("INVITE_SUBTITLE", copy::INVITE_SUBTITLE),
            ("INVITE_GENERATE", copy::INVITE_GENERATE),
            ("INVITE_COPY", copy::INVITE_COPY),
            ("INVITE_COPIED", copy::INVITE_COPIED),
            ("DEVICES_TITLE", copy::DEVICES_TITLE),
            ("DEVICES_YOURS", copy::DEVICES_YOURS),
            ("DEVICES_NONE", copy::DEVICES_NONE),
            ("SKIP", copy::SKIP),
            ("CONTINUE", copy::CONTINUE),
        ] {
            assert!(!value.is_empty(), "{name} is empty");
            assert!(!value.contains('\n'), "{name} spans lines");
            assert!(!value.contains('"'), "{name} carries a quote");
            assert!(!value.contains('\\'), "{name} carries an escape");
            assert_eq!(value.trim(), value, "{name} has edge whitespace");
        }
        // team-setup.json carries the same words.
        assert_eq!(team_setup_spec::copy("board.title"), copy::BOARD_TITLE);
        assert_eq!(team_setup_spec::copy("people.title"), copy::INVITE_TITLE);
        assert_eq!(team_setup_spec::copy("skip"), copy::SKIP);
        assert_eq!(team_setup_spec::copy("continue"), copy::CONTINUE);
    }
}
