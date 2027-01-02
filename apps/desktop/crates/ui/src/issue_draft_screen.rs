//! EXP-1170 — the NEW ISSUE page: the issue detail in DRAFT mode
//! ([`Screen::IssueDraft`]), ONE view ×4 (contract
//! `fixtures/issue-draft.json`, copy in [`domain::issue_draft`]).
//!
//! There is no create dialog any more. Every "New issue" opener (the rail's
//! button, the `NewIssue` action, a Drafts row) mints or carries a draft id
//! and NAVIGATES here ([`open_new`], [`open_new_from_rail`],
//! [`open_existing`]). The page IS the detail's layout — the floating bar
//! over the scrolling body, the large title row, the property tray, the
//! description, the Files — with only these differences: the collapsed title
//! reads "New issue" over the typed title (or "Untitled draft"), the bar's
//! cluster is Back + a primary Create, the
//! tray is the [`IssueDraft`] chip row (no estimate) plus a board chip when
//! the team has another board, and nothing follows the Files (no relations,
//! composer, PR row or timeline).
//!
//! The draft itself — identity, eager uploads, files and the coalesced
//! AUTOSAVE — is [`DraftEditor`]. This view feeds it snapshots: an edit
//! schedules one, a chip or board pick and a blur save at once, and every
//! way off the page ([`IssueDraftView::leave`], called by the screens panel
//! on any navigation and by the view's release) pays the draft out.
//!
//! ONE shared instance per window ([`crate::screens::ScreensPanel`]),
//! re-pointed per draft like the PR diff ([`IssueDraftView::set_draft`]).
//!
//! EXP-1212: a draft WITH content never goes silently
//! ([`domain::issue_draft::exit_prompt`]). EXP-1247: the page has no `×`
//! (Back + Create only); every way off the page is HELD at the ONE choke point all
//! screen changes pass (`navigation::leave_hold`: navigate, replace, a tab
//! click's `set_screen`, Back, Forward, a team switch) and asks Discard ·
//! Save draft · Create issue (ONE dialog; every move held meanwhile appends), the
//! answer replaying the held moves in order. EXP-1272: a REOPENED draft (its
//! row existed when the page opened) is held the same way but never asks:
//! the hold runs Save draft at once and replays the moves once it lands (a
//! failed save stays on the page with its error). The page owns
//! no tab, so there is no tab of its own to close; window close and quit are
//! not held (the release hook above saves).
//!
//! EXP-1231: the same draft may be open on another client. The page watches
//! its synced row and `issues.draft_id` ([`IssueDraftView::check_fate`],
//! [`domain::issue_draft::draft_fate`]): created elsewhere = the page becomes
//! that issue at once; a seen row gone for `discardedGraceMs` with no such
//! issue = "Draft discarded elsewhere" and Back. Writes are held meanwhile.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{
    div, px, AnyElement, App, AppContext as _, ClickEvent, Entity, FocusHandle, Focusable,
    FontWeight, InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, TextareaState},
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _,
};
use sync::Store;

use domain::issue_draft::{self as copy, draft_fate, exit_prompt, DraftFate, DraftPrompt};
use domain::rows::IssueDraftRow;

use crate::controls::WebControl as _;
use crate::native_dialog::{AlertEnter, AlertSpec};
use crate::draft_editor::{DraftEditor, DraftEditorEvent, LeaveAction};
use crate::drafts::DraftSave;
use crate::icons::registry;
use crate::issue_detail::{centered_column, WYSIWYG_BLOCK_PADDING_X};
use crate::work_header::WORK_GUTTER;
use crate::issue_draft::IssueDraft;
use crate::markdown::image_paste::{markdown_for_save, strip_draft_images};
use crate::navigation::{
    nav_for_window, resolved_screen, HeldNavigation, LeaveGuard, LeaveQueue, Navigation, Screen,
};
use crate::wysiwyg::WysiwygDescription;

/// #EXP-2668: scope-picker.json `chip.testId`.
pub(crate) const TEST_ID_BOARD_CHIP: &str = "issue-draft-board-chip";

// ---------------------------------------------------------------------------
// openers
// ---------------------------------------------------------------------------

/// "New issue" on `board_id` (empty = the window's active board): mint the
/// draft id NOW and navigate to the page. Opened from a board, the page keeps
/// that board's rows beside it (the EXP-851 breadcrumb). Nothing is written
/// until the page has content.
pub(crate) fn open_new(
    window: &mut Window,
    cx: &mut App,
    board_id: String,
    status_id: Option<String>,
) {
    // #EXP-2696 (new-composer.json): THE New composer, floating, on its
    // Issue tab, REPLACES this page as the place a new issue is written.
    let mut seed = crate::navigation::ChatSeed::new_issue(Some(board_id));
    seed.status_id = status_id;
    crate::composer_dialog::open_new(window, cx, seed);
}

/// The rail's "New issue" button: the same page, with no list beside it (the
/// rail is not a list).
pub(crate) fn open_new_from_rail(window: &mut Window, cx: &mut App, board_id: String) {
    // #EXP-2696: THE New composer on its Issue tab (see [`open_new`]).
    crate::composer_dialog::open_new(window, cx, crate::navigation::ChatSeed::new_issue(Some(board_id)));
}

/// A Drafts row: reopen the saved draft on its own board, under its own id —
/// the page seeds from the row and writes back to it.
pub(crate) fn open_existing(window: &mut Window, cx: &mut App, draft: &IssueDraftRow) {
    let Some(board_id) = draft.board_id.clone() else {
        return;
    };
    crate::navigation::navigate(
        window,
        cx,
        Screen::IssueDraft {
            draft_id: draft.id.clone(),
            board_id,
            status_id: None,
        },
    );
}

// ---------------------------------------------------------------------------
// the view
// ---------------------------------------------------------------------------

/// EXP-1212: the leave question — Discard (set apart, leading) · Save
/// draft (plain) · Create issue (the primary, Enter), no Cancel (Esc / the
/// ✕ stay).
/// Like every other IDE alert, the window carries a SHORT title (the page's
/// own "New issue") and the body slot the one-line question. Without a
/// title (`create_enabled` false, the page's own Create gate) Create issue
/// is shown DISABLED and Save draft takes Enter, the ×4 contract; the title
/// cannot change while the question is up, and the page re-checks it at
/// click time anyway.
pub(crate) fn leave_alert_for(
    create_enabled: bool,
    on_create: impl Fn(&mut Window, &mut App) -> bool + 'static,
    on_keep: impl Fn(&mut Window, &mut App) -> bool + 'static,
    on_discard: impl Fn(&mut Window, &mut App) -> bool + 'static,
) -> AlertSpec {
    AlertSpec::new(copy::HEADER, copy::LEAVE_TITLE, copy::LEAVE_CREATE)
        .without_cancel()
        .on_ok(on_create)
        .ok_disabled(!create_enabled)
        .enter(if create_enabled {
            AlertEnter::Ok
        } else {
            AlertEnter::Secondary
        })
        .secondary(copy::LEAVE_KEEP, on_keep)
        .destructive(copy::LEAVE_DISCARD, on_discard)
}

/// [`leave_alert_for`] with a title present: the alert gallery's
/// `draft-leave` entry.
#[cfg(test)]
pub(crate) fn leave_alert(
    on_create: impl Fn(&mut Window, &mut App) -> bool + 'static,
    on_keep: impl Fn(&mut Window, &mut App) -> bool + 'static,
    on_discard: impl Fn(&mut Window, &mut App) -> bool + 'static,
) -> AlertSpec {
    leave_alert_for(true, on_create, on_keep, on_discard)
}

/// EXP-1212: the leave dialog's three answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeaveChoice {
    Create,
    Keep,
    Discard,
}

/// Which draft the page shows, and where it would be filed.
#[derive(Clone, Debug)]
struct DraftTarget {
    draft_id: String,
    board_id: String,
    team_id: String,
    /// EXP-1284: the chat the issue files into ("New issue in this
    /// chat"), stored on the draft row so a reopen keeps it.
    chat_id: Option<String>,
}

/// A `set_draft` whose board has not synced yet (a cold start straight onto
/// the page) — retried when the boards land.
#[derive(Clone, Debug)]
struct PendingDraft {
    draft_id: String,
    board_id: String,
    status_id: Option<String>,
}

/// The per-draft half of the view, rebuilt for every draft id.
struct DraftParts {
    target: DraftTarget,
    /// #EXP-2249: the default as it was resolved, until the viewer picks.
    scope: Option<domain::scope_picker::ScopeDefault>,
    /// #EXP-2273 (LIVE CUES): what the page opened with, for which context,
    /// the cues `scope` was last resolved for and how many moved it.
    scope_opened: Option<(domain::scope_picker::ScopeDefault, crate::scope_pill::Open)>,
    scope_cues: domain::scope_picker::ScopeCues,
    scope_flash: u32,
    description: Entity<WysiwygDescription>,
    props: Entity<IssueDraft>,
    editor: Entity<DraftEditor>,
    /// EXP-1231: the row has been observed in the synced `issue_drafts`
    /// collection during this page's life — only a SEEN row can be "gone"
    /// (the view's own `written` fallback never counts).
    seen: bool,
    /// EXP-1231: the `discardedGraceMs` wait of a seen row that went; dropped
    /// when it returns, on a re-point and on leave.
    grace: Option<Task<()>>,
    /// EXP-1231: the editor's writes are held for the grace.
    holding: bool,
    _subscriptions: Vec<Subscription>,
}

