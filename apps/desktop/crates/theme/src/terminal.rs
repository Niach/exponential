//! Terminal ANSI palette + type metrics (masterplan-v3 §6.8 / §6.9).
//!
//! §6.8: `Color::Named(NamedColor)` maps through "the theme's `terminal_ansi_*`
//! token (black/red/green/yellow/blue/magenta/cyan/white + their bright
//! variants, plus foreground/background/cursor). These 16+ tokens live in the
//! `theme` crate, derived from the design-tokens (§04), so the terminal
//! matches the app chrome."
//!
//! Where a semantic design token exists (RED/GREEN/YELLOW/BLUE + the surface
//! tokens) the palette is token-locked. magenta/cyan have **no** design token
//! and no product surface (same situation as `ThemeColor`'s magenta/cyan —
//! see `exponential_dark()`); they are pinned here to the Tailwind shades the
//! token accents already come from (RED = red-500, GREEN = green-500, …), so
//! the six ANSI hues sit in one family: fuchsia-500 / cyan-500, bright at 400.
//!
//! The bright/dim variants are derived in HSL from the base tokens (bright =
//! lighter, dim = the xterm-style 2/3 attenuation), keeping every derived
//! color anchored to the token values.

use crate::tokens as t;
use gpui::Hsla;

/// Terminal cell line-height multiplier (§6.9's `theme.terminal_line_height`,
/// "e.g. 1.3").
pub const LINE_HEIGHT: f32 = 1.3;

/// Terminal font size in px.
///
/// Deliberately pinned at 13 while the UI rem moved to 14 (EXP-723): terminal
/// output is monospaced, line-dense and often 80+ columns wide, so it wants a
/// tighter cell than the chrome around it. This is NOT meant to track
/// [`crate::FONT_SIZE_PX`].
pub const FONT_SIZE: f32 = 13.0;

/// The bundled monospace family (§6.9 cell metrics / §3.2 "no runtime font
/// path"). The JetBrainsMono-*.ttf faces live in `apps/desktop/assets/fonts/`
/// (OFL-1.1, license alongside) and are registered by the app shell's
/// `load_embedded_fonts` with the Inter faces, so the family always resolves
/// inside a `.app`/AppImage.
pub const FONT_FAMILY: &str = "JetBrains Mono";

/// The resolved 16-color ANSI table + specials the terminal element paints
/// with (§6.8's color table). All `Hsla`, ready for gpui.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerminalPalette {
    /// Default foreground (`NamedColor::Foreground`).
    pub foreground: Hsla,
    /// Default background (`NamedColor::Background`) — also the element's
    /// clear color.
    pub background: Hsla,
    /// Cursor fill (`NamedColor::Cursor`); web caret parity = foreground.
    pub cursor: Hsla,
    /// Glyph color painted *inside* a block cursor (inverted).
    pub cursor_text: Hsla,
    /// Local selection band (mirrors the app-wide selection surface).
    pub selection: Hsla,
    /// ANSI 0–7 then bright 8–15.
    pub ansi: [Hsla; 16],
    /// `NamedColor::Dim*` (dim black..dim white).
    pub dim: [Hsla; 8],
    /// `NamedColor::BrightForeground`.
    pub bright_foreground: Hsla,
    /// `NamedColor::DimForeground`.
    pub dim_foreground: Hsla,
}

impl TerminalPalette {
    /// ANSI index 0..=15 → color (callers pass `NamedColor as usize` or the
    /// low half of `Color::Indexed`).
    pub fn ansi(&self, index: usize) -> Hsla {
        self.ansi[index.min(15)]
    }
}

/// Lighten toward white in HSL space (bright-variant derivation).
fn lighter(color: Hsla, amount: f32) -> Hsla {
    Hsla {
        l: (color.l + amount).min(1.0),
        ..color
    }
}

/// The xterm-style dim attenuation (2/3 lightness), matching the emulator's
/// own `default_color` dim math so on-screen and OSC-reported dims agree.
fn dimmed(color: Hsla) -> Hsla {
    Hsla {
        l: color.l * (2.0 / 3.0),
        ..color
    }
}

