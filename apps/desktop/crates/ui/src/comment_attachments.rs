//! EXP-554 comment attachments: the read-side strip under a comment body, the
//! composer's pending strip, and the upload leg that turns picked paths into
//! `attachments` rows.
//!
//! Web parity target: `apps/web/src/components/comment-rows/attachments.tsx` +
//! `comment-composer.tsx`. The cross-client rules:
//!
//! - Attachments are NEVER inlined into the comment markdown — a comment's
//!   rows carry `attachments.comment_id` and render below the body: EXP-723
//!   makes inline-image types LARGE tiles stacked in their own column (full
//!   column width, capped at [`LARGE_TILE_MAX_H`], the aspect taken from the
//!   row's probed `width`/`height`; click → the in-app lightbox), EXP-824
//!   puts video/audio rows in that same column as media tiles (poster + play
//!   glyph + duration; click → the system player), with the file chips
//!   wrapping in a row beneath them (click → fetch + hand to the OS),
//!   exactly like the Files rail's rows. The composer's PENDING strip is
//!   unaffected: an in-flight pick is a queue entry, so it stays a pill with
//!   its filename and upload error, never a preview.
//! - Upload happens ON SEND, sequentially, and each item stamps its
//!   `uploaded_id` so a retry after a mid-batch failure never re-uploads.
//! - At most [`MAX_COMMENT_ATTACHMENTS`] per comment (the server enforces the
//!   same cap).
//!
//! State (the pending vectors, the edit-mode removals) lives on
//! [`crate::timeline::IssueTimeline`]; this module is the rendering + upload
//! half, mirroring the `timeline.rs` / `comments.rs` split.

use gpui::{
    div, img, prelude::FluentBuilder as _, px, App, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement as _, Styled,
    StyledImage as _, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _,
};
use crate::toast::Toast;
use sync::Store;

use domain::rows::Attachment;

use crate::controls::WebControl as _;
use crate::icons::{registry, ExpIcon};
use crate::attachment_markdown_preview::{open_markdown_preview, MarkdownPreviewTarget};
use crate::issue_files::{
    attachment_label, fetch_attachment_to_temp, format_bytes, icon_for_content_type,
    is_inline_image, is_markdown_attachment,
};
use crate::markdown::{placeholder_box, AttachmentFetchStatus, AttachmentTransport, ImageCache, ImageSlot};
use crate::media_tile::{render_media_tile, MediaTile};
use crate::queries;
use crate::timeline::{IssueTimeline, PendingCommentAttachment, PendingScope};

/// Server cap (`MAX_COMMENT_ATTACHMENTS` in `packages/db-schema/src/domain.ts`)
/// — the picker refuses extra files instead of letting the mutation fail.
pub(crate) const MAX_COMMENT_ATTACHMENTS: usize = 10;

/// EXP-723: the read tile's height cap (web `max-h-[480px]`, iOS/Android 480).
/// A portrait screenshot must not take a whole screen of timeline.
const LARGE_TILE_MAX_H: f32 = 480.;

/// The tile box when the attachment row carries no probed dimensions — a
/// neutral 160×120 placeholder rather than a full-width band that would jump
/// to a different shape once the bytes land.
const LARGE_TILE_FALLBACK_W: f32 = 160.;
const LARGE_TILE_FALLBACK_H: f32 = 120.;

// ---------------------------------------------------------------------------
// Reads
// ---------------------------------------------------------------------------

/// One comment's synced attachment rows, oldest first. `created_at` is an
/// ISO-8601 UTC string, so lexicographic order is chronological; the id
/// breaks ties so the strip never reshuffles between frames (same ordering
/// rule as [`crate::issue_files::file_attachments`]).
pub(crate) fn comment_attachments(comment_id: &str, cx: &App) -> Vec<Attachment> {
    let Some(store) = Store::try_global(cx) else {
        return Vec::new();
    };
    let mut rows: Vec<Attachment> = store
        .collections()
        .attachments
        .read(cx)
        .iter()
        .filter(|attachment| attachment.comment_id.as_deref() == Some(comment_id))
        .cloned()
        .collect();
    rows.sort_by(|a, b| {
        a.created_at
            .as_deref()
            .unwrap_or_default()
            .cmp(b.created_at.as_deref().unwrap_or_default())
            .then_with(|| a.id.cmp(&b.id))
    });
    rows
}

