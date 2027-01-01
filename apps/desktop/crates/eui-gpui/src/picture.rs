//! How large a picture may be before gpui gets it (#ARC-134): gpui decodes
//! whatever it is given, and a GIF with all of its frames. The size is read
//! with the decoder gpui uses itself, so both read the same one.

use std::io::Cursor;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use gpui::ImageFormat;
use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder as _, ImageDecoder as _, ImageReader, Limits};
use usvg::{ImageHrefResolver, ImageKind, Options, Tree};

/// How deep SVGs may be nested: each takes a canvas of the outermost one's
/// size while it is painted.
const MAX_NESTED: usize = 4;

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
            let (width, height) = svg_size(&bytes, max_pixels)?;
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
    (pixels(format, &bytes)? <= max_pixels).then_some(bytes)
}

/// Width × height, from the header.
fn pixels(format: image::ImageFormat, bytes: &[u8]) -> Option<u64> {
    let (width, height) = ImageReader::with_format(Cursor::new(bytes), format).into_dimensions().ok()?;
    Some(u64::from(width) * u64::from(height))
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

/// The size gpui paints an SVG at: twice its own. `None` = no SVG, or one
/// gpui must not get: it names a file or an address, is compressed, or the
/// pictures inside it take more than `max_pixels` together.
pub fn svg_size(svg: &[u8], max_pixels: u64) -> Option<(u32, u32)> {
    if compressed(svg) {
        return None;
    }
    let inside = Inside { max_pixels, pixels: AtomicU64::new(0), depth: AtomicUsize::new(0), refused: AtomicBool::new(false) };
    let options = Options {
        image_href_resolver: ImageHrefResolver {
            resolve_data: Box::new(|mime, data, options| inside.picture(mime, data, options).unwrap_or_else(|Refused| inside.refuse())),
            resolve_string: Box::new(|_, _| inside.refuse()),
        },
        ..Options::default()
    };
    let size = Tree::from_data(svg, &options).ok()?.size();
    if inside.refused.load(Ordering::Relaxed) {
        return None;
    }
    let painted = |side: f32| (side * gpui::SMOOTH_SVG_SCALE_FACTOR).ceil() as u32;
    Some((painted(size.width()), painted(size.height())))
}

fn compressed(svg: &[u8]) -> bool {
    svg.starts_with(&[0x1f, 0x8b])
}

struct Refused;

/// The pictures inside an SVG, while it is parsed.
struct Inside {
    max_pixels: u64,
    pixels: AtomicU64,
    depth: AtomicUsize,
    refused: AtomicBool,
}

impl Inside {
    fn refuse(&self) -> Option<ImageKind> {
        self.refused.store(true, Ordering::Relaxed);
        None
    }

    /// What usvg itself makes of it (`None` = it paints nothing), within the
    /// limits.
    fn picture(&self, mime: &str, data: Arc<Vec<u8>>, options: &Options) -> Result<Option<ImageKind>, Refused> {
        use image::ImageFormat as F;
        if self.refused.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let format = match mime {
            "image/jpg" | "image/jpeg" => Some(F::Jpeg),
            "image/png" => Some(F::Png),
            "image/gif" => Some(F::Gif),
            "image/webp" => Some(F::WebP),
            "image/svg+xml" => None,
            "text/plain" => image::guess_format(&data).ok().filter(|f| matches!(f, F::Jpeg | F::Png | F::Gif | F::WebP)),
            _ => return Ok(None),
        };
        let Some(format) = format else { return self.nested(&data, options) };
        let pixels = if format == F::Gif { first_frame_pixels(&data, self.max_pixels) } else { pixels(format, &data) }.ok_or(Refused)?;
        let before = self.pixels.fetch_add(pixels.min(u64::from(u32::MAX)), Ordering::Relaxed);
        if before.saturating_add(pixels) > self.max_pixels {
            return Err(Refused);
        }
        Ok(Some(match format {
            F::Jpeg => ImageKind::JPEG(data),
            F::Png => ImageKind::PNG(data),
            F::Gif => ImageKind::GIF(data),
            _ => ImageKind::WEBP(data),
        }))
    }

    /// An SVG in the SVG: the same options, so the same limits. Files it
    /// names are left out by usvg, here and when gpui parses it.
    fn nested(&self, svg: &[u8], options: &Options) -> Result<Option<ImageKind>, Refused> {
        if compressed(svg) || self.depth.load(Ordering::Relaxed) == MAX_NESTED {
            return Err(Refused);
        }
        self.depth.fetch_add(1, Ordering::Relaxed);
        let tree = Tree::from_data_nested(svg, options);
        self.depth.fetch_sub(1, Ordering::Relaxed);
        Ok(tree.ok().map(ImageKind::SVG))
    }
}

/// The size of a GIF of which only the first frame is painted. A frame
/// larger than the GIF itself is refused: the decoder holds the picture
/// before, the frame and the two together.
fn first_frame_pixels(gif: &[u8], max_pixels: u64) -> Option<u64> {
    let mut decoder = GifDecoder::new(Cursor::new(gif)).ok()?;
    let (width, height) = decoder.dimensions();
    let pixels = u64::from(width) * u64::from(height);
    if pixels > max_pixels {
        return None;
    }
    let mut limits = Limits::no_limits();
    limits.max_alloc = Some(pixels * 3 * 4);
    decoder.set_limits(limits).ok()?;
    decoder.into_frames().next()?.ok()?;
    Some(pixels)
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

    /// A small SVG (20 × 20 as painted) with `hrefs` as its pictures.
    fn with(hrefs: &[String]) -> Vec<u8> {
        let images: String = hrefs.iter().map(|href| format!(r#"<image width="5" height="5" href="{href}"/>"#)).collect();
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">{images}</svg>"#).into_bytes()
    }

    fn data(mime: &str, bytes: &[u8]) -> String {
        format!("data:{mime};base64,{}", crate::paint::natives::base64_encode(bytes))
    }

    fn encoded(format: image::ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(image::RgbImage::new(40, 30)).write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn pictures_inside_an_svg_count_together() {
        use image::ImageFormat as F;
        for (mime, format) in [("image/png", F::Png), ("image/jpeg", F::Jpeg), ("image/webp", F::WebP), ("image/gif", F::Gif), ("text/plain", F::Png)] {
            let href = data(mime, &encoded(format));
            for (inside, name) in [(with(&[href.clone()]), "inside"), (with(&[data("image/svg+xml", &with(&[href.clone()]))]), "nested")] {
                assert_eq!(svg_size(&inside, 1200), Some((20, 20)), "{mime} {name}");
                assert_eq!(svg_size(&inside, 1199), None, "{mime} {name}");
            }
            let two = with(&[href.clone(), data("image/svg+xml", &with(&[href]))]);
            assert!(svg_size(&two, 2400).is_some() && svg_size(&two, 2399).is_none(), "{mime}");
        }
        // Its frame is larger than the GIF itself.
        let mut odd = encoded(F::Gif);
        odd[6..10].copy_from_slice(&[1, 0, 1, 0]);
        assert_eq!(svg_size(&with(&[data("image/gif", &odd)]), 1200), None);
        assert_eq!(svg_size(&with(&[data("image/png", b"no picture")]), 1200), None);
    }

    #[test]
    fn an_svg_opens_no_file_and_no_address() {
        let file = std::env::temp_dir().join(format!("eui-picture-{}.png", std::process::id()));
        std::fs::write(&file, encoded(image::ImageFormat::Png)).unwrap();
        let path = file.to_str().unwrap().to_string();
        let filter = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><filter id="f"><feImage href="{path}"/></filter><rect width="9" height="9" filter="url(#f)"/></svg>"##);
        for svg in [with(&[path.clone()]), with(&[format!("file://{path}")]), with(&["https://example.com/a.png".into()]), filter.into_bytes()] {
            assert_eq!(svg_size(&svg, 5000), None, "{}", String::from_utf8_lossy(&svg));
        }
        // usvg leaves a file out that a nested one names: nothing is painted.
        let nested = with(&[data("image/svg+xml", &with(&[path]))]);
        let painted = Image::from_bytes(ImageFormat::Svg, for_gpui(ImageFormat::Svg, nested, 5000).unwrap());
        let painted = painted.to_image_data(SvgRenderer::new(Arc::new(()))).unwrap();
        assert!(painted.as_bytes(0).unwrap().iter().all(|b| *b == 0));
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_compressed_or_deeply_nested_svg_is_refused() {
        let zipped = [0x1f, 0x8b, 8, 0];
        assert_eq!(svg_size(&zipped, 5000), None);
        assert_eq!(svg_size(&with(&[data("image/svg+xml", &zipped)]), 5000), None);
        let mut svg = with(&[]);
        for _ in 0..MAX_NESTED {
            svg = with(&[data("image/svg+xml", &svg)]);
            assert_eq!(svg_size(&svg, 5000), Some((20, 20)));
        }
        assert_eq!(svg_size(&with(&[data("image/svg+xml", &svg)]), 5000), None);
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
