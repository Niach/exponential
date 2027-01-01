//! What a picture really takes on a phone, measured: never more than the
//! phone's limit, and what the limit lets through is made ready.
//!
//! One test, as everything in the process is counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use arc_display::prepare::{prepare_within, MAX_FILE};
use arc_display::{Limits, NoPicture};
use image::{DynamicImage, ImageFormat};

struct Counting;

static NOW: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call goes on to the system's allocator as it is.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        MOST.fetch_max(NOW.fetch_add(layout.size(), SeqCst) + layout.size(), SeqCst);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        MOST.fetch_max(NOW.fetch_add(layout.size(), SeqCst) + layout.size(), SeqCst);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        NOW.fetch_sub(layout.size(), SeqCst);
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// Makes `file` ready for the whole screen; what that took, with the file.
fn take(limits: &Limits, file: &[u8]) -> (bool, usize) {
    let before = NOW.load(SeqCst);
    MOST.store(before, SeqCst);
    let got = prepare_within(limits, file, 466, 466, [0; 3]);
    (got.is_ok(), MOST.load(SeqCst) - before + file.len())
}

fn file(picture: DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    picture.write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// A progressive JPEG of one colour: its frame and the first scan.
/// `sampling` = of the first component.
fn progressive(w: u16, h: u16, sampling: u8) -> Vec<u8> {
    let plain = file(DynamicImage::new_rgb8(8, 8), ImageFormat::Jpeg);
    let at = |marker: u8| plain.windows(2).position(|b| b == [0xff, marker]).unwrap();
    let (sof, sos) = (at(0xc0), at(0xda));
    let mut out = plain.clone();
    out[sof + 1] = 0xc2;
    out[sof + 5..sof + 7].copy_from_slice(&h.to_be_bytes());
    out[sof + 7..sof + 9].copy_from_slice(&w.to_be_bytes());
    out[sof + 11] = sampling;
    // The first scan carries only the DC coefficients.
    let end = sos + 2 + usize::from(u16::from_be_bytes([plain[sos + 2], plain[sos + 3]]));
    out[end - 3..end].copy_from_slice(&[0, 0, 0]);
    out
}

/// Bits as a WebP has them, the lowest first.
#[derive(Default)]
struct Bits(Vec<u8>, u32);

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        for i in 0..count {
            if self.1.is_multiple_of(8) {
                self.0.push(0);
            }
            *self.0.last_mut().unwrap() |= (((value >> i) & 1) as u8) << (self.1 % 8);
            self.1 += 1;
        }
    }

    /// A table of one symbol.
    fn single(&mut self, symbol: u32) {
        self.put(0b101, 3);
        self.put(symbol, 8);
    }

    /// The least a full table costs: eleven symbols, 1 to 10 bits long, the
    /// last length twice.
    fn full(&mut self) {
        self.put(0, 1);
        // The code for the lengths, in the format's order 17, 18, 0, 1, 2, 3,
        // 4, 5, 16, 6, 7, 8, 9, 10: 1 to 6 in three bits, 7 to 10 in four.
        self.put(14 - 4, 4);
        for length in [0, 0, 0, 3, 3, 3, 3, 3, 0, 3, 4, 4, 4, 4] {
            self.put(length, 3);
        }
        // Only the first eleven symbols have one.
        self.put(1, 1);
        self.put(1, 3);
        self.put(11 - 2, 4);
        for length in [1u32, 2, 3, 4, 5, 6, 7, 8, 9, 10, 10] {
            let (code, bits) = if length <= 6 { (length - 1, 3) } else { (12 + length - 7, 4) };
            // The highest bit of a code comes first.
            for i in (0..bits).rev() {
                self.put(code >> i, 1);
            }
        }
    }
}

