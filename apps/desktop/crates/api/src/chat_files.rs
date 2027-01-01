//! The private folder for the decrypted files of encrypted chats (#EXP-2969):
//! `{data_dir}/accounts/{account_id}/chat-files/`. Opening them is
//! `coding::sealed_files`; this module owns the folder itself, which the
//! desktop app and the CLI service share.
//!
//! ```text
//! chat-files/                                   0700
//!   lock                                        shared = a file is being opened; empty = closed
//!   tmp/<random>/{busy, file.exp-part}          an encrypted download
//!   sessions/<session>/<attachment>/<name>      an agent session's copies
//! chat-files.gone-<random>/                     being deleted
//! ```
//!
//! - The folder is open exactly while the account is signed in: only
//!   [`admit`] (a host's start, a sign-in) makes it, [`wipe`] (sign-out,
//!   account removal) takes it away, and [`opening`] never creates it.
//!   Where its name can't be taken away (Windows) an empty `lock` stays:
//!   that is a closed folder too.
//! - Whoever writes a decrypted byte holds [`Opening`] (a shared lock across
//!   processes); whoever deletes holds the exclusive one, so nothing goes
//!   while a file is being opened. Downloads run outside it (they can take
//!   minutes, and what they write is encrypted); each locks its own `busy`.
//! - [`wipe`] renames the folder away under its lock before it deletes, so an
//!   opener that comes later finds no folder and is refused.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

const DIR: &str = "chat-files";
const GONE: &str = "chat-files.gone-";
const LOCK: &str = "lock";
const TMP: &str = "tmp";
const BUSY: &str = "busy";
const SESSIONS: &str = "sessions";
/// The end of every unfinished file's name (`enet_core::sealed_file`'s).
pub const PART_SUFFIX: &str = ".exp-part";
/// A session folder younger than this is never swept (its start may be
/// younger than the caller's list of sessions).
const GRACE: std::time::Duration = std::time::Duration::from_secs(10 * 60);

fn plain(segment: &str) -> bool {
    !segment.is_empty() && !segment.starts_with('.') && !segment.contains(['/', '\\', '\0', ':'])
}

fn root(data_dir: &Path, account_id: &str) -> io::Result<PathBuf> {
    if !plain(account_id) {
        return Err(io::Error::new(ErrorKind::InvalidInput, "not an account id"));
    }
    Ok(data_dir.join("accounts").join(account_id).join(DIR))
}

fn private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    #[cfg(unix)]
    fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

fn closed() -> io::Error {
    io::Error::new(ErrorKind::NotFound, "the account's folder for chat files is closed")
}

/// The lock file opened (`make` = created, empty, when it is missing), locked
/// and read. An error of kind `NotFound` = no folder, or it went while this
/// waited.
fn hold(root: &Path, exclusive: bool, make: bool) -> io::Result<(File, String)> {
    let path = root.join(LOCK);
    let mut file = OpenOptions::new().read(true).write(exclusive).create(make).truncate(false).open(&path)?;
    if exclusive {
        file.lock()?;
    } else {
        file.lock_shared()?;
    }
    // The folder can have gone, and even have come back, while this waited:
    // the lock then belongs to the old one.
    let mut held = String::new();
    file.read_to_string(&mut held)?;
    // Windows refuses a second handle's read under an exclusive lock.
    let same = if exclusive && cfg!(windows) { path.exists() } else { fs::read_to_string(&path)? == held };
    if same { Ok((file, held)) } else { Err(closed()) }
}

/// The lock of an open folder: an empty lock file is a closed one.
fn lock(root: &Path, exclusive: bool) -> io::Result<File> {
    let (file, held) = hold(root, exclusive, false)?;
    if held.is_empty() { Err(closed()) } else { Ok(file) }
}

/// The account is signed in and this process runs for it: makes the folder,
/// finishes a deletion that was cut short and removes the unfinished files a
/// killed process left. Blocking (waits for running opens); off the main
/// thread. Harmless when repeated.
///
/// `signed_in` (the account's token is still stored) is asked once the folder
/// is there: a sign-out deletes the token first, so whichever of the two
/// comes last takes the folder away.
pub fn admit(data_dir: &Path, account_id: &str, signed_in: impl FnOnce() -> bool) -> io::Result<()> {
    make(data_dir, account_id)?;
    if !signed_in() {
        wipe(data_dir, account_id);
    }
    Ok(())
}

