//! #EDE-315: eDE's own clipboard manager (Diodon's replacement), the shell's
//! half. ede-clipboard decides what is kept and drawn; this module keeps the
//! history on disk, follows every desk's selection (the person's and each
//! agent space's, #EDE-126) and puts an entry back on the clipboard.
//!
//! The compositor tells the shell `clipboard.changed` {space?, serial}; the
//! follower thread then asks `clipboard_history` for that desk, which the
//! compositor answers from the offered types alone when they carry a
//! password manager's hint: a secret's bytes never leave its source.
//! [`ede_clipboard::admit`] refuses it again before the history sees it.
//!
//! On disk (`$XDG_DATA_HOME/exponential-desktop`, 0600 files in a 0700
//! directory): `clipboard.json` (the history) and `clipboard/<digest>` (a
//! picture's bytes, deleted with its last entry and by Clear all).

use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    sync::mpsc,
};

use ede_clipboard::{admit, Content, History, Popup, Refused, Retention};
use ede_protocol::{ClipboardChanged, ClipboardItem, ClipboardSnapshot, SpaceId};
use image::ImageEncoder as _;
use serde_json::Value;

/// The popup document.
pub const POPUP: &str = "applet-clipboard";
/// The person's own desk in the history (an agent space keeps its id).
pub const PERSON: &str = "desk";
/// What the person's desk is called on its entries and in the filter.
pub const PERSON_NAME: &str = "This desktop";
/// A thumbnail's box (logical px × 2 for a crisp row).
const THUMB: (u32, u32) = (56, 40);

/// A desk's selection, read: whose, and what the compositor answered.
pub struct Read {
    pub space: String,
    pub snapshot: ClipboardSnapshot,
}

/// The history, the popup's state and where the paste goes.
pub struct Manager {
    pub history: History,
    pub popup: Popup,
    /// The window that had the keyboard when the popup opened: Enter
    /// pastes into it.
    pub target: Option<ede_protocol::WindowId>,
    /// The person desk's serial of our own last set: its echo is not a copy.
    pub own_serial: Option<u64>,
    /// Where the history lives; `None` = nowhere private (#EDE-375): no
    /// clipboard history rather than a shared path.
    dir: Option<PathBuf>,
    thumbs: HashMap<String, String>,
}

/// `EDE_SHELL_DEMO` (the goldens): nothing of the person's is read or written.
pub fn demo() -> bool {
    std::env::var_os("EDE_SHELL_DEMO").is_some_and(|v| !v.is_empty() && v != "0")
}

/// `$XDG_DATA_HOME/exponential-desktop`; the goldens' own beside their
/// runtime directory, none without one (#EDE-375: never a shared
/// `/tmp` path).
pub fn data_dir() -> Option<PathBuf> {
    if demo() {
        return std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()).map(|d| PathBuf::from(d).join("exponential-desktop-demo"));
    }
    Some(
        std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local").join("share"))
            .join("exponential-desktop"),
    )
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Writes `bytes` to `path` readable by its owner only (0600).
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = path.with_extension("tmp");
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(&tmp, path)
}

fn private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

impl Manager {
    /// The history as the last session left it, pruned.
    pub fn open(dir: Option<PathBuf>, retention: Retention) -> Manager {
        let mut history = dir.as_ref().and_then(|dir| std::fs::read_to_string(dir.join("clipboard.json")).ok()).and_then(|t| serde_json::from_str::<History>(&t).ok()).unwrap_or_else(|| History::new(retention));
        history.set_retention(retention, now_ms());
        let mut manager = Manager { history, popup: Popup::default(), target: None, own_serial: None, dir, thumbs: HashMap::new() };
        manager.sweep_pictures();
        manager
    }

