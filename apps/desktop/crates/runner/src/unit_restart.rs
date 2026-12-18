//! #EDE-327: the daemon's systemd unit, and when the daemon restarts
//! through its user manager so that Exponential Desktop can trust it again.
//!
//! eDE trusts the CLI's signed daemon for the screen only as its unit
//! starts it, and only if it knows the daemon runs the unit the manager
//! shows now. Two cases leave a daemon that eDE asks although nothing is
//! wrong, both healed by one restart through the manager once the daemon
//! is idle (no live session, nothing starting, no sign-in, CI job, update
//! or member space in flight, no other process in its unit):
//!
//! - **the login gap:** the daemon started before the person's login (it
//!   lingers), and the manager loaded its units again after it started;
//!   eDE's watch began only at the login and cannot tell what it ran from.
//!   eDE writes a hint ([`HINT`]) naming this process (also when a watched
//!   file changed or its watch was lost and a load followed: the same
//!   restart heals those). The hint can only
//!   ever make the daemon restart, never spare a question (eDE never reads
//!   it), and the daemon restarts only after checking the manager itself:
//!   it is the unit's main process and the manager loaded its units after
//!   it started;
//! - **the old unit:** a unit the CLI wrote before `UnsetEnvironment=`,
//!   byte for byte, is rewritten with that line ([`refresh_old_unit`]) and
//!   the manager reloaded; the restart picks it up. A unit edited by hand
//!   is left alone (eDE keeps asking, and says why).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The unit's name.
pub const UNIT: &str = "exponential-daemon.service";

/// Where under `$XDG_RUNTIME_DIR` eDE names a daemon it would ask now
/// ("<pid> <ExecMainStart µs> <reason>"; ede-compositor's `unit_watch::HINT`).
pub const HINT: &str = "exponential-desktop/screen-hint";

/// The reasons eDE gives that a restart through the manager heals (the
/// daemon then started after every load and change it knows of).
pub const RESTART_HEALS: &[&str] = &["login_gap", "unit_changed", "watch_lost"];

/// How long a daemon runs before a hint may restart it.
pub const MIN_RAN: Duration = Duration::from_secs(10 * 60);

/// How often the daemon looks.
pub const EVERY: Duration = Duration::from_secs(60);

const HEAD: &str = "[Unit]\nDescription=Exponential remote-start daemon\nAfter=network-online.target\n\n[Service]\nExecStart=";

/// The unit the CLI writes: `exec` = what follows `ExecStart=` (the binary
/// and its arguments), `unset` = with the `UnsetEnvironment=` line.
pub fn unit_file(exec: &str, log: &Path, unset: bool) -> String {
    // ede-protocol is a Linux-only dependency: elsewhere no unit is written
    // with the line (the CLI passes `unset` only on Linux).
    #[cfg(target_os = "linux")]
    let unset = if unset { format!("{}\n", ede_protocol::runs_on::unset_environment_line()) } else { String::new() };
    #[cfg(not(target_os = "linux"))]
    let unset = {
        let _ = unset;
        String::new()
    };
    let log = log.display();
    format!("{HEAD}{exec}\n{unset}Restart=on-failure\nRestartSec=5\nStandardOutput=append:{log}\nStandardError=append:{log}\n\n[Install]\nWantedBy=default.target\n")
}

/// What an older CLI's unit (no `UnsetEnvironment=`) becomes, if `text` is
/// exactly one; else none.
pub fn refreshed(text: &str) -> Option<String> {
    let rest = text.strip_prefix(HEAD)?;
    let (exec, rest) = rest.split_once('\n')?;
    let rest = rest.strip_prefix("Restart=on-failure\nRestartSec=5\nStandardOutput=append:")?;
    let (log, _) = rest.split_once('\n')?;
    if !exec.contains(" daemon --foreground") || log.is_empty() {
        return None;
    }
    let old = unit_file(exec, Path::new(log), false);
    (old == text).then(|| unit_file(exec, Path::new(log), true))
}

/// Rewrites the person's old unit at `path` when it is exactly what an
/// older CLI wrote: whether it did.
pub fn refresh_old_unit(path: &Path) -> std::io::Result<bool> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let Some(new) = refreshed(&text) else { return Ok(false) };
    let tmp = path.with_extension("service.tmp");
    std::fs::write(&tmp, new)?;
    std::fs::rename(&tmp, path)?;
    Ok(true)
}