// ---------------------------------------------------------------------------
// Uploads (background executor only — blocking network)
// ---------------------------------------------------------------------------

/// Upload every pending item that has no `uploaded_id` yet, in order.
/// Returns `(key, attachment id)` for every item that IS uploaded (including
/// the ones that already were) plus the first error message, if any — the
/// caller stamps the ids back onto its pending rows so a retry resumes where
/// this left off instead of re-uploading.
///
/// BLOCKING. Everything posts to the one route `/api/issues/{id}/files`;
/// the server applies the cap of the content type (10 MB for the five
/// inline-image types, 50 MB for everything else).
pub(crate) fn upload_pending_attachments(
    transport: &dyn AttachmentTransport,
    issue_id: &str,
    pending: &[PendingCommentAttachment],
) -> (Vec<(u64, String)>, Option<String>) {
    let mut uploaded = Vec::with_capacity(pending.len());
    for item in pending {
        if let Some(id) = item.uploaded_id.clone() {
            uploaded.push((item.key, id));
            continue;
        }
        let result = crate::markdown::read_any_file(&item.path).and_then(|(
            filename,
            content_type,
            bytes,
        )| transport.upload(issue_id, &filename, &content_type, &bytes));
        match result {
            Ok(row) => uploaded.push((item.key, row.id)),
            Err(error) => return (uploaded, Some(api::attachment_upload::upload_failure_reason(&error))),
        }
    }
    (uploaded, None)
}

// ---------------------------------------------------------------------------
// Read-side strip
// ---------------------------------------------------------------------------

/// The strip under a comment body. `removals` is `Some` only in edit mode:
/// the ids in it are already staged for removal (hidden), and every remaining
/// tile grows the ✕ that stages it.
pub(crate) fn comment_attachments_strip(
    comment_id: &str,
    images: &Entity<ImageCache>,
    removals: Option<&std::collections::HashSet<String>>,
    cx: &mut gpui::Context<IssueTimeline>,
) -> Option<gpui::AnyElement> {
    let rows: Vec<Attachment> = comment_attachments(comment_id, cx)
        .into_iter()
        .filter(|row| removals.is_none_or(|staged| !staged.contains(&row.id)))
        .collect();
    // `None` (not an empty element) so callers can `.children(…)` it without
    // a flex `gap` opening a hole where the strip isn't.
    if rows.is_empty() {
        return None;
    }
    let removable = removals.is_some();

    // EXP-723: images stack VERTICALLY at full width; files stay a wrapping
    // chip row underneath them. Two containers, not one flex-wrap: a 480px
    // tile and a 24px chip in the same wrap line read as a broken grid.
    let mut images_column = v_flex().w_full().gap_2();
    let mut files_row = h_flex().w_full().gap_2().flex_wrap().items_start();
    let mut any_image = false;
    let mut any_file = false;
    for row in &rows {
        let remove = removable.then(|| {
            let id = row.id.clone();
            cx.listener(
                move |this: &mut IssueTimeline, _: &gpui::ClickEvent, _window: &mut Window, cx| {
                    this.stage_attachment_removal(id.clone(), cx);
                },
            )
        });
        if is_inline_image(row.content_type.as_deref()) {
            any_image = true;
            images_column = images_column.child(image_tile(row, images, remove, cx));
        } else if let Some(tile) = MediaTile::from_attachment(row) {
            // EXP-824: media rows are large tiles too, never chips.
            any_image = true;
            let element = render_media_tile(
                SharedString::from(format!("comment-attachment-media-{}", row.id)),
                &tile,
                Some(images),
                cx,
            );
            images_column = images_column.child(with_remove_badge(element, row, remove, cx));
        } else {
            any_file = true;
            files_row = files_row.child(file_chip(row, remove, cx));
        }
    }
    Some(
        v_flex()
            .w_full()
            .mt_1p5()
            .gap_2()
            .when(any_image, |strip| strip.child(images_column))
            .when(any_file, |strip| strip.child(files_row))
            .into_any_element(),
    )
}

