//! EXP-261: host side of the vendored editor's image pipeline — the
//! Send+Sync state shared with the editor environment (paste handler +
//! source resolver), bridged to the authenticated [`ImageCache`] transport by
//! [`super::WysiwygDescription`] on the UI thread.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anyhow::anyhow;
use gpui_markdown_editor::{
    ImagePasteHandler, ImageSourceResolution, ImageSourceResolver, ImageStandIn, ImageTarget,
    MediaInfo, PastedImage,
};

use crate::markdown::image_paste::{
    new_draft_url, pasted_image_parts, read_image_file, validate_image, DRAFT_SCHEME,
};
use crate::markdown::{encoded_image, sniff_format, StagedImage};

/// State shared between the vendored editor (via `Send + Sync` trait objects
/// in its environment) and the wrapper on the UI thread.
#[derive(Default)]
pub(crate) struct SharedImageState {
    /// Resolution per query-stripped image src. The wrapper keeps this in
    /// sync with the [`crate::markdown::ImageCache`]; the paste handler
    /// inserts `draft://` bytes directly so a pasted image renders on the
    /// very next frame.
    pub resolutions: Mutex<HashMap<String, ImageSourceResolution>>,
    /// Images staged by the paste handler, drained by the wrapper on the next
    /// change event (detail mode uploads them; dialog mode keeps them for
    /// submit).
    pub paste_inbox: Mutex<Vec<StagedImage>>,
    /// Probed natural `(width, height)` per query-stripped src, mirrored from
    /// the synced `attachments` rows by the wrapper. The vendored editor sizes
    /// the picture and clamps resize drags with it — web reads the same synced
    /// dimensions.
    pub natural_sizes: Mutex<HashMap<String, (f32, f32)>>,
    /// EXP-824: per query-stripped link src, the media description of a
    /// standalone attachment link whose synced row is video/audio — the
    /// vendored editor renders those as tiles. The wrapper mirrors it from
    /// the synced `attachments` rows; the matching `resolutions` entry is
    /// the POSTER frame (`Pending` when the row has none).
    pub media: Mutex<HashMap<String, MediaInfo>>,
    /// #EXP-1968: the active account's instance origin (`imageSource`),
    /// mirrored by the wrapper on every sync.
    pub origin: Mutex<String>,
}

/// Query-stripped cache key (the `?w=` display width never affects identity —
/// mirrors the block editor's `ImageCache` keying).
pub(crate) fn cache_key(src: &str) -> &str {
    src.split(['?', '#']).next().unwrap_or(src)
}

/// EXP-285: header-only probe of an image's natural pixel size. Without a
/// known natural size the vendored editor renders a max-height Contain box —
/// a 420px letterbox with huge empty bands around wide screenshots. Synced
/// `attachments` rows carry probed dimensions, but `draft://` pastes and
/// dimension-less rows don't; this fills the gap from the bytes we already
/// hold (imagesize parses only the header — no full decode).
pub(crate) fn probe_natural_size(bytes: &[u8]) -> Option<(f32, f32)> {
    let size = imagesize::blob_size(bytes).ok()?;
    if size.width == 0 || size.height == 0 {
        return None;
    }
    Some((size.width as f32, size.height as f32))
}

/// Whether the wrapper owns fetching for this src (vs the vendored default
/// local/remote classification).
pub(crate) fn is_hosted_src(src: &str) -> bool {
    src.starts_with(DRAFT_SCHEME) || cache_key(src).starts_with("/api/attachments/")
}

pub(crate) struct WysiwygImageResolver {
    pub state: Arc<SharedImageState>,
}

impl ImageSourceResolver for WysiwygImageResolver {
    fn natural_size(&self, src: &str) -> Option<(f32, f32)> {
        self.state
            .natural_sizes
            .lock()
            .ok()?
            .get(cache_key(src))
            .copied()
    }

    fn media_info(&self, src: &str) -> Option<MediaInfo> {
        self.state
            .media
            .lock()
            .ok()?
            .get(cache_key(src))
            .cloned()
    }

