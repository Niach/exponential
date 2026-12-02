//! #EXP-2268 (issue-move.json, #EXP-2255): moving an issue to another board,
//! the Board chip's and the row menu's one flow. THE ScopePicker
//! ([`crate::scope_pill`], team › board) over every team's boards, then the
//! confirm: a same-team pick keeps the plain prompt, a CROSS-TEAM pick opens
//! the move dialog fed by `issues.movePreview`: To = Team › Board, the "What
//! changes" rows, the server's refusal inline with the submit disabled.
//! Copy and row order are iOS `IssueMove.swift`'s.

use std::cell::Cell;
use std::rc::Rc;

use api::issues::IssueMovePreview;
use domain::rows::Issue;
use domain::scope_picker::ScopeValue;
use gpui::prelude::*;
use gpui::{div, px, size, AnyElement, App, Context, Render, SharedString, Window};
use gpui_component::{h_flex, v_flex, ActiveTheme as _, Icon, Sizable as _};
use sync::Store;

use crate::native_dialog::{self, AlertSpec, DialogContent, DialogSpec};
use crate::picker::Picker;
use crate::queries;
use crate::scope_pill::{OnScopePick, ScopePill, Surface};

pub(crate) const PICKER_TITLE: &str = "Move to board";
const ARROW: &str = "→";
const UNASSIGNED: &str = "Unassigned";
const TO: &str = "To";
const WHAT_CHANGES: &str = "What changes";

fn title(identifier: &str) -> String {
    format!("Move {identifier}")
}

fn submit(team: &str) -> String {
    format!("Move to {team}")
}

// ---------------------------------------------------------------------------
// The picker
// ---------------------------------------------------------------------------

/// The one team whose boards are offered: a Local desktop is one team
/// (elocal refuses a cross-team move); `None` = every team's.
fn only(board_id: &str, cx: &App) -> Option<String> {
    let local = queries::active_account(cx).is_some_and(|account| account.is_local());
    if !local {
        return None;
    }
    Store::global(cx).collections().boards.read(cx).get(board_id).map(|board| board.team_id.clone())
}

/// Whether there is another board to move to. No Store (a paint test) = no.
pub(crate) fn can_move(board_id: &str, cx: &App) -> bool {
    Store::try_global(cx).is_some()
        && crate::scope_pill::world(only(board_id, cx).as_deref(), cx).boards.iter().any(|board| board.id != board_id)
}

/// THE ScopePicker on the host's trigger, the issue's board checked; picking
/// that board is a no-op.
pub(crate) fn picker(id: impl Into<SharedString>, board_id: &str, trigger: impl IntoElement, on_pick: OnScopePick, cx: &mut App) -> Picker<String> {
    let current = board_id.to_string();
    ScopePill {
        id: id.into(),
        surface: Surface::Move,
        multi: false,
        value: ScopeValue { board_id: Some(current.clone()), ..Default::default() },
        resolved: None,
        only: only(board_id, cx),
        disabled: false,
        flash: 0,
        host: None,
        multi_pick: None,
        device: None,
        on_pick: Rc::new(move |board_id, window, cx| {
            if board_id != current {
                on_pick(board_id, window, cx);
            }
        }),
    }
    .picker(trigger.into_any_element(), cx)
}

/// The picker in a dialog, for the row menu's "Move to board".
pub(crate) fn open_picker(issue: &Issue, window: &mut Window, cx: &mut App) {
    let issue = issue.clone();
    let spec = DialogSpec::new(PICKER_TITLE, size(px(416.), px(0.))).hug();
    native_dialog::open_dialog_window(window, cx, spec, move |_, cx| {
        DialogContent::new(cx.new(|_| MovePicker { issue, answered: Rc::default() })).padless()
    });
}

struct MovePicker {
    issue: Issue,
    /// A pick closes the dialog itself (the confirm follows it); the rows'
    /// own dismiss (Escape, the current board) closes it otherwise.
    answered: Rc<Cell<bool>>,
}

