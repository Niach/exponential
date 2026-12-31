//! #EXP-2555: a trigger that opens on hover (a Tooltip's, a hover
//! Popover's: eDE's taskbar buttons, the IDE's tooltipped buttons) shows its
//! hover style in the very next frame after the pointer enters; only its
//! overlay waits the platform delay. Before, the trigger's whole `hover`
//! waited `TOOLTIP_DELAY` (300 ms: no hover paint until the tooltip), and
//! moving straight from one trigger onto the next could cancel the next
//! one's wait for good (one shared timer): it never hovered at all.

use std::time::Duration;

use eui_core::NestedNode;
use eui_gpui::view::{SurfaceView, SurfaceViewOptions, TOOLTIP_DELAY};
use gpui::{px, Entity, Modifiers, TestAppContext, VisualTestContext};
use serde_json::json;

/// One frame: draw once, run what it scheduled (no clock advance).
fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn bg(view: &Entity<SurfaceView>, cx: &mut VisualTestContext, id: &str) -> Option<String> {
    view.read_with(cx, |v, _| v.surface().visual(v.index_of(id).unwrap()).and_then(|s| s.background_color.clone()))
}

fn open(view: &Entity<SurfaceView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |v, _| v.layers().iter().map(|l| l.owner.clone()).collect())
}

/// A taskbar in small: a plain ghost Button (the reference hover) and two
/// ghost Buttons that are hover Popovers' triggers, side by side.
fn taskbar(cx: &mut TestAppContext) -> (Entity<SurfaceView>, &mut VisualTestContext) {
    cx.update(gpui_component::init);
    let button = |id: &str| json!({"id": id, "component": "Button", "props": {"label": id, "variant": "ghost"}, "style": {"width": 60, "height": 40}});
    let previews = |id: &str, trigger: &str| json!({"id": id, "component": "Popover", "props": {"openOn": "hover", "side": "top"}, "slots": {"trigger": button(trigger)}, "children": [{"id": format!("{id}.card"), "component": "Text", "props": {"text": "previews"}}]});
    let tree = json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "gap": 4, "paddingTop": 200, "paddingLeft": 20}, "children": [
        button("plain"), previews("pa", "a"), previews("pb", "b")
    ]});
    let options = SurfaceViewOptions { theme: eui_core::themes::builtin_theme("neutral"), mode: eui_core::theme::Mode::Light, ..Default::default() };
    let (view, cx) = cx.add_window_view(move |window, cx| SurfaceView::new(options, window, cx));
    view.update(cx, |v, cx| {
        let out = v.set_nested(serde_json::from_value::<NestedNode>(tree).unwrap(), cx);
        assert!(out.issues.is_empty(), "{:?}", out.issues);
        v.record_bounds(true);
    });
    frame(cx);
    frame(cx);
    (view, cx)
}

#[gpui::test]
fn a_hover_triggers_style_is_in_the_next_frame_and_only_its_overlay_waits(cx: &mut TestAppContext) {
    let (view, cx) = taskbar(cx);
    let at = |view: &Entity<SurfaceView>, cx: &mut VisualTestContext, id: &str| view.read_with(cx, |v, _| v.painted_bounds(id).expect("painted").center());
    let idle = bg(&view, cx, "a");
    // The reference: a plain ghost Button's hover, one frame after entering.
    let plain = at(&view, cx, "plain");
    cx.simulate_mouse_move(plain, None, Modifiers::default());
    frame(cx);
    let hovered = bg(&view, cx, "plain");
    assert!(hovered.is_some() && hovered != idle, "the plain Button hovers: {idle:?} → {hovered:?}");

    // Enter trigger `a`: its hover style in the very next frame.
    let a = at(&view, cx, "a");
    cx.simulate_mouse_move(a, None, Modifiers::default());
    frame(cx);
    assert_eq!(bg(&view, cx, "a"), hovered, "the trigger's hover paints in the next frame, not after the tooltip delay");
    assert_eq!(bg(&view, cx, "plain"), idle, "the plain Button left");
    assert!(open(&view, cx).is_empty(), "the overlay waits the delay");
    cx.executor().advance_clock(TOOLTIP_DELAY + Duration::from_millis(20));
    cx.run_until_parked();
    frame(cx);
    assert_eq!(open(&view, cx), ["pa"], "the delay ran out: its previews open");
    assert_eq!(bg(&view, cx, "a"), hovered, "still hovered");

    // Straight onto `b` (the next taskbar button): it hovers in the next
    // frame, `a` unhovers at once, and `b`'s own wait is never cancelled.
    let b = at(&view, cx, "b");
    cx.simulate_mouse_move(b, None, Modifiers::default());
    frame(cx);
    assert_eq!(bg(&view, cx, "b"), hovered, "b hovers in the next frame");
    assert_eq!(bg(&view, cx, "a"), idle, "a's hover style left with the pointer");
    cx.executor().advance_clock(TOOLTIP_DELAY + Duration::from_millis(20));
    cx.run_until_parked();
    frame(cx);
    assert_eq!(open(&view, cx), ["pb"], "a's grace ran out, b's delay opened b");

    // Back and forth fast (under the delay each): every enter paints at once.
    for _ in 0..4 {
        for (id, other, p) in [("a", "b", a), ("b", "a", b)] {
            cx.simulate_mouse_move(p, None, Modifiers::default());
            frame(cx);
            assert_eq!(bg(&view, cx, id), hovered, "{id} hovers in the next frame");
            assert_eq!(bg(&view, cx, other), idle, "{other} unhovered");
            cx.executor().advance_clock(Duration::from_millis(40));
            cx.run_until_parked();
        }
    }

    // Away from both: no hover left, every overlay closes after the grace.
    cx.simulate_mouse_move(gpui::point(px(5.0), px(5.0)), None, Modifiers::default());
    frame(cx);
    assert_eq!((bg(&view, cx, "a"), bg(&view, cx, "b")), (idle.clone(), idle), "nothing hovered");
    cx.executor().advance_clock(TOOLTIP_DELAY);
    cx.run_until_parked();
    frame(cx);
    assert!(open(&view, cx).is_empty(), "closed: {:?}", open(&view, cx));
}

