//! One picture made ready for the ARC (amendments 34, #ARC-134): whatever
//! came in as PNG, JPEG or WebP goes out as a baseline JPEG of exactly the
//! size it is painted at, small and without metadata.
//!
//! The bytes are not trusted: the format is told by the content, the
//! dimensions are checked before memory is taken for them, and only one
//! picture is decoded at a time.

use std::io::Cursor;
use std::sync::Mutex;

use arc_proto::sealed::MAX_PIC;
use image::codecs::{jpeg, png, webp};
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, RgbImage};
use sha2::{Digest, Sha256};

use crate::memory;

/// The largest file taken.
pub const MAX_FILE: usize = 10 * 1024 * 1024;
/// The most pixels of one.
pub const MAX_PIXELS: u64 = 40_000_000;
/// The most memory its pixels may take.
const MAX_DECODED: u64 = 4 * MAX_PIXELS;

/// What a host takes ([`crate::Loader::limits`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The largest file, in bytes.
    pub file: usize,
    /// The most pixels of one picture.
    pub pixels: u64,
    /// The most memory its pixels may take once it is decoded.
    pub decoded: u64,
    /// The most memory all of it may take ([`crate::memory`]), told from the
    /// header before anything is decoded. `None` = not looked at.
    pub memory: Option<u64>,
}

impl Limits {
    pub const COMPUTER: Limits = Limits {
        file: MAX_FILE,
        pixels: MAX_PIXELS,
        decoded: MAX_DECODED,
        memory: None,
    };
    /// 12 megapixels at four bytes each, and room to work on them.
    pub const PHONE: Limits = Limits {
        file: 5 * 1024 * 1024,
        pixels: 12_000_000,
        decoded: 48_000_000,
        memory: Some(88_000_000),
    };
}
/// What a prepared file should have at most ([`MAX_PIC`] is the limit).
const AIM: usize = 25 * 1024;
/// The JPEG qualities tried until the file is small enough: these for
/// [`AIM`], then the coarse ones only for the limit.
const FINE: [u8; 6] = [84, 76, 68, 60, 52, 44];
const COARSE: [u8; 5] = [36, 28, 20, 12, 5];

/// A picture ready to be fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    /// The file: baseline, 8 bit, 3 components.
    pub jpeg: Vec<u8>,
    /// The first 4 bytes of its SHA-256, big endian: what the screen and the
    /// ARC call it.
    pub pic: u32,
}

/// It is no picture we take. On purpose without a reason: what a file or an
/// address holds is nobody's business but its owner's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoPicture;

impl std::fmt::Display for NoPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the picture can't be shown")
    }
}

impl std::error::Error for NoPicture {}

/// `bytes` upright, cropped to fill `w` x `h`, over `background` where it is
/// transparent.
pub fn prepare(bytes: &[u8], w: u32, h: u32, background: [u8; 3]) -> Result<Prepared, NoPicture> {
    prepare_within(&Limits::COMPUTER, bytes, w, h, background)
}

/// [`prepare`] with a host's own limits.
pub fn prepare_within(limits: &Limits, bytes: &[u8], w: u32, h: u32, background: [u8; 3]) -> Result<Prepared, NoPicture> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    // A decoder that panics on a crafted file must not take its thread along.
    std::panic::catch_unwind(|| fit(limits, bytes, w, h, background)).unwrap_or(Err(NoPicture))
}

fn fit(limits: &Limits, bytes: &[u8], w: u32, h: u32, background: [u8; 3]) -> Result<Prepared, NoPicture> {
    let edge = 1..=eui_micro::picture::MAX_EDGE as u32;
    if bytes.len() > limits.file || !edge.contains(&w) || !edge.contains(&h) {
        return Err(NoPicture);
    }
    let (picture, orientation) = decode(limits, bytes)?;
    let picture = flat(picture, background);
    // Cropped and scaled as it lies in the file, then turned: that way only
    // the small one exists twice.
    let turned = matches!(
        orientation,
        Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH
    );
    let (tw, th) = if turned { (h, w) } else { (w, h) };
    let (x, y, cw, ch) = cover(picture.dimensions(), (tw, th));
    let part = image::imageops::crop_imm(&picture, x, y, cw, ch);
    let small = image::imageops::resize(&*part, tw, th, FilterType::CatmullRom);
    drop(picture);
    let mut small = DynamicImage::ImageRgb8(small);
    small.apply_orientation(orientation);
    let jpeg = pack(&small.into_rgb8())?;
    let hash = Sha256::digest(&jpeg);
    Ok(Prepared {
        pic: u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]),
        jpeg,
    })
}

