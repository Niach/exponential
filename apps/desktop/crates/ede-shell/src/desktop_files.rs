//! #AOS-34: the person's desktop folder (`XDG_DESKTOP_DIR`) and what the
//! desktop's menu does in it: a new folder, a new document (a template's
//! copy), a paste of copied or cut files, a launcher of an app. Nothing here
//! ever writes over a file that is there: every new entry takes a free name.

use std::{
    ffi::OsString,
    io,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

use ede_protocol::ClipboardItem;
use serde_json::{json, Value};

use crate::settings_pages::{config_home, home};

/// The document the desktop's menu is.
pub const MENU: &str = "desktop-menu";

pub const NEW_FOLDER: &str = "New folder";
pub const NEW_DOCUMENT: &str = "New document";

/// A folder `user-dirs.dirs` names (`key` = `DESKTOP`, `TEMPLATES`…);
/// `None` = not named, or switched off (the home folder itself).
pub fn parse_user_dir(text: &str, key: &str, home: &Path) -> Option<PathBuf> {
    let wanted = format!("XDG_{key}_DIR=");
    let value = text.lines().rev().find_map(|l| l.trim().strip_prefix(&wanted))?.trim();
    let value = value.strip_prefix('"')?.strip_suffix('"')?;
    let path = match value.strip_prefix("$HOME") {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => home.join(rest.trim_matches('/')),
        _ if value.starts_with('/') => PathBuf::from(value),
        _ => return None,
    };
    (path.components().ne(home.components())).then_some(path)
}

/// The person's folder `user-dirs.dirs` names by `key`.
pub fn user_dir(key: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string(config_home().join("user-dirs.dirs")).ok()?;
    parse_user_dir(&text, key, &home())
}

/// The desktop folder.
pub fn dir() -> PathBuf {
    user_dir("DESKTOP").unwrap_or_else(|| home().join("Desktop"))
}

/// The files a new document can start from, by name.
pub fn templates() -> Vec<PathBuf> {
    user_dir("TEMPLATES").map(|d| templates_in(&d)).unwrap_or_default()
}

fn templates_in(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && !p.file_name().is_some_and(|n| n.as_bytes().starts_with(b".")))
        .collect();
    files.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    files
}

/// `name` with ` <n>` before its extension.
fn numbered(name: &Path, mark: &str) -> OsString {
    let mut out = name.file_stem().unwrap_or_default().to_os_string();
    out.push(mark);
    if let Some(ext) = name.extension() {
        out.push(".");
        out.push(ext);
    }
    out
}

/// Tries `make` on `dir/name`, then on ever higher numbers, until one is
/// free (`AlreadyExists` = taken).
fn first_free(dir: &Path, name: &Path, mark: impl Fn(usize) -> String, make: impl Fn(&Path) -> io::Result<()>) -> io::Result<PathBuf> {
    for n in 1..10_000 {
        let path = dir.join(if n == 1 { name.as_os_str().to_os_string() } else { numbered(name, &mark(n)) });
        match make(&path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
            Ok(()) => return Ok(path),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// An empty folder in `dir`.
pub fn new_folder(dir: &Path) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    first_free(dir, Path::new(NEW_FOLDER), |n| format!(" {n}"), |p| std::fs::create_dir(p))
}

fn create(path: &Path, content: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    std::fs::OpenOptions::new().write(true).create_new(true).open(path)?.write_all(content)
}

/// A document in `dir`: `template`'s copy under its name, else an empty one.
pub fn new_document(dir: &Path, template: Option<&Path>) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let content = template.map(std::fs::read).transpose()?.unwrap_or_default();
    let name = template.and_then(Path::file_name).map_or_else(|| PathBuf::from(NEW_DOCUMENT), PathBuf::from);
    first_free(dir, &name, |n| format!(" {n}"), |p| create(p, &content))
}

/// An app's launcher in `dir`: its entry's copy, executable (a file manager
/// starts only such a one without asking).
pub fn add_launcher(dir: &Path, entry: &Path) -> io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::create_dir_all(dir)?;
    let content = std::fs::read(entry)?;
    let name = entry.file_name().map(PathBuf::from).ok_or(io::ErrorKind::InvalidInput)?;
    let path = dir.join(&name);
    // The same launcher again changes nothing.
    if std::fs::read(&path).is_ok_and(|there| there == content) {
        return Ok(path);
    }
    let path = first_free(dir, &name, |n| format!(" {n}"), |p| create(p, &content))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(path)
}