/// The box a LOADING/failed large tile occupies, from the attachment row's
/// probed dimensions: the natural size scaled down until it fits `max_h`,
/// never scaled UP (a 40px favicon stays 40px rather than blowing up to the
/// column width). `None` width means "no probed aspect" — the caller draws
/// the [`LARGE_TILE_FALLBACK_W`] × [`LARGE_TILE_FALLBACK_H`] neutral box.
///
/// Pure so the arithmetic is testable without a gpui App; the READY tile
/// doesn't use it at all (the decoded image sizes itself under
/// `max_w_full` + `max_h`).
fn large_tile_box(natural: Option<(f32, f32)>, max_h: f32) -> (Option<f32>, f32) {
    match natural {
        Some((width, height)) if width > 0. && height > 0. => {
            if height <= max_h {
                (Some(width), height)
            } else {
                let scale = max_h / height;
                (Some(width * scale), max_h)
            }
        }
        _ => (None, LARGE_TILE_FALLBACK_H),
    }
}

/// One LARGE inline image over the shared [`ImageCache`]; click opens the
/// in-app lightbox at full size (never the browser).
///
/// EXP-723: the tile is the web `comment-rows/attachments.tsx` shape — up to
/// the column's full width, capped at [`LARGE_TILE_MAX_H`], `ScaleDown` so a
/// small image keeps its own size instead of being blown up, radius
/// `radius::LG` and a `strokeCard` hairline. Loading and failed slots render
/// the shared neutral placeholder at the row's probed aspect
/// ([`large_tile_box`]) so the timeline does not reflow when the bytes land.
fn image_tile(
    attachment: &Attachment,
    images: &Entity<ImageCache>,
    remove: Option<impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static>,
    cx: &mut App,
) -> gpui::AnyElement {
    // The stored URL is the canonical relative form; a row that predates it
    // still resolves by id.
    let url = attachment
        .url
        .clone()
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| format!("/api/attachments/{}", attachment.id));
    let fetch_url = crate::markdown::image_url::strip_query(&url).to_string();
    let label = attachment_label(attachment);
    let natural = match (attachment.width, attachment.height) {
        (Some(width), Some(height)) if width > 0 && height > 0 => {
            Some((width as f32, height as f32))
        }
        _ => None,
    };
    let slot = images.update(cx, |cache, cx| cache.slot(&fetch_url, cx));
    let ready = crate::image_actions::slot_ready(&slot);
    let (box_w, box_h) = large_tile_box(natural, LARGE_TILE_MAX_H);
    let tile = div()
        .id(SharedString::from(format!(
            "comment-attachment-image-{}",
            attachment.id
        )))
        .role(gpui::Role::Button)
        .aria_label(format!("View {label}"))
        .flex_shrink_0()
        .rounded(px(theme::tokens::radius::LG))
        .overflow_hidden()
        .border_1()
        .border_color(theme::tokens::glass::STROKE_CARD.to_hsla())
        .cursor_pointer()
        .map(|tile| match slot {
            ImageSlot::Ready(image) => tile.child(
                img(image)
                    .max_w_full()
                    .max_h(px(LARGE_TILE_MAX_H))
                    .object_fit(gpui::ObjectFit::ScaleDown),
            ),
            // EXP-1128: a >16k px picture as strips, top-cropped in the
            // tile's box (the box is sized off the probed aspect).
            ImageSlot::ReadyTall(tall) => {
                let width = box_w.unwrap_or(LARGE_TILE_FALLBACK_W);
                tile.w(px(width))
                    .h(px(box_h))
                    .child(crate::tall_image::render_tall(&tall, width))
            }
            // A label would only clip — the neutral box IS the
            // loading/unavailable state here.
            _ => tile
                .w(px(box_w.unwrap_or(LARGE_TILE_FALLBACK_W)))
                .h(px(box_h))
                .child(placeholder_box("", cx)),
        })
        .on_click({
            let images = images.clone();
            let url = fetch_url.clone();
            let label = label.clone();
            move |_, window, cx| {
                crate::image_preview::open_image_preview(
                    url.clone(),
                    label.clone(),
                    natural,
                    Some(images.clone()),
                    window,
                    cx,
                );
            }
        });

    // #EXP-1947: a rendered attachment answers THE image menu.
    let tile = crate::image_actions::attachment_menu_when(tile, ready, &fetch_url, Some(images));
    with_remove_badge(tile, attachment, remove, cx)
}

