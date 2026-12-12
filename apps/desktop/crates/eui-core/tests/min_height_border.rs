//! #EXP-2490: a box in a padded column counts its own height there. taffy
//! 0.12.2 floored a flex item's intrinsic contribution by the CONTAINER's
//! padding + border (vendor/taffy/PATCHES.md): the kitchen-sink `responsive`
//! card's `resp_states` box (padding 12, hairline border, `@media (hover:
//! none) { minHeight: 44 }`, 46 tall) counted 48 in the Card body padded
//! 24 + 24 on a touch screen (Compose's 680 vs web's 678).

use eui_core::measure::FixedMeasure;
use eui_core::surface::{Surface, SurfaceOptions};
use eui_core::theme::Mode;
use eui_core::themes::builtin_theme;
use eui_core::types::NestedNode;
use serde_json::{json, Value};

/// (the column's height, the box's height, the box's bottom inside the column).
fn laid(boxed: Value) -> (f32, f32, f32) {
    let tree: NestedNode = serde_json::from_value(json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": 400}, "children": [
        {"id": "col", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "padding": 24}, "children": [boxed]}
    ]}))
    .unwrap();
    let options = SurfaceOptions { theme: Some(builtin_theme("exponential").unwrap()), mode: Mode::Dark, ..SurfaceOptions::default() };
    let mut s = Surface::new("t", options);
    assert!(s.set_nested(tree).issues.is_empty());
    s.set_viewport(400.0, 0.0, None);
    let out = s.layout(&mut FixedMeasure::default());
    let nodes = s.nodes();
    let index = |id: &str| nodes.iter().find(|n| n.id == id).unwrap().index;
    let frame = |id: &str| *out.frames.iter().find(|f| f.index == index(id)).unwrap();
    let (col, b) = (frame("col"), frame("b"));
    (col.h, b.h, b.y + b.h - col.y)
}

fn boxed(style: Value) -> Value {
    json!({"id": "b", "component": "Box", "style": style, "children": [{"id": "t", "component": "Text", "props": {"text": "Hover"}}]})
}

#[test]
fn a_bordered_box_past_its_min_height_takes_its_own_height_in_the_column() {
    for style in [
        json!({"display": "flex", "flexDirection": "row", "padding": 12, "borderWidth": 1, "minHeight": 44}),
        json!({"display": "flex", "flexDirection": "row", "padding": 12, "borderWidth": "$border.hairline", "minHeight": 44}),
        json!({"padding": 12, "borderWidth": 1, "minHeight": 44}),
    ] {
        let (col, h, bottom) = laid(boxed(style.clone()));
        assert_eq!(h, 46.0, "{style}: 12 + 20 + 12 + 2 × 1");
        assert_eq!(col, bottom + 24.0, "{style}: the column ends 24 under the box (laid {h}, column {col})");
    }
}

#[test]
fn a_min_height_still_grows_a_short_bordered_box() {
    let (col, h, bottom) = laid(boxed(json!({"padding": 4, "borderWidth": 1, "minHeight": 44})));
    assert_eq!(h, 44.0, "border-box: 44 in all");
    assert_eq!(col, bottom + 24.0);
}
