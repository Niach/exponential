//! #EXP-2685: a Row's `revealTrailing` in gpui. `fixtures/row-reveal.json`
//! replays (forced states, the painter's own states), and the real pointer
//! and keyboard do what the web's do: a hover shows the row's gear with no
//! data write and no build, a click's focus does not, Tab lands on the row
//! and then on its gear, and an open Menu keeps its trigger while the
//! pointer is in the Menu.

use eui_core::NestedNode;
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{div, point, prelude::*, px, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

const FIXTURE: &str = include_str!("../../../../../packages/exponential-ui/fixtures/row-reveal.json");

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

fn open<'a>(cx: &'a mut TestAppContext, tree: &Value) -> (Entity<SurfaceView>, &'a mut VisualTestContext) {
    let tree = json!({"id": "pane", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": 480}, "children": [tree, {"id": "tail", "component": "Box", "style": {"height": 300, "flexShrink": 0}}]});
    let options = SurfaceViewOptions { theme: eui_core::themes::builtin_theme("exponential"), mode: eui_core::theme::Mode::Light, ..Default::default() };
    let (pane, vcx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| SurfaceView::new(options, window, cx));
        view.update(cx, |v, cx| {
            let out = v.set_nested(serde_json::from_value::<NestedNode>(tree).unwrap(), cx);
            assert!(out.issues.is_empty(), "{:?}", out.issues);
            v.record_bounds(true);
        });
        Pane { view }
    });
    // The pointer rests on the empty tail, off every row.
    vcx.simulate_mouse_move(point(px(470.), px(400.)), None, Modifiers::default());
    draw(vcx);
    let view = pane.read_with(vcx, |p, _| p.view.clone());
    (view, vcx)
}

/// Painted in a FRESH frame (the bounds log restarted) with a box: what
/// the person sees (a `display: none` box paints at its zero frame, no
/// glyph sliding out while its size eases).
fn shown(view: &Entity<SurfaceView>, id: &str, cx: &mut VisualTestContext) -> bool {
    view.update(cx, |v, _| v.record_bounds(true));
    view.update(cx, |_, cx| cx.notify());
    draw(cx);
    view.read_with(cx, |v, _| v.painted_style(id)).unwrap_or_else(|| panic!("no node {id}"));
    view.read_with(cx, |v, _| v.painted_bounds(id)).is_some_and(|b| b.size.width > px(0.) && b.size.height > px(0.))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()
}

#[gpui::test]
fn the_row_reveal_fixture_replays(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    let f: Value = serde_json::from_str(FIXTURE).unwrap();
    let mut ran = 0;
    for c in f["cases"].as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        // A real pointer or focus (`host`): the input test below.
        if c["steps"].as_array().unwrap().iter().any(|s| s.get("host").is_some()) {
            continue;
        }
        ran += 1;
        let (view, vcx) = open(cx, &c["tree"]);
        for step in c["steps"].as_array().unwrap() {
            if let Some(forced) = step.get("forced") {
                let map: Vec<(String, Vec<String>)> = forced.as_object().unwrap().iter().map(|(k, v)| (k.clone(), strings(v))).collect();
                view.update(vcx, |v, cx| {
                    v.set_forced_states(map, cx);
                });
            }
            draw(vcx);
        }
        for id in strings(&c["expect"]["shown"]) {
            assert!(shown(&view, &id, vcx), "{name}: {id} shown");
        }
        for id in strings(&c["expect"]["hidden"]) {
            assert!(!shown(&view, &id, vcx), "{name}: {id} hidden");
        }
    }
    assert!(ran >= 5);
}

