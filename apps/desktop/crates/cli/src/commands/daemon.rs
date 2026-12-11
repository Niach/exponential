//! `exponential daemon` — register this machine as a persistent per-user
//! device and run the sessions queued for it: the headless twin of the
//! desktop's session host. One control channel to the relay (presence,
//! check-in nudges and transcript serving — dialed only while at least one
//! agent CLI is installed, EXP-367), `devices.register` + periodic heartbeat
//! for the durable registry row, and (EXP-1292) the session pickup: the
//! database is the bus — the daemon's own `sessions` / `messages` shapes
//! carry every start and message, and the same `coding::pickup` path
//! `code`/`run` use claims and runs them. `daemon install|uninstall|status`
//! manage a systemd user unit (Linux) / launchd agent (macOS).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _};
use domain::rows::{MessageRow, SessionRow};
use coding::LaunchOptions;
use steer::{ControlApi, DeviceIdentity, TrpcControlApi};

use super::{reject_unknown_flags, take_flag, take_value, CommandResult};
use crate::context::{self, Ctx};
use crate::launch;
use crate::registry;
use crate::session_host::RunningSession;

/// EXP-481: 30s (down from 60) — online-ness now derives from
/// `last_seen_at` freshness against the contract's 90s window, so one
/// missed beat must not flap the badge.
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
/// EXP-681 (EXP-1292: ported from the deleted kill poll): how long a 426
/// gate must hold before the daemon suspends its live sessions itself — the
/// server's staleness window plus its sweep cadence, so a gate that lifts
/// sooner (a rolled-back deploy) never touches a working run.
const GATED_SUSPEND_AFTER: Duration =
    Duration::from_millis(domain::contract::CODING_SESSION_STALE_MS as u64 + 30 * 60 * 1000);

/// EXP-641: how often a 426-gated daemon re-tries the self-update while the
/// gate holds and no newer release was installable yet (the release assets
/// can still be uploading when the web deploy that raised the floor lands).
const GATED_UPDATE_RETRY: Duration = Duration::from_secs(5 * 60);

/// EXP-1489: how long a restart for an update waits for the suspended runs'
/// end sequences (each reports its row: idle, or `restarted` when cut
/// mid-turn) before the re-exec. A report that never lands is NEW-5's
/// re-claim's on the new process.
const UPDATE_SUSPEND_SETTLE: Duration = Duration::from_secs(10);
/// EXP-1353: how often the loop offers every clone to the shared cargo
/// target GC (its own throttle walks each at most once an hour).
const CARGO_TARGET_GC_BEAT: Duration = Duration::from_secs(5 * 60);
const DOCTOR_RECHECK: Duration = Duration::from_secs(5 * 60);
/// #EXP-1918: how often the unit started before any sign-in asks the user
/// manager whether a session exists by now ([`crate::session_env`]).
const SESSION_ENV_RECHECK: Duration = Duration::from_secs(30);
/// EXP-414: a changed agent advertisement is only ACTED on once a second
/// probe agrees ([`advert_transition`]) — this is the shortened recheck that
/// confirms (or clears) a pending change, so a real change still converges
/// in ~DOCTOR_RECHECK + this instead of two full periods.
const ADVERT_CONFIRM_RECHECK: Duration = Duration::from_secs(30);
/// EXP-746 (D9): the caps this daemon advertises — ONE list, owned by
/// [`coding::doctor::DEVICE_CAPS`] + [`coding::doctor::RUN_CAPS`] and
/// shared with the desktop (`ui::steer_wiring`). They used to be hand-synced
/// copies here and there, and a one-sided edit silently made one host
/// un-targetable for the new feature.
fn device_caps(advertised: &coding::AgentAdvertisement) -> Vec<String> {
    device_caps_with(advertised, coding::sealing::service().is_some())
}

/// [`device_caps`] by whether this process has a key holder NOW. #EXP-1941:
/// `call-seal` is advertised only while it has one: a host without one would
/// end every sealing call `no_key`, and a cap that outlived its holder would
/// make a sealing caller ring for 20 s and read `dropped`. The cap reaches
/// the server only inside `devices.register`, so a change of this list is a
/// register trigger ([`caps_changed`]).
fn device_caps_with(advertised: &coding::AgentAdvertisement, key_holder: bool) -> Vec<String> {
    let mut caps = coding::device_caps(advertised);
    if key_holder {
        caps.push(etalk::call::VOICE_CALL.seal.cap.clone());
    }
    caps.push(UPDATE_CHECK_CAP.to_string());
    // #FEED-295: it sends and receives files between its owner's machines.
    caps.push(steer::file_transfer::CAP.to_string());
    // #EXP-1616: this daemon runs eCode's git jobs (`ecode_job`).
    caps.push(ci_runner::ECODE_JOBS_CAP.to_string());
    // #EXP-1617: this build runs `ci_job` commands (the server dispatches
    // only to a device whose owner enabled its runner).
    caps.push(ci_runner::CI_RUNNER_CAP.to_string());
    // #EXP-1617 (Q6): it also serves GitHub Actions for opted-in repos.
    if crate::actions_runner::platform_asset().is_some() {
        caps.push(crate::actions_runner::ACTIONS_RUNNER_CAP.to_string());
    }
    // #FEED-244: it paints app screens (`app_screenshot`) when a renderer
    // is here or released for this machine.
    if updater::app_shot::capable() {
        caps.push(updater::app_shot::CAP.to_string());
    }
    caps
}

/// #EXP-1628: this daemon answers the web Update click (`update_check`),
/// so "nothing installable" is an error toast, not a silent clear. CLI
/// only: the desktop app updates through its own updater.
const UPDATE_CHECK_CAP: &str = "update-check";

// ---------------------------------------------------------------------------
// Signal handling — shared with `code`'s detached wait.
// ---------------------------------------------------------------------------

static SHUTDOWN: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_signal: libc::c_int) {
    SHUTDOWN.store(true, Ordering::SeqCst);
}

pub fn install_signal_handler() {
    let handler = on_signal as extern "C" fn(libc::c_int) as *const () as libc::sighandler_t;
    unsafe {
        libc::signal(libc::SIGINT, handler);
        libc::signal(libc::SIGTERM, handler);
    }
}

pub fn shutdown_requested() -> bool {
    SHUTDOWN.load(Ordering::SeqCst)
}

// ---------------------------------------------------------------------------
// Pidfile
// ---------------------------------------------------------------------------

fn pidfile(data_dir: &Path) -> PathBuf {
    data_dir.join("cli-daemon.pid")
}

/// VAPP-167: the socket the daemon's viewer proxy listens on
/// ([`steer::viewer_proxy`]).
pub fn viewer_socket(data_dir: &Path) -> PathBuf {
    data_dir.join("cli-daemon.sock")
}

/// The last `--label` value this machine actually applied via
/// `devices.rename`. `install --label` bakes the flag into the service's
/// ExecStart, so without this latch every daemon restart (reboot,
/// auto-update re-exec) would replay the one-time install intent and
/// silently revert a rename made in the web UI's machine list.
fn applied_label_file(data_dir: &Path) -> PathBuf {
    data_dir.join("cli-daemon.label")
}

/// The running daemon's pid, liveness- AND identity-checked. The pidfile
/// survives an unclean shutdown (power loss, OOM SIGKILL, hard reboot), and
/// after a reboot the recorded pid can belong to ANY live same-user process
/// — `kill(pid, 0)` alone then blocks startup forever (and lets `uninstall`
/// signal an innocent process), so a live pid only counts when it still
/// looks like our binary.
pub fn daemon_pid(data_dir: &Path) -> Option<u32> {
    let raw = std::fs::read_to_string(pidfile(data_dir)).ok()?;
    let pid: u32 = raw.trim().parse().ok()?;
    let alive = unsafe { libc::kill(pid as i32, 0) } == 0;
    (alive && pid_is_exponential(pid)).then_some(pid)
}

/// Best-effort process-identity probe: does `pid` run an executable named
/// `exponential`? Fails OPEN (true) when the identity cannot be read — a
/// pid racing its own exit or a /proc-less mount must keep the conservative
/// "a daemon is already running" behavior, never yield two daemons.
fn pid_is_exponential(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        // /proc/<pid>/comm is the executable name truncated to 15 bytes —
        // "exponential" (11) fits whole.
        match std::fs::read_to_string(format!("/proc/{pid}/comm")) {
            Ok(comm) => comm.trim() == "exponential",
            Err(_) => true,
        }
    }
    #[cfg(target_os = "macos")]
    {
        let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let len = unsafe {
            libc::proc_pidpath(
                pid as libc::c_int,
                buf.as_mut_ptr() as *mut libc::c_void,
                buf.len() as u32,
            )
        };
        if len <= 0 {
            return true;
        }
        let path = String::from_utf8_lossy(&buf[..len as usize]).into_owned();
        Path::new(&path)
            .file_name()
            .is_none_or(|name| name == "exponential")
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        true
    }
}

// ---------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------

pub fn run(args: &[String]) -> CommandResult {
    match args.first().map(String::as_str) {
        Some("install") => install(&args[1..]),
        Some("uninstall") => uninstall(&args[1..]),
        Some("status") => status(&args[1..]),
        _ => run_daemon(args),
    }
}

// ---------------------------------------------------------------------------
// The daemon loop
// ---------------------------------------------------------------------------

/// Why an update is parked for the next idle moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpdateTrigger {
    /// The settings-gated periodic check came due.
    Scheduled,
    /// The web "Update" button (heartbeat `updateRequested`) — acts even
    /// with auto-update off, and consumes the request either way.
    Requested,
    /// EXP-641: the server 426-gated this build (sync, heartbeat or control
    /// channel). A gated daemon is dead weight — sync stopped, heartbeats
    /// rejected, so even the web "Update" button (which rides the heartbeat
    /// RESPONSE) can no longer reach it — and its only way back is the new
    /// binary. Acts like `Requested` (auto-update off is not a reason to
    /// stay unusable) and bypasses the persisted check throttle; re-armed
    /// every [`GATED_UPDATE_RETRY`] while the gate holds. EXP-1489: it
    /// restarts at once, whatever runs.
    Gated,
    /// FEED-36: the web's "Update now" — restarts at once, whatever runs.
    Now,
}

impl UpdateTrigger {
    /// EXP-1489: no pause between turns is waited for.
    fn immediate(self) -> bool {
        matches!(self, Self::Gated | Self::Now)
    }
}

/// EXP-1489: an update waiting to restart the daemon, and since when (the
/// [`updater::restart::MAX_WAIT`] clock).
#[derive(Clone, Copy, Debug)]
struct PendingUpdate {
    trigger: UpdateTrigger,
    since: Instant,
}

impl PendingUpdate {
    fn new(trigger: UpdateTrigger) -> Self {
        Self { trigger, since: Instant::now() }
    }
}

/// #EXP-2144: what the loop's live sessions (`idle_for` = each one's stretch
/// at rest, `None` = working) mean to [`updater::restart::decide`]: what it
/// sees and how long nothing has been working. Pure.
fn update_seen(
    idle_for: impl IntoIterator<Item = Option<Duration>>,
    required: bool,
    unresumable: bool,
) -> (updater::restart::Observed, Duration) {
    let mut rested = Duration::MAX;
    let mut working = false;
    let mut live = false;
    for idle in idle_for {
        live = true;
        working |= idle.is_none();
        rested = rested.min(idle.unwrap_or(Duration::ZERO));
    }
    (updater::restart::Observed { required, live, working, unresumable, ..Default::default() }, rested)
}

/// #EXP-2174: this daemon's CI runner: jobs under `{data_dir}/ci`, each step
/// in a capped systemd scope. A server keeps its jobs unhidden (only Linux
/// desktops require the namespace sandbox, #EXP-2181). #EXP-2304: its eCode
/// git jobs keep their caches where #EXP-1616 put them.
fn ci_runner_for(ctx: &Ctx) -> Arc<ci_runner::Runner> {
    static RUNNER: std::sync::OnceLock<Arc<ci_runner::Runner>> = std::sync::OnceLock::new();
    Arc::clone(RUNNER.get_or_init(|| {
        let runner = ci_runner::Runner::new(ctx.data_dir.join("ci"), ci_runner::Containment::default(), false);
        Arc::new(runner.with_ecode_cache(ctx.data_dir.join("ecode").join("repos")))
    }))
}

/// EXP-641: whether a gated daemon should (re-)arm the update now. Pure so
/// the retry cadence is unit-testable: the first attempt is immediate, later
/// ones wait [`GATED_UPDATE_RETRY`] from the previous arm.
fn gated_update_due(gated: bool, last_attempt: Option<Instant>, now: Instant) -> bool {
    gated
        && last_attempt
            .is_none_or(|last| now.saturating_duration_since(last) >= GATED_UPDATE_RETRY)
}

/// #EXP-2174: how long a quit or restart waits for its CI jobs to stop
/// (a step's SIGTERM grace is 5 s) before it goes on.
const CI_STOP_WAIT: Duration = Duration::from_secs(10);

/// One live session the daemon supervises (the desktop's `LocalSessions`).
/// EXP-1292: what the session is ABOUT lives on its `sessions` row; the
/// daemon keeps only what its own duties read.
struct LiveSession {
    branch: String,
    /// EXP-637: the run's own worktree, reclaimed by the reaper when the
    /// session finishes clean. `None` for an issue's session (its worktree
    /// survives by design) and repo-less runs.
    cleanup: Option<coding::RunCleanup>,
    session: Arc<RunningSession>,
    /// FEED-36: since when the agent has been between turns (`None` while a
    /// turn is in flight) — the loop's 1 Hz tick keeps it; a pending update
    /// reads it through [`updater::restart::decide`].
    idle_since: Option<Instant>,
}

type Sessions = Arc<Mutex<Vec<LiveSession>>>;

/// #EDE-226: what a change of `accounts.json` means to the running daemon.
#[derive(Debug, PartialEq, Eq)]
enum AccountFollow {
    Nothing,
    SignedOut,
    Restart,
}

/// A new token while signed in is read at call time; another account's
/// changes are not the daemon's, until its own is signed out: the next
/// sign-in, whoever's, is then the one it runs as.
fn account_follow(signed_out: &mut bool, own: &str, event: &api::AuthEvent) -> AccountFollow {
    match event {
        api::AuthEvent::SignedIn { .. } if *signed_out => AccountFollow::Restart,
        api::AuthEvent::SignedIn { .. } => AccountFollow::Nothing,
        api::AuthEvent::SignedOut { account_id } | api::AuthEvent::Unauthorized { account_id } if account_id == own && !*signed_out => {
            *signed_out = true;
            AccountFollow::SignedOut
        }
        _ => AccountFollow::Nothing,
    }
}

