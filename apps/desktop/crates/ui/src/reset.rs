//! The parts of "Reset IDE data" ([`crate::session::reset_ide_data`]) that
//! need no app: what it says to the server, what it deletes, and what the
//! sign-in screen says after the restart.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use api::accounts::AuthStore;
use api::users::{Left, KEY_LEFT, SERVER_MISSED};
use same_file::Handle;
use steer::enet::{identity_path, InstallKind};

/// The data dirs of this computer's backends that have their own.
fn backend_dirs(data_dir: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(data_dir.join(runner_core::backends::BACKENDS_DIR)).into_iter().flatten().flatten();
    entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())).map(|entry| entry.path()).collect()
}

// ── The server ─────────────────────────────────────────────────────────

/// Takes the background service's install of `account_id` off the account,
/// wherever it runs here: known by its own stored identity, never by a name.
/// Call it while the session of `trpc` still lives. BLOCKING.
pub(crate) fn revoke_service(trpc: &api::TrpcClient, data_dir: &Path, account_id: &str) -> Result<(), api::ApiError> {
    let mut done = Ok(());
    for dir in std::iter::once(data_dir.to_path_buf()).chain(backend_dirs(data_dir)) {
        done = done.and(steer::enet::revoke_stored_blocking(trpc, &identity_path(&dir, account_id, InstallKind::Daemon)));
    }
    done
}

/// Ends everything `account_id`'s sign-in (`token`) has on this computer: its
/// keys, the app's and the service's install, then the session. `Some` = what
/// stays on the server. BLOCKING.
pub(crate) fn leave(instance: &str, token: &str, data_dir: &Path, account_id: &str) -> Option<Left> {
    let trpc = api::TrpcClient::new(instance, Arc::new(api::StaticToken(token.to_string())));
    let keys = api::users::revoke_computer_keys(&trpc, data_dir, account_id);
    let app = steer::enet::revoke_stored_blocking(&trpc, &identity_path(data_dir, account_id, InstallKind::Desktop));
    let service = revoke_service(&trpc, data_dir, account_id);
    let session = api::AuthClient::new().sign_out(instance, token);
    stays(&keys, &app.and(service), &session)
}

/// What stays on the server after a reset, if anything.
pub(crate) fn stays(keys: &Result<bool, api::ApiError>, installs: &Result<(), api::ApiError>, session: &Result<(), api::ApiError>) -> Option<Left> {
    if installs.is_err() {
        return Some(SERVER_MISSED);
    }
    api::users::left(keys, session).filter(|left| *left != api::users::SIGNED_OUT)
}

/// The sign-ins of the backends with a data dir of their own, each once:
/// (dir, account, token). One the app has too (`tokens`) is the app's to end.
pub(crate) fn backend_sign_ins(data_dir: &Path, tokens: &[String]) -> Vec<(PathBuf, api::Account, String)> {
    let mut seen = tokens.to_vec();
    let mut found = Vec::new();
    for dir in backend_dirs(data_dir) {
        let auth = AuthStore::load(dir.clone());
        for account in auth.signed_in_accounts() {
            let Some(token) = auth.token(&account.id) else { continue };
            // Its worker lets go of the account now.
            auth.sign_out(&account.id);
            if !seen.contains(&token) {
                seen.push(token.clone());
                found.push((dir.clone(), account, token));
            }
        }
    }
    found
}

/// Whether an install of an account that isn't signed in any more may stay on
/// the server: nobody here can take it off. Ask before the sign-outs.
pub(crate) fn unreachable_installs(data_dir: &Path) -> bool {
    std::iter::once(data_dir.to_path_buf()).chain(backend_dirs(data_dir)).any(|dir| {
        let auth = AuthStore::load(dir.clone());
        let signed_out: Vec<_> = auth.accounts().into_iter().filter(|account| !account.is_local() && auth.token(&account.id).is_none()).collect();
        signed_out.iter().any(|account| {
            [InstallKind::Desktop, InstallKind::Daemon]
                .into_iter()
                .any(|kind| api::device_identity::stored_endpoint_id(&identity_path(&dir, &account.id, kind)).is_some())
        })
    })
}

/// Waits until every channel of `running` is closed, `within` at most in
/// all: what stays on the server. One that still runs may leave anything.
pub(crate) fn answers_within(running: &[flume::Receiver<Left>], within: Duration) -> Option<Left> {
    let deadline = Instant::now() + within;
    let mut stays = Vec::new();
    for over in running {
        loop {
            match over.recv_deadline(deadline) {
                Ok(left) => stays.push(left),
                Err(flume::RecvTimeoutError::Disconnected) => break,
                Err(flume::RecvTimeoutError::Timeout) => {
                    stays.push(SERVER_MISSED);
                    break;
                }
            }
        }
    }
    let missed = stays.iter().position(|left| *left == SERVER_MISSED).unwrap_or(0);
    stays.get(missed).copied()
}

// ── After the restart ──────────────────────────────────────────────────

/// What the restarted app says, in the data dir the reset just deleted.
const NOTE: &str = "reset-note";

pub(crate) fn note(data_dir: &Path, left: Option<Left>) {
    let Some((title, _)) = left else { return };
    if let Err(err) = std::fs::create_dir_all(data_dir).and_then(|()| std::fs::write(data_dir.join(NOTE), title)) {
        log::warn!("[ui] reset: the note for the next start was not written: {err}");
    }
}

/// The note of [`note`], once.
pub(crate) fn take_note(data_dir: &Path) -> Option<String> {
    let path = data_dir.join(NOTE);
    let title = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    let (title, what_to_do) = [SERVER_MISSED, KEY_LEFT].into_iter().find(|(known, _)| *known == title)?;
    Some(format!("{title}. {what_to_do}"))
}

