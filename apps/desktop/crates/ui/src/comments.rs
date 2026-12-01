//! Comment rows + composer for the issue-detail timeline (masterplan-v3 §4.2;
//! web parity target: `apps/web/src/components/comment-rows/regular.tsx` +
//! `comment-rows/format.ts` and the composer form at the bottom of
//! `issue-timeline.tsx`).
//!
//! The timeline itself (merging comments with `issue_events`, ordering,
//! submit/edit/delete state) lives in [`crate::timeline::IssueTimeline`] —
//! mirroring the web file split where `issue-timeline.tsx` owns state and
//! `comment-rows/` owns row presentation. This module renders one comment row
//! (Avatar + name + relative time + author-or-admin `…` menu + body) and the
//! mention-capable composer strip (a lightweight multi-line input, **not**
//! the §4.5 block editor — comments have no toolbar on web; Cmd/Ctrl+Enter
//! submits). The §4.6 caret-anchored `@`-autocomplete layers onto the same
//! `InputState` when the markdown-editor track lands it.

use crate::controls::PointerMenuButtonExt as _;
use gpui::{
    div, px, Div, ElementId, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    v_flex, ActiveTheme as _, Disableable as _, Icon,
};

use domain::rows::{Comment, User};

use crate::comment_attachments::{
    attach_button, comment_attachments_strip, pending_attachments_strip, MAX_COMMENT_ATTACHMENTS,
};
use crate::emoji_picker::{emoji_picker_popover, EmojiPicker};
use crate::controls::WebControl as _;
use crate::description_editor::open_issue_by_identifier;
use crate::icons::registry;
use crate::markdown::{ImageCache, MarkdownView, RefResolver};
use crate::mention_input::MentionInput;
use crate::timeline::{IssueTimeline, PendingCommentAttachment, PendingScope};

// ---------------------------------------------------------------------------
// format.ts mirrors
// ---------------------------------------------------------------------------

/// Web `authorLabel` (`comment-rows/format.ts`): `name || email || "Someone"`.
pub(crate) fn author_label(author: Option<&User>) -> String {
    let Some(user) = author else {
        return "Someone".to_string();
    };
    let name = user.name.clone().filter(|name| !name.is_empty());
    name.or_else(|| user.email.clone().filter(|email| !email.is_empty()))
        .unwrap_or_else(|| "Someone".to_string())
}

/// Display label for a resolved `user_id` whose row may be missing: the row's
/// [`author_label`] when present, else the `Member <LAST4>` fallback (the
/// server no longer syncs user rows for public-team co-members, so an id
/// referenced by an issue/comment/event can resolve to no row).
pub(crate) fn user_label(user_id: &str, user: Option<&User>) -> String {
    match user {
        Some(user) => author_label(Some(user)),
        None => domain::member_fallback_label(user_id),
    }
}

/// Tolerant ISO-8601 → unix seconds. Accepts the two forms Electric/tRPC
/// emit for Postgres timestamptz (`2026-07-03T10:00:00Z`-style RFC 3339 and
/// the `2026-07-03 10:00:00+00` space form) plus bare dates.
pub(crate) fn parse_epoch(timestamp: &str) -> Option<i64> {
    let trimmed = timestamp.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Some(parsed.timestamp());
    }
    // `2026-07-03 10:00:00+00` / `...+00:00` (Postgres text form).
    let t_form = trimmed.replacen(' ', "T", 1);
    for candidate in [t_form.clone(), format!("{t_form}:00"), format!("{t_form}Z")] {
        if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(&candidate) {
            return Some(parsed.timestamp());
        }
    }
    // Bare `YYYY-MM-DD` (date columns).
    if let Ok(date) = chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        return Some(date.and_hms_opt(0, 0, 0)?.and_utc().timestamp());
    }
    None
}

/// Web `relativeTime` (date-fns `formatDistanceToNowStrict` + suffix):
/// `"3 minutes ago"`, `"2 hours ago"`; under a minute or in the future (clock
/// skew) `"just now"` ×4, never `"in 0 seconds"`. Empty on unparseable input,
/// exactly like the web helper.
pub(crate) fn relative_time(timestamp: &str, now_epoch: i64) -> String {
    let Some(then) = parse_epoch(timestamp) else {
        return String::new();
    };
    relative_time_epoch(then, now_epoch)
}

/// [`relative_time`]'s core, for callers that already hold epoch seconds
/// (EXP-662: the run registry's `recorded_at`) instead of a wire timestamp.
pub(crate) fn relative_time_epoch(then: i64, now_epoch: i64) -> String {
    let magnitude = now_epoch - then;
    if magnitude < 60 {
        return "just now".to_string();
    }
    let (count, unit) = if magnitude < 3_600 {
        (magnitude / 60, "minute")
    } else if magnitude < 86_400 {
        (magnitude / 3_600, "hour")
    } else if magnitude < 30 * 86_400 {
        (magnitude / 86_400, "day")
    } else if magnitude < 365 * 86_400 {
        (magnitude / (30 * 86_400), "month")
    } else {
        (magnitude / (365 * 86_400), "year")
    };
    let noun = if count == 1 {
        unit.to_string()
    } else {
        format!("{unit}s")
    };
    format!("{count} {noun} ago")
}

// ---------------------------------------------------------------------------
// One comment row (comment-rows/regular.tsx)
// ---------------------------------------------------------------------------

/// Everything ONE comment needs to render its header, body and edit form —
/// the top-level card and each reply under it (EXP-741) share this shape, so
/// a reply edits, saves and deletes exactly like the card it sits under (web
/// `CommentCardProps`).
pub(crate) struct CommentCardProps<'a> {
    pub comment: &'a Comment,
    pub author: Option<&'a User>,
    /// #EXP-1383 (agent-settings.json `actor`): the agent whose session wrote
    /// it → the card names the AGENT and wears its mark, never the member's.
    pub author_agent: Option<domain::agent_settings::AgentActorRow>,
    /// #VAPP-186: the app whose MCP tool wrote it, resolved from the synced
    /// apps → the caption reads `via <app>`.
    pub via_app_name: Option<String>,
    /// SLOP-4: the issue's widget reporter — names a `source = reporter`
    /// card (the submission's `reporterName`, else the contract's anonymous
    /// name).
    pub reporter_name: &'a str,
    /// #EXP-1754: a `source = reporter` card's hue key — the reporter's NAME,
    /// else EMAIL ([`crate::user_avatar::avatar_hue_key`]); `None` (anonymous)
    /// = the muted disc. The shown anonymous copy is never a key.
    pub reporter_avatar_key: Option<&'a str>,
    /// Author-only (web `canModify`) — the `…` menu's Edit row. Never on a
    /// reporter's comment (SLOP-4).
    pub can_edit: bool,
    /// Author-only, or ANY member on a reporter's comment (moderation,
    /// SLOP-4) — the `…` menu's Delete row.
    pub can_delete: bool,
    /// `Some(editor)` while THIS comment is being edited (web `editing`) —
    /// the §4.6 mention-capable input.
    pub editing: Option<&'a Entity<MentionInput>>,
    pub saving: bool,
    /// EXP-554, edit mode only: linked attachments staged for removal (hidden
    /// from the strip, dropped from the id set the save sends).
    pub edit_removed: Option<&'a std::collections::HashSet<String>>,
    /// EXP-554, edit mode only: attachments picked during this edit.
    pub edit_pending: &'a [PendingCommentAttachment],
}