/// Copied (or cut) files on the clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    pub cut: bool,
    pub files: Vec<PathBuf>,
}

/// The local path of a `file:` URI (none for another host's).
pub fn uri_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.trim().strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| bytes.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(0) => return None,
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    Some(PathBuf::from(OsString::from_vec(out)))
}

/// The files a clipboard selection carries: a file manager's own type says
/// whether they were cut, `text/uri-list` is always a copy.
pub fn transfer(items: &[ClipboardItem]) -> Option<Transfer> {
    let text = |mime: &str| items.iter().find(|i| i.mime == mime).and_then(|i| std::str::from_utf8(&i.data).ok());
    let paths = |lines: &mut dyn Iterator<Item = &str>| lines.map(|l| l.trim_matches(['\r', '\0'])).filter(|l| !l.is_empty() && !l.starts_with('#')).filter_map(uri_path).collect::<Vec<_>>();
    if let Some(t) = text("x-special/gnome-copied-files") {
        let mut lines = t.lines();
        let verb = lines.next().map(str::trim);
        if verb == Some("cut") || verb == Some("copy") {
            let files = paths(&mut lines);
            return (!files.is_empty()).then_some(Transfer { cut: verb == Some("cut"), files });
        }
    }
    let files = paths(&mut text("text/uri-list")?.lines());
    (!files.is_empty()).then_some(Transfer { cut: false, files })
}

/// Whether all of `files` are on the disk `dir` is on.
pub fn on_one_disk(files: &[PathBuf], dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(dir) = std::fs::metadata(dir) else { return false };
    files.iter().all(|f| std::fs::symlink_metadata(f).is_ok_and(|m| m.dev() == dir.dev()))
}

/// Pastes `what` into `dir`, one file after the other: a copy as `cp -a`
/// makes it (links and times kept), a cut as a move. The first that fails
/// ends it and says why.
pub fn paste(dir: &Path, what: &Transfer) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let into = dir.canonicalize().map_err(|e| e.to_string())?;
    for file in &what.files {
        let shown = file.file_name().unwrap_or(file.as_os_str()).to_string_lossy().into_owned();
        let name = file.file_name().map(PathBuf::from).ok_or_else(|| format!("{shown} can't be pasted."))?;
        let meta = std::fs::symlink_metadata(file).map_err(|_| format!("{shown} is not there any more."))?;
        let parent = file.parent().and_then(|p| p.canonicalize().ok());
        if what.cut && parent.as_ref() == Some(&into) {
            continue;
        }
        if meta.is_dir() && file.canonicalize().is_ok_and(|f| into.starts_with(f)) {
            return Err(format!("{shown} can't go into itself."));
        }
        let mark = |n: usize| if n == 2 { " (copy)".to_string() } else { format!(" (copy {})", n - 1) };
        first_free(&into, &name, mark, |to| {
            // `symlink_metadata`: a dangling link holds its name too.
            if std::fs::symlink_metadata(to).is_ok() {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            let mut cmd = if what.cut { eagent::process::background_command("mv") } else { eagent::process::background_command("cp") };
            cmd.args(if what.cut { &["-n", "-T", "--"][..] } else { &["-a", "-n", "-T", "--"][..] });
            let out = cmd.arg(file).arg(to).env("LC_ALL", "C").output()?;
            if out.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&out.stderr).trim().to_string())) }
        })
        .map_err(|e| format!("{shown}: {e}"))?;
    }
    Ok(())
}

/// `path` as a `file:` URI.
pub fn file_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `files` as a file manager puts them on the clipboard ([`transfer`]'s other half).
pub fn clipboard_items(files: &[PathBuf], cut: bool) -> Vec<ClipboardItem> {
    let uris: Vec<String> = files.iter().map(|f| file_uri(f)).collect();
    let item = |mime: &str, data: String| ClipboardItem { mime: mime.into(), data: data.into_bytes() };
    let names: Vec<String> = files.iter().map(|f| f.to_string_lossy().into_owned()).collect();
    vec![
        item("x-special/gnome-copied-files", format!("{}\n{}", if cut { "cut" } else { "copy" }, uris.join("\n"))),
        item("text/uri-list", uris.iter().map(|u| format!("{u}\r\n")).collect()),
        item("text/plain;charset=utf-8", names.join("\n")),
    ]
}

/// What the windows of the file managers that show Properties call themselves.
pub const FILE_MANAGERS: &[&str] = &["nemo", "Nemo", "org.gnome.Nautilus", "caja", "Caja", "thunar", "Thunar", "pcmanfm-qt", "org.kde.dolphin"];

/// The installed file manager's app id: Files in the start menu is its entry.
pub fn file_manager(installed: &[uicore_data::apps::App]) -> Option<&'static str> {
    FILE_MANAGERS.iter().find(|id| installed.iter().any(|a| a.id.trim_end_matches(".desktop") == **id)).copied()
}

