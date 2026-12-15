//! Grants and the stores behind the policy (design v4 §8, #EDE-316).
//!
//! A grant covers one holder, one item, the named operations and one
//! destination kind (for `fill`, one field: the slot the wrapper declared,
//! never a space number, which is assigned per run), for one lifetime:
//!
//! - `once`: the allowance [`crate::policy::Policy::approve`] returns, for
//!   exactly the asked request; never found by a later request, spent by its
//!   one use, unused it ends [`ONCE_TTL`] after the approval. Memory only.
//! - `session`: a session's only; ends when the session tree ends, when the
//!   screen locks, or [`SESSION_TTL`] after it was made, whichever comes
//!   first. Memory only.
//!
//! Lifetimes count on the policy's monotonic tick (`created_tick`), never
//! on the wall clock (`created`, shown and logged only).
//! - `standing`: a package at one hash (its slot), or "always allow" for
//!   agent sessions on one item ([`Holder::AnySession`]). Kept in a
//!   [`GrantStore`]; only the person makes one, on the sealed prompt.
//!
//! Grants are looked up by consumer + item + operation + destination kind
//! (+ field), never taken from a request: holding a grant's id gives
//! nothing. Which space a `fill` may go to is not the grant's: a consumer
//! fills only its own spaces, which the service passes with each call.
//!
//! **Only the policy writes.** Reading a store is public; its mutators take
//! a [`StoreKey`] that only [`crate::policy::Policy`] holds, so code in the
//! broker cannot put a grant or clear a `never` past the prompt and the
//! log. A store is claimed by one policy: [`MemoryGrants`] and
//! [`MemorySettings`] refuse a second claim, and the file stores take an
//! exclusive `flock` on `<file>.lock` when opened, so a second
//! `FileGrants::open` (and with it a second policy over the same files)
//! fails.
//!
//! **The honest limit (design v4 §9).** The file stores here are owned by
//! the person's user (0600). Until agent sessions run in the sandbox of
//! phase 4, any process of that user (an agent session too) can edit them,
//! or delete the lock file under a live policy: add a standing grant, clear
//! a `never`. The policy then only stops agents that use the broker as they
//! were given it. [`GrantStore`] and [`SettingsStore`] are the seam for
//! moving these out of an agent's reach (a store behind the sandbox, or
//! another user's service) without touching the policy.

