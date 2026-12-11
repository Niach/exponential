//! The Local desktops of a machine: `desktops.json` in the index directory
//! ([`machine_root`]), one entry per desktop with
//! its name, when it was made, and after Share as a team which team it
//! became (its file is then archived for `ARCHIVE_DAYS`, #EDE-57). Each
//! desktop owns `desktops/<id>/`: `local.sqlite` (the store), `blobs/` and
//! `desktop.json` (the sidecar: the identity, the device id, what the shapes
//! leave out). A machine always has one desktop: the first open makes
//! `Local`.
//!
//! #EDE-65: ONE index per machine, [`machine_root`] (the IDE's data
//! directory), for the IDE and eDE alike, so eDE's switcher and the IDE
//! name the same desktops.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::blobs::FsBlobStore;
use crate::executor::LocalExecutor;
use crate::identity::LocalIdentity;
use crate::parity;
use crate::store::LocalStore;
use crate::time;

/// How long an archived desktop's files stay after a Share (the plan's 30 days).
pub const ARCHIVE_DAYS: i64 = 30;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedAs {
    pub account: String,
    pub team_id: String,
    pub slug: String,
    pub shared_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopEntry {
    pub id: String,
    pub name: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_as: Option<SharedAs>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DesktopsFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    current: Option<String>,
    #[serde(default)]
    desktops: Vec<DesktopEntry>,
}

/// A desktop's sidecar: what the synced shapes do not carry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopMeta {
    pub identity: LocalIdentity,
    pub device_id: String,
    #[serde(default)]
    pub prompt_bodies: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub agent_instructions: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub agent_prompt: String,
    /// #EXP-1727: folders on this machine linked as the desktop's
    /// repositories (a board's `repository_id` names one).
    #[serde(default)]
    pub repositories: Vec<LocalRepository>,
    /// #EXP-1799: the desktop's issue trash (issue-lifecycle.json `trash`):
    /// a trashed issue's row and its children, out of the synced tables so
    /// every read hides them, until a restore puts them back or a purge
    /// drops them. An older sidecar without it reads as an empty trash.
    #[serde(default)]
    pub issue_trash: Vec<TrashedIssue>,
    /// F21 (#FEED-237): `sessions.send`'s idempotency keys with the message
    /// each stored (the server's server-only `messages.client_message_id`),
    /// oldest first, the newest [`CLIENT_MESSAGES_KEPT`] kept.
    #[serde(default)]
    pub client_messages: Vec<ClientMessage>,
}

/// How many `clientMessageId`s a desktop remembers (a retry comes within
/// minutes or one restart of its send).
pub const CLIENT_MESSAGES_KEPT: usize = 500;

/// F21: one send's idempotency key and the message it stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientMessage {
    pub client_message_id: String,
    pub message_id: String,
}

/// #EXP-1799: one issue in a Local desktop's trash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedIssue {
    /// The issue row as it left the store, plus `deleted_at`, `deleted_by`
    /// and `deleted_by_agent_id`.
    pub issue: Map<String, Value>,
    /// Its child rows by table, as they left the store.
    #[serde(default)]
    pub children: std::collections::BTreeMap<String, Vec<Map<String, Value>>>,
}

impl TrashedIssue {
    pub fn id(&self) -> &str {
        self.issue.get("id").and_then(Value::as_str).unwrap_or("")
    }

    pub fn deleted_at(&self) -> Option<&str> {
        self.issue.get("deleted_at").and_then(Value::as_str)
    }
}

/// A git working copy on disk, a Local desktop's repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalRepository {
    pub id: String,
    /// The folder's name, what the screens show where an instance shows `owner/name`.
    pub name: String,
    pub path: std::path::PathBuf,
    pub default_branch: String,
}

pub struct Desktops {
    root: PathBuf,
    file: DesktopsFile,
}

/// #EDE-65: the machine's one Local desktops index (the IDE's data
/// directory, `EXP_DATA_DIR` honoured), what the IDE and eDE both open.
pub fn machine_root() -> PathBuf {
    api::default_data_dir().join("desktops")
}

