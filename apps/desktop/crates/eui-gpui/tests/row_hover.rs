//! #EXP-2681: a hover on one List row (the IDE rail's: the pointer's hover
//! state plus the host's `hover` write into that row's data) lays out and
//! paints only the rows it changed, in the hover's frame and in each frame
//! of its tint transition. Before, every frame re-laid out and rebuilt
//! the whole List (~5 ms layout + ~4 ms build/prepaint per frame on a
//! starved machine, 4–5 frames per hover).

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use eui_core::NestedNode;
use eui_gpui::host::HostPlugin;
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{div, prelude::*, px, App, Entity, Modifiers, TestAppContext, VisualTestContext, Window};
use serde_json::{json, Value};

/// The rail's host: it hears the row under the pointer.
#[derive(Clone, Default)]
struct Heard(Rc<RefCell<Option<String>>>);

impl HostPlugin for Heard {
    fn on_hover(&self, component_id: &str, hovered: bool, _cx: &mut App) {
        let Some(key) = component_id.strip_prefix("row.") else { return };
        let mut at = self.0.borrow_mut();
        if hovered {
            *at = Some(key.to_string());
        } else if at.as_deref() == Some(key) {
            *at = None;
        }
    }
}

struct Pane {
    view: Entity<SurfaceView>,
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div().w(px(280.0)).h(px(1000.0)).child(self.view.clone())
    }
}

fn rows(n: usize, hover: Option<&str>, selected: &str) -> Value {
    Value::Array(
        (0..n)
            .map(|i| {
                let id = format!("k{i}");
                json!({"id": id, "title": format!("Session number {i} with a longer title"), "icon": "nav-chats", "count": i % 7, "hover": hover == Some(id.as_str()), "selected": selected == id})
            })
            .collect(),
    )
}

fn hover_on(path: &str) -> Value {
    json!({"@call": "cond", "args": {"if": {"@path": path}, "then": true, "else": false}})
}

