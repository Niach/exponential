//! #EDE-293: the offline watchdog. On 2026-12-15 mint's app stopped
//! heartbeating at 01:13Z while the process ran on, and the machine read
//! offline for 40 minutes (every mint session, CI job and merge with it)
//! until someone killed the app. Nothing in the process noticed.
//!
//! The rule, looked at every [`LOOK`] from a plain OS thread (never gpui's
//! executors, which a stuck main thread or a full background pool stops):
//!
//! - **Reconnect** when the device has been offline (no accepted heartbeat)
//!   for [`OFFLINE_AFTER`], again every [`RECONNECT_EVERY`] while it stays
//!   so, and at once after a resume (the look's own gap > [`RESUME_GAP`])
//!   or a network change ([`network_fingerprint`]). A reconnect is: a fresh
//!   HTTP client, the control socket redialed, a beat asked of the loop, and
//!   a bare presence beat sent from the watchdog's own thread, which brings
//!   the device back online even when the loop itself is stuck.
//! - **Restart the process** (the last resort, at most once per
//!   [`RESTART_FLOOR`]) when either
//!   - the device has been offline [`RESTART_AFTER`], the watchdog's own beat
//!     fails in our HTTP stack (a transport error, never an answer from the
//!     server: a 401, 426 or 5xx is not ours to fix by restarting) while a
//!     plain TCP connect to the instance succeeds, or fails with EMFILE: the
//!     network is fine, this process is not; or
//!   - a watched loop (the main thread, the heartbeat loop:
//!     `stall_watch`'s counters) has not moved for [`WEDGED_AFTER`].
//!
//! The rule is [`Watchdog::tick`] over a [`WatchdogEnv`]; the app supplies
//! the environment (`ui::connection_watchdog`).

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use api::error::ApiError;

/// The watchdog's period.
pub const LOOK: Duration = Duration::from_secs(5);
/// Offline this long (no accepted heartbeat) = reconnect. The server's online
/// window is 90 s; a regular beat goes every 30 s.
pub const OFFLINE_AFTER: Duration = Duration::from_secs(60);
/// While offline, a reconnect at most this often.
pub const RECONNECT_EVERY: Duration = Duration::from_secs(30);
/// A look this late after the previous one = the machine slept (or the
/// process was stopped): reconnect at once.
pub const RESUME_GAP: Duration = Duration::from_secs(15);
/// Offline this long with the network fine = restart the process.
pub const RESTART_AFTER: Duration = Duration::from_secs(5 * 60);
/// A watched loop standing still this long = restart the process.
pub const WEDGED_AFTER: Duration = Duration::from_secs(10 * 60);
/// At most one watchdog restart per this long (persisted: a restart loop on
/// a broken machine would cut every session over and over).
pub const RESTART_FLOOR: Duration = Duration::from_secs(30 * 60);

/// The persisted stamp of the last watchdog restart (unix seconds).
pub const RESTART_MARKER: &str = "offline-watchdog.restart";

/// Process start, the origin of [`LAST_ONLINE`].
fn origin() -> Instant {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    *ORIGIN.get_or_init(Instant::now)
}

/// Milliseconds after [`origin`] of the last accepted heartbeat, + 1 (0 =
/// never online in this process).
static LAST_ONLINE: AtomicU64 = AtomicU64::new(0);
/// Milliseconds after [`origin`] the watchdog was armed, + 1 (0 = disarmed:
/// signed out, offline on purpose).
static ARMED_AT: AtomicU64 = AtomicU64::new(0);

fn stamp(at: Instant) -> u64 {
    at.saturating_duration_since(origin()).as_millis() as u64 + 1
}

fn since(stamp: u64, now: Instant) -> Option<Duration> {
    (stamp != 0).then(|| now.saturating_duration_since(origin() + Duration::from_millis(stamp - 1)))
}

/// The server accepted a heartbeat (or a register): the device is online.
pub fn record_online() {
    LAST_ONLINE.store(stamp(Instant::now()), Ordering::Release);
}

