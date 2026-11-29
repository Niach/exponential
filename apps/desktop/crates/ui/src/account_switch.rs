//! EXP-849 (interface C/D) — continuing a run on ANOTHER agent account.
//!
//! A "switch" is not a new concept: it is a RESUME that names a different
//! account profile (EXP-1294: of the SAME `sessions` row, asked for with one
//! `sessions.send` message naming the `account`; the hosting device does the
//! work). This module is the decision surface over it — which accounts the
//! run could move to, whether it may move right now, and the one call that
//! starts it.
//!
//! Three rules the UI must never relax, each enforced here rather than at the
//! call sites (there are several):
//!
//! * **Claude only.** Codex keeps one login per session by contract: its
//!   conversation lives inside the login's own rollout store, and switching
//!   would mean `codex logout` on a credential other machines share
//!   (interface E). Codex rows are OFFERED — so the reader sees why — and
//!   disabled with the reason.
//! * **Between turns only.** The agent has to be stopped and restarted, so a
//!   switch mid-turn would truncate exactly the output the reader is waiting
//!   for. The turn slot (EXP-848) is the authority.
//! * **The first message after a switch is slower and costs the NEW account
//!   more**, because the other account's transcript is replayed into it. Said
//!   once, where the switch is offered.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    div, AnyElement, App, IntoElement, ParentElement, SharedString, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{
    h_flex, v_flex, ActiveTheme as _, Disableable as _,
};

use crate::controls::{WebControl as _, WebText as _};

use coding::agent_accounts::Health;
use coding::CodingAgent;

// ---------------------------------------------------------------------------
// EXP-849 — the copy, byte-identical ×4
// ---------------------------------------------------------------------------
//
// Hand-mirrored with `SessionAccountSwitch` (Android
// `domain/SessionAccountSwitch.kt`, iOS `ExpCore/Domain/SessionAccountSwitch`)
// and the web `session-account-switch.tsx`: same section title, same control
// labels, same refusal sentences. A refusal always names the thing the person
// can change, and it is shown ON the disabled control rather than hiding it, so
// the switch never silently disappears mid-run.

/// The account block's title.
pub(crate) const SECTION_TITLE: &str = "Accounts";

/// The primary control on an account row.
pub(crate) const SWITCH_LABEL: &str = "Switch to this account";

/// The rate-limit wall's PRIMARY button.
pub(crate) const WALL_SWITCH_LABEL: &str = "Switch account";

/// What a switch costs, said ONCE where the switch is offered — EXP-1051 moved
/// it ONTO the control, as the second line of the offer's own tooltip. (The web
/// copy-lock test reads this file for the literal; it stays byte-identical.)
pub(crate) const COST_NOTE: &str =
    "The session continues under the other account. Re-reading the transcript once costs tokens.";

const REASON_AGENT: &str = "Only claude can switch accounts during a session.";
const REASON_OFFLINE: &str = "The machine is offline.";
pub(crate) const REASON_BUSY: &str = "The agent is working — switching waits for the turn to finish.";
const REASON_SIGNED_OUT: &str = "Sign in to this account on that machine first.";
const REASON_NEEDS_RELOGIN: &str = "This account needs a re-login on that machine.";

/// One account a run could move to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SwitchTarget {
    pub profile_id: String,
    pub label: String,
    /// The identity caption — the email, else the plan, else the label.
    pub caption: String,
    /// EXP-909: the login's PLAN, when the machine reported one. The sheet's
    /// header prints it once, muted, behind an email caption (a caption that
    /// IS the plan never repeats it); no row ever does.
    pub plan: Option<String>,
    pub health: Health,
    pub usage: Option<coding::agent_usage::AgentUsage>,
    /// This is the account the run is ON.
    pub current: bool,
    /// `None` = offerable; `Some(reason)` = rendered disabled with the reason.
    pub blocked: Option<String>,
}

impl SwitchTarget {
    /// #EXP-1535: whether the composer's Account › row may be picked — never
    /// the login the run is already on (web `REASON_ALREADY`), never one the
    /// switch refuses (the run's own refusal or the login's).
    pub(crate) fn pickable(&self) -> bool {
        !self.current && self.blocked.is_none()
    }
}

