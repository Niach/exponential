//! #EXP-2900: smaller copies of a message's images for Codex sessions.
//!
//! Codex's code mode returns at most 8 MiB of image data URLs per `exec`
//! observation (`BOUNDED_OUTPUT_MAX_IMAGE_BYTES` in openai/codex
//! `code-mode-protocol/src/host.rs`). That is the base64 of the ORIGINAL
//! file, before any resize, so two 3.3 MB phone screenshots filled it and
//! the other 23 images of a 25-image message were discarded.
//!
//! [`with_view_copies`] wraps the session's attachment hook. Next to every
//! downloaded image it writes `<id>.view.jpg`: a JPEG at most
//! [`VIEW_MAX_EDGE`] px on its long edge and at most [`VIEW_MAX_BYTES`]
//! bytes. The manifest then lists the copy to look at AND the original's
//! path, so an image sent to be used (not only looked at) is never lost.
//!
//! The sums: 25 × 180 KB = 4.5 MB raw, 6.0 MB as base64, under the 8 MiB
//! (8.39 MB) cap with about a quarter to spare. Measured on 1170×2532
//! screenshots with a noise band (the worst case), 1600 px at quality 75
//! averaged 166 KB; ordinary screenshots come out far smaller.

use std::path::{Path, PathBuf};

use crate::publisher::AttachmentHook;

/// The long edge of a viewing copy, in pixels. Codex's history resize keeps
/// up to 2048 px at `high` detail, so this costs no legibility it would keep.
pub const VIEW_MAX_EDGE: u32 = 1600;

/// The most a viewing copy may weigh, in bytes (see the module sums).
pub const VIEW_MAX_BYTES: usize = 180 * 1024;

/// `(long edge, JPEG quality)` tried in order until one fits
/// [`VIEW_MAX_BYTES`]; the last one is kept whatever it weighs.
const LADDER: &[(u32, u8)] = &[(1600, 82), (1600, 72), (1280, 75), (1280, 62), (1024, 60), (800, 55)];

/// The viewing copy's path for a downloaded original: `<id>.view.jpg`.
pub fn view_path(original: &Path) -> PathBuf {
    original.with_extension("view.jpg")
}

/// The viewing copy beside `original`, if one was written.
pub fn existing_view(original: &Path) -> Option<PathBuf> {
    let view = view_path(original);
    (view != original && view.is_file()).then_some(view)
}

/// Wrap `hook` so every image it downloads gets a viewing copy beside it.
/// The hook still returns the ORIGINAL's path; the manifest finds the copy
/// with [`existing_view`]. An image that is already small enough, or that
/// does not decode, gets no copy and is listed as before.
pub fn with_view_copies(hook: AttachmentHook) -> AttachmentHook {
    std::sync::Arc::new(move |id, file_name| {
        let original = hook(id, file_name)?;
        if file_name.is_none() && existing_view(&original).is_none() {
            if let Err(reason) = write_view_copy(&original) {
                log::debug!("steer: no viewing copy for {id} ({reason})");
            }
        }
        Ok(original)
    })
}

/// The copy until it is whole: a name every host's start deletes in the
/// folder for encrypted chats' files ([`api::chat_files::admit`]).
fn partial_path(original: &Path) -> PathBuf {
    original.with_extension(format!("view.jpg{}", api::chat_files::PART_SUFFIX))
}