/// eDE's config directory (`compositor.toml`, the session pick); its
/// `desktops.json` from before #EDE-65 is no longer read (#EXP-2708).
pub fn ede_legacy_root() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| std::env::var_os("HOME").filter(|v| !v.is_empty()).map(|h| PathBuf::from(h).join(".config")))?;
    Some(config.join("exponential-desktop"))
}

impl Desktops {
    /// Opens the index under `root`, making the first desktop when there is none.
    pub fn open(root: impl Into<PathBuf>) -> std::io::Result<Self> {
        let root = root.into();
        std::fs::create_dir_all(&root)?;
        let lock = Self::lock(&root)?;
        let mut file = Self::read(&root).unwrap_or_default();
        Self::settle(&mut file);
        Self::write(&root, &file)?;
        drop(lock);
        Ok(Self { root, file })
    }

    /// The index's lock: every write is a read-modify-write under it, so the
    /// IDE and eDE never drop each other's desktops.
    fn lock(root: &Path) -> std::io::Result<std::fs::File> {
        let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(root.join("desktops.lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    fn read(root: &Path) -> Option<DesktopsFile> {
        std::fs::read_to_string(root.join("desktops.json")).ok().and_then(|t| serde_json::from_str(&t).ok())
    }

    fn write(root: &Path, file: &DesktopsFile) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(file).map_err(std::io::Error::other)?;
        let staging = root.join("desktops.json.tmp");
        std::fs::write(&staging, text)?;
        std::fs::rename(staging, root.join("desktops.json"))
    }

    /// One desktop at least, a current one among the active.
    fn settle(file: &mut DesktopsFile) {
        if file.desktops.iter().all(|d| d.archived_at.is_some()) {
            let entry = DesktopEntry { id: uuid::Uuid::new_v4().to_string(), name: "Local".to_string(), created_at: time::now(), archived_at: None, shared_as: None };
            file.current = Some(entry.id.clone());
            file.desktops.push(entry);
        }
        if file.current.as_ref().and_then(|c| file.desktops.iter().find(|d| &d.id == c && d.archived_at.is_none())).is_none() {
            file.current = file.desktops.iter().find(|d| d.archived_at.is_none()).map(|d| d.id.clone());
        }
        file.version = 1;
    }

    /// A change against the index on disk (another process may have written since).
    fn update<R>(&mut self, change: impl FnOnce(&mut DesktopsFile) -> R) -> std::io::Result<R> {
        let lock = Self::lock(&self.root)?;
        if let Some(file) = Self::read(&self.root) {
            self.file = file;
        }
        let out = change(&mut self.file);
        Self::settle(&mut self.file);
        Self::write(&self.root, &self.file)?;
        drop(lock);
        Ok(out)
    }

    /// Re-reads the index (the other app may have made, renamed or switched one).
    pub fn reload(&mut self) {
        if let Some(mut file) = Self::read(&self.root) {
            Self::settle(&mut file);
            self.file = file;
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Every desktop, the archived ones included.
    pub fn all(&self) -> &[DesktopEntry] {
        &self.file.desktops
    }

    /// The desktops the switcher lists (not archived).
    pub fn active(&self) -> Vec<&DesktopEntry> {
        self.file.desktops.iter().filter(|d| d.archived_at.is_none()).collect()
    }

    pub fn get(&self, id: &str) -> Option<&DesktopEntry> {
        self.file.desktops.iter().find(|d| d.id == id)
    }

    /// The current desktop's id (always one of the active ones).
    pub fn current(&self) -> Option<&str> {
        self.file.current.as_deref()
    }

    pub fn set_current(&mut self, id: &str) -> std::io::Result<bool> {
        self.update(|file| {
            let active = file.desktops.iter().any(|d| d.id == id && d.archived_at.is_none());
            if active {
                file.current = Some(id.to_string());
            }
            active
        })
    }

    /// A new desktop, current at once.
    pub fn create(&mut self, name: &str) -> std::io::Result<DesktopEntry> {
        let name = name.trim();
        let entry = DesktopEntry { id: uuid::Uuid::new_v4().to_string(), name: if name.is_empty() { "Local".to_string() } else { name.to_string() }, created_at: time::now(), archived_at: None, shared_as: None };
        self.update(|file| {
            file.desktops.push(entry.clone());
            file.current = Some(entry.id.clone());
        })?;
        Ok(entry)
    }

    pub fn rename(&mut self, id: &str, name: &str) -> std::io::Result<bool> {
        self.update(|file| {
            let Some(entry) = file.desktops.iter_mut().find(|d| d.id == id) else { return false };
            entry.name = name.trim().to_string();
            true
        })
    }

    /// After Share as a team (#EDE-57): the desktop becomes the team, its
    /// files stay `ARCHIVE_DAYS` ([`Self::purge_expired`]).
    pub fn archive(&mut self, id: &str, shared_as: Option<SharedAs>) -> std::io::Result<bool> {
        let now = time::now();
        self.update(|file| {
            let Some(entry) = file.desktops.iter_mut().find(|d| d.id == id) else { return false };
            entry.archived_at = Some(now);
            entry.shared_as = shared_as;
            if file.current.as_deref() == Some(id) {
                file.current = file.desktops.iter().find(|d| d.archived_at.is_none()).map(|d| d.id.clone());
            }
            true
        })
    }

    /// Deletes the files of desktops archived more than `ARCHIVE_DAYS` ago.
    pub fn purge_expired(&mut self, now_ms: i64) -> std::io::Result<Vec<String>> {
        let cutoff = now_ms - ARCHIVE_DAYS * 24 * 60 * 60 * 1000;
        let expired = self.update(|file| {
            let expired: Vec<String> = file.desktops.iter().filter(|d| d.archived_at.as_deref().and_then(domain::instant::parse_instant).is_some_and(|at| at < cutoff)).map(|d| d.id.clone()).collect();
            file.desktops.retain(|d| !expired.contains(&d.id));
            expired
        })?;
        for id in &expired {
            let _ = std::fs::remove_dir_all(self.desktop_dir(id));
        }
        Ok(expired)
    }

    pub fn desktop_dir(&self, id: &str) -> PathBuf {
        self.root.join("desktops").join(id)
    }

    /// Opens a desktop: its store (seeded on first open), identity, blobs
    /// and executor.
    pub fn open_desktop(&self, id: &str) -> Result<LocalDesktop, String> {
        let entry = self.get(id).ok_or_else(|| format!("no desktop {id}"))?.clone();
        LocalDesktop::open(self.desktop_dir(id), entry)
    }
}

/// An opened Local desktop.
pub struct LocalDesktop {
    pub entry: DesktopEntry,
    pub dir: PathBuf,
    pub store: Arc<LocalStore>,
    pub blobs: FsBlobStore,
    pub executor: Arc<LocalExecutor>,
}

impl LocalDesktop {
    pub fn open(dir: PathBuf, entry: DesktopEntry) -> Result<Self, String> {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let meta_path = dir.join("desktop.json");
        let fresh = !meta_path.exists();
        let meta: DesktopMeta = if fresh {
            DesktopMeta { identity: LocalIdentity::for_machine(), device_id: format!("local-{}", &entry.id[..entry.id.len().min(8)]), prompt_bodies: Default::default(), agent_instructions: Default::default(), agent_prompt: String::new(), repositories: Vec::new(), issue_trash: Vec::new(), client_messages: Vec::new() }
        } else {
            let text = std::fs::read_to_string(&meta_path).map_err(|e| e.to_string())?;
            serde_json::from_str(&text).map_err(|e| format!("desktop.json: {e}"))?
        };
        let store = Arc::new(LocalStore::open(&dir.join("local.sqlite")).map_err(|e| e.to_string())?);
        if store.rows("teams")?.is_empty() {
            let now = time::now();
            let mut ids = std::iter::repeat_with(|| uuid::Uuid::new_v4().to_string());
            for (table, row) in parity::seed_rows(&entry.id, &entry.name, &meta.identity, &now, &mut || ids.next().unwrap()) {
                store.write(table, row)?;
            }
        }
        // Round 9 §14.1: this store's apps and cards at A2UI 1.0, once.
        if let Err(error) = crate::a2ui10::upgrade_once(&store, &dir) {
            log::error!("[elocal] the A2UI 1.0 pass failed for {}: {error}", dir.display());
        }
        if fresh {
            std::fs::write(&meta_path, serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        }
        let blobs = FsBlobStore::new(dir.join("blobs"));
        let executor = Arc::new(LocalExecutor::new(store.clone(), blobs.clone(), meta, meta_path, entry.id.clone()));
        // #EXP-1799: the trash sweep, as the server's watchdog runs it.
        executor.purge_due_issues(jiff::Timestamp::now().as_millisecond());
        Ok(Self { entry, dir, store, blobs, executor })
    }

    /// The desktop's team row (the switcher's name comes from the index, the
    /// store's row follows a rename through `teams.update`).
    pub fn team(&self) -> Option<Map<String, Value>> {
        self.store.rows("teams").ok()?.into_iter().next()
    }

    /// A client over this desktop.
    pub fn client(&self) -> api::TrpcClient {
        api::TrpcClient::with_transport(self.executor.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_always_has_one_desktop_and_switches() {
        let dir = tempfile::tempdir().unwrap();
        let mut desktops = Desktops::open(dir.path()).unwrap();
        assert_eq!(desktops.active().len(), 1);
        let first = desktops.current().unwrap().to_string();
        let second = desktops.create("Work").unwrap();
        assert_eq!(desktops.current(), Some(second.id.as_str()));
        assert!(desktops.set_current(&first).unwrap());
        assert!(!desktops.set_current("nope").unwrap());
        assert!(desktops.archive(&first, Some(SharedAs { account: "a".into(), team_id: "t".into(), slug: "s".into(), shared_at: time::now() })).unwrap());
        assert_eq!(desktops.current(), Some(second.id.as_str()));
        assert_eq!(desktops.active().len(), 1);
        let reopened = Desktops::open(dir.path()).unwrap();
        assert_eq!(reopened.all().len(), 2);
        assert_eq!(reopened.current(), Some(second.id.as_str()));
        // Nothing expires before ARCHIVE_DAYS; after, the files go.
        let mut again = Desktops::open(dir.path()).unwrap();
        let now = jiff::Timestamp::now().as_millisecond();
        assert!(again.purge_expired(now).unwrap().is_empty());
        assert_eq!(again.purge_expired(now + (ARCHIVE_DAYS + 1) * 86_400_000).unwrap(), vec![first.clone()]);
        assert_eq!(again.all().len(), 1);
    }

    #[test]
    fn an_opened_desktop_is_seeded_once() {
        let dir = tempfile::tempdir().unwrap();
        let desktops = Desktops::open(dir.path()).unwrap();
        let id = desktops.current().unwrap().to_string();
        let desktop = desktops.open_desktop(&id).unwrap();
        assert_eq!(desktop.store.rows("issue_statuses").unwrap().len(), 6);
        assert_eq!(desktop.store.rows("boards").unwrap().len(), 1);
        assert_eq!(desktop.team().unwrap()["id"], serde_json::json!(id));
        drop(desktop);
        let again = desktops.open_desktop(&id).unwrap();
        assert_eq!(again.store.rows("issue_statuses").unwrap().len(), 6);
        assert_eq!(again.executor.identity().email, LocalIdentity::for_machine().email);
    }

    #[test]
    fn two_apps_on_one_index_never_drop_each_others_desktops() {
        let dir = tempfile::tempdir().unwrap();
        let mut ide = Desktops::open(dir.path()).unwrap();
        let mut ede = Desktops::open(dir.path()).unwrap();
        let first = ide.current().unwrap().to_string();
        let work = ide.create("Work").unwrap();
        // eDE's copy predates Work; its write keeps it.
        assert!(ede.set_current(&first).unwrap());
        assert!(ede.get(&work.id).is_some());
        let reopened = Desktops::open(dir.path()).unwrap();
        assert_eq!(reopened.active().len(), 2);
        assert_eq!(reopened.current(), Some(first.as_str()));
        // A reload sees the other app's rename.
        ede.rename(&work.id, "Office").unwrap();
        ide.reload();
        assert_eq!(ide.get(&work.id).unwrap().name, "Office");
        assert_eq!(ide.current(), Some(first.as_str()));
    }
}