/// What the manager says about the daemon's unit (µs, monotonic).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Manager {
    pub main_pid: u32,
    pub started: u64,
    pub units_loaded: u64,
    /// The monotonic clock when asked.
    pub now: u64,
}

/// Whether to restart now: wanted (the hint names this process as the
/// manager started it, or its old unit was refreshed), the manager
/// confirms it (its main process, units loaded after it started), and
/// idle. The hint alone never decides.
pub fn restart_due(hint: Option<&str>, refreshed: bool, own_pid: u32, manager: Manager, idle: bool, min_ran: Duration) -> bool {
    let named = hint.is_some_and(|hint| {
        let mut parts = hint.split_whitespace();
        parts.next().and_then(|p| p.parse::<u32>().ok()) == Some(own_pid) && parts.next().and_then(|s| s.parse::<u64>().ok()) == Some(manager.started) && parts.next().is_some_and(|reason| RESTART_HEALS.contains(&reason))
    });
    // A hint restarts a daemon that has run [`MIN_RAN`] at least: something
    // rewriting a watched file again and again costs one restart per
    // [`MIN_RAN`] at most (the refresh of an old unit happens once).
    let ran = manager.now.saturating_sub(manager.started) >= min_ran.as_micros() as u64;
    ((named && ran) || refreshed) && manager.main_pid == own_pid && manager.main_pid != 0 && manager.units_loaded > manager.started && idle
}

/// The daemon's state for this.
pub struct UnitRestart {
    on: bool,
    refreshed: bool,
    last: Option<Instant>,
    runtime_dir: Option<PathBuf>,
    asked: bool,
    every: Duration,
    min_ran: Duration,
}

impl UnitRestart {
    /// At the daemon's start: `on` = a daemon of the person's own (not a
    /// space, not one of several workers) under systemd. Refreshes an old
    /// unit and reloads the manager.
    pub fn start(on: bool) -> UnitRestart {
        let on = on && cfg!(target_os = "linux") && under_unit();
        let mut refreshed = false;
        if on {
            if let Some(path) = dirs::config_dir().map(|d| d.join("systemd/user").join(UNIT)) {
                match refresh_old_unit(&path) {
                    Ok(true) => {
                        log::info!("{}: an older CLI's unit, rewritten with UnsetEnvironment= (Exponential Desktop requires it); the daemon restarts through its user manager once idle", path.display());
                        refreshed = systemctl(&["daemon-reload"]);
                    }
                    Ok(false) => {}
                    Err(e) => log::warn!("{}: the unit could not be refreshed: {e}", path.display()),
                }
            }
        }
        UnitRestart { on, refreshed, last: None, runtime_dir: std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from), asked: false, every: EVERY, min_ran: MIN_RAN }
    }

    /// Every loop pass; `idle` is read only when it is time.
    pub fn tick(&mut self, idle: impl FnOnce() -> bool) {
        if !self.on || self.asked || self.last.is_some_and(|l| l.elapsed() < self.every) {
            return;
        }
        self.last = Some(Instant::now());
        let hint = self.runtime_dir.as_ref().and_then(|d| std::fs::read_to_string(d.join(HINT)).ok());
        if hint.is_none() && !self.refreshed {
            return;
        }
        let Some(manager) = manager() else {
            #[cfg(test)]
            println!("@@ the manager could not be asked");
            return;
        };
        #[cfg(test)]
        println!("@@ tick: hint {:?} refreshed {} manager {manager:?} alone {}", hint.as_deref().map(str::trim), self.refreshed, alone_in_unit());
        // Nothing else in its cgroup either (an Actions runner, a helper):
        // the restart stops the whole unit.
        if !restart_due(hint.as_deref(), self.refreshed, std::process::id(), manager, alone_in_unit() && idle(), self.min_ran) {
            return;
        }
        log::info!("restarting through the user manager (idle; Exponential Desktop trusts a daemon started from the unit it shows)");
        self.asked = systemctl(&["restart", "--no-block", UNIT]);
    }
}