/// The account's folder, made or opened again, under its exclusive lock.
fn open_folder(root: &Path) -> io::Result<File> {
    // A sign-out can take the folder away between two steps.
    for _ in 0..100 {
        let (mut file, held) = match private_dir(root).and_then(|()| hold(root, true, true)) {
            Ok(held) => held,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        };
        if !held.is_empty() {
            return Ok(file);
        }
        empty(root);
        let id = uuid::Uuid::new_v4().simple().to_string();
        file.write_all(id.as_bytes())?;
        if cfg!(windows) || fs::read_to_string(root.join(LOCK)).is_ok_and(|now| now == id) {
            return Ok(file);
        }
    }
    Err(closed())
}

/// Deletes everything in the folder but its lock. `false` = something stays.
fn empty(root: &Path) -> bool {
    let mut done = true;
    for entry in fs::read_dir(root).into_iter().flatten().flatten().filter(|entry| entry.file_name() != LOCK) {
        let gone = if entry.file_type().is_ok_and(|kind| kind.is_dir()) { fs::remove_dir_all(entry.path()) } else { fs::remove_file(entry.path()) };
        if let Err(err) = gone {
            log::warn!("chat files: something in a closed folder stays for now: {err}");
            done = false;
        }
    }
    done
}

fn make(data_dir: &Path, account_id: &str) -> io::Result<()> {
    let root = root(data_dir, account_id)?;
    delete_gone(&root);
    let _alone = open_folder(&root)?;
    private_dir(&root)?;
    for entry in fs::read_dir(root.join(TMP)).into_iter().flatten().flatten() {
        // Another process may be downloading: it holds `busy`.
        let busy = File::open(entry.path().join(BUSY)).is_ok_and(|file| file.try_lock().is_err());
        if !busy {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    remove_parts(&root.join(SESSIONS));
    Ok(())
}

/// A host's start: [`admit`] for every account that is signed in here, and
/// [`wipe`] for what a sign-out that was cut short left. `known` = the
/// accounts whose directory may not be there yet. Blocking.
pub fn settle(data_dir: &Path, known: &[String], signed_in: impl Fn(&str) -> bool) {
    let mut all = accounts(data_dir);
    all.extend(known.iter().filter(|id| !all.contains(id)).cloned().collect::<Vec<_>>());
    for account in all {
        if signed_in(&account) {
            if let Err(err) = admit(data_dir, &account, || signed_in(&account)) {
                log::warn!("chat files: the folder is not ready: {err}");
            }
        } else {
            wipe(data_dir, &account);
        }
    }
}

/// Every unfinished file below `dir`.
fn remove_parts(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            remove_parts(&entry.path());
        } else if entry.file_name().to_string_lossy().ends_with(PART_SUFFIX) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// The data dirs of the backends under the machine's one: each backend's
/// worker opens its account's files in its own.
pub fn backend_dirs(data_dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(data_dir.join(runner_core::backends::BACKENDS_DIR)).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).filter(|dir| dir.is_dir()).collect()
}

/// The account leaves this computer (sign-out, removal): waits for the opens
/// that run, in every process, and deletes everything, in the data dirs of
/// the backends as well. Call it once the account's token is gone. Blocking.
/// `false` = something could not be deleted yet; nothing opens there any
/// more, and another call (each host's start makes one) tries again.
pub fn wipe(data_dir: &Path, account_id: &str) -> bool {
    let mut done = wipe_one(data_dir, account_id);
    for dir in backend_dirs(data_dir) {
        done &= wipe_one(&dir, account_id);
    }
    done
}

fn wipe_one(data_dir: &Path, account_id: &str) -> bool {
    // No account id = no folder.
    root(data_dir, account_id).map_or(true, |root| wipe_folder(&root, |from, to| fs::rename(from, to)))
}

fn wipe_folder(root: &Path, rename: impl Fn(&Path, &Path) -> io::Result<()>) -> bool {
    let mut done = true;
    if root.is_dir() {
        match hold(root, true, true) {
            Ok((alone, _)) => {
                let gone = root.with_file_name(format!("{GONE}{}", uuid::Uuid::new_v4().simple()));
                if rename(root, &gone).is_err() {
                    // Windows keeps a folder's name while a file in it is open
                    // (the lock itself). Closed before the lock is free: who
                    // waits for it finds it empty and is refused. The lock file
                    // stays, so that there is only ever one.
                    if let Err(err) = alone.set_len(0) {
                        log::warn!("chat files: the folder is not closed: {err}");
                        done = false;
                    }
                    done &= empty(root);
                }
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                log::warn!("chat files: the folder's lock: {err}");
                done = false;
            }
        }
    }
    delete_gone(root) && done
}

/// [`wipe`] for every account of the data dir and its backends' (its reset).
pub fn wipe_all(data_dir: &Path) -> bool {
    let mut done = true;
    for dir in std::iter::once(data_dir.to_path_buf()).chain(backend_dirs(data_dir)) {
        for account in accounts(&dir) {
            done &= wipe_one(&dir, &account);
        }
    }
    done
}

/// The backends' half of a host's start: what an account that is not
/// `signed_in` left there goes. None is admitted: its worker does that.
pub(crate) fn settle_backend(dir: &Path, signed_in: impl Fn(&str) -> bool) {
    for account in accounts(dir) {
        if !signed_in(&account) {
            wipe_one(dir, &account);
        }
    }
}

fn accounts(data_dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(data_dir.join("accounts")).into_iter().flatten().flatten();
    entries.map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| plain(name)).collect()
}