// ── The folders ────────────────────────────────────────────────────────

/// How long [`Kept::close_chat_files`] waits for files that are being opened.
const CHAT_FILES_WAIT: Duration = Duration::from_millis(if cfg!(test) { 500 } else { 10_000 });

/// Every folder this computer's settings name for the repositories: the
/// app's `own` and those its backends were started with.
pub(crate) fn repos_folders(own: PathBuf, data_dir: &Path) -> Vec<PathBuf> {
    let mut folders = vec![own];
    for dir in backend_dirs(data_dir) {
        let settings = coding::Settings::default_path(&dir);
        if settings.exists() {
            let folder = coding::Settings::load(&settings).repos_root_path();
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
    }
    folders
}

/// Folders a deletion leaves as they are, wherever they lie. Folders are
/// compared as the file system knows them: a link, or other upper and lower
/// case, names the same one.
pub(crate) struct Kept {
    folders: Vec<PathBuf>,
    folder_ids: Vec<Handle>,
    /// The folders around them.
    above: Vec<PathBuf>,
    above_ids: Vec<Handle>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Kept,
    /// One of them lies in it.
    Above,
    Elsewhere,
}

impl Kept {
    pub(crate) fn new(folders: Vec<PathBuf>) -> Self {
        let folders: Vec<PathBuf> = folders.into_iter().map(|folder| std::path::absolute(&folder).unwrap_or(folder)).collect();
        let real: Vec<PathBuf> = folders.iter().filter_map(|folder| std::fs::canonicalize(folder).ok()).collect();
        let above: Vec<PathBuf> = folders.iter().chain(&real).flat_map(|folder| folder.ancestors().skip(1)).map(PathBuf::from).collect();
        Self {
            folder_ids: folders.iter().filter_map(|folder| id(folder)).collect(),
            above_ids: above.iter().filter_map(|folder| id(folder)).collect(),
            folders: folders.into_iter().chain(real).collect(),
            above,
        }
    }

    fn place(&self, path: &Path) -> Place {
        let own = id(path);
        let is = |paths: &[PathBuf], ids: &[Handle]| paths.iter().any(|one| one == path) || own.as_ref().is_some_and(|own| ids.contains(own));
        if is(&self.folders, &self.folder_ids) {
            Place::Kept
        } else if is(&self.above, &self.above_ids) {
            Place::Above
        } else {
            Place::Elsewhere
        }
    }

    /// Deletes `root` and everything in it but the kept folders and what
    /// leads to them. Goes on after something that can't go (Windows, while a
    /// program has it open): that is what it gives back.
    pub(crate) fn delete_around(&self, root: &Path) -> Vec<PathBuf> {
        let mut stays = Vec::new();
        match self.place(root) {
            Place::Kept => log::info!("[ui] reset: {} is the repositories' folder too, nothing in it is deleted", root.display()),
            Place::Elsewhere => delete(root, &mut stays),
            Place::Above => self.clear(root, &mut stays),
        }
        if !stays.is_empty() {
            log::warn!("[ui] reset: {} files in {} could not be deleted", stays.len(), root.display());
        }
        stays
    }

    /// Before [`Self::delete_around`]: closes the folders of the opened chat
    /// files, so that none is opened any more, and deletes them. Waits for the
    /// ones being opened, [`CHAT_FILES_WAIT`] in all. One in a kept folder, or around one, stays as it is.
    pub(crate) fn close_chat_files(&self, data_dir: &Path) {
        let inside = |folder: &Path| folder.ancestors().skip(1).take_while(|above| above.starts_with(data_dir)).any(|above| self.place(above) == Place::Kept);
        // What stays is in the list of what is deleted next.
        api::chat_files::wipe_all_within(data_dir, CHAT_FILES_WAIT, |folder| self.place(folder) == Place::Elsewhere && !inside(folder));
    }

    fn clear(&self, dir: &Path, stays: &mut Vec<PathBuf>) {
        for (path, is_dir) in entries(dir) {
            match self.place(&path) {
                Place::Kept => {}
                Place::Elsewhere => delete(&path, stays),
                // A link on the way to one stays, and where it leads too.
                Place::Above if is_dir => self.clear(&path, stays),
                Place::Above => {}
            }
        }
    }
}

/// Whether one of `roots` lies in `folder`, so that deleting it deletes
/// something in there.
pub(crate) fn lies_in(folder: &Path, roots: &[PathBuf]) -> bool {
    let folder_id = id(folder);
    roots.iter().any(|root| {
        let real = std::fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        let mut above = root.ancestors().skip(1).chain(real.ancestors().skip(1));
        above.any(|above| above == folder || (folder_id.is_some() && id(above) == folder_id))
    })
}

/// A folder's identity, through links. Never a file's: some block when opened.
fn id(path: &Path) -> Option<Handle> {
    path.is_dir().then(|| Handle::from_path(path).ok()).flatten()
}

/// What lies in `dir`, and whether it is a folder (a link is none): the files
/// first (the accounts and this computer's keys are among them), then the
/// folders by name.
fn entries(dir: &Path) -> Vec<(PathBuf, bool)> {
    let listed = match std::fs::read_dir(dir) {
        Ok(listed) => listed,
        Err(err) => {
            log::warn!("[ui] reset: could not read {}: {err}", dir.display());
            return Vec::new();
        }
    };
    let mut found: Vec<_> = listed.flatten().map(|entry| (entry.path(), entry.file_type().is_ok_and(|kind| kind.is_dir()))).collect();
    found.sort_by(|(a, a_dir), (b, b_dir)| (a_dir, a).cmp(&(b_dir, b)));
    found
}

/// Deletes `path` and everything in it, never what a link leads to. What
/// can't go is added to `stays`, and it goes on with the next.
fn delete(path: &Path, stays: &mut Vec<PathBuf>) {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return };
    if meta.is_dir() {
        for (path, is_dir) in entries(path) {
            if !is_dir || std::fs::remove_dir_all(&path).is_err() {
                delete(&path, stays);
            }
        }
    }
    let gone = match meta.is_dir() {
        true => std::fs::remove_dir(path),
        // A link to a folder is one itself on Windows.
        false => std::fs::remove_file(path).or_else(|err| std::fs::remove_dir(path).map_err(|_| err)),
    };
    // A folder stays with what is in it: that is named already.
    if gone.is_err_and(|err| err.kind() != ErrorKind::NotFound) && !stays.iter().any(|one| one.starts_with(path)) {
        stays.push(path.to_path_buf());
    }
}

