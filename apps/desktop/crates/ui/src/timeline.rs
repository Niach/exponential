//! The issue-detail activity timeline (masterplan-v3 §4.2; web parity target:
//! `apps/web/src/components/issue-timeline.tsx` + `comment-rows/event.tsx`).
//!
//! `issue_events` and `comments` are **interleaved and sorted by
//! `created_at`** — one merged list under an "Activity (N)" header, followed
//! by the comment composer. Event rows use the web `EventRow` phrasing
//! verbatim ("changed status to …", "assigned …", "added label …", "opened a
//! pull request", …); unknown event types render nothing (web returns null —
//! forward-compat with new server event types). Comment rows carry inline
//! Edit + Delete gated to author-or-admin (§4.2), via
//! [`crate::comments::comment_row`].
//!
//! EXP-900/EXP-468: the event rows are FOLDED at read time by the shared
//! [`domain::activity_fold`] rule — a run of same-issue, same-field,
//! same-actor changes inside the window collapses to its net effect, and a
//! net of "nothing changed" vanishes. Nothing is deleted server-side: the
//! header's "Show all" / "Show less" toggle renders the raw rows again. The
//! toggle copy is byte-identical on all four clients (web
//! `issue-timeline.tsx`, iOS `IssueTimelineView`, Android `IssueTimeline`) —
//! change it here and you change it there.
//!
//! Mutations (`comments.create` / `comments.update` / `comments.delete`) are
//! §4.1 un-gated: fire on a background thread, let the Electric echo
//! re-render. The composer keeps its draft until the mutation SUCCEEDS
//! (EXP-554 — an optimistic clear would eat the draft when an attachment
//! upload fails halfway; the web keeps the draft on failure too), and then
//! clears only what went out (EXP-1543, `composer-send.json`).

use std::collections::{HashMap, HashSet};

use domain::composer_send::{ComposerContent, SendOutcome};
use std::path::PathBuf;

use crate::lazy_rows::{lazy_rows, LazyRow, LazyRowsState};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    div, px, AnyElement, App, AppContext as _, Entity, Focusable as _, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement as _, Styled,
    Subscription, Window,
};
use crate::composer_drafts::DraftField;
use domain::composer_draft::{Kind as DraftKind, Target};
use gpui_component::{
    h_flex,
    input::{InputEvent, TextareaState},
    v_flex, ActiveTheme as _, Icon, Sizable as _,
};
use sync::Store;

use domain::activity_fold::{fold_activity, ActivityBarrier};
use domain::agent_settings::{AgentActorRow, IssueActor};
use domain::rows::{Comment, IssueEvent, Label, Board, User};

use crate::comment_attachments::{self, MAX_COMMENT_ATTACHMENTS};
use crate::comments::{self, CommentCardProps, CommentRowProps, ReplyComposerProps};
use crate::icons::{registry, ExpIcon};
use crate::markdown::{store_completion_source, ImageCache};
use crate::mention_input::MentionInput;
use crate::queries;

/// One merged timeline entry (web `TimelineItem`).
enum TimelineItem {
    Comment(Comment),
    Event(IssueEvent),
}

impl TimelineItem {
    fn at(&self) -> i64 {
        let created = match self {
            TimelineItem::Comment(comment) => comment.created_at.as_deref(),
            TimelineItem::Event(event) => event.created_at.as_deref(),
        };
        created.and_then(comments::parse_epoch).unwrap_or(0)
    }
}

/// The merged list plus what the EXP-900 fold hid, so the header knows
/// whether to offer "Show all".
#[derive(Default)]
struct MergedTimeline {
    items: Vec<TimelineItem>,
    /// Event rows BEFORE the fold (`created` rows already excluded — they
    /// never render). Equal to the rendered event count = nothing folded.
    raw_events: usize,
}

// ---------------------------------------------------------------------------
// The rail (EXP-698 round 5)
// ---------------------------------------------------------------------------

/// Width of the marker gutter — the iOS/Android `TimelineRow` geometry, now
/// shared by web and the IDE.
const TIMELINE_GUTTER: f32 = 28.;
/// Where a marker's centre sits inside the gutter, horizontally AND
/// vertically: the rail runs through this point.
const TIMELINE_MARKER_CENTER: f32 = TIMELINE_GUTTER / 2.;
/// The break the rail leaves around a marker.
const TIMELINE_RAIL_GAP: f32 = 6.;
/// A row is at least this tall so the rail segments have somewhere to paint
/// (a one-line event row is otherwise shorter than its own marker band).
const TIMELINE_ROW_MIN_H: f32 = 32.;

/// EXP-698 round 5 — ONE activity row: a 28px gutter carrying the row's
/// marker (dot / event glyph / comment avatar) with a 1px `STROKE_CARD` rail
/// running through it, and the row's content beside it. The mobile
/// `TimelineRow` (`CommentRepliesView.swift`, Android's issue comments) is the
/// reference; web gained the same component in `comment-rows/timeline-row.tsx`.
///
/// `line_above` is false on the first RENDERED row, `line_below` on the last,
/// so the rail starts and stops with the feed instead of dangling. The gutter
/// `self_stretch()`es to the row's full height even though the row aligns its
/// children to the TOP — that stretch is what gives the lower segment its
/// extent.
///
/// `marker_top` insets the marker band from the row's top, which is what buys
/// the break ABOVE a marker as tall as the gutter: a 24px avatar centred in a
/// 28px band leaves 2px, so the incoming rail would touch it. Comment rows
/// pass 4 (and pad their content to match, keeping the header level with the
/// avatar); a 14px event glyph or a 6px dot needs none and passes 0.
pub(crate) fn timeline_row(
    marker: gpui::AnyElement,
    marker_size: f32,
    marker_top: f32,
    line_above: bool,
    line_below: bool,
    content: gpui::AnyElement,
) -> gpui::Div {
    let rail = theme::tokens::glass::STROKE_CARD.to_hsla();
    let half = marker_size / 2.;
    let center = marker_top + TIMELINE_MARKER_CENTER;
    let above_len = center - half - TIMELINE_RAIL_GAP;
    let below_top = center + half + TIMELINE_RAIL_GAP;
    // Half-pixel offset: a 1px bar centred on a 28px gutter.
    let rail_left = px(TIMELINE_MARKER_CENTER - 0.5);
    h_flex()
        .w_full()
        .gap_2()
        .items_start()
        .min_h(px(TIMELINE_ROW_MIN_H))
        .child(
            div()
                .relative()
                .flex_shrink_0()
                .self_stretch()
                .w(px(TIMELINE_GUTTER))
                .when(line_above && above_len > 0., |gutter| {
                    gutter.child(
                        div()
                            .absolute()
                            .left(rail_left)
                            .top_0()
                            .w_px()
                            .h(px(above_len))
                            .bg(rail),
                    )
                })
                .when(line_below, |gutter| {
                    gutter.child(
                        div()
                            .absolute()
                            .left(rail_left)
                            .top(px(below_top))
                            .bottom_0()
                            .w_px()
                            .bg(rail),
                    )
                })
                .child(
                    // The marker band: whatever the caller hands in is centred
                    // on the rail, so one geometry serves a 6px dot, a 14px
                    // glyph and a 24px avatar.
                    div()
                        .absolute()
                        .top(px(marker_top))
                        .left_0()
                        .w(px(TIMELINE_GUTTER))
                        .h(px(TIMELINE_GUTTER))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(marker),
                ),
        )
        .child(div().flex_1().min_w_0().child(content))
}

/// The comment being edited (web `editingCommentId` + the draft field).
struct EditState {
    comment_id: String,
    input: Entity<TextareaState>,
    /// The §4.6 mention-capable wrapper around `input` (rendered in the row).
    mention: Entity<MentionInput>,
    saving: bool,
    /// EXP-554: already-linked attachments the user staged for removal. They
    /// vanish from the edit strip immediately and are dropped from the id set
    /// the save sends — the server hard-deletes the rows it no longer sees.
    removed_attachment_ids: HashSet<String>,
    /// Attachments picked during THIS edit, uploaded on save.
    pending: Vec<PendingCommentAttachment>,
}

/// EXP-741: the inline reply composer open under ONE top-level card (web
/// `replyingToId` + the composer it mounts). One at a time, like the edit
/// form; it dies with the issue switch and with a successful send.
/// EXP-894: an issue's unsent comment drafts, stashed per tab
/// ([`IssueTimeline::draft`] / [`IssueTimeline::restore_draft`]).
#[derive(Clone, Default)]
pub(crate) struct TimelineDraft {
    composer: String,
    pending: Vec<PendingCommentAttachment>,
    reply: Option<ReplyDraft>,
}

#[derive(Clone)]
struct ReplyDraft {
    parent_id: String,
    text: String,
    pending: Vec<PendingCommentAttachment>,
}

impl TimelineDraft {
    /// Nothing typed or picked anywhere. An OPEN reply composer counts as
    /// state even while empty — it was opened on purpose.
    pub(crate) fn is_empty(&self) -> bool {
        self.composer.trim().is_empty() && self.pending.is_empty() && self.reply.is_none()
    }
}

struct ReplyState {
    parent_id: String,
    input: Entity<TextareaState>,
    /// The §4.6 mention-capable wrapper around `input`.
    mention: Entity<MentionInput>,
    submitting: bool,
    /// Files picked for the reply, uploaded on send (EXP-554 rules).
    pending: Vec<PendingCommentAttachment>,
    /// #FEED-219: the reply's synced draft (`reply:<topCommentId>`).
    draft: DraftField,
    /// Cmd/Ctrl+Enter submits, like the bottom composer.
    _subscription: Subscription,
}

/// One file picked for a comment, from the pick until its upload lands
/// (EXP-554). Modeled on `issue_detail.rs::PendingFileUpload`, with the
/// classification and the path kept so the upload can happen on SEND (never
/// on pick — an abandoned composer must not leave orphan rows).
#[derive(Clone)]
pub(crate) struct PendingCommentAttachment {
    /// Process-local row key (element ids + the stamp-back lookup).
    pub(crate) key: u64,
    pub(crate) path: PathBuf,
    pub(crate) filename: String,
    /// What `read_any_file` WILL send (derived from the extension).
    pub(crate) content_type: String,
    /// One of the five inline-image types → embeds in the description
    /// instead of landing in the Files rail.
    pub(crate) is_image: bool,
    /// Set once the upload answered — a retry after a mid-batch failure
    /// never re-uploads it.
    pub(crate) uploaded_id: Option<String>,
    /// Last failure for this item (rendered on its chip).
    pub(crate) error: Option<SharedString>,
}

/// Which composer a pending list belongs to — the create composer at the
/// bottom of the timeline, the inline editor of the comment being edited, or
/// the reply composer under a top-level card (EXP-741).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PendingScope {
    Composer,
    Edit,
    Reply,
}

impl PendingScope {
    /// Element-id namespace (the strips can be on screen at once).
    pub(crate) fn id_prefix(self) -> &'static str {
        match self {
            PendingScope::Composer => "composer",
            PendingScope::Edit => "edit",
            PendingScope::Reply => "reply",
        }
    }
}

pub struct IssueTimeline {
    issue_id: Option<String>,
    /// The composer's scoping team (drives autocomplete + pill
    /// resolution); re-resolved as the issue/board chain syncs.
    team_id: Option<String>,
    composer: Entity<TextareaState>,
    /// Mention-capable wrapper around the composer (§4.2: "the lightweight
    /// `@`-autocomplete textarea from §4.6, not the heavy block editor").
    composer_mention: Entity<MentionInput>,
    /// #FEED-219: the bottom composer's synced draft (`comment:<issueId>`).
    composer_draft: DraftField,
    /// Attachment bytes for images referenced in comment bodies (auth-gated
    /// fetch through the account transport).
    images: Entity<ImageCache>,
    submitting: bool,
    /// #LOGS-6: how much of the activity column the last frame laid out.
    lazy_rows: LazyRowsState,
    editing: Option<EditState>,
    /// EXP-741: the open reply composer, if any.
    reply: Option<ReplyState>,
    /// EXP-551: the emoji picker every composer shares, plus which of them
    /// currently has it open (`None` = closed). One picker is enough — only
    /// one popover can be up at a time.
    emoji_picker: Entity<crate::emoji_picker::EmojiPicker>,
    emoji_open: Option<PendingScope>,
    /// EXP-468: "Show all" — the activity fold (EXP-900) off, every raw
    /// `issue_events` row rendered. Per-issue local state, like the draft.
    show_all_activity: bool,
    /// EXP-554: files picked for the NEXT comment, uploaded on send.
    pending_attachments: Vec<PendingCommentAttachment>,
    next_pending_key: u64,
    /// SLOP-4: the issue's widget reporter (`widgets.submissionForIssue`,
    /// pushed in by the detail view once its fetch lands; `None` for a
    /// non-widget issue or while loading). Names `source = reporter` cards
    /// and, with an email, offers the "Reply to reporter" pill.
    reporter: Option<ReporterContact>,
    /// SLOP-4: the "Reply to reporter" pill — OFF by default, per composer
    /// (the bottom one only; replies under a card are team-only), reset on
    /// every issue switch. ON = the send carries `audience: reporter`.
    reply_to_reporter: bool,
    /// EXP-1241: the issue detail's body scroll, so a focused comment (the
    /// run chat's comment card) can scroll itself into view.
    scroll: Option<gpui::ScrollHandle>,
    _subscriptions: Vec<Subscription>,
}

