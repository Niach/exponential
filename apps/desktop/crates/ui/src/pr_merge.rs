//! Shared two-click PR merge/close machinery (EXP-325).
//!
//! Every "Merge PR" affordance — the issue tray, the Guide's PR rows, the
//! PR diff header, the session header — behaves identically: first click
//! arms ("Confirm merge", ~5s auto-disarm), second click fires the
//! server-side GitHub-App squash merge, failures toast, success holds the
//! spinner until the Electric echo flips the `pull_requests` row's `state`.
//! The state lives in ONE app-global entity, so a merge started from ANY
//! surface renders its phase on every other surface.
//!
//! EXP-1294: every op names a PULL REQUEST (`pullRequests.merge` /
//! `pullRequests.close`). Keys share one namespace: the pull request id for
//! a merge, [`close_pr_key`] (`close:<id>`) for a close. A refusal is the
//! error toast (no recovery run); EXP-1391: the server also posts a refused
//! merge into the chat's root session, which takes it over.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use domain::merge_train::ApprovalCall;
use gpui::{App, AppContext as _, Entity, SharedString, Subscription};
use sync::Store;

use crate::native_dialog::AlertSpec;
use crate::queries;

/// Arm/in-flight key for closing a pull request without merging (EXP-100).
/// The `close:` prefix can never collide with a pull request id.
pub fn close_pr_key(pull_request_id: &str) -> String {
    format!("close:{pull_request_id}")
}

/// The server's user-facing failure message when there is one; everything
/// else gets [`api::ApiError::user_message`]'s plain sentence (EXP-533 — an
/// offline machine says so instead of leaking reqwest's
/// `error sending request for url …`).
pub fn user_message(err: api::ApiError) -> String {
    err.user_message()
}

/// Which op produced a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailedOp {
    Merge,
    Close,
}

/// One confirmable merge-shaped server call (EXP-1294: keyed by pull
/// request).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeOp {
    /// `pullRequests.merge` — squash-merge the pull request. Echo-settled:
    /// the spinner holds until its `state` leaves `open`. Merging never ends
    /// sessions.
    ///
    /// EXP-1248: `stack_through` = the stack confirm's answer: `Some(id)`
    /// posts `pullRequests.merge({pullRequestId: id, stack: true})` — ONE
    /// GitHub merge-async through `id` (it lands everything beneath it).
    /// `pull_request_id` stays the CLICKED row (key, spinner, caption): it
    /// always sits at or below `id`, so its own echo settles the spinner.
    Merge {
        pull_request_id: String,
        stack_through: Option<String>,
        /// Every pull request the call lands, bottom first.
        landing: Vec<String>,
        /// The commits the person saw when the confirm opened
        /// ([`crate::seen_head::approval_call`]).
        seen: ApprovalCall,
    },
    /// `pullRequests.close` — close WITHOUT merging (EXP-100). Echo-settled
    /// like the merge.
    Close { pull_request_id: String },
}

impl MergeOp {
    /// A plain merge of `pull_request_id`.
    pub fn merge(pull_request_id: impl Into<String>) -> Self {
        let pull_request_id = pull_request_id.into();
        MergeOp::Merge {
            landing: vec![pull_request_id.clone()],
            pull_request_id,
            stack_through: None,
            seen: ApprovalCall::default(),
        }
    }

    /// The same merge, naming the commits the person saw.
    fn seen(mut self, call: ApprovalCall) -> Self {
        if let MergeOp::Merge { seen, .. } = &mut self {
            *seen = call;
        }
        self
    }

    /// The pull requests the call lands, bottom first.
    fn landing(&self) -> &[String] {
        match self {
            MergeOp::Merge { landing, .. } => landing,
            MergeOp::Close { .. } => &[],
        }
    }

    /// The pull request `pullRequests.merge` names.
    fn merged_id(&self) -> &str {
        match self {
            MergeOp::Merge { pull_request_id, stack_through, .. } => stack_through.as_deref().unwrap_or(pull_request_id),
            MergeOp::Close { pull_request_id } => pull_request_id,
        }
    }

    /// The arm/in-flight key.
    fn key(&self) -> String {
        match self {
            MergeOp::Merge {
                pull_request_id, ..
            } => pull_request_id.clone(),
            MergeOp::Close { pull_request_id } => close_pr_key(pull_request_id),
        }
    }

    fn failed_op(&self) -> FailedOp {
        match self {
            MergeOp::Close { .. } => FailedOp::Close,
            MergeOp::Merge { .. } => FailedOp::Merge,
        }
    }