// No design token exists for magenta/cyan (documented intentional — see
// module docs). Tailwind fuchsia-500 / cyan-500 + their 400 brights, the same
// scale RED/GREEN/YELLOW/BLUE are drawn from.
const MAGENTA: crate::Token = crate::Token { dark: crate::Srgb8 { r: 0xd9, g: 0x46, b: 0xef, a: 0xff }, light: crate::Srgb8 { r: 0xa2, g: 0x1c, b: 0xaf, a: 0xff } }; // fuchsia-500 / 700
const BRIGHT_MAGENTA: crate::Token = crate::Token { dark: crate::Srgb8 { r: 0xe8, g: 0x79, b: 0xf9, a: 0xff }, light: crate::Srgb8 { r: 0x86, g: 0x19, b: 0x8f, a: 0xff } }; // fuchsia-400 / 800
const CYAN: crate::Token = crate::Token { dark: crate::Srgb8 { r: 0x06, g: 0xb6, b: 0xd4, a: 0xff }, light: crate::Srgb8 { r: 0x0e, g: 0x74, b: 0x90, a: 0xff } }; // cyan-500 / 700
const BRIGHT_CYAN: crate::Token = crate::Token { dark: crate::Srgb8 { r: 0x22, g: 0xd3, b: 0xee, a: 0xff }, light: crate::Srgb8 { r: 0x15, g: 0x5e, b: 0x75, a: 0xff } }; // cyan-400 / 800
// ANSI black: zinc-500, the mid grey RING used to be. #275 lifted RING to
// zinc-400, level with MUTED_FOREGROUND, so bright black lost its step above
// black; no token holds the mid grey any more.
const BLACK: crate::Srgb8 = crate::Srgb8 { r: 0x71, g: 0x71, b: 0x7a, a: 0xff }; // zinc-500

/// Build the Exponential terminal palette from the generated design tokens.
/// Pure — no gpui `App` required (unit-testable, §6.2).
pub fn terminal_palette() -> TerminalPalette {
    terminal_palette_in(crate::mode())
}

