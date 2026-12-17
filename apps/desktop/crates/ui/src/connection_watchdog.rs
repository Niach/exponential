//! #EDE-293: the app's half of [`coding::offline_watchdog`]: the
//! environment its rule acts through, on a thread of its own.
//!
//! - The device loop ([`crate::device_sync`]) arms it with what a bare
//!   presence beat needs ([`note_beat_probe`]) and records every accepted
//!   beat ([`coding::offline_watchdog::record_online`]); its last account's
//!   sign-out disarms it ([`disarm`]).
//! - The control channel hands it a redialer per account
//!   ([`set_redialer`]).
//! - A reconnect drops the HTTP client for a fresh one, redials every
//!   control socket, asks the loop to beat and beats from this thread.
//! - A restart asks the foreground first (a clean quit; eDE starts its
//!   component again, a standalone app relaunches itself); a foreground
//!   that does not answer within [`HARD_EXIT_AFTER`] is stuck, and this
//!   thread ends the process itself.
//!
//! [`reconnect_now`] is the same reconnect on demand (eDE's tray).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use coding::offline_watchdog::{self as rule, Reach, Watchdog, WatchdogEnv, Why};
use gpui::App;

/// A restart the foreground did not carry out within this long = the
/// foreground is stuck: the watchdog thread exits the process itself.
const HARD_EXIT_AFTER: Duration = Duration::from_secs(30);
/// The plain TCP probe's budget.
const PROBE_BUDGET: Duration = Duration::from_secs(5);

/// What a bare presence beat needs, from the loop's last snapshot.
#[derive(Clone)]
pub(crate) struct BeatProbe {
    pub trpc: Arc<api::TrpcClient>,
    pub device_id: String,
    pub active_sessions: u32,
    pub live_session_ids: Option<Vec<String>>,
}

#[derive(Default)]
struct Shared {
    probe: Option<BeatProbe>,
    redialers: HashMap<String, steer::control_channel::Redialer>,
    check_in: Option<Arc<AtomicBool>>,
}

fn shared() -> &'static Mutex<Shared> {
    static SHARED: OnceLock<Mutex<Shared>> = OnceLock::new();
    SHARED.get_or_init(Default::default)
}

fn lock() -> std::sync::MutexGuard<'static, Shared> {
    shared().lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Asked of the foreground by the watchdog thread.
static RESTART_ASKED: AtomicBool = AtomicBool::new(false);

/// The loop's snapshot: arms the watchdog (once a loop runs, offline is a
/// fault) and keeps what its own beat sends current.
pub(crate) fn note_beat_probe(probe: BeatProbe, check_in: Arc<AtomicBool>) {
    let mut shared = lock();
    shared.probe = Some(probe);
    shared.check_in = Some(check_in);
    drop(shared);
    rule::arm();
}

/// The last account's loop stopped (signed out): offline is expected.
pub(crate) fn disarm() {
    lock().probe = None;
    rule::disarm();
}

/// The control channel of `account_id` (re)started.
pub(crate) fn set_redialer(account_id: &str, redialer: steer::control_channel::Redialer) {
    lock().redialers.insert(account_id.to_string(), redialer);
}

pub(crate) fn forget_redialer(account_id: &str) {
    lock().redialers.remove(account_id);
}

/// Start the watchdog thread and its foreground half, once per process.
pub(crate) fn install(cx: &mut App) {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    let spawned = std::thread::Builder::new().name("offline-watchdog".into()).spawn(|| {
        let mut dog = Watchdog::default();
        let mut env = AppEnv::default();
        loop {
            std::thread::sleep(rule::LOOK);
            match dog.tick(Instant::now(), &mut env) {
                rule::Step::Idle => {}
                rule::Step::Reconnected { why, back } => {
                    if back {
                        log::info!("[offline-watchdog] {why}: reconnected, the device is online");
                    } else {
                        log::warn!("[offline-watchdog] {why}: reconnect sent, the device is still offline");
                    }
                }
                rule::Step::Restarted(why) => log::error!("[offline-watchdog] {why}: restarting the app"),
            }
        }
    });
    if let Err(err) = spawned {
        log::warn!("[offline-watchdog] could not start: {err}");
        return;
    }
    // The foreground half: a restart asked by the thread quits cleanly here.
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(Duration::from_secs(1)).await;
        if RESTART_ASKED.load(Ordering::SeqCst) {
            let _ = cx.update(|cx| {
                if crate::ede_component::is_component() {
                    // eDE starts its component again when it ends.
                    crate::quit_reason::quit("the offline watchdog", cx);
                } else {
                    crate::quit_reason::note("the offline watchdog");
                    crate::update::relaunch(None, cx);
                }
            });
            return;
        }
    })
    .detach();
}

