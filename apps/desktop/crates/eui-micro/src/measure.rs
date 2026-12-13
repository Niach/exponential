//! The micro measurer: text leaves measure with the baked fonts (logical
//! px = device px / [`SCALE`]); every other leaf keeps eui-core's fixed
//! boxes (its recipe sizes).

use eui_core::measure::{DirectMeasureWithBaseline, FixedMeasure, LeafRequest};

use crate::assets::Assets;
use crate::display::SCALE;
use crate::text;

/// Components whose measured content is their text.
pub fn is_text(component: &str) -> bool {
    component == "Text"
}

/// Leaves that show one label line inside their recipe's padding.
pub fn is_label(leaf: &LeafRequest) -> bool {
    !matches!(leaf.component, "Text" | "Icon" | "Ring" | "Spinner" | "Image" | "Avatar") && !leaf.display_text().is_empty()
}

/// `(width, height, first baseline)` in logical px at `wrap` (`None` =
/// max-content, `Some(0)` = min-content).
pub fn measure(assets: &Assets, leaf: &LeafRequest, wrap: Option<f32>) -> (f32, f32, Option<f32>) {
    let ts = leaf.text_style;
    let (fid, line_px) = text::face(assets, ts.font_size, ts.font_weight, ts.line_height);
    let font = assets.font(fid);
    let shown = text::prepare(font, &leaf.display_text(), ts.text_transform.as_deref());
    let c = leaf.control;
    if is_text(leaf.component) {
        let w_px = match wrap {
            Some(w) if w <= 0.0 => text::min_content(font, &shown),
            Some(w) => {
                let lines = text::wrap(font, &shown, Some((w * SCALE + 0.01).floor() as i32), leaf.lines);
                lines.iter().map(|l| text::width(font, l)).max().unwrap_or(0)
            }
            None => text::wrap(font, &shown, None, leaf.lines).iter().map(|l| text::width(font, l)).max().unwrap_or(0),
        };
        let lines = match wrap {
            Some(w) if w > 0.0 => text::wrap(font, &shown, Some((w * SCALE + 0.01).floor() as i32), leaf.lines).len(),
            _ => text::wrap(font, &shown, None, leaf.lines).len(),
        }
        .max(1);
        let h = (lines as i32 * line_px) as f32 / SCALE;
        let baseline = c.padding[0] + text::baseline_in(font, line_px) as f32 / SCALE;
        return (w_px as f32 / SCALE + c.padding[1] + c.padding[3], h + c.padding[0] + c.padding[2], Some(baseline));
    }
    if is_label(leaf) {
        let w = text::width(font, &shown) as f32 / SCALE + c.padding[1] + c.padding[3];
        let h = c.height.unwrap_or(line_px as f32 / SCALE + c.padding[0] + c.padding[2]).max(c.min_height.unwrap_or(0.0));
        let w = c.width.unwrap_or(w).max(c.min_width.unwrap_or(0.0));
        let baseline = (h - line_px as f32 / SCALE) / 2.0 + text::baseline_in(font, line_px) as f32 / SCALE;
        return (w, h, Some(baseline));
    }
    let fixed = FixedMeasure::default();
    let (w, h) = fixed.intrinsic(leaf);
    (w, h, fixed.baseline(leaf, h))
}

/// The measurer a [`eui_core::surface::Surface::layout`] takes.
pub fn measurer(assets: &Assets) -> DirectMeasureWithBaseline<impl FnMut(&LeafRequest, Option<f32>) -> (f32, f32, Option<f32>) + '_> {
    DirectMeasureWithBaseline(move |leaf: &LeafRequest, wrap: Option<f32>| measure(assets, leaf, wrap), 0x6d69_6372_6f00 ^ assets.id as u64)
}
