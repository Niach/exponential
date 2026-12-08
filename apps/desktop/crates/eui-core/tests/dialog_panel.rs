//! #EXP-2549: a `panel` Dialog (fixtures/overlay-geometry.json `panel`): the
//! centred settings frame its one child fills (no head, no padding), growing
//! with the view from 860 × 600 up to 1200 × 860 (#EXP-2624), capped 16 px
//! inside a small view; below `sm` the whole screen,
//! the child inside the safe area and the close × clear of it. gpui, SwiftUI
//! and Compose paint these frames.

use std::collections::HashMap;

use eui_core::measure::FixedMeasure;
use eui_core::surface::{Insets, LayoutOutput, PlacedFrame, Surface, SurfaceOptions, SurfaceSettings};
use eui_core::types::NestedNode;
use serde_json::{json, Value};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/exponential-ui/fixtures");

fn fixture() -> Value {
    let raw = std::fs::read_to_string(format!("{FIXTURES}/overlay-geometry.json")).expect("overlay-geometry.json");
    serde_json::from_str::<Value>(&raw).expect("json")["panel"].clone()
}

fn tree() -> NestedNode {
    serde_json::from_value(json!({"id": "root", "component": "Box", "children": [
        {"id": "settings", "component": "Dialog", "props": {"title": "Settings", "description": "Dropped by a panel.", "size": "panel", "open": true}, "children": [
            {"id": "shell", "component": "Box"}
        ]}
    ]}))
    .expect("tree")
}

fn layer_frame(s: &Surface, out: &LayoutOutput, id: &str) -> PlacedFrame {
    let i = s.index_of(id).unwrap_or_else(|| panic!("no node {id}"));
    out.layers.iter().flat_map(|l| l.frames.iter()).find(|f| f.index == i).copied().unwrap_or_else(|| panic!("{id} not drawn"))
}

fn rect(v: &Value) -> (f32, f32, f32, f32) {
    let n = |k: &str| v[k].as_f64().unwrap_or_else(|| panic!("{k}")) as f32;
    (n("x"), n("y"), n("width"), n("height"))
}

fn near(got: (f32, f32, f32, f32), want: (f32, f32, f32, f32), what: &str, case: &str) {
    let ok = [(got.0, want.0), (got.1, want.1), (got.2, want.2), (got.3, want.3)].iter().all(|(a, b)| (a - b).abs() < 0.5);
    assert!(ok, "{case}: {what} = {got:?}, want {want:?}");
}

#[test]
fn the_panel_cases_replay() {
    let fx = fixture();
    let cases = fx["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 5);
    for c in cases {
        let name = c["name"].as_str().unwrap_or("?");
        let mut s = Surface::new("t", SurfaceOptions::default());
        let outcome = s.set_nested(tree());
        assert!(outcome.issues.is_empty(), "{:?}", outcome.issues);
        let ins = &c["insets"];
        let px = |k: &str| ins[k].as_f64().unwrap_or(0.0) as f32;
        s.set_settings(SurfaceSettings { insets: Insets { top: px("top"), right: px("right"), bottom: px("bottom"), left: px("left") }, ..SurfaceSettings::default() });
        let (vw, vh) = (c["viewport"]["width"].as_f64().unwrap() as f32, c["viewport"]["height"].as_f64().unwrap() as f32);
        s.set_viewport(vw, vh, None);
        let mut m = FixedMeasure { sizes: HashMap::new(), wrap: true };
        let out = s.layout(&mut m);
        let content = layer_frame(&s, &out, "settings.content");
        near((content.x, content.y, content.w, content.h), rect(&c["expected"]["content"]), "content", name);
        let child = layer_frame(&s, &out, "shell");
        near((child.x, child.y, child.w, child.h), rect(&c["expected"]["child"]), "child", name);
        let close = layer_frame(&s, &out, "settings.close");
        let top = close.y - content.y;
        let end = content.x + content.w - (close.x + close.w);
        assert!((top - c["expected"]["close"]["top"].as_f64().unwrap() as f32).abs() < 0.5, "{name}: close top {top}");
        assert!((end - c["expected"]["close"]["end"].as_f64().unwrap() as f32).abs() < 0.5, "{name}: close end {end}");
        assert!(s.index_of("settings.title").is_none() && s.index_of("settings.description").is_none(), "{name}: a panel draws no head");
    }
}
