//! #EDE-363: THE link router. Every `exponential://` link the shell
//! handles and every page a start menu row opens lands here (`main.rs`'s
//! `link_open`), and goes to the shell's own window for it where one is
//! ported (an issue, a board, the Assistant or a chat, the New composer,
//! a Settings page), else to the Exponential app (a link: today's
//! hand-off; a page key: the holder's own page window).
//!
//! Not ported yet (each still the app's; listed on #EDE-298 with its
//! target): `exponential://session/<id>` (the link's id may be a child's:
//! the shell's chat window takes a root), `team/`, `local/`, `invite/`,
//! `login`, `new-issue/<team>`; the page keys `draft:`, `drafts`,
//! `device:`, `device-settings:`, `repository:`, `app:`, `ci:`, `ci-page`,
//! `home`, `files`, `source-control`, `session:`, `agent:` (#EDE-362:
//! `chats` and `needs-you` are the shell's page windows, `pages`).

/// Where a link or page goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// The New composer on a tab (`None` = its default).
    Composer(Option<&'static str>),
    /// The issue window (an identifier, or the issue's row id).
    Issue(String),
    /// The board window (its id).
    Board(String),
    /// The shell's chat window on a holder page (`assistant`, `chat:<root>`).
    Chat(String),
    /// A page of System Settings.
    Settings(String),
    /// The holder's own page window (a key not ported yet).
    Holder(String),
    /// The Exponential app's deep link (a link not ported yet).
    App(String),
}

/// The issue page's key.
pub fn issue_key(id: &str) -> String {
    format!("issue:{id}")
}

/// The board page's key.
pub fn board_key(id: &str) -> String {
    format!("board:{id}")
}

/// An `exponential://` link (anything else: the app's, unchanged).
pub fn route_link(url: &str) -> Route {
    if let Some(tab) = crate::composer::link_tab(url) {
        return Route::Composer(tab);
    }
    let Some(rest) = url.strip_prefix("exponential://") else { return Route::App(url.to_string()) };
    // A link that carries more than the page (`?comment=c1`, `#…`) asks for
    // a place the shell's window does not take yet: the app's, whole.
    if rest.contains(['?', '#']) {
        return Route::App(url.to_string());
    }
    let path = rest.trim_end_matches('/');
    let mut parts = path.splitn(2, '/');
    match (parts.next(), parts.next()) {
        (Some("issue"), Some(id)) if valid_id(id) => Route::Issue(canonical_issue(&decode(id))),
        (Some("board"), Some(id)) if valid_id(id) => Route::Board(decode(id)),
        _ => Route::App(url.to_string()),
    }
}

/// A page key (the start menu's tree, a holder page's `go`).
pub fn route_page(key: &str) -> Route {
    if key == crate::assistant_chat::ASSISTANT_PAGE || key.strip_prefix("chat:").is_some_and(valid_id) {
        return Route::Chat(key.to_string());
    }
    if let Some(page) = key.strip_prefix("settings:").filter(|page| !page.is_empty()) {
        return Route::Settings(page.to_string());
    }
    match key.split_once(':') {
        Some(("issue", id)) if valid_id(id) => Route::Issue(canonical_issue(id)),
        Some(("board", id)) if valid_id(id) => Route::Board(id.to_string()),
        _ => Route::Holder(key.to_string()),
    }
}

/// What the shell's socket was sent: an ARC app from before the ARC had its
/// own Settings page asks for the one that listed it (#EXP-2939).
pub fn from_socket(link: &str) -> &str {
    match link {
        "settings:coding-clis" => "settings:arc",
        _ => link,
    }
}

/// An identifier as the tracker spells it (`app-5` → `APP-5`), so a link in
/// any case finds the issue's one window; any other id (a row id) as it came.
fn canonical_issue(id: &str) -> String {
    match id.split_once('-') {
        Some((team, number)) if !team.is_empty() && team.chars().all(|c| c.is_ascii_alphanumeric()) && !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) => id.to_ascii_uppercase(),
        _ => id.to_string(),
    }
}

/// An id a key can carry: one path segment, no control characters.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && !id.contains('/') && !id.chars().any(char::is_control)
}

/// `%XX` escapes decoded (an identifier never needs them; a pasted link may
/// carry them anyway). A bad escape keeps the text as it came.
fn decode(id: &str) -> String {
    let bytes = id.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok().filter(|s| valid_id(s)).unwrap_or_else(|| id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_go_to_the_shells_windows_where_ported() {
        assert_eq!(route_link("exponential://issue/EXP-12"), Route::Issue("EXP-12".into()));
        assert_eq!(route_link("exponential://issue/EXP-12/"), Route::Issue("EXP-12".into()));
        assert_eq!(route_link("exponential://issue/EXP%2D12"), Route::Issue("EXP-12".into()));
        assert_eq!(route_link("exponential://board/b1"), Route::Board("b1".into()));
        assert_eq!(route_link("exponential://new"), Route::Composer(None));
        assert_eq!(route_link("exponential://new-issue"), Route::Composer(Some("issue")));
    }

    #[test]
    fn the_rest_stays_the_apps() {
        for link in ["exponential://issue/EXP-12?comment=c1", "exponential://board/b1#x", "exponential://session/s1?card=c", "exponential://team/t1", "exponential://local/d1", "exponential://login", "exponential://new-issue/t1", "exponential://issue/", "exponential://issue/a/b", "https://exponential.at/x"] {
            assert_eq!(route_link(link), Route::App(link.into()), "{link}");
        }
    }

    #[test]
    fn pages_go_to_the_shells_windows_where_ported() {
        assert_eq!(route_page("board:b1"), Route::Board("b1".into()));
        assert_eq!(route_page("issue:i1"), Route::Issue("i1".into()));
        assert_eq!(route_page("assistant"), Route::Chat("assistant".into()));
        assert_eq!(route_page("chat:r1"), Route::Chat("chat:r1".into()));
        assert_eq!(route_page("settings:agents"), Route::Settings("agents".into()));
        assert_eq!(route_page(from_socket("settings:coding-clis")), Route::Settings("arc".into()));
        assert_eq!(from_socket("exponential://issue/EXP-1"), "exponential://issue/EXP-1");
        for key in ["home", "drafts", "draft:d1", "device:", "ci:r1", "repository:x", "board:", "chat:"] {
            assert_eq!(route_page(key), Route::Holder(key.into()), "{key}");
        }
    }

    /// The hand run opened a second APP-5 window for `exponential://issue/app-5`.
    #[test]
    fn an_identifier_in_any_case_is_one_page() {
        assert_eq!(route_link("exponential://issue/app-5"), Route::Issue("APP-5".into()));
        assert_eq!(route_page("issue:exp-12"), Route::Issue("EXP-12".into()));
        let id = "0b6c2a4e-6d1f-4c35-9a77-3f1e2d4c5b6a";
        assert_eq!(route_page(&format!("issue:{id}")), Route::Issue(id.into()), "a row id stays as it came");
    }

    #[test]
    fn a_bad_escape_keeps_the_text() {
        assert_eq!(decode("A%2"), "A%2");
        assert_eq!(decode("A%zz"), "A%zz");
        assert_eq!(decode("%2F"), "%2F", "a decoded slash is no id");
    }
}