/// EXP-741: the inline reply composer open under a top-level card.
pub(crate) struct ReplyComposerProps<'a> {
    pub input: &'a Entity<MentionInput>,
    pub submitting: bool,
    pub has_draft: bool,
    pub pending: &'a [PendingCommentAttachment],
    /// Whether the REPLY composer's emoji popover is open.
    pub emoji_open: bool,
}

/// Everything one comment row needs from the timeline's state.
pub(crate) struct CommentRowProps<'a> {
    pub card: CommentCardProps<'a>,
    /// EXP-741: this card's replies in reply order (`nest_comments`).
    pub replies: Vec<CommentCardProps<'a>>,
    /// EXP-741: `Some` while the reply composer is open under this card.
    pub reply: Option<ReplyComposerProps<'a>>,
    pub now_epoch: i64,
    /// EXP-698 round 5: whether the timeline rail continues above/below this
    /// row (false on the feed's first/last row).
    pub line_above: bool,
    pub line_below: bool,
    /// Scopes the body's `@email`/`#IDENT` pill resolution (§4.5).
    pub team_id: Option<&'a str>,
    /// Shared attachment-image cache (auth-gated fetch).
    pub images: &'a Entity<ImageCache>,
    /// EXP-551: the timeline's shared picker + whether the EDIT composer's
    /// popover is open. Passed in from `&self` — see [`emoji_button`].
    pub emoji_picker: &'a Entity<EmojiPicker>,
    pub emoji_open: bool,
}

/// Display name for a comment's author (web `comment-rows/format.ts`
/// `authorLabel`). SLOP-4: a reporter's comment (no author) names the
/// submission's reporter; any other comment with no synced author row (left
/// the team, deleted) is a former member's.
fn comment_author_name(comment: &Comment, author: Option<&User>, reporter_name: &str) -> String {
    if comment.is_from_reporter() {
        return reporter_name.to_string();
    }
    match author {
        Some(user) => author_label(Some(user)),
        None => domain::reporter_reply::FORMER_MEMBER_NAME.to_string(),
    }
}

/// The caption after the time (web `comment-rows/format.ts`
/// `commentCaption`, fixture `captions`): `reporter` (a reporter's words),
/// then `to reporter` (a member's words emailed out), then `via MCP` (a
/// person's MCP client posted it; #EXP-1383: never on an agent's own
/// comment, which already names the agent) — #VAPP-186: `via <app>` instead
/// when an app's MCP tool wrote it and `via_app_name` resolved (a deleted
/// app falls back to `via MCP`). Every part that applies shows, joined by
/// ` · `.
fn comment_caption(comment: &Comment, via_app_name: Option<&str>) -> Option<String> {
    use domain::reporter_reply as copy;
    let mut parts: Vec<String> = Vec::new();
    if comment.is_from_reporter() {
        parts.push(copy::REPORTER_CAPTION.to_string());
    } else if comment.is_to_reporter() {
        parts.push(copy::TO_REPORTER_CAPTION.to_string());
    }
    if comment.source.as_deref() == Some(domain::contract::COMMENT_SOURCE_MCP)
        && comment.author_agent_id.as_deref().is_none_or(str::is_empty)
    {
        parts.push(match via_app_name.filter(|name| !name.is_empty()) {
            Some(app) => copy::via_app_caption(app),
            None => copy::VIA_MCP_CAPTION.to_string(),
        });
    }
    (!parts.is_empty()).then(|| parts.join(copy::CAPTION_SEPARATOR))
}

/// #VAPP-186: the name of the app whose MCP tool wrote `comment`, from the
/// synced apps; `None` = no app, or one no longer synced (deleted).
pub(crate) fn via_app_name(comment: &Comment, cx: &gpui::App) -> Option<String> {
    synced_app_name(comment.via_app_id.as_deref(), cx)
}

/// #VAPP-186 / #VAPP-229 (via-app.json RESOLVE): a `via_app_id`'s app name
/// from the synced apps (a deleted app leaves the shape); `None` = no id, an
/// unknown app, or an empty name. Every "via <app>" caption resolves here.
pub(crate) fn synced_app_name(app_id: Option<&str>, cx: &gpui::App) -> Option<String> {
    let app_id = app_id.filter(|id| !id.is_empty())?;
    let store = sync::Store::try_global(cx)?;
    let apps = store.collections().apps.read(cx);
    apps.get(app_id).map(|app| app.name.clone()).filter(|name| !name.is_empty())
}

/// The avatar's hue key (#EXP-1754, fixtures/avatar.json `keys`): the author
/// id, or for a reporter's comment (no id) the reporter's key — their name,
/// else email, so the same visitor keeps one colour; blank = the muted disc.
fn avatar_key<'a>(comment: &'a Comment, reporter_key: Option<&'a str>) -> &'a str {
    if comment.is_from_reporter() {
        return reporter_key.unwrap_or_default();
    }
    crate::user_avatar::avatar_hue_key(comment.author_id.as_deref(), None, None).unwrap_or_default()
}

/// A card's author name: the agent's when an agent's session wrote it
/// (#EXP-1383), else [`comment_author_name`].
fn card_author_name(card: &CommentCardProps<'_>) -> String {
    match &card.author_agent {
        Some(agent) => agent.name.clone(),
        None => comment_author_name(card.comment, card.author, card.reporter_name),
    }
}

/// A card's avatar: THE AGENT MARK for an agent's comment (#EXP-1383), else
/// the author's picture / initials.
fn card_avatar(
    card: &CommentCardProps<'_>,
    name: &str,
    size: gpui_component::Size,
    cx: &mut gpui::App,
) -> gpui::AnyElement {
    match &card.author_agent {
        Some(agent) => crate::user_avatar::agent_avatar(agent.icon.as_deref(), agent.color.as_deref(), size, cx),
        None => crate::user_avatar::user_avatar(
            avatar_key(card.comment, card.reporter_avatar_key),
            name,
            card.author.and_then(|user| user.image.as_deref()),
            size,
            cx,
        ),
    }
}

