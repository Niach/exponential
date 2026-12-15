//! #EDE-301: THE keyboard-focus recipe every renderer paints (the TS
//! reference `packages/exponential-ui/src/focus-recipe.ts`, locked by
//! `fixtures/focus-ring.json`, the `focus-ring` conformance suite).
//!
//! - The outline: [`WIDTH`] px solid, [`OFFSET`] px OUTSIDE the box, its outer
//!   corner radius = the box radius + offset + width (a square box stays
//!   square). Keyboard focus only: a pointer press, a programmatic focus or
//!   an autofocused field never rings; Tab always does. A text field keeps
//!   its own `strokeActive` edge for any focus; only Tab adds the outline.
//! - A list row (Row root, inside a clipping scroller) draws the same
//!   stroke INSIDE its edge (outer edge = the row).
//! - Colour: the theme's `ring` (a destructive Button: `destructive`); more
//!   contrast = [`CONTRAST_WIDTH`] px of `foreground`.
//! - A selected list row's active marker is separate: a [`MARKER_WIDTH`] px
//!   bar of `primary` on its leading edge (the right edge in rtl).
//! Width and offset are the recipe's, never a theme's.

use crate::theme::{Mode, ResolvedTheme};

pub const WIDTH: f32 = 1.0;
pub const OFFSET: f32 = 1.0;
pub const CONTRAST_WIDTH: f32 = 2.0;
pub const MARKER_WIDTH: f32 = 3.0;
pub const COLOR: &str = "ring";
pub const DESTRUCTIVE_COLOR: &str = "destructive";
pub const CONTRAST_COLOR: &str = "foreground";
pub const MARKER_COLOR: &str = "primary";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FocusTarget {
    Box,
    Button,
    ButtonDestructive,
    Field,
    Row,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FocusOrigin {
    Keyboard,
    Pointer,
    Autofocus,
    Program,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct FocusFrame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FocusInput {
    pub target: FocusTarget,
    /// How the focus arrived; `None` = not focused.
    pub origin: Option<FocusOrigin>,
    pub selected: bool,
    pub high_contrast: bool,
    pub rtl: bool,
    pub frame: FocusFrame,
    pub radius: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FocusOutline {
    /// The OUTER edge.
    pub frame: FocusFrame,
    /// The outer edge's corner radius (0 = square).
    pub radius: f32,
    pub stroke_width: f32,
    pub token: &'static str,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ActiveMarker {
    pub frame: FocusFrame,
    pub token: &'static str,
}

/// How far the outline's outer edge reaches past the box.
pub fn reach(high_contrast: bool) -> f32 {
    OFFSET + if high_contrast { CONTRAST_WIDTH } else { WIDTH }
}

/// The outline a focused control paints; `None` = none.
pub fn focus_outline(input: &FocusInput) -> Option<FocusOutline> {
    if input.origin != Some(FocusOrigin::Keyboard) {
        return None;
    }
    let stroke_width = if input.high_contrast { CONTRAST_WIDTH } else { WIDTH };
    // A list row sits in a clipping scroller: its outline is drawn inside.
    let r = if input.target == FocusTarget::Row { 0.0 } else { OFFSET + stroke_width };
    let f = input.frame;
    let token = if input.high_contrast {
        CONTRAST_COLOR
    } else if input.target == FocusTarget::ButtonDestructive {
        DESTRUCTIVE_COLOR
    } else {
        COLOR
    };
    Some(FocusOutline {
        frame: FocusFrame { x: f.x - r, y: f.y - r, width: f.width + 2.0 * r, height: f.height + 2.0 * r },
        radius: if input.radius > 0.0 { input.radius + r } else { 0.0 },
        stroke_width,
        token,
    })
}

/// A selected row's leading bar; `None` = none.
pub fn active_marker(input: &FocusInput) -> Option<ActiveMarker> {
    if input.target != FocusTarget::Row || !input.selected {
        return None;
    }
    let f = input.frame;
    let x = if input.rtl { f.x + f.width - MARKER_WIDTH } else { f.x };
    Some(ActiveMarker { frame: FocusFrame { x, y: f.y, width: MARKER_WIDTH, height: f.height }, token: MARKER_COLOR })
}

fn rgba(hex: &str) -> Option<[f32; 4]> {
    let h = hex.strip_prefix('#')?;
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok().map(|v| v as f32);
    match h.len() {
        6 => Some([byte(0)?, byte(2)?, byte(4)?, 1.0]),
        8 => Some([byte(0)?, byte(2)?, byte(4)?, byte(6)? / 255.0]),
        _ => None,
    }
}

/// A theme colour of a mode as opaque `#rrggbb`, an alpha fill composited
/// over the mode's `background` (as the fixture resolves it).
pub fn opaque_theme_color(theme: &ResolvedTheme, mode: Mode, token: &str) -> Option<String> {
    let table = &theme.modes.get(mode).color;
    let ground = table.get("background").and_then(|c| rgba(c)).unwrap_or([255.0, 255.0, 255.0, 1.0]);
    let c = rgba(table.get(token)?)?;
    let a = c[3];
    let mix = |i: usize| (c[i] * a + ground[i] * (1.0 - a)).round().clamp(0.0, 255.0) as u8;
    Some(format!("#{:02x}{:02x}{:02x}", mix(0), mix(1), mix(2)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_only_and_the_marker_is_separate() {
        let frame = FocusFrame { x: 0.0, y: 0.0, width: 10.0, height: 10.0 };
        let base = FocusInput { target: FocusTarget::Field, origin: Some(FocusOrigin::Autofocus), selected: false, high_contrast: false, rtl: false, frame, radius: 4.0 };
        assert!(focus_outline(&base).is_none());
        let o = focus_outline(&FocusInput { target: FocusTarget::Button, origin: Some(FocusOrigin::Keyboard), ..base }).unwrap();
        assert_eq!((o.frame.x, o.frame.width, o.radius, o.stroke_width, o.token), (-2.0, 14.0, 6.0, 1.0, "ring"));
        let m = active_marker(&FocusInput { target: FocusTarget::Row, selected: true, rtl: true, ..base }).unwrap();
        assert_eq!((m.frame.x, m.frame.width), (7.0, 3.0));
    }
}