/// Edit mode's ✕ over a large tile's top-right corner (web's
/// `-right-1.5 -top-1.5`); `stop_propagation` keeps a remove from also
/// opening the lightbox / player. `None` = the tile as it is.
fn with_remove_badge(
    tile: gpui::AnyElement,
    attachment: &Attachment,
    remove: Option<impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static>,
    cx: &App,
) -> gpui::AnyElement {
    match remove {
        Some(on_remove) => div()
            .relative()
            .flex_shrink_0()
            .child(tile)
            .child(
                // EXP-862: a GHOST close glyph, at the 24px size — a 32px
                // badge covers half a 64px thumbnail.
                crate::controls::ghost_icon_button(
                    SharedString::from(format!("comment-attachment-remove-{}", attachment.id)),
                    Icon::new(registry::UI_CLOSE),
                    cx,
                )
                .accessibility_label(format!("Delete {}", attachment_label(attachment)))
                .web_icon_xs()
                .absolute()
                .top(px(-6.))
                .right(px(-6.))
                .on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    on_remove(event, window, cx);
                }),
            )
            .into_any_element(),
        None => tile,
    }
}

/// One non-image attachment chip: type glyph · filename · size (+ the edit
/// mode ✕). Clicking fetches the bytes through the auth-gated transport into
/// a temp file and hands the path to the OS (EXP-297) — except a MARKDOWN
/// file, which opens the in-app preview dialog (EXP-1003, web parity; its
/// footer carries the Download).
fn file_chip(
    attachment: &Attachment,
    remove: Option<impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static>,
    cx: &App,
) -> gpui::AnyElement {
    use crate::surface::{PillMode, PillSize};
    let label = attachment_label(attachment);
    let attachment_id = attachment.id.clone();
    let preview = is_markdown_attachment(
        attachment.content_type.as_deref(),
        attachment.filename.as_deref(),
    )
    .then(|| MarkdownPreviewTarget::from_attachment(attachment));
    // EXP-698: the ONE small pill. ACTION, not readonly — clicking it opens
    // the file, which is exactly what `PillMode::Action` names.
    let mut chip = crate::surface::glass_pill(
        SharedString::from(format!("comment-attachment-file-{}", attachment.id)),
        PillSize::Sm,
        PillMode::Action,
        cx,
    )
        .child(
            Icon::from(icon_for_content_type(attachment.content_type.as_deref()))
                .with_size(px(PillSize::Sm.glyph())),
        )
        .child(
            div()
                .max_w(px(160.))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(SharedString::from(label.clone())),
        )
        .child(
            div()
                .text_color(cx.theme().foreground.opacity(0.5))
                .child(SharedString::from(format_bytes(
                    attachment.size_bytes.unwrap_or_default(),
                ))),
        )
        .on_click({
            let label = label.clone();
            move |_, window, cx| match &preview {
                Some(target) => open_markdown_preview(target.clone(), window, cx),
                None => open_attachment_file(attachment_id.clone(), label.clone(), window, cx),
            }
        });

    if let Some(on_remove) = remove {
        // `pr_1`: the ✕ owns that side's padding (the steer pending chip's
        // inset), instead of the capsule's full 8px.
        chip = chip.pr_1().child(
            // A 16px BARE glyph: inside a 24px pill a circle of the pill's
            // own height fills it edge to edge.
            Button::new(SharedString::from(format!(
                "comment-attachment-remove-{}",
                attachment.id
            )))
            .accessibility_label(format!("Delete {label}"))
            .ghost()
            .with_size(px(16.))
            .rounded_full()
            .cursor_pointer()
            .icon(Icon::new(registry::UI_CLOSE))
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                on_remove(event, window, cx);
            }),
        );
    }
    chip.into_any_element()
}