// ── What could not be deleted ──────────────────────────────────────────

/// The files the last reset had to leave, for the app's next start.
const LEFT: &str = "reset-left";
/// How long a start waits for a program that still has one open.
const LEFT_WAITS: Duration = Duration::from_millis(500);
/// An account's own are tried again while the app runs: the service lets go
/// once its last read has ended, 90 s at most.
const LEFT_AGAIN: Duration = Duration::from_secs(15);
const LEFT_TRIES: u32 = 8;
/// Somebody signs in or opens a Local desktop: no more tries until the next
/// start.
static SOMEBODY: AtomicBool = AtomicBool::new(false);

pub(crate) fn somebody_comes() {
    SOMEBODY.store(true, Ordering::SeqCst);
}

/// The reset's: not while [`finish`] works on the list before it.
pub(crate) fn note_stays(data_dir: &Path, stays: &[PathBuf]) {
    if !stays.is_empty() {
        let _lock = api::accounts::sign_in_lock(data_dir);
        note_left(data_dir, stays);
    }
}

fn note_left(data_dir: &Path, stays: &[PathBuf]) {
    let paths: Vec<&str> = stays.iter().filter_map(|path| path.to_str()).collect();
    if paths.is_empty() {
        return;
    }
    let text = serde_json::to_string(&paths).unwrap_or_default();
    if let Err(err) = std::fs::create_dir_all(data_dir).and_then(|()| std::fs::write(data_dir.join(LEFT), text)) {
        log::warn!("[ui] reset: what stays was not noted for the next start: {err}");
    }
}

/// The app's start, before it reads anything of an account: deletes what the
/// last reset had to leave. The service never does it. It opens an account's
/// files only while that account is signed in, and then they stay.
pub fn finish(data_dir: &Path) {
    if !data_dir.join(LEFT).exists() {
        return;
    }
    finish_now(data_dir, At::Start);
    let data_dir = data_dir.to_path_buf();
    let again = move || {
        for _ in 0..LEFT_TRIES {
            if SOMEBODY.load(Ordering::SeqCst) || !data_dir.join(LEFT).exists() {
                return;
            }
            std::thread::sleep(LEFT_AGAIN);
            finish_now(&data_dir, At::Later(&SOMEBODY));
        }
    };
    if let Err(err) = std::thread::Builder::new().name("exp-reset-left".to_string()).spawn(again) {
        log::warn!("[ui] reset: what stays waits for the next start: {err}");
    }
}

fn finish_now(data_dir: &Path, at: At<'_>) {
    let mut roots = vec![data_dir.to_path_buf()];
    roots.extend(crate::window_size::app_data_dir().filter(|dir| dir != data_dir));
    // As the settings name it now.
    let own = coding::Settings::load(&coding::Settings::default_path(data_dir)).repos_root_path();
    finish_in(data_dir, &roots, &Kept::new(repos_folders(own, data_dir)), at);
}

#[derive(Clone, Copy)]
enum At<'a> {
    /// Nothing is open yet: everything listed.
    Start,
    /// The app runs: only accounts', whose sign-in needs the lock, while
    /// nobody is here or comes.
    Later(&'a AtomicBool),
}

