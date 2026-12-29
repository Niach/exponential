//! #EDE-227: eDE mode. On Exponential Desktop the app runs as a component of
//! the session (`exponential-app`, started by the compositor) and is the
//! login's holder: the account, the install and the keys (#AOS-1: a
//! viewer install, the computer's daemon is the device and runs the coding
//! sessions, [`Role`]). The desktop around it is its chrome, so here it has
//!
//! - no login and no onboarding: the shell's Connect is the one sign-in; a
//!   window opened while signed out offers the way there and nothing else;
//! - no title bar or window frame of its own: its windows ask the compositor
//!   for server-side decorations (eDE's frame, the theme's tokens);
//! - no rail or navigation of its own: the shell links into it;
//! - no updater of its own: the `exponential-app` package's unit upgrades
//!   the binary and the app restarts onto it (#EDE-293, `package_update`).
//!
//! The standalone app (Cinnamon, macOS, Windows, an AppImage on eDE) is
//! untouched: none of this is set there. Its [`Role`] follows whether the
//! computer has the service (#EXP-2919).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

static COMPONENT: AtomicBool = AtomicBool::new(false);

/// This process is eDE's component. Called once from `app`, before
/// `app.run`.
pub fn set_component() {
    COMPONENT.store(true, Ordering::SeqCst);
}

/// This process is eDE's component (eDE mode).
pub fn is_component() -> bool {
    COMPONENT.load(Ordering::Relaxed)
}

/// #EXP-2919: per login, the data dir of the computer's service where that
/// serves it ([`runner::computer::service_dir`]). Asked ONCE per login and
/// process: a service installed (or removed) while the app runs counts from
/// the app's next start, so a running device never changes hands.
#[derive(Default)]
struct Logins {
    settled: BTreeMap<String, Option<PathBuf>>,
    current: Option<String>,
    /// eDE's component: the logins whose service is told ([`tell_service`]).
    told: BTreeSet<String>,
}

static LOGINS: Mutex<Logins> = Mutex::new(Logins { settled: BTreeMap::new(), current: None, told: BTreeSet::new() });

fn logins() -> MutexGuard<'static, Logins> {
    LOGINS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// #EXP-2939: has this computer's service serve the account, installing the
/// app's own where there is none ([`set_bring_service`]).
type BringService = fn(&Path, &api::Account) -> bool;
static BRING: std::sync::OnceLock<BringService> = std::sync::OnceLock::new();

/// Called once from `app`, before `app.run`; a build that never does stays
/// the computer's device where no service is installed.
pub fn set_bring_service(bring: BringService) {
    let _ = BRING.set(bring);
}

/// The data dir of the service that serves `account`, brought along if need
/// be.
fn service_of(account: &api::Account, data_dir: &Path) -> Option<PathBuf> {
    runner::computer::service_dir(data_dir, &account.id)
        // Not where the app was moved: the service has to follow.
        .filter(|_| !runner::inside_app::program().is_some_and(|program| runner::inside_app::moved(data_dir, &program)))
        .or_else(|| {
            BRING.get()?(data_dir, account).then(|| runner::computer::service_dir(data_dir, &account.id)).flatten()
        })
}

/// How often [`tell_service`] looks at first, and once that took a minute.
const TELL_SOON: Duration = Duration::from_secs(2);
const TELL_LATER: Duration = Duration::from_secs(30);

/// On eDE the service has to say that the app is here too, or this computer
/// can't be the voice device. It is asked beside the app, until it serves the
/// login: a new sign-in is the app's first, and at the login of the person
/// either may be up first.
fn tell_service(account: &api::Account, data_dir: &Path) {
    if !logins().told.insert(account.id.clone()) {
        return;
    }
    let (id, data_dir) = (account.id.clone(), data_dir.to_path_buf());
    let spawned = std::thread::Builder::new().name("tell-service".into()).spawn(move || {
        let since = Instant::now();
        while !tell(runner::computer::service_dir(&data_dir, &id)) {
            std::thread::sleep(if since.elapsed() < Duration::from_secs(60) { TELL_SOON } else { TELL_LATER });
        }
    });
    if let Err(err) = spawned {
        log::warn!("tell this computer's service about the app: {err}");
    }
}

/// `false` = no service serves the login yet.
fn tell(service: Option<PathBuf>) -> bool {
    let Some(dir) = service else { return false };
    runner::computer::note_desktop_app(&dir, true);
    log::info!("this computer's service knows of the app");
    true
}