/// A signed-in account's loop runs: from now on, offline is a fault.
/// Repeated calls keep the first stamp.
pub fn arm() {
    let _ = ARMED_AT.compare_exchange(0, stamp(Instant::now()), Ordering::AcqRel, Ordering::Acquire);
}

/// Signed out: offline is expected.
pub fn disarm() {
    ARMED_AT.store(0, Ordering::Release);
}

/// How long the device has been offline at `now`: since the last accepted
/// beat, or since arming when there was none (or it was before). `None` =
/// disarmed.
pub fn offline_for(now: Instant) -> Option<Duration> {
    let armed = since(ARMED_AT.load(Ordering::Acquire), now)?;
    let online = since(LAST_ONLINE.load(Ordering::Acquire), now).unwrap_or(armed);
    Some(online.min(armed))
}

/// Why the watchdog acted (its log line).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    Offline(Duration),
    Resumed(Duration),
    NetworkChanged,
    Wedged(Duration),
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Why::Offline(d) => write!(f, "offline for {} s", d.as_secs()),
            Why::Resumed(d) => write!(f, "resumed after {} s", d.as_secs()),
            Why::NetworkChanged => write!(f, "the network changed"),
            Why::Wedged(d) => write!(f, "a watched loop stood still for {} s", d.as_secs()),
        }
    }
}

/// A plain TCP connect to the instance ([`tcp_probe`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// It connected: the network is fine.
    Reachable,
    /// This process could not open a socket (EMFILE): ours to fix.
    OutOfFiles,
    /// It did not connect: the network (or the server) is down.
    Unreachable,
}

/// What the watchdog needs from the app.
pub trait WatchdogEnv {
    /// [`offline_for`] (injected for tests).
    fn offline_for(&self, now: Instant) -> Option<Duration>;
    /// The longest a watched loop has stood still.
    fn stalled_for(&mut self) -> Duration;
    /// [`network_fingerprint`].
    fn network(&mut self) -> Option<u64>;
    /// A fresh HTTP client, the control socket redialed, a beat asked.
    fn reconnect(&mut self, why: &Why);
    /// A bare presence beat from this thread. `None` = nothing to beat with
    /// (no account's client yet).
    fn direct_beat(&mut self) -> Option<Result<(), ApiError>>;
    /// [`tcp_probe`] against the instance.
    fn reach(&mut self) -> Reach;
    /// The last watchdog restart, if any ([`read_restart_marker`]).
    fn last_restart(&self) -> Option<SystemTime>;
    /// Restart the process (stamps the marker first).
    fn restart(&mut self, why: &Why);
}

/// What one tick did (for the tests and the log).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Idle,
    /// Reconnected; `back` = the watchdog's own beat was accepted.
    Reconnected { why: Why, back: bool },
    Restarted(Why),
}

/// The watchdog's memory between looks.
#[derive(Default)]
pub struct Watchdog {
    last_look: Option<Instant>,
    network: Option<u64>,
    last_reconnect: Option<Instant>,
}

