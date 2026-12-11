//! #EXP-2696 (packages/exponential-ui/docs/round-10-contract.md): Tabs
//! `quiet` (scrolling row, `separatorBefore`, `iconColor`, header only), the
//! sliding `indicator` of every Tabs, Menu `keepOpen`, two submenu levels and
//! the phone sheet's Back row, as the layout tree every native paints.

use std::collections::HashMap;

use eui_core::measure::FixedMeasure;
use eui_core::surface::{LayoutOutput, OutEvent, PlacedNode, Surface, SurfaceOptions};
use eui_core::themes;
use eui_core::types::NestedNode;
use serde_json::{json, Value};

fn surface(tree: Value) -> Surface {
    let tree: NestedNode = serde_json::from_value(tree).expect("tree");
    let mut s = Surface::new("t", SurfaceOptions { theme: themes::builtin_theme("exponential"), ..SurfaceOptions::default() });
    s.set_nested(tree);
    assert!(s.issues().is_empty(), "{:?}", s.issues());
    s.set_viewport(600.0, 800.0, None);
    s
}

fn fixed() -> FixedMeasure {
    FixedMeasure { sizes: HashMap::new(), wrap: true }
}

fn node(s: &mut Surface, id: &str) -> PlacedNode {
    s.nodes().into_iter().find(|n| n.id == id).unwrap_or_else(|| panic!("no {id}"))
}

fn has(s: &mut Surface, id: &str) -> bool {
    s.nodes().into_iter().any(|n| n.id == id && !n.removed)
}

fn frame(out: &LayoutOutput, s: &mut Surface, id: &str) -> (f32, f32, f32, f32) {
    let i = node(s, id).index;
    let f = out.frames.iter().chain(out.layers.iter().flat_map(|l| l.frames.iter())).find(|f| f.index == i).unwrap_or_else(|| panic!("no frame {id}"));
    (f.x, f.y, f.w, f.h)
}

fn rel(out: &LayoutOutput, s: &mut Surface, id: &str, to: &str) -> (f32, f32, f32, f32) {
    let (x, y, w, h) = frame(out, s, id);
    let (px, py, _, _) = frame(out, s, to);
    (x - px, y - py, w, h)
}

fn press(s: &mut Surface, id: &str) -> Vec<OutEvent> {
    let i = node(s, id).index;
    s.event(i, "press", None)
}

fn tabs(variant: &str, children: bool) -> Value {
    let tabs = json!([
        {"label": "Issue", "value": "issue", "icon": "ui-issue"},
        {"label": "Assistant", "value": "assistant"},
        {"label": "Reviewer", "value": "reviewer", "icon": "bot", "iconColor": "$color.chart4"},
        {"label": "MacBook", "value": "macbook", "separatorBefore": true}
    ]);
    let panels: Vec<Value> = if children { (0..4).map(|i| json!({"id": format!("p{i}"), "component": "Text", "props": {"text": format!("Panel {i}")}})).collect() } else { vec![] };
    json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"},
        "children": [{"id": "tabs", "component": "Tabs", "props": {"variant": variant, "tabs": tabs, "value": "assistant"}, "children": panels}]})
}

#[test]
fn every_tabs_variant_draws_the_indicator_on_the_selected_header() {
    for (variant, header) in [("pill", "tab"), ("quiet", "tab"), ("strip", "item")] {
        let mut s = surface(tabs(variant, true));
        let out = s.layout(&mut fixed());
        let target = format!("tabs.{header}.1");
        assert_eq!(rel(&out, &mut s, "tabs.indicator", "tabs.list"), rel(&out, &mut s, &target, "tabs.list"), "{variant}: on the selected header");
        let ind = node(&mut s, "tabs.indicator");
        assert_eq!(ind.part.as_deref(), Some("indicator"));
        assert_eq!(ind.accessibility, Some(json!({"hidden": true})));
        assert!(!ind.pressable);
        let v = s.visual(ind.index).unwrap();
        assert_eq!(v.transition.map(|t| t.duration_ms), Some(180.0), "{variant}: $motion.standard");
        assert_eq!(v.transition.map(|t| t.easing), Some([0.2, 0.0, 0.0, 1.0]), "{variant}: $ease.standard");
        assert!(v.pointer_events_none);
        // It is painted first (behind the headers).
        let list = node(&mut s, "tabs.list");
        assert_eq!(list.children.first(), Some(&ind.index), "{variant}: behind the headers");
        // The selected header paints none of its own chrome.
        let sel = node(&mut s, &target).index;
        let v = s.visual(sel).unwrap();
        assert!(v.background_color.as_deref().is_none_or(|c| c == "#00000000"), "{variant}: {:?}", v.background_color);
        assert!(v.box_shadow.as_ref().is_none_or(|s| s.is_empty()), "{variant}");
        // A new selection moves it to the new header's box.
        press(&mut s, "tabs.tab.3");
        let out = s.layout(&mut fixed());
        assert_eq!(rel(&out, &mut s, "tabs.indicator", "tabs.list"), rel(&out, &mut s, &format!("tabs.{header}.3"), "tabs.list"), "{variant}: follows the selection");
    }
}

