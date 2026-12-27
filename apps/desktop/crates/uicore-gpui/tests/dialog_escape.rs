//! #EDE-305, #AOS-3: a dialog window's Escape asks the host first (the
//! first-run wizard steps back inside its designer) and closes the dialog
//! when the host leaves it; the frame's × closes it at once. Closed either
//! way, it is not open from then on.

use std::cell::Cell;
use std::rc::Rc;

use eui_gpui::host::HostPlugin;
use gpui::{TestAppContext, VisualTestContext};
use serde_json::json;
use uicore_data::Feed;
use uicore_gpui::{Surfaces, WindowedHost};

struct Plugin;
impl HostPlugin for Plugin {}

fn dialog(inside: Rc<Cell<u32>>, cx: &mut TestAppContext) -> (Surfaces, VisualTestContext) {
    cx.update(gpui_component::init);
    let source = json!({
        "surface": {"window": {"title": "Welcome", "appId": "test", "size": {"width": 400, "height": 300}}},
        "root": {"id": "root", "component": "Box", "style": {"width": 400, "height": 300}, "children": [{"id": "next", "component": "Button", "props": {"label": "Next"}}]}
    });
    let doc = ede_ui::validate_document("first-run", &source).expect("the document validates");
    let mut surfaces = Surfaces::new(Box::new(WindowedHost), eui_core::themes::builtin_theme("exponential").expect("the theme"), Rc::new(|_| Rc::new(Plugin) as Rc<dyn HostPlugin>), Rc::new(|_, _| {}), "test");
    surfaces.set_dialogs(&["first-run"]);
    surfaces.set_escape(Rc::new(move |document, _| {
        assert_eq!(document, "first-run");
        let steps = inside.get();
        inside.set(steps.saturating_sub(1));
        steps > 0
    }));
    assert!(cx.update(|cx| surfaces.open_layer(&doc, &Feed::new(), cx)), "the dialog opened");
    let handle = surfaces.region("first-run").expect("its region").handle;
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, cx| {
        window.activate_window();
        window.draw(cx).clear(cx);
    });
    // The keyboard is in the dialog.
    vcx.update(|_, cx| surfaces.focus_component("first-run", "next", cx));
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    (surfaces, vcx)
}

#[gpui::test]
fn escape_goes_back_inside_first_and_closes_from_the_start(cx: &mut TestAppContext) {
    let (mut surfaces, mut vcx) = dialog(Rc::new(Cell::new(2)), cx);
    vcx.simulate_keystrokes("escape");
    vcx.simulate_keystrokes("escape");
    assert!(surfaces.is_open("first-run"), "two steps back inside it");
    vcx.simulate_keystrokes("escape");
    assert!(!surfaces.is_open("first-run"));
    assert_eq!(surfaces.reap_closed(), ["first-run"]);
}

#[gpui::test]
fn the_frames_close_does_not_ask(cx: &mut TestAppContext) {
    let (surfaces, mut vcx) = dialog(Rc::new(Cell::new(2)), cx);
    assert!(vcx.simulate_close());
    assert!(!surfaces.is_open("first-run"));
}
