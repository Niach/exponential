//! What this app showed of a pull request's changes, per pull request
//! (merge-train.json `approvalChanges`): an approval names that commit. A
//! refusal ("has new commits") takes it back until the changes were on
//! screen again. Web parity: `lib/seen-head.ts` + `lib/approval-head.ts`.

use std::collections::HashMap;

use domain::merge_train::{ApprovalCall, ApprovalChanges, ApprovalEvent, ApprovalInput};
use gpui::{App, AppContext as _, Entity, EventEmitter, Global};

/// What happened to a pull request's seen commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// Its approval was refused: the changes load again.
    Refused,
    /// Its changes were on screen, at the commit now seen.
    Shown,
    /// A press asks for its changes: a load that failed runs again.
    Look,
}

/// [`Change`] of this pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Changed {
    pub(crate) pull_request_id: String,
    pub(crate) change: Change,
}

#[derive(Default)]
pub(crate) struct SeenHeads {
    states: HashMap<String, ApprovalChanges>,
}

impl EventEmitter<Changed> for SeenHeads {}

struct SeenHeadsGlobal(Entity<SeenHeads>);

impl Global for SeenHeadsGlobal {}

/// The app's one record (subscribe for [`Changed`]).
pub(crate) fn heads(cx: &mut App) -> Entity<SeenHeads> {
    if let Some(heads) = cx.try_global::<SeenHeadsGlobal>() {
        return heads.0.clone();
    }
    let heads = cx.new(|_| SeenHeads::default());
    cx.set_global(SeenHeadsGlobal(heads.clone()));
    heads
}

/// What was seen of `pull_request_id`.
pub(crate) fn seen(pull_request_id: &str, cx: &App) -> ApprovalChanges {
    cx.try_global::<SeenHeadsGlobal>()
        .and_then(|heads| heads.0.read(cx).states.get(pull_request_id).cloned())
        .unwrap_or_default()
}

fn step(pull_request_id: &str, event: ApprovalEvent<'_>, change: Option<Change>, cx: &mut App) {
    heads(cx).update(cx, |this, cx| {
        let state = this.states.entry(pull_request_id.to_string()).or_default();
        *state = state.step(event);
        if let Some(change) = change {
            cx.emit(Changed { pull_request_id: pull_request_id.to_string(), change });
        }
    });
}

/// The changes of `pull_request_id` loaded, at `head_sha` (`None`: the
/// server named none).
pub(crate) fn loaded(pull_request_id: &str, head_sha: Option<&str>, files: usize, cx: &mut App) {
    step(pull_request_id, ApprovalEvent::Loaded { head_sha, files }, None, cx);
}

/// The changes themselves are on screen.
pub(crate) fn shown(pull_request_id: &str, head_sha: Option<&str>, cx: &mut App) {
    step(pull_request_id, ApprovalEvent::Shown { head_sha }, Some(Change::Shown), cx);
}

/// Another commit is the newest by now.
pub(crate) fn refused(pull_request_id: &str, cx: &mut App) {
    step(pull_request_id, ApprovalEvent::Refused, Some(Change::Refused), cx);
}

/// A press opens the changes of `pull_request_id`.
pub(crate) fn look(pull_request_id: &str, cx: &mut App) {
    heads(cx).update(cx, |_, cx| {
        cx.emit(Changed { pull_request_id: pull_request_id.to_string(), change: Change::Look });
    });
}

/// Whether a view that shows `head_sha` of a pull request (`None` = it has
/// none loaded, or the server named none) is old after `change`.
pub(crate) fn is_old(change: Change, pull_request_id: &str, head_sha: Option<&str>, failed: bool, cx: &App) -> bool {
    match change {
        Change::Refused => true,
        Change::Look => failed,
        Change::Shown => head_sha.is_some_and(|sha| seen(pull_request_id, cx).changes.as_deref() != Some(sha)),
    }
}

/// What an approval of the pull requests that land (bottom first) does, read
/// when its confirm opens: look at one first, else the commits it names.
pub(crate) fn approval_call(landing: &[String], stack: bool, cx: &App) -> ApprovalCall {
    let inputs: Vec<ApprovalInput> = landing
        .iter()
        .map(|id| ApprovalInput {
            id: id.clone(),
            seen: seen(id, cx),
            checks: crate::pr_checks::checks_of(id, cx).into_iter().filter_map(|check| check.head_sha).collect(),
        })
        .collect();
    domain::merge_train::approval_call(&inputs, stack)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn a_refused_approval_asks_for_a_look_until_the_changes_were_shown(cx: &mut gpui::TestAppContext) {
        let changes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let one = ["pr-1".to_string()];
        cx.update(|cx| {
            let seen = changes.clone();
            let heads = heads(cx);
            cx.subscribe(&heads, move |_, event: &Changed, _| seen.borrow_mut().push((event.pull_request_id.clone(), event.change))).detach();
            assert_eq!(approval_call(&one, false, cx), ApprovalCall::default());
            loaded("pr-1", Some("a1"), 2, cx);
            assert_eq!(approval_call(&one, false, cx).head_sha.as_deref(), Some("a1"));
            // A load nobody saw moves nothing.
            loaded("pr-1", Some("b2"), 2, cx);
            assert_eq!(approval_call(&one, false, cx).head_sha.as_deref(), Some("a1"));
        });
        cx.update(|cx| {
            refused("pr-1", cx);
            assert_eq!(approval_call(&one, false, cx).look.as_deref(), Some("pr-1"));
            loaded("pr-1", Some("b2"), 2, cx);
            assert_eq!(approval_call(&one, false, cx).look.as_deref(), Some("pr-1"));
            // Shown without a commit named: still nothing to approve.
            shown("pr-1", None, cx);
            assert_eq!(approval_call(&one, false, cx).look.as_deref(), Some("pr-1"));
            shown("pr-1", Some("b2"), cx);
            let call = approval_call(&one, false, cx);
            assert_eq!((call.look, call.head_sha.as_deref()), (None, Some("b2")));
        });
        assert_eq!(
            *changes.borrow(),
            [Change::Refused, Change::Shown, Change::Shown].map(|change| ("pr-1".to_string(), change))
        );
    }

    #[gpui::test]
    fn a_stack_names_every_pull_request_it_saw(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let landing = ["pr-1", "pr-2", "pr-3"].map(String::from);
            shown("pr-1", Some("a1"), cx);
            shown("pr-3", Some("c3"), cx);
            let call = approval_call(&landing, true, cx);
            assert_eq!((call.look, call.head_sha), (None, None));
            assert_eq!(call.heads.get("pr-1").map(String::as_str), Some("a1"));
            assert_eq!(call.heads.get("pr-3").map(String::as_str), Some("c3"));
            assert_eq!(call.heads.len(), 2);
            refused("pr-1", cx);
            assert_eq!(approval_call(&landing, true, cx).look.as_deref(), Some("pr-1"));
        });
    }

    #[gpui::test]
    fn a_view_of_another_commit_is_old(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            shown("pr-1", Some("b2"), cx);
            assert!(is_old(Change::Shown, "pr-1", Some("a1"), false, cx));
            assert!(!is_old(Change::Shown, "pr-1", Some("b2"), false, cx));
            assert!(!is_old(Change::Shown, "pr-1", None, false, cx));
            assert!(is_old(Change::Refused, "pr-1", Some("b2"), false, cx));
            assert!(is_old(Change::Look, "pr-1", None, true, cx));
            assert!(!is_old(Change::Look, "pr-1", Some("b2"), false, cx));
        });
    }
}
