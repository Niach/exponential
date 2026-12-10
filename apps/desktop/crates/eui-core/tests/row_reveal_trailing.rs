//! #EXP-2685: a Row's `revealTrailing` shows its trailing controls while
//! the row is hovered, keyboard-focused (on it or inside its trailing
//! part) or holds an open Menu, as a restyle: a hover builds no node. The
//! rows paint exactly what the old data-driven reveal (`visible: $hover`,
//! the host writing `hover`) painted, at rest and revealed.

use std::collections::HashMap;

use eui_core::measure::FixedMeasure;
use eui_core::surface::{LayoutOutput, Surface, SurfaceOptions};
use eui_core::themes::builtin_theme;
use eui_core::types::NestedNode;
use serde_json::{json, Value};

/// A sidebar-like List: session rows (dot + gear), team rows (dot + a
/// Menu + fold) and device rows (a mark the gear replaces: `swap`).
/// `old` = the data-driven reveal the sidebar used before.
fn tree(old: bool) -> NestedNode {
    let hover = json!({"@path": "hover"});
    let shown = |extra: Value| if old { json!({"@call": "and", "args": {"values": [hover.clone(), extra]}}) } else { extra };
    let rest = |extra: Value| if old { json!({"@call": "and", "args": {"values": [{"@call": "not", "args": {"value": hover.clone()}}, extra]}}) } else { extra };
    let reveal = |mode: &str| if old { Value::Null } else { json!(mode) };
    let kind = |k: &str| json!({"@call": "eq", "args": {"a": {"@path": "kind"}, "b": k}});
    serde_json::from_value(json!({
        "id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"},
        "children": [
            {"id": "list", "component": "List", "props": {"gap": "none"}, "template": {"component": "node", "path": "/doc/tree", "key": "id"}},
            {"id": "node", "component": "Box", "style": {"display": "flex", "flexDirection": "column"}, "children": [
                {"id": "session_row", "component": "Row", "visible": kind("session"), "props": {"title": {"@path": "title"}, "density": "compact", "pressable": true, "revealTrailing": reveal("hover")}, "slots": {"trailing": {
                    "id": "session_trailing", "component": "Stack", "props": {"direction": "horizontal", "gap": "xs", "align": "center"}, "children": [
                        {"id": "session_dot", "component": "Icon", "props": {"name": "ui-check", "size": "sm"}, "visible": {"@path": "dot"}},
                        {"id": "session_gear", "component": "Button", "props": {"label": "Settings", "icon": "nav-settings", "variant": "ghost", "size": "icon"}, "style": {"width": 20, "height": 20}, "visible": shown(json!({"@path": "gear"}))}
                    ]}}},
                {"id": "team_row", "component": "Row", "visible": kind("team"), "props": {"title": {"@path": "title"}, "density": "compact", "pressable": true, "revealTrailing": reveal("hover")}, "slots": {"trailing": {
                    "id": "team_trailing", "component": "Stack", "props": {"direction": "horizontal", "gap": "xs", "align": "center"}, "children": [
                        {"id": "team_dot", "component": "Icon", "props": {"name": "ui-check", "size": "sm"}, "visible": {"@path": "dot"}},
                        {"id": "team_more", "component": "Menu", "props": {"items": [{"label": "Settings", "value": "settings"}]}, "visible": shown(json!(true)), "children": [
                            {"id": "team_more_button", "component": "Button", "props": {"label": "More", "icon": "ui-more", "variant": "ghost", "size": "icon"}, "style": {"width": 20, "height": 20}}
                        ]},
                        {"id": "team_fold", "component": "Icon", "props": {"name": "ui-chevron-down", "size": "sm"}}
                    ]}}},
                {"id": "device_row", "component": "Row", "visible": kind("device"), "props": {"title": {"@path": "title"}, "density": "compact", "pressable": true, "revealTrailing": reveal("swap")}, "slots": {"trailing": {
                    "id": "device_trailing", "component": "Stack", "props": {"direction": "horizontal", "gap": "xs", "align": "center"}, "children": [
                        {"id": "device_mark", "component": "Icon", "props": {"name": "ui-check", "size": "sm"}, "visible": rest(json!({"@path": "dot"}))},
                        {"id": "device_gear", "component": "Button", "props": {"label": "Settings", "icon": "nav-settings", "variant": "ghost", "size": "icon"}, "style": {"width": 20, "height": 20}, "visible": shown(json!(true))}
                    ]}}}
            ]}
        ]
    }))
    .expect("tree")
}

const KINDS: [&str; 3] = ["session", "team", "device"];

fn doc(hover: Option<usize>) -> Value {
    let rows: Vec<Value> = (0..9).map(|i| json!({"id": format!("r{i}"), "kind": KINDS[i % 3], "title": format!("A rather long row title number {i}"), "dot": i % 2 == 0, "gear": i != 3, "hover": hover == Some(i)})).collect();
    json!({"tree": rows})
}

