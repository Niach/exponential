//! VAPP-91: web/TS parity of the core surface. The root is a block-level box: a root
//! without a width is as wide as the surface, as in the React renderer.

use std::collections::HashMap;

use eui_core::measure::FixedMeasure;
use eui_core::surface::{Surface, SurfaceOptions};
use serde_json::json;

#[test]
fn a_root_without_a_width_fills_the_surface() {
    let mut s = Surface::new("s", SurfaceOptions::default());
    s.apply(&json!({"version": "1.0", "createSurface": {"surfaceId": "s", "catalogId": "https://ui.exponential.at/catalogs/core/v1"}})).unwrap();
    s.apply(&json!({"version": "1.0", "updateComponents": {"surfaceId": "s", "components": [
        {"id": "root", "component": "Card", "title": "Hi", "children": ["t"]},
        {"id": "t", "component": "Text", "text": "short"}
    ]}})).unwrap();
    s.set_viewport(390.0, 0.0, None);
    let out = s.layout(&mut FixedMeasure { sizes: HashMap::new(), wrap: true });
    assert_eq!(out.frames[0].w, 390.0);
}

#[test]
fn update_components_merges_by_id() {
    let mut s = Surface::new("s", SurfaceOptions::default());
    s.apply(&json!({"version": "1.0", "createSurface": {"surfaceId": "s", "catalogId": "https://ui.exponential.at/catalogs/core/v1"}})).unwrap();
    s.apply(&json!({"version": "1.0", "updateComponents": {"surfaceId": "s", "components": [
        {"id": "root", "component": "Box", "children": ["a"]},
        {"id": "a", "component": "Text", "text": "one"}
    ]}})).unwrap();
    s.apply(&json!({"version": "1.0", "updateComponents": {"surfaceId": "s", "components": [
        {"id": "a", "component": "Text", "text": "two"}
    ]}})).unwrap();
    s.set_viewport(390.0, 0.0, None);
    s.layout(&mut FixedMeasure { sizes: HashMap::new(), wrap: true });
    let nodes = s.nodes();
    let a = nodes.iter().find(|n| n.id == "a").expect("a survives the second update with root kept");
    assert_eq!(a.props.get("text").and_then(|v| v.as_str()), Some("two"));
}

#[test]
fn a_template_row_press_fires_its_handler_with_the_item_scope() {
    use eui_core::surface::OutEvent;
    let mut s = Surface::new("s", SurfaceOptions::default());
    s.apply(&json!({"version": "1.0", "createSurface": {"surfaceId": "s", "catalogId": "https://ui.exponential.at/catalogs/core/v1"}})).unwrap();
    s.apply(&json!({"version": "1.0", "updateComponents": {"surfaceId": "s", "components": [
        {"id": "root", "component": "List", "children": {"componentId": "row", "path": "/rows"}},
        {"id": "row", "component": "Box", "pressable": true, "children": ["label"],
         "on": {"press": {"functionCall": {"@call": "harness_toast", "args": {"id": {"@path": "id"}}}}}},
        {"id": "label", "component": "Text", "text": {"@path": "name"}}
    ]}})).unwrap();
    s.apply(&json!({"version": "1.0", "updateDataModel": {"surfaceId": "s", "path": "/rows", "value": [{"id": "a", "name": "A"}, {"id": "b", "name": "B"}]}})).unwrap();
    s.set_viewport(390.0, 0.0, None);
    s.layout(&mut FixedMeasure { sizes: HashMap::new(), wrap: true });
    let index = s.nodes().iter().position(|n| n.id == "row.1").expect("row.1 laid out") as u32;
    let events = s.event(index, "press", None);
    assert!(events.iter().any(|e| matches!(e, OutEvent::FunctionCall { name, args, .. } if name == "harness_toast" && args["id"] == "b")), "{events:?}");
}

/// Round 9 §6.8: a failing reactive call resolves to `null`, keeps the
/// component mounted, and answers one EXPRESSION_ERROR per surface lifetime.
#[test]
fn a_reactive_failure_is_null_and_reported_once() {
    let mut s = Surface::new("s", SurfaceOptions::default());
    s.apply(&json!({"version": "1.0", "createSurface": {"surfaceId": "s", "catalogId": "https://ui.exponential.at/catalogs/core/v1", "components": [
        {"id": "root", "component": "Text", "text": {"@call": "harness_toast"}}
    ]}})).unwrap();
    s.set_viewport(390.0, 0.0, None);
    s.layout(&mut FixedMeasure { sizes: HashMap::new(), wrap: true });
    assert!(s.index_of("root").is_some());
    let failures = s.take_failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!((failures[0].code.as_str(), failures[0].path.as_deref()), ("EXPRESSION_ERROR", Some("/components/root")));
    s.set_data("/x", Some(json!(1))).unwrap();
    s.layout(&mut FixedMeasure { sizes: HashMap::new(), wrap: true });
    assert!(s.take_failures().is_empty());
}

/// #EXP-2706: a content-sized root (a `subtle` Select trigger, a Tabs row)
/// keeps its content width once the host fits it (eui-gpui's inline
/// mounts); a `fill` Tabs or a root with its own `width` still stretches,
/// and off (the default) every root fills the surface as before.
#[test]
fn a_content_sized_root_fits_its_content_when_the_host_asks() {
    fn root_width(component: serde_json::Value, fit: bool) -> (f32, bool) {
        let mut s = Surface::new("s", SurfaceOptions::default());
        s.apply(&json!({"version": "1.0", "createSurface": {"surfaceId": "s", "catalogId": "https://ui.exponential.at/catalogs/core/v1"}})).unwrap();
        s.apply(&json!({"version": "1.0", "updateComponents": {"surfaceId": "s", "components": [component]}})).unwrap();
        s.set_fit_content_root(fit);
        s.set_viewport(600.0, 0.0, None);
        let out = s.layout(&mut FixedMeasure { sizes: HashMap::new(), wrap: true });
        (out.frames[0].w, s.root_fits_content())
    }
    let select = json!({"id": "root", "component": "Select", "triggerVariant": "subtle", "value": "a", "options": [{"label": "Alpha", "value": "a"}]});
    let tabs = json!({"id": "root", "component": "Tabs", "tabs": [{"label": "One", "value": "1"}, {"label": "Two", "value": "2"}], "value": "1"});
    for node in [&select, &tabs] {
        let (w, fits) = root_width(node.clone(), true);
        assert!(fits && w > 0.0 && w < 300.0, "{} hugs: {w}", node["component"]);
        assert_eq!(root_width(node.clone(), false), (600.0, false), "{} off", node["component"]);
    }
    let mut fill = tabs.clone();
    fill["fill"] = json!(true);
    let mut wide = select.clone();
    wide["style"] = json!({"width": "100%"});
    let field = json!({"id": "root", "component": "Select", "value": "a", "options": [{"label": "Alpha", "value": "a"}]});
    for node in [fill, wide, field] {
        assert_eq!(root_width(node.clone(), true), (600.0, false), "{node} stretches");
    }
}
