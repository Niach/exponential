//! Text on the micro target: the phone measures, breaks and truncates every
//! line with the baked advances, then sends finished lines. The painter
//! never breaks a line; it only draws glyphs.

use crate::assets::{Assets, Font, ELLIPSIS, REPLACEMENT};

/// `s` in the baked charset: a missing character becomes `?`, a transform
/// (`uppercase | lowercase | capitalize`) applies first.
pub fn prepare(font: &Font, s: &str, transform: Option<&str>) -> String {
    let s = match transform {
        Some("uppercase") => s.to_uppercase(),
        Some("lowercase") => s.to_lowercase(),
        Some("capitalize") => {
            let mut out = String::with_capacity(s.len());
            let mut start = true;
            for c in s.chars() {
                if start && c.is_alphabetic() {
                    out.extend(c.to_uppercase());
                } else {
                    out.push(c);
                }
                start = c.is_whitespace();
            }
            out
        }
        _ => s.to_string(),
    };
    s.chars().map(|c| if c == '\n' || font.glyph(c).is_some() { c } else { REPLACEMENT }).collect()
}

/// The pen advance of a run, device px.
pub fn width(font: &Font, s: &str) -> i32 {
    s.chars().map(|c| font.advance(c)).sum()
}

/// The widest unbreakable word (min-content), device px.
pub fn min_content(font: &Font, s: &str) -> i32 {
    s.split(|c: char| c == ' ' || c == '\n').map(|w| width(font, w)).max().unwrap_or(0)
}

/// `s` cut to fit `max` px with an ellipsis (whole characters).
pub fn truncate(font: &Font, s: &str, max: i32) -> String {
    if width(font, s) <= max {
        return s.to_string();
    }
    let room = max - font.advance(ELLIPSIS);
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let a = font.advance(c);
        if w + a > room {
            break;
        }
        out.push(c);
        w += a;
    }
    let trimmed = out.trim_end().to_string();
    format!("{trimmed}{ELLIPSIS}")
}

/// Greedy line breaking at spaces (a word wider than the line breaks
/// between characters), hard breaks at `\n`; `max_lines` keeps the first
/// lines and ends the last kept one with an ellipsis. `max = None` = one
/// line per paragraph.
pub fn wrap(font: &Font, s: &str, max: Option<i32>, max_lines: Option<u32>) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for para in s.split('\n') {
        let Some(max) = max else {
            lines.push(para.to_string());
            continue;
        };
        let mut line = String::new();
        let mut line_w = 0;
        for word in para.split(' ') {
            let ww = width(font, word);
            let space = if line.is_empty() { 0 } else { font.advance(' ') };
            if !line.is_empty() && line_w + space + ww > max {
                lines.push(std::mem::take(&mut line));
                line_w = 0;
            }
            if !line.is_empty() {
                line.push(' ');
                line_w += font.advance(' ');
            }
            if ww > max && line.is_empty() {
                // Break the word itself.
                for c in word.chars() {
                    let a = font.advance(c);
                    if !line.is_empty() && line_w + a > max {
                        lines.push(std::mem::take(&mut line));
                        line_w = 0;
                    }
                    line.push(c);
                    line_w += a;
                }
            } else {
                line.push_str(word);
                line_w += ww;
            }
        }
        lines.push(line);
    }
    if let Some(n) = max_lines.filter(|n| *n > 0).map(|n| n as usize) {
        if lines.len() > n {
            let rest = lines[n - 1..].join(" ");
            lines.truncate(n - 1);
            let limit = max.unwrap_or(i32::MAX);
            let mut last = truncate(font, &rest, limit);
            if !last.ends_with(ELLIPSIS) {
                last.push(ELLIPSIS);
            }
            lines.push(last);
        }
    }
    if let Some(max) = max {
        for l in &mut lines {
            if width(font, l) > max {
                *l = truncate(font, l, max);
            }
        }
    }
    lines
}

/// Where a line's baseline sits in a `line_px` line box: CSS half-leading.
pub fn baseline_in(font: &Font, line_px: i32) -> i32 {
    let content = font.ascent as i32 + font.descent as i32;
    (line_px - content).div_euclid(2) + font.ascent as i32
}

/// A text style → (font id, line height px).
pub fn face(assets: &Assets, size: f32, weight: u16, line_height: f32) -> (u8, i32) {
    let id = assets.font_for(size, weight);
    (id, (line_height * crate::display::SCALE).round() as i32)
}
