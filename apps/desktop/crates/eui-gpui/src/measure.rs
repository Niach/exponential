//! The in-process measure (the VAPP-4 verdict): taffy's leaf questions are
//! answered per request through gpui's text system and gpui's line-layout
//! cache absorbs the repeats. `None` wrap = max-content, `Some(0.0)` =
//! min-content. Every answer is the BORDER box of the control: the leaf's
//! `ControlBox` padding/border are added around the shaped content and its
//! fixed/minimum sizes win; text leaves also answer their FIRST BASELINE.
//!
//! Plain text breaks where the web breaks ([`crate::text`]: UAX #14
//! opportunities, hanging spaces) and the painter draws the very lines the
//! measurer counted, so the reserved height is the painted height. Fonts
//! resolve through the host's mapping, the CSS generic names
//! (`ui-monospace`, `system-ui`…) and an availability check (a family the
//! text system cannot load becomes the platform's own sans / mono instead of
//! gpui's last-resort stack), with a glyph fallback chain for CJK and emoji.
//! The measurer's identity hashes the resolved fonts, the font epoch
//! ([`crate::view::SurfaceView::fonts_changed`]) and the theme scale, so a
//! late font registration re-measures everything.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use eui_core::measure::{ControlBox, HeightRequest, Intrinsics, LeafRequest, Measure, TextStyle};
use eui_core::theme::{Mode, ResolvedTheme};
use gpui::{px, App, Font, FontFallbacks, FontFeatures, FontStyle, FontWeight, SharedString, TextRun, TextSystem, Window};
use serde_json::{Map, Value};
use unicode_segmentation::UnicodeSegmentation;

use crate::extension::ExtensionPainter;
use crate::host::HostPlugin;
use crate::symbol_fonts::INTER_SYMBOLS_FAMILY;
use crate::paint::markdown::{self, Inline, MdStyles, MdText, TextSpec};
use crate::paint::parts::{control, default_family, mono_family, part_props, px_prop, spacing};
use crate::text;

/// The base of the identity the core keys its memo on.
const GPUI_MEASURE_BASE: u64 = 0x6770_7569;

/// #PERF-34: the OS a family list is for. Every list names only families
/// that platform can have: looking up a family the system lacks is not free
/// (DirectWrite refreshes its system collection on every miss, on the
/// thread that asks), and Windows 0.14.196 logged SF Mono, Menlo and Monaco
/// failing at launch. Each list keeps the family the platform picked before
/// as its first that loads, so nothing paints differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FontPlatform {
    Mac,
    Windows,
    Linux,
}

impl FontPlatform {
    /// The platform this build runs on (anything else reads as Linux).
    pub(crate) const CURRENT: FontPlatform = if cfg!(target_os = "macos") {
        FontPlatform::Mac
    } else if cfg!(target_os = "windows") {
        FontPlatform::Windows
    } else {
        FontPlatform::Linux
    };

    /// Glyph fallbacks (CJK, emoji, symbols) after a sans family. The
    /// bundled `Inter Symbols` (key symbols, [`crate::symbol_fonts`]) comes
    /// FIRST, right after the theme family, as on every renderer.
    ///
    /// #EDE-65: no COLOUR emoji family on Linux. gpui's cosmic text system
    /// (vendor/gpui-pre-wgpu) shapes every cluster with emoji presentation
    /// in the colour face itself, ahead of any face in this chain; upstream
    /// it dropped a face loaded by family without an `m` glyph, so naming
    /// Noto Color Emoji here once removed it from the font database.
    pub(crate) const fn sans_fallbacks(self) -> &'static [&'static str] {
        match self {
            FontPlatform::Mac => &[INTER_SYMBOLS_FAMILY, ".SystemUIFont", "Noto Sans", "Noto Sans CJK SC", "Noto Sans CJK JP", "PingFang SC", "Hiragino Sans", "Apple Color Emoji", "Noto Color Emoji"],
            // `.SystemUIFont` is gpui's alias, never a DirectWrite family: a
            // fallback list hands names to the system collection as they are.
            FontPlatform::Windows => &[INTER_SYMBOLS_FAMILY, "Noto Sans", "Noto Sans CJK SC", "Noto Sans CJK JP", "Microsoft YaHei", "Segoe UI", "DejaVu Sans", "Noto Color Emoji", "Segoe UI Emoji"],
            FontPlatform::Linux => &[INTER_SYMBOLS_FAMILY, ".SystemUIFont", "Noto Sans", "Noto Sans CJK SC", "Noto Sans CJK JP", "DejaVu Sans"],
        }
    }

    /// Mono families tried, in order, when the theme's mono cannot load.
    pub(crate) const fn mono_candidates(self) -> &'static [&'static str] {
        match self {
            FontPlatform::Mac => &["SF Mono", "Menlo", "Monaco", "JetBrains Mono", "Courier New"],
            FontPlatform::Windows => &["Consolas", "JetBrains Mono", "DejaVu Sans Mono", "Liberation Mono", "Noto Sans Mono", "Courier New"],
            FontPlatform::Linux => &["JetBrains Mono", "DejaVu Sans Mono", "Liberation Mono", "Noto Sans Mono", "Courier New"],
        }
    }

    /// VAPP-162: the serif families `ui-serif` maps to, in order (macOS New
    /// York, then Georgia, Times New Roman; Linux DejaVu / Liberation /
    /// Noto Serif), else the system sans.
    pub(crate) const fn serif_candidates(self) -> &'static [&'static str] {
        match self {
            FontPlatform::Mac => &["New York", "Georgia", "Times New Roman"],
            FontPlatform::Windows => &["Georgia", "Times New Roman", "DejaVu Serif", "Liberation Serif", "Noto Serif"],
            FontPlatform::Linux => &["Georgia", "Times New Roman", "DejaVu Serif", "Liberation Serif", "Noto Serif"],
        }
    }
}

/// This platform's glyph fallbacks ([`FontPlatform::sans_fallbacks`]).
pub(crate) const SANS_FALLBACKS: &[&str] = FontPlatform::CURRENT.sans_fallbacks();

/// #EXP-2424: sans families tried, in order, when the theme's sans
/// cannot load (the SDK's default family first).
const SANS_CANDIDATES: [&str; 1] = ["Inter"];

/// This platform's mono families ([`FontPlatform::mono_candidates`]).
const MONO_CANDIDATES: &[&str] = FontPlatform::CURRENT.mono_candidates();

/// This platform's serif families ([`FontPlatform::serif_candidates`]).
const SERIF_CANDIDATES: &[&str] = FontPlatform::CURRENT.serif_candidates();

