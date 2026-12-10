//! #PERF-18: a one-prop delta in the 250-component `bench_delta.json`
//! surface (62 cards of Box + Text + Row + Button) builds and prepaints
//! only its own path: the root, the cards' parent, the changed card. The
//! 61 other cards replay their last paint (`SurfaceView::set_row_cache`:
//! a container among siblings is a unit, like a List's row). A frame with
//! nothing changed builds nothing but the root's own element and its
//! loose leaves. Before, every frame built one element per node.

use std::rc::Rc;

use eui_core::types::FlatComponent;
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{div, prelude::*, px, Entity, TestAppContext, VisualTestContext, Window};
use serde_json::{json, Value};

struct Pane {
    view: Entity<SurfaceView>,
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div().w(px(1280.0)).h(px(1240.0)).child(self.view.clone())
    }
}

fn fixture() -> Value {
    serde_json::from_str(include_str!("../examples/bench_delta.json")).expect("bench_delta.json")
}

fn mount(cx: &mut TestAppContext, cache: bool) -> (Entity<SurfaceView>, &mut VisualTestContext) {
    cx.update(gpui_component::init);
    let f = fixture();
    let components: Vec<FlatComponent> = serde_json::from_value(f["components"].clone()).unwrap();
    let options = SurfaceViewOptions { surface_id: "bench".into(), theme: eui_core::themes::builtin_theme(f["theme"].as_str().unwrap()), mode: eui_core::theme::Mode::Dark, host: Rc::new(eui_gpui::host::NoHost), ..Default::default() };
    let (pane, vcx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| SurfaceView::new(options, window, cx));
        view.update(cx, |v, cx| {
            if cache {
                v.set_row_cache(true, cx);
            }
            v.set_components(components, cx);
            v.trace_paint(true);
        });
        Pane { view }
    });
    let view = pane.read_with(vcx, |p, _| p.view.clone());
    // The first frames build in place; the units take their views a few
    // per frame.
    for _ in 0..12 {
        draw(vcx);
    }
    (view, vcx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

/// The elements (nodes) the last frame built.
fn built(view: &Entity<SurfaceView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |v, _| v.paint_trace().len())
}

fn delta(k: usize) -> Vec<FlatComponent> {
    vec![serde_json::from_value(json!({"id": "t17", "component": "Text", "text": format!("Item 17 changed {k}"), "variant": "caption"})).unwrap()]
}

/// Card 17 and every node under it.
fn card_subtree(view: &Entity<SurfaceView>, cx: &mut VisualTestContext) -> Vec<u32> {
    view.read_with(cx, |v, _| {
        let nodes = v.placed_nodes();
        let Some(card) = v.index_of("c17") else { return Vec::new() };
        let mut stack = vec![card];
        let mut out = Vec::new();
        while let Some(i) = stack.pop() {
            out.push(i);
            if let Some(node) = nodes.iter().find(|p| p.index == i) {
                stack.extend(node.children.iter().copied());
            }
        }
        out
    })
}

/// The nodes card 17 paints.
fn card_nodes(view: &Entity<SurfaceView>, cx: &mut VisualTestContext) -> usize {
    card_subtree(view, cx).len()
}

/// THE GATE: a one-prop delta builds its card and the root's own leaves,
/// never the other 61 cards; a frame with nothing changed builds only the
/// root's element and its loose leaves.
#[gpui::test]
fn a_one_prop_delta_builds_only_its_path(cx: &mut TestAppContext) {
    let (view, cx) = mount(cx, true);
    let card = card_nodes(&view, cx);
    let total = view.read_with(cx, |v, _| v.stats().nodes);
    assert!(card > 3 && total > 200, "the fixture: a card of {card} nodes in {total}");
    for k in 0..4 {
        view.update(cx, |v, cx| {
            v.update_components(delta(k), cx);
        });
        draw(cx);
        let b = built(&view, cx);
        // The root and its heading (leaves paint with their parent) + card 17.
        assert!(b <= card + 2, "delta {k}: {b} elements built (card 17 is {card} nodes, the surface {total})");
        assert!(b > 2, "delta {k}: the frame built the changed card ({b})");
        let units = view.read_with(cx, |v, _| v.rows_built());
        let inside = card_subtree(&view, cx);
        assert!(!units.is_empty() && units.iter().all(|u| inside.contains(u)), "delta {k}: only card 17's units repaint: {units:?}");
        draw(cx);
        assert!(built(&view, cx) <= 2, "a frame with nothing changed builds the root and the heading only: {}", built(&view, cx));
    }
}

