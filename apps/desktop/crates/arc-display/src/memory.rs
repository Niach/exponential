//! How much memory one picture takes at most while it is made ready
//! ([`crate::prepare`]), told from its header. A phone has little of it, and
//! the decoders only bound some of what they take.
//!
//! Each number is what the decoder in `Cargo.lock` takes, rounded up;
//! `tests/memory.rs` measures them.

use image::{ColorType, ImageFormat};

/// For small things: rows, tables, a colour profile.
pub(crate) const EXTRA: u64 = 8 * 1024 * 1024;
/// A byte of a lossless WebP can stand for this much: its code tables are
/// unpacked before the first pixel, as many as it says.
const LOSSLESS_TABLES: u64 = 400;

/// At most this many bytes, the file itself included; `None` = it can't be
/// told, or the header makes no sense.
pub(crate) fn needs(file: &[u8], format: ImageFormat, size: (u32, u32), color: ColorType) -> Option<u64> {
    let pixels = u64::from(size.0) * u64::from(size.1);
    let decoded = pixels * u64::from(color.bytes_per_pixel());
    let len = file.len() as u64;
    let decoding = match format {
        // The output only, and rows.
        ImageFormat::Png => Some(0),
        ImageFormat::Jpeg => jpeg(file, size),
        ImageFormat::WebP => webp(file, pixels),
        _ => None,
    }?;
    // `flat` copies everything but 8-bit RGB and RGBA.
    let copied = match color {
        ColorType::Rgb8 | ColorType::Rgba8 => 0,
        c if c.has_alpha() => 4 * pixels,
        _ => 3 * pixels,
    };
    // Scaling takes four floats for every column of the part that is shown
    // and every row of the result; that part has the result's shape.
    let scaled = 16 * eui_micro::picture::MAX_EDGE as u64 * u64::from(size.0.min(size.1));
    // The JPEG decoder reads the file into a copy of its own.
    Some(2 * len + EXTRA + decoded + decoding.max(copied).max(scaled))
}

/// Beside the output: all coefficients if it comes in several scans, else a
/// few rows of blocks.
fn jpeg(file: &[u8], (w, h): (u32, u32)) -> Option<u64> {
    let mut at = 2;
    let mut frame = None;
    loop {
        // Filler before a marker is allowed.
        while file.get(at) == Some(&0xff) && file.get(at + 1) == Some(&0xff) {
            at += 1;
        }
        let &[0xff, marker, hi, lo] = file.get(at..at + 4)? else { return None };
        let body = file.get(at + 4..at + 2 + usize::from(u16::from_be_bytes([hi, lo])))?;
        match marker {
            0xc0..=0xc2 if frame.is_none() => {
                let parts = body.get(6..6 + 3 * usize::from(*body.get(5)?))?;
                let sampling = || parts.chunks_exact(3).map(|c| (u64::from(c[1] >> 4), u64::from(c[1] & 15)));
                let (across, down) = (sampling().map(|s| s.0).max()?, sampling().map(|s| s.1).max()?);
                if across == 0 || down == 0 {
                    return None;
                }
                let blocks: u64 = sampling().map(|(a, d)| a * d).sum();
                // Two bytes for each of a block's 64 coefficients.
                let all = u64::from(w).div_ceil(8 * across) * u64::from(h).div_ceil(8 * down) * blocks * 128;
                // The same for one row, and its samples before and after they
                // are scaled up.
                let row = u64::from(w).div_ceil(8 * across) * blocks * 128 * 8;
                frame = Some((all + row, row, marker == 0xc2, parts.len() / 3));
            }
            0xda => {
                let (all, row, progressive, parts) = frame?;
                // Also collected if the first scan lacks a component.
                let at_once = !progressive && usize::from(*body.first()?) == parts;
                return Some(if at_once { row } else { all });
            }
            // A second frame, or a kind the decoder doesn't take.
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => return None,
            _ => {}
        }
        at += 2 + usize::from(u16::from_be_bytes([hi, lo]));
    }
}

/// Beside the output: planes and temporary pixels, and the lossless parts'
/// tables.
fn webp(file: &[u8], pixels: u64) -> Option<u64> {
    let (mut at, mut lossless, mut bytes) = (12, 0, 0);
    while let Some(head) = file.get(at..at + 8) {
        let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let inside = len.min(file.len()) as u64;
        match &head[..4] {
            b"VP8L" => (bytes, lossless) = (bytes + 4, lossless + inside),
            // The planes, 1.5 a pixel, in whole blocks of 16.
            b"VP8 " => bytes += 2,
            b"ALPH" => (bytes, lossless) = (bytes + 5, lossless + inside),
            // A moving one: only its first frame, on a canvas.
            b"ANMF" => (bytes, lossless) = (bytes.max(15), lossless.max(inside)),
            _ => {}
        }
        at = at.checked_add(8)?.checked_add(len)?.checked_add(len % 2)?;
    }
    Some(bytes * pixels + lossless * LOSSLESS_TABLES)
}