/// Folders [`wipe`] renamed away and could not delete to the end. `false` =
/// one still stays.
fn delete_gone(root: &Path) -> bool {
    let mut done = true;
    let entries = root.parent().and_then(|dir| fs::read_dir(dir).ok()).into_iter().flatten().flatten();
    for entry in entries.filter(|entry| entry.file_name().to_string_lossy().starts_with(GONE)) {
        if let Err(err) = fs::remove_dir_all(entry.path()) {
            // Another process may have deleted it meanwhile.
            if entry.path().exists() {
                log::warn!("chat files: a folder being deleted stays for now: {err}");
                done = false;
            }
        }
    }
    done
}

/// `sessions/<session>`, when the account's folder is there. Made (0700)
/// for a session that starts in a space of its own, which can only be shown
/// a folder that exists.
pub fn session_dir(data_dir: &Path, account_id: &str, session_id: &str) -> io::Result<PathBuf> {
    opening(data_dir, account_id)?.session_dir(session_id)
}

/// Deletes an ended session's copies (its paths are used by nobody now).
pub fn purge_session(data_dir: &Path, session_id: &str) {
    if !plain(session_id) {
        return;
    }
    for account in accounts(data_dir) {
        let Ok(root) = root(data_dir, &account) else { continue };
        let dir = root.join(SESSIONS).join(session_id);
        if !dir.exists() {
            continue;
        }
        let Ok(_alone) = lock(&root, true) else { continue };
        if let Err(err) = fs::remove_dir_all(&dir) {
            log::warn!("chat files: an ended session's folder stays: {err}");
        }
    }
}

/// The sessions with copies here (an ended one is torn down by the hosts'
/// sweep).
pub fn sessions(data_dir: &Path) -> Vec<String> {
    let folders = accounts(data_dir).into_iter().filter_map(|account| root(data_dir, &account).ok());
    let entries = folders.flat_map(|root| fs::read_dir(root.join(SESSIONS)).into_iter().flatten().flatten());
    entries.map(|entry| entry.file_name().to_string_lossy().into_owned()).collect()
}

