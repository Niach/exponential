//! #AOS-3: a Menu in a window document (System Settings' designer) opens as
//! its own popup window, which never gets the keyboard and whose outside press
//! the compositor does not tell: Escape, a press beside it and leaving the
//! window close it; its own trigger toggles it.

use std::cell::RefCell;
use std::rc::Rc;

use eui_core::surface::Layer;
use eui_gpui::host::{ActionEvent, HostPlugin};
use gpui::{point, App, px, Entity, Modifiers, TestAppContext, VisualTestContext};
use serde_json::json;
use uicore_data::Feed;
use uicore_gpui::{Surfaces, WindowedHost};

#[derive(Clone, Default)]
struct Plugin(Rc<RefCell<Vec<Layer>>>, Rc<RefCell<Vec<String>>>);
impl HostPlugin for Plugin {
    fn on_action(&self, event: &ActionEvent, _cx: &mut App) {
        self.1.borrow_mut().push(event.name.clone());
    }

    fn on_hosted_popups(&self, layers: &[Layer]) {
        *self.0.borrow_mut() = layers.to_vec();
    }
}

struct Rig {
    surfaces: Surfaces,
    view: Entity<eui_gpui::view::SurfaceView>,
    plugin: Plugin,
}

impl Rig {
    fn is_open(&self) -> bool {
        self.plugin.0.borrow().iter().any(|l| l.hosted && l.owner == "menu")
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn press(rig: &mut Rig, x: f32, y: f32, cx: &mut VisualTestContext) {
    cx.simulate_click(point(px(x), px(y)), Modifiers::default());
    draw(cx);
    let layers = rig.plugin.0.borrow().clone();
    cx.update(|_, cx| rig.surfaces.sync_hosted("settings", &layers, cx));
}

/// A window with a Menu on a 100x40 box at its corner, opened by a press.
fn opened(cx: &mut TestAppContext) -> (Rig, VisualTestContext) {
    cx.update(gpui_component::init);
    let source = json!({
        "surface": {"window": {"title": "Settings", "appId": "test", "size": {"width": 400, "height": 300}}},
        "root": {"id": "root", "component": "Box", "style": {"width": 400, "height": 300}, "children": [
            {"id": "menu", "component": "Menu", "props": {"items": [{"label": "Move", "value": "move"}, {"label": "Remove", "value": "remove"}]}, "on": {"select": {"event": {"name": "picked"}}}, "children": [
                {"id": "tile", "component": "Box", "props": {"pressable": true}, "style": {"width": 100, "height": 40}, "children": [{"id": "t", "component": "Text", "props": {"text": "Weather"}}]}
            ]}
        ]}
    });
    let doc = ede_ui::validate_document("settings", &source).expect("the document validates");
    let plugin = Plugin::default();
    let given = plugin.clone();
    let mut surfaces = Surfaces::new(Box::new(WindowedHost), eui_core::themes::builtin_theme("exponential").expect("the theme"), Rc::new(move |_| Rc::new(given.clone()) as Rc<dyn HostPlugin>), Rc::new(|_, _| {}), "test");
    assert!(cx.update(|cx| surfaces.open_layer(&doc, &Feed::new(), cx)), "the window opened");
    let region = surfaces.region("settings").cloned().expect("its region");
    let mut vcx = VisualTestContext::from_window(region.handle.into(), cx);
    vcx.update(|window, _| window.activate_window());
    draw(&mut vcx);
    let mut rig = Rig { surfaces, view: region.view, plugin };
    press(&mut rig, 20.0, 20.0, &mut vcx);
    assert!(rig.is_open(), "a press opens the menu");
    assert!(rig.view.read_with(&vcx, |v, _| v.layers().iter().any(|l| l.hosted)));
    draw(&mut vcx);
    (rig, vcx)
}

#[gpui::test]
fn escape_closes_it(cx: &mut TestAppContext) {
    let (rig, mut vcx) = opened(cx);
    vcx.simulate_keystrokes("escape");
    draw(&mut vcx);
    assert!(!rig.is_open());
    assert!(rig.surfaces.is_open("settings"), "the window stays");
}

#[gpui::test]
fn its_keys_pick_an_item(cx: &mut TestAppContext) {
    let (rig, mut vcx) = opened(cx);
    vcx.simulate_keystrokes("down");
    draw(&mut vcx);
    vcx.simulate_keystrokes("enter");
    draw(&mut vcx);
    assert!(!rig.is_open());
    assert_eq!(*rig.plugin.1.borrow(), ["picked"]);
}

#[gpui::test]
fn a_press_beside_it_closes_it(cx: &mut TestAppContext) {
    let (mut rig, mut vcx) = opened(cx);
    press(&mut rig, 300.0, 280.0, &mut vcx);
    assert!(!rig.is_open());
    press(&mut rig, 20.0, 20.0, &mut vcx);
    assert!(rig.is_open(), "the next press opens it again");
}

#[gpui::test]
fn its_trigger_closes_it(cx: &mut TestAppContext) {
    let (mut rig, mut vcx) = opened(cx);
    press(&mut rig, 20.0, 20.0, &mut vcx);
    assert!(!rig.is_open());
}

#[gpui::test]
fn leaving_the_window_closes_it(cx: &mut TestAppContext) {
    let (rig, mut vcx) = opened(cx);
    vcx.deactivate_window();
    draw(&mut vcx);
    assert!(!rig.is_open());
}