fn finish_in(data_dir: &Path, roots: &[PathBuf], kept: &Kept, at: At<'_>) {
    let comes = || matches!(at, At::Later(somebody) if somebody.load(Ordering::SeqCst));
    if comes() {
        return;
    }
    // Nobody signs in meanwhile.
    let Ok(_lock) = api::accounts::sign_in_lock(data_dir) else { return };
    let at_start = matches!(at, At::Start);
    if !at_start && !nobody(data_dir) {
        return;
    }
    let note = data_dir.join(LEFT);
    let listed = std::fs::read_to_string(&note).ok().and_then(|text| serde_json::from_str::<Vec<PathBuf>>(&text).ok()).unwrap_or_default();
    let (mut left, mut waits): (Vec<PathBuf>, Vec<PathBuf>) =
        listed.into_iter().filter(|path| still_to_delete(path, data_dir, roots, kept)).partition(|path| at_start || matches!(owner(path, data_dir), Some((Owner::Account, _))));
    let deadline = Instant::now() + if at_start { LEFT_WAITS } else { Duration::ZERO };
    loop {
        left.retain(|path| comes() || !delete_one(path, roots));
        if left.is_empty() || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // The app uses the others again from now on.
    waits.append(&mut left);
    waits.retain(|path| owner(path, data_dir).is_some());
    let _ = std::fs::remove_file(&note);
    note_left(data_dir, &waits);
}

/// Whether `path` of the list may go: in one of `roots`, through no link, not
/// in a kept folder, and of nobody who is here (again).
fn still_to_delete(path: &Path, data_dir: &Path, roots: &[PathBuf], kept: &Kept) -> bool {
    let Some(root) = roots.iter().find(|root| path.starts_with(root) && path != root.as_path()) else { return false };
    let plain = path.components().all(|part| !matches!(part, std::path::Component::ParentDir));
    let way = || path.ancestors().skip(1).take_while(|above| above.starts_with(root));
    let real = |above: &Path| above == root || std::fs::symlink_metadata(above).is_ok_and(|meta| meta.is_dir());
    // The logs are written again already, the lock is held right now.
    if path.starts_with(data_dir.join("logs")) || path == data_dir.join("sign-in.lock") {
        return false;
    }
    if !plain || !way().all(|above| real(above) && kept.place(above) != Place::Kept) || kept.place(path) != Place::Elsewhere {
        return false;
    }
    match owner(path, data_dir) {
        Some((Owner::Account, id)) => ids(&accounts_of(data_dir)).is_some_and(|known| !known.contains(&id)),
        Some((Owner::LocalDesktop, id)) => ids(&desktops_of(data_dir)).is_some_and(|known| !known.contains(&id)),
        // The app's own: as it was before anybody was here.
        None => nobody(data_dir),
    }
}

fn accounts_of(data_dir: &Path) -> PathBuf {
    data_dir.join("accounts.json")
}

fn desktops_of(data_dir: &Path) -> PathBuf {
    data_dir.join("desktops").join("desktops.json")
}

/// No account and no Local desktop. One that can't be read may be somebody.
fn nobody(data_dir: &Path) -> bool {
    [accounts_of(data_dir), desktops_of(data_dir)].iter().all(|file| ids(file).is_some_and(|known| known.is_empty()))
}

enum Owner {
    Account,
    LocalDesktop,
}

/// Whose folder `path` lies in.
fn owner(path: &Path, data_dir: &Path) -> Option<(Owner, String)> {
    let of = |folder: PathBuf| path.strip_prefix(folder).ok()?.iter().next()?.to_str().map(String::from);
    of(data_dir.join("accounts")).map(|id| (Owner::Account, id)).or_else(|| of(data_dir.join("desktops").join("desktops")).map(|id| (Owner::LocalDesktop, id)))
}

/// Who `file` (the accounts, the Local desktops) names. `None` = nobody can
/// tell.
fn ids(file: &Path) -> Option<Vec<String>> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(err) => return (err.kind() == ErrorKind::NotFound).then(Vec::new),
    };
    let file: serde_json::Value = serde_json::from_str(&text).ok()?;
    let list = file.get("accounts").or_else(|| file.get("desktops"))?.as_array()?;
    list.iter().map(|one| one.get("id")?.as_str().map(String::from)).collect()
}

