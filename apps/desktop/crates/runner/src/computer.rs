//! #EXP-2919: one computer = one device. The desktop app and the background
//! service (`exponential daemon install`) share the machine's data dir, its
//! agent logins and its sessions, yet each registered a device of its own
//! (EXP-403). Where the service runs for the account, it is always on and so
//! THE device; the app is a viewer beside it (`ui::ede_component::Role`).
//!
//! What the two tell each other, both through the service's data dir:
//! - the app asks [`service_dir`] whether the service serves its account;
//! - the app leaves [`note_desktop_app`]'s marker, and the service says so
//!   with [`DESKTOP_APP_CAP`]: such a device can be the voice device, and
//!   the app's former device may merge into it (`devices.merge`).

use std::path::{Path, PathBuf};

use runner_core::backends::Registry;

use crate::exponential_kind;

/// The service's device cap while the desktop app is on its computer
/// (`packages/domain-contract/src/desktop-app.ts`).
pub const DESKTOP_APP_CAP: &str = "desktop-app";

/// The marker in the data dir of the service's backend.
const DESKTOP_APP_FILE: &str = "desktop-app";

/// The file `exponential daemon install` writes (systemd user unit, launchd
/// agent).
pub fn service_file() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(dirs::home_dir()?.join("Library/LaunchAgents/at.exponential.cli.plist"))
    } else {
        Some(dirs::config_dir()?.join("systemd/user/exponential-daemon.service"))
    }
}

/// The key and value that start the service at sign-in on Windows.
pub const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
pub const RUN_VALUE: &str = "ExponentialService";

/// The Windows start entry as installed.
#[cfg(windows)]
pub fn run_entry() -> Option<String> {
    let output = terminal::process::background_command(terminal::process::system_tool("reg"))
        .args(["query", RUN_KEY, "/v", RUN_VALUE])
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.lines().find_map(|line| Some(line.split_once("REG_SZ")?.1.trim().to_string()))
}

#[cfg(not(windows))]
fn run_entry() -> Option<String> {
    None
}

/// The Windows start entry's launcher, log and arguments.
#[cfg(windows)]
pub fn run_command() -> Option<(PathBuf, PathBuf, Vec<String>)> {
    let line = run_entry()?;
    // Every part is quoted (a path never holds a quote).
    let mut parts = line.split('"').skip(1).step_by(2).map(str::to_string);
    let launcher = parts.next()?.into();
    let log = parts.find(|part| part != runner_service::SERVICE_ARG)?.into();
    Some((launcher, log, parts.collect()))
}

/// Whether this computer has something that can run the service.
pub fn can_run() -> bool {
    cfg!(any(windows, target_os = "macos")) || systemd_runs()
}

/// Whether systemd runs this computer (`sd_booted(3)`) or this user's units.
pub(crate) fn systemd_runs() -> bool {
    let user = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty());
    Path::new("/run/systemd/system").is_dir() || user.is_some_and(|dir| Path::new(&dir).join("systemd").is_dir())
}

/// Whether the installed systemd unit STARTS at sign-in: `daemon install`
/// writes the unit first and enables it after. The other systems':
/// [`crate::background::is_on`].
pub(crate) fn starts_at_sign_in(unit: &Path) -> bool {
    let (Some(dir), Some(name)) = (unit.parent(), unit.file_name()) else { return false };
    // `[Install] WantedBy=default.target`; the link is what `enable` makes.
    dir.join("default.target.wants").join(name).symlink_metadata().is_ok()
}

/// Whether the per-user service serves this process's data dir: installed,
/// and no `EXP_DATA_DIR` override or staging app (the installed one is another
/// dir's).
pub fn service_installed() -> bool {
    if crate::inside_app::stays_out() {
        return false;
    }
    if cfg!(windows) {
        return run_entry().is_some();
    }
    service_file().is_some_and(|file| file.exists())
}

/// The data dir the installed service serves `account_id` from; `None` = it
/// does not, and the app is this computer's device. Only the INSTALLED
/// service counts: a daemon started by hand is gone with its terminal.
/// #EXP-2931: with "Run in the background" off too: the app starts it.
pub fn service_dir(data_dir: &Path, account_id: &str) -> Option<PathBuf> {
    crate::background::is_on()?;
    served_dir(data_dir, account_id)
}

