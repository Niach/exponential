//! #EXP-2224 / #EXP-2227: the code font draws `!==` as THREE glyphs, `!`,
//! `=`, `=` (no ligature), through gpui's real Linux text system shaping the
//! desktop's bundled code face (JetBrains Mono, `assets/fonts`, which ligates
//! `!==` through `calt` by default). JetBrains Mono's ligatures keep the
//! glyph count (spacer glyphs), so the check compares glyph IDS against each
//! character shaped alone, and first proves the default features DO ligate
//! (else the test would pass on any face).

#![cfg(any(target_os = "linux", target_os = "freebsd"))]

use std::borrow::Cow;
use std::sync::Arc;

use gpui::{px, Font, FontStyle, FontWeight, GlyphId, PlatformTextSystem, SharedString, TextRun, TextSystem, WindowTextSystem};

const FAMILY: &str = "JetBrains Mono";

fn text_system() -> WindowTextSystem {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/JetBrainsMono-Regular.ttf");
    let bytes = std::fs::read(path).expect("the bundled JetBrains Mono");
    let platform = Arc::new(gpui_wgpu::CosmicTextSystem::new_without_system_fonts(FAMILY));
    platform.add_fonts(vec![Cow::Owned(bytes)]).expect("JetBrains Mono loads");
    WindowTextSystem::new(Arc::new(TextSystem::new(platform as Arc<dyn PlatformTextSystem>)))
}

fn glyphs(ts: &WindowTextSystem, text: &str, font: &Font) -> Vec<GlyphId> {
    let run = TextRun { len: text.len(), font: font.clone(), color: gpui::black(), background_color: None, underline: None, strikethrough: None };
    let line = ts.shape_line(SharedString::from(text.to_string()), px(14.0), &[run], None);
    line.runs.iter().flat_map(|r| r.glyphs.iter().map(|g| g.id)).collect()
}

#[test]
fn not_equal_equal_draws_three_plain_glyphs() {
    let ts = text_system();
    let plain = Font { family: FAMILY.into(), features: Default::default(), fallbacks: None, weight: FontWeight(400.0), style: FontStyle::Normal };
    let code = eui_gpui::measure::without_ligatures(plain.clone());
    let alone: Vec<GlyphId> = ["!", "=", "="].iter().flat_map(|ch| glyphs(&ts, ch, &code)).collect();
    assert_eq!(alone.len(), 3);
    // The face ligates `!==` with its default features …
    assert_ne!(glyphs(&ts, "!==", &plain), alone, "JetBrains Mono's default `calt` should ligate `!==`");
    // … and the code font paints the three characters' own glyphs.
    assert_eq!(glyphs(&ts, "!==", &code), alone, "the code font shapes `!==` as `!`, `=`, `=`");
    // The mono face genUI's font table hands the CodeBlock is the same.
    let fonts_code = eui_gpui::measure::without_ligatures(eui_gpui::measure::make_font(FAMILY.into(), 400));
    assert_eq!(glyphs(&ts, "!==", &fonts_code), alone);
}