/// #EXP-1535 (composer-menu.json `conditions.account`): a session's or an
/// agent chat's "+" offers Account › while the session is live (its row
/// synced, not ended), its device is online and the viewer
/// `canSteerSession`. A refusal past that (not claude, busy, a broken login)
/// DISABLES rows; it never hides the submenu.
pub(crate) fn composer_offers_account(live: bool, device_online: bool, can_steer: bool) -> bool {
    live && device_online && can_steer
}

/// #EXP-1535: the session composer's Account › value — the login the run
/// is on (its caption), else none.
pub(crate) fn current_caption(targets: &[SwitchTarget]) -> Option<String> {
    targets.iter().find(|target| target.current).map(|target| target.caption.clone())
}

/// EXP-909 — WHICH of the host's logins the run is ON, in the order a client
/// can know it (web `activeAccountIndex`, mirrored ×4):
///
/// 1. the run's own `agent_account` when it names one of the listed logins —
///    the local run record for a run hosted here, the synced column otherwise;
/// 2. else the login whose email matches the machine's TOP-LEVEL report for
///    the agent (`agentAccounts[agent].email` — what the agent CLI answers
///    for the config dir it is actually pointed at);
/// 3. else the machine's ACTIVE login;
/// 4. else none — and then every row is simply "another account".
///
/// Never a guess beyond these: guessing mis-labels the header (EXP-875 §1 —
/// a run on dennis@ read as danny@, stale re-login badge and all).
fn current_profile(
    rows: &[&crate::usage_bar::AgentProfileUsageRow],
    current_account: Option<&str>,
    reported_email: Option<&str>,
) -> Option<String> {
    let named = current_account
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .and_then(|id| rows.iter().find(|row| row.profile_id == id));
    if let Some(row) = named {
        return Some(row.profile_id.clone());
    }
    let email = reported_email.map(str::trim).filter(|email| !email.is_empty());
    if let Some(email) = email {
        if let Some(row) = rows
            .iter()
            .find(|row| row.email.as_deref().map(str::trim) == Some(email))
        {
            return Some(row.profile_id.clone());
        }
    }
    rows.iter()
        .find(|row| row.active)
        .map(|row| row.profile_id.clone())
}

/// EXP-849 — the switch decision for one run: the accounts its HOST machine
/// holds for its agent, and whether the switch may happen now.
///
/// `rows` are [`crate::usage_bar::agent_profile_usage_rows`] already filtered
/// to nothing in particular — this picks the host device's rows for `agent`
/// out of them, so the numbers shown beside each account are the same ones the
/// Devices page shows.
///
/// `current_account` is the run's own account (EXP-909) and `reported_email`
/// the machine's top-level login for the agent; together they resolve the
/// header's row through [`current_profile`].
pub(crate) fn switch_targets(
    rows: &[crate::usage_bar::AgentProfileUsageRow],
    device_id: &str,
    agent: CodingAgent,
    current_account: Option<&str>,
    reported_email: Option<&str>,
    working: bool,
) -> Vec<SwitchTarget> {
    let host_rows: Vec<&crate::usage_bar::AgentProfileUsageRow> = rows
        .iter()
        .filter(|row| row.device_id == device_id && row.agent == agent.id())
        .collect();
    let current_account = current_profile(&host_rows, current_account, reported_email);
    let mut targets: Vec<SwitchTarget> = host_rows
        .iter()
        .map(|row| {
            let current = Some(&row.profile_id) == current_account.as_ref();
            // The refusal ORDER is the ×4 one (`SessionAccountSwitch.refusal`):
            // the run's own facts first (agent, host, turn), the
            // account's own last. A broken login is still LISTED — it is an
            // account on this machine, and the reader wants to know — just
            // never offered: resuming into it would fail at the first request.
            let blocked = (agent != CodingAgent::Claude)
                .then_some(REASON_AGENT)
                .or_else(|| (!row.online).then_some(REASON_OFFLINE))
                .or_else(|| working.then_some(REASON_BUSY))
                .or_else(|| (row.health == Health::NeedsRelogin).then_some(REASON_NEEDS_RELOGIN))
                .or_else(|| {
                    (!row.signed_in || row.health == Health::SignedOut)
                        .then_some(REASON_SIGNED_OUT)
                });
            SwitchTarget {
                profile_id: row.profile_id.clone(),
                label: crate::usage_bar::login_label(row),
                caption: caption_of(row),
                plan: row.plan.clone(),
                health: row.health,
                usage: row.usage.clone(),
                current,
                // The account the run is already on is never a target: the row
                // says "in use" instead of refusing a switch nobody asked for.
                blocked: if current {
                    None
                } else {
                    blocked.map(str::to_string)
                },
            }
        })
        .collect();
    // The current account first, then the order the machine sent them (a
    // stable sort) — a heartbeat cannot reorder the sheet under the pointer.
    targets.sort_by(|a, b| b.current.cmp(&a.current));
    // EXP-1051: no footer note any more. Every refusal — the run's own facts
    // as much as the account's — is already ON its row, and the row's switch
    // control wears it as its tooltip: the sentence sits where the thing it
    // refuses is, and a row nobody can take never looks merely broken.
    targets
}

