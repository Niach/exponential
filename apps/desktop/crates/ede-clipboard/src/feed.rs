//! The popup: its state (search, space filter, selection, Clear all's
//! confirmation, the QR view), the keyboard, and [`feed`], its data model
//! (`$/clipboard` in `apps/ede/ui/clipboard.express`).

use serde_json::{json, Value};

use crate::history::{ClearReport, Entry, History, SpaceId};
use crate::qr::qr_payload;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Enter,
    /// Ctrl+C.
    Copy,
    Delete,
    Escape,
}

/// What the shell does after a key or a press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupCommand {
    None,
    /// Set the entry as the selection and paste it into the window that
    /// had the keyboard before the popup.
    Paste(u64),
    /// Set the entry as the selection only.
    Copy(u64),
    Close,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Popup {
    pub query: String,
    /// `None` = all spaces.
    pub scope: Option<SpaceId>,
    pub selected: Option<u64>,
    /// Clear all asked, not yet confirmed.
    pub confirming_clear: bool,
    /// The entry shown as QR.
    pub qr: Option<u64>,
    /// The last result, for the screen reader (`Copied`, `Deleted`…).
    pub announce: String,
    /// Whether a window took the keyboard before the popup (Enter pastes
    /// into it); otherwise Enter copies.
    pub paste_available: bool,
}

impl Popup {
    /// Keeps the selection on a shown entry: the same one, else the first.
    pub fn settle(&mut self, history: &History) {
        let ids = history.ordered_ids(self.scope.as_deref(), &self.query);
        if self.selected.is_none_or(|id| !ids.contains(&id)) {
            self.selected = ids.first().copied();
        }
        if self.qr.is_some_and(|id| history.get(id).is_none()) {
            self.qr = None;
        }
    }

    pub fn set_query(&mut self, history: &History, query: &str) {
        self.query = query.to_string();
        self.selected = None;
        self.settle(history);
    }

    pub fn set_scope(&mut self, history: &History, scope: Option<SpaceId>) {
        self.scope = scope;
        self.selected = None;
        self.settle(history);
    }

    pub fn key(&mut self, history: &mut History, key: Key) -> PopupCommand {
        if key == Key::Escape {
            if self.qr.take().is_some() || std::mem::take(&mut self.confirming_clear) {
                return PopupCommand::None;
            }
            return PopupCommand::Close;
        }
        if self.confirming_clear {
            return PopupCommand::None;
        }
        self.settle(history);
        let ids = history.ordered_ids(self.scope.as_deref(), &self.query);
        let Some(selected) = self.selected else { return PopupCommand::None };
        let at = ids.iter().position(|id| *id == selected).unwrap_or(0);
        match key {
            Key::Up => self.selected = Some(ids[at.saturating_sub(1)]),
            Key::Down => self.selected = Some(ids[(at + 1).min(ids.len() - 1)]),
            Key::Enter if self.paste_available => return self.result(PopupCommand::Paste(selected), "Pasted"),
            Key::Enter | Key::Copy => return self.result(PopupCommand::Copy(selected), "Copied"),
            Key::Delete => {
                self.delete(history, selected);
            }
            Key::Escape => unreachable!(),
        }
        PopupCommand::None
    }

    fn result(&mut self, command: PopupCommand, announce: &str) -> PopupCommand {
        self.announce = announce.into();
        command
    }

    /// Deletes one entry; the selection moves to the next one shown.
    pub fn delete(&mut self, history: &mut History, id: u64) -> bool {
        let ids = history.ordered_ids(self.scope.as_deref(), &self.query);
        let next = ids.iter().position(|i| *i == id).and_then(|at| ids.get(at + 1).or_else(|| at.checked_sub(1).and_then(|p| ids.get(p)))).copied();
        if history.delete(id).is_none() {
            return false;
        }
        if self.selected == Some(id) {
            self.selected = next;
        }
        self.announce = "Deleted".into();
        self.settle(history);
        true
    }

    pub fn toggle_pin(&mut self, history: &mut History, id: u64) -> bool {
        let Some(pinned) = history.get(id).map(|e| e.pinned) else { return false };
        history.set_pinned(id, !pinned);
        self.announce = if pinned { "Unpinned" } else { "Pinned" }.into();
        true
    }

    pub fn ask_clear(&mut self) {
        self.qr = None;
        self.confirming_clear = true;
    }

    /// Clear all, confirmed: the history is empty and the report names
    /// every space whose selection the shell resets.
    pub fn confirm_clear(&mut self, history: &mut History, open_spaces: &[SpaceId]) -> ClearReport {
        self.confirming_clear = false;
        let report = history.clear_all(open_spaces);
        self.selected = None;
        self.qr = None;
        self.announce = "Clipboard history cleared".into();
        report
    }

