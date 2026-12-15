//! #EXP-1875: is THIS process the user's installed app? Only that one may
//! touch per-USER state outside its data dir: the `exponential://` handler
//! (`.desktop` + `mimeapps.list`), the icon, and the self-update swap.
//!
//! On 2026-11-15 a branch build started as a test instance with its own
//! `EXP_DATA_DIR` re-registered itself as the user's link handler on every
//! start (links then opened the BRANCH binary on the user's REAL data dir),
//! and, having inherited `APPIMAGE` from the session's shell, self-updated the
//! user's AppImage. [`classify`] is the one decision; it is pure.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// `EXP_USER_INSTALL=1`: a developer's explicit "treat this build as my
/// install" (a dev build that must receive `exponential://` links). Never
/// overrides `EXP_DATA_DIR`.
pub const FORCE_ENV: &str = "EXP_USER_INSTALL";

/// Where a non-AppImage build counts as installed (a distro package).
const INSTALLED_PREFIXES: &[&str] = &["/usr/", "/opt/"];

/// What [`classify`] reads, captured once ([`LaunchEnv::current`]).
#[derive(Clone, Debug, Default)]
pub struct LaunchEnv {
    pub data_dir_override: Option<OsString>,
    pub debug_build: bool,
    pub appimage: Option<PathBuf>,
    pub appdir: Option<PathBuf>,
    pub exe: Option<PathBuf>,
    pub force: bool,
}

impl LaunchEnv {
    pub fn current() -> Self {
        let path = |key: &str| std::env::var_os(key).filter(|value| !value.is_empty()).map(PathBuf::from);
        Self {
            data_dir_override: std::env::var_os("EXP_DATA_DIR"),
            debug_build: cfg!(debug_assertions),
            appimage: path("APPIMAGE"),
            appdir: path("APPDIR"),
            exe: std::env::current_exe().ok(),
            force: std::env::var_os(FORCE_ENV).is_some_and(|value| value == "1"),
        }
    }
}

/// The answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    /// The user's AppImage, running from its own mount: handler + self-update.
    AppImage(PathBuf),
    /// An installed (packaged) binary: handler, no self-update.
    Binary(PathBuf),
    /// A test or dev instance: touches nothing user-wide.
    NotTheUsers(NotTheUsers),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotTheUsers {
    /// `EXP_DATA_DIR` names another data dir: a test instance.
    DataDirOverride,
    /// A debug build.
    DebugBuild,
    /// `APPIMAGE` is set but this binary does not run from that AppImage's
    /// mount: it was inherited (a terminal or session started by the AppImage).
    ForeignAppImage,
    /// A bare binary outside the installed paths (a `target/` build, `/tmp`).
    OutsideInstallPaths,
    /// #EXP-2148 (macOS): the running bundle's Info.plist declares no
    /// `CFBundleURLTypes` entry for the scheme (a test or dev bundle).
    SchemeNotDeclared,
}

impl NotTheUsers {
    pub fn reason(self) -> &'static str {
        match self {
            Self::DataDirOverride => "this instance runs on its own data dir (EXP_DATA_DIR), so it is a test instance",
            Self::DebugBuild => "this is a debug build",
            Self::ForeignAppImage => "$APPIMAGE was inherited: this binary isn't running from that AppImage",
            Self::OutsideInstallPaths => "this binary isn't an installed one (not an AppImage, not under /usr or /opt)",
            Self::SchemeNotDeclared => "this bundle's Info.plist declares no exponential URL scheme",
        }
    }
}

/// Does `exe` run from inside the AppImage's mount? `APPDIR` is the mount the
/// AppImage runtime exports; without it, the runtime's `.mount_*` dir.
fn runs_from_appimage(exe: &Path, appdir: Option<&Path>) -> bool {
    match appdir {
        Some(appdir) => exe.starts_with(appdir),
        None => exe.ancestors().any(|dir| dir.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with(".mount_"))),
    }
}

