//! EXP-771 — the inline "New sub-issue" composer: a card under the parent's
//! description holding the borderless title input (Tab jumps to the
//! description, Enter submits), the §4.5 WYSIWYG editor in staging mode with
//! its attach handlers and file rail, the shared
//! [`crate::issue_draft::IssueDraft`] chip row, the capsule submit, which
//! uploads the images and files and then creates the issue with them
//! (`issue_draft::spawn_create`, which waits for the created row to become
//! visible in the synced collection).
//!
//! A ghost ✕ in the card's top-right closes it, Escape closes it too, and a
//! successful create CLEARS and stays open (filing sub-issues comes in runs).
//!
//! EXP-1170: the create-issue DIALOG presentation is gone — "New issue" is a
//! page now ([`crate::issue_draft_screen`], backed by an issue DRAFT through
//! [`crate::draft_editor`]). A sub-issue card only makes one to upload its
//! images and files onto, on submit.

use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    div, px, AnyElement, App, AppContext as _, ClickEvent, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, InputState},
    ActiveTheme as _, Disableable as _, Icon, Sizable as _,
};

use domain::rows::Issue;
use sync::Store;

use crate::attachments_row;
use crate::controls::{glass_input, WebControl as _};
use crate::icons::registry;
use crate::markdown::image_paste::{markdown_for_save, StagedImage};
use crate::wysiwyg::WysiwygDescription;

/// What an [`IssueComposer`] tells its host.
pub(crate) enum IssueComposerEvent {
    /// Escape, or the card's ✕ — the host drops the composer.
    Cancelled,
    /// A child issue exists and has synced — the relations block above the
    /// composer already carries it, so the host only has to repaint. The
    /// composer stays open, cleared and re-focused.
    Created,
}

/// EXP-335: one NON-image file queued via the toolbar's attach button — web
/// `draftFiles` parity. Bytes are read (and size-capped) at pick time, then
/// uploaded on submit, before `issues.create`.
#[derive(Clone)]
struct StagedDraftFile {
    /// Process-local chip key (element ids + removal).
    key: u64,
    filename: String,
    content_type: String,
    bytes: std::sync::Arc<Vec<u8>>,
    /// EXP-1247: picked through the rail's "Attach file" (an image included):
    /// uploaded `as_file`, so it stays a Files row and never inlines.
    as_file: bool,
    /// Its id once it is up: a second try sends only the rest.
    uploaded_id: Option<String>,
}

/// One thing a submit sends before the issue exists.
enum Upload {
    Image(StagedImage),
    File(StagedDraftFile),
}

pub(crate) struct IssueComposer {
    /// The board the issue is filed onto — the parent's, and only the
    /// FALLBACK: the parent's board is re-read at create time
    /// ([`Self::target_board_id`]), since the composer can outlive a board
    /// move made anywhere. A sub-issue on another board would be a move, not
    /// a create (web parity).
    board_id: String,
    /// The parent this files a child under. EXP-760 — the relation is
    /// inserted in the create's OWN transaction, so the row appears under
    /// "Sub-issues" with the issue itself rather than one Electric round trip
    /// later.
    parent_id: String,

