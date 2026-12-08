//! #EXP-2569: while the wheel turns, the rows moving under a still pointer
//! keep their hover; it follows the pointer once the wheel has rested
//! (`WHEEL_HOVER_REST`), in one go, as a browser's hover does. Before, gpui
//! re-checked the hover after every tick's frame and each flip drew a
//! second whole frame (and ran its transition) per tick.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use eui_core::NestedNode;
use eui_gpui::host::HostPlugin;
use eui_gpui::view::{SurfaceView, SurfaceViewOptions, WHEEL_HOVER_REST};
use gpui::{px, App, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

#[derive(Clone, Default)]
struct Heard(Rc<RefCell<Vec<(String, bool)>>>);

impl HostPlugin for Heard {
    fn on_hover(&self, component_id: &str, hovered: bool, _cx: &mut App) {
        self.0.borrow_mut().push((component_id.to_string(), hovered));
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

#[gpui::test]
fn the_hover_waits_for_the_wheel_to_rest(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    let rows: Vec<Value> = (0..12).map(|i| json!({"id": format!("row{i}"), "component": "Box", "props": {"pressable": true}, "style": {"width": 200, "height": 40, "flexShrink": 0}})).collect();
    let tree = json!({"id": "root", "component": "Box", "style": {"padding": 20, "width": 240}, "children": [
        {"id": "pane", "component": "Box", "style": {"width": 200, "height": 120, "overflowY": "auto", "display": "flex", "flexDirection": "column"}, "children": rows}
    ]});
    let heard = Heard::default();
    let options = SurfaceViewOptions { theme: eui_core::themes::builtin_theme("neutral"), mode: eui_core::theme::Mode::Light, host: Rc::new(heard.clone()), ..Default::default() };
    let (view, cx) = cx.add_window_view(move |window, cx| SurfaceView::new(options, window, cx));
    view.update(cx, |v, cx| {
        let out = v.set_nested(serde_json::from_value::<NestedNode>(tree).unwrap(), cx);
        assert!(out.issues.is_empty(), "{:?}", out.issues);
        v.record_bounds(true);
    });
    draw(cx);
    draw(cx);
    let row1 = view.read_with(cx, |v, _| v.painted_bounds("row1").unwrap());
    let at = row1.center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    draw(cx);
    assert_eq!(heard.0.borrow().last(), Some(&("row1".to_string(), true)), "the pointer hovers row1");
    let before = heard.0.borrow().len();

    // Three ticks, 30 ms apart: the rows move, their hover stays.
    for _ in 0..3 {
        cx.simulate_event(ScrollEvent { position: at, delta: ScrollDelta::Pixels(gpui::point(px(0.0), px(-40.0))), ..Default::default() });
        draw(cx);
        draw(cx);
        cx.executor().advance_clock(Duration::from_millis(30));
        cx.run_until_parked();
    }
    assert_eq!(view.read_with(cx, |v, _| v.surface().scroll_offset("pane").1), 120.0, "the wheel moved the rows");
    assert_eq!(heard.0.borrow().len(), before, "no hover change while the wheel turns: {:?}", &heard.0.borrow()[before..]);

    // At rest: row1 left, the row now under the pointer (row4) hovered.
    cx.executor().advance_clock(WHEEL_HOVER_REST);
    cx.run_until_parked();
    draw(cx);
    let landed: Vec<(String, bool)> = heard.0.borrow()[before..].to_vec();
    assert!(landed.contains(&("row1".to_string(), false)), "row1 unhovers at rest: {landed:?}");
    assert!(landed.contains(&("row4".to_string(), true)), "row4 hovers at rest: {landed:?}");
    assert!(!landed.iter().any(|(id, on)| *on && (id == "row2" || id == "row3")), "the rows the pointer passed never hovered: {landed:?}");

    // The pointer moving ends the wait at once (no rest needed).
    let before = heard.0.borrow().len();
    cx.simulate_event(ScrollEvent { position: at, delta: ScrollDelta::Pixels(gpui::point(px(0.0), px(40.0))), ..Default::default() });
    draw(cx);
    draw(cx);
    assert_eq!(heard.0.borrow().len(), before, "the wheel turns: the hover waits");
    let row2 = view.read_with(cx, |v, _| v.painted_bounds("row2").unwrap());
    cx.simulate_mouse_move(row2.center(), None, Modifiers::default());
    draw(cx);
    assert_eq!(heard.0.borrow().last(), Some(&("row2".to_string(), true)), "a moved pointer hovers at once: {:?}", &heard.0.borrow()[before..]);
}