/// The header line + body/edit form + attachment strip of one comment (web
/// `CommentCardContent`) — the top-level card's content, and each reply's.
fn comment_card_content(
    card: &CommentCardProps<'_>,
    now_epoch: i64,
    team_id: Option<&str>,
    images: &Entity<ImageCache>,
    emoji_picker: &Entity<EmojiPicker>,
    emoji_open: bool,
    cx: &mut gpui::Context<IssueTimeline>,
) -> gpui::AnyElement {
    let name = card_author_name(card);
    let comment_id = card.comment.id.clone();
    let created = card.comment.created_at.as_deref().unwrap_or("");
    let mut meta = relative_time(created, now_epoch);
    if card.comment.edited_at.is_some() {
        meta.push_str(" · edited");
    }
    // EXP-741: an agent posted it over MCP — the same caption on every
    // client, so a bot's words never read as its key owner's. SLOP-4: the
    // same slot says `reporter` on a widget reporter's words and `to
    // reporter` on a member's words that were emailed out.
    if let Some(caption) = comment_caption(card.comment, card.via_app_name.as_deref()) {
        meta.push_str(" · ");
        meta.push_str(&caption);
    }

    // EXP-723: the name reads at the body size (`text_sm`, medium) with the
    // time and "edited" suffix demoted to a muted `text_xs` beside it — the
    // web/mobile `RegularCommentRow` header, where the author is the line's
    // subject and the metadata is an aside.
    let header = h_flex()
        .w_full()
        .gap_2()
        .items_baseline()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child(SharedString::from(name.clone())),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(SharedString::from(meta)),
        )
        .when(
            (card.can_edit || card.can_delete) && card.editing.is_none(),
            |row| {
                let edit_id = comment_id.clone();
                let delete_id = comment_id.clone();
                let can_edit = card.can_edit;
                let can_delete = card.can_delete;
                row.child(div().flex_1()).child(
                    // EXP-698 round 5: BARE ⋮ on every client — the bubble is
                    // already a card, so a glass ring around its menu glyph
                    // reads as a second surface. Edit stays author-only;
                    // SLOP-4: a reporter's comment offers Delete alone.
                    Button::new(SharedString::from(format!("comment-menu-{comment_id}")))
                        .accessibility_label("Comment actions")
                        .ghost()
                        .web_icon_xs()
                        .icon(Icon::new(registry::UI_MORE_VERTICAL))
                        .pointer_menu({
                            let timeline = cx.entity();
                            move |menu, _, cx| {
                                let timeline_edit = timeline.clone();
                                let timeline_delete = timeline.clone();
                                let edit_id = edit_id.clone();
                                let delete_id = delete_id.clone();
                                // EXP-956: Edit carries the pencil like the
                                // Delete row carries its trash — the natives'
                                // comment menu (`AppIcons.uiEdit` /
                                // `ExpIcons.uiEdit`), never a bare label
                                // beside an iconed one.
                                menu.when(can_edit, |menu| {
                                    menu.item(
                                        crate::controls::pointer_label_item("Edit", false)
                                            .icon(Icon::new(registry::UI_EDIT))
                                            .on_click(move |_, window, cx| {
                                                timeline_edit.update(cx, |timeline, cx| {
                                                    timeline.begin_edit(&edit_id, window, cx);
                                                });
                                            }),
                                    )
                                })
                                .when(can_delete, |menu| {
                                    menu.item(
                                        crate::controls::danger_menu_item(
                                            "Delete",
                                            Icon::new(registry::UI_DELETE),
                                            cx,
                                        )
                                        .on_click(move |_, _, cx| {
                                            timeline_delete.update(cx, |timeline, cx| {
                                                timeline.delete_comment(&delete_id, cx);
                                            });
                                        }),
                                    )
                                })
                            }
                        }),
                )
            },
        );

    let body: gpui::AnyElement = match card.editing {
        // EXP-698 round 5: the row's own bubble IS the card now — the edit
        // strip keeps its rhythm but drops the nested fill/stroke it carried
        // since EXP-568 (a card inside a card composites to a third material).
        Some(editor) => v_flex()
            .mt_1()
            .gap_1p5()
            .child(editor.clone())
            // EXP-554: kept attachments (with the staging ✕) + this edit's
            // picks, above the Save/Cancel row.
            .children(comment_attachments_strip(
                &comment_id,
                images,
                card.edit_removed,
                cx,
            ))
            .children(pending_attachments_strip(
                card.edit_pending,
                PendingScope::Edit,
                cx,
            ))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(emoji_button(
                        SharedString::from(format!("comment-edit-emoji-{comment_id}")),
                        PendingScope::Edit,
                        emoji_picker,
                        emoji_open,
                        cx,
                    ))
                    .child(attach_button(
                        SharedString::from(format!("comment-edit-attach-{comment_id}")),
                        PendingScope::Edit,
                        edit_attachments_full(card, cx),
                        cx,
                    ))
                    .child(
                        Button::new(SharedString::from(format!("comment-save-{comment_id}")))
                            .primary()
                            .web_xs()
                            .label("Save")
                            .loading(card.saving)
                            .on_click(cx.listener({
                                let comment_id = comment_id.clone();
                                move |this, _, window, cx| {
                                    this.save_edit(&comment_id, window, cx);
                                }
                            })),
                    )
                    .child(
                        crate::surface::glass_pill_button(SharedString::from(format!("comment-cancel-{comment_id}")), crate::surface::PillSize::Sm, cx)
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_edit(cx))),
                    ),
            )
            .into_any_element(),
        None => {
            // Read-only rendered GFM with live `@email`/`#IDENT` pills
            // (§4.5 — same decoration pass as the description).
            let source = card.comment.body.clone().unwrap_or_default();
            // EXP-554: an attachment-only comment has NO body — rendering an
            // empty MarkdownView would leave a phantom line above the strip.
            let rendered = (!source.trim().is_empty()).then(|| {
                let mut view = MarkdownView::new(
                    SharedString::from(format!("comment-body-{comment_id}")),
                    source,
                )
                // EXP-521: comment bodies join the window selection layer —
                // sweep-select and copy across comments like on the web.
                .selectable(true)
                .images(images.clone());
                if let Some(team_id) = team_id {
                    let team = team_id.to_string();
                    view = view
                        .resolver(RefResolver::from_store(team_id))
                        .on_open_issue(move |identifier, window, cx| {
                            open_issue_by_identifier(&team, identifier, window, cx);
                        });
                }
                div().mt_0p5().text_sm().child(view)
            });
            v_flex()
                .w_full()
                .children(rendered)
                .children(comment_attachments_strip(
                    &comment_id,
                    images,
                    None,
                    cx,
                ))
                .into_any_element()
        }
    };

    v_flex()
        .w_full()
        .min_w_0()
        .child(header)
        .child(body)
        .into_any_element()
}