    title: Entity<InputState>,
    /// The §4.5 block editor in STAGING mode: pasted images stay `draft://`
    /// blocks until submit resolves them.
    description: Entity<WysiwygDescription>,
    /// EXP-760: the status/priority/assignee/labels/due state and its chips.
    draft: Entity<crate::issue_draft::IssueDraft>,
    /// EXP-335: non-image files, uploaded on submit.
    staged_files: Vec<StagedDraftFile>,
    /// The issue draft the files and pictures went up onto: the create
    /// consumes it, a dismissed composer deletes it.
    upload_draft: Option<String>,
    /// The toast about files that did not upload: the next submit takes it down.
    failed_toast: Option<crate::toast::ShownToast>,
    next_staged_file_key: u64,
    submitting: bool,
    /// The card is gone: a submit under way goes on, and tells of a failure
    /// until the person has seen it.
    closed: bool,
    /// The last create got no answer: the next one checks first whether the
    /// issue is there.
    unanswered: bool,
    focused_once: bool,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<IssueComposerEvent> for IssueComposer {}

impl IssueComposer {
    /// The INLINE sub-issue card under `parent`'s description.
    pub(crate) fn inline(
        parent: &Issue,
        team_id: String,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> Self {
        let title = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Sub-issue title")
        });
        // Shared configured-editor constructor (§4.5): completion + pills
        // scoped to this team, upload staged (`upload_issue = None`).
        let description = crate::description_editor::build_wysiwyg_editor(
            Some(team_id.clone()),
            None,
            "Add description...",
            "",
            None,
            window,
            cx,
        );
        // EXP-335/EXP-1247: the rail's "Attach file" queues EVERY pick (an
        // image included) as a FILE for the submit (web
        // draftFiles parity); a drop's non-image files queue plainly, its
        // images embed inline via the editor itself.
        {
            let composer = cx.entity().downgrade();
            let composer_file = composer.clone();
            description.update(cx, |description, _| {
                description.set_attach_handler(Rc::new(move |paths, window, cx| {
                    let Some(composer) = composer.upgrade() else {
                        return;
                    };
                    composer.update(cx, |this, cx| this.stage_files(paths, false, window, cx));
                }));
                description.set_attach_as_file_handler(Rc::new(move |paths, window, cx| {
                    let Some(composer) = composer_file.upgrade() else {
                        return;
                    };
                    composer.update(cx, |this, cx| this.stage_files(paths, true, window, cx));
                }));
            });
        }
        let draft = cx.new(|cx| crate::issue_draft::IssueDraft::new(team_id, window, cx));

        let mut subscriptions = Vec::new();
        // The chips live on the draft entity — repaint when a pick lands.
        subscriptions.push(cx.observe(&draft, |_, _, cx| cx.notify()));
        subscriptions.push(cx.subscribe_in(
            &title,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                // Enter in the (single-line) title submits, like the web form.
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                // Title emptiness drives the submit button's disabled state.
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        ));
        // Re-render on every editor change so the submit gating tracks the
        // live description.
        subscriptions.push(cx.observe(&description, |_, _, cx| cx.notify()));

