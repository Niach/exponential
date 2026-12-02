//! #EXP-2325: a pressed-open popup freezes the hover of the surface under it
//! (the web's modal menu: nothing under an open menu hovers). A row whose
//! hover `…` (shown while the host's `hover` says so) opens a Menu keeps
//! its `…`, so the Menu keeps its anchor, while the pointer leaves the row
//! for the menu; the row unhovers once the menu closes.

use std::cell::RefCell;
use std::rc::Rc;

use eui_core::NestedNode;
use eui_gpui::host::HostPlugin;
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{div, point, prelude::*, px, App, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, WeakEntity};
use serde_json::json;

/// The IDE sidebar's host in small: the row's hover is the data `/hover`.
#[derive(Clone, Default)]
struct HoverHost {
    view: Rc<RefCell<Option<WeakEntity<SurfaceView>>>>,
    heard: Rc<RefCell<Vec<(String, bool)>>>,
}

impl HostPlugin for HoverHost {
    fn on_hover(&self, component_id: &str, hovered: bool, cx: &mut App) {
        if component_id != "row" {
            return;
        }
        self.heard.borrow_mut().push((component_id.to_string(), hovered));
        let Some(view) = self.view.borrow().clone() else { return };
        cx.defer(move |cx| {
            let _ = view.update(cx, |v, cx| v.set_data("/hover", Some(json!(hovered)), cx));
        });
    }
}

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

#[gpui::test]
fn a_rows_hover_menu_stays_open_while_the_pointer_moves_into_it(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    let host = HoverHost::default();
    let tree = json!({
        "id": "side", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": 280},
        "children": [
            {"id": "row", "component": "Box", "props": {"pressable": true},
             "style": {"display": "flex", "flexDirection": "row", "justifyContent": "flex-end", "alignItems": "center", "height": 32, "flexShrink": 0},
             "children": [
                {"id": "more", "component": "Menu", "visible": {"@path": "/hover"},
                 "props": {"side": "bottom", "align": "start", "items": [{"label": "New folder", "value": "new-folder"}, {"label": "Settings", "value": "settings"}]},
                 "children": [{"id": "dots", "component": "Button", "props": {"label": "Team actions", "icon": "ui-more", "variant": "ghost", "size": "icon"}, "style": {"width": 20, "height": 20}}]}
             ]},
            {"id": "other", "component": "Box", "props": {"pressable": true}, "style": {"height": 32, "flexShrink": 0}},
            {"id": "tail", "component": "Box", "style": {"height": 400, "flexShrink": 0}}
        ]
    });
    let options = SurfaceViewOptions { theme: eui_core::themes::builtin_theme("neutral"), mode: eui_core::theme::Mode::Light, host: Rc::new(host.clone()), ..Default::default() };
    let slot = host.view.clone();
    let (pane, vcx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| SurfaceView::new(options, window, cx));
        *slot.borrow_mut() = Some(view.downgrade());
        view.update(cx, |v, cx| {
            let out = v.set_nested(serde_json::from_value::<NestedNode>(tree).unwrap(), cx);
            assert!(out.issues.is_empty(), "{:?}", out.issues);
            v.set_data("/hover", Some(json!(false)), cx).unwrap();
            v.record_bounds(true);
        });
        Pane { view }
    });
    draw(vcx);
    let view = pane.read_with(vcx, |p, _| p.view.clone());
    let bounds = |id: &str, cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.painted_bounds(id)).unwrap_or_else(|| panic!("{id} painted"));
    let open = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.layers().iter().any(|l| l.owner == "more"));

    let row = bounds("row", vcx);
    vcx.simulate_mouse_move(point(row.origin.x + px(20.), row.center().y), None, Modifiers::default());
    draw(vcx);
    let dots = bounds("dots", vcx).center();
    vcx.simulate_mouse_move(dots, None, Modifiers::default());
    vcx.simulate_mouse_down(dots, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(dots, MouseButton::Left, Modifiers::default());
    draw(vcx);
    assert!(open(vcx), "the press opens the menu");

    // On the way to Settings the pointer crosses the row below, then rests
    // on the menu: the row keeps its hover, its `…` and so the menu.
    let below = point(dots.x, bounds("other", vcx).center().y);
    vcx.simulate_mouse_move(below, None, Modifiers::default());
    draw(vcx);
    let settings = bounds("more.item.1", vcx).center();
    vcx.simulate_mouse_move(settings, None, Modifiers::default());
    draw(vcx);
    assert!(open(vcx), "the menu stays open while the pointer moves into it");
    assert_eq!(host.heard.borrow().as_slice(), [("row".to_string(), true)], "the row never unhovered under the menu");

    // Escape closes it: the row the pointer left unhovers now.
    vcx.simulate_keystrokes("escape");
    draw(vcx);
    assert!(!open(vcx), "Escape closes the menu");
    assert_eq!(host.heard.borrow().last(), Some(&("row".to_string(), false)), "the held unhover lands on the close");
}