/// Web `RegularCommentRow`: avatar · (name · relative time · [`…` menu]) over
/// the rendered GFM body, or the edit textarea + Save/Cancel when editing.
/// EXP-741: the card is the CHAT — its replies sit indented under the body
/// behind one hairline, each with a 20px avatar, and the "Leave a reply…" row
/// closes every top-level card (the reply composer opens in its place).
pub(crate) fn comment_row(
    props: CommentRowProps<'_>,
    cx: &mut gpui::Context<IssueTimeline>,
) -> impl IntoElement {
    let name = card_author_name(&props.card);
    let comment_id = props.card.comment.id.clone();

    let content = comment_card_content(
        &props.card,
        props.now_epoch,
        props.team_id,
        props.images,
        props.emoji_picker,
        props.emoji_open,
        cx,
    );

    // `.w_full()` is load-bearing on the bubble and the composer below:
    // without an explicit width the flex sizes to content, so a long
    // unwrappable comment line blows the row past the column (clipped text)
    // while an empty timeline leaves the composer tiny (EXP-67).
    //
    // EXP-698 round 5: the comment is a CARD on the timeline rail — the
    // mobile shape (`RegularCommentRow`), now shared by web and the IDE.
    // EXP-547: picture + initials fallback (web `RegularCommentRow` renders
    // `AvatarImage`), so same-initials authors stay distinct. The 24px avatar
    // is the marker; it centres in the 28px gutter (gpui-component's `Size`
    // ladder has no 28 rung). SLOP-4: a reporter's card draws the initials
    // of the reporter's name (no user row, no picture).
    let avatar = card_avatar(&props.card, &name, gpui_component::Size::Small, cx);

    // EXP-741: the replies block + the reply row, behind one hairline.
    let stroke = theme::tokens::glass::STROKE_CARD.to_hsla();
    let mut replies_block = v_flex()
        .w_full()
        .min_w_0()
        .mt_3()
        .pt_2()
        .border_t_1()
        .border_color(stroke);
    for reply in &props.replies {
        let reply_name = card_author_name(reply);
        let reply_avatar = card_avatar(reply, &reply_name, gpui_component::Size::Size(px(20.)), cx);
        replies_block = replies_block.child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .items_start()
                .py_1p5()
                .child(div().flex_shrink_0().mt_0p5().child(reply_avatar))
                .child(comment_card_content(
                    reply,
                    props.now_epoch,
                    props.team_id,
                    props.images,
                    props.emoji_picker,
                    props.emoji_open,
                    cx,
                )),
        );
    }
    replies_block = replies_block.child(match props.reply.as_ref() {
        // SLOP-4: replies are team-only — no "Reply to reporter" pill here.
        Some(reply) => composer_card(
            PendingScope::Reply,
            reply.input,
            reply.submitting,
            reply.has_draft,
            reply.pending,
            props.emoji_picker,
            reply.emoji_open,
            None,
            cx,
        )
        .into_any_element(),
        None => {
            let foreground = cx.theme().foreground;
            let parent_id = comment_id.clone();
            div()
                .id(SharedString::from(format!("comment-reply-{comment_id}")))
                .role(gpui::Role::Button)
                .aria_label("Leave a reply…")
                .w_full()
                .py_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .cursor_pointer()
                .hover(move |style| style.text_color(foreground))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.begin_reply(&parent_id, window, cx);
                }))
                .child("Leave a reply…")
                .into_any_element()
        }
    });

    // EXP-723: 12/10/12 — a touch more air than the EXP-698 card had, so the
    // header does not sit on the card's own stroke now that it reads larger.
    let bubble = crate::surface::glass_card()
        .w_full()
        .min_w_0()
        .px_3()
        .pt_2p5()
        .pb_3()
        .child(content)
        .child(replies_block);
    // `pt_1` matches the row's `marker_top`, keeping the bubble's header level
    // with the avatar; `pb_2` is the gap to the next row and rides the
    // CONTENT, never a margin — the row's own height is what the gutter
    // stretches over, so the rail runs through the gap instead of stopping
    // short of it (and no margin has to survive the flex wrapper).
    let content = v_flex()
        .w_full()
        .min_w_0()
        .pt_1()
        .pb_2()
        .child(bubble)
        .into_any_element();

    crate::timeline::timeline_row(
        avatar,
        24.,
        4.,
        props.line_above,
        props.line_below,
        content,
    )
}

// ---------------------------------------------------------------------------
// Composer (issue-timeline.tsx bottom form)
// ---------------------------------------------------------------------------

/// Is this comment's attachment set already at the server cap? (Edit mode —
/// kept rows plus this edit's picks.)
fn edit_attachments_full(card: &CommentCardProps<'_>, cx: &gpui::App) -> bool {
    let kept = crate::comment_attachments::comment_attachments(&card.comment.id, cx)
        .into_iter()
        .filter(|row| {
            card.edit_removed
                .is_none_or(|staged| !staged.contains(&row.id))
        })
        .count();
    kept + card.edit_pending.len() >= MAX_COMMENT_ATTACHMENTS
}

/// EXP-568: the composer CARD — attachment chips on top, the borderless
/// auto-growing mention input in the middle, and the tool row along the
/// bottom (image · attach · `#` · emoji … submit). One glass card instead of
/// the old input-plus-buttons strip, so the whole thing reads as a single
/// compose surface the way the web and mobile composers do.
///
/// State (the `InputState` entity, the submitting flag, the pending picks, the
/// PressEnter subscription) lives on [`IssueTimeline`]; this only lays it out.
/// `reporter` (SLOP-4) = the "Reply to reporter" pill, present only on an
/// issue whose widget submission has a reporter email.
pub(crate) fn composer_row(
    input: &Entity<MentionInput>,
    submitting: bool,
    has_draft: bool,
    pending: &[PendingCommentAttachment],
    emoji_picker: &Entity<EmojiPicker>,
    emoji_open: bool,
    reporter: Option<ReporterToggle<'_>>,
    cx: &mut gpui::Context<IssueTimeline>,
) -> impl IntoElement {
    div().w_full().mt_2().child(composer_card(
        PendingScope::Composer,
        input,
        submitting,
        has_draft,
        pending,
        emoji_picker,
        emoji_open,
        reporter,
        cx,
    ))
}

/// SLOP-4: the bottom composer's "Reply to reporter" pill — the contract
/// fixture `reporter-reply.json`'s ONE toggle, in the composer card's leading
/// row (where the helpdesk's Reply / Internal note pills sat). Never on a
/// reply composer under a card.
pub(crate) struct ReporterToggle<'a> {
    /// The reporter's display name (the pill's tooltip names who gets mail).
    pub name: &'a str,
    /// Whether the next send goes to the reporter.
    pub on: bool,
}

/// The pill itself: a `Select` glass pill with the mail glyph, lit while ON.
fn reporter_toggle_pill(
    toggle: &ReporterToggle<'_>,
    cx: &mut gpui::Context<IssueTimeline>,
) -> gpui::AnyElement {
    let tooltip: SharedString = format!("Email your reply to {}", toggle.name).into();
    h_flex()
        .gap_1()
        .items_center()
        .child(
            crate::surface::glass_pill(
                "comment-reply-to-reporter",
                crate::surface::PillSize::Sm,
                crate::surface::PillMode::Select {
                    selected: toggle.on,
                },
                cx,
            )
            .child(Icon::new(registry::UI_MAIL).size_3())
            .child(domain::reporter_reply::TOGGLE_LABEL)
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_reply_to_reporter(window, cx);
            })),
        )
        .into_any_element()
}

