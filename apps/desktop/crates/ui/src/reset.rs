//! The parts of "Reset IDE data" ([`crate::session::reset_ide_data`]) that
//! need no app: what it says to the server, what it deletes, and what the
//! sign-in screen says after the restart.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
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
    /// leads to them. Goes on after something that can't go.
    pub(crate) fn delete_around(&self, root: &Path) {
        match self.place(root) {
            Place::Kept => log::info!("[ui] reset: {} is the repositories' folder too, nothing in it is deleted", root.display()),
            Place::Elsewhere => delete(root),
            Place::Above => self.clear(root),
        }
    }

    fn clear(&self, dir: &Path) {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) => return log::warn!("[ui] reset: could not read {}: {err}", dir.display()),
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match self.place(&path) {
                Place::Kept => {}
                Place::Elsewhere => delete(&path),
                // A link on the way to one stays, and where it leads too.
                Place::Above if entry.file_type().is_ok_and(|kind| kind.is_dir()) => self.clear(&path),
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

fn delete(path: &Path) {
    let gone = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        // A link to a folder is one itself on Windows.
        Ok(_) => std::fs::remove_file(path).or_else(|err| std::fs::remove_dir(path).map_err(|_| err)),
        Err(err) => Err(err),
    };
    match gone {
        Err(err) if err.kind() != ErrorKind::NotFound => log::warn!("[ui] reset: could not fully delete {}: {err}", path.display()),
        _ => {}
    }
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

    #[cfg(unix)]
    #[test]
    fn links_are_known_and_never_followed() {
        use std::os::unix::fs::symlink;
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
