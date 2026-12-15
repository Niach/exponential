//! A hosted Menu (`SurfaceSettings::hosted_popups`: eDE's panel menus, a
//! tray item's dbusmenu) is as tall as its rows, unless its host gave it a
//! room (`Surface::set_hosted_max_height`, eDE: the output above the panel):
//! then it stops there and its rows scroll inside it. Diodon's clipboard
//! history with many entries stood off the top of the screen.

use std::collections::HashMap;

use eui_core::measure::FixedMeasure;
use eui_core::surface::{Surface, SurfaceOptions, SurfaceSettings};
use eui_core::types::NestedNode;
use serde_json::json;

fn mount(rows: usize, room: Option<f32>) -> (Surface, FixedMeasure) {
    let items: Vec<_> = (0..rows).map(|i| json!({"label": format!("Clipboard entry {i}"), "value": format!("{i}")})).collect();
    let tree: NestedNode = serde_json::from_value(json!({"id": "root", "component": "Box", "children": [
        {"id": "m", "component": "Menu", "props": {"items": items, "side": "top"}, "children": [{"id": "b", "component": "Button", "props": {"label": "Tray"}}]},
    ]}))
    .expect("tree");
    let mut s = Surface::new("taskbar", SurfaceOptions::default());
    s.set_settings(SurfaceSettings { hosted_popups: true, ..s.settings().clone() });
    s.set_nested(tree);
    // The taskbar: a 48 px strip.
    s.set_viewport(1920.0, 48.0, None);
    s.set_hosted_max_height(room);
    let mut m = FixedMeasure { sizes: HashMap::new(), wrap: true };
    s.layout(&mut m);
    let b = s.index_of("b").expect("the trigger");
    s.event(b, "press", None);
    s.layout(&mut m);
    (s, m)
}

#[test]
fn a_tall_hosted_menu_stops_at_its_room_and_scrolls() {
    let room = 1080.0 - 48.0 - 10.0;
    let (mut s, mut m) = mount(200, Some(room));
    let out = s.layout(&mut m);
    let layer = out.layers.iter().find(|l| l.owner == "m").expect("the menu is open");
    assert!(layer.hosted, "hosted outside the surface");
    let root = layer.frames.iter().find(|f| f.index == layer.root).expect("its root frame");
    assert!(root.h <= room + 0.5, "the menu fits its room: {} > {room}", root.h);
    assert!(root.h >= room - 0.5, "and uses all of it: {}", root.h);
    let scroll = out.scrolls.iter().find(|sc| sc.index == layer.root).expect("the menu's root scrolls");
    assert!(scroll.scroll_y && scroll.content_height > root.h + 100.0, "its rows run on below: {scroll:?}");
    // Scrolled to its end, the last row is reachable.
    let (root_h, root_index, content_h) = (root.h, layer.root, scroll.content_height);
    assert_eq!(s.index_of("m.content"), Some(root_index));
    s.scroll("m.content", content_h);
    let out = s.layout(&mut m);
    let scroll = out.scrolls.iter().find(|sc| sc.index == root_index).expect("still scrolls");
    assert!((scroll.offset_y - (scroll.content_height - root_h)).abs() < 1.0, "scrolled to the last row: {scroll:?}");
}

#[test]
fn a_hosted_menu_that_fits_keeps_its_height() {
    let (mut s, mut m) = mount(5, Some(1022.0));
    let out = s.layout(&mut m);
    let layer = out.layers.iter().find(|l| l.owner == "m").expect("open");
    let short = layer.frames.iter().find(|f| f.index == layer.root).expect("root").h;
    let (mut s, mut m) = mount(5, None);
    let out = s.layout(&mut m);
    let layer = out.layers.iter().find(|l| l.owner == "m").expect("open");
    assert_eq!(layer.frames.iter().find(|f| f.index == layer.root).expect("root").h, short);
    assert!(short < 400.0, "{short}");
}

#[test]
fn without_a_room_a_hosted_menu_is_as_tall_as_its_rows() {
    let (mut s, mut m) = mount(200, None);
    let out = s.layout(&mut m);
    let layer = out.layers.iter().find(|l| l.owner == "m").expect("open");
    assert!(layer.frames.iter().find(|f| f.index == layer.root).expect("root").h > 2000.0);
}
