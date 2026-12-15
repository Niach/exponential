//! #EDE-293: eDE's component from the `exponential-app` package updates
//! like the AppImage does, with the package manager doing the swap.
//!
//! - **Pull.** The package's system unit `exponential-app-upgrade.service`
//!   (root, no arguments) upgrades `exponential-app` alone from the
//!   Exponential repository: hourly by its timer, and at once when this app
//!   sees a newer advertised release. The package's polkit rule lets the
//!   active local session start that one unit and nothing else.
//! - **Restart.** The app watches its own binary. Once the file was replaced
//!   (another inode), is executable, has settled (the same inode on two
//!   looks) and its package's version file names a newer version, the update
//!   is ready ([`crate::update`]'s restart watch): new turns wait, CI drains,
//!   and at a quiet moment the app quits; the compositor starts the new
//!   `/usr/bin/exponential-app`.
//! - **No loop.** Before quitting the app writes the version it expects
//!   back ([`MARKER`]). A start on another version keeps the marker, logs
//!   it, and never restarts onto that version again.
//!
//! The rest of the desktop (`exponential-desktop`: compositor, shell,
//! services) never upgrades mid-session: its package keeps today's path.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{App, Entity};

use crate::update::{is_newer, UpdateState};

/// The unit the package ships.
pub(crate) const UNIT: &str = "exponential-app-upgrade.service";
const UNIT_FILE: &str = "/usr/lib/systemd/system/exponential-app-upgrade.service";
/// The package's own version (pack-*.sh), beside the binary it describes.
pub(crate) const VERSION_FILE: &str = "/usr/share/exponential-app/version";
/// In the data dir: the version a package restart expects to come back on.
pub(crate) const MARKER: &str = "package-update-restart";

/// How often the binary is looked at.
const LOOK: Duration = Duration::from_secs(30);
/// How often the advert is asked (the unit's timer runs hourly besides).
const ADVERT_EVERY: Duration = Duration::from_secs(60 * 60);

/// The binary's identity on disk: a package upgrade renames a new file over
/// it, so its inode changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileStamp {
    pub dev: u64,
    pub ino: u64,
}

/// One look at the installed binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    /// `None`: no file there (mid-upgrade or removed).
    pub stamp: Option<FileStamp>,
    pub executable: bool,
    /// The package's version file.
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// The binary this process runs.
    Same,
    /// Replaced, but not ready to start yet (mid-upgrade).
    Wait(&'static str),
    /// A newer version is installed and ready: restart onto it.
    Restart { to: String },
    /// Replaced by something this process must not restart onto.
    Refused(String),
}

/// What to do about the binary (`started` = its stamp when this process
/// started, `previous` = the last look's, `failed_to` = a version a restart
/// already came back from).
pub(crate) fn decide(running: &str, started: FileStamp, previous: Option<&Seen>, seen: &Seen, failed_to: Option<&str>) -> Decision {
    let Some(stamp) = seen.stamp else { return Decision::Wait("the binary is not there") };
    if stamp == started {
        return Decision::Same;
    }
    if !seen.executable {
        return Decision::Wait("the new binary is not executable");
    }
    if previous.and_then(|p| p.stamp) != Some(stamp) {
        return Decision::Wait("the new binary has not settled");
    }
    let Some(version) = seen.version.as_deref().map(str::trim).filter(|v| !v.is_empty()) else {
        return Decision::Wait("the package names no version");
    };
    if !is_newer(version, running) {
        if is_newer(running, version) {
            return Decision::Refused(format!("the installed {version} is older than this {running}"));
        }
        // The binary was renamed in before the version file (dpkg unpacks
        // file by file), or the same version was installed again.
        return Decision::Wait("the package still names this version");
    }
    if failed_to == Some(version) {
        return Decision::Refused(format!("a restart onto {version} already came back on {running}"));
    }
    Decision::Restart { to: version.to_string() }
}

/// What a start finds of the last package restart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StartCheck {
    /// No package restart pending.
    Fresh,
    /// The restart arrived on the version it expected.
    Arrived(String),
    /// It came back on another version: never onto `expected` again.
    CameBack { expected: String },
}

