//! #EXP-2439: the CI run page's `…` Menu (a Button child in a Toolbar's
//! trailing Stack) opens on a press, stays open while the host re-sets the
//! tree every second (a live run's durations tick), and fires `select`.

use std::cell::RefCell;
use std::rc::Rc;

use eui_core::NestedNode;
use eui_gpui::host::{ActionEvent, HostPlugin};
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{App, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

#[derive(Clone, Default)]
struct Recorder(Rc<RefCell<Vec<ActionEvent>>>);

impl HostPlugin for Recorder {
    fn on_action(&self, event: &ActionEvent, _cx: &mut App) {
        self.0.borrow_mut().push(event.clone());
    }
    fn open_url(&self, _url: &str, _cx: &mut App) {}
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
}

/// ci_run.rs `page_tree`'s head and bar, `elapsed` the ticking chip.
fn tree(elapsed: &str) -> Value {
    json!({"id": "ci-run-page", "component": "Stack", "props": {"direction": "vertical", "gap": "lg", "align": "stretch"}, "style": {"width": 900}, "children": [
        {"id": "ci-run-title", "component": "Stack", "props": {"direction": "vertical", "gap": "xs", "align": "stretch"}, "children": [
            {"id": "ci-run-heading", "component": "Heading", "props": {"text": "gate", "level": "h2"}}
        ]},
        {"id": "ci-run-bar", "component": "Toolbar", "children": [
            {"id": "ci-run-chips", "component": "Stack", "props": {"direction": "horizontal", "gap": "xs", "align": "center", "wrap": true}, "children": [
                {"id": "ci-run-chips.elapsed", "component": "Chip", "props": {"label": elapsed, "icon": "clock"}}
            ]}
        ], "slots": {"trailing": {"id": "ci-run-actions", "component": "Stack", "props": {"direction": "horizontal", "gap": "sm", "align": "center"}, "children": [
            {"id": "ci-run-rerun", "component": "Button", "props": {"label": "Re-run failed jobs", "size": "sm", "icon": "refresh-cw"}, "on": {"press": {"event": {"name": "ci-rerun"}}}},
            {"id": "ci-run-fix", "component": "Button", "props": {"label": "Fix with an agent", "size": "sm", "variant": "outline", "icon": "bot"}, "on": {"press": {"event": {"name": "ci-fix"}}}},
            {"id": "ci-run-more", "component": "Menu", "props": {"label": "More", "align": "end", "items": [{"label": "Re-run all jobs", "value": "rerunAll"}, {"label": "Open on GitHub", "value": "openExternal"}]},
             "on": {"select": {"event": {"name": "ci-menu"}}},
             "children": [{"id": "ci-run-more.button", "component": "Button", "props": {"icon": "ellipsis", "variant": "ghost", "size": "icon", "label": "More", "disabled": false}}]}
        ]}}}
    ]})
}

#[gpui::test]
fn the_run_pages_more_menu_opens_survives_ticks_and_selects(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    let log = Recorder::default();
    let options = SurfaceViewOptions { theme: eui_core::themes::builtin_theme("neutral"), mode: eui_core::theme::Mode::Light, host: Rc::new(log.clone()), ..Default::default() };
    let (view, vcx) = cx.add_window_view(move |window, cx| SurfaceView::new(options, window, cx));
    let set = |elapsed: &str, cx: &mut VisualTestContext| {
        let tree = tree(elapsed);
        view.update(cx, |v, cx| {
            let out = v.set_nested(serde_json::from_value::<NestedNode>(tree).unwrap(), cx);
            assert!(out.issues.is_empty(), "{:?}", out.issues);
            v.record_bounds(true);
        });
        draw(cx);
    };
    set("1m 2s", vcx);
    let bounds = |id: &str, cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.painted_bounds(id)).unwrap_or_else(|| panic!("{id} painted"));
    let open = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.layers().iter().any(|l| l.owner == "ci-run-more"));

    let dots = bounds("ci-run-more.button", vcx).center();
    vcx.simulate_mouse_move(dots, None, Modifiers::default());
    vcx.simulate_mouse_down(dots, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(dots, MouseButton::Left, Modifiers::default());
    draw(vcx);
    assert!(open(vcx), "the press opens the menu");

    // A live run re-sets the tree every second.
    set("1m 3s", vcx);
    assert!(open(vcx), "a tick keeps the menu open");
    set("1m 4s", vcx);

    let item = bounds("ci-run-more.item.1", vcx).center();
    vcx.simulate_mouse_move(item, None, Modifiers::default());
    vcx.simulate_mouse_down(item, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(item, MouseButton::Left, Modifiers::default());
    draw(vcx);
    let picked = log.0.borrow().iter().find(|a| a.name == "ci-menu").and_then(|a| a.payload.clone());
    assert_eq!(picked.and_then(|c| c.get("value").cloned()), Some(json!("openExternal")), "the item fires select");
    assert!(!open(vcx), "selecting closes");
}