#[gpui::test]
fn the_real_pointer_and_keyboard_reveal_like_the_web(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    let f: Value = serde_json::from_str(FIXTURE).unwrap();
    let (view, vcx) = open(cx, &f["cases"][0]["tree"]);
    let bounds = |id: &str, cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.painted_bounds(id)).unwrap_or_else(|| panic!("{id} painted"));
    let away = point(px(470.), px(400.));

    // A hover shows the gear and builds nothing; leaving hides it.
    let title = bounds("s.body.title", vcx).center();
    vcx.simulate_mouse_move(title, None, Modifiers::default());
    draw(vcx);
    assert_eq!(view.read_with(vcx, |v, _| v.stats().built_nodes), 0, "a hover builds no node");
    assert!(shown(&view, "s_gear", vcx) && shown(&view, "s_dot", vcx), "hovered");
    vcx.simulate_mouse_move(away, None, Modifiers::default());
    draw(vcx);
    assert!(!shown(&view, "s_gear", vcx), "the pointer left");

    // `swap`: the device row's mark gives way to its gear.
    let at = bounds("d.body.title", vcx).center();
    vcx.simulate_mouse_move(at, None, Modifiers::default());
    draw(vcx);
    assert!(shown(&view, "d_gear", vcx) && !shown(&view, "d_mark", vcx), "swapped");
    vcx.simulate_mouse_move(away, None, Modifiers::default());
    draw(vcx);
    assert!(!shown(&view, "d_gear", vcx) && shown(&view, "d_mark", vcx), "back at rest");

    // A click's focus is no reveal.
    vcx.simulate_mouse_down(title, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(title, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(away, None, Modifiers::default());
    draw(vcx);
    assert!(!shown(&view, "s_gear", vcx), "a click's focus");

    // Tab (the view's own focus order): the row (its gear shows), then
    // the gear, then off the row.
    let tab = |cx: &mut VisualTestContext| {
        let at = cx.update(|window, cx| view.update(cx, |v, cx| v.focus_next(false, window, cx)));
        draw(cx);
        view.read_with(cx, |v, _| at.and_then(|i| v.surface().layout_node(i).map(|n| n.id.clone())))
    };
    let mut at = None;
    for _ in 0..12 {
        at = tab(vcx);
        if at.as_deref() == Some("s") {
            break;
        }
    }
    assert_eq!(at.as_deref(), Some("s"), "Tab reaches the row");
    assert!(shown(&view, "s_gear", vcx), "the keyboard on the row");
    assert_eq!(tab(vcx).as_deref(), Some("s_gear"), "the next Tab lands on the gear");
    assert!(shown(&view, "s_gear", vcx), "the keyboard on the gear");
    assert_eq!(tab(vcx).as_deref(), Some("t"), "then the next row");
    assert!(!shown(&view, "s_gear", vcx), "Tab left the row");
    // Shift+Tab: the hidden gear is no stop, the row is (as on the web).
    let at = vcx.update(|window, cx| view.update(cx, |v, cx| v.focus_next(true, window, cx)));
    draw(vcx);
    assert_eq!(view.read_with(vcx, |v, _| at.and_then(|i| v.surface().layout_node(i).map(|n| n.id.clone()))).as_deref(), Some("s"));

    // An open Menu keeps its trigger while the pointer is in the Menu.
    let at = bounds("t.body.title", vcx).center();
    vcx.simulate_mouse_move(at, None, Modifiers::default());
    draw(vcx);
    assert!(shown(&view, "t_more", vcx));
    let dots = bounds("t_more_button", vcx).center();
    vcx.simulate_mouse_move(dots, None, Modifiers::default());
    vcx.simulate_mouse_down(dots, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(dots, MouseButton::Left, Modifiers::default());
    draw(vcx);
    assert!(view.read_with(vcx, |v, _| v.layers().iter().any(|l| l.owner == "t_more")), "the press opens the Menu");
    let at = bounds("t_more.item.0", vcx).center();
    vcx.simulate_mouse_move(at, None, Modifiers::default());
    draw(vcx);
    assert!(shown(&view, "t_more", vcx), "the pointer in the open Menu");
    vcx.simulate_keystrokes("escape");
    vcx.simulate_mouse_move(away, None, Modifiers::default());
    draw(vcx);
    assert!(!shown(&view, "t_more", vcx) && !shown(&view, "t_more_button", vcx), "the Menu closed, the pointer away: no trigger left behind");
}

