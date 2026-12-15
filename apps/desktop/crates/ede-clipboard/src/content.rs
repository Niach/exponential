//! What one copy holds, read from the compositor's items: text, a picture,
//! files or a colour, each shown as such.

use ede_protocol::{ClipboardItem, CLIPBOARD_TEXT_MIMES};
use serde::{Deserialize, Serialize};

/// A copy's content. Its `Debug` never prints the content itself.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Content {
    Text { text: String },
    /// The bytes stay with the shell, stored under `digest`; the history
    /// keeps what it draws.
    Image { mime: String, width: Option<u32>, height: Option<u32>, bytes: usize, digest: String },
    /// `file://` URIs, in the order copied.
    Files { uris: Vec<String> },
    /// `#RRGGBB`, upper case.
    Color { hex: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Text,
    Image,
    Files,
    Color,
}

impl std::fmt::Debug for Content {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Content::Text { text } => write!(f, "Text({} bytes)", text.len()),
            Content::Image { mime, bytes, .. } => write!(f, "Image({mime:?}, {bytes} bytes)"),
            Content::Files { uris } => write!(f, "Files({})", uris.len()),
            Content::Color { .. } => write!(f, "Color"),
        }
    }
}

/// The file-list types: the standard one and GNOME's (`copy`/`cut`, then
/// the URIs), which Nemo and Nautilus offer.
const URI_LIST: &str = "text/uri-list";
const GNOME_FILES: &str = "x-special/gnome-copied-files";
/// GTK's colour type: four little-endian u16 (red, green, blue, alpha).
const X_COLOR: &str = "application/x-color";

impl Content {
    /// The content of a selection's items, best first: files (a file
    /// manager offers their names as text too), a picture, a colour, text.
    /// A text that is just a hex colour is a colour.
    pub(crate) fn from_items(items: &[ClipboardItem]) -> Option<Content> {
        let find = |mime: &str| items.iter().find(|item| item.mime.eq_ignore_ascii_case(mime));
        if let Some(uris) = find(URI_LIST).and_then(|item| uri_list(&item.data, false)).or_else(|| find(GNOME_FILES).and_then(|item| uri_list(&item.data, true))) {
            return Some(Content::Files { uris });
        }
        if let Some(item) = items.iter().find(|item| item.mime.starts_with("image/") && !item.data.is_empty()) {
            let (width, height) = png_size(&item.data).map_or((None, None), |(w, h)| (Some(w), Some(h)));
            return Some(Content::Image { mime: item.mime.clone(), width, height, bytes: item.data.len(), digest: digest(&item.data) });
        }
        if let Some(hex) = find(X_COLOR).and_then(|item| x_color(&item.data)) {
            return Some(Content::Color { hex });
        }
        let text = CLIPBOARD_TEXT_MIMES.iter().find_map(|mime| find(mime)).and_then(|item| String::from_utf8(item.data.clone()).ok())?;
        Some(match hex_color(&text) {
            Some(hex) => Content::Color { hex },
            None => Content::Text { text },
        })
    }

    pub fn kind(&self) -> Kind {
        match self {
            Content::Text { .. } => Kind::Text,
            Content::Image { .. } => Kind::Image,
            Content::Files { .. } => Kind::Files,
            Content::Color { .. } => Kind::Color,
        }
    }

    /// The row's title: a text's first non-blank line, the first file's
    /// name, the colour, the picture's type.
    pub fn title(&self) -> String {
        match self {
            Content::Text { text } => excerpt(text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(""), 80),
            Content::Image { mime, .. } => format!("{} image", mime.trim_start_matches("image/").to_uppercase()),
            Content::Files { uris } => {
                let first = file_name(&uris[0]);
                match uris.len() {
                    1 => first,
                    n => format!("{first} and {} more", n - 1),
                }
            }
            Content::Color { hex } => hex.clone(),
        }
    }

    /// The row's kind label: `Text`, `1600 × 1000` for a picture, `File` or
    /// `3 files`, `Colour`.
    pub fn kind_label(&self) -> String {
        match self {
            Content::Text { .. } => "Text".into(),
            Content::Image { width: Some(w), height: Some(h), .. } => format!("{w} × {h}"),
            Content::Image { .. } => "Image".into(),
            Content::Files { uris } if uris.len() == 1 => "File".into(),
            Content::Files { uris } => format!("{} files", uris.len()),
            Content::Color { .. } => "Colour".into(),
        }
    }

    /// The concept icon a row shows (packages/icons).
    pub fn icon(&self) -> &'static str {
        match self {
            Content::Text { .. } => "attachment-text",
            Content::Image { .. } => "attachment-image",
            Content::Files { .. } => "attachment-file",
            Content::Color { .. } => "droplet",
        }
    }

    /// Whether `needle` (lower case) is in what a person sees of it.
    pub(crate) fn matches(&self, needle: &str) -> bool {
        let hit = |s: &str| s.to_lowercase().contains(needle);
        match self {
            Content::Text { text } => hit(text),
            Content::Files { uris } => uris.iter().any(|u| hit(&file_name(u)) || hit(u)),
            Content::Image { .. } | Content::Color { .. } => hit(&self.title()) || hit(&self.kind_label()),
        }
    }
}