/// #EDE-297: two tooltipped icon buttons side by side (eDE's taskbar): the
/// first tooltip waits the delay, the neighbour's opens at once (the web's
/// Radix skipDelayDuration, Cinnamon's panel), and once the pointer has been
/// away longer than the skip window the wait is back.
#[gpui::test]
fn a_neighbours_tooltip_opens_at_once(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    let tip = |id: &str, trigger: &str| json!({"id": id, "component": "Tooltip", "props": {"content": id}, "children": [{"id": trigger, "component": "Button", "props": {"label": trigger, "icon": "ui-close", "variant": "ghost", "size": "icon"}, "style": {"width": 40, "height": 40}, "on": {"press": {"event": {"name": "press"}}}}]});
    let tree = json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "gap": 4, "paddingTop": 200, "paddingLeft": 20}, "children": [tip("ta", "a"), tip("tb", "b")]});
    let options = SurfaceViewOptions { theme: eui_core::themes::builtin_theme("neutral"), mode: eui_core::theme::Mode::Light, ..Default::default() };
    let (view, cx) = cx.add_window_view(move |window, cx| SurfaceView::new(options, window, cx));
    view.update(cx, |v, cx| {
        let out = v.set_nested(serde_json::from_value::<NestedNode>(tree).unwrap(), cx);
        assert!(out.issues.is_empty(), "{:?}", out.issues);
        v.record_bounds(true);
    });
    frame(cx);
    frame(cx);
    let at = |view: &Entity<SurfaceView>, cx: &mut VisualTestContext, id: &str| view.read_with(cx, |v, _| v.painted_bounds(id).expect("painted").center());
    let (a, b) = (at(&view, cx, "a"), at(&view, cx, "b"));
    cx.simulate_mouse_move(a, None, Modifiers::default());
    frame(cx);
    assert!(open(&view, cx).is_empty(), "the first tooltip waits the delay");
    cx.executor().advance_clock(TOOLTIP_DELAY + Duration::from_millis(20));
    cx.run_until_parked();
    frame(cx);
    assert_eq!(open(&view, cx), ["ta"]);

    cx.simulate_mouse_move(b, None, Modifiers::default());
    frame(cx);
    cx.run_until_parked();
    frame(cx);
    assert!(open(&view, cx).contains(&"tb".to_string()), "the neighbour's tooltip opens at once: {:?}", open(&view, cx));
    cx.executor().advance_clock(eui_gpui::view::HOVER_GRACE + Duration::from_millis(20));
    cx.run_until_parked();
    frame(cx);
    assert_eq!(open(&view, cx), ["tb"], "a's closed after its grace");

    // Away for longer than the skip window: the wait is back.
    cx.simulate_mouse_move(gpui::point(px(5.0), px(5.0)), None, Modifiers::default());
    frame(cx);
    cx.executor().advance_clock(eui_gpui::view::HOVER_GRACE + eui_gpui::view::TOOLTIP_SKIP + Duration::from_millis(50));
    cx.run_until_parked();
    frame(cx);
    assert!(open(&view, cx).is_empty(), "closed: {:?}", open(&view, cx));
    cx.simulate_mouse_move(a, None, Modifiers::default());
    frame(cx);
    cx.run_until_parked();
    frame(cx);
    assert!(open(&view, cx).is_empty(), "a cold tooltip waits again: {:?}", open(&view, cx));

    // A press ends its wait, and closes one that shows: nothing lies over
    // what the press opened until the pointer comes back.
    let wait = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(TOOLTIP_DELAY + Duration::from_millis(20));
        cx.run_until_parked();
        frame(cx);
    };
    cx.simulate_click(a, Modifiers::default());
    wait(cx);
    assert!(open(&view, cx).is_empty(), "opened after the press: {:?}", open(&view, cx));
    cx.simulate_mouse_move(gpui::point(px(5.0), px(5.0)), None, Modifiers::default());
    wait(cx);
    cx.simulate_mouse_move(a, None, Modifiers::default());
    wait(cx);
    assert_eq!(open(&view, cx), ["ta"], "back on it, it shows again");
    cx.simulate_click(a, Modifiers::default());
    frame(cx);
    assert!(open(&view, cx).is_empty(), "the press left it open");
}