/// The ONE composer card, for the timeline's bottom composer AND the reply
/// composer under a top-level card (EXP-741). `scope` picks the element-id
/// namespace, which pending list the tools feed and which submit the send
/// button fires; the reply scope adds a Cancel beside the send.
fn composer_card(
    scope: PendingScope,
    input: &Entity<MentionInput>,
    submitting: bool,
    has_draft: bool,
    pending: &[PendingCommentAttachment],
    emoji_picker: &Entity<EmojiPicker>,
    emoji_open: bool,
    reporter: Option<ReporterToggle<'_>>,
    cx: &mut gpui::Context<IssueTimeline>,
) -> Div {
    let full = pending.len() >= MAX_COMMENT_ATTACHMENTS;
    // The bottom composer keeps its historical ids; the reply composer gets
    // its own namespace so both can be on screen at once.
    let id = |name: &str| -> SharedString {
        match scope {
            PendingScope::Reply => SharedString::from(format!("reply-{name}")),
            _ => SharedString::from(format!("comment-{name}")),
        }
    };
    let submit = {
        let send = composer_submit_button(scope, id("submit"), submitting, submitting || !has_draft, cx);
        match scope {
            PendingScope::Reply => h_flex()
                .gap_2()
                .items_center()
                .child(
                    crate::surface::glass_pill_button(id("cancel"), crate::surface::PillSize::Sm, cx)
                        .label("Cancel")
                        .disabled(submitting)
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_reply(cx))),
                )
                .child(send)
                .into_any_element(),
            _ => send.into_any_element(),
        }
    };
    // SLOP-4: the reporter pill belongs to the bottom composer alone.
    let leading = reporter
        .filter(|_| scope == PendingScope::Composer)
        .map(|toggle| reporter_toggle_pill(&toggle, cx));
    let mut composer = crate::composer::GlassComposer::new(input.clone().into_any_element());
    if let Some(leading) = leading {
        composer = composer.leading(leading);
    }
    crate::composer::glass_composer(
        composer
            .strip(pending_attachments_strip(pending, scope, cx))
            .tool(
                composer_tool(id("image"), registry::EDITOR_IMAGE, "Insert image", cx).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.pick_comment_images(scope, window, cx);
                    }),
                ),
            )
            .tool(attach_button(id("attach"), scope, full, cx))
            .tool(
                composer_tool(id("issue-ref"), registry::EDITOR_ISSUE_REF, "Link an issue", cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.insert_issue_ref_trigger(scope, window, cx);
                    })),
            )
            .tool(emoji_button(id("emoji"), scope, emoji_picker, emoji_open, cx).into_any_element())
            .submit(submit)
            // #EXP-2253: files dropped on the card stage like the attach
            // pick (its cap and refusals), with the drop look while they hover.
            .on_files(cx.listener(move |this, paths: &gpui::ExternalPaths, _, cx| {
                this.stage_attachments(scope, paths.paths().to_vec(), cx);
            })),
    )
}

/// The comment composer's send: the shared round ghost submit
/// ([`crate::composer::composer_submit`]) on the `ui-submit` glyph, plus this
/// surface's loading flag and handler (the bottom composer posts a comment,
/// the reply composer a reply — EXP-741).
fn composer_submit_button(
    scope: PendingScope,
    id: SharedString,
    submitting: bool,
    disabled: bool,
    cx: &mut gpui::Context<IssueTimeline>,
) -> Button {
    crate::composer::composer_submit(id, registry::UI_SUBMIT, disabled, cx)
        .accessibility_label("Send comment")
        .loading(submitting)
        .on_click(cx.listener(move |this, _, window, cx| match scope {
            PendingScope::Reply => this.submit_reply(window, cx),
            _ => this.submit_comment(window, cx),
        }))
}

/// A composer tool button: the shared 24px ghost glyph
/// ([`crate::composer::composer_tool`]) plus a tooltip.
fn composer_tool(
    id: impl Into<gpui::ElementId>,
    icon: crate::icons::ExpIcon,
    tooltip: &'static str,
    cx: &mut gpui::Context<IssueTimeline>,
) -> Button {
    crate::composer::composer_tool(id, icon, cx).tooltip(tooltip)
}

/// EXP-551: the emoji trigger both comment composers grow — a smiley that
/// opens the shared picker; a pick inserts the UNICODE at the cursor.
///
/// `picker`/`open` come from the timeline's `&self`, NEVER from
/// `cx.entity().read(cx)`: this renders inside `IssueTimeline::render`, where
/// gpui holds the entity's lease, so reading it back through the map is a
/// guaranteed `double_lease_panic` (it aborted desktop 0.14.16 on every issue
/// open).
fn emoji_button(
    id: impl Into<gpui::ElementId>,
    scope: PendingScope,
    picker: &Entity<EmojiPicker>,
    open: bool,
    cx: &mut gpui::Context<IssueTimeline>,
) -> impl IntoElement {
    let id = id.into();
    let popover_id = gpui::ElementId::Name(SharedString::from(format!("{id:?}-popover")));
    emoji_picker_popover(
        popover_id,
        Button::new(id)
            .ghost()
            .web_icon_xs()
            .icon(Icon::new(registry::EDITOR_EMOJI).text_color(cx.theme().muted_foreground))
            .tooltip("Emoji"),
        picker.clone(),
        open,
        cx.listener(move |this, open: &bool, _window, cx| {
            this.set_emoji_open(scope, *open, cx);
        }),
    )
}

use gpui::prelude::FluentBuilder as _;

// ---------------------------------------------------------------------------
// EXP-1241 (EXP-1259 D14): the comment an agent posted, in the run chat
// ---------------------------------------------------------------------------

/// The chat's comment card clamps its body to this many lines (the body
/// rung's 22px line), then offers Show more.
pub(crate) const CHAT_COMMENT_LINES: usize = 3;
/// #EXP-1553: the folded body's fade: opaque to this fraction of the clamp
/// height, clear at 100 % (web `comment-call-card.tsx`, Android
/// `CommentCallCard.CLAMP_FADE_FROM`, iOS). gpui has no mask, so the bottom
/// 20 % is overlaid with the card's ground fading in.
const CLAMP_FADE_FROM: f32 = 0.8;
/// How long the focused comment's tint takes to fade out.
const COMMENT_FOCUS_FADE: std::time::Duration = std::time::Duration::from_millis(2_400);
/// A focus request nobody painted within this long is stale (the reader
/// went elsewhere before the issue loaded).
const COMMENT_FOCUS_TTL: std::time::Duration = std::time::Duration::from_secs(10);

