//! #EDE-361: THE New composer is the shell's own dialog. The panel's `+`
//! (#EDE-355), the start menu's New issue and `exponential://new-issue`
//! open `composer.express`, a dialog window whose one host leaf draws the
//! holder's page `new` (`ui::ede_composer`: the composer built from the
//! catalogue over the app's store, its draft and its writes; `holder_docs`
//! follows and draws it like System Settings' Agents page). No app window
//! opens for it: the app's composer stays the app's.
//!
//! The holder's `go` closes the dialog onto what the send made: a chat
//! (`chat:<root>`, `assistant`: the shell's chat window) or an issue
//! (`issue:<identifier>`: opened like the start menu opens one). Closing it
//! otherwise keeps the draft (the holder writes it at `close`) and says
//! Draft saved while it has content.

use serde_json::{json, Value};

/// The document (`apps/ede/ui/composer.express`).
pub const DOCUMENT: &str = "composer";

/// Its host leaf (the holder's page).
pub const LEAF: &str = "composer_holder";

/// The holder's page.
pub const PAGE: &str = "new";

/// The Issue tab (new-composer.json `issue`).
pub const ISSUE_TAB: &str = "issue";

/// What a link asks of the composer: `Some(tab)` (`None` = the default
/// tab), `None` = not the composer's link (or another desktop's team).
pub fn link_tab(url: &str) -> Option<Option<&'static str>> {
    let rest = url.strip_prefix("exponential://")?;
    let rest = rest.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    match rest {
        "new" => Some(None),
        "new-issue" => Some(Some(ISSUE_TAB)),
        _ => None,
    }
}

/// Where the holder's `go` lands.
#[derive(Debug, PartialEq)]
pub enum Then {
    /// The shell's chat window on this page.
    Chat(String),
    /// The created issue.
    Issue(String),
    /// Nothing more: the dialog closes.
    Close,
}

pub fn then(go: &str) -> Then {
    if let Some(identifier) = go.strip_prefix("issue:") {
        return Then::Issue(identifier.to_string());
    }
    if go == "assistant" || go.strip_prefix("chat:").is_some_and(|root| !root.is_empty()) {
        return Then::Chat(go.to_string());
    }
    Then::Close
}

/// The `open` the shell sends when it brings the dialog up.
pub fn open_payload(tab: Option<&str>) -> Value {
    json!({"tab": tab})
}

/// Closing it says Draft saved (`composerDismiss`): the page had content
/// and no send closed it.
pub fn saved_toast(doc: &Value, sent: bool) -> bool {
    !sent && doc["hasContent"].as_bool() == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_links_it_takes() {
        assert_eq!(link_tab("exponential://new"), Some(None));
        assert_eq!(link_tab("exponential://new-issue"), Some(Some("issue")));
        assert_eq!(link_tab("exponential://new-issue/"), Some(Some("issue")));
        assert_eq!(link_tab("exponential://issue/EXP-1"), None);
        assert_eq!(link_tab("exponential://new-issue/t1"), None, "a team's own new issue stays the app's (a Local desktop)");
        assert_eq!(link_tab("https://new"), None);
    }

    #[test]
    fn a_go_lands_where_the_send_went() {
        assert_eq!(then("issue:EXP-12"), Then::Issue("EXP-12".into()));
        assert_eq!(then("chat:r1"), Then::Chat("chat:r1".into()));
        assert_eq!(then("assistant"), Then::Chat("assistant".into()));
        assert_eq!(then("close"), Then::Close);
    }

    #[test]
    fn draft_saved_only_with_content_and_no_send() {
        assert!(saved_toast(&json!({"hasContent": true}), false));
        assert!(!saved_toast(&json!({"hasContent": true}), true));
        assert!(!saved_toast(&json!({"hasContent": false}), false));
        assert!(!saved_toast(&Value::Null, false));
    }
}