/// Is a family name a monospace one (the fallback chain it gets)?
fn looks_mono(family: &str) -> bool {
    let f = family.to_ascii_lowercase();
    f.contains("mono") || f.contains("code") || f.contains("consol") || f.contains("menlo") || f.contains("courier")
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct WrapKey {
    text: String,
    family: SharedString,
    weight: u16,
    italic: bool,
    size: u32,
    tracking: u32,
    features: FontFeatures,
    wrap: Option<i64>,
    /// A gpui-component Textarea's rows ([`text::field_breaks`]), not CSS
    /// text's lines.
    field: bool,
}

/// Font family NAMES → the families gpui loads, memoized; the surface's
/// default (`sans`) and `mono` families; the wrapped-lines cache the
/// measurer and the painter share.
pub(crate) struct Fonts {
    host: Rc<dyn HostPlugin>,
    pub(crate) text_system: Arc<TextSystem>,
    map: RefCell<HashMap<String, SharedString>>,
    available: RefCell<HashMap<SharedString, bool>>,
    wraps: RefCell<HashMap<WrapKey, Rc<Vec<String>>>>,
    pub default: SharedString,
    pub mono: SharedString,
    /// The theme's mono family NAME (`type.family.mono`): a host that does
    /// not load it maps it to the first monospace face whatever the name.
    mono_name: String,
    pub(crate) sans_fallbacks: FontFallbacks,
    mono_fallbacks: FontFallbacks,
    epoch: Cell<u64>,
}

impl Fonts {
    pub fn new(host: Rc<dyn HostPlugin>, theme: Option<&ResolvedTheme>, text_system: Arc<TextSystem>) -> Fonts {
        let _span = tracing::trace_span!("fonts.new").entered();
        crate::symbol_fonts::register_symbol_fonts(&text_system);
        let mut f = Fonts {
            host,
            text_system,
            map: RefCell::new(HashMap::new()),
            available: RefCell::new(HashMap::new()),
            wraps: RefCell::new(HashMap::new()),
            default: SharedString::default(),
            mono: SharedString::default(),
            mono_name: String::new(),
            sans_fallbacks: sans_chain(),
            mono_fallbacks: mono_chain(),
            epoch: Cell::new(0),
        };
        f.set_theme(theme);
        f
    }

    pub fn set_theme(&mut self, theme: Option<&ResolvedTheme>) {
        let default = default_family(theme).unwrap_or_else(|| "Inter".to_string());
        let mono = mono_family(theme).unwrap_or_else(|| "ui-monospace".to_string());
        self.default = self.map(&default);
        // #VAPP-305: the old theme's mono name may have mapped as sans.
        self.map.borrow_mut().remove(&self.mono_name);
        self.map.borrow_mut().remove(&mono);
        self.mono_name = mono.trim().to_string();
        self.mono = self.map(&mono);
    }

    /// Fonts were registered (or removed): every mapping and measurement
    /// is re-derived.
    pub fn invalidate(&mut self, theme: Option<&ResolvedTheme>) {
        self.epoch.set(self.epoch.get() + 1);
        self.map.borrow_mut().clear();
        self.available.borrow_mut().clear();
        self.wraps.borrow_mut().clear();
        self.set_theme(theme);
    }

    /// Whether the text system loads `family` itself (not a stand-in).
    fn loads(&self, family: &SharedString) -> bool {
        if family.starts_with('.') {
            return true;
        }
        if let Some(hit) = self.available.borrow().get(family) {
            return *hit;
        }
        // #PERF-34: a family's first lookup (a miss costs a system font
        // collection refresh on Windows) is named for the hang watchdog.
        let name: &str = family;
        let _span = tracing::trace_span!("fonts.resolve", family = name).entered();
        let font = plain_font(family.clone(), 400, false, None);
        let id = self.text_system.resolve_font(&font);
        let ok = self.text_system.get_font_for_id(id).is_some_and(|f| f.family == *family);
        self.available.borrow_mut().insert(family.clone(), ok);
        ok
    }

    fn map(&self, name: &str) -> SharedString {
        if let Some(hit) = self.map.borrow().get(name) {
            return hit.clone();
        }
        let generic = match name.trim() {
            "ui-monospace" | "monospace" | "ui-mono" => Some(true),
            "system-ui" | "sans-serif" | "ui-sans-serif" | "-apple-system" => Some(false),
            // VAPP-162: `type.family.serif` = a system serif.
            "ui-serif" | "serif" => {
                let serif = SERIF_CANDIDATES.iter().map(|m| SharedString::from(*m)).find(|m| self.loads(m)).unwrap_or_else(|| SharedString::from(".SystemUIFont"));
                self.map.borrow_mut().insert(name.to_string(), serif.clone());
                return serif;
            }
            _ => None,
        };
        let mapped = match generic {
            Some(false) => SharedString::from(".SystemUIFont"),
            Some(true) => self.first_mono(),
            None => {
                let m = self.host.font_family(name);
                if self.loads(&m) {
                    m
                } else if looks_mono(&m) || name.trim() == self.mono_name {
                    // #VAPP-305: the theme's mono family the host lacks is
                    // still a monospace (code runs, inline code, a code
                    // Text), whatever its name: never the sans
                    // (fixtures/markdown-inline.json `documentPaint.codeFallback`).
                    self.first_mono()
                } else {
                    self.first_sans()
                }
            }
        };
        self.map.borrow_mut().insert(name.to_string(), mapped.clone());
        mapped
    }

    /// #EXP-2424: a sans family the host does not load (a package theme
    /// on `neutral`'s Geist) paints in the first of [`SANS_CANDIDATES`]
    /// that loads (the IDE bundles Inter at every weight), never straight
    /// in `.SystemUIFont`: gpui loads that family as one face, so every
    /// bold of the theme painted at regular weight.
    fn first_sans(&self) -> SharedString {
        SANS_CANDIDATES.iter().map(|m| SharedString::from(*m)).find(|m| self.loads(m)).unwrap_or_else(|| SharedString::from(".SystemUIFont"))
    }

    fn first_mono(&self) -> SharedString {
        MONO_CANDIDATES.iter().map(|m| SharedString::from(*m)).find(|m| self.loads(m)).unwrap_or_else(|| SharedString::from(".SystemUIFont"))
    }

    /// The family for an optional name (`None` = the surface default).
    pub fn family(&self, name: Option<&str>) -> SharedString {
        match name {
            Some(n) if !n.is_empty() => self.map(n),
            _ => self.default.clone(),
        }
    }

    /// The gpui font a family / weight / style paints with (with the glyph
    /// fallback chain).
    pub fn font(&self, family: Option<&str>, weight: u16, italic: bool) -> Font {
        let fam = self.family(family);
        let mono = fam == self.mono || looks_mono(&fam);
        let fallbacks = if mono { self.mono_fallbacks.clone() } else { self.sans_fallbacks.clone() };
        let font = plain_font(fam, weight, italic, Some(fallbacks));
        if mono { without_ligatures(font) } else { font }
    }

    /// The font of a resolved text style; `fontVariantNumeric:
    /// tabular-nums` adds the OpenType `tnum` feature, so the measurer and
    /// the painter (both shape with this font) set the same tabular digits.
    pub fn for_style(&self, ts: &TextStyle) -> Font {
        let font = self.font(ts.font_family.as_deref(), ts.font_weight, ts.font_style.as_deref() == Some("italic"));
        if ts.tabular_nums() { with_tabular_nums(font) } else { font }
    }

    /// The measurer identity: the resolved fonts and the font epoch.
    pub fn identity(&self) -> u64 {
        let mut h = DefaultHasher::new();
        GPUI_MEASURE_BASE.hash(&mut h);
        self.default.hash(&mut h);
        self.mono.hash(&mut h);
        self.epoch.get().hash(&mut h);
        let mut fams: Vec<(String, SharedString)> = self.map.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        fams.sort();
        fams.hash(&mut h);
        h.finish()
    }

    fn cached_lines(&self, key: &WrapKey) -> Option<Rc<Vec<String>>> {
        self.wraps.borrow().get(key).cloned()
    }

    fn store_lines(&self, key: WrapKey, lines: Rc<Vec<String>>) {
        let mut w = self.wraps.borrow_mut();
        if w.len() > 4096 {
            w.clear();
        }
        w.insert(key, lines);
    }
}

/// #LOGS-6: the fonts a surface with `default_family` paints with (the
/// sans face, the first mono face the system loads, each with its glyph
/// fallback chain, in every weight and style), resolved through
/// `text_system`. Resolving a face the first time loads its family and
/// builds its fallback cascade (milliseconds each); a host calls this on a
/// background thread so a surface's first frame finds them loaded.
pub fn prewarm_fonts(text_system: &TextSystem, default_family: &str) -> Vec<Font> {
    crate::symbol_fonts::register(text_system, None);
    let loads = |family: &SharedString| {
        family.starts_with('.') || {
            let id = text_system.resolve_font(&plain_font(family.clone(), 400, false, None));
            text_system.get_font_for_id(id).is_some_and(|f| f.family == *family)
        }
    };
    let mono = MONO_CANDIDATES.iter().map(|m| SharedString::from(*m)).find(|m| loads(m)).unwrap_or_else(|| SharedString::from(".SystemUIFont"));
    let sans = SharedString::from(default_family.to_string());
    let (sans_fallbacks, mono_fallbacks) = (sans_chain(), mono_chain());
    let mut fonts = Vec::new();
    for (family, fallbacks, code) in [(sans, sans_fallbacks, false), (mono, mono_fallbacks, true)] {
        for weight in [400, 500, 600, 700] {
            for italic in [false, true] {
                let font = plain_font(family.clone(), weight, italic, Some(fallbacks.clone()));
                // The mono face paints without ligatures (`Fonts::font`).
                let font = if code { without_ligatures(font) } else { font };
                text_system.resolve_font(&font);
                fonts.push(font);
            }
        }
    }
    fonts
}

/// A font of `family` at `weight`, with the glyph fallback chain its kind
/// gets (mono or sans).
pub fn make_font(family: SharedString, weight: u16) -> Font {
    let chain = chain_for(&family);
    plain_font(family, weight, false, Some(chain))
}

/// The sans glyph fallback chain: `Inter Symbols`, then [`SANS_FALLBACKS`].
pub(crate) fn sans_chain() -> FontFallbacks {
    static CHAIN: std::sync::OnceLock<FontFallbacks> = std::sync::OnceLock::new();
    CHAIN.get_or_init(|| FontFallbacks::from_fonts(SANS_FALLBACKS.iter().map(|s| s.to_string()).collect())).clone()
}

/// The mono glyph fallback chain: `Inter Symbols` first, then the mono
/// families, then the rest of the sans chain.
pub(crate) fn mono_chain() -> FontFallbacks {
    static CHAIN: std::sync::OnceLock<FontFallbacks> = std::sync::OnceLock::new();
    CHAIN
        .get_or_init(|| {
            let rest = SANS_FALLBACKS.iter().filter(|f| **f != INTER_SYMBOLS_FAMILY);
            FontFallbacks::from_fonts(std::iter::once(&INTER_SYMBOLS_FAMILY).chain(MONO_CANDIDATES.iter()).chain(rest).map(|s| s.to_string()).collect())
        })
        .clone()
}

/// The chain a family gets: mono for a monospace name, else sans.
pub(crate) fn chain_for(family: &str) -> FontFallbacks {
    if looks_mono(family) { mono_chain() } else { sans_chain() }
}

fn plain_font(family: SharedString, weight: u16, italic: bool, fallbacks: Option<FontFallbacks>) -> Font {
    Font { family, features: Default::default(), fallbacks, weight: FontWeight(weight as f32), style: if italic { FontStyle::Italic } else { FontStyle::Normal } }
}

/// EXP-1495: the parts the web sets in `font-variant-numeric: tabular-nums`
/// (`web/base-css.ts`) that gpui paints as a plain Text leaf: shaped with the
/// OpenType `tnum` feature in the measurer AND the painter, so `1 / 2` is as
/// wide as the web's (Geist's proportional `1` is narrower).
pub fn tabular_nums(owner: Option<&str>, part: Option<&str>) -> bool {
    matches!((owner, part), (Some("Carousel"), Some("counter")))
}

/// [`tabular_nums`] for a leaf by id too. Round 8: a Progress `value`
/// (the `valueText` caption, `41 MB/s · 12 min`) is set in tabular figures
/// by every painter (round-8-contract §3). It is a MACRO part, which a
/// `LeafRequest` does not name, so the measurer and the painter both key
/// it on the expansion's id (`<progress>.header.value`).
pub fn tabular_text(id: &str, owner: Option<&str>, part: Option<&str>) -> bool {
    tabular_nums(owner, part) || id.ends_with(".header.value")
}

/// `font` with tabular figures (`tnum`), its other features kept.
pub fn with_tabular_nums(font: Font) -> Font {
    let mut features: Vec<(String, u32)> = font.features.tag_value_list().iter().filter(|(tag, _)| tag != "tnum").cloned().collect();
    features.push(("tnum".into(), 1));
    Font { features: FontFeatures(Arc::new(features)), ..font }
}

/// #EXP-2224: a mono (code) face never joins characters: contextual
/// alternates and standard ligatures off (`calt`, `liga`), so `!==` stays
/// three glyphs as on the web, not a programming font's `≢`.
pub fn without_ligatures(font: Font) -> Font {
    Font { features: FontFeatures(Arc::new(vec![("calt".into(), 0), ("liga".into(), 0)])), ..font }
}

fn run(text: &str, font: Font) -> TextRun {
    TextRun { len: text.len(), font, color: gpui::black(), background_color: None, underline: None, strikethrough: None }
}

/// The runs covering bytes `start..end` of their text, cut to fit.
fn slice_runs(runs: &[TextRun], start: usize, end: usize) -> Vec<TextRun> {
    let mut out = Vec::new();
    let mut at = 0;
    for r in runs {
        let (a, b) = (at.max(start), (at + r.len).min(end));
        if a < b {
            out.push(TextRun { len: b - a, ..r.clone() });
        }
        at += r.len;
    }
    out
}

/// Text shaping against a window's text system.
pub(crate) struct Shaper<'w> {
    pub window: &'w Window,
    pub fonts: &'w Fonts,
    pub calls: u64,
    /// CSS `letter-spacing` (px after every character; 0 = none).
    pub tracking: f32,
}

/// The extra width `letter-spacing` adds to a line (one `ls` per
/// character, the last one included, as browsers do).
pub fn tracking_width(text: &str, ls: f32) -> f32 {
    if ls == 0.0 {
        0.0
    } else {
        ls * tracked_clusters(text) as f32
    }
}

/// YO-30: the clusters `letter-spacing` follows (CSS tracks typographic
/// character units: a combining mark takes none of its own).
fn tracked_clusters(text: &str) -> usize {
    text.graphemes(true).filter(|g| g.chars().any(is_tracked)).count()
}

/// Byte index of every character → the tracked clusters before ITS
/// cluster (a mark shifts with its base).
pub fn tracked_before(text: &str) -> HashMap<usize, usize> {
    let mut out = HashMap::new();
    let mut n = 0;
    for (start, g) in text.grapheme_indices(true) {
        for (b, _) in g.char_indices() {
            out.insert(start + b, n);
        }
        n += usize::from(g.chars().any(is_tracked));
    }
    out
}

/// Whether `letter-spacing` follows a character: every one but the
/// invisible bidi controls (the paragraph-direction mark a line may lead
/// with, [`crate::text::with_paragraph_direction`]).
pub fn is_tracked(c: char) -> bool {
    !matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

impl<'w> Shaper<'w> {
    pub fn new(window: &'w Window, fonts: &'w Fonts) -> Self {
        Shaper { window, fonts, calls: 0, tracking: 0.0 }
    }

    /// The same shaper with a text style's `letterSpacing`.
    pub fn tracked(mut self, ts: &TextStyle) -> Self {
        self.tracking = ts.letter_spacing.unwrap_or(0.0);
        self
    }

    /// Width of ONE line (no newlines), `letter-spacing` included.
    pub fn line_width(&mut self, text: &str, font: &Font, size: f32) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        self.calls += 1;
        let runs = crate::fallback::cluster_runs(self.window.text_system(), text, &[run(text, font.clone())], &self.fonts.sans_fallbacks);
        let line = self.window.text_system().shape_line(SharedString::from(text.to_string()), px(size), &runs, None);
        f32::from(line.width) + tracking_width(text, self.tracking)
    }

    pub fn max_content(&mut self, text: &str, font: &Font, size: f32) -> f32 {
        text::max_content(text, &mut |s| self.line_width(s, font, size))
    }

    /// Min-content: the widest unbreakable segment (UAX #14).
    pub fn min_content(&mut self, text: &str, font: &Font, size: f32) -> f32 {
        text::min_content(text, &mut |s| self.line_width(s, font, size))
    }

    /// The lines `text` breaks into at `wrap` (`None` = the hard breaks
    /// only) — the lines the painter draws.
    pub fn lines(&mut self, text: &str, font: &Font, size: f32, wrap: Option<f32>) -> Rc<Vec<String>> {
        let key = WrapKey { text: text.to_string(), family: font.family.clone(), weight: font.weight.0 as u16, italic: font.style == FontStyle::Italic, size: size.to_bits(), tracking: self.tracking.to_bits(), features: font.features.clone(), wrap: wrap.map(|w| (w * 4.0).round() as i64), field: false };
        if let Some(hit) = self.fonts.cached_lines(&key) {
            return hit;
        }
        let lines = Rc::new(text::wrap(text, wrap, &mut |s| self.line_width(s, font, size)));
        self.fonts.store_lines(key, lines.clone());
        lines
    }

    /// The rows a gpui-component Textarea (the Textarea and Composer
    /// fields) draws `text` in at `wrap`: its own wrap rule
    /// ([`text::field_rows`]), which breaks a word wider than the row by
    /// grapheme where CSS text overflows it.
    pub fn field_lines(&mut self, text: &str, font: &Font, size: f32, wrap: f32) -> Rc<Vec<String>> {
        let key = WrapKey { text: text.to_string(), family: font.family.clone(), weight: font.weight.0 as u16, italic: font.style == FontStyle::Italic, size: size.to_bits(), tracking: self.tracking.to_bits(), features: font.features.clone(), wrap: Some((wrap * 4.0).round() as i64), field: true };
        if let Some(hit) = self.fonts.cached_lines(&key) {
            return hit;
        }
        let mut rows = Vec::new();
        for line in text.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let mut start = 0;
            for end in text::field_breaks(line, wrap, &mut |s| self.line_width(s, font, size)) {
                rows.push(line[start..end].to_string());
                start = end;
            }
            rows.push(line[start..].to_string());
        }
        let rows = Rc::new(rows);
        self.fonts.store_lines(key, rows.clone());
        rows
    }

    /// Where the first baseline sits inside a line box of `line_height`
    /// (half-leading + ascent, CSS).
    pub fn baseline(&mut self, font: &Font, size: f32, line_height: f32) -> f32 {
        let ts = self.window.text_system();
        let id = ts.resolve_font(font);
        let ascent = f32::from(ts.ascent(id, px(size)));
        let descent = f32::from(ts.descent(id, px(size))).abs();
        ((line_height - (ascent + descent)) / 2.0 + ascent).max(0.0)
    }

    fn md_runs(&self, inlines: &[Inline], spec: &TextSpec) -> (SharedString, Vec<TextRun>) {
        let family = self.fonts.family(spec.family.as_deref());
        let colors = markdown::RunColors { ink: gpui::black(), link: gpui::black(), code_bg: None };
        let (text, runs) = markdown::runs(inlines, &family, &self.fonts.mono, spec.weight, colors);
        let runs = crate::fallback::cluster_runs(self.window.text_system(), &text, &runs, &self.fonts.sans_fallbacks);
        (text, runs)
    }

    /// Rich spans (markdown) wrapped at `wrap`.
    fn spans_height(&mut self, inlines: &[Inline], spec: &TextSpec, wrap: Option<f32>) -> f32 {
        let (text, runs) = self.md_runs(inlines, spec);
        if text.is_empty() {
            return spec.line_height;
        }
        self.calls += 1;
        match self.window.text_system().shape_text(text, px(spec.size), &runs, wrap.map(|w| px(w.max(1.0))), None) {
            Ok(lines) => lines.iter().map(|l| f32::from(l.size(px(spec.line_height)).height)).sum::<f32>().max(spec.line_height),
            Err(_) => spec.line_height,
        }
    }
}

