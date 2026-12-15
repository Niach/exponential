//! #EDE-302: a text field keeps its text, caret and selection while its
//! document re-renders, its bound data moves, its node leaves the tree and
//! comes back (the start menu's Assistant after another category was
//! hovered) and the document is rebuilt; and a focused field's caret blinks.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use eui_core::NestedNode;
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{json, Value};

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

/// The start menu's shape: a search box always there, and a Composer inside
/// a pane only the Assistant category shows (both bound into `/shell`).
fn tree() -> Value {
    json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": 8, "padding": 16, "width": 420}, "children": [
        {"id": "search", "component": "Input", "props": {"label": "Search", "name": "query", "value": {"@path": "/shell/query"}}},
        {"id": "pane", "component": "Box", "visible": {"@path": "/shell/assistant"}, "children": [
            {"id": "ask", "component": "Composer", "props": {"placeholder": "Ask", "value": {"@path": "/shell/ask"}}}
        ]},
        {"id": "rows", "component": "Text", "props": {"text": "rows"}, "visible": {"@call": "not", "args": {"value": {"@path": "/shell/assistant"}}}}
    ]})
}

fn surface(cx: &mut TestAppContext) -> (Entity<SurfaceView>, &mut VisualTestContext) {
    cx.update(gpui_component::init);
    let options = SurfaceViewOptions { theme: eui_core::themes::builtin_theme("neutral"), mode: eui_core::theme::Mode::Dark, ..Default::default() };
    let (view, vcx) = cx.add_window_view(move |window, cx| SurfaceView::new(options, window, cx));
    view.update(vcx, |v, cx| {
        let out = v.set_nested(serde_json::from_value::<NestedNode>(tree()).unwrap(), cx);
        assert!(out.issues.is_empty(), "{:?}", out.issues);
        v.set_data("/shell", Some(json!({"query": "", "assistant": true, "ask": ""})), cx).unwrap();
    });
    draw(vcx);
    draw(vcx);
    (view, vcx)
}

fn text(view: &Entity<SurfaceView>, cx: &mut VisualTestContext, id: &str) -> Option<String> {
    view.read_with(cx, |v, cx| v.field_text(id, cx))
}

fn selection(view: &Entity<SurfaceView>, cx: &mut VisualTestContext, id: &str) -> Option<std::ops::Range<usize>> {
    view.read_with(cx, |v, cx| v.field_selection(id, cx))
}

fn bound(view: &Entity<SurfaceView>, cx: &mut VisualTestContext, pointer: &str) -> Value {
    view.read_with(cx, |v, _| v.surface().data().pointer(pointer).cloned().unwrap_or(Value::Null))
}

fn type_into(view: &Entity<SurfaceView>, cx: &mut VisualTestContext, id: &str, typed: &str) {
    cx.update(|window, cx| view.update(cx, |v, cx| assert!(v.type_into(id, typed, window, cx))));
}

/// A field's change debounce (`view/input.rs` `INPUT_DEBOUNCE`).
const INPUT_DEBOUNCE: Duration = Duration::from_millis(150);

/// The debounce runs out: the edit is in the bound data.
fn settle(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(INPUT_DEBOUNCE + Duration::from_millis(10));
    cx.run_until_parked();
    draw(cx);
}

