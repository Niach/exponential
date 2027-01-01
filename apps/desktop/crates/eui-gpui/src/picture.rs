//! How large a picture may be before gpui gets it (#ARC-134): gpui decodes
//! whatever it is given, and a GIF with all of its frames. The size is read
//! with the decoder gpui uses itself, so both read the same one.

use std::io::Cursor;

use gpui::ImageFormat;
use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder as _, ImageDecoder as _, ImageReader, Limits};

/// What gpui gets of `bytes`, if it may take `max_pixels` (width × height,
/// times the frames of a GIF; each takes four bytes): all of them, or the
/// first frame of a GIF that is too much or broken further on. `None` = it
/// can't be shown.
///
/// Decodes a GIF once from start to end: never on the main thread.
pub fn for_gpui(format: ImageFormat, bytes: Vec<u8>, max_pixels: u64) -> Option<Vec<u8>> {
    let format = match format {
        ImageFormat::Gif => {
            if gif_frames(&bytes, max_pixels).is_some() {
                return Some(bytes);
            }
            let first = first_frame(bytes)?;
            return (gif_frames(&first, max_pixels) == Some(1)).then_some(first);
        }
        ImageFormat::Svg => {
            let (width, height) = svg_size(&bytes)?;
            return (u64::from(width) * u64::from(height) <= max_pixels).then_some(bytes);
        }
        ImageFormat::Png => image::ImageFormat::Png,
        ImageFormat::Jpeg => image::ImageFormat::Jpeg,
        ImageFormat::Webp => image::ImageFormat::WebP,
        ImageFormat::Bmp => image::ImageFormat::Bmp,
        ImageFormat::Tiff => image::ImageFormat::Tiff,
        ImageFormat::Ico => image::ImageFormat::Ico,
        ImageFormat::Pnm => image::ImageFormat::Pnm,
    };
    let (width, height) = ImageReader::with_format(Cursor::new(&bytes), format).into_dimensions().ok()?;
    (u64::from(width) * u64::from(height) <= max_pixels).then_some(bytes)
}

/// The frames of a GIF that decodes without an error and fits.
fn gif_frames(gif: &[u8], max_pixels: u64) -> Option<u64> {
    let mut decoder = GifDecoder::new(Cursor::new(gif)).ok()?;
    let (width, height) = decoder.dimensions();
    let one = u64::from(width) * u64::from(height);
    if one > max_pixels {
        return None;
    }
    // A frame may be larger than the GIF itself. The decoder holds three
    // pictures at most: the one before, the frame and the two together.
    let mut limits = Limits::no_limits();
    limits.max_alloc = Some(max_pixels.saturating_mul(3 * 4));
    decoder.set_limits(limits).ok()?;
    let mut frames = 0;
    for frame in decoder.into_frames() {
        frame.ok()?;
        frames += 1;
        if one * frames > max_pixels {
            return None;
        }
    }
    (frames > 0).then_some(frames)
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

/// The size gpui paints an SVG at: twice its own. `None` = no SVG.
pub fn svg_size(svg: &[u8]) -> Option<(u32, u32)> {
    let size = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?.size();
    let painted = |side: f32| (side * gpui::SMOOTH_SVG_SCALE_FACTOR).ceil() as u32;
    Some((painted(size.width()), painted(size.height())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Image, SvgRenderer};
    use image::codecs::gif::GifEncoder;
    use image::{DynamicImage, Frame, Rgba, RgbaImage};
    use std::sync::Arc;

    /// Four frames of 20 × 20.
    const ONE: u64 = 20 * 20;

    fn gif(frames: u8) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = GifEncoder::new(&mut out);
        for i in 0..frames {
            encoder.encode_frame(Frame::new(RgbaImage::from_pixel(20, 20, Rgba([i * 50, 0, 0, 255])))).unwrap();
        }
        drop(encoder);
        out
    }

    /// What gpui makes of it: how many frames, and the first one.
    fn shown(gif: Vec<u8>) -> (usize, Vec<u8>) {
        let image = Image::from_bytes(ImageFormat::Gif, gif).to_image_data(SvgRenderer::new(Arc::new(()))).unwrap();
        (image.frame_count(), image.as_bytes(0).unwrap().to_vec())
    }

    #[test]
    fn a_picture_within_the_limit_stays_and_a_larger_one_is_refused() {
        for (format, as_image) in [
            (ImageFormat::Png, image::ImageFormat::Png),
            (ImageFormat::Jpeg, image::ImageFormat::Jpeg),
            (ImageFormat::Webp, image::ImageFormat::WebP),
            (ImageFormat::Bmp, image::ImageFormat::Bmp),
            (ImageFormat::Tiff, image::ImageFormat::Tiff),
            (ImageFormat::Ico, image::ImageFormat::Ico),
            (ImageFormat::Pnm, image::ImageFormat::Pnm),
        ] {
            let mut out = Cursor::new(Vec::new());
            let picture = DynamicImage::ImageRgba8(RgbaImage::from_pixel(40, 30, Rgba([9, 9, 9, 255])));
            let picture = if matches!(format, ImageFormat::Jpeg | ImageFormat::Pnm) { picture.to_rgb8().into() } else { picture };
            picture.write_to(&mut out, as_image).unwrap();
            let bytes = out.into_inner();
            assert_eq!(for_gpui(format, bytes.clone(), 1200), Some(bytes.clone()), "{format:?}");
            assert_eq!(for_gpui(format, bytes, 1199), None, "{format:?}");
            assert_eq!(for_gpui(format, b"no picture".to_vec(), 1200), None, "{format:?}");
        }
    }

    #[test]
    fn an_svg_counts_as_it_is_painted() {
        let svg = br#"<!-- <svg width="1" height="1"> --><svg xmlns="http://www.w3.org/2000/svg" width="40" height="30"/>"#.to_vec();
        assert!(for_gpui(ImageFormat::Svg, svg.clone(), 4 * 1200).is_some());
        assert!(for_gpui(ImageFormat::Svg, svg, 4 * 1200 - 1).is_none());
        assert!(for_gpui(ImageFormat::Svg, b"<?xml version='1.0'?><note/>".to_vec(), 1200).is_none());
    }

    #[test]
    fn a_long_gif_shows_its_first_frame() {
        let all = gif(4);
        assert_eq!(for_gpui(ImageFormat::Gif, all.clone(), 4 * ONE), Some(all.clone()));
        let (frames, first) = shown(all.clone());
        assert_eq!(frames, 4);
        let cut = for_gpui(ImageFormat::Gif, all.clone(), 4 * ONE - 1).unwrap();
        assert_eq!(shown(cut), (1, first));
        assert_eq!(for_gpui(ImageFormat::Gif, all.clone(), ONE - 1), None);
        // Cut off before its first frame ends.
        assert_eq!(for_gpui(ImageFormat::Gif, all[..40].to_vec(), 4 * ONE), None);
    }

    #[test]
    fn a_gif_with_an_unknown_end_shows_its_first_frame() {
        let whole = gif(4);
        let mut odd = whole.clone();
        *odd.last_mut().unwrap() = 0x42;
        let cut = for_gpui(ImageFormat::Gif, odd, 4 * ONE).unwrap();
        assert_eq!(shown(cut), (1, shown(whole).1));
    }

    #[test]
    fn a_frame_larger_than_its_gif_counts_too() {
        let mut small = gif(1);
        small[6..10].copy_from_slice(&[1, 0, 1, 0]);
        assert!(for_gpui(ImageFormat::Gif, small.clone(), ONE).is_some());
        assert_eq!(for_gpui(ImageFormat::Gif, small, 100), None);
    }
}