fn decode(ours: &Limits, bytes: &[u8]) -> Result<(DynamicImage, Orientation), NoPicture> {
    let mut limits = image::Limits::no_limits();
    limits.max_alloc = Some(ours.memory.map_or(ours.decoded, |_| memory::EXTRA));
    let input = Cursor::new(bytes);
    let format = image::guess_format(bytes).map_err(|_| NoPicture)?;
    match format {
        ImageFormat::Png => read(ours, bytes, format, png::PngDecoder::with_limits(input, limits.clone()), limits),
        ImageFormat::Jpeg => read(ours, bytes, format, jpeg::JpegDecoder::new(input), limits),
        ImageFormat::WebP => read(ours, bytes, format, webp::WebPDecoder::new(input), limits),
        _ => Err(NoPicture),
    }
}

fn read<D: ImageDecoder>(
    ours: &Limits,
    bytes: &[u8],
    format: ImageFormat,
    decoder: image::ImageResult<D>,
    limits: image::Limits,
) -> Result<(DynamicImage, Orientation), NoPicture> {
    let mut decoder = decoder.map_err(|_| NoPicture)?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > ours.pixels || decoder.total_bytes() > ours.decoded {
        return Err(NoPicture);
    }
    if let Some(most) = ours.memory {
        if memory::needs(bytes, format, (w, h), decoder.color_type()).is_none_or(|needs| needs > most) {
            return Err(NoPicture);
        }
    }
    decoder.set_limits(limits).map_err(|_| NoPicture)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let picture = DynamicImage::from_decoder(decoder).map_err(|_| NoPicture)?;
    Ok((picture, orientation))
}

/// Without transparency.
fn flat(picture: DynamicImage, background: [u8; 3]) -> RgbImage {
    if !picture.color().has_alpha() {
        return picture.into_rgb8();
    }
    let rgba = picture.into_rgba8();
    let (w, h) = rgba.dimensions();
    let mut raw = rgba.into_raw();
    // In place: three bytes of every four, moved to the front.
    for i in 0..raw.len() / 4 {
        let a = u32::from(raw[i * 4 + 3]);
        for (k, back) in background.into_iter().enumerate() {
            let c = u32::from(raw[i * 4 + k]);
            raw[i * 3 + k] = ((c * a + u32::from(back) * (255 - a) + 127) / 255) as u8;
        }
    }
    raw.truncate(raw.len() / 4 * 3);
    RgbImage::from_raw(w, h, raw).expect("three bytes a pixel")
}

/// The largest centred part of `from` with the shape of `to`: `(x, y, w, h)`.
fn cover(from: (u32, u32), to: (u32, u32)) -> (u32, u32, u32, u32) {
    let ((fw, fh), (tw, th)) = ((u64::from(from.0), u64::from(from.1)), (u64::from(to.0), u64::from(to.1)));
    let (w, h) = if fw * th > fh * tw {
        ((fh * tw / th).max(1), fh)
    } else {
        (fw, (fw * th / tw).clamp(1, fh))
    };
    (((fw - w) / 2) as u32, ((fh - h) / 2) as u32, w as u32, h as u32)
}

