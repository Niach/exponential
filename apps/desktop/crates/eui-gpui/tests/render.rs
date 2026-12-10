//! The painter against the shared fixtures, in a headless gpui test window:
//! every catalog case and the kitchen sink paint in every built-in theme ×
//! mode with no `Unknown` (and again with every overlay open), the
//! geometry fixtures paint every node exactly at the core's frame (LTR and
//! RTL), presses reach the host, overlays open and close, the bench tree's
//! cold pass stays in budget. Interaction and keyboard tests live in
//! `tests/interaction.rs`. Text fields are never DRAWN focused here (a
//! focused gpui-component input asks a test window for a native view); the
//! #VAPP-288 field-write cases focus one and never draw it.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use eui_core::extension::define_extension;
use eui_core::measure::LeafRequest;
use eui_core::theme::Mode;
use eui_core::themes::builtin_theme;
use eui_core::{ExtensionDef, FlatComponent, NestedNode, A2UI_BASIC_CATALOG_ID};
use eui_gpui::extension::{ExtensionPainter, PaintContext};
use eui_gpui::host::{ActionEvent, HostPlugin, InputEvent, PaintError};
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{div, prelude::*, px, AnyElement, App, Entity, TestAppContext, VisualTestContext, Window};
use serde::Deserialize;
use serde_json::{json, Value};

const VERSION: &str = eui_core::catalog::A2UI_VERSION;