/// The rail's shape: a windowed List of compact Rows, each with a count
/// and a gear its `hover` shows.
fn mount(cx: &mut TestAppContext, n: usize) -> (Entity<SurfaceView>, Heard, &mut VisualTestContext) {
    cx.update(gpui_component::init);
    let heard = Heard::default();
    let options = SurfaceViewOptions { surface_id: "rail".into(), theme: eui_core::themes::builtin_theme("neutral"), mode: eui_core::theme::Mode::Light, host: Rc::new(heard.clone()), ..Default::default() };
    let tree = json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": 280}, "children": [
        {"id": "tree", "component": "List", "props": {"direction": "vertical", "gap": "none", "divided": false}, "style": {"height": 900, "overflowY": "auto"}, "template": {"component": "row", "path": "/rows", "key": "id"}},
        {"id": "row", "component": "Row", "props": {"title": {"@path": "title"}, "icon": {"@path": "icon"}, "selected": {"@path": "selected"}, "density": "compact", "pressable": true}, "slots": {"trailing": {"id": "trail", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "gap": 4, "alignItems": "center"}, "children": [
            {"id": "count", "component": "Text", "props": {"text": {"@path": "count"}, "variant": "caption"}, "visible": {"@call": "not", "args": {"value": hover_on("hover")}}},
            {"id": "gear", "component": "Button", "props": {"label": "Settings", "icon": "nav-settings", "variant": "ghost", "size": "icon"}, "style": {"width": 20, "height": 20}, "visible": hover_on("hover")}
        ]}}}
    ]});
    let (pane, vcx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| SurfaceView::new(options, window, cx));
        view.update(cx, |v, cx| {
            let out = v.set_nested(serde_json::from_value::<NestedNode>(tree).unwrap(), cx);
            assert!(out.issues.is_empty(), "{:?}", out.issues);
            v.record_bounds(true);
            if std::env::var_os("EXP_ROW_CACHE_OFF").is_none() {
                v.set_row_cache(true, cx);
            }
            v.set_data("/rows", Some(rows(n, None, "k0")), cx).unwrap();
        });
        Pane { view }
    });
    let view = pane.read_with(vcx, |p, _| p.view.clone());
    for _ in 0..3 {
        draw(vcx);
    }
    (view, heard, vcx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

/// One frame of a hover: its numbers.
#[derive(Debug, Default, Clone)]
struct FrameCount {
    /// List rows the frame built (painted) anew.
    painted: usize,
    /// List rows the frame laid out anew.
    laid_out: usize,
    /// Layout passes the frame ran.
    passes: u64,
    us: u128,
    /// The layout pass's own wall time (µs).
    pass_us: u64,
}

/// The List's rows among `indices`.
fn rows_of(view: &Entity<SurfaceView>, cx: &mut VisualTestContext, indices: &[u32]) -> usize {
    view.read_with(cx, |v, _| {
        let ids: HashSet<u32> = indices.iter().copied().collect();
        let list = v.index_of("tree");
        v.placed_nodes().iter().filter(|n| ids.contains(&n.index) && !n.removed && n.parent.is_some() && n.parent == list).count()
    })
}

/// Draw the frames a hover asks for (its tint transition included), 16 ms
/// apart, until it asks for none.
fn frames(view: &Entity<SurfaceView>, cx: &mut VisualTestContext) -> Vec<FrameCount> {
    let mut out = Vec::new();
    for _ in 0..30 {
        let passes = view.read_with(cx, |v, _| v.stats().passes);
        let started = Instant::now();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let us = started.elapsed().as_micros();
        let (painted, laid) = view.read_with(cx, |v, _| (v.paint_trace(), v.stats().laid_out_rows.clone()));
        let (passes, pass_us) = view.read_with(cx, |v, _| (v.stats().passes - passes, v.stats().wall_ns / 1000));
        let pass_us = if passes > 0 { pass_us } else { 0 };
        let painted = rows_of(view, cx, &painted);
        let laid_out = if passes > 0 { rows_of(view, cx, &laid) } else { 0 };
        out.push(FrameCount { painted, laid_out, passes, us, pass_us });
        cx.executor().advance_clock(Duration::from_millis(16));
        let next = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if next == 0 {
            break;
        }
    }
    out
}

/// The frame a step drew by itself (the test context draws a dirty window
/// when an update ends): its numbers, `None` when it drew none.
fn drawn(view: &Entity<SurfaceView>, cx: &mut VisualTestContext, passes: u64, us: u128) -> Option<FrameCount> {
    let (trace, laid, now, pass_us) = view.read_with(cx, |v, _| (v.paint_trace(), v.stats().laid_out_rows.clone(), v.stats().passes, v.stats().wall_ns / 1000));
    (now > passes).then(|| FrameCount { painted: rows_of(view, cx, &trace), laid_out: rows_of(view, cx, &laid), passes: now - passes, us, pass_us })
}

/// The pointer onto row `k`, then the host's write (the rail's whole-rows
/// push with that row's `hover`), then the frames they ask for.
fn hover(view: &Entity<SurfaceView>, heard: &Heard, cx: &mut VisualTestContext, n: usize, k: usize) -> Vec<FrameCount> {
    let id = format!("row.k{k}");
    let at = view.read_with(cx, |v, _| v.painted_bounds(&id)).unwrap_or_else(|| panic!("{id} painted")).center();
    let mut out = Vec::new();
    let passes = view.read_with(cx, |v, _| v.stats().passes);
    let started = Instant::now();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    out.extend(drawn(view, cx, passes, started.elapsed().as_micros()));
    let shown = heard.0.borrow().clone();
    assert_eq!(shown.as_deref(), Some(format!("k{k}").as_str()), "the host heard the hover");
    let passes = view.read_with(cx, |v, _| v.stats().passes);
    let started = Instant::now();
    view.update(cx, |v, cx| v.set_data("/rows", Some(rows(n, shown.as_deref(), "k0")), cx)).unwrap();
    cx.run_until_parked();
    out.extend(drawn(view, cx, passes, started.elapsed().as_micros()));
    out.extend(frames(view, cx));
    out
}

/// THE GATE: a hover moving from one row to the next lays out and paints
/// at most the two rows it changed (the one it left, the one it entered),
/// in its own frame and in every frame of the tint transition after it.
#[gpui::test]
fn a_row_hover_lays_out_and_paints_only_the_rows_it_changed(cx: &mut TestAppContext) {
    let n = 200;
    let (view, heard, cx) = mount(cx, n);
    view.update(cx, |v, _| v.trace_paint(true));
    // Settle a first hover (the rows' gear Buttons appear the first time).
    hover(&view, &heard, cx, n, 3);
    for k in [4, 5, 6] {
        let frames = hover(&view, &heard, cx, n, k);
        assert!(frames.len() >= 2, "the hover's tint transition draws frames: {frames:?}");
        assert!(frames.iter().any(|f| f.laid_out >= 1), "the hover lays out its rows: {frames:?}");
        for (i, f) in frames.iter().enumerate() {
            assert!(f.painted <= 2, "hover {k}, frame {i}: {} rows painted (≤ 2: the row left and the row entered): {frames:?}", f.painted);
            assert!(f.laid_out <= 2, "hover {k}, frame {i}: {} rows laid out (≤ 2): {frames:?}", f.laid_out);
        }
        // The painted result is the fresh one: the entered row shows its gear.
        let gear = view.read_with(cx, |v, _| v.painted_bounds(&format!("gear.k{k}")));
        assert!(gear.is_some(), "row k{k} paints its hover gear");
    }
}

/// `cargo test -p eui-gpui --release --test row_hover -- --ignored --nocapture`:
/// per hover, the frames' wall time (layout + build + prepaint + paint).
#[gpui::test]
#[ignore = "a bench: run it by hand in release"]
fn row_hover_bench(cx: &mut TestAppContext) {
    let n: usize = std::env::var("EXP_ROWS").ok().and_then(|v| v.parse().ok()).unwrap_or(800);
    let (view, heard, cx) = mount(cx, n);
    view.update(cx, |v, _| v.trace_paint(true));
    hover(&view, &heard, cx, n, 1);
    let mut first = Vec::new();
    let mut rest = Vec::new();
    let mut count = Vec::new();
    let mut pass = Vec::new();
    for s in 0..40 {
        let frames = hover(&view, &heard, cx, n, 2 + s % 20);
        first.push(frames[0].us as f64 / 1000.0);
        pass.extend(frames.iter().map(|f| f.pass_us as f64 / 1000.0));
        rest.extend(frames[1..].iter().map(|f| f.us as f64 / 1000.0));
        count.push(frames.len() as f64);
        if s == 0 {
            println!("[row-hover] frames of one hover: {frames:?}");
        }
    }
    let med = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (v[v.len() / 2], v[v.len() * 95 / 100])
    };
    let (f50, f95) = med(&mut first);
    let (r50, r95) = if rest.is_empty() { (0.0, 0.0) } else { med(&mut rest) };
    let (p50, p95) = med(&mut pass);
    println!("[row-hover] layout pass per frame p50 {p50:.2} / p95 {p95:.2} ms");
    let frames_per = count.iter().sum::<f64>() / count.len() as f64;
    let nodes = view.read_with(cx, |v, _| v.stats().nodes);
    println!("[row-hover] {n} rows, {nodes} nodes: hover frame p50 {f50:.2} / p95 {f95:.2} ms; transition frames p50 {r50:.2} / p95 {r95:.2} ms; {frames_per:.1} frames per hover");
}