impl MdText for Shaper<'_> {
    fn height(&mut self, inlines: &[Inline], spec: &TextSpec, width: Option<f32>) -> f32 {
        self.spans_height(inlines, spec, width)
    }

    fn run_width(&mut self, text: &str, spec: &TextSpec, bold: bool, italic: bool) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let (text, runs) = self.md_runs(&[Inline { text: text.to_string(), bold, italic, ..Inline::default() }], spec);
        self.calls += 1;
        f32::from(self.window.text_system().shape_line(text, px(spec.size), &runs, None).width)
    }

    fn code_width(&mut self, text: &str, spec: &TextSpec, bold: bool, italic: bool) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let (text, runs) = self.md_runs(&[Inline { text: text.to_string(), bold, italic, code: true, ..Inline::default() }], spec);
        self.calls += 1;
        f32::from(self.window.text_system().shape_line(text, px(spec.size), &runs, None).width)
    }

    /// The text system's own wrapped lines (what `StyledText` paints): a
    /// byte at a wrap boundary starts the NEXT line.
    fn spots(&mut self, inlines: &[Inline], spec: &TextSpec, width: f32, at: &[usize]) -> Vec<(f32, f32, f32)> {
        let mut out = vec![(0.0, 0.0, 0.0); at.len()];
        let (text, runs) = self.md_runs(inlines, spec);
        if text.is_empty() {
            return out;
        }
        self.calls += 1;
        let Ok(lines) = self.window.text_system().shape_text(text, px(spec.size), &runs, Some(px(width.max(1.0))), None) else { return out };
        let (mut start, mut row) = (0usize, 0usize);
        for line in lines.iter() {
            let layout = &line.unwrapped_layout;
            let len = layout.len;
            let breaks: Vec<usize> = line.wrap_boundaries.iter().map(|b| layout.runs[b.run_ix].glyphs[b.glyph_ix].index).collect();
            let x_at = |i: usize| if i >= len { f32::from(layout.width) } else { f32::from(layout.x_for_index(i)) };
            for (slot, &byte) in out.iter_mut().zip(at) {
                if byte < start || byte > start + len {
                    continue;
                }
                let local = byte - start;
                let k = breaks.iter().filter(|&&b| b <= local).count();
                let line_start = if k == 0 { 0 } else { breaks[k - 1] };
                let line_end = breaks.get(k).copied().unwrap_or(len);
                *slot = (x_at(local) - x_at(line_start), (row + k) as f32 * spec.line_height, x_at(line_end) - x_at(line_start));
            }
            row += breaks.len() + 1;
            start += len + 1;
        }
        out
    }

    /// Round 4: the text system's own wrapped lines (what `StyledText`
    /// paints), per line its first byte and its width.
    fn line_starts(&mut self, inlines: &[Inline], spec: &TextSpec, width: f32) -> Vec<(usize, f32)> {
        let (text, runs) = self.md_runs(inlines, spec);
        if text.is_empty() {
            return vec![(0, 0.0)];
        }
        self.calls += 1;
        let Ok(lines) = self.window.text_system().shape_text(text, px(spec.size), &runs, Some(px(width.max(1.0))), None) else { return vec![(0, 0.0)] };
        let mut out = Vec::new();
        let mut start = 0usize;
        for line in lines.iter() {
            let layout = &line.unwrapped_layout;
            let len = layout.len;
            let breaks: Vec<usize> = line.wrap_boundaries.iter().map(|b| layout.runs[b.run_ix].glyphs[b.glyph_ix].index).collect();
            let x_at = |i: usize| if i >= len { f32::from(layout.width) } else { f32::from(layout.x_for_index(i)) };
            let mut from = 0usize;
            for &b in breaks.iter().chain(std::iter::once(&len)) {
                out.push((start + from, x_at(b) - x_at(from)));
                from = b;
            }
            start += len + 1;
        }
        out
    }

    /// Max-content of styled spans: the widest hard line shaped with its
    /// runs (a bold or code run is wider than the body font says).
    fn width(&mut self, inlines: &[Inline], spec: &TextSpec) -> f32 {
        let (text, runs) = self.md_runs(inlines, spec);
        if text.is_empty() {
            return 0.0;
        }
        self.calls += 1;
        match self.window.text_system().shape_text(text, px(spec.size), &runs, None, None) {
            Ok(lines) => lines.iter().map(|l| f32::from(l.width())).fold(0.0, f32::max),
            Err(_) => 0.0,
        }
    }

    /// Min-content of styled spans: the widest unbreakable segment, each
    /// shaped with the runs it covers.
    fn widest_word(&mut self, inlines: &[Inline], spec: &TextSpec) -> f32 {
        let (text, runs) = self.md_runs(inlines, spec);
        let base = text.as_ptr() as usize;
        let window = self.window;
        let mut calls = 0;
        let w = text::min_content(&text, &mut |seg| {
            if seg.is_empty() {
                return 0.0;
            }
            let start = seg.as_ptr() as usize - base;
            let sub = slice_runs(&runs, start, start + seg.len());
            calls += 1;
            f32::from(window.text_system().shape_line(SharedString::from(seg.to_string()), px(spec.size), &sub, None).width)
        });
        self.calls += calls;
        w
    }
}

// ---------------------------------------------------------------------------
// Unit-free helpers
// ---------------------------------------------------------------------------

/// The horizontal and vertical insets a control box adds around its content.
pub fn insets(c: &ControlBox) -> (f32, f32) {
    let p = c.padding;
    if p == [0.0; 4] {
        (2.0 * (c.padding_horizontal + c.border_width), 2.0 * (c.padding_vertical + c.border_width))
    } else {
        (p[1] + p[3] + 2.0 * c.border_width, p[0] + p[2] + 2.0 * c.border_width)
    }
}

/// The top inset (padding + border) of a control box.
pub fn top_inset(c: &ControlBox) -> f32 {
    let p = c.padding;
    (if p == [0.0; 4] { c.padding_vertical } else { p[0] }) + c.border_width
}

/// The content wrap width inside a border-box wrap width (`Some(0)` stays
/// min-content).
pub fn inner_wrap(wrap: Option<f32>, c: &ControlBox) -> Option<f32> {
    let (h, _) = insets(c);
    wrap.map(|w| if w <= 0.0 { 0.0 } else { (w - h).max(0.0) })
}

/// Content size → the control's border box: insets added, then the recipe's
/// fixed sizes win and minimums clamp.
pub fn border_box(content: (f32, f32), c: &ControlBox) -> (f32, f32) {
    let (ih, iv) = insets(c);
    let w = c.width.unwrap_or(content.0 + ih).max(c.min_width.unwrap_or(0.0));
    let h = c.height.unwrap_or(content.1 + iv).max(c.min_height.unwrap_or(0.0));
    (w, h)
}

/// A CSS-ish length prop: px number / `"Npx"` → `Px`, `"N%"` → `Percent`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Len {
    Px(f32),
    Percent(f32),
}

pub fn len_of(v: Option<&Value>) -> Option<Len> {
    match v? {
        Value::Number(n) => n.as_f64().map(|f| Len::Px(f as f32)),
        Value::String(s) => {
            let s = s.trim();
            if let Some(p) = s.strip_suffix('%') {
                p.trim().parse::<f32>().ok().map(Len::Percent)
            } else {
                s.strip_suffix("px").unwrap_or(s).trim().parse::<f32>().ok().map(Len::Px)
            }
        }
        _ => None,
    }
}

fn str_prop<'a>(props: &'a Map<String, Value>, key: &str) -> &'a str {
    props.get(key).and_then(Value::as_str).unwrap_or("")
}

fn num_prop(props: &Map<String, Value>, key: &str) -> Option<f64> {
    match props.get(key)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn has(props: &Map<String, Value>, key: &str) -> bool {
    props.get(key).is_some_and(|v| !v.is_null() && v.as_str() != Some(""))
}

/// A prop as display text: the core's `display_string` (round 2 §3: `412`,
/// `1.5`, `true`; nothing for null, objects, arrays, NaN).
pub fn display_text(v: Option<&Value>) -> String {
    eui_core::format::display_opt(v)
}

/// The chart's legend entries (pie/donut: categories; else series names
/// when > 1). The core's `chart.legend` flag decides whether it shows.
pub fn chart_legend(props: &Map<String, Value>) -> Vec<String> {
    let kind = str_prop(props, "kind");
    let series = props.get("series").and_then(Value::as_array).cloned().unwrap_or_default();
    let shows = props.get("chart").and_then(|c| c.get("legend")).and_then(Value::as_bool).unwrap_or(true) && props.get("showLegend").and_then(Value::as_bool) != Some(false);
    if !shows || kind == "sparkline" {
        return Vec::new();
    }
    if matches!(kind, "pie" | "donut") {
        props.get("categories").and_then(Value::as_array).map(|c| c.iter().map(|v| display_text(Some(v))).collect()).unwrap_or_default()
    } else if series.len() > 1 {
        series.iter().map(|s| display_text(s.get("name"))).collect()
    } else {
        Vec::new()
    }
}

/// The `bar` Segmented's caption: the `Text` caption recipe (size,
/// line height), the item's weight.
pub(crate) fn bar_caption(theme: Option<&ResolvedTheme>, mode: Mode, base: &TextStyle) -> TextStyle {
    let caption = part_props(theme, mode, "Text", "root", &Map::from_iter([("variant".to_string(), Value::from("caption"))]), &[]);
    TextStyle {
        font_size: px_prop(&caption, "fontSize").unwrap_or(12.0),
        line_height: px_prop(&caption, "lineHeight").unwrap_or(16.0),
        letter_spacing: None,
        text_transform: None,
        ..base.clone()
    }
}

/// A (non-`bar`) Segmented item's label style: the `Segmented/item`
/// recipe's size, weight and family; the group's line height, tracking and
/// case. The painter paints the label with exactly this (VAPP-164).
pub(crate) fn segmented_item_text(item: &Map<String, Value>, base: &TextStyle) -> TextStyle {
    TextStyle {
        font_size: px_prop(item, "fontSize").unwrap_or(base.font_size),
        font_weight: item.get("fontWeight").and_then(Value::as_u64).map(|w| w as u16).unwrap_or(500),
        line_height: base.line_height,
        font_family: item.get("fontFamily").and_then(Value::as_str).map(str::to_string),
        letter_spacing: base.letter_spacing,
        text_transform: base.text_transform.clone(),
        ..Default::default()
    }
}

/// The leading/trailing chrome a one-line text part carries beside its text
/// (an icon, a count, a chevron, a check, a sort arrow): `(lead, trail)` px.
pub fn text_chrome(owner_component: &str, part: Option<&str>, props: &Map<String, Value>, gap: f32, count_w: f32) -> (f32, f32) {
    let icon = |key: &str| if has(props, key) { 16.0 + gap.max(4.0) } else { 0.0 };
    match (owner_component, part) {
        // [icon][label][count], `$spacing.xs`-style gaps, the count plain text (as the web).
        ("Tabs", Some("tab")) => (icon("icon"), if has(props, "count") { gap.max(4.0) + count_w } else { 0.0 }),
        // Round 2 §7: `count` is its own muted part after the title, then the chevron.
        ("Accordion", Some("trigger")) => (0.0, if has(props, "count") { gap.max(4.0) + count_w } else { 0.0 } + 16.0 + gap.max(8.0)),
        // #EXP-1765: a mono option's `trailing` (its width = `count_w`) before the check slot.
        // #EXP-1778: a `button`'s menu row (`checkSlot: chosen`): the check
        // (`count_w` = its recipe width) after the item `gap` on the chosen row only.
        ("Select", Some("item")) if props.get("checkSlot").and_then(Value::as_str) == Some("chosen") => (icon("icon"), if has(props, "check") { gap + count_w } else { 0.0 }),
        ("Select", Some("item")) => (icon("icon"), 16.0 + gap.max(8.0) + if has(props, "trailing") { gap.max(4.0) + count_w } else { 0.0 }),
        ("Menu", Some("itemLabel")) => (icon("icon"), 0.0),
        ("Table", Some("headerCell")) => (0.0, if has(props, "sortIcon") || props.get("sortable").and_then(Value::as_bool) == Some(true) { 16.0 + 4.0 } else { 0.0 }),
        _ => (0.0, 0.0),
    }
}

/// Is a leaf a host-owned one-line field (`search`, NumberField/ChipInput `input`)?
pub fn is_inline_field(component: &str, part: Option<&str>) -> bool {
    matches!((component, part), ("Select" | "SearchList", Some("search")) | ("NumberField", Some("input")) | ("ChipInput", Some("input")))
}

// ---------------------------------------------------------------------------
// The measure
// ---------------------------------------------------------------------------

/// The painter's `Measure`: built per pass from the window, the host's font
/// mapping, the extension painters and the live text of host-owned fields.
pub struct GpuiMeasure<'a> {
    window: &'a mut Window,
    cx: &'a mut App,
    fonts: &'a Fonts,
    theme: Option<&'a ResolvedTheme>,
    mode: Mode,
    painters: &'a HashMap<String, Rc<dyn ExtensionPainter>>,
    /// Extension node id → its kind (`LeafRequest` carries no kind).
    kinds: &'a HashMap<String, String>,
    /// Field id → the text the user typed (not yet in the props).
    live: &'a HashMap<String, String>,
    identity: u64,
    /// EXP-1629: a text's width rounds UP to a whole pixel, as gpui's text
    /// element measures it (on while the view pixel-snaps).
    ceil_text: bool,
    calls: u64,
    shaped: u64,
    /// Extension leaves measured before their kind was known.
    pub(crate) unknown_extensions: Vec<u32>,
    /// #EDE-65: the host view's Embed children and how to make them.
    embeds: Option<(&'a crate::view::embed::Embeds, &'a crate::view::embed::EmbedSpawn)>,
}