fn fixture(name: &str) -> Value {
    let path = format!("{}/../../../../packages/exponential-ui/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[derive(Default)]
struct Log {
    paint_errors: Vec<PaintError>,
    actions: Vec<ActionEvent>,
    inputs: Vec<InputEvent>,
    unknown: Vec<String>,
}

#[derive(Clone, Default)]
struct Recorder(Rc<RefCell<Log>>);

impl HostPlugin for Recorder {
    fn on_action(&self, event: &ActionEvent, _cx: &mut App) {
        self.0.borrow_mut().actions.push(event.clone());
    }
    fn on_input(&self, event: &InputEvent, _cx: &mut App) {
        self.0.borrow_mut().inputs.push(event.clone());
    }
    fn open_url(&self, _url: &str, _cx: &mut App) {}
    fn on_paint_error(&self, error: &PaintError, _cx: &mut App) {
        self.0.borrow_mut().paint_errors.push(error.clone());
    }
    fn on_unknown(&self, node: &eui_core::surface::PlacedNode) {
        self.0.borrow_mut().unknown.push(node.id.clone());
    }
}

/// The extension fixture's `TrendLine`, painted as a bar row.
struct TrendLine;

impl ExtensionPainter for TrendLine {
    fn measure(&self, leaf: &LeafRequest, wrap: Option<f32>, _: &mut Window, _: &mut App) -> Option<(f32, f32)> {
        let n = leaf.props.get("values").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0) as f32;
        Some((wrap.filter(|w| *w > 0.0).unwrap_or(n * 6.0), 24.0))
    }
    fn paint(&self, ctx: PaintContext, _: &mut Window, _: &mut App) -> AnyElement {
        let values: Vec<f64> = ctx.node.props.get("values").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
        let max = values.iter().copied().fold(1.0, f64::max);
        let mut row = div().size_full().flex().flex_row().items_end().gap(px(1.0));
        for v in values {
            row = row.child(div().w(px(4.0)).h(px((ctx.height as f64 * v / max) as f32)).bg(gpui::blue()));
        }
        row.children(ctx.children).into_any_element()
    }
}

/// A painter that panics (a prop it cannot paint).
struct Broken(Rc<std::cell::Cell<u32>>);

impl ExtensionPainter for Broken {
    fn measure(&self, _: &LeafRequest, _: Option<f32>, _: &mut Window, _: &mut App) -> Option<(f32, f32)> {
        Some((40.0, 24.0))
    }
    fn paint(&self, _: PaintContext, _: &mut Window, _: &mut App) -> AnyElement {
        self.0.set(self.0.get() + 1);
        panic!("boom {}", self.0.get())
    }
}

#[path = "support/crash_report.rs"]
mod crash_report;

fn init(cx: &mut TestAppContext) {
    // #EXP-1967: a fault (one SIGILL so far) prints its rip, stack and maps.
    crash_report::install();
    cx.update(gpui_component::init);
}

fn open(cx: &mut TestAppContext, options: SurfaceViewOptions) -> (Entity<SurfaceView>, &mut VisualTestContext) {
    cx.add_window_view(move |window, cx| SurfaceView::new(options, window, cx))
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn nodes(view: &Entity<SurfaceView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |v, _| v.stats().nodes)
}

fn kitchen_sink() -> NestedNode {
    serde_json::from_value(fixture("kitchen-sink.json")).expect("kitchen-sink.json")
}

fn load_kitchen(view: &Entity<SurfaceView>, cx: &mut VisualTestContext) {
    view.update(cx, |v, cx| {
        let outcome = v.set_nested(kitchen_sink(), cx);
        assert!(outcome.issues.is_empty(), "{:?}", outcome.issues);
        let posts: Vec<Value> = (0..30).map(|i| json!({"title": format!("Post {i} about self-hosting"), "score": format!("{}", 10 + i)})).collect();
        v.set_data("/posts", Some(Value::Array(posts)), cx).unwrap();
        v.set_data("/draft/title", Some(json!("Hello")), cx).unwrap();
        v.set_data("/ui/confirmOpen", Some(json!(false)), cx).unwrap();
        v.set_viewport_height(800.0, cx);
    });
}

#[derive(Deserialize)]
struct ComponentCase {
    name: String,
    node: NestedNode,
}

#[derive(Deserialize)]
struct MacroCase {
    name: String,
    input: NestedNode,
}

#[derive(Deserialize)]
struct BasicCase {
    name: String,
    components: Vec<FlatComponent>,
}

#[derive(Deserialize)]
struct ExtensionCase {
    name: String,
    #[serde(rename = "catalogId")]
    catalog_id: String,
    components: Vec<FlatComponent>,
}

/// Every overlay the surface could open, opened (triggers' targets and
/// the natives with an `open` prop or a popup).
fn open_everything(view: &Entity<SurfaceView>, cx: &mut VisualTestContext) {
    view.update(cx, |v, cx| {
        let nodes = v.surface_mut().nodes();
        let mut ids: Vec<String> = nodes.iter().filter(|n| !n.removed).filter_map(|n| n.trigger_for.clone()).collect();
        ids.extend(nodes.iter().filter(|n| !n.removed && n.part.is_none() && matches!(n.component.as_str(), "Select" | "DatePicker" | "DateRangePicker" | "TimePicker" | "Dialog" | "Drawer" | "Popover" | "Tooltip" | "Menu" | "ChipInput" | "Toast")).map(|n| n.id.clone()));
        ids.sort();
        ids.dedup();
        for id in ids {
            v.surface_mut().set_open(&id, true);
        }
        cx.notify();
    });
}

fn unknown_ids(view: &Entity<SurfaceView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.update(cx, |v, _| v.surface_mut().nodes().into_iter().filter(|n| !n.removed && n.component == "Unknown").map(|n| n.id).collect())
}

#[gpui::test]
fn every_catalog_component_and_macro_case_paints_in_every_theme_and_mode(cx: &mut TestAppContext) {
    init(cx);
    let components: Vec<ComponentCase> = serde_json::from_value(fixture("catalog-components.json")["cases"].clone()).unwrap();
    let macros: Vec<MacroCase> = serde_json::from_value(fixture("catalog-macros.json")["cases"].clone()).unwrap();
    let cases: Vec<(String, NestedNode)> = components.into_iter().map(|c| (c.name, c.node)).chain(macros.into_iter().map(|c| (c.name, c.input))).collect();
    assert!(cases.len() > 400);
    let mut painted = 0;
    for theme in ["neutral", "exponential", "playful", "orange"] {
        for mode in [Mode::Light, Mode::Dark] {
            let (view, vcx) = open(cx, SurfaceViewOptions { theme: Some(builtin_theme(theme).unwrap()), mode, ..Default::default() });
            for (name, node) in &cases {
                view.update(vcx, |v, cx| {
                    v.set_nested(node.clone(), cx);
                });
                draw(vcx);
                assert!(nodes(&view, vcx) > 0, "{name}");
                let lower = name.to_lowercase();
                if !lower.contains("unknown") && !lower.contains("placeholder") && !lower.contains("not see") {
                    let unknown = unknown_ids(&view, vcx);
                    assert!(unknown.is_empty(), "{theme}/{mode:?} {name}: Unknown {unknown:?}");
                }
                if theme == "neutral" && mode == Mode::Light {
                    open_everything(&view, vcx);
                    draw(vcx);
                }
                painted += 1;
            }
        }
    }
    assert!(painted > 2400, "{painted}");
}

#[gpui::test]
fn every_basic_catalog_case_paints(cx: &mut TestAppContext) {
    init(cx);
    let (view, cx) = open(cx, SurfaceViewOptions { catalog_id: A2UI_BASIC_CATALOG_ID.into(), ..Default::default() });
    let cases: Vec<BasicCase> = serde_json::from_value(fixture("catalog-basic-map.json")["cases"].clone()).unwrap();
    for c in cases {
        view.update(cx, |v, cx| {
            v.apply(&json!({"version": VERSION, "updateComponents": {"surfaceId": "surface", "components": c.components}}), cx).unwrap();
        });
        draw(cx);
        assert!(nodes(&view, cx) > 0, "{}", c.name);
    }
}

#[gpui::test]
fn every_extension_case_paints_with_a_registered_painter(cx: &mut TestAppContext) {
    init(cx);
    let file = fixture("catalog-extension.json");
    let def: ExtensionDef = serde_json::from_value(file["extension"].clone()).unwrap();
    let ext = define_extension(def).expect("valid extension");
    let cases: Vec<ExtensionCase> = serde_json::from_value(file["cases"].clone()).unwrap();
    for c in cases {
        let log = Recorder::default();
        let options = SurfaceViewOptions { catalog_id: c.catalog_id.clone(), extensions: vec![ext.clone()], host: Rc::new(log.clone()), ..Default::default() };
        let (view, vcx) = open(cx, options);
        view.update(vcx, |v, cx| {
            v.register_painter("TrendLine", Box::new(TrendLine));
            v.apply(&json!({"version": VERSION, "updateComponents": {"surfaceId": "surface", "components": c.components}}), cx).unwrap();
        });
        draw(vcx);
        draw(vcx);
        assert!(nodes(&view, vcx) > 0, "{}", c.name);
        if c.name.contains("native passes through") {
            let (w, h) = view.read_with(vcx, |v, _| {
                let i = v.index_of("root").unwrap();
                let f = v.surface().last_frame(i).unwrap();
                (f.w, f.h)
            });
            assert!(w > 0.0 && h == 24.0, "the TrendLine painter measured it: {w}x{h}");
        }
        if c.name.contains("placeholder") {
            assert!(!log.0.borrow().unknown.is_empty(), "on_unknown fired");
        }
    }
}

#[gpui::test]
fn the_kitchen_sink_paints_in_every_theme_and_mode(cx: &mut TestAppContext) {
    init(cx);
    for theme in ["neutral", "exponential", "playful", "orange"] {
        for mode in [Mode::Light, Mode::Dark] {
            let options = SurfaceViewOptions { theme: Some(builtin_theme(theme).unwrap()), mode, ..Default::default() };
            let (view, vcx) = open(cx, options);
            load_kitchen(&view, vcx);
            draw(vcx);
            draw(vcx);
            let n = nodes(&view, vcx);
            assert!(n > 100, "{theme}/{mode:?}: {n} nodes");
            assert!(unknown_ids(&view, vcx).is_empty(), "{theme}/{mode:?}: Unknown nodes");
            open_everything(&view, vcx);
            draw(vcx);
            draw(vcx);
            let layers = view.read_with(vcx, |v, _| v.layers().len());
            assert!(layers > 5, "{theme}/{mode:?}: {layers} layers open");
        }
    }
    // Geometry mode (no theme) paints too.
    let (view, vcx) = open(cx, SurfaceViewOptions { theme: None, ..Default::default() });
    load_kitchen(&view, vcx);
    draw(vcx);
    assert!(nodes(&view, vcx) > 50);
}

/// A geometry fixture case replayed through the PAINTER with the fixture's
/// fixed measure: every node's painted bounds = the fixture's frame.
fn replay_geometry(cx: &mut TestAppContext, file: &str) -> usize {
    let fx = fixture(file);
    let round1 = file.contains("round1");
    let mut checked = 0;
    for (name, case) in fx["cases"].as_object().unwrap() {
        let width = case["width"].as_f64().unwrap() as f32;
        let direction = case["direction"].as_str().unwrap();
        let measures = if round1 { &case["measures"] } else { &fx["measures"] };
        let sizes: std::collections::HashMap<String, (f32, f32)> = measures.as_object().unwrap().iter().map(|(id, m)| (id.clone(), (m["w"].as_f64().unwrap() as f32, m["h"].as_f64().unwrap() as f32))).collect();
        let mut tree = fx["surface"].clone();
        tree["style"]["direction"] = json!(direction);
        let tree: NestedNode = serde_json::from_value(tree).unwrap();
        let theme = if round1 { builtin_theme("neutral") } else { None };
        let settings = eui_core::surface::SurfaceSettings { hover: case["context"]["hover"].as_bool().unwrap_or(true), ..Default::default() };
        let options = SurfaceViewOptions {
            theme,
            mode: Mode::Light,
            expand_controls: round1.then_some(false),
            fixed_measure: Some(eui_core::measure::FixedMeasure::with_sizes(sizes)),
            settings: Some(settings),
            width: Some(width),
            ..Default::default()
        };
        let (view, vcx) = open(cx, options);
        view.update(vcx, |v, cx| {
            v.record_bounds(true);
            let outcome = v.set_nested(tree, cx);
            assert!(outcome.issues.is_empty(), "{name}: {:?}", outcome.issues);
            if round1 {
                v.set_data("", Some(fx["data"].clone()), cx).unwrap();
            }
        });
        draw(vcx);
        draw(vcx);
        // gpui snaps element bounds to whole device pixels (scale 1 here).
        let tol = (fx["tolerancePx"].as_f64().unwrap_or(0.0) as f32).max(0.51);
        view.read_with(vcx, |v, _| {
            assert_eq!(v.is_rtl(), direction == "rtl", "{name}: direction");
            let o = v.origin();
            for want in case["frames"].as_array().unwrap() {
                let id = want["id"].as_str().unwrap();
                // #EXP-2685: a `display: none` box and its subtree (zero
                // frames) paint nothing.
                let none = want["w"].as_f64() == Some(0.0) && want["h"].as_f64() == Some(0.0);
                if none && v.painted_bounds(id).is_none() {
                    checked += 1;
                    continue;
                }
                let b = v.painted_bounds(id).unwrap_or_else(|| panic!("{file} {name}: {id} was not painted"));
                let got = [f32::from(b.origin.x - o.x), f32::from(b.origin.y - o.y), f32::from(b.size.width), f32::from(b.size.height)];
                for (k, key) in ["x", "y", "w", "h"].iter().enumerate() {
                    let e = want[*key].as_f64().unwrap() as f32;
                    assert!((got[k] - e).abs() <= tol, "{file} {name}: {id}.{key} painted at {}, the core put it at {e}", got[k]);
                }
                checked += 1;
            }
        });
    }
    checked
}

#[gpui::test]
fn the_geometry_fixtures_paint_every_node_at_its_frame_ltr_and_rtl(cx: &mut TestAppContext) {
    init(cx);
    let a = replay_geometry(cx, "layout-geometry.json");
    let b = replay_geometry(cx, "layout-geometry-round1.json");
    assert!(a > 150 && b > 150, "{a} + {b} frames checked");
}

#[gpui::test]
fn presses_reach_the_host_and_overlays_open_and_close(cx: &mut TestAppContext) {
    init(cx);
    let log = Recorder::default();
    let (view, cx) = open(cx, SurfaceViewOptions { host: Rc::new(log.clone()), ..Default::default() });
    load_kitchen(&view, cx);
    draw(cx);

    // A Button press fires its action.
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            let i = v.index_of("hdr_scan").expect("hdr_scan");
            v.press(i, window, cx);
        })
    });
    draw(cx);
    {
        let log = log.0.borrow();
        let scan = log.actions.iter().find(|a| a.name == "scan").expect("scan action");
        assert_eq!(scan.component_id, "hdr_scan");
        assert_eq!(scan.surface_id, "surface");
        assert_eq!(scan.event, "press");
    }

    // The dialog trigger opens a layer; Escape closes it.
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            let i = v.index_of("dialog_trigger").expect("dialog_trigger");
            v.press(i, window, cx);
        })
    });
    draw(cx);
    let dialog_open = |view: &Entity<SurfaceView>, cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.layers().iter().any(|l| l.kind == "Dialog"));
    let confirm = view.read_with(cx, |v, _| v.surface().get_data("/ui/confirmOpen").cloned());
    assert!(dialog_open(&view, cx), "the dialog's layer is open");
    assert_eq!(confirm, Some(json!(true)), "the bound open prop wrote through");
    let closed = cx.update(|window, cx| view.update(cx, |v, cx| v.escape(window, cx)));
    assert!(closed);
    draw(cx);
    assert!(!dialog_open(&view, cx), "Escape closed it");
    draw(cx);
    let (focused, trigger) = view.read_with(cx, |v, _| (v.focused(), v.index_of("dialog_trigger")));
    assert_eq!(focused, trigger, "focus went back to the trigger");

    // A tab press changes the selection (the panels swap).
    let hidden = |view: &Entity<SurfaceView>, cx: &mut VisualTestContext, id: &str| view.read_with(cx, |v, _| v.surface().layout_node(v.surface().index_of(id).unwrap()).unwrap().hidden);
    assert!(!hidden(&view, cx, "tab_issue"));
    assert!(hidden(&view, cx, "tab_run"));
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            let i = v.index_of("tabs.tab.1").expect("second tab");
            v.press(i, window, cx);
        })
    });
    draw(cx);
    assert!(hidden(&view, cx, "tab_issue"));
    assert!(!hidden(&view, cx, "tab_run"));

    // An unbound checkbox flips at once (painter mirror) and reports it.
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            let i = v.index_of("form_agree").expect("checkbox");
            v.press(i, window, cx);
        })
    });
    draw(cx);

    // Tab moves focus in tree order (from the trigger focus went back to).
    let (order, before) = view.read_with(cx, |v, _| (v.focus_order(), v.focused()));
    let first = cx.update(|window, cx| view.update(cx, |v, cx| v.focus_next(false, window, cx)));
    assert_eq!(first, eui_gpui::view::next_focus(&order, before, false));
    let second = cx.update(|window, cx| view.update(cx, |v, cx| v.focus_next(false, window, cx)));
    assert_eq!(second, eui_gpui::view::next_focus(&order, first, false));
    let back = cx.update(|window, cx| view.update(cx, |v, cx| v.focus_next(true, window, cx)));
    assert_eq!(back, first, "Shift-Tab goes back");
}

