//! The GFM markdown editor (masterplan-v3 §4.5/§4.6 — the Phase-3 sub-gate
//! surface) — the desktop's fourth implementation of the cross-client GFM
//! interchange contract (CLAUDE.md): plain-text GFM that round-trips
//! byte-for-byte across web (TipTap + tiptap-markdown), iOS/macOS
//! (cmark-gfm) and Android (block editor).
//!
//! Layout:
//! - [`blocks`] — the `[ContentBlock]` document model (single source of
//!   truth; markdown derived only at save — iOS `IssueEditorModel` semantics).
//! - [`parse`] / [`serialize`] — GFM ⇄ blocks, byte-parity locked by the
//!   fixture suite in `serialize.rs` (ported from Android's
//!   `MarkdownRoundTripTest.kt`).
//! - [`editor`] — the editable surface ([`MarkdownEditor`], block-based:
//!   text blocks are gpui-component `InputState`s holding GFM source, image
//!   blocks render inline) + the read-only rendered view ([`MarkdownView`])
//!   with clickable `#IDENT` / `@email` pills and toggleable task checkboxes.
//! - [`toolbar`] — the static toolbar (**no** selection popover).
//! - [`autocomplete`] — the caret-anchored `@`-member / `#`-issue /
//!   `:`-emoji completion overlay (§4.6, EXP-551).
//! - [`image_paste`] — the single image path: clipboard paste /
//!   file picker → staged `draft://` blocks → atomic upload via
//!   `/api/issues/{id}/files` → canonical `![alt](/api/attachments/{id})`.
//!
//! Screens B/C consume the seam: build a [`MarkdownEditor`] entity, feed it
//! [`MarkdownEditor::set_markdown`], read [`MarkdownEditor::markdown`] on
//! save, and wire [`MarkdownEditor::set_on_change`] for dirty tracking. For
//! pre-save flows (create dialog), stage images and resolve them at submit
//! with [`image_paste::upload_staged_images`] +
//! [`image_paste::rewrite_image_urls`].

pub mod autocomplete;
pub mod blocks;
mod editor;
pub mod image_paste;
pub(crate) mod image_url;
mod view;
pub mod parse;
pub mod serialize;
mod toolbar;
mod wysiwyg_input;
#[cfg(test)]
mod wysiwyg_parity;

pub use autocomplete::{
    completion_row_content, detect_trigger, emoji_completion_source, exact_emoji,
    store_completion_source,
    CompletionDecoration, CompletionItem, CompletionSource, CompletionTrigger, PendingToken,
};
pub use blocks::{ContentBlock, RichText};
pub(crate) use editor::{
    attachment_natural_size, byte_offset_to_position, download_image, placeholder_box,
    issue_ref_ranges, issue_ref_ranges_with, mention_ranges, encoded_image, sniff_format, truncate_chip_title, ImageSlot,
    RETRY_AFTER as IMAGE_RETRY_AFTER, CachedImage};
pub use editor::{ImageCache, IssueChipCache, IssueChipData, MarkdownEditor, RefResolver};
pub use view::MarkdownView;
pub(crate) use view::{store_revision, AppMarkdownHost, Callback, DocumentProse, InlineWorld};
pub(crate) use view::open_link_href;
pub use image_paste::{
    read_any_file, AttachmentFetchStatus, AttachmentTransport, HttpAttachmentTransport, StagedImage, UploadedImage,
    MAX_FILE_UPLOAD_BYTES,
};
pub use parse::markdown_to_blocks;
pub use serialize::blocks_to_markdown;
pub(crate) use wysiwyg_input::{normalize_for_wysiwyg, restore_blank_line_markers};

/// Normalize arbitrary GFM to the canonical cross-client form
/// (`serialize(parse(md))`). Canonical input is untouched (the fixture
/// suite guarantees it); non-canonical input converges after one pass.
pub fn canonicalize(markdown: &str) -> String {
    blocks_to_markdown(&markdown_to_blocks(markdown))
}

/// [`canonicalize`] for EDITOR-TYPED source (EXP-118): a lone `\n` — what a
/// plain Enter inserts into the editor's raw text blocks — becomes a
/// paragraph break (`\n\n`), the same thing Enter produces on web, iOS and
/// Android. Plain GFM would collapse it to a space, silently discarding the
/// user's line break on save. Read/render paths keep [`canonicalize`]'s
/// soft-break-as-space semantics so stored content renders identically on
/// all four clients.
pub fn canonicalize_editor_input(markdown: &str) -> String {
    blocks_to_markdown(&parse::markdown_to_blocks_with(
        markdown,
        parse::SoftBreakMode::ParagraphBreak,
    ))
}
