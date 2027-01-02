//! `arcos-ui`: eDE's eUI-on-disk runtime (#NEW-107).
//!
//! The shell (#NEW-108) draws documents from `$XDG_CONFIG_HOME/arcos/ui`:
//! one eUI surface per `<name>.express` (Express, #EDE-216), the look in
//! `theme.json`. Agents
//! (ede-tools, #NEW-115) and people edit those files; this crate makes
//! that safe:
//!
//! - every file is validated by eui-core before it applies; a broken one
//!   never reaches the screen, the last good version stays (in memory, or
//!   from git at start-up), and the issues say why;
//! - the directory is a git repository and every applied edit is a commit
//!   (hand edits too, once they validate), so undo is `git revert`;
//! - [`watch`] reloads on change (inotify) and reports [`Change`]s.
//!
//! ```no_run
//! let (mut ui, changes) = ede_ui::Runtime::open(ede_ui::default_dir())?;
//! for c in changes { println!("{} {}", c.kind(), c.name()); }
//! let panel = ui.document("panel");
//! # Ok::<(), std::io::Error>(())
//! ```

pub mod apply;
pub mod doc;
pub mod express;
pub mod git;
pub mod supervise;
pub mod surface;
pub mod watch;

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

pub use doc::{validate_document, validate_theme, Body, Document, Issue};
pub use express::{compile_document, decompile_document, validate_express};
pub use surface::{normalize_surface, SurfaceHeader};
pub use eui_core::theme::ResolvedTheme;
pub use git::Commit;
pub use watch::{watch, watch_dir, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The theme's file (JSON: a theme, not a surface); every `*.express` is a
/// document (#EDE-216).
pub const THEME_FILE: &str = "theme.json";
/// The theme's name in [`Change`]s.
pub const THEME: &str = "theme";

/// Event kinds ([`Change::kind`]), in ede-protocol's `noun.verb` style.
pub mod events {
    pub const UI_APPLIED: &str = "ui.applied";
    pub const UI_REJECTED: &str = "ui.rejected";
    pub const UI_REMOVED: &str = "ui.removed";
    pub const THEME_APPLIED: &str = "theme.applied";
    pub const THEME_REJECTED: &str = "theme.rejected";
}

/// The factory documents (#EDE-9): `$EDE_FACTORY_DIR`, else `/usr/share/arcos/ui`.
pub const FACTORY_DIR: &str = "/usr/share/arcos/ui";

pub fn default_factory_dir() -> PathBuf {
    std::env::var_os("EDE_FACTORY_DIR").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(FACTORY_DIR))
}

/// A short content digest (FNV-1a 64, hex): what the shell reports with a
/// frame so the supervisor knows which edit it drew. Not a security hash.
pub fn digest(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// `$EDE_UI_DIR` (the supervisor hands it to the shell), else
/// `$XDG_CONFIG_HOME/arcos/ui`, else `~/.config/arcos/ui`.
pub fn default_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("EDE_UI_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    config.join("arcos").join("ui")
}

/// A document name is the file stem: lowercase letters, digits, `-` and
/// `_`, starting with a letter or digit (`panel`, `app-grid`).
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && name != THEME
}

/// What changed in one reload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum Change {
    /// `name` applied; `commit` = the commit that recorded it (`None` when
    /// git already had it).
    #[serde(rename = "ui.applied")]
    Applied { name: String, commit: Option<String> },
    /// `name` on disk is broken; `fallback` = the last good version stays.
    #[serde(rename = "ui.rejected")]
    Rejected { name: String, issues: Vec<Issue>, fallback: bool },
    #[serde(rename = "ui.removed")]
    Removed { name: String, commit: Option<String> },
    /// `builtin` = no `theme.json`: eUI's default theme.
    #[serde(rename = "theme.applied")]
    ThemeApplied { id: String, builtin: bool, commit: Option<String> },
    #[serde(rename = "theme.rejected")]
    ThemeRejected { issues: Vec<Issue>, fallback: String },
}

