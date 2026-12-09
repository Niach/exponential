//! #EXP-2668 (fixtures/select-picker.json (12) SUBTLE, (13) READ-ONLY): the
//! gpui core's layout of a `subtle` trigger and a `readOnly` Select.

use std::collections::HashMap;

use eui_core::measure::FixedMeasure;
use eui_core::surface::{OutEvent, PlacedNode, Surface, SurfaceOptions};
use eui_core::types::NestedNode;
use serde_json::{json, Value};

fn fixed() -> FixedMeasure {
    FixedMeasure { sizes: HashMap::new(), wrap: true }
}

fn devices() -> Value {
    json!([{"label": "Alex's MacBook Pro", "value": "d1", "icon": "laptop"}, {"label": "Acme build server", "value": "d2", "icon": "server"}])
}

fn surface(props: Value) -> Surface {
    let tree: NestedNode = serde_json::from_value(json!({"id": "root", "component": "Box", "children": [
        {"id": "sel", "component": "Select", "props": props, "on": {"change": {"event": {"name": "changed"}}, "open": {"event": {"name": "opened"}}}}]}))
    .expect("tree");
    let mut s = Surface::new("t", SurfaceOptions::default());
    assert!(s.set_nested(tree).issues.is_empty());
    s.set_viewport(760.0, 900.0, None);
    s.layout(&mut fixed());
    s
}

fn node(s: &mut Surface, id: &str) -> Option<PlacedNode> {
    s.nodes().into_iter().find(|n| n.id == id && !n.removed)
}

fn a11y<'a>(n: &'a PlacedNode, key: &str) -> Option<&'a str> {
    n.accessibility.as_ref().and_then(|a| a.get(key)).and_then(Value::as_str)
}

#[test]
fn a_subtle_single_select_leads_with_the_chosen_icon_and_shows_no_label() {
    let mut s = surface(json!({"label": "Runs on", "name": "d", "triggerVariant": "subtle", "value": "d2", "options": devices(), "description": "Hint"}));
    let t = node(&mut s, "sel.trigger").expect("the trigger");
    assert_eq!(t.props.get("valueIcon"), Some(&json!("server")), "the chosen option's icon");
    assert_eq!(t.props.get("text"), Some(&json!("Acme build server")));
    assert!(t.pressable && t.trigger_for.as_deref() == Some("sel"), "it opens");
    assert_eq!(a11y(&t, "label"), Some("Runs on"), "the label names it");
    assert!(node(&mut s, "sel.label").is_none() && node(&mut s, "sel.description").is_none(), "no label, no hint (the pill rule)");
    let mut pill = surface(json!({"label": "Runs on", "name": "d", "triggerVariant": "pill", "value": "d2", "options": devices()}));
    assert_eq!(t.props.get("icon"), node(&mut pill, "sel.trigger").unwrap().props.get("icon"), "the `Select.dropdown` glyph, as a pill's");
    // A multiple one leads with none.
    let mut s = surface(json!({"label": "Runs on", "name": "d", "triggerVariant": "subtle", "multiple": true, "value": "d2", "options": devices()}));
    assert!(node(&mut s, "sel.trigger").unwrap().props.get("valueIcon").is_none());
}

#[test]
fn a_read_only_select_is_static_text_without_a_chevron() {
    let mut s = surface(json!({"label": "Runs on", "name": "d", "readOnly": true, "triggerVariant": "subtle", "value": "d2", "options": devices(), "description": "Set by Triage", "placeholder": "Choose device"}));
    let t = node(&mut s, "sel.trigger").expect("the trigger");
    assert_eq!(t.props.get("text"), Some(&json!("Acme build server")), "select_picker::read_only's text");
    assert!(t.props.get("icon").is_none(), "no chevron glyph");
    assert_eq!(t.props.get("valueIcon"), Some(&json!("server")), "the value icon stays");
    assert!(!t.pressable && t.trigger_for.is_none(), "no press, no tab stop, no popup");
    assert!(!t.states.iter().any(|st| st == "open"));
    assert_eq!(a11y(&t, "label"), Some("Runs on: Acme build server"), "`<label>: <text>`");
    assert_eq!(a11y(&t, "description"), Some("Set by Triage"), "its description");
    assert!(node(&mut s, "sel.label").is_none() && node(&mut s, "sel.description").is_none(), "no field label or hint line");
    // Hover / press / focus never reach it.
    assert!(!s.set_states("sel.trigger", vec!["hover".into(), "focus-visible".into()]), "no state taken");
    let i = s.index_of("sel.trigger").unwrap();
    assert!(!s.hover_styled(i));
    // A press, a key and an `open` write: nothing opens, nothing fires.
    assert!(s.event(i, "press", None).is_empty());
    assert!(s.event(i, "key", Some(json!({"key": "Enter"}))).is_empty());
    assert!(s.set_open("sel", true).is_empty(), "the write is ignored");
    s.layout(&mut fixed());
    assert!(s.index_of("sel.list").is_none(), "closed");
    let fired = s.take_events().into_iter().any(|e| matches!(e, OutEvent::Action { .. }));
    assert!(!fired, "no change, no open");
}

