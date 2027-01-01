//! #EXP-2931: "Run in the background", one switch per computer that has the
//! service (`exponential daemon install`).
//!
//! - **On**: the service starts with the computer and outlives the app.
//! - **Off**: nothing starts at sign-in. The app (or the ARC tray, opened by
//!   the person) starts the service when it opens and stops it when it
//!   closes. It is the same service and the same device either way
//!   ([`crate::computer::service_dir`]).
//!
//! The switch IS the system's own start entry, so there is no second state to
//! disagree with it: the systemd unit's `enable` link, `RunAtLoad` and
//! `KeepAlive` in the launchd agent, Windows' `StartupApproved` value (what
//! Task Manager's Startup page writes).
//!
//! Who is open: each holds [`OPEN_FILE`] locked ([`open`]), so a crash lets
//! go too. A service that is Off and alone for [`GRACE`] ends once none of
//! its sessions has worked for [`QUIET`] ([`watch`]): that covers a crash, a
//! logout and "Keep running until they finish"; the app's own close stops it
//! at once ([`close`]).

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _};
use runner_core::host::{daemon_pid, is_live};

use crate::computer;

/// Held (shared) by every open app of this computer.
const OPEN_FILE: &str = "app-open";
/// The person quit everything while sessions worked: the service of this
/// process id ends after them, wherever the switch is.
const LEAVE_FILE: &str = "leave-when-done";
/// One file per backend: `<pid> <sessions working>`.
const WORKING_DIR: &str = "working";
/// How long the service stays without an app: an app that restarts onto an
/// update is gone for seconds.
const GRACE: Duration = Duration::from_secs(30);
/// How long nothing may work before such a service ends. An update pauses the
/// sessions and starts their worker anew: they come back within a minute, and
/// until then none counts. Where no session ever worked it ends at once.
const QUIET: Duration = Duration::from_secs(180);
const LOOK: Duration = Duration::from_secs(5);
/// Far longer than an app's look at the others takes.
const LOOK_AGAIN: Duration = Duration::from_millis(200);
/// An app that is on its way up itself has this many looks.
const APP_LOOKS: u32 = 2;
/// How often an app looks again where there is nothing to keep running.
const LOOK_IDLE: Duration = Duration::from_secs(60);

const UNIT: &str = "exponential-daemon";
const LABEL: &str = "at.exponential.cli";

// ---------------------------------------------------------------------------
// The switch
// ---------------------------------------------------------------------------

/// The switch; `None` = this computer has no service (or this process works
/// on a data dir of its own, which has none).
pub fn is_on() -> Option<bool> {
    if !computer::service_installed() {
        return None;
    }
    if cfg!(windows) {
        return Some(approved());
    }
    let file = computer::service_file()?;
    if cfg!(target_os = "macos") {
        return Some(plist_on(&std::fs::read_to_string(file).ok()?));
    }
    let on = computer::starts_at_sign_in(&file);
    // Without systemd nobody could start it.
    (on || computer::systemd_runs()).then_some(on)
}

/// Turns the switch. On also starts the service; Off leaves it running (the
/// app that turned it off is open).
pub fn set(on: bool) -> anyhow::Result<()> {
    if !computer::service_installed() {
        bail!("this computer has no Exponential service");
    }
    if cfg!(windows) {
        approve(on)?;
    } else if cfg!(target_os = "macos") {
        let file = computer::service_file().context("resolve home")?;
        let text = std::fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
        let next = plist_with(&text, on).with_context(|| format!("{} is damaged: run `exponential daemon install`", file.display()))?;
        let part = file.with_extension("part");
        std::fs::write(&part, next).and_then(|()| std::fs::rename(&part, &file)).with_context(|| format!("write {}", file.display()))?;
        if on && daemon_pid(&api::default_data_dir()).is_none() {
            // launchd reads the file when it loads it.
            launchctl(&["unload"], &file);
        }
    } else {
        systemctl(&[if on { "enable" } else { "disable" }, UNIT])?;
        if on {
            // Up before the first login and after the last logout, where
            // this user may (`daemon install` says how otherwise).
            let _ = quiet("loginctl").args(["--no-ask-password", "enable-linger"]).status();
        }
    }
    log::info!("run in the background: {}", if on { "on" } else { "off" });
    crate::app_start::follow(on);
    if on {
        start()?;
    }
    Ok(())
}