/// EXP-1231: how another client consumed the draft this page shows.
enum Consumed {
    /// An issue carries the draft id: the page becomes it.
    Created(String),
    /// The row stayed gone through the grace: toast and leave.
    Discarded,
}

pub(crate) struct IssueDraftView {
    nav: Entity<Navigation>,
    focus_handle: FocusHandle,
    /// The body's scroll position (reset per draft — one shared instance).
    body_scroll: gpui::ScrollHandle,
    /// EXP-1162: the title row's measured content bottom / the bar cluster's
    /// measured width (`work_header::scrolling_title_rows`).
    title_bottom: Rc<std::cell::Cell<Option<f32>>>,
    /// EXP-1191: the tray slot's top and height (it pins under the bar).
    tray_top: Rc<std::cell::Cell<Option<f32>>>,
    tray_h: Rc<std::cell::Cell<Option<f32>>>,
    cluster_w: Rc<std::cell::Cell<Option<f32>>>,
    title: Entity<TextareaState>,
    parts: Option<DraftParts>,
    pending: Option<PendingDraft>,
    /// The page is on screen — a leave pays the draft out exactly once.
    active: bool,
    /// A Create is in flight (the button disables; autosave pauses).
    creating: bool,
    /// The title takes focus once per open (web `autoFocus`).
    focused_once: bool,
    /// Draft attachment ids with an Open request in flight.
    busy_files: HashSet<String>,
    /// The last snapshot of every draft this view LEFT with content (its
    /// write may not have synced yet): Back to such a draft seeds from here
    /// rather than opening it blank and overwriting the save.
    written: HashMap<String, DraftSave>,
    /// EXP-1212: the page is up with a draft that has content, so the
    /// window's navigation holds ([`LeaveGuard::armed`], kept by
    /// [`Self::sync_guard`]).
    armed: Rc<Cell<bool>>,
    /// EXP-1212 (R6): the navigations the leave dialog is asking about, in
    /// order — every move made while it is pending appends, ONE dialog asks
    /// for all of them ([`crate::navigation::LeaveQueue`]).
    held: Rc<RefCell<LeaveQueue<HeldNavigation>>>,
    /// EXP-1212: the leave dialog's Create — the held navigations, run
    /// instead of opening the new issue once the create succeeds.
    after_create: Vec<HeldNavigation>,
    /// Create was pressed with files that had not uploaded: they are tried
    /// again, and it goes on once all are up (with its held navigations).
    create_after_uploads: Option<Vec<HeldNavigation>>,
    /// The last failed try was such a create: its Retry goes on creating.
    retry_creates: bool,
    /// EXP-1212 (R3): a "Save draft" is waiting on its save.
    keeping: bool,
    _subscriptions: Vec<Subscription>,
}

/// Everything a Create needs, captured when it starts — the view may be
/// re-pointed at another draft before the create returns, and the create
/// must file (and mark) THIS draft, never whatever the page shows by then.
struct CreateCapture {
    target: DraftTarget,
    title: String,
    editor: Entity<DraftEditor>,
    props: Entity<IssueDraft>,
    description: Entity<WysiwygDescription>,
}

/// The full row of a draft — what every write sends.
fn build_snapshot(
    target: &DraftTarget,
    title: &str,
    props: &Entity<IssueDraft>,
    description: &Entity<WysiwygDescription>,
    cx: &App,
) -> DraftSave {
    let props = props.read(cx);
    DraftSave {
        id: target.draft_id.clone(),
        team_id: target.team_id.clone(),
        board_id: target.board_id.clone(),
        title: title.trim().to_string(),
        // Never a `draft://` url on the wire: a staged image is still local
        // bytes.
        description: markdown_for_save(description.read(cx).markdown(cx)),
        status_id: props.status.status_id.clone(),
        priority: props.priority,
        assignee_id: props.assignee_id.clone(),
        assignee_agent_id: props.assignee_agent_id.clone(),
        label_ids: props.selected_label_ids.clone(),
        due_date: props.due_date,
        chat_id: target.chat_id.clone(),
    }
}

