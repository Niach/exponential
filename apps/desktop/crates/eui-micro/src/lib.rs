//! # genUI micro target (#CHRM-4)
//!
//! A microcontroller screen cannot run eui-core, so the phone does: it
//! reduces and lays out a `core-micro` surface at the screen's size, turns
//! the placed nodes into a flat [`display::DisplayList`] and sends it as
//! CBOR [`wire`] messages: a keyframe first, then dirty-rectangle diffs.
//! The firmware painter replays them with the baked [`assets`] (bitmap
//! fonts, icons) and never sees the catalog, the theme or a layout.
//!
//! The spec is `packages/exponential-ui/docs/micro-display.md`; the
//! fixtures are `fixtures/micro-specimens.json` (the surfaces) and
//! `fixtures/micro-display.json` (wire vectors); the reference goldens
//! (`raster`, tiny-skia) are `packages/exponential-ui/micro/goldens/`.
//!
//! ```no_run
//! use eui_micro::MicroSurface;
//! let mut screen = MicroSurface::new(eui_micro::assets::Assets::embedded());
//! # let messages: Vec<serde_json::Value> = vec![];
//! for m in &messages {
//!     screen.surface_mut().apply(m).ok();
//! }
//! for message in screen.frame(0.0) {
//!     // write `message` as one DISPLAY (0x06) link message
//! }
//! ```
//!
//! The default screen is round, 466 × 466 device px;
//! [`MicroSurface::set_screen`] takes any other.
//!
//! With [`MicroSurface::set_input`] the messages also say what a tap can
//! hit, and [`MicroSurface::tap`] runs one.

pub mod assets;
pub mod cbor;
pub mod display;
pub mod fixtures;
pub mod input;
pub mod measure;
pub mod picture;
pub mod render;
pub mod text;
pub mod wire;

#[cfg(feature = "raster")]
pub mod raster;

#[cfg(feature = "gen")]
pub mod gen;

use std::collections::HashMap;
use std::num::NonZeroU32;
use std::sync::Arc;

use eui_core::conditions::FormFactor;
use eui_core::surface::{Surface, SurfaceOptions};
use eui_core::theme::{Mode, ResolvedTheme};

use crate::assets::Assets;
pub use crate::display::ScreenSpec;
use crate::display::{DisplayList, SCALE};
use crate::input::Target;
pub use crate::input::Tap;
pub use crate::picture::{Picture, Wanted};

/// `https://ui.exponential.at/catalogs/core-micro/v1`
pub use eui_core::catalog::CORE_MICRO_CATALOG_ID;

/// One screen's surface and its wire state (the last frame sent).
pub struct MicroSurface {
    surface: Surface,
    screen: ScreenSpec,
    assets: &'static Assets,
    /// How many icons the screen has ([`MicroSurface::set_icons`]).
    icons: u16,
    sent: Option<DisplayList>,
    /// Frames sent so far; the wire carries its low 16 bits.
    frames: u64,
    /// The time of the last paint.
    t_ms: f64,
    animates: bool,
    limit: usize,
    /// The surface id of the input table (`None` = input is off).
    input: Option<NonZeroU32>,
    /// The functions every press of counts ([`MicroSurface::set_repeat`]).
    repeat: Vec<String>,
    shown: Option<Shown>,
    /// What became of each picture, by source and size (`None` = the screen
    /// paints none).
    pictures: Option<render::Pictures>,
    /// The pictures of the last paint.
    wanted: Vec<Wanted>,
}

/// What the last frame sent lets a tap hit. It outlives [`MicroSurface::reset`]:
/// a keyframe of the same content makes no tap stale.
struct Shown {
    targets: Vec<Target>,
    /// The frame (of `frames`) these targets came from.
    since: u64,
}

/// Lay `surface` out for `screen`.
fn fit(surface: &mut Surface, screen: ScreenSpec) {
    let (w, h) = screen.logical();
    surface.set_viewport(w, h, None);
    // #EXP-2764: content inset into the safe area, centred.
    surface.set_root_safe_inset(Some(screen.safe_inset()));
}

impl MicroSurface {
    /// A dark `exponential` surface on the core-micro catalog.
    pub fn new(assets: &'static Assets) -> MicroSurface {
        MicroSurface::with_theme(assets, eui_core::themes::builtin_theme("exponential"), Mode::Dark)
    }