use std::{
    collections::BTreeSet,
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::{fs::OpenOptionsExt, io::AsRawFd},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::policy::{from_hex, id32, random, ticks, to_hex, Consumer, ConsumerKind, Destination, DestinationKind, ItemRef, Operation, Scope, SessionId, Setting, StoreKey, UnixTime, ONCE_TTL, SESSION_TTL};

id32!(GrantId);

impl GrantId {
    /// A fresh random id.
    pub fn random() -> Option<Self> {
        random().ok().map(Self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lifetime {
    Once,
    Session,
    Standing,
}

/// Who a grant is for.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Holder {
    /// One agent session tree.
    Session { id: SessionId },
    /// One package at one content hash.
    Package { id: String, hash: String },
    Person,
    /// Every agent session: "always allow" on one item, set by the person in
    /// the Keys window (standing only).
    AnySession,
}

impl Holder {
    /// The holder a grant for `consumer` gets.
    pub fn of(consumer: &Consumer) -> Self {
        match consumer.kind() {
            ConsumerKind::Session { id } => Self::Session { id: id.clone() },
            ConsumerKind::Package { id, hash } => Self::Package { id: id.clone(), hash: hash.clone() },
            ConsumerKind::Person => Self::Person,
        }
    }

    pub fn matches(&self, consumer: &Consumer) -> bool {
        match (self, consumer) {
            (Self::AnySession, c) => c.session().is_some(),
            (h, c) => *h == Self::of(c),
        }
    }

    /// The one consumer this holder is, if it is one (the log's lines only:
    /// a holder comes from a store and never becomes a caller).
    pub(crate) fn as_consumer(&self) -> Option<Consumer> {
        match self {
            Self::Session { id } => Some(Consumer::of(ConsumerKind::Session { id: id.clone() })),
            Self::Package { id, hash } => Some(Consumer::of(ConsumerKind::Package { id: id.clone(), hash: hash.clone() })),
            Self::Person => Some(Consumer::of(ConsumerKind::Person)),
            Self::AnySession => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub id: GrantId,
    pub holder: Holder,
    pub item: ItemRef,
    pub operations: BTreeSet<Operation>,
    pub destination: DestinationKind,
    /// The field a `fill` grant types into; `None` for every other kind.
    #[serde(default)]
    pub field: Option<String>,
    pub lifetime: Lifetime,
    /// Wall time it was made (shown and logged).
    pub created: UnixTime,
    /// The policy's tick it was made at: a `once` or `session` grant's
    /// lifetime counts from here. Not kept for a standing grant (0): the tick
    /// restarts at boot and a standing grant does not count on it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub created_tick: u64,
}

impl Grant {
    /// The tick it ends at (`standing`: never).
    pub fn expires_tick(&self) -> Option<u64> {
        match self.lifetime {
            Lifetime::Once => Some(self.created_tick.saturating_add(ticks(ONCE_TTL))),
            Lifetime::Session => Some(self.created_tick.saturating_add(ticks(SESSION_TTL))),
            Lifetime::Standing => None,
        }
    }

    /// Alive at `tick` (a standing grant always is); a tick before it was
    /// made is not.
    pub fn live(&self, tick: u64) -> bool {
        match self.expires_tick() {
            None => true,
            Some(end) => tick >= self.created_tick && tick < end,
        }
    }

    /// It covers this use (ignoring time and settings).
    pub fn covers(&self, consumer: &Consumer, item: &ItemRef, operation: Operation, destination: &Destination) -> bool {
        let shape = match self.lifetime {
            // Only a package or the sessions' rule stand.
            Lifetime::Standing => matches!(self.holder, Holder::Package { .. } | Holder::AnySession),
            // A session grant is a session's.
            Lifetime::Session => matches!(self.holder, Holder::Session { .. }),
            // The sessions' rule is never temporary.
            Lifetime::Once => !matches!(self.holder, Holder::AnySession),
        };
        // A reveal is only ever the person's one approved use.
        let reveal_ok = operation != Operation::Reveal || (self.lifetime == Lifetime::Once && self.holder == Holder::Person);
        let to = match destination {
            Destination::Fill { field, .. } => self.field.as_deref() == Some(field.as_str()),
            _ => self.field.is_none(),
        };
        shape && reveal_ok && to && self.holder.matches(consumer) && self.item == *item && self.operations.contains(&operation) && self.destination == destination.kind() && !operation.is_managing()
    }

    /// The field is there exactly for a `fill` grant.
    pub fn well_formed(&self) -> bool {
        match self.destination {
            DestinationKind::Fill => self.field.as_deref().is_some_and(|f| !f.is_empty()),
            _ => self.field.is_none(),
        }
    }
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// Where the standing grants are kept. Anyone may read; only the holder of
/// the policy's [`StoreKey`] writes.
pub trait GrantStore: Send {
    fn list(&self) -> io::Result<Vec<Grant>>;
    /// The policy takes the store for itself; a second claim fails.
    fn claim(&mut self, key: &StoreKey) -> io::Result<()>;
    fn put(&mut self, key: &StoreKey, grant: Grant) -> io::Result<()>;
    /// True when it was there.
    fn remove(&mut self, key: &StoreKey, id: &GrantId) -> io::Result<bool>;
}

/// Where the item and folder settings are kept; read and write as
/// [`GrantStore`].
pub trait SettingsStore: Send {
    fn get(&self, scope: &Scope) -> io::Result<Option<Setting>>;
    fn all(&self) -> io::Result<Vec<(Scope, Setting)>>;
    fn claim(&mut self, key: &StoreKey) -> io::Result<()>;
    /// `None` clears the scope's own setting (it inherits).
    fn set(&mut self, key: &StoreKey, scope: &Scope, setting: Option<Setting>) -> io::Result<()>;
}

fn poisoned<T>(_: T) -> io::Error {
    io::Error::other("poisoned")
}

fn taken() -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, "another policy holds this store")
}

#[derive(Default)]
struct MemoryGrantsState {
    grants: Vec<Grant>,
    claimed: bool,
}

/// In memory; clones share one list (a test keeps a handle to read it), and
/// one claim.
#[derive(Clone, Default)]
pub struct MemoryGrants(Arc<Mutex<MemoryGrantsState>>);

impl GrantStore for MemoryGrants {
    fn list(&self) -> io::Result<Vec<Grant>> {
        Ok(self.0.lock().map_err(poisoned)?.grants.clone())
    }
    fn claim(&mut self, _: &StoreKey) -> io::Result<()> {
        let mut state = self.0.lock().map_err(poisoned)?;
        if state.claimed {
            return Err(taken());
        }
        state.claimed = true;
        Ok(())
    }
    fn put(&mut self, _: &StoreKey, grant: Grant) -> io::Result<()> {
        self.0.lock().map_err(poisoned)?.grants.push(grant);
        Ok(())
    }
    fn remove(&mut self, _: &StoreKey, id: &GrantId) -> io::Result<bool> {
        let mut state = self.0.lock().map_err(poisoned)?;
        let before = state.grants.len();
        state.grants.retain(|g| g.id != *id);
        Ok(state.grants.len() != before)
    }
}

#[derive(Default)]
struct MemorySettingsState {
    table: Vec<(Scope, Setting)>,
    claimed: bool,
}

/// In memory; clones share one table and one claim.
#[derive(Clone, Default)]
pub struct MemorySettings(Arc<Mutex<MemorySettingsState>>);

impl SettingsStore for MemorySettings {
    fn get(&self, scope: &Scope) -> io::Result<Option<Setting>> {
        Ok(self.0.lock().map_err(poisoned)?.table.iter().find(|(s, _)| s == scope).map(|(_, v)| *v))
    }
    fn all(&self) -> io::Result<Vec<(Scope, Setting)>> {
        Ok(self.0.lock().map_err(poisoned)?.table.clone())
    }
    fn claim(&mut self, _: &StoreKey) -> io::Result<()> {
        let mut state = self.0.lock().map_err(poisoned)?;
        if state.claimed {
            return Err(taken());
        }
        state.claimed = true;
        Ok(())
    }
    fn set(&mut self, _: &StoreKey, scope: &Scope, setting: Option<Setting>) -> io::Result<()> {
        let mut state = self.0.lock().map_err(poisoned)?;
        state.table.retain(|(s, _)| s != scope);
        if let Some(v) = setting {
            state.table.push((scope.clone(), v));
        }
        Ok(())
    }
}

/// An exclusive `flock` on `path` (created 0600, never through a symlink),
/// held while the returned file lives; taken = `WouldBlock`.
pub(crate) fn lock_exclusive(path: &Path) -> io::Result<File> {
    let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(path)?;
    check_private(path, &lock.metadata()?)?;
    // SAFETY: flock on a descriptor this function owns.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(io::Error::new(io::ErrorKind::WouldBlock, format!("{} is held by another writer", path.display())));
    }
    Ok(lock)
}

/// One JSON file: read whole on every call (a revoke counts at once),
/// written to a 0600 temporary file beside it, fsynced and renamed over it.
/// A file that is not ours to trust (a symlink, opened with `O_NOFOLLOW`;
/// not a plain file; open to others) or does not parse is an error, never an
/// empty store. Opening takes the exclusive lock `<file>.lock`.
struct JsonFile {
    path: PathBuf,
    _lock: File,
}

impl JsonFile {
    fn open(path: PathBuf) -> io::Result<Self> {
        let mut lock_name = path.file_name().ok_or_else(|| io::Error::other("no file name"))?.to_os_string();
        lock_name.push(".lock");
        let lock = lock_exclusive(&path.with_file_name(lock_name))?;
        Ok(Self { path, _lock: lock })
    }

    fn load<T: DeserializeOwned + Default>(&self) -> io::Result<T> {
        let mut f = match OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
            Err(e) => return Err(e),
        };
        check_private(&self.path, &f.metadata()?)?;
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes)?;
        serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    fn save<T: Serialize>(&self, value: &T) -> io::Result<()> {
        write_replace(&self.path, &serde_json::to_vec_pretty(value).map_err(io::Error::other)?)
    }
}

/// Writes `bytes` to a 0600 temporary file beside `path`, fsyncs it and
/// renames it over `path`, then fsyncs the folder.
pub(crate) fn write_replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_name().ok_or_else(|| io::Error::other("no file name"))?.to_string_lossy().into_owned();
    let tmp = dir.join(format!(".{name}.{}.tmp", &to_hex(&random().map_err(|_| io::Error::other("no entropy"))?)[..16]));
    let result = (|| {
        let mut f = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        File::open(dir)?.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub(crate) fn check_private(path: &Path, meta: &fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    if !meta.file_type().is_file() {
        return Err(io::Error::other(format!("{} is not a plain file", path.display())));
    }
    if meta.mode() & 0o077 != 0 {
        return Err(io::Error::other(format!("{} is readable or writable by others", path.display())));
    }
    Ok(())
}

/// The standing grants in a JSON file (see the module docs for its limit).
pub struct FileGrants(JsonFile);

impl FileGrants {
    /// Opens the store and takes its lock; a second open fails.
    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self(JsonFile::open(path.into())?))
    }
}

impl GrantStore for FileGrants {
    fn list(&self) -> io::Result<Vec<Grant>> {
        let grants: Vec<Grant> = self.0.load()?;
        // A grant in the file that could never have been made is refused.
        if grants.iter().any(|g| g.lifetime != Lifetime::Standing || !matches!(g.holder, Holder::Package { .. } | Holder::AnySession) || !g.well_formed()) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "a grant the policy could not have made in the standing store"));
        }
        Ok(grants)
    }
    fn claim(&mut self, _: &StoreKey) -> io::Result<()> {
        // The lock was taken at open.
        Ok(())
    }
    fn put(&mut self, _: &StoreKey, grant: Grant) -> io::Result<()> {
        let mut grants = self.list()?;
        grants.retain(|g| g.id != grant.id);
        grants.push(grant);
        self.0.save(&grants)
    }
    fn remove(&mut self, _: &StoreKey, id: &GrantId) -> io::Result<bool> {
        let mut grants = self.list()?;
        let before = grants.len();
        grants.retain(|g| g.id != *id);
        if grants.len() == before {
            return Ok(false);
        }
        self.0.save(&grants)?;
        Ok(true)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingRow {
    scope: Scope,
    setting: Setting,
}

/// The settings in a JSON file (see the module docs for its limit).
pub struct FileSettings(JsonFile);

impl FileSettings {
    /// Opens the store and takes its lock; a second open fails.
    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self(JsonFile::open(path.into())?))
    }
}

impl SettingsStore for FileSettings {
    fn get(&self, scope: &Scope) -> io::Result<Option<Setting>> {
        Ok(self.all()?.into_iter().find(|(s, _)| s == scope).map(|(_, v)| v))
    }
    fn all(&self) -> io::Result<Vec<(Scope, Setting)>> {
        let rows: Vec<SettingRow> = self.0.load()?;
        Ok(rows.into_iter().map(|r| (r.scope, r.setting)).collect())
    }
    fn claim(&mut self, _: &StoreKey) -> io::Result<()> {
        Ok(())
    }
    fn set(&mut self, _: &StoreKey, scope: &Scope, setting: Option<Setting>) -> io::Result<()> {
        let mut rows: Vec<SettingRow> = self.0.load()?;
        rows.retain(|r| r.scope != *scope);
        if let Some(setting) = setting {
            rows.push(SettingRow { scope: scope.clone(), setting });
        }
        self.0.save(&rows)
    }
}
