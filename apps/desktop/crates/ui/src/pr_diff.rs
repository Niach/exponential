//! A pull request's diff (EXP-181/EXP-889): the shared unified [`DiffView`]
//! over `pullRequests.files`.
//!
//! EXP-895/EXP-916: the pane IS the shared Changes layout
//! ([`crate::diff_pane`]) — the file tree beside the per-file cards, the same
//! thing Source Control renders, so every diff reads identically.
//!
//! EXP-1294: keyed on a `pull_requests` row (PR state left the issue). The
//! host is the chat's Results tab (results-tab.json, THE review
//! pane): the complete diff; the host draws the `‹ Results` back row above
//! it ([`crate::results_tab`]).
//!
//! Same-id re-points are no-ops — the fetch must not re-run per render. The
//! files are read again when the review opens, when the window comes back to
//! it, when the PR moves (`revision`), and when an approval was refused or
//! another view showed another commit. Their commit, once they are on screen,
//! is what an approval names ([`crate::seen_head`]).
//!
//! #EXP-2975 (fixtures/diff/viewed.json): the reader's private viewed marks
//! live here: the rows' `viewed`, under the marks still on their way.

use std::collections::{HashMap, VecDeque};

use domain::diff_viewed::{self, ViewedFile};
use gpui::{
    App, AppContext as _, Entity, FocusHandle, Focusable, IntoElement, Render, Window,
};
use gpui_component::ActiveTheme as _;

use crate::diff::DiffView;
use crate::queries;

/// The read-only PR diff behind the Results tab's review pane.
pub struct PrDiffView {
    focus_handle: FocusHandle,
    diff: Entity<DiffView>,
    pull_request_id: Option<String>,
    load: Load,
    /// EXP-895/EXP-916: the file tree's state — which row it highlights, the
    /// directories the reader folded, and the `Filter files` field.
    selected: usize,
    folded_dirs: std::collections::HashSet<String>,
    filter: Entity<gpui_component::input::InputState>,
    /// The pane's own painted width — [`crate::diff_pane`]'s tree gate (it
    /// writes and reads it; 0 before the first paint).
    pane_width: std::rc::Rc<std::cell::Cell<f32>>,
    /// #EXP-2975: one row per file of `diff`, and whether the list is whole.
    rows: Vec<ViewedFile>,
    complete: bool,
    /// The marks on their way or answered since the last read, by key.
    marks: HashMap<String, Mark>,
    mark_seq: u64,
    /// The marks still to send, in the order pressed (one call at a time).
    outbox: VecDeque<(String, Mark)>,
    sending: bool,
    revision: String,
    /// The latest read; an older answer is dropped.
    read_seq: u64,
    /// The review pane is on screen (asked for by a press: a load that fails
    /// toasts).
    open: bool,
    _subscriptions: Vec<gpui::Subscription>,
}

/// Where the files' load stands.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Load {
    Loading,
    /// `head_sha` = the commit the files are of; `shown` = on screen since.
    Ready { head_sha: Option<String>, shown: bool },
    Failed,
}

#[derive(Clone, Copy, PartialEq)]
struct Mark {
    viewed: bool,
    seq: u64,
    settled: bool,
}

/// The review header's `1 of 3 viewed`; `all` leads it with the check.
pub(crate) struct ViewedProgress {
    pub(crate) label: String,
    pub(crate) all: bool,
}