    pub fn with_theme(assets: &'static Assets, theme: Option<Arc<ResolvedTheme>>, mode: Mode) -> MicroSurface {
        let mut surface = Surface::new("micro", SurfaceOptions { catalog_id: CORE_MICRO_CATALOG_ID.to_string(), theme, mode, ..SurfaceOptions::default() });
        surface.set_form_factor(Some(FormFactor::Phone));
        surface.set_pixel_snap(Some(SCALE));
        surface.set_pointer(false, false);
        let screen = ScreenSpec::DEFAULT;
        fit(&mut surface, screen);
        MicroSurface { surface, screen, assets, icons: assets::FIRST_ICONS, sent: None, frames: 0, t_ms: 0.0, animates: false, limit: wire::MAX_MESSAGE, input: None, repeat: Vec::new(), shown: None, pictures: None, wanted: Vec::new() }
    }

    /// The eui-core surface: apply A2UI messages, write data, send events.
    pub fn surface_mut(&mut self) -> &mut Surface {
        &mut self.surface
    }

    pub fn surface(&self) -> &Surface {
        &self.surface
    }

    pub fn assets(&self) -> &'static Assets {
        self.assets
    }

    /// Lay out and paint the current state at `t_ms` (a Spinner's turn, a
    /// VoiceWave's phase).
    pub fn display_list(&mut self, t_ms: f64) -> DisplayList {
        self.paint(t_ms).0
    }

    fn paint(&mut self, t_ms: f64) -> (DisplayList, Vec<Target>) {
        let out = self.surface.layout(&mut measure::measurer(self.assets));
        let render::Frame { list, animates, mut targets, wanted } = render::display_list(&mut self.surface, &out, self.assets, self.icons, self.screen, t_ms, self.input.is_some(), self.pictures.as_ref());
        self.animates = animates;
        self.wanted = wanted;
        self.t_ms = t_ms;
        for t in &mut targets {
            let call = t.action["action"]["functionCall"]["@call"].as_str();
            t.repeat = call.is_some_and(|f| self.repeat.iter().any(|r| r == f));
        }
        if let Some(id) = self.input {
            // A table can't be split: a tiny limit drops the last elements.
            while !targets.is_empty() && !wire::table_fits(&input::table(id.get(), &targets), self.limit) {
                targets.pop();
            }
        }
        (list, targets)
    }

    /// Whether the last frame had something moving: keep calling
    /// [`Self::frame`] (≈ 15 fps) while it does.
    pub fn animates(&self) -> bool {
        self.animates
    }

    /// The DISPLAY messages for the frame at `t_ms`: a keyframe after
    /// [`Self::reset`] (or the first time), else the diff against the last
    /// frame sent; empty when nothing changed. With input on, a keyframe
    /// carries the input table, and a diff does when the table changed.
    pub fn frame(&mut self, t_ms: f64) -> Vec<Vec<u8>> {
        let (list, targets) = self.paint(t_ms);
        let (rects, key) = match &self.sent {
            None => (vec![self.screen.rect()], true),
            Some(prev) => (wire::dirty(prev, &list), false),
        };
        let shown = self.shown.as_ref().map(|s| s.targets.as_slice());
        let table = self.input.filter(|_| key || !shown.is_some_and(|s| input::same_table(s, &targets))).map(|id| input::table(id.get(), &targets));
        if rects.is_empty() && table.is_none() {
            return Vec::new();
        }
        self.frames += 1;
        if self.input.is_some() {
            let since = match &self.shown {
                Some(s) if input::same_content(&s.targets, &targets) => s.since,
                _ => self.frames,
            };
            self.shown = Some(Shown { targets, since });
        }
        let out = wire::messages(&list, &rects, key, self.frames as u16, assets::WIRE_ID, self.limit, table).iter().map(wire::encode).collect();
        self.sent = Some(list);
        out
    }

    /// #ARC-43: lay out for this screen from now on; the default is
    /// [`ScreenSpec::DEFAULT`]. Another screen keeps the surface's data and
    /// state and the frame counter, makes the next frame a keyframe, and
    /// every tap on a frame from before it is [`Tap::Stale`]. The same one
    /// again changes nothing.
    pub fn set_screen(&mut self, screen: ScreenSpec) {
        if screen != self.screen {
            self.screen = screen;
            fit(&mut self.surface, screen);
            self.shown = None;
            self.reset();
        }
    }

    pub fn screen(&self) -> ScreenSpec {
        self.screen
    }

    /// How many icons the screen's pack has, as it reported; the default is
    /// [`assets::FIRST_ICONS`]. Any icon past it is sent as its stand-in
    /// ([`assets::STAND_INS`]).
    pub fn set_icons(&mut self, icons: u16) {
        self.icons = icons;
    }

    pub fn icons(&self) -> u16 {
        self.icons
    }

    /// Whether the screen paints pictures (`false`, the default: every Image
    /// shows its description as text, and [`Self::wanted`] is empty). Turning
    /// them off or on again forgets what became of each.
    pub fn set_pictures(&mut self, on: bool) {
        if on != self.pictures.is_some() {
            self.pictures = on.then(HashMap::new);
            self.wanted.clear();
        }
    }

    pub fn pictures(&self) -> bool {
        self.pictures.is_some()
    }

    /// The pictures the last painted frame shows (or waits for), each source
    /// and size once, in paint order. Tell what became of one with
    /// [`Self::set_picture`]; until then its place is a quiet plain area.
    pub fn wanted(&self) -> &[Wanted] {
        &self.wanted
    }

    /// Whether the last frame sent paints the picture `pic`.
    pub fn sent_picture(&self, pic: u32) -> bool {
        self.sent.as_ref().is_some_and(|list| list.items.iter().any(|item| matches!(item.op, display::Op::Image { pic: p, .. } if p == pic)))
    }

    /// What became of the picture `src` at `w` × `h` device px; the next
    /// [`Self::frame`] shows it.
    pub fn set_picture(&mut self, src: &str, w: i32, h: i32, picture: Picture) {
        if let Some(pictures) = &mut self.pictures {
            pictures.insert((src.to_string(), w, h), picture);
        }
    }

    /// Send input tables, as this surface id; `None` (what
    /// `NonZeroU32::new(0)` gives) = none, the default. Only for a screen
    /// that said it takes them: an older one rejects the message. A change
    /// makes the next frame a keyframe; the same id again changes nothing.
    /// Take a new id for every surface shown.
    pub fn set_input(&mut self, surface: Option<NonZeroU32>) {
        if surface != self.input {
            self.input = surface;
            self.shown = None;
            self.reset();
        }
    }

    /// Every press on an element that calls one of these functions counts by
    /// itself ("+1"): the device sends each at once. Only for what stores one
    /// entry per press and takes nothing unsaved from the screen, never for
    /// saving a form, approving or answering. None by default.
    pub fn set_repeat(&mut self, functions: Vec<String>) {
        self.repeat = functions;
    }

    /// A tap on element `el`, made while the screen showed `frame` of
    /// `surface`. [`Tap::Stale`] when that is another surface, or when the
    /// table or any element's painted content or action changed since `frame`,
    /// also when that change is not sent yet. Otherwise the node's `press`
    /// runs; send the next [`Self::frame`] after it.
    pub fn tap(&mut self, surface: u32, frame: u16, el: u16) -> Tap {
        let Some(since) = self.shown.as_ref().map(|s| s.since) else { return Tap::Stale };
        if self.input.map(NonZeroU32::get) != Some(surface) {
            return Tap::Stale;
        }
        // Counted back from the last frame, so a long animation that wraps
        // the u16 doesn't matter. Half the range and more = not yet sent.
        let age = (self.frames as u16).wrapping_sub(frame);
        if age >= 0x8000 || self.frames.checked_sub(age as u64).is_none_or(|f| f < since) {
            return Tap::Stale;
        }
        let animates = self.animates;
        let (_, now) = self.paint(self.t_ms);
        self.animates = animates;
        if !self.shown.as_ref().is_some_and(|s| input::same_content(&s.targets, &now)) {
            return Tap::Stale;
        }
        match now.get(el as usize) {
            Some(t) => Tap::Fired(self.surface.event(t.index, "press", None)),
            None => Tap::Stale,
        }
    }

    /// A message ceiling below [`wire::MAX_MESSAGE`] (a smaller link).
    pub fn set_max_message(&mut self, limit: usize) {
        self.limit = limit.clamp(64, wire::MAX_MESSAGE);
    }

    /// Forget what the screen shows: the next frame is a keyframe (a
    /// reconnect, the ARC asking for one after a lost part). The frame
    /// counter runs on, and a tap on what is still shown stays good.
    pub fn reset(&mut self) {
        self.sent = None;
    }
}