/// Pairing an ARC turns the switch on.
pub fn turn_on_if_off() {
    if is_on() == Some(false) {
        if let Err(err) = set(true) {
            log::warn!("run in the background: {err:#}");
        }
    }
}

/// Starts the installed service unless it runs.
pub fn start() -> anyhow::Result<()> {
    if crate::inside_app::stays_out() {
        return Ok(());
    }
    if cfg!(windows) {
        if daemon_pid(&api::default_data_dir()).is_some() {
            return Ok(());
        }
        return start_launcher();
    }
    if cfg!(target_os = "macos") {
        let file = computer::service_file().context("resolve home")?;
        // Fails when it is loaded already: then the kick alone starts it.
        launchctl(&["load"], &file);
        let target = format!("{}/{LABEL}", launchd_domain());
        let status = quiet("launchctl").args(["kickstart", &target]).status().context("run launchctl")?;
        if !status.success() {
            bail!("launchctl kickstart {target} exited with {status}");
        }
        return Ok(());
    }
    systemctl(&["start", UNIT])
}

/// Asks the system to stop the service and returns at once: its sessions
/// push their work and wait for the next start.
fn stop() -> anyhow::Result<()> {
    if crate::inside_app::stays_out() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        runner_service::win::stop_service();
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        let mut command = if cfg!(target_os = "macos") {
            let file = computer::service_file().context("resolve home")?;
            // Unloaded, not signalled: an agent loaded while the switch was
            // on is kept alive by launchd.
            let mut command = quiet("launchctl");
            command.arg("unload").arg(file);
            command
        } else {
            let mut command = quiet("systemctl");
            command.args(["--user", "stop", "--no-block", UNIT]);
            command
        };
        command.spawn().context("stop the service")?;
        Ok(())
    }
}

fn quiet(tool: &str) -> std::process::Command {
    let mut command = terminal::process::background_command(terminal::process::system_tool(tool));
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command
}

fn systemctl(args: &[&str]) -> anyhow::Result<()> {
    let status = quiet("systemctl").arg("--user").args(args).status().context("run systemctl")?;
    if !status.success() {
        bail!("systemctl --user {} exited with {status}", args.join(" "));
    }
    Ok(())
}

fn launchctl(args: &[&str], file: &Path) {
    let _ = quiet("launchctl").args(args).arg(file).status();
}

/// The launchd domain of the signed-in user.
pub fn launchd_domain() -> String {
    #[cfg(unix)]
    return format!("gui/{}", unsafe { libc::getuid() });
    #[cfg(not(unix))]
    String::new()
}

/// `<key>name</key>` and the boolean after it: its value and where it is.
fn plist_bool(text: &str, name: &str) -> Option<(bool, std::ops::Range<usize>)> {
    let key = format!("<key>{name}</key>");
    let after = text.find(&key)? + key.len();
    let at = after + text[after..].find('<')?;
    [("<true/>", true), ("<false/>", false)]
        .into_iter()
        .find(|(tag, _)| text[at..].starts_with(tag))
        .map(|(tag, value)| (value, at..at + tag.len()))
}

fn plist_on(text: &str) -> bool {
    plist_bool(text, "RunAtLoad").is_none_or(|(on, _)| on)
}

/// The launchd agent with the switch at `on`. `KeepAlive` implies a start at
/// sign-in, so both follow it.
pub fn plist_with(text: &str, on: bool) -> Option<String> {
    let mut text = text.to_string();
    for key in ["RunAtLoad", "KeepAlive"] {
        let (_, at) = plist_bool(&text, key)?;
        text.replace_range(at, if on { "<true/>" } else { "<false/>" });
    }
    Some(text)
}