pub(crate) fn start_check(marker: Option<&str>, running: &str) -> StartCheck {
    match marker.map(str::trim).filter(|m| !m.is_empty()) {
        None => StartCheck::Fresh,
        Some(expected) if expected == running => StartCheck::Arrived(expected.to_string()),
        Some(expected) => StartCheck::CameBack { expected: expected.to_string() },
    }
}

fn look(exe: &Path) -> Seen {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let meta = std::fs::metadata(exe).ok();
    Seen {
        stamp: meta.as_ref().map(|m| FileStamp { dev: m.dev(), ino: m.ino() }),
        executable: meta.as_ref().is_some_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0),
        version: std::fs::read_to_string(VERSION_FILE).ok(),
    }
}

fn marker_path() -> PathBuf {
    api::default_data_dir().join(MARKER)
}

/// Asks the package unit to upgrade now (no password: the package's polkit
/// rule allows this one unit; anything else is refused, never prompted).
fn ask_unit(version: &str) {
    if !Path::new(UNIT_FILE).exists() {
        log::info!("[package-update] {version} is out; no {UNIT} on this machine");
        return;
    }
    let out = std::process::Command::new("systemctl")
        .args(["start", "--no-block", "--no-ask-password", UNIT])
        .stdin(std::process::Stdio::null())
        .output();
    match out {
        Ok(out) if out.status.success() => log::info!("[package-update] {version} is out: {UNIT} started"),
        Ok(out) => log::warn!("[package-update] {version} is out: starting {UNIT} failed: {}", String::from_utf8_lossy(&out.stderr).trim()),
        Err(err) => log::warn!("[package-update] {version} is out: systemctl: {err}"),
    }
}