    fn pictures(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join("clipboard"))
    }

    /// Writes the history (0600).
    pub fn save(&self) {
        let Some(dir) = self.dir.as_ref() else { return };
        if let Err(e) = private_dir(dir).and_then(|_| write_private(&dir.join("clipboard.json"), serde_json::to_string(&self.history).unwrap_or_default().as_bytes())) {
            tracing::warn!("clipboard history: {e}");
        }
    }

    /// A desk's selection arrived: kept unless [`admit`] refuses it. `true`
    /// when the history changed. Never logs what was copied.
    pub fn ingest(&mut self, read: Read) -> bool {
        if read.space == PERSON && self.own_serial == Some(read.snapshot.serial) {
            return false;
        }
        let Some(pictures) = self.pictures() else {
            tracing::debug!("no private folder: the clipboard keeps no history");
            return false;
        };
        let admitted = match admit(&read.snapshot, self.history.retention().max_text_bytes) {
            Ok(admitted) => admitted,
            Err(Refused::Secret) => {
                tracing::info!(space = %read.space, "a copy marked secret was not kept");
                return false;
            }
            Err(why) => {
                tracing::debug!(space = %read.space, ?why, "a copy not kept");
                return false;
            }
        };
        if let Content::Image { digest, .. } = admitted.content() {
            let Some(item) = read.snapshot.items.iter().find(|i| i.mime.starts_with("image/") && !i.data.is_empty()) else { return false };
            let path = pictures.join(digest);
            if !path.exists() {
                if let Err(e) = private_dir(&pictures).and_then(|_| write_private(&path, &item.data)) {
                    tracing::warn!("clipboard picture: {e}");
                    return false;
                }
            }
        }
        self.history.ingest(admitted, &read.space, now_ms());
        self.popup.settle(&self.history);
        self.sweep_pictures();
        self.save();
        true
    }

    /// Deletes the pictures no entry names any more.
    pub fn sweep_pictures(&mut self) {
        let wanted: Vec<String> = self.digests();
        self.thumbs.retain(|d, _| wanted.contains(d));
        let Some(Ok(dir)) = self.pictures().map(std::fs::read_dir) else { return };
        for file in dir.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if !wanted.contains(&name) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }

    fn digests(&self) -> Vec<String> {
        let (pinned, recent) = self.history.list(None, "");
        pinned
            .into_iter()
            .chain(recent)
            .filter_map(|e| match &e.content {
                Content::Image { digest, .. } => Some(digest.clone()),
                _ => None,
            })
            .collect()
    }

    /// A picture's thumbnail as a `data:` PNG, made once.
    fn thumbnail(&mut self, digest: &str) -> Option<String> {
        if let Some(url) = self.thumbs.get(digest) {
            return Some(url.clone());
        }
        let bytes = std::fs::read(self.pictures()?.join(digest)).ok()?;
        let picture = image::load_from_memory(&bytes).ok()?;
        let small = picture.thumbnail(THUMB.0, THUMB.1).to_rgba8();
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png).write_image(small.as_raw(), small.width(), small.height(), image::ExtendedColorType::Rgba8).ok()?;
        use base64::Engine as _;
        let url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(&png));
        self.thumbs.insert(digest.to_string(), url.clone());
        Some(url)
    }

    /// `$/clipboard`; `spaces` = the agent spaces open now (id, name).
    pub fn feed(&mut self, spaces: &[(String, String)]) -> Value {
        let mut named = vec![(PERSON.to_string(), PERSON_NAME.to_string())];
        named.extend(spaces.iter().cloned());
        for digest in self.digests() {
            self.thumbnail(&digest);
        }
        let thumbs = self.thumbs.clone();
        ede_clipboard::feed(&self.history, &self.popup, &named, &|d| thumbs.get(d).cloned())
    }

    /// What goes back on the clipboard for entry `id`.
    pub fn items(&self, id: u64) -> Option<Vec<ClipboardItem>> {
        let entry = self.history.get(id)?;
        let text = |t: &str| ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "STRING", "TEXT"].iter().map(|m| ClipboardItem { mime: m.to_string(), data: t.as_bytes().to_vec() }).collect::<Vec<_>>();
        Some(match &entry.content {
            Content::Text { text: t } => text(t),
            Content::Color { hex } => text(hex),
            Content::Image { mime, digest, .. } => vec![ClipboardItem { mime: mime.clone(), data: std::fs::read(self.pictures()?.join(digest)).ok()? }],
            Content::Files { uris } => {
                let paths: Vec<String> = uris.iter().map(|u| u.strip_prefix("file://").unwrap_or(u).to_string()).collect();
                let mut items = vec![
                    ClipboardItem { mime: "text/uri-list".into(), data: format!("{}\r\n", uris.join("\r\n")).into_bytes() },
                    ClipboardItem { mime: "x-special/gnome-copied-files".into(), data: format!("copy\n{}", uris.join("\n")).into_bytes() },
                ];
                items.extend(text(&paths.join("\n")));
                items
            }
        })
    }
}

