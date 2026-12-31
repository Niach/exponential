//! The input table and its taps (`docs/micro-display.md` § Input). The wire's
//! bytes are locked by `fixtures/micro-display.json` (tests/fixtures.rs).

use std::num::NonZeroU32;

use eui_core::surface::OutEvent;
use eui_core::types::NestedNode;
use eui_micro::assets::Assets;
use eui_micro::display::Rect;
use eui_micro::wire::{self, InputTable, Message};
use eui_micro::{fixtures, MicroSurface, ScreenSpec, Tap};
use serde_json::{json, Value};

const ID: u32 = 7;

fn stack(children: Value) -> Value {
    json!({"id": "root", "component": "Stack", "props": {"direction": "vertical", "align": "center", "justify": "center"}, "children": children})
}

fn button(id: &str, variant: &str, context: Value) -> Value {
    json!({"id": id, "component": "Button", "props": {"label": id, "variant": variant}, "on": {"press": {"event": {"name": id, "context": context}}}})
}

fn screen(node: &Value) -> MicroSurface {
    let mut s = fixtures::screen(Assets::embedded(), node);
    s.set_input(NonZeroU32::new(ID));
    s
}

fn show(s: &mut MicroSurface, node: &Value) {
    let tree: NestedNode = serde_json::from_value(node.clone()).expect("node");
    assert!(s.surface_mut().set_nested(tree).issues.is_empty());
}

fn frame(s: &mut MicroSurface, t: f64) -> Vec<Message> {
    s.frame(t).iter().map(|m| wire::decode(m).expect("decodes")).collect()
}

fn table(messages: &[Message]) -> Option<&InputTable> {
    messages.last().and_then(|m| m.input.as_ref())
}

fn name(tap: Tap) -> Option<(String, Value)> {
    match tap {
        Tap::Stale => None,
        Tap::Fired(events) => events.into_iter().find_map(|e| match e {
            OutEvent::Action { name, context, .. } => Some((name, context)),
            _ => None,
        }),
    }
}

#[test]
fn input_is_off_until_asked_for() {
    let node = stack(json!([button("go", "default", json!({}))]));
    let mut plain = fixtures::screen(Assets::embedded(), &node);
    let mut off = screen(&node);
    off.set_input(None);
    let want = plain.frame(0.0);
    assert_eq!(off.frame(0.0), want);
    assert!(want.iter().all(|m| wire::decode(m).unwrap().input.is_none()));
    assert_eq!(plain.tap(0, 1, 0), Tap::Stale);
    // On: the next frame is a keyframe with the table, whatever was sent.
    plain.set_input(NonZeroU32::new(ID));
    let on = frame(&mut plain, 0.0);
    assert!(on[0].key && table(&on).is_some_and(|t| t.surface == ID && t.elements.len() == 1));
    // The same id again changes nothing.
    plain.set_input(NonZeroU32::new(ID));
    assert!(plain.frame(0.0).is_empty());
}

#[test]
fn a_tap_fires_the_press_with_its_arguments() {
    let mut s = screen(&stack(json!([button("a", "default", json!({"n": {"@path": "/n"}})), button("b", "outline", json!({}))])));
    s.surface_mut().set_data("/n", Some(json!(1))).unwrap();
    let f = frame(&mut s, 0.0)[0].frame;
    assert_eq!(name(s.tap(ID, f, 0)), Some(("a".into(), json!({"n": 1}))));
    assert_eq!(name(s.tap(ID, f, 1)).unwrap().0, "b");
    assert_eq!(s.tap(ID, f, 2), Tap::Stale, "no such element");
    assert_eq!(s.tap(ID + 1, f, 0), Tap::Stale, "another surface");
    assert_eq!(s.tap(ID, f.wrapping_add(1), 0), Tap::Stale, "a frame never sent");
    assert_eq!(s.tap(ID, f.wrapping_sub(1), 0), Tap::Stale, "before the surface");
}

