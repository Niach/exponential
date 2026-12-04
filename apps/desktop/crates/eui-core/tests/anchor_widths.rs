//! #EXP-2439: an anchored overlay closes when its anchor MOVES (#EXP-1739),
//! not when the host lays the surface out at two widths per frame (gpui
//! measures a centred, max-width page column at the unclamped width, then
//! lays it out at the clamped one: a Toolbar's trailing `…` sits elsewhere
//! at each, and its Menu closed the pass after it opened).

use std::collections::HashMap;

use eui_core::measure::FixedMeasure;
use eui_core::surface::{Surface, SurfaceOptions};
use eui_core::types::NestedNode;
use serde_json::{json, Value};

fn tree(above: bool) -> Value {
    let mut children = vec![json!({"id": "bar", "component": "Toolbar", "children": [{"id": "chip", "component": "Chip", "props": {"label": "1m 2s"}}],
        "slots": {"trailing": {"id": "more", "component": "Menu", "props": {"label": "More", "align": "end", "open": true, "items": [{"label": "Open on GitHub", "value": "openExternal"}]},
            "children": [{"id": "more.button", "component": "Button", "props": {"icon": "ellipsis", "variant": "ghost", "size": "icon", "label": "More"}}]}}})];
    if above {
        children.insert(0, json!({"id": "above", "component": "Box", "style": {"height": 40}}));
    }
    json!({"id": "root", "component": "Stack", "props": {"direction": "vertical", "gap": "md"}, "children": children})
}

fn open(s: &mut Surface, m: &mut FixedMeasure, width: f32) -> bool {
    s.set_viewport(width, 0.0, None);
    let out = s.layout(m);
    let _ = s.take_events();
    out.layers.iter().any(|l| l.owner == "more")
}

#[test]
fn a_trailing_menu_stays_open_across_two_widths_per_frame_and_closes_on_a_move() {
    let mut s = Surface::new("t", SurfaceOptions::default());
    s.set_nested(serde_json::from_value::<NestedNode>(tree(false)).unwrap());
    let mut m = FixedMeasure { sizes: HashMap::new(), wrap: true };
    assert!(open(&mut s, &mut m, 1120.0), "opens");
    for frame in 0..4 {
        assert!(open(&mut s, &mut m, 1888.0), "frame {frame}: the measure width keeps it");
        assert!(open(&mut s, &mut m, 1120.0), "frame {frame}: the layout width keeps it");
    }
    // A real move at the same width still closes it.
    s.set_nested(serde_json::from_value::<NestedNode>(tree(true)).unwrap());
    open(&mut s, &mut m, 1120.0);
    assert!(!open(&mut s, &mut m, 1120.0), "a node inserted above closes it");
}
