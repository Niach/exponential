//! How large a picture may be before gpui gets it (#ARC-134): gpui decodes
//! whatever it is given, and a GIF with all of its frames. Told from the
//! header, nothing is decoded here.

use eui_core::host::{image_header, ImageHeader};
use gpui::ImageFormat;

/// Width × height, times the frames of a GIF: room for a photo of 50
/// megapixels; each takes four bytes.
const MAX_PIXELS: u64 = 100_000_000;

/// What gpui gets of `bytes`: all of them, or the first frame of a GIF whose
/// frames are too much together. `None` = it is shown like a picture that
/// can't be loaded.
pub(crate) fn for_gpui(format: ImageFormat, bytes: Vec<u8>) -> Option<Vec<u8>> {
    let (width, height, frames) = match image_header(&bytes) {
        ImageHeader::Size { width, height, frames } => (width, height, frames),
        ImageHeader::Unreadable => return None,
        // Nothing that is fetched: gpui takes it for a PNG and refuses it.
        ImageHeader::Unknown => return Some(bytes),
    };
    // gpui paints an SVG at twice its size.
    let scale = if format == ImageFormat::Svg { 4 } else { 1 };
    let one = u64::from(width).saturating_mul(u64::from(height)).saturating_mul(scale);
    if one > MAX_PIXELS {
        return None;
    }
    // Of any other format gpui takes one frame only.
    if format == ImageFormat::Gif && one.saturating_mul(u64::from(frames)) > MAX_PIXELS {
        return first_frame(bytes);
    }
    Some(bytes)
}

/// The GIF, cut off after its first frame.
fn first_frame(mut gif: Vec<u8>) -> Option<Vec<u8>> {
    let table = |packed: u8| if packed & 0x80 != 0 { 3usize << ((packed & 7) + 1) } else { 0 };
    let mut at = 13 + table(*gif.get(10)?);
    loop {
        let image = match *gif.get(at)? {
            0x2c => true,
            0x21 => false,
            _ => return None,
        };
        // Its header, then blocks of data up to an empty one.
        at += if image { 11 + table(*gif.get(at + 9)?) } else { 2 };
        loop {
            let len = usize::from(*gif.get(at)?);
            at += 1 + len;
            if len == 0 {
                break;
            }
        }
        if image {
            gif.truncate(at);
            gif.push(0x3b);
            return Some(gif);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::{GifDecoder, GifEncoder};
    use image::{AnimationDecoder as _, Frame, Rgba, RgbaImage};

    fn gif(side: u32, frames: u8) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = GifEncoder::new(&mut out);
        for i in 0..frames {
            encoder.encode_frame(Frame::new(RgbaImage::from_pixel(side, side, Rgba([i * 50, 0, 0, 255])))).unwrap();
        }
        drop(encoder);
        out
    }

    fn frames(gif: &[u8]) -> Vec<Frame> {
        GifDecoder::new(std::io::Cursor::new(gif)).unwrap().into_frames().collect_frames().unwrap()
    }

    /// A PNG's header only.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        out.extend(width.to_be_bytes());
        out.extend(height.to_be_bytes());
        out.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
        out
    }

    #[test]
    fn photos_and_screenshots_stay_and_a_huge_picture_is_refused() {
        for (width, height, shown) in [(5120, 2880, true), (8165, 6124, true), (10_000, 10_000, true), (10_001, 10_000, false), (16_384, 16_384, false)] {
            let bytes = png(width, height);
            assert_eq!(for_gpui(ImageFormat::Png, bytes.clone()), shown.then_some(bytes), "{width}×{height}");
        }
        let svg = |side: u32| format!("<svg width=\"{side}\" height=\"{side}\"/>").into_bytes();
        assert!(for_gpui(ImageFormat::Svg, svg(5_000)).is_some());
        assert!(for_gpui(ImageFormat::Svg, svg(5_001)).is_none(), "painted at twice its size");
        assert_eq!(for_gpui(ImageFormat::Jpeg, vec![0xff, 0xd8]), None, "no size");
        assert!(for_gpui(ImageFormat::Png, b"no picture".to_vec()).is_some());
    }

    #[test]
    fn a_long_gif_shows_its_first_frame() {
        let short = gif(20, 4);
        assert_eq!(for_gpui(ImageFormat::Gif, short.clone()), Some(short.clone()));
        assert_eq!(frames(&short).len(), 4);
        // The same with a screen of 6000 × 6000: four are too many.
        let mut long = short.clone();
        for at in [6, 8] {
            long[at..at + 2].copy_from_slice(&6000u16.to_le_bytes());
        }
        let shown = for_gpui(ImageFormat::Gif, long.clone()).unwrap();
        assert!(shown.len() < long.len() && shown.ends_with(&[0, 0x3b]));
        let mut small = shown.clone();
        small[6..10].copy_from_slice(&short[6..10]);
        let (first, all) = (frames(&small), frames(&short));
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].buffer(), all[0].buffer());
        // Cut off before its first frame ends.
        assert_eq!(first_frame(long[..40].to_vec()), None);
    }
}