/// [`service_dir`] of a service known to be installed: its registry has the
/// account, and it ran (its device id is there; nothing mints one here).
/// Only from the app's OWN dir: a further account's backend keeps its run
/// records in a dir of its own, so it could not continue the app's sessions;
/// for that account the app stays the device.
pub fn served_dir(data_dir: &Path, account_id: &str) -> Option<PathBuf> {
    let registry = match Registry::load(data_dir) {
        Ok(registry) => registry?,
        Err(err) => {
            log::warn!("this computer's service: {err}");
            return None;
        }
    };
    let entry = registry.backends.iter().find(|entry| {
        entry.kind == exponential_kind::KIND && entry.config_str(exponential_kind::ACCOUNT_ID) == Some(account_id)
    })?;
    let dir = Registry::data_dir_of(entry, data_dir);
    (dir == data_dir && dir.join("cli-device-id").is_file()).then_some(dir)
}

/// The desktop app is (or no longer is) a viewer beside the service of
/// `service_dir`.
pub fn note_desktop_app(service_dir: &Path, here: bool) {
    let path = service_dir.join(DESKTOP_APP_FILE);
    let written = match (here, path.exists()) {
        (true, false) => std::fs::write(&path, "The desktop app runs on this computer (#EXP-2919).\n"),
        (false, true) => std::fs::remove_file(&path),
        _ => Ok(()),
    };
    if let Err(err) = written {
        log::warn!("{}: {err}", path.display());
    }
}

/// [`note_desktop_app`]'s marker, as the service reads it.
pub fn has_desktop_app(service_dir: &Path) -> bool {
    service_dir.join(DESKTOP_APP_FILE).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use runner_core::backends::Entry;

    struct Home(PathBuf);
    impl Home {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("exp-computer-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn entry(id: &str, kind: &str, account: &str, root: bool) -> Entry {
        Entry {
            id: id.into(),
            kind: kind.into(),
            config: serde_json::json!({ "accountId": account }),
            agents: Default::default(),
            added_at: None,
            root,
            adopted: root,
        }
    }

    #[test]
    fn the_service_serves_the_accounts_of_its_registry_once_it_ran() {
        let home = Home::new("service");
        let dir = home.path();
        assert_eq!(served_dir(dir, "a1"), None, "no service was ever here");
        let mut registry = Registry::default();
        registry.add(entry("me", exponential_kind::KIND, "a1", true)).unwrap();
        registry.add(entry("work", exponential_kind::KIND, "a2", false)).unwrap();
        registry.add(entry("local", "local", "a3", false)).unwrap();
        registry.save(dir).unwrap();
        assert_eq!(served_dir(dir, "a1"), None, "it has not run yet: no id to share");
        assert!(!dir.join("cli-device-id").exists(), "and none is minted by asking");

        let id = api::device_identity::cli_device_id(dir);
        let served = served_dir(dir, "a1").expect("the root backend's account");
        assert_eq!(served, dir);
        assert_eq!(api::device_identity::cli_device_id(&served), id);
        // A second account's backend has a dir of its own, without the app's
        // records: the app stays that account's device.
        let work = Registry::data_dir_of(&registry.backends[1], dir);
        std::fs::create_dir_all(&work).unwrap();
        api::device_identity::cli_device_id(&work);
        assert_eq!(served_dir(dir, "a2"), None);
        assert_eq!(served_dir(dir, "a3"), None, "not an Exponential account");
        assert_eq!(served_dir(dir, "a4"), None);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_unit_starts_at_sign_in_once_it_is_enabled() {
        let home = Home::new("unit");
        let unit = home.path().join("exponential-daemon.service");
        std::fs::write(&unit, "[Unit]\n").unwrap();
        assert!(!starts_at_sign_in(&unit));
        let wants = home.path().join("default.target.wants");
        std::fs::create_dir(&wants).unwrap();
        std::os::unix::fs::symlink(&unit, wants.join("exponential-daemon.service")).unwrap();
        assert!(starts_at_sign_in(&unit));
    }

    #[test]
    fn the_marker_comes_and_goes() {
        let home = Home::new("marker");
        assert!(!has_desktop_app(home.path()));
        note_desktop_app(home.path(), true);
        note_desktop_app(home.path(), true);
        assert!(has_desktop_app(home.path()));
        note_desktop_app(home.path(), false);
        note_desktop_app(home.path(), false);
        assert!(!has_desktop_app(home.path()));
    }
}