#[test]
fn a_read_only_select_reads_the_placeholder_and_ignores_a_bound_open() {
    let mut s = surface(json!({"label": "Account", "name": "a", "readOnly": true, "value": "", "placeholder": "Claude", "open": {"@path": "/open"}, "options": [{"label": "demo@acme.dev", "value": "a1"}]}));
    let t = node(&mut s, "sel.trigger").expect("the trigger");
    assert_eq!(t.props.get("text"), Some(&json!("Claude")));
    assert_eq!(t.props.get("placeholder"), Some(&json!(true)));
    assert_eq!(a11y(&t, "label"), Some("Account: Claude"));
    let label = node(&mut s, "sel.label").expect("a field keeps its visible label");
    assert_eq!(label.accessibility.as_ref().and_then(|a| a.get("hidden")), Some(&json!(true)), "hidden from AT: the name holds it");
    s.set_data("/open", Some(json!(true))).expect("data");
    s.layout(&mut fixed());
    assert!(s.index_of("sel.list").is_none(), "a bound open never opens it");
}

#[test]
fn a_read_only_row_has_no_chevron_node() {
    let mut s = surface(json!({"label": "Teams", "name": "t", "readOnly": true, "triggerVariant": "row", "multiple": true, "countLabel": "{count} teams", "value": "t1,t3",
        "options": [{"label": "Exponential", "value": "t1"}, {"label": "Acme", "value": "t2"}, {"label": "Methode 5", "value": "t3"}]}));
    assert!(s.index_of("sel.chevron").is_none(), "no chevron");
    assert_eq!(node(&mut s, "sel.value").and_then(|n| n.props.get("text").cloned()), Some(json!("2 teams")));
    let t = node(&mut s, "sel.trigger").unwrap();
    assert!(!t.pressable && t.trigger_for.is_none());
    assert_eq!(a11y(&t, "label"), Some("Teams: 2 teams"));
    // The same row editable keeps its chevron.
    let mut s = surface(json!({"label": "Teams", "name": "t", "triggerVariant": "row", "value": "t1", "options": [{"label": "Exponential", "value": "t1"}]}));
    assert!(node(&mut s, "sel.chevron").is_some());
}

#[test]
fn a_read_only_unknown_value_reads_the_placeholder() {
    let mut s = surface(json!({"name": "d", "readOnly": true, "value": "zz", "placeholder": "No device", "options": [{"label": "A", "value": "a"}]}));
    let t = node(&mut s, "sel.trigger").expect("the trigger");
    assert_eq!(t.props.get("text"), Some(&json!("No device")), "not the raw value");
    assert_eq!(t.props.get("placeholder"), Some(&json!(true)));
    assert_eq!(a11y(&t, "label"), Some("No device"));
}

#[test]
fn a_subtle_select_in_a_tight_row_shrinks_and_never_overflows() {
    // The phone context row: the team keeps its width, device and account
    // share the rest; each trigger stays inside its Select (the value ellipsizes).
    let long = json!([{"label": "Alex's very long MacBook Pro name", "value": "d1"}]);
    let tree: NestedNode = serde_json::from_value(json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "width": 220}, "children": [
        {"id": "team", "component": "Select", "style": {"flexShrink": 0}, "props": {"label": "Team", "name": "t", "triggerVariant": "subtle", "value": "t", "options": [{"label": "Exponential", "value": "t"}]}},
        {"id": "dev", "component": "Select", "props": {"label": "Device", "name": "d", "triggerVariant": "subtle", "value": "d1", "options": long}},
        {"id": "acc", "component": "Select", "props": {"label": "Account", "name": "a", "triggerVariant": "subtle", "readOnly": true, "value": "a", "options": [{"label": "someone.with.a.long@example.com", "value": "a"}]}}]}))
    .expect("tree");
    let mut s = Surface::new("t", SurfaceOptions::default());
    assert!(s.set_nested(tree).issues.is_empty());
    s.set_viewport(390.0, 900.0, None);
    let out = s.layout(&mut fixed());
    let frame = |s: &Surface, id: &str| {
        let i = s.index_of(id).unwrap_or_else(|| panic!("{id}"));
        let f = out.frames.iter().find(|f| f.index == i).unwrap_or_else(|| panic!("{id} framed"));
        (f.x, f.w)
    };
    let (_, team) = frame(&s, "team.trigger");
    let (dx, dw) = frame(&s, "dev");
    let (tx, tw) = frame(&s, "dev.trigger");
    let (ax, aw) = frame(&s, "acc");
    let (atx, atw) = frame(&s, "acc.trigger");
    assert!(team > 0.0, "the team keeps its trigger");
    assert!(ax + aw <= 220.5, "the row fits: account ends at {}", ax + aw);
    assert!(tx + tw <= dx + dw + 0.5 && atx + atw <= ax + aw + 0.5, "each trigger stays inside its Select");
}