/// Write `<id>.view.jpg` beside `original` unless it is already within the
/// edge and byte limits.
pub fn write_view_copy(original: &Path) -> Result<Option<PathBuf>, String> {
    let bytes = std::fs::read(original).map_err(|err| err.to_string())?;
    let decoded = image::load_from_memory(&bytes).map_err(|err| err.to_string())?;
    let long_edge = decoded.width().max(decoded.height());
    if long_edge <= VIEW_MAX_EDGE && bytes.len() <= VIEW_MAX_BYTES {
        return Ok(None);
    }
    // JPEG has no alpha: flatten onto white so a transparent PNG keeps its text.
    let rgba = decoded.to_rgba8();
    let mut flat = image::RgbImage::new(rgba.width(), rgba.height());
    for (x, y, pixel) in rgba.enumerate_pixels() {
        let [r, g, b, a] = pixel.0;
        let blend = |c: u8| ((c as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8;
        flat.put_pixel(x, y, image::Rgb([blend(r), blend(g), blend(b)]));
    }
    let flat = image::DynamicImage::ImageRgb8(flat);
    let mut encoded = Vec::new();
    for &(edge, quality) in LADDER {
        let sized = if long_edge > edge {
            flat.resize(edge, edge, image::imageops::FilterType::Triangle)
        } else {
            flat.clone()
        };
        encoded.clear();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, quality)
            .encode_image(&sized)
            .map_err(|err| err.to_string())?;
        if encoded.len() <= VIEW_MAX_BYTES {
            break;
        }
    }
    let view = view_path(original);
    // Beside the opened copy of an encrypted file: no sign-out deletes the
    // folder meanwhile, and none is made once it is gone.
    let _open = api::chat_files::opening_of(original).map_err(|err| err.to_string())?;
    let partial = partial_path(original);
    std::fs::write(&partial, &encoded).map_err(|err| err.to_string())?;
    std::fs::rename(&partial, &view).map_err(|err| err.to_string())?;
    Ok(Some(view))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("steer-view-copy-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A phone-sized screenshot with a noise band: hard to compress.
    fn noisy_png(path: &Path, width: u32, height: u32) {
        let mut seed = 0x2900u32;
        let img = image::RgbaImage::from_fn(width, height, |x, y| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            if y % 200 < 60 {
                image::Rgba([(seed & 0xff) as u8, (seed >> 8) as u8, (seed >> 16) as u8, 255])
            } else if (x / 12 + y / 20) % 7 == 0 {
                image::Rgba([20, 20, 20, 255])
            } else {
                image::Rgba([245, 245, 245, 255])
            }
        });
        img.save_with_format(path, image::ImageFormat::Png).unwrap();
    }

    #[test]
    fn a_big_screenshot_gets_a_copy_within_the_limits() {
        let dir = temp_dir("big");
        let original = dir.join("ce48baa3-0000-4000-8000-000000000001.png");
        noisy_png(&original, 1170, 2532);
        let view = write_view_copy(&original).unwrap().expect("a copy");
        assert_eq!(view, dir.join("ce48baa3-0000-4000-8000-000000000001.view.jpg"));
        let bytes = std::fs::read(&view).unwrap();
        assert!(bytes.len() <= VIEW_MAX_BYTES, "{} bytes", bytes.len());
        let copy = image::load_from_memory(&bytes).unwrap();
        assert!(copy.width().max(copy.height()) <= VIEW_MAX_EDGE);
        // 25 of them fit one Codex code-mode observation (8 MiB of base64).
        assert!(25 * (bytes.len() * 4 / 3 + 64) < 8 * 1024 * 1024);
        assert!(original.is_file(), "the original stays");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The copy of an encrypted file's picture: what a killed process left of
    /// it goes at the next start, and a signed-out account gets none.
    #[test]
    fn an_encrypted_files_copy_lives_and_goes_with_it() {
        let dir = temp_dir("sealed");
        let account = "example.com_u1";
        api::chat_files::admit(&dir, account, || true).unwrap();
        let original = api::chat_files::opening(&dir, account).unwrap().file_dir("s-1", "a-1").unwrap().join("shot.png");
        noisy_png(&original, 2000, 2000);
        let view = write_view_copy(&original).unwrap().expect("a copy");
        let partial = partial_path(&original);
        assert!(!partial.exists());
        std::fs::write(&partial, "half").unwrap();
        api::chat_files::admit(&dir, account, || true).unwrap();
        assert_eq!((partial.exists(), view.exists(), original.exists()), (false, true, true));
        // Signed out while the copy was being made.
        let moved = dir.join("shot.png");
        std::fs::copy(&original, &moved).unwrap();
        api::chat_files::wipe(&dir, account);
        std::fs::create_dir_all(original.parent().unwrap()).unwrap();
        std::fs::copy(&moved, &original).unwrap();
        assert!(write_view_copy(&original).is_err());
        assert!(!view.exists() && !partial.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// #ARC-134: the pictures' memory limit lets a lossless WebP through.
    #[test]
    fn a_big_lossless_webp_gets_a_copy_too() {
        let dir = temp_dir("webp");
        let original = dir.join("big.webp");
        noisy_png(&original, 1170, 2532);
        let picture = image::load_from_memory(&std::fs::read(&original).unwrap()).unwrap();
        picture.save_with_format(&original, image::ImageFormat::WebP).unwrap();
        assert!(write_view_copy(&original).unwrap().is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_small_image_gets_no_copy() {
        let dir = temp_dir("small");
        let original = dir.join("small.png");
        image::RgbaImage::from_pixel(64, 64, image::Rgba([1, 2, 3, 255]))
            .save_with_format(&original, image::ImageFormat::Png)
            .unwrap();
        assert_eq!(write_view_copy(&original).unwrap(), None);
        assert_eq!(existing_view(&original), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_wrapped_hook_returns_the_original_and_leaves_files_alone() {
        let dir = temp_dir("hook");
        let image = dir.join("img.png");
        noisy_png(&image, 2000, 2000);
        let file = dir.join("notes.png");
        noisy_png(&file, 2000, 2000);
        let (image_path, file_path) = (image.clone(), file.clone());
        let inner: AttachmentHook = Arc::new(move |_id, name| {
            Ok(if name.is_some() { file_path.clone() } else { image_path.clone() })
        });
        let hook = with_view_copies(inner);
        assert_eq!(hook("a", None).unwrap(), image);
        assert_eq!(existing_view(&image), Some(dir.join("img.view.jpg")));
        assert_eq!(hook("b", Some("notes.png")).unwrap(), file);
        assert_eq!(existing_view(&file), None, "a file line is used as sent");
        let _ = std::fs::remove_dir_all(dir);
    }
}
