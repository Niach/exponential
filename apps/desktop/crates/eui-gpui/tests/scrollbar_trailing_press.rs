//! #EXP-2348: a scroll container's overlay scrollbar (gpui-component's,
//! `view/scrollbar.rs`) sits over the container's right edge. A small
//! trailing control there (the IDE sidebar's Teams `+`) keeps its press
//! while the bar shows: the bar steps aside while the pointer is on the
//! control, and keeps the strip everywhere else (a press on the bare
//! track still jumps the list).

use std::cell::RefCell;
use std::rc::Rc;

use eui_core::NestedNode;
use eui_gpui::host::{ActionEvent, HostPlugin};
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{point, px, App, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

#[derive(Clone, Default)]
struct Recorder(Rc<RefCell<Vec<ActionEvent>>>);

impl HostPlugin for Recorder {
    fn on_action(&self, event: &ActionEvent, _cx: &mut App) {
        self.0.borrow_mut().push(event.clone());
    }
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_trailing_control_under_the_scrollbar_keeps_its_press(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    let rows: Vec<Value> = (0..30).map(|i| json!({"id": format!("row{i}"), "component": "Box", "style": {"height": 28, "flexShrink": 0}})).collect();
    let mut children = vec![json!({
        "id": "band", "component": "Box",
        "style": {"display": "flex", "flexDirection": "row", "justifyContent": "flex-end", "alignItems": "center", "height": 28, "flexShrink": 0, "paddingRight": 4},
        "children": [{"id": "add", "component": "Button", "props": {"label": "New team", "icon": "ui-add", "variant": "ghost", "size": "icon-xs"}, "style": {"width": 20, "height": 20},
                      "on": {"press": {"event": {"name": "add"}}}}]
    })];
    children.extend(rows);
    let tree = json!({"id": "root", "component": "Box", "style": {"width": 280}, "children": [
        {"id": "scroll", "component": "Box", "style": {"width": 280, "height": 300, "overflowY": "auto", "display": "flex", "flexDirection": "column"}, "children": children}
    ]});
    let log = Recorder::default();
    let options = SurfaceViewOptions { theme: eui_core::themes::builtin_theme("neutral"), mode: eui_core::theme::Mode::Light, host: Rc::new(log.clone()), ..Default::default() };
    let (view, cx) = cx.add_window_view(move |window, cx| SurfaceView::new(options, window, cx));
    view.update(cx, |v, cx| {
        let out = v.set_nested(serde_json::from_value::<NestedNode>(tree).unwrap(), cx);
        assert!(out.issues.is_empty(), "{:?}", out.issues);
        v.record_bounds(true);
    });
    draw(cx);
    let bounds = |id: &str, cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.painted_bounds(id)).unwrap_or_else(|| panic!("{id} painted"));
    let pane = bounds("scroll", cx);

    // A wheel shows the bar (it stays while the pointer is on it); back at
    // the top, the band's `+` sits under its strip.
    cx.simulate_event(ScrollEvent { position: pane.center(), delta: ScrollDelta::Pixels(point(px(0.0), px(-40.0))), ..Default::default() });
    draw(cx);
    cx.simulate_event(ScrollEvent { position: pane.center(), delta: ScrollDelta::Pixels(point(px(0.0), px(40.0))), ..Default::default() });
    draw(cx);
    assert_eq!(view.read_with(cx, |v, _| v.surface().scroll_offset("scroll")), (0.0, 0.0));
    let add = bounds("add", cx);
    assert!(add.right() > pane.right() - px(16.0), "the + reaches into the scrollbar's strip: {add:?} in {pane:?}");

    let at = point(add.center().x + px(4.0), add.center().y);
    cx.simulate_mouse_move(at, None, Modifiers::default());
    draw(cx);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    draw(cx);
    assert!(log.0.borrow().iter().any(|e| e.component_id == "add" && e.event == "press"), "the + took the press: {:?}", log.0.borrow());
    assert_eq!(view.read_with(cx, |v, _| v.surface().scroll_offset("scroll")), (0.0, 0.0), "the bar did not jump the list");

    // Off the control the strip is the bar's: a press on the bare track
    // far below the thumb jumps the list there.
    cx.simulate_event(ScrollEvent { position: pane.center(), delta: ScrollDelta::Pixels(point(px(0.0), px(-1.0))), ..Default::default() });
    draw(cx);
    let track = point(pane.right() - px(4.0), pane.bottom() - px(10.0));
    cx.simulate_mouse_move(track, None, Modifiers::default());
    draw(cx);
    cx.simulate_mouse_down(track, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(track, MouseButton::Left, Modifiers::default());
    draw(cx);
    assert!(view.read_with(cx, |v, _| v.surface().scroll_offset("scroll").1) > 100.0, "a press on the track still scrolls");
}