impl IssueDraftView {
    pub(crate) fn new(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        // The detail's title input, verbatim: auto-grow so a long title
        // soft-wraps, one LOGICAL line (`submit_on_enter` turns Enter into an
        // event, the row swallows Shift+Enter).
        let title = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(copy::TITLE_PLACEHOLDER)
                .auto_grow(1, 5)
                .submit_on_enter(true)
        });
        let nav = nav_for_window(window, cx);
        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe_in(
            &title,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.follow_scope(cx);
                    if let Some(snapshot) = this.snapshot(cx) {
                        this.with_editor(cx, |editor, cx| editor.schedule_save(snapshot, cx));
                    }
                    this.sync_guard(cx);
                    // The Create gate and the collapsed title follow it.
                    cx.notify();
                }
                InputEvent::Blur => this.save_now(cx),
                // Enter moves on to the description; Cmd+Enter is the
                // root's Create (the key capture below).
                InputEvent::PressEnter {
                    secondary: false, ..
                } => this.focus_description(window, cx),
                _ => {}
            },
        ));
        // A cold start straight onto the page can beat the boards shape —
        // the pending open retries when it lands.
        if let Some(collections) = Store::try_global(cx).map(|store| store.collections().clone()) {
            let boards = collections.boards.clone();
            subscriptions.push(cx.observe_in(&boards, window, |this, _, window, cx| {
                // Only while the page is still up: a pending open the user
                // already left must not come back to life.
                if let Some(pending) = this.pending.clone().filter(|_| this.active) {
                    this.set_draft(pending.draft_id, pending.board_id, pending.status_id, window, cx);
                }
                cx.notify();
            }));
            // The Files rows and the chips' option lists read these.
            let statuses = collections.issue_statuses.clone();
            subscriptions.push(cx.observe(&statuses, |_, _, cx| cx.notify()));
            // EXP-1231: another client may create or discard this draft —
            // the row and `issues.draft_id` say which.
            let drafts = collections.issue_drafts.clone();
            subscriptions.push(cx.observe_in(&drafts, window, |this, _, window, cx| {
                this.check_fate(window, cx)
            }));
            let issues = collections.issues.clone();
            subscriptions.push(cx.observe_in(&issues, window, |this, _, window, cx| {
                this.check_fate(window, cx)
            }));
        }
        // The window closing drops the view without a navigation — the last
        // place every way off the page meets. The leave goes through the
        // editor's own queue (its in-flight write holds it alive until the
        // queue drains), so it can never land before an older write.
        cx.on_release(|this, cx| {
            if !this.active {
                return;
            }
            let Some(snapshot) = this.snapshot(cx) else {
                return;
            };
            if let Some(parts) = &this.parts {
                parts.editor.update(cx, |editor, cx| {
                    editor.leave(snapshot, cx);
                });
            }
        })
        .detach();
        // EXP-1212: the hold on this window's navigation. It never reads this
        // view (a navigation can run inside its update): it parks the move
        // and asks on the next tick.
        let armed = Rc::new(Cell::new(false));
        let held: Rc<RefCell<LeaveQueue<HeldNavigation>>> = Rc::default();
        {
            let held = held.clone();
            let view = cx.weak_entity();
            crate::navigation::set_leave_guard(
                window,
                cx,
                LeaveGuard {
                    armed: armed.clone(),
                    hold: Rc::new(move |window, cx, draft_id, navigation| {
                        // A question already pending: the move rides along
                        // (one dialog for the whole sequence).
                        if !held.borrow_mut().hold(&draft_id, navigation) {
                            return;
                        }
                        let view = view.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.prompt_leave(draft_id, window, cx)
                            });
                        });
                    }),
                },
            );
        }
        Self {
            nav,
            focus_handle: cx.focus_handle(),
            body_scroll: gpui::ScrollHandle::new(),
            title_bottom: Rc::new(std::cell::Cell::new(None)),
            tray_top: Rc::new(std::cell::Cell::new(None)),
            tray_h: Rc::new(std::cell::Cell::new(None)),
            cluster_w: Rc::new(std::cell::Cell::new(None)),
            title,
            parts: None,
            pending: None,
            active: false,
            creating: false,
            focused_once: false,
            busy_files: HashSet::new(),
            written: HashMap::new(),
            armed,
            held,
            after_create: Vec::new(),
            create_after_uploads: None,
            retry_creates: false,
            keeping: false,
            _subscriptions: subscriptions,
        }
    }

    /// Point the page at a draft (the screens panel calls this on every
    /// navigation that lands here). The SAME id resumes the page as it was
    /// left (Back then Forward keeps everything); a different id pays the
    /// previous draft out first, then seeds ONCE — from the synced row when
    /// one exists (a Drafts row), blank otherwise — and never re-seeds from a
    /// later sync echo.
    pub(crate) fn set_draft(
        &mut self,
        draft_id: String,
        board_id: String,
        status_id: Option<String>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self
            .parts
            .as_ref()
            .is_some_and(|parts| parts.target.draft_id == draft_id)
        {
            if !self.active {
                self.active = true;
                self.focused_once = false;
                self.sync_guard(cx);
                // EXP-1231: consumed elsewhere while the page was away?
                // Deferred: this runs inside a navigation.
                cx.defer_in(window, |this, window, cx| this.check_fate(window, cx));
                cx.notify();
            }
            return;
        }
        self.leave(cx);

        let collections = Store::global(cx).collections().clone();
        // The synced row, else the snapshot this view left the draft with
        // (its write has not synced yet) — either way the draft EXISTS.
        let synced = collections.issue_drafts.read(cx).get(&draft_id).cloned();
        // EXP-1231: only the synced collection counts as SEEN.
        let seen = synced.is_some();
        let row = synced.or_else(|| self.written.get(&draft_id).map(DraftSave::as_row));
        // The board: the row's own, else the screen's, else (the empty
        // sentinel) the window's active one.
        let board_id = row
            .as_ref()
            .and_then(|row| row.board_id.clone())
            .filter(|id| !id.is_empty())
            .or_else(|| (!board_id.is_empty()).then(|| board_id.clone()));
        // #EXP-2249 (scope-picker.json): else the resolver's default (a chat's
        // new issue = the chat's team); none = the viewer picks the board.
        let mut scope = None;
        let mut scope_opened = None;
        let board_id = board_id.or_else(|| {
            let chat_team = row
                .as_ref()
                .and_then(|row| row.session_id.clone())
                .or_else(|| crate::session_chat::draft_chat(&draft_id, cx))
                .and_then(|chat| crate::session_data::session(&chat, cx))
                .and_then(|session| session.team_id);
            let mut open = crate::scope_pill::Open::team(chat_team.or_else(crate::navigation::dev_team));
            open.context.board_id = std::env::var("EXP_DEV_BOARD_ID").ok();
            let resolved = crate::scope_pill::resolve(crate::scope_pill::Surface::Issue, &open, cx);
            let board = resolved.board_id.clone();
            // A reopened draft is where it is: no cue moves it.
            scope_opened = row.is_none().then(|| (resolved.clone(), open));
            scope = Some(resolved);
            board
        });
        let board = board_id
            .as_deref()
            .and_then(|id| collections.boards.read(cx).get(id).cloned());
        // No default: the page is up with no board until one is picked.
        let unscoped = board_id.is_none() && collections.boards.read(cx).is_ready() && collections.boards.read(cx).iter().next().is_some();
        if board.is_none() && !unscoped {
            if collections.boards.read(cx).is_ready() {
                // The boards have synced and this one is not among them
                // (deleted, or no board in scope at all): there is no page to
                // show — go back rather than leave a dead skeleton up.
                self.pending = None;
                self.parts = None;
                self.active = false;
                self.held.borrow_mut().clear();
                self.keeping = false;
                self.sync_guard(cx);
                let nav = self.nav.clone();
                window.defer(cx, move |window, cx| {
                    if nav.read(cx).can_go_back() {
                        crate::navigation::go_back(window, cx);
                    } else {
                        crate::navigation::set_screen(window, cx, None);
                    }
                });
                return;
            }
            // Not synced yet — the boards observer retries.
            self.pending = Some(PendingDraft {
                draft_id,
                board_id: board_id.unwrap_or_default(),
                status_id,
            });
            self.parts = None;
            self.active = true;
            cx.notify();
            return;
        }
        self.pending = None;
        let seed = row.as_ref().map(|row| crate::drafts::seed_from_row(row, cx));
        let team_id = board.as_ref().map(|board| board.team_id.clone()).unwrap_or_default();
        // EXP-1284: the stored chat (a reopened draft), else the chat
        // that opened this fresh draft.
        let chat_id = row
            .as_ref()
            .and_then(|row| row.session_id.clone())
            .or_else(|| crate::session_chat::draft_chat(&draft_id, cx));

        self.title.update(cx, |title, cx| {
            title.set_value(
                seed.as_ref().map(|seed| seed.title.as_str()).unwrap_or(""),
                window,
                cx,
            );
        });
        let view = cx.entity().downgrade();
        // Blur (and the editor's structural commits) save at once. Deferred:
        // the hook runs inside the editor's own update, and the snapshot
        // reads the editor back.
        let on_save: crate::wysiwyg::OnSave = {
            let view = view.clone();
            Rc::new(move |_markdown, window, cx| {
                let view = view.clone();
                window.defer(cx, move |_window, cx| {
                    let _ = view.update(cx, |this, cx| this.save_now(cx));
                });
            })
        };
        let description = crate::description_editor::build_wysiwyg_editor(
            (!team_id.is_empty()).then(|| team_id.clone()),
            None,
            copy::DESCRIPTION_PLACEHOLDER,
            seed.as_ref()
                .map(|seed| seed.description.as_str())
                .unwrap_or(""),
            Some(on_save),
            window,
            cx,
        );
        // The editor's paperclip (EXP-1247): every pick uploads onto the
        // draft AS A FILE; a drop's non-image files keep the legacy routing
        // (a clip still embeds).
        {
            let view = view.clone();
            description.update(cx, |description, _| {
                let on_drop = view.clone();
                description.set_attach_handler(Rc::new(move |paths, window, cx| {
                    let _ = on_drop.update(cx, |this, cx| this.attach_paths(paths, false, window, cx));
                }));
                description.set_attach_as_file_handler(Rc::new(move |paths, window, cx| {
                    let _ = view.update(cx, |this, cx| this.attach_paths(paths, true, window, cx));
                }));
            });
        }
        let props = cx.new(|cx| IssueDraft::new(team_id.clone(), window, cx));
        match &seed {
            Some(seed) => props.update(cx, |props, cx| props.apply_seed(seed, window, cx)),
            None => {
                if let Some(status_id) = status_id.as_deref() {
                    let pick = crate::queries::team_status_options(cx, &team_id)
                        .into_iter()
                        .find(|status| status.row_id.as_deref() == Some(status_id))
                        .map(|status| crate::pickers::StatusPick::from_resolved(&status));
                    if let Some(pick) = pick {
                        props.update(cx, |props, cx| {
                            props.status = pick;
                            cx.notify();
                        });
                    }
                }
            }
        }
        let window_handle = window.window_handle();
        let editor = cx.new(|cx| {
            DraftEditor::new(draft_id.clone(), row.is_some(), Some(window_handle), description.downgrade(), cx)
        });

        let subscriptions = vec![
            // An edit schedules a save; a freshly pasted image goes up.
            cx.observe(&description, |this, _, cx| this.on_description_change(cx)),
            // A chip pick saves at once.
            cx.observe(&props, |this, _, cx| {
                this.save_now(cx);
                cx.notify();
            }),
            // A file landing or going is content too (EXP-1212).
            cx.observe(&editor, |this, _, cx| {
                this.sync_guard(cx);
                cx.notify();
            }),
            cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
                this.on_editor_event(event, window, cx);
            }),
        ];
        self.parts = Some(DraftParts {
            target: DraftTarget {
                draft_id,
                board_id: board.map(|board| board.id).unwrap_or_default(),
                team_id,
                chat_id,
            },
            scope,
            scope_opened,
            scope_cues: Default::default(),
            scope_flash: 0,
            description,
            props,
            editor,
            seen,
            grace: None,
            holding: false,
            _subscriptions: subscriptions,
        });
        if let Some(snapshot) = self.snapshot(cx) {
            self.with_editor(cx, |editor, _| editor.prime(snapshot));
        }
        self.active = true;
        self.creating = false;
        self.create_after_uploads = None;
        self.retry_creates = false;
        self.focused_once = false;
        self.busy_files.clear();
        self.title_bottom.set(None);
        self.tray_top.set(None);
        self.tray_h.set(None);
        self.body_scroll.set_offset(gpui::Point::default());
        self.sync_guard(cx);
        // EXP-1231: a draft already created elsewhere opens as its issue.
        // Deferred: this runs inside a navigation.
        cx.defer_in(window, |this, window, cx| this.check_fate(window, cx));
        cx.notify();
    }

    /// Leaving the page (any navigation away, a team switch): pay the draft
    /// out — the ONE `draft_editor::leave_action` — and remember what was
    /// left behind. Idempotent: only an ACTIVE page leaves.
    pub(crate) fn leave(&mut self, cx: &mut gpui::Context<Self>) {
        // EXP-1212: the page went away — nothing held may replay later.
        self.held.borrow_mut().clear();
        self.keeping = false;
        if !self.active {
            return;
        }
        self.active = false;
        self.pending = None;
        self.sync_guard(cx);
        // EXP-1231: nothing is concluded for a page that is not up (a return
        // re-checks).
        if let Some(parts) = self.parts.as_mut() {
            parts.grace = None;
        }
        let Some(snapshot) = self.snapshot(cx) else {
            return;
        };
        let id = snapshot.id.clone();
        let action = self.with_editor(cx, |editor, cx| editor.leave(snapshot.clone(), cx));
        match action {
            Some(LeaveAction::Save) => {
                self.written.insert(id, snapshot);
            }
            Some(LeaveAction::Delete) => {
                self.written.remove(&id);
                // EXP-1231: this page deleted the row itself — its absence
                // on a return is no discard elsewhere.
                if let Some(parts) = self.parts.as_mut() {
                    parts.seen = false;
                }
            }
            Some(LeaveAction::Nothing) | None => {}
        }
    }

    /// EXP-1212: does the draft hold content (a title, a description, a
    /// file)? The autosave's own rule, so "asks first" and "a row exists"
    /// never disagree.
    fn has_content(&self, cx: &App) -> bool {
        let (Some(parts), Some(snapshot)) = (self.parts.as_ref(), self.snapshot(cx)) else {
            return false;
        };
        parts.editor.read(cx).has_content(&snapshot)
    }

    /// EXP-1212: re-arm (or disarm) the navigation hold. Armed = the page is
    /// up, no Create is in flight, and leaving would ask
    /// ([`exit_prompt`]); called on every change that can move any of those.
    ///
    /// EXP-1272: a REOPENED draft with content arms too (prompt `Keep`): its
    /// held leave runs Save draft at once ([`Self::prompt_leave`]), so a save
    /// that fails still stays on the page.
    fn sync_guard(&self, cx: &App) {
        let armed = self.active && !self.creating && self.exit_prompt(cx) != DraftPrompt::None;
        self.armed.set(armed);
    }

    /// EXP-1212/EXP-1272: what leaving now asks ([`exit_prompt`]).
    fn exit_prompt(&self, cx: &App) -> DraftPrompt {
        let reopened = self
            .parts
            .as_ref()
            .is_some_and(|parts| parts.editor.read(cx).reopened());
        exit_prompt(self.has_content(cx), reopened)
    }

    /// The full row as it stands — what every write sends.
    fn snapshot(&self, cx: &App) -> Option<DraftSave> {
        // #EXP-2249: nothing is written before a board is picked.
        let parts = self.parts.as_ref().filter(|parts| !parts.target.board_id.is_empty())?;
        Some(build_snapshot(
            &parts.target,
            &self.title.read(cx).value(),
            &parts.props,
            &parts.description,
            cx,
        ))
    }

    /// Is the page (still) showing `draft_id`?
    fn shows(&self, draft_id: &str) -> bool {
        self.parts
            .as_ref()
            .is_some_and(|parts| parts.target.draft_id == draft_id)
    }

    fn with_editor<R>(
        &self,
        cx: &mut gpui::Context<Self>,
        f: impl FnOnce(&mut DraftEditor, &mut gpui::Context<DraftEditor>) -> R,
    ) -> Option<R> {
        let editor = self.parts.as_ref()?.editor.clone();
        Some(editor.update(cx, f))
    }

    fn save_now(&mut self, cx: &mut gpui::Context<Self>) {
        if !self.active {
            return;
        }
        if let Some(snapshot) = self.snapshot(cx) {
            self.with_editor(cx, |editor, cx| editor.save_now(snapshot, cx));
        }
    }

    /// Every description notify: claim newly pasted images into the eager
    /// upload queue, and schedule a save when the text moved (the editor's
    /// `schedule_save` tells an edit from a repaint).
    fn on_description_change(&mut self, cx: &mut gpui::Context<Self>) {
        if !self.active {
            return;
        }
        let Some(parts) = self.parts.as_ref() else {
            return;
        };
        let staged = parts.description.read(cx).staged_images(cx);
        self.follow_scope(cx);
        let Some(snapshot) = self.snapshot(cx) else {
            return;
        };
        for image in staged {
            let snapshot = snapshot.clone();
            self.with_editor(cx, |editor, cx| editor.queue_image(image, snapshot, cx));
        }
        self.with_editor(cx, |editor, cx| editor.schedule_save(snapshot, cx));
        self.sync_guard(cx);
        cx.notify();
    }

    fn on_editor_event(
        &mut self,
        event: &DraftEditorEvent,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(description) = self.parts.as_ref().map(|parts| parts.description.clone()) else {
            return;
        };
        match event {
            DraftEditorEvent::ImageUploaded { staged, url } => {
                description.update(cx, |description, cx| {
                    description.adopt_uploaded_image(staged, url, window, cx);
                });
            }
            DraftEditorEvent::UploadsLanded => {
                let text = description.read(cx).markdown(cx);
                if self.with_editor(cx, |editor, _| editor.has_failed(&text)) == Some(false) {
                    if let Some(then) = self.create_after_uploads.take() {
                        self.create(then, window, cx);
                    }
                }
            }
            // Nothing is created, the page keeps everything.
            DraftEditorEvent::UploadsFailed => {
                self.retry_creates = self.create_after_uploads.take().is_some();
            }
            DraftEditorEvent::RetryPressed => {
                let busy = self.with_editor(cx, |editor, _| editor.uploads_busy()) == Some(true);
                if std::mem::take(&mut self.retry_creates) && busy {
                    self.create_after_uploads = Some(Vec::new());
                }
            }
            DraftEditorEvent::MediaUploaded { fragment } => {
                description.update(cx, |description, cx| {
                    description.append_paragraph(fragment, window, cx);
                });
                // A programmatic append is no edit the observer can see as
                // one — save the new description now.
                self.save_now(cx);
            }
            DraftEditorEvent::FileUploaded
            | DraftEditorEvent::FilesLoaded
            | DraftEditorEvent::Saved => {}
        }
        cx.notify();
    }

    fn focus_description(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if let Some(parts) = &self.parts {
            parts
                .description
                .update(cx, |description, cx| description.focus(window, cx));
        }
    }

    /// Picked paths (the editor's paperclip, the Files section's): read off
    /// the foreground (the 50 MB cap), then upload onto the draft. Never
    /// reads the description synchronously — this can run inside its update.
    /// EXP-1247: `as_file` = a file button's pick (a Files row, never
    /// embedded); `false` = a drop.
    fn attach_paths(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        as_file: bool,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        for path in paths {
            cx.spawn_in(window, async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn({
                        let path = path.clone();
                        async move { crate::markdown::read_any_file(&path) }
                    })
                    .await;
                let _ = this.update_in(cx, |this, window, cx| match result {
                    Ok((filename, content_type, bytes)) => {
                        let Some(snapshot) = this.snapshot(cx) else {
                            return;
                        };
                        this.with_editor(cx, |editor, cx| {
                            editor.queue_file(filename, content_type, bytes, as_file, snapshot, cx)
                        });
                    }
                    Err(error) => crate::toast::show(crate::action_error::failed_attach(&path, &error), window, cx),
                });
            })
            .detach();
        }
    }

    /// The Files section's paperclip: the native multi-select picker.
    fn pick_files(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let receiver = crate::file_picker::prompt_for_paths(cx, gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| this.attach_paths(paths, true, window, cx));
        })
        .detach();
    }

    /// "Open": fetch the bytes through the auth-gated transport into a temp
    /// file and hand the path to the OS (the detail's `open_file`).
    fn open_file(
        &mut self,
        attachment_id: String,
        label: String,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(transport) = crate::queries::attachment_transport(cx) else {
            return;
        };
        self.busy_files.insert(attachment_id.clone());
        cx.notify();
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let fetch_id = attachment_id.clone();
            let fetch_label = label.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    crate::issue_files::fetch_attachment_to_temp(
                        transport.as_ref(),
                        &fetch_id,
                        &fetch_label,
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy_files.remove(&attachment_id);
                match result {
                    Ok(path) => cx.open_with_system(&path),
                    Err(error) => {
                        log::warn!("[ui] draft file open failed for {attachment_id}: {error}");
                        let note = crate::action_error::failed_toast("open", &label, Some(error.to_string()));
                        let _ = handle.update(cx, |_, window, cx| {
                            crate::toast::show(note, window, cx);
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // -- create / discard -------------------------------------------------------

    fn can_create(&self, cx: &App) -> bool {
        let Some(parts) = self.parts.as_ref() else {
            return false;
        };
        // Create waits for uploads (web, iOS and Android do the same): a
        // file still going up would land on a draft the create deleted.
        !self.creating
            && !parts.target.board_id.is_empty()
            && !parts.editor.read(cx).uploads_busy()
            && copy::leave_create_enabled(&self.title.read(cx).value())
    }

    /// Create: settle the draft (timer dropped, in-flight writes done, does
    /// the row exist?), then file it with `draftId` when it does — the server
    /// reparents the draft's attachments and deletes the row in the create's
    /// own transaction. Everything is CAPTURED here: the page may be on
    /// another draft by the time the create returns, and only THIS draft is
    /// filed and marked. Ok → the page BECOMES the issue (replace-navigation,
    /// the draft purged from history); Err → a toast, the button comes back.
    ///
    /// EXP-1212: `then` = the navigations the leave dialog held — on success
    /// they replay in order instead of opening the issue; on failure they are
    /// dropped and the page stays.
    fn create(
        &mut self,
        then: Vec<HeldNavigation>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if !self.can_create(cx) {
            return;
        }
        let Some(parts) = self.parts.as_ref() else {
            return;
        };
        // A file or picture that failed goes up first, or nothing is created.
        let text = parts.description.read(cx).markdown(cx);
        if parts.editor.read(cx).has_failed(&text) {
            self.create_after_uploads = Some(then);
            parts.editor.clone().update(cx, |editor, cx| editor.retry_failed(&text, cx));
            return;
        }
        self.after_create = then;
        let capture = CreateCapture {
            target: parts.target.clone(),
            title: self.title.read(cx).value().trim().to_string(),
            editor: parts.editor.clone(),
            props: parts.props.clone(),
            description: parts.description.clone(),
        };
        self.creating = true;
        self.sync_guard(cx);
        cx.notify();
        // The capture holds the editor STRONGLY, so a re-point mid-flush
        // never drops it (and the flush never answers for a dead draft).
        let flush = capture.editor.update(cx, |editor, cx| editor.flush_for_create(cx));
        cx.spawn_in(window, async move |this, cx| {
            let row_exists = flush.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.spawn_create(capture, row_exists, window, cx);
            });
        })
        .detach();
    }

    fn spawn_create(
        &mut self,
        capture: CreateCapture,
        row_exists: bool,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        // A picture pasted since Create was pressed: it goes up first too.
        let text = capture.description.read(cx).markdown(cx);
        if capture.description.read(cx).staged_images(cx).iter().any(|image| text.contains(&image.draft_url)) {
            let snapshot = build_snapshot(&capture.target, &capture.title, &capture.props, &capture.description, cx);
            capture.editor.update(cx, |editor, cx| editor.create_failed(snapshot, cx));
            if self.shows(&capture.target.draft_id) {
                self.creating = false;
                self.create_after_uploads = Some(std::mem::take(&mut self.after_create));
                self.on_description_change(cx);
            }
            return;
        }
        let target = capture.target.clone();
        let mut input =
            api::issues::IssuesCreateInput::new(target.board_id.clone(), capture.title.clone());
        capture.props.read(cx).apply_to_create(&mut input);
        input.draft_id = row_exists.then(|| target.draft_id.clone());
        // EXP-1284: "New issue in this chat" files straight into it.
        input.session_id = target.chat_id.clone();
        // Every image is a draft-owned `/api/attachments/{id}` row by now.
        let description = strip_draft_images(&text);
        if !description.is_empty() {
            input.description = Some(description);
        }

        let check_first = (row_exists && capture.editor.read(cx).create_unanswered)
            .then(|| build_snapshot(&capture.target, &capture.title, &capture.props, &capture.description, cx).to_input());
        let view = cx.entity().downgrade();
        crate::issue_draft::spawn_create(
            input,
            check_first,
            window,
            cx,
            move |result, window, cx| match result {
                Ok(issue_id) => {
                    let target = &capture.target;
                    crate::scope_pill::record(crate::scope_pill::Surface::Issue, &target.team_id, Some(&target.board_id), cx);
                    match view.upgrade() {
                    Some(view) => view.update(cx, |this, cx| {
                        this.on_created(issue_id, &capture, window, cx);
                    }),
                    None => capture.editor.update(cx, |editor, cx| editor.mark_filed(cx)),
                    }
                }
                Err(failed) => {
                    capture.editor.update(cx, |editor, _| editor.create_unanswered = row_exists && failed.unanswered);
                    crate::toast::show(
                        crate::action_error::failed_toast("create", "the issue", Some(failed.message.to_string())),
                        window,
                        cx,
                    );
                    let current = view
                        .upgrade()
                        .and_then(|view| {
                            view.update(cx, |this, cx| {
                                if !this.shows(&capture.target.draft_id) {
                                    return None;
                                }
                                this.creating = false;
                                // EXP-1212: a held navigation dies with the
                                // create; the page stays.
                                this.after_create.clear();
                                this.sync_guard(cx);
                                cx.notify();
                                this.snapshot(cx)
                            })
                        });
                    // The page's own state when it still shows the draft,
                    // else the state the create was started with.
                    let snapshot = current.unwrap_or_else(|| {
                        build_snapshot(
                            &capture.target,
                            &capture.title,
                            &capture.props,
                            &capture.description,
                            cx,
                        )
                    });
                    capture
                        .editor
                        .update(cx, |editor, cx| editor.create_failed(snapshot, cx));
                }
            },
        );
    }

    /// The draft is an issue now: nothing may write it again, the window
    /// scopes to its board, and — when the page still shows it — the page
    /// becomes the issue's detail without a history entry for the draft.
    fn on_created(
        &mut self,
        issue_id: String,
        capture: &CreateCapture,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let draft_id = capture.target.draft_id.clone();
        capture.editor.update(cx, |editor, cx| editor.mark_filed(cx));
        self.written.remove(&draft_id);
        if self.shows(&draft_id) {
            // A page re-entered mid-create runs a NEW editor for the draft —
            // it is filed too.
            self.with_editor(cx, |editor, cx| editor.mark_filed(cx));
            self.creating = false;
            self.active = false;
            self.sync_guard(cx);
        }
        let still_here = matches!(
            resolved_screen(&self.nav, cx),
            Some(Screen::IssueDraft { draft_id: id, .. }) if id == draft_id
        );
        if still_here {
            let then = std::mem::take(&mut self.after_create);
            match then.is_empty() {
                // EXP-1212: the leave dialog's Create continues where the
                // user was going, every held move in order.
                false => {
                    for navigation in then {
                        navigation(window, cx);
                    }
                }
                // EXP-1284: a chat's new issue lands back on the CHAT,
                // the new issue's child selected (web/Android parity).
                true if capture.target.chat_id.is_some() => {
                    let chat_id = capture.target.chat_id.clone().unwrap_or_default();
                    crate::session_chat::request_chat_child(&chat_id, &issue_id, cx);
                    crate::navigation::navigate_replace(window, cx, Screen::Chat { session_id: chat_id });
                }
                true => {
                    crate::navigation::set_active_board(
                        window,
                        cx,
                        capture.target.board_id.clone(),
                    );
                    crate::navigation::navigate_replace(
                        window,
                        cx,
                        Screen::IssueDetail { issue_id },
                    );
                }
            }
        }
        purge_draft(&draft_id, window, cx);
        cx.notify();
    }

    // -- concurrency (EXP-1231) ------------------------------------------------

    /// EXP-1231: what the synced store says about the draft up — the ONE
    /// [`draft_fate`] ×4. Created elsewhere = become the issue at once;
    /// a seen row gone = hold every write and wait `discardedGraceMs`, then
    /// leave unless it came back; back (or still there) = writes resume.
    /// Nothing is concluded mid-Create or after the page's own Create/Discard
    /// (both clear `active`).
    fn check_fate(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if !self.active || self.creating {
            return;
        }
        let Some(draft_id) = self.parts.as_ref().map(|parts| parts.target.draft_id.clone()) else {
            return;
        };
        let collections = Store::global(cx).collections().clone();
        let present = collections.issue_drafts.read(cx).get(&draft_id).is_some();
        let created = collections
            .issues
            .read(cx)
            .iter()
            .find(|issue| issue.draft_id.as_deref() == Some(draft_id.as_str()))
            .map(|issue| issue.id.clone());
        let Some(parts) = self.parts.as_mut() else {
            return;
        };
        if present {
            parts.seen = true;
        }
        match draft_fate(parts.seen, present, created.as_deref()) {
            DraftFate::Created { issue_id } => {
                self.on_consumed_elsewhere(Consumed::Created(issue_id), window, cx);
            }
            DraftFate::Gone => {
                if parts.grace.is_some() {
                    return;
                }
                parts.holding = true;
                let editor = parts.editor.clone();
                editor.update(cx, |editor, cx| editor.hold(true, cx));
                let grace = cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(copy::DISCARDED_GRACE_MS))
                        .await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        if let Some(parts) = this.parts.as_mut() {
                            parts.grace = None;
                        }
                        if !this.active || this.creating || !this.shows(&draft_id) {
                            return;
                        }
                        let collections = Store::global(cx).collections().clone();
                        let present = collections.issue_drafts.read(cx).get(&draft_id).is_some();
                        let created = collections
                            .issues
                            .read(cx)
                            .iter()
                            .find(|issue| issue.draft_id.as_deref() == Some(draft_id.as_str()))
                            .map(|issue| issue.id.clone());
                        let seen = this.parts.as_ref().is_some_and(|parts| parts.seen);
                        match draft_fate(seen, present, created.as_deref()) {
                            DraftFate::Created { issue_id } => this.on_consumed_elsewhere(
                                Consumed::Created(issue_id),
                                window,
                                cx,
                            ),
                            DraftFate::Gone => {
                                this.on_consumed_elsewhere(Consumed::Discarded, window, cx)
                            }
                            DraftFate::Open => this.check_fate(window, cx),
                        }
                    });
                });
                if let Some(parts) = self.parts.as_mut() {
                    parts.grace = Some(grace);
                }
            }
            DraftFate::Open => {
                parts.grace = None;
                if parts.holding {
                    // The row came back within the grace (a resync, this
                    // client's own racing write): editing resumes, and what
                    // was typed meanwhile is written now.
                    parts.holding = false;
                    let editor = parts.editor.clone();
                    editor.update(cx, |editor, cx| editor.hold(false, cx));
                    self.save_now(cx);
                }
            }
        }
    }

    /// EXP-1231: another client consumed the draft. Nothing may write it
    /// again (the editor is filed), then — while the page still shows it — a
    /// creation REPLACES the page with the issue (its own Create's exit, no
    /// prompt, no toast) and a discard toasts and leaves (the `×`'s exit).
    fn on_consumed_elsewhere(
        &mut self,
        consumed: Consumed,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(parts) = self.parts.as_mut() else {
            return;
        };
        parts.grace = None;
        parts.holding = false;
        let target = parts.target.clone();
        parts.editor.clone().update(cx, |editor, cx| editor.mark_filed(cx));
        self.written.remove(&target.draft_id);
        self.active = false;
        self.held.borrow_mut().clear();
        self.keeping = false;
        self.after_create.clear();
        self.sync_guard(cx);
        let still_here = matches!(
            resolved_screen(&self.nav, cx),
            Some(Screen::IssueDraft { draft_id: id, .. }) if id == target.draft_id
        );
        if still_here {
            match consumed {
                Consumed::Created(issue_id) => {
                    crate::navigation::set_active_board(window, cx, target.board_id.clone());
                    crate::navigation::navigate_replace(
                        window,
                        cx,
                        Screen::IssueDetail { issue_id },
                    );
                }
                Consumed::Discarded => {
                    crate::toast::info(copy::DISCARDED_ELSEWHERE, window, cx);
                    if self.nav.read(cx).can_go_back() {
                        crate::navigation::go_back(window, cx);
                    } else {
                        crate::navigation::navigate(
                            window,
                            cx,
                            Screen::BoardIssues {
                                board_id: target.board_id.clone(),
                            },
                        );
                    }
                }
            }
        }
        purge_draft(&target.draft_id, window, cx);
        cx.notify();
    }

    /// The draft goes: the row is deleted and nothing is written again.
    /// Returns its id (`None` with no draft up).
    fn drop_draft(&mut self, cx: &mut gpui::Context<Self>) -> Option<String> {
        let draft_id = self.parts.as_ref()?.target.draft_id.clone();
        self.with_editor(cx, |editor, cx| editor.discard(cx));
        self.written.remove(&draft_id);
        self.active = false;
        self.held.borrow_mut().clear();
        self.keeping = false;
        self.sync_guard(cx);
        Some(draft_id)
    }

    // -- leaving (EXP-1212) -------------------------------------------------------

    /// A navigation was HELD (`navigation::leave_hold`): ask Discard · Save
    /// draft · Create issue about `draft_id` — ONE dialog for every move held
    /// while it is pending. Esc or the window's close dismisses: the page
    /// stays and nothing held is ever replayed.
    fn prompt_leave(&mut self, draft_id: String, window: &mut Window, cx: &mut gpui::Context<Self>) {
        // R2: nothing is asked mid-Create; nothing either for a page that is
        // gone or shows another draft by now.
        if !self.active || self.creating || !self.shows(&draft_id) {
            self.held.borrow_mut().clear();
            return;
        }
        if !self.held.borrow().holds_for(&draft_id) {
            return;
        }
        // EXP-1272: a reopened draft never asks: the held moves run the
        // dialog's Save draft at once (save, wait, then continue; a failed
        // save stays with its error and drops them).
        if self.exit_prompt(cx) == DraftPrompt::Keep {
            if !self.keeping {
                self.keep(draft_id, window, cx);
            }
            return;
        }
        // Another dialog of this window is up: it is raised instead, and the
        // held moves are DROPPED (stay) — nothing may replay behind a
        // question that was never asked.
        if crate::native_dialog::raise_existing_dialog(window, cx) {
            self.held.borrow_mut().clear();
            return;
        }
        let ask = self.held.borrow_mut().ask();
        let view = cx.entity().downgrade();
        let opener = window.window_handle();
        // Every answer runs in the OPENER, deferred: it fires inside the
        // alert window (and BEFORE that window's close, so a real answer is
        // never mistaken for a dismiss below).
        let answer = |choice: LeaveChoice| {
            let view = view.clone();
            let draft_id = draft_id.clone();
            move |_: &mut Window, cx: &mut App| {
                let view = view.clone();
                let draft_id = draft_id.clone();
                cx.defer(move |cx| {
                    let _ = opener.update(cx, |_, window, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.answer_leave(choice, &draft_id, ask, window, cx)
                        });
                    });
                });
                true
            }
        };
        let held = self.held.clone();
        // No title = Create issue shown disabled, Save draft takes Enter.
        let create_enabled = copy::leave_create_enabled(&self.title.read(cx).value());
        let spec = leave_alert_for(
            create_enabled,
            answer(LeaveChoice::Create),
            answer(LeaveChoice::Keep),
            answer(LeaveChoice::Discard),
        )
        .on_closed(move |_| held.borrow_mut().dismiss(ask));
        crate::native_dialog::open_alert(window, cx, spec);
    }

    fn answer_leave(
        &mut self,
        choice: LeaveChoice,
        draft_id: &str,
        ask: u64,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        // R6: only the open question, about the draft still up.
        if !self.held.borrow_mut().answer(draft_id, ask) {
            return;
        }
        if !self.active || !self.shows(draft_id) || self.creating {
            self.held.borrow_mut().clear();
            return;
        }
        match choice {
            // The page's Create, same validation; the moves follow only a
            // success. The dialog already shows Create disabled without a
            // title; not creatable NOW for any reason = stay and focus the
            // title, the page's own Create gate.
            LeaveChoice::Create => {
                if !self.can_create(cx) {
                    self.held.borrow_mut().clear();
                    if !copy::leave_create_enabled(&self.title.read(cx).value()) {
                        self.title.update(cx, |title, cx| title.focus(window, cx));
                    }
                    return;
                }
                let then = self.held.borrow_mut().take(draft_id);
                self.create(then, window, cx);
            }
            // R3: save, WAIT for it, then go; a failed save stays (its toast
            // is the page's normal save error) and drops the moves.
            LeaveChoice::Keep => self.keep(draft_id.to_string(), window, cx),
            // Delete, then go; no second question.
            LeaveChoice::Discard => {
                let then = self.held.borrow_mut().take(draft_id);
                let dropped = self.drop_draft(cx);
                for navigation in then {
                    navigation(window, cx);
                }
                if let Some(dropped) = dropped {
                    purge_draft(&dropped, window, cx);
                }
            }
        }
    }

    /// "Save draft" (R3): the save is awaited. Moves made meanwhile keep
    /// appending (the question stays pending, no second dialog); success
    /// replays them all, a failure — or the page going any other way — drops
    /// them.
    fn keep(&mut self, draft_id: String, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let snapshot = self.snapshot(cx).filter(|_| self.has_content(cx));
        let saving = snapshot
            .and_then(|snapshot| self.with_editor(cx, |editor, cx| editor.save_for_leave(snapshot, cx)));
        let Some(saving) = saving else {
            // Nothing to keep (the content went meanwhile): the leave's own
            // rule decides, then go.
            self.finish_keep(&draft_id, window, cx);
            return;
        };
        self.keeping = true;
        cx.spawn_in(window, async move |this, cx| {
            let saved = saving.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.keeping {
                    return; // the page went another way meanwhile
                }
                this.keeping = false;
                if saved {
                    this.finish_keep(&draft_id, window, cx);
                } else {
                    this.held.borrow_mut().clear();
                }
            });
        })
        .detach();
    }

    fn finish_keep(&mut self, draft_id: &str, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if !self.active || self.creating || !self.shows(draft_id) {
            self.held.borrow_mut().clear();
            return;
        }
        let then = self.held.borrow_mut().take(draft_id);
        // The save already landed: the leave's write is the identical
        // snapshot (skipped) unless the user typed on meanwhile.
        self.leave(cx);
        for navigation in then {
            navigation(window, cx);
        }
    }

    // -- render -----------------------------------------------------------------

    /// The bar's right cluster: Create alone (EXP-1247: no `×`; discarding is
    /// the leave question's answer, Back the way off).
    fn cluster(&self, cx: &mut gpui::Context<Self>) -> Vec<AnyElement> {
        let enabled = self.can_create(cx);
        let create = Button::new("draft-create")
            .primary()
            .web_sm()
            .label(self.create_label(cx))
            .disabled(!enabled)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.create(Vec::new(), window, cx)
            }));
        vec![create.into_any_element()]
    }

    /// #EXP-2249: the submit names the board ("Create FEED issue").
    fn create_label(&self, cx: &App) -> SharedString {
        self.target_board(cx)
            .and_then(|board| board.prefix)
            .map_or(SharedString::from(copy::CREATE), |prefix| crate::scope_pill::submit_label(&prefix).into())
    }

    fn target_board(&self, cx: &App) -> Option<domain::rows::Board> {
        let parts = self.parts.as_ref()?;
        Store::global(cx).collections().boards.read(cx).get(&parts.target.board_id).cloned()
    }

    /// #EXP-2668 (scope-picker.json `chip`): the FIRST property chip, THE
    /// scope pill (#EXP-2249) as a chip: the board's glyph in its colour and
    /// `scopeChipLabel`, opening THE genUI Select (teamBoard, the reason as
    /// the picked row's description, the cue flash, ⌘⇧E). The next
    /// identifier trails it, muted. A chat's new issue keeps to the chat's team.
    fn board_chip(&self, parts: &DraftParts, cx: &mut gpui::Context<Self>) -> Vec<AnyElement> {
        let board = self.target_board(cx);
        let next = board.as_ref().map(|board| crate::scope_pill::next_identifier(board, cx));
        let view = cx.entity().downgrade();
        let value = domain::scope_picker::ScopeValue {
            team_id: board.as_ref().map(|board| board.team_id.clone()),
            board_id: board.as_ref().map(|board| board.id.clone()),
            team_ids: None,
        };
        let only = parts.target.chat_id.as_ref().and(board.as_ref()).map(|board| board.team_id.clone());
        let label = domain::scope_picker::scope_chip_label(&domain::scope_picker::ScopeChipInput {
            world: crate::scope_pill::world(only.as_deref(), cx),
            value: value.clone(),
        });
        let pill = crate::scope_pill::ScopePill {
            id: "draft".into(),
            surface: crate::scope_pill::Surface::Issue,
            value,
            resolved: parts.scope.clone(),
            only,
            disabled: self.creating,
            flash: parts.scope_flash,
            host: Some(self.focus_handle.clone()),
            subtle: false,
            on_pick: Rc::new(move |board_id, window, cx| {
                let draft_id = view.update(cx, |this, cx| this.pick_board(board_id.clone(), cx)).ok().flatten();
                // The screen follows the pick, so `active_board_id` does.
                if let Some(draft_id) = draft_id {
                    crate::navigation::set_draft_board(window, cx, &draft_id, &board_id);
                }
            }),
        };
        let disabled = self.creating;
        let trigger: crate::scope_pill::ChipTrigger = Box::new(move |flashing, _window, cx| {
            let icon = match &board {
                Some(board) => {
                    let tint = board.color.as_deref().and_then(crate::issue_header::parse_hex_color);
                    let icon = crate::icons::board_icon(board);
                    match (flashing, tint) {
                        (false, Some(tint)) => icon.text_color(tint),
                        _ => icon,
                    }
                }
                None => Icon::from(crate::icons::ExpIcon::SquareKanban),
            };
            let button = match flashing {
                // #EXP-2273: a cue moved the pick: the chip wears the accent.
                true => crate::surface::glass_pill_button_primary(TEST_ID_BOARD_CHIP, crate::surface::PillSize::Sm).accessibility_label(label.clone()),
                false => crate::pickers::chip_button(TEST_ID_BOARD_CHIP, cx).accessibility_label(label.clone()),
            };
            button
                .disabled(disabled)
                .icon(icon.xsmall())
                .child(crate::pickers::chip_label(label, false, cx))
                .into_any_element()
        });
        let chip = pill.chip(trigger);
        let mut out = vec![chip];
        out.extend(next.map(|next| {
            div()
                .flex_shrink_0()
                .text_xs()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(cx.theme().muted_foreground)
                .child(SharedString::from(next))
                .into_any_element()
        }));
        out
    }

    /// The scope pill's pick (final for this draft); the draft it moved.
    fn pick_board(&mut self, board_id: String, cx: &mut gpui::Context<Self>) -> Option<String> {
        let parts = self.parts.as_mut()?;
        parts.scope = None;
        parts.scope_opened = None;
        self.move_board(board_id, cx)
    }

    /// #EXP-2273 (`scopeFollow`): the cues in the title and the description
    /// are read again on every change, until the viewer picks by hand.
    fn follow_scope(&mut self, cx: &mut gpui::Context<Self>) {
        if !self.active || self.creating {
            return;
        }
        let Some(parts) = self.parts.as_ref() else { return };
        let (Some((opened, open)), Some(held)) = (parts.scope_opened.clone(), parts.scope.clone()) else { return };
        let text = format!("{}\n{}", self.title.read(cx).value(), parts.description.read(cx).markdown(cx));
        let cues = crate::scope_pill::text_cues(&text);
        if cues == parts.scope_cues {
            return;
        }
        let fresh = match cues == Default::default() {
            true => opened.clone(),
            false => crate::scope_pill::resolve(crate::scope_pill::Surface::Issue, &crate::scope_pill::Open { cues: cues.clone(), ..open }, cx),
        };
        let (next, flash) = domain::scope_picker::scope_follow(&opened, &held, &fresh, false);
        let board_id = next.board_id.clone();
        let Some(parts) = self.parts.as_mut() else { return };
        parts.scope_cues = cues;
        parts.scope_flash += u32::from(flash);
        parts.scope = Some(next);
        let Some(board_id) = board_id.filter(|id| *id != parts.target.board_id) else {
            cx.notify();
            return;
        };
        let draft_id = self.move_board(board_id.clone(), cx);
        // The screen follows, so `active_board_id` does.
        if let Some(draft_id) = draft_id {
            let nav = self.nav.clone();
            cx.defer(move |cx| crate::navigation::retarget_draft_board(&nav, &draft_id, &board_id, cx));
        }
    }

    /// The draft files onto `board_id` from now on; its id.
    fn move_board(&mut self, board_id: String, cx: &mut gpui::Context<Self>) -> Option<String> {
        let parts = self.parts.as_mut()?;
        let first = parts.target.board_id.is_empty();
        parts.target.board_id = board_id.clone();
        let draft_id = parts.target.draft_id.clone();
        // #EXP-2125: a board of another team moves the draft there, in place.
        let team_id = Store::global(cx).collections().boards.read(cx).get(&board_id).map(|board| board.team_id.clone());
        if let Some(team_id) = team_id.filter(|team_id| *team_id != parts.target.team_id) {
            parts.target.team_id = team_id.clone();
            let (description, props) = (parts.description.clone(), parts.props.clone());
            description.update(cx, |description, cx| description.set_team(team_id.clone(), cx));
            props.update(cx, |props, cx| props.move_team(team_id, cx));
        }
        self.save_now(cx);
        if first {
            // What was pasted before there was a board goes up now.
            self.on_description_change(cx);
        }
        cx.notify();
        Some(draft_id)
    }

    /// The property tray: the [`IssueDraft`] chips.
    fn tray(&self, parts: &DraftParts, cx: &mut gpui::Context<Self>) -> AnyElement {
        // #EXP-2668: the board chip (and its next identifier) leads the row.
        let mut chips = self.board_chip(parts, cx);
        chips.extend(parts.props.update(cx, |props, cx| props.chips("draft", cx)));
        // EXP-1284: the chat this issue files into, "In <chat>".
        if let Some(chat_id) = parts.target.chat_id.as_deref() {
            chips.push(crate::session_chat::draft_chat_chip(chat_id, cx));
        }
        crate::work_header::property_tray(chips, Vec::new())
    }

    /// The description slot (the detail's insets and textarea floor).
    fn description_slot(&self, parts: &DraftParts) -> AnyElement {
        div()
            .px(px(WORK_GUTTER - WYSIWYG_BLOCK_PADDING_X))
            .min_h(px(96.))
            .flex()
            .flex_col()
            .cursor(gpui::CursorStyle::IBeam)
            .child(parts.description.clone())
            .into_any_element()
    }

    /// The draft's Files: uploaded attachments (Open / Save as / Delete) and
    /// the picks still going up, under the detail's "Files" header with its
    /// paperclip. Nothing to list → nothing rendered (the editor's own
    /// paperclip attaches).
    fn files_section(&self, parts: &DraftParts, cx: &mut gpui::Context<Self>) -> AnyElement {
        let editor = parts.editor.read(cx);
        let files = editor.files().to_vec();
        let pending = editor.pending().to_vec();
        if files.is_empty() && pending.is_empty() {
            return gpui::Empty.into_any_element();
        }
        let team_id = parts.target.team_id.clone();
        let attach = crate::controls::ghost_icon_button(
            "draft-files-attach",
            Icon::from(registry::UI_ATTACH),
            cx,
        )
        .tooltip("Attach file")
        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.pick_files(window, cx)));
        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(cx.theme().muted_foreground)
                    .child("Files"),
            )
            // EXP-1191: the paperclip GLYPH ends on the content edge.
            .child(
                div()
                    .mr(px(-crate::work_header::GHOST_ICON_HANG))
                    .child(attach),
            );
        let mut section = v_flex()
            .w_full()
            .px(px(WORK_GUTTER))
            .pt_2()
            .gap_1()
            .child(header);
        for file in files {
            let preview = crate::issue_files::is_markdown_attachment(
                file.content_type.as_deref(),
                Some(file.filename.as_str()),
            )
            .then(|| crate::attachment_markdown_preview::MarkdownPreviewTarget {
                attachment_id: file.id.clone(),
                filename: file.filename.clone(),
                size_bytes: file.size_bytes,
                team_id: Some(team_id.clone()),
            });
            let open_view = cx.entity().downgrade();
            let delete_editor = parts.editor.downgrade();
            let (open_id, open_label) = (file.id.clone(), file.filename.clone());
            let delete_id = file.id.clone();
            section = section.child(crate::issue_files::file_row(
                crate::issue_files::FileRow {
                    id: file.id.clone(),
                    label: file.filename.clone(),
                    content_type: file.content_type.clone(),
                    size_bytes: file.size_bytes,
                    busy: self.busy_files.contains(&file.id),
                    preview,
                },
                move |window, cx| {
                    let _ = open_view.update(cx, |this, cx| {
                        this.open_file(open_id.clone(), open_label.clone(), window, cx);
                    });
                },
                // An unfiled draft's file goes without a confirm (it was
                // the dialog's chip ✕ before).
                move |_window, cx| {
                    let _ = delete_editor
                        .update(cx, |editor, cx| editor.remove_file(delete_id.clone(), cx));
                },
                cx,
            ));
        }
        for file in pending {
            let row = if file.failed {
                let editor = parts.editor.downgrade();
                crate::issue_files::failed_file_row(file.key, file.filename, move |_, cx| {
                    let _ = editor.update(cx, |editor, cx| editor.remove_failed(file.key, cx));
                }, cx)
            } else {
                crate::issue_files::pending_file_row(file.filename, cx)
            };
            section = section.child(row);
        }
        section.into_any_element()
    }
}