/// What one comment card in the run chat draws.
pub(crate) struct ChatCommentProps {
    pub id: SharedString,
    /// The run agent's mark, in front of the author.
    pub mark: gpui::AnyElement,
    /// The author's name; `None` when the comment has not synced here.
    pub author: Option<String>,
    /// The muted meta beside the name (`2 minutes ago · via MCP`).
    pub meta: String,
    pub body: String,
    /// Scopes the body's `@email`/`#IDENT` pills.
    pub team_id: Option<String>,
    /// EXP-1309: also chip BARE `FB-8` tokens — set when the card carries a
    /// CHAT text (an agent channel's message, web `ChatMarkdown`), never
    /// for a stored comment (the `#IDENT` contract).
    pub bare_refs: bool,
    pub expanded: bool,
    pub on_toggle: Option<std::rc::Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>>,
    /// Opens the issue scrolled to this comment.
    pub on_open: Option<std::rc::Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>>,
    /// The host's image cache for the body's `![](/api/attachments/…)`
    /// pictures; `None` = they read "Image unavailable" (the chat
    /// screen's `.images(...)` fix, 1a32b8a1a2, for the agent channel).
    pub images: Option<gpui::Entity<crate::markdown::ImageCache>>,
}

/// The meta line a synced comment wears in the chat card
/// (`via MCP · relative time · edited`).
pub(crate) fn chat_comment_meta(comment: &Comment, via_app_name: Option<&str>, now_epoch: i64) -> String {
    // #EXP-1553: web `agent-comment-card.tsx` order ×4: "via MCP · 20
    // minutes ago" (the caption first), then `edited`.
    let time = relative_time(comment.created_at.as_deref().unwrap_or(""), now_epoch);
    let edited = comment.edited_at.is_some().then(|| "edited".to_string());
    [comment_caption(comment, via_app_name), Some(time), edited]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The author name a synced comment wears (the timeline's rule).
pub(crate) fn chat_comment_author(comment: &Comment, author: Option<&User>) -> String {
    comment_author_name(comment, author, domain::reporter_reply::FORMER_MEMBER_NAME)
}

/// The folded body's height: [`CHAT_COMMENT_LINES`] lines at `line`,
/// plus the chat markdown's paragraph gap (0.5 × `rem`) for EVERY paragraph
/// break that falls inside those lines (web's `max-h-[4.5em]` holds them
/// too). Walks the leading paragraphs, each counted as ONE line: the
/// conservative lower bound (the view joins soft breaks, `SoftBreakMode::
/// Space`, and wrapping is not measured here). A paragraph that really wraps
/// may count a later gap the fold never reaches: the fold then errs taller
/// and shows a little more, faded, never cutting line 3's glyphs.
pub(crate) fn chat_comment_clamp_height(body: &str, line: f32, rem: f32) -> f32 {
    let budget = CHAT_COMMENT_LINES;
    let paragraphs = body.trim().split("\n\n").filter(|paragraph| !paragraph.trim().is_empty()).count();
    // One line each: a break follows each of the first `budget - 1`
    // paragraphs that has a successor.
    let gaps = paragraphs.saturating_sub(1).min(budget - 1);
    line * budget as f32 + gaps as f32 * 0.5 * rem
}

/// Whether a body runs past the card's [`CHAT_COMMENT_LINES`] clamp.
pub(crate) fn chat_comment_clamps(body: &str) -> bool {
    body.trim().lines().count() > CHAT_COMMENT_LINES || body.trim().chars().count() > 240
}

/// EXP-1241 — the real comment an `exponential_comments_create` call
/// posted, in the comment row's style: the author row (the agent's mark, the
/// name, the muted meta), the markdown body clamped to three lines with Show
/// more. The whole card opens the issue scrolled to the comment.
pub(crate) fn chat_comment_card(props: ChatCommentProps, cx: &gpui::App) -> gpui::AnyElement {
    let muted = cx.theme().muted_foreground;
    let clamps = chat_comment_clamps(&props.body);
    let mut view = MarkdownView::new(SharedString::from(format!("{}-body", props.id)), props.body.clone())
        .chat(true)
        .selectable(true)
        .autolink(true);
    if let Some(images) = props.images.clone() {
        view = view.images(images);
    }
    if let Some(team_id) = props.team_id.as_deref() {
        let team = team_id.to_string();
        view = view
            .resolver(RefResolver::from_store(team_id).bare(props.bare_refs))
            .on_open_issue(move |identifier, window, cx| {
                open_issue_by_identifier(&team, identifier, window, cx);
            });
    }
    let line = theme::tokens::transcript::BODY_LINE_HEIGHT;
    let folded = clamps && !props.expanded;
    // #EXP-1553: web's clamp is 3 body lines (`max-h-[4.5em]`) with the
    // markdown's paragraph gap INSIDE it; here the chat markdown's gap
    // (`MarkdownView` `.chat`: `gap_2` = 0.5 rem) sits between paragraphs,
    // so a body with a paragraph break adds it: line 3's glyphs stay inside
    // the clamp and only their lower part fades (the shot cut them).
    let clamp_h = chat_comment_clamp_height(&props.body, line, theme::REM_PX);
    let body = div()
        .relative()
        .w_full()
        .min_w_0()
        .text_size(px(theme::tokens::transcript::BODY_SIZE))
        .line_height(px(line))
        .when(folded, |this| this.max_h(px(clamp_h)).overflow_hidden())
        .child(view)
        // #EXP-1553: only while folded, paint-only (the click reaches the card).
        .when(folded, |this| {
            // The OPAQUE ground actually painted under the body: the card's
            // FILL_ROW over its host, the Commented-on tool card's opaque
            // `dock::card_fill()` (sampled on the capture: 37 under, 50 in
            // the card = 37 + 15/255 of white; the panel ramp read ~41).
            let ground = crate::picker::over(crate::dock::card_fill(), theme::tokens::glass::FILL_ROW.to_hsla());
            this.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(clamp_h * (1. - CLAMP_FADE_FROM)))
                    .bg(gpui::linear_gradient(
                        180.,
                        gpui::linear_color_stop(ground.opacity(0.), 0.),
                        gpui::linear_color_stop(ground, 1.),
                    )),
            )
        });
    let header = h_flex()
        .w_full()
        .min_w_0()
        .gap_2()
        .items_center()
        .child(div().flex_shrink_0().child(props.mark))
        .when_some(props.author, |this, author| {
            this.child(
                div()
                    .flex_shrink_0()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .child(SharedString::from(author)),
            )
        })
        .when(!props.meta.is_empty(), |this| {
            this.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(muted)
                    .child(SharedString::from(props.meta.clone())),
            )
        });
    let mut card = v_flex()
        .id(props.id.clone())
        .w_full()
        .min_w_0()
        .gap_1()
        .px_3()
        .pt_2p5()
        .pb_3()
        .rounded(px(theme::tokens::radius::MD))
        .border_1()
        .border_color(theme::tokens::glass::STROKE_ROW.to_hsla())
        .bg(theme::tokens::glass::FILL_ROW.to_hsla())
        .child(header)
        .child(body);
    if clamps {
        if let Some(toggle) = props.on_toggle.clone() {
            card = card.child(
                crate::controls::text_button(
                    ElementId::from(SharedString::from(format!("{}-more", props.id))),
                    if props.expanded { "Show less" } else { "Show more" },
                    crate::controls::TextButtonVariant::Text,
                    cx,
                )
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    toggle(window, cx)
                }),
            );
        }
    }
    if let Some(open) = props.on_open {
        card = card
            .cursor_pointer()
            .hover(|this| this.border_color(theme::tokens::glass::STROKE_STRONG.to_hsla()))
            .on_click(move |_, window, cx| open(window, cx));
    }
    card.into_any_element()
}