/// The start-up pass: the copies of every session not in `keep` (the ones
/// that run or can go on here). Returns how many folders went.
pub fn sweep(data_dir: &Path, keep: &[String]) -> usize {
    let mut removed = 0;
    for account in accounts(data_dir) {
        let Ok(root) = root(data_dir, &account) else { continue };
        let Ok(_alone) = lock(&root, true) else { continue };
        for entry in fs::read_dir(root.join(SESSIONS)).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // A clock that went backwards counts as young.
            let age = entry.metadata().and_then(|meta| meta.modified()).ok().map(|at| at.elapsed().unwrap_or_default());
            if keep.contains(&name) || age.is_none_or(|age| age < GRACE) {
                continue;
            }
            removed += usize::from(fs::remove_dir_all(entry.path()).is_ok());
        }
    }
    removed
}

/// How long a session's copy stays after it was last [`handed`] over.
pub const KEPT: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);

/// The agent gets this copy's path now: its time is what [`expire`] reads.
pub fn handed(path: &Path) {
    let stamped = OpenOptions::new().append(true).open(path).and_then(|file| file.set_modified(std::time::SystemTime::now()));
    if let Err(err) = stamped {
        log::warn!("chat files: a copy's time was not set: {err}");
    }
}

/// Deletes the copies handed over longer than [`KEPT`] ago, but none of a
/// session `in_turn`. Returns how many.
pub fn expire(data_dir: &Path, now: std::time::SystemTime, in_turn: impl Fn(&str) -> bool) -> usize {
    let mut removed = 0;
    let inside = |dir: &Path| fs::read_dir(dir).into_iter().flatten().flatten().collect::<Vec<_>>();
    for account in accounts(data_dir) {
        let Ok(root) = root(data_dir, &account) else { continue };
        for session in inside(&root.join(SESSIONS)) {
            if in_turn(&session.file_name().to_string_lossy()) {
                continue;
            }
            let Ok(_alone) = lock(&root, true) else { break };
            for copy in inside(&session.path()) {
                let times = inside(&copy.path()).into_iter().filter_map(|file| file.metadata().and_then(|meta| meta.modified()).ok());
                // None = a folder whose file never opened.
                let old = times.max().is_none_or(|last| now.duration_since(last).is_ok_and(|ago| ago > KEPT));
                if old && fs::remove_dir_all(copy.path()).is_ok() {
                    removed += 1;
                }
            }
        }
    }
    removed
}

/// An encrypted download on its way; dropped, its file goes.
pub struct Download {
    dir: PathBuf,
    _busy: File,
}

