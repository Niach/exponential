//! The private folder for the decrypted files of encrypted chats (#EXP-2969):
//! `{data_dir}/accounts/{account_id}/chat-files/`. Opening them is
//! `coding::sealed_files`; this module owns the folder itself, which the
//! desktop app and the CLI service share.
//!
//! ```text
//! chat-files/                                   0700
//!   lock                                        shared = a file is being opened; empty = closed
//!   closing-<random>                            a sign-out has begun: nothing opens any more
//!   tmp/<random>/{busy, file.exp-part}          an encrypted download
//!   sessions/<session>/<attachment>/<name>      an agent session's copies
//!   played/<attachment>/<name>                  handed to the system's player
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
//! - The order in which a system serves the waiters of a lock is its own, so
//!   no exclusive lock is waited for while new opens can come in. [`wipe`]
//!   first puts a mark of its own into the folder; an opener looks for marks
//!   before it asks for the lock and again once it has it, so only the opens
//!   that already run are waited for. Its process holds the mark locked: one
//!   nobody holds is a sign-out that was cut short, and the next [`admit`]
//!   finishes its deletion under the exclusive lock before it opens the folder.
//!   All other clean-ups refuse no opens: they try for [`PATIENCE`] and
//!   otherwise leave the work to their next run.
//! - A file another program has open can't be deleted on Windows: the rest
//!   goes, the folder is closed, and the app and the service finish the
//!   deletion later ([`finish`]). That looks at the disk alone: what is closed
//!   holds nothing of a sign-in, what is open is never touched.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

const DIR: &str = "chat-files";
const GONE: &str = "chat-files.gone-";
const LOCK: &str = "lock";
const CLOSING: &str = "closing-";
const TMP: &str = "tmp";
const BUSY: &str = "busy";
const SESSIONS: &str = "sessions";
const PLAYED: &str = "played";
/// What the folder holds besides its lock and the marks.
const OWN: [&str; 3] = [TMP, SESSIONS, PLAYED];
/// The end of every unfinished file's name (`enet_core::sealed_file`'s).
pub const PART_SUFFIX: &str = ".exp-part";
/// A session folder younger than this is never swept (its start may be
/// younger than the caller's list of sessions).
const GRACE: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// How long a clean-up of an open folder tries for the exclusive lock.
const PATIENCE: std::time::Duration = std::time::Duration::from_millis(if cfg!(test) { 300 } else { 5000 });
const PAUSE: std::time::Duration = std::time::Duration::from_millis(10);
/// How often a host looks for a deletion to finish.
const FINISH_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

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

/// The marks of the sign-outs that have begun. An error = nobody can tell,
/// so nothing is opened.
fn marks(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut marks = Vec::new();
    for entry in fs::read_dir(root)? {
        marks.extend(Some(entry?.path()).filter(|path| is_mark(path)));
    }
    Ok(marks)
}

/// A mark counts while it is empty: a removed one can keep its name for a
/// moment (Windows, while somebody has it open).
fn is_mark(path: &Path) -> bool {
    let named = path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(CLOSING));
    named && fs::metadata(path).is_ok_and(|meta| meta.len() == 0)
}

/// A sign-out's mark. Dropped without [`Mark::remove`] it stays and keeps the
/// folder closed until the next [`admit`] or [`wipe`].
struct Mark {
    path: PathBuf,
    file: File,
}

impl Mark {
    /// `NotFound` = there is no folder. Needs no lock of the folder.
    fn set(root: &Path) -> io::Result<Self> {
        loop {
            let path = root.join(format!("{CLOSING}{}", uuid::Uuid::new_v4().simple()));
            let file = OpenOptions::new().read(true).write(true).create_new(true).open(&path)?;
            file.lock()?;
            // Not empty: taken for an abandoned one before it was locked.
            if file.metadata()?.len() == 0 {
                return Ok(Self { path, file });
            }
        }
    }

    /// The mark at `path` when its sign-out was cut short; `None` = it runs.
    fn abandoned(path: &Path) -> Option<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path).ok()?;
        file.try_lock().ok()?;
        Some(Self { path: path.to_path_buf(), file })
    }

    /// Only under the folder's exclusive lock.
    fn remove(mut self) {
        if let Err(err) = self.file.write_all(b"x").and_then(|()| fs::remove_file(&self.path)) {
            if err.kind() != ErrorKind::NotFound {
                log::warn!("chat files: a sign-out's mark stays: {err}");
            }
        }
    }
}

/// Whether files can be opened here, without a lock: `NotFound` = no folder,
/// a closed one (an empty lock file), or a sign-out has begun. Any other
/// error = nobody can tell.
fn is_open(root: &Path) -> io::Result<()> {
    if fs::metadata(root.join(LOCK))?.len() == 0 || !marks(root)?.is_empty() { Err(closed()) } else { Ok(()) }
}

enum Take {
    /// Opening a file.
    Shared,
    /// Alone in a folder where nothing new is opened: waits for the running
    /// opens. Makes the lock file, empty, when it is missing.
    Alone,
    /// Alone in an open folder: `WouldBlock` after [`PATIENCE`].
    Try,
    /// [`Take::Alone`] that doesn't wait: `WouldBlock`.
    Now,
}

