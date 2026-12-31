//! #EDE-75: the taskbar's hover previews (a hosted Popover whose `change`
//! tells the shell) in headless gpui windows. The compositor's dismissal (a
//! press outside) closes the hosted layer in its surface, which fires the
//! Popover's `change` straight into the host plugin, and that reads the
//! shell: the dismissal runs with the shell free. The `change` says whether
//! the previews opened or closed, so a closed preview stops its thumbnails.

use std::cell::RefCell;
use std::rc::Rc;

use eui_core::surface::Layer;
use eui_gpui::host::{ActionEvent, FunctionCallEvent, HostPlugin};
use gpui::{App, TestAppContext, VisualTestContext};
use serde_json::{json, Value};
use uicore_data::Feed;
use uicore_gpui::{dismiss_hosted, Region, Surfaces, WindowedHost};

/// The shell as eDE holds it: one `RefCell` every host function reads.
type Shell = Rc<RefCell<Option<Surfaces>>>;

#[derive(Clone, Default)]
struct Plugin {
    shell: Shell,
    /// What the shell heard: the function's args or the event's context.
    heard: Rc<RefCell<Vec<(String, Value)>>>,
    hosted: Rc<RefCell<Vec<Layer>>>,
}

impl HostPlugin for Plugin {
    fn on_action(&self, event: &ActionEvent, _cx: &mut App) {
        let _shell = self.shell.borrow();
        self.heard.borrow_mut().push((event.name.clone(), event.context.clone()));
    }

    fn on_function_call(&self, event: &FunctionCallEvent, _cx: &mut App) {
        let _shell = self.shell.borrow();
        self.heard.borrow_mut().push((event.name.clone(), event.args.clone()));
    }

    fn on_hosted_popups(&self, layers: &[Layer]) {
        *self.hosted.borrow_mut() = layers.to_vec();
    }
}

fn node<'a>(n: &'a Value, id: &str) -> Option<&'a Value> {
    if n.get("id").and_then(Value::as_str) == Some(id) {
        return Some(n);
    }
    match n {
        Value::Object(m) => m.values().find_map(|v| node(v, id)),
        Value::Array(a) => a.iter().find_map(|v| node(v, id)),
        _ => None,
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

/// A taskbar of one button whose previews Popover carries the FACTORY
/// taskbar's `on.change`, opened (a press here; the hover opens the same
/// layer) and hosted in its own window.
fn previews_open(cx: &mut TestAppContext) -> (Plugin, Region, VisualTestContext) {
    let factory = uicore_docs::doc("taskbar").expect("the factory taskbar").json();
    let on = node(&factory["root"], "previews").expect("the previews Popover")["on"].clone();
    assert!(on["change"].is_object(), "the previews tell the shell: {on}");
    previews_open_with(on, cx)
}

fn previews_open_with(on: Value, cx: &mut TestAppContext) -> (Plugin, Region, VisualTestContext) {
    cx.update(gpui_component::init);
    let factory = uicore_docs::doc("taskbar").expect("the factory taskbar").json();
    let source = json!({
        "surface": factory["surface"],
        "data": {"app": "firefox", "key": "firefox"},
        "root": {"id": "taskbar", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "width": 800, "height": 48}, "children": [
            {"id": "previews", "component": "Popover", "props": {"side": "top", "align": "center"}, "on": on,
             "slots": {"trigger": {"id": "button", "component": "Button", "props": {"label": "Firefox"}}},
             "children": [{"id": "tile", "component": "Text", "props": {"text": "A window"}}]}
        ]}
    });
    let doc = ede_ui::validate_document("taskbar", &source).expect("the document validates");
    let plugin = Plugin::default();
    let for_surface = plugin.clone();
    let surfaces = Surfaces::new(Box::new(WindowedHost), eui_core::themes::builtin_theme("exponential").expect("the theme"), Rc::new(move |_| Rc::new(for_surface.clone()) as Rc<dyn HostPlugin>), Rc::new(|_, _| {}), "test");
    *plugin.shell.borrow_mut() = Some(surfaces);
    let opened = cx.update(|cx| plugin.shell.borrow_mut().as_mut().unwrap().open_layer(&doc, &Feed::new(), cx));
    assert!(opened, "the taskbar opened");
    let region = plugin.shell.borrow().as_ref().unwrap().region("taskbar").cloned().expect("the taskbar's region");
    let mut vcx = VisualTestContext::from_window(region.handle.into(), cx);
    draw(&mut vcx);
    let button = region.view.read_with(&vcx, |v, _| v.index_of("button").expect("the trigger"));
    region.view.update_in(&mut vcx, |v, window, cx| v.press(button, window, cx));
    draw(&mut vcx);
    let layers = plugin.hosted.borrow().clone();
    assert!(layers.iter().any(|l| l.hosted && l.owner == "previews"), "the previews are the host's: {layers:?}");
    // The main loop's half: the hosted layer gets its window.
    cx.update(|cx| plugin.shell.borrow_mut().as_mut().unwrap().sync_hosted("taskbar", &layers, cx));
    (plugin, region, vcx)
}