fn surface(old: bool, hover: Option<usize>) -> Surface {
    let mut s = Surface::new("s", SurfaceOptions::default());
    s.set_theme(builtin_theme("exponential"));
    let outcome = s.set_nested(tree(old));
    assert!(outcome.issues.is_empty(), "{:?}", outcome.issues);
    s.set_data("/doc", Some(doc(hover))).unwrap();
    s.set_viewport(272.0, 800.0, None);
    s
}

fn lay(s: &mut Surface) -> LayoutOutput {
    s.layout(&mut FixedMeasure { sizes: HashMap::new(), wrap: true })
}

fn row(i: usize) -> String {
    format!("{}_row.r{i}", KINDS[i % 3])
}

/// Every PAINTED node (not `display: none`, not inside one) → its frame.
fn painted(s: &mut Surface, out: &LayoutOutput) -> HashMap<String, (i32, i32, i32, i32)> {
    let nodes = s.nodes();
    let s = &*s;
    let by_index: HashMap<u32, _> = nodes.iter().map(|n| (n.index, n)).collect();
    let hidden = |mut i: u32| loop {
        if s.visual(i).is_some_and(|v| v.display_none) {
            return true;
        }
        match by_index.get(&i).and_then(|n| n.parent) {
            Some(p) => i = p,
            None => return false,
        }
    };
    out.frames
        .iter()
        .filter(|f| by_index.get(&f.index).is_some_and(|n| !n.removed) && !hidden(f.index))
        .map(|f| (by_index[&f.index].id.clone(), ((f.x * 100.0) as i32, (f.y * 100.0) as i32, (f.w * 100.0) as i32, (f.h * 100.0) as i32)))
        .collect()
}

fn assert_paints_like_old(s: &mut Surface, hover: Option<usize>, what: &str) {
    let out = lay(s);
    let mut old = surface(true, hover);
    let old_out = lay(&mut old);
    let (x, y) = (painted(s, &out), painted(&mut old, &old_out));
    let mut keys: Vec<_> = x.keys().chain(y.keys()).collect();
    keys.sort();
    keys.dedup();
    for k in keys {
        assert_eq!(x.get(k), y.get(k), "{what}: {k}");
    }
}

fn shown(s: &Surface, id: &str) -> bool {
    let i = s.index_of(id).unwrap_or_else(|| panic!("no node {id}"));
    !s.visual(i).expect("styled").display_none
}

#[test]
fn at_rest_the_controls_are_hidden_and_the_rest_shows() {
    let mut s = surface(false, None);
    assert_paints_like_old(&mut s, None, "rest");
    assert!(!shown(&s, "session_gear.r0") && !shown(&s, "team_more.r1") && !shown(&s, "device_gear.r2"));
    assert!(shown(&s, "session_dot.r0") && shown(&s, "team_fold.r1") && shown(&s, "device_mark.r2"));
}

#[test]
fn a_hover_reveals_without_a_build_and_paints_like_the_data_write() {
    let mut s = surface(false, None);
    lay(&mut s);
    for i in 0..6 {
        s.set_states(&row(i), vec!["hover".into()]);
        let out = lay(&mut s);
        assert!(!out.rebuilt && out.built_nodes == 0, "row {i}: a hover builds nothing (built {})", out.built_nodes);
        assert_paints_like_old(&mut s, Some(i), &format!("row {i} hovered"));
        s.set_states(&row(i), vec![]);
        let out = lay(&mut s);
        assert_eq!(out.built_nodes, 0);
    }
    assert_paints_like_old(&mut s, None, "back at rest");
}

#[test]
fn swap_hides_the_rest_items_while_revealed() {
    let mut s = surface(false, None);
    lay(&mut s);
    s.set_states("device_row.r2", vec!["hover".into()]);
    lay(&mut s);
    assert!(shown(&s, "device_gear.r2") && !shown(&s, "device_mark.r2"));
    // `hover` keeps the rest items: the team row's dot and fold stay.
    s.set_states("team_row.r4", vec!["hover".into()]);
    lay(&mut s);
    assert!(shown(&s, "team_more.r4") && shown(&s, "team_fold.r4"));
}

#[test]
fn keyboard_focus_reveals_and_tab_reaches_the_controls() {
    let mut s = surface(false, None);
    lay(&mut s);
    // A pointer focus (a click) is no reveal: the row looks as it did.
    s.set_states("session_row.r0", vec!["focus".into()]);
    lay(&mut s);
    assert!(!shown(&s, "session_gear.r0"));
    // The keyboard on the row shows its controls…
    s.set_states("session_row.r0", vec!["focus".into(), "focus-visible".into()]);
    lay(&mut s);
    assert!(shown(&s, "session_gear.r0"));
    // …and Tab moving onto the gear keeps them (focus inside the row).
    s.set_states("session_row.r0", vec![]);
    s.set_states("session_gear.r0", vec!["focus".into(), "focus-visible".into()]);
    lay(&mut s);
    assert!(shown(&s, "session_gear.r0"), "focus on the gear keeps it");
    s.set_states("session_gear.r0", vec![]);
    lay(&mut s);
    assert!(!shown(&s, "session_gear.r0"));
}

