//! #EXP-2109: replays EVERY list of `header-actions.json` through
//! `domain::header_actions`.

use domain::header_actions::*;
use serde_json::{json, Value};

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/header-actions.json")).unwrap()
}

fn cases<'a>(f: &'a Value, list: &str) -> &'a Vec<Value> {
    let cases = f[list].as_array().unwrap();
    assert!(!cases.is_empty(), "{list} is empty");
    cases
}

#[test]
fn order_cases() {
    for case in cases(&fixture(), "orderCases") {
        let actions: Vec<HeaderAction> = serde_json::from_value(case["actions"].clone()).unwrap();
        assert_eq!(json!(order_header_actions(&actions)), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn menu_cases() {
    for case in cases(&fixture(), "menuCases") {
        let entries: Vec<&str> = case["entries"].as_array().unwrap().iter().map(|e| e.as_str().unwrap()).collect();
        assert_eq!(json!(header_menu(&entries)), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn collapse_cases() {
    let f = fixture();
    assert_eq!(json!(HEADER_ACTIONS.collapse.order), f["collapse"]["order"]);
    assert_eq!(HEADER_ACTIONS.collapse.title_min_share as f64, f["collapse"]["titleMinShare"].as_f64().unwrap() as f32 as f64);
    for case in cases(&f, "collapseCases") {
        let chips: Vec<HeaderCollapseChip> = serde_json::from_value(case["chips"].clone()).unwrap();
        let num = |key: &str| case[key].as_f64().unwrap() as f32;
        assert_eq!(json!(header_collapse(num("bar"), num("title"), num("fixed"), &chips)), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn every_pages_lists_are_in_the_one_order() {
    let f = fixture();
    for (page, forms) in f["pages"].as_object().unwrap() {
        assert_eq!(json!(header_actions_phone(page)), forms["phone"], "{page} phone");
        assert_eq!(json!(header_actions_wide(page)), forms["wide"], "{page} wide");
    }
    // #EXP-2666: the Chats page's Mark all read is its `page` action.
    assert_eq!(header_actions_wide("chats"), Some(vec![HeaderAction::Page]));
    assert_eq!(header_actions_phone("chats"), Some(vec![HeaderAction::Page, HeaderAction::Search, HeaderAction::Inbox]));
}

#[test]
fn constants() {
    let f = fixture();
    let h = &*HEADER_ACTIONS;
    assert_eq!(json!([h.circle, h.glyph, h.wide_circle, h.wide_glyph, h.gap]), json!([f["circle"].as_f64(), f["glyph"].as_f64(), f["wideCircle"].as_f64(), f["wideGlyph"].as_f64(), f["gap"].as_f64()]));
    assert_eq!(json!(h.order), f["order"]);
    assert_eq!(json!(h.icons), f["icons"]);
    assert_eq!(json!(h.adds), f["adds"]);
    assert_eq!(json!(h.rows), f["rows"]);
    assert_eq!(json!(h.menu_drops), f["menuDrops"]);
}

/// #EXP-2239: an agent chat has no + any more, so its `…` keeps New
/// conversation right after Compact.
#[test]
fn the_session_menu_keeps_its_new_conversation() {
    use domain::session_screen::{header_session_menu, SessionScreenMenuEntry as E};
    assert_eq!(
        header_session_menu(&[E::LinkIssue, E::Separator, E::Compact, E::NewConversation, E::Separator, E::Settings]),
        [E::LinkIssue, E::Separator, E::Compact, E::NewConversation, E::Separator, E::Settings]
    );
}