/// The same delta without the cache builds every node (the floor this
/// removes).
#[gpui::test]
fn without_the_cache_every_frame_builds_every_node(cx: &mut TestAppContext) {
    let (view, cx) = mount(cx, false);
    let total = view.read_with(cx, |v, _| v.stats().nodes);
    view.update(cx, |v, cx| {
        v.update_components(delta(0), cx);
    });
    draw(cx);
    assert!(built(&view, cx) * 10 >= total * 9, "{} of {total}", built(&view, cx));
}

/// The cache changes no box: after the same deltas (a text, a border
/// colour, a button label), every node paints where it does without it.
#[gpui::test]
fn the_cache_paints_every_node_where_the_uncached_view_does(cx: &mut TestAppContext) {
    let mut placed = Vec::new();
    for cache in [false, true] {
        let mut app = cx.clone();
        let (view, vcx) = mount(&mut app, cache);
        view.update(vcx, |v, _| v.record_bounds(true));
        draw(vcx);
        let deltas = [
            json!({"id": "t17", "component": "Text", "text": "Item 17 changed, and longer than one line of the card", "variant": "caption"}),
            json!({"id": "c3", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": 4, "width": 196, "padding": 8, "borderWidth": 1, "borderColor": "$color.primary", "borderRadius": 8}, "children": ["t3", "r3", "b3"]}),
            json!({"id": "b40", "component": "Button", "label": "Open forty", "variant": "outline", "size": "sm"}),
        ];
        for d in deltas {
            view.update(vcx, |v, cx| {
                v.update_components(vec![serde_json::from_value(d).unwrap()], cx);
            });
            draw(vcx);
        }
        let ids: Vec<String> = view.read_with(vcx, |v, _| v.placed_nodes().iter().filter(|n| !n.removed && !n.hidden).map(|n| n.id.clone()).collect());
        let bounds: Vec<(String, Option<gpui::Bounds<gpui::Pixels>>)> = view.read_with(vcx, |v, _| ids.iter().map(|id| (id.clone(), v.painted_bounds(id))).collect());
        placed.push(bounds);
    }
    assert_eq!(placed[0].len(), placed[1].len());
    for (a, b) in placed[0].iter().zip(&placed[1]) {
        assert_eq!(a, b, "{} paints at the same box", a.0);
    }
}

/// `cargo test -p eui-gpui --release --test node_cache -- --ignored --nocapture`:
/// the delta frame and a frame with nothing changed, cache off vs on (gpui's
/// test platform: element building, layout and prepaint, no raster).
#[gpui::test]
#[ignore = "a bench: run it by hand in release"]
fn node_cache_bench(cx: &mut TestAppContext) {
    for cache in [false, true, false, true] {
        let mut app = cx.clone();
        let (view, vcx) = mount(&mut app, cache);
        let (mut delta_ms, mut idle_ms) = (Vec::new(), Vec::new());
        for k in 0..120 {
            view.update(vcx, |v, cx| {
                v.update_components(delta(k), cx);
            });
            let t = std::time::Instant::now();
            draw(vcx);
            delta_ms.push(t.elapsed().as_secs_f64() * 1000.0);
            let t = std::time::Instant::now();
            draw(vcx);
            idle_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let med = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            (v[v.len() / 2], v[v.len() * 95 / 100])
        };
        let (d50, d95) = med(&mut delta_ms[20..].to_vec());
        let (i50, i95) = med(&mut idle_ms[20..].to_vec());
        println!("[node-cache] cache {}: delta frame p50 {d50:.3} / p95 {d95:.3} ms · nothing-changed frame p50 {i50:.3} / p95 {i95:.3} ms", if cache { "on " } else { "off" });
    }
}

/// `cargo test -p eui-gpui --release --test node_cache unit_size_bench -- --ignored --nocapture`:
/// what a unit's size is worth. 40 cards of `m` nodes (a Box and `m - 1`
/// Texts), one card's text written per frame; the frame with the cache
/// (every card a unit) against without, per card size. Where the cached
/// frame stops winning is the unit threshold (`UNIT_MIN_NODES`).
#[gpui::test]
#[ignore = "a bench: run it by hand in release"]
fn unit_size_bench(cx: &mut TestAppContext) {
    for m in [2usize, 3, 4, 6, 8, 12, 16, 32] {
        let mut line = format!("[unit-size] {m:>2} nodes/card:");
        for cache in [false, true] {
            let cards: Vec<Value> = (0..40)
                .map(|i| {
                    let texts: Vec<Value> = (0..m - 1).map(|k| json!({"id": format!("t{i}_{k}"), "component": "Text", "props": {"text": {"@path": format!("/t/{i}/{k}")}}})).collect();
                    json!({"id": format!("c{i}"), "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": 140, "padding": 4}, "children": texts})
                })
                .collect();
            let tree = json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "flexWrap": "wrap", "gap": 4, "width": 1200}, "children": cards});
            let data: Value = Value::Array((0..40).map(|i| Value::Array((0..m - 1).map(|k| json!(format!("card {i} line {k}"))).collect())).collect());
            let mut app = cx.clone();
            app.update(gpui_component::init);
            let options = SurfaceViewOptions { surface_id: "cards".into(), theme: eui_core::themes::builtin_theme("neutral"), mode: eui_core::theme::Mode::Dark, host: Rc::new(eui_gpui::host::NoHost), ..Default::default() };
            let (pane, vcx) = app.add_window_view(move |window, cx| {
                let view = cx.new(|cx| SurfaceView::new(options, window, cx));
                view.update(cx, |v, cx| {
                    v.set_row_cache(cache, cx);
                    let out = v.set_nested(serde_json::from_value(tree).unwrap(), cx);
                    assert!(out.issues.is_empty(), "{:?}", out.issues);
                    v.set_data("/t", Some(data), cx).unwrap();
                });
                Pane { view }
            });
            let view = pane.read_with(vcx, |p, _| p.view.clone());
            for _ in 0..20 {
                draw(vcx);
            }
            let mut ms = Vec::new();
            for k in 0..150 {
                view.update(vcx, |v, cx| v.set_data("/t/17/0", Some(json!(format!("changed {k}"))), cx)).unwrap();
                let t = std::time::Instant::now();
                draw(vcx);
                ms.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            let mut ms = ms[30..].to_vec();
            ms.sort_by(f64::total_cmp);
            // A whole redraw (`Window::refresh`) and a notify of the view:
            // every unit builds (in place, with the cache).
            let mut refresh = Vec::new();
            let mut notify = Vec::new();
            for _ in 0..60 {
                vcx.update(|window, _| window.refresh());
                let t = std::time::Instant::now();
                draw(vcx);
                refresh.push(t.elapsed().as_secs_f64() * 1000.0);
                view.update(vcx, |_, cx| cx.notify());
                let t = std::time::Instant::now();
                draw(vcx);
                notify.push(t.elapsed().as_secs_f64() * 1000.0);
                for _ in 0..6 {
                    draw(vcx);
                }
            }
            let med = |v: &mut Vec<f64>| {
                v.sort_by(f64::total_cmp);
                v[v.len() / 2]
            };
            line.push_str(&format!("  {}: one change {:.3} · refresh {:.3} · notify {:.3} ms", if cache { "cache" } else { "plain" }, ms[ms.len() / 2], med(&mut refresh), med(&mut notify)));
        }
        println!("{line}");
    }
}
