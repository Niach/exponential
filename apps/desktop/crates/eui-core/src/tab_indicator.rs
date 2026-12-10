//! #EXP-2696 (docs/round-10-contract.md §2, `fixtures/tab-indicator.json`;
//! the TS twin is packages/exponential-ui/src/tab-indicator.ts): THE sliding
//! selection of Tabs (every variant) and Segmented (every variant, `type:
//! single`): ONE `indicator` box behind the headers at the selected header's
//! box, wearing that header's `selected` recipe. A new target box is reached
//! by sliding from the box it SHOWS now over `$motion.standard` on
//! `$ease.standard`; reduced motion and the first paint = the target at once.
//!
//! The core builds a Tabs' `indicator` part (`layout_tree::containers`); a
//! Segmented is a painter leaf, so its painter draws the indicator inside the
//! leaf with these same rules.

use serde_json::Value;

use crate::types::Props;

/// A box in the list's own coordinates (px).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct IndicatorBox {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Whether a node of `component` with `props` draws the sliding indicator:
/// every Tabs, a Segmented unless `type: multiple`.
pub fn draws_indicator(component: &str, props: &Props) -> bool {
    match component {
        "Tabs" => true,
        "Segmented" => props.get("type").and_then(Value::as_str).unwrap_or("single") != "multiple",
        _ => false,
    }
}

/// The header part the indicator sits on: a strip's `item` (the tab plus
/// its ×), else the `tab` (Tabs) or the `item` (Segmented).
pub fn indicator_header_part(component: &str, variant: Option<&str>) -> &'static str {
    if component == "Segmented" || variant == Some("strip") {
        "item"
    } else {
        "tab"
    }
}

/// The indicator's box `elapsed_ms` into a slide from `from` (what it
/// showed) to `to` over `duration_ms` on `easing` (a CSS cubic bezier).
/// `from` None (the first paint), `reduced` or a zero duration = `to`.
pub fn indicator_at(from: Option<IndicatorBox>, to: IndicatorBox, elapsed_ms: f64, duration_ms: f64, easing: [f64; 4], reduced: bool) -> IndicatorBox {
    let Some(from) = from else { return to };
    if reduced || duration_ms <= 0.0 || elapsed_ms >= duration_ms {
        return to;
    }
    let p = crate::animation::cubic_bezier(easing, elapsed_ms.max(0.0) / duration_ms);
    let lerp = |a: f64, b: f64| a + (b - a) * p;
    IndicatorBox { x: lerp(from.x, to.x), y: lerp(from.y, to.y), w: lerp(from.w, to.w), h: lerp(from.h, to.h) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn segmented_multiple_draws_none() {
        let props = json!({"type": "multiple"}).as_object().unwrap().clone();
        assert!(!draws_indicator("Segmented", &props));
        assert!(draws_indicator("Segmented", &Props::new()));
        assert!(draws_indicator("Tabs", &props));
        assert_eq!(indicator_header_part("Tabs", Some("strip")), "item");
        assert_eq!(indicator_header_part("Tabs", Some("quiet")), "tab");
    }
}