/// EXP-1489: the restart of an installed update — every live session is
/// suspended (a run cut mid-turn reports `lost: daemon_restart`, so its row
/// reads `restarted` with resume and the new process continues it; one
/// between turns idles), and their end sequences get
/// [`UPDATE_SUSPEND_SETTLE`] to report before the re-exec.
fn suspend_for_restart(sessions: &Sessions, trigger: UpdateTrigger) {
    let live: Vec<Arc<RunningSession>> =
        lock_sessions(sessions).iter().map(|live| Arc::clone(&live.session)).collect();
    for session in &live {
        log::info!(
            "suspending session {} for a {trigger:?} update — it continues on the new version",
            session.session_id
        );
        session.suspend();
    }
    let deadline = Instant::now() + UPDATE_SUSPEND_SETTLE;
    while Instant::now() < deadline && !live.iter().all(|session| session.is_done()) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn lock_sessions(sessions: &Sessions) -> std::sync::MutexGuard<'_, Vec<LiveSession>> {
    match sessions.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// #EXP-1821: glibc hands every allocating thread its own arena (up to 8 per
/// core, 64 MB reservations) and keeps what a pass freed, so a long-lived
/// daemon with ~25 threads sits on every peak it ever had. Two arenas are
/// plenty for a process that mostly waits.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn tune_allocator() {
    // SAFETY: mallopt only adjusts allocator parameters; called once,
    // before the daemon's threads start.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn tune_allocator() {}

/// #EXP-1821: hand the pages a pass freed back to the OS (glibc keeps them
/// otherwise), at most every [`TRIM_EVERY`].
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn trim_allocator() {
    // SAFETY: malloc_trim only releases free memory; any thread may call it.
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn trim_allocator() {}

/// How often the worker returns freed memory ([`trim_allocator`]).
const TRIM_EVERY: Duration = Duration::from_secs(30);

fn run_daemon(args: &[String]) -> CommandResult {
    tune_allocator();
    let mut args = args.to_vec();
    let label_flag = take_value(&mut args, "--label");
    // Always runs in the foreground — systemd/launchd own daemonization.
    let _ = take_flag(&mut args, "--foreground");
    reject_unknown_flags(&args)?;

    let ctx = Arc::new(context::load()?);
    // EXP-1417: an auto-update re-exec is the same daemon, not a LAUNCH, so
    // it never brings back a machine its owner removed.
    let reexec = daemon_pid(&ctx.data_dir) == Some(std::process::id());
    if let Some(pid) = daemon_pid(&ctx.data_dir) {
        // Same pid = US, after an auto-update re-exec (exec keeps the pid
        // and the pidfile) — that's a restart, not a second daemon.
        if pid != std::process::id() {
            bail!("A daemon is already running (pid {pid}).");
        }
    }
    std::fs::write(pidfile(&ctx.data_dir), std::process::id().to_string())
        .context("write the daemon pidfile")?;
    install_signal_handler();
    // #EXP-1616: `git … exp://` works in every session this daemon starts.
    coding::ecode_helper::install_git_helper(&ctx.data_dir);
    // #EXP-1618: the device's background pusher: every session branch and
    // its uncommitted work reach origin while the run goes on.
    coding::auto_push::ensure_started(&ctx.data_dir);

    let device_id = ctx.device_id();
    let explicit_label = label_flag.filter(|label| !label.is_empty());
    let device_label = explicit_label
        .clone()
        .unwrap_or_else(api::users::hostname);
    log::info!(
        "daemon starting: {} as `{device_label}` ({device_id}) on {}",
        ctx.account.email,
        ctx.account.instance_url
    );
    // #EXP-2161: this IS a member's space: what belongs to the host (runners,
    // calls, updates, sign-ins, the account's other features) is left out.
    let space = api::member_spaces::active();
    // #LOGS-2: the server's monitoring config (cached for the next start).
    if !space {
        observability::connect(&ctx.account.instance_url, Some(&ctx.account.user_id));
    }

    // #EXP-2231: before any git of this process: every git on a device
    // sandbox's path (`<data>/sandbox/`) runs in a git-only space, startup's
    // own (a teammate's last session may have planted the clone).
    coding::git_space::install(&ctx.data_dir, &ctx.account.instance_url);

    // EXP-746: ONE registry decision for every end this process issues.
    // Installed before any session can launch (first caller wins,
    // process-wide).
    registry::install_end_observer(ctx.data_dir.clone());
    // #EXP-1514 (row 15): this daemon's own sessions' agent spaces (their
    // records name this device), held at once so nothing expires while the
    // rows load, settled once they are in sync (the loop below); with the
    // switch off they are destroyed instead. Never the desktop app's.
    let mut adoption = (!space).then(|| coding::session_teardown::start_spaces(
        &ctx.data_dir,
        &device_id,
        coding::Settings::load(&coding::Settings::default_path(&ctx.data_dir)).computer_use,
    ));

    // EXP-1794: every claude login onto the one conversation store (whichever
    // host starts first; spawns wait for its lock).
    {
        let data_dir = ctx.data_dir.clone();
        std::thread::spawn(move || {
            coding::agent_profiles::migrate_claude_store(&data_dir);
        });
    }
    // EXP-757 (desktop parity): the startup scratch sweep waits for the synced
    // rows (#EXP-2138, the loop below): a chat that is idle, not over, keeps
    // its dir.
    let mut scratch_swept = false;
    // EXP-773/EXP-886: apply the device's "Keep session history" window
    // (settings.json `sessionRetentionDays`, shared with the desktop app) to
    // stored transcripts and resume records. Unlimited, the default, keeps
    // everything.
    {
        let data_dir = ctx.data_dir.clone();
        std::thread::spawn(move || {
            steer::prune_session_history(&data_dir);
        });
    }
    // #EXP-2340: the device history index (`history-index.json`): every
    // transcript on this device projected, masked and searchable, raw logs
    // kept under the disk cap. The daemon keeps no chat store; this index
    // is device-wide and shared with a desktop app on the same data dir.
    // OFF unless settings.json `historyIndex: true`: then nothing starts.
    if let Err(err) = history_index::spawn(ctx.data_dir.clone()) {
        log::warn!("history index: not started: {err}");
    }
    // EXP-758: an ACP child outlives a host that died without its quit sweep
    // (a crash, SIGKILL, a hard reboot of the service), and nothing else ever
    // kills it, since the reaper's `claude-hooks` anchor only finds claude. The recorded pids are the anchor here, and a pid whose host is
    // still alive (the desktop app sharing this data dir, REV-20) is skipped.
    let orphans = coding::reaper::reap_recorded(&ctx.data_dir);
    if orphans > 0 {
        log::info!("reaped {orphans} orphaned agent process(es) from an earlier run");
    }

    let runtime = match steer::SteerRuntime::new() {
        Ok(runtime) => Some(runtime),
        Err(err) => {
            log::warn!("steer runtime failed to start (sessions cannot run here): {err}");
            None
        }
    };
    // #EXP-2118: the key holder comes with the eNet node far below (after the
    // agent probe and the device's register); the pickup worker starts before
    // it, so its sealed writes wait for the holder instead of failing.
    if runtime.is_some() {
        coding::sealing::expect_service(true);
    }
    // #EDE-226: sign-ins and sign-outs of the other processes.
    let account_changes = ctx.auth.watch(Duration::from_secs(2));
    let mut signed_out = false;
    let personal_key = context::ensure_personal_key(&ctx).ok();
    let sessions: Sessions = Arc::new(Mutex::new(Vec::new()));
    // EXP-484: the collected agent status (accounts + usage windows), filled
    // OFF the 1Hz loop and read by the next heartbeat. #FEED-211: on its OWN
    // thread ([`coding::usage_worker`]), not the serialized device worker —
    // a slow pass (a refresh lock, a timeout, a CLI probe) held every queued
    // command behind it.
    let agent_status = coding::usage_worker::UsageWorker::new();
    // EXP-484: raised by a finished `agent_login` — the doctor re-probe (and
    // with it the accounts map) must not wait out a full DOCTOR_RECHECK
    // before the machine rows learn who just signed in.
    let doctor_soon = Arc::new(AtomicBool::new(false));
    // EXP-481: the serialized device-state worker (defaults convergence,
    // worktree commands, inventory reports) + the relay check_in flag that
    // forces an immediate heartbeat (the beat IS the work pull).
    // FEED-36: raised by the worker's `update_now` command once it ended
    // the live sessions; the loop arms the update off it.
    let update_now = Arc::new(AtomicBool::new(false));
    // EXP-484: the command ids of the `agent_login` PTYs and `agent_update`
    // downloads in flight on their own threads. Shared with the loop so a
    // daemon self-update never re-execs while `claude update` is mid-download.
    let logins_inflight: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
    let check_in = Arc::new(AtomicBool::new(false));
    // #EXP-1617 (Q6): the team's opted-in GitHub repos, served as Actions runners.
    if !space {
        crate::actions_runner::spawn(Arc::clone(&ctx));
    }
    let device_worker = spawn_device_worker(
        Arc::clone(&ctx),
        Arc::clone(&sessions),
        device_id.clone(),
        agent_status.clone(),
        Arc::clone(&doctor_soon),
        Arc::clone(&update_now),
        Arc::clone(&logins_inflight),
        Arc::clone(&check_in),
    );
    // EXP-1292: the pickup host — this daemon's own Electric
    // pipeline (a shape subset in `sync-cli.sqlite`, never the GUI's store),
    // ONE delta drain nudging the ONE serialized worker, plus the 30s
    // self-tick below. Sync failing to open is not fatal for the device row
    // (heartbeat, worktrees, history keep working), but nothing reaches this
    // machine to run until it does.
    // EXP-641: raised by every path the server can 426 (the sync pipeline's
    // upgrade hook, the heartbeat) — the loop below turns it into an
    // immediate, throttle-free self-update attempt.
    let gated = Arc::new(AtomicBool::new(false));
    let sync_manager = start_daemon_sync(&ctx, &gated);
    let pickup = Arc::new(DaemonPickup {
        ctx: Arc::clone(&ctx),
        runtime: runtime.clone(),
        personal_key: personal_key.clone(),
        sessions: Arc::clone(&sessions),
        live: crate::launch::answer_tapped_registry(Arc::clone(&ctx.trpc)),
        sync: sync_manager.clone(),
        device_id: device_id.clone(),
        in_flight: Arc::new(Mutex::new(HashMap::new())),
        backoff: Mutex::new(HashMap::new()),
        reclaiming: Mutex::new(HashSet::new()),
        reclaim_until: Instant::now() + RECLAIM_GRACE,
    });
    // EXP-229 parity, NEW-5: the sessions a previous process of this install
    // left behind are RE-CLAIMED once the shapes sync ([`DaemonHost::
    // reconcile_rows`]: a mid-turn row continues, a pending message
    // replays, the rest idles) — never ended. Pid-guarded: rows owned by a
    // live sibling process are skipped. Without a sync pipeline nothing can
    // re-claim them, so they only go idle (the pre-NEW-5 rule).
    let reclaim = reconcile_stale_sessions(&ctx, sync_manager.is_some());
    lock_or_recover(&pickup.reclaiming).extend(reclaim);
    // S-4: the sweep reads the synced rows too (`open_branches`).
    let synced = Arc::new(SyncedShapes::default());
    let daemon_worker = sync_manager.as_ref().map(|manager| {
        let worker = spawn_daemon_worker(Arc::clone(&pickup), Arc::clone(&synced));
        spawn_delta_drain(manager, Arc::clone(&synced), worker.clone());
        worker
    });

    // #EXP-2138 (held-gone.json): what this daemon holds of a deleted chat
    // goes; a kill that says so is heard off the control socket.
    let held_gone = steer::held_gone::spawn(steer::held_gone::HeldGoneDeps {
        data_dir: ctx.data_dir.clone(),
        account_id: ctx.account.id.clone(),
        api: Arc::new(Arc::clone(&ctx.trpc)),
        ready: {
            let synced = Arc::clone(&synced);
            Arc::new(move || synced.ready(SWEEP_SHAPES))
        },
        store: Arc::new(|| None),
    });

    // #EXP-1918: started at boot, the unit has no screen until someone
    // signs in; the first probe and the loop below take the session over.
    if !space {
        crate::session_env::adopt();
    }
    let (mut advertised, mut doctor) = probe_agents(&ctx);
    if !space {
        maybe_fetch_codex(&ctx, &doctor_soon);
    }
    // What the two jsonb columns last SENT said: a beat attaches a map only
    // when it actually changed, so the steady-state body stays tiny and
    // `agent_usage_at` (which the server stamps on every write) does not move
    // on every beat. Accounts compare on `accounts_key` — their IDENTITY —
    // because every collection pass restamps `checkedAt`, so a JSON compare
    // would call an unchanged map "changed" on every single beat.
    let mut sent_accounts: Option<String> = None;
    let mut sent_usage: Option<String> = None;
    // EXP-1196: the readiness block's items as last ACCEPTED by a beat
    // (`device_doctor::items_key`, `checkedAt` excluded).
    let mut sent_doctor: Option<String> = None;
    // #EXP-2248: the Models report as last ACCEPTED (`device_models::key`).
    let mut sent_models: Option<String> = None;
    // EXP-1099: warn-level failure logging + the optional-payload back-off
    // (a 4xx on a beat carrying accounts/usage → the next goes out bare).
    let mut heartbeat_health = coding::logging::HeartbeatHealth::new();
    // EXP-414: a failed register (network not up yet at boot) is retried on
    // the heartbeat cadence — otherwise the registry row goes stale (old
    // version/agents, a never-cleared update request) until the next restart.
    let mut registration = Registration::new(!reexec);
    let mut registered_ok = register_device(
        &ctx,
        &device_id,
        &device_label,
        &advertised,
        &doctor,
        &device_worker,
        &mut registration,
    );
    device_worker.send(DeviceWork::ReportWorktrees).ok();
    // EXP-1457: this install's eNet node, registered after the devices row
    // it names; the allowlist reads the synced `teams` rows.
    let enet = runtime.as_ref().map(|runtime| {
        let teams = Arc::clone(&pickup);
        let node = steer::enet::InstallNode::start(
            runtime.handle(),
            steer::enet::InstallSpec {
                kind: if space { steer::enet::InstallKind::Space } else { steer::enet::InstallKind::Daemon },
                user_id: ctx.account.user_id.clone(),
                device_id: Some(device_id.clone()),
                label: Some(device_label.clone()),
                identity_path: steer::enet::identity_path(
                    &ctx.data_dir,
                    &ctx.account.id,
                    steer::enet::InstallKind::Daemon,
                ),
                net: steer::enet::EnetConfig::default(),
            },
            Arc::clone(&ctx.trpc) as Arc<dyn steer::enet::InstallRegistry>,
            Arc::new(move || synced_team_ids(&teams)),
        );
        // #EXP-2161: the one root a member space takes part in. A space's own
        // trees are nothing else (its key reaches no other).
        node.set_own_assistant(if space {
            Arc::new(|_: &str| steer::install_trust::sight(Some(true)))
        } else {
            let (rows, me) = (Arc::clone(&pickup), ctx.account.user_id.clone());
            Arc::new(move |root_id: &str| {
                let Some(store) = rows.store() else { return steer::install_trust::sight(None) };
                let root = session_row(&store, &root_id.to_ascii_lowercase());
                let agents: Vec<domain::rows::AgentDefRow> = read_shape_rows(&store, "agents");
                steer::install_trust::sight(domain::agent_settings::sight_of_root(root.as_ref(), &agents, &me))
            })
        });
        // VAPP-43 STORED REPLAY: this machine's journals, read under the
        // access rule of the synced `sessions` rows.
        let rows = Arc::clone(&pickup);
        node.serve_stored(steer::StoredJournals {
            data_dir: ctx.data_dir.clone(),
            session: Arc::new(move |session_id| {
                let store = rows.store()?;
                steer::StoredSession::of(&session_row(&store, session_id)?)
            }),
            // #EDE-108: a reader's catch-up page for a run of this machine
            // is answered off its journal (the daemon keeps no chat store).
            device_id: Some(device_id.clone()),
            chat_store: None,
        });
        node
    });
    // #FEED-295: device-to-device transfers run on this install's node.
    if let (Some(runtime), Some(node)) = (runtime.as_ref(), enet.as_ref()) {
        steer::file_transfer::set_current(Some(steer::file_transfer::FileTransfers::new(
            runtime.handle().clone(),
            node.clone(),
            Arc::clone(&ctx.trpc),
            ctx.data_dir.clone(),
        )));
    }
    // VAPP-167: the CLI cannot run a node of its own while this one holds the
    // install's eNet identity, so `sessions log --follow` asks this daemon
    // to view for it over the local socket.
    let viewer_proxy = runtime.as_ref().zip(enet.as_ref()).and_then(|(runtime, node)| {
        let (runtime, install, trpc) = (Arc::clone(runtime), node.clone(), Arc::clone(&ctx.trpc));
        let spawn: steer::viewer_proxy::SpawnViewer = Arc::new(move |session_id, events_tx| {
            let source = steer::InstallViewerSource { install: install.clone(), trpc: Arc::clone(&trpc) };
            steer::spawn_viewer(&runtime, Some(Arc::new(source)), session_id, events_tx)
        });
        steer::viewer_proxy::serve(&viewer_socket(&ctx.data_dir), spawn)
            .map_err(|err| log::warn!("the viewer proxy socket failed to bind (`sessions log --follow` will refuse here): {err}"))
            .ok()
    });
    // #EXP-1858: speech on a server: the call host of the agents that run
    // here (headless; the worker only while one does, see `voice_host`).
    let voice = runtime.as_ref().filter(|_| !space).and_then(|runtime| {
        let (teams, rows) = (Arc::clone(&pickup), Arc::clone(&pickup));
        crate::voice_host::spawn(crate::voice_host::Deps {
            trpc: Arc::clone(&ctx.trpc),
            runtime: Arc::clone(runtime),
            data_dir: ctx.data_dir.clone(),
            device_id: device_id.clone(),
            teams: Arc::new(move || synced_team_ids(&teams)),
            messages: Arc::new(move |session_id, since| {
                let Some(store) = rows.store() else { return Vec::new() };
                let messages = match since {
                    // EXP-1930: a call's reply watch reads only its own rows.
                    Some(since) => store
                        .read_session_messages_since(session_id, since)
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|row| serde_json::from_value(serde_json::Value::Object(row)).ok())
                        .collect(),
                    None => read_shape_rows_where::<domain::rows::MessageRow>(&store, "messages", "session_id", &[session_id]),
                };
                coding::sealing::open_messages(&messages)
            }),
            node: enet.clone(),
            beat_soon: Arc::clone(&check_in),
        })
    });
    // #EXP-2161: the members' Assistants this server runs for its teams.
    let members = (!space).then(|| {
        crate::members::Members::spawn(crate::members::Deps {
            data_dir: ctx.data_dir.clone(),
            device_id: device_id.clone(),
            instance_url: ctx.account.instance_url.clone(),
            account_id: ctx.account.id.clone(),
            api: Arc::clone(&ctx.trpc) as _,
            status: {
                let status = agent_status.clone();
                Box::new(move || status.latest().unwrap_or_default())
            },
            beat_soon: Arc::clone(&check_in),
        })
    });
    if let Some(members) = &members {
        members.reconcile();
    }
    let mut space_report = None;
    let mut enet_teams = synced_team_ids(&pickup);
    let mut last_team_check = Instant::now();
    // `register` only SEEDS the label (it never stomps a rename); an
    // explicit --label is an intentional write and goes through `rename` —
    // but only when its VALUE changed since the last applied one, so a
    // service-baked flag doesn't replay on every restart and stomp a web
    // rename (a failed rename leaves the latch unwritten and retries on the
    // next start).
    if let Some(label) = explicit_label.as_ref().filter(|_| !space) {
        let latch = applied_label_file(&ctx.data_dir);
        let last_applied = std::fs::read_to_string(&latch).ok();
        if last_applied.as_deref().map(str::trim) != Some(label.as_str()) {
            match api::devices::rename(&ctx.trpc, &device_id, label) {
                Ok(()) => {
                    if let Err(err) = std::fs::write(&latch, label) {
                        log::debug!("persisting the applied --label failed: {err}");
                    }
                }
                Err(err) => log::debug!("devices.rename for --label failed: {err}"),
            }
        }
    }

    let mut control = runtime.as_ref().and_then(|runtime| {
        dial_control(runtime, &ctx, &device_id, &device_label, &advertised, &check_in, voice.as_ref())
    });
    if advertised.nothing_installed() {
        log::info!("no agent CLI installed — registered offline; install claude or codex to run sessions here");
    } else if advertised.agents.is_empty() {
        log::info!(
            "no agent CLI signed in ({} installed but signed out) — sessions will be refused until one is",
            advertised.unauthed_agents.join(", ")
        );
    }

    let mut last_heartbeat = Instant::now();
    let mut last_doctor = Instant::now();
    let mut last_session_env = Instant::now();
    // #EXP-1941: at launch there is none yet (the node starts after the register).
    let mut had_key_holder = false;
    // Auto-update (EXP-403): a due check (own cadence, or the web "Update"
    // button via the heartbeat) parks here. EXP-1489: a live session holds
    // it only until every run pauses between turns, at most
    // `updater::restart::MAX_WAIT`; the restart suspends them and the new
    // process continues the ones it cut. `Requested` acts even with
    // auto-update off (an explicit click is an explicit instruction). The
    // deferral is visible remotely: every heartbeat carries the live-session
    // count, so the machine rows read "Update queued" instead of spinning
    // (EXP-411).
    let mut pending_update: Option<PendingUpdate> = None;
    let mut last_update_poll = Instant::now();
    // EXP-641: when the gated trigger was last armed (retry cadence).
    let mut last_gated_attempt: Option<Instant> = None;
    // EXP-681 (EXP-1292 port): since when the 426 gate holds, and whether
    // its live sessions were already suspended ([`GATED_SUSPEND_AFTER`]).
    let mut gated_since: Option<Instant> = None;
    let mut gated_suspended = false;
    // Logged once per hold: a pending update waiting on an in-flight
    // `agent_login`/`agent_update` command, not on a session.
    let mut update_held_by_claims = false;
    // EXP-414: an advertisement change observed by ONE probe, awaiting a
    // second agreeing probe before it tears the control channel down.
    let mut pending_advert: Option<coding::AgentAdvertisement> = None;
    // EXP-411: the live-session count last reported over the heartbeat. A
    // change forces an off-cadence beat so a session starting or ending
    // converges in ~1s (and a restarted daemon corrects a stale count on its
    // first tick) instead of up to a full heartbeat interval.
    let mut reported_sessions: Option<usize> = None;
    // EXP-530: the worker beat. The pickup rides the delta drain (it acts
    // within a second of the row landing); this tick is the catch-up pass
    // after a sleep/offline stretch, where no delta ever arrives.
    let mut last_worker_tick = Instant::now();
    // #EXP-2086: the keys this process holds, as of the last pass they
    // woke: a message held for its tree key is picked up as soon as the key
    // holder registers or a wrap lands, not on the next tick.
    let mut seen_keys = coding::sealing::changed();
    // EXP-1005: the account-rotation wall beat (every ROTATION_BEAT).
    let mut rotation = RotationHost {
        ctx: Arc::clone(&ctx),
        sessions: Arc::clone(&sessions),
        pickup: Arc::clone(&pickup),
        // Persisted: an auto-update re-exec keeps every chain's cap.
        tracker: Arc::new(Mutex::new(coding::account_rotation::RotationTracker::load(
            &ctx.data_dir,
            chrono::Utc::now().timestamp_millis(),
        ))),
        inflight: Arc::new(Mutex::new(coding::account_rotation::InflightProbes::new())),
        holds: HoldLog::default(),
        last_beat: Instant::now(),
    };
    // EXP-1353: the desktop sweeps on its AutoSync prune; the daemon has no
    // trunk sync, so it offers its clones here. `None` = the first beat.
    let mut last_cargo_gc: Option<Instant> = None;
    let cargo_gc_running = Arc::new(AtomicBool::new(false));
    while !shutdown_requested() {
        // The 1 Hz loop: starts and messages arrive on the worker (shape
        // deltas), never here.
        std::thread::sleep(Duration::from_secs(1));

        if let Some(enet) = enet.as_ref().filter(|_| space) {
            crate::space::report(enet, &mut space_report);
        }
        // EXP-1457: a team joined or left re-reads the eNet allowlist.
        if let Some(enet) = &enet {
            if last_team_check.elapsed() >= TEAM_CHECK {
                last_team_check = Instant::now();
                let teams = synced_team_ids(&pickup);
                if teams != enet_teams {
                    enet_teams = teams;
                    enet.refresh();
                }
            }
        }

        // EXP-637 → NEW-5: a finished RUN's worktree ends
        // ([`coding::finish_session_worktree`]): removed, its unpushed work
        // parked on `origin/exp/leftover-<id8>` and named in the session's
        // conversation. The git + push run on a side thread, never the loop.
        // EXP-764: a finished repo-LESS chat has no worktree to judge: its
        // scratch dir and claude trust entries go. #EXP-2138: its run record
        // and journal stay. A team agent's is kept (EXP-1292: it only idles).
        {
            let mut guard = lock_sessions(&sessions);
            // EXP-1292: a SUSPENDED run (an account switch re-spawns the
            // same row right after) is no finished run — its worktree or
            // scratch dir is what the resume re-enters.
            let reaped: Vec<(String, Option<coding::RunCleanup>, PathBuf)> = guard
                .iter()
                .filter(|live| live.session.is_done() && !live.session.was_suspended())
                .map(|live| {
                    (
                        live.session.session_id.clone(),
                        live.cleanup.clone(),
                        live.session.worktree.clone(),
                    )
                })
                .collect();
            guard.retain(|live| !live.session.is_done());
            // FEED-53: what the runs still live here hold; the reaped ones
            // are already out. In-flight starts hold the clone's launch gate,
            // which the cleanup already respects.
            let live_holders = coding::run_cleanup::LiveHolders {
                branches: guard
                    .iter()
                    .map(|live| live.branch.clone())
                    .filter(|branch| !branch.is_empty())
                    .collect(),
                worktrees: guard.iter().map(|live| live.session.worktree.clone()).collect(),
            };
            drop(guard);
            // The moment the runs were seen to END: the git work below can
            // hold the loop for seconds, and a resume that re-enters a
            // scratch dir in that window keeps it (`scratch::purge`).
            let reaped_at = std::time::SystemTime::now();
            for (session_id, cleanup, worktree) in reaped {
                // #EXP-1658: every ended run's team skills folder goes.
                coding::team_skills::purge(&ctx.data_dir, &session_id);
                match cleanup {
                    Some(cleanup) => {
                        // The record outlives a removal: a resume re-creates
                        // the worktree on the recorded branch; the registry's
                        // TTL retires the record.
                        let live = live_holders.clone().with_registry(&ctx.data_dir, &session_id);
                        let trpc = Arc::clone(&ctx.trpc);
                        let data_dir = ctx.data_dir.clone();
                        let spawned = std::thread::Builder::new()
                            .name("exp-run-finish".to_string())
                            .spawn(move || {
                                // #EXP-2038: a held launch gate is tried
                                // again within minutes.
                                let verdict = coding::finish_session_worktree_retrying(
                                    &trpc,
                                    &session_id,
                                    &cleanup,
                                    &live,
                                    &data_dir,
                                );
                                log::info!(
                                    "run cleanup [{session_id}] on {}: {verdict:?}",
                                    cleanup.branch
                                );
                            });
                        if let Err(err) = spawned {
                            log::warn!("run cleanup: finish thread failed to spawn: {err}");
                        }
                    }
                    // EXP-1292: a team agent never ends — its scratch dir and
                    // record are what the next message or firing wakes it in.
                    None if coding::run_registry::get(&ctx.data_dir, &session_id)
                        .is_some_and(|record| record.kind.is_persistent()) => {}
                    None if coding::scratch::is_scratch_dir(&ctx.data_dir, &worktree) => {
                        coding::scratch::purge(&ctx.data_dir, &session_id, &worktree, reaped_at);
                        log::info!("scratch purge [{session_id}] {}", worktree.display());
                    }
                    None => {}
                }
            }
        }

        // FEED-36: keep each run's idle stretch (the update gate reads it).
        {
            let now = Instant::now();
            for live in lock_sessions(&sessions).iter_mut() {
                live.idle_since = match (live.session.at_rest(), live.idle_since) {
                    (true, Some(since)) => Some(since),
                    (true, None) => Some(now),
                    (false, _) => None,
                };
            }
        }
        // #EXP-1514 (row 15): the adoption's second step, once the rows are
        // the server's: live here = kept, ended or elsewhere = destroyed
        // (unless a run of it is live on this machine), no row = its own
        // grants decide. Off the loop (the compositor).
        if adoption.is_some() && synced.ready(SWEEP_SHAPES) {
            if let Some(store) = pickup.store() {
                if let Some(held) = adoption.take() {
                    let rows = read_shape_rows::<SessionRow>(&store, "sessions");
                    let (data_dir, device) = (ctx.data_dir.clone(), device_id.clone());
                    std::thread::spawn(move || coding::session_teardown::settle_spaces(held, &data_dir, &rows, &device));
                }
            }
        }
        if !scratch_swept && synced.ready(SWEEP_SHAPES) {
            if let Some(store) = pickup.store() {
                scratch_swept = true;
                let keep = open_rows_here(&store, &device_id);
                let ctx = Arc::clone(&ctx);
                std::thread::spawn(move || sweep_scratch_dirs(&ctx, keep));
            }
        }
        // S-4: a chat nobody ends (no Stop/End in the UI) gives its agent
        // process back once quiescent for `codingSession.idleReleaseMinutes`:
        // suspended, so the row idles, the worktree stays (the reaper skips
        // a suspended run) and the next message resumes the SAME row.
        for session_id in pickup.live.release_idle(Instant::now(), coding::pickup::IDLE_RELEASE) {
            log::info!(
                "released session {session_id}'s agent process — idle for {}m, the next message resumes it",
                coding::pickup::IDLE_RELEASE.as_secs() / 60
            );
        }
        // EXP-1005: walled runs rotate to another account between turns.
        rotation.tick(&doctor);
        // EXP-1353: the size walk can take seconds — never on this loop nor
        // the serialized device worker; one sweep thread at a time. NEW-5:
        // the nightly stale-worktree sweep rides the same beat (its own
        // throttle sweeps each clone once a day), shielding this host's
        // live runs.
        if last_cargo_gc.is_none_or(|at| at.elapsed() >= CARGO_TARGET_GC_BEAT)
            && !cargo_gc_running.swap(true, Ordering::SeqCst)
        {
            last_cargo_gc = Some(Instant::now());
            let repos_root = coding::Settings::load(&coding::Settings::default_path(&ctx.data_dir))
                .repos_root_path();
            let live = {
                let guard = lock_sessions(&sessions);
                coding::LiveHolders {
                    branches: guard
                        .iter()
                        .filter(|live| !live.session.is_done())
                        .map(|live| live.branch.clone())
                        .filter(|branch| !branch.is_empty())
                        .collect(),
                    worktrees: guard
                        .iter()
                        .filter(|live| !live.session.is_done())
                        .map(|live| live.session.worktree.clone())
                        .collect(),
                }
            };
            // S-4: nothing ends an idle chat any more, so the sweep must
            // know which worktrees open chats still resume in — no synced
            // rows yet, no worktree sweep this beat.
            let open = pickup
                .store()
                .filter(|_| synced.ready(SWEEP_SHAPES))
                .map(|store| {
                    coding::open_branches(
                        &read_shape_rows::<SessionRow>(&store, "sessions"),
                        &read_shape_rows::<domain::rows::PullRequestRow>(&store, "pull_requests"),
                    )
                });
            // #EXP-1868: the sessions that ended while no run of them was
            // live here (idle first, or this host restarted) still hold
            // their scopes and compose stacks: the sweep takes them.
            let sweep_store = pickup.store().filter(|_| synced.ready(SWEEP_SHAPES));
            let synced_sessions =
                sweep_store.as_ref().map(|store| read_shape_rows::<SessionRow>(store, "sessions"));
            let sweep_live = Arc::clone(&sessions);
            let live_ids: std::collections::HashSet<String> = lock_sessions(&sessions)
                .iter()
                .filter(|live| !live.session.is_done())
                .map(|live| live.session.session_id.clone())
                .collect();
            let data_dir = ctx.data_dir.clone();
            let trpc = Arc::clone(&ctx.trpc);
            let running = Arc::clone(&cargo_gc_running);
            let (account_id, device) = (ctx.account.id.clone(), device_id.clone());
            std::thread::spawn(move || {
                // #EXP-1514 (row 14): the agent spaces this daemon keeps for
                // sessions that ended, were deleted or moved away while no
                // run of them was live here close within this beat.
                if let Some(rows) = &synced_sessions {
                    coding::session_teardown::sweep_spaces(&data_dir, rows, &account_id, &device);
                }
                if let (Some(rows), Some(store)) = (synced_sessions, sweep_store) {
                    // #EXP-1909: one teardown can take minutes; each next one
                    // reads its row and the live runs again (a revived
                    // session keeps everything).
                    let still_ended = |session_id: &str| {
                        let row = read_shape_rows_where::<SessionRow>(&store, "sessions", "id", &[session_id]);
                        row.iter().any(|row| row.is_ended())
                            && !lock_sessions(&sweep_live)
                                .iter()
                                .any(|live| live.session.session_id == session_id && !live.session.is_done())
                    };
                    coding::session_teardown::sweep_ended(&data_dir, &rows, &live_ids, &still_ended);
                }
                // #FEED-331: a leftover scope holding the slice over its
                // limit no longer refuses every start.
                coding::session_teardown::reap_scope_under_pressure(&data_dir, &live_ids);
                // #EXP-2335: what an idle-released, stalled or failed run
                // left in its scope goes once no run drove it for a while.
                coding::session_teardown::sweep_leftover_scopes(&data_dir, &live_ids);
                // #EXP-2351: a process a session started outside its run (a
                // user service) is named in the doctor and told to it once.
                coding::scope_escapes::sweep(&data_dir, &|session, text| {
                    coding::pickup::device_notice(&trpc, session, text)
                });
                sweep_cargo_targets(&repos_root, &data_dir);
                // #EXP-2518: then unused triples, stale DerivedData and ended
                // sessions' temp dirs while the disk is under the floor.
                keep_disk(&repos_root, &data_dir);
                if let Some(open) = open {
                    sweep_stale_worktrees(&repos_root, &data_dir, live, open, &trpc);
                }
                running.store(false, Ordering::SeqCst);
            });
        }
        let live_now = lock_sessions(&sessions).len();
        let session_change = reported_sessions != Some(live_now);
        if session_change {
            // EXP-1158: a person's start just moved this machine's last used
            // login (the launcher's stamp) — the beat for the change waits
            // for a FRESH collection, which nudges it (`then_beat`), so the
            // row carries the moved `active` flag instead of the old one.
            reported_sessions = Some(live_now);
            start_agent_status(&agent_status, &ctx, &doctor, Some(&check_in));
        }
        // EXP-481: a relay check_in nudge means "the server persisted new
        // work" — beat NOW instead of on the cadence (the beat is the pull).
        let nudged = check_in.swap(false, Ordering::SeqCst);
        if last_heartbeat.elapsed() >= HEARTBEAT_INTERVAL || nudged {
            last_heartbeat = Instant::now();
            // Optimistic: a failed beat just waits for the next scheduled
            // tick instead of retrying at 1Hz while the network is down.
            reported_sessions = Some(live_now);
            let synced_at =
                coding::read_marker(&coding::Settings::default_path(&ctx.data_dir), &device_id)
                    .synced_at;
            // EXP-484: whatever the worker collected since the last beat.
            // A map rides only when it CHANGED — the server stamps
            // `agent_usage_at` on every write, and a stamp that moves every
            // 30s would be pure sync noise. "Changed" is the accounts
            // IDENTITY (`accounts_key`, `checked_at` excluded — the
            // collector restamps it every pass) and the usage JSON.
            // #EXP-2161: a space reports its host's logins and their usage.
            let status = if space { Some(crate::space::host_status()) } else { agent_status.latest() };
            let accounts_json = status.as_ref().and_then(|status| status.accounts_json());
            let usage_json = status.as_ref().and_then(|status| status.usage_json());
            let accounts_key = status
                .as_ref()
                .filter(|_| accounts_json.is_some())
                .map(|status| coding::agent_accounts::accounts_key(&status.accounts));
            let usage_text = usage_json.as_ref().map(|value| value.to_string());
            // EXP-1099: a bare beat (after a payload 4xx) carries none of
            // the two; nothing is recorded as sent, so they ride again.
            let include_optional = heartbeat_health.begin_beat();
            let send_accounts =
                include_optional && accounts_key.is_some() && accounts_key != sent_accounts;
            let send_usage = include_optional && usage_text.is_some() && usage_text != sent_usage;
            // EXP-1196: the readiness block rides only when its items moved.
            // #EXP-2161: every beat and nudge (a nudge beats) reconciles.
            if let Some(members) = &members {
                members.reconcile();
            }
            let device_doctor = {
                let settings =
                    coding::Settings::load(&coding::Settings::default_path(&ctx.data_dir));
                let mut device = coding::device_doctor::current(&settings, &ctx.data_dir, &doctor);
                // #FEED-192: says so when the key holder is not running
                // (the marker is what `exponential doctor` reads).
                let missing = coding::sealing::key_holder_missing();
                let off = coding::sealing::holder_off_reason().map(coding::sealing::HolderOff::detail);
                coding::device_doctor::record_key_holder(&ctx.data_dir, missing, off);
                coding::device_doctor::add_key_holder(&mut device, !missing, off);
                // #EXP-1950: a NEW install waits for a trusted install's Approve.
                coding::device_doctor::add_install_waiting(&mut device, coding::sealing::install_waiting().as_deref());
                // #EXP-1858: the `speech` row while an agent runs here.
                if let Some(voice) = &voice {
                    voice.add_doctor(&mut device);
                }
                // #EXP-2161: whether members' Assistants can run here.
                if let Some(members) = &members {
                    members.add_doctor(&mut device);
                }
                device
            };
            let doctor_key = coding::device_doctor::items_key(&device_doctor);
            let send_doctor = include_optional && sent_doctor.as_ref() != Some(&doctor_key);
            let doctor_json = send_doctor
                .then(|| serde_json::to_value(&device_doctor).ok())
                .flatten();
            // #EXP-2248: the Models report rides only when it changed.
            let models_report = etalk_engine::device_models::report(&ctx.data_dir);
            let models_key = etalk::device_models::key(&models_report);
            let models_json = (include_optional && sent_models.as_ref() != Some(&models_key))
                .then(|| serde_json::to_value(&models_report).ok())
                .flatten();
            let carried_optional = send_accounts || send_usage || doctor_json.is_some() || models_json.is_some();
            // NEW-5: the sessions this process runs — a busy row on this
            // device missing from it is a dead process to the server.
            let live_session_ids = pickup.heartbeat_live_ids();
            // EXP-1374: each engine's last activity (skipped when empty).
            let session_activity = pickup.heartbeat_activity();
            match api::devices::heartbeat(
                &ctx.trpc,
                &api::devices::HeartbeatInput {
                    device_id: &device_id,
                    active_sessions: live_now as u32,
                    defaults_synced_at: synced_at.as_deref(),
                    agent_accounts: send_accounts.then_some(accounts_json.as_ref()).flatten(),
                    agent_usage: send_usage.then_some(usage_json.as_ref()).flatten(),
                    doctor: doctor_json.as_ref(),
                    models: models_json.as_ref(),
                    live_session_ids: live_session_ids.as_deref(),
                    session_activity: Some(&session_activity),
                    draining_for_update: coding::pickup::turns_held(),
                },
            ) {
                Ok(result) => {
                    heartbeat_health.on_ok("devices.heartbeat", carried_optional);
                    // #EXP-1858: the member's voice language (a call's default).
                    if let (Some(voice), Some(settings)) = (&voice, result.voice.clone()) {
                        voice.settings(settings);
                    }
                    // Only an ACCEPTED beat updates the last-sent copies: a
                    // failed one must resend on the next tick.
                    if send_accounts {
                        sent_accounts = accounts_key.clone();
                    }
                    if send_usage {
                        sent_usage = usage_text.clone();
                    }
                    if doctor_json.is_some() {
                        sent_doctor = Some(doctor_key.clone());
                    }
                    if models_json.is_some() {
                        sent_models = Some(models_key.clone());
                    }
                    // #EXP-2154: a team's agents hear of a low disk (opt-in).
                    let repos = coding::Settings::load(&coding::Settings::default_path(&ctx.data_dir)).repos_root_path();
                    if !space {
                        coding::disk_alert::beat(&ctx.trpc, &ctx.data_dir, &repos, &device_id);
                        // #EXP-2582: the machine queue's grants wake their sessions.
                        coding::lane_queue::report_wakes(&ctx.trpc);
                    }
                    // EXP-641: a beat the server ACCEPTS means the gate is
                    // gone (a rolled-back floor, or we already updated past
                    // it) — clear it, or the daemon polls GitHub every 5 min
                    // and logs "still gated" until its next exec.
                    if gated.swap(false, Ordering::SeqCst) {
                        log::info!("devices.heartbeat accepted again — the min-version gate lifted");
                    }
                    // EXP-1417: the owner REMOVED this machine — stay
                    // removed until the next launch.
                    if result.removed {
                        registration.mark_removed();
                    }
                    // Row gone while we run, or an earlier register never
                    // landed (EXP-414) — re-register (a no-op once removed).
                    if !result.ok || !registered_ok {
                        registered_ok = register_device(
                            &ctx,
                            &device_id,
                            &device_label,
                            &advertised,
                            &doctor,
                            &device_worker,
                            &mut registration,
                        );
                        // #EXP-2396: the row is back: an install refused
                        // `Unknown device` registers now, past its backoff.
                        if registered_ok && !registration.removed {
                            if let Some(enet) = &enet {
                                enet.device_registered();
                            }
                        }
                    }
                    if result.update_requested && !space && pending_update.is_none() {
                        if live_now > 0 {
                            log::info!(
                                "update requested from the web — {live_now} live session(s) hold it until they pause, at most {}m",
                                updater::restart::MAX_WAIT.as_secs() / 60
                            );
                        } else {
                            log::info!("update requested from the web");
                        }
                        pending_update = Some(PendingUpdate::new(UpdateTrigger::Requested));
                    }
                    // EXP-481: the beat's work pull — commands + (on stamp
                    // mismatch) the authoritative launch defaults.
                    if !result.commands.is_empty() {
                        device_worker.send(DeviceWork::Commands(result.commands)).ok();
                    }
                    if result.launch_defaults.is_some()
                        || result.launch_defaults_updated_at.is_some()
                    {
                        device_worker
                            .send(DeviceWork::ServerDefaults {
                                defaults: result.launch_defaults,
                                stamp: result.launch_defaults_updated_at,
                            })
                            .ok();
                    } else if result.ok {
                        // EXP-490: no payload = the stamps matched — a queued
                        // dirty push (offline save) must still retry at beat
                        // cadence, not just the slow doctor tick.
                        device_worker.send(DeviceWork::ReconcileLocal).ok();
                    }
                }
                // #EXP-2161: the key is gone (the space ended, or a newer
                // key): the host knows which.
                Err(api::ApiError::Unauthorized) if space => {
                    log::warn!("the space key was refused: stopping");
                    crate::space::unauthorized();
                    SHUTDOWN.store(true, Ordering::SeqCst);
                }
                Err(api::ApiError::UpgradeRequired) if space => {
                    log::warn!("devices.heartbeat: HTTP 426 (the host updates)");
                }
                Err(api::ApiError::UpgradeRequired) => {
                    // EXP-641: the min-version gate. Not a transient — the
                    // loop below updates out of it.
                    if !gated.swap(true, Ordering::SeqCst) {
                        log::warn!("devices.heartbeat: HTTP 426 — the server no longer accepts this build");
                    }
                }
                Err(err) => heartbeat_health.on_err("devices.heartbeat", &err, carried_optional),
            }
            // EXP-484: collect for the NEXT beat, off this loop (a codex
            // app-server probe blocks for seconds, and this loop also owns
            // the update gate and the session reaper). #FEED-211: a pass
            // still in flight is left to finish; none starts beside it.
            start_agent_status(&agent_status, &ctx, &doctor, None);
        }
        // #EDE-226: the shell, the app and `exponential login` / `logout` share
        // this account: a sign-out empties the token under the loop, a
        // sign-in after one starts the daemon anew (its install was revoked).
        while let Ok(event) = account_changes.try_recv() {
            match account_follow(&mut signed_out, &ctx.account.id, &event) {
                AccountFollow::Nothing => {}
                AccountFollow::SignedOut => log::warn!("{} was signed out on this machine; waiting for the next sign-in", ctx.account.email),
                AccountFollow::Restart => {
                    log::info!("signed in again; restarting the daemon");
                    ci_runner::stop_all(CI_STOP_WAIT);
                    suspend_for_restart(&sessions, UpdateTrigger::Now);
                    if let Some(handle) = control.take() {
                        handle.stop();
                    }
                    super::update::exec_self();
                }
            }
        }
        // Session start/end changes the inventory's busy flags.
        if session_change {
            device_worker.send(DeviceWork::ReportWorktrees).ok();
        }

        if let Some(worker) = &daemon_worker {
            if last_worker_tick.elapsed() >= DAEMON_TICK {
                last_worker_tick = Instant::now();
                worker.send(DaemonWork::Tick).ok();
            }
            let keys = coding::sealing::changed();
            if keys != seen_keys {
                seen_keys = keys;
                // #EXP-2161: a start that waited for this key waits no longer.
                if space {
                    lock_or_recover(&pickup.backoff).clear();
                }
                worker.send(DaemonWork::Pickup).ok();
            }
        }

        // FEED-36: an `update_now` command (web "Update now") arms an
        // immediate update right here instead of waiting for the flag to
        // ride the next beat (EXP-1489: it overrides a parked one).
        if update_now.swap(false, Ordering::SeqCst) {
            log::info!("update now (web) — applying at once");
            pending_update = Some(PendingUpdate::new(UpdateTrigger::Now));
        }
        // Scheduled auto-update check (settings-gated + persisted throttle).
        if !space && pending_update.is_none() && last_update_poll.elapsed() >= Duration::from_secs(60) {
            last_update_poll = Instant::now();
            if super::update::auto_check_due(
                &ctx.data_dir,
                super::update::DAEMON_CHECK_INTERVAL_SECS,
            ) {
                // #EXP-2144: only a build that is there waits for a restart.
                crate::prefs::set_last_update_check(&ctx.data_dir, crate::prefs::now_epoch());
                match super::update::check_only() {
                    Ok(super::update::UpdateCheck::Available { version }) => {
                        updater::pending::note(&version, std::time::SystemTime::now());
                        pending_update = Some(PendingUpdate::new(UpdateTrigger::Scheduled));
                    }
                    Ok(_) => updater::pending::clear(),
                    Err(err) => log::warn!("update check failed: {err:#}"),
                }
            }
        }
        // EXP-681 (EXP-1292 port): under a SUSTAINED gate the shapes are
        // rejected too, so no Stop or end can reach a live run any more, and
        // a run that never idles would hold the update forever: past
        // [`GATED_SUSPEND_AFTER`] every live session is suspended (its row
        // idles once a build the server accepts reports it).
        if gated.load(Ordering::SeqCst) {
            let since = *gated_since.get_or_insert_with(Instant::now);
            if !gated_suspended && since.elapsed() >= GATED_SUSPEND_AFTER {
                gated_suspended = true;
                for live in lock_sessions(&sessions).iter() {
                    log::warn!(
                        "session {} ({}): gated for {}s — nothing remote can stop it any more, suspending it",
                        live.session.session_id,
                        live.branch,
                        GATED_SUSPEND_AFTER.as_secs()
                    );
                    live.session.suspend();
                }
            }
        } else {
            gated_since = None;
            gated_suspended = false;
        }
        // EXP-641: a 426-gated build updates NOW (no auto-update opt-in, no
        // persisted throttle — both would leave the daemon dead until the
        // next 6h tick), retrying while the gate holds.
        // EXP-641 / EXP-1489: below the server's floor (CLIENT_MIN_VERSION)
        // the update is armed at once and overrides a parked one: it waits
        // for no session.
        if !space
            && !pending_update.is_some_and(|pending| pending.trigger == UpdateTrigger::Gated)
            && gated_update_due(gated.load(Ordering::SeqCst), last_gated_attempt, Instant::now())
        {
            last_gated_attempt = Some(Instant::now());
            log::info!("server rejected this build (426) — updating now");
            pending_update = Some(PendingUpdate::new(UpdateTrigger::Gated));
        }
        // #EXP-2174: while an update waits, the CI runner takes no new job;
        // the running ones hold the restart (at most to their timeout).
        ci_runner::set_draining(pending_update.is_some());
        if let Some(PendingUpdate { trigger, since }) = pending_update {
            // EXP-1489: every live session paused between turns, the cap
            // reached, or an immediate trigger: install, and on a new build
            // suspend every session and re-exec (the new process continues
            // the runs it cut). The install comes FIRST, with the sessions
            // still running: a check that finds nothing touches none of
            // them, and the cut runs wait no download. An `agent_login`
            // PTY or an `agent_update` download in flight still holds the
            // restart: a re-exec mid-download would orphan the updater and
            // never `completeCommand` its row. Re-checked on the next tick.
            let updater_busy = logins_inflight
                .lock()
                .map(|claims| !claims.is_empty())
                .unwrap_or(false);
            if updater_busy && !update_held_by_claims {
                log::info!("a {trigger:?} update is waiting for an agent sign-in/update command to finish");
            }
            update_held_by_claims = updater_busy;
            let starting = pickup.starting();
            let mut gate = {
                let now = Instant::now();
                let guard = lock_sessions(&sessions);
                let live = guard.iter().filter(|live| !live.session.is_done());
                let (mut seen, rested) = update_seen(
                    live.map(|live| live.idle_since.map(|idle| now.saturating_duration_since(idle))),
                    trigger.immediate() && !updater_busy,
                    updater_busy || starting,
                );
                seen.ci_left = ci_runner::hold_left(now);
                updater::restart::decide(&seen, rested, now.saturating_duration_since(since))
            };
            // #EXP-2144: turns are held for an update that is there, never
            // for a check that finds nothing.
            if gate == updater::restart::RestartGate::Drain && !coding::pickup::turns_held() {
                match super::update::check_only() {
                    Ok(super::update::UpdateCheck::Available { version }) => {
                        log::info!("update {version} waited {}m: new turns wait for the restart", since.elapsed().as_secs() / 60);
                        updater::pending::note(&version, std::time::SystemTime::now());
                        coding::pickup::hold_turns(true);
                    }
                    // Nothing to install: the pass below says so and consumes
                    // the request.
                    Ok(_) => gate = updater::restart::RestartGate::Now,
                    Err(err) => log::warn!("update check before the drain failed: {err:#}"),
                }
            } else if gate == updater::restart::RestartGate::Wait {
                coding::pickup::hold_turns(false);
            }
            if gate == updater::restart::RestartGate::Now {
                pending_update = None;
                match super::update::check_and_install() {
                    Ok(super::update::UpdateOutcome::Updated { version }) => {
                        log::info!("updated to {version} — restarting the daemon");
                        // Nothing starts beside the suspends.
                        coding::pickup::hold_turns(true);
                        // #EXP-2174: a job still running (Update now, a
                        // refused build) is cut and queued again once.
                        ci_runner::stop_all(CI_STOP_WAIT);
                        suspend_for_restart(&sessions, trigger);
                        // #EXP-2161: the spaces come back on the new build.
                        if let Some(members) = &members {
                            members.stop_all();
                        }
                        if let Some(handle) = control.take() {
                            handle.stop();
                        }
                        // exec keeps the pid: the pidfile stays valid and the
                        // new binary's startup sees its own pid there.
                        super::update::exec_self();
                        // exec only returns on failure — keep running.
                        if let Some(members) = &members {
                            members.resume();
                        }
                    }
                    Ok(other) => {
                        log::info!("update check: {other:?}");
                        updater::pending::clear();
                        if trigger == UpdateTrigger::Gated {
                            log::warn!(
                                "still gated and no newer cli release is installable yet — retrying in {}s",
                                GATED_UPDATE_RETRY.as_secs()
                            );
                        }
                        if matches!(trigger, UpdateTrigger::Requested | UpdateTrigger::Now) {
                            // Consume the web request even when there was
                            // nothing to install.
                            registered_ok = register_device(
                                &ctx,
                                &device_id,
                                &device_label,
                                &advertised,
                                &doctor,
                                &device_worker,
                                &mut registration,
                            );
                        }
                    }
                    Err(err) => {
                        log::warn!("update failed: {err:#}");
                        if trigger == UpdateTrigger::Gated {
                            log::warn!(
                                "still gated — retrying the update in {}s",
                                GATED_UPDATE_RETRY.as_secs()
                            );
                        }
                        if matches!(trigger, UpdateTrigger::Requested | UpdateTrigger::Now) {
                            registered_ok = register_device(
                                &ctx,
                                &device_id,
                                &device_label,
                                &advertised,
                                &doctor,
                                &device_worker,
                                &mut registration,
                            );
                        }
                    }
                }
                // Still here (nothing installed, or the exec failed).
                coding::pickup::hold_turns(false);
            }
        }

        // Re-advertise on toolchain changes (the desktop's
        // `refresh_device_advertisement`): installing the first agent brings
        // the machine online without a restart; removing the last hangs up.
        // Sign-in state rides the same probe (EXP-409): logging into claude
        // over ssh flips the machine runnable without a restart.
        // EXP-414: acted on only once TWO consecutive probes agree — a single
        // flaky auth probe was flapping the machine offline every 5 minutes.
        // #EXP-1918: the session that started after this unit: the doctor
        // re-probes with its screen at once.
        if last_session_env.elapsed() >= SESSION_ENV_RECHECK {
            last_session_env = Instant::now();
            if !space && crate::session_env::adopt() {
                doctor_soon.store(true, Ordering::SeqCst);
            }
        }
        // #EXP-1941: the key holder was installed (the node registered after
        // this daemon's launch register) or dropped: the doctor pass, and
        // with it the caps' register, runs at once.
        let key_holder = coding::sealing::service().is_some();
        if key_holder != had_key_holder {
            had_key_holder = key_holder;
            doctor_soon.store(true, Ordering::SeqCst);
        }
        // #EXP-2365: a cloud guest's resume ping (SIGUSR1): the control
        // socket died with the snapshot — redial it now (a fresh `online`
        // re-announces presence) and beat at once, not at the keepalive.
        if crate::cloud_guest::take_control_redial() {
            log::info!("cloud guest resumed: redialing the control channel");
            if let Some(handle) = &control {
                handle.redial_now();
            }
            check_in.store(true, Ordering::SeqCst);
        }
        let doctor_due = if pending_advert.is_some() {
            ADVERT_CONFIRM_RECHECK
        } else {
            DOCTOR_RECHECK
        };
        // EXP-484: a finished `agent_login` re-probes NOW — the accounts
        // map (and the row's signed-in flip) is the whole point of the
        // command, and it must not wait out the slow cadence.
        if doctor_soon.swap(false, Ordering::SeqCst) || last_doctor.elapsed() >= doctor_due {
            last_doctor = Instant::now();
            // EXP-481: the slow cadence also picks up hand-edited
            // settings.json defaults and re-checks the inventory.
            device_worker.send(DeviceWork::ReconcileLocal).ok();
            device_worker.send(DeviceWork::ReportWorktrees).ok();
            let (agents, report) = probe_agents(&ctx);
            doctor = report;
            if !space {
                maybe_fetch_codex(&ctx, &doctor_soon);
            }
            // #EXP-1941: caps reach the server only inside a register.
            if caps_changed(registration.caps.as_deref(), &device_caps(&advertised)) {
                log::info!("the device caps changed: registering again");
                registered_ok = register_device(&ctx, &device_id, &device_label, &advertised, &doctor, &device_worker, &mut registration);
            }
            match advert_transition(&advertised, &agents, &mut pending_advert) {
                AdvertStep::Keep => {}
                AdvertStep::AwaitConfirmation => log::info!(
                    "agent advertisement change observed ({advertised:?} -> {agents:?}) — awaiting confirmation"
                ),
                AdvertStep::Apply => {
                    log::info!("agent advertisement changed: {advertised:?} -> {agents:?}");
                    // EXP-485: the online frame carries neither the agent
                    // lists nor the launch defaults any more, so a changed
                    // advertisement only has to reach the devices ROW. The
                    // socket is touched ONLY when the dial decision itself
                    // flips (EXP-367 `nothing_installed`) — re-dialing for a
                    // model tweak was a pointless presence gap on every
                    // machine list.
                    let redial = advertised.nothing_installed() != agents.nothing_installed();
                    advertised = agents;
                    if redial {
                        if let Some(handle) = control.take() {
                            handle.stop();
                        }
                        control = runtime.as_ref().and_then(|runtime| {
                            dial_control(
                                runtime, &ctx, &device_id, &device_label, &advertised, &check_in, voice.as_ref(),
                            )
                        });
                    }
                    registered_ok = register_device(
                        &ctx,
                        &device_id,
                        &device_label,
                        &advertised,
                        &doctor,
                        &device_worker,
                        &mut registration,
                    );
                }
            }
        }
    }

    // --- Quit sweep (desktop parity): hang up, kill live children (their
    // supervisors end the rows), reap PTY escapees, drop the pidfile. ------
    log::info!("daemon stopping");
    // #EXP-2174: running CI jobs are cut and handed back (queued again once).
    ci_runner::stop_all(CI_STOP_WAIT);
    // #EXP-2161: the spaces save and stop beside this daemon's own sweep
    // (a service stop has one time limit); nothing is deleted.
    let members_down = members.clone().map(|members| std::thread::spawn(move || members.stop_all()));
    if let Some(proxy) = &viewer_proxy {
        proxy.stop();
    }
    if let Some(handle) = control.take() {
        handle.stop();
    }
    // #EXP-1858: a running call ends, the speech worker with it.
    if let Some(voice) = &voice {
        voice.stop();
    }
    // EXP-530: stop the shape threads before the session teardown so the
    // pipeline isn't long-polling while children die (the store stays on
    // disk — it is a cache, and the next start resumes from its offsets).
    if let Some(manager) = &sync_manager {
        manager.stop_all();
    }
    held_gone.stop();
    let live: Vec<Arc<RunningSession>> = lock_sessions(&sessions)
        .iter()
        .map(|entry| Arc::clone(&entry.session))
        .collect();
    // #EXP-1618: a stop (a reboot, a logout, an update) first pushes every
    // run's branch and uncommitted work: the machine may not come back.
    let pushed = coding::auto_push::sync_live_runs(&ctx.data_dir, Duration::from_secs(20));
    log::info!("daemon stopping: pushed {pushed} session worktree(s)");
    // EXP-1292: a daemon stop (logout, reboot, `daemon stop`) is not a person
    // ending the work — every row idles, and the next message resumes it,
    // exactly as after a crash.
    for session in &live {
        session.suspend();
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    for session in &live {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let _ = session.wait_timeout(remaining.max(Duration::from_millis(50)));
    }
    // EXP-2130: the key holder goes AFTER the runs: until here an agent still
    // works (the push above takes up to 20 s) and its last reply is sealed;
    // without a holder every card of that window was refused unencrypted.
    if let Some(enet) = &enet {
        enet.stop();
    }
    // EXP-2130: the claims of what ended are free for the next process.
    pickup.live.prune();
    let reaped = coding::reaper::reap(&ctx.data_dir);
    if reaped > 0 {
        log::info!("reaped {reaped} escaped agent processes");
    }
    // EXP-758: the 5s grace above is a bound, not a guarantee, and an engine
    // that did not finish its end sequence in time still owns a live ACP
    // child, and this process is about to stop being its parent. Same rule
    // as the startup pass: only pids this host recorded, never a sibling's.
    let orphans = coding::reaper::reap_recorded(&ctx.data_dir);
    if orphans > 0 {
        log::info!("reaped {orphans} agent process(es) that outlived their session");
    }
    // #EXP-1920: on X11 a clipboard put back after an agent's paste lives
    // in this process; the desktop's clipboard manager takes it first.
    coding::computer::before_exit();
    // EXP-781: the same scratch reclaim startup does (EXP-757), now that the
    // reaps are through and nothing this daemon owns is live. Without it a
    // repo-less run stayed resumable — its record and scratch dir outliving
    // the run — until the NEXT start swept it, which for a machine that is
    // shut down for a while is a long time. Synchronous: the process exits on
    // the next line.
    if let Some(store) = pickup.store().filter(|_| synced.ready(SWEEP_SHAPES)) {
        sweep_scratch_dirs(&ctx, open_rows_here(&store, &device_id));
    }
    if let Some(down) = members_down {
        let _ = down.join();
    }
    let _ = std::fs::remove_file(pidfile(&ctx.data_dir));
    Ok(if space { crate::space::exit_code() } else { ExitCode::SUCCESS })
}

/// One doctor pass → what the relay/registry hears, plus the report itself.
/// EXP-484: the accounts map and the usage collector both read the REPORT
/// (which binaries exist, who is signed in), so the daemon keeps the last
/// one beside the advertisement instead of re-probing for it.
fn probe_agents(ctx: &Ctx) -> (coding::AgentAdvertisement, coding::DoctorReport) {
    let settings = coding::Settings::load(&coding::Settings::default_path(&ctx.data_dir));
    let report = coding::run_doctor(&settings, &ctx.data_dir);
    let advertisement = report.agent_advertisement(&settings);
    (advertisement, report)
}

/// EXP-1232: a stored Codex login with no managed build in place → fetch
/// the pinned build now, off the loop, and re-probe when it lands (the row
/// reads `Downloading…` meanwhile). At most one fetch per process. A failed
/// fetch is retried from here on the doctor cadence once `should_fetch`
/// says the cooldown passed — `RETRY_CAP` times, then the row stays
/// `Download failed · Update` until a person acts.
fn maybe_fetch_codex(ctx: &Ctx, doctor_soon: &Arc<AtomicBool>) {
    let settings = coding::Settings::load(&coding::Settings::default_path(&ctx.data_dir));
    if !coding::managed_codex::should_fetch(&settings, &ctx.data_dir) {
        return;
    }
    let retrying = matches!(
        coding::managed_codex::state(&ctx.data_dir),
        coding::managed_codex::State::Failed(_)
    );
    let doctor_soon = Arc::clone(doctor_soon);
    let started = coding::managed_codex::fetch_in_background(ctx.data_dir.clone(), move |result| {
        match result {
            Ok(path) => log::info!("managed codex: fetched {}", path.display()),
            Err(reason) => log::warn!("managed codex: fetch failed: {reason}"),
        }
        doctor_soon.store(true, Ordering::SeqCst);
    });
    if started && retrying {
        log::info!("managed codex: retrying the failed download of the pinned build");
    } else if started {
        log::info!("managed codex: a Codex login is stored here — fetching the pinned build");
    }
}

/// What a doctor re-probe should do to the live advertisement (EXP-414).
#[derive(Debug, PartialEq)]
enum AdvertStep {
    Keep,
    AwaitConfirmation,
    Apply,
}

/// A single disagreeing probe is treated as wobble — only two CONSECUTIVE
/// probes agreeing on the same changed value tear the control channel down
/// (the stop + re-dial is a real presence gap on every machine list).
fn advert_transition(
    current: &coding::AgentAdvertisement,
    observed: &coding::AgentAdvertisement,
    pending: &mut Option<coding::AgentAdvertisement>,
) -> AdvertStep {
    if observed == current {
        *pending = None;
        return AdvertStep::Keep;
    }
    if pending.as_ref() == Some(observed) {
        *pending = None;
        return AdvertStep::Apply;
    }
    *pending = Some(observed.clone());
    AdvertStep::AwaitConfirmation
}

/// EXP-1417 + FEED-154: what the daemon's registers carry across calls.
/// #EXP-1941: the caps this daemon would register now are not the ones its
/// last register carried (None = none landed yet: the retry path has it).
fn caps_changed(registered: Option<&[String]>, now: &[String]) -> bool {
    registered.is_some_and(|registered| registered != now)
}

struct Registration {
    /// The next register is this process's LAUNCH (until one lands): the
    /// only kind that brings back a machine its owner removed.
    launch_pending: bool,
    /// The owner removed this machine in the web UI: no register until the
    /// daemon is started again.
    removed: bool,
    /// #EXP-1941: the caps the last register that landed carried.
    caps: Option<Vec<String>>,
}

impl Registration {
    fn new(launch: bool) -> Self {
        Self { launch_pending: launch, removed: false, caps: None }
    }

    fn mark_removed(&mut self) {
        if !self.removed {
            log::warn!(
                "this machine was removed from your account in Exponential — it stays removed until the daemon is started again"
            );
        }
        self.removed = true;
    }
}

/// Best-effort `devices.register` — registered even with no agents so the
/// UI can show the machine offline with a reason; a failed register must
/// never break the daemon. Returns whether the register
/// landed, so the daemon can retry a failure on the heartbeat cadence
/// (EXP-414) instead of running on a stale row until the next restart.
fn register_device(
    ctx: &Ctx,
    device_id: &str,
    device_label: &str,
    advertised: &coding::AgentAdvertisement,
    doctor: &coding::DoctorReport,
    device_worker: &flume::Sender<DeviceWork>,
    registration: &mut Registration,
) -> bool {
    // EXP-1417: removed and not a launch — the server would refuse it.
    if registration.removed && !registration.launch_pending {
        return true;
    }
    let caps = device_caps(advertised);
    // FEED-154: prove the machine key on every register; the server pins the
    // first proven key per machine id, and only its holder may share it.
    // #EXP-2161: a space is no machine of its own (never shared).
    let space = api::member_spaces::active();
    let key = if space { None } else { api::device_identity::cli_device_key(&ctx.data_dir) };
    let proof = key
        .as_ref()
        .map(|key| key.proof(&ctx.account.user_id, device_id, &coding::now_iso()));
    // EXP-481: the local defaults ride the register as a FIRST-EVER seed
    // (the server applies them only while its column is NULL); the response
    // carries the authoritative copy either way, reconciled off-loop.
    let settings = coding::Settings::load(&coding::Settings::default_path(&ctx.data_dir));
    let launch_defaults = serde_json::to_value(coding::defaults_wire(&settings))
        .expect("defaults serialize cannot fail");
    let accounts =
        if space { crate::space::host_status().accounts } else { doctor.agent_accounts_with_profiles(&settings, &ctx.data_dir, &coding::now_iso()) };
    let agent_accounts = (!accounts.is_empty())
        .then(|| serde_json::to_value(&accounts).ok())
        .flatten();
    let device_doctor =
        serde_json::to_value(coding::device_doctor::current(&settings, &ctx.data_dir, doctor)).ok();
    // #EXP-2248: the Models report, always on register.
    let models = serde_json::to_value(etalk_engine::device_models::report(&ctx.data_dir)).ok();
    let result = api::devices::register(
        &ctx.trpc,
        &api::devices::RegisterDevice {
            device_id,
            label: device_label,
            // #EXP-2365: a cloud guest (its boot helper wrote the marker
            // from MMDS) registers as kind `cloud`.
            kind: crate::cloud_guest::device_kind(),
            platform: Some(std::env::consts::OS),
            agents: &advertised.agents,
            unauthed_agents: &advertised.unauthed_agents,
            // EXP-749: the ACP-ready subset, sent even when empty.
            acp_agents: Some(&advertised.acp_agents),
            caps: &caps,
            launch_defaults: Some(&launch_defaults),
            // EXP-484 (A3): who is signed in where, straight off the last
            // doctor pass — the usage windows are a heartbeat concern (they
            // need the collector), the accounts map is not, and a
            // just-registered machine should already say "signed in as …".
            agent_accounts: agent_accounts.as_ref(),
            version: Some(crate::cli_version()),
            // EXP-1196: the readiness block, always on register.
            doctor: device_doctor.as_ref(),
            models: models.as_ref(),
            launch: registration.launch_pending,
            key: proof.as_ref(),
        },
    );
    match result {
        Ok(result) if result.removed => {
            registration.mark_removed();
            true
        }
        Ok(result) => {
            registration.launch_pending = false;
            registration.removed = false;
            registration.caps = Some(caps.clone());
            if proof.is_some() && !result.key_accepted {
                log::warn!(
                    "another account holds this machine's key in Exponential — sharing it with a team is refused until an instance admin resets the key"
                );
            }
            if result.launch_defaults.is_some() || result.launch_defaults_updated_at.is_some() {
                device_worker
                    .send(DeviceWork::ServerDefaults {
                        defaults: result.launch_defaults,
                        stamp: result.launch_defaults_updated_at,
                    })
                    .ok();
            }
            true
        }
        Err(err) => {
            // EXP-495: a 4xx is the server REJECTING this build's payload —
            // the machine will be missing from the web UI even though steer
            // presence reads online, so say that loudly; a transport error
            // stays a warning and retries.
            match &err {
                api::ApiError::Http { status: 400..=499, .. } => log::error!(
                    "devices.register rejected ({err}) — this machine will not appear in the web UI until a register succeeds (retrying on the heartbeat cadence)"
                ),
                _ => log::warn!("devices.register failed (transport error): {err}"),
            }
            false
        }
    }
}

/// EXP-367: never dial with NOTHING installed (the relay defaults an absent
/// agents list to ["claude"]). An installed-but-signed-out agent (EXP-409)
/// still dials — with an EXPLICIT empty runnable list — so the machine list
/// can say "sign in on that machine" instead of showing it offline.
fn dial_control(
    runtime: &Arc<steer::SteerRuntime>,
    ctx: &Ctx,
    device_id: &str,
    device_label: &str,
    advertised: &coding::AgentAdvertisement,
    check_in: &Arc<AtomicBool>,
    voice: Option<&crate::voice_host::VoiceHost>,
) -> Option<steer::ControlChannelHandle> {
    if advertised.nothing_installed() {
        return None;
    }
    // EXP-672: presence only — the label, the agent lists, the launch
    // defaults and the caps every start gates on reach the server through
    // `devices.register`'s persisted row.
    let device = DeviceIdentity {
        device_id: device_id.to_string(),
        device_label: device_label.to_string(),
    };
    // Non-blocking by contract: just flip the flag — the 1s loop beats.
    let check_in = Arc::clone(check_in);
    let on_check_in: steer::control_channel::CheckInFn = Arc::new(move || {
        check_in.store(true, Ordering::SeqCst);
        // EXP-1472: a new install may be waiting for its tree keys.
        coding::sealing::wake_holder();
    });
    // P2P analytics (`connStats`): the feeds this daemon serves, its views.
    steer::conn_stats::install(runtime.handle(), Arc::clone(&ctx.trpc) as _, "cli");
    let control_api: Arc<dyn ControlApi> = Arc::new(TrpcControlApi(Arc::clone(&ctx.trpc)));
    Some(steer::spawn_control_channel(
        runtime,
        device,
        control_api,
        on_check_in,
        // #EXP-1858: a ring is answered by the call host of the agents that
        // run here (non-blocking: it only queues the ring).
        match voice.cloned() {
            Some(voice) => Arc::new(move |ring: steer::control_channel::CallRing| voice.ring(ring.call_id, ring.agent_id, ring.turn)),
            None => Arc::new(|_ring| {}),
        },
        {
            let account_id = ctx.account.id.clone();
            Arc::new(move |session_id| steer::held_gone::notice(&account_id, session_id))
        },
    ))
}

/// #EXP-2138: the synced sessions of this device that are not over.
fn open_rows_here(store: &sync::store::ShapeStore, device_id: &str) -> Vec<String> {
    read_shape_rows::<SessionRow>(store, "sessions")
        .into_iter()
        .filter(|row| row.on_device(device_id) && !row.is_ended())
        .map(|row| row.id)
        .collect()
}

/// EXP-757: one pass of [`coding::scratch::sweep`], on the CALLING thread (a
/// dir walk plus a `~/.claude.json` rewrite: the startup pass runs on its own,
/// the quit pass has no next loop iteration). `keep` = [`open_rows_here`]: an
/// idle chat's registry entry is dropped when its process goes (a stop, a
/// re-claim) and only written again when it next runs, so the registry alone
/// took its dir.
fn sweep_scratch_dirs(ctx: &Ctx, keep: Vec<String>) {
    let mut live = keep;
    live.extend(registry::live_ids(&ctx.data_dir));
    // EXP-1487: an idle run (recorded, not ended) keeps its dir.
    live.extend(registry::recorded_ids(&ctx.data_dir));
    let report = coding::scratch::sweep(&ctx.data_dir, &live);
    // #EXP-1658: ended runs' team skills folders.
    let skills = coding::team_skills::sweep(&ctx.data_dir, &live);
    if skills > 0 {
        log::info!("skills sweep: removed {skills} folder(s)");
    }
    if !report.is_noop() {
        log::info!(
            "scratch sweep: removed {} run dir(s), dropped {} trust entr(y/ies), kept {} live + {} young",
            report.removed.len(),
            report.trust_dropped,
            report.kept_live,
            report.kept_young
        );
    }
}

/// EXP-229 parity, EXP-1292 semantics: the sessions a previous process of
/// this install left behind are never `ended` — the SAME row resumes from
/// its run record (a crash, a suspend whose idle report failed; a team agent
/// always idles). Only a chat whose final `ended` report never resolved
/// (its run record says so) gets that END again.
///
/// NEW-5: with `reclaim` (the daemon syncs its shapes) the rest is returned
/// instead of idled — [`DaemonHost::reconcile_rows`] re-claims them from
/// their synced rows (a mid-turn one gets a continuation turn), and the
/// heartbeat counts them live until it has. Their registry entries are
/// dropped here: a re-claimed run records itself afresh under this pid.
fn reconcile_stale_sessions(ctx: &Ctx, reclaim: bool) -> HashSet<String> {
    let stale = registry::stale_entries(&ctx.data_dir, &ctx.account.id);
    let mut reclaimed = HashSet::new();
    if stale.is_empty() {
        return reclaimed;
    }
    let trpc = Arc::clone(&ctx.trpc);
    let data_dir = ctx.data_dir.clone();
    let device_id = ctx.device_id();
    let owed_end = |id: &str| {
        coding::run_registry::get(&data_dir, id)
            .is_some_and(|record| !record.kind.is_persistent() && record.unreported_end())
    };
    let stale: Vec<registry::StaleEntry> = stale
        .into_iter()
        .filter(|entry| {
            let take = reclaim && (entry.crashed || !owed_end(&entry.id));
            if take {
                log::info!("reclaim: session {} was left behind by an earlier process — re-claiming it", entry.id);
                registry::remove(&data_dir, &entry.id);
                reclaimed.insert(entry.id.clone());
            }
            !take
        })
        .collect();
    if stale.is_empty() {
        return reclaimed;
    }
    std::thread::spawn(move || {
        for entry in stale {
            let owed_end = coding::run_registry::get(&data_dir, &entry.id).is_some_and(|record| {
                !record.kind.is_persistent() && record.unreported_end()
            });
            if entry.crashed || !owed_end {
                let result = api::session_device::report(&trpc, &entry.id, &idle_report(&device_id));
                registry::apply_end_outcome(&data_dir, &entry.id, &result);
            } else if coding::end_session(&trpc, &entry.id).is_ok() {
                // The end observer applied the outcome to the registry.
                coding::run_registry::update(&data_dir, &entry.id, |record| {
                    record.set_unreported_end(false);
                    true
                });
            }
        }
    });
    reclaimed
}

// ---------------------------------------------------------------------------
// EXP-1005: the account-rotation wall beat
// ---------------------------------------------------------------------------

/// How often the loop reads its live runs' usage walls. The switch itself
/// waits for the turn slot, so a finer beat would buy nothing.
const ROTATION_BEAT: Duration = Duration::from_secs(5);

/// One live run's wall in the rotation's vocabulary — `None` unless the
/// wall is a rate limit or (EXP-1532) a signed-out login. `account` = the run registry's recorded login (a
/// legacy record names none); no record at all is a run a switch could not
/// resume (a repo-less scratch run with a record rotates, EXP-1292).
fn walled_run(
    session_id: &str,
    worktree: &Path,
    agent: coding::CodingAgent,
    blocked: &steer::SessionBlocked,
    record: Option<&coding::run_registry::RunRecord>,
    idle: bool,
) -> Option<coding::account_rotation::WalledRun> {
    coding::account_rotation::rotation_wall(&blocked.kind).then(|| coding::account_rotation::WalledRun {
        session_id: session_id.to_string(),
        chain_key: worktree.to_string_lossy().into_owned(),
        agent,
        account: coding::profile_id(record.and_then(|record| record.account()).as_deref()),
        model: record
            .map(|record| record.model.trim().to_string())
            .filter(|model| !model.is_empty()),
        window: blocked.window.clone(),
        resets_at_ms: blocked
            .resets_at
            .as_deref()
            .and_then(coding::agent_accounts::unix_millis_from_iso),
        idle,
        unrecorded: record.is_none(),
        team_id: record.map(|record| record.team_id.clone()).unwrap_or_default(),
        allowed: Vec::new(),
    })
}

/// The log-once key of a hold: its variant, never its timestamps (a
/// cooldown's `until_ms` does not move, but a re-parked wait's does).
fn hold_key(hold: &coding::account_rotation::Hold) -> &'static str {
    use coding::account_rotation::Hold;
    match hold {
        Hold::Off => "off",
        Hold::AgentNeverRotates => "agent_never_rotates",
        Hold::NoRecord => "no_record",
        Hold::MidTurn => "mid_turn",
        Hold::CoolingDown { .. } => "cooling_down",
        Hold::Capped => "capped",
        Hold::WaitingForReset { .. } => "waiting_for_reset",
        Hold::RetryingSwitch { .. } => "retrying_switch",
    }
}

/// Which hold each walled session was last logged under, so a hold is
/// logged once per change instead of every beat.
#[derive(Default)]
struct HoldLog(HashMap<String, &'static str>);

impl HoldLog {
    /// Record `key` for `session_id`; `true` = it changed (log it).
    fn changed(&mut self, session_id: &str, key: &'static str) -> bool {
        self.0.insert(session_id.to_string(), key) != Some(key)
    }

    fn clear(&mut self, session_id: &str) {
        self.0.remove(session_id);
    }

    /// Forget sessions no longer walled.
    fn retain(&mut self, walled: &HashSet<String>) {
        self.0.retain(|session_id, _| walled.contains(session_id));
    }
}

/// The daemon's half of EXP-1005: every [`ROTATION_BEAT`] it reads each live
/// run's wall, asks the ONE [`coding::account_rotation::RotationTracker`]
/// what to do, and — on a probe — spends the forced usage read OFF the loop
/// (one HTTPS GET per profile), then switches the run ([`switch_account`]:
/// the SAME row re-spawned natively under the target, EXP-1292) or parks it.
/// EXP-1107: ONE read per AGENT per beat, every walled run of that agent
/// decided off it (`plan_beat` / `decide_batch`); a switch that fails or is
/// skipped is undone (`undo_switch`).
struct RotationHost {
    ctx: Arc<Ctx>,
    sessions: Sessions,
    /// EXP-1292: a switch relaunches through the pickup's collaborators and
    /// holds the session in its in-flight set, so the pass never acts on it
    /// mid-switch.
    pickup: Arc<DaemonPickup>,
    tracker: Arc<Mutex<coding::account_rotation::RotationTracker>>,
    /// The agents with a probe batch (and its switches) in flight: never
    /// probed twice, their chains kept in the tracker while a switch has
    /// ended the old run but not yet registered the new one.
    inflight: Arc<Mutex<coding::account_rotation::InflightProbes>>,
    holds: HoldLog,
    last_beat: Instant,
}

impl RotationHost {
    fn tick(&mut self, doctor: &coding::DoctorReport) {
        if self.last_beat.elapsed() < ROTATION_BEAT {
            return;
        }
        self.last_beat = Instant::now();
        self.beat(doctor);
    }

    fn beat(&mut self, doctor: &coding::DoctorReport) {
        let (live_chains, candidates) = {
            let guard = lock_sessions(&self.sessions);
            let live_chains: Vec<String> = guard
                .iter()
                .map(|live| live.session.worktree.to_string_lossy().into_owned())
                .collect();
            let candidates: Vec<_> = guard
                .iter()
                .filter(|live| !live.session.is_done())
                .filter_map(|live| {
                    let blocked = live.session.blocked()?;
                    Some((
                        live.session.session_id.clone(),
                        live.session.worktree.clone(),
                        live.session.coding_agent(),
                        blocked,
                        live.session.is_idle(),
                    ))
                })
                .collect();
            (live_chains, candidates)
        };
        let now_ms = chrono::Utc::now().timestamp_millis();
        let inflight = lock_or_recover(&self.inflight).clone();
        let mut keep = live_chains;
        keep.extend(inflight.chains());
        // Grace-based: a chain between an ended row and its resumed
        // successor keeps its cooldown and cap (see `CHAIN_GRACE_MS`).
        lock_or_recover(&self.tracker).retain_chains(&keep, now_ms);

        let walled: Vec<_> = candidates
            .into_iter()
            .filter_map(|(session_id, worktree, agent, blocked, idle)| {
                let record = coding::run_registry::get(&self.ctx.data_dir, &session_id);
                walled_run(&session_id, &worktree, agent, &blocked, record.as_ref(), idle)
            })
            .collect();
        self.holds
            .retain(&walled.iter().map(|run| run.session_id.clone()).collect());
        // An agent whose batch is in flight is decided again once it lands.
        let walled: Vec<_> = walled.into_iter().filter(|run| !inflight.busy(run.agent)).collect();
        if walled.is_empty() {
            return;
        }
        // Re-read at beat time: the toggle moves at runtime (remote_admin).
        let settings = coding::Settings::load(&coding::Settings::default_path(&self.ctx.data_dir));
        let plan = lock_or_recover(&self.tracker).plan_beat(walled, settings.auto_rotate_accounts, now_ms);
        for (run, hold) in plan.holds {
            if self.holds.changed(&run.session_id, hold_key(&hold)) {
                log::info!(
                    "account rotation [{}]: walled on {} ({}), holding: {hold:?}",
                    run.session_id,
                    run.account,
                    run.window
                );
            }
        }
        for batch in plan.probes {
            let Some(claim) = coding::account_rotation::InflightProbes::claim_guarded(&self.inflight, &batch) else {
                continue;
            };
            for run in &batch.runs {
                self.holds.clear(&run.session_id);
            }
            self.spawn_probe(batch, claim, doctor.clone(), settings.clone());
        }
    }

    /// ONE forced read of `batch.agent`'s profiles, however many of its
    /// runs are walled, then every run decided off it and switched in turn.
    fn spawn_probe(
        &self,
        batch: coding::account_rotation::ProbeBatch,
        claim: coding::account_rotation::InflightClaim,
        doctor: coding::DoctorReport,
        settings: coding::Settings,
    ) {
        let ctx = Arc::clone(&self.ctx);
        let pickup = Arc::clone(&self.pickup);
        let tracker = Arc::clone(&self.tracker);
        std::thread::spawn(move || {
            // Releases the agent however this thread ends — a panicking
            // probe included, not only the normal path below.
            let _claim = claim;
            let ids: Vec<&str> = batch.runs.iter().map(|run| run.session_id.as_str()).collect();
            log::info!(
                "account rotation [{}]: {} run(s) walled between turns — reading every {} profile's usage once",
                ids.join(", "),
                batch.runs.len(),
                batch.agent.id()
            );
            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_secs())
                .unwrap_or(0);
            let profiles =
                coding::agent_usage::collect_now(batch.agent, &ctx.data_dir, &settings, &doctor, now_secs);
            let now_ms = chrono::Utc::now().timestamp_millis();
            let decisions = {
                let mut tracker = lock_or_recover(&tracker);
                // #EXP-2593: each run's team rotation accounts, once per team.
                let runs = coding::account_rotation::with_team_allowlists(&batch.runs, |team| {
                    api::teams::teams_get_rotation_accounts(&ctx.trpc, team)
                        .map_err(|err| log::warn!("account rotation: rotation accounts for {team} unavailable: {err}"))
                        .ok()
                });
                let decisions = tracker.decide_batch(&runs, &profiles, now_ms);
                // The decisions counted: written before they act, so a
                // re-exec in the middle of a switch still remembers them.
                tracker.save(&ctx.data_dir, now_ms);
                decisions
            };
            for (run, decision) in batch.runs.iter().zip(decisions) {
                let switched = act_on_rotation(&pickup, run, decision);
                if !switched {
                    // EXP-1107: a switch refused before it began spends
                    // neither the cap nor the cooldown; the chain retries
                    // after the short spacing.
                    let mut tracker = lock_or_recover(&tracker);
                    let now = chrono::Utc::now().timestamp_millis();
                    tracker.undo_switch(&run.chain_key, now_ms, now);
                    tracker.save(&ctx.data_dir, now);
                }
            }
        });
    }
}

/// Act on one rotation decision for `run`. `false` = a switch refused
/// before it began (an attempt already holds the run, or the agent started a
/// turn): the caller undoes the rotation the tracker counted. A wait, a
/// switch made, or a switch that FAILED (no local record, the run did not
/// stop in time, a launch error) is `true` — like the desktop's, a failure
/// keeps its count and the cooldown spaces the retry, rather than a forced
/// probe of every profile every beat for a run that can never resume.
fn act_on_rotation(
    pickup: &DaemonPickup,
    run: &coding::account_rotation::WalledRun,
    decision: coding::account_rotation::Decision,
) -> bool {
    match decision {
        coding::account_rotation::Decision::Switch {
            target,
            target_name,
            prompt,
        } => {
            log::info!(
                "account rotation [{}]: switching {} -> {target} ({target_name})",
                run.session_id,
                run.account
            );
            match switch_account(pickup, &run.session_id, target, prompt) {
                Ok(()) => true,
                Err(err) if err.is::<SwitchBusy>() => {
                    log::warn!(
                        "account rotation [{}]: switch refused — the agent is working or another attempt holds it; retrying soon",
                        run.session_id
                    );
                    false
                }
                Err(err) => {
                    log::warn!("account rotation [{}]: switch failed: {err:#}", run.session_id);
                    true
                }
            }
        }
        coding::account_rotation::Decision::Wait { until_ms } => {
            log::info!(
                "account rotation [{}]: no profile has headroom — waiting until {until_ms}",
                run.session_id
            );
            true
        }
    }
}

fn lock_or_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

// ---------------------------------------------------------------------------
// Live sessions
// ---------------------------------------------------------------------------

/// EXP-862 — the logins the runs this daemon hosts are using right now, as
/// `(agent, profile id)` pairs (`agent_profile_remove` and, EXP-1137,
/// `agent_profile_sign_out` refuse to pull one out from under a live run).
/// The live row does not carry the account, the run RECORD does
/// (`runs.json`), so the live ids resolve through the registry — ONE load for
/// the whole pass (`run_registry::all`), never one parse per session. Order
/// follows `session_ids`; unknown ids are skipped, and so is a legacy record
/// that ran on the retired ambient login (it holds no profile). Mirrored by
/// the IDE's `device_sync::live_run_accounts`.
fn live_run_accounts(
    data_dir: &Path,
    session_ids: &[String],
) -> Vec<(coding::CodingAgent, String, String)> {
    let records = coding::run_registry::all(data_dir);
    session_ids
        .iter()
        .filter_map(|id| records.iter().find(|record| record.session_id == *id))
        .filter_map(|record| Some((record.agent, record.account()?, record.session_id.clone())))
        .collect()
}

/// A mid-turn account switch, refused: typed so the rotation can tell it
/// (retry soon, nothing spent) from a switch that failed.
#[derive(Debug)]
struct SwitchBusy {
    session_id: String,
}

impl std::fmt::Display for SwitchBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The ×4 sentence (`SessionAccountSwitch.REASON_BUSY`), so the log says
        // exactly what the requester's own disabled row says.
        write!(
            f,
            "account switch for {} refused — \
             The agent is working — switching waits for the turn to finish.",
            self.session_id
        )
    }
}

