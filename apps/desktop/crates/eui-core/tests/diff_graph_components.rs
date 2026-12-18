//! #EDE-358: the core's half of Diff and Graph
//! (docs/diff-graph-contract.md): the leaves' default sizes, the resolved
//! state painters read, the two-way writes (`open`, `value`) and the events
//! (`change {open}`, `select {id}`).

use std::collections::HashMap;

use eui_core::measure::FixedMeasure;
use eui_core::surface::{OutEvent, Surface, SurfaceOptions};
use eui_core::types::NestedNode;
use serde_json::{json, Value};

fn surface(tree: Value, width: f32, data: Value) -> Surface {
    let tree: NestedNode = serde_json::from_value(tree).expect("tree");
    let mut s = Surface::new("t", SurfaceOptions::default());
    s.set_theme(eui_core::themes::builtin_theme("neutral"));
    s.set_nested(tree);
    if !data.is_null() {
        s.set_data("", Some(data)).expect("data");
    }
    s.set_viewport(width, 0.0, None);
    s
}

fn frame(s: &mut Surface, id: &str) -> (f32, f32) {
    let mut m = FixedMeasure { sizes: HashMap::new(), wrap: true };
    let out = s.layout(&mut m);
    let i = s.index_of(id).unwrap_or_else(|| panic!("no {id}"));
    out.frames.iter().find(|f| f.index == i).map(|f| (f.w, f.h)).unwrap_or((0.0, 0.0))
}

fn node(s: &mut Surface, id: &str) -> eui_core::surface::PlacedNode {
    s.nodes().into_iter().find(|n| n.id == id).unwrap_or_else(|| panic!("no {id}"))
}

fn actions(out: &[OutEvent]) -> Vec<(String, Value)> {
    out.iter().filter_map(|e| match e { OutEvent::Action { name, context, .. } => Some((name.clone(), context.clone())), _ => None }).collect()
}

fn writes(out: &[OutEvent]) -> Vec<(String, Value)> {
    out.iter().filter_map(|e| match e { OutEvent::DataChanged { path, value } => Some((path.clone(), value.clone())), _ => None }).collect()
}

const PATCH: &str = "@@ -4,4 +4,5 @@ import { db } from \"./db\"\n export function ttl(key: string) {\n-  return 60\n+  const row = db.get(key)\n+  return row?.ttl ?? 300\n }\n ";

fn diff(props: Value) -> Value {
    let mut p = json!({"path": "src/cache/ttl.ts", "patch": PATCH});
    for (k, v) in props.as_object().unwrap() {
        p[k] = v.clone();
    }
    json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column"}, "children": [{"id": "d", "component": "Diff", "props": p, "on": {"change": {"event": {"name": "folded"}}}}]})
}

#[test]
fn diff_is_one_leaf_header_plus_rows_tall_with_the_state_resolved() {
    // gap (3) + hunk + 6 lines (context, del, add, add, context, context) = 8 rows.
    let mut s = surface(diff(json!({})), 800.0, Value::Null);
    let (w, h) = frame(&mut s, "d");
    assert_eq!(w, 800.0);
    assert_eq!(h, 2.0 + 28.0 + 1.0 + 4.0 + 8.0 * 18.0, "borders, header, its hairline, the body: 8 rows + 2 px each side");
    let n = node(&mut s, "d");
    assert_eq!(n.props["status"], json!("modified"));
    assert_eq!(n.props["phase"], json!("ready"));
    assert_eq!(n.props["open"], json!(true));
    assert_eq!(n.props["language"], json!("ts"), "from the path");
    assert_eq!(n.accessibility.as_ref().and_then(|a| a.get("label")).cloned(), Some(json!("src/cache/ttl.ts")));
    // Closed / not ready: the header alone; flush drops the borders.
    let mut s = surface(diff(json!({"open": false})), 800.0, Value::Null);
    assert_eq!(frame(&mut s, "d").1, 30.0);
    let mut s = surface(diff(json!({"phase": "pending"})), 800.0, Value::Null);
    assert_eq!(frame(&mut s, "d").1, 30.0);
    let mut s = surface(diff(json!({"phase": "failed", "flush": true})), 800.0, Value::Null);
    assert_eq!(frame(&mut s, "d").1, 28.0);
    // maxLines caps the body; no rows = one note line.
    let mut s = surface(diff(json!({"maxLines": 3})), 800.0, Value::Null);
    assert_eq!(frame(&mut s, "d").1, 2.0 + 28.0 + 1.0 + 4.0 + 3.0 * 18.0);
    let mut s = surface(diff(json!({"patch": "", "status": "renamed", "language": "rust"})), 800.0, Value::Null);
    assert_eq!(frame(&mut s, "d").1, 2.0 + 28.0 + 1.0 + 4.0 + 8.0 + 16.0 + 8.0);
    assert_eq!(node(&mut s, "d").props["language"], json!("rust"), "a set language wins");
}