impl Change {
    pub fn kind(&self) -> &'static str {
        match self {
            Change::Applied { .. } => events::UI_APPLIED,
            Change::Rejected { .. } => events::UI_REJECTED,
            Change::Removed { .. } => events::UI_REMOVED,
            Change::ThemeApplied { .. } => events::THEME_APPLIED,
            Change::ThemeRejected { .. } => events::THEME_REJECTED,
        }
    }

    /// The document's name, or [`THEME`].
    pub fn name(&self) -> &str {
        match self {
            Change::Applied { name, .. } | Change::Rejected { name, .. } | Change::Removed { name, .. } => name,
            Change::ThemeApplied { .. } | Change::ThemeRejected { .. } => THEME,
        }
    }
}

/// Why an edit through the API did not apply.
#[derive(Debug)]
pub enum EditError {
    /// eui-core refused it; nothing was written.
    Invalid(Vec<Issue>),
    /// Not a document name ([`valid_name`]).
    Name(String),
    Io(io::Error),
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EditError::Invalid(issues) => {
                write!(f, "invalid:")?;
                for i in issues {
                    write!(f, "\n  {i}")?;
                }
                Ok(())
            }
            EditError::Name(name) => write!(f, "not a document name: {name:?} (lowercase letters, digits, - and _)"),
            EditError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for EditError {}

impl From<io::Error> for EditError {
    fn from(e: io::Error) -> Self {
        EditError::Io(e)
    }
}

/// What a file on disk was the last time a reload read it.
#[derive(Debug, Clone, PartialEq)]
enum Seen {
    Bytes(Vec<u8>),
    Missing,
}

/// The ui directory, its last good documents and theme.
pub struct Runtime {
    dir: PathBuf,
    repo: git::Repo,
    /// False in the shell process: it validates and reloads but never
    /// writes history (the supervisor owns git).
    commits: bool,
    factory: Option<PathBuf>,
    documents: BTreeMap<String, Document>,
    rejected: BTreeMap<String, Vec<Issue>>,
    theme: Arc<ResolvedTheme>,
    theme_builtin: bool,
    theme_rejected: Option<Vec<Issue>>,
    seen: BTreeMap<String, Seen>,
}

/// The file of document `name` (`<name>.express`), or the theme's.
pub fn file_of(name: &str) -> String {
    if name == THEME {
        THEME_FILE.to_string()
    } else {
        format!("{name}{}", express::SUFFIX)
    }
}

/// Where [`Runtime::put_back`] keeps a refused edit it replaced (hidden:
/// the shell, the watcher and history never read it).
pub fn refused_file(name: &str) -> String {
    format!(".{}.refused", file_of(name))
}

/// #EDE-216: the commit of the one-time migration of `<name>.json`
/// documents to `<name>.express`.
pub const MIGRATION_MESSAGE: &str = "Migrate shell documents to Express";

/// The eDE release this runtime is (a set-aside file's suffix).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// #EDE-202: where documents set aside at start wait for the shell's toast
/// (hidden: the shell's runtime, the watcher and history never read it).
pub const NOTICES_FILE: &str = ".reset-notices.json";

/// A document set aside at start ([`Runtime::open_with_factory`]): the
/// shell tells the person once, with its toast.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetNotice {
    pub name: String,
    /// The person's file, next to the document: `<name>.express.refused-<version>`
    /// (`<name>.json.refused-<version>` for a JSON document the Express
    /// migration could not read).
    pub backup: String,
}

impl ResetNotice {
    /// The toast's title and description.
    pub fn toast(&self) -> (String, String) {
        (
            format!("Your {} was reset", self.backup.split(".refused-").next().filter(|f| !f.is_empty()).map(str::to_string).unwrap_or_else(|| file_of(&self.name))),
            format!("This version of arcOS refuses it. Your copy is kept as {}.", self.backup),
        )
    }
}

/// `<file>.refused-<version>`, `-2`, `-3`… when that is taken.
fn backup_name(dir: &Path, file: &str) -> String {
    let base = format!("{file}.refused-{VERSION}");
    let mut name = base.clone();
    let mut n = 2;
    while dir.join(&name).exists() {
        name = format!("{base}-{n}");
        n += 1;
    }
    name
}

fn add_notice(dir: &Path, notice: ResetNotice) -> io::Result<()> {
    let path = dir.join(NOTICES_FILE);
    let mut all: Vec<ResetNotice> = fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    all.retain(|n| n.name != notice.name);
    all.push(notice);
    write_atomic(&path, &serde_json::to_vec_pretty(&all).map_err(io::Error::other)?)
}

