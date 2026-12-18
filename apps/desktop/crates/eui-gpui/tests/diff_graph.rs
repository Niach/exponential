//! #EDE-358 (`packages/exponential-ui/docs/diff-graph-contract.md`): the
//! gpui painters of Diff and Graph through a headless window: the header
//! and the windowed rows paint, the header folds through the core (a bound
//! `open` written, `change {open}`), a not-ready Diff's header is inert,
//! the note of a Diff without rows, syntax colours by language, the body
//! scrolling sideways; the Graph's nodes at the layout's boxes, its edges
//! by tone and dash, a node press / Enter selecting, Tab through the nodes
//! in input order, and both a11y groups.

use std::cell::RefCell;
use std::rc::Rc;

use eui_core::NestedNode;
use eui_gpui::host::{ActionEvent, HostPlugin};
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{App, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

#[derive(Clone, Default)]
struct Recorder(Rc<RefCell<Vec<ActionEvent>>>);

impl HostPlugin for Recorder {
    fn on_action(&self, event: &ActionEvent, _cx: &mut App) {
        self.0.borrow_mut().push(event.clone());
    }
    fn open_url(&self, _url: &str, _cx: &mut App) {}
}

impl Recorder {
    fn named(&self, name: &str) -> Vec<Value> {
        self.0.borrow().iter().filter(|a| a.name == name).map(|a| a.payload.clone().filter(|p| !p.is_null()).unwrap_or_else(|| a.context.clone())).collect()
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        draw(cx);
    }
}

fn surface(cx: &mut TestAppContext, width: f32, child: Value, data: Option<Value>) -> (Entity<SurfaceView>, Recorder, &mut VisualTestContext) {
    cx.update(gpui_component::init);
    let log = Recorder::default();
    let host = Rc::new(log.clone());
    let options = SurfaceViewOptions { theme: eui_core::themes::builtin_theme("neutral"), mode: eui_core::theme::Mode::Dark, host, width: Some(width), ..Default::default() };
    let (view, vcx) = cx.add_window_view(move |window, cx| SurfaceView::new(options, window, cx));
    let tree = json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "padding": 16}, "children": [child, {"id": "after", "component": "Button", "props": {"label": "After"}}]});
    view.update(vcx, |v, cx| {
        v.record_bounds(true);
        if let Some(d) = data {
            v.set_data("", Some(d), cx).expect("data");
        }
        let out = v.set_nested(serde_json::from_value::<NestedNode>(tree).unwrap(), cx);
        assert!(out.issues.is_empty(), "{:?}", out.issues);
    });
    settle(vcx);
    (view, log, vcx)
}

fn bounds(view: &Entity<SurfaceView>, cx: &mut VisualTestContext, key: &str) -> gpui::Bounds<gpui::Pixels> {
    view.read_with(cx, |v, _| v.painted_bounds(key)).unwrap_or_else(|| panic!("{key} was not painted"))
}

fn click(view: &Entity<SurfaceView>, cx: &mut VisualTestContext, key: &str) {
    let at = bounds(view, cx, key).center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    settle(cx);
}

fn key(view: &Entity<SurfaceView>, cx: &mut VisualTestContext, k: &str) -> bool {
    let handled = cx.update(|window, cx| view.update(cx, |v, cx| v.handle_key(k, false, None, window, cx)));
    settle(cx);
    handled
}

const PATCH: &str = "@@ -4,6 +4,8 @@ import { db } from \"./db\"\n export function ttl(key: string): number {\n-  return 60\n+  const row = db.get(key)\n+  // a missing row keeps the default\n+  return row?.ttl ?? 300\n }\n \n export function clear() {\n@@ -31,3 +33,3 @@ export function sweep() {\n   for (const key of db.keys()) {\n-    if (expired(key)) db.delete(key)\n+    if (expired(key, Date.now())) db.delete(key)\n   }";

fn diff(props: Value) -> Value {
    let mut p = json!({"path": "src/cache/ttl.ts", "patch": PATCH});
    for (k, v) in props.as_object().unwrap() {
        p[k] = v.clone();
    }
    json!({"id": "d", "component": "Diff", "props": p, "on": {"change": {"event": {"name": "fold"}}}})
}