impl Download {
    pub fn path(&self) -> PathBuf {
        self.dir.join(format!("file{PART_SUFFIX}"))
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// A place for an encrypted download. Refused as [`opening`] is.
pub fn download(data_dir: &Path, account_id: &str) -> io::Result<Download> {
    let open = opening(data_dir, account_id)?;
    let dir = open.root.join(TMP).join(uuid::Uuid::new_v4().simple().to_string());
    private_dir(&dir)?;
    let busy = File::create(dir.join(BUSY))?;
    busy.lock()?;
    Ok(Download { dir, _busy: busy })
}

/// A file is being opened: nothing in the folder is deleted meanwhile.
pub struct Opening {
    root: PathBuf,
    _shared: File,
}

/// Refused (`NotFound`) when the account is not signed in here.
pub fn opening(data_dir: &Path, account_id: &str) -> io::Result<Opening> {
    let root = root(data_dir, account_id)?;
    let shared = lock(&root, false)?;
    Ok(Opening { root, _shared: shared })
}

/// [`opening`] of the folder `path` lies in, for whoever writes beside an
/// opened file; `None` = it lies in none.
pub fn opening_of(path: &Path) -> io::Result<Option<Opening>> {
    let in_account = |dir: &Path| dir.file_name().is_some_and(|name| name == DIR) && dir.ancestors().nth(2).is_some_and(|dir| dir.ends_with("accounts"));
    let Some(root) = path.ancestors().skip(1).find(|dir| in_account(dir)) else { return Ok(None) };
    Ok(Some(Opening { _shared: lock(root, false)?, root: root.to_path_buf() }))
}

impl Opening {
    fn session_dir(&self, session_id: &str) -> io::Result<PathBuf> {
        if !plain(session_id) {
            return Err(io::Error::new(ErrorKind::InvalidInput, "not a session id"));
        }
        let dir = self.root.join(SESSIONS).join(session_id);
        private_dir(&dir)?;
        Ok(dir)
    }

    /// The folder of ONE file of a session: two files can have one name.
    pub fn file_dir(&self, session_id: &str, attachment_id: &str) -> io::Result<PathBuf> {
        if !plain(attachment_id) {
            return Err(io::Error::new(ErrorKind::InvalidInput, "not an attachment id"));
        }
        let dir = self.session_dir(session_id)?.join(attachment_id);
        private_dir(&dir)?;
        Ok(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    const ACCOUNT: &str = "example.com_u1";

    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("chat-files-{tag}-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn folder(&self) -> PathBuf {
            root(&self.0, ACCOUNT).unwrap()
        }
        fn copy(&self, session: &str, name: &str) -> PathBuf {
            let path = opening(&self.0, ACCOUNT).unwrap().file_dir(session, "a-1").unwrap().join(name);
            fs::write(&path, "x").unwrap();
            path
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn left(dir: &Dir) -> Vec<String> {
        let entries = fs::read_dir(dir.0.join("accounts").join(ACCOUNT)).into_iter().flatten().flatten();
        entries.map(|entry| entry.file_name().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn only_a_signed_in_account_has_a_folder() {
        let dir = Dir::new("signed-in");
        assert!(opening(&dir.0, ACCOUNT).is_err() && download(&dir.0, ACCOUNT).is_err());
        assert!(!dir.folder().exists(), "opening makes no folder");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let copy = dir.copy("s-1", "a.png");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        assert!(copy.exists(), "the other process's start keeps the copies");
        wipe(&dir.0, ACCOUNT);
        assert_eq!(left(&dir), Vec::<String>::new());
        assert!(opening(&dir.0, ACCOUNT).is_err(), "closed until the next sign-in");
        admit(&dir.0, ACCOUNT, || false).unwrap();
        assert_eq!(left(&dir), Vec::<String>::new(), "signed out while the host started");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        assert!(opening(&dir.0, ACCOUNT).is_ok());
        for bad in ["", ".", "..", "a/b", "a\\b", ".x"] {
            assert!(admit(&dir.0, bad, || true).is_err() && opening(&dir.0, ACCOUNT).unwrap().file_dir("s", bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_path_names_its_folder() {
        let dir = Dir::new("path");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let copy = dir.copy("s-1", "a.png");
        let held = opening_of(&copy).unwrap().expect("in the folder");
        assert_eq!(held.root, dir.folder());
        drop(held);
        assert!(opening_of(&dir.0.join("repos/chat-files/a.png")).unwrap().is_none());
        wipe(&dir.0, ACCOUNT);
        assert!(opening_of(&copy).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn the_folders_are_the_users_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = Dir::new("mode");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let copy = dir.copy("s-1", "a.png");
        let mut at = copy.parent().unwrap();
        while at != dir.folder().parent().unwrap() {
            assert_eq!(fs::metadata(at).unwrap().permissions().mode() & 0o777, 0o700, "{}", at.display());
            at = at.parent().unwrap();
        }
    }

    #[test]
    fn a_wipe_waits_for_running_opens_and_refuses_later_ones() {
        let dir = Dir::new("wait");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let running = opening(&dir.0, ACCOUNT).unwrap();
        let target = running.file_dir("s-1", "a-1").unwrap();
        let data = dir.0.clone();
        let wiping = std::thread::spawn(move || wipe(&data, ACCOUNT));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!wiping.is_finished());
        fs::write(target.join("secret"), "x").unwrap();
        drop(running);
        wiping.join().unwrap();
        assert!(!target.exists() && opening(&dir.0, ACCOUNT).is_err());
        assert_eq!(left(&dir), Vec::<String>::new());
    }

    #[test]
    fn many_openers_and_a_wipe_leave_nothing() {
        let dir = Dir::new("race");
        for _ in 0..20 {
            admit(&dir.0, ACCOUNT, || true).unwrap();
            let openers: Vec<_> = (0..4)
                .map(|n| {
                    let data = dir.0.clone();
                    std::thread::spawn(move || {
                        while let Ok(open) = opening(&data, ACCOUNT) {
                            fs::write(open.file_dir("s", &format!("a-{n}")).unwrap().join("f"), "x").unwrap();
                        }
                    })
                })
                .collect();
            std::thread::sleep(Duration::from_millis(5));
            wipe(&dir.0, ACCOUNT);
            openers.into_iter().for_each(|opener| opener.join().unwrap());
            assert_eq!(left(&dir), Vec::<String>::new());
        }
    }

    /// Where the folder keeps its name: whoever waited for the lock the whole
    /// time is refused the moment it gets it.
    #[test]
    fn a_waiting_open_is_refused_where_the_folder_keeps_its_name() {
        let dir = Dir::new("no-rename");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let copy = dir.copy("s-1", "a.png");
        let waiting = std::cell::RefCell::new(Vec::new());
        let done = wipe_folder(&dir.folder(), |_, _| {
            // The wipe holds the lock here.
            for n in 0..8 {
                let data = dir.0.clone();
                waiting.borrow_mut().push(std::thread::spawn(move || {
                    let open = opening(&data, ACCOUNT)?;
                    fs::write(open.file_dir("s-1", &format!("a-{n}"))?.join("secret"), "x")
                }));
            }
            std::thread::sleep(Duration::from_millis(200));
            assert!(waiting.borrow().iter().all(|open| !open.is_finished()), "they wait for the lock");
            Err(ErrorKind::PermissionDenied.into())
        });
        for open in waiting.into_inner() {
            assert_eq!(open.join().unwrap().unwrap_err().kind(), ErrorKind::NotFound);
        }
        assert!(done && !copy.exists() && opening(&dir.0, ACCOUNT).is_err() && download(&dir.0, ACCOUNT).is_err());
        let inside: Vec<_> = fs::read_dir(dir.folder()).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!((inside, fs::read(dir.folder().join(LOCK)).unwrap().len()), (vec![LOCK.into()], 0));
        // Again, and the next sign-in.
        assert!(wipe_folder(&dir.folder(), |_, _| Err(ErrorKind::PermissionDenied.into())));
        admit(&dir.0, ACCOUNT, || true).unwrap();
        assert!(dir.copy("s-1", "a.png").exists());
        assert!(wipe(&dir.0, ACCOUNT));
        assert_eq!(left(&dir), Vec::<String>::new());
    }

    #[test]
    fn many_openers_and_a_wipe_that_keeps_the_name_leave_nothing() {
        let dir = Dir::new("race-no-rename");
        for _ in 0..20 {
            admit(&dir.0, ACCOUNT, || true).unwrap();
            let openers: Vec<_> = (0..4)
                .map(|n| {
                    let data = dir.0.clone();
                    std::thread::spawn(move || {
                        while let Ok(open) = opening(&data, ACCOUNT) {
                            fs::write(open.file_dir("s", &format!("a-{n}")).unwrap().join("f"), "x").unwrap();
                        }
                    })
                })
                .collect();
            std::thread::sleep(Duration::from_millis(5));
            assert!(wipe_folder(&dir.folder(), |_, _| Err(ErrorKind::PermissionDenied.into())));
            openers.into_iter().for_each(|opener| opener.join().unwrap());
            assert_eq!(fs::read_dir(dir.folder()).unwrap().count(), 1, "its empty lock");
        }
    }

    /// Hosts that start at the same time, and sign-outs between them, agree on
    /// one lock.
    #[test]
    fn hosts_that_start_together_share_one_lock() {
        let dir = Dir::new("together");
        for round in 0..30 {
            let starts: Vec<_> = (0..4)
                .map(|_| {
                    let data = dir.0.clone();
                    std::thread::spawn(move || admit(&data, ACCOUNT, || true).unwrap())
                })
                .collect();
            if round % 2 == 0 {
                wipe(&dir.0, ACCOUNT);
            }
            starts.into_iter().for_each(|start| start.join().unwrap());
            admit(&dir.0, ACCOUNT, || true).unwrap();
            let open = opening(&dir.0, ACCOUNT).unwrap();
            assert!(File::options().write(true).open(dir.folder().join(LOCK)).unwrap().try_lock().is_err(), "the lock on disk is the one held");
            drop(open);
            wipe(&dir.0, ACCOUNT);
            assert_eq!(left(&dir), Vec::<String>::new());
        }
    }

    #[test]
    fn a_wipe_reaches_the_backends_folders() {
        let dir = Dir::new("backends");
        let backend = runner_core::backends::backend_dir(&dir.0, "work");
        let copy = |account: &str| {
            admit(&backend, account, || true).unwrap();
            let path = opening(&backend, account).unwrap().file_dir("s-1", "a-1").unwrap().join("a.png");
            fs::write(&path, "x").unwrap();
            path
        };
        let (gone, kept) = (copy(ACCOUNT), copy("other"));
        assert!(wipe(&dir.0, ACCOUNT));
        assert!(!gone.exists() && kept.exists() && opening(&backend, ACCOUNT).is_err());
        let gone = copy(ACCOUNT);
        settle_backend(&backend, |account| account == "other");
        assert!(!gone.exists() && kept.exists());
        assert!(wipe_all(&dir.0) && !kept.exists());
    }

    #[test]
    fn a_start_removes_what_a_killed_process_left() {
        let dir = Dir::new("left");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let copy = dir.copy("s-1", "a.png");
        let part = dir.copy("s-1", ".0011.exp-part");
        let running = download(&dir.0, ACCOUNT).unwrap();
        fs::write(running.path(), "sealed").unwrap();
        let left_over = dir.folder().join(TMP).join("0011");
        fs::create_dir_all(&left_over).unwrap();
        fs::write(left_over.join(BUSY), "").unwrap();
        let gone = dir.folder().with_file_name(format!("{GONE}1"));
        fs::create_dir_all(gone.join("sessions")).unwrap();
        admit(&dir.0, ACCOUNT, || true).unwrap();
        assert!(copy.exists() && !part.exists() && !left_over.exists() && !gone.exists());
        assert!(running.path().exists(), "another process's download goes on");
        let path = running.path();
        drop(running);
        assert!(!path.exists());
    }

    #[test]
    fn a_start_finishes_a_sign_out_that_was_cut_short() {
        let dir = Dir::new("settle");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        dir.copy("s-1", "a.png");
        settle(&dir.0, &["signed-in".to_string()], |account| account == "signed-in");
        assert_eq!(left(&dir), Vec::<String>::new());
        assert!(opening(&dir.0, "signed-in").is_ok());
    }

    #[test]
    fn a_copy_goes_seven_days_after_it_was_last_handed_over() {
        let dir = Dir::new("expire");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let now = SystemTime::now();
        let age = |path: &PathBuf, days: u64| {
            File::options().append(true).open(path).unwrap().set_modified(now - Duration::from_secs(days * 24 * 60 * 60)).unwrap();
        };
        let [old, working, handed_again, young] = ["old", "working", "again", "young"].map(|session| dir.copy(session, "a.png"));
        [&old, &working, &handed_again].into_iter().for_each(|path| age(path, 8));
        age(&young, 6);
        handed(&handed_again);
        assert_eq!(expire(&dir.0, now, |session| session == "working"), 1);
        assert!(!old.exists() && working.exists() && handed_again.exists() && young.exists());
    }

    #[test]
    fn an_ended_sessions_copies_go_and_a_live_ones_stay() {
        let dir = Dir::new("sweep");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let [live, ended, young, purged] = ["live", "ended", "young", "purged"].map(|session| dir.copy(session, "a.png"));
        let old = SystemTime::now() - 2 * GRACE;
        for session in ["live", "ended"] {
            File::open(dir.folder().join(SESSIONS).join(session)).unwrap().set_modified(old).unwrap();
        }
        assert_eq!(sweep(&dir.0, &["live".to_string()]), 1);
        purge_session(&dir.0, "purged");
        assert!(live.exists() && young.exists() && !ended.exists() && !purged.exists());
        let mut named = sessions(&dir.0);
        named.sort();
        assert_eq!(named, ["live", "young"]);
    }
}