impl Render for MovePicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "MovePicker").entered();
        let (issue, answered, closed) = (self.issue.clone(), self.answered.clone(), self.answered.clone());
        let picker = picker(
            "move-issue",
            &self.issue.board_id,
            gpui::Empty,
            Rc::new(move |board_id, window, cx| {
                if !answered.replace(true) {
                    let issue = issue.clone();
                    native_dialog::close_then(window, cx, move |window, cx| confirm(&issue, board_id, window, cx));
                }
            }),
            cx,
        )
        .inline()
        .open(Rc::new(move |window, cx| {
            if !closed.replace(true) {
                native_dialog::close_dialog_window(window, cx);
            }
        }));
        div().w_full().px_2().pb_2().child(picker.render(window, cx))
    }
}

// ---------------------------------------------------------------------------
// The confirm
// ---------------------------------------------------------------------------

/// EXP-428 "confirm everywhere": every move asks first (it renumbers the
/// issue). Same team: the prompts fixture's `move-issue`; across teams: the
/// move dialog.
pub(crate) fn confirm(issue: &Issue, board_id: String, window: &mut Window, cx: &mut App) {
    let collections = Store::global(cx).collections().clone();
    let team_of = |board_id: &str, cx: &App| collections.boards.read(cx).get(board_id).map(|board| board.team_id.clone());
    let name = collections.boards.read(cx).get(&board_id).map_or_else(|| "that board".to_string(), |board| board.name.clone());
    let (from, to) = (team_of(&issue.board_id, cx), team_of(&board_id, cx));
    let issue_id = issue.id.clone();
    let spec = match to.filter(|to| from.is_some_and(|from| from != *to)) {
        None => AlertSpec::from_prompt("Move issue", &domain::prompts::move_issue(&issue.identifier, &name))
            .on_ok(move |_, cx| {
                spawn_move(issue_id.clone(), board_id.clone(), cx);
                true
            }),
        Some(team_id) => {
            let team = collections.teams.read(cx).get(&team_id).map_or_else(|| name.clone(), |team| team.name.clone());
            let view = cx.new(|cx| MoveChanges::new(issue_id.clone(), board_id.clone(), format!("{team} › {name}"), cx));
            let gate = view.clone();
            AlertSpec::new(title(&issue.identifier), "", submit(&team))
                .content(move |_, _| view.clone().into_any_element())
                .ok_enabled(move |cx| gate.read(cx).allowed())
                .on_ok(move |_, cx| {
                    spawn_move(issue_id.clone(), board_id.clone(), cx);
                    true
                })
        }
    };
    native_dialog::open_alert(window, cx, spec);
}

/// `issues.move` on a background thread: the issue re-homes on the Electric
/// echo; a failure is a toast.
fn spawn_move(issue_id: String, board_id: String, cx: &mut App) {
    let Some(trpc) = queries::trpc_client(cx) else {
        log::warn!("[ui] issues.move skipped: no signed-in account");
        return;
    };
    cx.spawn(async move |cx| {
        let moved = cx.background_spawn(async move { api::issues::issues_move(&trpc, &issue_id, &board_id) }).await;
        if let Err(err) = moved {
            log::warn!("[ui] issues.move failed: {err}");
            cx.update(|cx| crate::action_error::failed_action_err("move", "the issue", &err, cx));
        }
    })
    .detach();
}

/// One "What changes" line.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    id: &'static str,
    label: &'static str,
    value: String,
}

impl Row {
    fn new(id: &'static str, label: &'static str, value: impl Into<String>) -> Self {
        Self { id, label, value: value.into() }
    }
}