/// Content size and the first baseline from the CONTENT top.
type Content = (f32, f32, Option<f32>);

impl<'a> GpuiMeasure<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        window: &'a mut Window,
        cx: &'a mut App,
        fonts: &'a Fonts,
        theme: Option<&'a ResolvedTheme>,
        mode: Mode,
        painters: &'a HashMap<String, Rc<dyn ExtensionPainter>>,
        kinds: &'a HashMap<String, String>,
        live: &'a HashMap<String, String>,
    ) -> Self {
        let identity = fonts.identity();
        GpuiMeasure { window, cx, fonts, theme, mode, painters, kinds, live, identity, ceil_text: false, calls: 0, shaped: 0, unknown_extensions: Vec::new(), embeds: None }
    }

    /// Text widths round up to whole pixels like gpui's text element
    /// (`elements/text.rs`); part of the measurer's identity, so a switch
    /// re-measures.
    pub(crate) fn ceil_text(mut self, on: bool) -> Self {
        self.ceil_text = on;
        self.identity = if on { self.identity ^ 0x9e37_79b9_7f4a_7c15 } else { self.identity };
        self
    }

    /// #EDE-65: measure Embed leaves as their nested surfaces (else 0 × 0).
    pub(crate) fn embeds(mut self, embeds: &'a crate::view::embed::Embeds, spawn: &'a crate::view::embed::EmbedSpawn) -> Self {
        self.embeds = Some((embeds, spawn));
        self
    }

    fn text_width(&self, w: f32) -> f32 {
        if self.ceil_text {
            w.ceil()
        } else {
            w
        }
    }

    /// Per-request measure calls answered this pass.
    pub fn calls(&self) -> u64 {
        self.calls
    }

    /// Text shaping calls made this pass (cache hits included).
    pub fn shaped(&self) -> u64 {
        self.shaped
    }

    fn shaper(&self) -> Shaper<'_> {
        Shaper::new(self.window, self.fonts)
    }

    fn part(&self, component: &str, part: &str, props: &Map<String, Value>, states: &[String]) -> Map<String, Value> {
        part_props(self.theme, self.mode, component, part, props, states)
    }

    /// Plain text content at an inner wrap width, with `lines` truncation.
    fn para(&mut self, raw: &str, ts: &TextStyle, wrap: Option<f32>, lines: Option<u32>) -> Content {
        let font = self.fonts.for_style(ts);
        self.para_in(raw, ts, &font, wrap, lines)
    }

    /// [`Self::para`] in an explicit font (with features).
    fn para_in(&mut self, raw: &str, ts: &TextStyle, font: &Font, wrap: Option<f32>, lines: Option<u32>) -> Content {
        let font = font.clone();
        let shown = text::transform(raw, ts.text_transform.as_deref());
        // Round 2 §7: an empty text lays out ZERO lines (its padding only).
        if shown.is_empty() {
            return (0.0, 0.0, None);
        }
        let single = lines == Some(1);
        let clamp = lines.filter(|n| *n > 0).map(|n| n as usize);
        let mut s = self.shaper().tracked(ts);
        let baseline = Some(s.baseline(&font, ts.font_size, ts.line_height));
        let lh = ts.line_height;
        let out = match wrap {
            None => {
                let w = s.max_content(&shown, &font, ts.font_size);
                let n = if single { 1 } else { s.lines(&shown, &font, ts.font_size, None).len() };
                (w, lh * clamp.map_or(n, |c| n.min(c)).max(1) as f32)
            }
            // A one-line (ellipsized) text is `white-space: nowrap`: its
            // min-content is the whole line (a container around it never
            // gets narrower); the core makes the LEAF a clipping box on x,
            // so its own automatic minimum is 0 (`min-width: 0`) and it
            // still ellipsizes in a crowded row.
            Some(w) if w <= 0.0 => {
                if single {
                    (s.max_content(&shown, &font, ts.font_size), lh)
                } else {
                    let m = s.min_content(&shown, &font, ts.font_size);
                    let n = s.lines(&shown, &font, ts.font_size, Some(m)).len();
                    (m, lh * clamp.map_or(n, |c| n.min(c)).max(1) as f32)
                }
            }
            Some(w) => {
                let max = s.max_content(&shown, &font, ts.font_size);
                if single {
                    (max.min(w), lh)
                } else {
                    let used = max.min(w.max(s.min_content(&shown, &font, ts.font_size)));
                    let n = s.lines(&shown, &font, ts.font_size, Some(w.max(used))).len();
                    (used, lh * clamp.map_or(n, |c| n.min(c)).max(1) as f32)
                }
            }
        };
        self.shaped += s.calls;
        (self.text_width(out.0), out.1, baseline)
    }

    fn line(&mut self, raw: &str, ts: &TextStyle) -> f32 {
        let font = self.fonts.for_style(ts);
        let shown = text::transform(raw, ts.text_transform.as_deref());
        let mut s = self.shaper().tracked(ts);
        let w = s.max_content(&shown, &font, ts.font_size);
        self.shaped += s.calls;
        self.text_width(w)
    }

    fn line_baseline(&mut self, ts: &TextStyle) -> f32 {
        let font = self.fonts.for_style(ts);
        self.shaper().baseline(&font, ts.font_size, ts.line_height)
    }

    /// A one-line text with fixed chrome beside it (`nowrap` when its
    /// `lines` is 1: min-content = the whole row, see [`Self::para`]).
    fn row(&mut self, raw: &str, ts: &TextStyle, (lead, trail): (f32, f32), wrap: Option<f32>, single: bool) -> Content {
        let w = lead + self.line(raw, ts) + trail;
        let used = match wrap {
            None => w,
            Some(x) if x <= 0.0 && single => w,
            Some(x) if x <= 0.0 => lead + trail,
            Some(x) => w.min(x),
        };
        (used, ts.line_height, Some(self.line_baseline(ts)))
    }

    /// Round 4 (fixtures/text-runs.json): a Text's runs (the Markdown span
    /// machinery, one paragraph) and drop cap, as [`crate::paint::rich_text`]
    /// paints them.
    fn rich_text(&mut self, leaf: &LeafRequest, wrap: Option<f32>) -> Content {
        use crate::paint::rich_text as rt;
        let ts = leaf.text_style;
        let Some(spans) = rt::rich_spans(leaf.props, ts.text_transform.as_deref()) else { return (0.0, ts.line_height, None) };
        let styles = MdStyles::resolve(self.theme, self.mode, rt::spec_of(ts), &rt::style_props());
        let inlines = rt::measure_inlines(&spans.runs);
        let cap = spans.cap.as_ref().map(|(cap, lines)| {
            let (font, size) = rt::cap_font(self.fonts.family(ts.font_family.as_deref()), cap, ts, *lines);
            let mut s = self.shaper();
            let w = s.line_width(&cap.text, &font, size);
            self.shaped += s.calls;
            (w + crate::paint::parts::spacing(self.theme, eui_core::text_runs::DROP_CAP_GAP_TOKEN), *lines)
        });
        let baseline = self.line_baseline(ts);
        let clamp = leaf.lines.filter(|n| *n > 0).map(|n| n as usize);
        let rtl = false;
        let mut s = self.shaper();
        let out = match wrap {
            None => {
                let w = rt::intrinsic(&inlines, &styles, cap, false, &mut s);
                (w, rt::flow(&inlines, &styles, w, cap, rtl, &mut s).height)
            }
            Some(w) if w <= 0.0 => {
                let w = rt::intrinsic(&inlines, &styles, cap, true, &mut s);
                (w, rt::flow(&inlines, &styles, w, cap, rtl, &mut s).height)
            }
            Some(w) => (w, rt::flow(&inlines, &styles, w, cap, rtl, &mut s).height),
        };
        self.shaped += s.calls;
        let h = match clamp {
            Some(n) => out.1.min(n as f32 * ts.line_height),
            None => out.1,
        }
        .max(ts.line_height);
        (self.text_width(out.0), h, Some(baseline))
    }

    fn markdown(&mut self, leaf: &LeafRequest, wrap: Option<f32>) -> Content {
        let text = str_prop(leaf.props, "text");
        let parsed = markdown::parse_for(self.fonts.host.as_ref(), text, self.cx);
        let options = self.fonts.host.markdown_options_for(text, self.cx);
        // #VAPP-258: the host's hooks, asked as the painter asks them (chips
        // change widths, attachments and sized images change heights).
        let blocks = markdown::hosted(self.fonts.host.as_ref(), &parsed, self.cx).unwrap_or(parsed);
        let ts = leaf.text_style;
        let body = TextSpec { size: ts.font_size, line_height: ts.line_height, weight: ts.font_weight, family: ts.font_family.clone() };
        let styles = MdStyles::resolve(self.theme, self.mode, body, &markdown::density_props(leaf.props, options.chat)).imaged(&options, f32::from(self.window.viewport_size().height));
        let line_height = styles.body.line_height;
        let clamp = num_prop(leaf.props, "lines").filter(|n| *n > 0.0).map(|n| n as usize);
        let mut s = self.shaper();
        // The chips sized for the width laid out at (the painter does the same).
        let at = |w: Option<f32>, s: &mut Shaper| markdown::size_chips(&blocks, &styles, w, s);
        let out = match wrap {
            None => {
                let free = at(None, &mut s);
                let w = markdown::max_content_width(free.as_deref().unwrap_or(&blocks), &styles, &mut s);
                let sized = at(Some(w), &mut s);
                (w, markdown::layout(sized.as_deref().unwrap_or(&blocks), &styles, w, &mut s).clamped_height(clamp, line_height))
            }
            Some(w) if w <= 0.0 => {
                let free = at(None, &mut s);
                let w = markdown::min_content_width(free.as_deref().unwrap_or(&blocks), &styles, &mut s);
                let sized = at(Some(w), &mut s);
                (w, markdown::layout(sized.as_deref().unwrap_or(&blocks), &styles, w, &mut s).clamped_height(clamp, line_height))
            }
            Some(w) => {
                let sized = at(Some(w), &mut s);
                (w, markdown::layout(sized.as_deref().unwrap_or(&blocks), &styles, w, &mut s).clamped_height(clamp, line_height))
            }
        };
        self.shaped += s.calls;
        // An inline paragraph's type, the Text's, sets the first baseline.
        let inline_ts = markdown::inline_variant(leaf.props).map(|_| {
            let mut t = ts.clone();
            t.font_size = styles.body.size;
            t.line_height = styles.body.line_height;
            t.font_weight = styles.body.weight;
            t.font_family = styles.body.family.clone();
            t
        });
        let baseline = Some(self.line_baseline(inline_ts.as_ref().unwrap_or(ts)));
        (out.0, out.1.max(if blocks.is_empty() { 0.0 } else { line_height }), baseline)
    }

    fn button(&mut self, leaf: &LeafRequest, component: &str) -> Content {
        let props = leaf.props;
        let ts = leaf.text_style;
        let label = str_prop(props, "label");
        let loading = props.get("loading").and_then(Value::as_bool) == Some(true);
        let has_icon = has(props, "icon") || loading;
        let icon_only = matches!(str_prop(props, "size"), "icon" | "icon-xs") || str_prop(props, "variant") == "fab"; // #EXP-1837
        let icon = if has_icon || icon_only { px_prop(&self.part(component, "icon", props, &[]), "width").unwrap_or_else(|| control(self.theme, "iconSm", 16.0)) } else { 0.0 };
        let label_w = if icon_only || label.is_empty() { 0.0 } else { self.line(label, ts) };
        let gap = if has_icon && label_w > 0.0 { leaf.control.gap } else { 0.0 };
        let mut w = if has_icon || icon_only { icon } else { 0.0 } + gap + label_w;
        // EXP-1259: the pending state (the spinner + `pendingLabel`) never
        // narrows the button below its idle width, nor clips the word.
        let pending = str_prop(props, "pendingLabel");
        if loading && !icon_only && !pending.is_empty() {
            let pending_w = icon + leaf.control.gap + self.line(pending, ts);
            w = w.max(pending_w);
        }
        let h = ts.line_height.max(if has_icon { icon } else { 0.0 });
        let baseline = (label_w > 0.0).then(|| (h - ts.line_height) / 2.0 + self.line_baseline(ts));
        (w, h, baseline)
    }

    /// Image / Video (round 2 §7): max-content `mediaIntrinsicWidth`,
    /// min-content 0, height = width / `aspectRatio` (default
    /// `mediaAspectRatio`); `width`/`height` props are fixed. The core gives
    /// the box the same ratio, so a stretched box keeps it.
    fn media(&self, props: &Map<String, Value>, wrap: Option<f32>) -> (f32, f32) {
        let intrinsic = eui_core::layout::MEDIA_INTRINSIC_WIDTH as f32;
        let ratio = num_prop(props, "aspectRatio").map(|r| r as f32).filter(|r| *r > 0.0).unwrap_or(eui_core::layout::MEDIA_ASPECT_RATIO as f32);
        let fixed_w = match len_of(props.get("width")) {
            Some(Len::Px(w)) => Some(w),
            _ => None,
        };
        let fixed_h = match len_of(props.get("height")) {
            Some(Len::Px(h)) => Some(h),
            _ => None,
        };
        let w = match (fixed_w, wrap) {
            (Some(w), _) => w,
            (None, None) => intrinsic,
            (None, Some(x)) if x <= 0.0 => 0.0,
            (None, Some(x)) => x,
        };
        let h = fixed_h.unwrap_or((if w > 0.0 { w } else { intrinsic }) / ratio);
        (w, h)
    }

    fn skeleton(&self, props: &Map<String, Value>, wrap: Option<f32>) -> (f32, f32) {
        let w = match (len_of(props.get("width")), wrap) {
            (Some(Len::Px(w)), _) => w,
            (Some(Len::Percent(p)), Some(x)) if x > 0.0 => x * p / 100.0,
            (Some(Len::Percent(_)), Some(_)) => 0.0,
            (Some(Len::Percent(_)) | None, None) => 240.0,
            (None, Some(x)) if x > 0.0 => x,
            (None, Some(_)) => 0.0,
        };
        let h = match len_of(props.get("height")) {
            Some(Len::Px(h)) => h,
            _ => 16.0,
        };
        (w, h)
    }

    fn chart(&mut self, leaf: &LeafRequest, wrap: Option<f32>) -> (f32, f32) {
        let props = leaf.props;
        let ts = leaf.text_style;
        let kind = str_prop(props, "kind");
        let w = match wrap {
            None if kind == "sparkline" => 120.0,
            None => 320.0,
            Some(x) if x <= 0.0 => 0.0,
            Some(x) => x,
        };
        let mut h = num_prop(props, "height").unwrap_or(if kind == "sparkline" { 32.0 } else { 200.0 }) as f32;
        let gap = spacing(self.theme, "xs");
        if !str_prop(props, "title").is_empty() {
            h += ts.line_height + gap;
        }
        if !chart_legend(props).is_empty() {
            let legend = self.part("Chart", "legend", props, &[]);
            h += px_prop(&legend, "lineHeight").unwrap_or(16.0) + gap;
        }
        (w, h)
    }

    /// The composer: its LIVE text wrapped at the field width, clamped to
    /// the field's min height and 200 px, plus the send bar.
    fn composer(&mut self, leaf: &LeafRequest, wrap: Option<f32>) -> (f32, f32) {
        let props = leaf.props;
        let ts = leaf.text_style;
        let field = self.part("Composer", "field", props, &[]);
        let fs = px_prop(&field, "fontSize").unwrap_or(ts.font_size);
        let lh = px_prop(&field, "lineHeight").unwrap_or(ts.line_height);
        let min_h = px_prop(&field, "minHeight").unwrap_or(lh);
        let send = px_prop(&self.part("Composer", "send", props, &[]), "height").unwrap_or_else(|| control(self.theme, "buttonIcon", 36.0));
        let gap = leaf.control.gap;
        let live = self.live.get(leaf.id).cloned();
        let value = live.unwrap_or_else(|| str_prop(props, "value").to_string());
        let field_ts = TextStyle { font_size: fs, line_height: lh, ..ts.clone() };
        let w = match wrap {
            None => 320.0,
            Some(x) if x <= 0.0 => 120.0,
            Some(x) => x,
        };
        // #EXP-1762: `flat` = one row; the field wraps at the width the send
        // disc (and the attach control) leave (the core already took the
        // slots' width off `wrap`), the row is the taller of field and disc.
        let flat = str_prop(props, "layout") == "flat";
        let fw = if flat {
            let att = if props.get("attachments").and_then(Value::as_bool) == Some(true) { eui_core::measure::COMPOSER_ATTACH_W + gap } else { 0.0 };
            (w - send - gap - att).max(1.0)
        } else {
            w.max(1.0)
        };
        let th = if value.is_empty() {
            let text = str_prop(props, "placeholder").to_string();
            // An empty field (no placeholder either) is one line tall.
            // #EXP-2696: the field draws its placeholder UNWRAPPED (one
            // line per hard line, clipped at the field's edge), so a long
            // one never grows the box: a narrow reply stays one line.
            let text = if text.is_empty() { " ".to_string() } else { text };
            self.para(&text, &field_ts, None, None).1
        } else {
            // The typed text: the field's own rows (a long URL or hash
            // wraps by character, as the Textarea draws it), at the width
            // its text has (#EXP-2442).
            let font = self.fonts.for_style(&field_ts);
            let mut s = self.shaper();
            let rows = s.field_lines(&value, &font, fs, field_text_width(fw)).len();
            self.shaped += s.calls;
            // #EXP-2442: every row at the editor's own line height.
            rows as f32 * editor_line_height(f32::from(self.window.rem_size()))
        };
        if flat {
            // The field's text starts its recipe's paddingTop below the row's
            // top (composerSlots `field`): the row grows past the disc once
            // the padding and the lines are taller.
            let pad = px_prop(&field, "paddingTop").unwrap_or(0.0) + px_prop(&field, "paddingBottom").unwrap_or(0.0);
            return (w, (th + pad).clamp(min_h, 200.0).max(send));
        }
        (w, th.clamp(min_h, 200.0) + gap + send)
    }

    /// A Textarea field: `rows` lines, or (autosize) its live text's
    /// wrapped lines clamped to `rows..maxRows`.
    fn textarea(&mut self, leaf: &LeafRequest, inner: Option<f32>) -> (f32, f32) {
        let props = leaf.props;
        let ts = leaf.text_style;
        let rows = num_prop(props, "rows").unwrap_or(3.0).max(1.0) as f32;
        let w = 160.0;
        if props.get("autosize").and_then(Value::as_bool) != Some(true) {
            return (w, rows * ts.line_height);
        }
        let value = self.live.get(leaf.id).cloned().unwrap_or_else(|| str_prop(props, "value").to_string());
        let max = num_prop(props, "maxRows").map(|m| m as f32).unwrap_or(f32::INFINITY);
        // An intrinsic pass (no width yet) counts the hard lines only: a
        // guessed wrap width would grow the rows the real width never needs.
        let at = inner.filter(|x| *x > 0.0);
        let font = self.fonts.for_style(ts);
        let mut s = self.shaper();
        let lines = match at {
            Some(at) => s.field_lines(&value, &font, ts.font_size, at).len(),
            None => value.split('\n').count(),
        } as f32;
        self.shaped += s.calls;
        (w, lines.max(rows).min(max.max(rows)) * ts.line_height)
    }

    /// A host-owned one-line field: its text (or placeholder) + a caret.
    fn inline_field(&mut self, leaf: &LeafRequest) -> Content {
        let props = leaf.props;
        let typed = self.live.get(leaf.id).cloned().unwrap_or_else(|| str_prop(props, "text").to_string());
        let value = if typed.is_empty() { display_text(props.get("value")) } else { typed };
        let ph = str_prop(props, "placeholder").to_string();
        // The host's text input paints without tracking (an editable field
        // has no per-glyph spacing): measured the same.
        let ts = &TextStyle { letter_spacing: None, ..leaf.text_style.clone() };
        let w = self.line(&value, ts).max(self.line(&ph, ts)) + 2.0;
        let icon = if leaf.part == Some("search") && has(props, "icon") { 16.0 + 8.0 } else { 0.0 };
        (w.max(24.0) + icon, ts.line_height, Some(self.line_baseline(ts)))
    }

    /// A `bar` Segmented (round 3, the old TabBar): `$control.tabBar` tall,
    /// each item a COLUMN (icon over a caption label) sharing the width; its
    /// min-content width = the widest of icon and label per item.
    fn segmented_bar(&mut self, leaf: &LeafRequest) -> (f32, f32) {
        let items = leaf.props.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        // VAPP-164: the selected caption paints in the `Segmented/label`
        // selected weight; measure every caption at the heavier of the two
        // so a selection never needs more room than was measured.
        let mut ts = bar_caption(self.theme, self.mode, leaf.text_style);
        let selected = self.part("Segmented", "label", leaf.props, &["selected".to_string()]);
        if let Some(w) = selected.get("fontWeight").and_then(Value::as_u64) {
            ts.font_weight = ts.font_weight.max(w as u16);
        }
        let icon = control(self.theme, "iconMd", 20.0);
        let pad = spacing(self.theme, "xs");
        let mut w = 0.0;
        for it in &items {
            let label = display_text(it.get("label"));
            let lw = if label.is_empty() { 0.0 } else { self.line(&label, &ts) };
            let iw = if it.get("icon").and_then(Value::as_str).is_some() { icon } else { 0.0 };
            w += lw.max(iw) + 2.0 * pad;
        }
        // #EXP-2696: `$control.tabBar` is the bar's BORDER box (the web's
        // `height`); a padded bar (the exponential theme's 4) holds its
        // items inside it.
        (w, (control(self.theme, "tabBar", 56.0) - insets(&leaf.control).1).max(0.0))
    }

    fn segmented(&mut self, leaf: &LeafRequest) -> (f32, f32) {
        let props = leaf.props;
        // VAPP-162 §3: a vertical `bar` = THE rail (the core gives it
        // `items × tabBar`; its width is the root recipe's, 72).
        if eui_core::segmented::is_rail(props) {
            let tab_bar = control(self.theme, "tabBar", 56.0);
            let w = px_prop(&self.part("Segmented", "root", props, &[]), "width").unwrap_or(72.0);
            // #EXP-2696: the recipe's width is the rail's BORDER box (the
            // web's); the answer is the content the core pads around.
            let (ih, iv) = insets(&leaf.control);
            return ((w - ih).max(0.0), (eui_core::segmented::rail_height(props, tab_bar) - iv).max(0.0));
        }
        if str_prop(props, "variant") == "bar" {
            return self.segmented_bar(leaf);
        }
        let items = props.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
        let item = self.part("Segmented", "item", props, &[]);
        let pad = px_prop(&item, "paddingHorizontal").or_else(|| px_prop(&item, "padding")).unwrap_or(12.0);
        let border = px_prop(&item, "borderWidth").unwrap_or(0.0);
        let h = px_prop(&item, "height").unwrap_or(36.0);
        let ts = segmented_item_text(&item, leaf.text_style);
        let gap = leaf.control.gap;
        // Icon ↔ label: the `Segmented/item` recipe's gap (none = 0, as the web).
        let item_gap = px_prop(&item, "gap").unwrap_or(0.0);
        let mut widths = Vec::with_capacity(items.len());
        for it in &items {
            let label = display_text(it.get("label"));
            let has_icon = it.get("icon").and_then(Value::as_str).is_some();
            let lw = if label.is_empty() { 0.0 } else { self.line(&label, &ts) };
            let iw = if has_icon { 16.0 } else { 0.0 };
            let inner_gap = if has_icon && lw > 0.0 { item_gap } else { 0.0 };
            widths.push(2.0 * (pad + border) + iw + inner_gap + lw);
        }
        let n = widths.len() as f32;
        let gaps = (n - 1.0).max(0.0) * gap;
        // VAPP-162 §3: `orientation: vertical` stacks the segments top to
        // bottom (the widest sets the width).
        if eui_core::segmented::is_vertical(props) {
            return (widths.iter().copied().fold(0.0, f32::max), n * h + gaps);
        }
        (widths.iter().sum::<f32>() + gaps, h)
    }

    /// A part recipe's text style (a QrCode label, a QrScanner hint).
    fn part_text(&self, component: &str, part: &str, props: &Map<String, Value>, base: &TextStyle) -> TextStyle {
        let p = self.part(component, part, props, &[]);
        TextStyle {
            font_size: px_prop(&p, "fontSize").unwrap_or(12.0),
            line_height: px_prop(&p, "lineHeight").unwrap_or(16.0),
            font_weight: p.get("fontWeight").and_then(Value::as_u64).map(|w| w as u16).unwrap_or(400),
            font_family: p.get("fontFamily").and_then(Value::as_str).map(str::to_string).or_else(|| base.font_family.clone()),
            letter_spacing: None,
            text_transform: None,
            font_style: None,
            font_variant_numeric: None,
        }
    }

    /// VAPP-162 §6 QrCode: the `size` px plate, then (with a label) the
    /// root gap and the label wrapped no narrower than the plate.
    fn qr_code(&mut self, leaf: &LeafRequest, inner: Option<f32>) -> (f32, f32) {
        let size = crate::paint::qr::qr_size(leaf.props);
        let label = str_prop(leaf.props, "label");
        if label.is_empty() {
            return (size, size);
        }
        let ts = self.part_text("QrCode", "label", leaf.props, leaf.text_style);
        let gap = if leaf.control.gap > 0.0 { leaf.control.gap } else { eui_core::qr_code::QR_CODE.label_gap as f32 };
        let (lw, lh, _) = self.para(label, &ts, Some(inner.map_or(size, |w| w.max(size))), None);
        (size.max(lw), size + gap + lh)
    }

    /// VAPP-162 §7 QrScanner: the square viewfinder as wide as the box up
    /// to maxWidth (max-content and min-content = maxWidth), then (with a
    /// hint) the root gap and the hint.
    fn qr_scanner(&mut self, leaf: &LeafRequest, inner: Option<f32>) -> (f32, f32) {
        // A fixed width (the author's `style.width`, the control box) wins:
        // the core asks max- and min-content with no wrap (SwiftUI, Compose).
        let fixed = leaf.control.width.map(|w| (w - insets(&leaf.control).0).max(0.0));
        let edge = match fixed.or(inner) {
            Some(w) if w > 0.0 => crate::paint::qr::viewfinder_edge(w),
            _ => crate::paint::qr::QR_SCANNER.max_width,
        };
        let hint = str_prop(leaf.props, "hint");
        if hint.is_empty() {
            return (edge, edge);
        }
        let ts = self.part_text("QrScanner", "hint", leaf.props, leaf.text_style);
        let gap = if leaf.control.gap > 0.0 { leaf.control.gap } else { crate::paint::qr::QR_SCANNER.hint_gap };
        let (_, hh, _) = self.para(hint, &ts, Some(fixed.or(inner).filter(|w| *w > 0.0).unwrap_or(edge).max(edge)), None);
        (edge, edge + gap + hh)
    }

    /// A picker trigger (Select / DatePicker / DateRangePicker / TimePicker):
    /// the core's `text` + its glyph, content-sized (round 2 §7: only text
    /// fields have the 160 px intrinsic width).
    fn trigger(&mut self, leaf: &LeafRequest) -> Content {
        let ts = leaf.text_style;
        let text = str_prop(leaf.props, "text");
        let text = if text.is_empty() { str_prop(leaf.props, "placeholder") } else { text };
        if leaf.component == "Select" {
            return self.select_trigger(leaf, text);
        }
        let gap = leaf.control.gap.max(spacing(self.theme, "sm"));
        let w = self.line(text, ts) + gap + 16.0;
        (w, ts.line_height, Some(self.line_baseline(ts)))
    }

    /// #EXP-1629: a Select trigger as `natives::select_trigger` paints it:
    /// [label, gap] value, gap, chevron (the recipes' gap and glyph size).
    fn select_trigger(&mut self, leaf: &LeafRequest, text: &str) -> Content {
        let ts = leaf.text_style;
        let gap = if leaf.control.gap > 0.0 { leaf.control.gap } else { spacing(self.theme, "sm") };
        let chevron = self.part("Select", "chevron", leaf.props, &[]);
        let glyph = px_prop(&chevron, "width").or_else(|| px_prop(&chevron, "height")).unwrap_or(16.0);
        // #EXP-2668: a `readOnly` trigger has no chevron.
        let read_only = leaf.props.get("readOnly").and_then(Value::as_bool) == Some(true);
        let mut w = self.line(text, ts) + if read_only { 0.0 } else { gap + glyph };
        // #EXP-1629: a `button`'s picked-option glyph.
        if !str_prop(leaf.props, "valueIcon").is_empty() {
            let picked = self.part("Select", "valueIcon", leaf.props, &[]);
            w += px_prop(&picked, "width").or_else(|| px_prop(&picked, "height")).unwrap_or(16.0) + gap;
        }
        // #EXP-1629: the `value` part's `marginTop` lifts the text off the
        // centre and shortens the box by as much (an `inline` trigger: the
        // IDE ghost button's label, half a point high).
        let lift = px_prop(&self.part("Select", "value", leaf.props, &[]), "marginTop").unwrap_or(0.0);
        let mut h = if lift != 0.0 { (ts.line_height + lift).max(glyph) } else { ts.line_height };
        let label = str_prop(leaf.props, "label");
        if str_prop(leaf.props, "triggerVariant") == "row" && !label.is_empty() {
            let lts = self.part_text("Select", "label", leaf.props, ts);
            w += self.line(label, &lts) + gap;
            h = h.max(lts.line_height);
        }
        (w, h, Some(self.line_baseline(ts) + lift))
    }

    /// One leaf at one border-box wrap width: `(width, height, baseline)`.
    pub fn measure_leaf(&mut self, leaf: &LeafRequest, wrap: Option<f32>) -> (f32, f32, Option<f32>) {
        self.calls += 1;
        let c = leaf.control;
        let inner = inner_wrap(wrap, &c);
        let props = leaf.props;
        let ts = leaf.text_style;
        let owner = leaf.component;
        let plain = |(w, h): (f32, f32)| (w, h, None);
        let content: Content = match (leaf.component, leaf.part) {
            ("Extension", _) => return (0.0, 0.0, None),
            _ if is_inline_field(leaf.component, leaf.part) => self.inline_field(leaf),
            ("Select" | "DatePicker" | "DateRangePicker" | "TimePicker", Some("trigger")) => self.trigger(leaf),
            // Round 4 (fixtures/text-runs.json): runs and the drop cap.
            // #EXP-2224: a part too (SearchList's marked label).
            ("Text", _) if crate::paint::rich_text::rich_spans(props, ts.text_transform.as_deref()).is_some() => self.rich_text(leaf, inner),
            ("Text", part) => {
                let count_w = props.get("count").or_else(|| props.get("trailing")).map(|v| display_text(Some(v))).filter(|s| !s.is_empty()).map(|s| self.line(&s, ts)).unwrap_or(0.0);
                // #EXP-1778: a `button` menu row's check: its recipe width.
                let count_w = if props.get("checkSlot").and_then(Value::as_str) == Some("chosen") { px_prop(&self.part("Select", "check", &serde_json::Map::from_iter([("triggerVariant".to_string(), Value::from("button"))]), &[]), "width").unwrap_or(16.0) } else { count_w };
                let chrome = text_chrome(leaf.owner_component.unwrap_or(owner), part, props, c.gap, count_w);
                let shown = display_text(props.get("text"));
                let raw = shown.as_str();
                if chrome != (0.0, 0.0) {
                    self.row(raw, ts, chrome, inner, leaf.lines == Some(1))
                } else if part == Some("lineNumber") {
                    // Every number as wide as the widest (`digits`), so the
                    // code column stays put past line 9.
                    let digits = num_prop(props, "digits").unwrap_or(1.0).max(1.0) as usize;
                    let (w, h, b) = self.para(raw, ts, None, Some(1));
                    (w.max(self.line(&"0".repeat(digits), ts)), h, b)
                } else if part == Some("cell") && str_prop(props, "cellType") == "boolean" {
                    (16.0, ts.line_height, None)
                } else if part == Some("cell") && str_prop(props, "cellType") == "badge" {
                    let (w, h, b) = self.para(raw, &TextStyle { font_size: (ts.font_size - 2.0).max(10.0), ..ts.clone() }, None, Some(1));
                    (w + 16.0, h.max(ts.line_height), b)
                } else if tabular_text(leaf.id, leaf.owner_component, part) {
                    let font = with_tabular_nums(self.fonts.for_style(ts));
                    self.para_in(raw, ts, &font, inner, leaf.lines)
                } else {
                    self.para(raw, ts, inner, leaf.lines)
                }
            }
            ("Markdown", _) => self.markdown(leaf, inner),
            ("Button" | "Toggle", _) => self.button(leaf, owner),
            ("Link", _) => {
                let label = str_or(props, "label", str_prop(props, "href"));
                let w = self.line(&label, ts);
                (w, ts.line_height, Some(self.line_baseline(ts)))
            }
            ("Icon", _) => plain((16.0, 16.0)),
            ("Avatar", _) => plain((32.0, 32.0)),
            ("Image" | "Video", _) => plain(self.media(props, inner)),
            // EXP-1586: as wide as offered, height by the picture's ratio
            // (the core's `width: 100%` + `aspectRatio` decide in a flow).
            ("ZoomableImage", _) => {
                let w = match inner {
                    None => eui_core::layout::MEDIA_INTRINSIC_WIDTH as f32,
                    Some(x) => x.max(0.0),
                };
                plain((w, w / eui_core::layout_tree::zoomable_aspect_ratio(props) as f32))
            }
            // EXP-1604: the composition's px size, shrinking to the offered
            // width with its aspect (the core's `width` + `maxWidth` +
            // `aspectRatio` decide in a flow); a `src` animation: none.
            ("Motion", _) => match eui_core::layout_tree::motion_size(props) {
                Some((cw, ch)) => {
                    let w = inner.map_or(cw as f32, |x| x.max(0.0).min(cw as f32));
                    plain((w, w * (ch / cw) as f32))
                }
                None => plain((0.0, 0.0)),
            },
            ("AudioPlayer", _) => {
                let title = str_prop(props, "title");
                // Round 2 §7: the title line + `$spacing.xs` + a controls
                // row of `AudioPlayer/controls` height (`$control.row`).
                let track = if title.is_empty() { 0.0 } else { ts.line_height + spacing(self.theme, "xs") };
                let controls = px_prop(&self.part("AudioPlayer", "controls", props, &[]), "height").unwrap_or_else(|| control(self.theme, "row", 40.0));
                // #FEED-324 `size: compact`: the play control and the clock
                // only, sized to them: 2 + 28 + 8 + the clock's reserved
                // text (12 px) + 10; no title line.
                if str_prop(props, "size") == "compact" {
                    let clock = crate::paint::natives::audio_compact_clock(num_prop(props, "durationMs"));
                    let small = TextStyle { font_size: 12.0, line_height: 16.0, font_weight: 400, ..ts.clone() };
                    let w = 2.0 + 28.0 + 8.0 + self.line(&clock, &small).ceil() + 10.0;
                    plain((inner.filter(|x| *x > 0.0).map_or(w, |x| w.min(x)), controls))
                } else {
                    let w = match inner {
                        None => 300.0,
                        Some(x) if x <= 0.0 => 160.0,
                        Some(x) => x,
                    };
                    plain((w, track + controls))
                }
            }
            ("Spinner", _) => plain((20.0, 20.0)),
            ("Ring", _) => plain((32.0, 32.0)),
            // #FEED-232: one line of the label (the core's `text`, tabular
            // figures by its style); the recipe adds the padding, height and
            // minimum width.
            ("CountBadge", _) => {
                let label = display_text(props.get("text"));
                (self.line(&label, ts), ts.line_height, Some(self.line_baseline(ts)))
            }
            ("Skeleton", _) => plain(self.skeleton(props, inner)),
            ("Chart", _) => plain(self.chart(leaf, inner)),
            // #EXP-2204: a LogLines fills the width it is offered (the core
            // sets its height: toolbar + maxLines lines); a JobGraph is its
            // graph's box (the list: the rows, as wide as offered).
            ("LogLines", None) => plain((inner.filter(|w| *w > 0.0).unwrap_or(320.0), 0.0)),
            ("JobGraph", None) => {
                let compact = props.get("compact").and_then(Value::as_bool) == Some(true);
                let l = eui_core::job_graph::job_graph_layout(props.get("jobs"), compact, &eui_core::job_graph::JOB_GRAPH);
                let w = if compact { inner.filter(|w| *w > 0.0).unwrap_or(320.0) } else { l.width as f32 };
                plain((w, l.height as f32))
            }
            // #EDE-358: a Diff fills the width it is offered (the core sets
            // its height: header + rows); a Graph is its layout's box.
            ("Diff", None) => plain((inner.filter(|w| *w > 0.0).unwrap_or(320.0), 0.0)),
            ("Graph", None) => {
                let compact = props.get("compact").and_then(Value::as_bool) == Some(true);
                let l = eui_core::graph::graph_layout(props.get("nodes"), props.get("edges"), props.get("orientation"), compact, &eui_core::graph::GRAPH);
                plain((l.width as f32, l.height as f32))
            }
            ("Composer", _) => plain(self.composer(leaf, inner)),
            // depth × `treeGuideColumn` wide; no height of its own (it
            // stretches to its row, round 2 §7).
            ("TreeGuides", _) => {
                let depth = num_prop(props, "depth").unwrap_or(0.0).max(0.0) as f32;
                plain((depth * eui_core::layout::TREE_GUIDE_COLUMN as f32, 0.0))
            }
            ("Segmented", _) => plain(self.segmented(leaf)),
            ("QrCode", _) => plain(self.qr_code(leaf, inner)),
            ("QrScanner", _) => plain(self.qr_scanner(leaf, inner)),
            ("Unknown", _) => {
                let label = self.part("Unknown", "label", props, &[]);
                let lts = TextStyle {
                    font_size: px_prop(&label, "fontSize").unwrap_or(12.0),
                    line_height: px_prop(&label, "lineHeight").unwrap_or(16.0),
                    font_weight: 400,
                    font_family: label.get("fontFamily").and_then(Value::as_str).map(str::to_string),
                    ..Default::default()
                };
                let text = unknown_label(props, leaf.component);
                self.para(&text, &lts, inner, None)
            }
            // The dots row: the `Carousel/indicator` recipe sizes each DOT,
            // never the row (so no border box around it).
            ("Box", Some("indicator")) => {
                // #EXP-2293: the selected dot may be wider (a capsule).
                let n = num_prop(props, "count").unwrap_or(0.0).max(0.0) as f32;
                let dot_props = self.part("Carousel", "indicator", props, &[]);
                let dot = px_prop(&dot_props, "width").unwrap_or(8.0);
                let dot_h = px_prop(&dot_props, "height").unwrap_or(dot);
                let current = px_prop(&self.part("Carousel", "indicator", props, &["selected".to_string()]), "width").unwrap_or(dot);
                let gap = spacing(self.theme, "xs");
                let dots = if n > 0.0 { (n - 1.0) * dot + current } else { 0.0 };
                return (dots + (n - 1.0).max(0.0) * gap, dot_h, None);
            }
            // #EXP-1629: a `row` field leads with its label (+ the gap).
            ("Input", Some("field")) if str_prop(props, "variant") == "row" && !str_prop(props, "label").is_empty() => {
                let lts = self.part_text("Input", "label", props, ts);
                let gap = if leaf.control.gap > 0.0 { leaf.control.gap } else { spacing(self.theme, "md") };
                (self.line(str_prop(props, "label"), &lts) + gap + 160.0, ts.line_height.max(lts.line_height), Some(self.line_baseline(ts)))
            }
            ("Input", Some("field")) => (160.0, ts.line_height, Some(self.line_baseline(ts))),
            ("Textarea", Some("field")) => {
                let (w, h) = self.textarea(leaf, inner);
                (w, h, Some(self.line_baseline(ts)))
            }
            ("Checkbox", Some("box" | "checkbox")) | ("Radio", Some("dot")) => plain((16.0, 16.0)),
            ("Switch", Some("track")) => plain((32.0, 20.0)),
            ("Slider", Some("track")) => {
                let thumb = px_prop(&self.part("Slider", "thumb", props, &[]), "height").unwrap_or_else(|| control(self.theme, "slider", 16.0));
                plain((160.0, thumb))
            }
            // Geometry mode (no theme): every native is ONE measured leaf.
            ("Input" | "Select" | "DatePicker" | "NumberField" | "TimePicker" | "DateRangePicker" | "ChipInput", None) => (160.0, 36.0, None),
            ("Textarea", None) => plain((160.0, 72.0)),
            ("Switch", None) => plain((44.0, 24.0)),
            ("Checkbox" | "Radio", None) => plain((16.0, 16.0)),
            ("Slider", None) => plain((160.0, 16.0)),
            ("Table", None) => {
                let rows = props.get("rows").and_then(Value::as_array).map(Vec::len).unwrap_or(0) as f32;
                plain((inner.filter(|w| *w > 0.0).unwrap_or(320.0), (rows + 1.0) * 36.0))
            }
            ("CodeBlock", None) => {
                let code = str_prop(props, "code");
                let mono = TextStyle { font_family: Some("ui-monospace".into()), ..ts.clone() };
                self.para(code, &mono, None, None)
            }
            ("FileUpload", None) => plain((240.0, 96.0)),
            _ => plain((0.0, 0.0)),
        };
        let (w, h) = border_box((content.0, content.1), &c);
        let baseline = content.2.map(|b| {
            let fixed = c.height.is_some_and(|fh| (fh - (content.1 + insets(&c).1)).abs() > 0.5);
            if fixed || matches!(leaf.part, Some("trigger" | "field" | "input" | "search")) || matches!(leaf.component, "Button" | "Toggle") {
                // A control centres its line in its box.
                ((h - content.1) / 2.0).max(0.0) + b
            } else {
                top_inset(&c) + b
            }
        });
        (w, h, baseline)
    }

    fn extension(&mut self, leaf: &LeafRequest, wrap: Option<f32>) -> Option<(f32, f32)> {
        let Some(kind) = self.kinds.get(leaf.id).cloned() else {
            self.unknown_extensions.push(leaf.index);
            return None;
        };
        let painter = self.painters.get(&kind)?.clone();
        painter.measure(leaf, wrap, self.window, self.cx)
    }

    fn answer(&mut self, leaf: &LeafRequest, wrap: Option<f32>) -> (f32, f32, Option<f32>) {
        // #EDE-65: an Embed is as wide as its slot and as tall as its
        // nested surface at that width.
        if leaf.component == "Embed" && leaf.part.is_none() {
            self.calls += 1;
            let Some((embeds, spawn)) = self.embeds else { return (0.0, 0.0, None) };
            let surface = leaf.props.get("surface").cloned().unwrap_or(Value::Null);
            let (w, h) = spawn.measure(embeds, leaf.id, &surface, wrap, self.window, self.cx);
            return (w, h, None);
        }
        if leaf.component == "Extension" {
            self.calls += 1;
            let (w, h) = self.extension(leaf, wrap).unwrap_or((0.0, 0.0));
            return (w, h, None);
        }
        self.measure_leaf(leaf, wrap)
    }
}