impl Watchdog {
    pub fn tick(&mut self, now: Instant, env: &mut dyn WatchdogEnv) -> Step {
        let gap = self.last_look.map(|last| now.saturating_duration_since(last));
        self.last_look = Some(now);
        let network = env.network();
        let network_changed = matches!((self.network, network), (Some(before), Some(after)) if before != after);
        if network.is_some() {
            self.network = network;
        }
        let offline = env.offline_for(now);
        let restart_allowed = env
            .last_restart()
            .is_none_or(|at| SystemTime::now().duration_since(at).map_or(true, |ago| ago >= RESTART_FLOOR));

        // A resume (or a stopped process) is no stall of its own.
        let resumed = gap.filter(|gap| *gap > RESUME_GAP);
        let stalled = env.stalled_for();
        if resumed.is_none() && stalled >= WEDGED_AFTER && restart_allowed {
            let why = Why::Wedged(stalled);
            env.restart(&why);
            return Step::Restarted(why);
        }

        let why = if let Some(gap) = resumed {
            Why::Resumed(gap)
        } else if network_changed {
            Why::NetworkChanged
        } else {
            match offline {
                Some(offline)
                    if offline >= OFFLINE_AFTER
                        && self
                            .last_reconnect
                            .is_none_or(|at| now.saturating_duration_since(at) >= RECONNECT_EVERY) =>
                {
                    Why::Offline(offline)
                }
                _ => return Step::Idle,
            }
        };
        self.last_reconnect = Some(now);
        env.reconnect(&why);
        let back = match env.direct_beat() {
            Some(Ok(())) => {
                record_online();
                true
            }
            Some(Err(err)) => {
                let ours = matches!(err, ApiError::Transport { .. });
                if let Some(offline) = offline.filter(|offline| *offline >= RESTART_AFTER) {
                    if ours && restart_allowed && env.reach() != Reach::Unreachable {
                        let why = Why::Offline(offline);
                        env.restart(&why);
                        return Step::Restarted(why);
                    }
                }
                false
            }
            None => false,
        };
        Step::Reconnected { why, back }
    }
}

/// `scheme://host[:port]/…` → `(host, port)`.
pub fn host_port(base_url: &str) -> Option<(String, u16)> {
    let (scheme, rest) = base_url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let default = match scheme {
        "https" | "wss" => 443,
        "http" | "ws" => 80,
        _ => return None,
    };
    // `[::1]:3000`, `host:3000`, `host`.
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (host, after) = v6.split_once(']')?;
        (host, after.strip_prefix(':'))
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    let port = match port {
        Some(port) => port.parse().ok()?,
        None => default,
    };
    (!host.is_empty()).then(|| (host.to_string(), port))
}

/// EMFILE / ENFILE.
fn out_of_files(err: &std::io::Error) -> bool {
    matches!(err.raw_os_error(), Some(23 | 24))
}

/// A plain TCP connect to `base_url`'s host, off our HTTP stack: the
/// lookup and the connect run on a thread of their own, given `budget`.
pub fn tcp_probe(base_url: &str, budget: Duration) -> Reach {
    use std::net::{TcpStream, ToSocketAddrs};
    let Some((host, port)) = host_port(base_url) else { return Reach::Unreachable };
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("offline-watchdog-probe".into()).spawn(move || {
        let reach = match (host.as_str(), port).to_socket_addrs() {
            Ok(addrs) => {
                let mut reach = Reach::Unreachable;
                for addr in addrs {
                    match TcpStream::connect_timeout(&addr, budget) {
                        Ok(_) => {
                            reach = Reach::Reachable;
                            break;
                        }
                        Err(err) if out_of_files(&err) => {
                            reach = Reach::OutOfFiles;
                            break;
                        }
                        Err(_) => {}
                    }
                }
                reach
            }
            Err(err) if out_of_files(&err) => Reach::OutOfFiles,
            Err(_) => Reach::Unreachable,
        };
        let _ = tx.send(reach);
    });
    match spawned {
        // No thread = no resources: this process is the fault.
        Err(err) if out_of_files(&err) => Reach::OutOfFiles,
        Err(_) => Reach::Unreachable,
        Ok(_) => rx.recv_timeout(budget * 2).unwrap_or(Reach::Unreachable),
    }
}