/// Holds a surface view WITHOUT rendering it, so the test owns every pass.
struct Holder {
    view: Entity<SurfaceView>,
}

impl Render for Holder {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui::test]
fn the_bench_tree_cold_pass_stays_in_budget_and_a_steady_pass_measures_nothing(cx: &mut TestAppContext) {
    init(cx);
    // Process-wide statics (the parsed catalog, macro table, themes, recipe
    // index) are built once by the first surface of the process; warm them
    // with a throwaway core surface so the number below is a SURFACE's cold
    // pass, not the process start.
    {
        let mut warm = eui_core::surface::Surface::new("warm", Default::default());
        warm.set_nested(eui_core::bench::bench_tree(20));
        warm.set_viewport(900.0, 0.0, None);
        let started = Instant::now();
        warm.layout(&mut eui_core::measure::FixedMeasure::default());
        eprintln!("[exponential-ui gpui] process warm-up (core, FixedMeasure, 20 nodes): {} µs", started.elapsed().as_micros());
    }
    // The cold pass of a FRESH view, five times (each its own first pass;
    // the minimum filters out scheduler noise from the parallel tests).
    let mut runs = Vec::new();
    for _ in 0..5 {
        let window = cx.add_window(|window, cx| Holder { view: cx.new(|cx| SurfaceView::new(SurfaceViewOptions::default(), window, cx)) });
        let cold = window
            .update(cx, |holder, window, cx| {
                holder.view.update(cx, |v, cx| {
                    v.set_nested(eui_core::bench::bench_tree(200), cx);
                    v.set_width(900.0, cx);
                    v.layout_now(window, cx).clone()
                })
            })
            .unwrap();
        runs.push((window, cold));
    }
    let (window, _) = runs.last().cloned().unwrap();
    let cold = runs.iter().map(|(_, s)| s.clone()).min_by_key(|s| s.wall_ns).unwrap();
    let pass = |cx: &mut TestAppContext| window.update(cx, |holder, window, cx| holder.view.update(cx, |v, cx| v.layout_now(window, cx).clone())).unwrap();
    eprintln!(
        "[exponential-ui gpui] bench cold (best of 5 fresh views): {} nodes · {} measure calls · {} upcalls · {} rounds · core {} µs · wall {} µs ({}); all: {:?} µs",
        cold.nodes,
        cold.measure_calls,
        cold.upcalls,
        cold.measure_rounds,
        cold.layout_ns / 1000,
        cold.wall_ns / 1000,
        if cfg!(debug_assertions) { "debug" } else { "release" },
        runs.iter().map(|(_, s)| s.wall_ns / 1000).collect::<Vec<_>>()
    );
    assert_eq!(cold.passes, 1, "the first pass is the cold one");
    assert!(cold.nodes >= 200);
    assert!(cold.measure_calls > 0);
    if !cfg!(debug_assertions) {
        assert!(cold.wall_ns < 3_000_000, "cold pass {} µs", cold.wall_ns / 1000);
    }
    let steady = pass(cx);
    eprintln!("[exponential-ui gpui] bench steady: {} measure calls · core {} µs · wall {} µs", steady.measure_calls, steady.layout_ns / 1000, steady.wall_ns / 1000);
    assert_eq!(steady.measure_calls, 0, "nothing changed: the memo answers");
    let mut best = u64::MAX;
    for _ in 0..10 {
        best = best.min(pass(cx).wall_ns);
    }
    eprintln!("[exponential-ui gpui] bench steady best of 10: {} µs", best / 1000);
    // For comparison: the core alone, cold, on its fixed measure.
    let mut core = eui_core::surface::Surface::new("core", Default::default());
    core.set_nested(eui_core::bench::bench_tree(200));
    core.set_viewport(900.0, 0.0, None);
    let out = core.layout(&mut eui_core::measure::FixedMeasure { sizes: Default::default(), wrap: true });
    eprintln!("[exponential-ui gpui] core alone cold (FixedMeasure, 200 nodes, after the view): {} µs", out.layout_ns / 1000);
}

