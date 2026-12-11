//! #EDE-232: a node that comes back (`visible` false → true) into a slot
//! another node held is laid out at its own size, never at the size taffy
//! cached for the slot's last node. eDE's Connect Exponential: idle →
//! browser → failed → idle drew "Continue in the browser" as wide as
//! "Cancel" (79 px): both Buttons have the same layout style, so nothing
//! cleared the reused slot's layout cache.

use eui_core::measure::{HeightRequest, Intrinsics, LeafRequest, Measure};
use eui_core::surface::{Surface, SurfaceOptions};
use serde_json::{json, Value};

/// A leaf is its label: 8 px per char + 32 px chrome.
struct Labels;

fn width(leaf: &LeafRequest) -> f32 {
    leaf.props.get("label").and_then(Value::as_str).map_or(0.0, |l| l.chars().count() as f32 * 8.0 + 32.0)
}

impl Measure for Labels {
    fn measure_id(&self) -> u64 {
        232
    }
    fn measure_intrinsics(&mut self, leaves: &[LeafRequest]) -> Vec<Intrinsics> {
        leaves.iter().map(|l| Intrinsics { min_content_width: width(l), max_content_width: width(l), height_at_max_content: 36.0, baseline: None }).collect()
    }
    fn measure_heights(&mut self, _: &[LeafRequest], requests: &[HeightRequest]) -> Vec<f32> {
        requests.iter().map(|_| 36.0).collect()
    }
}

fn frame_of(s: &mut Surface, id: &str) -> (u32, f32) {
    let out = s.layout(&mut Labels);
    let i = s.index_of(id).unwrap_or_else(|| panic!("{id} placed"));
    (i, out.frames.iter().find(|f| f.index == i).map(|f| f.w).unwrap_or_else(|| panic!("{id} framed")))
}

#[test]
fn a_button_shown_again_in_another_buttons_slot_is_laid_out_at_its_own_width() {
    let shown = |state: &str| json!({"@call": "eq", "args": {"a": {"@path": "/state"}, "b": state}});
    let button = |id: &str, label: &str| json!({"id": id, "component": "Button", "props": {"label": label}});
    // Each state's view: one row (not stretched) holding one Button.
    let view = |id: &str, state: &str, b: Value| json!({"id": id, "component": "Stack", "props": {"direction": "horizontal", "align": "center"}, "visible": shown(state), "children": [b]});
    let tree = json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "alignItems": "flex-start", "width": 520}, "children": [
        view("idle", "idle", button("go", "Continue in the browser")),
        view("wait", "browser", button("cancel", "Cancel")),
        view("failed", "failed", button("retry", "Try again")),
    ]});
    let mut s = Surface::new("connect", SurfaceOptions { theme: eui_core::themes::builtin_theme("neutral"), ..SurfaceOptions::default() });
    s.set_data("/state", Some(json!("idle"))).unwrap();
    let out = s.set_nested(serde_json::from_value(tree).unwrap());
    assert!(out.issues.is_empty(), "{:?}", out.issues);
    s.set_viewport(520.0, 0.0, None);
    let (go_slot, first) = frame_of(&mut s, "go");
    assert_eq!(first, 23.0 * 8.0 + 32.0, "first draw");

    s.set_data("/state", Some(json!("browser"))).unwrap();
    let (cancel_slot, cancel) = frame_of(&mut s, "cancel");
    assert_eq!(cancel, 6.0 * 8.0 + 32.0);
    // A freed slot is reused from the next rebuild on: the sign-in fails
    // (Try again takes the idle view's slots), then idle takes the wait's.
    s.set_data("/state", Some(json!("failed"))).unwrap();
    frame_of(&mut s, "retry");
    s.set_data("/state", Some(json!("idle"))).unwrap();
    let (again_slot, again) = frame_of(&mut s, "go");
    assert_ne!(again_slot, go_slot);
    assert_eq!(again_slot, cancel_slot, "the case under test: the Button came back into Cancel's slot");
    assert_eq!(again, first, "shown again at its own width, not Cancel's");
}