        Self {
            board_id: parent.board_id.clone(),
            parent_id: parent.id.clone(),
            title,
            description,
            draft,
            staged_files: Vec::new(),
            upload_draft: None,
            failed_toast: None,
            next_staged_file_key: 0,
            submitting: false,
            closed: false,
            unanswered: false,
            focused_once: false,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// The board the create actually targets: the PARENT's board as of now.
    /// The card is captured once when it opens, and a parent moved to
    /// another board in between (by a teammate, or from this very window)
    /// would otherwise file its child onto the old one. The captured value
    /// stays the fallback for a parent that is not synced.
    fn target_board_id(&self, cx: &App) -> String {
        Store::global(cx)
            .collections()
            .issues
            .read(cx)
            .get(&self.parent_id)
            .map(|parent| parent.board_id.clone())
            .unwrap_or_else(|| self.board_id.clone())
    }

    // -- staged files ----------------------------------------------------------

    /// EXP-335: read picked non-image files off the foreground (read_any_file
    /// enforces the 50 MB cap) and queue them for the submit; an
    /// unreadable/oversize pick is the toast.
    fn stage_files(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        as_file: bool,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        for path in paths {
            cx.spawn_in(window, async move |this, cx| {
                let picked = path.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { crate::markdown::read_any_file(&picked) })
                    .await;
                this.update_in(cx, |this, window, cx| {
                    match result {
                        Ok((filename, content_type, bytes)) => {
                            let key = this.next_staged_file_key;
                            this.next_staged_file_key += 1;
                            this.staged_files.push(StagedDraftFile {
                                key,
                                filename,
                                content_type,
                                bytes: std::sync::Arc::new(bytes),
                                as_file,
                                uploaded_id: None,
                            });
                        }
                        Err(error) => {
                            crate::toast::show(crate::action_error::failed_attach(&path, &error), window, cx);
                        }
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    // -- submit ----------------------------------------------------------------

    pub(crate) fn submit(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let title = self.title.read(cx).value().trim().to_string();
        if title.is_empty() || self.submitting {
            return;
        }

        let staged_images = self.description.read(cx).staged_images(cx);
        let markdown = self.description.read(cx).markdown(cx);
        let uploads: Vec<Upload> = staged_images
            .into_iter()
            // A picture the person deleted again has nothing to send.
            .filter(|image| markdown.contains(&image.draft_url))
            .map(Upload::Image)
            .chain(self.staged_files.iter().filter(|file| file.uploaded_id.is_none()).cloned().map(Upload::File))
            .collect();
        self.submitting = true;
        if let Some(toast) = self.failed_toast.take() {
            toast.dismiss(cx);
        }
        cx.notify();
        if !uploads.is_empty() {
            self.upload_then_submit(uploads, window, cx);
            return;
        }

        let board_id = self.target_board_id(cx);
        let mut input = api::issues::IssuesCreateInput::new(board_id, title);
        self.draft.read(cx).apply_to_create(&mut input);
        input.parent_id = Some(self.parent_id.clone());
        // The server takes the draft's files and pictures with it.
        input.draft_id = self.upload_draft.clone();
        let description = markdown_for_save(markdown);
        if !description.trim().is_empty() {
            input.description = Some(description);
        }

        let check_first = self.draft_input(cx).filter(|_| self.unanswered);
        // Strong: the create outlives its card.
        let view = cx.entity();
        crate::issue_draft::spawn_create(
            input,
            check_first,
            window,
            cx,
            move |result, window, cx| {
                view.update(cx, |this, cx| match result {
                    // The child is already synced (the create gate waits for
                    // the row), so the host's relations block picks it up on
                    // its next repaint; the composer clears for the next one.
                    Ok(_) => {
                        this.submitting = false;
                        this.clear(window, cx);
                        cx.emit(IssueComposerEvent::Created);
                        cx.notify();
                    }
                    Err(failed) => {
                        this.unanswered = failed.unanswered;
                        this.create_failed(Some(failed.message.to_string()), window, cx);
                    }
                });
            },
        );
    }

    /// FEED-79: a failed create is the error toast, the form stays filled. A
    /// card that is gone has no Create any more: its toast stays and has a
    /// Retry, unless that could make a second issue.
    fn create_failed(&mut self, why: Option<String>, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.submitting = false;
        cx.notify();
        let mut toast = crate::action_error::failed_toast("create", "the sub-issue", why);
        if self.closed {
            toast = toast.until_closed();
            if !self.unanswered || self.upload_draft.is_some() {
                let view = cx.entity();
                toast = toast.action(crate::feedback::RETRY, move |window, cx| view.update(cx, |this, cx| this.submit(window, cx)));
            }
        }
        crate::toast::show(toast, window, cx);
    }

    /// [`Self::upload_draft`]'s row.
    fn draft_input(&self, cx: &App) -> Option<api::issue_drafts::IssueDraftUpsertInput> {
        let board_id = self.target_board_id(cx);
        let team_id = Store::global(cx).collections().boards.read(cx).get(&board_id)?.team_id.clone();
        let mut draft = api::issue_drafts::IssueDraftUpsertInput::new(self.upload_draft.clone()?, team_id, board_id);
        draft.title = self.title.read(cx).value().trim().to_string();
        draft.description = markdown_for_save(self.description.read(cx).markdown(cx));
        Some(draft)
    }

    /// The files and pictures go up before the issue exists, onto an issue
    /// draft (pictures in a new issue's description must belong to one):
    /// every one is tried. All up = the submit goes on; else nothing is
    /// created, the form keeps everything and Retry sends only the rest.
    /// Strong on the view: a submit outlives its card, like the create.
    fn upload_then_submit(&mut self, uploads: Vec<Upload>, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let draft_id = self.upload_draft.get_or_insert_with(api::issue_drafts::new_draft_id).clone();
        let (Some(draft), Some(trpc), Some(transport)) = (self.draft_input(cx), crate::queries::trpc_client(cx), crate::queries::attachment_transport(cx)) else {
            self.create_failed(Some("Not signed in.".into()), window, cx);
            return;
        };
        let view = cx.entity();
        cx.spawn_in(window, async move |_, cx| {
            let done = cx
                .background_executor()
                .spawn(async move {
                    api::issue_drafts::issue_drafts_upsert(&trpc, &draft)?;
                    let send = |upload: Upload| {
                        let sent = match &upload {
                            Upload::Image(image) => transport.upload_draft(&draft_id, &image.filename, &image.content_type, &image.bytes),
                            Upload::File(file) if file.as_file => transport.upload_draft_as_file(&draft_id, &file.filename, &file.content_type, &file.bytes),
                            Upload::File(file) => transport.upload_draft(&draft_id, &file.filename, &file.content_type, &file.bytes),
                        };
                        (upload, sent)
                    };
                    Ok::<_, api::ApiError>(uploads.into_iter().map(send).collect::<Vec<_>>())
                })
                .await;
            let _ = view.update_in(cx, |this, window, cx| this.uploads_done(done, window, cx));
        })
        .detach();
    }

    fn uploads_done(
        &mut self,
        done: Result<Vec<(Upload, anyhow::Result<api::attachment_upload::UploadedImage>)>, api::ApiError>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.submitting = false;
        cx.notify();
        let done = match done {
            Ok(done) => done,
            Err(err) => {
                self.create_failed(crate::action_error::action_error_description(&err), window, cx);
                return;
            }
        };
        let mut failed = Vec::new();
        for (upload, sent) in done {
            match (upload, sent) {
                (Upload::Image(image), Ok(sent)) => {
                    self.description.update(cx, |description, cx| description.adopt_uploaded_image(&image, &sent.url, window, cx));
                }
                (Upload::File(file), Ok(sent)) => {
                    if let Some(staged) = self.staged_files.iter_mut().find(|staged| staged.key == file.key) {
                        staged.uploaded_id = Some(sent.id);
                    }
                }
                (Upload::Image(StagedImage { filename, .. }) | Upload::File(StagedDraftFile { filename, .. }), Err(err)) => {
                    failed.push(api::attachment_upload::FailedUpload { filename, reason: api::attachment_upload::upload_failure_reason(&err) });
                }
            }
        }
        if failed.is_empty() {
            self.submit(window, cx);
            return;
        }
        let view = cx.entity();
        let retry = move |window: &mut Window, cx: &mut App| view.update(cx, |this, cx| this.submit(window, cx));
        let mut toast = crate::action_error::failed_uploads(&failed, retry, cx);
        if self.closed {
            toast = toast.until_closed();
        }
        self.failed_toast = Some(crate::toast::show_dismissible(toast, window, cx));
    }

    /// The chip's X: one that is up already goes from the draft too.
    fn remove_staged_file(&mut self, key: u64, cx: &mut gpui::Context<Self>) {
        let Some(index) = self.staged_files.iter().position(|file| file.key == key) else { return };
        let file = self.staged_files.remove(index);
        if let (Some(id), Some(trpc)) = (file.uploaded_id, crate::queries::trpc_client(cx)) {
            cx.background_executor()
                .spawn(async move {
                    if let Err(err) = api::attachments::attachments_delete(&trpc, &id) {
                        log::warn!("[ui] a removed file stays on the draft: {err}");
                    }
                })
                .detach();
        }
        cx.notify();
    }

    /// Empty the form for the next child, keeping the composer open and
    /// focused. The property picks reset too — a run of sub-issues does not
    /// silently inherit the last one's labels. A card that is gone has no
    /// next child, and the focus is somewhere else.
    fn clear(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        self.upload_draft = None;
        self.unanswered = false;
        if self.closed {
            return;
        }
        self.title.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        self.description
            .update(cx, |editor, cx| editor.set_markdown("", window, cx));
        self.draft.update(cx, |draft, cx| draft.reset(cx));
        self.staged_files.clear();
    }

    /// The host dropped the card for another issue.
    pub(crate) fn left(&mut self) {
        self.closed = true;
    }

    /// Dismiss the composer. The host tears the view down on
    /// [`IssueComposerEvent::Cancelled`] and puts focus back on itself there
    /// (EXP-781) — focus is the host's to place, since it owns the handle the
    /// J/K bindings are scoped to.
    fn cancel(&mut self, cx: &mut gpui::Context<Self>) {
        self.closed = true;
        if self.submitting {
            cx.emit(IssueComposerEvent::Cancelled);
            return;
        }
        // Dismissed: nothing is left for its Retry.
        if let Some(toast) = self.failed_toast.take() {
            toast.dismiss(cx);
        }
        if let (Some(draft_id), Some(trpc)) = (self.upload_draft.take(), crate::queries::trpc_client(cx)) {
            cx.background_executor()
                .spawn(async move {
                    if let Err(err) = api::issue_drafts::issue_drafts_delete(&trpc, &draft_id) {
                        log::warn!("[ui] the sub-issue's upload draft stays: {err}");
                    }
                })
                .detach();
        }
        cx.emit(IssueComposerEvent::Cancelled);
    }

    // -- pieces ----------------------------------------------------------------

    /// Web `IssueEditorAttachmentRail` (EXP-586 shape): one chip per queued
    /// file (web `issue-attachment-file-chip-*` parity), an image picked
    /// through "Attach file" included. Inline images are NOT listed — they
    /// render in the description and are removed there.
    fn attachment_rail(&self, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let removable = !self.submitting;
        h_flex()
            .min_w_0()
            .flex_1()
            .gap_1p5()
            .items_center()
            .overflow_hidden()
            .children(self.staged_files.iter().map(|file| {
                let remove: Option<attachments_row::ChipRemove> = removable.then(|| {
                    let view = cx.entity().clone();
                    let key = file.key;
                    let on_click = Box::new(
                        move |_: &gpui::ClickEvent, _window: &mut Window, cx: &mut App| {
                            view.update(cx, |this, cx| this.remove_staged_file(key, cx));
                        },
                    )
                        as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut App)>;
                    (
                        SharedString::from(format!("sub-attachment-file-remove-{}", file.key)),
                        on_click,
                    )
                });
                attachments_row::file_chip(
                    gpui::ElementId::from(("sub-attachment-file-chip", file.key as usize)),
                    file.filename.clone(),
                    Some(file.content_type.as_str()),
                    file.bytes.len() as i64,
                    remove,
                    cx,
                )
            }))
    }

    /// EXP-771: a real capsule primary button (`controls::WebControl`).
    fn submit_button(&self, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let disabled = self.title.read(cx).value().trim().is_empty() || self.submitting;
        let label: &'static str = if self.submitting {
            "Creating..."
        } else {
            "Create"
        };

        Button::new("sub-issue-submit")
            .primary()
            .web_sm()
            .label(label)
            .disabled(disabled)
            .when(!disabled, |button| {
                button.on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)))
            })
    }

    /// EXP-586: the queued non-image files; without one there is nothing to
    /// render at all.
    fn status_line(&self, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        (!self.staged_files.is_empty()).then(|| self.attachment_rail(cx).into_any_element())
    }

    /// The borderless title field. TAB jumps straight into the description
    /// editor (EXP-68) — without this the single-line input propagates the
    /// `tab → IndentInline` binding and Root's fallback `tab → Tab` cycles
    /// focus through the description toolbar's formatting buttons first.
    /// Handling IndentInline here (the bubble reaches this wrapper right
    /// after the input propagates it) consumes the keystroke before Root's
    /// binding runs.
    fn title_field(&self, window: &mut Window, cx: &mut gpui::Context<Self>) -> gpui::Div {
        // Row scale — the card is already the field's frame.
        // #EXP-2428: the bare title keeps its 32/10 line box (the field
        // rung is 36/12 since then; this one is no field).
        let input = gpui::Styled::h(glass_input(&self.title, window, cx).appearance(false), gpui::px(32.))
            .px(gpui::px(10.))
            .text_sm();
        div()
            .flex_1()
            .min_w_0()
            .on_action(cx.listener(
                |this, _: &gpui_component::input::IndentInline, window, cx| {
                    this.description
                        .update(cx, |editor, cx| editor.focus(window, cx));
                },
            ))
            .child(input)
    }

    fn render_inline(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        let chips = self.draft.update(cx, |draft, cx| draft.chips("sub", cx));

        crate::surface::glass_card()
            .id("sub-issue-composer")
            .track_focus(&self.focus_handle)
            .w_full()
            .gap_2()
            .px_3()
            .py_2p5()
            // Escape closes without filing anything, from the card itself,
            // the title input and the chips — every focus target inside here
            // that does not BIND escape. It deliberately does not reach in
            // from the description editor: `gpui-markdown-editor` binds
            // escape to `DismissTransientUi` in its own key context, gpui
            // dispatches a matched binding BEFORE any key-down listener and a
            // bubble-phase action handler stops propagation by default, so
            // the keystroke is consumed there — which is the behaviour we
            // want (escape first walks the editor's popups and format rail
            // back). The ✕ beside the title is the dismissal that works from
            // anywhere, including mid-paragraph.
            //
            // A raw key handler rather than an action: the composer is inline
            // chrome with no key context of its own, and an app-wide `escape`
            // binding would fight every editor on the page.
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.cancel(cx);
                }
            }))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .child(self.title_field(window, cx))
                    // EXP-771: a ghost ✕ in the card's top-right instead of a
                    // Cancel button beside Create — the dismissal every other
                    // card-shaped surface wears.
                    .child(
                        Button::new("sub-issue-close")
                            .ghost()
                            .web_icon_xs()
                            .icon(
                                Icon::new(registry::UI_CLOSE)
                                    .small()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .tooltip("Close")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.cancel(cx);
                            })),
                    ),
            )
            .child(div().w_full().min_h(px(48.)).child(self.description.clone()))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .children(chips)
                    .child(
                        div()
                            .ml_auto()
                            .flex_shrink_0()
                            .pl_2()
                            .child(self.submit_button(cx)),
                    ),
            )
            .children(self.status_line(cx))
            .into_any_element()
    }
}