/// Wave D: a steered message's FILE line (`[<name>](/api/attachments/<id>)`)
/// as the comment card's file chip — type glyph (from the name's
/// extension, the Files section's concept) + filename — opening the
/// attachment exactly like [`file_chip`]. The message carries no size, so
/// the size column is dropped rather than printing `0 B`.
pub(crate) fn steer_file_chip(
    element_id: SharedString,
    attachment_id: String,
    name: String,
    cx: &App,
) -> gpui::AnyElement {
    use crate::surface::{PillMode, PillSize};
    let content_type =
        crate::markdown::image_paste::content_type_for_path(std::path::Path::new(&name));
    let label = SharedString::from(name.clone());
    // A file the message no longer has: its name, and that it is gone.
    if attachment_id == crate::sealed_files::GONE_ID {
        return h_flex()
            .id(element_id)
            .max_w_full()
            .min_w_0()
            .gap_1p5()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(Icon::from(icon_for_content_type(Some(content_type))).with_size(px(PillSize::Sm.glyph())).flex_shrink_0())
            .child(
                v_flex()
                    .min_w_0()
                    .child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(label))
                    .child(div().min_w_0().child(crate::attachment_markdown_preview::NOT_FOUND_COPY)),
            )
            .into_any_element();
    }
    crate::surface::glass_pill(element_id, PillSize::Sm, PillMode::Action, cx)
        .child(
            Icon::from(icon_for_content_type(Some(content_type)))
                .with_size(px(PillSize::Sm.glyph())),
        )
        .child(
            div()
                .max_w(px(160.))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(label),
        )
        .on_click(move |_, window, cx| {
            open_attachment_file(attachment_id.clone(), name.clone(), window, cx)
        })
        .into_any_element()
}

/// Fetch one attachment into its temp path and open it with the OS. Failures
/// surface as a window notification (same wording shape as the Files rail).
pub(crate) fn open_attachment_file(
    attachment_id: String,
    label: String,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(transport) = queries::attachment_transport(cx) else {
        return;
    };
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let fetch_id = attachment_id.clone();
        let fetch_label = label.clone();
        let result = cx
            .background_executor()
            .spawn(async move {
                fetch_attachment_to_temp(transport.as_ref(), &fetch_id, &fetch_label)
            })
            .await;
        let _ = handle.update(cx, |_, window, cx| match result {
            Ok(path) => cx.open_with_system(&path),
            // Known by now: shown, played or saved by its type.
            Err(error) if error.is::<api::attachment_upload::EncryptedFile>() => {
                crate::sealed_files::open(&attachment_id, window, cx);
            }
            Err(error) => {
                log::warn!("[ui] comment attachment open failed for {attachment_id}: {error}");
                let toast = match error.downcast_ref::<AttachmentFetchStatus>() {
                    Some(AttachmentFetchStatus(404)) => {
                        Toast::error(crate::attachment_markdown_preview::NOT_FOUND_COPY)
                    }
                    _ => crate::action_error::failed_toast("open", &label, Some(error.to_string())),
                };
                crate::toast::show(toast, window, cx);
            }
        });
    })
    .detach();
}

