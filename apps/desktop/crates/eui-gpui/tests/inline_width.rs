//! #EXP-2706: an inline genUI surface whose root is content-sized (a
//! `subtle`/`button` Select trigger, a Tabs row) hugs its content in a gpui
//! row, the way a web host lifts `.xui-container`: two Selects laid side by
//! side each keep their own width. A root told to stretch (`width: 100%`)
//! and a host-fixed width still fill.

use std::cell::Cell;
use std::rc::Rc;

use eui_core::NestedNode;
use eui_gpui::host::HostPlugin;
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{canvas, div, prelude::*, px, App, Entity, TestAppContext, Window};
use serde_json::{json, Value};

struct Quiet;

impl HostPlugin for Quiet {
    fn open_url(&self, _url: &str, _cx: &mut App) {}
}

/// The window's root: a 600 px row of the surfaces, then a probe that
/// records where the row's content ends.
struct Row {
    views: Vec<Entity<SurfaceView>>,
    end: Rc<Cell<f32>>,
}

impl Render for Row {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let end = self.end.clone();
        div()
            .w(px(600.0))
            .flex()
            .flex_row()
            .children(self.views.iter().map(|v| div().flex().min_w_0().child(v.clone())))
            .child(canvas(move |bounds, _, _| end.set(f32::from(bounds.origin.x)), |_, _, _, _| {}).size_0())
    }
}

fn select(id: &str, label: &str, style: Option<Value>) -> Value {
    let mut node = json!({"id": id, "component": "Select", "props": {"triggerVariant": "subtle", "name": id, "value": "a", "options": [{"label": label, "value": "a"}]}});
    if let Some(style) = style {
        node["style"] = style;
    }
    node
}

/// Mounts one surface per root in a row; answers where the row's content ends.
fn row_end(cx: &mut TestAppContext, roots: Vec<Value>, width: Option<f32>) -> (f32, Vec<bool>) {
    cx.update(gpui_component::init);
    let end = Rc::new(Cell::new(-1.0));
    let (row, vcx) = cx.add_window_view({
        let end = end.clone();
        move |_, _| Row { views: Vec::new(), end }
    });
    let mut views = Vec::new();
    for root in roots {
        let options = SurfaceViewOptions { surface_id: "inline".into(), theme: eui_core::themes::builtin_theme("neutral"), mode: eui_core::theme::Mode::Dark, host: Rc::new(Quiet), width, ..Default::default() };
        let view = vcx.update(|window, cx| cx.new(|cx| SurfaceView::new(options, window, cx)));
        let tree: NestedNode = serde_json::from_value(root).unwrap();
        view.update(vcx, |v, cx| {
            let out = v.set_nested(tree, cx);
            assert!(out.issues.is_empty(), "{:?}", out.issues);
        });
        views.push(view);
    }
    let shown = views.clone();
    row.update(vcx, |r, cx| {
        r.views = shown;
        cx.notify();
    });
    for _ in 0..3 {
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.run_until_parked();
    }
    let hugs = vcx.update(|_, cx| views.iter().map(|v| v.read(cx).hugs()).collect());
    (end.get(), hugs)
}

#[gpui::test]
fn content_sized_selects_side_by_side_each_hug_their_content(cx: &mut TestAppContext) {
    let (end, hugs) = row_end(cx, vec![select("team", "Exponential", None), select("board", "Desktop", None)], None);
    assert_eq!(hugs, [true, true]);
    // Old code: each surface took its parent's whole width, the row ran
    // out at 600 and the second Select was squeezed off.
    assert!(end > 60.0 && end < 360.0, "the two triggers end at {end}");
}

#[gpui::test]
fn content_sized_tabs_hug_their_headers(cx: &mut TestAppContext) {
    let tabs = json!({"id": "tabs", "component": "Tabs", "props": {"tabs": [{"label": "Chat", "value": "chat"}, {"label": "Issue", "value": "issue"}], "value": "chat"}});
    let (end, hugs) = row_end(cx, vec![tabs], None);
    assert_eq!(hugs, [true]);
    assert!(end > 40.0 && end < 300.0, "the tab row ends at {end}");
}

#[gpui::test]
fn a_root_told_to_stretch_still_fills(cx: &mut TestAppContext) {
    let (end, hugs) = row_end(cx, vec![select("wide", "Exponential", Some(json!({"width": "100%"})))], None);
    assert_eq!(hugs, [false]);
    assert!((end - 600.0).abs() < 1.0, "a stretching root ends at {end}");
}

#[gpui::test]
fn a_host_fixed_width_still_fills(cx: &mut TestAppContext) {
    let (end, hugs) = row_end(cx, vec![select("fixed", "Exponential", None)], Some(500.0));
    assert_eq!(hugs, [false]);
    assert!(end > 400.0, "a fixed-width surface ends at {end}");
}