impl std::error::Error for SwitchBusy {}

/// EXP-849/EXP-1005 — move a live, IDLE session onto another account
/// through THE switch ([`coding::pickup::switch_session`], the same one a
/// person's `sessions.send{sessionId, account}` takes): the engine is
/// SUSPENDED (its row idles, its workspace — a scratch dir too — stays) and
/// the SAME row's agent CLI re-spawned natively under `target`, `prompt`
/// (the rotation's note) as the seed turn. The session stays in the
/// pickup's in-flight set throughout.
///
/// `Err(SwitchBusy)` = refused before anything moved (mid-turn, or an attempt
/// already holds the session); any other error is a switch that FAILED.
fn switch_account(
    pickup: &DaemonPickup,
    session_id: &str,
    target: String,
    prompt: String,
) -> anyhow::Result<()> {
    let busy = || SwitchBusy { session_id: session_id.to_string() };
    let Some(_in_flight) = pickup.begin(session_id) else {
        return Err(busy().into());
    };
    let row = pickup
        .store()
        .and_then(|store| session_row(&store, session_id))
        .ok_or_else(|| anyhow::anyhow!("session {session_id} is not synced on this device"))?;
    match coding::pickup::switch_session(&row, &target, Some(&prompt), &[], &pickup.deps()) {
        Ok(coding::pickup::Switched::Moved | coding::pickup::Switched::AlreadyOn) => Ok(()),
        Ok(coding::pickup::Switched::Refused(reason)) => {
            anyhow::bail!("account switch for {session_id} refused: {reason}")
        }
        Err(coding::pickup::SwitchError::Busy) => Err(busy().into()),
        Err(coding::pickup::SwitchError::Failed(reason)) => anyhow::bail!(reason),
    }
}

