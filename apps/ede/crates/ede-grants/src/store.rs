//! The store: `<dir>/<uid>`, one JSON [`Document`] per person, written by
//! root alone. Every path component is opened without following a link,
//! the directory must be its owner's alone, a write goes to a new file in
//! the same directory and is renamed over (a link at the name is replaced,
//! never followed), and every change holds the directory's lock, so the
//! service and the person's helper never write over each other. A read
//! that fails (a missing directory, a file that is not root's, not ours,
//! too large, not a document) is an error: the compositor fails closed.

use std::{
    ffi::CString,
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::Path,
};

use serde::{Deserialize, Serialize};

use crate::{App, Permission, State};

/// The document's version.
pub const VERSION: u32 = 1;
/// At most this many entries (every unsigned program the person allowed
/// is one): a grant beyond it is refused.
pub const MAX_ENTRIES: usize = 256;
/// A document is never larger.
pub const MAX_BYTES: u64 = 128 * 1024;

/// One person's grants.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub version: u32,
    pub entries: Vec<Entry>,
}

/// One app's state for one permission.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub app: App,
    pub permission: Permission,
    pub state: State,
    /// The id of the key the app's release was signed with (a signed
    /// app's grant only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The release floor the grant was given under (a signed app's only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<String>,
    /// #EDE-327 (M5): the server the CLI was connected to when asked, as
    /// Settings shows it (never part of the identity: the app id is).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The address the server answered for the CLI's token when the
    /// person was asked, as Settings shows it (display only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// When (Unix seconds).
    pub at: u64,
}

impl Document {
    /// `app`'s state for `permission`; `None` = never asked.
    pub fn state(&self, app: &App, permission: Permission) -> Option<&Entry> {
        self.entries.iter().find(|e| &e.app == app && e.permission == permission)
    }

    /// Sets `entry`, replacing `app`'s for that permission (a withdraw
    /// keeps the host it was shown with).
    pub fn set(&mut self, mut entry: Entry) -> Result<(), String> {
        match self.entries.iter().position(|e| e.app == entry.app && e.permission == entry.permission) {
            Some(at) => {
                if entry.host.is_none() {
                    entry.host = self.entries[at].host.take();
                }
                if entry.email.is_none() {
                    entry.email = self.entries[at].email.take();
                }
                self.entries[at] = entry
            }
            None if self.entries.len() >= MAX_ENTRIES => return Err("too many apps are kept".into()),
            None => self.entries.push(entry),
        }
        Ok(())
    }

    /// Removes `app`'s entry for `permission` (never asked again).
    pub fn forget(&mut self, app: &App, permission: Permission) {
        self.entries.retain(|e| !(&e.app == app && e.permission == permission));
    }
}

/// A key id: 16 hex digits (minisign's).
pub fn valid_key(key: &str) -> bool {
    key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A release floor: `major.minor.patch`, digits only.
pub fn valid_floor(floor: &str) -> bool {
    let parts: Vec<&str> = floor.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit()))
}

/// `uid`'s document in `dir` (owned by `owner`, root; a test's runner).
/// No file = an empty document; anything else that is not a document of
/// ours is an error.
pub fn read(dir: &Path, owner: u32, uid: u32) -> Result<Document, String> {
    let fd = open_store(dir, owner)?;
    read_at(&fd, owner, uid)
}

fn read_at(dir: &OwnedFd, owner: u32, uid: u32) -> Result<Document, String> {
    let doc: Document = read_named(dir, owner, &uid.to_string())?.unwrap_or(Document { version: VERSION, entries: Vec::new() });
    if doc.version != VERSION || doc.entries.len() > MAX_ENTRIES {
        return Err(format!("the grants of {uid}: not version {VERSION}"));
    }
    Ok(doc)
}