fn heard_open(plugin: &Plugin) -> Vec<(String, Option<bool>)> {
    plugin.heard.borrow().iter().map(|(name, said)| (name.clone(), said.get("open").and_then(Value::as_bool))).collect()
}

/// The compositor dismissed the popups while the shell handles the press:
/// the Popover's `change` reaches the host function, which borrows the shell.
#[gpui::test]
fn a_dismissal_reaches_the_host_with_the_shell_free(cx: &mut TestAppContext) {
    let (plugin, _region, mut vcx) = previews_open(cx);
    let before = plugin.heard.borrow().len();
    let layers = plugin.shell.borrow().as_ref().unwrap().hosted_layers();
    assert_eq!(layers.len(), 1, "the previews' window");
    cx.update(|cx| dismiss_hosted(layers, cx));
    draw(&mut vcx);
    assert_eq!(plugin.heard.borrow().len(), before + 1, "the dismissal told the shell: {:?}", plugin.heard.borrow());
    assert!(plugin.hosted.borrow().iter().all(|l| l.owner != "previews"), "the layer closed");
}

/// #AOS-64: a press dismisses the menus that were open when it was made;
/// the one it opened itself (a right click's) stays.
#[gpui::test]
fn a_menu_the_press_opened_is_not_among_the_dismissed(cx: &mut TestAppContext) {
    let (plugin, _region, _vcx) = previews_open(cx);
    let shell = plugin.shell.borrow();
    let shell = shell.as_ref().unwrap();
    assert_eq!(shell.hosted_layers().len(), 1);
    assert!(shell.hosted_layers_before(1).is_empty(), "opened after the press");
    assert_eq!(shell.hosted_layers_before(i64::MAX).len(), 1, "open before it");
}

/// The shell hears the previews open and close (it stops the thumbnails on
/// the close): `open` reaches it with the factory document's handler.
#[gpui::test]
fn the_previews_change_says_open_or_closed(cx: &mut TestAppContext) {
    let (plugin, region, mut vcx) = previews_open(cx);
    region.view.update_in(&mut vcx, |v, window, cx| v.dismiss_hosted_popup("previews", window, cx));
    draw(&mut vcx);
    assert_eq!(heard_open(&plugin), vec![("ede_previews".to_string(), Some(true)), ("ede_previews".to_string(), Some(false))]);
    assert_eq!(plugin.heard.borrow()[1].1["key"], "firefox", "the close names its button (#EDE-276: its key)");
}

/// A person's or an agent's copy of the taskbar from before #EDE-75 calls
/// the function: a dismissal is as safe, and since #EDE-264 its `open`
/// arrives too (the function's args read the change's payload `{open}`
/// first; `app` still reads the item).
#[gpui::test]
fn an_edited_copy_with_the_function_call_dismisses_and_says_open(cx: &mut TestAppContext) {
    let on = json!({"change": {"functionCall": {"@call": "ede_previews", "args": {"app": {"@path": "app"}, "open": {"@path": "open"}}}}});
    let (plugin, _region, mut vcx) = previews_open_with(on, cx);
    let layers = plugin.shell.borrow().as_ref().unwrap().hosted_layers();
    cx.update(|cx| dismiss_hosted(layers, cx));
    draw(&mut vcx);
    assert_eq!(heard_open(&plugin), vec![("ede_previews".to_string(), Some(true)), ("ede_previews".to_string(), Some(false))]);
    assert_eq!(plugin.heard.borrow()[1].1["app"], "firefox");
}