/// EXP-1241: a pending "open the issue AT this comment" — set by the chat's
/// comment card, consumed by the issue's timeline, which scrolls the comment
/// into view once and tints it briefly.
#[derive(Clone, Debug)]
struct CommentFocusRequest {
    issue_id: String,
    comment_id: String,
    nonce: u64,
    scrolled: bool,
    at: std::time::Instant,
}

#[derive(Default)]
struct CommentFocus {
    request: Option<CommentFocusRequest>,
    nonce: u64,
}

impl gpui::Global for CommentFocus {}

/// Ask the issue's timeline to bring `comment_id` into view and highlight it.
pub(crate) fn request_comment_focus(issue_id: &str, comment_id: &str, cx: &mut gpui::App) {
    let focus = cx.default_global::<CommentFocus>();
    focus.nonce += 1;
    focus.request = Some(CommentFocusRequest {
        issue_id: issue_id.to_string(),
        comment_id: comment_id.to_string(),
        nonce: focus.nonce,
        scrolled: false,
        at: std::time::Instant::now(),
    });
}

/// Open the issue a comment belongs to, scrolled to that comment.
pub(crate) fn open_issue_at_comment(
    issue_id: &str,
    comment_id: &str,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) {
    request_comment_focus(issue_id, comment_id, cx);
    crate::navigation::navigate(
        window,
        cx,
        crate::navigation::Screen::IssueDetail { issue_id: issue_id.to_string() },
    );
}

/// The live focus request naming one of `comment_ids` on `issue_id`.
fn focus_for(issue_id: &str, comment_ids: &[&str], cx: &gpui::App) -> Option<CommentFocusRequest> {
    let request = cx.try_global::<CommentFocus>()?.request.as_ref()?;
    (request.issue_id == issue_id
        && comment_ids.contains(&request.comment_id.as_str())
        && (request.scrolled || request.at.elapsed() < COMMENT_FOCUS_TTL))
        .then(|| request.clone())
}

/// #LOGS-6: a focus request naming one of `comment_ids` still has to scroll
/// its row into view.
pub(crate) fn comment_focus_pending(issue_id: &str, comment_ids: &[&str], cx: &gpui::App) -> bool {
    focus_for(issue_id, comment_ids, cx).is_some_and(|request| !request.scrolled)
}

/// #LOGS-6: some comment of `issue_id` still has to scroll into view.
pub(crate) fn issue_focus_pending(issue_id: &str, cx: &gpui::App) -> bool {
    cx.try_global::<CommentFocus>()
        .and_then(|focus| focus.request.as_ref())
        .is_some_and(|request| request.issue_id == issue_id && !request.scrolled && request.at.elapsed() < COMMENT_FOCUS_TTL)
}