#[gpui::test]
fn a_composer_keeps_its_draft_caret_and_selection_across_rerenders_rebinds_hiding_and_rebuilds(cx: &mut TestAppContext) {
    let (view, cx) = surface(cx);
    cx.update(|window, cx| view.update(cx, |v, cx| assert!(v.focus_field("ask", window, cx))));
    type_into(&view, cx, "ask", "hello wor");
    settle(cx);
    assert_eq!(bound(&view, cx, "/shell/ask"), json!("hello wor"), "the draft writes through");
    // Typed just before the pane hides: still inside the debounce.
    type_into(&view, cx, "ask", "ld");
    view.update(cx, |v, cx| assert!(v.select_in_field("ask", 6..11, cx)));

    // Re-renders and an unrelated rebind leave it alone.
    draw(cx);
    draw(cx);
    view.update(cx, |v, cx| v.set_data("/shell/query", Some(json!("x")), cx).unwrap());
    draw(cx);
    assert_eq!(text(&view, cx, "ask").as_deref(), Some("hello world"));
    assert_eq!(selection(&view, cx, "ask"), Some(6..11));

    // Another category: the shell rebuilds `/shell` (the draft it was told
    // rides along) and the pane leaves the tree.
    view.update(cx, |v, cx| v.set_data("/shell", Some(json!({"query": "x", "assistant": false, "ask": "hello wor"})), cx).unwrap());
    draw(cx);
    assert!(view.read_with(cx, |v, _| v.field_parked("ask")), "the hidden composer's state is kept");
    assert_eq!(text(&view, cx, "ask"), None, "a parked field is no live field");

    // Back to the Assistant: the same state, text, caret and selection.
    view.update(cx, |v, cx| v.set_data("/shell", Some(json!({"query": "x", "assistant": true, "ask": "hello wor"})), cx).unwrap());
    draw(cx);
    assert!(!view.read_with(cx, |v, _| v.field_parked("ask")));
    assert_eq!(text(&view, cx, "ask").as_deref(), Some("hello world"), "the draft survived the category switch");
    assert_eq!(selection(&view, cx, "ask"), Some(6..11), "and its selection");
    settle(cx);
    assert_eq!(bound(&view, cx, "/shell/ask"), json!("hello world"), "what was typed before it hid goes out once it is back");

    // The document rebuilt from its source (a popup resized, an edit on
    // disk): the field is the same one.
    view.update(cx, |v, cx| {
        let out = v.set_nested(serde_json::from_value::<NestedNode>(tree()).unwrap(), cx);
        assert!(out.issues.is_empty(), "{:?}", out.issues);
    });
    draw(cx);
    draw(cx);
    assert_eq!(text(&view, cx, "ask").as_deref(), Some("hello world"), "a rebuild keeps the draft");
    assert_eq!(selection(&view, cx, "ask"), Some(6..11), "a rebuild keeps the selection");

    // A real outside change (the host cleared it after a send) still wins
    // once nothing typed is outstanding.
    cx.update(|window, cx| view.update(cx, |v, cx| v.blur_field("ask", window, cx)));
    draw(cx);
    view.update(cx, |v, cx| v.set_data("/shell/ask", Some(json!("")), cx).unwrap());
    draw(cx);
    assert_eq!(text(&view, cx, "ask").as_deref(), Some(""), "an outside change that differs applies");
}

#[gpui::test]
fn a_focused_search_box_keeps_what_was_typed_over_a_late_echo(cx: &mut TestAppContext) {
    let (view, cx) = surface(cx);
    cx.update(|window, cx| view.update(cx, |v, cx| assert!(v.focus_field("search.field", window, cx))));
    type_into(&view, cx, "search.field", "ab");
    settle(cx);
    type_into(&view, cx, "search.field", "c");
    // The host's echo of the earlier text lands while "c" is in its debounce
    // (the start menu's model answering "ab").
    view.update(cx, |v, cx| v.set_data("/shell", Some(json!({"query": "ab", "assistant": true, "ask": ""})), cx).unwrap());
    draw(cx);
    assert_eq!(text(&view, cx, "search.field").as_deref(), Some("abc"));
    assert_eq!(view.read_with(cx, |v, cx| v.field_caret("search.field", cx)), Some(3), "the caret stays after the typed text");
    settle(cx);
    assert_eq!(bound(&view, cx, "/shell/query"), json!("abc"));
}

/// A field the host focuses (the start menu's search as it opens) blinks
/// its caret at the theme's interval until it is blurred.
#[gpui::test]
fn a_focused_fields_caret_blinks_until_blurred(cx: &mut TestAppContext) {
    let (view, cx) = surface(cx);
    // gpui sends focus and blur to an ACTIVE window only (the keyboard's).
    cx.update(|window, _| window.activate_window());
    draw(cx);
    let interval = Duration::from_millis(530);
    cx.update(|_, cx| gpui_component::Theme::global_mut(cx).cursor_blink = gpui_component::input::CursorBlink::blinking(interval));
    cx.update(|window, cx| view.update(cx, |v, cx| assert!(v.focus_field("search.field", window, cx))));
    draw(cx);
    let state = view.read_with(cx, |v, _| v.field_line_state("search.field")).expect("a one-line field");
    let repaints = Rc::new(Cell::new(0usize));
    let count = repaints.clone();
    let _watch = cx.update(|_, cx| cx.observe(&state, move |_, _| count.set(count.get() + 1)));
    for _ in 0..4 {
        cx.executor().advance_clock(interval);
        cx.run_until_parked();
    }
    assert!(repaints.get() >= 4, "the caret toggled {} times in four intervals", repaints.get());
    cx.update(|window, cx| view.update(cx, |v, cx| v.blur_field("search.field", window, cx)));
    draw(cx);
    repaints.set(0);
    for _ in 0..4 {
        cx.executor().advance_clock(interval);
        cx.run_until_parked();
    }
    assert_eq!(repaints.get(), 0, "a blurred field's caret stops");
}