#[test]
fn a_press_that_writes_data_makes_the_next_tap_stale_until_it_is_sent() {
    let mut s = screen(&stack(json!([
        {"id": "t", "component": "Button", "props": {"label": {"@path": "/label"}}, "on": {"press": {"functionCall": {"@call": "set", "args": {"path": "/label", "value": "Done"}}}}}
    ])));
    s.surface_mut().set_data("/label", Some(json!("Start"))).unwrap();
    let f = frame(&mut s, 0.0)[0].frame;
    assert!(matches!(s.tap(ID, f, 0), Tap::Fired(e) if !e.is_empty()));
    assert_eq!(s.surface().data()["label"], "Done");
    assert_eq!(s.tap(ID, f, 0), Tap::Stale, "the new label is not on the screen yet");
    let next = frame(&mut s, 0.0);
    assert!(!next.is_empty());
    assert_eq!(s.tap(ID, f, 0), Tap::Stale);
    assert!(matches!(s.tap(ID, next[0].frame, 0), Tap::Fired(_)));
}

#[test]
fn an_argument_that_changes_unseen_sends_a_table_and_makes_older_taps_stale() {
    let mut s = screen(&stack(json!([button("merge", "default", json!({"pr": {"@path": "/pr"}}))])));
    s.surface_mut().set_data("/pr", Some(json!(1))).unwrap();
    let f = frame(&mut s, 0.0)[0].frame;
    s.surface_mut().set_data("/pr", Some(json!(2))).unwrap();
    assert_eq!(s.tap(ID, f, 0), Tap::Stale, "not sent yet");
    let next = frame(&mut s, 0.0);
    assert_eq!(next.len(), 1);
    assert!(next[0].patches.is_empty() && !next[0].key && table(&next).is_some());
    assert_eq!(s.tap(ID, f, 0), Tap::Stale);
    assert_eq!(name(s.tap(ID, next[0].frame, 0)), Some(("merge".into(), json!({"pr": 2}))));
    // Data no action reads and nothing shows: no frame.
    s.surface_mut().set_data("/other", Some(json!(2))).unwrap();
    assert!(s.frame(0.0).is_empty());
}

#[test]
fn an_argument_only_the_host_can_resolve_counts_by_what_it_reads() {
    let mut s = screen(&stack(json!([button("go", "default", json!({"v": {"@call": "lookup", "args": {"pr": {"@path": "/pr"}}}}))])));
    s.surface_mut().set_call_route(Some(std::sync::Arc::new(|_| panic!("painting asked the host"))));
    s.surface_mut().set_data("/pr", Some(json!(1))).unwrap();
    s.frame(0.0);
    assert!(s.frame(0.0).is_empty());
    s.surface_mut().set_data("/pr", Some(json!(2))).unwrap();
    assert!(table(&frame(&mut s, 0.0)).is_some());
}

#[test]
fn the_clock_in_an_argument_is_not_a_change() {
    let mut s = screen(&stack(json!([button("go", "default", json!({"at": {"@call": "now", "args": {}}}))])));
    s.surface_mut().set_clock(Some(1_000.0));
    let f = frame(&mut s, 0.0)[0].frame;
    s.surface_mut().set_clock(Some(90_000_000.0));
    assert!(s.frame(0.0).is_empty());
    assert!(name(s.tap(ID, f, 0)).unwrap().1["at"].as_str().is_some_and(|at| at.starts_with("1970-01-02")), "the press itself reads the real clock");
}