    pub fn show_qr(&mut self, history: &History, id: Option<u64>) {
        self.qr = id.filter(|id| history.get(*id).is_some());
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The confirmation's question, with the counts.
pub fn clear_question(report: &ClearReport) -> String {
    let spaces = report.spaces.len().max(1);
    let mut text = format!("Clear {} in {}", plural(report.entries, "entry", "entries"), plural(spaces, "space", "spaces"));
    if report.pinned > 0 {
        text.push_str(&format!(", including {} pinned", report.pinned));
    }
    text.push('?');
    text
}

/// A colour's swatch as a `data:` SVG for the catalogue's Image (a Box's
/// style cannot take a colour from data).
pub fn swatch_url(hex: &str) -> String {
    let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='16' height='16'><rect width='16' height='16' rx='4' fill='{hex}'/></svg>");
    let mut url = String::from("data:image/svg+xml,");
    for byte in svg.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' | b'/' | b'=' | b':' => url.push(byte as char),
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

/// `$/clipboard`. `spaces` = (id, name) of the spaces known now, the
/// person's own first; an entry of a space that has since closed shows
/// its id. `thumbnail` = the url of a picture's thumbnail the shell made
/// (by its digest), if any.
pub fn feed(history: &History, popup: &Popup, spaces: &[(SpaceId, String)], thumbnail: &dyn Fn(&str) -> Option<String>) -> Value {
    let label = |space: &str| spaces.iter().find(|(id, _)| id == space).map_or_else(|| space.to_string(), |(_, name)| name.clone());
    let row = |e: &Entry| {
        let preview = match &e.content {
            crate::Content::Color { hex } => swatch_url(hex),
            crate::Content::Image { digest, .. } => thumbnail(digest).unwrap_or_default(),
            _ => String::new(),
        };
        json!({
            "id": e.id.to_string(),
            "title": e.content.title(),
            "meta": format!("{}  ·  {}", label(&e.space), e.content.kind_label()),
            "icon": e.content.icon(),
            "kind": e.content.kind(),
            "space": e.space,
            "selected": popup.selected == Some(e.id),
            "pinned": e.pinned,
            "pinLabel": if e.pinned { "Unpin" } else { "Pin" },
            "preview": preview,
            "qr": qr_payload(&e.content).is_ok(),
        })
    };
    let (pinned, recent) = history.list(popup.scope.as_deref(), &popup.query);
    let empty = pinned.is_empty() && recent.is_empty();
    let qr = popup.qr.and_then(|id| history.get(id)).map(|e| match qr_payload(&e.content) {
        Ok(value) => json!({"open": true, "available": true, "value": value, "reason": "", "title": e.content.title()}),
        Err(why) => json!({"open": true, "available": false, "value": "", "reason": why.reason(), "title": e.content.title()}),
    });
    let mut scopes = vec![json!({"label": "All spaces", "value": "all"})];
    scopes.extend(spaces.iter().map(|(id, name)| json!({"label": name, "value": id})));
    let counts = history.clear_counts();
    json!({
        "query": popup.query,
        "scope": popup.scope.clone().unwrap_or_else(|| "all".into()),
        "scopeLabel": popup.scope.as_deref().map_or_else(|| "All spaces".to_string(), label),
        "scopes": scopes,
        "pinned": pinned.iter().map(|e| row(e)).collect::<Vec<_>>(),
        "recent": recent.iter().map(|e| row(e)).collect::<Vec<_>>(),
        "pinnedCount": pinned.len().to_string(),
        "recentCount": recent.len().to_string(),
        "showPinned": !pinned.is_empty(),
        "showRecent": !recent.is_empty(),
        "nothingCopied": history.is_empty(),
        "noMatches": empty && !history.is_empty(),
        "hint": if popup.paste_available { "Enter to paste    ·    Ctrl+C to copy" } else { "Enter to copy" },
        "canClear": !history.is_empty(),
        "confirm": {"open": popup.confirming_clear, "text": clear_question(&counts)},
        "qr": qr.unwrap_or_else(|| json!({"open": false, "available": false, "value": "", "reason": "", "title": ""})),
        "list": popup.qr.is_none() && !popup.confirming_clear,
        "announce": popup.announce,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{admit, Retention};
    use ede_protocol::{ClipboardItem, ClipboardSnapshot};

    fn copy(h: &mut History, text: &str, space: &str, at: u64) -> u64 {
        let snapshot = ClipboardSnapshot { serial: at, items: vec![ClipboardItem { mime: "text/plain".into(), data: text.as_bytes().to_vec() }], unread: Some(vec![]) };
        h.ingest(admit(&snapshot, 1 << 20).unwrap(), space, at)
    }

    fn spaces() -> Vec<(SpaceId, String)> {
        vec![("personal".into(), "Personal".into()), ("studio".into(), "Studio".into())]
    }

    #[test]
    fn keyboard() {
        let mut h = History::new(Retention::default());
        let a = copy(&mut h, "a", "personal", 1);
        let b = copy(&mut h, "b", "personal", 2);
        let c = copy(&mut h, "c", "studio", 3);
        let mut p = Popup::default();
        p.settle(&h);
        assert_eq!(p.selected, Some(c));
        assert_eq!(p.key(&mut h, Key::Up), PopupCommand::None);
        assert_eq!(p.selected, Some(c));
        p.key(&mut h, Key::Down);
        p.key(&mut h, Key::Down);
        p.key(&mut h, Key::Down);
        assert_eq!(p.selected, Some(a));
        assert_eq!(p.key(&mut h, Key::Enter), PopupCommand::Copy(a));
        p.paste_available = true;
        assert_eq!(p.key(&mut h, Key::Enter), PopupCommand::Paste(a));
        assert_eq!(p.key(&mut h, Key::Copy), PopupCommand::Copy(a));
        assert_eq!(p.announce, "Copied");
        p.key(&mut h, Key::Delete);
        assert_eq!((h.get(a), p.selected), (None, Some(b)));
        p.show_qr(&h, Some(b));
        assert_eq!(p.key(&mut h, Key::Escape), PopupCommand::None);
        assert_eq!(p.qr, None);
        assert_eq!(p.key(&mut h, Key::Escape), PopupCommand::Close);
    }

    #[test]
    fn search_moves_the_selection() {
        let mut h = History::new(Retention::default());
        let a = copy(&mut h, "Design review", "personal", 1);
        copy(&mut h, "Meeting", "studio", 2);
        let mut p = Popup::default();
        p.set_query(&h, "design");
        assert_eq!(p.selected, Some(a));
        let f = feed(&h, &p, &spaces(), &|_| None);
        assert_eq!(f["recent"].as_array().unwrap().len(), 1);
        p.set_query(&h, "nothing");
        let f = feed(&h, &p, &spaces(), &|_| None);
        assert_eq!((f["noMatches"].as_bool(), f["nothingCopied"].as_bool()), (Some(true), Some(false)));
    }

    #[test]
    fn clear_all_confirms_with_counts() {
        let mut h = History::new(Retention::default());
        let a = copy(&mut h, "a", "personal", 1);
        copy(&mut h, "b", "studio", 2);
        h.set_pinned(a, true);
        let mut p = Popup::default();
        p.ask_clear();
        let f = feed(&h, &p, &spaces(), &|_| None);
        assert_eq!(f["confirm"], json!({"open": true, "text": "Clear 2 entries in 2 spaces, including 1 pinned?"}));
        assert_eq!(f["list"], false);
        // Keys do nothing while it asks; Escape cancels.
        assert_eq!(p.key(&mut h, Key::Enter), PopupCommand::None);
        p.key(&mut h, Key::Escape);
        assert!(!p.confirming_clear && h.len() == 2);
        p.ask_clear();
        let report = p.confirm_clear(&mut h, &["personal".into(), "research".into()]);
        assert_eq!(report.spaces.len(), 3);
        let f = feed(&h, &p, &spaces(), &|_| None);
        assert_eq!((f["nothingCopied"].as_bool(), f["noMatches"].as_bool(), f["canClear"].as_bool()), (Some(true), Some(false), Some(false)));
    }

    #[test]
    fn feed_shape() {
        let mut h = History::new(Retention::default());
        let a = copy(&mut h, "#a9b5ff", "studio", 1);
        let b = copy(&mut h, "Design review", "personal", 2);
        h.set_pinned(b, true);
        let mut p = Popup::default();
        p.settle(&h);
        p.show_qr(&h, Some(a));
        let f = feed(&h, &p, &spaces(), &|_| None);
        assert_eq!(
            f["pinned"][0],
            json!({"id": b.to_string(), "title": "Design review", "meta": "Personal  ·  Text", "icon": "attachment-text", "kind": "text", "space": "personal", "selected": true, "pinned": true, "pinLabel": "Unpin", "preview": "", "qr": true})
        );
        assert_eq!(f["recent"][0]["meta"], "Studio  ·  Colour");
        assert_eq!(f["recent"][0]["preview"], swatch_url("#A9B5FF"));
        assert!(swatch_url("#A9B5FF").starts_with("data:image/svg+xml,%3Csvg") && swatch_url("#A9B5FF").contains("fill=%27%23A9B5FF%27"));
        assert_eq!(f["qr"], json!({"open": true, "available": true, "value": "#A9B5FF", "reason": "", "title": "#A9B5FF"}));
        assert_eq!((f["pinnedCount"].as_str(), f["scopeLabel"].as_str()), (Some("1"), Some("All spaces")));
        assert_eq!(f["scopes"][1], json!({"label": "Personal", "value": "personal"}));
    }
}