/// A fingerprint of the machine's routes and addresses: it moves when the
/// network does (Wi-Fi roam, cable, VPN). Linux reads `/proc/net`; elsewhere
/// `None` (the offline rule still applies).
pub fn network_fingerprint() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let route = std::fs::read_to_string("/proc/net/route").ok();
        let inet6 = std::fs::read_to_string("/proc/net/if_inet6").ok();
        (route.is_some() || inet6.is_some()).then(|| fingerprint_of(route.as_deref().unwrap_or(""), inet6.as_deref().unwrap_or("")))
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// #EDE-354: the interfaces a container, VM or bridge brings and takes
/// along: never the machine's way out. A docker container's start or stop
/// adds or drops a `veth*` (and its `br-*` routes); on a machine running
/// builds in containers that moved the fingerprint several times a minute,
/// and every move rebuilt the HTTP client, redialed steer and replayed the
/// open chats: seconds of the UI thread each time (the hangs while typing).
pub fn is_virtual_interface(name: &str) -> bool {
    const PREFIXES: &[&str] = &["veth", "docker", "br-", "virbr", "vnet", "vboxnet", "cni", "flannel", "podman", "lxc", "lxd"];
    PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

/// [`network_fingerprint`] over `/proc/net/route` and `/proc/net/if_inet6`'s
/// text: the virtual interfaces' lines ([`is_virtual_interface`]) and the
/// route table's counters (Use, RefCnt) stay out of it.
pub fn fingerprint_of(route: &str, inet6: &str) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for line in route.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.first().is_some_and(|iface| is_virtual_interface(iface)) {
            continue;
        }
        let kept: Vec<&str> = fields.iter().enumerate().filter(|(i, _)| !matches!(i, 4 | 5)).map(|(_, f)| *f).collect();
        kept.hash(&mut hasher);
    }
    for line in inet6.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.get(5).is_some_and(|iface| is_virtual_interface(iface)) {
            continue;
        }
        fields.hash(&mut hasher);
    }
    hasher.finish()
}

/// The last watchdog restart's stamp in `data_dir`.
pub fn read_restart_marker(data_dir: &Path) -> Option<SystemTime> {
    let text = std::fs::read_to_string(data_dir.join(RESTART_MARKER)).ok()?;
    let secs: u64 = text.trim().parse().ok()?;
    Some(UNIX_EPOCH + Duration::from_secs(secs))
}