fn lock_file(root: &Path, take: &Take) -> io::Result<File> {
    let (write, make) = (!matches!(take, Take::Shared), matches!(take, Take::Alone | Take::Now));
    OpenOptions::new().read(true).write(write).create(make).truncate(false).open(root.join(LOCK))
}

/// `file` (the folder's lock file) locked and read. An error of kind
/// `NotFound` = the folder went while this waited.
fn hold(root: &Path, mut file: File, take: &Take) -> io::Result<(File, String)> {
    match take {
        Take::Shared => file.lock_shared()?,
        Take::Alone => file.lock()?,
        Take::Now => file.try_lock()?,
        Take::Try => {
            let until = std::time::Instant::now() + PATIENCE;
            loop {
                match file.try_lock() {
                    Ok(()) => break,
                    Err(fs::TryLockError::WouldBlock) if std::time::Instant::now() < until => std::thread::sleep(PAUSE),
                    Err(err) => return Err(err.into()),
                }
            }
        }
    }
    // The folder can have gone, and even have come back, while this waited:
    // the lock then belongs to the old one.
    let path = root.join(LOCK);
    let mut held = String::new();
    file.read_to_string(&mut held)?;
    // Windows refuses a second handle's read under an exclusive lock.
    let same = if !matches!(take, Take::Shared) && cfg!(windows) { path.exists() } else { fs::read_to_string(&path)? == held };
    if same { Ok((file, held)) } else { Err(closed()) }
}

/// The lock of an open folder.
fn lock(root: &Path, take: Take) -> io::Result<File> {
    is_open(root)?;
    lock_checked(root, take)
}

/// [`lock`]'s second half: what was true before the wait is asked again.
fn lock_checked(root: &Path, take: Take) -> io::Result<File> {
    let (file, held) = hold(root, lock_file(root, &take)?, &take)?;
    if held.is_empty() || !marks(root)?.is_empty() { Err(closed()) } else { Ok(file) }
}

/// [`lock`] for a clean-up, which its next run does when this one can't.
fn lock_to_clean(root: &Path) -> Option<File> {
    let file = lock(root, Take::Try);
    if file.as_ref().is_err_and(|err| err.kind() == ErrorKind::WouldBlock) {
        log::info!("chat files: files are being opened, the clean-up comes later");
    }
    file.ok()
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
/// `None` = it is open, and files are being opened all the time.
fn open_folder(root: &Path) -> io::Result<Option<File>> {
    // A sign-out can take the folder away between two steps.
    for _ in 0..100 {
        let take = match private_dir(root).and_then(|()| is_open(root)) {
            Ok(()) => Take::Try,
            // Nothing new is opened in a closed folder: that wait ends.
            Err(err) if err.kind() == ErrorKind::NotFound => Take::Alone,
            // It was there and went while it was made.
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        };
        let (mut file, held) = match lock_file(root, &take).and_then(|file| hold(root, file, &take)) {
            Ok(held) => held,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                if is_open(root).is_ok() {
                    return Ok(None);
                }
                continue;
            }
            Err(err) => return Err(err),
        };
        let marks = match marks(root) {
            Ok(marks) => marks,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        };
        let marks: Vec<_> = marks.into_iter().map(|path| (Mark::abandoned(&path), path)).collect();
        if let Some((_, running)) = marks.iter().find(|(abandoned, _)| abandoned.is_none()) {
            // That sign-out goes first; it holds its mark until it is done.
            let running = running.clone();
            drop((marks, file));
            if File::open(&running).and_then(|mark| mark.lock_shared()).is_err() {
                std::thread::sleep(PAUSE);
            }
            continue;
        }
        if !held.is_empty() && marks.is_empty() {
            return Ok(Some(file));
        }
        // Closed, or a sign-out was cut short: what it left goes first.
        note(root, empty(root));
        if held.is_empty() {
            let id = uuid::Uuid::new_v4().simple().to_string();
            file.write_all(id.as_bytes())?;
            if !cfg!(windows) && !fs::read_to_string(root.join(LOCK)).is_ok_and(|now| now == id) {
                continue;
            }
        }
        marks.into_iter().filter_map(|(mark, _)| mark).for_each(Mark::remove);
        return Ok(Some(file));
    }
    Err(closed())
}

/// Deletes `path` and everything in it, never what a link leads to, and goes
/// on after something that can't go. `false` = something stays.
pub fn delete(path: &Path) -> bool {
    let is_dir = match fs::symlink_metadata(path) {
        Ok(meta) => meta.is_dir(),
        Err(err) => return err.kind() == ErrorKind::NotFound,
    };
    if !is_dir {
        // A link to a folder is one itself on Windows.
        return fs::remove_file(path).or_else(|_| fs::remove_dir(path)).is_ok() || !there(path);
    }
    // It ends at the first thing that can't go.
    if fs::remove_dir_all(path).is_ok() {
        return true;
    }
    for entry in fs::read_dir(path).into_iter().flatten().flatten() {
        delete(&entry.path());
    }
    fs::remove_dir(path).is_ok() || !there(path)
}

fn there(path: &Path) -> bool {
    !fs::symlink_metadata(path).is_err_and(|err| err.kind() == ErrorKind::NotFound)
}