/// Starts the watch (eDE's component from the package, `exe`); the restart
/// itself is [`crate::update`]'s (`model` turns ready).
pub(crate) fn install(exe: PathBuf, model: Entity<UpdateState>, cx: &mut App) {
    let running = crate::update::running_version().to_string();
    let Some(started) = look(&exe).stamp else {
        log::warn!("[package-update] {} is not readable: no package updates", exe.display());
        return;
    };
    let marker = std::fs::read_to_string(marker_path()).ok();
    let failed_to = match start_check(marker.as_deref(), &running) {
        StartCheck::Fresh => None,
        StartCheck::Arrived(version) => {
            log::info!("[package-update] restarted onto {version}");
            let _ = std::fs::remove_file(marker_path());
            None
        }
        StartCheck::CameBack { expected } => {
            log::error!("[package-update] a restart onto {expected} came back on {running}: no restart onto {expected} again");
            Some(expected)
        }
    };
    log::info!("[package-update] watching {} ({running})", exe.display());

    // The advert: a newer release asks the unit at once.
    let advert_running = running.clone();
    let spawned = std::thread::Builder::new().name("package-update-advert".into()).spawn(move || {
        let mut asked: Option<String> = None;
        loop {
            match updater::feed::advertised_latest("desktop") {
                Ok(Some(latest)) if is_newer(&latest, &advert_running) && asked.as_deref() != Some(latest.as_str()) => {
                    ask_unit(&latest);
                    asked = Some(latest);
                }
                Ok(_) => {}
                Err(err) => log::info!("[package-update] advert: {err:#}"),
            }
            std::thread::sleep(ADVERT_EVERY);
        }
    });
    if let Err(err) = spawned {
        log::warn!("[package-update] the advert thread: {err}");
    }

    cx.spawn(async move |cx| {
        let mut previous: Option<Seen> = None;
        let mut said: Option<Decision> = None;
        loop {
            cx.background_executor().timer(LOOK).await;
            let exe = exe.clone();
            let seen = cx.background_executor().spawn(async move { look(&exe) }).await;
            let decision = decide(&running, started, previous.as_ref(), &seen, failed_to.as_deref());
            previous = Some(seen);
            if said.as_ref() != Some(&decision) {
                match &decision {
                    Decision::Same => {}
                    Decision::Wait(why) => log::info!("[package-update] replaced, waiting: {why}"),
                    Decision::Refused(why) => log::error!("[package-update] not restarting: {why}"),
                    Decision::Restart { to } => log::info!("[package-update] {to} is installed: restarting at a quiet moment"),
                }
                said = Some(decision.clone());
            }
            if let Decision::Restart { to } = decision {
                if let Err(err) = std::fs::write(marker_path(), &to) {
                    log::warn!("[package-update] the restart marker: {err}");
                }
                cx.update(|cx| model.update(cx, |state, cx| state.package_ready(cx)));
                return;
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: FileStamp = FileStamp { dev: 1, ino: 10 };
    const NEW: FileStamp = FileStamp { dev: 1, ino: 11 };

    fn seen(stamp: Option<FileStamp>, executable: bool, version: Option<&str>) -> Seen {
        Seen { stamp, executable, version: version.map(String::from) }
    }

    #[test]
    fn the_same_inode_is_the_running_binary() {
        let now = seen(Some(OLD), true, Some("0.14.209"));
        assert_eq!(decide("0.14.208", OLD, Some(&now), &now, None), Decision::Same, "a version file alone restarts nothing");
    }

    #[test]
    fn a_settled_newer_executable_restarts() {
        let now = seen(Some(NEW), true, Some("0.14.209\n"));
        assert_eq!(decide("0.14.208", OLD, Some(&now), &now, None), Decision::Restart { to: "0.14.209".into() });
    }

    #[test]
    fn mid_upgrade_waits() {
        let now = seen(Some(NEW), true, Some("0.14.209"));
        assert!(matches!(decide("0.14.208", OLD, None, &now, None), Decision::Wait(_)), "first sight of the new inode");
        let before = seen(Some(OLD), true, Some("0.14.208"));
        assert!(matches!(decide("0.14.208", OLD, Some(&before), &now, None), Decision::Wait(_)), "not settled");
        let gone = seen(None, false, Some("0.14.209"));
        assert!(matches!(decide("0.14.208", OLD, Some(&gone), &gone, None), Decision::Wait(_)), "no file");
        let not_exec = seen(Some(NEW), false, Some("0.14.209"));
        assert!(matches!(decide("0.14.208", OLD, Some(&not_exec), &not_exec, None), Decision::Wait(_)), "not executable");
        let old_version = seen(Some(NEW), true, Some("0.14.208"));
        assert!(matches!(decide("0.14.208", OLD, Some(&old_version), &old_version, None), Decision::Wait(_)), "the version file is not in yet");
        let no_version = seen(Some(NEW), true, None);
        assert!(matches!(decide("0.14.208", OLD, Some(&no_version), &no_version, None), Decision::Wait(_)));
    }

    #[test]
    fn a_downgrade_or_a_failed_version_is_refused() {
        let older = seen(Some(NEW), true, Some("0.14.207"));
        assert!(matches!(decide("0.14.208", OLD, Some(&older), &older, None), Decision::Refused(_)));
        let newer = seen(Some(NEW), true, Some("0.14.209"));
        assert!(matches!(decide("0.14.208", OLD, Some(&newer), &newer, Some("0.14.209")), Decision::Refused(_)), "it came back once");
        let later = seen(Some(NEW), true, Some("0.14.210"));
        assert_eq!(decide("0.14.208", OLD, Some(&later), &later, Some("0.14.209")), Decision::Restart { to: "0.14.210".into() }, "a later version is another try");
    }

    #[test]
    fn a_start_checks_the_marker() {
        assert_eq!(start_check(None, "0.14.209"), StartCheck::Fresh);
        assert_eq!(start_check(Some(""), "0.14.209"), StartCheck::Fresh);
        assert_eq!(start_check(Some("0.14.209\n"), "0.14.209"), StartCheck::Arrived("0.14.209".into()));
        assert_eq!(start_check(Some("0.14.209"), "0.14.208"), StartCheck::CameBack { expected: "0.14.209".into() });
    }
}
