//! The asset pack: the bitmap fonts and icons a micro painter draws with
//! (`docs/micro-display.md` § Asset pack). The phone measures text with the
//! SAME advances the firmware paints, so a line never wraps differently on
//! the two sides. Baked by `eui-micro assets` (feature `gen`) into
//! packages/exponential-ui/micro/assets.bin (+ assets.json, eui_micro.h).
//!
//! Layout, little-endian, offsets from the start of the pack:
//!
//! ```text
//! header (24 B)  "EUIM" | u16 version | u16 font_count | u16 icon_count |
//!                u8 icon_size_count | u8 0 | u32 asset_id | u32 fonts_off | u32 icons_off
//! icon sizes     icon_size_count × u8 (device px), at 24
//! font (16 B)    u8 size_px | u8 ascent | u8 descent | u8 0 | u16 weight |
//!                u16 glyph_count | u32 glyphs_off | u32 0
//! glyph (16 B)   u32 codepoint | u8 advance | i8 left | i8 top | u8 w | u8 h |
//!                u8 0 | u16 0 | u32 bitmap_off      (sorted by codepoint)
//! icon index     icon_count × icon_size_count × u32 bitmap_off
//! bitmaps        A4 RLE: each byte = (run − 1) << 4 | alpha4, run 1..16,
//!                alpha8 = alpha4 × 17, rows top to bottom, runs cross rows
//! ```
//!
//! `left` = the bitmap's left edge from the pen, `top` = its top edge
//! above the baseline (y up); an empty glyph (space) has `w = h = 0`.
//! `asset_id` = CRC-32 (IEEE) of every byte after the header; a display
//! message names the pack it was laid out against.

use std::sync::OnceLock;

/// The faces baked: (logical size, weight). The theme's text styles snap
/// to the nearest ([`Assets::font_for`]).
pub const FONTS: &[(u8, u16)] = &[(12, 400), (12, 500), (14, 400), (14, 500), (14, 600), (16, 400), (16, 500), (16, 600), (18, 600), (20, 600), (24, 600), (30, 700)];

/// Icon sizes baked, device px (logical 16, 20, 24, 28: Icon sm … xl).
pub const ICON_SIZES: &[u8] = &[32, 40, 48, 56];

/// The character a missing glyph becomes (phone-side, before measuring).
pub const REPLACEMENT: char = '?';

/// The ellipsis a truncated line ends with.
pub const ELLIPSIS: char = '…';

/// Every character baked: printable ASCII, Latin-1, and the typographic
/// punctuation UI copy uses.
pub fn charset() -> Vec<char> {
    let mut out: Vec<char> = (0x20u32..=0x7e).chain(0xa0..=0xff).filter_map(char::from_u32).collect();
    out.extend("–—‘’‚“”„•…‹›€™←↑→↓−✓".chars());
    out.sort_unstable();
    out.dedup();
    out
}

/// The pack every DISPLAY frame names, whatever pack the sender has (#ARC-3
/// amendments 22): the first one the ARC shipped with. Fonts and icon numbers
/// never change after it, new icons only follow at the end, so a frame that
/// names it paints the same on every later pack.
pub const WIRE_ID: u32 = 0x78fb_9321;

/// The icons of that first pack: what a screen that reports no `icons` can draw.
pub const FIRST_ICONS: u16 = 329;

/// What a screen without a newer icon shows in its place (lucide names; both
/// the ARC's phone and arcd send through this, so there is one table). An
/// icon that isn't here falls back to [`NEUTRAL`], never to nothing.
pub const STAND_INS: &[(&str, &str)] = &[
    ("cloud-rain", "droplet"),
    ("snowflake", "cloud"),
    ("cloud-lightning", "zap"),
    ("wind", "cloud"),
    ("cloud-fog", "cloud"),
    ("cloud-sun", "cloud"),
    ("umbrella", "droplet"),
    ("alarm-clock", "clock"),
    ("train-front", "map-pin"),
    ("bus", "map-pin"),
    ("bike", "map-pin"),
    ("utensils", "coffee"),
    ("pill", "heart"),
    ("battery-full", "check"),
    ("battery-low", "triangle-alert"),
    ("corner-up-left", "arrow-left"),
    ("corner-up-right", "arrow-right"),
    ("thumbs-up", "check"),
    ("thumbs-down", "x"),
    ("message-square-text", "message-circle"),
    ("move-up-right", "arrow-up-right"),
    ("pen-line", "pencil"),
    ("pencil-line", "pencil"),
    ("redo-2", "arrow-right"),
];

/// The neutral dot: a first-pack icon, see [`STAND_INS`].
pub const NEUTRAL: &str = "circle-dot";