/// EXP-862 — the account's identity, never its status: the email, else the
/// plan (an agent may report a provider, never an address), else "No email"
/// (EXP-1013: never the profile's internal label). A signed-out account used to title itself "Not signed in", which
/// said what the refusal under the rows already says and buried the only
/// identifying thing the row had (iOS `SessionAccountSwitch.caption`, Android
/// `SessionAccountOption.caption`, desktop [`crate::usage_bar::login_label`]).
fn caption_of(row: &crate::usage_bar::AgentProfileUsageRow) -> String {
    crate::usage_bar::login_label(row)
}

/// EXP-849 — what the usage sheet needs to offer an account switch for ONE
/// run. Plain data: the sheet renders inside a popover closure, which has no
/// view to ask.
#[derive(Clone, Debug)]
pub(crate) struct SwitchContext {
    pub session_id: String,
    pub device_id: Option<String>,
    pub local: bool,
    pub agent: coding::CodingAgent,
    /// A turn is in flight — every target is disabled with the reason.
    pub working: bool,
}

impl SwitchContext {
    /// EXP-909 — the account the run SPENDS, as this client can know it: the
    /// local run record for a run hosted here (the launcher wrote it), else
    /// the synced `sessions.account` the host stamped at start.
    ///
    /// `None` = genuinely unknown — an older host that never stamped the
    /// column, or a row that has not synced yet. It is never guessed:
    /// [`current_profile`] falls back to the machine's own report instead.
    fn current_account(&self, cx: &App) -> Option<String> {
        if self.local {
            // #PERF-22: read on every frame of the dock and the composer.
            if let Some(record) = coding::run_registry::get_cached(
                &crate::coding_flow::coding_data_dir(cx),
                &self.session_id,
            ) {
                if let Some(account) = record.account() {
                    return Some(account);
                }
            }
        }
        let store = sync::Store::try_global(cx)?;
        let sessions = store.collections().sessions.read(cx);
        sessions
            .get(&self.session_id)
            .and_then(|row| row.account.as_deref())
            .map(str::trim)
            .filter(|account| !account.is_empty())
            .map(str::to_string)
    }

    /// The machine's TOP-LEVEL login for the agent (`agentAccounts[agent]
    /// .email`) — what the agent CLI answers for the config dir it is
    /// actually pointed at. The second rung of [`current_profile`]: a run
    /// whose account this client cannot read still lands on the right row
    /// whenever the machine named an address.
    fn reported_email(&self, cx: &App) -> Option<String> {
        let device_id = self.device_id.as_deref()?;
        let store = sync::Store::try_global(cx)?;
        let devices = store.collections().devices.read(cx);
        let row = devices
            .iter()
            .find(|row| row.device_id.as_deref() == Some(device_id))?;
        let account = crate::device_settings::parse_agent_map::<coding::AgentAccount>(
            row.agent_accounts.as_ref(),
        )
        .remove(self.agent.id())?;
        account
            .email
            .map(|email| email.trim().to_string())
            .filter(|email| !email.is_empty())
    }