#[test]
fn animation_keeps_taps_good_also_inside_an_element_and_past_the_wrap() {
    let row = |activity: &str, level: f64| {
        stack(json!([
            {"id": "s", "component": "Spinner"},
            {"id": "w", "component": "VoiceWave", "props": {"activity": activity, "variant": "bars", "level": level}, "on": {"press": {"event": {"name": "w"}}}}
        ]))
    };
    let mut s = screen(&row("listening", 0.2));
    let f = frame(&mut s, 0.0)[0].frame;
    let mut last = f;
    for k in 1..20 {
        show(&mut s, &row("listening", 0.2 + k as f64 / 50.0));
        let m = frame(&mut s, k as f64 * 66.0);
        assert!(!m.is_empty() && table(&m).is_none(), "frame {k}");
        last = m[0].frame;
    }
    assert_eq!(name(s.tap(ID, f, 0)).unwrap().0, "w");
    assert_eq!(name(s.tap(ID, last, 0)).unwrap().0, "w");
    show(&mut s, &row("thinking", 0.2));
    let m = frame(&mut s, 2000.0);
    assert_eq!(s.tap(ID, last, 0), Tap::Stale, "the wave shows something else");
    assert!(matches!(s.tap(ID, m[0].frame, 0), Tap::Fired(_)));
}

#[test]
fn the_frame_counter_wraps_without_losing_taps() {
    let mut s = screen(&stack(json!([{"id": "s", "component": "Spinner", "props": {"size": "xs"}}, button("go", "default", json!({}))])));
    let first = frame(&mut s, 0.0)[0].frame;
    let mut last = first;
    for k in 0..70_000u32 {
        if let Some(m) = s.frame(if k % 2 == 0 { 100.0 } else { 0.0 }).first() {
            last = wire::decode(m).unwrap().frame;
        }
    }
    assert_eq!(last, first.wrapping_add((70_000u32 % 65_536) as u16));
    assert!(matches!(s.tap(ID, last, 0), Tap::Fired(_)));
    assert!(matches!(s.tap(ID, last.wrapping_sub(5_000), 0), Tap::Fired(_)), "across the wrap");
    assert_eq!(s.tap(ID, last.wrapping_add(1), 0), Tap::Stale);
}

#[test]
fn a_reset_keeps_the_frame_counter_and_the_taps() {
    let node = stack(json!([button("go", "default", json!({}))]));
    let mut s = screen(&node);
    let f = frame(&mut s, 0.0)[0].frame;
    s.reset();
    assert!(matches!(s.tap(ID, f, 0), Tap::Fired(_)), "before the keyframe");
    let again = frame(&mut s, 0.0);
    assert!(again[0].key);
    assert_eq!(again[0].frame, f + 1);
    assert!(table(&again).is_some());
    assert!(matches!(s.tap(ID, f, 0), Tap::Fired(_)), "the same content");
    // A keyframe of something else is a change.
    s.reset();
    show(&mut s, &stack(json!([button("stop", "default", json!({}))])));
    let other = frame(&mut s, 0.0);
    assert_eq!(other[0].frame, f + 2);
    assert_eq!(s.tap(ID, f + 1, 0), Tap::Stale);
    assert_eq!(name(s.tap(ID, f + 2, 0)).unwrap().0, "stop");
    // Another surface id: the old one's taps are gone.
    s.set_input(NonZeroU32::new(ID + 1));
    assert_eq!(s.tap(ID + 1, f + 2, 0), Tap::Stale, "no frame of it was sent");
    assert_eq!(frame(&mut s, 0.0)[0].frame, f + 3);
    assert_eq!(s.tap(ID, f + 3, 0), Tap::Stale);
}