#[gpui::test]
fn a_full_frame_of_the_bench_tree_draws(cx: &mut TestAppContext) {
    init(cx);
    let (view, cx) = open(cx, SurfaceViewOptions::default());
    view.update(cx, |v, cx| {
        v.set_nested(eui_core::bench::bench_tree(200), cx);
    });
    draw(cx);
    draw(cx);
    let started = Instant::now();
    draw(cx);
    eprintln!("[exponential-ui gpui] bench frame (layout + element tree + paint): {} µs", started.elapsed().as_micros());
    assert!(nodes(&view, cx) >= 200);
}

#[gpui::test]
fn typing_debounces_one_change_per_burst_writes_through_and_echoes_apply_when_idle(cx: &mut TestAppContext) {
    init(cx);
    let log = Recorder::default();
    let host = Rc::new(log.clone());
    let window = cx.add_window(move |window, cx| Holder { view: cx.new(|cx| SurfaceView::new(SurfaceViewOptions { host, ..Default::default() }, window, cx)) });
    let with_view = |cx: &mut TestAppContext, f: &dyn Fn(&mut SurfaceView, &mut Window, &mut gpui::Context<SurfaceView>)| {
        window.update(cx, |holder, window, cx| holder.view.update(cx, |v, cx| f(v, window, cx))).unwrap();
    };
    with_view(cx, &|v, window, cx| {
        v.set_nested(kitchen_sink(), cx);
        v.set_data("/draft/title", Some(json!("Hello")), cx).unwrap();
        v.layout_now(window, cx);
    });
    let field = "echo_field.field";
    with_view(cx, &|v, _, cx| assert_eq!(v.field_text(field, cx).as_deref(), Some("Hello")));
    for ch in [" ", "w", "o", "r", "l", "d"] {
        with_view(cx, &|v, window, cx| assert!(v.type_into(field, ch, window, cx)));
        cx.executor().advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
    }
    assert!(log.0.borrow().inputs.is_empty(), "nothing sent inside the 150 ms debounce");
    cx.executor().advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();
    {
        let log = log.0.borrow();
        assert_eq!(log.inputs.len(), 1, "one debounced change: {:?}", log.inputs);
        let e = &log.inputs[0];
        assert_eq!(e.kind, eui_gpui::host::InputKind::Change);
        assert_eq!(e.value, json!("Hello world"));
        assert_eq!(e.revision, 6);
        assert_eq!(e.component_id, "echo_field");
        assert_eq!(e.path.as_deref(), Some("/draft/title"));
    }
    with_view(cx, &|v, _, _| assert_eq!(v.surface().get_data("/draft/title"), Some(&json!("Hello world")), "the bound value wrote through"));
    // A host echo lands in the idle, unfocused field.
    with_view(cx, &|v, window, cx| {
        v.set_data("/draft/title", Some(json!("Echoed")), cx).unwrap();
        v.layout_now(window, cx);
    });
    with_view(cx, &|v, _, cx| assert_eq!(v.field_text(field, cx).as_deref(), Some("Echoed")));
    // An edit outstanding (inside the debounce) wins over a stale echo.
    with_view(cx, &|v, window, cx| {
        v.type_into(field, "!", window, cx);
        v.set_data("/draft/title", Some(json!("Stale")), cx).unwrap();
        v.layout_now(window, cx);
    });
    with_view(cx, &|v, _, cx| assert_eq!(v.field_text(field, cx).as_deref(), Some("Echoed!")));
}

