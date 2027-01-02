//! EXP-261: `WysiwygDescription` — the host view wrapping the vendored
//! WYSIWYG editor entity for the issue-description surfaces (issue detail +
//! create-issue dialog). Owns focus tracking (save-on-blur), theme
//! observation, and the image pipeline (paste → stage/upload → resolve, the
//! `?w=` resize commit, and the image context menu).

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    anchored, deferred, div, point, px, App, AppContext as _, Context, Entity,
    FocusHandle, Focusable, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    Pixels, Point, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::{
    h_flex, v_flex, ActiveTheme as _, Icon, Sizable as _,
};
use gpui_markdown_editor::{
    DismissTransientUi, FocusNext, FocusPrev, FormatCommand, ImageSourceResolution, IndentBlock,
    MarkdownEditor as VendoredEditor, MarkdownEditorEvent, MarkdownEditorMode,
    MarkdownEditorOptions, Newline, ReferenceKind,
};

use super::images::{self, SharedImageState, WysiwygImageResolver, WysiwygPasteHandler};
use super::toolbar::RailMode;
use crate::controls::{typeahead_menu, typeahead_row, TypeaheadArm};
use crate::icons::registry;
use super::refs::{refresh_ref_state, SharedRefState, WysiwygReferenceDecorator};
use crate::markdown::image_paste::{markdown_for_save, DRAFT_SCHEME};
use crate::markdown::{
    sniff_format,
    detect_trigger, download_image, emoji_completion_source, normalize_for_wysiwyg,
    restore_blank_line_markers, store_completion_source, CompletionItem, CompletionSource,
    ImageCache, ImageSlot, StagedImage,
};
use crate::queries;

/// EXP-1191: the insert bar's Medium ghost buttons are 28px boxes around a
/// 16px glyph — the glyph's inset inside its box.
const INSERT_BAR_ICON_INSET: f32 = 6.;

/// Save hook: current markdown at save time (same shape as
/// [`crate::issue_detail::OnSaveDescription`]).
pub(crate) type OnSave = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// EXP-335: host hook for NON-inline-image files picked via the rail's
/// attach button (detail: upload to the issue's Files section; create dialog:
/// stage for post-create upload). Inline-image picks never reach it — they
/// embed at the caret through the editor's own image pipeline.
pub(crate) type OnAttachFiles = Rc<dyn Fn(Vec<std::path::PathBuf>, &mut Window, &mut App)>;

/// EXP-824: the vendored editor's domain-free description of a media tile,
/// from the synced row's [`crate::media_tile::MediaTile`].
fn media_info_for(tile: &crate::media_tile::MediaTile) -> gpui_markdown_editor::MediaInfo {
    use gpui_component::IconNamed as _;
    gpui_markdown_editor::MediaInfo {
        kind: match tile.kind {
            crate::media_tile::MediaKind::Video => gpui_markdown_editor::MediaKind::Video,
            crate::media_tile::MediaKind::Audio => gpui_markdown_editor::MediaKind::Audio,
        },
        label: tile.label.clone(),
        duration: tile.duration_chip(),
        play_icon: crate::icons::ExpIcon::Play.path(),
    }
}

/// An open image context menu (host-rendered — the vendored editor only
/// reports the right-click via `ImageContextMenuRequested`).
struct ImageMenuState {
    src: String,
    position: Point<Pixels>,
    /// #EXP-1739: closes the menu once the editor it was opened in moves or goes.
    _anchor: Option<gpui_component::overlay_anchor::AnchorGuard>,
}

/// An active `@`/`#` completion (host-rendered popup over the vendored
/// caret; §4.6 parity with the block editor).
struct ActiveCompletion {
    /// Byte length of the pending token (trigger char + query) — what
    /// acceptance replaces before the caret.
    token_len: usize,
    items: Vec<CompletionItem>,
    selected: usize,
}

pub struct WysiwygDescription {
    pub(super) editor: Entity<VendoredEditor>,
    focus_handle: FocusHandle,
    placeholder: SharedString,
    /// Pills + autocomplete scope (the issue's team).
    team_id: Option<String>,
    /// `Some(issue_id)` = detail mode (immediate upload on paste);
    /// `None` = create-dialog mode (stage as `draft://`, resolve at submit).
    upload_issue: Option<String>,
    on_save: Option<OnSave>,
    /// EXP-335: set by hosts with a Files destination — gates the rail's
    /// attach button (the action-prompt editor has none, so no button).
    on_attach_files: Option<OnAttachFiles>,
    /// EXP-1247: the rail's "Attach file" picks, ALL of them (images and
    /// clips included), for a host that uploads them `as_file`. Unset = the
    /// legacy split (inline images embed, the rest ride `on_attach_files`).
    on_attach_as_file: Option<OnAttachFiles>,
    /// Authenticated fetch/decode cache (same type the block editor uses).
    images: Entity<ImageCache>,
    /// State shared with the vendored environment's paste handler + resolver.
    shared: Arc<SharedImageState>,
    /// Member/issue snapshot behind the reference-pill decorator.
    refs: Arc<SharedRefState>,
    /// EXP-423: a coalesced `sync_refs` is already queued for the end of this
    /// effect cycle, so further collection notifications skip scheduling.
    refs_refresh_scheduled: bool,
    completion_source: Option<Rc<dyn CompletionSource>>,
    completion: Option<ActiveCompletion>,
    /// The completion menu's scroll (release review R5): ↑/↓ keep the
    /// selected row in view past the cap.
    completion_scroll: gpui::ScrollHandle,
    /// SLOP-28: the open `#` typeahead (THE search list at the caret) and
    /// the `#` the reader closed.
    typeahead: Option<crate::picker::search_list::OpenIssueTypeahead>,
    typeahead_gate: crate::picker::search_list::TypeaheadGate,
    /// Images staged in create-dialog mode (`draft://` URLs; resolved at
    /// submit by the dialog's existing upload flow).
    staged: Vec<StagedImage>,
    image_menu: Option<ImageMenuState>,
    /// Open the rail's link editor (the URL field replaces the rail body while
    /// it is up). `None` = the button is showing. The subscription rides along
    /// so Enter commits: gpui-component binds Enter to its own `Input` action,
    /// so the keystroke never reaches this view's key handler.
    pub(super) link_input: Option<(Entity<InputState>, Subscription)>,
    /// EXP-551: the shared emoji picker behind the rail's smiley. The
    /// popover's open state is HOST-owned (like `link_input`) so a pick can
    /// close it from `insert_emoji`.
    pub(super) emoji_picker: Entity<crate::emoji_picker::EmojiPicker>,
    pub(super) emoji_open: bool,
    /// EXP-568: which page of the floating rail is showing. Link is not a
    /// mode — it is derived from `link_input`, which already owns that state.
    pub(super) rail_mode: RailMode,
    /// EXP-568: the rail's lists popover, host-owned like `emoji_open` so it
    /// keeps the rail alive while it is up.
    pub(super) lists_open: bool,
    /// EXP-568: last known selection bounds. A popover click blurs the block,
    /// and a blurred block reports no painted selection geometry — without
    /// this cache the rail would jump to the top-left corner the moment the
    /// user opened one of its own menus.
    pub(super) rail_anchor: Option<gpui::Bounds<Pixels>>,
    /// EXP-568: box width the rail is wiping FROM (`None` = settled, so the
    /// rail renders at its natural content width).
    pub(super) rail_anim_from: Option<f32>,
    /// EXP-568: bumped per Main↔Text toggle so each wipe gets a fresh
    /// animation id and actually replays (the `left_anim_id` precedent).
    pub(super) rail_anim_seq: u64,
    /// Vendored-editor revision at the last load/save. The vendored engine
    /// NORMALIZES many render-equivalent forms (`_i_`→`*i*`, setext→ATX,
    /// `1)`→`1.`, …), so re-serialized bytes differing from the loaded
    /// description does NOT mean the user edited — the revision counter only
    /// moves on real edits (typed input, undo/redo, structural commands,
    /// image rewrites), never on `replace_markdown`/construction. Blur saves
    /// only when the live revision has moved past this (EXP-261).
    clean_revision: u64,
    /// EXP-285: memoized header-probed natural sizes per cache key — the
    /// fallback when the synced `attachments` row carries no dimensions
    /// (drafts, legacy rows). The synced row stays authoritative.
    probed_sizes: HashMap<String, (f32, f32)>,
    /// EXP-354: a retry for `Failed` attachment fetches is already pending —
    /// at most one timer runs at a time.
    failed_retry_scheduled: bool,
    _subscriptions: Vec<Subscription>,
}