#[test]
fn diff_header_press_flips_open_writes_a_bound_one_and_fires_change() {
    let mut s = surface(diff(json!({"open": {"@path": "/open"}})), 800.0, json!({"open": true}));
    frame(&mut s, "d");
    let i = s.index_of("d").unwrap();
    let out = s.event(i, "toggle", None);
    assert_eq!(writes(&out), vec![("/open".to_string(), json!(false))]);
    assert_eq!(actions(&out), vec![("folded".to_string(), json!({"open": false}))]);
    assert_eq!(frame(&mut s, "d").1, 30.0);
    // Unbound: kept locally.
    let mut s = surface(diff(json!({})), 800.0, Value::Null);
    frame(&mut s, "d");
    let i = s.index_of("d").unwrap();
    let out = s.event(i, "toggle", None);
    assert!(writes(&out).is_empty());
    assert_eq!(actions(&out), vec![("folded".to_string(), json!({"open": false}))]);
    assert_eq!(frame(&mut s, "d").1, 30.0);
    assert_eq!(node(&mut s, "d").props["open"], json!(false));
    let out = s.event(i, "toggle", None);
    assert_eq!(actions(&out), vec![("folded".to_string(), json!({"open": true}))]);
    // Not ready: the header is no button.
    let mut s = surface(diff(json!({"phase": "pending"})), 800.0, Value::Null);
    frame(&mut s, "d");
    let i = s.index_of("d").unwrap();
    assert!(actions(&s.event(i, "toggle", None)).is_empty());
}

fn graph(extra: Value) -> Value {
    let mut p = json!({"nodes": [
        {"id": "a", "identifier": "EXP-12", "title": "Ship the parser", "icon": "status-done", "wave": 0, "lane": 0},
        {"id": "b", "identifier": "EXP-15", "title": "Wire the view", "icon": "status-in-progress", "wave": 0, "lane": 1},
        {"id": "c", "identifier": "EXP-20", "title": "Release", "icon": "status-backlog", "wave": 1, "lane": 0, "ring": "primary"}
    ], "edges": [{"from": "a", "to": "c"}, {"from": "b", "to": "c"}]});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    json!({"id": "root", "component": "Box", "children": [{"id": "g", "component": "Graph", "props": p, "on": {"select": {"event": {"name": "picked"}}}}]})
}

#[test]
fn graph_is_its_layout_s_box() {
    let mut s = surface(graph(json!({})), 1024.0, Value::Null);
    assert_eq!(frame(&mut s, "g"), (4.0 + 176.0 + 12.0 + 176.0 + 4.0, 4.0 + 28.0 + 24.0 + 28.0 + 4.0));
    let n = node(&mut s, "g");
    assert_eq!(n.props["compact"], json!(false));
    assert_eq!(n.props["orientation"], json!("vertical"));
    assert_eq!(n.accessibility.as_ref().and_then(|a| a.get("label")).cloned(), Some(json!("Graph")));
    let mut s = surface(graph(json!({"compact": true})), 1024.0, Value::Null);
    assert_eq!(frame(&mut s, "g").0, 4.0 + 112.0 + 12.0 + 112.0 + 4.0);
    let mut s = surface(graph(json!({"orientation": "horizontal"})), 1024.0, Value::Null);
    assert_eq!(frame(&mut s, "g"), (4.0 + 176.0 + 24.0 + 176.0 + 4.0, 4.0 + 28.0 + 12.0 + 28.0 + 4.0));
}

#[test]
fn graph_select_writes_value_and_fires_select() {
    let mut s = surface(graph(json!({"value": {"@path": "/sel"}})), 1024.0, json!({"sel": "c"}));
    frame(&mut s, "g");
    let i = s.index_of("g").unwrap();
    let out = s.event(i, "select", Some(json!({"id": "a"})));
    assert_eq!(writes(&out), vec![("/sel".to_string(), json!("a"))]);
    assert_eq!(actions(&out), vec![("picked".to_string(), json!({"id": "a"}))]);
    assert!(actions(&s.event(i, "select", Some(json!({"id": "nope"})))).is_empty(), "not a node");
    // Unbound: kept locally.
    let mut s = surface(graph(json!({})), 1024.0, Value::Null);
    frame(&mut s, "g");
    let i = s.index_of("g").unwrap();
    let out = s.event(i, "press", Some(json!({"id": "b"})));
    assert_eq!(actions(&out), vec![("picked".to_string(), json!({"id": "b"}))]);
    frame(&mut s, "g");
    assert_eq!(node(&mut s, "g").props["value"], json!("b"));
}