/// EXP-758 (EXP-478): register a launched run, THEN release its launch gate.
/// The ORDER is the point: a prune builds its `held` set from the
/// live-session list, so one arriving between the launch and this push sees
/// a branch with no unique commits and no live session and removes the
/// worktree under a run that just started. The gate covers exactly that
/// window, and this is where it ends (desktop parity: `ui/src/coding_flow.rs`
/// inserts into `LocalSessions`, then drops).
fn register_session(sessions: &Sessions, live: LiveSession) {
    let session = Arc::clone(&live.session);
    lock_sessions(sessions).push(live);
    session.release_launch_hold();
}

// ---------------------------------------------------------------------------
// EXP-481: the device-state worker — one background thread that converges
// the server-authoritative launch defaults, executes pulled worktree
// commands, and reports the worktree inventory. Serialized by design (one
// prune at a time); the 1s daemon loop only ever SENDS to it.
// ---------------------------------------------------------------------------

/// Work the daemon loop hands the device worker.
enum DeviceWork {
    /// The server copy of the launch defaults was observed (register
    /// response / heartbeat stamp mismatch) — reconcile against it.
    ServerDefaults {
        defaults: Option<serde_json::Value>,
        stamp: Option<String>,
    },
    /// No fresh server copy this cycle — still detect + push local edits
    /// (hand-edited settings.json, marker left dirty by an offline push).
    ReconcileLocal,
    /// Pending commands pulled off a heartbeat. Redelivery until completed
    /// is the server's idempotency model — repeats are expected and safe.
    Commands(Vec<api::devices::PendingCommand>),
    /// Re-scan the worktrees and report when the fingerprint moved.
    ReportWorktrees,
}

#[allow(clippy::too_many_arguments)]
fn spawn_device_worker(
    ctx: Arc<Ctx>,
    sessions: Sessions,
    device_id: String,
    agent_status: coding::usage_worker::UsageWorker,
    doctor_soon: Arc<AtomicBool>,
    update_now: Arc<AtomicBool>,
    // EXP-484: `agent_login` runs on its own thread (a PTY that lives for
    // minutes must not block this worker) — the set is what makes a
    // REDELIVERED command id a no-op instead of a second sign-in. An
    // `agent_update` (minutes of download) claims the same set, and the
    // loop's self-update restart holds while it is non-empty.
    logins_inflight: Arc<Mutex<HashSet<String>>>,
    // The loop's beat-now flag, raised after a usage refresh landed.
    check_in: Arc<AtomicBool>,
) -> flume::Sender<DeviceWork> {
    let (tx, rx) = flume::unbounded::<DeviceWork>();
    std::thread::spawn(move || {
        let mut last_inventory_fp: Option<u64> = None;
        // EXP-765: where a live login's requester drops the authorization
        // code claude's browser page showed (one slot per agent).
        // EXP-1626: and the live runs a cancel can reach.
        let login_codes = crate::agent_login_host::CodeInbox::default();
        while let Ok(work) = rx.recv() {
            match work {
                DeviceWork::ServerDefaults { defaults, stamp } => {
                    reconcile_defaults(&ctx, &device_id, defaults.as_ref(), stamp.as_deref());
                }
                DeviceWork::ReconcileLocal => {
                    let settings_path = coding::Settings::default_path(&ctx.data_dir);
                    let marker = coding::read_marker(&settings_path, &device_id);
                    // Without a fresh server observation, pretend the server
                    // is unchanged — reconcile() then pushes only for local
                    // edits (dirty marker / fingerprint drift) or the
                    // first-ever seed.
                    reconcile_defaults_with(
                        &ctx,
                        &device_id,
                        None,
                        marker.synced_at.clone().as_deref(),
                        marker.synced_at.is_some(),
                    );
                }
                DeviceWork::Commands(commands) => {
                    for command in commands {
                        run_device_command(
                            &ctx,
                            &sessions,
                            &command,
                            &logins_inflight,
                            &login_codes,
                            &doctor_soon,
                            &CommandSlots {
                                agent_status: &agent_status,
                                update_now: &update_now,
                                check_in: &check_in,
                            },
                        );
                    }
                    report_worktrees(&ctx, &sessions, &device_id, &mut last_inventory_fp);
                }
                DeviceWork::ReportWorktrees => {
                    report_worktrees(&ctx, &sessions, &device_id, &mut last_inventory_fp);
                }
            }
        }
    });
    tx
}

/// #FEED-211: start a collection pass on the usage worker's own thread
/// (none while one is in flight). EXP-1158: `then_beat` = the loop's check-in,
/// raised once the pass landed (a session change waits for the fresh pass).
fn start_agent_status(
    worker: &coding::usage_worker::UsageWorker,
    ctx: &Arc<Ctx>,
    report: &coding::DoctorReport,
    then_beat: Option<&Arc<AtomicBool>>,
) {
    // #EXP-2161: a space reports its host's collection, never its own.
    if api::member_spaces::active() {
        if let Some(flag) = then_beat {
            flag.store(true, Ordering::SeqCst);
        }
        return;
    }
    let data_dir = ctx.data_dir.clone();
    let report = report.clone();
    let then_beat = then_beat.map(Arc::clone);
    worker.start(
        move || {
            let settings = coding::Settings::load(&coding::Settings::default_path(&data_dir));
            coding::collect_if_due(&data_dir, &settings, &report, coding::run_registry::now_secs())
        },
        move |_| {
            if let Some(flag) = then_beat {
                flag.store(true, Ordering::SeqCst);
            }
        },
    );
}

/// EXP-792: the worker-owned slots a command may write (the forced usage
/// refresh fills the status slot).
struct CommandSlots<'a> {
    agent_status: &'a coding::usage_worker::UsageWorker,
    /// FEED-36: `update_now` sets it after ending the live sessions.
    update_now: &'a Arc<AtomicBool>,
    /// #FEED-211: a usage refresh that landed beats at once.
    check_in: &'a Arc<AtomicBool>,
}

/// Reconcile against an OBSERVED server copy.
fn reconcile_defaults(
    ctx: &Ctx,
    device_id: &str,
    server_defaults: Option<&serde_json::Value>,
    server_stamp: Option<&str>,
) {
    reconcile_defaults_with(
        ctx,
        device_id,
        server_defaults,
        server_stamp,
        server_defaults.is_some(),
    );
}

fn reconcile_defaults_with(
    ctx: &Ctx,
    device_id: &str,
    server_defaults: Option<&serde_json::Value>,
    server_stamp: Option<&str>,
    server_has_defaults: bool,
) {
    let settings_path = coding::Settings::default_path(&ctx.data_dir);
    // #EXP-1899: before the server's copy is applied and after: whatever
    // moved the switch (that copy, a hand-edited file), its grants follow.
    watch_computer_switch(&settings_path);
    // #FEED-164 TWINS UPGRADE: an old twin pick becomes its connector id
    // first, so the reconcile below pushes it.
    if coding::upgrade_display_pick(&settings_path) {
        coding::computer::set_work_display(coding::Settings::load(&settings_path).computer_use_display_id);
    }
    let settings = coding::Settings::load(&settings_path);
    let fingerprint = coding::defaults_fingerprint(&settings);
    let marker = coding::read_marker(&settings_path, device_id);
    match coding::reconcile(&marker, &fingerprint, server_stamp, server_has_defaults) {
        coding::ReconcileAction::Noop => {}
        coding::ReconcileAction::ApplyServer => match server_defaults {
            Some(value) => apply_server_defaults(ctx, device_id, value, server_stamp),
            // The stamp moved but no copy rode along (row recreated with a
            // NULL column) — seed it back with a CAS-guarded push.
            None => push_local_defaults(ctx, device_id, &settings, &marker),
        },
        coding::ReconcileAction::PushLocal => {
            push_local_defaults(ctx, device_id, &settings, &marker)
        }
    }
    watch_computer_switch(&settings_path);
}