/// Drop every history entry for `draft_id` — a filed or discarded draft must
/// not be re-enterable through Back or Forward.
fn purge_draft(draft_id: &str, window: &Window, cx: &mut App) {
    let draft_id = draft_id.to_string();
    crate::navigation::purge_from_history(window, cx, move |screen| {
        matches!(screen, Screen::IssueDraft { draft_id: id, .. } if *id == draft_id)
    });
}

impl Focusable for IssueDraftView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for IssueDraftView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "IssueDraftView").entered();
        let base = v_flex()
            .size_full()
            .track_focus(&self.focus_handle)
            // Cmd+Enter = Create, from the title, the description or a chip.
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let keystroke = &event.keystroke;
                if keystroke.key == "enter" && keystroke.modifiers.secondary(cx) {
                    cx.stop_propagation();
                    this.create(Vec::new(), window, cx);
                }
            }));
        if self.parts.is_none() {
            // The board has not synced yet (a cold start onto the page).
            return base
                .child(v_flex().p_4().child(crate::feedback::skeleton_rows(
                    "issue-draft-skeleton",
                    crate::feedback::SKELETON_ROWS,
                    crate::settings::SETTINGS_ROW_H,
                    cx,
                )))
                .into_any_element();
        }
        // Web `autoFocus` on the title, once per open.
        if !self.focused_once {
            self.focused_once = true;
            self.title.update(cx, |title, cx| title.focus(window, cx));
        }
        let Some(parts) = self.parts.as_ref() else {
            return base.into_any_element();
        };
        let description = parts.description.clone();
        let tray = self.tray(parts, cx);
        let slot = self.description_slot(parts);
        let files = self.files_section(parts, cx);

        let typed = self.title.read(cx).value().trim().to_string();
        let collapsed =
            crate::work_header::title_collapsed(&self.body_scroll, &self.title_bottom);
        let compact = collapsed.then(|| {
            crate::work_header::collapsed_title(
                Some(SharedString::from(copy::HEADER)),
                if typed.is_empty() {
                    SharedString::from(copy::UNTITLED)
                } else {
                    SharedString::from(typed)
                },
                Some(gpui::ElementId::from("draft-collapsed-title")),
                cx,
            )
        });
        let right = self.cluster(cx);
        let title_row = crate::work_header::title_input_row(&self.title, false, {
            let description = description.clone();
            move |window, cx| {
                description.update(cx, |description, cx| description.focus(window, cx));
                true
            }
        })
        .into_any_element();
        let pinned = crate::work_header::tray_pinned(&self.body_scroll, &self.tray_top);
        let (header, rows) = crate::work_header::scrolling_title_rows(
            crate::work_header::TitleChrome {
                body_scroll: &self.body_scroll,
                title_bottom: &self.title_bottom,
                tray_top: &self.tray_top,
                tray_h: &self.tray_h,
                cluster_w: &self.cluster_w,
                entity_id: cx.entity_id(),
            },
            collapsed,
            vec![title_row],
            tray,
            Vec::new(),
            compact,
            right,
            pinned,
        );
        let column = v_flex()
            .child(rows)
            // The detail's breathing room under the tray.
            .child(div().flex_shrink_0().h(px(20.)))
            .child(slot)
            .child(files);
        let center = div()
            .id("issue-draft-scroll")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.body_scroll)
            .child(
                v_flex()
                    .w_full()
                    .pb_6()
                    .child(centered_column(column))
                    // #EXP-1872: the files section scrolls clear of the Assistant FAB.
                    .child(crate::assistant_fab::page_end(window, cx)),
            );
        base.child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                .child(center)
                .child(crate::surface::edge_fade_bottom())
                .child(header),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EXP-1212: the leave question's default answer is Create issue; without
    /// a title it is shown disabled and Save draft takes Enter.
    #[test]
    fn leave_question_disables_create_without_a_title_and_moves_enter_to_keep() {
        let with_title = leave_alert_for(true, |_, _| true, |_, _| true, |_, _| true);
        assert!(!with_title.is_ok_disabled());
        assert_eq!(with_title.enter_answer(), AlertEnter::Ok);

        let no_title = leave_alert_for(false, |_, _| true, |_, _| true, |_, _| true);
        assert!(no_title.is_ok_disabled());
        assert_eq!(no_title.enter_answer(), AlertEnter::Secondary);

        // The styleguide specimen is the titled form.
        let specimen = leave_alert(|_, _| true, |_, _| true, |_, _| true);
        assert!(!specimen.is_ok_disabled());
        assert_eq!(specimen.enter_answer(), AlertEnter::Ok);
    }

    fn seed<T: sync::ShapeRow + serde::de::DeserializeOwned>(collection: &Entity<sync::Collection<T>>, rows: serde_json::Value, cx: &mut App) {
        collection.update(cx, |c, cx| {
            for row in rows.as_array().unwrap() {
                let row: T = serde_json::from_value(row.clone()).unwrap();
                c.seed(row.key(), row);
            }
            cx.notify();
        });
    }

    /// #EXP-2125 (issue-draft.json `picks`): a board of ANOTHER team keeps
    /// the draft (id, title, description, priority, due date), drops what
    /// belongs to the old team (status, labels, assignee), and the upsert
    /// names the new team; a board of the same team moves the board alone.
    #[gpui::test]
    fn another_teams_board_moves_the_draft_there(cx: &mut gpui::TestAppContext) {
        use serde_json::json;
        const DRAFT: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
        let dir = crate::test_home::tempdir().unwrap();
        std::fs::write(
            dir.path().join("accounts.json"),
            // A closed port: a write fails at once and never leaves the machine.
            json!({"accounts": [{"id": "acc", "instanceUrl": "http://127.0.0.1:9", "userId": "u1", "email": "me@example.test", "name": "Me"}]}).to_string(),
        )
        .unwrap();
        let db = dir.path().join("local.sqlite");
        let (_changes, rx) = flume::unbounded::<(String, Vec<String>)>();
        let data = dir.path().to_path_buf();
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            crate::init(cx);
            cx.set_global(crate::AuthContext { auth: api::AuthStore::load(data.clone()), client: std::sync::Arc::new(api::AuthClient::new()), data_dir: data });
            let store = Store::open(cx, None, None);
            cx.set_global(store);
            Store::global(cx).clone().connect_local("acc", &db, rx, cx).unwrap();
            let c = Store::global(cx).collections().clone();
            seed(&c.teams, json!([{"id": "t1", "name": "One", "slug": "one"}, {"id": "t2", "name": "Two", "slug": "two"}]), cx);
            seed(&c.boards, json!([
                {"id": "b1", "team_id": "t1", "name": "App", "slug": "app", "prefix": "APP", "sort_order": 1},
                {"id": "b1b", "team_id": "t1", "name": "Site", "slug": "site", "prefix": "SITE", "sort_order": 2},
                {"id": "b2", "team_id": "t2", "name": "Ops", "slug": "ops", "prefix": "OPS", "sort_order": 1},
            ]), cx);
            seed(&c.users, json!([{"id": "u1", "name": "Me"}, {"id": "u2", "name": "Other"}]), cx);
            seed(&c.team_members, json!([
                {"id": "m1", "team_id": "t1", "user_id": "u1"}, {"id": "m2", "team_id": "t1", "user_id": "u2"},
                {"id": "m3", "team_id": "t2", "user_id": "u1"}, {"id": "m4", "team_id": "t2", "user_id": "u2"},
            ]), cx);
            seed(&c.issue_statuses, json!([
                {"id": "s1-todo", "team_id": "t1", "category": "unstarted", "name": "Next", "sort_order": 2},
                {"id": "s2-backlog", "team_id": "t2", "category": "backlog", "name": "Backlog", "sort_order": 1, "builtin_key": "backlog"},
            ]), cx);
            seed(&c.labels, json!([{"id": "l1", "team_id": "t1", "name": "Bug"}]), cx);
            seed(&c.issue_drafts, json!([{
                "id": DRAFT, "user_id": "u1", "team_id": "t1", "board_id": "b1", "title": "Keep me", "description": "The body",
                "status_id": "s1-todo", "priority": "high", "assignee_id": "u2", "label_ids": ["l1"], "due_date": "2026-12-01",
            }]), cx);
        });
        cx.run_until_parked();
        let slot = Rc::new(RefCell::new(None));
        let (_root, vcx) = cx.add_window_view({
            let slot = slot.clone();
            move |window, cx| {
                let view = cx.new(|cx| IssueDraftView::new(window, cx));
                *slot.borrow_mut() = Some(view.clone());
                gpui_component::Root::new(view, window, cx)
            }
        });
        let view = slot.borrow().clone().expect("the view was built");
        vcx.update(|window, cx| view.update(cx, |view, cx| view.set_draft(DRAFT.into(), "b1".into(), None, window, cx)));
        vcx.run_until_parked();
        let before = view.read_with(vcx, |view, cx| view.snapshot(cx).expect("the draft is up"));
        assert_eq!((before.team_id.as_str(), before.status_id.as_deref(), before.assignee_id.as_deref()), ("t1", Some("s1-todo"), Some("u2")));
        assert_eq!(before.label_ids, ["l1"]);

        // The same team's other board: the board alone.
        let pick = |board: &str, vcx: &mut gpui::VisualTestContext| {
            let sent = vcx.update(|_, cx| {
                assert_eq!(view.update(cx, |view, cx| view.pick_board(board.into(), cx)).as_deref(), Some(DRAFT));
                view.read(cx).parts.as_ref().unwrap().editor.read(cx).sent_for_test().expect("an upsert went out").to_input()
            });
            vcx.run_until_parked();
            sent
        };
        let same = pick("b1b", vcx);
        assert_eq!((same.team_id.as_str(), same.board_id.as_str()), ("t1", "b1b"));
        assert_eq!((same.status_id.as_deref(), same.assignee_id.as_deref()), (Some("s1-todo"), Some("u2")));
        assert_eq!(same.label_ids, ["l1"]);

        // Another team's: the draft moves there, in place.
        let moved = pick("b2", vcx);
        assert_eq!((moved.id.as_str(), moved.team_id.as_str(), moved.board_id.as_str()), (DRAFT, "t2", "b2"));
        assert_eq!((moved.title.as_str(), moved.description.trim()), ("Keep me", "The body"));
        assert_eq!((moved.priority, moved.due_date.as_deref()), (Some(domain::IssuePriority::High), Some("2026-12-01")));
        assert_eq!((moved.status_id.as_deref(), moved.assignee_id.as_deref(), moved.assignee_agent_id.as_deref()), (Some("s2-backlog"), None, None));
        assert_eq!(moved.label_ids, Vec::<String>::new());
        // What the page shows is what went out.
        let after = view.read_with(vcx, |view, cx| view.snapshot(cx).expect("the draft stays up"));
        assert_eq!((after.id.as_str(), after.team_id.as_str(), after.title.as_str()), (DRAFT, "t2", "Keep me"));
        view.read_with(vcx, |view, cx| assert_eq!(view.parts.as_ref().unwrap().props.read(cx).team_id, "t2"));
    }
}