#[test]
fn only_what_can_be_pressed_is_in_the_table() {
    let mut off = button("off", "default", json!({}));
    off["props"]["disabled"] = json!(true);
    let mut busy = button("busy", "outline", json!({}));
    busy["props"]["loading"] = json!(true);
    let mut clear = button("clear", "outline", json!({}));
    clear["style"] = json!({"opacity": 0});
    let row = json!({"id": "row", "component": "Row", "props": {"title": "Row"}, "on": {"press": {"event": {"name": "row"}}}});
    let plain = json!({"id": "plain", "component": "Button", "props": {"label": "No action"}});
    let mut nodes = [row, off, busy, clear, plain, button("go", "outline", json!({}))];
    for n in &mut nodes {
        // All six fit the screen.
        let opacity = n["style"]["opacity"].clone();
        n["style"] = if opacity.is_null() { json!({"height": 20}) } else { json!({"height": 20, "opacity": opacity}) };
    }
    let mut s = screen(&json!({"id": "root", "component": "Stack", "props": {"gap": "none"}, "children": nodes}));
    let m = frame(&mut s, 0.0);
    let t = table(&m).unwrap();
    assert_eq!(t.elements.iter().map(|e| e.el).collect::<Vec<_>>(), [0, 1]);
    assert!(t.elements.iter().all(|e| !e.primary));
    let f = m[0].frame;
    assert_eq!(name(s.tap(ID, f, 0)).unwrap().0, "row");
    assert_eq!(name(s.tap(ID, f, 1)).unwrap().0, "go");
}

#[test]
fn primary_never_moves_to_another_default_button() {
    let mut off = button("off", "default", json!({}));
    off["props"]["disabled"] = json!(true);
    let primary = |node: &Value| table(&frame(&mut screen(node), 0.0)).unwrap().elements.iter().filter(|e| e.primary).count();
    assert_eq!(primary(&stack(json!([button("a", "default", json!({})), button("b", "outline", json!({}))]))), 1);
    assert_eq!(primary(&stack(json!([button("a", "default", json!({})), off]))), 0);
}

#[test]
fn rectangles_are_clipped_and_children_come_after_their_parent() {
    let node = json!({"id": "root", "component": "Stack", "style": {"width": "100%", "height": "100%"}, "children": [
        {"id": "clip", "component": "Stack", "style": {"width": 100, "height": 30, "overflow": "hidden"}, "on": {"press": {"event": {"name": "clip"}}}, "children": [
            {"id": "tall", "component": "Stack", "style": {"width": 100, "height": 60, "flexShrink": 0}, "on": {"press": {"event": {"name": "tall"}}}},
            {"id": "out", "component": "Stack", "style": {"width": 100, "height": 60, "flexShrink": 0}, "on": {"press": {"event": {"name": "out"}}}}
        ]}
    ]});
    let mut s = screen(&node);
    let m = frame(&mut s, 0.0);
    let e = &table(&m).unwrap().elements;
    assert_eq!(e.len(), 2, "the clipped-away one is not in it: {e:?}");
    assert_eq!((e[0].rect.w, e[0].rect.h), (200, 60));
    assert_eq!(e[1].rect, e[0].rect);
    assert_eq!(name(s.tap(ID, m[0].frame, 1)).unwrap().0, "tall");
}

#[test]
fn a_table_has_at_most_32_elements_and_every_message_keeps_the_limit() {
    let many: Vec<Value> = (0..40)
        .map(|i| json!({"id": format!("b{i}"), "component": "Stack", "style": {"width": 100, "height": 4}, "on": {"press": {"event": {"name": "b", "context": {"i": i}}}}}))
        .collect();
    for limit in [64, 100, 128, 300, 600, wire::MAX_MESSAGE] {
        let mut s = screen(&json!({"id": "root", "component": "Stack", "props": {"gap": "none"}, "children": many}));
        s.set_max_message(limit);
        let messages = s.frame(0.0);
        assert!(messages.iter().all(|m| m.len() <= limit), "limit {limit}");
        let decoded: Vec<Message> = messages.iter().map(|m| wire::decode(m).unwrap()).collect();
        assert!(decoded.iter().rev().skip(1).all(|m| m.input.is_none()));
        let n = table(&decoded).unwrap().elements.len();
        assert!(n >= 1 && n <= wire::MAX_ELEMENTS, "limit {limit}: {n}");
        assert_eq!(n == wire::MAX_ELEMENTS, limit >= 600, "limit {limit}: {n}");
        assert_eq!(name(s.tap(ID, decoded[0].frame, n as u16 - 1)).unwrap().1["i"], n - 1);
    }
}