/// #EXP-1899: act on a move of THIS device's Computer use switch as its
/// settings file reads now: on = ask this machine's permissions now, not in
/// the middle of a run; off = end every grant, stop the calls in flight and
/// give the person their input back. Once per move, whoever wrote the file.
fn watch_computer_switch(settings_path: &std::path::Path) {
    static WATCH: Mutex<coding::ComputerSwitchWatch> =
        Mutex::new(coding::ComputerSwitchWatch::new());
    let settings = coding::Settings::load(settings_path);
    // #EXP-1918: the Work screen follows the file the same way (the app of
    // this machine saves it too; the server's copy used to be the only
    // reconcile that set it). NEW-59: the computer hub reads it from here.
    coding::computer::set_work_display(settings.computer_use_display_id);
    let moved = WATCH.lock().unwrap().observe(settings.computer_use);
    match moved {
        Some(coding::ComputerSwitchMove::On) => coding::computer::prepare_in_background(),
        Some(coding::ComputerSwitchMove::Off) => {
            std::thread::spawn(coding::computer::shutdown);
        }
        None => {}
    }
}

fn apply_server_defaults(
    ctx: &Ctx,
    device_id: &str,
    value: &serde_json::Value,
    stamp: Option<&str>,
) {
    let settings_path = coding::Settings::default_path(&ctx.data_dir);
    let patch: coding::DefaultsPatch = match serde_json::from_value(value.clone()) {
        Ok(patch) => patch,
        Err(err) => {
            log::warn!("launch defaults: unparsable server copy ignored: {err}");
            return;
        }
    };
    let mut settings = coding::Settings::load(&settings_path);
    let changed = coding::apply_defaults_patch(&mut settings, &patch);
    // NEW-59: the computer hub reads the Work screen from here.
    coding::computer::set_work_display(settings.computer_use_display_id.clone());
    if changed {
        if let Err(err) = settings.save(&settings_path) {
            log::warn!("launch defaults: save failed: {err}");
            return;
        }
        log::info!("launch defaults: applied the server copy");
        // #EXP-1899: the switch's move is acted on by the caller's watch
        // (`watch_computer_switch`), whatever wrote the settings.
    }
    // Clamped/invalid fields are deliberately NOT pushed back (ping-pong);
    // recording the stamp stops a re-apply loop either way. #FEED-161
    // UPGRADE: a Work screen pick the row never carried queues a push.
    let marker = coding::SyncMarker {
        synced_at: stamp.map(str::to_string),
        dirty: coding::display_push_pending(&settings),
        hash: Some(coding::defaults_fingerprint(&settings)),
    };
    if let Err(err) = coding::write_marker(&settings_path, device_id, &marker) {
        log::debug!("launch defaults: marker write failed: {err}");
    }
}

fn push_local_defaults(
    ctx: &Ctx,
    device_id: &str,
    settings: &coding::Settings,
    marker: &coding::SyncMarker,
) {
    let settings_path = coding::Settings::default_path(&ctx.data_dir);
    let wire = serde_json::to_value(coding::defaults_wire(settings))
        .expect("defaults serialize cannot fail");
    // #EXP-2161: a space's defaults are the host's and the member's, not its own.
    if api::member_spaces::active() {
        return;
    }
    let expected = api::devices::ExpectedStamp::Expect(marker.synced_at.as_deref());
    match api::devices::set_launch_defaults(&ctx.trpc, device_id, &wire, expected) {
        Ok(result) if result.conflict => {
            // Server wins the offline-concurrent race — adopt its copy.
            log::info!("launch defaults: push conflicted — adopting the server copy");
            if let Some(value) = result.launch_defaults.as_ref() {
                apply_server_defaults(
                    ctx,
                    device_id,
                    value,
                    result.launch_defaults_updated_at.as_deref(),
                );
            }
        }
        Ok(result) => {
            let marker = coding::SyncMarker {
                synced_at: result.launch_defaults_updated_at,
                dirty: false,
                hash: Some(coding::defaults_fingerprint(settings)),
            };
            if let Err(err) = coding::write_marker(&settings_path, device_id, &marker) {
                log::debug!("launch defaults: marker write failed: {err}");
            }
            // #FEED-161: the row carries this device's Work screen now.
            if let Err(err) = coding::mark_display_pushed(&settings_path) {
                log::debug!("launch defaults: pushed-flag save failed: {err}");
            }
        }
        Err(err) => {
            // Offline / transport error: queue the retry (next heartbeat's
            // ReconcileLocal picks the dirty flag up).
            log::debug!("launch defaults: push failed ({err}) — queued");
            let marker = coding::SyncMarker {
                dirty: true,
                hash: marker.hash.clone(),
                synced_at: marker.synced_at.clone(),
            };
            let _ = coding::write_marker(&settings_path, device_id, &marker);
        }
    }
}

/// Execute one pulled command and report its outcome. `ok: false` from
/// completeCommand means a redelivered duplicate raced us — fine.
fn run_device_command(
    ctx: &Arc<Ctx>,
    sessions: &Sessions,
    command: &api::devices::PendingCommand,
    logins_inflight: &Arc<Mutex<HashSet<String>>>,
    login_codes: &crate::agent_login_host::CodeInbox,
    doctor_soon: &Arc<AtomicBool>,
    slots: &CommandSlots<'_>,
) {
    let settings = coding::Settings::load(&coding::Settings::default_path(&ctx.data_dir));
    let (ok, message) = match command.kind.as_str() {
        // #EXP-2161: a space keys its trees and nothing else on command: no
        // sign-in, removal, update, CI or forge job of the machine.
        other if api::member_spaces::active() && other != "tree_key" => {
            (false, "Not available in a member's space.".to_string())
        }
        // EXP-484: a sign-in on this machine, requested from anywhere. The
        // PTY lives for minutes, so the host owns its own thread and its own
        // completion — this arm never falls through to the one below.
        "agent_login" => {
            crate::agent_login_host::run(
                ctx,
                settings,
                command.clone(),
                Arc::clone(logins_inflight),
                Arc::clone(login_codes),
                Arc::clone(doctor_soon),
            );
            return;
        }
        // EXP-765: the code for the login above — typed into its PTY and
        // completed on the spot, by the host that owns the slot.
        "agent_login_code" => {
            crate::agent_login_host::enter_code(ctx, command, login_codes);
            return;
        }
        // EXP-1626: the requester closed its sign-in dialog — stop that run.
        "agent_login_cancel" => {
            crate::agent_login_host::cancel(ctx, command, login_codes);
            return;
        }
        // EXP-792: force one agent's usage re-read past the shared TTL
        // (never past the 429 floor — a hot refusal names when).
        // #FEED-211: on its OWN thread, completing itself — a refresh that
        // waits out a lock or a timeout must not hold the commands queued
        // behind it. The claim set makes a redelivered id a no-op.
        "agent_usage_refresh" => {
            let agent = command.payload["agent"].as_str().unwrap_or_default();
            let profile = command.payload["profileId"].as_str().unwrap_or_default().to_string();
            match coding::CodingAgent::parse(agent) {
                None => (false, "Malformed command payload.".to_string()),
                Some(agent) => {
                    {
                        let Ok(mut guard) = logins_inflight.lock() else {
                            return;
                        };
                        if !guard.insert(command.id.clone()) {
                            return;
                        }
                    }
                    let ctx = Arc::clone(ctx);
                    let command_id = command.id.clone();
                    let claimed = Arc::clone(logins_inflight);
                    let usage = slots.agent_status.clone();
                    let check_in = Arc::clone(slots.check_in);
                    let spawned = std::thread::Builder::new()
                        .name("exp-usage-refresh".to_string())
                        .spawn(move || {
                            let report = coding::run_doctor(&settings, &ctx.data_dir);
                            // EXP-808: every account PROFILE refreshes, not
                            // just the device's default one.
                            let (ok, message) = match coding::force_collect(
                                &ctx.data_dir,
                                &settings,
                                &report,
                                agent,
                                &profile,
                                coding::run_registry::now_secs(),
                            ) {
                                Ok(payload) => {
                                    usage.publish(payload);
                                    check_in.store(true, Ordering::SeqCst);
                                    (true, format!("Refreshed {} usage.", agent.id()))
                                }
                                Err(until) => (
                                    false,
                                    format!(
                                        "{} is rate-limited; try again after {}.",
                                        agent.id(),
                                        coding::agent_accounts::iso_from_unix_secs(until as i64)
                                            .unwrap_or_else(|| until.to_string())
                                    ),
                                ),
                            };
                            if let Err(err) =
                                api::devices::complete_command(&ctx.trpc, &command_id, ok, Some(&message))
                            {
                                log::debug!("completeCommand failed (redelivery will retry): {err}");
                            }
                            if let Ok(mut guard) = claimed.lock() {
                                guard.remove(&command_id);
                            }
                        });
                    if spawned.is_err() {
                        if let Ok(mut guard) = logins_inflight.lock() {
                            guard.remove(&command.id);
                        }
                        (false, "This machine could not start the usage refresh.".to_string())
                    } else {
                        return;
                    }
                }
            }
        }
        // #EXP-2372 (cloud-device.json ZERO-SETUP ONBOARDING): clone the
        // starter repository into the trunk path a session start uses (an
        // empty one gets its first commit). Long-running: its OWN thread,
        // completing itself (done or failed, either is the server's `cloned`);
        // the claim set makes a redelivered id a no-op.
        "repo_clone" => match coding::RepoCloneRequest::from_payload(&command.payload) {
            None => (false, "Malformed command payload.".to_string()),
            Some(req) => {
                {
                    let Ok(mut guard) = logins_inflight.lock() else {
                        return;
                    };
                    if !guard.insert(command.id.clone()) {
                        return;
                    }
                }
                let ctx = Arc::clone(ctx);
                let command_id = command.id.clone();
                let claimed = Arc::clone(logins_inflight);
                let repos_root = settings.repos_root_path();
                let spawned = std::thread::Builder::new().name("exp-repo-clone".to_string()).spawn(move || {
                    let (ok, message) = match coding::clone_repository(&ctx.trpc, &repos_root, &req) {
                        Ok(_) => (true, format!("Cloned {}.", req.full_name)),
                        Err(err) => (false, format!("Could not clone {}: {err}", req.full_name)),
                    };
                    if let Err(err) = api::devices::complete_command(&ctx.trpc, &command_id, ok, Some(&message)) {
                        log::debug!("completeCommand failed (redelivery will retry): {err}");
                    }
                    if let Ok(mut guard) = claimed.lock() {
                        guard.remove(&command_id);
                    }
                });
                if spawned.is_err() {
                    if let Ok(mut guard) = logins_inflight.lock() {
                        guard.remove(&command.id);
                    }
                    (false, "This machine could not start the clone.".to_string())
                } else {
                    return;
                }
            }
        },
        // EXP-862 — "remove account": delete this machine's copy of a login
        // (the profile dir, credentials included, and its index row). The
        // ACCOUNT is untouched — never `codex logout`, which revokes it
        // server-wide — and nothing leaves the machine. An account a live run
        // here is using is refused.
        //
        // EXP-1137 — "sign out": the same guard, and the login's credential
        // goes the agent's own way while its row stays.
        //
        // Both raise `doctor_soon`: the login's row in the cached report is
        // stale the moment it signs out, and the advertisement (runnable
        // agents) follows the fresh check on the next loop turn.
        kind @ ("agent_profile_remove" | "agent_profile_sign_out") => {
            let agent = command.payload["agent"].as_str().unwrap_or_default();
            let profile = command.payload["profileId"].as_str().unwrap_or_default();
            match coding::CodingAgent::parse(agent) {
                None => (false, "Malformed command payload.".to_string()),
                Some(agent) => {
                    let report = coding::run_doctor(&settings, &ctx.data_dir);
                    // The accounts the runs THIS daemon hosts are on: the
                    // live row does not carry one, its run record does. The
                    // ids are copied out under the sessions lock and the
                    // registry read AFTER it is released — one `runs.json`
                    // load, never a file parse per session with the mutex
                    // held.
                    let live_ids: Vec<String> = lock_sessions(sessions)
                        .iter()
                        .filter(|live| !live.session.is_done())
                        .map(|live| live.session.session_id.clone())
                        .collect();
                    let live_accounts = live_run_accounts(&ctx.data_dir, &live_ids);
                    let now = coding::run_registry::now_secs();
                    let (outcome, done) = if kind == "agent_profile_remove" {
                        (
                            coding::agent_usage::remove_profile(
                                &ctx.data_dir,
                                &settings,
                                &report,
                                agent,
                                profile,
                                &live_accounts,
                                now,
                            ),
                            format!("The {} account was removed from this machine.", agent.id()),
                        )
                    } else {
                        (
                            coding::agent_usage::sign_out_profile(
                                &ctx.data_dir,
                                &settings,
                                &report,
                                agent,
                                profile,
                                &live_accounts,
                                now,
                            ),
                            format!("The {} account was signed out on this machine.", agent.id()),
                        )
                    };
                    match outcome {
                        Ok((payload, _)) => {
                            slots.agent_status.publish(payload);
                            doctor_soon.store(true, Ordering::SeqCst);
                            (true, done)
                        }
                        Err(error) => (false, error),
                    }
                }
            }
        }
        // #EXP-1628: the Update click asks first; the server turns a
        // refusal into the clients' error toast (and withdraws the flag).
        "update_check" => super::update::update_check_answer(super::update::check_only()),
        // #EXP-2248: a model command (device-models.json `commands`), run
        // against this device's report now; refusals carry their sentence.
        kind if etalk::device_models::action_of(kind).is_some() => {
            let action = etalk::device_models::action_of(kind).unwrap_or_default();
            match command.payload["modelId"].as_str().filter(|id| !id.is_empty()) {
                None => (false, "Malformed command payload.".to_string()),
                Some(model_id) => {
                    let report = etalk_engine::device_models::report(&ctx.data_dir);
                    match etalk_engine::device_models::run(&ctx.data_dir, action, model_id, &report) {
                        Ok(done) => (true, done),
                        Err(refused) => (false, refused),
                    }
                }
            }
        }
        // FEED-36: the web's "Update now" — the loop applies the update at
        // once. EXP-1489: the restart suspends the live sessions only once a
        // new build is installed, and the new process continues every run
        // it cut mid-turn.
        "update_now" => {
            let live = lock_sessions(sessions).iter().filter(|live| !live.session.is_done()).count();
            slots.update_now.store(true, Ordering::SeqCst);
            if live == 0 {
                (true, "Restarting on the new version.".to_string())
            } else {
                (
                    true,
                    format!("Restarting on the new version; {live} live session(s) continue after the restart."),
                )
            }
        }
        // The agent CLI's own self-updater, requested from the device
        // settings dialog (the FEED-36 twin for claude/codex). Minutes of
        // download, so it owns its own thread and its own completion like a
        // sign-in does — and the same claim set, since the pending row rides
        // every heartbeat until `completeCommand` lands and a second pull
        // must not start a second updater. Live sessions keep running (the
        // binary they hold stays mapped); the doctor re-probes right after
        // so the next beat's `agent_accounts.<agent>.version` moves.
        // #EXP-1617: one CI job; its own thread claims, runs and finishes it.
        // #EXP-2174: the runner crate the desktop app shares; a server keeps
        // its jobs unhidden (only Linux desktops require the sandbox).
        ci_runner::CI_JOB_COMMAND => {
            ci_runner::handle(&ci_runner_for(ctx), &ctx.trpc, &ctx.device_id(), &command.id, &command.payload);
            return;
        }
        coding::AGENT_UPDATE_COMMAND => {
            let agent = command.payload["agent"].as_str().unwrap_or_default();
            let Some(agent) = coding::CodingAgent::parse(agent) else {
                let message = "Malformed command payload.".to_string();
                if let Err(err) =
                    api::devices::complete_command(&ctx.trpc, &command.id, false, Some(&message))
                {
                    log::debug!("completeCommand failed (redelivery will retry): {err}");
                }
                return;
            };
            {
                let Ok(mut guard) = logins_inflight.lock() else {
                    return;
                };
                if !guard.insert(command.id.clone()) {
                    log::debug!(
                        "agent_update {} already in flight — ignoring the redelivery",
                        command.id
                    );
                    return;
                }
            }
            let ctx = Arc::clone(ctx);
            let command_id = command.id.clone();
            let claimed = Arc::clone(logins_inflight);
            let doctor_soon = Arc::clone(doctor_soon);
            let spawned = std::thread::Builder::new()
                .name("exp-agent-update".to_string())
                .spawn(move || {
                    log::info!("agent update (web): running {} update", agent.id());
                    let (ok, message) = match coding::update_agent(&settings, &ctx.data_dir, agent) {
                        Ok(outcome) => (true, outcome.message()),
                        Err(error) => (false, error),
                    };
                    log::info!("agent update ({}): {message}", agent.id());
                    match api::devices::complete_command(&ctx.trpc, &command_id, ok, Some(&message)) {
                        Ok(true) => {}
                        Ok(false) => log::warn!("completeCommand {command_id}: the row was no longer pending"),
                        Err(err) => {
                            log::warn!("completeCommand {command_id} failed (redelivery will retry): {err}")
                        }
                    }
                    if let Ok(mut guard) = claimed.lock() {
                        guard.remove(&command_id);
                    }
                    doctor_soon.store(true, Ordering::SeqCst);
                });
            if spawned.is_err() {
                if let Ok(mut guard) = logins_inflight.lock() {
                    guard.remove(&command.id);
                }
                log::info!("agent update: could not spawn the updater thread");
            }
            return;
        }
        // #EXP-1616 / #EXP-2304: an eCode git job (merge, mergeability,
        // backup, …) on its OWN thread, completing itself: the runner crate
        // the desktop app shares runs it in a capped child process.
        ci_runner::ECODE_JOB_COMMAND => {
            ci_runner::ecode_jobs::handle(&ci_runner_for(ctx), &ctx.trpc, &command.id, &command.payload);
            return;
        }
        // #FEED-295: one side of a device-to-device transfer; the task
        // completes the command itself (a redelivery while it runs is a no-op).
        "file_send" | "file_receive" => match steer::file_transfer::dispatch(command) {
            None => return,
            Some(outcome) => outcome,
        },
        // #EXP-1960: a writer that may not key a keyless tree of this
        // device's asked it to (`sessionKeys.requestKey`): keyed like at a
        // claim, on its OWN thread (network), completing itself.
        "tree_key" if command.payload["rootId"].as_str().is_none() => (false, "Malformed command payload.".to_string()),
        "tree_key" => {
            let root_id = command.payload["rootId"].as_str().unwrap_or_default().to_string();
            {
                let Ok(mut guard) = logins_inflight.lock() else {
                    return;
                };
                if !guard.insert(command.id.clone()) {
                    return;
                }
            }
            let (ctx, command_id) = (Arc::clone(ctx), command.id.clone());
            let claimed = Arc::clone(logins_inflight);
            let spawned = std::thread::Builder::new().name("exp-tree-key".to_string()).spawn(move || {
                coding::sealing::ensure_tree_key(&root_id);
                let keyed = coding::sealing::tree_keyed(&root_id);
                let message = if keyed { "Keyed." } else { "This machine could not key the chat." };
                if let Err(err) = api::devices::complete_command(&ctx.trpc, &command_id, keyed, Some(message)) {
                    log::debug!("completeCommand failed (redelivery will retry): {err}");
                }
                if let Ok(mut guard) = claimed.lock() {
                    guard.remove(&command_id);
                }
            });
            if spawned.is_ok() {
                return;
            }
            if let Ok(mut guard) = logins_inflight.lock() {
                guard.remove(&command.id);
            }
            (false, "This machine could not key the chat.".to_string())
        }
        // #FEED-244: one app screen painted headless and uploaded, on its
        // OWN thread (the first one fetches the renderer), completing itself;
        // the claim set makes a redelivered id a no-op.
        updater::app_shot::COMMAND_KIND => {
            {
                let Ok(mut guard) = logins_inflight.lock() else {
                    return;
                };
                if !guard.insert(command.id.clone()) {
                    return;
                }
            }
            let (ctx, command_id, payload) = (Arc::clone(ctx), command.id.clone(), command.payload.clone());
            let claimed = Arc::clone(logins_inflight);
            let spawned = std::thread::Builder::new().name("exp-app-shot".to_string()).spawn(move || {
                let (ok, message) = match updater::app_shot::run_command(&payload) {
                    Ok(result) => (true, result),
                    Err(err) => (false, format!("{err:#}")),
                };
                if let Err(err) = api::devices::complete_command(&ctx.trpc, &command_id, ok, Some(&message)) {
                    log::debug!("completeCommand failed (redelivery will retry): {err}");
                }
                if let Ok(mut guard) = claimed.lock() {
                    guard.remove(&command_id);
                }
            });
            if spawned.is_ok() {
                return;
            }
            if let Ok(mut guard) = logins_inflight.lock() {
                guard.remove(&command.id);
            }
            (false, "This machine could not start the screenshot.".to_string())
        }
        other => {
            log::info!("device command {other:?} unsupported — reported back");
            (false, "This machine's app doesn't support that command yet.".to_string())
        }
    };
    if let Err(err) = api::devices::complete_command(&ctx.trpc, &command.id, ok, Some(&message)) {
        log::debug!("completeCommand failed (redelivery will retry): {err}");
    }
}

/// EXP-1353 / #EXP-1865: offer every clone under `repos_root` to the shared
/// cargo target sweep (`coding::cargo_target_gc`: only while its disk is
/// low, throttled per target; it logs its own line). Returns the clones
/// actually walked.
fn sweep_cargo_targets(repos_root: &Path, data_dir: &Path) -> Vec<String> {
    let mut walked = Vec::new();
    for clone in coding::scan_clones(repos_root) {
        if coding::cargo_target_gc::sweep_if_due(&clone.path, data_dir).is_some() {
            walked.push(clone.full_name);
        }
    }
    walked
}

/// #EXP-2518: the disk keeper's pass over every clone's shared target
/// (`coding::disk_keeper`, which logs its own line), right after the cargo
/// sweep; its own cadence, shared with the IDE and the lanes.
fn keep_disk(repos_root: &Path, data_dir: &Path) {
    let targets: Vec<std::path::PathBuf> = coding::scan_clones(repos_root)
        .iter()
        .map(|clone| coding::git_worktree::shared_cargo_target_dir(&clone.path))
        .filter(|target| coding::cargo_target_gc::is_cargo_target(target))
        .collect();
    coding::disk_keeper::keep_if_due(&targets, data_dir);
}

/// NEW-5: the nightly stale-worktree sweep over every clone under
/// `repos_root` ([`coding::sweep_stale_worktrees_if_due`]: once a day per
/// clone), logging each report and naming parked leftover branches in their
/// sessions' conversations. Returns the clones swept this call.
fn sweep_stale_worktrees(
    repos_root: &Path,
    data_dir: &Path,
    live: coding::LiveHolders,
    open: coding::OpenBranches,
    trpc: &api::TrpcClient,
) -> Vec<String> {
    let policy = coding::SweepPolicy { live, open, ..coding::SweepPolicy::default() };
    let mut swept = Vec::new();
    for clone in coding::scan_clones(repos_root) {
        let Some(report) =
            coding::sweep_stale_worktrees_if_due(&clone.path, data_dir, std::time::SystemTime::now(), &policy)
        else {
            continue;
        };
        coding::settle_sweep_report(Some(trpc), &clone.full_name, &report);
        swept.push(clone.full_name);
    }
    swept
}

/// Scan + report the worktree inventory when its fingerprint moved.
fn report_worktrees(
    ctx: &Ctx,
    sessions: &Sessions,
    device_id: &str,
    last_fp: &mut Option<u64>,
) {
    let settings = coding::Settings::load(&coding::Settings::default_path(&ctx.data_dir));
    let inventory = coding::scan_inventory(&settings.repos_root_path());
    let busy: std::collections::HashSet<String> = lock_sessions(sessions)
        .iter()
        .filter(|live| !live.session.is_done())
        .map(|live| live.branch.clone())
        .collect();
    let fp = coding::inventory_fingerprint(&inventory, &busy);
    if *last_fp == Some(fp) {
        return;
    }
    let agent_ids: Vec<Vec<String>> = inventory
        .iter()
        .map(|entry| {
            entry
                .agents
                .as_ref()
                .map(|agents| agents.iter().map(|agent| agent.id().to_string()).collect())
                .unwrap_or_default()
        })
        .collect();
    let rows: Vec<api::devices::WorktreeReportEntry> = inventory
        .iter()
        .zip(agent_ids.iter())
        .map(|(entry, ids)| api::devices::WorktreeReportEntry {
            repo_full_name: &entry.repo,
            branch: &entry.branch,
            issue_identifier: entry.issue_identifier(),
            agents: entry.agents.as_ref().map(|_| ids.as_slice()),
            dirty: entry.dirty_wire(),
            busy: busy.contains(&entry.branch),
        })
        .collect();
    match api::devices::report_worktrees(&ctx.trpc, device_id, &rows) {
        Ok(()) => *last_fp = Some(fp),
        // Older server / offline: retried on the next trigger (fp unchanged).
        Err(err) => log::debug!("reportWorktrees failed: {err}"),
    }
}

// ---------------------------------------------------------------------------
// EXP-1292: the pickup host — this daemon's own Electric pipeline (a shape
// subset in `sync-cli.sqlite`), ONE delta-drain thread, and ONE serialized
// worker. Each pass runs the session pickup (the database is the bus:
// `queued` rows naming this device launch, person messages deliver, a row
// gone `ended` kills — `coding::pickup`). NEW-2: agent triggers are fired
// by the SERVER (a message into the agent's conversation session), never
// here. Sessions it spawns join the normal
// `Sessions` vec, so heartbeat/parked-update/quit-sweep cover them like any
// other run.
// ---------------------------------------------------------------------------

/// What the daemon syncs: the session tree and its conversation (`sessions`,
/// `messages`, `session_issues` — the pickup's input) and the rows the
/// branch names read (`issues`, `boards`). Deliberately NOT the desktop's
/// whole set — a
/// headless daemon has no views to hydrate. A name the sync crate has no
/// spec for is skipped by the pipeline (the v2 specs land with #EXP-1294).
const DAEMON_SHAPES: &[&str] = &[
    // EXP-1457: the eNet allowlist = the installs of these teams.
    "teams",
    "sessions",
    // #EXP-1730: a message names its own session (`session_id`); the
    // daemon no longer syncs `conversations`.
    "messages",
    "session_issues",
    "issues",
    "boards",
    // S-4: the worktree sweep's merged-PR rule (`coding::open_branches`).
    "pull_requests",
    // EXP-1458: an engine reply's `@email` mentions → `mentionUserIds`
    // (`coding::sealing::note_users`).
    "users",
    // EXP-1542: the server's move records (`session.moved` /
    // `session.handed_off`): this device hands a moved session's branch on.
    "events",
    // #EXP-1990: which root is a team agent's group chat
    // (`agents.group_chat_id`): a person's message there names its author
    // (`coding::pickup::MemberInputs`).
    "agents",
    // #EXP-2231 (device-sandbox.json): this device's own row: its sandbox
    // switch, its owner, its label and the owner's allowed hosts
    // (`coding::session_sandbox::Rows`).
    "devices",
];