/// The document `name` in `dir`, `owner`'s and nobody else's to write:
/// `None` when there is none.
pub(crate) fn read_named<T: serde::de::DeserializeOwned>(dir: &OwnedFd, owner: u32, name: &str) -> Result<Option<T>, String> {
    let c = CString::new(name).map_err(|_| "a NUL in a name".to_string())?;
    // Safety: `dir` is an open directory; O_NOFOLLOW: a link is an error.
    let raw = unsafe { libc::openat(dir.as_raw_fd(), c.as_ptr(), libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK) };
    if raw < 0 {
        let e = std::io::Error::last_os_error();
        return if e.kind() == std::io::ErrorKind::NotFound { Ok(None) } else { Err(format!("{name}: {e}")) };
    }
    // Safety: ours from here.
    let file = unsafe { std::fs::File::from_raw_fd(raw) };
    let meta = file.metadata().map_err(|e| e.to_string())?;
    use std::os::unix::fs::MetadataExt;
    if !meta.is_file() || meta.uid() != owner || meta.mode() & 0o022 != 0 || meta.len() > MAX_BYTES {
        return Err(format!("{name} is not root's document"));
    }
    let mut text = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut text).map_err(|e| e.to_string())?;
    serde_json::from_slice(&text).map(Some).map_err(|e| format!("{name}: {e}"))
}

