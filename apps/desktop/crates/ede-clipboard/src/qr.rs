//! "Show as QR" (the `clipboard-qr` spice's use: a phone scans it): the
//! payload is exactly what is shown under the code, drawn locally by the
//! catalogue's QrCode. Nothing is uploaded to make a link.

use crate::content::{file_path, Content};

/// The most bytes a QR code holds at the level the popup draws (`M`,
/// version 40, byte mode).
pub const QR_MAX_BYTES: usize = 2331;

/// Why an entry has no QR code; [`QrUnavailable::reason`] is the text the
/// popup shows instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QrUnavailable {
    /// A picture: it would have to be uploaded to become a link.
    Image,
    TooLarge { bytes: usize },
}

impl QrUnavailable {
    pub fn reason(&self) -> String {
        match self {
            QrUnavailable::Image => "Images can't be shown as a QR code".into(),
            QrUnavailable::TooLarge { bytes } => format!("Too long for a QR code: {} of {} bytes", group(*bytes), group(QR_MAX_BYTES)),
        }
    }
}

/// The QR payload of a content: a text as is, a colour's hex, files' local
/// paths one per line. A secret never gets here: it is never an entry.
pub fn qr_payload(content: &Content) -> Result<String, QrUnavailable> {
    let payload = match content {
        Content::Text { text } => text.clone(),
        Content::Color { hex } => hex.clone(),
        Content::Files { uris } => uris.iter().map(|u| file_path(u)).collect::<Vec<_>>().join("\n"),
        Content::Image { .. } => return Err(QrUnavailable::Image),
    };
    if payload.len() > QR_MAX_BYTES {
        return Err(QrUnavailable::TooLarge { bytes: payload.len() });
    }
    Ok(payload)
}

/// `3120` → `3,120`.
fn group(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payloads() {
        assert_eq!(qr_payload(&Content::Text { text: "wifi pass?".into() }), Ok("wifi pass?".into()));
        assert_eq!(qr_payload(&Content::Color { hex: "#A9B5FF".into() }), Ok("#A9B5FF".into()));
        assert_eq!(qr_payload(&Content::Files { uris: vec!["file:///a/b%20c.txt".into(), "file://host/d".into()] }), Ok("/a/b c.txt\n/d".into()));
        let image = Content::Image { mime: "image/png".into(), width: None, height: None, bytes: 10, digest: "0".into() };
        assert_eq!(qr_payload(&image), Err(QrUnavailable::Image));
    }

    #[test]
    fn the_limit_is_in_bytes() {
        assert!(qr_payload(&Content::Text { text: "a".repeat(QR_MAX_BYTES) }).is_ok());
        let long = Content::Text { text: "ä".repeat(1560) };
        let err = qr_payload(&long).unwrap_err();
        assert_eq!(err, QrUnavailable::TooLarge { bytes: 3120 });
        assert_eq!(err.reason(), "Too long for a QR code: 3,120 of 2,331 bytes");
    }
}
