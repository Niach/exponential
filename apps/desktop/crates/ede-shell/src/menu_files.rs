//! #AOS-50: the start menu's places, its recent files and the files its
//! search covers: what the person used last (GTK's list), then what lies in
//! their own folders, a few levels deep. Read off the main loop each time
//! the menu opens; hidden files stay out.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use serde_json::{json, Value};
use uicore_model::StartMenuFile;

use crate::{desktop_files, mime, settings_pages, taskbar_menu};

/// `user-dirs.dirs`' keys with their icons, in the menu's order.
const PLACES: [(&str, &str); 6] = [("DESKTOP", "monitor"), ("DOCUMENTS", "file-text"), ("DOWNLOAD", "download"), ("PICTURES", "image"), ("MUSIC", "music"), ("VIDEOS", "video")];
const RECENT_MAX: usize = 4;
const DEPTH: usize = 4;
const FILES_MAX: usize = 10_000;

#[derive(Debug, Clone, Default)]
pub struct Files {
    /// `/shell/startMenu/nav/places`: Places, then Recent files.
    pub places: Vec<Value>,
    pub index: Vec<StartMenuFile>,
}

fn glyph(path: &Path, folder: bool) -> &'static str {
    let mime = if folder { None } else { path.file_name().and_then(|n| mime::by_name(&n.to_string_lossy())) };
    match mime.and_then(|m| m.split('/').next()) {
        _ if folder => "folder",
        Some("image") => "image",
        Some("audio") => "music",
        Some("video") => "video",
        _ => "file-text",
    }
}

fn file(path: &Path, folder: bool) -> Option<StartMenuFile> {
    let title = path.file_name()?.to_string_lossy().into_owned();
    let parent = path.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Some(StartMenuFile { uri: desktop_files::file_uri(path), title, folder: parent, icon: glyph(path, folder).into() })
}

/// `recent`, then what is in `dirs`, level by level, each file once.
fn index(recent: &[PathBuf], dirs: &[PathBuf]) -> Vec<StartMenuFile> {
    let mut seen: HashSet<PathBuf> = recent.iter().cloned().collect();
    let mut out: Vec<StartMenuFile> = recent.iter().filter_map(|p| file(p, false)).collect();
    let mut level: Vec<PathBuf> = dirs.to_vec();
    for _ in 0..DEPTH {
        let mut next = Vec::new();
        for entry in level.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten() {
            // A link's own type: the walk never leaves the folder.
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') || !seen.insert(path.clone()) {
                continue;
            }
            if out.len() >= FILES_MAX {
                return out;
            }
            out.extend(file(&path, kind.is_dir()));
            if kind.is_dir() {
                next.push(path);
            }
        }
        level = next;
    }
    out
}

fn place(id: String, title: &str, icon: &str, uri: &str, heading: Option<&str>) -> Value {
    json!({"id": id, "title": title, "icon": icon, "heading": heading, "separator": heading.is_some() && id.starts_with("recent:"), "selected": false, "target": {"file": uri}})
}

fn places(home: &Path, dirs: &[(PathBuf, &str)], recent: &[PathBuf]) -> Vec<Value> {
    let mut out = vec![place("place:home".into(), "Home", "house", &desktop_files::file_uri(home), Some("Places"))];
    out.extend(dirs.iter().filter_map(|(dir, icon)| {
        let name = dir.file_name()?.to_string_lossy().into_owned();
        Some(place(format!("place:{}", dir.display()), &name, icon, &desktop_files::file_uri(dir), None))
    }));
    out.extend(recent.iter().take(RECENT_MAX).filter_map(|p| file(p, false)).enumerate().map(|(i, f)| place(format!("recent:{}", f.uri), &f.title, &f.icon, &f.uri, (i == 0).then_some("Recent files"))));
    out
}

/// The person's Downloads folder, if they have one.
pub fn downloads() -> Option<PathBuf> {
    desktop_files::user_dir("DOWNLOAD").filter(|d| d.is_dir())
}

/// Reads them all (blocking).
pub fn read() -> Files {
    let home = settings_pages::home();
    let dirs: Vec<(PathBuf, &str)> = PLACES.iter().filter_map(|(key, icon)| Some((desktop_files::user_dir(key)?, *icon))).filter(|(d, _)| d.is_dir()).collect();
    let recent: Vec<PathBuf> = taskbar_menu::recent_files(40).into_iter().filter(|p| p.is_file()).collect();
    let folders: Vec<PathBuf> = dirs.iter().map(|(d, _)| d.clone()).collect();
    Files { places: places(&home, &dirs, &recent), index: index(&recent, &folders) }
}

/// The goldens' person.
pub fn demo() -> Files {
    let home = Path::new("/home/alex");
    let dirs: Vec<(PathBuf, &str)> = ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"].iter().zip(PLACES).map(|(name, (_, icon))| (home.join(name), icon)).collect();
    let recent: Vec<PathBuf> = ["Documents/Field notes.odt", "Music/Sound check.wav", "Pictures/Coast.png"].iter().map(|p| home.join(p)).collect();
    let mut index = index(&recent, &[]);
    index.extend(file(&home.join("Documents/Sound cues.pdf"), false));
    // Without the MIME database of the computer that draws it.
    for (f, icon) in index.iter_mut().zip(["file-text", "music", "image", "file-text"]) {
        f.icon = icon.into();
    }
    let mut places = places(home, &dirs, &recent);
    for (p, icon) in places.iter_mut().skip(1 + dirs.len()).zip(["file-text", "music", "image"]) {
        p["icon"] = json!(icon);
    }
    Files { places, index }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_covers_recent_files_and_the_persons_folders() {
        let t = tempfile::tempdir().unwrap();
        let docs = t.path().join("Documents");
        std::fs::create_dir_all(docs.join("2026/taxes")).unwrap();
        std::fs::create_dir_all(docs.join(".git")).unwrap();
        for f in ["plan.odt", "2026/taxes/form.pdf", ".hidden", ".git/config"] {
            std::fs::write(docs.join(f), "").unwrap();
        }
        std::os::unix::fs::symlink(t.path(), docs.join("up")).unwrap();
        let got = index(&[docs.join("plan.odt")], &[docs.clone()]);
        let mut titles: Vec<&str> = got.iter().map(|f| f.title.as_str()).collect();
        assert_eq!(titles.remove(0), "plan.odt", "the recent one first, and once");
        titles.sort();
        assert_eq!(titles, ["2026", "form.pdf", "taxes", "up"], "nothing hidden, no link followed");
        let form = got.iter().find(|f| f.title == "form.pdf").unwrap();
        assert_eq!((form.folder.as_str(), form.uri.ends_with("/2026/taxes/form.pdf")), ("taxes", true));
    }

    #[test]
    fn the_places_and_the_recent_files_have_their_headings() {
        let f = demo();
        let headings: Vec<(&str, &str)> = f.places.iter().filter_map(|p| Some((p["title"].as_str()?, p["heading"].as_str()?))).collect();
        assert_eq!(headings, [("Home", "Places"), ("Field notes.odt", "Recent files")]);
        assert_eq!(f.places[7]["target"]["file"], "file:///home/alex/Documents/Field%20notes.odt");
        assert_eq!((f.places[0]["separator"].as_bool(), f.places[7]["separator"].as_bool()), (Some(false), Some(true)));
    }
}