    /// #EXP-1791 — whether the run's host can still answer a usage read: a
    /// run hosted HERE always can (this process reads it); another machine
    /// only while its synced row is online.
    pub(crate) fn host_online(&self, cx: &App) -> bool {
        if self.local {
            return true;
        }
        let Some(device_id) = self.device_id.as_deref() else {
            return false;
        };
        let Some(store) = sync::Store::try_global(cx) else {
            return false;
        };
        let now_ms = chrono::Utc::now().timestamp_millis();
        let devices = store.collections().devices.read(cx);
        devices
            .iter()
            .filter(|row| row.device_id.as_deref() == Some(device_id))
            .any(|row| crate::device_settings::row_is_online(row.last_seen_at.as_deref(), now_ms))
    }

    /// EXP-863 — the switch decision for this run: every account its host
    /// holds for the agent, the current one included and flagged. `None` when
    /// the machine reported no account at all for the agent (nothing to say,
    /// and nothing to switch), or the row has not synced its device yet.
    pub(crate) fn resolve(&self, cx: &App) -> Option<Vec<SwitchTarget>> {
        let device_id = self.device_id.as_deref()?;
        let mut rows = crate::usage_bar::device_profile_rows(cx);
        if self.local {
            // A run hosted HERE switches through this process's own launcher:
            // the synced row's `last_seen_at` says nothing about it, and a
            // stalled heartbeat must not wall off the one way out of a
            // rate-limited run.
            for row in rows.iter_mut().filter(|row| row.device_id == device_id) {
                row.online = true;
            }
        }
        let targets = switch_targets(
            &rows,
            device_id,
            self.agent,
            self.current_account(cx).as_deref(),
            self.reported_email(cx).as_deref(),
            self.working,
        );
        (!targets.is_empty()).then_some(targets)
    }

    /// EXP-863/EXP-909 — the rows of the sheet's "Accounts" section: ONLY the
    /// accounts the run is NOT on (the one it is on is the sheet's header),
    /// each with its caption + health, an ICON-ONLY switch control and its
    /// mini usage line. `None` when there is no other account, so the caller
    /// omits the section.
    ///
    /// EXP-909 dropped the full-width "Switch to this account" button: at
    /// 320 px it pushed every email into an ellipsis, and the sentence still
    /// rides the control as its tooltip. EXP-1051 dropped the sentences UNDER
    /// the rows with it: a row reports an account, its control reports what
    /// can be done about it.
    pub(crate) fn render_account_rows(
        &self,
        targets: &[SwitchTarget],
        cx: &App,
    ) -> Option<AnyElement> {
        self.device_id.as_ref()?;
        let others: Vec<&SwitchTarget> = targets.iter().filter(|target| !target.current).collect();
        if others.is_empty() {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        let now_epoch = chrono::Utc::now().timestamp();
        let mut block = v_flex().w_full().min_w_0().gap_2p5();
        for (index, target) in others.into_iter().enumerate() {
            let session_id = self.session_id.clone();
            let local = self.local;
            let profile_id = target.profile_id.clone();
            let offerable = target.blocked.is_none();
            let mut row = v_flex().w_full().min_w_0().gap_1().child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .child(SharedString::from(target.caption.clone())),
                    )
                    .children(crate::usage_bar::health_badge(target.health, cx))
                    // EXP-849: the control is DISABLED with its reason, never
                    // hidden — a switch that silently disappears mid-run
                    // reads as a bug, and the reason is the whole point.
                    // EXP-909: icon-only (the ×4 swap concept), the sentence
                    // on its tooltip. EXP-1051: that tooltip is now the ONLY
                    // place either sentence lives — the refusal when the
                    // control is disabled, the offer plus its one-time cost
                    // when it is not, both on the control they are about.
                    .child(
                        Button::new(("session-use-account", index))
                            .ghost()
                            .web_icon_xs()
                            .icon(crate::icons::registry::UI_SWAP)
                            .tooltip(match target.blocked.as_deref() {
                                Some(reason) => SharedString::from(reason.to_string()),
                                None => SharedString::from(format!("{SWITCH_LABEL}\n{COST_NOTE}")),
                            })
                            .disabled(!offerable)
                            .on_click(move |_, window, cx| {
                                switch_to(
                                    session_id.clone(),
                                    local,
                                    profile_id.clone(),
                                    window,
                                    cx,
                                );
                            }),
                    ),
            );
            // EXP-909: the mini line — three tiny meters under the identity,
            // dimmed and captioned with their age when they are no longer
            // current (never hidden: an old number still answers the
            // question the reader opened the sheet with).
            if let Some(usage) = target.usage.as_ref() {
                let age = crate::usage_bar::usage_age(Some(usage), now_epoch);
                // EXP-944: no reset captions here — the picker's preview is a
                // tight row, and the Devices page is where a limit is planned
                // around.
                if let Some(mini) = crate::usage_bar::render_usage_mini(usage, None, cx) {
                    row = row.child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_0p5()
                            .when(age.is_some(), |this| this.opacity(0.5))
                            .child(mini)
                            .children(age.map(|line| {
                                div()
                                    .text_2xs()
                                    .text_color(muted)
                                    .child(SharedString::from(line))
                            })),
                    );
                }
            }
            block = block.child(row);
        }
        Some(block.into_any_element())
    }
}

