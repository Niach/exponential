//! #EXP-2202: a Row's `meta` keeps its natural width in gpui.
//! `fixtures/row-meta.json` replays: each case's tree painted (exponential,
//! dark) in a pane of its `width` and again of the fixture's `wide`; a
//! `natural` id paints as wide at both and ends inside the row at `width`
//! (the title and subtitle take the ellipsis).

use eui_core::NestedNode;
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{div, prelude::*, Bounds, Entity, Pixels, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

const FIXTURE: &str = include_str!("../../../../../packages/exponential-ui/fixtures/row-meta.json");

struct Pane {
    view: Entity<SurfaceView>,
}

impl Render for Pane {
    fn render(&mut self, _window: &mut gpui::Window, _cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div().size_full().child(self.view.clone())
    }
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
}

/// `tree` in a pane `width` wide.
fn open<'a>(cx: &'a mut TestAppContext, tree: &Value, width: f32) -> (Entity<SurfaceView>, &'a mut VisualTestContext) {
    let tree = json!({"id": "pane", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": width}, "children": [tree]});
    let options = SurfaceViewOptions { theme: eui_core::themes::builtin_theme("exponential"), mode: eui_core::theme::Mode::Dark, ..Default::default() };
    let (pane, vcx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| SurfaceView::new(options, window, cx));
        view.update(cx, |v, cx| {
            let out = v.set_nested(serde_json::from_value::<NestedNode>(tree).unwrap(), cx);
            assert!(out.issues.is_empty(), "{:?}", out.issues);
            v.record_bounds(true);
        });
        Pane { view }
    });
    draw(vcx);
    let view = pane.read_with(vcx, |p, _| p.view.clone());
    (view, vcx)
}

fn bounds(view: &Entity<SurfaceView>, cx: &mut VisualTestContext, id: &str, name: &str) -> Bounds<Pixels> {
    view.read_with(cx, |v, _| v.painted_bounds(id)).unwrap_or_else(|| panic!("{name}: {id} painted"))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()
}

#[gpui::test]
fn the_row_meta_fixture_replays(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    let f: Value = serde_json::from_str(FIXTURE).unwrap();
    let wide = f["wide"].as_f64().unwrap() as f32;
    let cases = f["cases"].as_array().unwrap();
    assert!(cases.len() >= 3);
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let width = c["width"].as_f64().unwrap() as f32;
        let row = c["row"].as_str().unwrap();
        let natural = strings(&c["natural"]);
        let at_wide: Vec<f32> = {
            let (view, vcx) = open(cx, &c["tree"], wide);
            natural.iter().map(|id| f32::from(bounds(&view, vcx, id, name).size.width)).collect()
        };
        let (view, vcx) = open(cx, &c["tree"], width);
        let r = bounds(&view, vcx, row, name);
        assert!(f32::from(r.size.width) <= width + 0.5, "{name}: the row fits {width}: {r:?}");
        for (id, w) in natural.iter().zip(at_wide) {
            let b = bounds(&view, vcx, id, name);
            assert!(w > 0.0, "{name}: {id} has a width at {wide}");
            assert!((f32::from(b.size.width) - w).abs() <= 0.5, "{name}: {id} keeps its natural width: {:?} at {width}, {w} at {wide}", b.size.width);
            assert!(f32::from(b.right()) <= f32::from(r.right()) + 0.5, "{name}: {id} ends inside the row at {width}: {b:?} in {r:?}");
        }
        // #EXP-2622: `sameEnd` pairs end at the same inline position.
        for pair in c.get("sameEnd").and_then(Value::as_array).into_iter().flatten().map(strings) {
            let (a, b) = (bounds(&view, vcx, &pair[0], name), bounds(&view, vcx, &pair[1], name));
            assert!((f32::from(a.right()) - f32::from(b.right())).abs() <= 0.5, "{name}: {} ends where {} does at {width}: {a:?} vs {b:?}", pair[0], pair[1]);
        }
    }
}