/// A scroll moves every row: they build in place (no view per row, as
/// without the cache), then take their views a few per frame; the hover
/// the pointer holds carries on, and the next hover repaints only its rows
/// again (the row the hover left at rest, the row whose data still said
/// `hover`, the row entered).
#[gpui::test]
fn after_a_scroll_the_hover_moves_on_and_repaints_only_its_rows(cx: &mut TestAppContext) {
    let n = 200;
    let (view, heard, cx) = mount(cx, n);
    view.update(cx, |v, _| v.trace_paint(true));
    hover(&view, &heard, cx, n, 3);
    let at = view.read_with(cx, |v, _| v.painted_bounds("row.k3")).unwrap().center();
    cx.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-56.0))), ..Default::default() });
    cx.run_until_parked();
    let built = view.read_with(cx, |v, _| v.rows_built().len());
    assert_eq!(view.read_with(cx, |v, _| v.surface().scroll_offset("tree").1), 56.0, "the wheel moved the rows");
    assert!(built > 2, "a scroll paints every row it moved ({built})");
    cx.executor().advance_clock(eui_gpui::view::WHEEL_HOVER_REST);
    cx.run_until_parked();
    draw(cx);
    // The rows the scroll built in place take their views a few per frame.
    for _ in 0..6 {
        draw(cx);
    }
    // A scrolled surface keeps asking for frames a while (with the cache
    // off too); the hover's own frames are the first two.
    let frames = hover(&view, &heard, cx, n, 9);
    for (i, f) in frames.iter().take(2).enumerate() {
        assert!(f.painted <= 3, "frame {i}: {} rows painted: {frames:?}", f.painted);
    }
    assert!(view.read_with(cx, |v, _| v.painted_bounds("gear.k9")).is_some(), "k9 shows its gear");
}