/// #VAPP-288 `fieldWrites` (interactions-round1.json): the echo rule keeps a
/// focused field's text against a host write, a PROGRAMMATIC write (an
/// action's `set`) wins over the focus and an edit in flight. The field
/// here IS focused (its gpui handle) but never drawn.
#[gpui::test]
fn field_write_cases_keep_the_echo_rule_and_adopt_programmatic_writes(cx: &mut TestAppContext) {
    init(cx);
    let f = fixture("interactions-round1.json");
    for c in f["fieldWrites"].as_array().unwrap() {
        let name = c["name"].as_str().unwrap().to_string();
        let host = Rc::new(Recorder::default());
        let window = cx.add_window(move |window, cx| Holder { view: cx.new(|cx| SurfaceView::new(SurfaceViewOptions { host, ..Default::default() }, window, cx)) });
        let with_view = |cx: &mut TestAppContext, f: &dyn Fn(&mut SurfaceView, &mut Window, &mut gpui::Context<SurfaceView>)| {
            window.update(cx, |holder, window, cx| holder.view.update(cx, |v, cx| f(v, window, cx))).unwrap();
        };
        let mut save = json!({"id": "save", "component": "Button", "props": {"label": "Save"}});
        if let Some(path) = c.get("pressPath") {
            save["on"] = json!({"press": {"functionCall": {"@call": "set", "args": {"path": path, "value": c["pressValue"]}}}});
        }
        let tree: NestedNode = serde_json::from_value(json!({"id": "root", "component": "Box", "children": [{"id": "draft", "component": "Input", "props": {"label": "Draft", "name": "draft", "value": {"@path": "/draft"}}}, save]})).unwrap();
        let seed = c["seed"].clone();
        with_view(cx, &|v, window, cx| {
            v.set_nested(tree.clone(), cx);
            v.set_data("/draft", Some(seed.clone()), cx).unwrap();
            v.layout_now(window, cx);
        });
        let field = "draft.field";
        for step in c["steps"].as_array().unwrap() {
            match step["op"].as_str().unwrap() {
                "focus" => with_view(cx, &|v, window, cx| assert!(v.focus_field(field, window, cx))),
                "blur" => with_view(cx, &|v, window, cx| v.blur_field(field, window, cx)),
                "type" => with_view(cx, &|v, window, cx| assert!(v.type_into(field, step["text"].as_str().unwrap(), window, cx))),
                "hostWrite" => with_view(cx, &|v, _, cx| v.set_data(step["path"].as_str().unwrap(), Some(step["value"].clone()), cx).unwrap()),
                "press" => with_view(cx, &|v, window, cx| {
                    let i = v.index_of("save").expect("save");
                    v.press(i, window, cx);
                }),
                op => panic!("{name}: unknown op {op}"),
            }
            // Inside the 150 ms debounce: an edit stays in flight.
            cx.executor().advance_clock(std::time::Duration::from_millis(20));
            cx.run_until_parked();
            with_view(cx, &|v, window, cx| {
                v.layout_now(window, cx);
            });
        }
        // The last edit flushes (it writes through).
        cx.executor().advance_clock(std::time::Duration::from_millis(400));
        cx.run_until_parked();
        with_view(cx, &|v, window, cx| {
            v.layout_now(window, cx);
            assert_eq!(v.field_text(field, cx).as_deref(), c["expect"]["text"].as_str(), "{name}: text");
            if let Some(data) = c["expect"].get("data") {
                assert_eq!(v.surface().get_data("/draft"), Some(data), "{name}: /draft");
            }
        });
    }
}