fn excerpt(line: &str, max: usize) -> String {
    match line.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line.to_string(),
    }
}

/// A URI's last path segment, percent-decoded.
pub(crate) fn file_name(uri: &str) -> String {
    let path = uri.strip_prefix("file://").unwrap_or(uri);
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or(path);
    percent_decode(name)
}

/// A `file://` URI's local path, percent-decoded.
pub(crate) fn file_path(uri: &str) -> String {
    let path = uri.strip_prefix("file://").map(|rest| rest.find('/').map_or(rest, |at| &rest[at..])).unwrap_or(uri);
    percent_decode(path)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn uri_list(data: &[u8], gnome: bool) -> Option<Vec<String>> {
    let text = std::str::from_utf8(data).ok()?;
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    if gnome {
        lines.next().filter(|first| *first == "copy" || *first == "cut")?;
    }
    let uris: Vec<String> = lines.filter(|l| l.contains(':')).map(str::to_string).collect();
    (!uris.is_empty()).then_some(uris)
}

fn x_color(data: &[u8]) -> Option<String> {
    if data.len() < 6 {
        return None;
    }
    let channel = |i: usize| (u16::from_le_bytes([data[i], data[i + 1]]) >> 8) as u8;
    Some(format!("#{:02X}{:02X}{:02X}", channel(0), channel(2), channel(4)))
}

/// `#RGB` or `#RRGGBB`, `#` included (a bare `cafe12` stays text), as
/// `#RRGGBB`.
pub(crate) fn hex_color(text: &str) -> Option<String> {
    let digits = text.trim().strip_prefix('#')?;
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        6 => Some(format!("#{}", digits.to_uppercase())),
        3 => Some(format!("#{}", digits.chars().flat_map(|c| [c, c]).collect::<String>().to_uppercase())),
        _ => None,
    }
}

/// A PNG's size from its IHDR chunk.
fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 24 || &data[..8] != b"\x89PNG\r\n\x1a\n" || &data[12..16] != b"IHDR" {
        return None;
    }
    let be = |at: usize| u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    Some((be(16), be(20)))
}

/// FNV-1a, 64 bits, as hex: a stable key for a picture's bytes (not a
/// security boundary; equal pictures collapse into one entry).
fn digest(data: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in data {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(mime: &str, data: &[u8]) -> ClipboardItem {
        ClipboardItem { mime: mime.into(), data: data.to_vec() }
    }

    #[test]
    fn kinds() {
        let text = Content::from_items(&[item("UTF8_STRING", b"Meeting at 14:30\nroom 2")]).unwrap();
        assert_eq!((text.title(), text.kind_label(), text.icon()), ("Meeting at 14:30".into(), "Text".into(), "attachment-text"));
        let files = Content::from_items(&[item("text/plain", b"/home/d/Notes.md"), item("x-special/gnome-copied-files", b"copy\nfile:///home/d/Notes%20old.md\nfile:///home/d/b.txt")]).unwrap();
        assert_eq!((files.title(), files.kind_label()), ("Notes old.md and 1 more".into(), "2 files".into()));
        let color = Content::from_items(&[item("text/plain;charset=utf-8", b" #a9b5ff ")]).unwrap();
        assert_eq!((color.title(), color.kind_label()), ("#A9B5FF".into(), "Colour".into()));
        let gtk = Content::from_items(&[item("application/x-color", &[0xff, 0xa9, 0xff, 0xb5, 0xff, 0xff, 0xff, 0xff])]).unwrap();
        assert_eq!(gtk, Content::Color { hex: "#A9B5FF".into() });
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend_from_slice(&1600u32.to_be_bytes());
        png.extend_from_slice(&1000u32.to_be_bytes());
        let image = Content::from_items(&[item("image/png", &png), item("text/plain", b"ignored")]).unwrap();
        assert_eq!((image.kind(), image.kind_label()), (Kind::Image, "1600 × 1000".into()));
        assert!(Content::from_items(&[item("TARGETS", b"x")]).is_none());
        assert_eq!(file_path("file:///home/d/Notes%20old.md"), "/home/d/Notes old.md");
    }

    #[test]
    fn debug_never_prints_content() {
        let text = Content::Text { text: "hunter2".into() };
        assert!(!format!("{text:?}").contains("hunter2"));
        assert!(!format!("{:?}", Content::Color { hex: "#123456".into() }).contains("123456"));
    }

    #[test]
    fn long_titles_are_cut() {
        let text = Content::Text { text: "é".repeat(100) };
        assert_eq!(text.title().chars().count(), 81);
    }
}