/// The login the app runs on: its role from here on ([`Role::current`]).
/// Before anything of the device side starts for it.
pub fn settle(account: &api::Account, data_dir: &Path) -> Role {
    if account.is_local() {
        return Role::current();
    }
    if is_component() {
        tell_service(account, data_dir);
        return Role::current();
    }
    let mut logins = logins();
    let service = logins
        .settled
        .entry(account.id.clone())
        .or_insert_with(|| service_of(account, data_dir))
        .clone();
    logins.current = Some(account.id.clone());
    drop(logins);
    let role = Role::of(service.is_some());
    // The service says whether the app is here; one started by hand serves
    // the machine's own dir and must not keep an old marker.
    runner::computer::note_desktop_app(service.as_deref().unwrap_or(data_dir), role == Role::Viewer);
    if role.is_device() {
        crate::device_merge::reopen(account, data_dir);
    }
    log::info!("this computer's Exponential device: {}", if role.is_device() { "the app" } else { "its service" });
    role
}

/// The data dir of the service that is this computer's device for the
/// login; `None` = the app is the device itself (or eDE's component).
pub fn service_dir() -> Option<PathBuf> {
    let logins = logins();
    logins.settled.get(logins.current.as_ref()?)?.clone()
}

/// #AOS-1: what this install is to the server. One computer is one device:
/// where its background service serves the login (#EXP-2919), and always on
/// eDE, the computer's daemon is the device (`cli-device-id`; the eDE
/// package installs it as the standard `exponential daemon install`
/// service) and the app is a VIEWER install, like the phone apps: its eNet
/// node and its install registration (`installs.register`, its own identity,
/// no device row), and none of the device side. Everywhere else the app is
/// the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Device,
    Viewer,
}

impl Role {
    /// The role of this process.
    pub fn current() -> Self {
        Self::of(is_component() || service_dir().is_some())
    }

    /// `daemon` = the computer's daemon is its device.
    pub fn of(daemon: bool) -> Self {
        if daemon { Role::Viewer } else { Role::Device }
    }

    /// `devices.register`, device presence (the steer control channel), the
    /// heartbeat, the pickup of its `sessions` rows, the reconcile, the
    /// launch-defaults push: a device's alone.
    pub fn is_device(self) -> bool {
        self == Role::Device
    }

    /// The eNet node runs for both: chats are sealed and caught up over it,
    /// and installs are approved on it.
    pub fn runs_enet_node(self) -> bool {
        true
    }

    /// The device row the eNet install registers under (`installs.register`
    /// `deviceId`): a viewer has none, so it never stands for the daemon's
    /// row nor brings the app's old one back.
    pub fn install_device_id(self, data_dir: &std::path::Path) -> Option<String> {
        self.is_device().then(|| api::device_identity::device_id(data_dir))
    }

    /// This computer's Exponential device id: the app's own install id for a
    /// device, the computer's daemon's for a viewer (This Device, the
    /// composer's "this computer", Share desktop, the Models report).
    pub fn device_id(self, data_dir: &std::path::Path) -> String {
        match self {
            Role::Device => api::device_identity::device_id(data_dir),
            Role::Viewer => api::device_identity::cli_device_id(service_dir().as_deref().unwrap_or(data_dir)),
        }
    }
}

/// #AOS-1: this computer's Exponential device id ([`Role::device_id`]).
pub fn device_id(data_dir: &std::path::Path) -> String {
    Role::current().device_id(data_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On eDE too: a service that comes later still hears of the app.
    #[test]
    fn the_service_is_told_once_it_is_there() {
        let dir = std::env::temp_dir().join(format!("ede-tell-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!tell(None));
        assert!(!runner::computer::has_desktop_app(&dir));
        assert!(tell(Some(dir.clone())));
        assert!(runner::computer::has_desktop_app(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// #AOS-1: on eDE the app is a viewer: no device side of its own, its
    /// eNet node kept, its install under no device row, the daemon's id as
    /// the computer's. Elsewhere the app is the device, as before.
    #[test]
    fn the_component_is_a_viewer_and_the_daemon_the_device() {
        let dir = crate::test_home::tempdir().unwrap();
        let viewer = Role::of(true);
        assert_eq!(viewer, Role::Viewer);
        assert!(!viewer.is_device());
        assert!(viewer.runs_enet_node());
        assert_eq!(viewer.install_device_id(dir.path()), None);
        assert_eq!(viewer.device_id(dir.path()), api::device_identity::cli_device_id(dir.path()));
        let device = Role::of(false);
        assert!(device.is_device() && device.runs_enet_node());
        let own = api::device_identity::device_id(dir.path());
        assert_eq!(device.install_device_id(dir.path()), Some(own.clone()));
        assert_eq!(device.device_id(dir.path()), own);
        assert_ne!(own, viewer.device_id(dir.path()), "two ids, two rows");
    }
}