/// This one alone, and the folders around it that are empty then. `false` =
/// it is still there.
fn delete_one(path: &Path, roots: &[PathBuf]) -> bool {
    let gone = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir(path),
        // A link to a folder is one itself on Windows.
        Ok(_) => std::fs::remove_file(path).or_else(|err| std::fs::remove_dir(path).map_err(|_| err)),
        Err(err) => Err(err),
    };
    if gone.is_err_and(|err| err.kind() != ErrorKind::NotFound) {
        return false;
    }
    for above in path.ancestors().skip(1).take_while(|above| !roots.iter().any(|root| root == above)) {
        if std::fs::remove_dir(above).is_err() {
            break;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: PathBuf) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "x").unwrap();
        path
    }

    #[test]
    fn a_folder_inside_a_deleted_one_stays_as_it_is() {
        let tmp = crate::test_home::tempdir().unwrap();
        let data = tmp.path().join("data");
        let repos = data.join("my/repos");
        let kept = [write(repos.join("o/n/.git/HEAD")), write(repos.join("notes.txt")), write(repos.join(".hidden/a"))];
        let gone = [write(data.join("accounts.json")), write(data.join("accounts/a/key")), write(data.join("my/other.txt"))];
        let missing = tmp.path().join("nowhere");
        Kept::new(vec![missing, repos.clone()]).delete_around(&data);
        assert!(kept.iter().all(|path| path.exists()));
        assert!(gone.iter().all(|path| !path.exists()));
        assert_eq!(fs::read_dir(&data).unwrap().count(), 1);
        assert_eq!(fs::read_dir(data.join("my")).unwrap().count(), 1);
    }

    #[test]
    fn a_folder_around_a_deleted_one_keeps_everything_else() {
        let tmp = crate::test_home::tempdir().unwrap();
        let repos = tmp.path().join("repos");
        let data = repos.join("x/data");
        let kept = [write(repos.join("o/n/file")), write(repos.join("x/mine"))];
        let gone = write(data.join("accounts.json"));
        assert!(lies_in(&repos, &[data.clone()]));
        Kept::new(vec![repos.clone()]).delete_around(&data);
        assert!(kept.iter().all(|path| path.exists()));
        assert!(!gone.exists() && !data.exists());
    }

    #[test]
    fn the_same_folder_and_one_beside_it() {
        let tmp = crate::test_home::tempdir().unwrap();
        let data = tmp.path().join("data");
        let file = write(data.join("o/n/file"));
        let same = Kept::new(vec![data.clone()]);
        same.delete_around(&data);
        assert!(file.exists());
        assert!(!lies_in(&data, &[data.clone()]));
        // A name that only starts the same is another folder.
        let beside = tmp.path().join("data-2");
        let other = write(beside.join("a"));
        assert!(!lies_in(&data, &[beside.clone()]));
        same.delete_around(&beside);
        assert!(!other.exists() && file.exists());
        // Nothing there: nothing happens.
        same.delete_around(&tmp.path().join("missing"));
    }

    /// A link to a folder. Windows: a junction, which needs no right of its own.
    fn symlink(to: impl AsRef<Path>, link: impl AsRef<Path>) -> std::io::Result<()> {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(to, link);
        #[cfg(windows)]
        {
            // `mklink` takes a slash for a switch.
            let [link, to] = [link.as_ref(), to.as_ref()].map(|path| path.to_string_lossy().replace('/', "\\"));
            let done = std::process::Command::new("cmd").args(["/C", "mklink", "/J", &link, &to]).output()?;
            assert!(done.status.success() && fs::symlink_metadata(&link)?.file_type().is_symlink(), "{done:?}");
            Ok(())
        }
    }

    /// `path` can't be deleted while this lives: open in a program (Windows),
    /// or in a folder that lets nothing go.
    struct Held {
        #[cfg(windows)]
        _open: fs::File,
        #[cfg(unix)]
        dir: PathBuf,
    }

    impl Held {
        #[cfg(windows)]
        fn new(path: &Path) -> Self {
            use std::os::windows::fs::OpenOptionsExt as _;
            // Shared for reading and writing, not for deleting.
            Self { _open: fs::OpenOptions::new().read(true).share_mode(1 | 2).open(path).unwrap() }
        }

        #[cfg(unix)]
        fn new(path: &Path) -> Self {
            use std::os::unix::fs::PermissionsExt as _;
            let dir = path.parent().unwrap().to_path_buf();
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
            Self { dir }
        }
    }

    #[cfg(unix)]
    impl Drop for Held {
        fn drop(&mut self) {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700));
        }
    }

    /// Everything around a file that can't go is deleted all the same.
    #[test]
    fn a_held_file_keeps_only_itself() {
        let tmp = crate::test_home::tempdir().unwrap();
        let data = tmp.path().join("data");
        let held = write(data.join("accounts/a/chats/one"));
        let gone = [
            write(data.join("accounts.json")),
            write(data.join("key")),
            write(data.join("accounts/a/token")),
            write(data.join("accounts/b/key")),
            write(data.join("zz/last")),
        ];
        let repos = write(data.join("work/repos/o/file"));
        // All of it, and around a folder that stays.
        let hold = Held::new(&held);
        for kept in [vec![tmp.path().join("other")], vec![data.join("work/repos")]] {
            gone.iter().for_each(|path| drop(write(path.clone())));
            let inside = kept[0].starts_with(&data);
            if inside {
                write(repos.clone());
            }
            assert_eq!(Kept::new(kept).delete_around(&data), [held.clone()]);
            assert!(held.exists() && gone.iter().all(|path| !path.exists()), "{gone:?}");
            assert_eq!(repos.exists(), inside);
        }
        drop(hold);
        assert!(Kept::new(vec![tmp.path().join("other")]).delete_around(&data).is_empty() && !data.exists());
    }

    /// The opened chat files are closed and gone before the rest, in the
    /// backends' data dirs too, but never the repositories with them.
    #[test]
    fn opened_chat_files_go_first_and_never_a_kept_folder() {
        let tmp = crate::test_home::tempdir().unwrap();
        let data = tmp.path().join("data");
        let work = runner_core::backends::backend_dir(&data, "work");
        let open = |dir: &Path, account: &str| {
            api::chat_files::admit(dir, account, || true).unwrap();
            write(api::chat_files::opening(dir, account).unwrap().file_dir("s-1", "a-1").unwrap().join("a.png"))
        };
        let folder = |account: &str| data.join("accounts").join(account).join("chat-files");
        // Beside them, around the data dir, in one of them, one of them, around
        // one of them: (the folder, how many of the three files stay).
        for (repos, stay) in [
            (tmp.path().join("repos"), 0),
            (tmp.path().to_path_buf(), 0),
            (folder("a").join("mine"), 1),
            (folder("a"), 1),
            (data.join("accounts"), 2),
            (data.clone(), 3),
        ] {
            let files = [open(&data, "a"), open(&data, "b"), open(&work, "a")];
            let notes = write(repos.join("notes.txt"));
            let kept = Kept::new(vec![repos.clone()]);
            kept.close_chat_files(&data);
            assert_eq!(files.iter().filter(|file| file.exists()).count(), stay, "{}", repos.display());
            assert_eq!(api::chat_files::opening(&data, "b").is_ok(), stay > 1);
            assert!(notes.exists());
            kept.delete_around(&data);
            assert!(notes.exists());
            fs::remove_file(&notes).unwrap();
            let _ = fs::remove_dir_all(&data);
        }
    }

    /// An open that hangs: the reset goes on, nothing is opened meanwhile, and
    /// what that open writes later goes with the next start.
    #[test]
    fn a_hanging_open_holds_no_reset() {
        let tmp = crate::test_home::tempdir().unwrap();
        let data = tmp.path().join("data");
        let kept = Kept::new(vec![tmp.path().join("repos")]);
        for account in ["a", "b"] {
            api::chat_files::admit(&data, account, || true).unwrap();
        }
        let hanging = api::chat_files::opening(&data, "a").unwrap();
        write(hanging.file_dir("s-1", "a-1").unwrap().join("a.png"));
        write(data.join("settings.json"));
        let (done, over) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                kept.close_chat_files(&data);
                for account in ["a", "b"] {
                    assert!(api::chat_files::opening(&data, account).is_err() && api::chat_files::download(&data, account).is_err(), "{account}");
                }
                let stays = kept.delete_around(&data);
                assert!(stays.iter().all(|path| path.ends_with("chat-files/lock")), "{stays:?}");
                assert!(api::chat_files::opening(&data, "a").is_err());
                done.send(()).unwrap();
            });
            over.recv_timeout(Duration::from_secs(20)).expect("the reset ends");
        });
        let late = write(hanging.file_dir("s-1", "a-2").unwrap().join("late.png"));
        drop(hanging);
        assert!(api::chat_files::opening(&data, "a").is_err());
        finish_in(&data, &[data.clone()], &kept, At::Start);
        assert!(api::chat_files::finish(&data) && !late.exists());
    }

    /// The folder for the chat files is a link to somebody's folder: only the
    /// link goes, also when it leads to the repositories.
    #[test]
    fn a_chat_files_link_is_not_followed() {
        let tmp = crate::test_home::tempdir().unwrap();
        for (to, repos) in [("theirs", "repos"), ("repos", "repos")] {
            let data = tmp.path().join("data");
            let theirs = write(tmp.path().join(to).join("sessions/s-1/a-1/a.png"));
            write(data.join("accounts/a/token"));
            symlink(tmp.path().join(to), data.join("accounts/a/chat-files")).unwrap();
            let kept = Kept::new(vec![tmp.path().join(repos)]);
            kept.close_chat_files(&data);
            kept.delete_around(&data);
            assert!(theirs.exists() && !data.join("accounts/a/token").exists(), "{to}");
            api::chat_files::finish(&data);
            assert!(theirs.exists(), "{to}");
            let _ = fs::remove_file(data.join("accounts/a/chat-files")).or_else(|_| fs::remove_dir(data.join("accounts/a/chat-files")));
            let _ = fs::remove_dir_all(&data);
        }
    }

    /// A held chat file is on the list, and its account signs in again before
    /// it went: the folder it opens then has the same paths, and the tries
    /// that come later leave all of it.
    #[test]
    fn a_new_sign_ins_chat_files_survive_the_list() {
        let tmp = crate::test_home::tempdir().unwrap();
        let data = tmp.path().join("data");
        let roots = [data.clone()];
        let kept = Kept::new(vec![tmp.path().join("repos")]);
        let open = || api::chat_files::opening(&data, "a").unwrap().file_dir("s-1", "a-1").unwrap().join("a.png");
        let sign_in = || {
            fs::write(data.join("accounts.json"), r#"{"accounts":[{"id":"a"}]}"#).unwrap();
            api::chat_files::admit(&data, "a", || true).unwrap();
        };
        fs::create_dir_all(&data).unwrap();
        sign_in();
        let held = write(open());
        let lock = data.join("accounts/a/chat-files/lock");

        // The reset and the start after it, while the file is held.
        let hold = Held::new(&held);
        if cfg!(windows) {
            // Elsewhere the folder is renamed away with what is held.
            kept.close_chat_files(&data);
        }
        let stays = kept.delete_around(&data);
        assert!(stays.contains(&held) && api::chat_files::opening(&data, "a").is_err());
        // As if its lock had been held too.
        let list = [held.clone(), lock.clone()];
        note_left(&data, &list);
        finish_in(&data, &roots, &kept, At::Start);
        assert!(held.exists() && data.join(LEFT).exists());

        // The sign-in, and the same file opened again. The next tries, with
        // and without a word of the sign-in, and the next start.
        drop(hold);
        sign_in();
        assert!(!held.exists());
        let again = write(open());
        assert_eq!(again, held);
        for at in [At::Later(&AtomicBool::new(true)), At::Later(&AtomicBool::new(false)), At::Start] {
            note_left(&data, &list);
            finish_in(&data, &roots, &kept, at);
            api::chat_files::finish(&data);
            assert!(again.exists() && !fs::read_to_string(&lock).unwrap().is_empty());
            assert!(api::chat_files::opening(&data, "a").is_ok());
        }
        assert!(!data.join(LEFT).exists());
    }

    /// The next start deletes what had to stay, and the list with it.
    #[test]
    fn the_next_start_deletes_what_was_held() {
        let tmp = crate::test_home::tempdir().unwrap();
        let data = tmp.path().join("data");
        let (chats, log) = (write(data.join("accounts/a/chats/one")), write(data.join("talk/log")));
        let kept = Kept::new(vec![tmp.path().join("repos")]);
        let roots = [data.clone()];
        let (hold, hold_log) = (Held::new(&chats), Held::new(&log));
        note_left(&data, &kept.delete_around(&data));
        assert!(chats.exists() && log.exists());
        // An account's file that is still held waits for the next time; the
        // app's own is the app's again.
        finish_in(&data, &roots, &kept, At::Start);
        assert!(chats.exists() && log.exists());
        drop((hold, hold_log));
        finish_in(&data, &roots, &kept, At::Start);
        assert!(!data.join("accounts").exists() && !data.join(LEFT).exists());
        assert!(log.exists());

        note_left(&data, &[log.clone()]);
        finish_in(&data, &roots, &kept, At::Start);
        assert!(!log.exists() && !data.join(LEFT).exists());
    }

    /// While the app runs only accounts' files go, and a Local desktop's wait.
    #[test]
    fn a_running_app_deletes_only_what_accounts_left() {
        let tmp = crate::test_home::tempdir().unwrap();
        let data = tmp.path().join("data");
        let (account, local, own) = (write(data.join("accounts/a/chats")), write(data.join("desktops/desktops/l/local")), write(data.join("log")));
        note_stays(&data, &[account.clone(), local.clone(), own.clone()]);
        let kept = Kept::new(vec![tmp.path().join("repos")]);
        finish_in(&data, &[data.clone()], &kept, At::Later(&AtomicBool::new(false)));
        assert!(!account.exists() && local.exists() && own.exists());
        finish_in(&data, &[data.clone()], &kept, At::Start);
        assert!(!local.exists() && own.exists() && !data.join(LEFT).exists());
    }

    /// Between two tries somebody signs in: their files stay, at the next
    /// start too.
    #[test]
    fn a_sign_in_between_two_tries_keeps_everything() {
        let tmp = crate::test_home::tempdir().unwrap();
        let data = tmp.path().join("data");
        let (kept, roots) = (Kept::new(vec![tmp.path().join("repos")]), [data.clone()]);
        let user: api::AuthUser = serde_json::from_value(serde_json::json!({ "id": "one", "email": "one@example.com" })).unwrap();
        let sign_in = || AuthStore::load(data.clone()).sign_in("http://127.0.0.1:9", "token", &user).unwrap().id;
        let id = sign_in();
        let files = [write(data.join("accounts").join(&id).join("chats")), write(data.join("accounts/other/chats"))];
        fs::remove_file(data.join("accounts.json")).unwrap();
        note_stays(&data, &files);

        // Somebody is about to: no more tries.
        let comes = AtomicBool::new(true);
        finish_in(&data, &roots, &kept, At::Later(&comes));
        assert!(files.iter().all(|path| path.exists()));

        // Signed in meanwhile, by another program even.
        let nobody = AtomicBool::new(false);
        let holds = [Held::new(&files[0]), Held::new(&files[1])];
        finish_in(&data, &roots, &kept, At::Later(&nobody));
        assert!(data.join(LEFT).exists());
        drop(holds);
        assert_eq!(sign_in(), id);
        finish_in(&data, &roots, &kept, At::Later(&nobody));
        assert!(files.iter().all(|path| path.exists()));
        finish_in(&data, &roots, &kept, At::Start);
        assert!(files[0].exists() && !files[1].exists() && !data.join(LEFT).exists());
    }

    /// Whoever is here again keeps everything.
    #[test]
    fn a_new_sign_in_keeps_its_files() {
        let tmp = crate::test_home::tempdir().unwrap();
        let data = tmp.path().join("data");
        let kept = Kept::new(vec![tmp.path().join("repos")]);
        let (a, b) = (write(data.join("accounts/a/chats")), write(data.join("accounts/b/chats")));
        let (local, old) = (write(data.join("desktops/desktops/l/local")), write(data.join("desktops/desktops/old/local")));
        let own = write(data.join("log"));
        let all = [a.clone(), b.clone(), local.clone(), old.clone(), own.clone()];
        // A file nobody can read: nothing of it goes.
        fs::write(data.join("accounts.json"), "{").unwrap();
        fs::write(data.join("desktops/desktops.json"), "{").unwrap();
        note_left(&data, &all);
        finish_in(&data, &[data.clone()], &kept, At::Start);
        assert!(all.iter().all(|path| path.exists()));

        fs::write(data.join("accounts.json"), r#"{"accounts":[{"id":"a"}]}"#).unwrap();
        fs::write(data.join("desktops/desktops.json"), r#"{"desktops":[{"id":"l"}]}"#).unwrap();
        note_left(&data, &all);
        finish_in(&data, &[data.clone()], &kept, At::Start);
        assert!(a.exists() && local.exists() && own.exists());
        assert!(!b.exists() && !old.exists() && !data.join(LEFT).exists());
    }

    /// A Local desktop without any account keeps the app's own files too, its
    /// index first of all.
    #[test]
    fn a_new_local_desktop_keeps_its_index() {
        let tmp = crate::test_home::tempdir().unwrap();
        let data = tmp.path().join("data");
        let (kept, roots) = (Kept::new(vec![tmp.path().join("repos")]), [data.clone()]);
        let (index, own) = (data.join("desktops/desktops.json"), write(data.join("log")));
        write(data.join("desktops/other"));
        for text in [r#"{"desktops":[{"id":"new"}]}"#, "{"] {
            fs::write(&index, text).unwrap();
            note_left(&data, &[index.clone(), own.clone()]);
            finish_in(&data, &roots, &kept, At::Start);
            assert!(own.exists());
            assert_eq!(fs::read_to_string(&index).unwrap(), text);
        }
        fs::write(&index, r#"{"desktops":[]}"#).unwrap();
        note_left(&data, &[own.clone()]);
        finish_in(&data, &roots, &kept, At::Start);
        assert!(!own.exists());
    }

    /// The list alone never leads anywhere else.
    #[test]
    fn a_list_reaches_only_the_apps_own_files() {
        let tmp = crate::test_home::tempdir().unwrap();
        let (data, out) = (tmp.path().join("data"), tmp.path().join("out"));
        let repos = data.join("work/repos");
        let stays = [write(out.join("theirs")), write(repos.join("o/file"))];
        write(data.join("x"));
        symlink(&out, data.join("link")).unwrap();
        let listed = [
            stays[0].clone(),
            stays[1].clone(),
            data.join("link/theirs"),
            data.join("../out/theirs"),
            repos.clone(),
            data.join("work"),
            data.clone(),
            tmp.path().join("data-2"),
        ];
        note_left(&data, &listed);
        finish_in(&data, &[data.clone()], &Kept::new(vec![repos.clone()]), At::Start);
        assert!(stays.iter().all(|path| path.exists()) && data.join("x").exists() && !data.join(LEFT).exists());
        // A folder goes only when it is empty.
        let full = write(data.join("full/file"));
        note_left(&data, &[data.join("full"), data.join("link")]);
        finish_in(&data, &[data.clone()], &Kept::new(vec![repos]), At::Start);
        assert!(full.exists() && stays[0].exists() && fs::symlink_metadata(data.join("link")).is_err());
    }

    #[test]
    fn links_are_known_and_never_followed() {
        let tmp = crate::test_home::tempdir().unwrap();
        let (data, out) = (tmp.path().join("data"), tmp.path().join("out"));
        let inside = write(data.join("real/repos/o/file"));
        let gone = write(data.join("real/gone"));
        let foreign = write(out.join("theirs"));
        symlink(&out, data.join("leads-out")).unwrap();
        // The setting names it through a link outside.
        let named = tmp.path().join("repos");
        symlink(data.join("real/repos"), &named).unwrap();
        Kept::new(vec![named]).delete_around(&data);
        assert!(inside.exists() && foreign.exists() && !gone.exists());
        assert!(fs::symlink_metadata(data.join("leads-out")).is_err());

        // Through a link in the deleted folder, which leads out.
        let repos = out.join("repos");
        let file = write(repos.join("o/file"));
        symlink(&out, data.join("link")).unwrap();
        let other = write(data.join("other"));
        Kept::new(vec![data.join("link/repos")]).delete_around(&data);
        assert!(file.exists() && foreign.exists() && data.join("link/repos/o/file").exists() && !other.exists());

        // The deleted folder is a link itself.
        let linked = tmp.path().join("data-link");
        symlink(&data, &linked).unwrap();
        let (inside, other) = (write(inside), write(data.join("other")));
        Kept::new(vec![data.join("real/repos")]).delete_around(&linked);
        assert!(inside.exists() && !other.exists());
    }

    #[test]
    fn upper_and_lower_case_name_one_folder_where_they_do() {
        let tmp = crate::test_home::tempdir().unwrap();
        let file = write(tmp.path().join("Data/Repos/o/file"));
        let other = write(tmp.path().join("Data/other"));
        let typed = tmp.path().join("data/repos");
        let same = typed.exists();
        Kept::new(vec![typed]).delete_around(&tmp.path().join("Data"));
        assert!(!other.exists());
        assert_eq!(file.exists(), same);
    }

    #[test]
    fn a_reset_waits_for_the_answers_but_not_forever() {
        let (first, first_over) = flume::bounded::<Left>(1);
        let (second, second_over) = flume::bounded::<Left>(1);
        let running = [first_over, second_over];
        let from = Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            first.send(KEY_LEFT).unwrap();
        });
        assert_eq!(answers_within(&running, Duration::from_millis(400)), Some(SERVER_MISSED), "one never answers");
        assert!(from.elapsed() >= Duration::from_millis(400));
        drop(second);
        assert_eq!(answers_within(&running, Duration::from_secs(60)), None);
    }

    #[test]
    fn what_stays_is_said_once_after_the_restart() {
        let tmp = crate::test_home::tempdir().unwrap();
        let data = tmp.path().join("data");
        note(&data, None);
        assert!(!data.exists());
        note(&data, Some(SERVER_MISSED));
        assert_eq!(take_note(&data).as_deref(), Some("Couldn't reach Exponential to sign out there. Remove this computer under Settings → Devices."));
        assert_eq!(take_note(&data), None);
        fs::write(data.join(NOTE), "something else").unwrap();
        assert_eq!(take_note(&data), None);
    }

    #[test]
    fn an_install_that_stays_is_said() {
        let refused = || Err(api::ApiError::Unauthorized);
        assert_eq!(stays(&Ok(true), &Ok(()), &Ok(())), None);
        assert_eq!(stays(&Ok(true), &refused(), &Ok(())), Some(SERVER_MISSED));
        assert_eq!(stays(&refused().map(|()| true), &Ok(()), &Ok(())), Some(KEY_LEFT));
    }

    #[test]
    fn a_backends_sign_in_is_found_once_and_ended_here() {
        let tmp = crate::test_home::tempdir().unwrap();
        let sign_in = |dir: PathBuf, user: &str, token: &str| {
            fs::create_dir_all(&dir).unwrap();
            let auth = AuthStore::load(dir);
            let account = api::Account {
                id: api::accounts::account_id_for("https://x.example", user),
                instance_url: "https://x.example".into(),
                user_id: user.into(),
                email: format!("{user}@x.example"),
                name: None,
                is_admin: false,
                onboarding_completed_at: None,
            };
            auth.mirror(&account, Some(token)).unwrap();
        };
        sign_in(tmp.path().join("backends/work"), "ada", "t-ada");
        sign_in(tmp.path().join("backends/same"), "sam", "t-sam");
        fs::create_dir_all(tmp.path().join("backends/local")).unwrap();
        let found = backend_sign_ins(tmp.path(), &["t-sam".to_string()]);
        assert_eq!(found.iter().map(|(_, account, token)| (account.user_id.as_str(), token.as_str())).collect::<Vec<_>>(), [("ada", "t-ada")]);
        for dir in ["work", "same"] {
            assert!(AuthStore::load(tmp.path().join("backends").join(dir)).signed_in_accounts().is_empty());
        }
        // Signed out by now: only a stored identity says that one may stay.
        assert!(!unreachable_installs(tmp.path()));
        let id = api::accounts::account_id_for("https://x.example", "ada");
        steer::enet::load_or_create_identity(&identity_path(&tmp.path().join("backends/work"), &id, InstallKind::Daemon)).unwrap();
        assert!(unreachable_installs(tmp.path()));
    }
}
