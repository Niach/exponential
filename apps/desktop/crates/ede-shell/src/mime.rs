//! #AOS-26: what a file is (the shared MIME database's globs), the icon its
//! theme has for that, and the installed apps that open it (`mimeapps.list`
//! and `mimeinfo.cache`), as file managers read them.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use uicore_data::apps;

use crate::settings_pages::config_home;

pub const FOLDER: &str = "inode/directory";
const TEXT: &str = "text/plain";
const BINARY: &str = "application/octet-stream";

/// `globs2`: whole names and `*.<suffix>` patterns, each with its weight.
#[derive(Default)]
pub struct Globs {
    names: HashMap<String, (u32, String)>,
    suffixes: HashMap<String, (u32, String)>,
}

impl Globs {
    pub fn parse(&mut self, text: &str) {
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let mut parts = line.splitn(4, ':');
            let (Some(weight), Some(mime), Some(glob)) = (parts.next().and_then(|w| w.parse::<u32>().ok()), parts.next(), parts.next()) else { continue };
            let (map, key) = match glob.strip_prefix('*') {
                Some(suffix) if suffix.starts_with('.') => (&mut self.suffixes, suffix),
                _ => (&mut self.names, glob),
            };
            if key.contains(['*', '?', '[']) {
                continue;
            }
            let known = map.entry(key.to_lowercase()).or_insert((0, String::new()));
            if weight > known.0 {
                *known = (weight, mime.to_string());
            }
        }
    }

    /// The heaviest pattern wins, the longest suffix among equals.
    pub fn of(&self, name: &str) -> Option<&str> {
        let name = name.to_lowercase();
        if let Some((_, mime)) = self.names.get(&name) {
            return Some(mime);
        }
        let dots = name.char_indices().filter(|(_, c)| *c == '.').map(|(i, _)| i);
        let mut best: Option<&(u32, String)> = None;
        for at in dots {
            if let Some(found) = self.suffixes.get(&name[at..]) {
                if best.is_none_or(|b| found.0 > b.0) {
                    best = Some(found);
                }
            }
        }
        best.map(|(_, mime)| mime.as_str())
    }
}

fn mime_dirs() -> Vec<PathBuf> {
    apps::data_dirs().into_iter().map(|d| d.join("mime")).collect()
}

fn globs() -> &'static Globs {
    static GLOBS: OnceLock<Globs> = OnceLock::new();
    GLOBS.get_or_init(|| {
        let mut globs = Globs::default();
        for dir in mime_dirs() {
            if let Ok(text) = std::fs::read_to_string(dir.join("globs2")) {
                globs.parse(&text);
            }
        }
        globs
    })
}

/// The type a file of this name has, where its name says it.
pub fn by_name(name: &str) -> Option<&'static str> {
    globs().of(name)
}

/// The type of the file at `path`: by its name, else by whether it reads as text.
pub fn of(path: &Path) -> String {
    if path.is_dir() {
        return FOLDER.into();
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if let Some(mime) = by_name(&name) {
        return mime.to_string();
    }
    use std::io::Read as _;
    // Only a plain file is read: a pipe would never answer.
    let mut head = Vec::new();
    let plain = std::fs::metadata(path).is_ok_and(|m| m.is_file());
    let read = plain && std::fs::File::open(path).is_ok_and(|f| f.take(1024).read_to_end(&mut head).is_ok());
    if read && looks_like_text(&head) { TEXT.into() } else { BINARY.into() }
}

fn looks_like_text(head: &[u8]) -> bool {
    match std::str::from_utf8(head) {
        Ok(t) => !t.contains('\0'),
        // A character cut at the end of what was read.
        Err(e) => e.error_len().is_none() && !head.contains(&0),
    }
}

fn generic_icons() -> &'static HashMap<String, String> {
    static ICONS: OnceLock<HashMap<String, String>> = OnceLock::new();
    ICONS.get_or_init(|| {
        let texts = mime_dirs().into_iter().filter_map(|d| std::fs::read_to_string(d.join("generic-icons")).ok());
        texts.flat_map(|t| t.lines().filter_map(|l| l.split_once(':')).map(|(m, i)| (m.to_string(), i.to_string())).collect::<Vec<_>>()).collect()
    })
}

/// The icon names a theme may have for `mime`, most specific first.
pub fn icon_names(mime: &str) -> Vec<String> {
    if mime == FOLDER {
        return vec!["folder".into()];
    }
    let mut names = vec![mime.replace('/', "-")];
    names.extend(generic_icons().get(mime).cloned());
    names.push(format!("{}-x-generic", mime.split('/').next().unwrap_or("text")));
    names.push("text-x-generic".into());
    names
}