fn pack(picture: &RgbImage) -> Result<Vec<u8>, NoPicture> {
    let at = |quality: u8| {
        let mut out = Vec::new();
        // An RGB picture always gets 3 components, 4:4:4.
        jpeg::JpegEncoder::new_with_quality(&mut out, quality)
            .encode_image(picture)
            .map(|()| out)
            .map_err(|_| NoPicture)
    };
    let mut last = Vec::new();
    for quality in FINE {
        last = at(quality)?;
        if last.len() <= AIM {
            return Ok(last);
        }
    }
    for quality in COARSE {
        if last.len() <= MAX_PIC {
            return Ok(last);
        }
        last = at(quality)?;
    }
    if last.len() <= MAX_PIC {
        return Ok(last);
    }
    Err(NoPicture)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use image::{Rgb, Rgba, RgbaImage};

    pub(crate) fn file(picture: impl Into<DynamicImage>, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        picture.into().write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    /// Left red, right blue, the top row of tiles brighter.
    fn halves(w: u32, h: u32) -> RgbImage {
        RgbImage::from_fn(w, h, |x, _| if x < w / 2 { Rgb([220, 20, 20]) } else { Rgb([20, 20, 220]) })
    }

    /// Every pixel different: nothing a JPEG could make small.
    fn noise(w: u32, h: u32) -> RgbImage {
        let mut seed = 1u32;
        RgbImage::from_fn(w, h, |_, _| {
            Rgb([0; 3].map(|_: u8| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            }))
        })
    }

    fn shown(p: &Prepared) -> RgbImage {
        image::load_from_memory_with_format(&p.jpeg, ImageFormat::Jpeg).unwrap().into_rgb8()
    }

    fn near(a: Rgb<u8>, b: [u8; 3]) -> bool {
        a.0.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 24)
    }

    /// What the ARC reads: `(SOF marker, bits, h, w, [(sampling)…], markers)`.
    fn header(jpeg: &[u8]) -> (u8, u8, u16, u16, Vec<u8>, Vec<u8>) {
        assert_eq!(jpeg[..2], [0xff, 0xd8]);
        let (mut at, mut markers, mut sof) = (2, Vec::new(), None);
        loop {
            assert_eq!(jpeg[at], 0xff);
            let (marker, len) = (jpeg[at + 1], u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]) as usize);
            let body = &jpeg[at + 4..at + 2 + len];
            markers.push(marker);
            if (0xc0..=0xcf).contains(&marker) && marker != 0xc4 {
                let parts = body[6..].chunks(3).map(|c| c[1]).collect::<Vec<_>>();
                sof = Some((marker, body[0], u16::from_be_bytes([body[1], body[2]]), u16::from_be_bytes([body[3], body[4]]), parts));
            }
            if marker == 0xda {
                let (m, bits, h, w, parts) = sof.expect("a frame header");
                return (m, bits, h, w, parts, markers);
            }
            at += 2 + len;
        }
    }

    #[test]
    fn every_format_comes_out_as_the_jpeg_the_arc_reads() {
        for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
            for (w, h) in [(328, 328), (466, 466), (77, 301), (1, 1), (466, 3)] {
                let p = prepare(&file(halves(500, 320), format), w, h, [0; 3]).unwrap();
                let (sof, bits, jh, jw, sampling, markers) = header(&p.jpeg);
                assert_eq!((sof, bits, u32::from(jw), u32::from(jh)), (0xc0, 8, w, h), "{format:?}");
                assert!(sampling == [0x11; 3] || sampling == [0x22, 0x11, 0x11], "{sampling:?}");
                // JFIF, tables, frame, scan: no Exif, profile or comment.
                assert!(markers.iter().all(|m| [0xe0, 0xdb, 0xc0, 0xc4, 0xda].contains(m)), "{markers:x?}");
                assert!(p.jpeg.len() <= AIM);
                assert_eq!(p.pic.to_be_bytes(), Sha256::digest(&p.jpeg)[..4]);
            }
        }
        // Grey in, still three components out.
        let grey = image::GrayImage::from_pixel(40, 40, image::Luma([99]));
        assert_eq!(header(&prepare(&file(grey, ImageFormat::Png), 20, 20, [0; 3]).unwrap().jpeg).4.len(), 3);
    }

    #[test]
    fn it_is_cropped_to_fill_from_the_middle() {
        // Twice as wide as high: the outer quarters go.
        let mut wide = halves(400, 200);
        for (x, _, p) in wide.enumerate_pixels_mut() {
            if !(100..300).contains(&x) {
                *p = Rgb([20, 220, 20]);
            }
        }
        let out = shown(&prepare(&file(wide, ImageFormat::Png), 100, 100, [0; 3]).unwrap());
        assert!(near(*out.get_pixel(5, 50), [220, 20, 20]) && near(*out.get_pixel(95, 50), [20, 20, 220]));
        assert_eq!(cover((400, 200), (100, 100)), (100, 0, 200, 200));
        assert_eq!(cover((200, 400), (100, 100)), (0, 100, 200, 200));
        assert_eq!(cover((1, 40_000), (466, 1)), (0, 19_999, 1, 1));
        assert_eq!(cover((3, 3), (466, 466)), (0, 0, 3, 3));
    }

    #[test]
    fn transparent_parts_show_the_background() {
        let mut clear = RgbaImage::from_pixel(60, 60, Rgba([255, 255, 255, 0]));
        for (x, _, p) in clear.enumerate_pixels_mut() {
            if x >= 30 {
                *p = Rgba([200, 100, 50, 255]);
            }
        }
        for format in [ImageFormat::Png, ImageFormat::WebP] {
            let out = shown(&prepare(&file(clear.clone(), format), 60, 60, [10, 60, 20]).unwrap());
            assert!(near(*out.get_pixel(8, 30), [10, 60, 20]), "{:?}", out.get_pixel(8, 30));
            assert!(near(*out.get_pixel(50, 30), [200, 100, 50]));
        }
    }

    /// A phone's photo: stored lying, with "turn me" in its Exif.
    #[test]
    fn it_comes_out_upright_and_without_its_exif() {
        let exif = |orientation: u8| {
            let mut tiff = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
            tiff.extend([orientation, 0, 0, 0, 0, 0, 0]);
            let mut app1 = vec![0xff, 0xe1];
            app1.extend(((tiff.len() + 2) as u16).to_be_bytes());
            app1.extend(tiff);
            app1
        };
        let plain = file(halves(120, 80), ImageFormat::Jpeg);
        let with = |orientation: u8| [&plain[..2], &exif(orientation), &plain[2..]].concat();
        // 6 = a quarter turn clockwise: the left half is on top.
        let p = prepare(&with(6), 80, 120, [0; 3]).unwrap();
        let out = shown(&p);
        assert!(near(*out.get_pixel(40, 10), [220, 20, 20]) && near(*out.get_pixel(40, 110), [20, 20, 220]));
        assert!(!p.jpeg.windows(4).any(|b| b == b"Exif"));
        // 3 = upside down.
        let out = shown(&prepare(&with(3), 120, 80, [0; 3]).unwrap());
        assert!(near(*out.get_pixel(10, 40), [20, 20, 220]));
    }

    #[test]
    fn even_noise_fits_the_limit() {
        let p = prepare(&file(noise(466, 466), ImageFormat::Png), 466, 466, [0; 3]).unwrap();
        assert!(p.jpeg.len() <= MAX_PIC, "{} B", p.jpeg.len());
        header(&p.jpeg);
    }

    #[test]
    fn only_pictures_by_their_content() {
        let svg = br#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>"#;
        let gif = b"GIF89a\x01\0\x01\0\0\0\0;";
        let only_a_start = file(halves(8, 8), ImageFormat::Png)[..8].to_vec();
        for bad in [&b""[..], &svg[..], &gif[..], &only_a_start, b"BM000000", b"root:x:0:0:root:/root:/bin/sh\n", &[0xff, 0xd8, 0xff]] {
            assert_eq!(prepare(bad, 10, 10, [0; 3]), Err(NoPicture));
        }
        // A size the ARC has not.
        let good = file(halves(8, 8), ImageFormat::Png);
        for (w, h) in [(0, 5), (5, 0), (467, 5), (5, u32::MAX)] {
            assert_eq!(prepare(&good, w, h, [0; 3]), Err(NoPicture));
        }
    }

    /// Cut off anywhere: an error or what there is of it, never a panic.
    #[test]
    fn a_cut_off_file_is_no_panic() {
        for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
            let whole = file(noise(64, 48), format);
            for at in (0..whole.len()).step_by(whole.len() / 60 + 1) {
                if let Ok(p) = prepare(&whole[..at], 30, 30, [0; 3]) {
                    header(&p.jpeg);
                }
            }
            assert!(prepare(&whole[..20], 30, 30, [0; 3]).is_err());
        }
    }

    /// A few bytes that say they are huge: refused by what they say.
    #[test]
    fn huge_dimensions_take_no_memory() {
        let mut png = file(halves(8, 8), ImageFormat::Png);
        let crc = |b: &[u8]| {
            !b.iter().fold(!0u32, |c, b| (0..8).fold(c ^ u32::from(*b), |c, _| (c >> 1) ^ (0xedb8_8320 & (c & 1).wrapping_neg())))
        };
        for (w, h) in [(60_000u32, 60_000u32), (0x7fff_ffff, 0x7fff_ffff), (40_000_001, 1)] {
            png[16..20].copy_from_slice(&w.to_be_bytes());
            png[20..24].copy_from_slice(&h.to_be_bytes());
            let sum = crc(&png[12..29]);
            png[29..33].copy_from_slice(&sum.to_be_bytes());
            assert_eq!(prepare(&png, 10, 10, [0; 3]), Err(NoPicture));
        }
        let mut jpeg = file(halves(8, 8), ImageFormat::Jpeg);
        let sof = jpeg.windows(2).position(|b| b == [0xff, 0xc0]).unwrap();
        jpeg[sof + 5..sof + 9].copy_from_slice(&[0xff; 4]);
        assert_eq!(prepare(&jpeg, 10, 10, [0; 3]), Err(NoPicture));
        assert_eq!(prepare(&vec![0x89; MAX_FILE + 1], 10, 10, [0; 3]), Err(NoPicture));
    }
}