/// The rows ×4 in one order; a row with nothing to say is left out.
fn rows(preview: &IssueMovePreview, user: Option<String>, agent: Option<String>) -> Vec<Row> {
    let anchor = domain::options::get_issue_status_config(domain::IssueStatus::from_wire(&preview.status.anchor)).label;
    let status = |named: &Option<api::issues::MoveNamed>| named.as_ref().map_or_else(|| anchor.to_string(), |named| named.name.clone());
    let (from, to) = (status(&preview.status.from), status(&preview.status.to));
    let mut rows = vec![
        Row::new("identifier", "Identifier", format!("{} {ARROW} {}", preview.from_identifier, preview.identifier)),
        Row::new("status", "Status", if from == to { from } else { format!("{from} {ARROW} {to}") }),
    ];
    let kept = preview.labels.kept.iter().map(|label| label.name.clone());
    let created = preview.labels.created.iter().map(|label| format!("{} (new)", label.name));
    let labels: Vec<String> = kept.chain(created).collect();
    if !labels.is_empty() {
        rows.push(Row::new("labels", "Labels", labels.join(", ")));
    }
    let keep = |id, label, who: Option<String>, change: &str| match change {
        "kept" => Some(Row::new(id, label, who.unwrap_or_else(|| "Kept".into()))),
        "cleared" => Some(Row::new(id, label, who.map_or_else(|| "Cleared".into(), |who| format!("{who} {ARROW} {UNASSIGNED}")))),
        _ => None,
    };
    rows.extend(keep("assignee", "Assignee", user, &preview.assignee.change));
    rows.extend(keep("agent", "Agent", agent, &preview.agent.change));
    let mut dropped = |id, label, count: usize| {
        if count > 0 {
            rows.push(Row::new(id, label, format!("{count} dropped")));
        }
    };
    dropped("subscribers", "Subscribers", preview.dropped_subscribers.len());
    dropped(
        "relations",
        "Relations",
        preview.dropped_relations.len() + usize::from(preview.clears_duplicate_of.is_some()) + preview.cleared_duplicates.len(),
    );
    rows
}

/// The move dialog's body: the To row, the "What changes" rows (skeletons
/// while the preview loads) and the refusal, a warning line.
struct MoveChanges {
    to: String,
    preview: Option<IssueMovePreview>,
    /// Why the preview could not load.
    failure: Option<String>,
}

impl MoveChanges {
    fn new(issue_id: String, board_id: String, to: String, cx: &mut Context<Self>) -> Self {
        let trpc = queries::trpc_client(cx);
        cx.spawn(async move |this, cx| {
            let answer = match trpc {
                Some(trpc) => cx
                    .background_spawn(async move { api::issues::issues_move_preview(&trpc, &issue_id, &board_id) })
                    .await
                    .map_err(|err| err.user_message()),
                None => Err(String::from("Not signed in")),
            };
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Ok(preview) => this.preview = Some(preview),
                    Err(message) => this.failure = Some(message),
                }
                cx.notify();
            });
        })
        .detach();
        Self { to, preview: None, failure: None }
    }

    fn allowed(&self) -> bool {
        self.preview.as_ref().is_some_and(|preview| preview.allowed)
    }

    fn rows(&self, cx: &App) -> Option<Vec<Row>> {
        let preview = self.preview.as_ref()?;
        let collections = Store::global(cx).collections();
        let user = preview
            .assignee
            .user_id
            .as_ref()
            .and_then(|id| collections.users.read(cx).get(id).map(crate::issue_draft::display_name));
        let agent = preview
            .agent
            .agent_id
            .as_ref()
            .and_then(|id| collections.agents.read(cx).get(id).and_then(|agent| agent.name.clone()));
        Some(rows(preview, user, agent))
    }
}

/// A label leading, its value trailing.
fn line(label: &'static str, value: SharedString, cx: &App) -> AnyElement {
    h_flex()
        .w_full()
        .items_start()
        .justify_between()
        .gap_3()
        .text_sm()
        .child(div().flex_shrink_0().text_color(cx.theme().muted_foreground).child(label))
        .child(div().min_w_0().text_right().line_clamp(2).child(value))
        .into_any_element()
}