/// Deletes everything in the folder but its lock and the marks. `false` =
/// something stays.
fn empty(root: &Path) -> bool {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(err) => return err.kind() == ErrorKind::NotFound,
    };
    let mut done = true;
    for entry in entries {
        done &= entry.is_ok_and(|entry| entry.file_name() == LOCK || is_mark(&entry.path()) || delete(&entry.path()));
    }
    done
}

/// Says once per folder and process that something of it stays.
fn note(root: &Path, done: bool) -> bool {
    static STAYS: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let mut stays = STAYS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match (done, stays.iter().position(|known| known == root)) {
        (false, None) => {
            log::warn!("chat files: something in a closed folder can't be deleted yet, it is tried again");
            stays.push(root.to_path_buf());
        }
        (true, Some(at)) => {
            log::info!("chat files: a closed folder's last files are gone");
            stays.remove(at);
        }
        _ => {}
    }
    done
}

fn make(data_dir: &Path, account_id: &str) -> io::Result<()> {
    let root = root(data_dir, account_id)?;
    delete_gone(&root);
    let Some(_alone) = open_folder(&root)? else {
        log::info!("chat files: files are being opened, the clean-up comes later");
        return Ok(());
    };
    private_dir(&root)?;
    for entry in fs::read_dir(root.join(TMP)).into_iter().flatten().flatten() {
        // Another process may be downloading: it holds `busy`.
        let busy = File::open(entry.path().join(BUSY)).is_ok_and(|file| file.try_lock().is_err());
        if !busy {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    remove_parts(&root.join(SESSIONS));
    remove_parts(&root.join(PLAYED));
    Ok(())
}

/// The app's start: the copies the system's player got from an earlier run,
/// of every account on this computer, whichever is opened now.
pub fn forget_played(data_dir: &Path) {
    for dir in std::iter::once(data_dir.to_path_buf()).chain(backend_dirs(data_dir)) {
        for root in accounts(&dir).iter().filter_map(|account| root(&dir, account).ok()) {
            let played = root.join(PLAYED);
            if !played.exists() {
                continue;
            }
            // A closed folder is `finish`'s.
            let Some(_alone) = lock_to_clean(&root) else { continue };
            if !delete(&played) {
                log::warn!("chat files: something the player got stays");
            }
        }
    }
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
            reopen(data_dir, &account, || signed_in(&account));
        }
    }
}