/// SLOP-4: what the timeline knows about the issue's widget reporter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReporterContact {
    /// The submission's `reporterName`, else the contract's anonymous name.
    pub name: String,
    /// Whether the submission carries a `reporterEmail` — the gate for the
    /// "Reply to reporter" pill (nothing to email otherwise).
    pub has_email: bool,
    /// #EXP-1754: the avatar's hue key — the submission's `reporterName`,
    /// else its `reporterEmail` (`user_avatar::avatar_hue_key`); `None` =
    /// anonymous, the muted disc.
    pub avatar_key: Option<String>,
}

/// The bottom composer's placeholder while the pill is OFF (and on every
/// reply composer).
const COMPOSER_PLACEHOLDER: &str = "Leave a reply…";

impl IssueTimeline {
    pub fn new(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .placeholder(COMPOSER_PLACEHOLDER)
        });
        let composer_mention = cx.new(|cx| {
            let mut mention = MentionInput::new(composer.clone(), cx);
            // EXP-568: the composer card draws the border and fill.
            mention.set_appearance(false);
            mention
        });
        let images = cx.new(|_| ImageCache::new(None));
        // EXP-551: the picker hands the glyph back here so it lands in
        // whichever composer opened it.
        let emoji_host = cx.weak_entity();
        let emoji_picker = cx.new(|cx| {
            crate::emoji_picker::EmojiPicker::new(
                std::rc::Rc::new(
                    move |unicode: &str, window: &mut Window, cx: &mut gpui::App| {
                        let unicode = unicode.to_string();
                        emoji_host
                            .update(cx, |this, cx| this.insert_emoji(&unicode, window, cx))
                            .ok();
                    },
                ),
                window,
                cx,
            )
        });

        let mut subscriptions = Vec::new();
        // Cmd/Ctrl+Enter submits (web `onKeyDown` metaKey/ctrlKey gate).
        subscriptions.push(cx.subscribe_in(
            &composer,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { secondary: true, .. } => {
                    this.submit_comment(window, cx);
                }
                // Re-render so the Send button's disabled state tracks the
                // draft; #FEED-219: the edit is the person's, written synced.
                InputEvent::Change => {
                    let text = this.composer.read(cx).value().to_string();
                    this.composer_draft.edited(&text, cx);
                    cx.notify();
                }
                _ => {}
            },
        ));
        // §4.1 reactivity: exactly the collections this view reads.
        let collections = Store::global(cx).collections().clone();
        subscriptions.push(cx.observe(&collections.comments, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&collections.issue_events, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&collections.users, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&collections.labels, |_, _, cx| cx.notify()));
        // EXP-554: comment attachment strips read the `attachments`
        // collection — without this observer a just-posted (or remotely
        // added/removed) attachment would only appear on the next unrelated
        // re-render.
        subscriptions.push(cx.observe(&collections.attachments, |_, _, cx| cx.notify()));
        // The autocomplete scope depends on the issue → board → team
        // chain; re-resolve as those shapes land. Boards also notify —
        // board names in board_moved rows (EXP-57).
        subscriptions.push(cx.observe(&collections.issues, |this, _, cx| {
            this.refresh_scope(cx);
        }));
        subscriptions.push(cx.observe(&collections.boards, |this, _, cx| {
            this.refresh_scope(cx);
            cx.notify();
        }));
        // #FEED-219: an untouched composer follows its synced draft.
        subscriptions.push(cx.observe_in(&collections.composer_drafts, window, |this, _, window, cx| {
            this.follow_drafts(window, cx);
        }));
        // #FEED-219: the view goes away (its window closed): write what is pending.
        subscriptions.push(cx.on_release(|this, cx| {
            this.composer_draft.leave(cx);
            if let Some(reply) = this.reply.as_ref() {
                reply.draft.leave(cx);
            }
        }));

        Self {
            issue_id: None,
            team_id: None,
            composer,
            composer_mention,
            composer_draft: DraftField::default(),
            images,
            submitting: false,
            lazy_rows: Default::default(),
            editing: None,
            reply: None,
            emoji_picker,
            emoji_open: None,
            show_all_activity: false,
            pending_attachments: Vec::new(),
            next_pending_key: 0,
            reporter: None,
            reply_to_reporter: false,
            scroll: None,
            _subscriptions: subscriptions,
        }
    }

    /// EXP-1241: the scroll container the timeline sits in (the issue
    /// detail's body), which a focused comment scrolls into view.
    pub(crate) fn set_scroll_handle(&mut self, scroll: gpui::ScrollHandle) {
        self.scroll = Some(scroll);
    }

    /// SLOP-4: the detail view's `widgets.submissionForIssue` answer. A
    /// reporter without an email keeps the pill away (and switches it off if
    /// it was on); the name reaches the reporter cards either way.
    pub fn set_reporter(
        &mut self,
        reporter: Option<ReporterContact>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.reporter == reporter {
            return;
        }
        self.reporter = reporter;
        if !self.offers_reporter_reply() {
            self.reply_to_reporter = false;
        }
        self.sync_composer_placeholder(window, cx);
        cx.notify();
    }

    /// Whether the bottom composer shows the "Reply to reporter" pill: the
    /// issue's submission has a reporter email.
    fn offers_reporter_reply(&self) -> bool {
        self.reporter.as_ref().is_some_and(|reporter| reporter.has_email)
    }

    /// SLOP-4: flip the "Reply to reporter" pill (the bottom composer only).
    pub(crate) fn toggle_reply_to_reporter(
        &mut self,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if !self.offers_reporter_reply() {
            return;
        }
        self.reply_to_reporter = !self.reply_to_reporter;
        self.sync_composer_placeholder(window, cx);
        cx.notify();
    }

    /// EXP-1543 (`composer-send.json`): a comment landed. The composer it
    /// came from keeps what [`domain::composer_send::after_send`] leaves: the
    /// text clears only if it still equals `sent.text`, only the sent picks
    /// leave. The bottom composer's "Reply to reporter" pill goes back OFF
    /// (SLOP-4: per message, like iOS/Android, so a follow-up stays
    /// internal); a reply composer left empty closes. A composer that is gone
    /// or was swapped for another (an issue switch, a closed reply) is left
    /// alone.
    fn settle_sent(
        &mut self,
        scope: PendingScope,
        input: &Entity<TextareaState>,
        sent: &ComposerContent,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let live = match scope {
            PendingScope::Composer => self.composer == *input,
            PendingScope::Reply => self.reply.as_ref().is_some_and(|reply| reply.input == *input),
            PendingScope::Edit => false,
        };
        if !live {
            return;
        }
        let text = input.read(cx).value().to_string();
        let Some(pending) = self.pending_mut(scope) else {
            return;
        };
        let current = ComposerContent {
            text,
            attachments: pending.iter().map(|item| item.key.to_string()).collect(),
        };
        let after = domain::composer_send::after_send(SendOutcome::Sent, sent, &current);
        pending.retain(|item| after.attachments.contains(&item.key.to_string()));
        let emptied = after.text.is_empty() && pending.is_empty();
        if after.text != current.text {
            input.update(cx, |input, cx| input.set_value(after.text.clone(), window, cx));
        }
        // #FEED-219: the field the send leaves is written at once.
        match scope {
            PendingScope::Composer => self.composer_draft.write_now(&after.text, cx),
            PendingScope::Reply => {
                if let Some(reply) = self.reply.as_mut() {
                    reply.draft.write_now(&after.text, cx);
                }
            }
            PendingScope::Edit => {}
        }
        match scope {
            PendingScope::Composer => {
                self.reply_to_reporter = false;
                self.sync_composer_placeholder(window, cx);
            }
            PendingScope::Reply if emptied => self.reply = None,
            _ => {}
        }
    }

    /// The bottom composer's placeholder follows the pill: the contract's
    /// `placeholderOn` with the reporter's name while ON, the plain one
    /// otherwise.
    fn sync_composer_placeholder(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let placeholder = match self.reporter.as_ref() {
            Some(reporter) if self.reply_to_reporter => {
                domain::reporter_reply::placeholder_on(&reporter.name)
            }
            _ => COMPOSER_PLACEHOLDER.to_string(),
        };
        self.composer
            .update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
    }

    /// Point the timeline at another issue. Draft + edit state reset (they are
    /// per-issue local state, like the web component's).
    pub fn set_issue(
        &mut self,
        issue_id: Option<String>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.issue_id == issue_id {
            return;
        }
        // #FEED-219: the composers leaving write what is pending now; the
        // next issue's composer follows its own draft.
        if let Some(reply) = self.reply.as_ref() {
            reply.draft.leave(cx);
        }
        self.composer_draft.retarget(
            issue_id.clone().map(|id| Target::new(DraftKind::Comment, id)),
            None,
            cx,
        );
        self.issue_id = issue_id;
        self.team_id = None;
        self.editing = None;
        self.reply = None;
        self.submitting = false;
        // SLOP-4: the reporter is per issue (the detail view pushes the next
        // one in once its fetch lands), and the pill starts OFF.
        self.reporter = None;
        self.reply_to_reporter = false;
        self.sync_composer_placeholder(window, cx);
        // EXP-468: the fold comes back on for the next issue.
        self.show_all_activity = false;
        // Pending picks are per-issue local state, like the draft: an upload
        // that never happened must not follow the user to another issue.
        self.pending_attachments.clear();
        self.composer
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.refresh_scope(cx);
        crate::composer_drafts::apply_follow(&self.composer_draft, &self.composer, window, cx);
        cx.notify();
    }

    /// #FEED-219: the composer_drafts shape changed: drop echoed local
    /// copies, and an untouched composer shows its draft.
    fn follow_drafts(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.composer_draft.reconcile(cx);
        let mut changed =
            crate::composer_drafts::apply_follow(&self.composer_draft, &self.composer, window, cx);
        if let Some(reply) = self.reply.as_ref() {
            reply.draft.reconcile(cx);
            changed |= crate::composer_drafts::apply_follow(&reply.draft, &reply.input, window, cx);
        }
        if changed {
            cx.notify();
        }
    }

    /// EXP-894: the unsent drafts a tab switch would throw away (see
    /// `tab_state.rs`): the bottom composer's text and picks, and an open
    /// reply composer with its text and picks. Read BEFORE [`Self::set_issue`]
    /// re-points the view.
    pub(crate) fn draft(&self, cx: &App) -> TimelineDraft {
        TimelineDraft {
            composer: self.composer.read(cx).value().to_string(),
            pending: self.pending_attachments.clone(),
            reply: self.reply.as_ref().map(|reply| ReplyDraft {
                parent_id: reply.parent_id.clone(),
                text: reply.input.read(cx).value().to_string(),
                pending: reply.pending.clone(),
            }),
        }
    }

    /// EXP-894: put a stashed [`TimelineDraft`] back, AFTER [`Self::set_issue`]
    /// pointed the view at the draft's issue (the default draft = reset).
    pub(crate) fn restore_draft(
        &mut self,
        draft: TimelineDraft,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        // #FEED-219: the TEXT comes back from the synced draft (the
        // composers follow `comment:` / `reply:` keys); the stash keeps the
        // picks and which reply composer was open.
        self.pending_attachments = draft.pending;
        self.reply = None;
        if let Some(reply) = draft.reply {
            self.open_reply(&reply.parent_id, false, window, cx);
            if let Some(open) = self.reply.as_mut() {
                open.pending = reply.pending;
            }
        }
        crate::composer_drafts::apply_follow(&self.composer_draft, &self.composer, window, cx);
        cx.notify();
    }

    /// Re-point the §4.6 completion source + the image transport at the
    /// issue's team once resolvable (idempotent; runs on issue change
    /// and as the issues/boards shapes sync).
    fn refresh_scope(&mut self, cx: &mut gpui::Context<Self>) {
        let team_id = self
            .issue_id
            .as_deref()
            .and_then(|issue_id| queries::issue_team_id(cx, issue_id));
        if team_id == self.team_id {
            return;
        }
        self.team_id = team_id.clone();
        // #FEED-219: writes wait for the team the row files under.
        self.composer_draft.set_team(team_id.clone(), cx);
        if let Some(reply) = self.reply.as_mut() {
            reply.draft.set_team(team_id.clone(), cx);
        }
        // EXP-551: with no team resolved yet the `:` emoji typeahead still
        // works — only `@`/`#` need synced data.
        let source = Some(match team_id {
            Some(team_id) => store_completion_source(team_id),
            None => crate::markdown::emoji_completion_source(),
        });
        self.composer_mention.update(cx, |mention, _| {
            mention.set_source(source.clone());
        });
        if let Some(editing) = self.editing.as_ref() {
            let source = source.clone();
            editing.mention.update(cx, |mention, _| {
                mention.set_source(source);
            });
        }
        if let Some(reply) = self.reply.as_ref() {
            let source = source.clone();
            reply.mention.update(cx, |mention, _| {
                mention.set_source(source);
            });
        }
        let transport = queries::attachment_transport(cx);
        self.images.update(cx, |images, _| {
            images.set_transport(transport);
        });
    }

    // -- emoji (EXP-551) ------------------------------------------------------

    pub(crate) fn emoji_open(&self, scope: PendingScope) -> bool {
        self.emoji_open == Some(scope)
    }

    pub(crate) fn set_emoji_open(
        &mut self,
        scope: PendingScope,
        open: bool,
        cx: &mut gpui::Context<Self>,
    ) {
        let next = open.then_some(scope);
        if self.emoji_open != next {
            self.emoji_open = next;
            cx.notify();
        }
    }

    /// Insert a picked glyph into whichever composer opened the picker, then
    /// close it. `TextareaState::insert` is undo-atomic — one ⌘Z removes it.
    fn insert_emoji(&mut self, unicode: &str, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let target = match self.emoji_open {
            Some(PendingScope::Edit) => self.editing.as_ref().map(|editing| editing.mention.clone()),
            Some(PendingScope::Reply) => self.reply.as_ref().map(|reply| reply.mention.clone()),
            _ => Some(self.composer_mention.clone()),
        };
        if let Some(mention) = target {
            mention.update(cx, |mention, cx| mention.insert_text(unicode, window, cx));
        }
        self.emoji_open = None;
        cx.notify();
    }

    // -- mutations ------------------------------------------------------------

    pub(crate) fn submit_comment(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.post_comment(PendingScope::Composer, window, cx);
    }

    /// EXP-741: send the open reply composer as a comment under its parent.
    pub(crate) fn submit_reply(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.post_comment(PendingScope::Reply, window, cx);
    }

    /// Open the reply composer under one top-level card (web `setReplyingToId`).
    pub(crate) fn begin_reply(
        &mut self,
        parent_id: &str,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self
            .reply
            .as_ref()
            .is_some_and(|reply| reply.parent_id == parent_id)
        {
            return;
        }
        self.open_reply(parent_id, true, window, cx);
    }

    /// [`Self::begin_reply`]'s core. `focus` = land the caret in it (a click);
    /// an EXP-894 tab-switch restore rebuilds it without stealing focus.
    fn open_reply(
        &mut self,
        parent_id: &str,
        focus: bool,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .placeholder("Leave a reply…")
        });
        let mention = cx.new(|cx| {
            let mut mention = MentionInput::new(input.clone(), cx);
            // The composer card draws the border and fill (EXP-568).
            mention.set_appearance(false);
            mention.set_source(Some(match self.team_id.clone() {
                Some(team_id) => store_completion_source(team_id),
                None => crate::markdown::emoji_completion_source(),
            }));
            mention
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { secondary: true, .. } => {
                    this.submit_reply(window, cx);
                }
                InputEvent::Change => {
                    if let Some(reply) = this.reply.as_mut() {
                        let text = reply.input.read(cx).value().to_string();
                        reply.draft.edited(&text, cx);
                    }
                    cx.notify();
                }
                _ => {}
            },
        );
        // #FEED-219: the reply composer it replaces writes what is pending;
        // this one follows `reply:<topCommentId>`.
        if let Some(old) = self.reply.take() {
            old.draft.leave(cx);
        }
        let draft = DraftField::new(
            Some(Target::new(DraftKind::Reply, parent_id)),
            self.team_id.clone(),
        );
        crate::composer_drafts::apply_follow(&draft, &input, window, cx);
        // The caret lands in the new composer the moment it mounts.
        if focus {
            input.read(cx).focus_handle(cx).focus(window, cx);
        }
        self.reply = Some(ReplyState {
            parent_id: parent_id.to_string(),
            input,
            mention,
            submitting: false,
            pending: Vec::new(),
            draft,
            _subscription: subscription,
        });
        if self.emoji_open == Some(PendingScope::Reply) {
            self.emoji_open = None;
        }
        cx.notify();
    }

    pub(crate) fn cancel_reply(&mut self, cx: &mut gpui::Context<Self>) {
        // #FEED-219: Cancel = discard (the draft row goes).
        if let Some(mut reply) = self.reply.take() {
            reply.draft.write_now("", cx);
        }
        if self.emoji_open == Some(PendingScope::Reply) {
            self.emoji_open = None;
        }
        cx.notify();
    }

    fn set_submitting(&mut self, scope: PendingScope, value: bool) {
        match scope {
            PendingScope::Composer => self.submitting = value,
            PendingScope::Reply => {
                if let Some(reply) = self.reply.as_mut() {
                    reply.submitting = value;
                }
            }
            PendingScope::Edit => {}
        }
    }

    /// The ONE create path: the bottom composer posts a top-level comment,
    /// the reply composer a reply with `parentId` (EXP-741). Both upload their
    /// pending picks first and keep the draft until the create lands.
    fn post_comment(
        &mut self,
        scope: PendingScope,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(issue_id) = self.issue_id.clone() else {
            return;
        };
        let (input, pending, parent_id, submitting) = match scope {
            PendingScope::Composer => (
                self.composer.clone(),
                self.pending_attachments.clone(),
                None,
                self.submitting,
            ),
            PendingScope::Reply => match self.reply.as_ref() {
                Some(reply) => (
                    reply.input.clone(),
                    reply.pending.clone(),
                    Some(reply.parent_id.clone()),
                    reply.submitting,
                ),
                None => return,
            },
            PendingScope::Edit => return,
        };
        if submitting {
            return;
        }
        // EXP-1543: what Send saw (the UNTRIMMED text, the picks); the field
        // stays editable while the comment is out.
        let sent = ComposerContent {
            text: input.read(cx).value().to_string(),
            attachments: pending.iter().map(|item| item.key.to_string()).collect(),
        };
        let draft = sent.text.trim().to_string();
        // EXP-554: an attachment-only comment is legal (the server allows an
        // empty body when the id list is non-empty).
        if draft.is_empty() && pending.is_empty() {
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            log::warn!("[ui] comments.create skipped: no signed-in account");
            return;
        };
        let transport = queries::attachment_transport(cx);
        if !pending.is_empty() && transport.is_none() {
            log::warn!("[ui] comments.create skipped: no attachment transport");
            return;
        }

        self.set_submitting(scope, true);
        // NO optimistic clear: the draft (and the picks) survive a failed
        // upload, and only a successful create empties the composer.
        cx.notify();

        let body = draft;
        let what = if parent_id.is_some() { "reply" } else { "comment" };
        // SLOP-4: only the bottom composer can address the reporter (replies
        // under a card are team-only, and the server refuses a reporter
        // reply with a `parentId` anyway).
        let audience = (scope == PendingScope::Composer && self.reply_to_reporter)
            .then_some(domain::contract::COMMENT_AUDIENCE_REPORTER);
        let reply_parent = parent_id.clone();
        // #FEED-219: the draft the send came from (settled elsewhere when its
        // composer is gone by the time the create lands).
        let sent_draft = match scope {
            PendingScope::Composer => Some(self.composer_draft.clone()),
            PendingScope::Reply => self.reply.as_ref().map(|reply| reply.draft.clone()),
            PendingScope::Edit => None,
        };
        cx.spawn_in(window, async move |this, cx| {
            let upload_issue = issue_id.clone();
            let (stamped, result) = cx
                .background_executor()
                .spawn(async move {
                    let (stamped, upload_error) = match transport {
                        Some(transport) => comment_attachments::upload_pending_attachments(
                            transport.as_ref(),
                            &upload_issue,
                            &pending,
                        ),
                        None => (Vec::new(), None),
                    };
                    if let Some(error) = upload_error {
                        return (stamped, Err(error));
                    }
                    let ids: Vec<String> =
                        stamped.iter().map(|(_, id)| id.clone()).collect();
                    let result = api::comments::comments_create(
                        &trpc,
                        &upload_issue,
                        &body,
                        (!ids.is_empty()).then_some(ids.as_slice()),
                        parent_id.as_deref(),
                        audience,
                    )
                    .map(|out| out.reporter_emailed)
                    .map_err(|error| error.to_string());
                    (stamped, result)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.set_submitting(scope, false);
                this.stamp_uploaded(scope, &stamped);
                match result {
                    Ok(reporter_emailed) => {
                        // A switch to another issue already let the draft go.
                        let same_reply = scope != PendingScope::Reply
                            || this.reply.as_ref().map(|reply| &reply.parent_id) == reply_parent.as_ref();
                        if this.issue_id.as_deref() == Some(issue_id.as_str()) && same_reply {
                            this.settle_sent(scope, &input, &sent, window, cx);
                        } else if let Some(field) = sent_draft.as_ref() {
                            if let (Some(key), Some(team)) = (field.key(), field.team_id()) {
                                crate::composer_drafts::settle_elsewhere(key, team, &sent.text, cx);
                            }
                        }
                        // SLOP-4: the contract's delivery toasts — `true`
                        // sent, `false` saved without a mail transport, `None`
                        // a team comment (nothing to say).
                        match reporter_emailed {
                            Some(true) => crate::toast::success(
                                domain::reporter_reply::SENT_TOAST,
                                window,
                                cx,
                            ),
                            Some(false) => crate::toast::warning(
                                domain::reporter_reply::NOT_SENT_TOAST,
                                window,
                                cx,
                            ),
                            None => {}
                        }
                    }
                    Err(error) => {
                        log::warn!("[ui] comments.create failed: {error}");
                        this.note_attachment_failure(scope, &error);
                        crate::toast::show(
                            crate::action_error::failed_toast("post", &format!("the {what}"), Some(error.to_string())),
                            window,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // -- EXP-554 attachment state ---------------------------------------------

    /// "Attach files" — the native multi-select picker (the same shape as the
    /// Files rail's), capped at [`MAX_COMMENT_ATTACHMENTS`] per comment.
    /// Nothing uploads here: a pick only stages a path.
    pub(crate) fn pick_comment_attachments(
        &mut self,
        scope: PendingScope,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let receiver = crate::file_picker::prompt_for_paths(cx, gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            // Receiver error = dialog dismissed/unsupported; None = cancelled.
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let _ = this.update_in(cx, |this, _, cx| {
                this.stage_attachments(scope, paths, cx);
            });
        })
        .detach();
    }

    /// EXP-568: the composer's image entry point. `PathPromptOptions` carries
    /// no type filter, so the filter runs on the RESULT — a non-image pick
    /// silently drops rather than sneaking into the strip as a file.
    pub(crate) fn pick_comment_images(
        &mut self,
        scope: PendingScope,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let receiver = crate::file_picker::prompt_for_paths(cx, gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Insert".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let images: Vec<PathBuf> = paths
                .into_iter()
                .filter(|path| crate::markdown::image_paste::is_inline_image_path(path))
                .collect();
            if images.is_empty() {
                return;
            }
            let _ = this.update_in(cx, |this, _, cx| {
                this.stage_attachments(scope, images, cx);
            });
        })
        .detach();
    }

    /// EXP-568: the composer's `#` button — type the trigger for the user and
    /// let the existing completion take it from there. `detect_trigger` only
    /// fires a token at a line start or after whitespace (the web
    /// `(?<![\w#])` rule), so a `#` glued to the previous word would be dead
    /// text: the leading space is what makes the button work.
    pub(crate) fn insert_issue_ref_trigger(
        &mut self,
        scope: PendingScope,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let target = match scope {
            PendingScope::Edit => self
                .editing
                .as_ref()
                .map(|editing| (editing.input.clone(), editing.mention.clone())),
            PendingScope::Composer => {
                Some((self.composer.clone(), self.composer_mention.clone()))
            }
            PendingScope::Reply => self
                .reply
                .as_ref()
                .map(|reply| (reply.input.clone(), reply.mention.clone())),
        };
        let Some((input, mention)) = target else {
            return;
        };
        // The completion reads the input's own state, so the caret has to be
        // in it before the trigger lands.
        input.read(cx).focus_handle(cx).focus(window, cx);
        let glued = {
            let state = input.read(cx);
            let value = state.value().to_string();
            let cursor = state.cursor().min(value.len());
            value
                .get(..cursor)
                .and_then(|before| before.chars().next_back())
                .is_some_and(|char| !char.is_whitespace())
        };
        let text = if glued { " #" } else { "#" };
        mention.update(cx, |mention, cx| mention.insert_text(text, window, cx));
        cx.notify();
    }

    pub(crate) fn stage_attachments(
        &mut self,
        scope: PendingScope,
        paths: Vec<PathBuf>,
        cx: &mut gpui::Context<Self>,
    ) {
        // The cap counts what the comment will END UP with: already-linked
        // rows (edit mode, minus the staged removals) plus every pick.
        let linked = match scope {
            PendingScope::Composer | PendingScope::Reply => 0,
            PendingScope::Edit => self
                .editing
                .as_ref()
                .map(|editing| {
                    comment_attachments::comment_attachments(&editing.comment_id, cx)
                        .into_iter()
                        .filter(|row| !editing.removed_attachment_ids.contains(&row.id))
                        .count()
                })
                .unwrap_or_default(),
        };
        let mut staged = Vec::new();
        for path in paths {
            let filename = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("file")
                .to_string();
            let content_type = crate::markdown::image_paste::content_type_for_path(&path);
            staged.push(PendingCommentAttachment {
                key: self.next_pending_key,
                path,
                filename,
                content_type: content_type.to_string(),
                is_image: crate::issue_files::is_inline_image(Some(content_type)),
                uploaded_id: None,
                error: None,
            });
            self.next_pending_key += 1;
        }
        let Some(pending) = self.pending_mut(scope) else {
            return;
        };
        let room = MAX_COMMENT_ATTACHMENTS.saturating_sub(linked + pending.len());
        let dropped = staged.len().saturating_sub(room);
        staged.truncate(room);
        pending.extend(staged);
        if dropped > 0 {
            log::warn!(
                "[ui] comment attachments capped at {MAX_COMMENT_ATTACHMENTS}: dropped {dropped}"
            );
        }
        cx.notify();
    }

    pub(crate) fn remove_pending_attachment(
        &mut self,
        scope: PendingScope,
        key: u64,
        cx: &mut gpui::Context<Self>,
    ) {
        if let Some(pending) = self.pending_mut(scope) {
            pending.retain(|item| item.key != key);
        }
        cx.notify();
    }

    /// Stage one already-linked attachment for removal (edit mode). The row
    /// is hard-deleted server-side when the save lands, never before.
    pub(crate) fn stage_attachment_removal(
        &mut self,
        attachment_id: String,
        cx: &mut gpui::Context<Self>,
    ) {
        if let Some(editing) = self.editing.as_mut() {
            editing.removed_attachment_ids.insert(attachment_id);
        }
        cx.notify();
    }

    fn pending_mut(&mut self, scope: PendingScope) -> Option<&mut Vec<PendingCommentAttachment>> {
        match scope {
            PendingScope::Composer => Some(&mut self.pending_attachments),
            PendingScope::Edit => self.editing.as_mut().map(|editing| &mut editing.pending),
            PendingScope::Reply => self.reply.as_mut().map(|reply| &mut reply.pending),
        }
    }

    /// Record the ids the upload leg resolved so a retry resumes instead of
    /// re-uploading (and so the abandoned rows stay findable).
    fn stamp_uploaded(&mut self, scope: PendingScope, stamped: &[(u64, String)]) {
        let Some(pending) = self.pending_mut(scope) else {
            return;
        };
        for (key, id) in stamped {
            if let Some(item) = pending.iter_mut().find(|item| item.key == *key) {
                item.uploaded_id = Some(id.clone());
                item.error = None;
            }
        }
    }

    /// Put the failure on the first item that still has no `uploaded_id` —
    /// uploads are sequential, so that IS the one that failed (a mutation
    /// failure after a clean upload run leaves the chips untouched).
    fn note_attachment_failure(&mut self, scope: PendingScope, error: &str) {
        let Some(pending) = self.pending_mut(scope) else {
            return;
        };
        if let Some(item) = pending
            .iter_mut()
            .find(|item| item.uploaded_id.is_none())
        {
            item.error = Some(SharedString::from(error.to_string()));
        }
    }

    /// Open the inline editor for one comment (web `setEditingCommentId`).
    pub(crate) fn begin_edit(
        &mut self,
        comment_id: &str,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let body = Store::global(cx)
            .collections()
            .comments
            .read(cx)
            .get(comment_id)
            .and_then(|comment| comment.body.clone())
            .unwrap_or_default();
        let input = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(2, 12);
            state.set_value(body, window, cx);
            state
        });
        let mention = cx.new(|cx| {
            let mut mention = MentionInput::new(input.clone(), cx);
            // EXP-568: the edit composer wears the same card as the create
            // one, so the textarea draws no chrome of its own.
            mention.set_appearance(false);
            mention.set_source(Some(match self.team_id.clone() {
                Some(team_id) => store_completion_source(team_id),
                None => crate::markdown::emoji_completion_source(),
            }));
            mention
        });
        self.editing = Some(EditState {
            comment_id: comment_id.to_string(),
            input,
            mention,
            saving: false,
            removed_attachment_ids: HashSet::new(),
            pending: Vec::new(),
        });
        cx.notify();
    }

    pub(crate) fn cancel_edit(&mut self, cx: &mut gpui::Context<Self>) {
        self.editing = None;
        cx.notify();
    }

    pub(crate) fn save_edit(
        &mut self,
        comment_id: &str,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(editing) = self.editing.as_ref() else {
            return;
        };
        if editing.comment_id != comment_id || editing.saving {
            return;
        }
        let next = editing.input.read(cx).value().trim().to_string();
        let removed = editing.removed_attachment_ids.clone();
        let pending = editing.pending.clone();
        let previous = Store::global(cx)
            .collections()
            .comments
            .read(cx)
            .get(comment_id)
            .and_then(|comment| comment.body.clone())
            .unwrap_or_default();
        // The ids that survive the edit, in the strip's order. Sending an
        // array makes it the FULL desired set (rows missing from it are
        // hard-deleted server-side), so an untouched attachment list sends
        // NOTHING at all.
        let kept: Vec<String> = comment_attachments::comment_attachments(comment_id, cx)
            .into_iter()
            .filter(|row| !removed.contains(&row.id))
            .map(|row| row.id)
            .collect();
        let attachments_changed = !removed.is_empty() || !pending.is_empty();
        // Web parity: unchanged → just close the editor. EXP-554 relaxes the
        // empty-body guard — a body may be blank as long as the comment keeps
        // (or gains) an attachment; a truly empty comment still just closes.
        let unchanged = next == previous.trim() && !attachments_changed;
        let would_be_empty = next.is_empty() && kept.is_empty() && pending.is_empty();
        if unchanged || would_be_empty {
            self.editing = None;
            cx.notify();
            return;
        }
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        let transport = queries::attachment_transport(cx);
        if !pending.is_empty() && transport.is_none() {
            log::warn!("[ui] comments.update skipped: no attachment transport");
            return;
        }
        let Some(issue_id) = self.issue_id.clone() else {
            return;
        };
        if let Some(editing) = self.editing.as_mut() {
            editing.saving = true;
        }
        cx.notify();

        let id = comment_id.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let (stamped, result) = cx
                .background_executor()
                .spawn(async move {
                    let (stamped, upload_error) = match transport {
                        Some(transport) => comment_attachments::upload_pending_attachments(
                            transport.as_ref(),
                            &issue_id,
                            &pending,
                        ),
                        None => (Vec::new(), None),
                    };
                    if let Some(error) = upload_error {
                        return (stamped, Err(error));
                    }
                    let mut ids = kept;
                    ids.extend(stamped.iter().map(|(_, id)| id.clone()));
                    let attachment_ids =
                        (attachments_changed).then_some(ids.as_slice());
                    let result =
                        api::comments::comments_update(&trpc, &id, &next, attachment_ids)
                            .map(|_| ())
                            .map_err(|error| error.to_string());
                    (stamped, result)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.stamp_uploaded(PendingScope::Edit, &stamped);
                match result {
                    Ok(()) => this.editing = None,
                    Err(error) => {
                        log::warn!("[ui] comments.update failed: {error}");
                        this.note_attachment_failure(PendingScope::Edit, &error);
                        if let Some(editing) = this.editing.as_mut() {
                            editing.saving = false;
                        }
                        crate::toast::show(
                            crate::action_error::failed_toast("save", "the comment", Some(error.to_string())),
                            window,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn delete_comment(&mut self, comment_id: &str, cx: &mut gpui::Context<Self>) {
        let Some(trpc) = queries::trpc_client(cx) else {
            return;
        };
        let id = comment_id.to_string();
        cx.background_executor()
            .spawn(async move {
                if let Err(err) = api::comments::comments_delete(&trpc, &id) {
                    log::warn!("[ui] comments.delete({id}) failed: {err}");
                }
            })
            .detach();
    }

    // -- reads ----------------------------------------------------------------

    /// EXP-741: this issue's comments nested under their cards (web
    /// `nestComments`) — only the top-level cards are timeline entries.
    fn nested_comments(&self, cx: &App) -> NestedComments {
        let Some(issue_id) = self.issue_id.as_deref() else {
            return NestedComments::default();
        };
        let comments: Vec<Comment> = Store::global(cx)
            .collections()
            .comments
            .read(cx)
            .iter()
            .filter(|comment| comment.issue_id == issue_id)
            .cloned()
            .collect();
        nest_comments(comments)
    }

    fn merged_items(&self, top_level: Vec<Comment>, cx: &App) -> MergedTimeline {
        let Some(issue_id) = self.issue_id.as_deref() else {
            return MergedTimeline::default();
        };
        let collections = Store::global(cx).collections();
        let mut items: Vec<TimelineItem> =
            top_level.into_iter().map(TimelineItem::Comment).collect();

        // EXP-900: the fold reads the issue's FULL event list, chronological.
        // `created` rows go in too — they never fold themselves but they sit
        // inside a run and must not break it — and drop AFTER the fold.
        let mut events: Vec<IssueEvent> = collections
            .issue_events
            .read(cx)
            .iter()
            .filter(|event| event.issue_id == issue_id)
            .cloned()
            .collect();
        events.sort_by_key(|event| {
            (
                event.created_at.as_deref().and_then(comments::parse_epoch),
                event.created_at.clone(),
            )
        });
        // Every comment of the issue, replies included, is a barrier: a
        // reviewer's "no" is usually a comment, and it has to keep the round
        // trip it answered visible.
        let barriers: Vec<ActivityBarrier> = collections
            .comments
            .read(cx)
            .iter()
            .filter(|comment| comment.issue_id == issue_id)
            .map(|comment| ActivityBarrier {
                issue_id: comment.issue_id.clone(),
                actor_user_id: comment.author_id.clone(),
                actor_agent_id: comment.author_agent_id.clone(),
                created_at: comment.created_at.clone().unwrap_or_default(),
            })
            .collect();

        // EXP-530: `created` rows exist for triggers but the synthesized
        // creation line already covers them — drop them here so they don't
        // inflate the "Activity (N)" count.
        let is_shown = |event: &IssueEvent| event.kind.as_deref() != Some("created");
        let raw_events = events.iter().filter(|event| is_shown(event)).count();
        let folded = if self.show_all_activity {
            events
        } else {
            fold_activity(&events, &barriers)
        };
        items.extend(
            folded
                .into_iter()
                .filter(is_shown)
                .map(TimelineItem::Event),
        );
        items.sort_by_key(TimelineItem::at);
        MergedTimeline { items, raw_events }
    }

    /// One comment's card props — the same for a top-level card and for each
    /// reply under it (EXP-741), so replies edit and delete like their parent.
    /// Author-only, no global-admin bypass (EXP-398) — the server refuses the
    /// mutation for anyone else. SLOP-4: a widget reporter's comment has no
    /// author — nobody edits it, any member deletes it (moderation).
    fn card_props<'a>(
        &'a self,
        comment: &'a Comment,
        user_map: &'a HashMap<String, User>,
        agents: &[AgentActorRow],
        current_user_id: Option<&str>,
        via_app_name: Option<String>,
    ) -> CommentCardProps<'a> {
        // #EXP-1383 (agent-settings.json `actor`): an agent's session wrote
        // it → the card names the AGENT and wears its mark.
        let author_agent = match domain::agent_settings::issue_actor(
            comment.author_agent_id.as_deref(),
            comment.author_id.as_deref(),
            agents,
        ) {
            Some(IssueActor::Agent(agent)) => Some(agent),
            _ => None,
        };
        let author = comment
            .author_id
            .as_deref()
            .and_then(|id| user_map.get(id));
        let is_author =
            current_user_id.is_some() && comment.author_id.as_deref() == current_user_id;
        let (can_edit, can_delete) = if comment.is_from_reporter() {
            (false, current_user_id.is_some())
        } else {
            (is_author, is_author)
        };
        let edit = self
            .editing
            .as_ref()
            .filter(|edit| edit.comment_id == comment.id);
        CommentCardProps {
            comment,
            author,
            author_agent,
            via_app_name,
            reporter_name: self
                .reporter
                .as_ref()
                .map(|reporter| reporter.name.as_str())
                .unwrap_or(domain::reporter_reply::ANONYMOUS_NAME),
            reporter_avatar_key: self
                .reporter
                .as_ref()
                .and_then(|reporter| reporter.avatar_key.as_deref()),
            can_edit,
            can_delete,
            editing: edit.map(|edit| &edit.mention),
            saving: edit.is_some_and(|edit| edit.saving),
            // EXP-554: the edit strip hides what the user staged for removal
            // and grows a ✕ per tile.
            edit_removed: edit.map(|edit| &edit.removed_attachment_ids),
            edit_pending: edit
                .map(|edit| edit.pending.as_slice())
                .unwrap_or_default(),
        }
    }

    /// EXP-417: the synthesized first activity row — "{who} created the issue
    /// · {time}" (mobile has had it since EXP-161; this is the desktop half).
    /// It is NOT an `issue_events` row, so it never counts toward "Activity
    /// (N)". `None` until the issue itself has synced.
    fn creation_row(
        &self,
        user_map: &HashMap<String, User>,
        agents: &[AgentActorRow],
        now_epoch: i64,
        line_below: bool,
        cx: &App,
    ) -> Option<gpui::AnyElement> {
        let issue_id = self.issue_id.as_deref()?;
        let issue = Store::global(cx)
            .collections()
            .issues
            .read(cx)
            .get(issue_id)
            .cloned()?;
        // Widget/agent rows carry a NULL creator — the origin is the author
        // signal. #EXP-1383: an agent session's issue names the AGENT.
        let creator_agent = match domain::agent_settings::issue_actor(
            issue.creator_agent_id.as_deref(),
            issue.creator_id.as_deref(),
            agents,
        ) {
            Some(IssueActor::Agent(agent)) => Some(agent),
            _ => None,
        };
        let who = if let Some(agent) = creator_agent {
            agent.name
        } else if issue.source.as_deref() == Some(domain::contract::ISSUE_SOURCE_WIDGET) {
            "Feedback widget".to_string()
        } else if issue.source.as_deref() == Some(domain::contract::ISSUE_SOURCE_AGENT) {
            "Agent".to_string()
        } else {
            match issue.creator_id.as_deref() {
                Some(id) => comments::user_label(id, user_map.get(id)),
                None => "Someone".to_string(),
            }
        };
        let time = issue
            .created_at
            .as_deref()
            .map(|at| comments::relative_time(at, now_epoch))
            .unwrap_or_default();
        // #VAPP-229 (via-app.json): an app's tool created it → the muted
        // tail reads `created the issue · {time} · via <app>` while that app
        // syncs.
        let via_app = comments::synced_app_name(issue.via_app_id.as_deref(), cx);

        // Web parity (EXP-525): the synthesized created row leads with a
        // small plain dot, not an event glyph.
        let marker = div()
            .size_1p5()
            .rounded_full()
            .bg(cx.theme().muted_foreground)
            .into_any_element();
        let content = h_flex()
            .w_full()
            .py_1()
            .gap_2()
            .items_center()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(
                // Same definite-width chain as `event_row` (EXP-175).
                h_flex()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(cx.theme().foreground)
                            .whitespace_nowrap()
                            .flex_shrink_0()
                            .child(SharedString::from(who)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(SharedString::from(domain::via_app::with_via_app(
                                &created_phrase(&time),
                                via_app.as_deref(),
                            ))),
                    ),
            )
            .into_any_element();

        // The feed's FIRST row — never a rail above it.
        Some(
            timeline_row(marker, 6., 0., false, line_below, content)
                .into_any_element(),
        )
    }
}

/// The creation row's phrase. `relative_time` returns `""` for an unparseable
/// or missing timestamp — the separator goes with it (iOS `time.isEmpty`
/// parity), never leaving a dangling " · ".
fn created_phrase(time: &str) -> String {
    with_time("created the issue", time)
}

/// EXP-723: EVERY activity line carries its relative time as a " · " suffix
/// (web `EventRow` does the same since the activity redesign). Same
/// empty-time rule as [`created_phrase`] — no dangling separator.
fn with_time(phrase: &str, time: &str) -> String {
    if time.is_empty() {
        phrase.to_string()
    } else {
        format!("{phrase} · {time}")
    }
}

impl Render for IssueTimeline {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "IssueTimeline").entered();
        // EXP-741: replies ride inside their parent's card, so only top-level
        // comments are timeline entries; the header count still counts every
        // row.
        let NestedComments {
            top_level,
            replies_by_parent,
        } = self.nested_comments(cx);
        let reply_count: usize = replies_by_parent.values().map(Vec::len).sum();
        let MergedTimeline { items, raw_events } = self.merged_items(top_level, cx);
        let collections = Store::global(cx).collections();
        let mut user_map: HashMap<String, User> = collections
            .users
            .read(cx)
            .iter()
            .map(|user| (user.id.clone(), user.clone()))
            .collect();
        // #EXP-2270 (issue-move.json PEOPLE): someone who doesn't sync here
        // reads by the name their move snapshotted (rows only, no picker).
        let issue_id = self.issue_id.clone().unwrap_or_default();
        let moved_people = domain::issue_move::moved_people(
            collections.issue_events.read(cx).iter().filter(|event| event.issue_id == issue_id),
        );
        for (id, name) in moved_people {
            user_map.entry(id.clone()).or_insert_with(|| User {
                id,
                name: Some(name),
                email: None,
                image: None,
                created_at: None,
                updated_at: None,
            });
        }
        let label_map: HashMap<String, Label> = collections
            .labels
            .read(cx)
            .iter()
            .map(|label| (label.id.clone(), label.clone()))
            .collect();
        // Board names in board_moved rows (EXP-57).
        let board_map: HashMap<String, Board> = collections
            .boards
            .read(cx)
            .iter()
            .map(|board| (board.id.clone(), board.clone()))
            .collect();

        let account = queries::active_account(cx);
        let current_user_id = account.as_ref().map(|a| a.user_id.clone());
        let now_epoch = now_epoch();

        let activity_count = items.len() + reply_count;
        let header_label = if activity_count == 0 {
            "Activity".to_string()
        } else {
            format!("Activity ({activity_count})")
        };
        // EXP-468: the toggle appears only once the fold actually hid
        // something — and stays up while the raw list is on, to get back.
        let shown_events = items
            .iter()
            .filter(|item| matches!(item, TimelineItem::Event(_)))
            .count();
        let show_all = self.show_all_activity;
        let fold_toggle = (show_all || shown_events < raw_events).then(|| {
            let foreground = cx.theme().foreground;
            div()
                .id("timeline-activity-fold-toggle")
                .role(gpui::Role::Button)
                .aria_label(if show_all { "Show less" } else { "Show all" })
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .cursor_pointer()
                .hover(move |style| style.text_color(foreground))
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.show_all_activity = !this.show_all_activity;
                    cx.notify();
                }))
                // Byte-identical ×4 (web/iOS/Android say the same two words).
                .child(if show_all { "Show less" } else { "Show all" })
        });

        // Content re-centers to the detail column; the centering must ride
        // `centered_column` — `max_w` + `mx_auto` here made taffy size the
        // column fit-content, mis-measuring wrapped comment text (EXP-179).
        // The gutter rides the wrapper below (EXP-1191), outside the rule.
        // #LOGS-6: the heading, the rows and the composer form one lazy
        // column (`lazy_rows`): an issue's first frame lays out only the rows
        // that can reach the viewport.
        let mut rows: Vec<LazyRow> = Vec::new();
        let lazy = |element: AnyElement, lower: f32, force: bool| LazyRow { element, lower: px(lower), force };
        rows.push(lazy(
                // EXP-417: a real section title (was `text_xs` muted) — the
                // Linear reference reads it as a heading, not a caption.
                // EXP-468: the "Show all" / "Show less" toggle rides its
                // right edge.
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .mb_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(cx.theme().foreground)
                            .child(SharedString::from(header_label)),
                    )
                    .children(fold_toggle)
                    .into_any_element(),
            0.,
            false,
        ));

        // #EXP-1383: agent actors (events, comments, the creation row) and
        // agent assignees resolve against the synced agents.
        let agents = queries::agent_actor_rows(cx);
        // EXP-525: status-changed rows resolve their target status against
        // the team vocabulary (real icon + color).
        let statuses = self
            .team_id
            .as_deref()
            .map(|team_id| queries::team_statuses(cx, team_id))
            .unwrap_or_default();
        // EXP-630: `estimate_changed` rows read on the team's scale; a team
        // row that has not synced (or a scale of `none`) still renders a set
        // value as points, so nothing degrades to a blank phrase.
        let estimate_scale = self
            .team_id
            .as_deref()
            .and_then(|team_id| {
                Store::global(cx)
                    .collections()
                    .teams
                    .read(cx)
                    .get(team_id)
                    .map(|team| team.estimation().to_string())
            })
            .unwrap_or_else(|| domain::contract::ISSUE_ESTIMATION_FIBONACCI.to_string());

        // EXP-698 round 5: the rail's first/last flags key on the RENDERED
        // rows, so unknown event kinds — `event_phrase` returns None for them,
        // web parity — have to be dropped BEFORE the flags are assigned; a
        // trailing hidden event would otherwise leave a bar dangling off the
        // last visible row (and, with every item hidden, off the creation row).
        // The header count above stays on the merged list, unchanged.
        let rendered: Vec<&TimelineItem> = items
            .iter()
            .filter(|item| match item {
                TimelineItem::Event(event) => {
                    event_phrase_with(
                        event,
                        &user_map,
                        &label_map,
                        &board_map,
                        &statuses,
                        &estimate_scale,
                        &agents,
                    )
                    .is_some()
                }
                TimelineItem::Comment(_) => true,
            })
            .collect();

        // EXP-417: "X created the issue" goes FIRST, above every event.
        let creation_row = self.creation_row(&user_map, &agents, now_epoch, !rendered.is_empty(), cx);
        let has_creation_row = creation_row.is_some();
        rows.extend(creation_row.map(|creation| lazy(creation.into_any_element(), TIMELINE_ROW_MIN_H, false)));

        // With the creation row present this is unreachable; it stays for the
        // race where the issue itself hasn't synced yet.
        if rendered.is_empty() && !has_creation_row {
            rows.push(lazy(
                crate::controls::empty_state_list(
                    gpui_component::Icon::new(crate::icons::registry::UI_CLOCK),
                    crate::empty_state_copy::ACTIVITY,
                    cx,
                )
                .into_any_element(),
                0.,
                false,
            ));
        }

        let last_index = rendered.len().saturating_sub(1);
        for (index, item) in rendered.iter().enumerate() {
            // An item's rail reaches up whenever ANYTHING precedes it (the
            // creation row counts) and down until the last one.
            let line_above = index > 0 || has_creation_row;
            let line_below = index < last_index;
            match item {
                TimelineItem::Event(event) => {
                    if let Some(event_row) = event_row(
                        event,
                        &user_map,
                        &label_map,
                        &board_map,
                        &statuses,
                        &estimate_scale,
                        &agents,
                        now_epoch,
                        line_above,
                        line_below,
                        cx,
                    ) {
                        rows.push(lazy(event_row.into_any_element(), TIMELINE_ROW_MIN_H, false));
                    }
                }
                TimelineItem::Comment(comment) => {
                    // An open reply or edit form lays out wherever it is.
                    let open_form = self.reply.as_ref().is_some_and(|reply| reply.parent_id == comment.id)
                        || self.editing.as_ref().is_some_and(|editing| {
                            editing.comment_id == comment.id
                                || replies_by_parent
                                    .get(&comment.id)
                                    .is_some_and(|list| list.iter().any(|reply| reply.id == editing.comment_id))
                        });
                    let card = self.card_props(
                        comment,
                        &user_map,
                        &agents,
                        current_user_id.as_deref(),
                        crate::comments::via_app_name(comment, cx),
                    );
                    let replies: Vec<CommentCardProps<'_>> = replies_by_parent
                        .get(&comment.id)
                        .map(|list| {
                            list.iter()
                                .map(|reply| {
                                    self.card_props(
                                        reply,
                                        &user_map,
                                        &agents,
                                        current_user_id.as_deref(),
                                        crate::comments::via_app_name(reply, cx),
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    // EXP-741: the reply composer open under THIS card.
                    let reply = self
                        .reply
                        .as_ref()
                        .filter(|reply| reply.parent_id == comment.id)
                        .map(|reply| ReplyComposerProps {
                            input: &reply.mention,
                            submitting: reply.submitting,
                            has_draft: !reply.input.read(cx).value().trim().is_empty()
                                || !reply.pending.is_empty(),
                            pending: &reply.pending,
                            emoji_open: self.emoji_open(PendingScope::Reply),
                        });
                    // EXP-1241: the comment (or a reply) a run chat's
                    // comment card asked to open at.
                    let mut focus_ids: Vec<&str> = vec![comment.id.as_str()];
                    if let Some(list) = replies_by_parent.get(&comment.id) {
                        focus_ids.extend(list.iter().map(|reply| reply.id.as_str()));
                    }
                    let row = comments::comment_row(
                        CommentRowProps {
                            card,
                            replies,
                            reply,
                            now_epoch,
                            line_above,
                            line_below,
                            team_id: self.team_id.as_deref(),
                            images: &self.images,
                            emoji_picker: &self.emoji_picker,
                            emoji_open: self.emoji_open(PendingScope::Edit),
                        },
                        cx,
                    )
                    .into_any_element();
                    // So does a comment a link asked for.
                    let focus_pending = self
                        .issue_id
                        .as_deref()
                        .is_some_and(|issue_id| comments::comment_focus_pending(issue_id, &focus_ids, cx));
                    let row = match self.issue_id.as_deref() {
                        Some(issue_id) => comments::with_comment_focus(
                            row,
                            issue_id,
                            &focus_ids,
                            self.scroll.as_ref(),
                            cx,
                        ),
                        None => row,
                    };
                    rows.push(lazy(row, TIMELINE_ROW_MIN_H, open_form || focus_pending));
                }
            }
        }

        // EXP-554: attachments alone are enough to send.
        let has_draft = !self.composer.read(cx).value().trim().is_empty()
            || !self.pending_attachments.is_empty();
        // SLOP-4: the "Reply to reporter" pill, only while the submission
        // has someone to email.
        let reporter_toggle = self
            .reporter
            .as_ref()
            .filter(|reporter| reporter.has_email)
            .map(|reporter| comments::ReporterToggle {
                name: reporter.name.as_str(),
                on: self.reply_to_reporter,
            });
        let composer = comments::composer_row(
            &self.composer_mention,
            self.submitting,
            has_draft,
            &self.pending_attachments,
            &self.emoji_picker,
            self.emoji_open(PendingScope::Composer),
            reporter_toggle,
            cx,
        );
        // The hairline separating the activity section from the description
        // above stops at the READING column (EXP-422 — a deliberate reversal
        // of EXP-327's full-bleed rule; mobile keeps the full-bleed line).
        v_flex()
            .w_full()
            .child(crate::issue_detail::centered_column(
                v_flex()
                    .w_full()
                    // EXP-1191: the work gutter OUTSIDE the rule, so the
                    // rule, the heading, the rows and the composer all run
                    // edge to edge of the column's content box.
                    .px(px(crate::work_header::WORK_GUTTER))
                    // flex_shrink_0: a 1px main-axis child in a column is
                    // otherwise free to be squeezed to nothing (the same guard
                    // the rail divider uses).
                    .child(div().w_full().h_px().flex_shrink_0().bg(cx.theme().border))
                    .child(v_flex().py_3().children({
                        rows.push(lazy(composer.into_any_element(), 0., false));
                        // The viewport's bottom below the column's top, at least.
                        let reach = match self.scroll.as_ref().map(|scroll| (scroll.bounds().size.height, scroll.offset().y)) {
                            Some((height, offset)) if height > px(1.) => height - offset,
                            _ => window.viewport_size().height,
                        };
                        lazy_rows(&mut self.lazy_rows, self.issue_id.as_deref(), rows, reach, window)
                    })),
            ))
    }
}

/// EXP-741: one issue's comments nested — the top-level cards
/// and each card's replies keyed by parent id (web `nestComments`).
#[derive(Default)]
pub(crate) struct NestedComments {
    pub top_level: Vec<Comment>,
    pub replies_by_parent: HashMap<String, Vec<Comment>>,
}

/// Replies are ONE level deep by construction (`comments.create` re-parents
/// a reply-to-a-reply onto the root), so a row is a reply exactly when
/// `parent_id` is set. A reply whose parent is NOT in the list (still
/// syncing, or gone from a partial snapshot) surfaces as a top-level card
/// rather than disappearing. Replies sort by (created_at, id) — the same
/// tie-break the timeline applies to its entries.
pub(crate) fn nest_comments(comments: Vec<Comment>) -> NestedComments {
    let ids: HashSet<String> = comments.iter().map(|comment| comment.id.clone()).collect();
    let mut nested = NestedComments::default();
    for comment in comments {
        match comment.parent_id.as_deref() {
            Some(parent) if parent != comment.id && ids.contains(parent) => {
                nested
                    .replies_by_parent
                    .entry(parent.to_string())
                    .or_default()
                    .push(comment);
            }
            _ => nested.top_level.push(comment),
        }
    }
    for replies in nested.replies_by_parent.values_mut() {
        replies.sort_by(|a, b| {
            let at = |comment: &Comment| {
                comment
                    .created_at
                    .as_deref()
                    .and_then(comments::parse_epoch)
                    .unwrap_or(0)
            };
            at(a).cmp(&at(b)).then_with(|| a.id.cmp(&b.id))
        });
    }
    nested
}

/// Unix seconds now (for relative times).
fn now_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Event rows (comment-rows/event.tsx)
// ---------------------------------------------------------------------------

/// Labels for builtins that no longer exist but still appear in stored
/// timeline payloads. EXP-685 retired `todo`: a historic `status_changed`
/// row carries the bare enum anchor, and it must keep reading "Todo" rather
/// than degrade into the live vocabulary (iOS `statusLabel` / Android
/// `retiredLabels` carry the same table).
const RETIRED_STATUS_LABELS: [(&str, &str); 1] = [("todo", "Todo")];

/// Web `statusLabel`: wire value with `_` → space (`in_progress` →
/// `in progress`), except the retired builtins above.
fn status_label(wire: &str) -> String {
    RETIRED_STATUS_LABELS
        .iter()
        .find(|(value, _)| *value == wire)
        .map(|(_, label)| (*label).to_string())
        .unwrap_or_else(|| wire.replace('_', " "))
}

/// A `status_changed` side's display name ×4: the payload's row NAME, else
/// the team row its id / enum anchor resolves to (its display name, "In
/// Progress"), else the retired-label / munge fallback for a wire value no
/// row answers to. `None` = the side is absent.
fn status_display_name(
    name: Option<String>,
    status_id: Option<String>,
    wire: Option<String>,
    statuses: &[domain::rows::IssueStatusRow],
) -> Option<String> {
    if let Some(name) = name.filter(|name| !name.is_empty()) {
        return Some(name);
    }
    if let Some(status_id) = status_id.as_deref() {
        if statuses.iter().any(|row| row.id == status_id) {
            let anchor = domain::IssueStatus::from_wire(wire.as_deref().unwrap_or_default());
            return Some(crate::queries::resolve_status_ref(Some(status_id), anchor, statuses).name);
        }
    }
    let wire = wire?;
    let anchor = domain::IssueStatus::from_wire(&wire);
    if anchor == domain::IssueStatus::Unknown {
        return Some(status_label(&wire));
    }
    Some(crate::queries::resolve_status_ref(None, anchor, statuses).name)
}

/// Web `priorityLabel`: the wire value capitalized (`urgent` → `Urgent`);
/// an absent/empty side reads `None` (EXP-530 — a priority can be cleared).
fn priority_label(value: Option<String>) -> String {
    let raw = value.unwrap_or_default();
    let mut chars = raw.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => "None".to_string(),
    }
}

/// The trailing digits of a PR URL (`…/pull/42` → `42`) — `pr_merged`
/// payloads carry only `prUrl` (see `pr-sync.ts`), so the number is derived.
fn pr_number_from_url(url: &str) -> Option<String> {
    let last = url.trim_end_matches('/').rsplit('/').next()?;
    (!last.is_empty() && last.bytes().all(|b| b.is_ascii_digit())).then(|| last.to_string())
}

/// An event row's leading glyph: a plain registry icon, or — for status
/// changes (EXP-525) — the target status's REAL resolved icon in its color.
enum EventGlyph {
    Plain(ExpIcon),
    Status(domain::statuses::ResolvedStatus),
}

impl EventGlyph {
    fn render(&self, cx: &App) -> Icon {
        match self {
            EventGlyph::Plain(icon) => Icon::from(icon.clone())
                .xsmall()
                .text_color(cx.theme().muted_foreground),
            EventGlyph::Status(status) => crate::icons::resolved_status_icon(status, cx).xsmall(),
        }
    }
}

/// The phrase of one event, mirroring the web `EventRow` switch (plus the
/// richer payload details — EXP-33: from→to status, PR number + link).
/// The third element is a click-through URL (PR events). Returns `None` for
/// unknown event types (web returns null). `estimate_scale` = the team's
/// `estimation_type`, which decides how an `estimate_changed` value reads
/// (EXP-630).
#[cfg(test)]
fn event_phrase(
    event: &IssueEvent,
    user_map: &HashMap<String, User>,
    label_map: &HashMap<String, Label>,
    board_map: &HashMap<String, Board>,
    statuses: &[domain::rows::IssueStatusRow],
    estimate_scale: &str,
) -> Option<(EventGlyph, String, Option<String>)> {
    event_phrase_with(event, user_map, label_map, board_map, statuses, estimate_scale, &[])
}

/// [`event_phrase`] with the synced agents an agent assignee (#EXP-1383
/// `toAgentId`, `assigned Sloppy`) resolves against.
fn event_phrase_with(
    event: &IssueEvent,
    user_map: &HashMap<String, User>,
    label_map: &HashMap<String, Label>,
    board_map: &HashMap<String, Board>,
    statuses: &[domain::rows::IssueStatusRow],
    estimate_scale: &str,
    agents: &[AgentActorRow],
) -> Option<(EventGlyph, String, Option<String>)> {
    let payload = event.payload.as_ref();
    let payload_str = |key: &str| -> Option<String> {
        payload
            .and_then(|value| value.get(key))
            .and_then(|value| match value {
                serde_json::Value::String(s) => Some(s.clone()),
                serde_json::Value::Number(n) => Some(n.to_string()),
                serde_json::Value::Bool(b) => Some(b.to_string()),
                _ => None,
            })
    };

    match event.kind.as_deref()? {
        "status_changed" => {
            // EXP-314: the payload now carries the human NAMES of the status
            // rows (`fromName`/`toName`) alongside the legacy enum anchors.
            // Prefer them — a custom status has no enum value to munge — and
            // fall back to the anchor munge for rows written before EXP-314.
            // ×4: the rows' DISPLAY names ("In Progress"), never the munged
            // enum — a pre-EXP-314 row resolves its anchor (or status id)
            // against the team's rows.
            let to = status_display_name(
                payload_str("toName"),
                payload_str("toStatusId"),
                payload_str("to"),
                statuses,
            )
            .unwrap_or_default();
            let from = status_display_name(
                payload_str("fromName"),
                payload_str("fromStatusId"),
                payload_str("from"),
                statuses,
            );
            let phrase = match from {
                Some(from) if !from.is_empty() && !to.is_empty() => {
                    format!("changed status from {from} to {to}")
                }
                _ => format!("changed status to {to}"),
            };
            // EXP-525: lead with the TARGET status's real colored icon —
            // resolved from the payload's `toStatusId` (or the legacy anchor)
            // against the team vocabulary, like every status surface.
            let anchor = domain::IssueStatus::from_wire(&payload_str("to").unwrap_or_default());
            let status = crate::queries::resolve_status_ref(
                payload_str("toStatusId").as_deref(),
                anchor,
                statuses,
            );
            Some((EventGlyph::Status(status), phrase, None))
        }
        // #EXP-1383: an agent assignee rides `toAgentId` (`assigned
        // Sloppy`); a row that is gone reads `an agent` (web parity).
        "assignee_changed" if payload_str("toAgentId").is_some_and(|id| !id.is_empty()) => {
            let agent_id = payload_str("toAgentId").unwrap_or_default();
            let name = agents
                .iter()
                .find(|agent| agent.id == agent_id)
                .map(|agent| agent.name.clone())
                .unwrap_or_else(|| AGENT_FALLBACK_NAME.to_string());
            Some((EventGlyph::Plain(registry::EVENT_ASSIGNEE_CHANGED), format!("assigned {name}"), None))
        }
        "assignee_changed" => match payload_str("to") {
            // `payload.to` can reference a user the viewer can't see (the
            // users shape only exposes co-members) — still an assignment,
            // not a removal (web comment, verbatim).
            Some(to_id) => {
                let name = user_map
                    .get(&to_id)
                    .map(|user| comments::author_label(Some(user)))
                    .unwrap_or_else(|| "someone".to_string());
                Some((EventGlyph::Plain(registry::EVENT_ASSIGNEE_CHANGED), format!("assigned {name}"), None))
            }
            None => Some((
                EventGlyph::Plain(registry::EVENT_ASSIGNEE_CHANGED),
                "removed the assignee".to_string(),
                None,
            )),
        },
        kind @ ("label_added" | "label_removed") => {
            let label_name = payload_str("labelId")
                .and_then(|id| label_map.get(&id).map(|label| label.name.clone()))
                .unwrap_or_else(|| "a label".to_string());
            let verb = if kind == "label_added" { "added" } else { "removed" };
            Some((EventGlyph::Plain(registry::EVENT_LABEL_ADDED), format!("{verb} label {label_name}"), None))
        }
        "board_moved" => {
            // EXP-57 (web `EventRow` parity): from/to board names resolve
            // from the synced boards; a deleted source degrades generically
            // and the payload's fromIdentifier keeps the row useful.
            let board_name = |key: &str| {
                payload_str(key).and_then(|id| board_map.get(&id).map(|p| p.name.clone()))
            };
            let from =
                board_name("fromBoardId").unwrap_or_else(|| "another board".to_string());
            let to = board_name("toBoardId").unwrap_or_else(|| "this board".to_string());
            let phrase = match payload_str("fromIdentifier") {
                Some(identifier) => format!("moved this from {from} ({identifier}) to {to}"),
                None => format!("moved this from {from} to {to}"),
            };
            Some((EventGlyph::Plain(registry::EVENT_BOARD_MOVED), phrase, None))
        }
        "pr_opened" => {
            let url = payload_str("prUrl");
            let phrase = match payload_str("prNumber") {
                Some(number) => format!("opened pull request #{number}"),
                None => "opened a pull request".to_string(),
            };
            Some((EventGlyph::Plain(registry::PR_OPEN), phrase, url))
        }
        "pr_merged" => {
            let url = payload_str("prUrl");
            let number = payload_str("prNumber")
                .or_else(|| url.as_deref().and_then(pr_number_from_url));
            let phrase = match number {
                Some(number) => format!("merged pull request #{number}"),
                None => "merged the pull request".to_string(),
            };
            Some((EventGlyph::Plain(registry::PR_MERGED), phrase, url))
        }
        // EXP-530: the from→to pair the server writes in
        // `finalizeIssueUpdateInTx` — both sides capitalized, a cleared
        // priority reads "None" (web `priorityLabel` parity).
        "priority_changed" => {
            let from = priority_label(payload_str("from"));
            let to = priority_label(payload_str("to"));
            Some((
                EventGlyph::Plain(registry::EVENT_PRIORITY_CHANGED),
                format!("changed priority from {from} to {to}"),
                None,
            ))
        }
        // EXP-630: "set the estimate to L" / "removed the estimate", on the
        // team's scale (`domain::issue_estimate`, fixture-locked ×4).
        "estimate_changed" => Some((
            EventGlyph::Plain(registry::EVENT_ESTIMATE_CHANGED),
            domain::issue_estimate::estimate_event_phrase(
                payload.unwrap_or(&serde_json::Value::Null),
                estimate_scale,
            ),
            None,
        )),
        // FEED-87: ×4 "changed the title to {to}".
        "title_changed" => Some((
            EventGlyph::Plain(registry::EVENT_TITLE_CHANGED),
            format!("changed the title to {}", payload_str("to").unwrap_or_default()),
            None,
        )),
        // EXP-736: the relation phrases live in `domain::relations` — ONE
        // table for all four clients, keyed on the payload's per-side
        // `direction` and the contract's label slices.
        kind @ ("relation_added" | "relation_removed") => {
            let phrase = domain::relations::event_phrase(
                kind,
                payload.unwrap_or(&serde_json::Value::Null),
            )?;
            let glyph = if kind == "relation_added" {
                registry::EVENT_RELATION_ADDED
            } else {
                registry::EVENT_RELATION_REMOVED
            };
            Some((EventGlyph::Plain(glyph), phrase, None))
        }
        // EXP-530: `created` rows exist as the event-trigger substrate —
        // the issue header already shows creation, so every client suppresses
        // them here (web `EventRow` returns null on the same arm).
        "created" => None,
        _ => None,
    }
}

/// #EXP-1383: an agent assignee whose row is gone (deleted, or not synced).
const AGENT_FALLBACK_NAME: &str = "an agent";

/// The event row's actor (#EXP-1383 `issue_actor`): the AGENT's name when an
/// agent's session acted, else the member's, else `Someone`.
fn event_actor_name(event: &IssueEvent, user_map: &HashMap<String, User>, agents: &[AgentActorRow]) -> String {
    match domain::agent_settings::issue_actor(
        event.actor_agent_id.as_deref(),
        event.actor_user_id.as_deref(),
        agents,
    ) {
        Some(IssueActor::Agent(agent)) => agent.name,
        Some(IssueActor::User(id)) => comments::user_label(&id, user_map.get(&id)),
        None => "Someone".to_string(),
    }
}

/// One compact single-line activity entry (web `EventRow`): icon + "Actor
/// did-something" in muted text with the actor emphasized. PR events carry a
/// link — the row opens it in the browser (EXP-33).
#[allow(clippy::too_many_arguments)] // the rail flags ride along, web parity
fn event_row(
    event: &IssueEvent,
    user_map: &HashMap<String, User>,
    label_map: &HashMap<String, Label>,
    board_map: &HashMap<String, Board>,
    statuses: &[domain::rows::IssueStatusRow],
    estimate_scale: &str,
    agents: &[AgentActorRow],
    now_epoch: i64,
    line_above: bool,
    line_below: bool,
    cx: &App,
) -> Option<gpui::AnyElement> {
    let (glyph, phrase, link) =
        event_phrase_with(event, user_map, label_map, board_map, statuses, estimate_scale, agents)?;
    // EXP-723: the row reads "Actor did X · 2 days ago" on web and desktop.
    let time = event
        .created_at
        .as_deref()
        .map(|at| comments::relative_time(at, now_epoch))
        .unwrap_or_default();
    let actor_name = event_actor_name(event, user_map, agents);

    // EXP-1324: the row's text IS a Trace line at size sm (web `EventRow`):
    // the sentence its title (the actor in medium foreground, truncating),
    // the relative time its description (EXP-723: every event line ends in
    // its own time). The glyph stays the rail's MARKER in the shared gutter
    // (EXP-698 round 5), so the rail stays whole.
    //
    // The truncating title needs a DEFINITE width all the way down the chain
    // (EXP-175): w_full row → flex_1 title → its own nowrap ellipsis.
    let g = steer::trace::geometry::SM;
    let muted = cx.theme().muted_foreground;
    let content = h_flex()
        .w_full()
        .py_1()
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .h(px(g.line_height))
                .gap(px(g.gap))
                .items_center()
                .text_size(px(g.font_size))
                .line_height(px(g.line_height))
                .text_color(muted)
                .child(
                    h_flex()
                        .gap_1()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(cx.theme().foreground)
                                .whitespace_nowrap()
                                .flex_shrink_0()
                                .child(SharedString::from(actor_name)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .when(link.is_some(), |el| el.text_color(cx.theme().link))
                                .child(SharedString::from(phrase)),
                        ),
                )
                .when(!time.is_empty(), |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_color(muted.opacity(steer::trace::geometry::DESCRIPTION_ALPHA))
                            .child(SharedString::from(time.clone())),
                    )
                }),
        )
        .into_any_element();

    // The event glyph renders `xsmall` — 14px, the marker size the rail
    // breaks around.
    let mut row = timeline_row(
        glyph.render(cx).flex_shrink_0().into_any_element(),
        14.,
        0.,
        line_above,
        line_below,
        content,
    )
    .id(SharedString::from(format!("issue-event-{}", event.id)));

    if let Some(link) = link {
        row = row.cursor_pointer().on_click(move |_, _, _| {
            if let Err(error) = api::opener::open_in_browser(&link) {
                log::warn!("[ui] timeline: open PR link failed: {error}");
            }
        });
    }
    Some(row.into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Desktop 0.14.16 aborted on EVERY issue open: the composer's emoji
    /// button read the timeline back through `cx.entity().read(cx)` while
    /// `render` held the entity's lease (gpui `double_lease_panic`). No synced
    /// issue is needed to reproduce — the composer row renders regardless —
    /// so this draws a bare timeline under an empty Store and must not panic.
    #[gpui::test]
    async fn a_bare_timeline_renders_without_a_double_lease(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            let store = Store::open(cx, None, None);
            cx.set_global(store);
        });
        let (view, cx) = cx.add_window_view(|window, cx| IssueTimeline::new(window, cx));
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        }
        // Open the composer's picker and draw again: the Edit/Composer open
        // flags ride the same `&self` path.
        cx.update(|_window, cx| {
            view.update(cx, |view, cx| {
                view.set_emoji_open(PendingScope::Composer, true, cx);
            });
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        view.read_with(cx, |view, _| {
            assert!(view.emoji_open(PendingScope::Composer));
        });
    }

    /// SLOP-4: the "Reply to reporter" pill is per message. A send turns it
    /// back OFF, so the next comment on the issue stays internal.
    #[gpui::test]
    async fn a_composer_send_turns_the_reporter_pill_off(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            let store = Store::open(cx, None, None);
            cx.set_global(store);
        });
        let (view, cx) = cx.add_window_view(|window, cx| IssueTimeline::new(window, cx));
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.set_reporter(
                    Some(ReporterContact {
                        name: "Ada".to_string(),
                        has_email: true,
                        avatar_key: Some("Ada".to_string()),
                    }),
                    window,
                    cx,
                );
                view.toggle_reply_to_reporter(window, cx);
            });
        });
        view.read_with(cx, |view, _| assert!(view.reply_to_reporter));
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                let composer = view.composer.clone();
                let sent = ComposerContent { text: String::new(), attachments: Vec::new() };
                view.settle_sent(PendingScope::Composer, &composer, &sent, window, cx);
            });
        });
        view.read_with(cx, |view, _| assert!(!view.reply_to_reporter));
    }

    /// EXP-1543 (`composer-send.json`): a landed comment clears the bottom
    /// composer only if it still holds exactly what was sent, and takes out
    /// only the sent picks.
    #[gpui::test]
    async fn a_landed_comment_clears_only_what_it_sent(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            let store = Store::open(cx, None, None);
            cx.set_global(store);
        });
        let (view, cx) = cx.add_window_view(|window, cx| IssueTimeline::new(window, cx));
        let pick = |key: u64| PendingCommentAttachment {
            key,
            path: PathBuf::from(format!("/tmp/{key}.txt")),
            filename: format!("{key}.txt"),
            content_type: "text/plain".to_string(),
            is_image: false,
            uploaded_id: None,
            error: None,
        };
        let settle = |view: &Entity<IssueTimeline>, typed: &str, sent: &str, cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    let composer = view.composer.clone();
                    composer.update(cx, |input, cx| input.set_value(typed.to_string(), window, cx));
                    let sent = ComposerContent { text: sent.to_string(), attachments: vec!["1".to_string()] };
                    view.settle_sent(PendingScope::Composer, &composer, &sent, window, cx);
                });
            });
        };
        cx.update(|_, cx| view.update(cx, |view, _| view.pending_attachments = vec![pick(1), pick(2)]));
        settle(&view, "ship it and then the docs", "ship it", cx);
        view.read_with(cx, |view, cx| {
            assert_eq!(view.composer.read(cx).value().to_string(), "ship it and then the docs");
            assert_eq!(view.pending_attachments.iter().map(|item| item.key).collect::<Vec<_>>(), vec![2]);
        });
        settle(&view, "ship it", "ship it", cx);
        view.read_with(cx, |view, cx| assert_eq!(view.composer.read(cx).value().to_string(), ""));
    }

    /// The separator must vanish with the time — `relative_time` returns `""`
    /// for a missing/unparseable `created_at`, and a dangling " · " is what
    /// the iOS `time.isEmpty` branch exists to prevent.
    #[test]
    fn created_phrase_drops_the_separator_without_a_time() {
        assert_eq!(created_phrase(""), "created the issue");
        assert_eq!(
            created_phrase("2 hours ago"),
            "created the issue · 2 hours ago"
        );
        // EXP-723: every event row wears the same suffix, same rule.
        assert_eq!(with_time("added label bug", ""), "added label bug");
        assert_eq!(
            with_time("added label bug", "2 days ago"),
            "added label bug · 2 days ago"
        );
    }

    fn event(kind: &str, payload: serde_json::Value) -> IssueEvent {
        serde_json::from_value(json!({
            "id": "e-1",
            "issue_id": "i-1",
            "type": kind,
            "payload": payload,
            "created_at": "2026-07-03T10:00:00Z"
        }))
        .unwrap()
    }

    fn users_with(name: &str) -> HashMap<String, User> {
        let user: User =
            serde_json::from_value(json!({ "id": "u-1", "name": name })).unwrap();
        HashMap::from([("u-1".to_string(), user)])
    }

    /// #EXP-1383 (agent-settings.json `actor`): an agent's session acted →
    /// the AGENT's name with the same per-type copy; an agent assignee reads
    /// `assigned Sloppy`, a gone one `assigned an agent`.
    #[test]
    fn agent_actors_and_assignees_read_the_agents_name() {
        let users = users_with("Ada");
        let agents = vec![AgentActorRow {
            id: "g-1".into(),
            name: "Sloppy".into(),
            icon: Some("bot".into()),
            color: Some("#22c55e".into()),
        }];
        let mut status = event("status_changed", json!({ "to": "done" }));
        status.actor_user_id = Some("u-1".into());
        assert_eq!(event_actor_name(&status, &users, &agents), "Ada", "no agent → the member");
        status.actor_agent_id = Some("g-1".into());
        assert_eq!(event_actor_name(&status, &users, &agents), "Sloppy");
        status.actor_agent_id = Some("g-9".into());
        assert_eq!(event_actor_name(&status, &users, &agents), "Ada", "an unsynced agent falls back to the member");
        status.actor_user_id = None;
        assert_eq!(event_actor_name(&status, &users, &agents), "Someone");

        let none = HashMap::new();
        let assigned = event("assignee_changed", json!({ "from": null, "to": null, "toAgentId": "g-1" }));
        let (_, phrase, _) =
            event_phrase_with(&assigned, &users, &none, &HashMap::new(), &[], "fibonacci", &agents).unwrap();
        assert_eq!(phrase, "assigned Sloppy");
        let (_, phrase, _) =
            event_phrase_with(&assigned, &users, &none, &HashMap::new(), &[], "fibonacci", &[]).unwrap();
        assert_eq!(phrase, "assigned an agent");
        let cleared = event("assignee_changed", json!({ "from": null, "fromAgentId": "g-1", "to": null }));
        let (_, phrase, _) =
            event_phrase_with(&cleared, &users, &none, &HashMap::new(), &[], "fibonacci", &agents).unwrap();
        assert_eq!(phrase, "removed the assignee");
    }

    #[test]
    fn event_phrases_mirror_web_event_row() {
        let users = users_with("Ada");
        let labels: HashMap<String, Label> = HashMap::from([(
            "l-1".to_string(),
            serde_json::from_value(json!({ "id": "l-1", "team_id": "w", "name": "bug" }))
                .unwrap(),
        )]);
        let boards: HashMap<String, Board> = HashMap::new();

        let (_, phrase, _) = event_phrase(
            &event("status_changed", json!({ "to": "in_progress" })),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "changed status to In Progress", "the row display name, not the munge");

        // The server payload carries from+to (issues.ts) — show both (EXP-33).
        let (_, phrase, _) = event_phrase(
            // EXP-685: `todo` is retired, but a historic row still reads
            // "Todo" (the retired-label table).
            &event("status_changed", json!({ "from": "todo", "to": "in_progress" })),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "changed status from Todo to In Progress");

        // EXP-314: a status-row payload renders the ROW NAMES (a custom status
        // has no enum value to munge), and a missing `fromName` still falls
        // back to the anchor munge.
        let (_, phrase, _) = event_phrase(
            &event(
                "status_changed",
                json!({
                    "from": "in_progress",
                    "to": "in_progress",
                    "fromStatusId": "s-1",
                    "toStatusId": "s-2",
                    "fromName": "Building",
                    "toName": "In QA"
                }),
            ),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "changed status from Building to In QA");

        let (_, phrase, _) = event_phrase(
            &event("status_changed", json!({ "to": "in_progress", "toName": "In QA" })),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "changed status to In QA");

        let (_, phrase, _) = event_phrase(
            &event("assignee_changed", json!({ "to": "u-1" })),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "assigned Ada");

        // Assigning an invisible user is still an assignment (web comment).
        let (_, phrase, _) = event_phrase(
            &event("assignee_changed", json!({ "to": "u-ghost" })),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "assigned someone");

        let (_, phrase, _) = event_phrase(
            &event("assignee_changed", json!({})),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "removed the assignee");

        let (_, phrase, _) = event_phrase(
            &event("label_added", json!({ "labelId": "l-1" })),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "added label bug");

        let (_, phrase, _) = event_phrase(
            &event("label_removed", json!({ "labelId": "gone" })),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "removed label a label");

        let (_, phrase, link) = event_phrase(
            &event("pr_opened", json!({})),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "opened a pull request");
        assert_eq!(link, None);

        let (_, phrase, link) = event_phrase(
            &event("pr_merged", json!({})),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "merged the pull request");
        assert_eq!(link, None);

        // EXP-530: both priority sides capitalize; a cleared side reads
        // "None" (web `priorityLabel`).
        let (_, phrase, _) = event_phrase(
            &event("priority_changed", json!({ "from": "low", "to": "urgent" })),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "changed priority from Low to Urgent");

        let (_, phrase, _) = event_phrase(
            &event("priority_changed", json!({ "to": "high" })),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "changed priority from None to High");

        // EXP-630: the estimate phrase reads on the TEAM's scale — the same
        // point value is "L" on t-shirt and "5 points" on fibonacci; a
        // cleared (or missing) `to` reads "removed the estimate".
        let (glyph, phrase, _) = event_phrase(
            &event("estimate_changed", json!({ "from": null, "to": 5 })),
            &users,
            &labels,
            &boards,
            &[],
            "tshirt",
        )
        .unwrap();
        assert_eq!(phrase, "set the estimate to L");
        // `ExpIcon` carries no `PartialEq` — glyphs compare by asset path.
        use gpui_component::IconNamed as _;
        let EventGlyph::Plain(icon) = glyph else {
            panic!("estimate rows lead with a plain registry glyph");
        };
        assert_eq!(icon.path(), registry::EVENT_ESTIMATE_CHANGED.path());

        let (_, phrase, _) = event_phrase(
            &event("estimate_changed", json!({ "from": null, "to": 5 })),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "set the estimate to 5 points");

        let (_, phrase, _) = event_phrase(
            &event("estimate_changed", json!({ "from": 5, "to": null })),
            &users,
            &labels,
            &boards,
            &[],
            "tshirt",
        )
        .unwrap();
        assert_eq!(phrase, "removed the estimate");

        // FEED-87: a rename reads with the new title.
        let (_, phrase, _) = event_phrase(
            &event("title_changed", json!({ "from": "Old", "to": "New title" })),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "changed the title to New title");

        // EXP-530: `created` is suppressed on every client — the issue header
        // already says who filed it.
        assert!(event_phrase(
            &event("created", json!({ "status": "todo", "source": "user" })),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .is_none());

        // EXP-736: the two relation phrases, per side (the payload's
        // `direction`), byte-identical to the web `relationEventPhrase`.
        let (_, phrase, _) = event_phrase(
            &event(
                "relation_added",
                json!({
                    "type": "blocks",
                    "relatedIssueId": "i-3",
                    "relatedIdentifier": "EXP-3",
                    "direction": "forward",
                    "source": "user"
                }),
            ),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "marked as blocks EXP-3");

        let (_, phrase, _) = event_phrase(
            &event(
                "relation_removed",
                json!({
                    "type": "blocks",
                    "relatedIdentifier": "EXP-3",
                    "direction": "inverse"
                }),
            ),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "no longer blocked by EXP-3");

        let (_, phrase, _) = event_phrase(
            &event(
                "relation_added",
                json!({
                    "type": "related",
                    "relatedIdentifier": "EXP-12",
                    "direction": "forward",
                    "source": "reference"
                }),
            ),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "added related issue EXP-12");

        // A relation payload with no identifier still renders — it names
        // "an issue", exactly like the web `relationEventPhrase`.
        let (_, phrase, _) = event_phrase(
            &event("relation_added", json!({ "type": "blocks" })),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "marked as blocks an issue");

        // An unknown type reads as the symmetric `related` (web fallback).
        let (_, phrase, _) = event_phrase(
            &event(
                "relation_added",
                json!({ "type": "something_new", "relatedIdentifier": "EXP-3" }),
            ),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "added related issue EXP-3");

        // A payload-less relation row degrades to both fallbacks at once.
        let (_, phrase, _) = event_phrase(
            &event("relation_removed", json!({})),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "removed related issue an issue");

        // Unknown event type renders nothing (web returns null).
        assert!(event_phrase(
            &event("something_new", json!({})),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .is_none());
    }

    #[test]
    fn pr_events_surface_number_and_link() {
        let users = HashMap::new();
        let labels = HashMap::new();
        let boards = HashMap::new();

        // pr_opened payload: { prUrl, prNumber, branch } (pr-sync.ts).
        let (_, phrase, link) = event_phrase(
            &event(
                "pr_opened",
                json!({
                    "prUrl": "https://github.com/o/r/pull/42",
                    "prNumber": 42,
                    "branch": "exp/EXP-33"
                }),
            ),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "opened pull request #42");
        assert_eq!(link.as_deref(), Some("https://github.com/o/r/pull/42"));

        // pr_merged payload carries only prUrl — the number is derived.
        let (_, phrase, link) = event_phrase(
            &event("pr_merged", json!({ "prUrl": "https://github.com/o/r/pull/42" })),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "merged pull request #42");
        assert_eq!(link.as_deref(), Some("https://github.com/o/r/pull/42"));

        assert_eq!(pr_number_from_url("https://x/pull/7/"), Some("7".into()));
        assert_eq!(pr_number_from_url("https://x/pull/abc"), None);
        assert_eq!(pr_number_from_url(""), None);
    }

    #[test]
    fn board_moved_resolves_names_and_degrades_gracefully() {
        let users = HashMap::new();
        let labels = HashMap::new();
        let alpha: Board = serde_json::from_value(json!({
            "id": "p-1", "team_id": "w-1", "name": "Alpha"
        }))
        .unwrap();
        let beta: Board = serde_json::from_value(json!({
            "id": "p-2", "team_id": "w-1", "name": "Beta"
        }))
        .unwrap();
        let boards = HashMap::from([("p-1".to_string(), alpha), ("p-2".to_string(), beta)]);

        // EXP-57 payload (issues.ts move): both boards synced → web parity.
        let (_, phrase, _) = event_phrase(
            &event(
                "board_moved",
                json!({
                    "fromBoardId": "p-1",
                    "toBoardId": "p-2",
                    "fromIdentifier": "EXP-42",
                    "toIdentifier": "ABC-17"
                }),
            ),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "moved this from Alpha (EXP-42) to Beta");

        // A deleted/unsynced source degrades generically; the retired
        // identifier keeps the row useful (web fallback).
        let (_, phrase, _) = event_phrase(
            &event(
                "board_moved",
                json!({
                    "fromBoardId": "gone",
                    "toBoardId": "p-2",
                    "fromIdentifier": "EXP-42"
                }),
            ),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "moved this from another board (EXP-42) to Beta");

        // Empty payload never panics.
        let (_, phrase, _) = event_phrase(
            &event("board_moved", json!({})),
            &users,
            &labels,
            &boards,
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "moved this from another board to this board");
    }

    /// EXP-33 regression: the store binds jsonb payloads as JSON TEXT
    /// (`bind_value`) and hydration rewraps TEXT as `Value::String`
    /// (`row_to_map`) — without the `tolerant_opt_json` re-parse the payload
    /// reaches the timeline as a STRING and "changed status to ‹blank›"
    /// renders. This pushes an event through the REAL SQLite store round-trip;
    /// constructing payloads directly (like the tests above) misses it.
    #[test]
    fn payload_survives_the_sqlite_store_round_trip() {
        use sync::protocol::{RowKey, ShapeMessage};

        let dir = std::env::temp_dir().join(format!(
            "exp-ui-timeline-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let store = sync::store::ShapeStore::open(&dir.join("sync.sqlite")).unwrap();
        let spec = sync::shapes::shape_by_name("issue_events").unwrap();

        let value = json!({
            "id": "e-rt",
            "issue_id": "i-1",
            "type": "status_changed",
            "payload": { "from": "todo", "to": "in_progress" },
            "created_at": "2026-07-03T10:00:00Z"
        });
        store
            .apply_batch(
                spec,
                &[ShapeMessage::Insert {
                    key: RowKey::Single("e-rt".into()),
                    value: value.as_object().cloned().unwrap(),
                }],
                None,
            )
            .unwrap();

        let map = store
            .read_by_key(spec, &RowKey::Single("e-rt".into()))
            .unwrap()
            .expect("row round-trips");
        let hydrated: IssueEvent =
            serde_json::from_value(serde_json::Value::Object(map)).unwrap();

        let payload = hydrated.payload.as_ref().expect("payload present");
        assert!(
            payload.is_object(),
            "payload must hydrate as a JSON object, got {payload:?}"
        );
        let (_, phrase, _) = event_phrase(
            &hydrated,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &[],
            "fibonacci",
        )
        .unwrap();
        assert_eq!(phrase, "changed status from Todo to In Progress");

        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-741: replies group under their parent in time order, an orphan
    /// reply surfaces as a top-level card, and nothing nests under itself.
    #[test]
    fn nest_comments_groups_replies_and_surfaces_orphans() {
        let row = |id: &str, parent: Option<&str>, at: &str| -> Comment {
            serde_json::from_value(json!({
                "id": id, "issue_id": "i-1", "parent_id": parent, "created_at": at
            }))
            .unwrap()
        };
        let nested = nest_comments(vec![
            row("a", None, "2026-07-03T10:00:00Z"),
            row("a2", Some("a"), "2026-07-03T12:00:00Z"),
            row("b", None, "2026-07-03T11:00:00Z"),
            row("a1", Some("a"), "2026-07-03T11:30:00Z"),
            row("orphan", Some("gone"), "2026-07-03T13:00:00Z"),
            row("self", Some("self"), "2026-07-03T14:00:00Z"),
        ]);
        let top: Vec<&str> = nested.top_level.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(top, vec!["a", "b", "orphan", "self"]);
        let replies: Vec<&str> = nested.replies_by_parent["a"]
            .iter()
            .map(|c| c.id.as_str())
            .collect();
        assert_eq!(replies, vec!["a1", "a2"]);
        assert_eq!(nested.replies_by_parent.len(), 1);
    }

    #[test]
    fn timeline_items_sort_by_created_at_across_kinds() {
        let comment: Comment = serde_json::from_value(json!({
            "id": "c-1", "issue_id": "i-1", "created_at": "2026-07-03T12:00:00Z"
        }))
        .unwrap();
        let earlier = event("pr_opened", json!({}));
        let mut items = [
            TimelineItem::Comment(comment),
            TimelineItem::Event(earlier),
        ];
        items.sort_by_key(TimelineItem::at);
        assert!(matches!(items[0], TimelineItem::Event(_)));
        assert!(matches!(items[1], TimelineItem::Comment(_)));
    }
}