#[test]
fn quiet_scrolls_separates_tints_and_a_header_only_tabs_has_no_content() {
    let mut s = surface(tabs("quiet", false));
    let out = s.layout(&mut fixed());
    assert!(!has(&mut s, "tabs.content"), "no children = no content part");
    let list = node(&mut s, "tabs.list").index;
    assert_eq!(s.visual(list).unwrap().overflow_x.as_deref(), Some("auto"));
    // The separator: before the tab that asks for it, a vertical hairline,
    // no tab (not pressable, hidden from AT).
    let sep = node(&mut s, "tabs.separator.3");
    assert!(!sep.pressable);
    assert_eq!(sep.accessibility, Some(json!({"hidden": true})));
    let kids = node(&mut s, "tabs.list").children;
    let at = |s: &mut Surface, id: &str| kids.iter().position(|&k| k == node(s, id).index).unwrap();
    assert_eq!(at(&mut s, "tabs.separator.3") + 1, at(&mut s, "tabs.tab.3"));
    let (_, _, w, h) = frame(&out, &mut s, "tabs.separator.3");
    assert_eq!((w, h), (1.0, 16.0));
    // iconColor rides the tab leaf (the icon only).
    assert_eq!(node(&mut s, "tabs.tab.2").props.get("iconColor"), Some(&json!("$color.chart4")));
    assert_eq!(node(&mut s, "tabs.tab.0").props.get("iconColor"), None);
    // Narrow: the row keeps its tabs' widths and scrolls.
    let mut s = surface(json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": 120},
        "children": [{"id": "tabs", "component": "Tabs", "props": {"variant": "quiet", "value": "a", "tabs": [{"label": "Assistant", "value": "a"}, {"label": "Reviewer", "value": "b"}, {"label": "Planner", "value": "c"}]}}]}));
    let out = s.layout(&mut fixed());
    let (_, _, lw, _) = frame(&out, &mut s, "tabs.list");
    assert!(lw <= 120.5, "the list stays in its box: {lw}");
    let li = node(&mut s, "tabs.list").index;
    let scroll = out.scrolls.iter().find(|x| x.index == li).expect("a scroller");
    assert!(scroll.content_width > lw, "{scroll:?}");
}

fn menu(items: Value) -> Value {
    json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%"},
        "children": [{"id": "m", "component": "Menu", "props": {"label": "Options", "items": items}, "on": {"select": {"event": {"name": "picked"}}},
            "children": [{"id": "t", "component": "Button", "props": {"label": "Options"}}]}]})
}

fn nested() -> Value {
    json!([
        {"label": "Attach a file", "value": "attach", "keepOpen": true},
        {"label": "Rename", "value": "rename"},
        {"kind": "separator"},
        {"label": "MCP connectors", "kind": "submenu", "items": [
            {"label": "GitHub", "value": "github", "kind": "checkbox", "checked": true},
            {"kind": "separator"},
            {"label": "Add connector", "kind": "submenu", "searchable": true, "items": [
                {"label": "Figma", "value": "figma", "keepOpen": true},
                {"label": "Linear", "value": "linear"}
            ]},
            {"label": "More", "kind": "submenu", "items": [{"label": "Deep", "value": "deep"}]}
        ]}
    ])
}

fn selects(events: &[OutEvent]) -> usize {
    events.iter().filter(|e| matches!(e, OutEvent::Action { name, .. } if name == "picked")).count()
}

fn open_menu(s: &mut Surface) -> LayoutOutput {
    s.layout(&mut fixed());
    press(s, "t");
    s.layout(&mut fixed())
}

fn shown(out: &LayoutOutput) -> usize {
    out.layers.iter().filter(|l| l.owner == "m").count()
}

#[test]
fn keep_open_picks_select_and_stay_open() {
    let mut s = surface(menu(nested()));
    assert_eq!(shown(&open_menu(&mut s)), 1);
    assert_eq!(selects(&press(&mut s, "m.item.0")), 1);
    assert_eq!(shown(&s.layout(&mut fixed())), 1, "keepOpen stays open");
    assert_eq!(selects(&press(&mut s, "m.item.1")), 1);
    assert_eq!(shown(&s.layout(&mut fixed())), 0, "an action closes");
}