impl Render for MoveChanges {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "MoveChanges").entered();
        let rows = self.rows(cx);
        let refusal = self.preview.as_ref().and_then(|preview| preview.message.clone()).or_else(|| self.failure.clone());
        let body: Option<AnyElement> = match rows {
            Some(rows) => Some(
                v_flex()
                    .gap_2()
                    .children(rows.into_iter().map(|row| line(row.label, row.value.into(), cx)))
                    .into_any_element(),
            ),
            None => refusal.is_none().then(|| crate::feedback::skeleton_text("issue-move-skeleton", cx)),
        };
        v_flex()
            .w_full()
            .gap_4()
            .child(line(TO, self.to.clone().into(), cx))
            .child(
                v_flex()
                    .gap_2()
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(WHAT_CHANGES))
                    .children(body),
            )
            .children(refusal.map(|refusal| {
                h_flex()
                    .items_start()
                    .gap_2()
                    .text_sm()
                    .text_color(theme::tokens::YELLOW.to_hsla())
                    .child(div().flex_shrink_0().pt(px(3.)).child(Icon::new(crate::icons::registry::UI_WARNING).xsmall()))
                    .child(div().flex_1().min_w_0().child(refusal))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // iOS `IssueMoveTests.swift`'s preview.
    const CROSS_TEAM: &str = r##"{"allowed":false,"refusal":"openPr","message":"Close it","fromIdentifier":"EXP-12","identifier":"OPS-3",
        "status":{"mapped":"builtin","from":{"id":"s1","name":"In Review"},"to":{"id":"s2","name":"In Review"},"anchor":"in_review"},
        "labels":{"kept":[{"fromId":"l1","toId":"l9","name":"Bug"}],"created":[{"name":"Design","color":"#00ff00"}]},
        "assignee":{"userId":"u2","change":"kept"},"agent":{"agentId":"a1","change":"cleared"},
        "droppedSubscribers":[{"userId":"u3","name":"Cleo"}],
        "droppedRelations":[{"id":"r1","identifier":"EXP-2"}],
        "clearsDuplicateOf":{"issueId":"i9","identifier":"EXP-9"},"clearedDuplicates":[{"id":"i8"}]}"##;

    fn pairs(rows: &[Row]) -> Vec<(&str, &str)> {
        rows.iter().map(|row| (row.id, row.value.as_str())).collect()
    }

    #[test]
    fn every_change_is_listed_in_order() {
        let preview: IssueMovePreview = serde_json::from_str(CROSS_TEAM).unwrap();
        let rows = rows(&preview, Some("Ada".into()), Some("Reviewer".into()));
        assert_eq!(
            pairs(&rows),
            [
                ("identifier", "EXP-12 → OPS-3"),
                ("status", "In Review"),
                ("labels", "Bug, Design (new)"),
                ("assignee", "Ada"),
                ("agent", "Reviewer → Unassigned"),
                ("subscribers", "1 dropped"),
                ("relations", "3 dropped"),
            ]
        );
        assert_eq!(submit("Ops"), "Move to Ops");
        assert_eq!(title("EXP-12"), "Move EXP-12");
    }

    #[test]
    fn a_missing_target_status_reads_as_its_anchor() {
        let json = CROSS_TEAM.replace(r#""to":{"id":"s2","name":"In Review"}"#, r#""to":null"#).replace(r#""id":"s1","name":"In Review""#, r#""id":"s1","name":"QA""#);
        let preview: IssueMovePreview = serde_json::from_str(&json).unwrap();
        assert_eq!(rows(&preview, None, None)[1].value, "QA → In Review");
    }

    #[test]
    fn quiet_rows_are_left_out() {
        let preview: IssueMovePreview = serde_json::from_str(
            r#"{"allowed":true,"fromIdentifier":"EXP-1","identifier":"OPS-1","status":{"anchor":"backlog"},"labels":{"kept":[],"created":[]},
                "assignee":{"userId":"u1","change":"cleared"},"agent":{"change":"none"},"droppedSubscribers":[],"droppedRelations":[],
                "clearsDuplicateOf":null,"clearedDuplicates":[]}"#,
        )
        .unwrap();
        assert_eq!(pairs(&rows(&preview, None, None)), [("identifier", "EXP-1 → OPS-1"), ("status", "Backlog"), ("assignee", "Cleared")]);
    }
}