#[test]
fn the_decoder_leaves_room_to_grow() {
    use eui_micro::cbor::{self, Value as V};
    let int = |v: i64| V::Int(v);
    let message = |flags: i64, part: i64, rest: Vec<V>| {
        let mut items = vec![int(1), int(flags), int(1), int(part), int(2), int(9)];
        items.extend(rest);
        let mut out = Vec::new();
        cbor::encode(&V::Array(items), &mut out);
        wire::decode(&out)
    };
    let element = V::Array([3, 10, 20, 30, 40, 0xff, 5].map(V::Int).to_vec());
    let grown = V::Array(vec![int(7), element.clone(), V::Text("later".into()), int(1)]);
    let t = message(2 | 64, 1, vec![grown.clone()]).unwrap().input.unwrap();
    assert_eq!(t.elements, [wire::Element { el: 3, rect: Rect::new(10, 20, 30, 40), primary: true, repeat: true }]);
    assert!(message(2, 0, vec![grown]).is_err(), "before the last part");
    assert!(message(2, 1, vec![]).is_err(), "no table");
    assert!(message(2, 1, vec![V::Array(vec![int(0)])]).is_err(), "surface 0");
    assert!(message(0, 1, vec![V::Array(vec![int(7), element])]).is_err(), "without the flag it is a patch");
}

/// #ARC-43: a tap on the old layout is stale after `set_screen`, also when
/// its element keeps its number and its rectangle; one on the new keyframe
/// fires.
#[test]
fn another_screen_makes_the_old_frames_taps_stale() {
    // Pinned to the top left, so both screens place it alike.
    let node = json!({"id": "root", "component": "Stack", "props": {"align": "start", "justify": "start"}, "style": {"height": "100%"}, "children": [button("go", "default", json!({}))]});
    let (a, b) = (ScreenSpec::new(368, 448, false).unwrap(), ScreenSpec::new(400, 300, false).unwrap());
    let mut s = screen(&node);
    s.set_screen(a);
    let old = frame(&mut s, 0.0);
    s.set_screen(b);
    assert_eq!(s.tap(ID, old[0].frame, 0), Tap::Stale, "before the new keyframe is sent");
    let new = frame(&mut s, 0.0);
    assert!(new[0].key);
    assert_eq!(new[0].frame, old[0].frame + 1);
    assert_eq!(table(&new), table(&old), "the element kept its number and rectangle");
    assert_eq!(s.tap(ID, old[0].frame, 0), Tap::Stale);
    assert_eq!(name(s.tap(ID, new[0].frame, 0)), Some(("go".into(), json!({}))));

    // The same screen again makes nothing stale.
    s.set_screen(b);
    assert_eq!(name(s.tap(ID, new[0].frame, 0)), Some(("go".into(), json!({}))));
}

#[test]
fn only_a_named_action_counts_every_press() {
    let call = |id: &str, function: &str| json!({"id": id, "component": "Button", "props": {"label": id, "variant": "secondary"}, "on": {"press": {"functionCall": {"@call": function, "args": {}}}}});
    let node = stack(json!([call("plus", "actions_add"), call("save", "actions_save"), button("ok", "secondary", json!({}))]));
    let mut s = screen(&node);
    let marks = |m: &[Message]| table(m).unwrap().elements.iter().map(|e| e.repeat).collect::<Vec<_>>();
    assert_eq!(marks(&frame(&mut s, 0.0)), [false; 3], "none unless the host says so");
    s.set_repeat(vec!["actions_add".into()]);
    let m = frame(&mut s, 0.0);
    assert_eq!(marks(&m), [true, false, false], "a table of its own");
    // Pressed twice on the same frame: both run.
    for _ in 0..2 {
        assert!(matches!(s.tap(ID, m[0].frame, 0), Tap::Fired(_)));
    }
}