/// The `[section]` of a mimeapps file: each type's desktop ids.
fn section(text: &str, wanted: &str, mime: &str) -> Vec<String> {
    let mut on = false;
    let mut ids = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            on = line == wanted;
        } else if let (true, Some((key, value))) = (on, line.split_once('=')) {
            if key.trim() == mime {
                ids.extend(value.split(';').map(str::trim).filter(|s| !s.is_empty()).map(String::from));
            }
        }
    }
    ids
}

/// The desktop ids that open `mime`, the default first: `lists` = the
/// `mimeapps.list` files' texts (the person's first), `caches` = the
/// `mimeinfo.cache` files'.
pub fn openers(lists: &[String], caches: &[String], mime: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let mut removed: Vec<String> = Vec::new();
    let mut add = |ids: &mut Vec<String>, found: Vec<String>, removed: &[String]| {
        for id in found {
            if !ids.contains(&id) && !removed.contains(&id) {
                ids.push(id);
            }
        }
    };
    for list in lists {
        add(&mut ids, section(list, "[Default Applications]", mime), &[]);
    }
    for list in lists {
        add(&mut ids, section(list, "[Added Associations]", mime), &removed);
        removed.extend(section(list, "[Removed Associations]", mime));
    }
    for cache in caches {
        add(&mut ids, section(cache, "[MIME Cache]", mime), &removed);
    }
    ids
}

/// [`openers`] on this computer; any text opens in a text editor too.
pub fn openers_of(mime: &str) -> Vec<String> {
    let read = |p: PathBuf| std::fs::read_to_string(p).ok();
    let apps_dirs: Vec<PathBuf> = apps::data_dirs().into_iter().map(|d| d.join("applications")).collect();
    let lists: Vec<String> = std::iter::once(config_home().join("mimeapps.list")).chain(apps_dirs.iter().map(|d| d.join("mimeapps.list"))).filter_map(read).collect();
    let caches: Vec<String> = apps_dirs.iter().map(|d| d.join("mimeinfo.cache")).filter_map(read).collect();
    let mut ids = openers(&lists, &caches, mime);
    if mime.starts_with("text/") && mime != TEXT {
        ids.extend(openers(&lists, &caches, TEXT).into_iter().filter(|id| !ids.contains(id)).collect::<Vec<_>>());
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_the_type() {
        let mut g = Globs::default();
        g.parse("# a comment\n50:application/pdf:*.pdf\n50:application/gzip:*.gz\n50:application/x-compressed-tar:*.tar.gz\n50:text/x-makefile:makefile\n60:image/x-one:*.one\n50:image/x-two:*.two.one\n50:text/x-readme:readme*\n");
        assert_eq!(g.of("Plan.PDF"), Some("application/pdf"));
        assert_eq!(g.of("a.tar.gz"), Some("application/x-compressed-tar"), "the longest suffix");
        assert_eq!(g.of("a.b.gz"), Some("application/gzip"));
        assert_eq!(g.of("Makefile"), Some("text/x-makefile"));
        assert_eq!(g.of("x.two.one"), Some("image/x-one"), "the heavier pattern");
        assert_eq!(g.of("notes"), None);
        assert!(looks_like_text("grüße".as_bytes()) && looks_like_text(&"grü".as_bytes()[..3]));
        assert!(!looks_like_text(&[0x7f, b'E', b'L', b'F', 0]));
    }

    #[test]
    fn the_default_app_comes_first_and_a_removed_one_never() {
        let mine = "[Default Applications]\napplication/pdf=evince.desktop\n[Added Associations]\napplication/pdf=gimp.desktop;evince.desktop;\n[Removed Associations]\napplication/pdf=writer.desktop;\n".to_string();
        let cache = "[MIME Cache]\napplication/pdf=writer.desktop;xreader.desktop;gimp.desktop;\ntext/plain=xed.desktop;\n".to_string();
        assert_eq!(openers(&[mine], &[cache.clone()], "application/pdf"), ["evince.desktop", "gimp.desktop", "xreader.desktop"]);
        assert_eq!(openers(&[], &[cache], "text/plain"), ["xed.desktop"]);
    }

    #[test]
    fn a_type_falls_back_to_a_generic_icon() {
        assert_eq!(icon_names(FOLDER), ["folder"]);
        let names = icon_names("audio/x-nothing");
        assert_eq!((names[0].as_str(), names[1].as_str()), ("audio-x-nothing", "audio-x-generic"));
    }
}