    /// #EXP-1968 (`image-actions.json` `editModeSource`): a picture the
    /// source rule refuses is never fetched: THE link (another website) or
    /// its alt, else its src, in the picture's place. A `draft://` paste =
    /// bytes this editor holds already (a local source).
    fn stand_in(&self, src: &str, alt: &str) -> Option<ImageStandIn> {
        if src.starts_with(DRAFT_SCHEME) {
            return None;
        }
        let origin = self.state.origin.lock().ok()?.clone();
        let (text, href) = crate::image_actions::edit_mode_verdict(src, alt, &origin)?;
        Some(ImageStandIn { text, href })
    }

    fn resolve(&self, src: &str) -> Option<ImageSourceResolution> {
        if !is_hosted_src(src) {
            return None;
        }
        let resolutions = self.state.resolutions.lock().ok()?;
        Some(
            resolutions
                .get(cache_key(src))
                .cloned()
                // Not synced yet (first frame after typing the markdown):
                // report Pending; the wrapper's next sync fills it in.
                .unwrap_or(ImageSourceResolution::Pending),
        )
    }
}

pub(crate) struct WysiwygPasteHandler {
    pub state: Arc<SharedImageState>,
}

impl ImagePasteHandler for WysiwygPasteHandler {
    fn materialize(
        &self,
        source: PastedImage,
        _document_base_dir: Option<&std::path::Path>,
    ) -> anyhow::Result<ImageTarget> {
        let (filename, content_type, bytes) = match source {
            PastedImage::LocalPath(path) => read_image_file(&path)?,
            PastedImage::Encoded {
                bytes,
                suggested_extension,
            } => {
                let format = format_for_extension(&suggested_extension);
                let (mime, filename) = pasted_image_parts(format);
                (filename, mime.to_string(), bytes.to_vec())
            }
        };
        validate_image(&content_type, bytes.len()).map_err(|message| anyhow!(message))?;

        let draft_url = new_draft_url();
        // A GIF is checked off the main thread: the wrapper's `ImageCache`
        // does it as soon as it drains the inbox.
        let resolution = if sniff_format(&content_type, &bytes) == gpui::ImageFormat::Gif {
            ImageSourceResolution::Pending
        } else {
            encoded_image(&content_type, bytes.clone()).map_or(ImageSourceResolution::Failed, ImageSourceResolution::Decoded)
        };
        if let Ok(mut resolutions) = self.state.resolutions.lock() {
            resolutions.insert(draft_url.clone(), resolution);
        }
        // EXP-285: size the paste on its very first frame — the wrapper's
        // sync re-derives (and memoizes) this, but the first render happens
        // before any sync runs.
        if let Some(size) = probe_natural_size(&bytes) {
            if let Ok(mut sizes) = self.state.natural_sizes.lock() {
                sizes.insert(draft_url.clone(), size);
            }
        }
        let alt = filename
            .rsplit_once('.')
            .map(|(stem, _)| stem.to_string())
            .unwrap_or_else(|| filename.clone());
        if let Ok(mut inbox) = self.state.paste_inbox.lock() {
            inbox.push(StagedImage {
                draft_url: draft_url.clone(),
                filename,
                content_type,
                bytes: Arc::new(bytes),
            });
        }
        Ok(ImageTarget {
            alt,
            source: draft_url,
        })
    }
}

fn format_for_extension(extension: &str) -> gpui::ImageFormat {
    match extension.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => gpui::ImageFormat::Jpeg,
        "webp" => gpui::ImageFormat::Webp,
        "gif" => gpui::ImageFormat::Gif,
        _ => gpui::ImageFormat::Png,
    }
}

/// Pointer-identity-aware equality for resolution maps (Decoded holds an Arc).
pub(crate) fn resolutions_equal(
    a: &HashMap<String, ImageSourceResolution>,
    b: &HashMap<String, ImageSourceResolution>,
) -> bool {
    a.len() == b.len()
        && a.iter().all(|(key, left)| {
            b.get(key).is_some_and(|right| match (left, right) {
                (ImageSourceResolution::Decoded(x), ImageSourceResolution::Decoded(y)) => {
                    Arc::ptr_eq(x, y)
                }
                (ImageSourceResolution::Pending, ImageSourceResolution::Pending) => true,
                (ImageSourceResolution::Failed, ImageSourceResolution::Failed) => true,
                _ => false,
            })
        })
}