/// The daemon runs as the unit's process (its cgroup ends in the unit).
fn under_unit() -> bool {
    std::fs::read_to_string("/proc/self/cgroup").is_ok_and(|c| c.lines().any(|l| l.trim_end().ends_with(&format!("/{UNIT}"))))
}

/// No process but this one in the unit's cgroup.
fn alone_in_unit() -> bool {
    let Ok(cgroup) = std::fs::read_to_string("/proc/self/cgroup") else { return false };
    let Some(path) = cgroup.lines().find_map(|l| l.strip_prefix("0::")) else { return false };
    std::fs::read_to_string(format!("/sys/fs/cgroup{}/cgroup.procs", path.trim())).is_ok_and(|procs| procs.split_whitespace().all(|p| p.parse::<u32>().ok() == Some(std::process::id())))
}

/// The manager's clock (µs). None off Unix: the restart runs on Linux only
/// ([`UnitRestart::start`]), and without the clock [`manager`] is None, so
/// nothing restarts (the desktop builds this crate for Windows too).
#[cfg(unix)]
fn now_monotonic() -> Option<u64> {
    let mut ts: libc::timespec = unsafe { std::mem::zeroed() };
    // Safety: a valid timespec.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    Some(ts.tv_sec as u64 * 1_000_000 + ts.tv_nsec as u64 / 1_000)
}

#[cfg(not(unix))]
fn now_monotonic() -> Option<u64> {
    None
}

fn systemctl(args: &[&str]) -> bool {
    match terminal::process::background_command("systemctl").arg("--user").args(args).stdin(std::process::Stdio::null()).output() {
        Ok(out) if out.status.success() => true,
        Ok(out) => {
            log::warn!("systemctl --user {}: {} {}", args.join(" "), out.status, String::from_utf8_lossy(&out.stderr).trim());
            #[cfg(test)]
            println!("@@ systemctl --user {}: {} {}", args.join(" "), out.status, String::from_utf8_lossy(&out.stderr).trim());
            false
        }
        Err(e) => {
            log::warn!("systemctl --user {}: {e}", args.join(" "));
            #[cfg(test)]
            println!("@@ systemctl --user {}: {e}", args.join(" "));
            false
        }
    }
}