/// [`terminal_palette`] in either appearance. On the light ground the bright
/// variants step AWAY from white (darker), and ANSI white is a grey that shows.
pub fn terminal_palette_in(mode: crate::Mode) -> TerminalPalette {
    let light = mode == crate::Mode::Light;
    let token = |token: crate::Token| token.at(mode).to_hsla();
    // Dim = toward the ground: darker on dark, lighter on light.
    let dimmed = |color: Hsla| if light { lighter(color, (1.0 - color.l) / 3.0) } else { dimmed(color) };
    let brighter = |color: Hsla| if light { lighter(color, -0.08) } else { lighter(color, 0.08) };
    let foreground = token(t::FOREGROUND);
    // EXP-277: the terminal was the one opaque near-black (#0a0a0a) surface
    // left on the glass gradient — it read as a hole in the blended page.
    // Anchor it to the gradient's bottom stop instead (the dock sits at the
    // window bottom, so opaque #18181B blends near-seamlessly; translucency is
    // out — the element paints its background twice, so alpha would
    // double-composite).
    let background = token(t::glass::BACKGROUND_BOTTOM);

    // EXP-281: ANSI black must ACTUALLY stay visible on the near-black
    // background. SECONDARY (#262626) only managed 1.17:1 against the glass
    // bottom stop — effectively invisible — so black is zinc-500 (3.9:1)
    // and bright black steps up to the muted-foreground gray. Most dark terminal themes render ANSI black as a
    // dark-to-mid grey for exactly this reason; the guard test below asserts
    // the contrast ratio, not a lightness ordering.
    let black = BLACK.to_hsla();
    let bright_black = token(t::MUTED_FOREGROUND);
    let red = token(t::RED);
    let green = token(t::GREEN);
    let yellow = token(t::YELLOW);
    let blue = token(t::BLUE);
    let magenta = token(MAGENTA);
    let cyan = token(CYAN);
    // White < bright-white, mirroring the primary/foreground token pair.
    let white = if light { black } else { token(t::PRIMARY) };
    let bright_white = foreground;

    let ansi = [
        black,
        red,
        green,
        yellow,
        blue,
        magenta,
        cyan,
        white,
        bright_black,
        brighter(red),
        brighter(green),
        brighter(yellow),
        brighter(blue),
        token(BRIGHT_MAGENTA),
        token(BRIGHT_CYAN),
        bright_white,
    ];

    TerminalPalette {
        foreground,
        background,
        cursor: foreground,
        cursor_text: background,
        // Token-locked semantic BLUE at the same 0.3 alpha the app-wide
        // `ThemeColor::selection` uses (see exponential_dark()).
        selection: Hsla { a: 0.3, ..blue },
        ansi,
        dim: [
            dimmed(black),
            dimmed(red),
            dimmed(green),
            dimmed(yellow),
            dimmed(blue),
            dimmed(magenta),
            dimmed(cyan),
            dimmed(white),
        ],
        bright_foreground: bright_white,
        dim_foreground: dimmed(foreground),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_is_token_locked() {
        let p = terminal_palette();
        assert_eq!(p.foreground, t::FOREGROUND.to_hsla());
        // EXP-277: terminal blends with the glass gradient's bottom stop.
        assert_eq!(p.background, t::glass::BACKGROUND_BOTTOM.to_hsla());
        // EXP-281: black is the ring gray, bright black the muted-foreground
        // gray — SECONDARY was invisible (1.17:1) on the glass bottom stop.
        assert_eq!(p.ansi(0), BLACK.to_hsla());
        assert_eq!(p.ansi(8), t::MUTED_FOREGROUND.to_hsla());
        assert_eq!(p.ansi(1), t::RED.to_hsla());
        assert_eq!(p.ansi(2), t::GREEN.to_hsla());
        assert_eq!(p.ansi(3), t::YELLOW.to_hsla());
        assert_eq!(p.ansi(4), t::BLUE.to_hsla());
        assert_eq!(p.ansi(15), t::FOREGROUND.to_hsla());
    }

    #[test]
    fn bright_variants_are_lighter_dims_darker() {
        let p = terminal_palette();
        for base in 1..=4 {
            assert!(
                p.ansi(base + 8).l > p.ansi(base).l,
                "bright {base} must be lighter"
            );
            assert!(p.dim[base].l < p.ansi(base).l, "dim {base} must be darker");
        }
    }

    /// WCAG relative luminance (sRGB linearization + Rec. 709 weights).
    fn luminance(color: Hsla) -> f32 {
        fn linearize(c: f32) -> f32 {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        let rgba = gpui::Rgba::from(color);
        0.2126 * linearize(rgba.r) + 0.7152 * linearize(rgba.g) + 0.0722 * linearize(rgba.b)
    }

    /// WCAG contrast ratio, 1.0..=21.0.
    fn contrast_ratio(a: Hsla, b: Hsla) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn ansi_black_visible_on_background() {
        let p = terminal_palette();
        // EXP-281: assert what the name claims — a minimum WCAG contrast
        // ratio, not a lightness ordering (the old `l >` comparison passed at
        // an invisible 1.17:1). 3:1 is the WCAG floor for large text / UI.
        let black = contrast_ratio(p.ansi(0), p.background);
        assert!(
            black >= 3.0,
            "ANSI black must hit >=3:1 on the terminal background, got {black:.2}:1"
        );
        let bright_black = contrast_ratio(p.ansi(8), p.background);
        assert!(
            bright_black > black,
            "bright black ({bright_black:.2}:1) must out-contrast black ({black:.2}:1)"
        );
    }

    /// #EXP-2976: every colour a program can print reads on the light ground.
    #[test]
    fn the_light_palette_reads_on_paper() {
        let p = terminal_palette_in(crate::Mode::Light);
        for (index, color) in p.ansi.iter().enumerate() {
            let ratio = contrast_ratio(*color, p.background);
            assert!(ratio >= 3.0, "ansi {index} on light: {ratio:.2}");
        }
        assert!(contrast_ratio(p.foreground, p.background) >= 7.0);
    }

    #[test]
    fn out_of_range_index_clamps() {
        let p = terminal_palette();
        assert_eq!(p.ansi(99), p.ansi(15));
    }
}