    /// Keys whose in-flight call blocks this op — merge and close of the
    /// same pull request guard each other.
    fn guard_keys(&self) -> Vec<String> {
        let id = match self {
            MergeOp::Merge {
                pull_request_id, ..
            }
            | MergeOp::Close { pull_request_id } => pull_request_id.clone(),
        };
        vec![close_pr_key(&id), id]
    }

    fn describe(&self) -> String {
        match self {
            MergeOp::Merge {
                pull_request_id,
                stack_through,
                ..
            } => match stack_through {
                Some(through) => {
                    format!("pullRequests.merge({through}, stack, from {pull_request_id})")
                }
                None => format!("pullRequests.merge({pull_request_id})"),
            },
            MergeOp::Close { pull_request_id } => format!("pullRequests.close({pull_request_id})"),
        }
    }

    /// `Ok(true)` = the pull request landed (or was already in); `Ok(false)`
    /// = GitHub's merge queue only took it (EXP-1165: `merged: false,
    /// queued: true`), so no echo is coming yet and the row stays.
    fn run(&self, trpc: &api::TrpcClient) -> Result<bool, api::ApiError> {
        match self {
            MergeOp::Merge {
                stack_through,
                seen,
                ..
            } => {
                let out = api::sessions::pr_merge(
                    trpc,
                    self.merged_id(),
                    stack_through.is_some(),
                    seen.head_sha.as_deref(),
                    &seen.heads,
                )?;
                match out.error {
                    Some(message) if !out.merged && !out.queued => {
                        Err(api::ApiError::Http { status: 400, message })
                    }
                    _ => Ok(out.merged && !out.queued),
                }
            }
            MergeOp::Close { pull_request_id } => {
                api::sessions::pr_close(trpc, pull_request_id).map(|_| true)
            }
        }
    }
}

/// The app-global two-click merge state. Surfaces read
/// [`Self::merging`] and observe the entity for repaints;
/// all writes go through [`two_click`] / [`disarm`].
pub struct MergeState {
    /// The armed row's key — any other click or ~5s of inactivity disarms.
    arm: Option<String>,
    /// Bumped on every arm/disarm — a stale disarm timer checks it before
    /// clearing so it never cancels a newer arm.
    arm_seq: u64,
    /// Keys with an in-flight call. Echo-settled ops keep the key until the
    /// pull-requests observer sees `state` leave `open`.
    merging: HashSet<String>,
    _subscriptions: Vec<Subscription>,
}

/// One merge/close failure: what its toast says.
#[derive(Clone, Debug)]
pub struct MergeFailure {
    pub message: SharedString,
    /// Whether MERGE or CLOSE produced it (the toast's verb).
    pub op: FailedOp,
    /// The server refused the merge because of what is there now (409: new
    /// commits since the changes were loaded): the person looks first.
    pub outdated: bool,
}

struct MergeStateGlobal(Entity<MergeState>);

impl gpui::Global for MergeStateGlobal {}

impl MergeState {
    pub fn global(cx: &mut App) -> Entity<MergeState> {
        if let Some(global) = cx.try_global::<MergeStateGlobal>() {
            return global.0.clone();
        }
        let state = cx.new(|cx| {
            let mut subscriptions = Vec::new();
            // Echo settlement: a merged/closed PR flips its `state` away
            // from `open` — collect its lingering "Merging…"/arm.
            // (`try_global`: headless view tests run without a sync store.)
            let collections = Store::try_global(cx).map(|store| store.collections().clone());
            if let Some(collections) = collections {
                subscriptions.push(cx.observe(
                    &collections.pull_requests,
                    |this: &mut MergeState, _, cx| {
                        this.prune_settled(cx);
                    },
                ));
            }
            MergeState {
                arm: None,
                arm_seq: 0,
                merging: HashSet::new(),
                _subscriptions: subscriptions,
            }
        });
        cx.set_global(MergeStateGlobal(state.clone()));
        state
    }

    pub fn merging(&self, key: &str) -> bool {
        self.merging.contains(key)
    }