pub const MAGIC: &[u8; 4] = b"EUIM";
pub const VERSION: u16 = 1;
pub const HEADER: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Glyph {
    pub codepoint: u32,
    pub advance: u8,
    pub left: i8,
    pub top: i8,
    pub w: u8,
    pub h: u8,
    pub bitmap: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Font {
    pub size_px: u8,
    pub weight: u16,
    pub ascent: u8,
    pub descent: u8,
    pub glyphs: Vec<Glyph>,
}

impl Font {
    pub fn glyph(&self, c: char) -> Option<&Glyph> {
        self.glyphs.binary_search_by_key(&(c as u32), |g| g.codepoint).ok().map(|i| &self.glyphs[i])
    }

    /// The pen advance of `c` (a missing glyph: the replacement's).
    pub fn advance(&self, c: char) -> i32 {
        self.glyph(c).or_else(|| self.glyph(REPLACEMENT)).map_or(0, |g| g.advance as i32)
    }
}

/// A parsed pack.
#[derive(Debug, Clone)]
pub struct Assets {
    pub id: u32,
    pub fonts: Vec<Font>,
    pub icon_sizes: Vec<u8>,
    /// Per icon, per size: the bitmap offset.
    pub icons: Vec<Vec<u32>>,
    pub bytes: Vec<u8>,
    /// The manifest's eUI icon name → icon id (assets.json `names`).
    pub names: std::collections::HashMap<String, u16>,
    /// The glyph (lucide name) per icon id (assets.json `icons`).
    pub glyphs: Vec<String>,
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, String> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or_else(|| "truncated pack".into())
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or_else(|| "truncated pack".into())
}

/// CRC-32 (IEEE 802.3, reflected, init and xorout 0xffffffff).
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for b in bytes {
        crc ^= *b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

impl Assets {
    /// Parse a pack and its manifest (`assets.json`; `names` and `icons` are read).
    pub fn parse(bytes: Vec<u8>, manifest: &str) -> Result<Assets, String> {
        if bytes.get(..4) != Some(MAGIC.as_slice()) {
            return Err("not an eUI micro asset pack".into());
        }
        let version = u16_at(&bytes, 4)?;
        if version != VERSION {
            return Err(format!("asset pack version {version} (this reads {VERSION})"));
        }
        let font_count = u16_at(&bytes, 6)? as usize;
        let icon_count = u16_at(&bytes, 8)? as usize;
        let size_count = bytes[10] as usize;
        let id = u32_at(&bytes, 12)?;
        if crc32(&bytes[HEADER..]) != id {
            return Err("asset pack checksum mismatch".into());
        }
        let fonts_off = u32_at(&bytes, 16)? as usize;
        let icons_off = u32_at(&bytes, 20)? as usize;
        let icon_sizes = bytes.get(HEADER..HEADER + size_count).ok_or("truncated pack")?.to_vec();
        let mut fonts = Vec::with_capacity(font_count);
        for f in 0..font_count {
            let at = fonts_off + f * 16;
            let rec = bytes.get(at..at + 16).ok_or("truncated pack")?;
            let count = u16_at(&bytes, at + 6)? as usize;
            let goff = u32_at(&bytes, at + 8)? as usize;
            let mut glyphs = Vec::with_capacity(count);
            for g in 0..count {
                let a = goff + g * 16;
                let r = bytes.get(a..a + 16).ok_or("truncated pack")?;
                glyphs.push(Glyph { codepoint: u32_at(&bytes, a)?, advance: r[4], left: r[5] as i8, top: r[6] as i8, w: r[7], h: r[8], bitmap: u32_at(&bytes, a + 12)? });
            }
            fonts.push(Font { size_px: rec[0], ascent: rec[1], descent: rec[2], weight: u16_at(&bytes, at + 4)?, glyphs });
        }
        let mut icons = Vec::with_capacity(icon_count);
        for i in 0..icon_count {
            icons.push((0..size_count).map(|s| u32_at(&bytes, icons_off + (i * size_count + s) * 4)).collect::<Result<Vec<_>, _>>()?);
        }
        let manifest: serde_json::Value = serde_json::from_str(manifest).map_err(|e| format!("assets.json: {e}"))?;
        let names = manifest
            .get("names")
            .and_then(|n| n.as_object())
            .map(|m| m.iter().filter_map(|(k, v)| v.as_u64().map(|v| (k.clone(), v as u16))).collect())
            .unwrap_or_default();
        let glyphs = manifest
            .get("icons")
            .and_then(|n| n.as_array())
            .map(|a| a.iter().map(|v| v.as_str().unwrap_or_default().to_string()).collect())
            .unwrap_or_default();
        Ok(Assets { id, fonts, icon_sizes, icons, bytes, names, glyphs })
    }

    /// The pack committed in packages/exponential-ui/micro.
    pub fn embedded() -> &'static Assets {
        static PACK: OnceLock<Assets> = OnceLock::new();
        PACK.get_or_init(|| {
            Assets::parse(include_bytes!("../../../../../packages/exponential-ui/micro/assets.bin").to_vec(), include_str!("../../../../../packages/exponential-ui/micro/assets.json"))
                .expect("packages/exponential-ui/micro/assets.bin: run `eui-micro assets`")
        })
    }

    /// The face for a text style: the nearest size (logical), then the
    /// nearest weight.
    pub fn font_for(&self, size: f32, weight: u16) -> u8 {
        let mut best = (f32::MAX, u16::MAX, 0usize);
        for (i, f) in self.fonts.iter().enumerate() {
            let ds = (f.size_px as f32 / crate::display::SCALE - size).abs();
            let dw = (f.weight as i32 - weight as i32).unsigned_abs() as u16;
            if ds < best.0 - 0.01 || ((ds - best.0).abs() <= 0.01 && dw < best.1) {
                best = (ds, dw, i);
            }
        }
        best.2 as u8
    }

    pub fn font(&self, id: u8) -> &Font {
        &self.fonts[id as usize]
    }

    /// The icon id for an eUI icon name.
    pub fn icon_id(&self, name: &str) -> Option<u16> {
        self.names.get(name).copied()
    }

    /// The icon id for an eUI icon name on a screen that has the pack's first
    /// `icons` icons: the icon itself, else its stand-in ([`STAND_INS`]).
    pub fn icon_for(&self, name: &str, icons: u16) -> Option<u16> {
        let id = self.icon_id(name)?;
        if id < icons {
            return Some(id);
        }
        let glyph = self.glyphs.get(id as usize).map(String::as_str).unwrap_or_default();
        let stand_in = STAND_INS.iter().find(|(new, _)| *new == glyph).map_or(NEUTRAL, |(_, old)| *old);
        self.glyphs.iter().position(|g| g == stand_in).map(|i| i as u16)
    }

    /// CRC-32 of everything a frame relies on in the fonts and the first
    /// `icons` icons: metrics and decoded masks, not offsets. It must never
    /// change (#ARC-3 amendments 22).
    pub fn fingerprint(&self, icons: u16) -> u32 {
        let mut out = Vec::new();
        for f in &self.fonts {
            out.extend([f.size_px, f.ascent, f.descent]);
            out.extend(f.weight.to_le_bytes());
            for g in &f.glyphs {
                out.extend(g.codepoint.to_le_bytes());
                out.extend([g.advance, g.left as u8, g.top as u8, g.w, g.h]);
                out.extend(self.mask(g.bitmap, g.w as usize * g.h as usize));
            }
        }
        for icon in 0..icons {
            for size in &self.icon_sizes {
                out.extend(self.icon_mask(icon, *size).unwrap_or_default());
            }
        }
        crc32(&out)
    }

    /// The baked size to draw a `px` icon at: the largest ≤ px, else the smallest.
    pub fn icon_size_for(&self, px: i32) -> u8 {
        self.icon_sizes.iter().copied().filter(|s| *s as i32 <= px).max().or_else(|| self.icon_sizes.iter().copied().min()).unwrap_or(0)
    }

    /// Decode `count` pixels of an A4 RLE bitmap at `offset` into alpha8.
    pub fn mask(&self, offset: u32, count: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(count);
        let mut at = offset as usize;
        while out.len() < count {
            let Some(b) = self.bytes.get(at) else { break };
            at += 1;
            let run = (b >> 4) as usize + 1;
            let a = (b & 0x0f) * 17;
            for _ in 0..run.min(count - out.len()) {
                out.push(a);
            }
        }
        out.resize(count, 0);
        out
    }

    /// An icon's alpha8 mask at a baked size.
    pub fn icon_mask(&self, icon: u16, size: u8) -> Option<Vec<u8>> {
        let s = self.icon_sizes.iter().position(|x| *x == size)?;
        let off = *self.icons.get(icon as usize)?.get(s)?;
        Some(self.mask(off, size as usize * size as usize))
    }
}

/// A4 RLE of alpha8 pixels (the pack's bitmap encoding).
pub fn rle(alpha: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < alpha.len() {
        let a = quantise(alpha[i]);
        let mut run = 1;
        while run < 16 && i + run < alpha.len() && quantise(alpha[i + run]) == a {
            run += 1;
        }
        out.push(((run as u8 - 1) << 4) | a);
        i += run;
    }
    out
}

/// alpha8 → alpha4 (rounded).
pub fn quantise(a: u8) -> u8 {
    ((a as u16 * 15 + 127) / 255) as u8
}