/// After a [`wipe`]: a sign-in that came between the look and the deletion
/// has its folder again.
pub(crate) fn reopen(data_dir: &Path, account_id: &str, signed_in: impl Fn() -> bool) {
    if signed_in() {
        if let Err(err) = admit(data_dir, account_id, signed_in) {
            log::warn!("chat files: the folder is not ready: {err}");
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
/// more, and [`finish`] tries again.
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

/// A sign-out's two steps: its mark, then the exclusive lock. `NotFound` =
/// the folder is gone. The mark is there for every lock that is waited for.
fn close_folder(root: &Path) -> io::Result<(Option<Mark>, File)> {
    loop {
        let mark = match Mark::set(root) {
            Ok(mark) => Some(mark),
            Err(err) if err.kind() == ErrorKind::NotFound => return Err(err),
            Err(err) => {
                log::warn!("chat files: the folder gets no mark: {err}");
                None
            }
        };
        let file = lock_file(root, &Take::Alone)?;
        // Another sign-out took the folder between the two, and this lock may
        // be a new folder's: that one gets a mark as well.
        if mark.as_ref().is_some_and(|mark| !mark.path.exists()) {
            continue;
        }
        return hold(root, file, &Take::Alone).map(|(alone, _)| (mark, alone));
    }
}

fn wipe_folder(root: &Path, rename: impl Fn(&Path, &Path) -> io::Result<()>) -> bool {
    let mut done = true;
    if root.is_dir() {
        match close_folder(root) {
            Ok((mark, alone)) => {
                let gone = root.with_file_name(format!("{GONE}{}", uuid::Uuid::new_v4().simple()));
                if rename(root, &gone).is_err() {
                    // Windows keeps a folder's name while a file in it is open
                    // (the lock itself). Closed before the lock is free: who
                    // waits for it finds it empty and is refused. The lock file
                    // stays, so that there is only ever one.
                    match alone.set_len(0) {
                        // Its own mark and those of sign-outs cut short; another
                        // running one removes its own.
                        Ok(()) => {
                            done &= empty(root);
                            let others = marks(root).unwrap_or_default();
                            others.iter().filter_map(|path| Mark::abandoned(path)).chain(mark).for_each(Mark::remove);
                        }
                        // The mark stays: that is closed as well.
                        Err(err) => {
                            log::warn!("chat files: the folder is not closed: {err}");
                            empty(root);
                            done = false;
                        }
                    }
                }
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                log::warn!("chat files: the folder's lock: {err}");
                done = false;
            }
        }
    }
    note(root, delete_gone(root) && done)
}

/// Whether a deletion in the folder was begun and not finished: it is closed
/// (an empty lock file, or none), or a mark is there. Takes no lock.
fn unfinished(root: &Path) -> io::Result<bool> {
    let missing = |err: io::Error| if err.kind() == ErrorKind::NotFound { Ok(None) } else { Err(err) };
    if !fs::symlink_metadata(root).map(Some).or_else(missing)?.is_some_and(|meta| meta.is_dir()) {
        return Ok(false);
    }
    if !marks(root)?.is_empty() {
        return Ok(true);
    }
    let lock = fs::symlink_metadata(root.join(LOCK)).map(Some).or_else(missing)?;
    if lock.as_ref().is_some_and(|meta| !meta.is_file() || meta.len() > 0) {
        return Ok(false);
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(root)? {
        names.push(entry?.file_name());
    }
    names.retain(|name| name != LOCK);
    // No lock: the data folder's reset got that far. Only what is ours.
    Ok(!names.is_empty() && (lock.is_some() || names.iter().all(|name| OWN.iter().any(|own| name == own))))
}

/// Finishes a begun deletion of one folder. Waits for nobody. `false` =
/// something stays, or somebody else has the folder.
fn finish_folder(root: &Path) -> bool {
    let work = || -> io::Result<bool> {
        if !unfinished(root)? {
            return Ok(true);
        }
        let (file, held) = hold(root, lock_file(root, &Take::Now)?, &Take::Now)?;
        // From here on no sign-in can open it: is it still closed?
        let marks = marks(root)?;
        if !held.is_empty() && marks.is_empty() {
            return Ok(true);
        }
        let abandoned: Vec<_> = marks.iter().filter_map(|path| Mark::abandoned(path)).collect();
        if abandoned.len() < marks.len() {
            return Ok(false);
        }
        file.set_len(0)?;
        let done = empty(root);
        abandoned.into_iter().for_each(Mark::remove);
        Ok(done)
    };
    match work() {
        Ok(done) => delete_gone(root) && done,
        Err(err) if err.kind() == ErrorKind::NotFound => delete_gone(root),
        Err(_) => false,
    }
}

/// Finishes the deletions a sign-out, a removal or a reset began in the data
/// dir and its backends' and could not finish. Goes by what is on the disk,
/// never by who is signed in, and leaves an open folder alone. `false` =
/// something stays.
pub fn finish(data_dir: &Path) -> bool {
    let mut done = true;
    for dir in std::iter::once(data_dir.to_path_buf()).chain(backend_dirs(data_dir)) {
        for root in accounts(&dir).iter().filter_map(|account| root(&dir, account).ok()) {
            // `accounts/<account>` is a folder, no link.
            if root.parent().is_some_and(|account| fs::symlink_metadata(account).is_ok_and(|meta| meta.is_dir())) {
                done &= note(&root, finish_folder(&root));
            }
        }
    }
    done
}

/// [`finish`] until nothing is left, for a process that ends soon. `false` =
/// something stays after a few seconds.
fn finish_soon(data_dir: &Path) -> bool {
    let until = std::time::Instant::now() + PATIENCE;
    while !finish(data_dir) {
        if std::time::Instant::now() >= until {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    true
}

/// `delete` (a [`wipe`] in `data_dir`), and for a few seconds what it had to
/// leave, for a process that ends soon. `false` = something stays, also in a
/// folder that could not even be closed, which [`finish`] leaves alone.
pub fn gone_soon(data_dir: &Path, delete: impl Fn() -> bool) -> bool {
    delete() || (finish_soon(data_dir) && delete())
}

/// The app's and the service's: [`finish`] now and every minute, on a thread
/// of its own, whoever is signed in.
pub fn keep_finishing(data_dir: &Path) {
    let dir = data_dir.to_path_buf();
    let spawned = std::thread::Builder::new().name("chat-files-finish".into()).spawn(move || loop {
        finish(&dir);
        std::thread::sleep(FINISH_EVERY);
    });
    if let Err(err) = spawned {
        log::warn!("chat files: begun deletions wait for the next start: {err}");
    }
}

/// [`wipe`] for every account of the data dir and its backends'.
pub fn wipe_all(data_dir: &Path) -> bool {
    wipe_all_if(data_dir, |_| true)
}

/// [`wipe_all`] of the folders `may` lets go (a reset's).
pub fn wipe_all_if(data_dir: &Path, may: impl Fn(&Path) -> bool) -> bool {
    let mut done = true;
    for dir in std::iter::once(data_dir.to_path_buf()).chain(backend_dirs(data_dir)) {
        for account in accounts(&dir) {
            if root(&dir, &account).is_ok_and(|root| may(&root)) {
                done &= wipe_one(&dir, &account);
            }
        }
    }
    done
}

/// The backends' half of a host's start: what an account that is not
/// `signed_in` left there goes. The others are their workers' to admit.
pub(crate) fn settle_backend(dir: &Path, signed_in: impl Fn(&str) -> bool) {
    for account in accounts(dir) {
        if !signed_in(&account) {
            wipe_one(dir, &account);
            reopen(dir, &account, || signed_in(&account));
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
    let entries = match root.parent().map(fs::read_dir) {
        Some(Ok(entries)) => entries,
        Some(Err(err)) => return err.kind() == ErrorKind::NotFound,
        None => return true,
    };
    let mut done = true;
    for entry in entries {
        done &= entry.is_ok_and(|entry| !entry.file_name().to_string_lossy().starts_with(GONE) || delete(&entry.path()));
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
        let Some(_alone) = lock_to_clean(&root) else { continue };
        if !delete(&dir) {
            log::warn!("chat files: something of an ended session's folder stays");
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
        let Some(_alone) = lock_to_clean(&root) else { continue };
        for entry in fs::read_dir(root.join(SESSIONS)).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // A clock that went backwards counts as young.
            let age = entry.metadata().and_then(|meta| meta.modified()).ok().map(|at| at.elapsed().unwrap_or_default());
            if keep.contains(&name) || age.is_none_or(|age| age < GRACE) {
                continue;
            }
            removed += usize::from(delete(&entry.path()));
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
            let Some(_alone) = lock_to_clean(&root) else { break };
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
    let shared = lock(&root, Take::Shared)?;
    Ok(Opening { root, _shared: shared })
}

/// [`opening`] of the folder `path` lies in, for whoever writes beside an
/// opened file; `None` = it lies in none.
pub fn opening_of(path: &Path) -> io::Result<Option<Opening>> {
    let in_account = |dir: &Path| dir.file_name().is_some_and(|name| name == DIR) && dir.ancestors().nth(2).is_some_and(|dir| dir.ends_with("accounts"));
    let Some(root) = path.ancestors().skip(1).find(|dir| in_account(dir)) else { return Ok(None) };
    Ok(Some(Opening { _shared: lock(root, Take::Shared)?, root: root.to_path_buf() }))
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

    /// The folder of one file for the system's player.
    pub fn played_dir(&self, attachment_id: &str) -> io::Result<PathBuf> {
        if !plain(attachment_id) {
            return Err(io::Error::new(ErrorKind::InvalidInput, "not an attachment id"));
        }
        let dir = self.root.join(PLAYED).join(attachment_id);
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

    /// Four threads that open files without a pause until they are refused.
    fn openers(dir: &Dir) -> Vec<std::thread::JoinHandle<()>> {
        let opener = |n: usize| {
            let data = dir.0.clone();
            std::thread::spawn(move || {
                while let Ok(open) = opening(&data, ACCOUNT) {
                    fs::write(open.file_dir("s", &format!("a-{n}")).unwrap().join("f"), "x").unwrap();
                }
            })
        };
        (0..4).map(opener).collect()
    }

    /// `work` on a thread of its own, which must end in time.
    fn in_time<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(work()));
        rx.recv_timeout(Duration::from_secs(30)).unwrap_or_else(|err| panic!("{what}: {err}"))
    }

    /// Windows may keep the closed folder: its empty lock, nothing else.
    fn assert_nothing_left(dir: &Dir) {
        if cfg!(windows) && dir.folder().exists() {
            let inside: Vec<_> = fs::read_dir(dir.folder()).unwrap().flatten().map(|entry| entry.file_name()).collect();
            assert_eq!((inside, fs::metadata(dir.folder().join(LOCK)).unwrap().len()), (vec![LOCK.into()], 0));
            assert_eq!(left(dir), [DIR]);
        } else {
            assert_eq!(left(dir), Vec::<String>::new());
        }
    }

    fn keeps_its_name(_: &Path, _: &Path) -> io::Result<()> {
        Err(ErrorKind::PermissionDenied.into())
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
        assert_nothing_left(&dir);
        assert!(opening(&dir.0, ACCOUNT).is_err(), "closed until the next sign-in");
        admit(&dir.0, ACCOUNT, || false).unwrap();
        assert_nothing_left(&dir); // Signed out while the host started.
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
        assert_nothing_left(&dir);
    }

    #[test]
    fn many_openers_and_a_wipe_leave_nothing() {
        let dir = Dir::new("race");
        for _ in 0..20 {
            admit(&dir.0, ACCOUNT, || true).unwrap();
            let openers = openers(&dir);
            std::thread::sleep(Duration::from_millis(5));
            let data = dir.0.clone();
            assert!(in_time("the sign-out", move || wipe(&data, ACCOUNT)));
            openers.into_iter().for_each(|opener| opener.join().unwrap());
            assert_nothing_left(&dir);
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
            // The wipe holds the lock here: a new open doesn't even ask for it.
            assert_eq!(opening(&dir.0, ACCOUNT).err().map(|err| err.kind()), Some(ErrorKind::NotFound));
            for n in 0..8 {
                let root = dir.folder();
                waiting.borrow_mut().push(std::thread::spawn(move || {
                    // As if it had looked before the mark was there.
                    let open = Opening { _shared: lock_checked(&root, Take::Shared)?, root };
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
        assert_nothing_left(&dir);
    }

    #[test]
    fn many_openers_and_a_wipe_that_keeps_the_name_leave_nothing() {
        let dir = Dir::new("race-no-rename");
        for _ in 0..20 {
            admit(&dir.0, ACCOUNT, || true).unwrap();
            let openers = openers(&dir);
            std::thread::sleep(Duration::from_millis(5));
            let root = dir.folder();
            assert!(in_time("the sign-out", move || wipe_folder(&root, keeps_its_name)));
            openers.into_iter().for_each(|opener| opener.join().unwrap());
            assert_eq!(fs::read_dir(dir.folder()).unwrap().count(), 1, "its empty lock");
        }
    }

    /// The clean-ups of a signed-in account refuse no open and wait for no gap.
    #[test]
    fn clean_ups_end_while_files_are_opened_all_the_time() {
        let dir = Dir::new("busy");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        dir.copy("ended", "a.png");
        let openers = openers(&dir);
        let data = dir.0.clone();
        in_time("the clean-ups", move || {
            admit(&data, ACCOUNT, || true).unwrap();
            purge_session(&data, "ended");
            sweep(&data, &[]);
            expire(&data, SystemTime::now(), |_| false);
        });
        assert!(openers.iter().all(|opener| !opener.is_finished()), "nobody was refused");
        let data = dir.0.clone();
        assert!(in_time("the sign-out", move || wipe(&data, ACCOUNT)));
        openers.into_iter().for_each(|opener| opener.join().unwrap());
        assert_nothing_left(&dir);
    }

    /// The process ended between the mark and the deletion.
    #[test]
    fn a_mark_left_behind_closes_until_the_next_start() {
        let dir = Dir::new("mark");
        let cut_short = || {
            admit(&dir.0, ACCOUNT, || true).unwrap();
            let copy = dir.copy("s-1", "a.png");
            drop(Mark::set(&dir.folder()).unwrap());
            assert!(opening(&dir.0, ACCOUNT).is_err() && download(&dir.0, ACCOUNT).is_err());
            purge_session(&dir.0, "s-1");
            assert!(copy.exists());
            copy
        };
        // Signed in again: the deletion is finished, then files open.
        let copy = cut_short();
        admit(&dir.0, ACCOUNT, || true).unwrap();
        assert!(!copy.exists() && marks(&dir.folder()).unwrap().is_empty() && dir.copy("s-1", "b.png").exists());
        // Still signed out.
        cut_short();
        settle(&dir.0, &[], |_| false);
        assert_nothing_left(&dir);
        // The same where the folder keeps its name.
        cut_short();
        assert!(wipe_folder(&dir.folder(), keeps_its_name));
        assert_eq!(fs::read_dir(dir.folder()).unwrap().count(), 1, "its empty lock");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        assert!(opening(&dir.0, ACCOUNT).is_ok());
    }

    /// Nobody can tell whether a sign-out has begun: closed.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_cant_be_listed_is_closed() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = Dir::new("unlisted");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let copy = dir.copy("s-1", "a.png");
        drop(Mark::set(&dir.folder()).unwrap());
        // Its files can be reached by name, the lock too.
        fs::set_permissions(dir.folder(), fs::Permissions::from_mode(0o300)).unwrap();
        if fs::read_dir(dir.folder()).is_ok() {
            return; // Root lists everything.
        }
        assert!(copy.exists() && lock_file(&dir.folder(), &Take::Shared).is_ok());
        for refused in [opening(&dir.0, ACCOUNT).map(|_| ()), download(&dir.0, ACCOUNT).map(|_| ()), lock_checked(&dir.folder(), Take::Shared).map(|_| ())] {
            assert_eq!(refused.unwrap_err().kind(), ErrorKind::PermissionDenied);
        }
        assert!(!empty(&dir.folder()));
        // The next start sets the folder's mode and finishes the sign-out.
        admit(&dir.0, ACCOUNT, || true).unwrap();
        assert!(!copy.exists() && dir.copy("s-1", "b.png").exists());
    }

    /// A start and a second sign-out leave a waiting sign-out its mark.
    #[test]
    fn a_waiting_sign_out_keeps_its_mark() {
        let dir = Dir::new("marks");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let running = opening(&dir.0, ACCOUNT).unwrap();
        let secret = running.file_dir("s-1", "a-1").unwrap().join("secret");
        let spawn = |work: fn(&Path)| {
            let data = dir.0.clone();
            std::thread::spawn(move || work(&data))
        };
        let wipes = [(); 2].map(|()| spawn(|data| assert!(wipe_folder(&root(data, ACCOUNT).unwrap(), keeps_its_name))));
        while marks(&dir.folder()).unwrap().len() < 2 {
            std::thread::sleep(PAUSE);
        }
        let start = spawn(|data| admit(data, ACCOUNT, || true).unwrap());
        std::thread::sleep(Duration::from_millis(200));
        assert!(wipes.iter().all(|wipe| !wipe.is_finished()) && !start.is_finished());
        assert_eq!((marks(&dir.folder()).unwrap().len(), opening(&dir.0, ACCOUNT).is_err()), (2, true));
        fs::write(&secret, "x").unwrap();
        drop(running);
        in_time("the sign-outs", move || wipes.into_iter().for_each(|wipe| wipe.join().unwrap()));
        in_time("the start", move || start.join().unwrap());
        assert!(!secret.exists() && marks(&dir.folder()).unwrap().is_empty() && opening(&dir.0, ACCOUNT).is_ok());
    }

    /// A file that can't be deleted until this is dropped, wherever its folder
    /// moves meanwhile. `None` = everything can be (root).
    struct Stuck {
        _handle: File,
    }
    fn stuck(path: &Path) -> Option<Stuck> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let handle = File::open(path.parent().unwrap()).unwrap();
            handle.set_permissions(fs::Permissions::from_mode(0o500)).unwrap();
            let held = Stuck { _handle: handle };
            fs::write(path.with_file_name("probe"), "").is_err().then_some(held)
        }
        // Another program that has it open without sharing its deletion.
        #[cfg(windows)]
        Some(Stuck { _handle: std::os::windows::fs::OpenOptionsExt::share_mode(OpenOptions::new().read(true), 3).open(path).unwrap() })
    }
    #[cfg(unix)]
    impl Drop for Stuck {
        fn drop(&mut self) {
            use std::os::unix::fs::PermissionsExt as _;
            self._handle.set_permissions(fs::Permissions::from_mode(0o700)).unwrap();
        }
    }

    /// Every file below the data dir but for locks.
    fn files(dir: &Path) -> Vec<String> {
        let mut files = Vec::new();
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.file_type().unwrap().is_dir() {
                files.extend(self::files(&entry.path()));
            } else if entry.file_name() != LOCK {
                files.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        files.sort();
        files
    }

    /// Every way out of an account: what can go goes at once, the last file
    /// with a later try, and another account's files stay.
    #[test]
    fn one_file_that_cant_go_keeps_no_other_and_goes_later() {
        type Way = fn(&Path, &Path);
        let ways: [(&str, Way); 5] = [
            ("sign-out", |data, _| assert!(!wipe(data, ACCOUNT))),
            ("sign-out, the folder keeps its name", |_, root| assert!(!wipe_folder(root, keeps_its_name))),
            ("removed backend", |data, _| assert!(!wipe_all(&runner_core::backends::backend_dir(data, "work")))),
            ("reset", |data, root| {
                // On both sides of the account's folder.
                let beside = ["account.json", "accounts.json", "z/settings.json"].map(|name| data.join(name));
                fs::create_dir_all(data.join("z")).unwrap();
                beside.iter().for_each(|file| fs::write(file, "x").unwrap());
                assert!(!wipe_folder(root, keeps_its_name));
                assert!(!delete(data) && !root.join(LOCK).exists());
            }),
            ("cut short after the mark", |_, root| {
                drop(Mark::set(root).unwrap());
                assert!(!finish_folder(root));
            }),
        ];
        for (way, out) in ways {
            let dir = Dir::new("stuck");
            let data = if way == "removed backend" { runner_core::backends::backend_dir(&dir.0, "work") } else { dir.0.clone() };
            let copy = |account: &str, session: &str, name: &str| {
                let path = opening(&data, account).unwrap().file_dir(session, name).unwrap().join(name);
                fs::write(&path, "x").unwrap();
                path
            };
            admit(&data, ACCOUNT, || true).unwrap();
            let paths: Vec<_> = (0..9).map(|n| copy(ACCOUNT, &format!("s-{}", n % 3), &format!("f-{n}"))).collect();
            let played = opening(&data, ACCOUNT).unwrap().played_dir("p-1").unwrap().join("clip.mp4");
            fs::write(&played, "x").unwrap();
            // The player has its copy open, or something else an agent's.
            let stays = if way == "reset" { &played } else { &paths[4] };
            let name = stays.file_name().unwrap().to_str().unwrap();
            let Some(held) = stuck(stays) else { return };
            let root = root(&data, ACCOUNT).unwrap();
            out(&dir.0, &root);
            assert_eq!(files(&dir.0), [name], "{way}");
            // Signed in beside it, meanwhile.
            admit(&data, "other", || true).unwrap();
            copy("other", "s-0", "kept");
            assert!(!finish(&dir.0) && opening(&data, ACCOUNT).is_err(), "{way}");
            assert_eq!(files(&dir.0), if name < "kept" { [name, "kept"] } else { ["kept", name] }, "{way}");
            drop(held);
            assert!(finish(&dir.0), "{way}");
            assert_eq!(files(&dir.0), ["kept"], "{way}");
            assert!(finish(&dir.0) && opening(&data, "other").is_ok());
            admit(&data, ACCOUNT, || true).unwrap();
            assert!(copy(ACCOUNT, "s-0", "new").exists());
        }
    }

    /// A folder that can't be closed is not taken for a finished one.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_cant_be_closed_is_said() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = Dir::new("unclosed");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let (path, root) = (dir.copy("s-1", "a.txt"), dir.folder());
        let mode = |file: &Path, mode| fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
        mode(&root.join(LOCK), 0o400);
        mode(&root, 0o500);
        if fs::write(root.join("probe"), "").is_ok() {
            return; // root
        }
        let gone = gone_soon(&dir.0, || wipe_all(&dir.0));
        let (finished, there) = (finish(&dir.0), path.exists());
        mode(&root, 0o700);
        mode(&root.join(LOCK), 0o600);
        assert!(finished && there && !gone, "{finished} {there} {gone}");
        assert!(gone_soon(&dir.0, || wipe_all(&dir.0)) && !path.exists());
    }

    /// A start with nobody signed in, in a process that only tries again.
    #[test]
    fn a_start_finishes_without_a_sign_in() {
        let dir = Dir::new("finish-start");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let copy = dir.copy("s-1", "a.png");
        let Some(held) = stuck(&copy) else { return };
        assert!(!wipe_folder(&dir.folder(), keeps_its_name));
        drop(held);
        keep_finishing(&dir.0);
        let data = dir.0.clone();
        in_time("the start's try", move || {
            while !files(&data).is_empty() {
                std::thread::sleep(PAUSE);
            }
        });
    }

    /// A sign-in between two tries: what it opened stays.
    #[test]
    fn a_sign_in_between_two_tries_keeps_its_files() {
        let dir = Dir::new("finish-sign-in");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let Some(held) = stuck(&dir.copy("old", "old.png")) else { return };
        assert!(!wipe_folder(&dir.folder(), keeps_its_name) && !finish(&dir.0));
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let new = dir.copy("s-1", "new.png");
        finish(&dir.0);
        drop(held);
        assert!(finish(&dir.0) && new.exists() && opening(&dir.0, ACCOUNT).is_ok());

        // At any moment: two hosts that try all the time.
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let hosts = [(); 2].map(|()| {
            let (data, stop) = (dir.0.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                    finish(&data);
                }
            })
        });
        for round in 0..100 {
            admit(&dir.0, ACCOUNT, || true).unwrap();
            let copy = dir.copy("s-1", "a.png");
            std::thread::sleep(Duration::from_millis(round % 4));
            assert!(copy.exists(), "round {round}");
            match round % 3 {
                0 => drop(Mark::set(&dir.folder()).unwrap()),
                1 => assert!(wipe_folder(&dir.folder(), keeps_its_name)),
                _ => drop(wipe(&dir.0, ACCOUNT)),
            }
        }
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        hosts.into_iter().for_each(|host| host.join().unwrap());
        finish(&dir.0);
        assert_eq!(files(&dir.0), Vec::<String>::new());
    }

    /// Nobody signed in, or a sign-in that can't be read: an open folder is
    /// never closed by a try, and a folder that isn't ours stays as it is.
    #[test]
    fn a_try_leaves_open_and_unknown_folders_alone() {
        let dir = Dir::new("finish-open");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let open = dir.copy("s-1", "a.png");
        let foreign = root(&dir.0, "foreign").unwrap().join("notes/b.png");
        fs::create_dir_all(foreign.parent().unwrap()).unwrap();
        fs::write(&foreign, "x").unwrap();
        let odd = root(&dir.0, "odd").unwrap();
        fs::create_dir_all(odd.join(LOCK)).unwrap();
        fs::write(odd.join("c.png"), "x").unwrap();
        assert!(finish(&dir.0));
        assert!(open.exists() && foreign.exists() && odd.join("c.png").exists() && opening(&dir.0, ACCOUNT).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_deletion_follows_no_link() {
        use std::os::unix::fs::symlink;
        let (dir, outside) = (Dir::new("links"), Dir::new("outside"));
        let kept = outside.0.join("kept");
        fs::write(&kept, "x").unwrap();
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let copy = dir.copy("s-1", "a.png");
        let session = copy.parent().unwrap().parent().unwrap();
        symlink(&outside.0, session.join("folder")).unwrap();
        symlink(&kept, session.join("file")).unwrap();
        let Some(_held) = stuck(&copy) else { return };
        assert!(!wipe_folder(&dir.folder(), keeps_its_name));
        assert_eq!(files(&dir.0), ["a.png"]);
        assert!(kept.exists());
        // A closed folder behind a link isn't looked at.
        let other = Dir::new("linked");
        admit(&other.0, ACCOUNT, || true).unwrap();
        other.copy("s-1", "b.png");
        fs::write(other.folder().join(LOCK), "").unwrap();
        symlink(other.folder().parent().unwrap(), dir.0.join("accounts/linked")).unwrap();
        finish(&dir.0);
        assert_eq!(files(&other.0), ["b.png"]);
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
            assert_nothing_left(&dir);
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
        assert_nothing_left(&dir);
        assert!(opening(&dir.0, "signed-in").is_ok());
    }

    /// Signed in between the look and the deletion: open at the end.
    #[test]
    fn a_sign_in_during_a_start_ends_with_an_open_folder() {
        for backend in [false, true] {
            let dir = Dir::new("settle-sign-in");
            admit(&dir.0, ACCOUNT, || true).unwrap();
            let copy = dir.copy("s-1", "a.png");
            let asked = std::cell::Cell::new(0);
            let signed_in = |_: &str| asked.replace(asked.get() + 1) > 0;
            if backend {
                settle_backend(&dir.0, signed_in);
            } else {
                settle(&dir.0, &[], signed_in);
            }
            assert!(!copy.exists() && dir.copy("s-1", "b.png").exists(), "{backend}");
        }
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

    // Unix: Windows opens no folder to set its time.
    #[cfg(unix)]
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

    /// A copy for the player outlives its use, never the app's next start or
    /// the account.
    #[test]
    fn copies_for_the_player_go_at_the_start_and_at_sign_out() {
        let dir = Dir::new("played");
        admit(&dir.0, ACCOUNT, || true).unwrap();
        let play = || {
            let path = opening(&dir.0, ACCOUNT).unwrap().played_dir("a-1").unwrap().join("clip.mp4");
            fs::write(&path, "x").unwrap();
            path
        };
        let (path, session) = (play(), dir.copy("s-1", "a.txt"));
        sweep(&dir.0, &["s-1".into()]);
        assert!(path.exists(), "a player may still read it");
        // Another account's, and one's with a backend of its own.
        let backend = runner_core::backends::backend_dir(&dir.0, "work");
        let others = [&dir.0, &backend].map(|data| {
            admit(data, "other", || true).unwrap();
            let path = opening(data, "other").unwrap().played_dir("a-1").unwrap().join("clip.mp4");
            fs::write(&path, "x").unwrap();
            path
        });
        forget_played(&dir.0);
        assert!(others.iter().all(|other| !other.exists()));
        assert!(!path.exists() && session.exists());
        let path = play();
        wipe(&dir.0, ACCOUNT);
        assert!(!path.exists());
        assert_nothing_left(&dir);
        assert!(opening(&dir.0, ACCOUNT).is_err());
    }
}
