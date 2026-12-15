//! #EDE-315: a copy KeePassXC (or any password manager) marks secret is
//! never stored, indexed, logged or offered as QR. The boundary is
//! `admit`: the history only takes what it lets through.

use ede_clipboard::{admit, feed, History, Popup, Refused, Retention};
use ede_protocol::{ClipboardItem, ClipboardSnapshot};

const SECRET: &str = "correct horse battery staple";

fn snapshot(items: &[(&str, &[u8])], unread: &[&str]) -> ClipboardSnapshot {
    ClipboardSnapshot {
        serial: 7,
        items: items.iter().map(|(mime, data)| ClipboardItem { mime: mime.to_string(), data: data.to_vec() }).collect(),
        unread: Some(unread.iter().map(|m| m.to_string()).collect()),
    }
}

/// What KeePassXC offers on Copy password: the text types and the hint.
fn keepassxc() -> ClipboardSnapshot {
    snapshot(&[("text/plain;charset=utf-8", SECRET.as_bytes()), ("text/plain", SECRET.as_bytes()), ("UTF8_STRING", SECRET.as_bytes()), ("x-kde-passwordManagerHint", b"secret")], &[])
}

#[test]
fn a_keepassxc_copy_never_reaches_the_history() {
    let mut history = History::new(Retention::default());
    let mut popup = Popup::default();
    let spaces = vec![("personal".to_string(), "Personal".to_string())];
    for secret in [
        keepassxc(),
        // The hint alone among unread types (too large to read) still counts.
        snapshot(&[("text/plain", SECRET.as_bytes())], &["x-kde-passwordManagerHint"]),
        // Other spellings and the nspasteboard markers.
        snapshot(&[("UTF8_STRING", SECRET.as_bytes()), ("application/x-kde-passwordmanagerhint", b"secret")], &[]),
        snapshot(&[("text/plain", SECRET.as_bytes()), ("org.nspasteboard.ConcealedType", b"")], &[]),
        snapshot(&[("text/plain", SECRET.as_bytes()), ("org.nspasteboard.TransientType", b"")], &[]),
        // A secret that is a picture or a file list.
        snapshot(&[("image/png", b"\x89PNG secret"), ("x-kde-passwordManagerHint", b"secret")], &[]),
        snapshot(&[("text/uri-list", b"file:///home/d/secret.kdbx"), ("x-kde-passwordManagerHint", b"secret")], &[]),
    ] {
        let refused = admit(&secret, 1 << 20).unwrap_err();
        assert_eq!(refused, Refused::Secret);
        // Logged: the refusal names no content.
        assert!(!format!("{refused:?}").contains("horse"));
    }
    // Something ordinary is kept, so the history is live.
    let ordinary = admit(&snapshot(&[("text/plain", b"Design review")], &[]), 1 << 20).unwrap();
    history.ingest(ordinary, "personal", 1);

    // Stored: nothing of it in the history or its file.
    assert_eq!(history.len(), 1);
    let stored = serde_json::to_string(&history).unwrap();
    assert!(!stored.contains("horse") && !stored.contains("secret.kdbx"));
    // Indexed: search finds nothing.
    assert!(history.ordered_ids(None, "horse").is_empty());
    // Shown or offered as QR: the popup's data has none of it.
    popup.settle(&history);
    popup.show_qr(&history, popup.selected);
    let data = feed(&history, &popup, &spaces, &|_| None).to_string();
    assert!(!data.contains("horse") && !data.contains("kdbx"));
}

#[test]
fn ordinary_copies_pass() {
    assert!(admit(&snapshot(&[("text/plain", b"hello"), ("TARGETS", b"")], &[]), 1 << 20).is_ok());
    assert_eq!(admit(&snapshot(&[("text/plain", b"   \n")], &[]), 1 << 20).unwrap_err(), Refused::Empty);
    assert_eq!(admit(&snapshot(&[("text/plain", b"too long")], &[]), 4).unwrap_err(), Refused::TooLarge);
    assert_eq!(admit(&snapshot(&[("TARGETS", b"")], &[]), 1 << 20).unwrap_err(), Refused::Unsupported);
}