impl Focusable for IssueComposer {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for IssueComposer {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "IssueComposer").entered();
        // Web `autoFocus` on the title input (once, after the composer mounts).
        if !self.focused_once {
            self.focused_once = true;
            self.title.update(cx, |state, cx| state.focus(window, cx));
        }
        self.render_inline(window, cx)
    }
}

/// The xsmall ghost button's inset from its box to its `+` glyph (`px_1`
/// on the 16px rem, #EDE-278): hosts pull the button out by it so the glyph
/// sits on the work column's content edge (EXP-1191).
pub(crate) const ADD_SUB_ISSUES_INSET: f32 = theme::tokens::spacing::XS;

/// The closed affordance: the ghost "Add sub-issues" button the issue detail
/// shows until the inline composer is open.
pub(crate) fn add_sub_issues_button(cx: &mut gpui::App) -> Button {
    let _ = cx;
    Button::new("add-sub-issues")
        .ghost()
        .cursor_pointer()
        .xsmall()
        .icon(Icon::new(registry::UI_ADD))
        .label("Add sub-issues")
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::image_paste::strip_draft_images;
    use serde_json::json;

    fn seed<T: sync::ShapeRow + serde::de::DeserializeOwned>(collection: &Entity<sync::Collection<T>>, row: serde_json::Value, cx: &mut App) {
        let row: T = serde_json::from_value(row).unwrap();
        collection.update(cx, |c, _| c.seed(row.key(), row));
    }

    /// The card under an issue, signed in to a closed port: a request fails
    /// at once and never leaves the machine.
    fn card(cx: &mut gpui::TestAppContext) -> (Entity<IssueComposer>, &mut gpui::VisualTestContext, tempfile::TempDir) {
        let dir = crate::test_home::tempdir().unwrap();
        let data = dir.path().to_path_buf();
        std::fs::write(
            data.join("accounts.json"),
            json!({"accounts": [{"id": "acc", "instanceUrl": "http://127.0.0.1:9", "userId": "u1", "email": "me@example.test", "name": "Me"}]}).to_string(),
        )
        .unwrap();
        let db = data.join("local.sqlite");
        let (_changes, rx) = flume::unbounded::<(String, Vec<String>)>();
        let parent: Issue = serde_json::from_value(json!({"id": "i1", "board_id": "b1", "number": 1, "identifier": "APP-1", "title": "Garden", "status": "backlog"})).unwrap();
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            crate::init(cx);
            cx.set_global(crate::AuthContext { auth: api::AuthStore::load(data.clone()), client: std::sync::Arc::new(api::AuthClient::new()), data_dir: data });
            let store = Store::open(cx, None, None);
            cx.set_global(store);
            Store::global(cx).clone().connect_local("acc", &db, rx, cx).unwrap();
            let c = Store::global(cx).collections().clone();
            seed(&c.teams, json!({"id": "t1", "name": "One", "slug": "one"}), cx);
            seed(&c.boards, json!({"id": "b1", "team_id": "t1", "name": "App", "slug": "app", "prefix": "APP", "sort_order": 1}), cx);
        });
        cx.run_until_parked();
        let slot = Rc::new(std::cell::RefCell::new(None));
        let (_root, vcx) = cx.add_window_view({
            let slot = slot.clone();
            move |window, cx| {
                let view = cx.new(|cx| IssueComposer::inline(&parent, "t1".into(), window, cx));
                *slot.borrow_mut() = Some(view.clone());
                gpui_component::Root::new(view, window, cx)
            }
        });
        let view = slot.borrow().clone().expect("the view was built");
        (view, vcx, dir)
    }

    /// The state while the one file goes up.
    fn uploading(view: &Entity<IssueComposer>, cx: &mut gpui::VisualTestContext) -> StagedDraftFile {
        let file = StagedDraftFile { key: 0, filename: "plan.txt".into(), content_type: "text/plain".into(), bytes: std::sync::Arc::new(vec![1]), as_file: true, uploaded_id: None };
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.title.update(cx, |title, cx| title.set_value("Water it", window, cx));
                this.staged_files.push(file.clone());
                this.upload_draft = Some("d1".into());
                this.submitting = true;
            })
        });
        file
    }

    /// The card closed while its file goes up: a file that fails is told, and
    /// its Retry still knows the draft.
    #[gpui::test]
    fn a_closed_card_says_which_file_failed(cx: &mut gpui::TestAppContext) {
        let (view, cx, _dir) = card(cx);
        let file = uploading(&view, cx);
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.cancel(cx);
                assert_eq!(this.upload_draft.as_deref(), Some("d1"), "the files are on it");
                this.uploads_done(Ok(vec![(Upload::File(file), Err(anyhow::anyhow!("Storage is full")))]), window, cx);
                assert!(this.failed_toast.is_some() && !this.submitting);
                assert_eq!(this.upload_draft.as_deref(), Some("d1"));
            })
        });
    }

    /// And when they are all up, the issue is created with them. (Here it
    /// gets no answer, so the next one asks first.)
    #[gpui::test]
    fn a_closed_card_creates_its_issue_with_the_files(cx: &mut gpui::TestAppContext) {
        let (view, cx, _dir) = card(cx);
        let file = uploading(&view, cx);
        let up = serde_json::from_value(json!({"id": "a1", "url": "/api/attachments/a1", "filename": "plan.txt"})).unwrap();
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.cancel(cx);
                this.uploads_done(Ok(vec![(Upload::File(file), Ok(up))]), window, cx);
                assert!(this.submitting, "the create is on its way");
                assert_eq!(this.draft_input(cx).map(|draft| draft.id).as_deref(), Some("d1"));
            })
        });
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            assert!(!this.submitting && this.unanswered);
            assert_eq!(this.upload_draft.as_deref(), Some("d1"));
        });
    }

    /// Dismissed with nothing under way: the draft goes, and no Retry stays.
    #[gpui::test]
    fn a_dismissed_card_leaves_nothing(cx: &mut gpui::TestAppContext) {
        let (view, cx, _dir) = card(cx);
        let file = uploading(&view, cx);
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.uploads_done(Ok(vec![(Upload::File(file), Err(anyhow::anyhow!("Storage is full")))]), window, cx);
                this.cancel(cx);
                assert!(this.failed_toast.is_none() && this.upload_draft.is_none());
            })
        });
    }

    /// The submit contract (moved here from `create_issue_dialog` with the
    /// pipeline, EXP-771): the create call
    /// carries the description with every STAGED image removed — a
    /// `draft://` URL must never reach the server — and nothing else.
    #[test]
    fn submit_strips_only_staged_images_from_the_description() {
        let markdown =
            "Intro text\n\n![shot](draft://abc-1)\n\n![kept](/api/attachments/xyz)\n\nOutro";
        assert_eq!(
            strip_draft_images(markdown),
            "Intro text\n\n![kept](/api/attachments/xyz)\n\nOutro"
        );
        assert_eq!(strip_draft_images("![only](draft://a)"), "");
        assert_eq!(strip_draft_images(""), "");
    }
}