impl PrDiffView {
    pub fn new(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let diff = cx.new(|cx| {
            let mut diff = DiffView::new(window, cx);
            // EXP-706/EXP-895: the review diff is a stack of per-file cards.
            diff.set_options(crate::diff::DiffOptions::pull_request());
            diff
        });
        let filter = cx.new(|cx| {
            gpui_component::input::InputState::new(window, cx)
                .placeholder(domain::contract::DIFF_UI_FILTER_PLACEHOLDER)
        });
        let mut subscriptions = Vec::new();
        // The file counts come off the diff's own summaries.
        subscriptions.push(cx.observe(&diff, |_: &mut Self, _, cx| cx.notify()));
        subscriptions.push(cx.subscribe(
            &filter,
            |_, _, event: &gpui_component::input::InputEvent, cx| {
                if matches!(event, gpui_component::input::InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        let heads = crate::seen_head::heads(cx);
        subscriptions.push(cx.subscribe(&heads, |this: &mut Self, _, event: &crate::seen_head::Changed, cx| {
            if this.pull_request_id.as_deref() != Some(event.pull_request_id.as_str()) {
                return;
            }
            let head_sha = match &this.load {
                Load::Ready { head_sha, .. } => head_sha.as_deref(),
                _ => None,
            };
            let failed = this.load == Load::Failed;
            if crate::seen_head::is_old(event.change, &event.pull_request_id, head_sha, failed, cx) {
                // A refused commit's files don't stay on show until the answer.
                if event.change == crate::seen_head::Change::Refused {
                    this.clear(cx);
                }
                this.read(cx);
            }
        }));
        // Coming back to the window reads the files again (another device may
        // have marked some).
        subscriptions.push(cx.observe_window_activation(window, |this, window, cx| {
            if this.open && window.is_window_active() {
                this.read(cx);
            }
        }));
        Self {
            focus_handle: cx.focus_handle(),
            diff,
            pull_request_id: None,
            load: Load::Loading,
            selected: 0,
            folded_dirs: std::collections::HashSet::new(),
            filter,
            pane_width: std::rc::Rc::new(std::cell::Cell::new(0.)),
            rows: Vec::new(),
            complete: false,
            marks: HashMap::new(),
            mark_seq: 0,
            outbox: VecDeque::new(),
            sending: false,
            revision: String::new(),
            read_seq: 0,
            open: false,
            _subscriptions: subscriptions,
        }
    }

    /// Re-point at `pull_request_id` and fetch its files
    /// (`pullRequests.files`); a no-op on the same id.
    pub fn set_pull_request(&mut self, pull_request_id: String, revision: String, cx: &mut gpui::Context<Self>) {
        if self.pull_request_id.as_deref() == Some(pull_request_id.as_str()) {
            return;
        }
        self.diff.update(cx, |diff, cx| diff.set_loading(cx));
        // A cold start can render this before the session validated: stay
        // Loading and leave the id unrecorded so the next call re-attempts.
        if queries::trpc_client(cx).is_none() {
            return;
        }
        self.pull_request_id = Some(pull_request_id);
        self.revision = revision;
        self.selected = 0;
        self.clear(cx);
        self.marks.clear();
        self.outbox.clear();
        self.read(cx);
    }

    /// The PR moved (its base, state or checks): read its files again.
    pub(crate) fn set_revision(&mut self, revision: String, cx: &mut gpui::Context<Self>) {
        if self.pull_request_id.is_some() && self.revision != revision {
            self.revision = revision;
            self.read(cx);
        }
    }

    /// The review pane opened (or closed): it opens at the first unread file
    /// once some file is viewed.
    pub(crate) fn set_open(&mut self, open: bool, cx: &mut gpui::Context<Self>) {
        self.open = open;
        if !open {
            return;
        }
        if let Some(index) = diff_viewed::resume_file(&self.viewed()) {
            self.select_file(index, cx);
        }
        self.read(cx);
    }

    /// Back to Loading, no files on show.
    fn clear(&mut self, cx: &mut gpui::Context<Self>) {
        self.load = Load::Loading;
        self.rows.clear();
        self.diff.update(cx, |diff, cx| diff.set_loading(cx));
        cx.notify();
    }

    /// `pullRequests.files`; the files on show stay until the answer.
    fn read(&mut self, cx: &mut gpui::Context<Self>) {
        let (Some(client), Some(pull_request_id)) = (queries::trpc_client(cx), self.pull_request_id.clone()) else {
            return;
        };
        if self.load == Load::Failed {
            self.clear(cx);
        }
        self.read_seq += 1;
        let read = self.read_seq;
        // A mark answered before this read is in its rows; a later one is not.
        let known: Vec<u64> = self.marks.values().filter(|mark| mark.settled).map(|mark| mark.seq).collect();
        let theme = cx.theme().highlight_theme.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    api::sessions::pr_files(&client, &pull_request_id).map(|answer| {
                        let prepared = crate::diff::build_diff(
                            &diff_files(&answer.files),
                            &theme,
                            crate::diff::DiffOptions::pull_request(),
                        );
                        (pull_request_id, answer, prepared)
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.read_seq != read {
                    return;
                }
                match result {
                    Ok((pull_request_id, answer, prepared)) => {
                        crate::seen_head::loaded(&pull_request_id, answer.head_sha.as_deref(), answer.files.len(), cx);
                        let same = matches!(&this.load, Load::Ready { head_sha, shown: true } if *head_sha == answer.head_sha);
                        this.load = Load::Ready { head_sha: answer.head_sha.clone(), shown: same };
                        this.marks.retain(|_, mark| !known.contains(&mark.seq));
                        this.install(answer, prepared, cx);
                    }
                    // A failed re-read keeps the files on show.
                    Err(_) if matches!(this.load, Load::Ready { .. }) => {}
                    // Fetched on open (the Guide's counts): quiet, the empty
                    // list says it; asked for by a press: a toast.
                    Err(err) => {
                        this.load = Load::Failed;
                        let open = this.open;
                        this.diff.update(cx, |diff, cx| diff.set_error(err.user_message(), open, cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn is_loading(&self) -> bool {
        self.load == Load::Loading
    }

    pub(crate) fn has_failed(&self) -> bool {
        self.load == Load::Failed
    }

    /// The loaded changes are on screen: their commit is the one an approval
    /// names.
    fn note_shown(&mut self, cx: &mut gpui::Context<Self>) {
        let (Some(id), Load::Ready { head_sha, shown }) = (self.pull_request_id.clone(), &mut self.load) else { return };
        if std::mem::replace(shown, true) {
            return;
        }
        let head_sha = head_sha.clone();
        cx.defer(move |cx| crate::seen_head::shown(&id, head_sha.as_deref(), cx));
    }

    fn install(
        &mut self,
        answer: api::sessions::PrFiles,
        prepared: crate::diff::PreparedDiff,
        cx: &mut gpui::Context<Self>,
    ) {
        let rows: Vec<ViewedFile> = answer
            .files
            .iter()
            .map(|file| ViewedFile { key: file.view_key.clone(), viewed: file.viewed })
            .collect();
        let before = std::mem::replace(&mut self.rows, rows);
        self.complete = answer.complete;
        // The same patches: nothing to rebuild, the page stays where it is.
        let unchanged = !before.is_empty()
            && before.len() == self.rows.len()
            && before.iter().zip(&self.rows).all(|(a, b)| a.key.is_some() && a.key == b.key);
        if !unchanged {
            let same: Vec<Option<usize>> = self
                .rows
                .iter()
                .map(|row| row.key.as_ref().and_then(|key| before.iter().position(|old| old.key.as_ref() == Some(key))))
                .collect();
            // The highlighted file is followed by its patch, else its place.
            self.selected = same
                .iter()
                .position(|old| *old == Some(self.selected))
                .unwrap_or(self.selected)
                .min(self.rows.len().saturating_sub(1));
            // The marks go on first as they were, so an unchanged file keeps
            // its fold and a changed one opens.
            self.diff.update(cx, |diff, cx| {
                diff.refresh_prepared(prepared, |ix| same.get(ix).copied().flatten(), cx);
            });
        }
        self.sync_marks(cx);
        // A capture shows a review under way: its first file is viewed.
        if dev_review() && !self.viewed().contains(&true) {
            if let Some(key) = self.rows.first().and_then(|row| row.key.clone()) {
                self.queue_mark(key, true, cx);
            }
        }
    }

    fn viewed(&self) -> Vec<bool> {
        let overrides = self.marks.iter().map(|(key, mark)| (key.clone(), mark.viewed)).collect();
        diff_viewed::resolve_viewed(&self.rows, &overrides)
    }

    /// A server that names no key (an older one) has no marks to show.
    fn has_marks(&self) -> bool {
        self.rows.iter().any(|row| row.key.is_some())
    }

    pub(crate) fn progress(&self) -> Option<ViewedProgress> {
        let viewed = self.viewed();
        self.has_marks().then(|| ViewedProgress {
            label: diff_viewed::viewed_label(&viewed, self.complete),
            all: diff_viewed::all_viewed(&viewed, self.complete),
        })
    }

    /// The file tree stands beside the diff.
    pub(crate) fn shows_tree(&self, window: &Window) -> bool {
        crate::diff_pane::shows_tree(self.pane_width.get(), window)
    }

    fn sync_marks(&mut self, cx: &mut gpui::Context<Self>) {
        if self.has_marks() {
            let viewed = self.viewed();
            let markable = self.rows.iter().map(|row| row.key.is_some()).collect();
            let this = cx.entity().downgrade();
            self.diff.update(cx, |diff, cx| {
                diff.set_viewed(
                    viewed,
                    markable,
                    std::rc::Rc::new(move |index, viewed, cx| {
                        let _ = this.update(cx, |this, cx| this.mark(index, viewed, cx));
                    }),
                    cx,
                );
            });
        }
        cx.notify();
    }

    /// `Viewed & next` / `Viewed` (`viewed`), or the mark taken back.
    fn mark(&mut self, index: usize, viewed: bool, cx: &mut gpui::Context<Self>) {
        let Some(key) = self.rows.get(index).and_then(|row| row.key.clone()) else {
            return;
        };
        let next = viewed.then(|| diff_viewed::next_unread(&self.viewed(), Some(index))).flatten();
        self.queue_mark(key, viewed, cx);
        if let Some(next) = next {
            self.select_file(next, cx);
        }
    }

    fn queue_mark(&mut self, key: String, viewed: bool, cx: &mut gpui::Context<Self>) {
        self.mark_seq += 1;
        let mark = Mark { viewed, seq: self.mark_seq, settled: false };
        self.marks.insert(key.clone(), mark);
        self.outbox.push_back((key, mark));
        self.sync_marks(cx);
        self.send_marks(cx);
    }

    /// One write at a time, so a mark and its undo land in the order pressed.
    fn send_marks(&mut self, cx: &mut gpui::Context<Self>) {
        if self.sending {
            return;
        }
        let (Some(client), Some(pull_request_id)) = (queries::trpc_client(cx), self.pull_request_id.clone()) else {
            return;
        };
        let Some((key, mark)) = self.outbox.pop_front() else {
            return;
        };
        self.sending = true;
        cx.spawn(async move |this, cx| {
            let sent = (pull_request_id.clone(), key.clone());
            let result = cx
                .background_executor()
                .spawn(async move { api::sessions::pr_set_file_viewed(&client, &sent.0, &sent.1, mark.viewed) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.sending = false;
                // Another PR's answer changes nothing here.
                if this.pull_request_id.as_ref() == Some(&pull_request_id) {
                    this.settle_mark(key, mark, result, cx);
                }
                this.send_marks(cx);
            });
        })
        .detach();
    }

    fn settle_mark(
        &mut self,
        key: String,
        mark: Mark,
        result: Result<(), api::ApiError>,
        cx: &mut gpui::Context<Self>,
    ) {
        let latest = self.marks.get(&key).is_some_and(|now| now.seq == mark.seq);
        match result {
            Ok(()) => {
                if let Some(now) = self.marks.get_mut(&key).filter(|_| latest) {
                    now.settled = true;
                }
            }
            Err(err) => {
                if latest {
                    self.marks.remove(&key);
                    self.sync_marks(cx);
                }
                let this = cx.entity().downgrade();
                let thing = if mark.viewed { "the file as viewed" } else { "the file as unread" };
                crate::action_error::failed_action_with_retry(
                    "mark",
                    thing,
                    crate::action_error::action_error_description(&err),
                    move |_, cx| {
                        let _ = this.update(cx, |this, cx| this.queue_mark(key.clone(), mark.viewed, cx));
                    },
                    cx,
                );
            }
        }
    }

    /// Name `index` in the file list and scroll the diff to it.
    pub(crate) fn select_file(&mut self, index: usize, cx: &mut gpui::Context<Self>) {
        self.selected = index;
        self.diff
            .update(cx, |diff, cx| diff.scroll_to_file(index, cx));
        cx.notify();
    }

    /// Fold `path` in the file tree, or open it again.
    pub(crate) fn toggle_dir(&mut self, path: String, cx: &mut gpui::Context<Self>) {
        if !self.folded_dirs.insert(path.clone()) {
            self.folded_dirs.remove(&path);
        }
        cx.notify();
    }

    /// EVERY file of the PR (the Changes row's counts, the review's tree).
    pub(crate) fn pane_files(&self, cx: &App) -> Vec<crate::diff_pane::PaneFile> {
        let viewed = self.viewed();
        self.diff
            .read(cx)
            .files()
            .iter()
            .enumerate()
            .map(|(index, file)| {
                let row = crate::diff_pane::PaneFile::from_parts(
                    &file.filename,
                    file.status,
                    file.additions,
                    file.deletions,
                )
                .with_previous_path(file.previous_path.as_deref());
                crate::diff_pane::PaneFile { viewed: viewed.get(index) == Some(&true), ..row }
            })
            .collect()
    }
}

/// DEV-ONLY (`EXP_DEV_CHAT_CHILD=review`): a capture opens a chat on THE
/// review pane.
pub(crate) fn dev_review() -> bool {
    std::env::var("EXP_DEV_CHAT_CHILD").as_deref() == Ok("review")
}

/// `pullRequests.files` rows → the shared diff model (the wire carries no
/// status or previous path: every file reads as modified).
pub(crate) fn diff_files(files: &[api::sessions::PrFile]) -> Vec<domain::diff::DiffFile> {
    files
        .iter()
        .map(|file| {
            domain::diff::from_pull_file(
                &file.path,
                None,
                "modified",
                file.additions,
                file.deletions,
                file.patch.as_deref(),
            )
        })
        .collect()
}

impl Focusable for PrDiffView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PrDiffView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "PrDiffView").entered();
        self.note_shown(cx);
        let files = self.pane_files(cx);
        let selected = self.selected;
        crate::diff_pane::render(
            crate::diff_pane::DiffPaneSpec {
                files,
                selected,
                filter: Some(self.filter.clone()),
                folded_dirs: self.folded_dirs.clone(),
                diff: self.diff.clone(),
                pane_width: self.pane_width.clone(),
                on_pick: std::rc::Rc::new(|this: &mut Self, index, cx| this.select_file(index, cx)),
                on_toggle_dir: std::rc::Rc::new(|this: &mut Self, path: String, cx| {
                    this.toggle_dir(path, cx);
                }),
            },
            window,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second approval waits for the new changes on screen: loading them
    /// is not enough, and neither is a reload that fails.
    #[gpui::test]
    fn a_refused_pull_request_waits_for_its_changes_on_screen(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            let store = sync::Store::open(cx, None, None);
            cx.set_global(store);
        });
        let (view, cx) = cx.add_window_view(PrDiffView::new);
        let landing = ["pr-1".to_string()];
        let ready = |sha: &str| Load::Ready { head_sha: Some(sha.to_string()), shown: false };
        view.update(cx, |view, cx| {
            view.pull_request_id = Some("pr-1".into());
            view.load = ready("a1");
            view.note_shown(cx);
        });
        cx.update(|_, cx| {
            assert_eq!(crate::seen_head::approval_call(&landing, false, cx).head_sha.as_deref(), Some("a1"));
            crate::seen_head::refused("pr-1", cx);
        });
        cx.run_until_parked();
        view.update(cx, |view, cx| {
            // Signed out here: the reload never answers.
            assert!(view.rows.is_empty());
            assert_eq!(view.load, Load::Loading);
            view.load = Load::Failed;
            view.note_shown(cx);
            assert_eq!(crate::seen_head::approval_call(&landing, false, cx).look.as_deref(), Some("pr-1"));
            view.load = ready("b2");
            crate::seen_head::loaded("pr-1", Some("b2"), 1, cx);
            assert_eq!(crate::seen_head::approval_call(&landing, false, cx).look.as_deref(), Some("pr-1"));
            view.note_shown(cx);
        });
        cx.update(|_, cx| {
            let call = crate::seen_head::approval_call(&landing, false, cx);
            assert_eq!((call.look, call.head_sha.as_deref()), (None, Some("b2")));
        });
    }

    /// EXP-1294: `pullRequests.files` rows map onto the shared model, path
    /// and counts kept.
    #[test]
    fn pull_request_files_map_onto_the_diff_model() {
        let files = diff_files(&[api::sessions::PrFile {
            path: "src/a.rs".into(),
            additions: 2,
            deletions: 1,
            patch: Some("@@ -1,1 +1,2 @@\n-a\n+b\n+c".into()),
            ..Default::default()
        }]);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "src/a.rs");
        assert_eq!(files[0].status, domain::diff::DiffStatus::Modified);
    }
}