fn str_or(props: &Map<String, Value>, key: &str, fallback: &str) -> String {
    match props.get(key).and_then(Value::as_str) {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => fallback.to_string(),
    }
}

/// The text of the `Unknown` placeholder.
pub fn unknown_label(props: &Map<String, Value>, component: &str) -> String {
    let lead = eui_core::strings::default_string("unknownComponent").unwrap_or("Unknown component");
    format!("{lead} {}", str_or(props, "component", component))
}

impl Measure for GpuiMeasure<'_> {
    fn measure_id(&self) -> u64 {
        self.identity
    }

    fn measure_intrinsics(&mut self, leaves: &[LeafRequest]) -> Vec<Intrinsics> {
        leaves
            .iter()
            .map(|leaf| {
                let (max_w, h, baseline) = self.answer(leaf, None);
                let (min_w, _, _) = self.answer(leaf, Some(0.0));
                Intrinsics { min_content_width: min_w.min(max_w), max_content_width: max_w, height_at_max_content: h, baseline }
            })
            .collect()
    }

    fn measure_heights(&mut self, leaves: &[LeafRequest], requests: &[HeightRequest]) -> Vec<f32> {
        requests.iter().map(|r| leaves.iter().find(|l| l.index == r.index).map(|leaf| self.answer(leaf, Some(r.width)).1).unwrap_or(0.0)).collect()
    }
}