    /// First click of the two-click confirm: arm `key` and start the ~5s
    /// seq-guarded auto-disarm timer.
    fn arm_key(&mut self, key: String, cx: &mut gpui::Context<Self>) {
        self.arm = Some(key);
        self.arm_seq += 1;
        let seq = self.arm_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = this.update(cx, |this, cx| {
                if this.arm_seq == seq && this.arm.is_some() {
                    this.arm = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Drop any pending arm — row/background clicks call this so a stray
    /// armed confirm never lingers.
    pub fn disarm(cx: &mut App) {
        let state = MergeState::global(cx);
        state.update(cx, |this, cx| {
            if this.arm.take().is_some() {
                this.arm_seq += 1;
                cx.notify();
            }
        });
    }

    /// Collect keys whose pull request is no longer open (the Electric echo
    /// after a merge/close — also covers a PR closed from GitHub itself).
    fn prune_settled(&mut self, cx: &mut gpui::Context<Self>) {
        let changed = {
            let Some(store) = Store::try_global(cx) else {
                return;
            };
            let pulls = store.collections().pull_requests.read(cx);
            let settled = |key: &str| -> bool {
                let id = key.strip_prefix("close:").unwrap_or(key);
                // Unknown row (unsynced/out of scope) — leave it alone.
                pulls.get(id).is_some_and(|pull| !pull.is_open())
            };
            let mut changed = false;
            let before = self.merging.len();
            self.merging.retain(|key| !settled(key));
            changed |= self.merging.len() != before;
            if self.arm.as_deref().is_some_and(settled) {
                self.arm = None;
                self.arm_seq += 1;
                changed = true;
            }
            changed
        };
        if changed {
            cx.notify();
        }
    }
}

/// What a [`two_click`] call did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TwoClick {
    /// A guarded call was already in flight (or no account) — nothing fired.
    Ignored,
    /// First click — armed the ~5s confirm.
    Armed,
    /// Second click — the server-side call fired.
    Fired,
}

/// Fire an op that was CONFIRMED elsewhere (the stack merge dialog is the
/// confirm): arms and fires in one go.
pub fn fire_confirmed(op: MergeOp, cx: &mut App) -> TwoClick {
    let key = op.key();
    MergeState::global(cx).update(cx, |this, cx| this.arm_key(key, cx));
    two_click(op, cx)
}

/// EXP-1248: the ONE stack confirm for merging `pull_request_id` in `mode`
/// (`Stack` = the merge control, `Through` = a stack row's ghost action).
/// Reads its team's pull requests off the synced collections; `None` (not in
/// a linear open stack, or nothing synced) merges plainly.
pub(crate) fn stack_merge_confirm_for(
    pull_request_id: &str,
    mode: domain::pr_stack::StackConfirmMode,
    cx: &App,
) -> Option<domain::pr_stack::StackMergeConfirm> {
    let snapshot = team_snapshot_of(pull_request_id, cx)?;
    let pull = snapshot.pull(pull_request_id)?;
    snapshot.with_set(|set| domain::pr_stack::stack_merge_confirm(pull, set, mode))
}

/// The [`crate::session_data::PrSnapshot`] of `pull_request_id`'s team.
fn team_snapshot_of(pull_request_id: &str, cx: &App) -> Option<crate::session_data::PrSnapshot> {
    let store = Store::try_global(cx)?;
    let team_id = store
        .collections()
        .pull_requests
        .read(cx)
        .get(pull_request_id)?
        .team_id
        .clone()?;
    Some(crate::session_data::team_pr_snapshot(&team_id, cx))
}

/// EXP-1248: whether `pull_request_id` is a member of a linear open stack
/// (`Needs approval` asks the stack confirm, Merge now names the stack).
pub(crate) fn is_stacked(pull_request_id: &str, cx: &App) -> bool {
    team_snapshot_of(pull_request_id, cx).is_some_and(|snapshot| {
        snapshot.pull(pull_request_id).is_some_and(|pull| {
            snapshot.with_set(|set| {
                domain::pr_stack::open_pr_shape(pull, set) == domain::pr_stack::PrGraphShape::Stack
            })
        })
    })
}

/// The confirm's width (the height hugs the body, #EXP-1588).
const STACK_CONFIRM_WIDTH: f32 = 420.;

/// The op the confirm's primary fires: `pullRequests.merge({pullRequestId:
/// confirm.pull_request_id, stack: true})`, keyed on the CLICKED pull
/// request (its spinner and caption; it always lands, so its echo settles).
pub(crate) fn stack_confirm_op(
    clicked: &str,
    confirm: &domain::pr_stack::StackMergeConfirm,
) -> MergeOp {
    MergeOp::Merge {
        pull_request_id: clicked.to_string(),
        stack_through: Some(confirm.pull_request_id.clone()),
        landing: confirm.landing_ids.clone(),
        seen: ApprovalCall::default(),
    }
}

/// The failed toast's thing: `the stack` for a stack merge, else `the PR`
/// (`errors.mergeRefusal`).
fn merge_failure_thing(op: &MergeOp) -> &'static str {
    match op {
        MergeOp::Merge {
            stack_through: Some(_),
            ..
        } => "the stack",
        _ => "the PR",
    }
}

/// Whether an approval was refused because another commit is the newest by
/// now (`CONFLICT`).
fn refused_as_outdated(op: &MergeOp, err: &api::ApiError) -> bool {
    matches!(op, MergeOp::Merge { .. }) && err.trpc_code() == Some("CONFLICT")
}

/// EXP-1248: the ONE confirm (it replaced the 3-way dialog): the title is
/// the primary button too (`Merge stack` / `Merge through here`), the body
/// lists what lands and what stays open, Cancel beside it.
pub(crate) fn stack_confirm_alert(
    clicked: &str,
    confirm: &domain::pr_stack::StackMergeConfirm,
    seen: ApprovalCall,
) -> AlertSpec {
    let op = stack_confirm_op(clicked, confirm).seen(seen);
    AlertSpec::new(confirm.title.clone(), confirm.body.clone(), confirm.title.clone())
        .ok_icon(crate::icons::registry::PR_MERGED)
        .width(gpui::px(STACK_CONFIRM_WIDTH))
        .on_ok(move |_, cx| {
            fire_confirmed(op.clone(), cx);
            true
        })
}

/// Opens the changes of a pull request (its id), where the person pressed.
pub(crate) type OnLook = Rc<dyn Fn(&str, &mut gpui::Window, &mut App)>;

/// What an approval of `landing` names; `None` = one of them has to be
/// looked at first, and `on_look` opened it instead of the confirm.
fn seen_or_look(landing: &[String], stack: bool, on_look: &OnLook, window: &mut gpui::Window, cx: &mut App) -> Option<ApprovalCall> {
    let call = crate::seen_head::approval_call(landing, stack, cx);
    let Some(id) = &call.look else { return Some(call) };
    crate::seen_head::look(id, cx);
    on_look(id, window, cx);
    None
}

/// EXP-1248: a stack merge asks its ONE confirm. Returns `true` when the
/// confirm took the click (it IS the confirm, so its answer fires at once),
/// or `on_look` did (changes the person has to see first);
/// `false` = not in a linear open stack: the caller runs its plain two-click
/// merge (or, for `Through`, nothing).
pub(crate) fn ask_stack_merge_mode(
    pull_request_id: &str,
    mode: domain::pr_stack::StackConfirmMode,
    on_look: &OnLook,
    window: &mut gpui::Window,
    cx: &mut App,
) -> bool {
    // An in-flight merge or close of this row: the caller's guard ignores it.
    let state = MergeState::global(cx);
    if MergeOp::merge(pull_request_id)
        .guard_keys()
        .iter()
        .any(|key| state.read(cx).merging.contains(key))
    {
        return false;
    }
    let Some(confirm) = stack_merge_confirm_for(pull_request_id, mode, cx) else {
        return false;
    };
    MergeState::disarm(cx);
    let Some(seen) = seen_or_look(&confirm.landing_ids, true, on_look, window, cx) else {
        return true;
    };
    let spec = stack_confirm_alert(pull_request_id, &confirm, seen);
    let clicked = pull_request_id.to_string();
    let spec = while_landing(spec, cx, move |cx| {
        stack_merge_confirm_for(&clicked, mode, cx).is_some_and(|now| now.landing_ids == confirm.landing_ids)
    });
    crate::native_dialog::open_alert(window, cx, spec);
    true
}

/// A pull request joined or left what `spec` lands: it closes, and the next
/// press asks anew.
fn while_landing(spec: AlertSpec, cx: &App, still: impl Fn(&App) -> bool + 'static) -> AlertSpec {
    let Some(store) = Store::try_global(cx) else { return spec };
    spec.asks_while(store.collections().pull_requests.clone(), still)
}

/// The merge control's path ([`ask_stack_merge_mode`] in `Stack` mode).
pub(crate) fn ask_stack_merge(
    pull_request_id: &str,
    on_look: &OnLook,
    window: &mut gpui::Window,
    cx: &mut App,
) -> bool {
    ask_stack_merge_mode(pull_request_id, domain::pr_stack::StackConfirmMode::Stack, on_look, window, cx)
}

/// The shared two-click flow: first call arms (auto-disarm ~5s), second call
/// fires the op on the background executor. Failures toast; successes hold the in-flight spinner until the
/// Electric echo.
pub fn two_click(op: MergeOp, cx: &mut App) -> TwoClick {
    let state = MergeState::global(cx);
    let key = op.key();
    // Ignore while any guarded call on this row is already in flight.
    if op
        .guard_keys()
        .iter()
        .any(|guard| state.read(cx).merging.contains(guard))
    {
        return TwoClick::Ignored;
    }
    if state.read(cx).arm.as_deref() != Some(key.as_str()) {
        state.update(cx, |this, cx| this.arm_key(key, cx));
        return TwoClick::Armed;
    }

    // Confirmed — fire the server-side call.
    let Some(trpc) = queries::trpc_client(cx) else {
        log::warn!("[ui] {} skipped: no active account", op.describe());
        return TwoClick::Ignored;
    };
    state.update(cx, |this, cx| {
        this.arm = None;
        this.arm_seq += 1;
        this.merging.insert(key.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let call_op = Arc::new(op);
            let bg_op = call_op.clone();
            let retry_op = call_op.clone();
            let result = cx
                .background_executor()
                .spawn(async move { bg_op.run(&trpc) })
                .await;
            let failed = this.update(cx, |this, cx| {
                match result {
                    Ok(false) => {
                        // Queued on GitHub: nothing landed, no echo will
                        // settle it now; release the spinner, keep the row.
                        this.merging.remove(&key);
                        cx.notify();
                        None
                    }
                    // The pull-requests observer clears the key when the
                    // echo flips `state`.
                    Ok(true) => None,
                    Err(err) => {
                        log::warn!("[ui] {} failed: {err}", call_op.describe());
                        this.merging.remove(&key);
                        let failure = MergeFailure {
                            outdated: refused_as_outdated(&call_op, &err),
                            message: SharedString::from(user_message(err)),
                            op: call_op.failed_op(),
                        };
                        cx.notify();
                        Some(failure)
                    }
                }
            });
            if let Ok(Some(failure)) = failed {
                let _ = cx.update(|cx| {
                    // FEED-79: a refusal is the error toast. A merge/close
                    // re-runs safely (a settled PR just refuses), so a
                    // refusal offers Retry, but for a merge whose changes
                    // are old: they load again and the person looks first.
                    let verb = match failure.op {
                        FailedOp::Merge => "merge",
                        FailedOp::Close => "close",
                    };
                    let thing = merge_failure_thing(&retry_op);
                    let description = Some(failure.message.to_string());
                    if failure.outdated {
                        note_refused(retry_op.landing(), &failure.message, cx);
                        crate::action_error::failed_action(verb, thing, description, cx);
                        return;
                    }
                    crate::action_error::failed_action_with_retry(
                        verb,
                        thing,
                        description,
                        move |_, cx| {
                            fire_confirmed((*retry_op).clone(), cx);
                        },
                        cx,
                    );
                });
            }
        })
        .detach();
    });
    TwoClick::Fired
}

// ---------------------------------------------------------------------------
// #EXP-1710 — the merge train (merge-train.json)
// ---------------------------------------------------------------------------

/// An approval of `landing` was refused on a newer commit: the pull requests
/// `message` names wait for a look at their changes.
fn note_refused(landing: &[String], message: &str, cx: &mut App) {
    let pulls: Vec<(String, Option<i64>)> = landing
        .iter()
        .map(|id| {
            let number = pull_number_and_links(id, cx).0.and_then(|number| i64::try_from(number).ok());
            (id.clone(), number)
        })
        .collect();
    for id in domain::merge_train::approval_refused(message, &pulls) {
        crate::seen_head::refused(&id, cx);
    }
}

/// The number and the linked issue count of `pull_request_id` (the plain
/// confirm's words).
fn pull_number_and_links(pull_request_id: &str, cx: &App) -> (Option<u64>, usize) {
    let Some(store) = Store::try_global(cx) else {
        return (None, 0);
    };
    let collections = store.collections();
    let number = collections
        .pull_requests
        .read(cx)
        .get(pull_request_id)
        .and_then(|pull| pull.number)
        .and_then(|n| u64::try_from(n).ok());
    let links = collections
        .pull_request_issues
        .read(cx)
        .iter()
        .filter(|link| link.pull_request_id == pull_request_id)
        .count();
    (number, links)
}

/// `statusPill`'s ONLY action: `approval` mode, a ready PR nobody approved =
/// `Needs approval`, whose tap asks the plain confirm (prompts.json
/// `merge-issue-pr` | `merge-run-pr`) or, on a stack member, THE stack
/// confirm; its Merge calls `pullRequests.merge`, which QUEUES it (the train
/// never merges directly) and names the commits seen as the confirm opened;
/// a pull request with new commits since opens its changes (`on_look`)
/// instead. A refusal = the error toast with Retry (none on a newer commit).
pub(crate) fn ask_approve(pull_request_id: &str, on_look: &OnLook, window: &mut gpui::Window, cx: &mut App) {
    if ask_stack_merge(pull_request_id, on_look, window, cx) {
        return;
    }
    let state = MergeState::global(cx);
    if MergeOp::merge(pull_request_id)
        .guard_keys()
        .iter()
        .any(|key| state.read(cx).merging.contains(key))
    {
        return;
    }
    MergeState::disarm(cx);
    let Some(seen) = seen_or_look(&[pull_request_id.to_string()], false, on_look, window, cx) else { return };
    let (number, links) = pull_number_and_links(pull_request_id, cx);
    let prompt = if links > 0 {
        domain::prompts::merge_issue_pr(number, links)
    } else {
        domain::prompts::merge_run_pr(number)
    };
    let op = MergeOp::merge(pull_request_id).seen(seen);
    let spec = AlertSpec::from_prompt(domain::contract::DIFF_UI_MERGE_PR, &prompt)
        .ok_icon(crate::icons::registry::PR_MERGED)
        .on_ok(move |_, cx| {
            fire_confirmed(op.clone(), cx);
            true
        });
    let clicked = pull_request_id.to_string();
    let spec = while_landing(spec, cx, move |cx| stack_merge_confirm_for(&clicked, domain::pr_stack::StackConfirmMode::Stack, cx).is_none());
    crate::native_dialog::open_alert(window, cx, spec);
}

/// The train's own calls on one PR (merge-train.json `menu`, `stuckRow`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrainOp {
    /// `pullRequests.mergeNow` (owners): next, alone, untested.
    MergeNow,
    /// `pullRequests.hold({hold})`: Hold auto-merge (`true`), Resume
    /// auto-merge / Needs you Retry (`false`).
    Hold(bool),
    /// #EXP-2994 `pullRequests.runFirst({first})` (owners): Run checks first,
    /// Stop running first.
    First(bool),
}