impl WysiwygDescription {
    pub fn new(
        team_id: Option<String>,
        upload_issue: Option<String>,
        placeholder: &str,
        initial_markdown: &str,
        on_save: Option<OnSave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = SharedString::from(placeholder.to_string());
        let transport = queries::attachment_transport(cx);
        let images = cx.new(|_| ImageCache::new(transport));
        let shared = Arc::new(SharedImageState {
            origin: std::sync::Mutex::new(crate::image_actions::instance_origin(cx)),
            ..SharedImageState::default()
        });
        let refs = Arc::new(SharedRefState::default());
        // EXP-551: emoji need no team data, so the `:` typeahead is live even
        // in a team-less host (only `@`/`#` fall away with the team).
        let completion_source: Option<Rc<dyn CompletionSource>> = Some(match team_id.clone() {
            Some(team_id) => store_completion_source(team_id),
            None => emoji_completion_source(),
        });
        // Resize writes a `?w=` param back into the document — only sensible
        // in detail mode where the image is (or becomes) a real attachment.
        let enable_image_resize = upload_issue.is_some();

        let editor = cx.new(|cx| {
            let mut environment = gpui_markdown_editor::MarkdownEditorEnvironment::default();
            environment.theme = super::editor_theme_with_placeholder(cx, placeholder.as_ref());
            environment.show_source_line_numbers = false;
            environment.image_paste_handler = Arc::new(WysiwygPasteHandler {
                state: shared.clone(),
            });
            environment.image_source_resolver = Some(Arc::new(WysiwygImageResolver {
                state: shared.clone(),
            }));
            environment.enable_image_resize = enable_image_resize;
            // Images keep their own `…` menu and drag handles; clicking one
            // must never swap the picture for its markdown source.
            environment.enable_image_source_editing = false;
            // Links render as links with the caret inside them; the rail's
            // link control edits the target (web parity).
            environment.expand_focused_links = false;
            if team_id.is_some() {
                environment.reference_decorator = Some(Arc::new(WysiwygReferenceDecorator {
                    state: refs.clone(),
                }));
            }
            VendoredEditor::new(
                normalize_for_wysiwyg(initial_markdown),
                MarkdownEditorOptions {
                    mode: MarkdownEditorMode::Rendered,
                    environment,
                    embedded: true,
                    ..MarkdownEditorOptions::default()
                },
                cx,
            )
        });

        let mut subscriptions = Vec::new();

        subscriptions.push(cx.subscribe_in(
            &editor,
            window,
            |this, _editor, event: &MarkdownEditorEvent, window, cx| match event {
                MarkdownEditorEvent::Changed { .. } => {
                    this.after_change(window, cx);
                    this.refresh_completion(window, cx);
                    this.sync_rail_state(window, cx);
                    cx.notify();
                }
                MarkdownEditorEvent::OpenLinkRequested(request) => {
                    // EXP-824: a link to a synced video/audio attachment
                    // opens in the system player (temp download through the
                    // bearer transport — the browser could not authenticate
                    // the bare URL). Everything else is an ordinary link.
                    if let Some(tile) =
                        crate::media_tile::MediaTile::for_url(&request.open_target, cx)
                    {
                        crate::media_tile::open_media_in_player(
                            tile.attachment_id,
                            tile.label,
                            window,
                            cx,
                        );
                    } else {
                        // #EXP-1674: THE opener, like the block editor's
                        // rendered links: in-app targets route natively, the
                        // OS gets http(s)/mailto only, never a file:.
                        crate::links::open_agent_link(&request.open_target, window, cx);
                    }
                }
                MarkdownEditorEvent::ImageContextMenuRequested { src, position } => {
                    let entity = cx.entity().downgrade();
                    let anchor = gpui_component::overlay_anchor::anchor_at(*position, window, cx).and_then(|anchor| {
                        gpui_component::overlay_anchor::watch_anchor(anchor, window, cx, move |_, cx| {
                            let _ = entity.update(cx, |this, cx| {
                                this.image_menu = None;
                                cx.notify();
                            });
                        })
                    });
                    this.image_menu = Some(ImageMenuState {
                        src: src.clone(),
                        position: *position,
                        _anchor: anchor,
                    });
                    cx.notify();
                }
                MarkdownEditorEvent::ImageResized { src, width } => {
                    this.commit_image_width(src, *width, window, cx);
                }
                MarkdownEditorEvent::ReferenceClicked { kind, value } => {
                    // Issue pills navigate in-app; mention pills are inert
                    // (block-editor parity).
                    if *kind == ReferenceKind::IssueRef {
                        if let Some(team_id) = this.team_id.clone() {
                            let identifier = value.trim_start_matches('#');
                            crate::description_editor::open_issue_by_identifier(
                                &team_id, identifier, window, cx,
                            );
                        }
                    }
                }
                // EXP-760: an issue pill under the pointer opens the shared
                // hover preview (mentions stay inert, block-editor parity).
                // The token's issue is resolved HERE — the host takes a row
                // id, and an unresolved token has no preview to show.
                MarkdownEditorEvent::ReferenceHover { hover } => {
                    let host = crate::issue_preview::host_for_window(window, cx);
                    let key = format!("wysiwyg-description-{}", this.editor.entity_id());
                    match hover {
                        Some((ReferenceKind::IssueRef, value, bounds)) => {
                            let issue_id = this.team_id.as_deref().and_then(|team_id| {
                                crate::description_editor::issue_id_by_identifier(
                                    team_id,
                                    value.trim_start_matches('#'),
                                    cx,
                                )
                            });
                            match issue_id {
                                Some(issue_id) => host.update(cx, |host, cx| {
                                    host.request(key, issue_id, *bounds, cx)
                                }),
                                None => host.update(cx, |host, cx| host.release(key, cx)),
                            }
                        }
                        _ => host.update(cx, |host, cx| host.release(key, cx)),
                    }
                }
                MarkdownEditorEvent::Error { message } => {
                    log::warn!("wysiwyg editor error: {message}");
                }
                // EXP-421: files dropped onto the editor — same type policy
                // as `pick_attach`: inline images embed at the drop index
                // (the `Changed` event then drives the upload pipeline),
                // everything else rides the host attach hook.
                MarkdownEditorEvent::ExternalFilesDropped { paths, root_index } => {
                    let (images, others): (Vec<_>, Vec<_>) =
                        paths.iter().cloned().partition(|path| {
                            crate::markdown::image_paste::is_inline_image_path(path)
                        });
                    if !images.is_empty() {
                        let root_index = *root_index;
                        this.editor.update(cx, |editor, cx| {
                            editor.insert_image_paths_at(root_index, images, cx);
                        });
                    }
                    if !others.is_empty() {
                        if let Some(on_attach) = this.on_attach_files.clone() {
                            on_attach(others, window, cx);
                        }
                    }
                }
                MarkdownEditorEvent::SelectionChanged(_) => {
                    // Caret moves re-anchor or dismiss the popup, and move the
                    // rail's pressed-button state onto the new block. EXP-568:
                    // this is also what SHOWS and hides the rail — a selection
                    // that collapses takes it with it.
                    this.refresh_completion(window, cx);
                    this.sync_rail_state(window, cx);
                    cx.notify();
                }
                MarkdownEditorEvent::ModeChanged { .. } => {}
            },
        ));

        // Save-on-blur: gpui's focus path includes this wrapper's handle for
        // every descendant block (track_focus ancestor), so focus_out fires
        // only when focus leaves the WHOLE editor — block-to-block moves
        // (Enter splits, clicks) never trigger it. The detail view's
        // `last_saved_description` dedupe absorbs any residual double-fire.
        let focus_handle = cx.focus_handle();
        {
            let this = cx.entity().downgrade();
            subscriptions.push(window.on_focus_out(
                &focus_handle,
                cx,
                move |_event, window, cx| {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |this, cx| {
                            // EXP-261: only a real user edit saves. A
                            // view-only open must never persist the
                            // serializer's normalizations over what other
                            // clients wrote.
                            if this.is_dirty(cx) {
                                this.save_now(window, cx);
                            }
                            // EXP-568: focus left the editor AND its rail —
                            // repaint so the rail goes with it (a blurred
                            // block keeps its selection, so nothing else
                            // would take it down).
                            this.sync_rail_state(window, cx);
                            cx.notify();
                        });
                    }
                },
            ));
        }

        // Loading → Ready repaints: the cache notifies when a fetch lands.
        subscriptions.push(cx.observe(&images, |this, _images, cx| {
            this.sync_images(cx);
        }));

        // EXP-354: the synced `attachments` row can land after the issues
        // echo that referenced it — re-derive natural sizes (and resolutions)
        // when it does; the equality gates in `sync_images` keep quiet
        // updates from repainting.
        if let Some(store) = sync::Store::try_global(cx) {
            let collections = store.collections();
            let attachments = collections.attachments.clone();
            // EXP-423: the chip decorator's snapshot (titles + status icons)
            // must track the LIVE data — before these observers, refs went
            // stale until the next keystroke re-ran `sync_refs`. Issues
            // (titles/status), issue_statuses (color/glyph edits), boards
            // (board→team mapping feeds resolution), team_members + users
            // (mention emails). Cloned up front — `store` borrows `cx`.
            let issues = collections.issues.clone();
            let issue_statuses = collections.issue_statuses.clone();
            let boards = collections.boards.clone();
            let team_members = collections.team_members.clone();
            let users = collections.users.clone();
            subscriptions.push(cx.observe(&attachments, |this, _, cx| {
                this.sync_images(cx);
            }));
            // All five feed the SAME snapshot and one sync tick commonly
            // touches several, so they only mark it stale — the scan itself
            // runs once per effect cycle (`schedule_ref_refresh`).
            subscriptions.push(cx.observe(&issues, |this, _, cx| this.schedule_ref_refresh(cx)));
            subscriptions
                .push(cx.observe(&issue_statuses, |this, _, cx| this.schedule_ref_refresh(cx)));
            subscriptions.push(cx.observe(&boards, |this, _, cx| this.schedule_ref_refresh(cx)));
            subscriptions
                .push(cx.observe(&team_members, |this, _, cx| this.schedule_ref_refresh(cx)));
            subscriptions.push(cx.observe(&users, |this, _, cx| this.schedule_ref_refresh(cx)));
        }

        // Presentation-only theme refresh on light/dark switches.
        subscriptions.push(cx.observe_global::<gpui_component::Theme>(|this, cx| {
            let theme = super::editor_theme_with_placeholder(cx, this.placeholder.as_ref());
            this.editor
                .update(cx, |editor, cx| editor.set_theme(theme, cx));
        }));

        // EXP-551: the picker inserts through the host so the vendored
        // editor's caret machinery (not the popover's focus) decides where.
        let emoji_host = cx.weak_entity();
        let emoji_picker = cx.new(|cx| {
            crate::emoji_picker::EmojiPicker::new(
                Rc::new(move |unicode: &str, window: &mut Window, cx: &mut App| {
                    let unicode = unicode.to_string();
                    emoji_host
                        .update(cx, |this, cx| this.insert_emoji(&unicode, window, cx))
                        .ok();
                }),
                window,
                cx,
            )
        });

        let clean_revision = editor.read(cx).revision();
        let mut this = Self {
            editor,
            focus_handle,
            placeholder,
            team_id,
            upload_issue,
            on_save,
            on_attach_files: None,
            on_attach_as_file: None,
            images,
            shared,
            staged: Vec::new(),
            image_menu: None,
            link_input: None,
            emoji_picker,
            emoji_open: false,
            rail_mode: RailMode::Main,
            lists_open: false,
            rail_anchor: None,
            rail_anim_from: None,
            rail_anim_seq: 0,
            clean_revision,
            refs,
            refs_refresh_scheduled: false,
            completion_source,
            completion: None,
            completion_scroll: gpui::ScrollHandle::new(),
            typeahead: None,
            typeahead_gate: Default::default(),
            probed_sizes: HashMap::new(),
            failed_retry_scheduled: false,
            _subscriptions: subscriptions,
        };
        // Kick off fetches for images already present in the description and
        // seed the reference-pill snapshot.
        this.sync_images(cx);
        this.sync_refs(cx);
        this
    }

    /// Current canonical GFM — what every persist site writes. The vendored
    /// serializer IS the canonical form on this path (no comrak
    /// `canonicalize` pass, see wysiwyg_parity.rs); the one thing it cannot
    /// express is the `&nbsp;` blank-line marker it trimmed on the way in
    /// (EXP-271), which [`restore_blank_line_markers`] writes back.
    pub fn markdown(&self, cx: &App) -> String {
        restore_blank_line_markers(&self.editor.read(cx).markdown(cx))
    }

    /// Replace the whole buffer (remote echo / dialog reset). Resets undo
    /// history, matching the vendored `replace_markdown` semantics.
    pub fn set_markdown(&mut self, markdown: &str, _window: &mut Window, cx: &mut Context<Self>) {
        let markdown = normalize_for_wysiwyg(markdown);
        self.editor
            .update(cx, |editor, cx| editor.replace_markdown(markdown, cx));
        // A full buffer replace discards any staged (unsubmitted) images.
        self.staged.clear();
        // EXP-261: programmatic loads are clean — the buffer now mirrors the
        // remote truth, so there is nothing user-authored to persist.
        self.clean_revision = self.editor.read(cx).revision();
        self.sync_images(cx);
        cx.notify();
    }

    /// EXP-261: has the user actually edited since the last load/save? Keyed
    /// off the vendored revision counter, which never moves on programmatic
    /// content loading — only on real edits.
    pub fn is_dirty(&self, cx: &App) -> bool {
        self.editor.read(cx).revision() != self.clean_revision
    }

    /// EXP-261: record that the current content was just persisted or synced
    /// through a path outside [`Self::save_now`] (the detail view's
    /// tab-switch flush saves through its own tRPC hook).
    pub fn mark_clean(&mut self, cx: &App) {
        self.clean_revision = self.editor.read(cx).revision();
    }

    /// Images staged in create-dialog mode (fed to the dialog's submit-time
    /// `upload_staged_images` + `rewrite_image_urls` flow).
    pub fn staged_images(&self, _cx: &App) -> Vec<StagedImage> {
        self.staged.clone()
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.focus_handle.contains_focused(window, cx)
    }

    pub fn focus(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.focus_first_block(cx));
    }

    /// EXP-285: caret to the very end of the document — the textarea
    /// "click the empty area below the text" affordance (the render's filler
    /// strip routes here).
    pub fn focus_end(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.focus_document_end(cx));
    }

    /// EXP-288: hand the HOST's tracked scroll handle to the vendored
    /// editor so its caret-follow machinery keeps the caret visible inside
    /// the host's scroll container while typing/pasting.
    pub fn set_scroll_handle(&mut self, handle: gpui::ScrollHandle, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, _| editor.set_external_scroll_handle(handle));
    }

    /// #LOGS-6: see [`gpui_markdown_editor::MarkdownEditor::mount_all_rows`].
    pub fn mount_all(&mut self, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| editor.mount_all_rows(cx));
    }

    // -- save ---------------------------------------------------------------

    fn save_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(on_save) = self.on_save.clone() else {
            return;
        };
        // EXP-261: everything up to the current revision is being persisted;
        // a later blur with no further edits must not re-save. The vendored
        // revision bumps synchronously inside `mark_dirty`, so structural
        // commits (image rewrite/resize) that call `save_now` right after
        // mutating already see their own bump here.
        self.clean_revision = self.editor.read(cx).revision();
        // A `draft://` URL must never reach the server. In detail mode a
        // still-uploading paste is stripped from THIS save; the upload's own
        // completion save re-adds it with the real attachment URL. The same
        // shared derivation backs every other persist site (EXP-261 —
        // `DescriptionEditor::markdown_for_save`, create-dialog submit).
        on_save(markdown_for_save(self.markdown(cx)), window, cx);
    }

    // -- image pipeline -----------------------------------------------------

    /// Post-change bookkeeping: adopt freshly pasted images (upload in detail
    /// mode, stage in dialog mode) and refresh resolutions.
    fn after_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let drained: Vec<StagedImage> = self
            .shared
            .paste_inbox
            .lock()
            .map(|mut inbox| inbox.drain(..).collect())
            .unwrap_or_default();
        for staged in drained {
            if sniff_format(&staged.content_type, &staged.bytes) == gpui::ImageFormat::Gif {
                if let Some(size) = images::probe_natural_size(&staged.bytes) {
                    self.probed_sizes.insert(staged.draft_url.clone(), size);
                }
                self.images.update(cx, |cache, cx| {
                    cache.insert_staged(staged.draft_url.clone(), &staged.content_type, staged.bytes.as_ref().clone(), cx);
                });
            }
            if self.upload_issue.is_some() {
                self.spawn_upload(staged, window, cx);
            } else {
                self.staged.push(staged);
            }
        }
        // EXP-868: no `sync_refs` here. The chip snapshot is team data, not
        // document data — the collection observers keep it live — and a
        // whole-team scan per keystroke made typing crawl.
        self.sync_images(cx);
    }

    /// #EXP-2125: a draft moved to another team: its members and issues are
    /// what the pills and the autocomplete read from now on.
    pub(crate) fn set_team(&mut self, team_id: String, cx: &mut Context<Self>) {
        self.completion_source = Some(store_completion_source(team_id.clone()));
        self.team_id = Some(team_id);
        self.sync_refs(cx);
        cx.notify();
    }

    /// Refresh the member/issue snapshot the pill decorator reads. Runs on
    /// init and whenever a collection behind it moves
    /// ([`Self::schedule_ref_refresh`]).
    fn sync_refs(&mut self, cx: &mut Context<Self>) {
        if let Some(team_id) = self.team_id.clone() {
            refresh_ref_state(&self.refs, &team_id, cx);
        }
    }

    /// EXP-423: queue ONE `sync_refs` for the end of the current effect
    /// cycle. The five collections behind the chip snapshot each notify
    /// separately, and a single Electric tick routinely touches more than
    /// one — refreshing per notification re-ran the whole team scan several
    /// times over for one tick's worth of change.
    fn schedule_ref_refresh(&mut self, cx: &mut Context<Self>) {
        if self.refs_refresh_scheduled {
            return;
        }
        self.refs_refresh_scheduled = true;
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            this.update(cx, |this, cx| {
                this.refs_refresh_scheduled = false;
                this.sync_refs(cx);
                cx.notify();
            })
            .ok();
        });
    }

    fn spawn_upload(&mut self, staged: StagedImage, window: &mut Window, cx: &mut Context<Self>) {
        let Some(transport) = self.images.read(cx).transport() else {
            return;
        };
        let Some(issue_id) = self.upload_issue.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let upload = {
                let staged = staged.clone();
                cx.background_executor()
                    .spawn(async move {
                        transport.upload(
                            &issue_id,
                            &staged.filename,
                            &staged.content_type,
                            &staged.bytes,
                        )
                    })
                    .await
            };
            match upload {
                Ok(uploaded) => {
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.adopt_uploaded_image(&staged, &uploaded.url, window, cx);
                    });
                }
                Err(error) => {
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.keep_failed_image(staged, &error, window, cx);
                    });
                }
            }
        })
        .detach();
    }

    /// Swap a staged image's `draft://` source for the canonical
    /// `/api/attachments/{id}` one it uploaded to, carrying the decoded bytes
    /// and the probed natural size across, and persist.
    ///
    /// EXP-878 made this public: the detail editor uploads through
    /// [`Self::spawn_upload`], but the create-issue DIALOG uploads onto its
    /// issue DRAFT (a row the composer owns and must create first), so the
    /// composer drives the transport itself and lands the result here. One
    /// adoption path, whichever side ran the upload.
    pub fn adopt_uploaded_image(
        &mut self,
        staged: &StagedImage,
        uploaded_url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let real_key = images::cache_key(uploaded_url).to_string();
        if let Ok(mut resolutions) = self.shared.resolutions.lock() {
            if let Some(existing) = resolutions.get(&staged.draft_url).cloned() {
                resolutions.insert(real_key.clone(), existing);
            }
        }
        // EXP-285: carry the probed natural size across the draft→real
        // rewrite so there is no one-frame letterbox flash before the next
        // sync re-probes.
        let draft_size = self.probed_sizes.get(&staged.draft_url).copied().or_else(|| {
            self.shared
                .natural_sizes
                .lock()
                .ok()
                .and_then(|sizes| sizes.get(&staged.draft_url).copied())
        });
        if let Some(size) = draft_size {
            self.probed_sizes.insert(real_key.clone(), size);
            if let Ok(mut sizes) = self.shared.natural_sizes.lock() {
                sizes.insert(real_key.clone(), size);
            }
        }
        self.images.update(cx, |cache, cx| {
            if cache.has(&staged.draft_url) {
                cache.alias(&staged.draft_url, real_key);
            } else {
                cache.insert_staged(real_key, &staged.content_type, staged.bytes.as_ref().clone(), cx);
            }
        });
        // The image is a real attachment now — it is no longer staged, so a
        // submit must not try to upload it a second time.
        self.staged
            .retain(|other| other.draft_url != staged.draft_url);
        let mut map = HashMap::new();
        map.insert(staged.draft_url.clone(), uploaded_url.to_string());
        self.editor
            .update(cx, |editor, cx| editor.rewrite_image_sources(&map, cx));
        self.refresh_editor_environment(cx);
        // Structural commit (masterplan §8.2): the insert has no blur to
        // ride on — persist immediately.
        self.save_now(window, cx);
    }

    /// A picture whose upload failed stays where it is: only the person takes
    /// it out. No save carries it yet, so the toast, the one thing that can
    /// send it again, stays until it is pressed or closed.
    fn keep_failed_image(&mut self, staged: StagedImage, error: &anyhow::Error, window: &mut Window, cx: &mut Context<Self>) {
        if !self.markdown(cx).contains(&staged.draft_url) {
            return;
        }
        let failed = api::attachment_upload::FailedUpload {
            filename: staged.filename.clone(),
            reason: api::attachment_upload::upload_failure_reason(error),
        };
        let view = cx.entity().downgrade();
        let retry = move |window: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.spawn_upload(staged.clone(), window, cx));
        };
        crate::toast::show(crate::action_error::failed_uploads(&[failed], retry, cx).until_closed(), window, cx);
    }

    /// EXP-878: append `fragment` as its own paragraph at the BOTTOM of the
    /// description — the create-issue dialog's draft upload of a video/audio
    /// file, which joins the description as a plain link (EXP-824) exactly
    /// like the detail view's `append_to_description`.
    pub fn append_paragraph(
        &mut self,
        fragment: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.markdown(cx);
        let next = if current.trim().is_empty() {
            fragment.to_string()
        } else {
            format!("{}\n\n{fragment}", current.trim_end())
        };
        self.set_markdown(&next, window, cx);
    }

    /// Recompute the resolver map from the live document (kicking off fetches
    /// through the authenticated cache) and repaint the editor if it moved.
    fn sync_images(&mut self, cx: &mut Context<Self>) {
        let origin = crate::image_actions::instance_origin(cx);
        if let Ok(mut current) = self.shared.origin.lock() {
            *current = origin;
        }
        let markdown = self.markdown(cx);
        let occurrences = crate::attachments_row::extract_image_occurrences(&markdown);
        let mut next: HashMap<String, ImageSourceResolution> = HashMap::new();
        let mut natural: HashMap<String, (f32, f32)> = HashMap::new();
        // EXP-1128: keys whose `Failed` is PERMANENT (a strip-decoded
        // picture) — the retry timer below must not loop on them.
        let mut unrenderable: std::collections::HashSet<String> = Default::default();
        for occurrence in &occurrences {
            let src = occurrence.url.as_str();
            if !images::is_hosted_src(src) {
                continue;
            }
            let key = images::cache_key(src).to_string();
            if next.contains_key(&key) {
                continue;
            }
            // Draft bytes were inserted by the paste handler; keep whatever
            // state they carry (Decoded, or Failed on upload error). Only a
            // GIF is Pending, until the cache has checked it.
            let draft = src.starts_with(DRAFT_SCHEME).then(|| {
                self.shared
                    .resolutions
                    .lock()
                    .ok()
                    .and_then(|resolutions| resolutions.get(&key).cloned())
                    .unwrap_or(ImageSourceResolution::Failed)
            });
            let checked = self.images.read(cx).has(&key);
            let resolution = if let Some(draft) = draft.filter(|draft| !checked || !matches!(draft, ImageSourceResolution::Pending)) {
                draft
            } else {
                let slot = self.images.update(cx, |cache, cx| cache.slot(&key, cx));
                match slot {
                    ImageSlot::Ready(image) => ImageSourceResolution::Decoded(image.encoded()),
                    // EXP-1128: the vendored editor takes only one
                    // `Arc<gpui::Image>`; a >16k px strip-decoded picture
                    // shows its unavailable placeholder rather than a blank.
                    ImageSlot::ReadyTall(_) => {
                        unrenderable.insert(key.clone());
                        ImageSourceResolution::Failed
                    }
                    ImageSlot::Loading => ImageSourceResolution::Pending,
                    ImageSlot::Failed(_) => ImageSourceResolution::Failed,
                    ImageSlot::Unrenderable => {
                        unrenderable.insert(key.clone());
                        ImageSourceResolution::Failed
                    }
                }
            };
            // EXP-285: natural size — the synced `attachments` row first
            // (the cross-client contract stays authoritative), else a
            // memoized header probe of the decoded bytes. Without a size the
            // vendored editor letterboxes the picture in a max-height
            // Contain box (huge empty bands) — this makes every draft paste
            // and dimension-less legacy row render aspect-correct.
            let size = crate::markdown::attachment_natural_size(src, cx).or_else(|| {
                if let Some(memoized) = self.probed_sizes.get(&key).copied() {
                    return Some(memoized);
                }
                let ImageSourceResolution::Decoded(image) = &resolution else {
                    return None;
                };
                let probed = images::probe_natural_size(&image.bytes);
                if let Some(probed) = probed {
                    self.probed_sizes.insert(key.clone(), probed);
                }
                probed
            });
            if let Some(size) = size {
                natural.insert(key.clone(), size);
            }
            next.insert(key, resolution);
        }

        // EXP-824: standalone attachment LINKS whose synced row is media.
        // The vendored editor asks `media_info(src)` and renders a tile; its
        // `resolve(src)` is then the poster frame, so the resolution slot
        // for the link's key holds the `?poster=1` fetch (or `Pending` for a
        // row without a poster — never `Failed`, which would loop the
        // retry timer for something that cannot succeed).
        let mut media: HashMap<String, gpui_markdown_editor::MediaInfo> = HashMap::new();
        let origin = crate::queries::instance_origin(cx);
        // EXP-868: this runs per keystroke — a document with no attachment
        // path cannot hold a media link, so skip the full block parse.
        let blocks = if markdown.contains("/api/attachments/") {
            crate::markdown::parse::markdown_to_blocks_for(
                &markdown,
                crate::markdown::parse::SoftBreakMode::Space,
                origin.as_deref(),
            )
        } else {
            Vec::new()
        };
        for block in blocks {
            let crate::markdown::ContentBlock::AttachmentLink { url, .. } = block else {
                continue;
            };
            let key = images::cache_key(&url).to_string();
            if media.contains_key(&key) {
                continue;
            }
            let Some(tile) = crate::media_tile::MediaTile::for_url(&url, cx) else {
                continue;
            };
            let resolution = match &tile.poster_url {
                Some(poster_url) => {
                    match self.images.update(cx, |cache, cx| cache.slot(poster_url, cx)) {
                        ImageSlot::Ready(image) => ImageSourceResolution::Decoded(image.encoded()),
                        // Same as above: no single-image form for strips.
                        ImageSlot::ReadyTall(_) => {
                            unrenderable.insert(key.clone());
                            ImageSourceResolution::Failed
                        }
                        ImageSlot::Loading => ImageSourceResolution::Pending,
                        ImageSlot::Failed(_) => ImageSourceResolution::Failed,
                        ImageSlot::Unrenderable => {
                            unrenderable.insert(key.clone());
                            ImageSourceResolution::Failed
                        }
                    }
                }
                None => ImageSourceResolution::Pending,
            };
            if let Some(size) = tile.natural {
                natural.insert(key.clone(), size);
            }
            media.insert(key.clone(), media_info_for(&tile));
            next.insert(key, resolution);
        }
        let media_changed = self
            .shared
            .media
            .lock()
            .map(|mut current| {
                if *current == media {
                    false
                } else {
                    *current = media;
                    true
                }
            })
            .unwrap_or(false);

        let sizes_changed = self
            .shared
            .natural_sizes
            .lock()
            .map(|mut sizes| {
                if *sizes == natural {
                    false
                } else {
                    *sizes = natural;
                    true
                }
            })
            .unwrap_or(false);
        // EXP-354: a failed FETCH (never a failed `draft://` upload — its
        // bytes are gone for good) must not stay broken until the issue is
        // reopened. The block editor re-fetches from its render loop; this
        // surface has no render-driven `slot()` call, so schedule the retry
        // explicitly.
        let any_failed_fetch = next.iter().any(|(key, resolution)| {
            matches!(resolution, ImageSourceResolution::Failed)
                && !key.starts_with(DRAFT_SCHEME)
                && !unrenderable.contains(key)
        });
        let changed = self
            .shared
            .resolutions
            .lock()
            .map(|mut resolutions| {
                if images::resolutions_equal(&resolutions, &next) {
                    false
                } else {
                    *resolutions = next;
                    true
                }
            })
            .unwrap_or(false);
        if changed || sizes_changed || media_changed {
            self.refresh_editor_environment(cx);
        }
        if any_failed_fetch {
            self.schedule_failed_retry(cx);
        }
    }

    /// EXP-354: one delayed re-sync per failure round. After the backoff the
    /// `Failed` slots are evicted so [`ImageCache::slot`] re-fetches
    /// immediately, and a transport that was missing at construction (editor
    /// built mid-login) is re-resolved. Still-failing images re-enter through
    /// `sync_images`, so the retry keeps its `IMAGE_RETRY_AFTER` cadence.
    fn schedule_failed_retry(&mut self, cx: &mut Context<Self>) {
        if self.failed_retry_scheduled {
            return;
        }
        self.failed_retry_scheduled = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(crate::markdown::IMAGE_RETRY_AFTER)
                .await;
            this.update(cx, |this, cx| {
                this.failed_retry_scheduled = false;
                if this.images.read(cx).transport().is_none() {
                    let transport = queries::attachment_transport(cx);
                    this.images
                        .update(cx, |cache, _| cache.set_transport(transport));
                }
                this.images.update(cx, |cache, _| cache.evict_failed());
                this.sync_images(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Redistribute the (unchanged) environment so the vendored editor
    /// rebuilds its image runtimes against the fresh resolver state.
    fn refresh_editor_environment(&mut self, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            let environment = editor.environment().clone();
            editor.set_environment(environment, cx);
        });
    }

    fn commit_image_width(
        &mut self,
        src: &str,
        width: Option<f32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next_src =
            crate::markdown::image_url::src_with_width(src, width.map(|w| w.max(1.0) as u32));
        if next_src == src {
            return;
        }
        let mut map = HashMap::new();
        map.insert(src.to_string(), next_src);
        self.editor
            .update(cx, |editor, cx| editor.rewrite_image_sources(&map, cx));
        // Resize is a structural commit — persist immediately (EXP-256).
        self.save_now(window, cx);
    }

    fn delete_image(&mut self, src: &str, window: &mut Window, cx: &mut Context<Self>) {
        let markdown = self.markdown(cx);
        // EXP-824: a media tile is a standalone LINK paragraph, not an image
        // occurrence — its removal is line-level surgery on that paragraph.
        let next = match crate::media_tile::remove_media_link_paragraph(&markdown, src) {
            Some(next) => next,
            None => {
                let occurrences = crate::attachments_row::extract_image_occurrences(&markdown);
                let Some(index) = occurrences
                    .iter()
                    .position(|occurrence| occurrence.url == src)
                else {
                    return;
                };
                crate::attachments_row::remove_image_occurrence(&markdown, index)
            }
        };
        // The occurrence indices were computed on the restored (save-form)
        // markdown above; the RELOAD must go through the same normalization
        // as every other load path, or `&nbsp;` blank-line markers render as
        // literal text (the vendored engine has no notion of HTML entities).
        self.editor
            .update(cx, |editor, cx| {
                editor.replace_markdown(normalize_for_wysiwyg(&next), cx)
            });
        self.sync_images(cx);
        self.save_now(window, cx);
    }

    // -- rail link + image ---------------------------------------------------

    /// Web parity (`LinkControl.open`): the field opens prefilled with the
    /// link already under the caret, so retargeting is an edit, not a retype.
    pub(super) fn open_link_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let existing = self.editor.read(cx).format_state(window, cx).link;
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("https://…");
            if let Some(existing) = existing {
                state.set_value(existing, window, cx);
            }
            state
        });
        let subscription = cx.subscribe_in(&input, window, |this, _input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.apply_link(window, cx);
            }
        });
        input.focus_handle(cx).focus(window, cx);
        self.link_input = Some((input, subscription));
        cx.notify();
    }

    pub(super) fn close_link_editor(&mut self, cx: &mut Context<Self>) {
        self.link_input = None;
        cx.notify();
    }

    /// Web parity (`LinkControl.apply`): an empty URL clears the link instead
    /// of doing nothing.
    pub(super) fn apply_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((input, _)) = self.link_input.take() else {
            return;
        };
        let target = input.read(cx).value().trim().to_string();
        let target = (!target.is_empty()).then_some(target);
        self.editor.update(cx, |editor, cx| {
            editor.apply_format(FormatCommand::Link(target), window, cx);
        });
        cx.notify();
    }

    /// Web parity (`LinkControl.remove`).
    pub(super) fn remove_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.link_input = None;
        self.editor.update(cx, |editor, cx| {
            editor.apply_format(FormatCommand::Link(None), window, cx);
        });
        cx.notify();
    }

    /// EXP-335: wire the rail's attach button to the host's Files flow.
    pub fn set_attach_handler(&mut self, handler: OnAttachFiles) {
        self.on_attach_files = Some(handler);
    }

    /// EXP-1247: route every "Attach file" pick to `handler` as a FILE (no
    /// inline detour). Drops and the image button keep inlining.
    pub fn set_attach_as_file_handler(&mut self, handler: OnAttachFiles) {
        self.on_attach_as_file = Some(handler);
    }

    /// EXP-335: does the rail render the attach button?
    pub(super) fn has_attach_handler(&self) -> bool {
        self.on_attach_files.is_some() || self.on_attach_as_file.is_some()
    }

    /// Rail "Attach file": any file type. EXP-1247: with an as-file hook
    /// every pick goes there (a file, never inlined); without one, inline
    /// images embed at the caret and everything else rides the attach hook.
    pub(super) fn pick_attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.on_attach_files.is_none() && self.on_attach_as_file.is_none() {
            return;
        }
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
            this.update_in(cx, |this, window, cx| {
                if let Some(on_attach) = this.on_attach_as_file.clone() {
                    on_attach(paths, window, cx);
                    return;
                }
                let (images, others): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| {
                    crate::markdown::image_paste::is_inline_image_path(path)
                });
                for path in images {
                    this.editor.update(cx, |editor, cx| {
                        editor.insert_image_path(path, window, cx);
                    });
                }
                if !others.is_empty() {
                    if let Some(on_attach) = this.on_attach_files.clone() {
                        on_attach(others, window, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Rail "Insert image": pick files and feed them through the SAME
    /// materialize path a paste takes, so staging/upload behaves identically.
    pub(super) fn pick_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            this.update_in(cx, |this, window, cx| {
                for path in paths {
                    this.editor.update(cx, |editor, cx| {
                        editor.insert_image_path(path, window, cx);
                    });
                }
            })
            .ok();
        })
        .detach();
    }

    // -- emoji --------------------------------------------------------------

    /// EXP-551: insert a picked glyph at the caret and close the popover.
    /// Goes through the vendored `insert_text_at_caret`, which re-focuses the
    /// block the popover click blurred.
    pub(super) fn insert_emoji(&mut self, unicode: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.insert_text_at_caret(unicode, window, cx);
        });
        self.emoji_open = false;
        cx.notify();
    }

    pub(super) fn set_emoji_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.emoji_open != open {
            self.emoji_open = open;
            cx.notify();
        }
    }

    // -- autocomplete -------------------------------------------------------

    fn refresh_completion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let had = self.completion.is_some();
        self.completion = None;
        // SLOP-28: an open typeahead holds the focus; nothing re-triggers
        // under it.
        if self.typeahead.is_some() {
            if had {
                cx.notify();
            }
            return;
        }
        if let Some(source) = self.completion_source.clone() {
            if let Some(text) = self.editor.read(cx).focused_text_before_caret(window, cx) {
                // SLOP-28: a `#` token opens THE search list at the caret.
                if let Some(team_id) = source.issue_team_id() {
                    if let Some(prefill) = self.typeahead_gate.open_on(&text, text.len()) {
                        self.open_typeahead(team_id, prefill, window, cx);
                        cx.notify();
                        return;
                    }
                }
                if let Some(token) = detect_trigger(&text, text.len())
                    .filter(|token| token.trigger != crate::markdown::CompletionTrigger::IssueRef)
                {
                    // EXP-551: `:tada:` — a CLOSED token whose query is an
                    // exact shortcode commits straight away, so the habit of
                    // typing both colons never leaves literal shortcode text.
                    if token.closed {
                        if let Some(unicode) = crate::markdown::exact_emoji(&token.query, cx) {
                            self.editor.update(cx, |editor, cx| {
                                editor.replace_text_before_caret(
                                    text.len() - token.start,
                                    &unicode,
                                    window,
                                    cx,
                                );
                            });
                            // EXP-600: the auto-commit records a recent like a
                            // picker pick does (web parity).
                            crate::emoji::push_recent_emoji(cx, &unicode);
                            if had {
                                cx.notify();
                            }
                            return;
                        }
                    }
                    let items = source.query(token.trigger, &token.query, cx);
                    if !items.is_empty() {
                        self.completion = Some(ActiveCompletion {
                            token_len: text.len() - token.start,
                            items,
                            selected: 0,
                        });
                    }
                }
            }
        }
        if had || self.completion.is_some() {
            cx.notify();
        }
    }

    /// SLOP-28: open the `#` typeahead on `prefill`, hung off the caret (read
    /// now: the caret's block loses focus to the search field).
    fn open_typeahead(
        &mut self,
        team_id: String,
        prefill: crate::picker::search_list::TypeaheadPrefill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(caret) = self.editor.read(cx).caret_viewport_bounds(window, cx) else {
            return;
        };
        let anchor = crate::picker::search_list::CaretAnchor {
            left: caret.origin.x,
            top: caret.origin.y,
            bottom: caret.origin.y + caret.size.height,
        };
        self.typeahead = Some(crate::picker::search_list::OpenIssueTypeahead::open(
            team_id,
            prefill,
            anchor,
            window,
            cx,
            |this: &mut Self, event, token, window, cx| this.on_typeahead_event(event, token, window, cx),
        ));
    }

    /// SLOP-28: a pick writes `#IDENT ` over the token; Escape leaves the
    /// text as typed; Backspace in the empty field deletes the token; the
    /// caret's block gets the focus back on all three (a click away keeps
    /// it where it went).
    fn on_typeahead_event(
        &mut self,
        event: &crate::picker::search_list::IssueTypeaheadEvent,
        token: &crate::picker::search_list::TypeaheadPrefill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::picker::search_list::{typeahead_insert, IssueTypeaheadEvent};
        self.typeahead = None;
        let (bytes_back, replacement) = match event {
            IssueTypeaheadEvent::Pick(identifier) => (token.token_len(), typeahead_insert(identifier)),
            IssueTypeaheadEvent::Close { delete_token: true } => (token.token_len(), String::new()),
            IssueTypeaheadEvent::Close { delete_token: false } => {
                self.typeahead_gate.close(token.start);
                (0, String::new())
            }
            IssueTypeaheadEvent::Dismiss => {
                self.typeahead_gate.close(token.start);
                cx.notify();
                return;
            }
        };
        self.editor.update(cx, |editor, cx| {
            editor.replace_text_before_caret_and_refocus(bytes_back, &replacement, window, cx);
        });
        cx.notify();
    }

    fn accept_completion(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(completion) = self.completion.take() else {
            return;
        };
        let Some(item) = completion.items.get(index) else {
            return;
        };
        // Insert the canonical interchange form plus the same trailing space
        // the block editor adds.
        let replacement = format!("{} ", item.insert);
        self.editor.update(cx, |editor, cx| {
            editor.replace_text_before_caret(completion.token_len, &replacement, window, cx);
        });
        // EXP-600: a typeahead pick feeds the picker's Recent row too (web
        // parity — the emoji insert IS the base unicode the recents store).
        if item.trigger == crate::markdown::CompletionTrigger::Emoji {
            let unicode = item.insert.clone();
            crate::emoji::push_recent_emoji(cx, &unicode);
        }
        cx.notify();
    }

    fn move_completion(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(completion) = self.completion.as_mut() {
            let len = completion.items.len() as isize;
            if len > 0 {
                completion.selected =
                    (completion.selected as isize + delta).rem_euclid(len) as usize;
                self.completion_scroll.scroll_to_item(completion.selected);
                cx.notify();
            }
        }
    }

    /// EXP-307: capture-phase ACTION handlers while the popup is open. gpui
    /// dispatches matched key BINDINGS before any key-down listener runs, and
    /// the vendored editor binds enter/up/down/tab/escape in its own key
    /// context — so while a block is focused those keys arrive here as the
    /// editor's actions (`Newline`, `FocusPrev`, …), never as raw key events.
    /// This wrapper is the focused block's ancestor, so its capture handlers
    /// run before the editor's own and can claim the keystroke for the
    /// completion popup (the block-editor comment composer does the same with
    /// gpui-component's input actions).
    fn on_editor_newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        if self.link_input.is_some() {
            self.apply_link(window, cx);
            cx.stop_propagation();
            return;
        }
        if let Some(selected) = self.completion.as_ref().map(|completion| completion.selected) {
            self.accept_completion(selected, window, cx);
            cx.stop_propagation();
        }
    }

    fn on_editor_indent(&mut self, _: &IndentBlock, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(selected) = self.completion.as_ref().map(|completion| completion.selected) {
            self.accept_completion(selected, window, cx);
            cx.stop_propagation();
        }
    }

    fn on_editor_focus_prev(&mut self, _: &FocusPrev, _: &mut Window, cx: &mut Context<Self>) {
        if self.completion.is_some() {
            self.move_completion(-1, cx);
            cx.stop_propagation();
        }
    }

    fn on_editor_focus_next(&mut self, _: &FocusNext, _: &mut Window, cx: &mut Context<Self>) {
        if self.completion.is_some() {
            self.move_completion(1, cx);
            cx.stop_propagation();
        }
    }

    fn on_editor_dismiss(
        &mut self,
        _: &DismissTransientUi,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.image_menu.is_some() {
            self.image_menu = None;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if self.link_input.is_some() {
            self.close_link_editor(cx);
            cx.stop_propagation();
            return;
        }
        if self.completion.is_some() {
            self.completion = None;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        // EXP-568: Escape walks the rail back a page rather than dropping the
        // selection — the selection is what the user is about to format.
        if self.lists_open {
            self.set_lists_open(false, cx);
            cx.stop_propagation();
            return;
        }
        if self.rail_mode != RailMode::Main {
            self.set_rail_mode(RailMode::Main, window, cx);
            cx.stop_propagation();
        }
    }

    /// Capture-phase keys while the popup is open — the fallback for keys the
    /// vendored editor does NOT bind (when a binding matches, gpui dispatches
    /// the action instead and the handlers above run).
    fn on_key_down_capture(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.image_menu.is_some() && event.keystroke.key.as_str() == "escape" {
            self.image_menu = None;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        // Web parity: Enter commits the link field, Escape abandons it.
        if self.link_input.is_some() {
            match event.keystroke.key.as_str() {
                "enter" => {
                    self.apply_link(window, cx);
                    cx.stop_propagation();
                    return;
                }
                "escape" => {
                    self.close_link_editor(cx);
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
        }
        if self.completion.is_none() {
            // EXP-568: the rail's own back step, for the keystrokes the
            // vendored editor does not bind to `DismissTransientUi`.
            if event.keystroke.key.as_str() == "escape" {
                if self.lists_open {
                    self.set_lists_open(false, cx);
                    cx.stop_propagation();
                } else if self.rail_mode != RailMode::Main {
                    self.set_rail_mode(RailMode::Main, window, cx);
                    cx.stop_propagation();
                }
            }
            return;
        }
        match event.keystroke.key.as_str() {
            "up" => {
                self.move_completion(-1, cx);
                cx.stop_propagation();
            }
            "down" => {
                self.move_completion(1, cx);
                cx.stop_propagation();
            }
            "enter" | "tab" => {
                let selected = self
                    .completion
                    .as_ref()
                    .map(|completion| completion.selected)
                    .unwrap_or(0);
                self.accept_completion(selected, window, cx);
                cx.stop_propagation();
            }
            "escape" => {
                self.completion = None;
                cx.notify();
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    fn render_completion(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let completion = self.completion.as_ref()?;
        let caret = self.editor.read(cx).caret_viewport_bounds(window, cx)?;
        let selected = completion.selected;
        // Owned copies: the shared row body needs `&mut App` (avatar cache),
        // which cannot coexist with a live `self.completion`/theme borrow.
        let items: Vec<crate::markdown::CompletionItem> = completion.items.clone();
        let rows: Vec<gpui::AnyElement> = items
            .into_iter()
            .enumerate()
            .map(|(index, item)| {
                typeahead_row(
                    gpui::ElementId::from(("wysiwyg-completion-item", index)),
                    index == selected,
                    cx,
                )
                // EXP-892: the selected row is the ONLY tinted one, and
                // hovering MOVES the selection onto the row under the
                // pointer instead of painting a second highlight.
                .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                    if !*hovered {
                        return;
                    }
                    if let Some(completion) = this.completion.as_mut() {
                        if completion.selected != index {
                            completion.selected = index;
                            cx.notify();
                        }
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, window, cx| {
                        this.accept_completion(index, window, cx);
                    }),
                )
                // EXP-426: the shared decorated row — status glyph for
                // `#`, avatar for `@`.
                .child(crate::markdown::completion_row_content(&item, cx))
                .into_any_element()
            })
            .collect();
        // EXP-970: the ONE typeahead surface — capped, scrolling, and
        // flipped above the caret when the room below runs out.
        Some(typeahead_menu(
            "wysiwyg-completion",
            TypeaheadArm::Anchored {
                caret_left: caret.origin.x,
                caret_top: caret.origin.y,
                caret_bottom: caret.origin.y + caret.size.height,
            },
            rows,
            &self.completion_scroll,
            window,
            cx,
        ))
    }

    // -- image context menu -------------------------------------------------

    fn render_image_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let menu = self.image_menu.as_ref()?;
        let src = menu.src.clone();
        let key = images::cache_key(&src).to_string();
        let own_attachment = key.starts_with("/api/attachments/");
        // #EXP-1968: a refused picture's block (its link or alt) carries no
        // image rows, only its removal.
        let loads = src.starts_with(DRAFT_SCHEME) || crate::image_actions::source_allowed(&src, cx);
        // EXP-824: the `…` menu of a media tile — Open in player · Preview ·
        // Download · Remove from description (no "View image" / copy).
        let media = crate::media_tile::MediaTile::for_url(&src, cx);
        let theme = cx.theme();

        // EXP-421: parity with the web image menu — icons per row and a
        // destructive "Remove from description" (Copy link is gone on both).
        let item = |id: &'static str,
                    label: &'static str,
                    icon: crate::icons::ExpIcon,
                    destructive: bool| {
            let (icon_color, label_color) = if destructive {
                (theme.danger, theme.danger)
            } else {
                (theme.muted_foreground, theme.popover_foreground)
            };
            h_flex()
                .id(id)
                .px_3()
                .py_1()
                .gap_2()
                .text_sm()
                .rounded_sm()
                .cursor_pointer()
                .hover(|style| style.bg(theme.muted))
                .child(Icon::from(icon).size_4().text_color(icon_color))
                .child(
                    div()
                        .text_color(label_color)
                        .child(SharedString::from(label)),
                )
        };

        let images_entity = self.images.clone();
        let mut list = div()
            .flex()
            .flex_col()
            .py_1()
            .min_w(px(160.))
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow_md();
        if let Some(tile) = media.clone() {
            list = list
                .child(
                    item(
                        "wysiwyg-media-open",
                        "Open in player",
                        crate::icons::ExpIcon::Play,
                        false,
                    )
                    .on_mouse_down(MouseButton::Left, {
                        let tile = tile.clone();
                        cx.listener(move |this, _event, window, cx| {
                            this.image_menu = None;
                            crate::media_tile::open_media_in_player(
                                tile.attachment_id.clone(),
                                tile.label.clone(),
                                window,
                                cx,
                            );
                            cx.notify();
                        })
                    }),
                )
                .child(
                    item(
                        "wysiwyg-media-preview",
                        "Preview",
                        crate::icons::registry::UI_WATCH,
                        false,
                    )
                    .on_mouse_down(MouseButton::Left, {
                        let images = images_entity.clone();
                        cx.listener(move |this, _event, window, cx| {
                            this.image_menu = None;
                            crate::image_preview::open_media_preview(
                                tile.clone(),
                                Some(images.clone()),
                                window,
                                cx,
                            );
                            cx.notify();
                        })
                    }),
                );
        } else if loads {
            list = list.child(
                item(
                    "wysiwyg-image-view",
                    "View image",
                    crate::icons::registry::UI_WATCH,
                    false,
                )
                .on_mouse_down(MouseButton::Left, {
                    let key = key.clone();
                    let images = images_entity.clone();
                    cx.listener(move |this, _event, window, cx| {
                        this.image_menu = None;
                        // The layout probe covers external URLs the synced
                        // attachment fallback can't size.
                        let natural = this
                            .shared
                            .natural_sizes
                            .lock()
                            .ok()
                            .and_then(|sizes| sizes.get(&key).copied());
                        crate::image_preview::open_image_preview(
                            key.clone(),
                            String::new(),
                            natural,
                            Some(images.clone()),
                            window,
                            cx,
                        );
                        cx.notify();
                    })
                }),
            );
        }
        if own_attachment {
            list = list.child(
                item(
                    "wysiwyg-image-download",
                    "Download",
                    crate::icons::registry::UI_DOWNLOAD,
                    false,
                )
                .on_mouse_down(MouseButton::Left, {
                    let key = key.clone();
                    let images = images_entity.clone();
                    cx.listener(move |this, _event, window, cx| {
                        this.image_menu = None;
                        download_image(key.clone(), &images, window, cx);
                        cx.notify();
                    })
                }),
            );
            // Never for media: the cache holds at most the poster under a
            // different key.
            if media.is_none() {
                list = list.child(
                    item(
                        "wysiwyg-image-copy",
                        domain::contract::IMAGE_ACTIONS_COPY_IMAGE,
                        crate::icons::registry::UI_COPY,
                        false,
                    )
                    .on_mouse_down(MouseButton::Left, {
                        let key = key.clone();
                        let images = images_entity.clone();
                        cx.listener(move |this, _event, window, cx| {
                            this.image_menu = None;
                            // #EXP-1947: THE copy (original bytes as PNG, the toasts).
                            crate::image_actions::copy_attachment_image(&key, Some(&images), window, cx);
                            cx.notify();
                        })
                    }),
                );
            }
        }
        list = list
            .when(media.is_some() || loads, |list| list.child(div().my_1().h(px(1.)).bg(theme.border)))
            .child(
                item(
                    "wysiwyg-image-delete",
                    "Remove from description",
                    crate::icons::registry::UI_DELETE,
                    true,
                )
                .on_mouse_down(MouseButton::Left, {
                    let src = src.clone();
                    cx.listener(move |this, _event, window, cx| {
                        this.image_menu = None;
                        this.delete_image(&src, window, cx);
                        cx.notify();
                    })
                }),
            );

        Some(
            deferred(
                anchored()
                    .position(point(menu.position.x, menu.position.y))
                    .snap_to_window_with_margin(px(8.))
                    .child(list),
            )
            .with_priority(2),
        )
    }

    /// EXP-587: the static insert bar under the description — emoji · image ·
    /// attach, Linear-style. These used to ride the floating rail, but the
    /// rail only exists over a SELECTION, and inserting there replaced the
    /// selected text. Down here they act at the caret (or the last active
    /// block when the press itself blurred it — `insert_text_at_caret` and
    /// the image pipeline resolve through `format_target`).
    ///
    /// EXP-598: one step up from the rail's `icon_button` (Medium → 26px hit
    /// boxes, 1rem glyphs) — the xsmall rail treatment read as misaligned
    /// specks down here. The centered glyphs inside the boxes supply the
    /// leading margin that lines them up with the editor text above.
    fn insert_bar_button(
        id: &'static str,
        icon: crate::icons::ExpIcon,
        tooltip: &'static str,
    ) -> Button {
        Button::new(id)
            .ghost()
            .cursor_pointer()
            .with_size(gpui_component::Size::Medium)
            .icon(Icon::from(icon))
            .tooltip(tooltip)
    }

    fn render_insert_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        h_flex()
            .w_full()
            .flex_none()
            .items_center()
            .gap_1()
            .pt_1p5()
            // EXP-1191: the first GLYPH sits on the text edge (the blocks'
            // own padding), its ghost hover fill hanging outside it.
            .pl(px(super::WYSIWYG_BLOCK_PADDING_X - INSERT_BAR_ICON_INSET))
            .text_color(muted)
            .child(crate::emoji_picker::emoji_picker_popover(
                "wysiwyg-insert-emoji-popover",
                Self::insert_bar_button("wysiwyg-insert-emoji", registry::EDITOR_EMOJI, "Emoji"),
                self.emoji_picker.clone(),
                self.emoji_open,
                cx.listener(|this, open: &bool, _window, cx| {
                    this.set_emoji_open(*open, cx);
                }),
            ))
            .child(
                Self::insert_bar_button(
                    "wysiwyg-insert-image",
                    registry::EDITOR_IMAGE,
                    "Insert image",
                )
                .on_click(cx.listener(|this, _, window, cx| this.pick_image(window, cx))),
            )
            // EXP-335: hidden for hosts without a Files destination (the
            // action-prompt editor has none).
            .when(self.has_attach_handler(), |bar| {
                bar.child(
                    Self::insert_bar_button(
                        "wysiwyg-insert-attach",
                        registry::UI_ATTACH,
                        "Attach file",
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.pick_attach(window, cx))),
                )
            })
    }

    /// Click-anywhere-to-dismiss layer under the open image menu. A plain
    /// `on_mouse_down` on the wrapper cannot do this job: the editor's blocks
    /// stop propagation on mouse-down, and clicks outside the description slot
    /// never reach the wrapper at all.
    fn render_image_menu_backdrop(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        self.image_menu.as_ref()?;
        let viewport = window.viewport_size();
        let dismiss = |this: &mut Self, cx: &mut Context<Self>| {
            this.image_menu = None;
            cx.notify();
        };
        Some(
            deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .w(viewport.width)
                        .h(viewport.height)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, _window, cx| dismiss(this, cx)),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, _event, _window, cx| dismiss(this, cx)),
                        ),
                ),
            )
            .with_priority(1),
        )
    }
}