/// "Save as…" — the native save dialog + a background fetch/write, the
/// exact shape of the description editor's image download. Shared by the
/// Files rail and the markdown preview's Download (EXP-1003); the outcome
/// lands as a notification in `window` (dialog windows render that layer
/// too).
pub(crate) fn save_attachment_as(
    attachment_id: String,
    label: String,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(transport) = queries::attachment_transport(cx) else {
        return;
    };
    let directory = dirs::download_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    let receiver = crate::file_picker::prompt_for_new_path(cx, &directory, Some(&label));
    let url = format!("/api/attachments/{attachment_id}");
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        // Receiver error = dialog dismissed/unsupported; None = cancelled.
        let Ok(Ok(Some(path))) = receiver.await else {
            return;
        };
        let write_path = path.clone();
        let result = cx
            .background_executor()
            .spawn(async move {
                let bytes = transport.fetch(&url)?;
                std::fs::write(&write_path, bytes)?;
                anyhow::Ok(())
            })
            .await;
        let note = match result {
            Ok(()) => Toast::info(format!(
                "Saved to {}",
                path.display()
            )),
            Err(error) => {
                log::warn!("[ui] attachment download failed for {attachment_id}: {error}");
                crate::action_error::failed_toast("download", "the file", Some(error.to_string()))
            }
        };
        let _ = handle.update(cx, |_, window, cx| {
            crate::toast::show(note, window, cx);
        });
    })
    .detach();
}

// ---------------------------------------------------------------------------
// Composer strip (pending, not yet uploaded)
// ---------------------------------------------------------------------------

/// The strip of picked-but-unsent items above the composer / edit actions.
///
/// Desktop v1 renders pendings as CHIPS (type glyph · filename · error), not
/// as thumbs: decoding an arbitrary local pick into a gpui image before the
/// upload would mean routing it through the `draft://` staging machinery the
/// description editor owns, which buys one frame of preview at a
/// disproportionate cost. The moment the comment posts, the synced rows
/// render as real 64px thumbs via [`comment_attachments_strip`].
pub(crate) fn pending_attachments_strip(
    pending: &[PendingCommentAttachment],
    scope: PendingScope,
    cx: &mut gpui::Context<IssueTimeline>,
) -> Option<gpui::AnyElement> {
    if pending.is_empty() {
        return None;
    }
    let mut strip = h_flex().w_full().gap_2().flex_wrap().items_start();
    for item in pending {
        strip = strip.child(pending_chip(item, scope, cx));
    }
    Some(strip.into_any_element())
}

fn pending_chip(
    item: &PendingCommentAttachment,
    scope: PendingScope,
    cx: &mut gpui::Context<IssueTimeline>,
) -> gpui::AnyElement {
    let glyph = if item.is_image {
        ExpIcon::Image
    } else {
        icon_for_content_type(Some(item.content_type.as_str()))
    };
    let key = item.key;
    // FEED-79: a failed upload was a toast; the chip only marks WHICH file
    // (its glyph in the rose foreground), never a sentence of its own.
    let has_error = item.error.is_some();
    let body = div()
        .max_w(px(160.))
        .text_xs()
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(SharedString::from(item.filename.clone()));

    // EXP-698: the ONE small readonly pill.
    crate::surface::glass_pill(
        SharedString::from(format!(
            "comment-pending-attachment-{}-{key}",
            scope.id_prefix()
        )),
        crate::surface::PillSize::Sm,
        crate::surface::PillMode::Readonly,
        cx,
    )
        .child(
            Icon::from(glyph)
                .with_size(px(crate::surface::PillSize::Sm.glyph()))
                .when(has_error, |icon| icon.text_color(cx.theme().danger)),
        )
        .child(body)
        .pr_1()
        .child(
            Button::new(SharedString::from(format!(
                "comment-pending-remove-{}-{key}",
                scope.id_prefix()
            )))
            .accessibility_label(format!("Remove {}", item.filename))
            .ghost()
            .with_size(px(16.))
            .rounded_full()
            .cursor_pointer()
            .icon(Icon::new(registry::UI_CLOSE))
            .on_click(cx.listener(
                move |this: &mut IssueTimeline, _: &gpui::ClickEvent, _window: &mut Window, cx| {
                    this.remove_pending_attachment(scope, key, cx);
                },
            )),
        )
        .into_any_element()
}