pub fn classify(env: &LaunchEnv) -> Install {
    if env.data_dir_override.as_ref().is_some_and(|dir| !dir.is_empty()) {
        return Install::NotTheUsers(NotTheUsers::DataDirOverride);
    }
    if env.force {
        return match (&env.appimage, &env.exe) {
            (Some(appimage), _) => Install::AppImage(appimage.clone()),
            (None, Some(exe)) => Install::Binary(exe.clone()),
            (None, None) => Install::NotTheUsers(NotTheUsers::OutsideInstallPaths),
        };
    }
    if env.debug_build {
        return Install::NotTheUsers(NotTheUsers::DebugBuild);
    }
    let Some(exe) = &env.exe else { return Install::NotTheUsers(NotTheUsers::OutsideInstallPaths) };
    if let Some(appimage) = &env.appimage {
        return if runs_from_appimage(exe, env.appdir.as_deref()) {
            Install::AppImage(appimage.clone())
        } else {
            Install::NotTheUsers(NotTheUsers::ForeignAppImage)
        };
    }
    let exe_text = exe.to_string_lossy();
    if INSTALLED_PREFIXES.iter().any(|prefix| exe_text.starts_with(prefix)) {
        Install::Binary(exe.clone())
    } else {
        Install::NotTheUsers(NotTheUsers::OutsideInstallPaths)
    }
}

/// #EDE-293: where the system's package unit upgrades this binary: eDE's
/// component (`component`) installed by the `exponential-app` package
/// (`/usr/bin/exponential-app`, [`Install::Binary`]). The unit replaces the
/// file as root; the app only restarts onto it. Anything else (an AppImage,
/// a standalone app, a test instance, a binary under /opt) is `None`.
pub fn package_component(install: &Install, component: bool) -> Option<PathBuf> {
    match install {
        Install::Binary(exe) if component && exe.as_path() == Path::new(PACKAGED_COMPONENT) => Some(exe.clone()),
        _ => None,
    }
}

/// The binary the `exponential-app` package installs.
pub const PACKAGED_COMPONENT: &str = "/usr/bin/exponential-app";

