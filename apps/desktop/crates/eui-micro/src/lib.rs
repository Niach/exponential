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

pub mod assets;
pub mod cbor;
pub mod display;
pub mod fixtures;
pub mod measure;
pub mod render;
pub mod text;
pub mod wire;

#[cfg(feature = "raster")]
pub mod raster;

#[cfg(feature = "gen")]
pub mod gen;

use std::sync::Arc;

use eui_core::conditions::FormFactor;
use eui_core::surface::{Surface, SurfaceOptions};
use eui_core::theme::{Mode, ResolvedTheme};

use crate::assets::Assets;
use crate::display::{DisplayList, Rect, LOGICAL, SCALE};

/// `https://ui.exponential.at/catalogs/core-micro/v1`
pub use eui_core::catalog::CORE_MICRO_CATALOG_ID;

/// One screen's surface and its wire state (the last frame sent).
pub struct MicroSurface {
    surface: Surface,
    assets: &'static Assets,
    sent: Option<DisplayList>,
    frame: u16,
    animates: bool,
    limit: usize,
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
        surface.set_viewport(LOGICAL, LOGICAL, None);
        surface.set_pointer(false, false);
        // #EXP-2764: content inset into the circle, centred.
        surface.set_root_safe_inset(Some(display::SAFE_INSET));
        MicroSurface { surface, assets, sent: None, frame: 0, animates: false, limit: wire::MAX_MESSAGE }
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
        let out = self.surface.layout(&mut measure::measurer(self.assets));
        let (list, animates) = render::display_list(&mut self.surface, &out, self.assets, t_ms);
        self.animates = animates;
        list
    }

    /// Whether the last frame had something moving: keep calling
    /// [`Self::frame`] (≈ 15 fps) while it does.
    pub fn animates(&self) -> bool {
        self.animates
    }

    /// The DISPLAY messages for the frame at `t_ms`: a keyframe after
    /// [`Self::reset`] (or the first time), else the diff against the last
    /// frame sent; empty when nothing changed.
    pub fn frame(&mut self, t_ms: f64) -> Vec<Vec<u8>> {
        let list = self.display_list(t_ms);
        let (rects, key) = match &self.sent {
            None => (vec![Rect::SCREEN], true),
            Some(prev) => (wire::dirty(prev, &list), false),
        };
        if rects.is_empty() {
            return Vec::new();
        }
        self.frame = self.frame.wrapping_add(1);
        let out = wire::messages(&list, &rects, key, self.frame, self.assets.id, self.limit).iter().map(wire::encode).collect();
        self.sent = Some(list);
        out
    }

    /// A message ceiling below [`wire::MAX_MESSAGE`] (a smaller link).
    pub fn set_max_message(&mut self, limit: usize) {
        self.limit = limit.clamp(64, wire::MAX_MESSAGE);
    }

    /// Forget what the screen shows: the next frame is a keyframe (a
    /// reconnect, the ARC asking for one after a lost part).
    pub fn reset(&mut self) {
        self.sent = None;
    }
}