/// Changes `uid`'s document in `dir` with `change`, under the directory's
/// lock, and writes it back atomically.
pub fn update<T>(dir: &Path, owner: u32, uid: u32, change: impl FnOnce(&mut Document) -> Result<T, String>) -> Result<T, String> {
    let fd = open_store(dir, owner)?;
    // Safety: our open directory; flock on a directory is the whole store's lock.
    if unsafe { libc::flock(fd.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(format!("locking the grants: {}", std::io::Error::last_os_error()));
    }
    let mut doc = read_at(&fd, owner, uid)?;
    let out = change(&mut doc)?;
    doc.version = VERSION;
    write_named(&fd, &uid.to_string(), &doc)?;
    Ok(out)
}

/// Writes `doc` as `name` in `dir`: a new file renamed over.
pub(crate) fn write_named<T: Serialize>(dir: &OwnedFd, name: &str, doc: &T) -> Result<(), String> {
    let text = serde_json::to_vec_pretty(doc).map_err(|e| e.to_string())?;
    if text.len() as u64 > MAX_BYTES {
        return Err(format!("{name} would be too large"));
    }
    let tmp = CString::new(format!(".{name}.{}.tmp", std::process::id())).map_err(|_| "a NUL in a name".to_string())?;
    let name = CString::new(name).map_err(|_| "a NUL in a name".to_string())?;
    // A stale one of ours (a crash) goes; anything else at that name too.
    // Safety: our directory, C strings.
    unsafe { libc::unlinkat(dir.as_raw_fd(), tmp.as_ptr(), 0) };
    // Safety: O_EXCL + O_NOFOLLOW: a new regular file or nothing.
    let raw = unsafe { libc::openat(dir.as_raw_fd(), tmp.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600 as libc::c_uint) };
    if raw < 0 {
        return Err(format!("writing {}: {}", name.to_string_lossy(), std::io::Error::last_os_error()));
    }
    // Safety: ours from here.
    let mut file = unsafe { std::fs::File::from_raw_fd(raw) };
    let written = (|| {
        // Safety: the file's descriptor (the umask may have cut the mode).
        if unsafe { libc::fchmod(raw, 0o600) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        file.write_all(&text)?;
        file.write_all(b"\n")?;
        file.sync_all()
    })();
    drop(file);
    // Safety: renameat replaces what is at `name` (a link too), never follows it.
    let renamed = written.and_then(|()| match unsafe { libc::renameat(dir.as_raw_fd(), tmp.as_ptr(), dir.as_raw_fd(), name.as_ptr()) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    });
    if let Err(e) = renamed {
        // Safety: as above.
        unsafe { libc::unlinkat(dir.as_raw_fd(), tmp.as_ptr(), 0) };
        return Err(format!("writing {}: {e}", name.to_string_lossy()));
    }
    // Safety: ours and open.
    unsafe { libc::fsync(dir.as_raw_fd()) };
    Ok(())
}

/// `dir`, checked to be `owner`'s directory nobody else may write.
pub fn open_store(dir: &Path, owner: u32) -> Result<OwnedFd, String> {
    let fd = open_dir(dir)?;
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // Safety: our open descriptor; st a valid buffer.
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 {
        return Err(format!("{}: {}", dir.display(), std::io::Error::last_os_error()));
    }
    if st.st_mode & libc::S_IFMT != libc::S_IFDIR || st.st_uid != owner || st.st_mode & 0o022 != 0 {
        return Err(format!("{} is not root's alone", dir.display()));
    }
    Ok(fd)
}

/// `dir`, absolute, opened one component at a time from `/`, none of them
/// a link.
pub fn open_dir(dir: &Path) -> Result<OwnedFd, String> {
    if !dir.is_absolute() {
        return Err(format!("{} is not absolute", dir.display()));
    }
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // Safety: a C string literal.
    let root = unsafe { libc::open(c"/".as_ptr(), flags) };
    if root < 0 {
        return Err(format!("/: {}", std::io::Error::last_os_error()));
    }
    // Safety: a new descriptor, ours.
    let mut at = unsafe { OwnedFd::from_raw_fd(root) };
    for part in dir.components().skip(1) {
        let std::path::Component::Normal(part) = part else { return Err(format!("{}: not a plain path", dir.display())) };
        let part = CString::new(part.as_bytes()).map_err(|_| format!("{}: a NUL in it", dir.display()))?;
        // Safety: `at` is an open directory; part a C string.
        let next = unsafe { libc::openat(at.as_raw_fd(), part.as_ptr(), flags) };
        if next < 0 {
            return Err(format!("{}: {}", dir.display(), std::io::Error::last_os_error()));
        }
        // Safety: as above.
        at = unsafe { OwnedFd::from_raw_fd(next) };
    }
    Ok(at)
}

/// Seconds since the epoch.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    pub fn me() -> u32 {
        // Safety: no preconditions.
        unsafe { libc::geteuid() }
    }

    /// A temporary directory, 0755, removed on drop.
    pub struct Dir(pub std::path::PathBuf);
    impl Dir {
        pub fn new() -> Dir {
            use std::sync::atomic::{AtomicU32, Ordering};
            static N: AtomicU32 = AtomicU32::new(0);
            let p = std::env::temp_dir().join(format!("ede-grants-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir_all(&p).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            Dir(p)
        }
        pub fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn cli() -> App {
        App::cli("0123456789abcdef0123456789abcdef").unwrap()
    }

    fn granted(app: App, permission: Permission) -> Entry {
        Entry { app, permission, state: State::Granted, key: Some("0123456789ABCDEF".into()), floor: Some("0.14.211".into()), host: None, email: None, at: 1 }
    }

    #[test]
    fn a_grant_is_kept_per_app_and_permission() {
        let dir = Dir::new();
        assert_eq!(read(dir.path(), me(), 1000).unwrap().entries, vec![], "never asked: empty");
        update(dir.path(), me(), 1000, |d| d.set(granted(cli(), Permission::ComputerUse))).unwrap();
        update(dir.path(), me(), 1000, |d| d.set(Entry { state: State::Denied, key: None, floor: None, ..granted(cli(), Permission::ScreenMemoryRead) })).unwrap();
        let doc = read(dir.path(), me(), 1000).unwrap();
        assert_eq!(doc.state(&cli(), Permission::ComputerUse).map(|e| e.state), Some(State::Granted));
        assert_eq!(doc.state(&cli(), Permission::ScreenMemoryRead).map(|e| e.state), Some(State::Denied));
        assert_eq!(doc.state(&cli(), Permission::VoiceScreenRead), None);
        assert!(read(dir.path(), me(), 1001).unwrap().entries.is_empty(), "another person's is theirs");
        let meta = std::fs::symlink_metadata(dir.path().join("1000")).unwrap();
        assert!(meta.is_file() && meta.mode() & 0o7777 == 0o600, "root's alone");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no temporary file left");
        update(dir.path(), me(), 1000, |d| {
            d.forget(&cli(), Permission::ComputerUse);
            Ok(())
        })
        .unwrap();
        assert_eq!(read(dir.path(), me(), 1000).unwrap().state(&cli(), Permission::ComputerUse), None);
    }

    #[test]
    fn reads_fail_closed() {
        let dir = Dir::new();
        std::fs::write(dir.path().join("1000"), b"not json").unwrap();
        assert!(read(dir.path(), me(), 1000).is_err(), "not a document");
        std::fs::write(dir.path().join("1000"), br#"{"version":1,"entries":[{"app":"evil","permission":"computerUse","state":"granted","at":1}]}"#).unwrap();
        assert!(read(dir.path(), me(), 1000).is_err(), "an app id that is none");
        std::fs::write(dir.path().join("1000"), br#"{"version":2,"entries":[]}"#).unwrap();
        assert!(read(dir.path(), me(), 1000).is_err(), "another version");
        std::fs::write(dir.path().join("1000"), br#"{"version":1,"entries":[],"extra":1}"#).unwrap();
        assert!(read(dir.path(), me(), 1000).is_err(), "unknown fields");
        std::fs::write(dir.path().join("1000"), br#"{"version":1,"entries":[]}"#).unwrap();
        std::fs::set_permissions(dir.path().join("1000"), std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(read(dir.path(), me(), 1000).is_err(), "others may write it");
        assert!(read(dir.path(), me().wrapping_add(1), 1000).is_err(), "not the owner's store");
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(read(dir.path(), me(), 1000).is_err(), "a store others may write");
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(read(Path::new("/nonexistent-ede-grants"), me(), 1000).is_err(), "no store");
    }

    #[test]
    fn links_are_replaced_or_refused_never_followed() {
        let dir = Dir::new();
        let elsewhere = Dir::new();
        let victim = elsewhere.path().join("victim");
        std::fs::write(&victim, b"keep").unwrap();
        std::os::unix::fs::symlink(&victim, dir.path().join("1000")).unwrap();
        assert!(read(dir.path(), me(), 1000).is_err(), "a link is not read");
        let link = elsewhere.path().join("store");
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        assert!(update(&link, me(), 1000, |_| Ok(())).is_err(), "the store through a link");
        std::fs::remove_file(dir.path().join("1000")).unwrap();
        std::os::unix::fs::symlink(&victim, dir.path().join("1000")).unwrap();
        // update reads first: a link is refused, nothing written.
        assert!(update(dir.path(), me(), 1000, |d| d.set(granted(cli(), Permission::ComputerUse))).is_err());
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
    }

    #[test]
    fn at_most_max_entries() {
        let mut doc = Document::default();
        for n in 0..MAX_ENTRIES {
            let app = App::new(&format!("sha256:{n:064x}")).unwrap();
            doc.set(Entry { key: None, floor: None, ..granted(app, Permission::ComputerUse) }).unwrap();
        }
        assert!(doc.set(Entry { key: None, floor: None, ..granted(App::new(&format!("sha256:{:064x}", MAX_ENTRIES)).unwrap(), Permission::ComputerUse) }).is_err());
        assert!(doc.set(granted(App::new(&format!("sha256:{:064x}", 0)).unwrap(), Permission::ComputerUse)).is_ok(), "a known one still changes");
    }

    #[test]
    fn keys_and_floors() {
        assert!(valid_key("0123456789abcdef") && !valid_key("0123") && !valid_key("0123456789abcdeg"));
        assert!(valid_floor("0.14.211") && !valid_floor("0.14") && !valid_floor("0.14.x") && !valid_floor("1.2.3.4") && !valid_floor(""));
    }
}
