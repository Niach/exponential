//! #EXP-2533: a `Chip` in a `Row`'s trailing slot sits on the row's centre
//! line (the Row lays its children out centred), not against the row's top;
//! a Chip alone in a column still hugs its width at the start.

use std::collections::HashMap;

use eui_core::measure::FixedMeasure;
use eui_core::surface::{LayoutOutput, PlacedFrame, Surface, SurfaceOptions};
use eui_core::types::NestedNode;
use serde_json::{json, Value};

fn lay(tree: Value) -> (Surface, LayoutOutput) {
    let tree: NestedNode = serde_json::from_value(tree).expect("tree");
    let mut s = Surface::new("t", SurfaceOptions::default());
    let outcome = s.set_nested(tree);
    assert!(outcome.issues.is_empty(), "{:?}", outcome.issues);
    s.set_viewport(390.0, 800.0, None);
    let mut m = FixedMeasure { sizes: HashMap::new(), wrap: true };
    let out = s.layout(&mut m);
    (s, out)
}

fn frame(s: &Surface, out: &LayoutOutput, id: &str) -> PlacedFrame {
    let i = s.index_of(id).unwrap_or_else(|| panic!("no node {id}"));
    out.frames.iter().find(|f| f.index == i).copied().unwrap_or_else(|| panic!("{id} not drawn"))
}

fn chip(id: &str) -> Value {
    json!({"id": id, "component": "Chip", "props": {"label": "Failing", "dot": "$color.destructive"}})
}

#[test]
fn a_trailing_chip_is_centred_in_its_row() {
    let (s, out) = lay(json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"}, "children": [
        {"id": "r", "component": "Row", "props": {"title": "nightly"}, "slots": {"trailing": chip("c")}},
        {"id": "r2", "component": "Row", "props": {"title": "ci", "subtitle": "main · 0123456"}, "slots": {"trailing": chip("c2")}}
    ]}));
    for (row, chip) in [("r", "c"), ("r2", "c2")] {
        let (r, c) = (frame(&s, &out, row), frame(&s, &out, chip));
        assert!(c.h > 0.0 && c.h < r.h, "{chip} is shorter than {row}: {c:?} in {r:?}");
        let (row_mid, chip_mid) = (r.y + r.h / 2.0, c.y + c.h / 2.0);
        assert!((row_mid - chip_mid).abs() < 0.5, "{chip} centred in {row}: chip {c:?}, row {r:?}");
    }
}

#[test]
fn a_chip_in_a_column_still_hugs_its_width_at_the_start() {
    let (s, out) = lay(json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"}, "children": [chip("c")]}));
    let (root, c) = (frame(&s, &out, "root"), frame(&s, &out, "c"));
    assert_eq!(c.x, root.x);
    assert!(c.w < root.w, "the chip keeps its own width: {c:?}");
}
