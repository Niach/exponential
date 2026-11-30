//! Icon `color`: a literal is a `$color.<name>` token (a literal hex is
//! refused), the host's resolved `#rrggbb` (a team's status colour) arrives
//! bound; the layout tree hands the Icon leaf its resolved `color` beside
//! `tone`, and the painters pick it over the tone.

use std::collections::HashMap;

use eui_core::measure::FixedMeasure;
use eui_core::surface::{Surface, SurfaceOptions};
use eui_core::types::NestedNode;
use serde_json::json;

fn tree() -> NestedNode {
    serde_json::from_value(json!({"id": "root", "component": "Box", "children": [
        {"id": "bound", "component": "Icon", "props": {"name": "status-in-review", "color": {"@path": "/statusColor"}, "tone": "danger"}},
        {"id": "token", "component": "Icon", "props": {"name": "status-done", "color": "$color.success"}},
        {"id": "plain", "component": "Icon", "props": {"name": "status-done", "tone": "danger"}},
    ]}))
    .expect("tree")
}

#[test]
fn the_icon_leaf_carries_its_resolved_color() {
    let mut s = Surface::new("t", SurfaceOptions::default());
    s.set_data("/statusColor", Some(json!("#3B82F6"))).expect("data");
    let issues = s.set_nested(tree()).issues;
    assert!(issues.is_empty(), "{issues:?}");
    s.set_viewport(400.0, 300.0, None);
    s.layout(&mut FixedMeasure { sizes: HashMap::new(), wrap: false });
    let props = |id: &str| s.layout_node(s.index_of(id).unwrap()).unwrap().props.clone();
    assert_eq!(props("bound")["color"], json!("#3B82F6"));
    assert_eq!(props("bound")["tone"], json!("danger"));
    assert_eq!(props("token")["color"], json!("$color.success"));
    assert!(props("plain").get("color").is_none());
}

#[test]
fn a_literal_hex_is_refused() {
    let mut s = Surface::new("t", SurfaceOptions::default());
    let tree: NestedNode = serde_json::from_value(json!({"id": "i", "component": "Icon", "props": {"name": "status-in-review", "color": "#3B82F6"}})).expect("tree");
    let issues = s.set_nested(tree).issues;
    assert_eq!(issues.len(), 1, "{issues:?}");
}