/// The file manager's Properties window of `paths`.
pub fn show_properties(paths: &[PathBuf]) -> Result<(), String> {
    let bus = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
    let uris: Vec<String> = paths.iter().map(|p| file_uri(p)).collect();
    bus.call_method(Some("org.freedesktop.FileManager1"), "/org/freedesktop/FileManager1", Some("org.freedesktop.FileManager1"), "ShowItemProperties", &(&uris[..], ""))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// `text` as one word of a shell command.
pub fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// `/desktopMenu/items`: Nemo's order on Cinnamon's desktop.
pub fn menu(templates: &[PathBuf], can_paste: bool) -> Value {
    let document = if templates.is_empty() {
        json!({"label": NEW_DOCUMENT, "value": "document", "icon": "ui-file"})
    } else {
        let mut items: Vec<Value> = vec![json!({"label": "Empty document", "value": "document", "icon": "ui-file"}), json!({"kind": "separator"})];
        items.extend(templates.iter().filter_map(|t| {
            let name = t.file_name()?.to_str()?;
            Some(json!({"label": name, "value": format!("template:{name}"), "icon": "ui-file"}))
        }));
        json!({"kind": "submenu", "label": NEW_DOCUMENT, "icon": "ui-file", "items": items})
    };
    json!([
        {"label": NEW_FOLDER, "value": "folder", "icon": "ui-folder"},
        document,
        {"label": "Open in terminal", "value": "terminal", "icon": "nav-terminal"},
        {"kind": "separator"},
        {"label": "Paste", "value": "paste", "icon": "clipboard-list", "disabled": !can_paste},
        {"kind": "separator"},
        {"label": "Change desktop background", "value": "backgrounds", "icon": "ui-photos"},
        {"label": "Display settings", "value": "display", "icon": "ui-device"},
        {"label": "Desktop settings", "value": "desktop", "icon": "nav-settings"},
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("ede-desktop-files-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn item(mime: &str, data: &str) -> ClipboardItem {
        ClipboardItem { mime: mime.into(), data: data.as_bytes().to_vec() }
    }

    #[test]
    fn the_desktop_folder_is_the_one_user_dirs_names() {
        let home = Path::new("/home/a");
        let text = "# a comment\nXDG_DESKTOP_DIR=\"$HOME/Schreibtisch\"\nXDG_TEMPLATES_DIR=\"$HOME/\"\nXDG_MUSIC_DIR=\"/srv/music\"\nXDG_VIDEOS_DIR=\"videos\"\n";
        assert_eq!(parse_user_dir(text, "DESKTOP", home), Some("/home/a/Schreibtisch".into()));
        assert_eq!(parse_user_dir(text, "TEMPLATES", home), None, "the home folder = switched off");
        assert_eq!(parse_user_dir(text, "MUSIC", home), Some("/srv/music".into()));
        assert_eq!(parse_user_dir(text, "VIDEOS", home), None, "never a relative path");
        assert_eq!(parse_user_dir(text, "PICTURES", home), None);
    }

    #[test]
    fn a_new_entry_takes_a_free_name() {
        let t = Tmp::new("new");
        let name = |p: PathBuf| p.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name(new_folder(&t.0).unwrap()), "New folder");
        assert_eq!(name(new_folder(&t.0).unwrap()), "New folder 2");
        assert_eq!(name(new_document(&t.0, None).unwrap()), "New document");
        let template = t.0.join("Letter.odt");
        std::fs::write(&template, "dear").unwrap();
        let made = new_document(&t.0, Some(&template)).unwrap();
        assert_eq!((name(made.clone()).as_str(), std::fs::read_to_string(made).unwrap().as_str()), ("Letter 2.odt", "dear"));
        assert_eq!(templates_in(&t.0).into_iter().map(name).collect::<Vec<_>>(), ["Letter 2.odt", "Letter.odt", "New document"]);
    }

    #[test]
    fn a_launcher_is_executable_and_added_once() {
        use std::os::unix::fs::PermissionsExt as _;
        let t = Tmp::new("launcher");
        let entry = t.0.join("org.example.Notes.desktop");
        std::fs::write(&entry, "[Desktop Entry]\nName=Notes\n").unwrap();
        let desk = t.0.join("desk");
        let added = add_launcher(&desk, &entry).unwrap();
        assert_eq!(std::fs::metadata(&added).unwrap().permissions().mode() & 0o111, 0o111);
        assert_eq!(add_launcher(&desk, &entry).unwrap(), added);
        assert_eq!(std::fs::read_dir(&desk).unwrap().count(), 1);
    }

    #[test]
    fn copied_and_cut_files_are_told_apart() {
        let cut = [item("text/uri-list", "file:///a/b.txt\r\n"), item("x-special/gnome-copied-files", "cut\nfile:///a/b%20c.txt\nfile:///a/d")];
        assert_eq!(transfer(&cut), Some(Transfer { cut: true, files: vec!["/a/b c.txt".into(), "/a/d".into()] }));
        assert_eq!(transfer(&cut[..1]), Some(Transfer { cut: false, files: vec!["/a/b.txt".into()] }));
        assert_eq!(transfer(&[item("text/uri-list", "https://example.com/\r\n")]), None, "a link is no file");
        assert_eq!(transfer(&[item("text/plain", "file:///a/b.txt")]), None);
        assert_eq!(uri_path("file://nas/share/x"), None, "another host's file");
        assert_eq!(uri_path("file:///a%00b"), None);
        for cut in [true, false] {
            let files: Vec<PathBuf> = vec!["/a/b c.txt".into(), "/a/d".into()];
            assert_eq!(transfer(&clipboard_items(&files, cut)), Some(Transfer { cut, files }));
        }
        let odd = Path::new("/a/Büro 50%#.txt");
        assert_eq!(file_uri(odd), "file:///a/B%C3%BCro%2050%25%23.txt");
        assert_eq!(uri_path(&file_uri(odd)), Some(odd.into()));
    }

    #[test]
    fn a_paste_never_writes_over_a_file() {
        let t = Tmp::new("paste");
        let (from, desk) = (t.0.join("from"), t.0.join("desk"));
        std::fs::create_dir_all(from.join("dir/in")).unwrap();
        std::fs::create_dir_all(&desk).unwrap();
        std::fs::write(from.join("-n a.txt"), "new").unwrap();
        std::fs::write(desk.join("-n a.txt"), "old").unwrap();
        let files = vec![from.join("-n a.txt"), from.join("dir")];
        paste(&desk, &Transfer { cut: false, files: files.clone() }).unwrap();
        assert_eq!(std::fs::read_to_string(desk.join("-n a.txt")).unwrap(), "old");
        assert_eq!(std::fs::read_to_string(desk.join("-n a (copy).txt")).unwrap(), "new");
        assert!(desk.join("dir/in").is_dir() && from.join("dir/in").is_dir());
        paste(&desk, &Transfer { cut: true, files: files.clone() }).unwrap();
        assert!(!files[0].exists() && !files[1].exists(), "a cut moves");
        assert!(desk.join("-n a (copy 2).txt").is_file() && desk.join("dir (copy)/in").is_dir());
        assert!(paste(&desk, &Transfer { cut: true, files }).unwrap_err().contains("not there any more"));
        // Cut and pasted where it is: nothing moves.
        let here = desk.join("dir");
        paste(&desk, &Transfer { cut: true, files: vec![here.clone()] }).unwrap();
        assert!(here.is_dir());
        // A folder never goes into itself.
        assert!(paste(&here.join("in"), &Transfer { cut: false, files: vec![here] }).unwrap_err().contains("into itself"));
    }

    #[test]
    fn the_menu_lists_templates_and_pastes_only_files() {
        let labels = |v: &Value| v.as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap_or("—").to_string()).collect::<Vec<_>>();
        let m = menu(&[], false);
        assert_eq!(labels(&m), ["New folder", "New document", "Open in terminal", "—", "Paste", "—", "Change desktop background", "Display settings", "Desktop settings"]);
        assert_eq!((m[1]["value"].as_str(), m[4]["disabled"].as_bool()), (Some("document"), Some(true)));
        let m = menu(&["/t/Letter.odt".into()], true);
        assert_eq!(labels(&m[1]["items"]), ["Empty document", "—", "Letter.odt"]);
        assert_eq!((m[1]["items"][2]["value"].as_str(), m[4]["disabled"].as_bool()), (Some("template:Letter.odt"), Some(false)));
        assert_eq!(quoted("it's"), "'it'\\''s'");
    }
}