/// The `+`/paperclip ghost button both composers grow (EXP-554). Disabled at
/// the cap so the click can never produce a rejected mutation.
pub(crate) fn attach_button(
    id: impl Into<ElementId>,
    scope: PendingScope,
    disabled: bool,
    cx: &mut gpui::Context<IssueTimeline>,
) -> Button {
    Button::new(id)
        .ghost()
        .web_icon_xs()
        .icon(Icon::new(registry::UI_ATTACH).text_color(cx.theme().muted_foreground))
        .tooltip("Attach files")
        .disabled(disabled)
        .on_click(cx.listener(
            move |this: &mut IssueTimeline, _: &gpui::ClickEvent, window: &mut Window, cx| {
                this.pick_comment_attachments(scope, window, cx);
            },
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn attachment(id: &str, comment_id: Option<&str>, created_at: &str) -> Attachment {
        serde_json::from_value(json!({
            "id": id,
            "issue_id": "i-1",
            "comment_id": comment_id,
            "created_at": created_at,
        }))
        .unwrap()
    }

    /// EXP-723: the large tile's box arithmetic — the whole point is that a
    /// probed row reserves the RIGHT hole before its bytes land, so the
    /// timeline never reflows under the reader.
    #[test]
    fn a_large_tile_scales_down_to_the_height_cap_and_never_up() {
        // Shorter than the cap: natural size, untouched. A tiny image stays
        // tiny rather than being blown up to the column width.
        assert_eq!(large_tile_box(Some((640., 360.)), 480.), (Some(640.), 360.));
        assert_eq!(large_tile_box(Some((40., 40.)), 480.), (Some(40.), 40.));
        // Taller than the cap: scaled down, aspect preserved.
        assert_eq!(large_tile_box(Some((600., 1200.)), 480.), (Some(240.), 480.));
        // Exactly the cap is not "over" it.
        assert_eq!(large_tile_box(Some((100., 480.)), 480.), (Some(100.), 480.));
    }

    /// A row without probed dimensions (an old attachment, or a probe that
    /// failed) takes the neutral fallback box, not a zero-height sliver.
    #[test]
    fn an_unprobed_row_falls_back_to_the_neutral_box() {
        assert_eq!(large_tile_box(None, 480.), (None, LARGE_TILE_FALLBACK_H));
        // Degenerate probes are the same case, never a divide by zero.
        assert_eq!(large_tile_box(Some((0., 100.)), 480.), (None, LARGE_TILE_FALLBACK_H));
        assert_eq!(large_tile_box(Some((100., 0.)), 480.), (None, LARGE_TILE_FALLBACK_H));
    }

    /// The strip's ordering rule, exercised without a gpui App: oldest first,
    /// ties broken by id.
    #[test]
    fn rows_sort_oldest_first_with_an_id_tiebreak() {
        let mut rows = vec![
            attachment("b", Some("c-1"), "2026-07-03T10:00:00Z"),
            attachment("a", Some("c-1"), "2026-07-03T10:00:00Z"),
            attachment("c", Some("c-1"), "2026-07-01T10:00:00Z"),
        ];
        rows.sort_by(|a, b| {
            a.created_at
                .as_deref()
                .unwrap_or_default()
                .cmp(b.created_at.as_deref().unwrap_or_default())
                .then_with(|| a.id.cmp(&b.id))
        });
        assert_eq!(
            rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            vec!["c", "a", "b"]
        );
    }

    /// The cap the picker enforces is the server's.
    #[test]
    fn the_cap_matches_the_server() {
        assert_eq!(MAX_COMMENT_ATTACHMENTS, 10);
    }
}