/// #EXP-2161: in a member's space only what its key syncs.
fn daemon_shapes() -> &'static [&'static str] {
    static SPACE: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    if !api::member_spaces::active() {
        return DAEMON_SHAPES;
    }
    SPACE.get_or_init(|| DAEMON_SHAPES.iter().copied().filter(|shape| api::member_spaces::shape_allowed(shape)).collect())
}

/// EXP-1457: how often the 1Hz loop looks for a team change.
const TEAM_CHECK: Duration = Duration::from_secs(30);

#[derive(serde::Deserialize)]
struct TeamIdRow {
    id: String,
}

/// The synced `teams` rows (the shape is member-only: every row is a team
/// this account is in), sorted.
fn synced_team_ids(pickup: &DaemonPickup) -> Vec<String> {
    let Some(store) = pickup.store() else {
        return Vec::new();
    };
    let mut ids: Vec<String> = read_shape_rows::<TeamIdRow>(&store, "teams")
        .into_iter()
        .map(|row| row.id)
        .collect();
    ids.sort();
    ids
}

/// S-4: the shapes the worktree sweep reads before it may run.
const SWEEP_SHAPES: &[&str] = &["sessions", "pull_requests"];

/// The shapes a pickup pass reads. It runs only once BOTH reached
/// `up-to-date` in this process: `coding::pickup::plan` kills a live session
/// whose row is missing, so a cold store must never be planned over.
/// #EXP-1730: a message names its own session, so nothing else gates it.
const PICKUP_SHAPES: &[&str] = &["sessions", "messages"];

/// The worker's self-tick. Deltas drive the pickup (it acts within a second
/// of the row landing); this beat is the catch-up pass after a
/// sleep/offline stretch where no delta ever arrives.
const DAEMON_TICK: Duration = Duration::from_secs(30);

/// How long a failed launch/resume attempt waits before the pass retries it
/// (a claim that failed over the network leaves the row `queued`).
const PICKUP_RETRY: Duration = Duration::from_secs(30);

/// NEW-5: how long the heartbeat counts the sessions an earlier process
/// left behind as live while the startup re-claim waits for the shapes (a
/// sync that never comes up must not hide a dead turn forever).
const RECLAIM_GRACE: Duration = Duration::from_secs(5 * 60);

/// EXP-1334: how long a switch / reconfigure that a turn in flight refused
/// waits before the pass plans it again (the turn's own rows nudge the
/// pass; a full [`PICKUP_RETRY`] would hold the session's deliveries,
/// answers and kills with it).
const SWITCH_BUSY_RETRY: Duration = Duration::from_secs(2);

/// Open the daemon's shape store and start its pipeline. `None` (logged, not
/// fatal) leaves the pickup dormant while every other daemon
/// duty — heartbeat, worktree commands, history serving — keeps running.
fn start_daemon_sync(ctx: &Ctx, gated: &Arc<AtomicBool>) -> Option<Arc<sync::SyncManager>> {
    // NEVER `sync-v2.sqlite`: that file belongs to the desktop GUI, and two
    // pipelines writing one store would fight over shape offsets.
    let db_path = ctx
        .data_dir
        .join("accounts")
        .join(&ctx.account.id)
        .join("sync-cli.sqlite");
    if let Some(parent) = db_path.parent() {
        if let Err(err) = std::fs::create_dir_all(parent) {
            log::warn!("daemon sync: store dir ({err}) — sessions disabled");
            return None;
        }
    }
    // EXP-641: the pipeline's 426 hook (the desktop routes it to the blocking
    // "Update required" view; the daemon has nobody to show that to, so it
    // self-updates instead — see the loop's gated trigger).
    let on_upgrade_required: sync::UpgradeRequiredFn = {
        let gated = Arc::clone(gated);
        Arc::new(move || {
            gated.store(true, Ordering::SeqCst);
        })
    };
    let manager = Arc::new(sync::SyncManager::new().on_upgrade_required(on_upgrade_required));
    let config = sync::AccountSyncConfig {
        account_id: ctx.account.id.clone(),
        base_url: ctx.account.instance_url.clone(),
        db_path,
        // Call-time token access (§5.7) — never captured once, so a refresh
        // mid-run is picked up by the next poll.
        token: ctx.auth.token_provider_fn(&ctx.account.id),
        shapes: Some(daemon_shapes()),
    };
    match manager.start_account(config) {
        Ok(_) => {
            // EXP-533: a suspended (or hibernated) host leaves every shape
            // thread parked in a read on a connection that died with it —
            // the daemon has the same bug the GUI had, and the same fix.
            sync::spawn_wake_watchdog(&manager);
            // #EXP-2365: on a cloud guest the resume ping (vsock → the
            // guest agent → SIGUSR1) wakes it at once.
            crate::cloud_guest::install_resume_signal();
            Some(manager)
        }
        Err(err) => {
            log::warn!("daemon sync: store failed to open ({err}) — sessions disabled");
            None
        }
    }
}

/// Why the worker woke up. Every variant runs the same full pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DaemonWork {
    /// A `sessions` / `messages` / `session_issues` batch landed (a queued
    /// start, a message), or a pickup attempt
    /// settled and the pass should look again.
    Pickup,
    /// The 1s loop's [`DAEMON_TICK`] beat.
    Tick,
}

/// The shapes that reached `up-to-date` in this process (the drain records
/// them; the pickup pass waits for [`PICKUP_SHAPES`]).
#[derive(Default)]
struct SyncedShapes(Mutex<HashSet<&'static str>>);

impl SyncedShapes {
    /// Record a batch's `up-to-date`; `true` = the shape just reached it.
    fn mark(&self, shape: &'static str) -> bool {
        lock_or_recover(&self.0).insert(shape)
    }

    fn ready(&self, shapes: &[&str]) -> bool {
        let synced = lock_or_recover(&self.0);
        shapes.iter().all(|shape| synced.contains(shape))
    }
}

/// The work a delta wakes, `None` = nothing the worker reads.
fn delta_work(shape: &str) -> Option<DaemonWork> {
    match shape {
        "sessions" | "messages" | "session_issues" | "events" => Some(DaemonWork::Pickup),
        _ => None,
    }
}

/// The single `deltas()` consumer (flume is MPMC — cloned receivers STEAL,
/// so exactly one place may drain). Applied batches of the shapes the worker
/// reads nudge it; everything else is ignored.
fn spawn_delta_drain(
    manager: &Arc<sync::SyncManager>,
    synced: Arc<SyncedShapes>,
    worker: flume::Sender<DaemonWork>,
) {
    let deltas = manager.deltas();
    let spawned = std::thread::Builder::new()
        .name("exp-daemon-sync".to_string())
        .spawn(move || {
            while let Ok(delta) = deltas.recv() {
                let sync::ShapeDelta::Applied {
                    shape,
                    keys,
                    full_replace,
                    up_to_date,
                    ..
                } = delta
                else {
                    continue;
                };
                let first_sync = up_to_date && synced.mark(shape);
                let Some(work) = delta_work(shape) else {
                    continue;
                };
                // A pure `up-to-date` heartbeat changed nothing — unless it is
                // the shape's FIRST, which may unlock the pickup pass.
                if keys.is_empty() && !full_replace && !first_sync {
                    continue;
                }
                // A closed channel is the daemon shutting down.
                if worker.send(work).is_err() {
                    break;
                }
            }
        });
    if let Err(err) = spawned {
        log::warn!("daemon sync: delta drain failed to spawn: {err}");
    }
}

/// Removes its session from the in-flight set on drop — including a panic
/// in the attempt, so a crashed launch never wedges its row.
struct InFlight {
    set: Arc<Mutex<HashMap<String, Instant>>>,
    session_id: String,
}

impl Drop for InFlight {
    fn drop(&mut self) {
        lock_or_recover(&self.set).remove(&self.session_id);
    }
}

/// EXP-1292: what every pickup step needs — shared by the worker (the pass)
/// and the rotation beat (an account switch relaunches a run).
struct DaemonPickup {
    ctx: Arc<Ctx>,
    runtime: Option<Arc<steer::SteerRuntime>>,
    personal_key: Option<String>,
    sessions: Sessions,
    live: Arc<coding::pickup::LiveRegistry>,
    sync: Option<Arc<sync::SyncManager>>,
    device_id: String,
    /// Sessions an attempt works on right now (a launch, a resume, an
    /// account switch), each with when it began: the pass hands them
    /// nothing until it settles.
    in_flight: Arc<Mutex<HashMap<String, Instant>>>,
    /// A failed attempt's retry floor ([`PICKUP_RETRY`]).
    backoff: Mutex<HashMap<String, Instant>>,
    /// NEW-5: the sessions an earlier process left behind, awaiting the
    /// startup re-claim ([`DaemonHost::reconcile_rows`]); the heartbeat
    /// counts them live until then (at most until `reclaim_until`).
    reclaiming: Mutex<HashSet<String>>,
    reclaim_until: Instant,
}

impl DaemonPickup {
    fn store(&self) -> Option<Arc<sync::store::ShapeStore>> {
        self.sync.as_ref()?.store(&self.ctx.account.id)
    }

    /// Mark a session in flight; `None` = an attempt already holds it.
    fn begin(&self, session_id: &str) -> Option<InFlight> {
        let mut in_flight = lock_or_recover(&self.in_flight);
        (!in_flight.contains_key(session_id))
            .then(|| in_flight.insert(session_id.to_string(), Instant::now()))
            .map(|_| InFlight {
                set: Arc::clone(&self.in_flight),
                session_id: session_id.to_string(),
            })
    }

    fn back_off(&self, session_id: &str) {
        self.back_off_for(session_id, PICKUP_RETRY);
    }

    /// [`Self::back_off`] for `wait`.
    fn back_off_for(&self, session_id: &str, wait: Duration) {
        lock_or_recover(&self.backoff).insert(session_id.to_string(), Instant::now() + wait);
    }

    /// NEW-5: the heartbeat's `liveSessionIds` — every session a process of
    /// this machine runs: this daemon's runs and engines, its attempts in
    /// flight, the rows awaiting the startup re-claim, and a live sibling
    /// process's (a foreground `code`, EXP-229). `None` past the cap.
    fn heartbeat_live_ids(&self) -> Option<Vec<String>> {
        let own: Vec<String> = lock_sessions(&self.sessions)
            .iter()
            .map(|live| live.session.session_id.clone())
            .collect();
        let in_flight: Vec<String> = lock_or_recover(&self.in_flight).keys().cloned().collect();
        let reclaiming: Vec<String> = if Instant::now() < self.reclaim_until {
            lock_or_recover(&self.reclaiming).iter().cloned().collect()
        } else {
            Vec::new()
        };
        live_session_ids([
            own,
            self.live.session_ids(),
            in_flight,
            reclaiming,
            registry::live_ids(&self.ctx.data_dir),
        ])
    }

    /// EXP-1374: the heartbeat's `sessionActivity` — every engine this
    /// daemon hosts, with the wall-clock time of its last activity.
    fn heartbeat_activity(&self) -> Vec<api::devices::SessionActivity> {
        lock_sessions(&self.sessions)
            .iter()
            .map(|live| api::devices::SessionActivity {
                session_id: live.session.session_id.clone(),
                at: coding::agent_accounts::iso_from_system_time(live.session.last_activity_at()),
            })
            .collect()
    }

    /// #EXP-2144: a start, wake or switch is on its way to an engine (its
    /// message may be claimed already): a restart now would lose it.
    /// #FEED-321: for [`coding::pickup::START_HOLD_MAX`] at most: a hung
    /// attempt holds no update.
    fn starting(&self) -> bool {
        coding::pickup::starts_in_flight(lock_or_recover(&self.in_flight).values().copied(), Instant::now())
    }

    /// The pass's `in_flight` set: attempts running and attempts backing off.
    fn excluded(&self) -> HashSet<String> {
        let now = Instant::now();
        let mut excluded: HashSet<String> = lock_or_recover(&self.in_flight).keys().cloned().collect();
        {
            let mut backoff = lock_or_recover(&self.backoff);
            backoff.retain(|_, until| *until > now);
            excluded.extend(backoff.keys().cloned());
        }
        excluded
    }

    /// The pickup's collaborators for one pass — fresh settings each time
    /// (they move at runtime through `remote_admin`).
    fn deps(&self) -> coding::pickup::PickupDeps {
        let settings = coding::Settings::load(&coding::Settings::default_path(&self.ctx.data_dir));
        // The host defaults under every row's pickers; the row decides plan
        // mode (F7: an unattended start never parks unless it asked to).
        let mut options = LaunchOptions::defaults_for(&settings, settings.default_agent);
        options.plan_mode = false;
        let account_id = self.ctx.account.id.clone();
        let own_user = self.ctx.account.user_id.clone();
        let identifiers_sync = self.sync.clone();
        let identifiers_account = account_id.clone();
        let foreign_sync = self.sync.clone();
        let sessions = Arc::clone(&self.sessions);
        // #EXP-2231 (device-sandbox.json): the rows the launcher decides a
        // session's sandbox from: this device's and the tree's root's.
        let (sandbox_sync, sandbox_account, this_device) = (self.sync.clone(), account_id.clone(), self.ctx.device_id());
        coding::session_sandbox::install_rows(Arc::new(move |row: &SessionRow| {
            sandbox_sync
                .as_ref()
                .and_then(|sync| sync.store(&sandbox_account))
                .map(|store| sandbox_rows(&store, &this_device, row))
                .unwrap_or_default()
        }));
        launch::pickup_deps(launch::PickupHost {
            ctx: Arc::clone(&self.ctx),
            runtime: self.runtime.clone(),
            personal_key: self.personal_key.clone(),
            rotation_host: true,
            settings,
            options,
            live: Arc::clone(&self.live),
            issue_identifiers: Arc::new(move |root_id: &str| {
                identifiers_sync
                    .as_ref()
                    .and_then(|sync| sync.store(&identifiers_account))
                    .map(|store| root_issue_identifiers(&store, root_id))
                    .unwrap_or_default()
            }),
            // EXP-444: a teammate's start on this shared machine.
            foreign_host: Arc::new(move |session_id: &str| {
                foreign_sync
                    .as_ref()
                    .and_then(|sync| sync.store(&account_id))
                    .and_then(|store| session_row(&store, session_id))
                    .and_then(|row| row.user_id)
                    .is_some_and(|starter| starter != own_user)
            }),
            on_launched: Arc::new(move |session, cleanup| {
                register_session(
                    &sessions,
                    LiveSession {
                        branch: session.branch.clone(),
                        cleanup,
                        session,
                        idle_since: None,
                    },
                );
            }),
        })
    }
}

/// Whether a foreground `exponential code`/`run` on this machine is between
/// its `sessions.send` and its claim ([`launch::FOREGROUND_START_LOCK`]) —
/// the row it queued names THIS device, so the daemon keeps its hands off
/// every launch until then.
fn foreground_start_held(data_dir: &Path) -> bool {
    matches!(
        coding::pickup::ClaimLock::try_acquire(data_dir, launch::FOREGROUND_START_LOCK),
        Ok(None)
    )
}

/// Everything the worker thread owns.
struct DaemonHost {
    pickup: Arc<DaemonPickup>,
    synced: Arc<SyncedShapes>,
    /// The worker's own queue: a settled attempt asks for the next pass.
    nudge: flume::Sender<DaemonWork>,
    /// The startup reconcile of the store's rows ran (once per process).
    reconciled: bool,
}

/// The `spawn_device_worker` idiom: unbounded flume + ONE thread, so two
/// passes never plan concurrently.
fn spawn_daemon_worker(
    pickup: Arc<DaemonPickup>,
    synced: Arc<SyncedShapes>,
) -> flume::Sender<DaemonWork> {
    let (tx, rx) = flume::unbounded::<DaemonWork>();
    let mut host = DaemonHost {
        pickup,
        synced,
        nudge: tx.clone(),
        reconciled: false,
    };
    // EXP-1458: a direct (eNet) message runs a pass at once.
    let arrival = tx.clone();
    coding::direct_inbox::on_arrival(Box::new(move || {
        let _ = arrival.send(DaemonWork::Pickup);
    }));
    std::thread::Builder::new()
        .name("exp-daemon-worker".to_string())
        .spawn(move || {
            let mut trimmed = Instant::now();
            while rx.recv().is_ok() {
                // Coalesce a burst (a refetch is thousands of rows in a
                // handful of batches) into ONE pass.
                while rx.try_recv().is_ok() {}
                host.beat();
                // #EXP-1821: the pass's (and the sync threads') freed pages
                // go back; the 30s tick makes this the idle cadence too.
                if trimmed.elapsed() >= TRIM_EVERY {
                    trim_allocator();
                    trimmed = Instant::now();
                }
            }
        })
        .expect("spawn the daemon worker");
    tx
}

/// The session a pickup action is about.
/// EXP-1334: what a [`coding::pickup::PickupAction::Switch`] is, for the
/// log: an empty `account` is a reconfigure.
fn switch_kind(account: &str) -> &'static str {
    if account.is_empty() {
        "reconfigure"
    } else {
        "account switch"
    }
}

fn action_session_id(action: &coding::pickup::PickupAction) -> &str {
    action.session_id()
}

/// Did a wake (a Resume, or a delivery that had to re-spawn) hand anything
/// to an engine? Nothing handed = not settled: the caller backs the row off
/// ([`PICKUP_RETRY`]) — a claim a sibling process holds included, since that
/// process may be on its way out (a daemon being replaced) and its claim
/// stale by the retry.
fn woke(result: Result<Vec<String>, coding::pickup::WakeError>) -> bool {
    match result {
        Ok(handed) => !handed.is_empty(),
        Err(coding::pickup::WakeError::Contended) => {
            log::info!(
                "pickup: the session is held by another process here — retrying in {}s",
                PICKUP_RETRY.as_secs()
            );
            false
        }
        // #EXP-2081: a refused wake waits out its backoff: nothing to say.
        Err(coding::pickup::WakeError::Backoff) => false,
        Err(err) => {
            log::warn!("pickup: {err}");
            false
        }
    }
}

impl DaemonHost {
    /// One pass. Every failure mode degrades to "do nothing this beat" — the
    /// next nudge or tick retries from fresh state.
    fn beat(&mut self) {
        let Some(store) = self.pickup.store() else {
            return;
        };
        if self.synced.ready(PICKUP_SHAPES) {
            let rows = read_shape_rows::<SessionRow>(&store, "sessions");
            // #EXP-1821: only the messages of the sessions this pass acts on.
            let held = self.pickup.live.live_views().into_keys().chain(self.pickup.excluded());
            let mut messages = read_keyed_messages(&store, &pickup_session_ids(&rows, &self.pickup.device_id, held));
            // EXP-1458: who an engine reply's `@email` names.
            let users = read_shape_rows::<domain::rows::User>(&store, "users");
            coding::sealing::note_users(users.iter().filter_map(|user| Some((user.id.clone(), user.email.clone()?))));
            // EXP-1458: agent-to-agent messages that came over eNet ahead
            // of their synced copy (deduped by id against it).
            coding::direct_inbox::merge(&mut messages);
            // EXP-1542: the server's move records (empty until synced).
            let moves = if self.synced.ready(&["events"]) {
                read_move_records(&store)
            } else {
                Vec::new()
            };
            // #EXP-1990: the group chats and the members' names (empty
            // until `agents` synced: every input as before).
            let member_inputs = coding::pickup::MemberInputs::new(
                &rows,
                &read_shape_rows::<domain::rows::AgentDefRow>(&store, "agents"),
                &users,
            );
            self.pickup_pass(&rows, &messages, &moves, &member_inputs, sessions_complete(&store));
        }
    }

    /// The session pickup: plan over the shapes, then act. Launches and
    /// resumes block on the network and git (a first clone takes minutes),
    /// so each runs on its own thread with its row held in flight; the rest
    /// only touch a live engine and run right here.
    fn pickup_pass(
        &mut self,
        rows: &[SessionRow],
        messages: &[MessageRow],
        moves: &[coding::pickup::MoveRecord],
        member_inputs: &coding::pickup::MemberInputs,
        sessions_complete: bool,
    ) {
        let live = &self.pickup.live;
        for session_id in live.prune() {
            log::debug!("pickup: session {session_id}'s engine is gone");
        }
        live.settle_handed(messages);
        live.settle_options(rows);
        if !self.reconciled {
            self.reconciled = true;
            self.reconcile_rows(rows, messages);
        }
        let excluded = self.pickup.excluded();
        let views = live.live_views();
        let revive_held = live.revive_held();
        let wall_due = live.wall_due(&self.pickup.ctx.data_dir);
        let mut actions = coding::pickup::plan(coding::pickup::PickupInput {
            device_id: &self.pickup.device_id,
            sessions: rows,
            messages,
            live: &views,
            in_flight: &excluded,
            revive_held: &revive_held,
            wall_due: &wall_due,
            moves,
            member_inputs,
            // #FEED-359: a row missing mid-refetch is not gone.
            sessions_complete,
        });
        // EXP-1292: rows this host claimed whose launch failed transiently
        // (or whose claim answer was lost) read `running` — plan only
        // launches `queued` ones.
        actions.extend(live.retry_launches(&self.pickup.device_id, rows, &excluded));
        coding::pickup::drop_held_turns(&mut actions);
        // #EXP-2354: no new engine while the machine is short of memory;
        // the beat plans the held ones again until there is room.
        let memory_told = coding::pickup::drop_memory_held(&mut actions);
        coding::pickup::tell_memory_held(Arc::clone(&self.pickup.ctx.trpc), memory_told);
        // #EXP-2589 (eagent coalesce.json): an idle reader's bus-only queue
        // waits for its burst to settle; a timer runs the pass it waits for.
        static BUS_TIMER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if let Some(wait) = coding::pickup::drop_bus_bursts(&mut actions, rows) {
            // One timer at a time: its pass arms the next one.
            if !BUS_TIMER.swap(true, Ordering::SeqCst) {
                let nudge = self.nudge.clone();
                let spawned = std::thread::Builder::new().name("exp-bus-burst".to_string()).spawn(move || {
                    std::thread::sleep(wait + Duration::from_millis(50));
                    BUS_TIMER.store(false, Ordering::SeqCst);
                    let _ = nudge.send(DaemonWork::Pickup);
                });
                if spawned.is_err() {
                    BUS_TIMER.store(false, Ordering::SeqCst);
                }
            }
        }
        if actions.is_empty() {
            return;
        }
        let deps = Arc::new(self.pickup.deps());
        let foreground = foreground_start_held(&self.pickup.ctx.data_dir);
        for action in actions {
            use coding::pickup::PickupAction;
            let blocking = match &action {
                PickupAction::Launch { session } if foreground => {
                    log::debug!(
                        "pickup: session {} waits — a foreground start holds this machine",
                        session.id
                    );
                    continue;
                }
                PickupAction::Launch { .. }
                | PickupAction::Resume { .. }
                // EXP-1341: a revive resumes/launches (network + git).
                | PickupAction::Revive { .. }
                // EXP-1374: an interrupted run's continuation resumes.
                | PickupAction::Continue { .. }
                // EXP-849: a switch suspends + relaunches (network + git).
                | PickupAction::Switch { .. } => true,
                // A delivery to an engine that just finished wakes it.
                PickupAction::Deliver { session_id, .. } => !live.contains_live(session_id),
                _ => false,
            };
            if blocking {
                self.spawn_attempt(action, &deps);
            } else if let Err(err) = coding::pickup::execute(&action, &deps) {
                log::warn!("pickup: {err}");
            }
        }
    }

    /// Run one blocking pickup action off the worker, its row in flight; a
    /// failure backs the row off ([`PICKUP_RETRY`]), and either way the next
    /// pass runs as soon as it settles.
    fn spawn_attempt(
        &self,
        action: coding::pickup::PickupAction,
        deps: &Arc<coding::pickup::PickupDeps>,
    ) {
        let session_id = action_session_id(&action).to_string();
        let Some(guard) = self.pickup.begin(&session_id) else {
            return;
        };
        let pickup = Arc::clone(&self.pickup);
        let deps = Arc::clone(deps);
        let nudge = self.nudge.clone();
        let spawned = std::thread::Builder::new()
            .name("exp-pickup".to_string())
            .spawn(move || {
                let _guard = guard;
                let settled = match &action {
                    coding::pickup::PickupAction::Launch { session } => {
                        match coding::pickup::launch_queued(session, &deps) {
                            Ok(coding::pickup::LaunchQueued::Launched { .. }) => true,
                            // Refused + reported on the row: nothing to retry.
                            Ok(coding::pickup::LaunchQueued::Disabled { reason }) => {
                                log::warn!("pickup: session {session_id} refused: {reason}");
                                true
                            }
                            Ok(coding::pickup::LaunchQueued::Skipped { reason }) => {
                                log::info!("pickup: session {session_id} skipped ({reason})");
                                false
                            }
                            Err(err) => {
                                log::warn!("pickup: launch of {session_id} failed: {err}");
                                false
                            }
                        }
                    }
                    // A wake that handed nothing (another process holds the
                    // session — a foreground `code` — or the wake was refused
                    // for these messages) backs off too, or every settle
                    // would replan the same Resume at once.
                    coding::pickup::PickupAction::Resume { session, messages } => {
                        woke(coding::pickup::resume_session(session, messages, &deps))
                    }
                    coding::pickup::PickupAction::Deliver { session_id, messages } => {
                        woke(coding::pickup::deliver_messages(session_id, messages, &deps))
                    }
                    // EXP-1341: the registry backs a failed revive off on its
                    // own (`revive_held`), so either way it is settled here.
                    coding::pickup::PickupAction::Revive { session } => {
                        // #EXP-1492: a contended claim is held and retried
                        // by the registry, unlogged.
                        match coding::pickup::revive_session(session, &deps) {
                            Ok(()) | Err(coding::pickup::WakeError::Contended) => {}
                            Err(err) => log::warn!("pickup: revive of {session_id}: {err}"),
                        }
                        true
                    }
                    // EXP-1374: same for an interrupted run's continuation.
                    coding::pickup::PickupAction::Continue { session } => {
                        match coding::pickup::continue_interrupted(session, &deps) {
                            Ok(()) | Err(coding::pickup::WakeError::Contended) => {}
                            Err(err) => log::warn!("pickup: continuation of {session_id}: {err}"),
                        }
                        true
                    }
                    // EXP-1334: a switch (an account's, or a reconfigure) a
                    // turn in flight refuses is no failure: the turn's end
                    // (its busy=false row) re-plans it, so it waits only
                    // [`SWITCH_BUSY_RETRY`], never [`PICKUP_RETRY`], which
                    // would hold the session's deliveries, answers and
                    // kills with it.
                    coding::pickup::PickupAction::Switch { session, account, messages } => {
                        let kind = switch_kind(account);
                        match coding::pickup::switch_session(session, account, None, messages, &deps) {
                            Ok(outcome) => {
                                log::info!("pickup: {kind} of {session_id}: {outcome:?}");
                                true
                            }
                            Err(coding::pickup::SwitchError::Busy) => {
                                log::info!("pickup: {kind} of {session_id} waits for the turn to end");
                                pickup.back_off_for(&session_id, SWITCH_BUSY_RETRY);
                                true
                            }
                            Err(err) => {
                                log::warn!("pickup: {kind} of {session_id} failed: {err}");
                                false
                            }
                        }
                    }
                    other => match coding::pickup::execute(other, &deps) {
                        Ok(()) => true,
                        Err(err) => {
                            log::warn!("pickup: {err}");
                            false
                        }
                    },
                };
                if !settled {
                    pickup.back_off(&session_id);
                }
                let _ = nudge.send(DaemonWork::Pickup);
            });
        if let Err(err) = spawned {
            log::warn!("pickup: attempt thread failed to spawn: {err}");
        }
    }