/// `EDE_SHELL_DEMO_CLIPBOARD=1` (the golden): sample copies from the
/// person's desk and an agent space, a colour and a file among them.
pub fn demo_seed(manager: &mut Manager, space: &str) {
    let text = |t: &str| vec![ClipboardItem { mime: "text/plain;charset=utf-8".into(), data: t.as_bytes().to_vec() }];
    let samples: [(&str, Vec<ClipboardItem>); 6] = [
        (PERSON, text("https://exponential.at/sdk/genui")),
        (space, text("cargo test -p ede-clipboard --test secret_boundary")),
        (PERSON, vec![ClipboardItem { mime: "text/uri-list".into(), data: b"file:///home/danny/Documents/release-notes.md\r\n".to_vec() }]),
        (space, text("#A9B5FF")),
        (PERSON, text("Meeting moved to Thursday, 14:00")),
        (space, text("fn admit(snapshot: &ClipboardSnapshot) -> Result<Admitted, Refused>")),
    ];
    for (n, (space, items)) in samples.into_iter().enumerate() {
        manager.ingest(Read { space: space.to_string(), snapshot: ClipboardSnapshot { serial: 1000 + n as u64, items, unread: Some(Vec::new()) } });
    }
    if let Some(first) = manager.history.ordered_ids(None, "").last().copied() {
        manager.history.set_pinned(first, true);
    }
}

/// The desk an event or the history names, as the protocol has it.
pub fn space_of(space: &str) -> Option<SpaceId> {
    (space != PERSON).then(|| SpaceId::new(space).ok()).flatten()
}