/// #EDE-124: the compositor's dismissal of the open previews (a press on the
/// taskbar, heard after its release) is no press on their trigger: the next
/// click on the FACTORY button still says `ede_taskbar` (it restores a
/// minimized window), whatever the hover previews were doing.
#[gpui::test]
fn a_click_after_the_previews_were_dismissed_reaches_the_button(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    let factory = uicore_docs::doc("taskbar").expect("the factory taskbar").json();
    let previews = node(&factory["root"], "previews").expect("the previews Popover").clone();
    assert_eq!(previews["props"]["openOn"], "hover", "the factory's hover previews");
    let source = json!({
        "surface": factory["surface"],
        "data": {"app": "firefox", "name": "Firefox", "icon": "", "minimized": true, "focused": false, "running": true},
        "root": {"id": "taskbar", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "width": 800, "height": 48}, "children": [previews]}
    });
    let doc = ede_ui::validate_document("taskbar", &source).expect("the document validates");
    let plugin = Plugin::default();
    let for_surface = plugin.clone();
    let surfaces = Surfaces::new(Box::new(WindowedHost), eui_core::themes::builtin_theme("exponential").expect("the theme"), Rc::new(move |_| Rc::new(for_surface.clone()) as Rc<dyn HostPlugin>), Rc::new(|_, _| {}), "test");
    *plugin.shell.borrow_mut() = Some(surfaces);
    assert!(cx.update(|cx| plugin.shell.borrow_mut().as_mut().unwrap().open_layer(&doc, &Feed::new(), cx)), "the taskbar opened");
    let region = plugin.shell.borrow().as_ref().unwrap().region("taskbar").cloned().expect("the taskbar's region");
    let mut vcx = VisualTestContext::from_window(region.handle.into(), cx);
    draw(&mut vcx);
    let button = region.view.read_with(&vcx, |v, _| v.index_of("button").expect("the button"));
    let presses = |plugin: &Plugin| plugin.heard.borrow().iter().filter(|(name, _)| name == "ede_taskbar").count();
    // A click: the button's press, and the previews open under the pointer.
    region.view.update_in(&mut vcx, |v, window, cx| v.press(button, window, cx));
    draw(&mut vcx);
    assert_eq!(presses(&plugin), 1, "the first click: {:?}", plugin.heard.borrow());
    let layers = plugin.hosted.borrow().clone();
    cx.update(|cx| plugin.shell.borrow_mut().as_mut().unwrap().sync_hosted("taskbar", &layers, cx));
    // The compositor's popups.dismiss for that press arrives after its release.
    let hosted = plugin.shell.borrow().as_ref().unwrap().hosted_layers();
    assert_eq!(hosted.len(), 1, "the previews' window");
    cx.update(|cx| dismiss_hosted(hosted, cx));
    draw(&mut vcx);
    // The next click (the window minimized meanwhile) is the button's.
    region.view.update_in(&mut vcx, |v, window, cx| v.press(button, window, cx));
    draw(&mut vcx);
    assert_eq!(presses(&plugin), 2, "the second click reached the button: {:?}", plugin.heard.borrow());
}

/// #EXP-2024: the Agent spaces list, a press-opened hosted Popover (the
/// factory taskbar's until #EDE-266; kept as `fixtures/agent-spaces-list.express`). After the compositor dismissed it (a press in another
/// window, the desktop, the pinned view), the next press on its button
/// opens it again: it was eaten, every second open took two presses. A
/// press on the button while it is open closes it.
#[gpui::test]
fn after_a_dismissal_elsewhere_the_next_press_opens_the_agent_spaces_list(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    let factory = ede_ui::express::compile_document("taskbar", include_str!("fixtures/agent-spaces-list.express")).expect("the Agent spaces specimen");
    let list = node(&factory["root"], "agent_spaces").expect("the Agent spaces list").clone();
    assert_eq!(list["component"], "Popover");
    let source = json!({
        "surface": factory["surface"],
        "data": {"spaces": {"count": 1, "rows": [{"id": "space-1", "session": "s1", "title": "Agent space 1", "subtitle": null, "picture": ""}]}, "spacesList": {"open": false}},
        "root": {"id": "taskbar", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "width": 800, "height": 48}, "children": [list]}
    });
    let doc = ede_ui::validate_document("taskbar", &source).expect("the document validates");
    let plugin = Plugin::default();
    let for_surface = plugin.clone();
    let surfaces = Surfaces::new(Box::new(WindowedHost), eui_core::themes::builtin_theme("exponential").expect("the theme"), Rc::new(move |_| Rc::new(for_surface.clone()) as Rc<dyn HostPlugin>), Rc::new(|_, _| {}), "test");
    *plugin.shell.borrow_mut() = Some(surfaces);
    assert!(cx.update(|cx| plugin.shell.borrow_mut().as_mut().unwrap().open_layer(&doc, &Feed::new(), cx)));
    let region = plugin.shell.borrow().as_ref().unwrap().region("taskbar").cloned().expect("the taskbar's region");
    let mut vcx = VisualTestContext::from_window(region.handle.into(), cx);
    draw(&mut vcx);
    let button = region.view.read_with(&vcx, |v, _| v.index_of("agent_spaces_button").expect("the Agent spaces button"));
    let open = |plugin: &Plugin| plugin.hosted.borrow().iter().any(|l| l.hosted && l.owner == "agent_spaces");
    let press = |vcx: &mut VisualTestContext| {
        region.view.update_in(vcx, |v, window, cx| v.press(button, window, cx));
        draw(vcx);
    };
    press(&mut vcx);
    assert!(open(&plugin), "the first press opens the list");
    for round in 0..3 {
        let layers = plugin.hosted.borrow().clone();
        cx.update(|cx| plugin.shell.borrow_mut().as_mut().unwrap().sync_hosted("taskbar", &layers, cx));
        let hosted = plugin.shell.borrow().as_ref().unwrap().hosted_layers();
        cx.update(|cx| dismiss_hosted(hosted, cx));
        draw(&mut vcx);
        assert!(!open(&plugin), "round {round}: the dismissal closed it");
        press(&mut vcx);
        assert!(open(&plugin), "round {round}: the next press after a dismissal elsewhere opens it");
    }
    press(&mut vcx);
    assert!(!open(&plugin), "a press on the button while it is open closes it");
}
