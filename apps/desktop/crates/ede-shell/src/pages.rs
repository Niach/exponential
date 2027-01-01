//! #EDE-363: the shell's page windows: an issue (`issue.express`) and a
//! board (`board.express`), one window per page; #EDE-362 the Chats list
//! (`chats.express`) and Needs you (`needs-you.express`), one window each,
//! named as their page (`chats`, `needs-you`). Each window is its base
//! document opened under the page's key as its name (`issue:<identifier>`,
//! `board:<id>`), so several are open at once; its one host leaf draws the
//! holder's page of that key (`holder_docs`, like System Settings' Agents
//! page and the New composer). Every shell-drawn Exponential window (these,
//! the Assistant's chat, the New composer) carries one app id ([`APP_ID`]):
//! the taskbar groups them under one button whose thumbnails wear each
//! window's icon and title (#EDE-237); the shell tells them apart by title.

use ede_ui::{Body, Document};
use serde_json::Value;

/// The app id of every shell-drawn Exponential window.
pub const APP_ID: &str = "at.exponential.page";

/// The host leaf drawing the holder's page.
pub const LEAF: &str = "page_holder";

/// The Skeleton shown until the page is in.
pub const LOADING: &str = "page_loading";

/// The base document of a page window named `name` (`None`: not a page
/// window).
pub fn base_document(name: &str) -> Option<&'static str> {
    match name {
        "chats" => return Some("chats"),
        "needs-you" => return Some("needs-you"),
        _ => {}
    }
    let (kind, id) = name.split_once(':')?;
    if id.is_empty() {
        return None;
    }
    match kind {
        "issue" => Some("issue"),
        "board" => Some("board"),
        _ => None,
    }
}

/// The page's concept icon (its taskbar thumbnail).
pub fn concept(name: &str) -> &'static str {
    match base_document(name) {
        Some("board") => "nav-boards",
        Some("chats") => "nav-chats",
        Some("needs-you") => "nav-needs-you",
        _ => "ui-issue",
    }
}

/// The window's title: the page's (`EXP-12 Crash on start`, the board's
/// name), else its kind's until the page is in.
pub fn title(name: &str, doc: &Value) -> String {
    match doc["title"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
        Some(title) => title.to_string(),
        None => match base_document(name) {
            Some("board") => "Board".into(),
            Some("chats") => "Chats".into(),
            Some("needs-you") => "Needs you".into(),
            _ => name.split_once(':').map(|(_, id)| id.to_string()).unwrap_or_else(|| "Issue".into()),
        },
    }
}

/// The page's leaf once it is in, its Skeleton until then: the nodes' own
/// `visible` (a node field, never a prop).
pub fn show(doc: &mut Document, ready: bool) {
    fn walk(node: &mut eui_core::types::NestedNode, ready: bool) {
        match node.id.as_str() {
            LEAF => node.visible = Some(Value::Bool(ready)),
            LOADING => node.visible = Some(Value::Bool(!ready)),
            _ => {}
        }
        node.children.iter_mut().flatten().for_each(|c| walk(c, ready));
    }
    if let Body::Nested(tree) = &mut doc.body {
        walk(tree, ready);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_page_window_is_its_base_document() {
        assert_eq!(base_document("issue:EXP-1"), Some("issue"));
        assert_eq!(base_document("board:b1"), Some("board"));
        assert_eq!(base_document("issue:"), None);
        assert_eq!(base_document("issue"), None, "the base document itself is never opened");
        assert_eq!(base_document("settings"), None);
        assert_eq!(base_document("chats"), Some("chats"));
        assert_eq!(base_document("needs-you"), Some("needs-you"));
        assert_eq!(concept("needs-you"), "nav-needs-you");
        assert_eq!(concept("board:b1"), "nav-boards");
        assert_eq!(concept("issue:EXP-1"), "ui-issue");
    }

    #[test]
    fn the_title_is_the_pages() {
        assert_eq!(title("issue:EXP-1", &json!({"title": "EXP-1 Crash"})), "EXP-1 Crash");
        assert_eq!(title("issue:EXP-1", &Value::Null), "EXP-1");
        assert_eq!(title("board:b1", &json!({"title": " "})), "Board");
    }

    /// The goldens drew the Skeleton over a landed page: `visible` is the
    /// node's, so a prop of that name changed nothing.
    #[test]
    fn the_leaf_shows_once_the_page_is_in() {
        for base in ["issue", "board", "chats", "needs-you"] {
            let mut doc = uicore_gpui::inline::document(uicore_docs::doc(base).expect(base));
            let seen = |doc: &Document| {
                let Body::Nested(tree) = &doc.body else { panic!("nested") };
                let mut out = (None, None);
                fn find(n: &eui_core::types::NestedNode, out: &mut (Option<Value>, Option<Value>)) {
                    if n.id == LEAF { out.0 = n.visible.clone(); }
                    if n.id == LOADING { out.1 = n.visible.clone(); }
                    n.children.iter().flatten().for_each(|c| find(c, out));
                }
                find(tree, &mut out);
                out
            };
            show(&mut doc, true);
            assert_eq!(seen(&doc), (Some(json!(true)), Some(json!(false))), "{base}");
            show(&mut doc, false);
            assert_eq!(seen(&doc), (Some(json!(false)), Some(json!(true))), "{base}");
        }
    }
}