/// #EDE-315: follows every desk's selection for the shell's life, on its own
/// two connections (events, and the reads they ask for): each change read
/// through `clipboard_history` reaches `tx`. The person's selection is read
/// once at each connect too.
pub fn follow(tx: mpsc::Sender<Read>) {
    std::thread::Builder::new()
        .name("ede-shell-clipboard".into())
        .spawn(move || {
            let connect = || -> Result<_, ede_protocol::Error> { Ok((crate::control::connect()?, crate::control::connect()?)) };
            crate::keep_connected("the clipboard", connect, std::thread::sleep, |(mut events, mut calls): (ede_protocol::Client, ede_protocol::Client)| {
                if events.subscribe().is_err() {
                    return true;
                }
                let mut read = |space: Option<SpaceId>| -> bool {
                    match calls.clipboard_history(space.clone()) {
                        Ok(snapshot) if snapshot.items.is_empty() && snapshot.unread.as_ref().is_none_or(Vec::is_empty) => true,
                        Ok(snapshot) => tx.send(Read { space: space.map_or_else(|| PERSON.to_string(), |s| s.to_string()), snapshot }).is_ok(),
                        Err(e) => {
                            tracing::debug!("clipboard read: {e}");
                            true
                        }
                    }
                };
                if !read(None) {
                    return false;
                }
                while let Ok(event) = events.next_event() {
                    if event.kind != ede_protocol::events::CLIPBOARD_CHANGED {
                        continue;
                    }
                    let Ok(changed) = serde_json::from_value::<ClipboardChanged>(event.data) else { continue };
                    if !read(changed.space) {
                        return false;
                    }
                }
                true
            });
        })
        .expect("the clipboard thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(serial: u64, items: &[(&str, &[u8])]) -> ClipboardSnapshot {
        ClipboardSnapshot { serial, items: items.iter().map(|(m, d)| ClipboardItem { mime: m.to_string(), data: d.to_vec() }).collect(), unread: Some(vec![]) }
    }

    #[test]
    fn the_history_is_private_on_disk_and_a_secret_never_reaches_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("exponential-desktop");
        let mut m = Manager::open(Some(base.clone()), Retention::default());
        assert!(m.ingest(Read { space: PERSON.into(), snapshot: snap(1, &[("text/plain", b"hello")]) }));
        assert!(m.ingest(Read { space: "space-1".into(), snapshot: snap(1, &[("text/plain", b"from the agent")]) }));
        // KeePassXC's copy: the compositor answers with the hint alone.
        let secret = ClipboardSnapshot { serial: 2, items: vec![], unread: Some(vec!["x-kde-passwordManagerHint".into()]) };
        assert!(!m.ingest(Read { space: PERSON.into(), snapshot: secret }));
        // Even one that came with its bytes.
        assert!(!m.ingest(Read { space: PERSON.into(), snapshot: snap(3, &[("text/plain", b"hunter2"), ("x-kde-passwordManagerHint", b"secret")]) }));
        let file = base.join("clipboard.json");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("hello") && text.contains("from the agent") && !text.contains("hunter2"));
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(&base).unwrap().permissions().mode() & 0o777, 0o700);
        // Our own set's echo is not a new copy.
        m.own_serial = Some(9);
        assert!(!m.ingest(Read { space: PERSON.into(), snapshot: snap(9, &[("text/plain", b"pasted back")]) }));
        // It comes back after a restart, and the feed names each space.
        let mut again = Manager::open(Some(base), Retention::default());
        assert_eq!(again.history.len(), 2);
        let feed = again.feed(&[("space-1".into(), "Fix the login".into())]);
        let metas: Vec<String> = feed["recent"].as_array().unwrap().iter().map(|r| r["meta"].as_str().unwrap().to_string()).collect();
        assert!(metas.iter().any(|m| m.starts_with(PERSON_NAME)) && metas.iter().any(|m| m.starts_with("Fix the login")), "{metas:?}");
    }

    #[test]
    fn a_picture_is_stored_once_and_goes_with_its_entry() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("exponential-desktop");
        let mut m = Manager::open(Some(base.clone()), Retention::default());
        let mut png = Vec::new();
        let pixels = image::RgbaImage::from_pixel(4, 3, image::Rgba([200, 10, 10, 255]));
        image::codecs::png::PngEncoder::new(&mut png).write_image(pixels.as_raw(), 4, 3, image::ExtendedColorType::Rgba8).unwrap();
        assert!(m.ingest(Read { space: PERSON.into(), snapshot: snap(1, &[("image/png", &png)]) }));
        let id = m.history.ordered_ids(None, "")[0];
        let stored: Vec<_> = std::fs::read_dir(base.join("clipboard")).unwrap().flatten().collect();
        assert_eq!(stored.len(), 1);
        let feed = m.feed(&[]);
        assert!(feed["recent"][0]["preview"].as_str().unwrap().starts_with("data:image/png;base64,"));
        assert_eq!(m.items(id).unwrap()[0].data, png, "the bytes go back as copied");
        m.history.delete(id);
        m.sweep_pictures();
        assert_eq!(std::fs::read_dir(base.join("clipboard")).unwrap().count(), 0);
    }

    /// #EDE-375: with no private folder the clipboard keeps nothing, never
    /// a shared `/tmp` path.
    #[test]
    fn with_no_private_folder_nothing_is_kept() {
        let mut m = Manager::open(None, Retention::default());
        assert!(!m.ingest(Read { space: PERSON.into(), snapshot: snap(1, &[("text/plain", b"hello")]) }));
        assert!(m.history.ordered_ids(None, "").is_empty());
        m.save();
        m.sweep_pictures();
    }

    #[test]
    fn an_entry_goes_back_with_the_types_apps_paste() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = Manager::open(Some(dir.path().join("x")), Retention::default());
        m.ingest(Read { space: PERSON.into(), snapshot: snap(1, &[("text/uri-list", b"file:///home/a/b.txt\r\n")]) });
        let id = m.history.ordered_ids(None, "")[0];
        let items = m.items(id).unwrap();
        let mimes: Vec<&str> = items.iter().map(|i| i.mime.as_str()).collect();
        assert_eq!(&mimes[..3], ["text/uri-list", "x-special/gnome-copied-files", "text/plain;charset=utf-8"]);
        assert_eq!(items[2].data, b"/home/a/b.txt");
        assert_eq!(space_of(PERSON), None);
        assert_eq!(space_of("space-2").map(|s| s.to_string()).as_deref(), Some("space-2"));
    }
}