/// The notices waiting in `dir`, taken: each is handed out once (the
/// shell's start toasts them).
pub fn take_notices(dir: &Path) -> Vec<ResetNotice> {
    let path = dir.join(NOTICES_FILE);
    let Ok(bytes) = fs::read(&path) else { return Vec::new() };
    let _ = fs::remove_file(&path);
    serde_json::from_slice(&bytes).unwrap_or_default()
}

/// The names of the top-level `*.express` documents and the theme (hidden
/// files, editor leftovers and anything that is not a document name are
/// skipped; a `<name>.json` document is no longer read, #EDE-216).
fn names_on_disk(dir: &Path) -> io::Result<Vec<String>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let file = entry.file_name();
        let Some(file) = file.to_str() else { continue };
        if file == THEME_FILE {
            out.push(THEME.to_string());
        } else if let Some(stem) = file.strip_suffix(express::SUFFIX).filter(|s| valid_name(s)) {
            out.push(stem.to_string());
        }
    }
    out.sort();
    Ok(out)
}

fn read(path: &Path) -> io::Result<Seen> {
    match fs::read(path) {
        Ok(bytes) => Ok(Seen::Bytes(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Seen::Missing),
        Err(e) => Err(e),
    }
}

/// Write through a temporary file and a rename, so a reader (the watcher,
/// the shell) never sees half a document.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_file_name(format!(".{}.tmp", path.file_name().and_then(|f| f.to_str()).unwrap_or("exponential-ui")));
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

impl Runtime {
    /// Open (creating it and its git repository if needed) and load `dir`.
    /// The changes are what applied or was refused at start-up.
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<(Runtime, Vec<Change>)> {
        Self::open_with(dir.into(), None, true)
    }

    /// Open with the factory documents in `factory` (#EDE-9): every
    /// `<name>.express` there that the ui directory never had is copied in and
    /// committed as `Factory <name>`, so a fresh account starts with the
    /// shell and a revert always has somewhere to go. One the person never
    /// changed follows a newer factory copy (a package update) the same way.
    pub fn open_with_factory(dir: impl Into<PathBuf>, factory: impl Into<PathBuf>) -> io::Result<(Runtime, Vec<Change>)> {
        Self::open_with(dir.into(), Some(factory.into()), true)
    }

    /// The shell's view: validate, keep the last good version, reload on
    /// change, but never commit (the supervisor owns the history).
    pub fn open_readonly(dir: impl Into<PathBuf>) -> io::Result<(Runtime, Vec<Change>)> {
        Self::open_with(dir.into(), None, false)
    }

    fn open_with(dir: PathBuf, factory: Option<PathBuf>, commits: bool) -> io::Result<(Runtime, Vec<Change>)> {
        fs::create_dir_all(&dir)?;
        let repo = git::Repo::open(&dir)?;
        let mut ui = Runtime {
            dir,
            repo,
            commits,
            factory,
            documents: BTreeMap::new(),
            rejected: BTreeMap::new(),
            theme: eui_core::themes::default_theme(),
            theme_builtin: true,
            theme_rejected: None,
            seen: BTreeMap::new(),
        };
        if ui.commits {
            ui.migrate_json()?;
        }
        if ui.commits {
            ui.drop_unshipped()?;
        }
        let mut changes = Vec::new();
        for name in ui.factory_files()? {
            let file = file_of(&name);
            let on_disk = fs::read(ui.dir.join(&file)).ok();
            if on_disk.is_none() && ui.repo.show_head(&file)?.is_none() {
                changes.extend(ui.restore_factory(&name)?);
            } else if let Some(current) = on_disk {
                // An update (#EDE-34): a document the person never changed
                // (it is what its newest `Factory <name>` commit left)
                // follows the new factory copy, as another such commit. An
                // edited one stays theirs.
                let shipped = ui.factory.as_ref().and_then(|f| fs::read(f.join(&file)).ok());
                if shipped.as_ref().is_some_and(|s| *s != current) && ui.unedited_factory_copy(&name, &current)? {
                    changes.extend(ui.restore_factory(&name)?);
                }
            }
        }
        changes.extend(ui.reload()?);
        if ui.commits && ui.factory.is_some() {
            changes = ui.set_aside_refused(changes)?;
        }
        Ok((ui, changes))
    }

    /// #EDE-34, #EDE-202: whether `current` is a factory copy the person
    /// never changed: what any `Factory <name>` commit left (not only the
    /// newest: a stale copy that still validates must not shadow a newer
    /// factory document for ever), unless the person undid a factory update
    /// (`Undo: Factory <name>` is their choice).
    fn unedited_factory_copy(&self, name: &str, current: &[u8]) -> io::Result<bool> {
        self.unedited_copy_of(&file_of(name), name, current)
    }

    /// [`Self::unedited_factory_copy`] of `file` (the document's `.express`,
    /// or the `.json` it was before #EDE-216).
    fn unedited_copy_of(&self, file: &str, name: &str, current: &[u8]) -> io::Result<bool> {
        let subject = format!("Factory {name}");
        if self.repo.newest_of(&file)?.is_some_and(|c| c.summary == format!("Undo: {subject}")) {
            return Ok(false);
        }
        Ok(self.repo.show_all_at(&file, &subject)?.iter().any(|b| b.as_slice() == current))
    }

    /// #EDE-216: the one-time migration to Express. Every `<name>.json`
    /// document without a `<name>.express` beside it goes, in ONE commit
    /// ([`MIGRATION_MESSAGE`]): a factory copy the person never changed is
    /// dropped (the shipped `.express` takes its place right after, as
    /// `Factory <name>`, so it keeps following factory updates); any other
    /// is decompiled to `<name>.express` ([`express::decompile_document`]);
    /// one that does not convert is set aside as `<name>.json.refused-<version>`
    /// with a [`ResetNotice`]. A `.json` document is never read again.
    fn migrate_json(&mut self) -> io::Result<()> {
        let mut files = Vec::new();
        let mut entries: Vec<String> = fs::read_dir(&self.dir)?
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .collect();
        entries.sort();
        for json_file in entries {
            let Some(name) = json_file.strip_suffix(".json").filter(|s| valid_name(s)).map(str::to_string) else { continue };
            if json_file == THEME_FILE || self.dir.join(file_of(&name)).exists() {
                continue;
            }
            let path = self.dir.join(&json_file);
            let bytes = fs::read(&path)?;
            let shipped = self.factory.as_ref().is_some_and(|f| f.join(file_of(&name)).is_file());
            if shipped && self.unedited_copy_of(&json_file, &name, &bytes)? {
                fs::remove_file(&path)?;
                files.push(json_file);
                continue;
            }
            match doc::parse(&bytes).and_then(|v| express::decompile_document(&name, &v)) {
                Ok(text) => {
                    write_atomic(&self.dir.join(file_of(&name)), text.as_bytes())?;
                    fs::remove_file(&path)?;
                    files.push(json_file);
                    files.push(file_of(&name));
                }
                Err(_) => {
                    let backup = backup_name(&self.dir, &json_file);
                    fs::rename(&path, self.dir.join(&backup))?;
                    files.push(json_file);
                    add_notice(&self.dir, ResetNotice { name, backup })?;
                }
            }
        }
        self.commit_tracked(&files, MIGRATION_MESSAGE)?;
        Ok(())
    }

    /// #EDE-202: a document refused at start whose file is what git holds
    /// (it validated when it was committed: an older release's checks, or
    /// one the person edited then) is refused at every start from now on.
    /// It is set aside as `<name>.express.refused-<version>` next to it, the
    /// factory copy takes its place (one the factory no longer ships is
    /// removed), each a commit, and a [`ResetNotice`] waits for the shell's
    /// toast. A broken edit nobody committed stays the person's to fix.
    fn set_aside_refused(&mut self, changes: Vec<Change>) -> io::Result<Vec<Change>> {
        let shipped = self.factory_names()?;
        let mut out = Vec::new();
        for change in changes {
            let Change::Rejected { name, .. } = &change else {
                out.push(change);
                continue;
            };
            let name = name.clone();
            let file = file_of(&name);
            let path = self.dir.join(&file);
            let disk = fs::read(&path).ok();
            if disk.is_none() || self.repo.show_head(&file)? != disk {
                out.push(change);
                continue;
            }
            let backup = backup_name(&self.dir, &file);
            fs::rename(&path, self.dir.join(&backup))?;
            if shipped.contains(&name) {
                out.extend(self.restore_factory(&name)?);
            } else {
                let commit = self.commit_tracked(std::slice::from_ref(&file), &format!("Set aside {file}: refused by eDE {VERSION}"))?;
                self.reload_names(Some(&name), None)?;
                out.push(Change::Removed { name: name.clone(), commit });
            }
            add_notice(&self.dir, ResetNotice { name, backup })?;
        }
        Ok(out)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The documents the factory directory holds, sorted.
    pub fn factory_names(&self) -> io::Result<Vec<String>> {
        match &self.factory {
            Some(dir) if dir.is_dir() => names_on_disk(dir).map(|names| names.into_iter().filter(|n| n != THEME).collect()),
            _ => Ok(Vec::new()),
        }
    }

    /// #EDE-235: what the factory installs and resets: its documents and,
    /// when it ships one, its `theme.json` (followed like a document: an
    /// unedited copy takes the next release's, an edited one stays theirs).
    /// The supervisor's apply machine keeps to [`Self::factory_names`]: a
    /// theme draws no frame of its own.
    pub fn factory_files(&self) -> io::Result<Vec<String>> {
        let mut names = self.factory_names()?;
        if self.factory.as_ref().is_some_and(|f| f.join(THEME_FILE).is_file()) {
            names.push(THEME.to_string());
        }
        Ok(names)
    }

    /// Put the factory copy of `name` back, as the commit `Factory <name>`
    /// (the apply machine's `factory` effect).
    pub fn restore_factory(&mut self, name: &str) -> io::Result<Vec<Change>> {
        let bytes = self.factory_copy(name)?;
        write_atomic(&self.dir.join(file_of(name)), &bytes)?;
        // This document alone: at an update the others still wait for their
        // own new copy, and are not refused for the one they had.
        self.reload_names(Some(name), Some(&format!("Factory {name}")))
    }

    /// Documents arcOS no longer ships: one the person never changed goes
    /// with them, an edited one stays theirs.
    fn drop_unshipped(&mut self) -> io::Result<()> {
        let shipped = self.factory_files()?;
        if shipped.is_empty() {
            return Ok(());
        }
        for name in names_on_disk(&self.dir)? {
            if shipped.contains(&name) {
                continue;
            }
            let file = file_of(&name);
            let path = self.dir.join(&file);
            if self.unedited_factory_copy(&name, &fs::read(&path)?)? {
                fs::remove_file(&path)?;
                self.commit_tracked(std::slice::from_ref(&file), &format!("Remove {file}: arcOS no longer has it"))?;
            }
        }
        Ok(())
    }

    /// The factory copy of `name` as it ships.
    pub fn factory_copy(&self, name: &str) -> io::Result<Vec<u8>> {
        let Some(factory) = &self.factory else {
            return Err(io::Error::other("no factory directory"));
        };
        let file = file_of(name);
        fs::read(factory.join(&file)).map_err(|e| io::Error::other(format!("factory {file}: {e}")))
    }

    /// `name` alone as it is on disk now (#EDE-137): what [`Self::reload`]
    /// does for one document. A valid edit nobody took in yet is committed
    /// (`Edit <file>`), a broken one refused; the others wait for the watcher.
    pub fn take_in(&mut self, name: &str) -> io::Result<Vec<Change>> {
        self.reload_names(Some(name), None)
    }

    /// The supervisor's own writes (#EDE-137: a rollback, the factory
    /// copy): `bytes` into `name` as the commit `message`, this document
    /// alone. Only its file is committed and reloaded, so another
    /// document's edit landing in the same moment stays for the watcher (an
    /// edit of its own, committed and supervised as one). What the file
    /// holds is taken in first ([`Self::take_in`]): a valid edit stays in
    /// the history; a broken one (never committed) is kept aside as
    /// `.<name>.express.refused`, never lost. The commit; `None` when git held
    /// `bytes` already.
    pub fn put_back(&mut self, name: &str, bytes: &[u8], message: &str) -> io::Result<Option<String>> {
        self.take_in(name)?;
        let file = file_of(name);
        let path = self.dir.join(&file);
        if let Seen::Bytes(disk) = read(&path)? {
            if disk != bytes && self.repo.show_head(&file)?.as_deref() != Some(disk.as_slice()) {
                fs::write(self.dir.join(refused_file(name)), &disk)?;
            }
        }
        write_atomic(&path, bytes)?;
        let commit = self.commit_tracked(&[file], message)?;
        self.reload_names(Some(name), None)?;
        Ok(commit)
    }

    /// `name` as git revision `rev` holds it (`None` when it has none).
    pub fn bytes_at(&self, rev: &str, name: &str) -> io::Result<Option<Vec<u8>>> {
        self.repo.show_at(rev, &file_of(name))
    }

    /// The newest commit of `name` when the file on disk is what git holds
    /// (`None` while it has an uncommitted edit or does not exist).
    pub fn committed(&self, name: &str) -> io::Result<Option<Commit>> {
        let file = file_of(name);
        let Ok(bytes) = fs::read(self.dir.join(&file)) else { return Ok(None) };
        if self.repo.show_head(&file)?.as_deref() != Some(bytes.as_slice()) {
            return Ok(None);
        }
        self.repo.newest_of(&file)
    }

    /// [`Self::committed`], unless the file is its newest factory copy
    /// (#EDE-110: at start, an edit from an earlier run stays a suspect).
    pub fn edited_commit(&self, name: &str) -> io::Result<Option<Commit>> {
        let file = file_of(name);
        let factory = self.repo.show_at_newest(&file, &format!("Factory {name}"))?;
        if factory.is_some() && factory == fs::read(self.dir.join(&file)).ok() {
            return Ok(None);
        }
        self.committed(name)
    }

    /// Every factory document back as it ships, each a commit (#EDE-16:
    /// the restore hotkey; the person's edits stay in the history).
    pub fn reset_to_factory(&mut self) -> io::Result<Vec<Change>> {
        let mut changes = Vec::new();
        for name in self.factory_files()? {
            changes.extend(self.restore_factory(&name)?);
        }
        Ok(changes)
    }

    /// The git commit a document's current file sits in (`None` while it
    /// has an uncommitted edit or does not exist).
    pub fn head(&self) -> io::Result<Option<Commit>> {
        Ok(self.repo.log(1)?.into_iter().next())
    }

    /// Revert `commit` as a new commit (a rollback the person can undo
    /// again) and reload. `None` = nothing to revert (its change is
    /// already undone): nothing changes.
    pub fn revert_commit(&mut self, commit: &str, summary: &str) -> io::Result<Option<(String, Vec<Change>)>> {
        let Some(id) = self.repo.revert(commit, summary)? else { return Ok(None) };
        let changes = self.reload()?;
        Ok(Some((id, changes)))
    }

    /// The digest of `name` as commit `id` (`HEAD`: the newest) holds it,
    /// whatever the file on disk says; `None` when that commit has none.
    pub fn digest_at(&self, id: &str, name: &str) -> io::Result<Option<String>> {
        Ok(self.repo.show_at(id, &file_of(name))?.map(|bytes| digest(&bytes)))
    }

    /// The last good version of `name`.
    pub fn document(&self, name: &str) -> Option<&Document> {
        self.documents.get(name)
    }

    pub fn documents(&self) -> impl Iterator<Item = &Document> {
        self.documents.values()
    }

    /// The theme in effect (the last good `theme.json`, else eUI's default).
    pub fn theme(&self) -> &Arc<ResolvedTheme> {
        &self.theme
    }

    /// Why the file on disk is not what is shown, per document.
    pub fn rejected(&self) -> &BTreeMap<String, Vec<Issue>> {
        &self.rejected
    }

    pub fn theme_rejected(&self) -> Option<&[Issue]> {
        self.theme_rejected.as_deref()
    }

    /// Re-read every file that changed since the last reload, apply what
    /// validates and commit it. Hand edits get the message `Edit <files>`.
    pub fn reload(&mut self) -> io::Result<Vec<Change>> {
        self.reload_with(None)
    }

    fn reload_with(&mut self, message: Option<&str>) -> io::Result<Vec<Change>> {
        self.reload_names(None, message)
    }

    /// [`Self::reload_with`] over every file, or `only` that one.
    fn reload_names(&mut self, only: Option<&str>, message: Option<&str>) -> io::Result<Vec<Change>> {
        let mut names = match only {
            Some(name) => vec![name.to_string()],
            None => names_on_disk(&self.dir)?,
        };
        if only.is_none() {
            for name in self.seen.keys().chain(self.documents.keys()) {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
            if !names.iter().any(|n| n == THEME) {
                names.push(THEME.to_string());
            }
        }
        names.sort();
        names.dedup();

        let mut changes = Vec::new();
        // Files to commit, and the index in `changes` of the change each commit fills in.
        let mut to_commit: Vec<(String, usize)> = Vec::new();
        for name in names {
            let file = file_of(&name);
            let now = read(&self.dir.join(&file))?;
            if self.seen.get(&name) == Some(&now) {
                continue;
            }
            let first = self.seen.insert(name.clone(), now.clone()).is_none();
            let change = if name == THEME { self.load_theme(&now, first)? } else { self.load_document(&name, &now)? };
            if let Some(change) = change {
                if matches!(change, Change::Applied { .. } | Change::Removed { .. } | Change::ThemeApplied { .. }) {
                    to_commit.push((file, changes.len()));
                }
                changes.push(change);
            }
        }

        let files: Vec<String> = to_commit.iter().map(|(f, _)| f.clone()).collect();
        let message = message.map(str::to_string).unwrap_or_else(|| format!("Edit {}", files.join(", ")));
        if !self.commits {
            return Ok(changes);
        }
        let committed = match self.commit_tracked(&files, &message) {
            Ok(committed) => committed,
            Err(e) => {
                // #EDE-153: what could not be committed counts as unread, so
                // the next reload takes it in again; else the edit is lost (no
                // commit, never reported again: nobody supervises it).
                for (_, i) in &to_commit {
                    let name = changes[*i].name().to_string();
                    self.seen.remove(&name);
                }
                return Err(e);
            }
        };
        if let Some(id) = committed {
            for (_, i) in &to_commit {
                if let Change::Applied { commit, .. } | Change::Removed { commit, .. } | Change::ThemeApplied { commit, .. } = &mut changes[*i] {
                    *commit = Some(id.clone());
                }
            }
        }
        Ok(changes)
    }

    /// Commit `files`, leaving out a deleted one git never had.
    fn commit_tracked(&self, files: &[String], message: &str) -> io::Result<Option<String>> {
        let mut tracked = Vec::new();
        for f in files {
            if self.dir.join(f).exists() || self.repo.show_head(f)?.is_some() {
                tracked.push(f.clone());
            }
        }
        self.repo.commit(&tracked, message)
    }

    /// HEAD's version of `file` if it still validates (the last good one
    /// across restarts).
    fn from_head<T>(&self, file: &str, validate: impl Fn(&[u8]) -> Result<T, Vec<Issue>>) -> io::Result<Option<T>> {
        let Some(bytes) = self.repo.show_head(file)? else { return Ok(None) };
        Ok(validate(&bytes).ok())
    }

    fn load_document(&mut self, name: &str, now: &Seen) -> io::Result<Option<Change>> {
        let Seen::Bytes(bytes) = now else {
            self.rejected.remove(name);
            return Ok(self.documents.remove(name).map(|_| Change::Removed { name: name.to_string(), commit: None }));
        };
        match doc::validate_bytes(name, bytes) {
            Ok(mut document) => {
                document.digest = digest(bytes);
                self.rejected.remove(name);
                self.documents.insert(name.to_string(), document);
                Ok(Some(Change::Applied { name: name.to_string(), commit: None }))
            }
            Err(issues) => {
                if !self.documents.contains_key(name) {
                    if let Some(good) = self.from_head(&file_of(name), |b| doc::validate_bytes(name, b))? {
                        self.documents.insert(name.to_string(), good);
                    }
                }
                self.rejected.insert(name.to_string(), issues.clone());
                Ok(Some(Change::Rejected { name: name.to_string(), issues, fallback: self.documents.contains_key(name) }))
            }
        }
    }

    /// `first` = the first reload: no theme.json reports the default.
    fn load_theme(&mut self, now: &Seen, first: bool) -> io::Result<Option<Change>> {
        let Seen::Bytes(bytes) = now else {
            let was_builtin = self.theme_builtin;
            self.theme = eui_core::themes::default_theme();
            self.theme_builtin = true;
            self.theme_rejected = None;
            return Ok((!was_builtin || first).then(|| Change::ThemeApplied { id: self.theme.id.clone(), builtin: true, commit: None }));
        };
        match doc::parse(bytes).and_then(|v| validate_theme(&v)) {
            Ok(theme) => {
                self.theme = theme;
                self.theme_builtin = false;
                self.theme_rejected = None;
                Ok(Some(Change::ThemeApplied { id: self.theme.id.clone(), builtin: false, commit: None }))
            }
            Err(issues) => {
                if self.theme_builtin {
                    if let Some(good) = self.from_head(THEME_FILE, |b| doc::parse(b).and_then(|v| validate_theme(&v)))? {
                        self.theme = good;
                        self.theme_builtin = false;
                    }
                }
                self.theme_rejected = Some(issues.clone());
                Ok(Some(Change::ThemeRejected { issues, fallback: self.theme.id.clone() }))
            }
        }
    }

    /// Validate the Express `source` and, if eui-core accepts it, write
    /// `<name>.express` and commit it with `message`. A refused document
    /// writes nothing.
    pub fn write_express(&mut self, name: &str, source: &str, message: &str) -> Result<Vec<Change>, EditError> {
        if !valid_name(name) {
            return Err(EditError::Name(name.to_string()));
        }
        validate_express(name, source).map_err(EditError::Invalid)?;
        let mut bytes = source.as_bytes().to_vec();
        if !bytes.ends_with(b"\n") {
            bytes.push(b'\n');
        }
        self.write_file(&file_of(name), &bytes, message)
    }

    /// A document in its JSON form (`{surface, root | components, data}`):
    /// validated, written as Express ([`express::decompile_document`]) and
    /// committed like [`Self::write_express`].
    pub fn write(&mut self, name: &str, source: &Value, message: &str) -> Result<Vec<Change>, EditError> {
        if !valid_name(name) {
            return Err(EditError::Name(name.to_string()));
        }
        validate_document(name, source).map_err(EditError::Invalid)?;
        let express = express::decompile_document(name, source).map_err(EditError::Invalid)?;
        self.write_express(name, &express, message)
    }

    /// The same for `theme.json`.
    pub fn write_theme(&mut self, source: &Value, message: &str) -> Result<Vec<Change>, EditError> {
        validate_theme(source).map_err(EditError::Invalid)?;
        let mut bytes = serde_json::to_vec_pretty(source).map_err(io::Error::other)?;
        bytes.push(b'\n');
        self.write_file(THEME_FILE, &bytes, message)
    }

    fn write_file(&mut self, file: &str, bytes: &[u8], message: &str) -> Result<Vec<Change>, EditError> {
        if !self.commits {
            return Err(EditError::Io(io::Error::other("a read-only runtime never writes (the supervisor owns the history)")));
        }
        write_atomic(&self.dir.join(file), bytes)?;
        Ok(self.reload_with(Some(message))?)
    }

    /// Delete `<name>.express` (or the theme: back to the default) as a commit.
    pub fn remove(&mut self, name: &str, message: &str) -> Result<Vec<Change>, EditError> {
        if name != THEME && !valid_name(name) {
            return Err(EditError::Name(name.to_string()));
        }
        match fs::remove_file(self.dir.join(file_of(name))) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        Ok(self.reload_with(Some(message))?)
    }

    /// Throw away the uncommitted (broken) edit of `name`: the file goes
    /// back to the last commit.
    pub fn discard(&mut self, name: &str) -> io::Result<Vec<Change>> {
        self.repo.restore(&file_of(name))?;
        self.reload()
    }

    /// Undo the newest edit: `git revert` it as a new commit (so undo is
    /// itself undoable) and reload. `Ok(None)` when there is nothing left to
    /// undo. Refused while a file that edit touched has an uncommitted
    /// change ([`Self::discard`] it first).
    pub fn undo(&mut self) -> io::Result<Option<(Commit, Vec<Change>)>> {
        let log = self.repo.log(2)?;
        if log.len() < 2 {
            return Ok(None);
        }
        let last = &log[0];
        for file in self.repo.files_of(&last.id)? {
            let disk = read(&self.dir.join(&file))?;
            let head = self.repo.show_head(&file)?.map(Seen::Bytes).unwrap_or(Seen::Missing);
            if disk != head {
                return Err(io::Error::other(format!("{file} has an uncommitted edit; discard it first")));
            }
        }
        let Some(id) = self.repo.revert(&last.id, &last.summary)? else { return Ok(None) };
        let changes = self.reload()?;
        let commit = self.repo.log(1)?.into_iter().next().unwrap_or(Commit { id, summary: String::new(), time: 0 });
        Ok(Some((commit, changes)))
    }

    /// The history, newest first.
    pub fn log(&self, limit: usize) -> io::Result<Vec<Commit>> {
        self.repo.log(limit)
    }
}