/// Reconnect now (eDE's tray "Reconnect"): the watchdog's reconnect, beat
/// included, off the caller's thread.
pub fn reconnect_now() {
    let _ = std::thread::Builder::new().name("offline-watchdog-reconnect".into()).spawn(|| {
        let mut env = AppEnv::default();
        let why = Why::Offline(Duration::ZERO);
        env.reconnect(&why);
        match env.direct_beat() {
            Some(Ok(())) => {
                rule::record_online();
                log::info!("[offline-watchdog] reconnect asked: the device is online");
            }
            Some(Err(err)) => log::warn!("[offline-watchdog] reconnect asked: still offline ({err})"),
            None => log::info!("[offline-watchdog] reconnect asked: no account to beat for"),
        }
    });
}

/// Whether the device reads online to this process: an accepted beat
/// within the server's online window.
pub fn is_online() -> bool {
    rule::offline_for(Instant::now()).is_some_and(|offline| offline < rule::OFFLINE_AFTER)
}

#[derive(Default)]
struct AppEnv {
    stillness: Option<(Instant, observability::stall::Stillness)>,
}

impl WatchdogEnv for AppEnv {
    fn offline_for(&self, now: Instant) -> Option<Duration> {
        rule::offline_for(now)
    }

    fn stalled_for(&mut self) -> Duration {
        let (origin, stillness) =
            self.stillness.get_or_insert_with(|| (Instant::now(), observability::stall::Stillness::default()));
        stillness.look(origin.elapsed(), observability::stall::beats())
    }

    fn network(&mut self) -> Option<u64> {
        rule::network_fingerprint()
    }

    fn reconnect(&mut self, why: &Why) {
        api::http::reset_blocking(&format!("offline watchdog: {why}"));
        let shared = lock();
        for redialer in shared.redialers.values() {
            redialer.redial_now();
        }
        if let Some(check_in) = &shared.check_in {
            check_in.store(true, Ordering::SeqCst);
        }
    }

    fn direct_beat(&mut self) -> Option<Result<(), api::error::ApiError>> {
        let probe = lock().probe.clone()?;
        let input = api::devices::HeartbeatInput {
            device_id: &probe.device_id,
            active_sessions: probe.active_sessions,
            live_session_ids: probe.live_session_ids.as_deref(),
            draining_for_update: coding::pickup::turns_held(),
            ..api::devices::HeartbeatInput::default()
        };
        Some(api::devices::heartbeat(&probe.trpc, &input).map(drop))
    }

    fn reach(&mut self) -> Reach {
        match lock().probe.as_ref().map(|probe| probe.trpc.base_url().to_string()) {
            Some(base) => rule::tcp_probe(&base, PROBE_BUDGET),
            None => Reach::Unreachable,
        }
    }

    fn last_restart(&self) -> Option<SystemTime> {
        rule::read_restart_marker(&api::default_data_dir())
    }

    fn restart(&mut self, why: &Why) {
        rule::write_restart_marker(&api::default_data_dir());
        log::error!("[offline-watchdog] {why}: asking the app to restart");
        RESTART_ASKED.store(true, Ordering::SeqCst);
        std::thread::sleep(HARD_EXIT_AFTER);
        // Still here: the foreground never ran the quit.
        log::error!("[offline-watchdog] the foreground did not quit within {HARD_EXIT_AFTER:?}: exiting");
        if !crate::ede_component::is_component() {
            let exe = std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok());
            if let Some(exe) = exe {
                if let Err(err) = relaunch_after_exit(&exe, std::process::id()) {
                    log::error!("[offline-watchdog] the relaunch did not start: {err}");
                }
            }
        }
        log::logger().flush();
        std::process::exit(70);
    }
}

/// Start `exe` once this process (`pid`) has gone. Windows: the app waits
/// itself (`--relaunch-after`, FEED-189); elsewhere a shell waits, since
/// the single-instance guard there would hand a too-early start to the
/// process that is exiting.
fn relaunch_after_exit(exe: &std::path::Path, pid: u32) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        coding::process::spawn_after_exit(exe, pid)
    }
    #[cfg(not(windows))]
    {
        use std::process::Stdio;
        // #EXP-2820: disclaimed on macOS like every helper the app starts
        // (the relaunched app is its own responsible process either way).
        terminal::process::background_command("/bin/sh")
            .arg("-c")
            .arg(r#"while kill -0 "$1" 2>/dev/null; do sleep 0.5; done; exec "$0""#)
            .arg(exe)
            .arg(pid.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(drop)
    }
}
