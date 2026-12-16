//! The checks of design v4 §5, as far as they can be read without the
//! person's KeePassXC configuration: KeePassXC's own settings (save after
//! every change, reload on change, safe saves, backup before saving) are
//! listed `notChecked`, because this process never opens
//! `~/.config/keepassxc`. Syncthing's `maxConflicts` and versioning are
//! read from its `config.xml` (only the `<folder>` elements: path,
//! `maxConflicts`, `versioning type`), the merge tool and the backup
//! folder from here.

use std::path::{Path, PathBuf};

use ede_secrets::sync::{backup::check_location, KeepassxcCli};
use quick_xml::{events::Event, Reader};
use serde_json::{json, Value};

use crate::paths::Paths;

pub const NOT_READ: &str = "needs KeePassXC's own settings file, which eDE does not read";

fn row(id: &str, state: &str, detail: impl Into<String>) -> Value {
    json!({"id": id, "state": state, "detail": detail.into()})
}

/// A Syncthing folder as `config.xml` names it.
#[derive(Debug, Default, PartialEq)]
pub struct Folder {
    pub path: PathBuf,
    pub max_conflicts: Option<i64>,
    /// The versioning type; empty = off.
    pub versioning: String,
}

/// The folders of a Syncthing `config.xml`; nothing else is kept.
pub fn folders(xml: &str, home: &Path) -> Vec<Folder> {
    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    let mut current: Option<Folder> = None;
    let mut in_max = false;
    loop {
        match reader.read_event() {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if e.local_name().as_ref() == b"folder" && current.is_none() => {
                let path = e.try_get_attribute("path").ok().flatten().and_then(|a| a.unescape_value().ok().map(|v| v.into_owned())).unwrap_or_default();
                let path = match path.strip_prefix("~/") {
                    Some(rest) => home.join(rest),
                    None => PathBuf::from(path),
                };
                current = Some(Folder { path, max_conflicts: None, versioning: String::new() });
            }
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if e.local_name().as_ref() == b"versioning" => {
                if let Some(f) = current.as_mut() {
                    f.versioning = e.try_get_attribute("type").ok().flatten().and_then(|a| a.unescape_value().ok().map(|v| v.into_owned())).unwrap_or_default();
                }
            }
            Ok(Event::Start(e)) if e.local_name().as_ref() == b"maxConflicts" => in_max = current.is_some(),
            Ok(Event::Text(t)) if in_max => {
                if let Some(f) = current.as_mut() {
                    f.max_conflicts = t.xml10_content().ok().and_then(|s| s.trim().parse().ok());
                }
            }
            Ok(Event::End(e)) if e.local_name().as_ref() == b"maxConflicts" => in_max = false,
            Ok(Event::End(e)) if e.local_name().as_ref() == b"folder" => out.extend(current.take()),
            _ => {}
        }
    }
    out
}

/// Where Syncthing keeps its `config.xml`, newest layout first.
pub fn syncthing_config(paths: &Paths) -> Option<PathBuf> {
    [paths.state_home.join("syncthing/config.xml"), paths.home.join(".local/state/syncthing/config.xml"), paths.config_home.join("syncthing/config.xml"), paths.home.join(".config/syncthing/config.xml")].into_iter().find(|p| p.is_file())
}

/// Every check, in a fixed order.
pub fn run(paths: &Paths, files: &[PathBuf], backup_dir: &Path, tool: &Result<KeepassxcCli, String>) -> Vec<Value> {
    let mut out: Vec<Value> = ["keepassxc.autoSave", "keepassxc.autoReload", "keepassxc.safeSaves", "keepassxc.backupBeforeSave"].into_iter().map(|id| row(id, "notChecked", NOT_READ)).collect();
    out.push(match tool {
        Ok(cli) => row("keeper.tool", "pass", format!("keepassxc-cli {}.{}.{}", cli.version().0, cli.version().1, cli.version().2)),
        Err(e) => row("keeper.tool", "fail", e.clone()),
    });
    let guarded: Vec<PathBuf> = files.iter().filter_map(|f| f.parent().map(Path::to_path_buf)).collect();
    out.push(match check_location(backup_dir, &guarded) {
        Ok(()) => row("keeper.backupOutsideSync", "pass", backup_dir.display().to_string()),
        Err(e) => row("keeper.backupOutsideSync", "fail", e.to_string()),
    });
    let config = syncthing_config(paths);
    let folders = config.as_ref().and_then(|c| std::fs::read_to_string(c).ok()).map(|x| folders(&x, &paths.home));
    for file in files {
        let file_text = file.display().to_string();
        let folder = folders.as_ref().and_then(|fs| fs.iter().filter(|f| !f.path.as_os_str().is_empty() && file.starts_with(&f.path)).max_by_key(|f| f.path.as_os_str().len()));
        let (max, versioning) = match (&folders, folder) {
            (None, _) => (row("syncthing.maxConflicts", "notChecked", "Syncthing's config.xml was not found"), row("syncthing.versioning", "notChecked", "Syncthing's config.xml was not found")),
            (Some(_), None) => (row("syncthing.maxConflicts", "notChecked", "not in a Syncthing folder"), row("syncthing.versioning", "notChecked", "not in a Syncthing folder")),
            (Some(_), Some(f)) => (
                match f.max_conflicts {
                    Some(0) => row("syncthing.maxConflicts", "fail", "maxConflicts is 0: Syncthing throws the losing version away"),
                    Some(n) => row("syncthing.maxConflicts", "pass", format!("maxConflicts {n}")),
                    None => row("syncthing.maxConflicts", "pass", "maxConflicts unset (Syncthing's default keeps conflicts)"),
                },
                if f.versioning.is_empty() { row("syncthing.versioning", "fail", "file versioning is off for the folder") } else { row("syncthing.versioning", "pass", f.versioning.clone()) },
            ),
        };
        for mut r in [max, versioning] {
            r["file"] = json!(file_text);
            out.push(r);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syncthing_folders() {
        let xml = r#"<configuration version="37"><gui><apikey>not-read</apikey></gui>
            <folder id="a" label="A" path="~/Sync" type="sendreceive"><maxConflicts>0</maxConflicts><versioning></versioning></folder>
            <folder id="b" path="/data/b"><versioning type="staggered"><param key="x" val="y"></param></versioning><maxConflicts>10</maxConflicts></folder>
            </configuration>"#;
        let fs = folders(xml, Path::new("/home/t"));
        assert_eq!(fs, vec![Folder { path: "/home/t/Sync".into(), max_conflicts: Some(0), versioning: String::new() }, Folder { path: "/data/b".into(), max_conflicts: Some(10), versioning: "staggered".into() }]);
    }
}