/// #EXP-2148: macOS's [`classify`] for the `exponential://` default handler.
/// `None` = this bundle may assert itself as the handler. A test instance
/// (`EXP_DATA_DIR`) never does, and neither does a bundle whose Info.plist
/// declares no `CFBundleURLSchemes` entry for `scheme` (`declared` = every
/// scheme it declares): pointing LaunchServices at it took the user's links.
pub fn macos_handler_skip(data_dir_override: Option<&OsStr>, declared: &[String], scheme: &str) -> Option<NotTheUsers> {
    if data_dir_override.is_some_and(|dir| !dir.is_empty()) {
        return Some(NotTheUsers::DataDirOverride);
    }
    if !declared.iter().any(|declared| declared.eq_ignore_ascii_case(scheme)) {
        return Some(NotTheUsers::SchemeNotDeclared);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const USERS_APPIMAGE: &str = "/home/u/Software/Exponential-production-x86_64.AppImage";

    fn the_users_appimage() -> LaunchEnv {
        LaunchEnv {
            appimage: Some(USERS_APPIMAGE.into()),
            appdir: Some("/tmp/.mount_ExponeAbC123".into()),
            exe: Some("/tmp/.mount_ExponeAbC123/usr/bin/exp-desktop".into()),
            ..LaunchEnv::default()
        }
    }

    /// #EDE-293: only eDE's component from the package upgrades through the
    /// package unit; the same binary as a standalone app, an AppImage on
    /// eDE and a test instance never do.
    #[test]
    fn the_packaged_component_upgrades_through_the_package() {
        let packaged = LaunchEnv { exe: Some(PACKAGED_COMPONENT.into()), ..LaunchEnv::default() };
        let install = classify(&packaged);
        assert_eq!(install, Install::Binary(PACKAGED_COMPONENT.into()));
        assert_eq!(package_component(&install, true), Some(PACKAGED_COMPONENT.into()));
        assert_eq!(package_component(&install, false), None, "the standalone app from the same package: the banner");
        assert_eq!(package_component(&classify(&the_users_appimage()), true), None, "an AppImage updates itself");
        let opt = classify(&LaunchEnv { exe: Some("/opt/exponential/exponential-app".into()), ..LaunchEnv::default() });
        assert_eq!(package_component(&opt, true), None, "not the package's path");
        let test = classify(&LaunchEnv { data_dir_override: Some("/tmp/x".into()), ..packaged });
        assert_eq!(package_component(&test, true), None, "a test instance");
    }

    #[test]
    fn the_users_appimage_is_the_users_install() {
        assert_eq!(classify(&the_users_appimage()), Install::AppImage(USERS_APPIMAGE.into()));
        // No APPDIR: the runtime's mount dir still says so.
        let env = LaunchEnv { appdir: None, ..the_users_appimage() };
        assert_eq!(classify(&env), Install::AppImage(USERS_APPIMAGE.into()));
        // `EXP_DATA_DIR=` (empty) means "the real dir".
        let env = LaunchEnv { data_dir_override: Some(OsString::new()), ..the_users_appimage() };
        assert_eq!(classify(&env), Install::AppImage(USERS_APPIMAGE.into()));
    }

    /// The 2026-11-15 incident: a branch build with its own data dir.
    #[test]
    fn a_data_dir_override_is_a_test_instance_even_from_an_appimage_and_forced() {
        for force in [false, true] {
            let env = LaunchEnv { data_dir_override: Some("/tmp/ide-mint-1857".into()), force, ..the_users_appimage() };
            assert_eq!(classify(&env), Install::NotTheUsers(NotTheUsers::DataDirOverride));
        }
    }

    /// The other half: `APPIMAGE` inherited from the session's shell.
    #[test]
    fn an_inherited_appimage_is_not_this_binarys() {
        let env = LaunchEnv {
            exe: Some("/home/u/repo/apps/desktop/target/release/exp-desktop".into()),
            ..the_users_appimage()
        };
        assert_eq!(classify(&env), Install::NotTheUsers(NotTheUsers::ForeignAppImage));
        let env = LaunchEnv { appdir: None, ..env };
        assert_eq!(classify(&env), Install::NotTheUsers(NotTheUsers::ForeignAppImage));
    }

    #[test]
    fn debug_builds_and_bare_binaries_are_not_the_users() {
        let env = LaunchEnv { debug_build: true, ..the_users_appimage() };
        assert_eq!(classify(&env), Install::NotTheUsers(NotTheUsers::DebugBuild));
        let bare = LaunchEnv { exe: Some("/home/u/repo/target/release/exp-desktop".into()), ..LaunchEnv::default() };
        assert_eq!(classify(&bare), Install::NotTheUsers(NotTheUsers::OutsideInstallPaths));
        let packaged = LaunchEnv { exe: Some("/usr/bin/exp-desktop".into()), ..LaunchEnv::default() };
        assert_eq!(classify(&packaged), Install::Binary("/usr/bin/exp-desktop".into()));
    }

    #[test]
    fn the_explicit_opt_in_makes_a_dev_build_the_install() {
        let env = LaunchEnv { debug_build: true, force: true, exe: Some("/r/target/debug/exp-desktop".into()), ..LaunchEnv::default() };
        assert_eq!(classify(&env), Install::Binary("/r/target/debug/exp-desktop".into()));
    }

    /// #EXP-2148: a macOS test instance or a bundle without the scheme never
    /// takes the user's `exponential://` links.
    #[test]
    fn macos_registers_only_a_bundle_that_declares_the_scheme_on_the_real_data_dir() {
        let ours = vec!["exponential".to_string()];
        assert_eq!(macos_handler_skip(None, &ours, "exponential"), None);
        // `EXP_DATA_DIR=` (empty) means "the real dir".
        assert_eq!(macos_handler_skip(Some(OsStr::new("")), &ours, "exponential"), None);
        assert_eq!(macos_handler_skip(None, &["Exponential".to_string()], "exponential"), None);
        assert_eq!(
            macos_handler_skip(Some(OsStr::new("/tmp/exp-test")), &ours, "exponential"),
            Some(NotTheUsers::DataDirOverride)
        );
        assert_eq!(macos_handler_skip(None, &[], "exponential"), Some(NotTheUsers::SchemeNotDeclared));
        assert_eq!(
            macos_handler_skip(None, &["exp".to_string(), "other".to_string()], "exponential"),
            Some(NotTheUsers::SchemeNotDeclared)
        );
    }
}