impl SwitchContext {
    /// EXP-849 — the account block on its own (the rate-limit wall's "Switch
    /// account" popover, `steer_viewer`): the "Accounts" title over the OTHER
    /// accounts' rows, each refusal on its own control (EXP-1051). `None` when
    /// the machine reported no account for the agent, or holds no other one
    /// — a popover that can only explain itself is worse than none. The
    /// session header's usage sheet composes the same pieces itself, with the
    /// context window and the active account above them.
    pub(crate) fn render(&self, cx: &App) -> Option<AnyElement> {
        let targets = self.resolve(cx)?;
        let rows = self.render_account_rows(&targets, cx)?;
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(crate::usage_bar::sheet_section_title(SECTION_TITLE, cx))
                .child(rows)
                .into_any_element(),
        )
    }
}

/// EXP-849 — start the switch of `session_id` onto `profile_id`.
///
/// EXP-1294: the database is the bus, so a switch is ONE `sessions.send`
/// message naming the `account` — the hosting device (this one or another of
/// mine) stops the agent between turns and resumes the SAME row on that
/// login. `profile_id` rides VERBATIM: the presence of `account` is what
/// makes the message a switch (×4 `SessionAccountSwitch.wireAccount`).
pub(crate) fn switch_to(
    session_id: String,
    local: bool,
    profile_id: String,
    window: &mut Window,
    cx: &mut App,
) {
    // EXP-1158: a person's local switch moves this machine's last used login
    // (a remote one is stamped by its launcher).
    let agent = local
        .then(|| {
            coding::run_registry::get(&crate::coding_flow::coding_data_dir(cx), &session_id)
                .map(|record| record.agent)
        })
        .flatten();
    if !end_then_resume_on_account(session_id, profile_id.clone(), cx) {
        crate::toast::show(
            crate::action_error::failed_toast("switch", "the account", Some(REASON_BUSY.into())),
            window,
            cx,
        );
        return;
    }
    if let Some(agent) = agent {
        coding::record_last_used(&crate::coding_flow::coding_data_dir(cx), agent, Some(&profile_id));
        crate::device_sync::beat_soon(cx);
    }
}