    /// EXP-1292's startup reconcile, NEW-5's re-claim, once the shapes are
    /// synced: every row on this device reading `running` (or `busy`) with no
    /// engine behind it (a crash, a kill -9, a reboot) is taken back — NEVER
    /// `ended`:
    /// - a pending input → the pass's own Resume replays it;
    /// - mid-turn (`busy`) → [`coding::pickup::continue_after_restart`]
    ///   resumes the recorded run with a continuation turn;
    /// - between turns → `idle` (a persistent root is then the pass's
    ///   Revive; anything else waits for its next message).
    ///
    /// A row another process on this machine holds (a foreground `code`) is
    /// skipped by its claim lock (EXP-229).
    fn reconcile_rows(&self, rows: &[SessionRow], messages: &[MessageRow]) {
        let pending = pending_session_ids(messages);
        let left_behind = std::mem::take(&mut *lock_or_recover(&self.pickup.reclaiming));
        let mut stale = Vec::new();
        let mut unstarted = Vec::new();
        let mut mid_turn = Vec::new();
        for row in rows {
            let running = row.status_is(domain::contract::SESSION_STATUS_RUNNING);
            let idle = row.status_is(domain::contract::SESSION_STATUS_IDLE);
            if !row.on_device(&self.pickup.device_id)
                || !(running || (idle && (row.busy || left_behind.contains(&row.id))))
                || self.pickup.live.contains_live(&row.id)
            {
                continue;
            }
            if !matches!(
                coding::pickup::ClaimLock::try_acquire(&self.pickup.ctx.data_dir, &row.id),
                Ok(Some(_))
            ) {
                log::info!("reclaim: session {} runs in another process here — skipped", row.id);
                // A left-behind row a sibling still holds stays on the list
                // within the grace: that sibling may be the process being
                // replaced, its claim stale a few seconds later.
                if left_behind.contains(&row.id) && Instant::now() < self.pickup.reclaim_until {
                    lock_or_recover(&self.pickup.reclaiming).insert(row.id.clone());
                }
                continue;
            }
            let recorded = coding::pickup::reclaim_recorded(&self.pickup.ctx.data_dir, &row.id);
            match coding::pickup::reclaim_step(row, pending.contains(row.id.as_str()), recorded) {
                coding::pickup::ReclaimStep::Replay => {
                    log::info!("reclaim: session {} re-claimed — its pending messages replay", row.id);
                }
                coding::pickup::ReclaimStep::Continue => mid_turn.push(row.clone()),
                coding::pickup::ReclaimStep::Idle => {
                    log::info!("reclaim: session {} re-claimed between turns — idle", row.id);
                    stale.push(row.id.clone());
                }
                coding::pickup::ReclaimStep::Waiting => {
                    log::info!("reclaim: session {} re-claimed — idle, waiting for its next message", row.id);
                }
                coding::pickup::ReclaimStep::Unstarted => unstarted.push(row.id.clone()),
            }
        }
        if !mid_turn.is_empty() {
            let deps = Arc::new(self.pickup.deps());
            for row in mid_turn {
                // In flight BEFORE this pass plans: no Revive/Resume races it.
                let Some(guard) = self.pickup.begin(&row.id) else {
                    continue;
                };
                let deps = Arc::clone(&deps);
                let pickup = Arc::clone(&self.pickup);
                let nudge = self.nudge.clone();
                let spawned = std::thread::Builder::new()
                    .name("exp-reclaim".to_string())
                    .spawn(move || {
                        let _guard = guard;
                        let id = row.id.as_str();
                        match coding::pickup::continue_after_restart(&row, &deps) {
                            Ok(true) => log::info!(
                                "reclaim: session {id} was mid-turn — resumed with a continuation turn"
                            ),
                            Ok(false) => {
                                let result = api::session_device::report(
                                    &pickup.ctx.trpc,
                                    id,
                                    &idle_report(&pickup.device_id),
                                );
                                match result {
                                    Ok(()) => log::info!(
                                        "reclaim: session {id} was mid-turn with no run record here — now idle"
                                    ),
                                    Err(err) => log::warn!("reclaim: session {id} not reported idle: {err}"),
                                }
                            }
                            Err(err) => {
                                log::warn!("reclaim: session {id} not continued: {err}");
                                pickup.back_off(id);
                            }
                        }
                        let _ = nudge.send(DaemonWork::Pickup);
                    });
                if let Err(err) = spawned {
                    log::warn!("reclaim: continuation thread failed to spawn: {err}");
                }
            }
        }
        if stale.is_empty() && unstarted.is_empty() {
            return;
        }
        let trpc = Arc::clone(&self.pickup.ctx.trpc);
        let device_id = self.pickup.device_id.clone();
        std::thread::spawn(move || {
            for session_id in unstarted {
                coding::pickup::settle_unstarted_on(&trpc, &session_id, Some(&device_id));
            }
            for session_id in stale {
                if let Err(err) = api::session_device::report(&trpc, &session_id, &idle_report(&device_id)) {
                    log::warn!("reclaim: session {session_id} not reported idle: {err}");
                }
            }
        });
    }

}

/// NEW-5: one sorted, de-duplicated `liveSessionIds` out of every source;
/// `None` past [`api::devices::LIVE_SESSION_IDS_CAP`] (the server would
/// refuse the whole beat — no claim beats a truncated one).
fn live_session_ids<I: IntoIterator<Item = String>>(
    sources: impl IntoIterator<Item = I>,
) -> Option<Vec<String>> {
    let ids: std::collections::BTreeSet<String> = sources.into_iter().flatten().collect();
    (ids.len() <= api::devices::LIVE_SESSION_IDS_CAP).then(|| ids.into_iter().collect())
}

/// EXP-1292: a session with no engine on this device — idle and not working.
/// Stamped with this host's device id so the server's stale-host guard
/// ignores a copy of a session that has since moved (#EXP-1389).
fn idle_report(device_id: &str) -> api::session_device::SessionReport {
    api::session_device::SessionReport {
        status: Some(api::session_device::ReportStatus::Idle),
        busy: Some(false),
        device_id: Some(device_id.to_string()),
        ..api::session_device::SessionReport::default()
    }
}

/// The sessions with an input waiting for them — a person's message or one
/// another session posted (a child's `report`, a child asking its parent):
/// [`coding::pickup::is_pending_input`], the pickup's own predicate, so the
/// reconcile's Resume reads the same rows.
fn pending_session_ids(messages: &[MessageRow]) -> HashSet<&str> {
    messages
        .iter()
        .filter(|message| coding::pickup::is_pending_input(message))
        .map(|message| message.session_id.as_str())
        .collect()
}

/// One synced `sessions` row, point-read by primary key (§5.8).
/// #EXP-2231: the rows `coding::session_sandbox::decide` reads for `row`:
/// this device's (`devices`, by its `device_id`) and the tree's root's owner.
fn sandbox_rows(store: &sync::store::ShapeStore, this_device: &str, row: &SessionRow) -> coding::session_sandbox::Rows {
    let device = read_shape_rows_where::<domain::rows::DeviceRow>(store, "devices", "device_id", &[this_device]).into_iter().next();
    let root = row.root_id_or_self();
    let root_user_id = if root == row.id { row.user_id.clone() } else { session_row(store, root).and_then(|root| root.user_id) };
    coding::session_sandbox::Rows { device, root_user_id }
}

fn session_row(store: &sync::store::ShapeStore, session_id: &str) -> Option<SessionRow> {
    let spec = sync::shapes::shape_by_name("sessions")?;
    let row = store
        .read_by_key(spec, &sync::protocol::RowKey::Single(session_id.to_string()))
        .ok()??;
    serde_json::from_value(serde_json::Value::Object(row)).ok()
}

/// A root's linked issue identifiers in link order (`session_issues` ⋈
/// `issues`) — the branch name and the run's label. Issues not synced here
/// are skipped.
fn root_issue_identifiers(store: &sync::store::ShapeStore, root_id: &str) -> Vec<String> {
    let links = read_shape_rows::<domain::rows::SessionIssueRow>(store, "session_issues");
    ordered_issue_ids(links, root_id)
        .into_iter()
        .filter_map(|issue_id| issue_field(store, &issue_id, "identifier"))
        .collect()
}

/// A root's linked issue ids in `sort_order`, ties by
/// row id (pure, unit-tested).
fn ordered_issue_ids(
    links: Vec<domain::rows::SessionIssueRow>,
    root_id: &str,
) -> Vec<String> {
    let order = |link: &domain::rows::SessionIssueRow| link.sort_order.unwrap_or(0.0);
    let mut links: Vec<_> = links
        .into_iter()
        .filter(|link| link.session_id == root_id)
        .collect();
    links.sort_by(|a, b| order(a).total_cmp(&order(b)).then_with(|| a.id.cmp(&b.id)));
    links.into_iter().map(|link| link.issue_id).collect()
}

/// Hydrate a whole shape table into row structs (§5.5 tolerant decode — an
/// undecodable row is dropped, never fatal). A shape the sync crate has no
/// spec for reads empty.
pub(crate) fn read_shape_rows<T: serde::de::DeserializeOwned>(
    store: &sync::store::ShapeStore,
    shape: &str,
) -> Vec<T> {
    let Some(spec) = sync::shapes::shape_by_name(shape) else {
        return Vec::new();
    };
    match store.read_all(spec) {
        Ok(rows) => rows
            .into_iter()
            .filter_map(|row| serde_json::from_value(serde_json::Value::Object(row)).ok())
            .collect(),
        Err(err) => {
            log::debug!("daemon sync: reading the {shape} table failed: {err}");
            Vec::new()
        }
    }
}

/// #EXP-1730: the synced messages of `session_ids`, keyed by their own
/// `session_id` (`domain::message_session::key_messages_by_session`).
/// #EXP-1821: never the whole table: hydrating every message the team ever
/// wrote on each pass held the daemon near 1 GB at idle.
pub(crate) fn read_keyed_messages(store: &sync::store::ShapeStore, session_ids: &[String]) -> Vec<MessageRow> {
    let ids: Vec<&str> = session_ids.iter().map(String::as_str).collect();
    let messages = read_shape_rows_where::<MessageRow>(store, "messages", "session_id", &ids);
    domain::message_session::key_messages_by_session(&messages)
}

/// #EXP-1821: [`read_shape_rows`] narrowed to the rows whose `column` is one
/// of `values` (`ShapeStore::read_where_in`).
pub(crate) fn read_shape_rows_where<T: serde::de::DeserializeOwned>(
    store: &sync::store::ShapeStore,
    shape: &str,
    column: &str,
    values: &[&str],
) -> Vec<T> {
    let Some(spec) = sync::shapes::shape_by_name(shape) else {
        return Vec::new();
    };
    match store.read_where_in(spec, column, values) {
        Ok(rows) => rows
            .into_iter()
            .filter_map(|row| serde_json::from_value(serde_json::Value::Object(row)).ok())
            .collect(),
        Err(err) => {
            log::debug!("daemon sync: reading the {shape} table failed: {err}");
            Vec::new()
        }
    }
}

/// #EXP-1821: the server's move records (`coding::pickup::move_records`)
/// from the only two event names they read, not the whole team stream.
/// #FEED-359: the `sessions` shape is caught up (live, no refetch in
/// flight): only then is a row missing from it gone (`PickupInput::sessions_complete`).
pub(crate) fn sessions_complete(store: &sync::store::ShapeStore) -> bool {
    matches!(store.shape_state("sessions"), Ok(Some(state)) if state.is_live && !state.needs_refetch)
}

pub(crate) fn read_move_records(store: &sync::store::ShapeStore) -> Vec<coding::pickup::MoveRecord> {
    coding::pickup::move_records(&read_shape_rows_where::<domain::rows::EventRow>(
        store,
        "events",
        "name",
        &[coding::pickup::SESSION_MOVED_EVENT, coding::pickup::SESSION_HANDED_OFF_EVENT],
    ))
}