fn show(args: &[&str]) -> Option<std::collections::HashMap<String, String>> {
    let out = terminal::process::background_command("systemctl").arg("--user").arg("show").args(args).stdin(std::process::Stdio::null()).output().ok()?;
    #[cfg(test)]
    if !out.status.success() {
        println!("@@ systemctl --user show {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect())
}

fn manager() -> Option<Manager> {
    let unit = show(&[UNIT, "-p", "MainPID", "-p", "ExecMainStartTimestampMonotonic"])?;
    let mgr = show(&["-p", "UnitsLoadTimestampMonotonic"])?;
    Some(Manager {
        main_pid: unit.get("MainPID")?.parse().ok()?,
        started: unit.get("ExecMainStartTimestampMonotonic")?.parse().ok()?,
        units_loaded: mgr.get("UnitsLoadTimestampMonotonic")?.parse().ok()?,
        now: now_monotonic()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXEC: &str = "/home/p/.local/bin/exponential daemon --foreground --label 'mint'";

    #[test]
    #[cfg(target_os = "linux")]
    fn only_an_old_unit_byte_for_byte_is_refreshed() {
        let log = Path::new("/home/p/.local/share/exponential/daemon.log");
        let old = unit_file(EXEC, log, false);
        let new = unit_file(EXEC, log, true);
        assert!(new.contains("\nUnsetEnvironment=LD_PRELOAD "));
        assert_eq!(refreshed(&old).as_deref(), Some(new.as_str()));
        assert_eq!(refreshed(&new), None, "already refreshed");
        assert_eq!(refreshed(&old.replace("RestartSec=5", "RestartSec=6")), None, "edited by hand");
        assert_eq!(refreshed(&format!("{old}\n")), None);
        assert_eq!(refreshed(&old.replace("WantedBy=default.target\n", "WantedBy=default.target\nEnvironment=X=1\n")), None);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(UNIT);
        std::fs::write(&path, &old).unwrap();
        assert!(refresh_old_unit(&path).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), new);
        assert!(!refresh_old_unit(&path).unwrap());
        assert!(!refresh_old_unit(&dir.path().join("none")).unwrap());
    }

    /// #EDE-327 (the eDE VM): this test binary as the unit's process (a
    /// wrapper `exponential daemon --foreground` execs it): the refresh at
    /// its start, then a tick every 5 s, idle unless `/tmp/e327/busy`
    /// exists (the daemon's own count of sessions and work stands in).
    #[test]
    #[ignore = "the unit's process in the eDE VM"]
    fn as_the_unit() {
        let mut restart = UnitRestart::start(true);
        restart.every = Duration::from_secs(5);
        restart.min_ran = Duration::from_secs(std::env::var("E327_MIN_RAN").ok().and_then(|v| v.parse().ok()).unwrap_or(600));
        println!("@@ pid {} on {} refreshed {}", std::process::id(), restart.on, restart.refreshed);
        loop {
            let busy = Path::new("/tmp/e327/busy").exists();
            restart.tick(|| !busy);
            if restart.asked {
                println!("@@ pid {} asked its manager for the restart (busy {busy})", std::process::id());
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// #EDE-327 (piece B, E): eDE's `watch_lost` hint restarts the daemon
    /// once; the daemon its manager starts after the last load is not
    /// restarted again by the hint left naming the one before.
    #[test]
    fn a_watch_lost_hint_restarts_once() {
        let min = Duration::from_secs(600);
        let lost = Manager { main_pid: 4242, started: 300, units_loaded: 400, now: 300 + 601_000_000 };
        let hint = "4242 300 watch_lost\n";
        assert!(restart_due(Some(hint), false, 4242, lost, true, min), "the one restart");
        let after = Manager { main_pid: 4243, started: 500, units_loaded: 400, now: 500 + 601_000_000 };
        assert!(!restart_due(Some(hint), false, 4243, after, true, min), "not again");
        assert!(!restart_due(Some("4243 500 watch_lost\n"), false, 4243, after, true, min), "no load since it started");
    }

    #[test]
    fn the_hint_alone_never_restarts() {
        let me = 4242;
        let min = Duration::from_secs(600);
        let gap = Manager { main_pid: me, started: 100, units_loaded: 200, now: 100 + 601_000_000 };
        let hint = format!("{me} 100 login_gap\n");
        assert!(restart_due(Some(&hint), false, me, gap, true, min));
        // Not idle: a live session, something starting.
        assert!(!restart_due(Some(&hint), false, me, gap, false, min));
        // The manager has not loaded its units since it started.
        assert!(!restart_due(Some(&hint), false, me, Manager { units_loaded: 50, ..gap }, true, min));
        // Not the unit's main process.
        assert!(!restart_due(Some(&hint), false, me, Manager { main_pid: 7, ..gap }, true, min));
        // Another process, another start, or no hint at all.
        assert!(!restart_due(Some("7 100 login_gap"), false, me, gap, true, min));
        assert!(!restart_due(Some(&format!("{me} 99 login_gap")), false, me, gap, true, min));
        assert!(!restart_due(Some(&format!("{me} 100 trusted")), false, me, gap, true, min));
        assert!(!restart_due(Some(&format!("{me} 100 old_unit")), false, me, gap, true, min), "a restart does not heal an old unit");
        assert!(restart_due(Some(&format!("{me} 100 unit_changed")), false, me, gap, true, min));
        assert!(restart_due(Some(&format!("{me} 100 watch_lost")), false, me, gap, true, min));
        assert!(!restart_due(None, false, me, gap, true, min));
        // The refreshed old unit, confirmed by the manager.
        assert!(restart_due(None, true, me, gap, true, min));
        assert!(!restart_due(None, true, me, Manager { units_loaded: 50, ..gap }, true, min));
        // A daemon restarted a moment ago is not restarted again by a hint
        // (a file rewritten again and again); the refresh is not held.
        let young = Manager { now: 100 + 599_000_000, ..gap };
        assert!(!restart_due(Some(&format!("{me} 100 unit_changed")), false, me, young, true, min));
        assert!(restart_due(None, true, me, young, true, min));
    }
}