/// EXP-849 — continue `session_id` on `profile_id`: a person's switch.
///
/// `false` = refused because the agent is MID-TURN (a switch then would
/// truncate exactly the output the reader is waiting for; the caller says so,
/// [`REASON_BUSY`] is the ×4 sentence). The turn slot is the authority: the
/// local engine's own signal for a session hosted here, the synced `busy`
/// column otherwise.
///
/// EXP-1294: the switch is an account-only `sessions.send{sessionId,
/// account}`: the server moves the synced `sessions.account`, and the
/// HOSTING device (this one or another) sees it move and resumes the SAME
/// row on that login between turns (`coding::pickup` Switch). The account
/// rotation (EXP-1005) switches its local runs directly
/// ([`crate::session_pickup::switch_locally`]). A refusal is the usual
/// "Couldn't switch the account" toast.
pub(crate) fn end_then_resume_on_account(
    session_id: String,
    profile_id: String,
    cx: &mut App,
) -> bool {
    let local_busy = crate::coding_flow::LocalSessions::global(cx)
        .read(cx)
        .session_for_id(&session_id)
        .map(|session| !session.host.session.turn_signal().is_idle());
    let busy = local_busy.unwrap_or_else(|| {
        crate::session_data::session(&session_id, cx).is_some_and(|row| row.busy)
    });
    if busy {
        return false;
    }
    let Some(trpc) = crate::queries::trpc_client(cx) else {
        crate::action_error::failed_action("switch", "the account", None, cx);
        return true;
    };
    let mut input = api::sessions::SendInput::message(&session_id, "", Vec::new());
    input.account = Some(profile_id);
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move { api::sessions::send(&trpc, &input) })
            .await;
        if let Err(err) = result {
            let _ = cx.update(|cx| {
                crate::action_error::failed_action_err("switch", "the account", &err, cx);
            });
        }
    })
    .detach();
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage_bar::AgentProfileUsageRow;

    /// The machine's last used login in these fixtures.
    const HOME: &str = "4e5f6a7b";

    fn row(profile: &str, signed_in: bool, health: Health) -> AgentProfileUsageRow {
        AgentProfileUsageRow {
            key: format!("dev-1:claude:{profile}"),
            device_id: "dev-1".into(),
            device_label: "Studio".into(),
            mine: true,
            online: true,
            agent: "claude".into(),
            profile_id: profile.into(),
            active: profile == HOME,
            signed_in,
            email: Some(format!("{profile}@acme.test")),
            plan: None,
            usage: None,
            checked_at: None,
            health,
            unmonitored: false,
            token_expires_at: None,
            usage_from_token: false,
        }
    }

    /// The three rules, each as its own refusal: claude-only, between turns
    /// only, and something to switch TO — plus the host fact (offline), in
    /// the ×4 refusal order.
    /// #EXP-1535: the composer's Account › is offered on a live, online,
    /// steerable session; its rows are THE switch targets, the current login
    /// checked but never pickable, every refusal disabling its row.
    #[test]
    fn the_composer_account_rows_are_the_switch_targets() {
        assert!(composer_offers_account(true, true, true));
        assert!(!composer_offers_account(false, true, true), "an ended session");
        assert!(!composer_offers_account(true, false, true), "an offline device");
        assert!(!composer_offers_account(true, true, false), "a viewer who cannot steer");

        let rows = vec![
            row(HOME, true, Health::Ok),
            row("0a1b2c3d", true, Health::Ok),
            row("badc0ffe", true, Health::NeedsRelogin),
        ];
        let targets = switch_targets(&rows, "dev-1", CodingAgent::Claude, Some(HOME), None, false);
        assert_eq!(current_caption(&targets).as_deref(), Some("4e5f6a7b@acme.test"));
        let pickable: Vec<bool> = targets.iter().map(SwitchTarget::pickable).collect();
        assert_eq!(pickable, vec![false, true, false], "current, healthy, needs re-login");

        // A run-level refusal (busy; codex) disables EVERY row, never hides one.
        let codex: Vec<AgentProfileUsageRow> =
            rows.iter().cloned().map(|row| AgentProfileUsageRow { agent: "codex".into(), ..row }).collect();
        for targets in [
            switch_targets(&rows, "dev-1", CodingAgent::Claude, Some(HOME), None, true),
            switch_targets(&codex, "dev-1", CodingAgent::Codex, Some(HOME), None, false),
        ] {
            assert_eq!(targets.len(), 3);
            assert!(targets.iter().all(|target| !target.pickable()));
        }
    }

    #[test]
    fn switch_targets_enforce_the_three_rules() {
        let rows = vec![
            row(HOME, true, Health::Ok),
            row("0a1b2c3d", true, Health::Ok),
            row("deadbeef", false, Health::SignedOut),
            row("badc0ffe", true, Health::NeedsRelogin),
        ];

        // Idle claude on the home login: the other healthy account is
        // offerable, the broken ones are listed with their own sentence.
        let targets = switch_targets(&rows, "dev-1", CodingAgent::Claude, None, None, false);
        assert_eq!(targets.len(), 4);
        assert!(targets[0].current, "the run's own account leads");
        assert_eq!(targets[0].profile_id, HOME);
        let by_id = |id: &str| targets.iter().find(|t| t.profile_id == id).unwrap().clone();
        assert_eq!(by_id("0a1b2c3d").blocked, None);
        assert_eq!(
            by_id("deadbeef").blocked.as_deref(),
            Some("Sign in to this account on that machine first.")
        );
        assert_eq!(
            by_id("badc0ffe").blocked.as_deref(),
            Some("This account needs a re-login on that machine.")
        );

        // Mid-turn: every target is disabled and every control says why, in
        // the ×4 sentence.
        let targets = switch_targets(&rows, "dev-1", CodingAgent::Claude, None, None, true);
        assert!(targets
            .iter()
            .filter(|target| !target.current)
            .all(|target| target.blocked.as_deref()
                == Some("The agent is working — switching waits for the turn to finish.")));

        // Codex: refused outright, whatever it holds.
        let codex: Vec<AgentProfileUsageRow> = rows
            .iter()
            .cloned()
            .map(|mut row| {
                row.agent = "codex".into();
                row
            })
            .collect();
        let targets = switch_targets(&codex, "dev-1", CodingAgent::Codex, None, None, false);
        assert!(targets
            .iter()
            .filter(|target| !target.current)
            .all(|target| target.blocked.as_deref()
                == Some("Only claude can switch accounts during a session.")));

        // An offline host: the run's own facts outrank the accounts' (the ×4
        // order).
        let offline: Vec<AgentProfileUsageRow> = rows
            .iter()
            .cloned()
            .map(|mut row| {
                row.online = false;
                row
            })
            .collect();
        let targets =
            switch_targets(&offline, "dev-1", CodingAgent::Claude, None, None, false);
        assert_eq!(
            targets
                .iter()
                .find(|target| target.profile_id == "0a1b2c3d")
                .and_then(|target| target.blocked.as_deref()),
            Some("The machine is offline.")
        );

        // One login only: nothing to switch to — the section hides itself.
        let targets =
            switch_targets(&rows[..1], "dev-1", CodingAgent::Claude, None, None, false);
        assert!(targets.iter().all(|target| target.current));

        // Another machine's rows are never offered here.
        let targets = switch_targets(&rows, "dev-2", CodingAgent::Claude, None, None, false);
        assert!(targets.is_empty());

        // The run's CURRENT account is the one it records, not the default.
        let targets = switch_targets(&rows, "dev-1", CodingAgent::Claude, Some("0a1b2c3d"), None, false);
        assert!(targets[0].current && targets[0].profile_id == "0a1b2c3d");
    }

    /// EXP-909 (web `activeAccountIndex`, mirrored ×4): which login the run is
    /// ON — its own account when it names one, else the machine's reported
    /// email, else the machine's active login, else NONE. Never `system` by
    /// default: that is what made a run on one account wear another's address
    /// and its stale re-login badge (EXP-875 §1).
    #[test]
    fn the_runs_account_is_resolved_never_guessed() {
        let rows = vec![
            row(HOME, true, Health::Ok),
            row("0a1b2c3d", true, Health::Ok),
        ];
        let current = |targets: &[SwitchTarget]| {
            targets
                .iter()
                .find(|target| target.current)
                .map(|target| target.profile_id.clone())
        };

        // 1. The run's own account, when it names a listed login.
        let targets = switch_targets(
            &rows,
            "dev-1",
            CodingAgent::Claude,
            Some("0a1b2c3d"),
            None,
            false,
        );
        assert_eq!(current(&targets).as_deref(), Some("0a1b2c3d"));

        // An account this machine does not hold falls through to the next
        // rung rather than leaving the header on a row that is not there.
        let targets = switch_targets(
            &rows,
            "dev-1",
            CodingAgent::Claude,
            Some("gone"),
            Some("0a1b2c3d@acme.test"),
            false,
        );
        assert_eq!(current(&targets).as_deref(), Some("0a1b2c3d"));

        // 2. The machine's top-level email, when the run says nothing.
        let targets = switch_targets(
            &rows,
            "dev-1",
            CodingAgent::Claude,
            None,
            Some("0a1b2c3d@acme.test"),
            false,
        );
        assert_eq!(current(&targets).as_deref(), Some("0a1b2c3d"));

        // 3. The machine's ACTIVE login, when neither is known.
        let targets =
            switch_targets(&rows, "dev-1", CodingAgent::Claude, None, None, false);
        assert_eq!(current(&targets).as_deref(), Some(HOME));

        // 4. Nothing to go on at all: no row claims to be the run's, and
        //    none is assumed.
        let named_only = vec![
            row("0a1b2c3d", true, Health::Ok),
            row("deadbeef", true, Health::Ok),
        ];
        let targets = switch_targets(
            &named_only,
            "dev-1",
            CodingAgent::Claude,
            None,
            None,
            false,
        );
        assert_eq!(current(&targets), None);
        assert!(targets.iter().all(|target| !target.current));
    }

    /// EXP-1051: a refusal is said ONCE, and it is said ON the control it
    /// refuses. An account-level reason (signed out, needs a re-login) and a
    /// run-level one (busy, offline, agent, build) are the same kind of thing
    /// now — the tooltip of the disabled switch on that row — so no row ever
    /// carries a sentence of its own and there is no footer left to repeat
    /// one. The account the run is ON never refuses at all.
    #[test]
    fn every_refusal_rides_the_control_it_refuses() {
        let rows = vec![
            row(HOME, true, Health::Ok),
            row("0a1b2c3d", true, Health::Ok),
            row("deadbeef", false, Health::SignedOut),
            row("badc0ffe", true, Health::NeedsRelogin),
        ];
        let by_id = |targets: &[SwitchTarget], id: &str| {
            targets.iter().find(|t| t.profile_id == id).unwrap().clone()
        };

        // Idle: the broken accounts carry their own sentence, the healthy one
        // none (its control offers the switch and its cost instead).
        let targets = switch_targets(&rows, "dev-1", CodingAgent::Claude, None, None, false);
        assert_eq!(
            by_id(&targets, "deadbeef").blocked.as_deref(),
            Some("Sign in to this account on that machine first.")
        );
        assert_eq!(
            by_id(&targets, "badc0ffe").blocked.as_deref(),
            Some("This account needs a re-login on that machine.")
        );
        assert_eq!(by_id(&targets, "0a1b2c3d").blocked, None);
        // The run's own account is never a target, so it never refuses.
        assert_eq!(by_id(&targets, HOME).blocked, None);
        assert!(by_id(&targets, HOME).current);

        // Mid-turn: the run-level sentence lands on EVERY other row's control,
        // outranking the accounts' own (the ×4 refusal order).
        let targets = switch_targets(&rows, "dev-1", CodingAgent::Claude, None, None, true);
        let busy = "The agent is working — switching waits for the turn to finish.";
        for id in ["0a1b2c3d", "deadbeef", "badc0ffe"] {
            assert_eq!(by_id(&targets, id).blocked.as_deref(), Some(busy), "{id}");
        }
        assert_eq!(by_id(&targets, HOME).blocked, None);
    }

    /// The copy is the ×4 copy, byte for byte (Android
    /// `SessionAccountSwitch`, iOS `SessionAccountSwitch`, web
    /// `session-account-switch.tsx`).
    #[test]
    fn the_copy_is_byte_identical_across_clients() {
        assert_eq!(SECTION_TITLE, "Accounts");
        assert_eq!(SWITCH_LABEL, "Switch to this account");
        assert_eq!(WALL_SWITCH_LABEL, "Switch account");
        assert_eq!(
            COST_NOTE,
            "The session continues under the other account. Re-reading the transcript once costs tokens."
        );
    }

    /// EXP-862: the row's caption is the account's IDENTITY, never its status
    /// — the refusal under the row already says a signed-out account cannot
    /// be switched to, and "Not signed in" as a title threw away the only
    /// identifying thing the row had (iOS + Android `caption`, desktop
    /// [`crate::usage_bar::login_label`]).
    #[test]
    fn a_signed_out_account_still_says_who_it_is() {
        let mut signed_out = row("deadbeef", false, Health::SignedOut);
        assert_eq!(caption_of(&signed_out), "deadbeef@acme.test");

        // No email: the plan, then "No email" — never the internal label.
        signed_out.email = None;
        signed_out.plan = Some("Pro".to_string());
        assert_eq!(caption_of(&signed_out), "Pro");
        signed_out.plan = None;
        assert_eq!(caption_of(&signed_out), "No email");
    }
}