/// Stamp a watchdog restart now.
pub fn write_restart_marker(data_dir: &Path) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let _ = std::fs::write(data_dir.join(RESTART_MARKER), secs.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EDE-354: a container's veth or a bridge coming and going is no
    /// network change; the machine's own interfaces still are.
    #[test]
    fn container_interfaces_never_move_the_fingerprint() {
        let route = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\nenp7s0\t00000000\t0102A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n";
        let inet6 = "fe800000000000000000000000000001 02 40 20 80 enp7s0\n00000000000000000000000000000001 01 80 10 80 lo\n";
        let base = fingerprint_of(route, inet6);
        let with_container = fingerprint_of(
            &format!("{route}br-c1371583a084\t000012AC\t00000000\t0001\t0\t0\t0\t0000FFFF\t0\t0\t0\n"),
            &format!("{inet6}fe80000000000000a0b1c2fffed3e4f5 0d 40 20 80 veth72a5c3c\nfe80000000000000a0b1c2fffed3e4f6 0e 40 20 80 docker0\n"),
        );
        assert_eq!(base, with_container, "a container's interfaces moved the fingerprint");
        let counters = route.replace("\t0\t0\t100", "\t3\t981\t100");
        assert_eq!(base, fingerprint_of(&counters, inet6), "the route counters moved it");
        let roamed = route.replace("0102A8C0", "0101A8C0");
        assert_ne!(base, fingerprint_of(&roamed, inet6), "a new gateway is a network change");
        let vpn = format!("{inet6}fd7a115c00000000000000000000beef 0f 80 00 80 tailscale0\n");
        assert_ne!(base, fingerprint_of(route, &vpn), "a VPN coming up is a network change");
    }

    #[derive(Default)]
    struct Fake {
        offline: Option<Duration>,
        stalled: Duration,
        network: Option<u64>,
        beat: Option<Result<(), fn() -> ApiError>>,
        reach: Option<Reach>,
        last_restart: Option<SystemTime>,
        reconnects: Vec<Why>,
        restarts: Vec<Why>,
        reached: u32,
    }

    impl WatchdogEnv for Fake {
        fn offline_for(&self, _now: Instant) -> Option<Duration> {
            self.offline
        }
        fn stalled_for(&mut self) -> Duration {
            self.stalled
        }
        fn network(&mut self) -> Option<u64> {
            self.network
        }
        fn reconnect(&mut self, why: &Why) {
            self.reconnects.push(why.clone());
        }
        fn direct_beat(&mut self) -> Option<Result<(), ApiError>> {
            self.beat.map(|beat| beat.map_err(|make| make()))
        }
        fn reach(&mut self) -> Reach {
            self.reached += 1;
            self.reach.unwrap_or(Reach::Reachable)
        }
        fn last_restart(&self) -> Option<SystemTime> {
            self.last_restart
        }
        fn restart(&mut self, why: &Why) {
            self.restarts.push(why.clone());
        }
    }

    fn transport() -> ApiError {
        ApiError::Transport { message: "connection reset".into(), offline: false }
    }

    #[test]
    fn online_is_idle() {
        let mut env = Fake { offline: Some(Duration::from_secs(20)), ..Fake::default() };
        let mut dog = Watchdog::default();
        assert_eq!(dog.tick(Instant::now(), &mut env), Step::Idle);
        assert!(env.reconnects.is_empty());
    }

    #[test]
    fn disarmed_is_idle_however_long() {
        let mut env = Fake { offline: None, ..Fake::default() };
        let mut dog = Watchdog::default();
        assert_eq!(dog.tick(Instant::now(), &mut env), Step::Idle);
    }

    /// The EDE-293 case: the loop stopped beating, the network is fine. The
    /// watchdog reconnects after 60 s and its own beat brings the device back.
    #[test]
    fn offline_past_a_minute_reconnects_and_its_beat_brings_the_device_back() {
        let mut env = Fake { offline: Some(OFFLINE_AFTER), beat: Some(Ok(())), ..Fake::default() };
        let mut dog = Watchdog::default();
        let step = dog.tick(Instant::now(), &mut env);
        assert_eq!(step, Step::Reconnected { why: Why::Offline(OFFLINE_AFTER), back: true });
        assert_eq!(env.reconnects.len(), 1);
        assert!(env.restarts.is_empty());
    }

    #[test]
    fn reconnects_are_paced_while_offline() {
        let mut env = Fake { offline: Some(Duration::from_secs(90)), beat: Some(Err(transport)), ..Fake::default() };
        let mut dog = Watchdog::default();
        let start = Instant::now();
        let mut at = start;
        while at < start + Duration::from_secs(95) {
            dog.tick(at, &mut env);
            at += LOOK;
        }
        // 0 s, 30 s, 60 s, 90 s.
        assert_eq!(env.reconnects.len(), 4);
    }

    #[test]
    fn a_resume_reconnects_at_once() {
        let mut env = Fake { offline: Some(Duration::from_secs(1)), beat: Some(Ok(())), ..Fake::default() };
        let mut dog = Watchdog::default();
        let start = Instant::now();
        assert_eq!(dog.tick(start, &mut env), Step::Idle);
        let step = dog.tick(start + Duration::from_secs(600), &mut env);
        assert_eq!(step, Step::Reconnected { why: Why::Resumed(Duration::from_secs(600)), back: true });
    }

    #[test]
    fn a_network_change_reconnects_at_once() {
        let mut env = Fake { offline: Some(Duration::from_secs(1)), network: Some(1), beat: Some(Ok(())), ..Fake::default() };
        let mut dog = Watchdog::default();
        let start = Instant::now();
        assert_eq!(dog.tick(start, &mut env), Step::Idle);
        assert_eq!(dog.tick(start + LOOK, &mut env), Step::Idle);
        env.network = Some(2);
        assert_eq!(dog.tick(start + LOOK * 2, &mut env), Step::Reconnected { why: Why::NetworkChanged, back: true });
    }

    /// Offline 5 min, our HTTP stack fails, the server answers a plain TCP
    /// connect: the process is the fault, restart it.
    #[test]
    fn offline_five_minutes_with_the_network_fine_restarts() {
        let mut env = Fake { offline: Some(RESTART_AFTER), beat: Some(Err(transport)), ..Fake::default() };
        let mut dog = Watchdog::default();
        assert_eq!(dog.tick(Instant::now(), &mut env), Step::Restarted(Why::Offline(RESTART_AFTER)));
    }

    #[test]
    fn out_of_files_restarts_too() {
        let mut env = Fake {
            offline: Some(RESTART_AFTER),
            beat: Some(Err(transport)),
            reach: Some(Reach::OutOfFiles),
            ..Fake::default()
        };
        let mut dog = Watchdog::default();
        assert!(matches!(dog.tick(Instant::now(), &mut env), Step::Restarted(_)));
    }

    #[test]
    fn a_network_down_never_restarts() {
        let mut env = Fake {
            offline: Some(Duration::from_secs(3600)),
            beat: Some(Err(transport)),
            reach: Some(Reach::Unreachable),
            ..Fake::default()
        };
        let mut dog = Watchdog::default();
        assert!(matches!(dog.tick(Instant::now(), &mut env), Step::Reconnected { back: false, .. }));
        assert!(env.restarts.is_empty());
    }

    /// The server answered (signed out, too old, a 5xx): a restart fixes
    /// none of those.
    #[test]
    fn a_server_answer_never_restarts() {
        let answers: [fn() -> ApiError; 3] =
            [|| ApiError::Unauthorized, || ApiError::UpgradeRequired, || ApiError::Http { status: 502, message: String::new() }];
        for err in answers {
            let mut env = Fake { offline: Some(Duration::from_secs(3600)), beat: Some(Err(err)), ..Fake::default() };
            let mut dog = Watchdog::default();
            assert!(matches!(dog.tick(Instant::now(), &mut env), Step::Reconnected { back: false, .. }));
            assert!(env.restarts.is_empty());
            assert_eq!(env.reached, 0);
        }
    }

    #[test]
    fn at_most_one_restart_per_half_hour() {
        let mut env = Fake {
            offline: Some(RESTART_AFTER),
            beat: Some(Err(transport)),
            last_restart: Some(SystemTime::now() - Duration::from_secs(10 * 60)),
            ..Fake::default()
        };
        let mut dog = Watchdog::default();
        assert!(matches!(dog.tick(Instant::now(), &mut env), Step::Reconnected { .. }));
        assert!(env.restarts.is_empty());
        env.last_restart = Some(SystemTime::now() - RESTART_FLOOR);
        assert!(matches!(dog.tick(Instant::now() + RECONNECT_EVERY, &mut env), Step::Restarted(_)));
    }

    #[test]
    fn a_wedged_loop_restarts_even_while_online() {
        let mut env = Fake { offline: Some(Duration::ZERO), stalled: WEDGED_AFTER, ..Fake::default() };
        let mut dog = Watchdog::default();
        assert_eq!(dog.tick(Instant::now(), &mut env), Step::Restarted(Why::Wedged(WEDGED_AFTER)));
    }

    #[test]
    fn host_port_reads_instance_urls() {
        assert_eq!(host_port("https://app.exponential.at"), Some(("app.exponential.at".into(), 443)));
        assert_eq!(host_port("http://localhost:3000/"), Some(("localhost".into(), 3000)));
        assert_eq!(host_port("http://[::1]:5173/x"), Some(("::1".into(), 5173)));
        assert_eq!(host_port("local://desk"), None);
    }

    #[test]
    fn tcp_probe_tells_a_listener_from_nothing() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(tcp_probe(&format!("http://127.0.0.1:{port}"), Duration::from_secs(2)), Reach::Reachable);
        drop(listener);
        assert_eq!(tcp_probe(&format!("http://127.0.0.1:{port}"), Duration::from_secs(2)), Reach::Unreachable);
    }

    #[test]
    fn the_restart_marker_round_trips() {
        let dir = std::env::temp_dir().join(format!("offline-watchdog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read_restart_marker(&dir), None);
        write_restart_marker(&dir);
        let at = read_restart_marker(&dir).unwrap();
        assert!(SystemTime::now().duration_since(at).unwrap() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