#[gpui::test]
fn diff_paints_its_header_and_every_row_tokenized(cx: &mut TestAppContext) {
    let (view, _log, cx) = surface(cx, 800.0, diff(json!({})), None);
    let st = view.read_with(cx, |v, _| v.diff_state("d")).expect("painted");
    assert!(st.body);
    assert_eq!(st.rows, 16);
    assert_eq!(st.built, (0..16).collect::<Vec<_>>(), "a short diff builds every row");
    assert!(st.tokenized, "ts from the path");
    assert_eq!(st.note, None);
    let leaf = bounds(&view, cx, "d");
    let header = bounds(&view, cx, "d.header");
    // (the probe sits inside the header's hairline bottom border)
    assert!((27.0..=28.0).contains(&f32::from(header.size.height)), "{header:?}");
    let body = bounds(&view, cx, "d.body");
    assert_eq!(f32::from(body.size.height), 16.0 * 18.0 + 4.0);
    assert_eq!(f32::from(leaf.size.height), 2.0 + 28.0 + 1.0 + 16.0 * 18.0 + 4.0);
    let info = view.read_with(cx, |v, _| v.accessible_info("d")).expect("a11y");
    assert_eq!(info.role, gpui::Role::Group);
    assert_eq!(info.label.as_ref().map(|s| s.to_string()).as_deref(), Some("src/cache/ttl.ts"));
}

#[gpui::test]
fn the_header_folds_through_the_core_and_writes_a_bound_open(cx: &mut TestAppContext) {
    let (view, log, cx) = surface(cx, 800.0, diff(json!({"open": {"@path": "/open"}})), Some(json!({"open": true})));
    click(&view, cx, "d.header");
    assert_eq!(log.named("fold"), vec![json!({"open": false})]);
    let st = view.read_with(cx, |v, _| v.diff_state("d")).unwrap();
    assert!(!st.body, "closed: the header alone");
    assert_eq!(f32::from(bounds(&view, cx, "d").size.height), 30.0);
    // Enter on the focused Diff opens it again (the click may have focused
    // it already: Tab round to it).
    let mut on = None;
    for _ in 0..3 {
        let at = cx.update(|window, cx| view.update(cx, |v, cx| v.focus_next(false, window, cx)));
        on = view.read_with(cx, |v, _| at.and_then(|i| v.surface().layout_node(i).map(|n| n.id.clone())));
        if on.as_deref() == Some("d") {
            break;
        }
    }
    assert_eq!(on.as_deref(), Some("d"), "a ready Diff is a tab stop");
    assert!(key(&view, cx, "enter"));
    assert_eq!(log.named("fold"), vec![json!({"open": false}), json!({"open": true})]);
    assert!(view.read_with(cx, |v, _| v.diff_state("d")).unwrap().body);
}

#[gpui::test]
fn a_pending_diff_is_its_header_and_never_folds(cx: &mut TestAppContext) {
    let (view, log, cx) = surface(cx, 800.0, diff(json!({"phase": "pending", "patch": ""})), None);
    click(&view, cx, "d.header");
    assert!(log.named("fold").is_empty());
    assert!(!view.read_with(cx, |v, _| v.diff_state("d")).unwrap().body);
    let first = cx.update(|window, cx| view.update(cx, |v, cx| v.focus_next(false, window, cx)));
    let first = view.read_with(cx, |v, _| first.and_then(|i| v.surface().layout_node(i).map(|n| n.id.clone())));
    assert_eq!(first.as_deref(), Some("after"), "no tab stop");
}

#[gpui::test]
fn a_diff_without_rows_shows_its_note(cx: &mut TestAppContext) {
    let (view, _log, cx) = surface(cx, 800.0, diff(json!({"patch": "", "status": "renamed", "previousPath": "src/sweep.ts"})), None);
    let st = view.read_with(cx, |v, _| v.diff_state("d")).unwrap();
    assert!(st.body);
    assert_eq!(st.note, Some("diffRenamed"));
}

#[gpui::test]
fn max_lines_caps_the_body_and_it_scrolls(cx: &mut TestAppContext) {
    let (view, _log, cx) = surface(cx, 300.0, diff(json!({"maxLines": 4, "language": "plain"})), None);
    let st = view.read_with(cx, |v, _| v.diff_state("d")).unwrap();
    assert!(!st.tokenized, "plain: kind colours");
    assert_eq!(f32::from(bounds(&view, cx, "d.body").size.height), 4.0 * 18.0 + 4.0);
    assert!(st.max_scroll.1 > 0.0 && st.max_scroll.0 > 0.0, "{st:?}");
    view.update(cx, |v, cx| v.diff_scroll_by("d", -40.0, -36.0, cx));
    settle(cx);
    let st = view.read_with(cx, |v, _| v.diff_state("d")).unwrap();
    assert_eq!(st.scroll, (40.0, 36.0));
    assert!(st.built.len() < 16, "windowed: {:?}", st.built);
}