/// Wrap a timeline row so a focus request naming its comment (or one of its
/// replies) scrolls it into `scroll` once and tints it while the tint fades.
pub(crate) fn with_comment_focus(
    row: gpui::AnyElement,
    issue_id: &str,
    comment_ids: &[&str],
    scroll: Option<&gpui::ScrollHandle>,
    cx: &gpui::App,
) -> gpui::AnyElement {
    use gpui::{AnimationExt as _, Styled as _};
    let Some(request) = focus_for(issue_id, comment_ids, cx) else {
        return row;
    };
    let tint = cx.theme().primary.opacity(0.10);
    let scroll = scroll.cloned();
    let probe = (!request.scrolled).then(|| {
        gpui::canvas(
            move |bounds, window, cx| {
                let Some(scroll) = scroll.as_ref() else {
                    return;
                };
                let viewport = scroll.bounds();
                let offset = scroll.offset();
                let max = scroll.max_offset();
                let target = viewport.top() + px(24.);
                let y = (offset.y - (bounds.top() - target)).clamp(-max.y, px(0.));
                scroll.set_offset(gpui::point(offset.x, y));
                if let Some(request) = cx.default_global::<CommentFocus>().request.as_mut() {
                    request.scrolled = true;
                }
                window.refresh();
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    });
    div()
        .relative()
        .w_full()
        .min_w_0()
        .rounded(px(theme::tokens::radius::LG))
        .child(row)
        .children(probe)
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .rounded(px(theme::tokens::radius::LG))
                .with_animation(
                    ElementId::from(SharedString::from(format!("comment-focus-{}", request.nonce))),
                    gpui::Animation::new(COMMENT_FOCUS_FADE).with_easing(gpui::ease_in_out),
                    move |this, delta| this.bg(tint.opacity(1. - delta)),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn author_label_prefers_name_then_email_then_someone() {
        let user: User = serde_json::from_value(json!({
            "id": "u-1", "name": "Ada Lovelace", "email": "ada@example.com"
        }))
        .unwrap();
        assert_eq!(author_label(Some(&user)), "Ada Lovelace");

        let email_only: User = serde_json::from_value(json!({
            "id": "u-2", "name": "", "email": "no-name@example.com"
        }))
        .unwrap();
        assert_eq!(author_label(Some(&email_only)), "no-name@example.com");

        assert_eq!(author_label(None), "Someone");
    }

    #[test]
    fn user_label_falls_back_to_member_when_row_missing() {
        let user: User = serde_json::from_value(json!({
            "id": "u-1", "name": "Ada Lovelace"
        }))
        .unwrap();
        // Present row → the normal author label.
        assert_eq!(user_label("u-1", Some(&user)), "Ada Lovelace");
        // Missing row (un-synced co-member) → the Member fallback, not "Someone".
        assert_eq!(user_label("user_abc123ef", None), "Member 23EF");
    }

    /// SLOP-4 (`reporter-reply.json`): a reporter's comment names the
    /// submission's reporter and wears the `reporter` caption; a member's
    /// emailed comment wears `to reporter`; an author-less non-reporter
    /// comment is a former member's; `via MCP` stays where it was.
    #[test]
    fn reporter_comments_name_the_reporter_and_caption_the_slot() {
        let comment = |source: &str, audience: &str, author_id: Option<&str>| -> Comment {
            serde_json::from_value(json!({
                "id": "c-1", "issue_id": "i-1", "source": source,
                "audience": audience, "author_id": author_id
            }))
            .unwrap()
        };
        let reporter = comment("reporter", "reporter", None);
        assert_eq!(comment_author_name(&reporter, None, "Ada"), "Ada");
        assert_eq!(
            comment_author_name(&reporter, None, domain::reporter_reply::ANONYMOUS_NAME),
            "Anonymous visitor"
        );
        assert_eq!(comment_caption(&reporter, None).as_deref(), Some("reporter"));
        // #EXP-1754: the avatar keys on the reporter's name (else email) —
        // no user row exists; an anonymous reporter has no key (grey).
        assert_eq!(avatar_key(&reporter, Some("Ada")), "Ada");
        assert_eq!(avatar_key(&reporter, Some("ada@x.dev")), "ada@x.dev");
        assert_eq!(avatar_key(&reporter, None), "");

        let to_reporter = comment("user", "reporter", Some("u-1"));
        assert_eq!(comment_caption(&to_reporter, None).as_deref(), Some("to reporter"));
        assert_eq!(avatar_key(&to_reporter, Some("Ada")), "u-1");

        let former = comment("user", "team", None);
        assert_eq!(comment_author_name(&former, None, "Ada"), "Former member");
        assert_eq!(comment_caption(&former, None), None);
        // An author id with no synced row (left the team) reads the same.
        let gone = comment("user", "team", Some("gone"));
        assert_eq!(comment_author_name(&gone, None, "Ada"), "Former member");

        let mcp = comment("mcp", "team", Some("u-1"));
        assert_eq!(comment_caption(&mcp, None).as_deref(), Some("via MCP"));
        // #EXP-1553: the fold holds 3 lines plus one paragraph gap.
        assert_eq!(chat_comment_clamp_height("a\n\nb", 22., 14.), 73.);
        assert_eq!(chat_comment_clamp_height("one paragraph", 22., 14.), 66.);
        // Two breaks inside the first three lines: 3 lines + 2 gaps; a
        // break past line 3 adds nothing.
        assert_eq!(chat_comment_clamp_height("a\n\nb\n\nc\n\nd", 22., 14.), 80.);
        assert_eq!(chat_comment_clamp_height("a\n\nb\n\nc\n\nd\n\ne", 22., 14.), 80.);
        // Soft breaks join (one rendered line), so their paragraph's break
        // still falls inside the fold.
        assert_eq!(chat_comment_clamp_height("a\nb\nc\n\nd", 22., 14.), 73.);
        // #EXP-1553: the chat card's byline leads with the caption (web).
        let meta = chat_comment_meta(&mcp, None, 0);
        assert!(meta.starts_with("via MCP"), "{meta}");
        let mcp_out = comment("mcp", "reporter", Some("u-1"));
        assert_eq!(comment_caption(&mcp_out, None).as_deref(), Some("to reporter · via MCP"));
        assert_eq!(comment_caption(&comment("user", "team", Some("u-1")), None), None);

        // Missing/NULL audience hydrates as `team`.
        let legacy: Comment = serde_json::from_value(json!({
            "id": "c-2", "issue_id": "i-1", "audience": null
        }))
        .unwrap();
        assert_eq!(legacy.audience, "team");
        assert!(!legacy.is_to_reporter());
    }

    /// `reporter-reply.json` `captions.cases` + `authorNames.cases`, read
    /// straight from the fixture so a new case lands here too.
    #[test]
    fn captions_and_author_names_follow_the_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../packages/domain-contract/fixtures/reporter-reply.json"
        ))
        .unwrap();
        for case in fixture["captions"]["cases"].as_array().unwrap() {
            let comment: Comment = serde_json::from_value(json!({
                "id": "c-1", "issue_id": "i-1", "source": case["source"],
                "audience": case["audience"], "author_id": "u-1",
                "author_agent_id": case["authorAgentId"], "via_app_id": case["viaAppId"]
            }))
            .unwrap();
            assert_eq!(
                comment_caption(&comment, case["viaAppName"].as_str()).as_deref(),
                case["caption"].as_str(),
                "{case}"
            );
        }
        let user: User = serde_json::from_value(json!({ "id": "u1", "name": "Ada" })).unwrap();
        for case in fixture["authorNames"]["cases"].as_array().unwrap() {
            let comment: Comment = serde_json::from_value(json!({
                "id": "c-1", "issue_id": "i-1", "source": case["source"],
                "audience": "team", "author_id": case["authorId"]
            }))
            .unwrap();
            let author = case["authorSynced"].as_bool().unwrap().then_some(&user);
            let reporter_name =
                domain::reporter_reply::reporter_display_name(case["reporterName"].as_str());
            let expected = case["name"].as_str().unwrap().replace("{author}", "Ada");
            assert_eq!(comment_author_name(&comment, author, reporter_name), expected, "{case}");
        }
    }

    #[test]
    fn parse_epoch_accepts_both_postgres_text_forms() {
        // RFC 3339.
        assert_eq!(parse_epoch("1970-01-01T00:00:00Z"), Some(0));
        // Space-separated with short offset (Electric's Postgres text form).
        assert_eq!(parse_epoch("1970-01-01 00:00:00+00"), Some(0));
        assert_eq!(parse_epoch("1970-01-01 01:00:00+01:00"), Some(0));
        // Bare date.
        assert_eq!(parse_epoch("1970-01-02"), Some(86_400));
        // Garbage → None, never a panic.
        assert_eq!(parse_epoch("not a date"), None);
        assert_eq!(parse_epoch(""), None);
    }

    #[test]
    fn relative_time_matches_strict_distance_phrasing() {
        let now = 1_000_000_i64;
        assert_eq!(relative_time("not a date", now), "");
        // 90 seconds ago → "1 minute ago" (strict truncation, like date-fns).
        let t = chrono::DateTime::from_timestamp(now - 90, 0)
            .unwrap()
            .to_rfc3339();
        assert_eq!(relative_time(&t, now), "1 minute ago");
        let t = chrono::DateTime::from_timestamp(now - 2 * 3600, 0)
            .unwrap()
            .to_rfc3339();
        assert_eq!(relative_time(&t, now), "2 hours ago");
        let t = chrono::DateTime::from_timestamp(now + 5 * 86_400, 0)
            .unwrap()
            .to_rfc3339();
        assert_eq!(relative_time(&t, now), "just now");
        // A just-created comment (0 s, or a few seconds ahead) → "just now".
        assert_eq!(relative_time_epoch(now, now), "just now");
        assert_eq!(relative_time_epoch(now + 3, now), "just now");
        assert_eq!(relative_time_epoch(now - 59, now), "just now");
    }
}