#[test]
fn submenus_nest_two_levels_and_close_inner_with_outer() {
    let mut s = surface(menu(nested()));
    open_menu(&mut s);
    press(&mut s, "m.item.3");
    let out = s.layout(&mut fixed());
    assert_eq!(shown(&out), 2);
    assert!(has(&mut s, "m.content.3") && has(&mut s, "m.item.3.2"));
    // The second level: a searchable one keeps its head on top.
    press(&mut s, "m.item.3.2");
    let out = s.layout(&mut fixed());
    assert_eq!(shown(&out), 3);
    let root = node(&mut s, "m.content.3.2");
    let first = root.children.first().copied().unwrap();
    assert_eq!(s.nodes().into_iter().find(|n| n.index == first).unwrap().part.as_deref(), Some("head"), "the search on top");
    assert!(has(&mut s, "m.search.3.2"));
    // A keepOpen pick at depth two keeps all three open.
    assert_eq!(selects(&press(&mut s, "m.item.3.2.0")), 1);
    assert_eq!(shown(&s.layout(&mut fixed())), 3);
    // ArrowLeft in the search goes up one level.
    let search = node(&mut s, "m.search.3.2").index;
    s.event(search, "key", Some(json!({"key": "ArrowLeft"})));
    assert_eq!(shown(&s.layout(&mut fixed())), 2);
    // Hover opens at depth two too; hovering a plain row of the outer menu
    // closes both.
    s.set_hover("m.item.3.3", true);
    assert_eq!(shown(&s.layout(&mut fixed())), 3);
    assert!(has(&mut s, "m.content.3.3"));
    s.set_hover("m.item.3.3", false);
    s.set_hover("m.item.3.0", true);
    assert_eq!(shown(&s.layout(&mut fixed())), 2, "a plain row closes its level's open submenu");
    s.set_hover("m.item.3.0", false);
    press(&mut s, "m.item.3.3");
    assert_eq!(shown(&s.layout(&mut fixed())), 3);
    // Closing the outer closes the inner.
    press(&mut s, "m.item.3");
    assert_eq!(shown(&s.layout(&mut fixed())), 1);
}

#[test]
fn a_phone_sheet_replaces_its_rows_with_the_submenu_behind_a_back_row() {
    let mut s = surface(menu(nested()));
    s.set_viewport(390.0, 844.0, None);
    s.set_pointer(false, false);
    let out = open_menu(&mut s);
    assert_eq!(out.layers.iter().find(|l| l.owner == "m").map(|l| l.kind.as_str()), Some("Drawer"));
    assert!(!has(&mut s, "m.back"));
    press(&mut s, "m.item.3");
    let out = s.layout(&mut fixed());
    assert_eq!(shown(&out), 1, "no second layer: the sheet's rows change");
    assert!(!has(&mut s, "m.item.0"), "the menu's rows are gone");
    let back = node(&mut s, "m.back");
    assert!(back.pressable);
    let body = node(&mut s, "m.body");
    assert_eq!(body.children.first(), Some(&back.index), "the Back row heads the rows");
    let label = node(&mut s, "m.itemLabel.back");
    assert_eq!(label.props.get("text"), Some(&json!("Back")));
    assert_eq!(label.props.get("icon"), Some(&json!("ui-chevron-left")));
    assert!(has(&mut s, "m.item.3.0"));
    // A checkbox pick keeps the sheet up; the second level replaces again.
    press(&mut s, "m.item.3.0");
    assert_eq!(shown(&s.layout(&mut fixed())), 1);
    press(&mut s, "m.item.3.2");
    s.layout(&mut fixed());
    assert!(has(&mut s, "m.search.3.2") && !has(&mut s, "m.item.3.0"));
    assert_eq!(selects(&press(&mut s, "m.item.3.2.0")), 1);
    assert_eq!(shown(&s.layout(&mut fixed())), 1, "keepOpen keeps the sheet up");
    // Back goes up one level, then to the menu.
    press(&mut s, "m.back");
    s.layout(&mut fixed());
    assert!(has(&mut s, "m.item.3.0") && has(&mut s, "m.back"));
    press(&mut s, "m.back");
    s.layout(&mut fixed());
    assert!(has(&mut s, "m.item.0") && !has(&mut s, "m.back"));
}

/// #EXP-2696: a `disabled` tab is muted (`disabled` state), not pressable,
/// and a press on it changes nothing (pill and strip alike).
#[test]
fn a_disabled_tab_is_muted_and_refuses_presses() {
    for variant in ["pill", "strip", "quiet"] {
        let tree = json!({"id": "root", "component": "Box", "children": [{"id": "tabs", "component": "Tabs", "props": {"variant": variant, "value": "a", "tabs": [
            {"label": "Chat", "value": "a"},
            {"label": "Issues", "value": "b", "count": 0, "disabled": true}
        ]}}]});
        let mut s = surface(tree);
        s.layout(&mut fixed());
        let tab = node(&mut s, "tabs.tab.1");
        assert!(!tab.pressable, "{variant}");
        assert!(tab.states.iter().any(|st| st == "disabled"), "{variant}: {:?}", tab.states);
        assert!(node(&mut s, "tabs.tab.0").pressable, "{variant}");
        let out = press(&mut s, "tabs.tab.1");
        assert!(out.is_empty(), "{variant}: {out:?}");
        s.layout(&mut fixed());
        assert!(node(&mut s, "tabs.tab.0").states.iter().any(|st| st == "selected"), "{variant}");
    }
}