fn nodes() -> Value {
    json!([
        {"id": "parser", "identifier": "EXP-12", "title": "Ship the patch parser", "icon": "status-done", "wave": 0, "lane": 0},
        {"id": "tokens", "identifier": "EXP-14", "title": "Diff colours as tokens", "icon": "status-in-progress", "wave": 0, "lane": 1},
        {"id": "view", "identifier": "EXP-15", "title": "Diff view in the shell", "icon": "status-in-progress", "wave": 1, "lane": 0, "ring": "primary"},
        {"id": "release", "identifier": "EXP-20", "title": "Release 0.4", "icon": "status-backlog", "wave": 2, "lane": 0}
    ])
}

fn graph(extra: Value) -> Value {
    let mut p = json!({"nodes": nodes(), "edges": [{"from": "parser", "to": "view"}, {"from": "tokens", "to": "view", "tone": "danger"}, {"from": "view", "to": "release", "dashed": true}]});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    json!({"id": "g", "component": "Graph", "props": p, "on": {"select": {"event": {"name": "open_issue"}}}})
}

#[gpui::test]
fn graph_places_its_nodes_draws_its_edges_and_selects_on_press(cx: &mut TestAppContext) {
    let (view, log, cx) = surface(cx, 800.0, graph(json!({"value": {"@path": "/sel"}})), Some(json!({"sel": "view"})));
    let st = view.read_with(cx, |v, _| v.graph_state("g")).expect("painted");
    assert_eq!(st.nodes, vec!["parser", "tokens", "view", "release"]);
    assert_eq!(st.edges, vec![("parser".into(), "view".into(), "neutral", false), ("tokens".into(), "view".into(), "danger", false), ("view".into(), "release".into(), "neutral", true)]);
    assert_eq!(st.selected.as_deref(), Some("view"));
    assert_eq!(st.size, (372.0, 140.0));
    let leaf = bounds(&view, cx, "g");
    assert_eq!(f32::from(leaf.size.height), 140.0, "the layout's height (the width stretches in a column)");
    let node = bounds(&view, cx, "g.node.tokens");
    // (the probe sits inside the node's hairline border)
    let dx = f32::from(node.origin.x - leaf.origin.x);
    assert!((192.0..=193.0).contains(&dx), "4 + 176 + 12: {dx}");
    assert!((174.0..=176.0).contains(&f32::from(node.size.width)), "{node:?}");
    click(&view, cx, "g.node.release");
    assert_eq!(log.named("open_issue"), vec![json!({"id": "release"})]);
    assert_eq!(view.read_with(cx, |v, _| v.graph_state("g")).unwrap().selected.as_deref(), Some("release"), "the bound value was written");
    let info = view.read_with(cx, |v, _| v.accessible_info("g")).expect("a11y");
    assert_eq!(info.role, gpui::Role::Group);
    assert_eq!(info.label.as_ref().map(|s| s.to_string()).as_deref(), Some("Graph"));
}

#[gpui::test]
fn graph_is_one_tab_stop_tab_walks_its_nodes_in_input_order(cx: &mut TestAppContext) {
    let (view, log, cx) = surface(cx, 800.0, graph(json!({})), None);
    let first = cx.update(|window, cx| view.update(cx, |v, cx| v.focus_next(false, window, cx)));
    let first = view.read_with(cx, |v, _| first.and_then(|i| v.surface().layout_node(i).map(|n| n.id.clone())));
    assert_eq!(first.as_deref(), Some("g"));
    settle(cx);
    assert_eq!(view.read_with(cx, |v, _| v.graph_state("g")).unwrap().keyboard.as_deref(), Some("parser"));
    assert!(key(&view, cx, "tab"));
    assert_eq!(view.read_with(cx, |v, _| v.graph_state("g")).unwrap().keyboard.as_deref(), Some("tokens"));
    key(&view, cx, "space");
    assert_eq!(log.named("open_issue"), vec![json!({"id": "tokens"})]);
    key(&view, cx, "tab");
    key(&view, cx, "tab");
    key(&view, cx, "tab");
    let focused = view.read_with(cx, |v, _| v.leaf_states("after"));
    assert!(focused.iter().any(|s| s == "focus"), "{focused:?}");
}

#[gpui::test]
fn compact_and_horizontal_graphs(cx: &mut TestAppContext) {
    let (view, _log, cx) = surface(cx, 800.0, graph(json!({"compact": true, "orientation": "horizontal"})), None);
    let st = view.read_with(cx, |v, _| v.graph_state("g")).unwrap();
    assert_eq!(st.orientation, "horizontal");
    assert_eq!(st.size, (4.0 + 3.0 * 112.0 + 2.0 * 24.0 + 4.0, 4.0 + 2.0 * 28.0 + 12.0 + 4.0));
    view.update(cx, |v, cx| v.graph_hover_node("g", "view", true, cx));
    settle(cx);
    assert_eq!(view.read_with(cx, |v, _| v.graph_state("g")).unwrap().hovered.as_deref(), Some("view"));
}