/// #EXP-1821: the sessions a pickup pass reads messages for. `plan` and the
/// re-claim only ever act on a row naming this device that is not ended
/// (launch, resume, revive, continue, re-claim) or on a session whose
/// engine runs here (`held`: deliveries, answers, revokes, the kill's
/// hand-off), so every other session's messages change nothing.
pub(crate) fn pickup_session_ids(
    rows: &[SessionRow],
    device_id: &str,
    held: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut ids: Vec<String> = rows
        .iter()
        .filter(|row| row.on_device(device_id) && !row.status_is(domain::contract::SESSION_STATUS_ENDED))
        .map(|row| row.id.clone())
        .chain(held)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// One column of one issue, point-read by primary key (§5.8).
fn issue_field(store: &sync::store::ShapeStore, issue_id: &str, column: &str) -> Option<String> {
    let spec = sync::shapes::shape_by_name("issues")?;
    let row = store
        .read_by_key(spec, &sync::protocol::RowKey::Single(issue_id.to_string()))
        .ok()??;
    row.get(column)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

// ---------------------------------------------------------------------------
// Service management
// ---------------------------------------------------------------------------

/// EXP-1099: where the service manager appends the daemon's stdout/stderr.
fn service_log_path(data_dir: &std::path::Path) -> PathBuf {
    coding::logging::logs_dir(data_dir).join("daemon-service.log")
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn service_exec() -> anyhow::Result<PathBuf> {
    super::update::running_exe().context("resolve the exponential binary path")
}

/// The launchd agent / systemd user unit is ONE per user and runs the
/// daemon on the DEFAULT data dir (its invocation carries no
/// `EXP_DATA_DIR`). Under an override, installing, restarting or removing it
/// would act on a daemon that belongs to a different data dir — refused; a
/// daemon for the override runs in the foreground (`exponential daemon`),
/// keyed on that dir's own pidfile and socket.
pub fn service_guard(data_dir_override: Option<&std::path::Path>, action: &str) -> anyhow::Result<()> {
    match data_dir_override {
        Some(dir) => bail!(
            "`exponential {action}` manages the per-user daemon service, which runs on the default data dir, \
             but EXP_DATA_DIR={} is set. Unset EXP_DATA_DIR, or run `exponential daemon` in the foreground \
             for this data dir.",
            dir.display()
        ),
        None => Ok(()),
    }
}

fn install(args: &[String]) -> CommandResult {
    service_guard(api::data_dir_override().as_deref(), "daemon install")?;
    let mut args = args.to_vec();
    // `--label` bakes the machine name into the service invocation.
    let label = take_value(&mut args, "--label").filter(|value| !value.is_empty());
    reject_unknown_flags(&args)?;
    // Fail fast while interactive instead of from inside the service.
    let _ = context::load()?;
    let exe = service_exec()?;
    // EXP-1111: a re-install (the installer re-run over a new binary)
    // restarts the running daemon onto it — unless that would kill live
    // agent sessions, which keep the old process until they end.
    let data_dir = context::data_dir();
    let previous = daemon_pid(&data_dir);
    let live = previous
        .map(|pid| registry::sessions_owned_by(&data_dir, pid))
        .unwrap_or(0);
    let keep_running = live > 0;
    // EXP-1099: the service's stdout/stderr go to a file under the data dir
    // (launchd drops them otherwise), so a crash trace survives; the regular
    // log lines are in the rotating `logs/exponential-daemon.log`.
    let service_log = service_log_path(&context::data_dir());
    if let Some(parent) = service_log.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let label_args_plist = label
        .as_deref()
        .map(|label| {
            format!(
                "\n    <string>--label</string>\n    <string>{}</string>",
                label.replace('&', "&amp;").replace('<', "&lt;")
            )
        })
        .unwrap_or_default();
    let label_args_unit = label
        .as_deref()
        .map(|label| format!(" --label \"{}\"", label.replace('"', "\\\"")))
        .unwrap_or_default();
    if cfg!(target_os = "macos") {
        let plist_dir = dirs::home_dir()
            .context("resolve home")?
            .join("Library/LaunchAgents");
        std::fs::create_dir_all(&plist_dir)?;
        let plist = plist_dir.join("at.exponential.cli.plist");
        std::fs::write(
            &plist,
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>at.exponential.cli</string>
  <key>ProgramArguments</key>
  <array>
    <string>{exe}</string>
    <string>daemon</string>
    <string>--foreground</string>{label_args_plist}
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardOutPath</key><string>{log}</string>
  <key>StandardErrorPath</key><string>{log}</string>
</dict>
</plist>
"#,
                exe = exe.display(),
                log = xml_escape(&service_log.display().to_string())
            ),
        )?;
        println!("Wrote {}", plist.display());
        if keep_running {
            println!("{}", keep_running_notice(previous.unwrap_or_default(), live));
        } else {
            // Unload first (a no-op when it was never loaded): `load` on an
            // already-loaded label fails and would leave the old process.
            let _ = std::process::Command::new("launchctl")
                .args(["unload"])
                .arg(&plist)
                .stderr(std::process::Stdio::null())
                .status();
            let loaded = std::process::Command::new("launchctl")
                .args(["load", "-w"])
                .arg(&plist)
                .status()
                .map(|status| status.success())
                .unwrap_or(false);
            if loaded {
                println!("Daemon loaded — it starts at login from now on.");
            } else {
                println!("Load it with: launchctl load -w {}", plist.display());
            }
        }
    } else {
        // EXP-1111: linger FIRST — it also brings up the user manager a
        // headless SSH/provisioning shell may not have yet.
        ensure_linger();
        let unit_dir = dirs::config_dir()
            .context("resolve XDG config dir")?
            .join("systemd/user");
        std::fs::create_dir_all(&unit_dir)?;
        let unit = unit_dir.join("exponential-daemon.service");
        std::fs::write(
            &unit,
            format!(
                "[Unit]\nDescription=Exponential remote-start daemon\nAfter=network-online.target\n\n[Service]\nExecStart={exe} daemon --foreground{label_args_unit}\nRestart=on-failure\nRestartSec=5\nStandardOutput=append:{log}\nStandardError=append:{log}\n\n[Install]\nWantedBy=default.target\n",
                exe = exe.display(),
                log = service_log.display()
            ),
        )?;
        println!("Wrote {}", unit.display());
        let systemctl = |args: &[&str]| {
            std::process::Command::new("systemctl")
                .arg("--user")
                .args(args)
                .status()
                .map(|status| status.success())
                .unwrap_or(false)
        };
        let enabled = systemctl(&["daemon-reload"]) && systemctl(&["enable", "exponential-daemon"]);
        // `restart` starts a stopped unit too, and moves a running one onto
        // the new binary + unit.
        let started = enabled && (keep_running || systemctl(&["restart", "exponential-daemon"]));
        if started {
            println!("Daemon enabled (systemd user unit `exponential-daemon`, starts at boot).");
            if keep_running {
                println!("{}", keep_running_notice(previous.unwrap_or_default(), live));
            }
        } else {
            println!("Enable it with: systemctl --user daemon-reload && systemctl --user enable --now exponential-daemon");
        }
    }
    // EXP-1111: say whether it actually came up — the installer's summary
    // and a person at a terminal both need "running", not "unit written".
    match wait_for_daemon(&data_dir, if keep_running { None } else { previous }) {
        Some(pid) => println!("Daemon running (pid {pid}) — this machine is registered as a device."),
        None => println!(
            "The daemon is not running yet — check `exponential daemon status` and {}",
            service_log_path(&data_dir).display()
        ),
    }
    Ok(ExitCode::SUCCESS)
}

/// EXP-1111: the daemon keeps its process (live agent sessions) — what to do.
fn keep_running_notice(pid: u32, live: usize) -> String {
    format!(
        "The running daemon (pid {pid}) hosts {live} live session(s), so it was not restarted; it keeps the previous binary until you restart it: {}",
        restart_hint()
    )
}

/// Poll up to 15s for a daemon pid other than `replaced` (the process a
/// restart just stopped). At the deadline any live daemon counts: one
/// started by hand outside the service keeps running, and the service's
/// own instance defers to it.
fn wait_for_daemon(data_dir: &Path, replaced: Option<u32>) -> Option<u32> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(pid) = daemon_pid(data_dir).filter(|pid| Some(*pid) != replaced) {
            return Some(pid);
        }
        if Instant::now() >= deadline {
            return daemon_pid(data_dir);
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// The one-line instruction when this process may not enable lingering.
fn linger_hint(user: &str) -> String {
    format!("To keep the daemon running after logout and start it at boot, run once: sudo loginctl enable-linger {user}")
}

/// EXP-1111 (Linux): a systemd USER unit stops with the last login session
/// and never starts at boot unless the user lingers. Enable it when this
/// user may (polkit usually allows it for oneself; `--no-ask-password` keeps
/// a headless install from hanging on a prompt), else print the one line
/// that does it with sudo.
fn ensure_linger() {
    let user = std::env::var("USER")
        .ok()
        .filter(|user| !user.is_empty())
        .or_else(|| {
            std::process::Command::new("id")
                .arg("-un")
                .output()
                .ok()
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
                .filter(|user| !user.is_empty())
        });
    let Some(user) = user else {
        println!("{}", linger_hint("$USER"));
        return;
    };
    let lingering = match std::process::Command::new("loginctl")
        .args(["show-user", &user, "--property=Linger", "--value"])
        .stderr(std::process::Stdio::null())
        .output()
    {
        Ok(output) => String::from_utf8_lossy(&output.stdout).trim() == "yes",
        Err(_) => {
            println!("No loginctl on this machine: the daemon runs while you are logged in.");
            return;
        }
    };
    if lingering {
        return;
    }
    let enabled = std::process::Command::new("loginctl")
        .args(["--no-ask-password", "enable-linger", &user])
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if enabled {
        println!("Enabled lingering for {user}: the daemon keeps running after logout and starts at boot.");
    } else {
        println!("{}", linger_hint(&user));
    }
}

fn uninstall(args: &[String]) -> CommandResult {
    reject_unknown_flags(args)?;
    remove_service()?;
    Ok(ExitCode::SUCCESS)
}

/// EXP-641: restart the installed service so a daemon it supervises picks up
/// a freshly installed binary (`exponential update` swaps the file; the
/// running process keeps the old inode until it re-execs). `Ok(false)` when
/// no service is installed — the caller tells the user to restart by hand.
pub fn restart_service() -> anyhow::Result<bool> {
    // Under EXP_DATA_DIR the installed service is another data dir's daemon:
    // never restart it (the caller prints the restart-it-yourself line).
    if api::data_dir_override().is_some() {
        return Ok(false);
    }
    if cfg!(target_os = "macos") {
        let plist = dirs::home_dir()
            .context("resolve home")?
            .join("Library/LaunchAgents/at.exponential.cli.plist");
        if !plist.exists() {
            return Ok(false);
        }
        // `kickstart -k` restarts a loaded launchd service in place.
        let target = format!("gui/{}/at.exponential.cli", unsafe { libc::getuid() });
        let status = std::process::Command::new("launchctl")
            .args(["kickstart", "-k", &target])
            .status()
            .context("run launchctl kickstart")?;
        if !status.success() {
            bail!("launchctl kickstart -k {target} exited with {status}");
        }
        Ok(true)
    } else {
        let unit = dirs::config_dir()
            .context("resolve XDG config dir")?
            .join("systemd/user/exponential-daemon.service");
        if !unit.exists() {
            return Ok(false);
        }
        let status = std::process::Command::new("systemctl")
            .args(["--user", "restart", "exponential-daemon"])
            .status()
            .context("run systemctl --user restart")?;
        if !status.success() {
            bail!("systemctl --user restart exponential-daemon exited with {status}");
        }
        Ok(true)
    }
}

/// The manual restart command for this platform's service (printed when
/// [`restart_service`] cannot do it).
pub fn restart_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "launchctl kickstart -k gui/$(id -u)/at.exponential.cli"
    } else {
        "systemctl --user restart exponential-daemon"
    }
}

/// Stop and remove the launchd agent / systemd user unit. Shared with the
/// top-level `uninstall`, which removes the service before the binary.
pub fn remove_service() -> anyhow::Result<()> {
    service_guard(api::data_dir_override().as_deref(), "daemon uninstall")?;
    if cfg!(target_os = "macos") {
        let plist = dirs::home_dir()
            .context("resolve home")?
            .join("Library/LaunchAgents/at.exponential.cli.plist");
        let _ = std::process::Command::new("launchctl")
            .args(["unload", "-w"])
            .arg(&plist)
            .status();
        if plist.exists() {
            std::fs::remove_file(&plist)?;
            println!("Removed {}", plist.display());
        } else {
            println!("No launch agent installed.");
        }
    } else {
        let _ = std::process::Command::new("systemctl")
            .args(["--user", "disable", "--now", "exponential-daemon"])
            .status();
        let unit = dirs::config_dir()
            .context("resolve XDG config dir")?
            .join("systemd/user/exponential-daemon.service");
        if unit.exists() {
            std::fs::remove_file(&unit)?;
            println!("Removed {}", unit.display());
        } else {
            println!("No systemd unit installed.");
        }
    }
    Ok(())
}

fn status(args: &[String]) -> CommandResult {
    reject_unknown_flags(args)?;
    let data_dir = context::data_dir();
    match daemon_pid(&data_dir) {
        Some(pid) => {
            println!("Daemon running (pid {pid}).");
            Ok(ExitCode::SUCCESS)
        }
        None => {
            println!("Daemon not running.");
            println!("{}", super::account::NOT_REGISTERED_HINT);
            Ok(ExitCode::FAILURE)
        }
    }
}

/// #EXP-1821: the pickup's reads replayed over a COPY of a daemon's store,
/// reporting the process's resident memory — the before/after measure of
/// the idle daemon (run one mode per process: `--release`, `--ignored`).
/// `EXP_PROBE_MODE=all` is the old pass (every message and event, each
/// pass), `scoped` the current one; `EXP_PROBE_TRIM=0` skips the allocator
/// tuning.
#[cfg(test)]
mod memory_probe {
    use super::*;

    fn status(key: &str) -> String {
        std::fs::read_to_string("/proc/self/status")
            .unwrap_or_default()
            .lines()
            .find(|line| line.starts_with(key))
            .map(|line| line.split_whitespace().nth(1).unwrap_or("?").to_string())
            .unwrap_or_default()
    }

    #[test]
    #[ignore = "EXP_PROBE_STORE=<copy of sync-cli.sqlite> EXP_PROBE_DEVICE=<id> EXP_PROBE_MODE=all|scoped"]
    fn pickup_reads_resident_memory() {
        let path = std::env::var("EXP_PROBE_STORE").expect("EXP_PROBE_STORE");
        let device = std::env::var("EXP_PROBE_DEVICE").unwrap_or_default();
        let all = std::env::var("EXP_PROBE_MODE").as_deref() == Ok("all");
        let tune = std::env::var("EXP_PROBE_TRIM").as_deref() != Ok("0");
        if tune {
            tune_allocator();
        }
        let store = Arc::new(sync::store::ShapeStore::open(std::path::Path::new(&path)).unwrap());
        println!("open: VmRSS {} kB", status("VmRSS"));
        let mut kept = 0;
        // The worker thread (one pass per beat), like the daemon's.
        for pass in 0..20 {
            let store = Arc::clone(&store);
            let device = device.clone();
            kept = std::thread::spawn(move || {
                let rows = read_shape_rows::<SessionRow>(&store, "sessions");
                let (messages, moves) = if all {
                    let messages = read_shape_rows::<MessageRow>(&store, "messages");
                    let messages = domain::message_session::key_messages_by_session(&messages);
                    let moves = coding::pickup::move_records(&read_shape_rows::<domain::rows::EventRow>(&store, "events"));
                    (messages, moves)
                } else {
                    let ids = pickup_session_ids(&rows, &device, Vec::new());
                    (read_keyed_messages(&store, &ids), read_move_records(&store))
                };
                let users = read_shape_rows::<domain::rows::User>(&store, "users").len();
                rows.len() + messages.len() + moves.len() + users
            })
            .join()
            .unwrap();
            if tune {
                trim_allocator();
            }
            if pass % 5 == 4 {
                println!("pass {}: VmRSS {} kB", pass + 1, status("VmRSS"));
            }
        }
        println!("rows read per pass: {kept}; VmHWM {} kB; final VmRSS {} kB", status("VmHWM"), status("VmRSS"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The per-user service belongs to the default data dir: an
    /// `EXP_DATA_DIR` override never installs, restarts or removes it.
    #[test]
    fn service_commands_refuse_an_overridden_data_dir() {
        assert!(service_guard(None, "daemon install").is_ok());
        let err = service_guard(Some(std::path::Path::new("/tmp/x")), "daemon install").unwrap_err();
        let text = format!("{err:#}");
        assert!(text.contains("EXP_DATA_DIR=/tmp/x"), "{text}");
        assert!(text.contains("exponential daemon install"), "{text}");
    }

    /// Pidfile and viewer socket key on the data dir: two dirs never see
    /// each other's daemon.
    #[test]
    fn daemon_pidfile_and_socket_key_on_the_data_dir() {
        let a = std::path::Path::new("/tmp/exp-a");
        let b = std::path::Path::new("/tmp/exp-b");
        assert_eq!(pidfile(a), a.join("cli-daemon.pid"));
        assert_ne!(pidfile(a), pidfile(b));
        assert_ne!(viewer_socket(a), viewer_socket(b));
    }

    /// EXP-1353: the daemon offers every clone to the shared GC, and the
    /// shared throttle keeps a second pass within the hour from re-walking.
    /// NEW-5: the heartbeat's `liveSessionIds` = the union of every live
    /// source, sorted and de-duplicated; past the cap no claim at all.
    #[test]
    fn heartbeat_live_ids_union_the_live_runs() {
        let ids = live_session_ids([
            vec!["b".to_string(), "a".to_string()],
            vec!["a".to_string()],
            Vec::new(),
            vec!["c".to_string()],
        ]);
        assert_eq!(ids, Some(vec!["a".to_string(), "b".to_string(), "c".to_string()]));
        assert_eq!(live_session_ids(Vec::<Vec<String>>::new()), Some(Vec::new()));
        let many: Vec<String> =
            (0..=api::devices::LIVE_SESSION_IDS_CAP).map(|n| format!("s{n}")).collect();
        assert_eq!(live_session_ids([many]), None);
    }

    #[test]
    fn sweep_cargo_targets_walks_each_low_target_once_per_interval() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("exp-cli-gc-{}-{nanos}", std::process::id()));
        let data_dir = root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        for name in ["acme/web", "acme/api"] {
            std::fs::create_dir_all(root.join(name).join(".git")).unwrap();
        }
        // Only web has a shared target (a bare sibling is no clone).
        std::fs::create_dir_all(root.join("acme/web.cargo-target")).unwrap();
        std::fs::write(root.join("acme/web.cargo-target/CACHEDIR.TAG"), "").unwrap();
        // Not low: nothing walked.
        std::fs::write(data_dir.join("settings.json"), r#"{"cargoSweep":{"freeDiskGb":0}}"#).unwrap();
        let idle = sweep_cargo_targets(&root, &data_dir);
        // Low (every disk is under 100 PB): walked once, then throttled.
        std::fs::write(data_dir.join("settings.json"), r#"{"cargoSweep":{"freeDiskGb":100000000}}"#).unwrap();
        let first = sweep_cargo_targets(&root, &data_dir);
        let second = sweep_cargo_targets(&root, &data_dir);
        let _ = std::fs::remove_dir_all(&root);
        assert!(idle.is_empty());
        assert_eq!(first, vec!["acme/web".to_string()]);
        assert!(second.is_empty());
    }

    fn advert(agents: &[&str]) -> coding::AgentAdvertisement {
        coding::AgentAdvertisement {
            agents: agents.iter().map(|agent| agent.to_string()).collect(),
            unauthed_agents: Vec::new(),
            default_agent: "claude".to_string(),
            launch_defaults: agents
                .iter()
                .map(|agent| (agent.to_string(), coding::AgentLaunchDefaults::default()))
                .collect(),
            acp_agents: Vec::new(),
        }
    }

    /// EXP-1489: a refused build and the web's "Update now" restart at
    /// once, whatever runs; a scheduled or requested update waits for a
    /// pause between turns, at most the cap — never 2h for an idle chat.
    #[test]
    fn a_pending_update_restarts_within_minutes_whatever_runs() {
        use updater::restart::{decide, RestartGate, DRAIN_AFTER, MAX_WAIT, TURN_GAP};
        assert!(UpdateTrigger::Gated.immediate());
        assert!(UpdateTrigger::Now.immediate());
        assert!(!UpdateTrigger::Scheduled.immediate());
        assert!(!UpdateTrigger::Requested.immediate());
        let gate = |trigger: UpdateTrigger, idle: Option<Duration>, waited: Duration| {
            let (seen, rested) = update_seen([idle], trigger.immediate(), false);
            decide(&seen, rested, waited)
        };
        let mid_turn = None;
        assert_eq!(gate(UpdateTrigger::Gated, mid_turn, Duration::ZERO), RestartGate::Now);
        assert_eq!(gate(UpdateTrigger::Now, mid_turn, Duration::ZERO), RestartGate::Now);
        assert_eq!(gate(UpdateTrigger::Scheduled, mid_turn, Duration::ZERO), RestartGate::Wait);
        assert_eq!(gate(UpdateTrigger::Scheduled, mid_turn, DRAIN_AFTER), RestartGate::Drain);
        assert_eq!(gate(UpdateTrigger::Scheduled, mid_turn, MAX_WAIT), RestartGate::Now);
        assert_eq!(gate(UpdateTrigger::Requested, Some(TURN_GAP), Duration::ZERO), RestartGate::Now);
        assert!(MAX_WAIT < Duration::from_secs(2 * 60 * 60));
    }

    /// #FEED-321: no live session here: an update never drains (new roots
    /// keep starting); a start in flight holds it, an idle host goes now.
    #[test]
    fn an_update_on_an_idle_daemon_never_drains() {
        use updater::restart::{decide, RestartGate, DRAIN_AFTER, MAX_WAIT};
        let none: [Option<Duration>; 0] = [];
        let (idle, rested) = update_seen(none, false, false);
        assert!(!idle.live && !idle.working);
        assert_eq!(decide(&idle, rested, DRAIN_AFTER), RestartGate::Now);
        let (starting, rested) = update_seen(none, false, true);
        assert_eq!(decide(&starting, rested, DRAIN_AFTER), RestartGate::Wait);
        assert_eq!(decide(&starting, rested, MAX_WAIT * 2), RestartGate::Wait);
        // One live session between turns: as before.
        let (beside, rested) = update_seen([Some(Duration::from_secs(1))], false, true);
        assert!(beside.live);
        assert_eq!(decide(&beside, rested, DRAIN_AFTER), RestartGate::Drain);
    }

    #[test]
    fn gated_update_is_immediate_then_paced() {
        let now = Instant::now();
        // Not gated: never.
        assert!(!gated_update_due(false, None, now));
        assert!(!gated_update_due(false, Some(now), now + GATED_UPDATE_RETRY * 2));
        // Gated, never attempted: right away — no 6h throttle to wait out.
        assert!(gated_update_due(true, None, now));
        // Gated, attempted just now: wait for the retry cadence.
        assert!(!gated_update_due(true, Some(now), now));
        assert!(!gated_update_due(
            true,
            Some(now),
            now + GATED_UPDATE_RETRY - Duration::from_secs(1)
        ));
        assert!(gated_update_due(true, Some(now), now + GATED_UPDATE_RETRY));
    }

    #[test]
    fn a_matching_probe_keeps_and_clears_any_pending_change() {
        let current = advert(&["claude"]);
        let mut pending = Some(advert(&["claude", "codex"]));
        assert_eq!(
            advert_transition(&current, &current.clone(), &mut pending),
            AdvertStep::Keep
        );
        assert!(pending.is_none(), "a flap back to current clears the pending change");
    }

    #[test]
    fn a_first_disagreeing_probe_only_arms_confirmation() {
        let current = advert(&["claude"]);
        let observed = advert(&[]);
        let mut pending = None;
        assert_eq!(
            advert_transition(&current, &observed, &mut pending),
            AdvertStep::AwaitConfirmation
        );
        assert_eq!(pending, Some(observed));
    }

    #[test]
    fn a_confirmed_change_applies_and_clears_pending() {
        let current = advert(&["claude"]);
        let observed = advert(&["claude", "codex"]);
        let mut pending = Some(observed.clone());
        assert_eq!(
            advert_transition(&current, &observed, &mut pending),
            AdvertStep::Apply
        );
        assert!(pending.is_none());
    }

    #[test]
    fn a_wobble_never_touches_the_channel() {
        // A → B → A: the flaky probe pattern that was flapping presence.
        let current = advert(&["claude"]);
        let wobble = advert(&[]);
        let mut pending = None;
        assert_eq!(
            advert_transition(&current, &wobble, &mut pending),
            AdvertStep::AwaitConfirmation
        );
        assert_eq!(
            advert_transition(&current, &current.clone(), &mut pending),
            AdvertStep::Keep
        );
        assert!(pending.is_none());
        // The next wobble starts confirmation from scratch again.
        assert_eq!(
            advert_transition(&current, &wobble, &mut pending),
            AdvertStep::AwaitConfirmation
        );
    }

    /// EXP-437: a defaults-only settings edit (same agent sets, different
    /// model/toggles) is a real advertisement change — it walks the same
    /// AwaitConfirmation → Apply damping as an install/uninstall.
    #[test]
    fn a_defaults_only_change_confirms_and_applies() {
        let current = advert(&["claude"]);
        let mut observed = advert(&["claude"]);
        observed
            .launch_defaults
            .insert(
                "claude".to_string(),
                coding::AgentLaunchDefaults {
                    model: "opus".to_string(),
                    plan_mode: true,
                    ..coding::AgentLaunchDefaults::default()
                },
            );
        let mut pending = None;
        assert_eq!(
            advert_transition(&current, &observed, &mut pending),
            AdvertStep::AwaitConfirmation
        );
        assert_eq!(
            advert_transition(&current, &observed, &mut pending),
            AdvertStep::Apply
        );
        assert!(pending.is_none());
    }

    /// #EXP-1918: the app and the daemon of one machine share settings.json.
    /// A Work screen picked in the app reaches the daemon's hub on its next
    /// reconcile, whichever way that reconcile goes (the server's copy used
    /// to be the only one that set it).
    #[test]
    fn a_work_screen_pick_saved_by_another_process_reaches_the_hub() {
        let dir = std::env::temp_dir().join(format!("exp-cli-work-screen-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = coding::Settings::default_path(&dir);
        for pick in [Some("DP-7".to_string()), None] {
            let mut settings = coding::Settings::load(&path);
            settings.computer_use_display_id = pick.clone();
            settings.save(&path).unwrap();
            watch_computer_switch(&path);
            assert_eq!(coding::computer::work_display(), pick);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_different_second_change_replaces_the_pending_value() {
        let current = advert(&["claude"]);
        let first = advert(&[]);
        let second = advert(&["codex"]);
        let mut pending = None;
        advert_transition(&current, &first, &mut pending);
        assert_eq!(
            advert_transition(&current, &second, &mut pending),
            AdvertStep::AwaitConfirmation
        );
        assert_eq!(pending, Some(second));
    }

    fn chat_record(cwd: &Path, session_id: &str) -> coding::run_registry::RunRecord {
        coding::run_registry::RunRecord {
            session_id: session_id.to_string(),
            account_id: "acct-1".to_string(),
            agent: coding::CodingAgent::Claude,
            kind: coding::run_registry::RunKind::Thread,
            team_id: "team-1".to_string(),
            issues: vec!["EXP-42".to_string()],
            title: None,
            cwd: cwd.to_path_buf(),
            clone: None,
            repo: None,
            repository_id: None,
            branch: Some("exp/EXP-42".to_string()),
            base_branch: Some("master".to_string()),
            claude_session_id: Some("claude-1".to_string()),
            codex_originator: None,
            model: String::new(),
            effort: String::new(),
            transport: None,
            acp_session_id: None,
            agent_native_session_id: None,
            acp_child_pid: None,
            host_pid: None,
            recorded_at: coding::run_registry::now_secs(),
            extra: std::collections::BTreeMap::new(),
        }
    }

    /// #EDE-226: a sign-out is waited out, the next sign-in restarts; a
    /// rotated token or another account's sign-out is neither.
    #[test]
    fn a_sign_in_after_a_sign_out_restarts_the_daemon() {
        use api::AuthEvent::{SignedIn, SignedOut};
        let id = |id: &str| id.to_string();
        let mut out = false;
        assert_eq!(account_follow(&mut out, "a", &SignedIn { account_id: id("a") }), AccountFollow::Nothing, "a new token");
        assert_eq!(account_follow(&mut out, "a", &SignedOut { account_id: id("b") }), AccountFollow::Nothing);
        assert_eq!(account_follow(&mut out, "a", &SignedOut { account_id: id("a") }), AccountFollow::SignedOut);
        assert_eq!(account_follow(&mut out, "a", &SignedIn { account_id: id("a") }), AccountFollow::Restart);
    }

    /// EXP-862 review nit: the accounts a live run is on come off ONE
    /// registry load per `agent_profile_remove`, and the result is what a
    /// per-id `get` produced — `session_ids` order, ambient (account-less)
    /// runs and unknown ids skipped, a re-recorded run (`record` upserts by
    /// id, the EXP-866 mid-run switch) resolving to its NEWEST account.
    #[test]
    fn live_run_accounts_resolve_through_one_registry_load() {
        let dir = std::env::temp_dir().join(format!("exp-cli-live-accounts-{}", uuid::Uuid::new_v4()));
        let cwd = dir.join("worktree");
        std::fs::create_dir_all(&cwd).expect("temp worktree");
        let with_account = |session_id: &str, account: Option<&str>| {
            let mut record = chat_record(&cwd, session_id);
            record.set_account(account);
            record
        };
        coding::run_registry::record(&dir, with_account("sess-a", Some("work")));
        coding::run_registry::record(&dir, with_account("sess-b", None));
        coding::run_registry::record(&dir, with_account("sess-c", Some("personal")));
        coding::run_registry::record(&dir, with_account("sess-a", Some("shadow")));

        let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        let pair = |account: &str, session: &str| (coding::CodingAgent::Claude, account.to_string(), session.to_string());
        // A legacy ambient run holds no profile: skipped.
        assert_eq!(
            live_run_accounts(&dir, &ids(&["sess-c", "sess-b", "sess-a", "sess-missing"])),
            vec![pair("personal", "sess-c"), pair("shadow", "sess-a")]
        );
        assert!(live_run_accounts(&dir, &[]).is_empty());
        assert!(live_run_accounts(&dir, &ids(&["sess-b"])).is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    // -----------------------------------------------------------------------
    // EXP-1292: the pickup host's pure helpers
    // -----------------------------------------------------------------------

    /// A row of `session_id` (#EXP-1730: its own `session_id`).
    fn message(id: &str, session_id: &str, consumed: bool) -> MessageRow {
        let row: MessageRow = serde_json::from_value(serde_json::json!({
            "id": id,
            "conversation_id": format!("c-{session_id}"),
            "session_id": session_id,
            "author_kind": "user",
            "body": "hi",
            "consumed_at": consumed.then_some("2026-10-13 10:00:00+00"),
        }))
        .expect("message row decodes");
        MessageRow { session_id: session_id.to_string(), ..row }
    }

    /// An agent-authored row on `session_id`: `from` = the session that
    /// posted it (a child's `report`), `None` = the session's own reply.
    fn agent_message(id: &str, session_id: &str, from: Option<&str>) -> MessageRow {
        let row: MessageRow = serde_json::from_value(serde_json::json!({
            "id": id,
            "conversation_id": format!("c-{session_id}"),
            "author_kind": "agent",
            "author_session_id": from,
            "body": "done",
            "consumed_at": null,
        }))
        .expect("message row decodes");
        MessageRow { session_id: session_id.to_string(), ..row }
    }

    /// EXP-1329: a child's pending `report` is an input like a person's
    /// message — it marks the row for the reconcile's Resume; the session's
    /// own reply never does.
    #[test]
    fn pending_inputs_count_child_reports_never_own_replies() {
        let messages = vec![
            message("m-person", "s-person", false),
            message("m-read", "s-read", true),
            agent_message("m-report", "s-reported", Some("child-1")),
            agent_message("m-own", "s-own-reply", None),
            agent_message("m-self", "s-self", Some("s-self")),
        ];
        let mut pending: Vec<&str> = pending_session_ids(&messages).into_iter().collect();
        pending.sort_unstable();
        assert_eq!(pending, vec!["s-person", "s-reported"]);
    }

    /// The branch and label follow the chat's link order — `sort_order`
    /// as a number, never as text; other roots' links never leak in.
    #[test]
    fn a_roots_issues_come_in_link_order() {
        let link = |id: &str, session: &str, issue: &str, order: serde_json::Value| {
            serde_json::from_value::<domain::rows::SessionIssueRow>(serde_json::json!({
                "id": id, "session_id": session, "issue_id": issue, "sort_order": order,
            }))
            .expect("link decodes")
        };
        let links = vec![
            link("l1", "root", "i-ten", serde_json::json!("10")),
            link("l2", "root", "i-two", serde_json::json!("2")),
            link("l3", "other", "i-x", serde_json::json!("1")),
            link("l4", "root", "i-three", serde_json::json!(3.0)),
        ];
        assert_eq!(ordered_issue_ids(links, "root"), vec!["i-two", "i-three", "i-ten"]);
    }

    /// The pickup's input shapes wake the pass, everything else is ignored
    /// (NEW-2: no event feed: the server fires agent triggers).
    #[test]
    fn deltas_route_to_the_worker() {
        assert_eq!(delta_work("sessions"), Some(DaemonWork::Pickup));
        assert_eq!(delta_work("messages"), Some(DaemonWork::Pickup));
        // #EXP-1730: no longer synced by the daemon.
        assert_eq!(delta_work("conversations"), None);
        assert_eq!(delta_work("session_issues"), Some(DaemonWork::Pickup));
        // EXP-1542: a move's record re-plans (its source hands off).
        assert_eq!(delta_work("events"), Some(DaemonWork::Pickup));
        assert_eq!(delta_work("issue_events"), None);
        assert_eq!(delta_work("labels"), None);
    }

    /// The pickup never plans over a cold store: it waits for ALL of its
    /// shapes' first `up-to-date`.
    #[test]
    fn the_pickup_waits_for_its_shapes_first_sync() {
        let synced = SyncedShapes::default();
        assert!(!synced.ready(PICKUP_SHAPES));
        assert!(synced.mark("sessions"));
        assert!(!synced.mark("sessions"), "only the first up-to-date counts");
        assert!(!synced.ready(PICKUP_SHAPES));
        synced.mark("messages");
        // #EXP-1730: a message names its own session: nothing else gates it.
        assert!(synced.ready(PICKUP_SHAPES));
    }

    /// One attempt per session at a time; a panicking attempt still lets go.
    #[test]
    fn an_in_flight_session_takes_no_second_attempt() {
        let set = Arc::new(Mutex::new(HashMap::new()));
        let begin = |id: &str| {
            lock_or_recover(&set).insert(id.to_string(), Instant::now()).is_none().then(|| InFlight {
                set: Arc::clone(&set),
                session_id: id.to_string(),
            })
        };
        let first = begin("s1").expect("first attempt");
        assert!(begin("s1").is_none());
        assert!(begin("s2").is_some(), "other sessions are independent");
        drop(first);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = begin("s1").expect("free again");
            panic!("prepare blew up");
        }));
        assert!(begin("s1").is_some(), "a crashed attempt must not wedge its row");
    }

    /// EXP-1292: a wake that handed nothing (the wake was refused) is not
    /// settled, so its row backs off instead of replanning at once; NEW-45:
    /// a claim another process holds backs off the same way (it retries).
    #[test]
    fn a_wake_that_handed_nothing_backs_off() {
        assert!(woke(Ok(vec!["m1".to_string()])));
        assert!(!woke(Ok(Vec::new())));
        assert!(!woke(Err(coding::pickup::WakeError::Other("brief failed".to_string()))));
        assert!(!woke(Err(coding::pickup::WakeError::Contended)));
    }

    /// A foreground `code`/`run` mid-start holds the gate the pass checks.
    #[test]
    fn a_foreground_start_parks_the_daemons_launches() {
        let dir = std::env::temp_dir().join(format!("exp-cli-fg-gate-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!foreground_start_held(&dir));
        let held = coding::pickup::ClaimLock::try_acquire(&dir, launch::FOREGROUND_START_LOCK)
            .unwrap()
            .expect("the foreground takes it");
        assert!(foreground_start_held(&dir));
        drop(held);
        assert!(!foreground_start_held(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-746 (D9): the cap LISTS and their three tests moved into
    /// `coding::doctor` — one const for both hosts. What stays here is the
    /// call-through: this daemon must advertise exactly that shared list.
    #[test]
    fn daemon_advertises_the_shared_caps() {
        // The shared list, then this daemon's own `update-check` (#EXP-1628).
        let mut shared = coding::device_caps(&advert(&["claude"]));
        shared.push(UPDATE_CHECK_CAP.to_string());
        // #FEED-295: device-to-device transfers.
        shared.push(steer::file_transfer::CAP.to_string());
        shared.push(ci_runner::ECODE_JOBS_CAP.to_string());
        shared.push(ci_runner::CI_RUNNER_CAP.to_string());
        if crate::actions_runner::platform_asset().is_some() {
            shared.push(crate::actions_runner::ACTIONS_RUNNER_CAP.to_string());
        }
        // #FEED-244: the app screenshot renderer, where this machine has one.
        if updater::app_shot::capable() {
            shared.push(updater::app_shot::CAP.to_string());
        }
        assert_eq!(device_caps_with(&advert(&["claude"]), false), shared);
        let caps = device_caps_with(&advert(&["claude"]), false);
        for cap in coding::DEVICE_CAPS {
            assert!(caps.contains(&cap.to_string()), "missing build cap {cap}");
        }
        for cap in coding::RUN_CAPS {
            assert!(caps.contains(&cap.to_string()), "missing run cap {cap}");
        }
        // Nothing runnable = build caps only.
        let signed_out = device_caps_with(&advert(&[]), false);
        // + update-check + file-transfer (#FEED-295) + ecode-jobs (#EXP-1616) + ci-runner (+ actions-runner) (#EXP-1617).
        let actions = usize::from(crate::actions_runner::platform_asset().is_some());
        // + app-screenshot where a renderer is (#FEED-244).
        let shot = usize::from(updater::app_shot::capable());
        assert_eq!(signed_out.len(), coding::DEVICE_CAPS.len() + 4 + actions + shot);
        assert!(signed_out.contains(&"agent-login".to_string()));
        assert!(!signed_out.contains(&"triggers".to_string()));
        assert!(!signed_out.contains(&"automations".to_string()), "nor the legacy trigger cap");
    }

    /// #EXP-1941: `call-seal` follows the key holder, and a changed cap list
    /// is a register trigger: the holder is installed after the launch
    /// register, a register that carries the cap follows; it goes, and the
    /// cap leaves the row.
    #[test]
    fn the_call_seal_cap_follows_the_key_holder_and_registers() {
        let cap = "call-seal".to_string();
        let launch = device_caps_with(&advert(&["claude"]), false);
        let with_holder = device_caps_with(&advert(&["claude"]), true);
        assert!(!launch.contains(&cap) && with_holder.contains(&cap));
        assert_eq!(with_holder.len(), launch.len() + 1);
        assert!(!caps_changed(None, &with_holder), "no register landed yet: the retry path has it");
        assert!(!caps_changed(Some(&launch), &launch));
        assert!(caps_changed(Some(&launch), &with_holder), "the holder came: register again");
        assert!(caps_changed(Some(&with_holder), &launch), "the holder went: the cap leaves the row");
    }

    /// The daemon's shapes are real shapes (the v2 pickup trio once
    /// #EXP-1294's specs land — until then the pipeline skips them), and
    /// deliberately NOT the desktop's whole set.
    /// #EXP-1821: a pass reads the messages of this device's live rows and
    /// of the engines it holds, never the whole team's.
    #[test]
    fn a_pass_reads_only_its_own_sessions_messages() {
        let row = |id: &str, device: &str, status: &str| -> SessionRow {
            serde_json::from_value(serde_json::json!({"id": id, "device_id": device, "status": status})).unwrap()
        };
        let rows = vec![
            row("queued-here", "d1", "queued"),
            row("idle-here", "d1", "idle"),
            row("ended-here", "d1", "ended"),
            row("elsewhere", "d2", "running"),
            row("moved-away", "d2", "running"),
        ];
        assert_eq!(
            pickup_session_ids(&rows, "d1", ["moved-away".to_string(), "idle-here".to_string()]),
            ["idle-here", "moved-away", "queued-here"]
        );
    }

    #[test]
    fn daemon_shapes_are_a_real_subset() {
        assert!(DAEMON_SHAPES.len() < 20);
        for shape in DAEMON_SHAPES {
            let pending_v2 = ["sessions", "messages", "session_issues"].contains(shape);
            assert!(
                pending_v2 || sync::shapes::shape_by_name(shape).is_some(),
                "{shape} is not a real shape"
            );
        }
        for shape in PICKUP_SHAPES {
            assert!(DAEMON_SHAPES.contains(shape));
        }
        // #EXP-2231: the sandbox decides from this device's synced row.
        assert!(DAEMON_SHAPES.contains(&"devices"));
    }

    /// #EXP-2231: `decide`, the label and the allowed hosts from the rows the
    /// daemon's own pipeline stored (Electric's text values).
    #[test]
    fn the_sandbox_reads_the_daemons_synced_device_row() {
        use sync::protocol::{RowKey, ShapeMessage};
        let dir = std::env::temp_dir().join(format!("exp-sandbox-rows-{}", std::process::id()));
        let store = sync::store::ShapeStore::open(&dir.join("sync-cli.sqlite")).unwrap();
        let insert = |value: serde_json::Value| ShapeMessage::Insert {
            key: RowKey::Single(value["id"].as_str().unwrap().to_string()),
            value: value.as_object().unwrap().clone(),
        };
        let put = |shape: &str, rows: Vec<serde_json::Value>| {
            let spec = sync::shapes::shape_by_name(shape).unwrap();
            store.apply_batch(spec, &rows.into_iter().map(insert).collect::<Vec<_>>(), None).unwrap();
        };
        put(
            "devices",
            vec![
                serde_json::json!({"id": "row-1", "device_id": "dev-1", "user_id": "owner", "label": "mint", "sandbox": "true", "sandbox_hosts": "{10.0.0.5:5432,127.0.0.1:22}", "shared_team_ids": "{t1}"}),
                serde_json::json!({"id": "row-2", "device_id": "dev-2", "user_id": "owner", "label": "other", "sandbox": "false"}),
            ],
        );
        put(
            "sessions",
            vec![
                serde_json::json!({"id": "root-mira", "user_id": "mira", "team_id": "t1"}),
                serde_json::json!({"id": "root-owner", "user_id": "owner", "team_id": "t1"}),
            ],
        );
        let child = |root: &str| -> SessionRow { serde_json::from_value(serde_json::json!({"id": format!("c-{root}"), "root_id": root, "parent_id": root, "user_id": "owner", "team_id": "t1"})).unwrap() };
        let rows = sandbox_rows(&store, "dev-1", &child("root-mira"));
        let device = rows.device.as_ref().expect("this device's row");
        assert_eq!(device.label.as_deref(), Some("mint"));
        assert_eq!(rows.root_user_id.as_deref(), Some("mira"));
        assert!(coding::session_sandbox::decide(&child("root-mira"), &rows), "a teammate's tree is sandboxed");
        assert!(!coding::session_sandbox::decide(&child("root-owner"), &sandbox_rows(&store, "dev-1", &child("root-owner"))), "the owner's own is not");
        assert!(!coding::session_sandbox::decide(&child("root-mira"), &sandbox_rows(&store, "dev-2", &child("root-mira"))), "a device with the sandbox off");
        // The owner's allowed hosts reach the launcher (loopback never).
        let hosts = coding::session_sandbox::resolve_hosts(&device.sandbox_hosts);
        assert_eq!(hosts, vec![("10.0.0.5".to_string(), "10.0.0.5:5432".parse().unwrap())]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