impl TrainOp {
    /// The failed toast's verb and thing (web `failedAction`).
    fn failure_words(self) -> (&'static str, &'static str) {
        match self {
            TrainOp::MergeNow => ("merge", "the PR"),
            TrainOp::Hold(_) => ("update", "auto-merge"),
            TrainOp::First(_) => ("update", "the order of the checks"),
        }
    }
}

/// Fire a [`TrainOp`]; the Electric echo moves the pill, a failure is the
/// error toast with Retry (both calls re-run safely).
pub(crate) fn run_train_op(pull_request_id: String, op: TrainOp, cx: &mut App) {
    let (verb, thing) = op.failure_words();
    let Some(trpc) = queries::trpc_client(cx) else {
        crate::action_error::failed_action(verb, thing, None, cx);
        return;
    };
    let id = pull_request_id.clone();
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                match op {
                    TrainOp::MergeNow => api::sessions::pr_merge_now(&trpc, &id).map(|_| None),
                    TrainOp::Hold(hold) => api::sessions::pr_hold(&trpc, &id, hold).map(|_| None),
                    TrainOp::First(first) => api::sessions::pr_run_first(&trpc, &id, first),
                }
            })
            .await;
        // The server said why not: no Retry, it would say so again.
        if let Ok(Some(refused)) = &result {
            let refused = refused.clone();
            let _ = cx.update(|cx| crate::action_error::failed_action(verb, thing, Some(refused), cx));
        }
        if let Err(err) = result {
            log::warn!("[ui] merge train {op:?} on {pull_request_id} failed: {err}");
            let _ = cx.update(|cx| {
                crate::action_error::failed_action_with_retry(
                    verb,
                    thing,
                    Some(user_message(err)),
                    move |_, cx| run_train_op(pull_request_id.clone(), op, cx),
                    cx,
                );
            });
        }
    })
    .detach();
}