#[cfg(windows)]
const APPROVED_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// Windows starts an entry unless its `StartupApproved` value says no (an
/// odd first byte).
#[cfg(windows)]
fn approved() -> bool {
    let output = quiet_reg(&["query", APPROVED_KEY, "/v", computer::RUN_VALUE]);
    let Some(output) = output.filter(|output| output.status.success()) else { return true };
    approved_in(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(not(windows))]
fn approved() -> bool {
    true
}

#[cfg(any(windows, test))]
fn approved_in(said: &str) -> bool {
    let bytes = said.lines().find_map(|line| Some(line.split_once("REG_BINARY")?.1.trim()));
    bytes.and_then(|bytes| u8::from_str_radix(bytes.get(..2)?, 16).ok()).is_none_or(|first| first % 2 == 0)
}

#[cfg(windows)]
fn quiet_reg(args: &[&str]) -> Option<std::process::Output> {
    terminal::process::background_command(terminal::process::system_tool("reg")).args(args).output().ok()
}

/// Lets Windows start the entry at sign-in, or not.
#[cfg(windows)]
pub fn approve(on: bool) -> anyhow::Result<()> {
    let bytes = if on { "020000000000000000000000" } else { "030000000000000000000000" };
    let output = quiet_reg(&["add", APPROVED_KEY, "/v", computer::RUN_VALUE, "/t", "REG_BINARY", "/d", bytes, "/f"]).context("run reg")?;
    if !output.status.success() {
        bail!("start at sign-in: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn approve(_: bool) -> anyhow::Result<()> {
    Ok(())
}

#[cfg(windows)]
fn start_launcher() -> anyhow::Result<()> {
    // It starts the daemon itself, which an update ends for a moment. A second
    // one would wait for its place and undo the next stop.
    if runner_service::win::launcher_runs() {
        return Ok(());
    }
    let (launcher, log, args) = computer::run_command().context("the start entry is damaged: run `exponential daemon install`")?;
    runner_service::win::start_service(&launcher, &log, &args).with_context(|| format!("start {}", launcher.display()))
}

#[cfg(not(windows))]
fn start_launcher() -> anyhow::Result<()> {
    Ok(())
}

// ---------------------------------------------------------------------------
// The open apps
// ---------------------------------------------------------------------------

/// This process's hold on [`OPEN_FILE`].
static HELD: Mutex<Option<File>> = Mutex::new(None);

fn held() -> std::sync::MutexGuard<'static, Option<File>> {
    HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn hold(data_dir: &Path) -> std::io::Result<File> {
    std::fs::create_dir_all(data_dir)?;
    let file = File::options().create(true).truncate(false).write(true).open(data_dir.join(OPEN_FILE))?;
    file.lock_shared()?;
    Ok(file)
}

/// How long after opening an app also starts a service whose switch is on:
/// the tray's Quit stopped it, and it may still be ending. Later, one that a
/// person stopped by hand stays stopped.
const OPENING: Duration = Duration::from_secs(60);

/// This process is an open app from here on: it starts the service, and with
/// the switch off again should it end meanwhile. Once per process; nothing on
/// a data dir of its own.
pub fn open(data_dir: &Path) {
    if crate::inside_app::stays_out() || held().is_some() {
        return;
    }
    match hold(data_dir) {
        Ok(file) => *held() = Some(file),
        Err(err) => return log::warn!("this computer's service won't see the app: {err}"),
    }
    let _ = std::fs::remove_file(data_dir.join(LEAVE_FILE));
    if crate::inside_app::version().is_some() {
        crate::app_start::follow(is_on() == Some(true));
    }
    let data_dir = data_dir.to_path_buf();
    let kept = std::thread::Builder::new().name("keep-service".into()).spawn(move || {
        let opened = Instant::now();
        while held().is_some() {
            let mut wait = LOOK;
            if daemon_pid(&data_dir).is_none() {
                if is_on().is_some_and(|on| !on || opened.elapsed() < OPENING) {
                    if let Err(err) = start() {
                        log::warn!("start this computer's service: {err:#}");
                        wait = LOOK_IDLE;
                    }
                } else {
                    wait = LOOK_IDLE;
                }
            }
            let until = Instant::now() + wait;
            while Instant::now() < until && held().is_some() {
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    });
    if let Err(err) = kept {
        log::warn!("keep this computer's service running: {err}");
    }
}

/// Whether this process counts as an open app.
pub fn is_open() -> bool {
    held().is_some()
}

/// Whether any app is open on `data_dir`'s computer.
pub fn any_open(data_dir: &Path) -> bool {
    let Ok(file) = File::options().write(true).open(data_dir.join(OPEN_FILE)) else { return false };
    matches!(file.try_lock(), Err(TryLockError::WouldBlock))
}

/// Whether an app other than this one is open. It lets go of this app's hold
/// for a moment; one that leaves asks [`nobody_open`], which allows for that.
fn others_open(held: &mut Option<File>, data_dir: &Path) -> bool {
    let mine = held.take().is_some();
    let others = any_open(data_dir);
    if mine {
        *held = hold(data_dir)
            .or_else(|_| hold(data_dir))
            .inspect_err(|err| log::warn!("this computer's service no longer sees the app: {err}"))
            .ok();
    }
    others
}

/// Whether no app is open, asked twice: another one may just be looking
/// ([`others_open`]).
fn nobody_open(data_dir: &Path) -> bool {
    !any_open(data_dir) && {
        std::thread::sleep(LOOK_AGAIN);
        !any_open(data_dir)
    }
}

/// What closing this app would end: `Some(sessions that work)` when the
/// switch is off and no other app is open, else `None`.
pub fn ends_with_app(data_dir: &Path) -> Option<usize> {
    if is_on() != Some(false) {
        return None;
    }
    let mut held = held();
    if held.is_some() && others_open(&mut held, data_dir) {
        return None;
    }
    Some(working(data_dir))
}

/// How long an answer of [`stops_with_quit`] counts: a menu asks often, and
/// each look lets go of this app's hold for a moment.
const ANSWERED: Duration = Duration::from_secs(10);

/// Whether this app's Quit also stops the service, for what its row says.
pub fn stops_with_quit(data_dir: &Path) -> bool {
    static LAST: Mutex<Option<(Instant, PathBuf, bool)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((at, dir, stops)) = &*last {
        if at.elapsed() < ANSWERED && dir == data_dir {
            return *stops;
        }
    }
    let stops = daemon_pid(data_dir).is_some() && ends_with_quit(data_dir).is_some();
    *last = Some((Instant::now(), data_dir.to_path_buf(), stops));
    stops
}

/// This app closes. `stop` = the service stops now (unless another app is
/// open); otherwise it ends by itself once nothing works ([`watch`]).
pub fn close(data_dir: &Path, stop_now: bool) {
    if held().take().is_none() || !stop_now || is_on() != Some(false) || !nobody_open(data_dir) {
        return;
    }
    if let Err(err) = stop() {
        log::warn!("stop this computer's service: {err:#}");
    }
}

/// What quitting everything would end: the sessions that work in a service
/// no other app keeps. `None` = there is no service to stop.
pub fn ends_with_quit(data_dir: &Path) -> Option<usize> {
    is_on()?;
    let mut held = held();
    let others = others_open(&mut held, data_dir);
    (!others).then(|| working(data_dir))
}

/// The person quits everything (the tray's Quit): the service goes too, also
/// with the switch on, until the computer starts again or an app opens.
/// `stop_now`, else once nothing works any more.
pub fn quit(data_dir: &Path, stop_now: bool) {
    held().take();
    if is_on().is_none() || !nobody_open(data_dir) {
        return;
    }
    if stop_now {
        if let Err(err) = stop() {
            log::warn!("stop this computer's service: {err:#}");
        }
    } else if let Some(pid) = daemon_pid(data_dir) {
        if let Err(err) = std::fs::write(data_dir.join(LEAVE_FILE), pid.to_string()) {
            log::warn!("the service won't end after its sessions: {err}");
        }
    }
}

// ---------------------------------------------------------------------------
// The service's side
// ---------------------------------------------------------------------------

/// How many sessions of one backend work now, for [`working`].
pub struct Working {
    path: PathBuf,
    told: usize,
}

impl Working {
    pub fn new(machine_dir: &Path, backend: &str) -> Self {
        let path = machine_dir.join(WORKING_DIR).join(backend);
        let _ = std::fs::remove_file(&path);
        Self { path, told: 0 }
    }

    pub fn set(&mut self, sessions: usize) {
        if self.told == sessions {
            return;
        }
        let written = if sessions == 0 {
            std::fs::remove_file(&self.path)
        } else {
            let dir = self.path.parent().unwrap_or(&self.path);
            std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&self.path, format!("{} {sessions}", std::process::id())))
        };
        match written {
            Ok(()) => self.told = sessions,
            Err(err) => log::warn!("{}: {err}", self.path.display()),
        }
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        self.set(0);
    }
}

/// The sessions that work in this computer's service now.
pub fn working(machine_dir: &Path) -> usize {
    working_by(machine_dir, is_live)
}

/// [`working`]; `None` = no session ever worked on this computer.
fn worked(machine_dir: &Path) -> Option<usize> {
    machine_dir.join(WORKING_DIR).exists().then(|| working(machine_dir))
}

/// Whether the backend `id` works now.
pub fn works(machine_dir: &Path, id: &str) -> bool {
    told(&machine_dir.join(WORKING_DIR).join(id), is_live).is_some()
}

/// What a backend wrote; one a killed worker left behind counts nothing.
fn told(file: &Path, live: impl Fn(u32) -> bool) -> Option<usize> {
    let text = std::fs::read_to_string(file).ok()?;
    let (pid, sessions) = text.trim().split_once(' ')?;
    live(pid.parse().ok()?).then(|| sessions.parse().ok())?
}

fn working_by(machine_dir: &Path, live: impl Fn(u32) -> bool) -> usize {
    let files = std::fs::read_dir(machine_dir.join(WORKING_DIR)).into_iter().flatten().flatten();
    files.filter_map(|file| told(&file.path(), &live)).sum()
}

/// When a service without its app ends.
#[derive(Default)]
struct Alone {
    since: Option<Instant>,
    /// Nothing has worked since.
    quiet: Option<Instant>,
    /// The switch was on when it was asked: not again before an app opened
    /// (only an open app turns it).
    stays: bool,
}

impl Alone {
    fn ends(&mut self, now: Instant, open: bool, off: impl FnOnce() -> bool, working: impl FnOnce() -> Option<usize>) -> bool {
        if open {
            *self = Self::default();
            return false;
        }
        let since = *self.since.get_or_insert(now);
        if self.stays || now.duration_since(since) < GRACE {
            return false;
        }
        if !off() {
            self.stays = true;
            return false;
        }
        match working() {
            None => true,
            Some(0) => now.duration_since(*self.quiet.get_or_insert(now)) >= QUIET,
            Some(_) => {
                self.quiet = None;
                false
            }
        }
    }
}

/// The service's watch over its app (see the module). A computer whose
/// service no app ever opened with is left alone: a server's unit that a
/// person starts by hand.
pub fn watch(machine_dir: &Path) {
    if crate::inside_app::stays_out() {
        return;
    }
    let machine_dir = machine_dir.to_path_buf();
    let watching = std::thread::Builder::new().name("watch-app".into()).spawn(move || {
        let mut alone = Alone::default();
        let leaves = || std::fs::read_to_string(machine_dir.join(LEAVE_FILE)).is_ok_and(|pid| pid == std::process::id().to_string());
        // The app comes with the service (see [`crate::app_start`]).
        let mut looks = 0;
        while !crate::daemon::shutdown_requested() {
            std::thread::sleep(LOOK);
            let open = !machine_dir.join(OPEN_FILE).exists() || any_open(&machine_dir);
            looks += 1;
            if looks == APP_LOOKS && !any_open(&machine_dir) && is_on() == Some(true) {
                crate::app_start::start(&machine_dir);
            }
            if alone.ends(Instant::now(), open, || leaves() || is_on() == Some(false), || worked(&machine_dir)) {
                log::info!("the app is closed and nothing works: the service ends");
                let _ = std::fs::remove_file(machine_dir.join(LEAVE_FILE));
                if let Err(err) = stop() {
                    log::warn!("stop: {err:#}");
                }
                alone = Alone::default();
            }
        }
    });
    if let Err(err) = watching {
        log::warn!("watch the app: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("exp-background-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_look_at_the_others_keeps_this_apps_hold() {
        let dir = dir("others");
        let mut mine = Some(hold(&dir).unwrap());
        // A child another test thread starts can hold a copy for a moment.
        let until = Instant::now() + Duration::from_secs(2);
        while others_open(&mut mine, &dir) {
            assert!(Instant::now() < until, "only this one is open");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(mine.is_some() && any_open(&dir), "it is still open");
        assert!(!nobody_open(&dir));
        let other = hold(&dir).unwrap();
        assert!(others_open(&mut mine, &dir));
        drop((mine, other));
        assert!(all_let_go(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Whether every app let go, looking again for up to 2 s: a child another
    /// test thread is starting holds a copy of the lock file, and the lock
    /// with it, until its exec (#EXP-2944). A leaked lock stays held.
    fn all_let_go(dir: &Path) -> bool {
        let until = Instant::now() + Duration::from_secs(2);
        while any_open(dir) {
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    #[test]
    fn the_launchd_agent_carries_the_switch() {
        let on = "<dict>\n  <key>RunAtLoad</key><true/>\n  <key>KeepAlive</key><true/>\n  <key>StandardOutPath</key><string>/l</string>\n</dict>";
        assert!(plist_on(on));
        let off = plist_with(on, false).unwrap();
        assert!(!plist_on(&off));
        assert!(!off.contains("<true/>"), "KeepAlive alone would start it at sign-in: {off}");
        assert_eq!(plist_with(&off, true).unwrap(), on);
        assert_eq!(plist_with("<dict></dict>", false), None);
    }

    #[test]
    fn windows_start_entry_reads_task_managers_answer() {
        let said = |bytes: &str| format!("\r\nHKEY_CURRENT_USER\\...\\Run\r\n    ExponentialService    REG_BINARY    {bytes}\r\n\r\n");
        assert!(approved_in(&said("020000000000000000000000")));
        assert!(approved_in(&said("060000000000000000000000")));
        assert!(!approved_in(&said("030000000000000000000000")));
        assert!(!approved_in(&said("0300000012AB34CD56EF0102")));
        assert!(approved_in(""), "never touched");
    }

    #[test]
    fn an_open_app_is_seen_until_it_lets_go() {
        let dir = dir("open");
        assert!(!any_open(&dir), "no app was ever here");
        let app = hold(&dir).unwrap();
        let tray = hold(&dir).unwrap();
        assert!(any_open(&dir));
        drop(app);
        assert!(any_open(&dir), "the other one is still open");
        drop(tray);
        assert!(all_let_go(&dir), "nobody holds it any more");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_working_sessions_of_every_backend_count() {
        let dir = dir("working");
        assert_eq!(working_by(&dir, |_| true), 0);
        assert_eq!(worked(&dir), None);
        let (mut me, mut local) = (Working::new(&dir, "me"), Working::new(&dir, "local"));
        me.set(2);
        local.set(1);
        assert_eq!(working_by(&dir, |pid| pid == std::process::id()), 3);
        assert_eq!(working_by(&dir, |_| false), 0, "their workers were killed");
        me.set(0);
        drop(local);
        assert_eq!(worked(&dir), Some(0), "an update may have paused them");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_service_alone_ends_once_nothing_works() {
        let t0 = Instant::now();
        let at = |secs| t0 + Duration::from_secs(secs);
        let (off, idle) = (|| true, || Some(0));
        let mut alone = Alone::default();
        assert!(!alone.ends(at(0), true, off, idle), "the app is open");
        assert!(!alone.ends(at(5), false, off, idle));
        assert!(!alone.ends(at(20), true, off, idle), "it restarted onto an update");
        assert!(!alone.ends(at(40), false, off, idle), "the grace starts over");
        assert!(!alone.ends(at(75), false, off, || Some(2)), "two sessions work: they finish first");
        assert!(!alone.ends(at(300), false, off, idle), "an update may have paused them");
        assert!(!alone.ends(at(330), false, off, || Some(2)), "they are back");
        assert!(!alone.ends(at(600), false, off, idle));
        assert!(!alone.ends(at(775), false, off, idle));
        assert!(alone.ends(at(780), false, off, idle), "they finished");

        let mut alone = Alone::default();
        assert!(!alone.ends(at(0), false, off, || None));
        assert!(alone.ends(at(30), false, off, || None), "nothing ever worked here: nothing is paused");

        let mut alone = Alone::default();
        assert!(!alone.ends(at(0), false, || false, idle));
        assert!(!alone.ends(at(40), false, || false, idle), "the switch is on: it outlives the app");
        assert!(!alone.ends(at(50), false, || unreachable!("asked once"), idle));
    }
}
