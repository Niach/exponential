//! The private folder for the decrypted files of encrypted chats (#EXP-2969):
//! `{data_dir}/accounts/{account_id}/chat-files/`. Opening them is
//! `coding::sealed_files`; this module owns the folder itself, which the
//! desktop app and the CLI service share.
//!
//! ```text
//! chat-files/                                   0700
//!   lock                                        shared = a file is being opened
//!   tmp/<random>/{busy, file.exp-part}          an encrypted download
//!   sessions/<session>/<attachment>/<name>      an agent session's copies
//! chat-files.gone-<random>/                     being deleted
//! ```
//!
//! - The folder is there exactly while the account is signed in: only
//!   [`admit`] (a host's start, a sign-in) makes it, [`wipe`] (sign-out,
//!   account removal) takes it away, and [`opening`] never creates it.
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

/// The lock file opened and locked. An error of kind `NotFound` = no folder
/// (the account is not signed in here, or its folder went while we waited).
fn lock(root: &Path, exclusive: bool) -> io::Result<File> {
    let path = root.join(LOCK);
    let mut file = OpenOptions::new().read(true).open(&path)?;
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
    if same { Ok(file) } else { Err(closed()) }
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

fn make(data_dir: &Path, account_id: &str) -> io::Result<()> {
    let root = root(data_dir, account_id)?;
    delete_gone(&root);
    if !root.join(LOCK).exists() {
        private_dir(&root)?;
        // Whole before it has its name: another process may start as well.
        let id = uuid::Uuid::new_v4().simple().to_string();
        let part = root.join(format!("{id}{PART_SUFFIX}"));
        File::create(&part)?.write_all(id.as_bytes())?;
        if root.join(LOCK).exists() {
            fs::remove_file(&part)?;
        } else {
            fs::rename(&part, root.join(LOCK))?;
        }
    }
    let _alone = lock(&root, true)?;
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

/// The account leaves this computer (sign-out, removal): waits for the opens
/// that run, in every process, and deletes everything. Call it once the
/// account's token is gone. Blocking.
pub fn wipe(data_dir: &Path, account_id: &str) {
    let Ok(root) = root(data_dir, account_id) else { return };
    match lock(&root, true) {
        Ok(alone) => {
            let gone = root.with_file_name(format!("{GONE}{}", uuid::Uuid::new_v4().simple()));
            if fs::rename(&root, &gone).is_err() {
                // Windows keeps a folder's name while a file in it is open
                // (the lock itself): its content first, then the folder.
                let _ = fs::remove_dir_all(root.join(TMP));
                let _ = fs::remove_dir_all(root.join(SESSIONS));
                drop(alone);
                let _ = fs::remove_file(root.join(LOCK));
                let _ = fs::rename(&root, &gone);
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => log::warn!("chat files: the folder's lock: {err}"),
    }
    delete_gone(&root);
    if root.exists() {
        if let Err(err) = fs::remove_dir_all(&root) {
            log::warn!("chat files: the signed-out account's folder stays: {err}");
        }
    }
}

/// [`wipe`] for every account of the data dir (its reset).
pub fn wipe_all(data_dir: &Path) {
    for account in accounts(data_dir) {
        wipe(data_dir, &account);
    }
}

fn accounts(data_dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(data_dir.join("accounts")).into_iter().flatten().flatten();
    entries.map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| plain(name)).collect()
}

/// Folders [`wipe`] renamed away and could not delete to the end.
fn delete_gone(root: &Path) {
    let entries = root.parent().and_then(|dir| fs::read_dir(dir).ok()).into_iter().flatten().flatten();
    for entry in entries.filter(|entry| entry.file_name().to_string_lossy().starts_with(GONE)) {
        if let Err(err) = fs::remove_dir_all(entry.path()) {
            log::warn!("chat files: a folder being deleted stays for now: {err}");
        }
    }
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
