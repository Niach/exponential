//! The filter in front of the history: [`admit`] looks at the TYPES a
//! selection offers first and refuses a secret before any data is read.

use ede_protocol::ClipboardSnapshot;
/// The hints and their match live in ede-protocol (#EDE-315 phase 2): the
/// compositor refuses the same set before it reads a byte.
pub use ede_protocol::{is_secret, SECRET_HINTS};

use crate::content::Content;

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