#[gpui::test]
fn a_panicking_painter_paints_nothing_and_reaches_the_host(cx: &mut TestAppContext) {
    // VAPP-103: `onPaintError` — the surface stays, the host hears it once
    // per draw that failed (the host runtime dedupes and forwards it).
    init(cx);
    let file = fixture("catalog-extension.json");
    let def: ExtensionDef = serde_json::from_value(file["extension"].clone()).unwrap();
    let ext = define_extension(def).expect("valid extension");
    let cases: Vec<ExtensionCase> = serde_json::from_value(file["cases"].clone()).unwrap();
    let c = cases.into_iter().find(|c| c.name.contains("native passes through")).expect("the TrendLine case");
    let log = Recorder::default();
    let options = SurfaceViewOptions { catalog_id: c.catalog_id.clone(), extensions: vec![ext], host: Rc::new(log.clone()), ..Default::default() };
    let (view, vcx) = open(cx, options);
    let calls = Rc::new(std::cell::Cell::new(0));
    let components = c.components.clone();
    view.update(vcx, |v, cx| {
        v.register_painter("TrendLine", Box::new(Broken(calls.clone())));
        v.apply(&json!({"version": VERSION, "updateComponents": {"surfaceId": "surface", "components": components}}), cx).unwrap();
    });
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    for _ in 0..4 {
        draw(vcx);
    }
    assert!(nodes(&view, vcx) > 0, "the surface still paints");
    let errors = log.0.borrow().paint_errors.clone();
    assert_eq!(errors.len(), 1, "the host heard the failure once");
    assert_eq!(errors[0].surface_id, "surface");
    assert!(errors[0].message.contains("boom"), "{}", errors[0].message);
    // VAPP-103 rfix: the failed painter never runs again on the same props
    // (it panicked, and logged a backtrace, every frame).
    assert_eq!(calls.get(), 1, "4 frames, one paint attempt");
    // New props: it paints (and fails, and reports) again, once.
    let mut changed = serde_json::to_value(&c.components).unwrap();
    changed[0]["values"] = json!([1, 2]);
    view.update(vcx, |v, cx| {
        v.apply(&json!({"version": VERSION, "updateComponents": {"surfaceId": "surface", "components": changed}}), cx).unwrap();
    });
    for _ in 0..3 {
        draw(vcx);
    }
    std::panic::set_hook(hook);
    assert_eq!(calls.get(), 2);
    assert_eq!(log.0.borrow().paint_errors.len(), 2);
}

/// VAPP-126 (review #1187): a `display: none` subtree (the kitchen sink's
/// SplitView back bar: `display: none` on a wide surface, inside a detail
/// pane that is `display: none` on a phone) is laid out at zero size and
/// clipped; its Button is no tab stop, as on the web.
#[gpui::test]
fn a_display_none_subtree_is_no_tab_stop(cx: &mut TestAppContext) {
    init(cx);
    let (view, cx) = open(cx, SurfaceViewOptions::default());
    load_kitchen(&view, cx);
    draw(cx);
    let (back, new_issue, order, hidden) = view.read_with(cx, |v, _| {
        let back = v.index_of("macros_split.detail.backBar.back").expect("the SplitView back button");
        let new_issue = v.index_of("macros_new").expect("the Toolbar's trailing button");
        (back, new_issue, v.focus_order(), v.surface().layout_node(back).unwrap().hidden)
    });
    assert!(!hidden, "the back button is laid out (zero size), not hidden");
    assert!(!order.contains(&back), "a display:none button is no tab stop");
    assert!(order.contains(&new_issue), "a visible button in the same card is");
}