/// #EXP-2442: gpui-base's text element keeps this margin right of a soft-
/// wrapped line (`input::base::element::RIGHT_MARGIN`, not exported).
const EDITOR_RIGHT_MARGIN: f32 = 10.0;

/// #EXP-2442: the width a Composer field `field_w` wide wraps its text at:
/// gpui-component's multi-line editor insets its text by `input_px` on both
/// sides, and gpui-base wraps [`EDITOR_RIGHT_MARGIN`] short of that. Measured
/// at the whole field width (and at the recipe's line height, see
/// [`editor_line_height`]), the composer stayed rows short and its last rows
/// drew below its frame.
pub(crate) fn field_text_width(field_w: f32) -> f32 {
    (field_w - 2.0 * f32::from(gpui_component::Size::Medium.input_px()) - EDITOR_RIGHT_MARGIN).max(1.0)
}

/// #EXP-2442: the line height gpui-component's editor draws a Composer's
/// rows at (`Input`'s `LINE_HEIGHT`, 1.25 rem), whatever the recipe's
/// `lineHeight`: the rows the composer grows by.
pub(crate) fn editor_line_height(rem: f32) -> f32 {
    1.25 * rem
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// #PERF-34: the families only one OS ships.
    const MAC_ONLY: [&str; 7] = ["SF Mono", "Menlo", "Monaco", "New York", "PingFang SC", "Hiragino Sans", "Apple Color Emoji"];
    const WINDOWS_ONLY: [&str; 4] = ["Consolas", "Microsoft YaHei", "Segoe UI", "Segoe UI Emoji"];
    const PLATFORMS: [FontPlatform; 3] = [FontPlatform::Mac, FontPlatform::Windows, FontPlatform::Linux];

    fn families(p: FontPlatform) -> Vec<&'static str> {
        p.sans_fallbacks().iter().chain(p.mono_candidates()).chain(p.serif_candidates()).copied().collect()
    }

    #[test]
    fn fonts_each_platform_names_only_its_own_families() {
        for p in PLATFORMS {
            for family in families(p) {
                if p != FontPlatform::Mac {
                    assert!(!MAC_ONLY.contains(&family), "{p:?} looks up the macOS family {family}");
                }
                if p != FontPlatform::Windows {
                    assert!(!WINDOWS_ONLY.contains(&family), "{p:?} looks up the Windows family {family}");
                }
            }
        }
        assert!(!FontPlatform::Windows.sans_fallbacks().contains(&".SystemUIFont"), "gpui's alias is no DirectWrite family");
        for p in PLATFORMS {
            assert_eq!(p.sans_fallbacks().first(), Some(&INTER_SYMBOLS_FAMILY), "{p:?}: Inter Symbols first");
        }
    }

    /// The lists before #PERF-34 (one for every OS).
    const OLD_MONO: [&str; 9] = ["SF Mono", "Menlo", "Monaco", "Consolas", "JetBrains Mono", "DejaVu Sans Mono", "Liberation Mono", "Noto Sans Mono", "Courier New"];
    const OLD_SERIF: [&str; 6] = ["New York", "Georgia", "Times New Roman", "DejaVu Serif", "Liberation Serif", "Noto Serif"];

    fn pick<'a>(list: &[&'a str], has: &[&str]) -> Option<&'a str> {
        list.iter().copied().find(|f| has.contains(f))
    }

    #[test]
    fn fonts_each_platform_keeps_its_first_choice() {
        // Each new list is the old one in the same order, minus families
        // the platform lacks: a machine picks what it picked before.
        for p in PLATFORMS {
            for (new, old) in [(p.mono_candidates(), &OLD_MONO[..]), (p.serif_candidates(), &OLD_SERIF[..])] {
                let mut at = 0;
                for family in new {
                    at += old[at..].iter().position(|f| f == family).unwrap_or_else(|| panic!("{p:?}: {family} is new or out of order")) + 1;
                }
            }
        }
        // What a stock install of each has.
        let mac = ["Menlo", "Monaco", "Courier New", "New York", "Georgia", "Times New Roman"];
        let windows = ["Consolas", "Courier New", "Georgia", "Times New Roman"];
        let linux = ["DejaVu Sans Mono", "Liberation Mono", "DejaVu Serif", "Liberation Serif"];
        for (p, has) in [(FontPlatform::Mac, &mac[..]), (FontPlatform::Windows, &windows[..]), (FontPlatform::Linux, &linux[..])] {
            assert_eq!(pick(p.mono_candidates(), has), pick(&OLD_MONO, has), "{p:?} mono");
            assert_eq!(pick(p.serif_candidates(), has), pick(&OLD_SERIF, has), "{p:?} serif");
        }
        assert_eq!(pick(FontPlatform::Windows.mono_candidates(), &windows), Some("Consolas"));
        assert_eq!(pick(FontPlatform::Mac.mono_candidates(), &mac), Some("Menlo"));
    }

    const GPUI_LAST_RESORT: [&str; 10] = [".ZedMono", ".ZedSans", "Helvetica", "Segoe UI", "Ubuntu", "Adwaita Sans", "Cantarell", "Noto Sans", "DejaVu Sans", "Arial"];

    /// A text system with a fixed set of families that records every
    /// family the platform layer was asked for.
    struct Counting {
        has: Vec<&'static str>,
        asked: std::sync::Mutex<Vec<String>>,
    }

    impl gpui::PlatformTextSystem for Counting {
        fn add_fonts(&self, _: Vec<std::borrow::Cow<'static, [u8]>>) -> gpui::Result<()> {
            Ok(())
        }
        fn all_font_names(&self) -> Vec<String> {
            self.has.iter().map(|f| f.to_string()).collect()
        }
        fn font_id(&self, font: &Font) -> gpui::Result<gpui::FontId> {
            self.asked.lock().unwrap().push(font.family.to_string());
            match self.has.iter().position(|f| *f == &*font.family) {
                Some(at) => Ok(gpui::FontId(at)),
                None => Err(std::io::Error::other("missing").into()),
            }
        }
        fn font_metrics(&self, id: gpui::FontId) -> gpui::FontMetrics {
            gpui::NoopTextSystem.font_metrics(id)
        }
        fn typographic_bounds(&self, id: gpui::FontId, glyph: gpui::GlyphId) -> gpui::Result<gpui::Bounds<f32>> {
            gpui::NoopTextSystem.typographic_bounds(id, glyph)
        }
        fn advance(&self, id: gpui::FontId, glyph: gpui::GlyphId) -> gpui::Result<gpui::Size<f32>> {
            gpui::NoopTextSystem.advance(id, glyph)
        }
        fn glyph_for_char(&self, id: gpui::FontId, ch: char) -> Option<gpui::GlyphId> {
            gpui::NoopTextSystem.glyph_for_char(id, ch)
        }
        fn glyph_raster_bounds(&self, params: &gpui::RenderGlyphParams) -> gpui::Result<gpui::Bounds<gpui::DevicePixels>> {
            gpui::NoopTextSystem.glyph_raster_bounds(params)
        }
        fn rasterize_glyph(&self, params: &gpui::RenderGlyphParams, bounds: gpui::Bounds<gpui::DevicePixels>) -> gpui::Result<(gpui::Size<gpui::DevicePixels>, Vec<u8>)> {
            gpui::NoopTextSystem.rasterize_glyph(params, bounds)
        }
        fn layout_line(&self, text: &str, size: gpui::Pixels, runs: &[gpui::FontRun]) -> gpui::LineLayout {
            gpui::NoopTextSystem.layout_line(text, size, runs)
        }
        fn recommended_rendering_mode(&self, id: gpui::FontId, size: gpui::Pixels) -> gpui::TextRenderingMode {
            gpui::NoopTextSystem.recommended_rendering_mode(id, size)
        }
    }

    /// #PERF-34: a missing family is asked of the platform ONCE per process,
    /// never per frame or per surface, and only this platform's families
    /// are ever asked.
    #[test]
    fn fonts_resolve_a_family_once_not_per_frame() {
        // A stock install of this platform (gpui's own last resort included).
        let has: Vec<&'static str> = match FontPlatform::CURRENT {
            FontPlatform::Mac => vec!["Inter", "Menlo", "Helvetica", "Georgia"],
            FontPlatform::Windows => vec!["Inter", "Consolas", "Segoe UI", "Georgia"],
            FontPlatform::Linux => vec!["Inter", "DejaVu Sans Mono", "DejaVu Sans", "DejaVu Serif"],
        };
        let platform = Arc::new(Counting { has: has.clone(), asked: Default::default() });
        let text_system = Arc::new(TextSystem::new(platform.clone()));
        let frame = |fonts: &Fonts| {
            for weight in [400, 500, 600, 700] {
                for italic in [false, true] {
                    text_system.resolve_font(&fonts.font(Some("ui-monospace"), weight, italic));
                    text_system.resolve_font(&fonts.font(Some("ui-serif"), weight, italic));
                    text_system.resolve_font(&fonts.font(Some("Geist"), weight, italic));
                    text_system.resolve_font(&fonts.font(None, weight, italic));
                }
            }
        };
        let first = Fonts::new(Rc::new(crate::host::NoHost), None, text_system.clone());
        frame(&first);
        let asked_once = platform.asked.lock().unwrap().clone();
        assert!(!asked_once.is_empty());
        assert_eq!(first.mono, SharedString::from(has[1]), "the platform's own mono");
        for _ in 0..120 {
            frame(&first);
        }
        // A second surface (a new view) over the same text system.
        let second = Fonts::new(Rc::new(crate::host::NoHost), None, text_system.clone());
        for _ in 0..120 {
            frame(&second);
        }
        let asked = platform.asked.lock().unwrap().clone();
        assert_eq!(asked, asked_once, "no lookup after the first frame");
        let mut families = asked.clone();
        families.sort();
        families.dedup();
        for family in &families {
            let n = asked.iter().filter(|f| *f == family).count();
            assert!(n <= 9, "{family} asked {n} times (once per face at most)");
            // gpui's own last-resort stack (`TextSystem::new`) is gpui's.
            if GPUI_LAST_RESORT.contains(&family.as_str()) {
                continue;
            }
            if FontPlatform::CURRENT != FontPlatform::Mac {
                assert!(!MAC_ONLY.contains(&family.as_str()), "asked for the macOS family {family}");
            }
            if FontPlatform::CURRENT != FontPlatform::Windows {
                assert!(!WINDOWS_ONLY.contains(&family.as_str()), "asked for the Windows family {family}");
            }
        }
    }

    #[test]
    fn a_composer_wraps_its_text_inside_the_editor_insets() {
        // gpui-component's multi-line editor paddings (`set_editor_paddings`).
        assert_eq!(field_text_width(400.0), 370.0);
        assert_eq!(field_text_width(10.0), 1.0, "never below one pixel");
        assert_eq!(editor_line_height(16.0), 20.0, "gpui-component's 1.25 rem");
    }

    #[test]
    fn control_boxes_wrap_the_content() {
        let c = ControlBox { padding_horizontal: 16.0, padding_vertical: 0.0, padding: [0.0, 16.0, 0.0, 16.0], border_width: 1.0, gap: 8.0, min_width: Some(80.0), min_height: None, width: None, height: Some(36.0) };
        assert_eq!(insets(&c), (34.0, 2.0));
        assert_eq!(border_box((20.0, 20.0), &c), (80.0, 36.0));
        assert_eq!(border_box((100.0, 20.0), &c), (134.0, 36.0));
        assert_eq!(inner_wrap(Some(134.0), &c), Some(100.0));
        assert_eq!(inner_wrap(Some(0.0), &c), Some(0.0));
        assert_eq!(inner_wrap(None, &c), None);
        assert_eq!(border_box((10.0, 10.0), &ControlBox::default()), (10.0, 10.0));
        let uneven = ControlBox { padding: [2.0, 4.0, 6.0, 8.0], padding_horizontal: 6.0, padding_vertical: 4.0, ..Default::default() };
        assert_eq!(insets(&uneven), (12.0, 8.0));
        assert_eq!(top_inset(&uneven), 2.0);
    }

    #[test]
    fn a_paragraph_mark_takes_no_letter_spacing() {
        let marked = crate::text::with_paragraph_direction("⌘K", true);
        assert!(marked.starts_with('\u{200F}'), "an rtl node leads ⌘K with an RLM");
        assert_eq!(tracking_width(&marked, 1.0), tracking_width("⌘K", 1.0), "the mark reserves no letterSpacing");
    }

    #[test]
    fn lengths_parse() {
        assert_eq!(len_of(Some(&json!(12))), Some(Len::Px(12.0)));
        assert_eq!(len_of(Some(&json!("120px"))), Some(Len::Px(120.0)));
        assert_eq!(len_of(Some(&json!("50%"))), Some(Len::Percent(50.0)));
        assert_eq!(len_of(Some(&json!("auto"))), None);
        assert_eq!(len_of(None), None);
    }

    #[test]
    fn legends_follow_the_chart_kind() {
        let bar = json!({"kind": "bar", "series": [{"name": "Runs"}, {"name": "Fails"}]}).as_object().unwrap().clone();
        assert_eq!(chart_legend(&bar), ["Runs", "Fails"]);
        let single = json!({"kind": "line", "series": [{"name": "Runs"}]}).as_object().unwrap().clone();
        assert!(chart_legend(&single).is_empty());
        let pie = json!({"kind": "donut", "categories": ["a", "b"], "series": [{"values": [1, 2]}]}).as_object().unwrap().clone();
        assert_eq!(chart_legend(&pie), ["a", "b"]);
        let hidden = json!({"kind": "bar", "showLegend": false, "series": [{"name": "Runs"}, {"name": "Fails"}]}).as_object().unwrap().clone();
        assert!(chart_legend(&hidden).is_empty());
        let spark = json!({"kind": "sparkline", "series": [{"name": "a"}, {"name": "b"}]}).as_object().unwrap().clone();
        assert!(chart_legend(&spark).is_empty());
    }

    #[test]
    fn text_parts_reserve_their_chrome() {
        let tab = json!({"text": "Inbox", "icon": "nav-inbox", "count": 3}).as_object().unwrap().clone();
        assert_eq!(text_chrome("Tabs", Some("tab"), &tab, 4.0, 8.0), (20.0, 12.0), "icon + gap, gap + the plain count");
        let acc = json!({"text": "History", "count": 4}).as_object().unwrap().clone();
        assert_eq!(text_chrome("Accordion", Some("trigger"), &acc, 8.0, 7.0), (0.0, 8.0 + 7.0 + 16.0 + 8.0), "count, then the chevron");
        let item = json!({"text": "Open"}).as_object().unwrap().clone();
        assert_eq!(text_chrome("Select", Some("item"), &item, 8.0, 0.0), (0.0, 24.0), "the check slot is always reserved");
        assert_eq!(text_chrome("Text", None, &item, 8.0, 0.0), (0.0, 0.0));
        assert!(is_inline_field("NumberField", Some("input")));
        assert!(!is_inline_field("Input", Some("field")));
    }
}
