//! #EDE-316: a withheld feed root ([`Surfaces::withhold`]) reaches only the
//! documents its rule allows, and a view that held it under a trusted
//! document loses it when an untrusted one is drawn into the same view
//! (a redraw or a resize reuses the view).

use std::rc::Rc;

use eui_gpui::host::HostPlugin;
use gpui::TestAppContext;
use serde_json::{json, Value};
use uicore_data::Feed;
use uicore_gpui::{Surfaces, WindowedHost};

struct Plugin;
impl HostPlugin for Plugin {}

fn doc(trusted: bool) -> ede_ui::Document {
    let factory = uicore_docs::doc("taskbar").expect("the factory taskbar").json();
    let text = if trusted { "built in" } else { "edited" };
    let source = json!({
        "surface": factory["surface"],
        "root": {"id": "taskbar", "component": "Box", "children": [
            {"id": "files", "component": "Text", "props": {"text": {"@path": "/personOnly/secrets/files/0"}}},
            {"id": "mark", "component": "Text", "props": {"text": text}}
        ]}
    });
    ede_ui::validate_document("taskbar", &source).expect("the document validates")
}

fn held(surfaces: &Surfaces, cx: &mut TestAppContext) -> Value {
    let region = surfaces.region("taskbar").cloned().expect("open");
    cx.update(|cx| region.view.read(cx).surface().data()["personOnly"].clone())
}

#[gpui::test]
fn an_untrusted_document_drawn_into_a_trusted_view_finds_nothing(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    let mut surfaces = Surfaces::new(Box::new(WindowedHost), eui_core::themes::builtin_theme("exponential").expect("the theme"), Rc::new(|_| Rc::new(Plugin) as Rc<dyn HostPlugin>), Rc::new(|_, _| {}), "test");
    surfaces.withhold("/personOnly", Rc::new(|d: &ede_ui::Document| d.source.to_string().contains("built in")));
    let mut feed = Feed::new();
    feed.set("/personOnly", json!({"secrets": {"files": ["a.kdbx"]}}));

    assert!(cx.update(|cx| surfaces.open_layer(&doc(true), &feed, cx)));
    assert_eq!(held(&surfaces, cx), json!({"secrets": {"files": ["a.kdbx"]}}), "the trusted view has it");

    // Edited: redrawn into the same view.
    assert!(cx.update(|cx| surfaces.redraw(&doc(false), &feed, cx)));
    assert!(held(&surfaces, cx).is_null(), "emptied before the edited tree was set");
    feed.set("/personOnly", json!({"secrets": {"files": ["b.kdbx"]}}));
    cx.update(|cx| surfaces.feed_all(&feed, cx));
    assert!(held(&surfaces, cx).is_null(), "and never given again");

    // Trusted again, then resized under an edited document.
    assert!(cx.update(|cx| surfaces.redraw(&doc(true), &feed, cx)));
    assert!(!held(&surfaces, cx).is_null());
    assert!(cx.update(|cx| surfaces.resize_layer(&doc(false), &feed, cx)));
    assert!(held(&surfaces, cx).is_null(), "a resize empties it too");

    // Opened fresh as an edited document: never given.
    cx.update(|cx| surfaces.close("taskbar", cx));
    assert!(cx.update(|cx| surfaces.open_layer(&doc(false), &feed, cx)));
    assert!(held(&surfaces, cx).is_null());
}