/// A lossless WebP of 16 x 16 pixels with `groups` sets of full tables.
fn tables(groups: u32) -> Vec<u8> {
    let mut b = Bits::default();
    b.put(0x2f, 8);
    b.put(15, 14);
    b.put(15, 14);
    b.put(0, 4);
    // No transform, no colour cache, several sets of tables. How many says a
    // picture of one pixel: the number of the last one.
    b.put(0b100, 3);
    b.put(7, 3);
    b.put(0, 1);
    for symbol in [(groups - 1) & 255, (groups - 1) >> 8, 0, 0, 0] {
        b.single(symbol);
    }
    for _ in 0..groups * 5 {
        b.full();
    }
    for _ in 0..16 * 16 * 4 + 64 {
        b.put(0, 1);
    }
    let mut data = b.0;
    let len = data.len() as u32;
    data.resize(data.len().next_multiple_of(2), 0);
    let mut out = b"RIFF".to_vec();
    out.extend((data.len() as u32 + 12).to_le_bytes());
    out.extend(b"WEBPVP8L");
    out.extend(len.to_le_bytes());
    out.extend(data);
    out
}

#[test]
fn a_phones_limit_holds() {
    let phone = Limits::PHONE;
    let most = phone.memory.unwrap() as usize;
    let (w, h) = (4000, 3000);
    let mut wrong = Vec::new();
    let mut check = |name: &str, file: Vec<u8>, fits: bool| {
        let (ok, took) = take(&phone, &file);
        let line = format!("{name}: {} KB, {} MB, shown: {ok}", file.len() / 1000, took / 1_000_000);
        println!("{line}");
        if ok != fits || took > most {
            wrong.push(line);
        }
    };

    // 12 megapixels, as a phone's camera has.
    for (name, picture, format, fits) in [
        ("PNG", DynamicImage::new_rgb8(w, h), ImageFormat::Png, true),
        ("PNG with transparency", DynamicImage::new_rgba8(w, h), ImageFormat::Png, true),
        ("PNG grey with transparency", DynamicImage::new_luma_a8(w, h), ImageFormat::Png, true),
        ("JPEG", DynamicImage::new_rgb8(w, h), ImageFormat::Jpeg, true),
        ("WebP", DynamicImage::new_rgb8(w, h), ImageFormat::WebP, false),
        ("PNG 16 bit", DynamicImage::new_rgb16(w, h), ImageFormat::Png, false),
        // Half of it.
        ("half a PNG 16 bit", DynamicImage::new_rgb16(w / 2, h), ImageFormat::Png, true),
        ("half a PNG 16 bit with transparency", DynamicImage::new_rgba16(w / 2, h), ImageFormat::Png, true),
        ("half a WebP", DynamicImage::new_rgb8(w / 2, h), ImageFormat::WebP, true),
        ("half a WebP with transparency", DynamicImage::new_rgba8(w / 2, h), ImageFormat::WebP, true),
        // One pixel too many.
        ("PNG too large", DynamicImage::new_luma8(12_000_001, 1), ImageFormat::Png, false),
    ] {
        check(name, file(picture, format), fits);
    }
    check("progressive", progressive(w as u16, h as u16, 0x22), true);
    check("progressive without subsampling", progressive(w as u16, h as u16, 0x11), false);
    check("half a progressive without subsampling", progressive(w as u16 / 2, h as u16, 0x11), true);
    // 3000 x 2000, made with cwebp.
    check("lossy WebP", include_bytes!("pictures/lossy.webp").to_vec(), true);
    check("lossy WebP with transparency", include_bytes!("pictures/lossy-alpha.webp").to_vec(), true);
    check("WebP with tables", tables(200), true);
    check("WebP with many tables", tables(20_000), false);
    assert!(wrong.is_empty(), "{wrong:#?}");

    // That these tables are as bad as they look: nothing stops them here.
    let (_, took) = take(&Limits { memory: None, ..phone }, &tables(20_000));
    println!("the many tables without the limit: {} MB", took / 1_000_000);
    assert!(took > most);

    // The file itself, by its length.
    assert!(phone.file < MAX_FILE);
    assert_eq!(prepare_within(&phone, &vec![0x89; phone.file + 1], 10, 10, [0; 3]), Err(NoPicture));
}
