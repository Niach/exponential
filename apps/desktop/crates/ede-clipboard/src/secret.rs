//! The filter in front of the history: [`admit`] looks at the TYPES a
//! selection offers first and refuses a secret before any data is read.

use ede_protocol::{ClipboardSnapshot, CLIPBOARD_SECRET_HINT};

use crate::content::Content;

/// The hints a password manager (or the compositor, for a copy made in a
/// protected window) puts beside a secret. Matched without case and with
/// or without an `application/` prefix: KeePassXC and KDE's Klipper use
/// `x-kde-passwordManagerHint`; the nspasteboard.org markers are the
/// convention password managers follow elsewhere (concealed = a secret,
/// transient = never to be recorded).
pub const SECRET_HINTS: [&str; 3] = [CLIPBOARD_SECRET_HINT, "org.nspasteboard.ConcealedType", "org.nspasteboard.TransientType"];

/// Whether a selection that offers `mimes` is a secret. A hint counts
/// whatever its value: `x-kde-passwordManagerHint: secret` is the only
/// value in use, and a hint with another one is still not a copy to keep.
pub fn is_secret<'a>(mimes: impl IntoIterator<Item = &'a str>) -> bool {
    mimes.into_iter().any(|mime| {
        let mime = mime.trim();
        let bare = mime.strip_prefix("application/").unwrap_or(mime);
        SECRET_HINTS.iter().any(|hint| bare.eq_ignore_ascii_case(hint))
    })
}

/// Why a selection was not taken. Never carries the content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// A password manager's hint: never stored, indexed, logged or shown.
    Secret,
    /// Nothing the history shows (no text, picture, file list or colour).
    Unsupported,
    /// Only whitespace.
    Empty,
    /// Larger than [`crate::history::Retention::max_text_bytes`].
    TooLarge,
}

/// A selection [`admit`] let through. Only [`admit`] makes one, so the
/// history cannot be handed a secret by mistake.
#[derive(Debug, Clone, PartialEq)]
pub struct Admitted {
    pub(crate) content: Content,
}

impl Admitted {
    pub fn content(&self) -> &Content {
        &self.content
    }
}

/// The one way in. `unread` types (too large to read) count for the hint
/// too: a secret whose hint was not read is still a secret.
pub fn admit(snapshot: &ClipboardSnapshot, max_text_bytes: usize) -> Result<Admitted, Refused> {
    let offered = snapshot.items.iter().map(|item| item.mime.as_str()).chain(snapshot.unread.iter().flatten().map(String::as_str));
    if is_secret(offered) {
        return Err(Refused::Secret);
    }
    let content = Content::from_items(&snapshot.items).ok_or(Refused::Unsupported)?;
    if let Content::Text { text } = &content {
        if text.trim().is_empty() {
            return Err(Refused::Empty);
        }
        if text.len() > max_text_bytes {
            return Err(Refused::TooLarge);
        }
    }
    Ok(Admitted { content })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_match_without_case_or_prefix() {
        assert!(is_secret(["text/plain", "x-kde-passwordManagerHint"]));
        assert!(is_secret(["application/x-kde-passwordmanagerhint"]));
        assert!(is_secret(["text/plain", "org.nspasteboard.ConcealedType"]));
        assert!(is_secret(["org.nspasteboard.TransientType"]));
        assert!(!is_secret(["text/plain", "UTF8_STRING", "TARGETS"]));
        assert!(!is_secret(["x-kde-passwordManagerHintNot"]));
    }
}