#[test]
fn an_open_menu_keeps_its_trigger_shown() {
    let mut s = surface(false, None);
    lay(&mut s);
    s.set_states("team_row.r1", vec!["hover".into()]);
    lay(&mut s);
    s.set_open("team_more.r1", true);
    lay(&mut s);
    // The pointer leaves the row for the Menu's content.
    s.set_states("team_row.r1", vec![]);
    lay(&mut s);
    assert!(shown(&s, "team_more.r1"), "an open Menu holds the reveal");
    s.set_open("team_more.r1", false);
    lay(&mut s);
    assert!(!shown(&s, "team_more.r1"));
}

#[test]
fn a_reveal_row_reports_its_hover_in_any_theme() {
    let mut s = Surface::new("s", SurfaceOptions::default());
    assert!(s.set_nested(tree(false)).issues.is_empty());
    s.set_data("/doc", Some(doc(None))).unwrap();
    lay(&mut s);
    assert!(s.hover_styled(s.index_of("session_row.r0").unwrap()));
}

/// A host's forced hover (the specimens' state rows, the pictures) lays the
/// row out exactly as the pointer's.
#[test]
fn a_forced_hover_lays_out_as_the_pointers() {
    let mut pointer = surface(false, None);
    lay(&mut pointer);
    pointer.set_states(&row(0), vec!["hover".into()]);
    let a = lay(&mut pointer);
    let mut forced = surface(false, None);
    lay(&mut forced);
    let mut map = indexmap::IndexMap::new();
    map.insert(row(0), vec!["hover".to_string()]);
    forced.set_forced_states(&map);
    let b = lay(&mut forced);
    assert_eq!(painted(&mut pointer, &a), painted(&mut forced, &b));
}

/// A data write that adds a control to a row (its `gear` turns on) and a
/// row scrolled in reveal like the others: the cached roles follow the tree.
#[test]
fn a_control_added_by_data_reveals_too() {
    let mut s = surface(false, None);
    lay(&mut s);
    assert!(s.index_of("session_gear.r3").is_none(), "row 3 starts without a gear");
    s.set_data("/doc/tree/3/gear", Some(json!(true))).unwrap();
    lay(&mut s);
    assert!(!shown(&s, "session_gear.r3"), "at rest");
    s.set_states(&row(3), vec!["hover".into()]);
    lay(&mut s);
    assert!(shown(&s, "session_gear.r3"), "hovered");
    s.set_data("/doc/tree", Some(json!((0..12).map(|i| json!({"id": format!("n{i}"), "kind": KINDS[i % 3], "title": format!("New {i}"), "dot": true, "gear": true, "hover": false})).collect::<Vec<_>>()))).unwrap();
    lay(&mut s);
    assert!(!shown(&s, "session_gear.n9"), "a new row at rest");
    s.set_states("session_row.n9", vec!["hover".into()]);
    lay(&mut s);
    assert!(shown(&s, "session_gear.n9"), "a new row hovered");
}

/// #EXP-2685: a full pass leaves a hidden control's per-box work alone (its
/// `%` radius, its scroller), so a reveal row costs a pass nothing beyond
/// its frames; revealed, the control gets it and lays out as before.
#[test]
fn a_hidden_control_is_skipped_by_the_pass_and_laid_out_once_revealed() {
    let tree: NestedNode = serde_json::from_value(json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"}, "children": [
        {"id": "row", "component": "Row", "props": {"title": "Launch Marketing", "pressable": true, "revealTrailing": "hover"}, "slots": {"trailing": {"id": "gear", "component": "Button", "props": {"label": "Settings", "icon": "nav-settings", "variant": "ghost", "size": "icon"}, "style": {"width": 20, "height": 20, "borderRadius": "50%", "overflowY": "auto"}}}}
    ]}))
    .unwrap();
    let mut s = Surface::new("s", SurfaceOptions::default());
    s.set_theme(builtin_theme("exponential"));
    assert!(s.set_nested(tree).issues.is_empty());
    s.set_viewport(320.0, 400.0, None);
    let out = lay(&mut s);
    let gear = s.index_of("gear").unwrap();
    assert!(!out.scrolls.iter().any(|x| x.index == gear), "no scroller for a hidden control");
    assert_eq!(s.visual(gear).and_then(|v| v.border_radius), None, "no `%` radius resolved while hidden");
    let rest = lay(&mut s);
    assert_eq!(rest.built_nodes, 0);
    s.set_states("row", vec!["hover".into()]);
    let out = lay(&mut s);
    assert_eq!(out.built_nodes, 0);
    assert!(out.scrolls.iter().any(|x| x.index == gear), "revealed: its scroller");
    assert_eq!(s.visual(gear).and_then(|v| v.border_radius), Some(10.0), "revealed: its `%` radius");
    let f = out.frames.iter().find(|f| f.index == gear).unwrap();
    assert_eq!((f.w, f.h), (20.0, 20.0));
}