impl Focusable for WysiwygDescription {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for WysiwygDescription {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "WysiwygDescription").entered();
        // EXP-568: the floating rail renders from HERE, so both hosts (issue
        // detail and the create-issue dialog) get it without wiring — the
        // pinned toolbars they used to mount are gone.
        let rail = self.render_rail(window, cx);
        let completion_popup = self.render_completion(window, cx);
        // SLOP-28: the open `#` typeahead.
        let typeahead = self
            .typeahead
            .as_ref()
            .map(|typeahead| typeahead.render(window, cx));
        let menu_backdrop = self.render_image_menu_backdrop(window, cx);
        // EXP-285: a flex column that STRETCHES when the host slot gives it
        // height, with a trailing filler strip below the (content-hugging
        // embedded) editor. Clicking the filler focuses the document end —
        // the textarea affordance; without it the leftover slot area was a
        // dead zone where clicks (and therefore typing) went nowhere. The
        // filler sits below the editor, so it can never shadow the editor's
        // own gap-click handling.
        v_flex()
            .w_full()
            .flex_1()
            // #EXP-2253: the composers' drop look while files hover the
            // editor (its own `ExternalFilesDropped` takes the drop).
            .rounded(px(theme::tokens::radius::MD))
            .drag_over::<gpui::ExternalPaths>(|style, paths, _, _| crate::composer::file_drop_look(style, paths))
            .track_focus(&self.focus_handle)
            .capture_key_down(cx.listener(Self::on_key_down_capture))
            .capture_action(cx.listener(Self::on_editor_newline))
            .capture_action(cx.listener(Self::on_editor_indent))
            .capture_action(cx.listener(Self::on_editor_focus_prev))
            .capture_action(cx.listener(Self::on_editor_focus_next))
            .capture_action(cx.listener(Self::on_editor_dismiss))
            // #EXP-1739: the editor is what its image menu follows.
            .child(gpui_component::overlay_anchor::anchor_source("description-editor-anchor", self.editor.clone()))
            .child(
                div()
                    .w_full()
                    .flex_1()
                    .min_h(px(24.))
                    // EXP-421: the filler is a text-entry surface (clicking
                    // focuses the document end), so it shows the I-beam like
                    // the editor itself.
                    .cursor(gpui::CursorStyle::IBeam)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.focus_end(window, cx)),
                    ),
            )
            .child(self.render_insert_bar(cx))
            .children(rail)
            .children(completion_popup)
            .children(typeahead)
            .children(menu_backdrop)
            .children(self.render_image_menu(cx))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use gpui::TestAppContext;

    use super::*;
    use crate::markdown::autocomplete::{CompletionItem, CompletionTrigger};
    use crate::markdown::{AttachmentTransport, UploadedImage};

    /// A valid 1×1 PNG (imagesize can probe its header).
    const PNG_1X1: [u8; 67] = [
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    /// Fetch-only transport: fails the first `failures` fetches, then serves
    /// [`PNG_1X1`]. Uploads are unreachable in these tests.
    struct StubTransport {
        failures_left: AtomicUsize,
        fetches: AtomicUsize,
    }

    impl StubTransport {
        fn new(failures: usize) -> Arc<Self> {
            Arc::new(Self {
                failures_left: AtomicUsize::new(failures),
                fetches: AtomicUsize::new(0),
            })
        }
    }

    impl AttachmentTransport for StubTransport {
        fn upload(
            &self,
            _issue_id: &str,
            _filename: &str,
            _content_type: &str,
            _bytes: &[u8],
        ) -> anyhow::Result<UploadedImage> {
            unreachable!("fetch-only stub")
        }

        fn upload_session(
            &self,
            _session_id: &str,
            _filename: &str,
            _content_type: &str,
            _bytes: &[u8],
        ) -> anyhow::Result<UploadedImage> {
            unreachable!("fetch-only stub")
        }

        fn upload_team_session_file(
            &self,
            _team_id: &str,
            _filename: &str,
            _content_type: &str,
            _bytes: &[u8],
        ) -> anyhow::Result<UploadedImage> {
            unreachable!("fetch-only stub")
        }

        fn upload_draft(
            &self,
            _draft_id: &str,
            _filename: &str,
            _content_type: &str,
            _bytes: &[u8],
        ) -> anyhow::Result<UploadedImage> {
            unreachable!("fetch-only stub")
        }

        fn fetch(&self, _url: &str) -> anyhow::Result<Vec<u8>> {
            self.fetches.fetch_add(1, Ordering::SeqCst);
            if self
                .failures_left
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                    left.checked_sub(1)
                })
                .is_ok()
            {
                anyhow::bail!("stubbed network failure");
            }
            Ok(PNG_1X1.to_vec())
        }
    }

    fn resolution_of(view: &WysiwygDescription, key: &str) -> Option<ImageSourceResolution> {
        view.shared.resolutions.lock().unwrap().get(key).cloned()
    }

    // #ARC-134: a pasted GIF is checked off the main thread; what it is then
    // also counts under the address it was uploaded to in the meantime.
    #[gpui::test]
    async fn a_pasted_gif_shows_after_its_check(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            WysiwygDescription::new(None, None, "Add description...", "hello", None, window, cx)
        });
        let mut gif = Vec::new();
        image::codecs::gif::GifEncoder::new(&mut gif)
            .encode_frame(image::Frame::new(image::RgbaImage::new(6, 4)))
            .unwrap();
        let odd = [&gif[..gif.len() - 1], &[0x42]].concat();
        for (bytes, shown) in [(gif.clone(), true), (odd, true), (gif[..gif.len() / 2].to_vec(), false)] {
            let real = "/api/attachments/real";
            let url = cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    let handler = images::WysiwygPasteHandler { state: view.shared.clone() };
                    let source = gpui_markdown_editor::PastedImage::Encoded { bytes: bytes.into(), suggested_extension: "gif".into() };
                    let target = gpui_markdown_editor::ImagePasteHandler::materialize(&handler, source, None).unwrap();
                    view.set_markdown(&format!("![a]({})", target.source), window, cx);
                    view.after_change(window, cx);
                    assert!(matches!(resolution_of(view, &target.source), Some(ImageSourceResolution::Pending)));
                    view.images.update(cx, |cache, _| cache.alias(&target.source, real.into()));
                    target.source
                })
            });
            cx.run_until_parked();
            view.update(cx, |view, cx| {
                assert_eq!(matches!(resolution_of(view, &url), Some(ImageSourceResolution::Decoded(_))), shown);
                let slot = view.images.update(cx, |cache, cx| cache.slot(real, cx));
                assert_eq!(matches!(slot, ImageSlot::Ready(_)), shown);
                assert!(shown || matches!(slot, ImageSlot::Unrenderable));
            });
        }
    }

    // EXP-354: another machine adds an image to the description while the
    // issue is open — the remote echo's `set_markdown` must fetch and render
    // the new image without leaving the issue.
    #[gpui::test]
    async fn a_remote_echo_with_a_new_image_resolves_live(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            WysiwygDescription::new(None, None, "Add description...", "hello", None, window, cx)
        });
        let transport = StubTransport::new(0);
        cx.update(|_window, cx| {
            view.update(cx, |view, cx| {
                view.images.update(cx, |cache, _| {
                    cache.set_transport(Some(transport.clone() as Arc<dyn AttachmentTransport>));
                });
            });
        });

        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.set_markdown("hello\n\n![shot](/api/attachments/abc)", window, cx);
            });
        });
        cx.run_until_parked();

        view.read_with(cx, |view, _| {
            assert!(
                matches!(
                    resolution_of(view, "/api/attachments/abc"),
                    Some(ImageSourceResolution::Decoded(_))
                ),
                "the echoed image resolved without reopening the issue"
            );
        });
        assert_eq!(transport.fetches.load(Ordering::SeqCst), 1);
    }

    // EXP-354: a transient fetch failure (auth blip, brief offline) must not
    // brick the image until the issue is reopened. The block editor retries
    // failed slots from its render loop; the WYSIWYG surface has no such
    // driver, so it schedules its own retry.
    #[gpui::test]
    async fn a_failed_fetch_retries_and_recovers(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            WysiwygDescription::new(None, None, "Add description...", "hello", None, window, cx)
        });
        let transport = StubTransport::new(1);
        cx.update(|_window, cx| {
            view.update(cx, |view, cx| {
                view.images.update(cx, |cache, _| {
                    cache.set_transport(Some(transport.clone() as Arc<dyn AttachmentTransport>));
                });
            });
        });

        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.set_markdown("hello\n\n![shot](/api/attachments/abc)", window, cx);
            });
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(
                matches!(
                    resolution_of(view, "/api/attachments/abc"),
                    Some(ImageSourceResolution::Failed)
                ),
                "the first fetch failed"
            );
        });

        cx.executor()
            .advance_clock(crate::markdown::IMAGE_RETRY_AFTER + std::time::Duration::from_secs(1));
        cx.run_until_parked();

        view.read_with(cx, |view, _| {
            assert!(
                matches!(
                    resolution_of(view, "/api/attachments/abc"),
                    Some(ImageSourceResolution::Decoded(_))
                ),
                "the retry recovered the image"
            );
        });
        assert_eq!(transport.fetches.load(Ordering::SeqCst), 2);
    }

    /// One fixed `@jane@example.com` candidate for every query — enough to
    /// open the popup without a synced Store behind it. (SLOP-28: `#` opens
    /// the search list instead, so the popup's keys are tested on `@`.)
    struct StubCompletionSource;

    impl CompletionSource for StubCompletionSource {
        fn query(
            &self,
            trigger: CompletionTrigger,
            _query: &str,
            _cx: &gpui::App,
        ) -> Vec<CompletionItem> {
            vec![CompletionItem {
                trigger,
                insert: "@jane@example.com".to_string(),
                label: "Jane".into(),
                detail: "jane@example.com".into(),
                decoration: None,
            }]
        }
    }

    // EXP-307: enter/tab must ACCEPT the open `@` completion instead of
    // reaching the vendored editor. gpui dispatches matched key bindings
    // before any key-down listener, and the editor binds enter/tab in its own
    // key context — so the old `capture_key_down`-only wiring never saw the
    // keystroke and enter split the block under the popup. The capture-phase
    // ACTION handlers claim it first.
    #[gpui::test]
    async fn enter_and_tab_accept_the_open_completion(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            cx.bind_keys(gpui_markdown_editor::default_key_bindings());
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut view =
                WysiwygDescription::new(None, None, "Add description...", "", None, window, cx);
            view.completion_source = Some(Rc::new(StubCompletionSource));
            view
        });

        let draw_frames = |cx: &mut gpui::VisualTestContext| {
            for _ in 0..2 {
                cx.update(|window, cx| window.draw(cx).clear(cx));
                cx.run_until_parked();
            }
        };

        // Focus applies during the next render (pending-focus handshake).
        cx.update(|window, cx| view.update(cx, |view, cx| view.focus(window, cx)));
        draw_frames(cx);

        // Type the pending token through the normal typed-edit path; the
        // Changed event runs refresh_completion against the stub source.
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.editor.update(cx, |editor, cx| {
                    editor.replace_text_before_caret(0, "@ja", window, cx);
                });
            });
        });
        draw_frames(cx);
        view.read_with(cx, |view, _| {
            assert!(view.completion.is_some(), "typing `@ja` opens the popup");
        });

        cx.simulate_keystrokes("enter");
        view.read_with(cx, |view, cx| {
            assert!(view.completion.is_none(), "enter closed the popup");
            // Acceptance inserts the token plus a trailing space (block-editor
            // parity).
            assert_eq!(
                view.markdown(cx).trim_end(),
                "@jane@example.com",
                "enter accepted the item"
            );
        });

        // Same again via tab.
        draw_frames(cx);
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.editor.update(cx, |editor, cx| {
                    editor.replace_text_before_caret(0, "@ja", window, cx);
                });
            });
        });
        draw_frames(cx);
        view.read_with(cx, |view, _| {
            assert!(view.completion.is_some(), "typing `@ja` re-opens the popup");
        });
        cx.simulate_keystrokes("tab");
        view.read_with(cx, |view, cx| {
            assert!(view.completion.is_none(), "tab closed the popup");
            assert_eq!(
                view.markdown(cx).trim_end(),
                "@jane@example.com @jane@example.com",
                "tab accepted the item in place of the pending token"
            );
        });
    }

    // EXP-551: the `:shortcode` typeahead runs on the REAL catalog source
    // (emoji need no team), and Enter inserts the UNICODE — never
    // `:shortcode:` text, which no client expands.
    #[gpui::test]
    async fn emoji_typeahead_inserts_unicode(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            cx.bind_keys(gpui_markdown_editor::default_key_bindings());
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            WysiwygDescription::new(None, None, "Add description...", "", None, window, cx)
        });

        let draw_frames = |cx: &mut gpui::VisualTestContext| {
            for _ in 0..2 {
                cx.update(|window, cx| window.draw(cx).clear(cx));
                cx.run_until_parked();
            }
        };

        cx.update(|window, cx| view.update(cx, |view, cx| view.focus(window, cx)));
        draw_frames(cx);

        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.editor.update(cx, |editor, cx| {
                    editor.replace_text_before_caret(0, ":tada", window, cx);
                });
            });
        });
        draw_frames(cx);
        view.read_with(cx, |view, _| {
            let completion = view.completion.as_ref().expect("`:tada` opens the popup");
            assert_eq!(completion.items[0].insert, "🎉");
            assert_eq!(completion.items[0].label, ":tada:");
        });

        cx.simulate_keystrokes("enter");
        view.read_with(cx, |view, cx| {
            assert!(view.completion.is_none(), "enter closed the popup");
            assert_eq!(view.markdown(cx).trim_end(), "🎉");
        });
    }

    // EXP-551: typing the CLOSING colon on an exact shortcode commits
    // immediately — no menu, no trailing space — so the `:tada:` habit never
    // leaves literal shortcode text in the stored markdown.
    #[gpui::test]
    async fn a_closed_exact_shortcode_auto_commits(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            cx.bind_keys(gpui_markdown_editor::default_key_bindings());
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            WysiwygDescription::new(None, None, "Add description...", "", None, window, cx)
        });

        let draw_frames = |cx: &mut gpui::VisualTestContext| {
            for _ in 0..2 {
                cx.update(|window, cx| window.draw(cx).clear(cx));
                cx.run_until_parked();
            }
        };
        cx.update(|window, cx| view.update(cx, |view, cx| view.focus(window, cx)));
        draw_frames(cx);

        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.editor.update(cx, |editor, cx| {
                    editor.replace_text_before_caret(0, "ship :tada:", window, cx);
                });
            });
        });
        draw_frames(cx);
        view.read_with(cx, |view, cx| {
            assert!(view.completion.is_none(), "the auto-commit opens no popup");
            assert_eq!(view.markdown(cx), "ship 🎉");
        });
    }

    // EXP-551: the toolbar picker inserts through the vendored
    // `insert_text_at_caret`, which re-resolves the target block the popover
    // click blurred (`format_target`) instead of no-oping.
    #[gpui::test]
    async fn the_picker_inserts_at_the_caret(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            cx.bind_keys(gpui_markdown_editor::default_key_bindings());
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            WysiwygDescription::new(None, None, "Add description...", "ship it", None, window, cx)
        });
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        }
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.emoji_open = true;
                view.insert_emoji("🎉", window, cx);
            });
        });
        view.read_with(cx, |view, cx| {
            assert!(!view.emoji_open, "a pick closes the popover");
            assert!(
                view.markdown(cx).contains('🎉'),
                "the glyph landed in the document"
            );
        });
    }

    // Construction + round-trip through the full wrapper: theme bridge,
    // embedded vendored editor, image/reference seams — all with no
    // signed-in session (transport resolves to None).
    #[gpui::test]
    async fn wrapper_round_trips_markdown(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            WysiwygDescription::new(
                None,
                None,
                "Add description...",
                "# Title\n\nSome **bold** text",
                None,
                window,
                cx,
            )
        });
        view.read_with(cx, |view, cx| {
            assert_eq!(view.markdown(cx), "# Title\n\nSome **bold** text");
            assert!(view.staged_images(cx).is_empty());
        });

        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.set_markdown("replaced", window, cx);
            });
        });
        view.read_with(cx, |view, cx| {
            assert_eq!(view.markdown(cx), "replaced");
        });
    }

    // EXP-271: descriptions saved by the web carried the image WELDED onto
    // the next paragraph (`![](/api/attachments/x)text` — see
    // `markdown::image_blocks`). The vendored engine renders an image only
    // when its block holds nothing else, so the whole line showed up as
    // literal markdown text. Both load paths lift the image into its own
    // block, and doing so must not dirty the editor.
    #[gpui::test]
    async fn glued_web_images_load_as_image_blocks(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            WysiwygDescription::new(
                None,
                None,
                "Add description...",
                "![](/api/attachments/abc)on mobile steering the plan.",
                None,
                window,
                cx,
            )
        });
        view.read_with(cx, |view, cx| {
            assert_eq!(
                view.markdown(cx),
                "![](/api/attachments/abc)\n\non mobile steering the plan."
            );
            assert!(!view.is_dirty(cx));
        });

        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.set_markdown("before ![alt](/api/attachments/xyz) after", window, cx);
            });
        });
        view.read_with(cx, |view, cx| {
            assert_eq!(
                view.markdown(cx),
                "before\n\n![alt](/api/attachments/xyz)\n\nafter"
            );
            assert!(!view.is_dirty(cx));
        });
    }

    // EXP-271: `&nbsp;` is the interchange form of an intentional blank line
    // (web `markdown-paragraph.ts`), and the web's serializer also emits
    // `&gt;`/`&amp;` for literal `>`/`&`. The vendored engine has no notion of
    // HTML entities, so all of it rendered as raw source. Loading decodes
    // them — and the decoded blank-line paragraph must SURVIVE the engine's
    // round trip, or a save would silently drop the user's blank line.
    #[gpui::test]
    async fn html_entities_load_decoded_and_the_blank_line_survives(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            WysiwygDescription::new(
                None,
                None,
                "Add description...",
                "close the laptop =&gt; no internet.\n\n&nbsp;\n\nTom &amp; Jerry",
                None,
                window,
                cx,
            )
        });
        view.read_with(cx, |view, cx| {
            // `&gt;`/`&amp;` stay decoded on the way back out — the block
            // editor persists them the same way — but the blank-line
            // paragraph the engine trims comes back as its stored marker
            // instead of the bare blank lines that parse as nothing.
            assert_eq!(
                view.markdown(cx),
                "close the laptop => no internet.\n\n&nbsp;\n\nTom & Jerry"
            );
            assert!(!view.is_dirty(cx));
        });
    }

    // EXP-271: the blank-line marker has to survive a real EDIT, not just a
    // load — a save that dropped it would silently delete the user's blank
    // line on every other client.
    #[gpui::test]
    async fn an_edited_save_keeps_the_blank_line_marker(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let saved: Rc<std::cell::RefCell<Vec<String>>> = Rc::default();
        let on_save: OnSave = Rc::new({
            let saved = saved.clone();
            move |markdown, _window, _cx| saved.borrow_mut().push(markdown)
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            WysiwygDescription::new(
                None,
                None,
                "Add description...",
                "first\n\n&nbsp;\n\n![shot](/api/attachments/old)",
                Some(on_save),
                window,
                cx,
            )
        });

        // A structural edit (the image-upload rewrite) — any real mutation.
        cx.update(|_window, cx| {
            view.update(cx, |view, cx| {
                let mut map = HashMap::new();
                map.insert(
                    "/api/attachments/old".to_string(),
                    "/api/attachments/new".to_string(),
                );
                view.editor
                    .update(cx, |editor, cx| editor.rewrite_image_sources(&map, cx));
            });
        });
        cx.update(|window, cx| {
            view.update(cx, |view, cx| view.save_now(window, cx));
        });
        assert_eq!(
            saved.borrow().as_slice(),
            ["first\n\n&nbsp;\n\n![shot](/api/attachments/new)".to_string()]
        );
    }

    // EXP-271, the engine-level counterfactual behind the fix above: the
    // vendored engine builds an image runtime (its one render path for a
    // picture) ONLY for a block that holds nothing but the image, so it
    // consults the host resolver for the lifted form and not for the glued
    // one. Without the lift there is no runtime, hence no picture.
    #[gpui::test]
    async fn the_engine_only_resolves_images_that_own_their_block(cx: &mut TestAppContext) {
        #[derive(Default)]
        struct Recorder(std::sync::Mutex<Vec<String>>);
        impl gpui_markdown_editor::ImageSourceResolver for Recorder {
            fn resolve(&self, src: &str) -> Option<ImageSourceResolution> {
                self.0.lock().unwrap().push(src.to_string());
                Some(ImageSourceResolution::Pending)
            }
        }

        let glued = "![](/api/attachments/abc)on mobile steering the plan.";
        let resolved_srcs = |markdown: String, cx: &mut TestAppContext| {
            let recorder = Arc::new(Recorder::default());
            let environment = gpui_markdown_editor::MarkdownEditorEnvironment {
                image_source_resolver: Some(recorder.clone()),
                ..Default::default()
            };
            cx.new(|cx| VendoredEditor::with_environment(markdown, environment, cx));
            // The engine may rebuild a runtime more than once per load; only
            // the distinct set of consulted sources is meaningful.
            let mut srcs = recorder.0.lock().unwrap().clone();
            srcs.sort();
            srcs.dedup();
            srcs
        };

        assert!(resolved_srcs(glued.to_string(), cx).is_empty());
        assert_eq!(
            resolved_srcs(normalize_for_wysiwyg(glued), cx),
            ["/api/attachments/abc"]
        );
    }

    // EXP-261: merely OPENING an issue must never dirty the editor, even
    // when the vendored serializer normalizes the loaded markdown into
    // different bytes (`_i_`→`*i*`, `1)`→`1.`, CRLF→LF, …) — the byte diff
    // used to trigger a phantom save-on-blur that rewrote other clients'
    // content.
    #[gpui::test]
    async fn view_only_open_is_never_dirty(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let loaded = "Setext title\n====\n\n_italic_ and __bold__\r\n\n1) one\n2) two";
        let (view, cx) = cx.add_window_view(|window, cx| {
            WysiwygDescription::new(None, None, "Add description...", loaded, None, window, cx)
        });
        view.read_with(cx, |view, cx| {
            // The engine really does normalize this input…
            assert_ne!(view.markdown(cx), loaded);
            // …but with no user edit the editor must stay clean.
            assert!(!view.is_dirty(cx));
        });

        // Programmatic loads (remote Electric echoes) stay clean too.
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.set_markdown("- [X] task", window, cx);
            });
        });
        view.read_with(cx, |view, cx| {
            assert!(!view.is_dirty(cx));
        });
    }

    // EXP-261: real document mutations (here: the image-upload `draft://`
    // rewrite, which bumps the vendored revision like any edit) dirty the
    // editor, and `save_now` marks it clean again after persisting.
    #[gpui::test]
    async fn edits_dirty_and_save_cleans(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let saved: Rc<std::cell::RefCell<Vec<String>>> = Rc::default();
        let on_save: OnSave = Rc::new({
            let saved = saved.clone();
            move |markdown, _window, _cx| saved.borrow_mut().push(markdown)
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            WysiwygDescription::new(
                None,
                None,
                "Add description...",
                "![shot](/api/attachments/old)",
                Some(on_save),
                window,
                cx,
            )
        });
        view.read_with(cx, |view, cx| assert!(!view.is_dirty(cx)));

        cx.update(|_window, cx| {
            view.update(cx, |view, cx| {
                let mut map = HashMap::new();
                map.insert(
                    "/api/attachments/old".to_string(),
                    "/api/attachments/new".to_string(),
                );
                view.editor
                    .update(cx, |editor, cx| editor.rewrite_image_sources(&map, cx));
            });
        });
        view.read_with(cx, |view, cx| assert!(view.is_dirty(cx)));

        cx.update(|window, cx| {
            view.update(cx, |view, cx| view.save_now(window, cx));
        });
        view.read_with(cx, |view, cx| assert!(!view.is_dirty(cx)));
        assert_eq!(
            saved.borrow().as_slice(),
            ["![shot](/api/attachments/new)".to_string()]
        );
    }

    // EXP-261 regression (BUG 2 + BUG 3): a draft-racing save strips drafts
    // STRUCTURALLY — inline occurrences (list item, mixed line) go too, a
    // real image sharing a line with a draft survives, and the save never
    // comrak-canonicalizes, so a table elsewhere in the document reaches the
    // save hook byte-identically instead of being flattened.
    #[gpui::test]
    async fn save_strips_inline_drafts_and_keeps_tables_byte_identical(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let loaded = "Intro\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n- ![img](draft://li-1) item\n\n![keep](/api/attachments/xyz) ![lose](draft://mix-1)\n\n![gone](draft://para-1)";
        let saved: Rc<std::cell::RefCell<Vec<String>>> = Rc::default();
        let on_save: OnSave = Rc::new({
            let saved = saved.clone();
            move |markdown, _window, _cx| saved.borrow_mut().push(markdown)
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            WysiwygDescription::new(
                None,
                None,
                "Add description...",
                loaded,
                Some(on_save),
                window,
                cx,
            )
        });
        // The vendored engine round-trips all of this (tables included) —
        // the raw buffer still holds every draft. The one difference from
        // `loaded` is EXP-271: the two images sharing the mixed line load as
        // their own blocks (the list item's inline image is left alone).
        view.read_with(cx, |view, cx| {
            assert_eq!(
                view.markdown(cx),
                loaded.replace(
                    "![keep](/api/attachments/xyz) ![lose](draft://mix-1)",
                    "![keep](/api/attachments/xyz)\n\n![lose](draft://mix-1)",
                )
            )
        });

        cx.update(|window, cx| {
            view.update(cx, |view, cx| view.save_now(window, cx));
        });
        assert_eq!(
            saved.borrow().as_slice(),
            ["Intro\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n-  item\n\n![keep](/api/attachments/xyz)"
                .to_string()]
        );
        // The document itself keeps the drafts (the uploads may still land).
        view.read_with(cx, |view, cx| {
            assert!(view.markdown(cx).contains("draft://"));
        });
    }
}