/// Merge now (owners): THE shared alert card `merge-now-pr` (Merge
/// destructive, Cancel focused; the stack title when the PR sits in an open
/// stack, which it lands whole), then `pullRequests.mergeNow`.
pub(crate) fn ask_merge_now(pull_request_id: &str, window: &mut gpui::Window, cx: &mut App) {
    let spec = merge_now_alert(pull_request_id, is_stacked(pull_request_id, cx), cx);
    MergeState::disarm(cx);
    crate::native_dialog::open_alert(window, cx, spec);
}

fn merge_now_alert(pull_request_id: &str, stack: bool, cx: &App) -> AlertSpec {
    let (number, _) = pull_number_and_links(pull_request_id, cx);
    let prompt = domain::prompts::merge_now_pr(number, stack);
    let id = pull_request_id.to_string();
    AlertSpec::from_prompt(
        domain::merge_train::MERGE_TRAIN.copy.menu.merge_now.clone(),
        &prompt,
    )
    .on_ok(move |_, cx| {
        run_train_op(id.clone(), TrainOp::MergeNow, cx);
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One namespace, collision-free key shapes; merge/close of the same
    /// pull request guard each other and caption the same ROW.
    #[test]
    fn keys_share_one_collision_free_namespace() {
        assert_eq!(close_pr_key("pr-1"), "close:pr-1");
        let merge = MergeOp::merge("pr-1");
        let close = MergeOp::Close {
            pull_request_id: "pr-1".to_string(),
        };
        assert_eq!(merge.key(), "pr-1");
        assert_eq!(close.key(), "close:pr-1");
        assert_eq!(merge.guard_keys(), close.guard_keys());
        assert_eq!(merge.describe(), "pullRequests.merge(pr-1)");
        assert_eq!(close.describe(), "pullRequests.close(pr-1)");
        assert_eq!(merge.failed_op(), FailedOp::Merge);
        assert_eq!(close.failed_op(), FailedOp::Close);
    }

    /// EXP-1248: the ONE confirm's primary posts `pullRequests.merge(
    /// {pullRequestId: confirm.pull_request_id, stack: true})`, keyed on the
    /// clicked row.
    #[test]
    fn the_stack_confirm_maps_to_one_merge_call() {
        let confirm = domain::pr_stack::StackMergeConfirm {
            title: domain::pr_stack::MERGE_STACK_LABEL.to_string(),
            landing: vec!["EXP-1".into(), "EXP-2".into(), "EXP-3".into()],
            landing_ids: vec!["b".into(), "m".into(), "t".into()],
            stays_open: Vec::new(),
            body: String::new(),
            pull_request_id: "t".into(),
        };
        let op = stack_confirm_op("m", &confirm);
        assert_eq!(op.key(), "m");
        assert_eq!(op.describe(), "pullRequests.merge(t, stack, from m)");
        let spec = stack_confirm_alert("m", &confirm, ApprovalCall::default());
        assert_eq!(op.landing(), ["b", "m", "t"]);
        assert!(!spec.is_ok_disabled());
        assert_eq!(merge_failure_thing(&op), "the stack");
        assert_eq!(merge_failure_thing(&MergeOp::merge("m")), "the PR");
    }

    /// The commit belongs to the pull request the call names; a newer one
    /// is a 409 of the merge only.
    #[test]
    fn an_approval_names_what_was_seen() {
        let through = MergeOp::Merge {
            pull_request_id: "m".into(),
            stack_through: Some("t".into()),
            landing: vec!["b".into(), "m".into(), "t".into()],
            seen: ApprovalCall::default(),
        };
        assert_eq!(through.merged_id(), "t");
        assert_eq!(MergeOp::merge("m").merged_id(), "m");
        let call = ApprovalCall { head_sha: Some("a1".into()), ..ApprovalCall::default() };
        assert!(matches!(MergeOp::merge("m").seen(call.clone()), MergeOp::Merge { seen, .. } if seen == call));
        assert_eq!(MergeOp::merge("m").landing(), ["m"]);
        let refused = |status| api::ApiError::Http { status, message: "This pull request has new commits.".into() };
        assert!(refused_as_outdated(&through, &refused(409)));
        assert!(!refused_as_outdated(&through, &refused(403)));
        assert!(!refused_as_outdated(&MergeOp::Close { pull_request_id: "m".into() }, &refused(409)));
    }

    /// After a refusal the same press opens the changes, with no confirm,
    /// until they were on screen again.
    #[gpui::test]
    fn a_second_press_after_a_refusal_opens_the_changes(cx: &mut gpui::TestAppContext) {
        let looked = Rc::new(std::cell::RefCell::new(Vec::new()));
        let on_look: OnLook = {
            let looked = looked.clone();
            Rc::new(move |id: &str, _: &mut gpui::Window, _: &mut App| looked.borrow_mut().push(id.to_string()))
        };
        let cx = cx.add_empty_window();
        let landing = ["b".to_string(), "t".to_string()];
        cx.update(|window, cx| {
            crate::seen_head::shown("b", Some("b1"), cx);
            crate::seen_head::shown("t", Some("t1"), cx);
            let call = seen_or_look(&landing, true, &on_look, window, cx).expect("the confirm opens");
            assert_eq!(call.heads.len(), 2);
            // No synced row names a number: every one of them is looked at.
            note_refused(&landing, "#7 has new commits. Look at them, then approve again.", cx);
            crate::seen_head::loaded("b", Some("b2"), 1, cx);
            assert_eq!(seen_or_look(&landing, true, &on_look, window, cx), None);
            crate::seen_head::shown("b", Some("b2"), cx);
            assert_eq!(seen_or_look(&landing, true, &on_look, window, cx), None);
            crate::seen_head::shown("t", Some("t2"), cx);
            let call = seen_or_look(&landing, true, &on_look, window, cx).expect("the confirm opens again");
            assert_eq!(call.heads.get("t").map(String::as_str), Some("t2"));
        });
        assert_eq!(*looked.borrow(), ["b", "t"]);
    }

    /// A confirm closes, once and unanswered, when what it lands changes;
    /// other rows leave it open.
    #[gpui::test]
    fn a_confirm_closes_when_what_it_lands_changes(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::native_dialog::init(cx);
        });
        let landing = cx.new(|_| vec!["b", "t"]);
        let answered = Rc::new(std::cell::Cell::new(false));
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            crate::native_dialog::open_alert(window, cx, AlertSpec::new("Under it", "", "OK"));
            let (rows, answered) = (landing.clone(), answered.clone());
            let spec = AlertSpec::new("Merge stack", "", "Merge stack")
                .asks_while(landing.clone(), move |cx| *rows.read(cx) == ["b", "t"])
                .on_ok(move |_, _| {
                    answered.set(true);
                    true
                });
            crate::native_dialog::open_alert(window, cx, spec);
        });
        let open = |cx: &mut gpui::VisualTestContext| cx.update(|window, cx| crate::native_dialog::open_dialogs(window, cx));
        landing.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(open(cx), 2);
        // One that opened over it meanwhile stays.
        cx.update(|window, cx| crate::native_dialog::open_alert(window, cx, AlertSpec::new("Over it", "", "OK")));
        landing.update(cx, |rows, cx| {
            rows.insert(1, "m");
            cx.notify();
        });
        landing.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(open(cx), 2);
        assert_eq!(cx.update(|window, cx| crate::native_dialog::top_title(window, cx)).as_deref(), Some("Over it"));
        assert!(!answered.get());
    }

    /// #EXP-1710: the train calls' failed toasts (web `failedAction`).
    #[test]
    fn train_ops_name_their_failure() {
        assert_eq!(TrainOp::MergeNow.failure_words(), ("merge", "the PR"));
        assert_eq!(TrainOp::Hold(true).failure_words(), ("update", "auto-merge"));
        assert_eq!(TrainOp::Hold(false).failure_words(), ("update", "auto-merge"));
    }

    /// #EXP-1710: Merge now is THE shared card: Merge destructive, Cancel
    /// focused, the stack title on a stack member.
    #[gpui::test]
    fn merge_now_is_the_shared_alert_card(cx: &mut gpui::TestAppContext) {
        assert_eq!(domain::prompts::merge_now_pr(Some(12), false).title, "Merge PR #12 now?");
        assert_eq!(domain::prompts::merge_now_pr(Some(12), true).title, "Merge the stack now?");
        cx.update(|cx| {
            let spec = merge_now_alert("pr-1", false, cx);
            assert_eq!(spec.enter_answer(), crate::native_dialog::AlertEnter::Cancel);
            assert_eq!(spec.ok_variant_of(), gpui_component::button::ButtonVariant::Danger);
        });
    }

    #[test]
    fn user_message_prefers_the_servers_message() {
        let err = api::ApiError::Http {
            status: 409,
            message: "Pull request is not mergeable".to_string(),
        };
        assert_eq!(user_message(err), "Pull request is not mergeable");
        // EXP-533: an offline merge attempt reads as offline, never as
        // reqwest's internals.
        let offline = api::ApiError::Transport {
            message: "error sending request for url (https://app.exponential.at)".to_string(),
            offline: true,
        };
        assert_eq!(user_message(offline), api::OFFLINE_MESSAGE);
        assert!(!user_message(api::ApiError::Unauthorized).is_empty());
    }
}
