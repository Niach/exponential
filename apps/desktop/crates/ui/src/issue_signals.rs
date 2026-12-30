//! #EXP-2974 (fixtures/issue-signal.json): what an issue LIST says about its
//! rows, read once per list out of the synced rows: the viewer's own Needs you
//! rows, the session links and the pull requests. Web `use-issue-signals.ts` +
//! `issue-signal-pill.tsx`.

use std::collections::HashMap;
use std::rc::Rc;

use domain::issue_signal::{ISSUE_SIGNAL, IssueSignal, IssueSignalPull, IssueSignalTarget, IssueSignalWaiting, issue_signals};
use domain::needs_you::NeedsYouRow;
use domain::rows::Issue;
use gpui::{App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window};
use gpui_component::ActiveTheme as _;
use sync::Store;

use crate::navigation::{Screen, navigate};

pub(crate) fn min_row_width() -> f32 {
    ISSUE_SIGNAL.layout.min_row_width
}

/// The inputs' revisions and the Needs you rows a map was built from.
#[derive(PartialEq)]
struct Key {
    waiting: Rc<Vec<NeedsYouRow>>,
    links: u64,
    pulls: u64,
    pull_issues: u64,
}

#[derive(Default)]
pub(crate) struct Signals {
    key: Option<Key>,
    by_issue: HashMap<String, IssueSignal>,
}

impl Signals {
    pub(crate) fn of(&self, issue_id: &str) -> Option<&IssueSignal> {
        self.by_issue.get(issue_id)
    }

    /// Reads the map again when an input moved; true = it changed.
    pub(crate) fn refresh(&mut self, cx: &mut App) -> bool {
        if Store::try_global(cx).is_none() {
            return false;
        }
        let waiting = crate::needs_you::rows_in_all_teams(cx);
        let collections = Store::global(cx).collections();
        let links = collections.session_issues.read(cx);
        let pulls = collections.pull_requests.read(cx);
        let pull_issues = collections.pull_request_issues.read(cx);
        let key = Key {
            waiting,
            links: links.revision(),
            pulls: pulls.revision(),
            pull_issues: pull_issues.revision(),
        };
        if self.key.as_ref() == Some(&key) {
            return false;
        }
        let sessions = collections.sessions.read(cx);
        let rows: Vec<IssueSignalWaiting> = key
            .waiting
            .iter()
            .map(|row| IssueSignalWaiting {
                message_id: &row.message_id,
                kind: row.kind,
                session_id: &row.session_id,
                root_id: &row.root_id,
                conversation: sessions.get(&row.root_id).is_some_and(|root| !root.is_chat()),
            })
            .collect();
        let by_issue = issue_signals(
            &rows,
            links.iter().map(|link| (link.session_id.as_str(), link.issue_id.as_str())),
            pulls.iter().map(|pr| IssueSignalPull {
                id: &pr.id,
                number: pr.number.unwrap_or(0),
                state: pr.state.as_deref().unwrap_or(""),
                checks_state: pr.checks_state.as_deref().unwrap_or(""),
                created_at: pr.created_at.as_deref().unwrap_or(""),
            }),
            pull_issues.iter().map(|link| (link.pull_request_id.as_str(), link.issue_id.as_str())),
        );
        let changed = by_issue != self.by_issue;
        self.by_issue = by_issue;
        self.key = Some(key);
        changed
    }
}

/// THE pill: its press opens what waits, never the row.
pub(crate) fn pill(issue: &Rc<Issue>, signal: IssueSignal, cx: &App) -> impl IntoElement {
    use crate::surface::{PillMode, PillSize, glass_pill, pill_dot};
    let dot = if signal.kind.is_danger() { cx.theme().danger } else { theme::tokens::YELLOW.to_hsla() };
    let issue_id = issue.id.clone();
    glass_pill(
        ElementId::Name(SharedString::from(format!("{}-{}", ISSUE_SIGNAL.test_ids.pill, issue.id))),
        PillSize::Sm,
        PillMode::Action,
        cx,
    )
    .flex_shrink_0()
    .text_color(cx.theme().foreground)
    .child(pill_dot(dot))
    .child(SharedString::from(signal.kind.label()))
    .on_click(move |_, window, cx| {
        cx.stop_propagation();
        if !open(&signal.target, window, cx) {
            crate::issue_list::open_issue_from_list(window, cx, issue_id.clone(), None);
        }
    })
}

/// False = the issue itself is the target (ambiguous, or the target is gone).
fn open(target: &IssueSignalTarget, window: &mut Window, cx: &mut App) -> bool {
    match target {
        IssueSignalTarget::Issue => false,
        IssueSignalTarget::Card { message_id } => {
            let rows = crate::needs_you::rows_in_all_teams(cx);
            let Some(row) = rows.iter().find(|row| row.message_id == *message_id) else { return false };
            crate::needs_you::open_row(row, window, cx);
            true
        }
        IssueSignalTarget::Pull { pull_request_id } => {
            let collections = Store::global(cx).collections();
            let Some((repository_id, number)) =
                collections.pull_requests.read(cx).get(pull_request_id).and_then(|pr| Some((pr.repository_id.clone()?, pr.number?)))
            else {
                return false;
            };
            if collections.repositories.read(cx).get(&repository_id).is_none() {
                return false;
            }
            crate::settings::repo_page::request_focus(&repository_id, crate::settings::repo_page::RepoFocus::Pull(number), cx);
            navigate(window, cx, Screen::Repository { repository_id });
            true
        }
    }
}
