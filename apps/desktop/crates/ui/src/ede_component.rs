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
//! untouched: none of this is set there.

use std::sync::atomic::{AtomicBool, Ordering};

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

/// #AOS-1: what this install is to the server. The app is the computer's
/// device everywhere but on eDE, where the computer's daemon is the ONE
/// device (`cli-device-id`; the eDE package installs it as the standard
/// `exponential daemon install` service) and the component is a VIEWER
/// install, like the phone apps: its eNet node and its install
/// registration (`installs.register`, its own identity, no device row), and
/// none of the device side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Device,
    Viewer,
}

impl Role {
    /// The role of this process.
    pub fn current() -> Self {
        Self::of(is_component())
    }

    pub fn of(component: bool) -> Self {
        if component { Role::Viewer } else { Role::Device }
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
            Role::Viewer => api::device_identity::cli_device_id(data_dir),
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
