//! #EDE-327 (N1): whether the CLI daemon's unit, as its user manager holds
//! it now, is the unit the daemon started from.
//!
//! The judge ([`crate::user_manager::judge`]) reads the manager's view of
//! the unit at the moment the daemon asks. A drop-in or an edit, a reload,
//! a restart, then both taken back and reloaded again, leaves a daemon
//! started from another unit behind a clean view. A daemon is judged by
//! the view only if
//!
//! - the manager has not loaded its units since the daemon started, or
//! - this watch has followed, by name, every file systemd reads for the
//!   service since the last load before the daemon started, and none of
//!   them changed.
//!
//! The watch is one inotify instance on its own thread: the names that can
//! change this service in every folder of the manager's unit path
//! ([`RELEVANT`]), any entry of the generator, environment generator,
//! `environment.d` and `user.conf(.d)` folders, and every folder above
//! them for the next component (a folder replaced, removed, moved or
//! created counts as a change, and the path is watched again as it is
//! then). Anything it cannot follow (an overflow, a watched folder
//! unmounted, a FUSE mount on the paths, inotify limits, no manager to
//! ask) makes it lost: the daemon is asked, with the reason's sentence
//! (`packages/ede/fixtures/screen-consent.json`).
//!
//! The watch also keeps a connection to the manager open (#EDE-327 B1):
//! at every load it reads the unit as that load left it, and the daemon is
//! judged by the view only if that equals the view of the last load before
//! it started ([`crate::user_manager::same_view`]). Files changed without
//! an event (written through a shared mapping, on a file system whose
//! events or times cannot be trusted) are caught there: what counts is
//! what the manager loaded, not the files. The manager sends its signals
//! and replies in order on that connection, so the count of its finished
//! reloads says whether a load went by unread; a daemon started after a
//! load nobody read is asked.
//!
//! systemd wipes and rebuilds `$XDG_RUNTIME_DIR/systemd/generator*` at
//! every reload. Those folders are watched again (and scanned for the
//! names) when they reappear, not counted as lost: otherwise every reload
//! would ask. A file put there by hand is read only when the unit is
//! loaded without a reload (stopped, collected, started again); the scan
//! and the watch see it unless it is put there, read and removed again in
//! the moment between the folder's recreation and the watch on it.

use std::collections::{HashMap, HashSet};
use std::ffi::{CString, OsStr, OsString};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::user_manager::{Feed, Unit};

/// Why the daemon is asked although its release is signed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reason {
    /// It ran before the watch began, and the manager loaded its units
    /// again after it started.
    LoginGap,
    /// Its unit lacks the `UnsetEnvironment=` line (an older CLI's).
    OldUnit,
    /// A watched name changed after the last load before it started.
    UnitChanged,
    /// The watch could not follow every change.
    WatchLost,
    /// [`LASTING`] is off: every start of the daemon is asked once.
    EachStart,
}

/// #EDE-327: the one switch for the lasting permission. On, a signed
/// daemon its manager started from a unit proven to be the one it started
/// from is trusted without a question. Off, the judge refuses every start
/// of the CLI's daemon (asked once per process, [`Reason::EachStart`]);
/// everything else stays as it is.
pub const LASTING: bool = true;

const FIXTURE: &str = include_str!("../../../../../packages/ede/fixtures/screen-consent.json");

impl Reason {
    pub const ALL: [Reason; 5] = [Reason::LoginGap, Reason::OldUnit, Reason::UnitChanged, Reason::WatchLost, Reason::EachStart];

    pub fn code(self) -> &'static str {
        match self {
            Reason::LoginGap => "login_gap",
            Reason::OldUnit => "old_unit",
            Reason::UnitChanged => "unit_changed",
            Reason::WatchLost => "watch_lost",
            Reason::EachStart => "each_start",
        }
    }

    /// The one sentence the prompt's body ends with.
    pub fn sentence(self) -> &'static str {
        static TABLE: OnceLock<HashMap<String, String>> = OnceLock::new();
        let table = TABLE.get_or_init(|| {
            let v: serde_json::Value = serde_json::from_str(FIXTURE).expect("screen-consent.json");
            v["reasons"].as_array().into_iter().flatten().filter_map(|r| Some((r["code"].as_str()?.to_string(), r["sentence"].as_str()?.to_string()))).collect()
        });
        table.get(self.code()).map(String::as_str).unwrap_or("")
    }
}

/// Where, under `$XDG_RUNTIME_DIR`, the daemon is told it would be asked
/// now and why ("<pid> <start µs> <reason>"): written only, read by the
/// daemon alone, which checks everything itself before it restarts.
pub const HINT: &str = "exponential-desktop/screen-hint";

/// The names in a unit folder that change how `exponential-daemon.service`
/// starts: its file, its drop-ins, the prefix drop-ins of its name and the
/// drop-ins of every service.
pub const RELEVANT: &[&str] = &["exponential-daemon.service", "exponential-daemon.service.d", "exponential-.service.d", "service.d"];

/// What the watch has seen, in the manager's monotonic clock (µs).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// When the current watch began; none = no watch.
    pub since: Option<u64>,
    /// It could not follow every change since `since`.
    pub lost: bool,
    /// An earlier watch of this login was lost before this one began.
    pub resumed: bool,
    /// The manager's last load when the watch began.
    pub baseline_loaded: u64,
    /// When a watched name changed.
    pub changes: Vec<u64>,
    /// The manager's loads seen since.
    pub loads: Vec<u64>,
    /// The unit as each load read left it (None = not loaded), the last
    /// [`KEEP`].
    pub views: Vec<(u64, Option<Unit>)>,
    /// Loads went by unread between these two read ones.
    pub missed: Vec<(u64, u64)>,
}

/// How many views are kept (a daemon started before the oldest is asked).
const KEEP: usize = 256;

/// How long an examination waits for a watch behind its manager.
const CATCH_UP: Duration = Duration::from_secs(2);

/// Whether a daemon that started at `started` runs the unit the manager
/// shows now (`now`, its last load at `units_loaded`), by what `seen` holds.
pub fn verdict(seen: Option<&Seen>, started: u64, units_loaded: u64, now: Option<&Unit>) -> Result<(), Reason> {
    if units_loaded <= started {
        return Ok(());
    }
    let seen = seen.ok_or(Reason::WatchLost)?;
    let since = seen.since.ok_or(Reason::WatchLost)?;
    if seen.lost {
        return Err(Reason::WatchLost);
    }
    if started < since && seen.baseline_loaded > started {
        return Err(if seen.resumed { Reason::WatchLost } else { Reason::LoginGap });
    }
    // The last load before it started that is known (an unseen one only
    // makes this earlier: more changes count).
    let loaded = seen.loads.iter().copied().chain([seen.baseline_loaded]).filter(|l| *l <= started).max().unwrap_or(0);
    if seen.changes.iter().any(|c| *c >= loaded) {
        return Err(Reason::UnitChanged);
    }
    // #EDE-327 (B1): the view that load left, read; no load unread
    // between it and the start; the same view now.
    if seen.missed.iter().any(|(after, before)| started > *after && started < *before) {
        return Err(Reason::WatchLost);
    }
    // The watch has read the manager's load of now: that view and what went
    // by unread are kept together, so nothing before it is still uncounted.
    // A watch behind (a compositor stopped, then examining before the watch
    // has read its queue: found in the eDE VM) vouches for nothing.
    if !seen.views.iter().any(|(l, _)| *l == units_loaded) {
        return Err(Reason::WatchLost);
    }
    let Some((_, then)) = seen.views.iter().filter(|(l, _)| *l <= started).max_by_key(|(l, _)| *l).filter(|(l, _)| *l == loaded) else {
        return Err(Reason::WatchLost);
    };
    match (then, now) {
        (Some(then), Some(now)) if crate::user_manager::same_view(then, now) => Ok(()),
        (_, None) => Err(Reason::WatchLost),
        _ => Err(Reason::UnitChanged),
    }
}

/// What the watch asks the manager when it begins.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// The manager's unit path (`UnitPath`).
    pub unit_path: Vec<String>,
    pub main_pid: u32,
    /// The daemon's start and the manager's last load (monotonic µs).
    pub started: u64,
    pub units_loaded: u64,
    /// The unit as the manager shows it now.
    pub view: Option<Unit>,
}

/// Where the watch looks and how it asks.
#[derive(Clone)]
pub struct Config {
    pub home: PathBuf,
    pub runtime_dir: PathBuf,
    pub facts: Arc<dyn Fn() -> Result<Facts, String> + Send + Sync>,
    /// The manager's last load now (monotonic µs).
    pub loaded: Arc<dyn Fn() -> Result<u64, String> + Send + Sync>,
    /// Where the login-gap hint for the daemon goes (written only).
    pub hint: Option<PathBuf>,
    /// The folders whose every entry counts; none = [`any_dirs`].
    pub any_dirs: Option<Vec<PathBuf>>,
    /// The connection that follows the manager's loads (B1); none = no
    /// view is read (a test's watch of folders alone).
    pub feed: Option<Arc<dyn Fn() -> Result<Feed, String> + Send + Sync>>,
}

/// The watch, running on its own thread.
#[derive(Clone, Debug)]
pub struct Watch {
    seen: Arc<Mutex<Seen>>,
}

impl Watch {
    pub fn start(config: Config) -> Watch {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let shared = seen.clone();
        let spawned = std::thread::Builder::new().name("ede-unit-watch".into()).spawn(move || loop {
            run(&config, &shared);
            if let Ok(mut s) = shared.lock() {
                s.lost = true;
            }
            std::thread::sleep(Duration::from_secs(10));
        });
        if spawned.is_err() {
            tracing::warn!("the unit watch could not start: the CLI daemon is asked after a reload");
        }
        Watch { seen }
    }

    pub fn seen(&self) -> Seen {
        self.seen.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// What it has seen once it has read the load at `units_loaded`, for a
    /// daemon that started before that load: waits [`CATCH_UP`] for it at
    /// most ([`verdict`] asks if it is still behind). Off the loop only.
    pub fn caught_up(&self, started: u64, units_loaded: u64) -> Seen {
        let until = std::time::Instant::now() + CATCH_UP;
        loop {
            let seen = self.seen();
            if units_loaded <= started || seen.lost || seen.views.iter().any(|(l, _)| *l == units_loaded) || std::time::Instant::now() >= until {
                return seen;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The folders whose every entry counts: user generators and environment
/// generators, `environment.d`, `user.conf.d` (and `user.conf` itself, by
/// its parent's interest).
pub fn any_dirs(home: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for kind in ["user-generators", "user-environment-generators", "user.conf.d"] {
        for base in [home.join(".config/systemd"), home.join(".local/share/systemd"), PathBuf::from("/etc/systemd"), PathBuf::from("/run/systemd"), PathBuf::from("/usr/local/lib/systemd"), PathBuf::from("/usr/lib/systemd")] {
            dirs.push(base.join(kind));
        }
    }
    for base in [home.join(".config"), PathBuf::from("/etc"), PathBuf::from("/run"), PathBuf::from("/usr/local/lib"), PathBuf::from("/usr/lib")] {
        dirs.push(base.join("environment.d"));
    }
    dirs
}

/// The files that count as their names in their folder.
fn file_targets(home: &Path) -> Vec<PathBuf> {
    vec![home.join(".config/systemd/user.conf"), PathBuf::from("/etc/systemd/user.conf")]
}

pub fn now_monotonic() -> u64 {
    let mut ts: libc::timespec = unsafe { std::mem::zeroed() };
    // Safety: a valid timespec.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1_000_000 + ts.tv_nsec as u64 / 1_000
}

#[derive(Default, Debug)]
struct Wd {
    path: PathBuf,
    /// Every child counts.
    any: bool,
    /// These children count (and are armed further when they appear).
    names: HashSet<OsString>,
    /// Children systemd rebuilds at every reload (`generator*`).
    rebuilt: HashSet<OsString>,
    /// Its own deletion, move or unmount: lost (not for a rebuilt folder).
    lost_on_self: bool,
}

struct Inotify {
    fd: OwnedFd,
    wds: HashMap<i32, Wd>,
    by_path: HashMap<PathBuf, i32>,
}

const DIR_MASK: u32 = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE | libc::IN_MODIFY | libc::IN_ATTRIB | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF;

impl Inotify {
    fn new() -> Result<Inotify, String> {
        // Safety: no preconditions.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if fd < 0 {
            return Err(format!("inotify: {}", std::io::Error::last_os_error()));
        }
        // Safety: a new descriptor of ours.
        Ok(Inotify { fd: unsafe { OwnedFd::from_raw_fd(fd) }, wds: HashMap::new(), by_path: HashMap::new() })
    }

    /// Watches `path` (following a link) and returns its entry.
    fn watch(&mut self, path: &Path) -> Result<&mut Wd, String> {
        let c = CString::new(path.as_os_str().as_bytes()).map_err(|_| "a path with a NUL".to_string())?;
        // Safety: a valid descriptor and string.
        let wd = unsafe { libc::inotify_add_watch(self.fd.as_raw_fd(), c.as_ptr(), DIR_MASK) };
        if wd < 0 {
            return Err(format!("{}: {}", path.display(), std::io::Error::last_os_error()));
        }
        self.by_path.insert(path.to_path_buf(), wd);
        let entry = self.wds.entry(wd).or_default();
        entry.path = path.to_path_buf();
        Ok(entry)
    }
}

/// Every folder above `path` (from `/`), with the component below it.
fn ancestors(path: &Path) -> Vec<(PathBuf, OsString)> {
    let mut out = Vec::new();
    let mut current = PathBuf::from("/");
    for component in path.components().skip(1) {
        let name = component.as_os_str().to_os_string();
        out.push((current.clone(), name.clone()));
        current.push(name);
    }
    out
}

struct Targets {
    unit_dirs: Vec<PathBuf>,
    any: Vec<PathBuf>,
    files: Vec<PathBuf>,
    rebuilt_parent: PathBuf,
}

fn is_rebuilt(t: &Targets, path: &Path) -> bool {
    path.parent() == Some(t.rebuilt_parent.as_path()) && path.file_name().is_some_and(|n| n.as_bytes().starts_with(b"generator"))
}

/// Watches every target and the folders above it; idempotent.
fn arm(ino: &mut Inotify, t: &Targets) -> Result<(), String> {
    let all: Vec<&PathBuf> = t.unit_dirs.iter().chain(&t.any).chain(&t.files).collect();
    for target in all {
        // The folders above it, for the next component, down to the first
        // that does not exist.
        for (dir, name) in ancestors(target) {
            if !dir.is_dir() {
                break;
            }
            let rebuilt = is_rebuilt(t, &dir.join(&name));
            let wd = ino.watch(&dir)?;
            if rebuilt {
                wd.rebuilt.insert(name);
            } else {
                wd.names.insert(name);
            }
            wd.lost_on_self = true;
        }
        if !target.is_dir() {
            if target.exists() && t.files.contains(target) {
                // A file (a link followed): its own changes.
                ino.watch(target)?.lost_on_self = true;
            }
            continue;
        }
        let rebuilt = is_rebuilt(t, target);
        let any = t.any.contains(target);
        {
            let wd = ino.watch(target)?;
            wd.lost_on_self = !rebuilt;
            if any {
                wd.any = true;
            } else {
                wd.names.extend(RELEVANT.iter().map(|n| OsString::from(*n)));
            }
        }
        if !any {
            for name in RELEVANT {
                let inner = target.join(name);
                if inner.exists() {
                    // A drop-in folder: everything in it; a unit file (a
                    // link followed): its own changes.
                    let wd = ino.watch(&inner)?;
                    wd.any = inner.is_dir();
                    wd.lost_on_self = !rebuilt;
                }
            }
        }
    }
    Ok(())
}

/// FUSE mounted on, above or under a watched path (the person may mount
/// FUSE over a folder of theirs, and the manager would read it).
fn fuse_on_paths(t: &Targets) -> Option<String> {
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
    let paths: Vec<&PathBuf> = t.unit_dirs.iter().chain(&t.any).chain(&t.files).collect();
    for line in mounts.lines() {
        let Some((head, tail)) = line.split_once(" - ") else { continue };
        let fstype = tail.split(' ').next().unwrap_or("");
        if !fstype.starts_with("fuse") {
            continue;
        }
        let point = unescape(head.split(' ').nth(4).unwrap_or(""));
        let point = Path::new(&point);
        if paths.iter().any(|p| p.starts_with(point) || point.starts_with(p)) {
            return Some(format!("{} is mounted on {}", fstype, point.display()));
        }
    }
    None
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(u8::is_ascii_digit) {
            out.push(u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 4]).unwrap_or("0"), 8).unwrap_or(b'?'));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Only root can change `path`: every part of it that exists is root's
/// and writable by nobody else (a folder of the system's packages). Root
/// is past all of this anyway; its package upgrades are not asked about.
pub fn root_only(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let mut current = PathBuf::from("/");
    let mut parts = vec![current.clone()];
    for c in path.components().skip(1) {
        current.push(c);
        parts.push(current.clone());
    }
    parts.iter().filter_map(|p| std::fs::symlink_metadata(p).ok()).all(|m| m.uid() == 0 && (m.mode() & 0o022 == 0 || m.file_type().is_symlink()))
}

fn targets(config: &Config, facts: &Facts) -> Targets {
    let keep = |p: &PathBuf| !root_only(p);
    Targets {
        unit_dirs: facts.unit_path.iter().map(PathBuf::from).filter(keep).collect(),
        any: config.any_dirs.clone().unwrap_or_else(|| any_dirs(&config.home)).into_iter().filter(keep).collect(),
        files: file_targets(&config.home).into_iter().filter(keep).collect(),
        rebuilt_parent: config.runtime_dir.join("systemd"),
    }
}

/// One watch, until it is lost.
fn run(config: &Config, shared: &Mutex<Seen>) {
    let lost = |why: &str| {
        tracing::warn!("the CLI daemon's unit watch is lost: {why}");
    };
    // The unit path first (the folders to watch), then the watch, then the
    // baseline: what changes after the watch is armed is seen.
    let first = match (config.facts)() {
        Ok(f) => f,
        Err(e) => return lost(&format!("its user manager: {e}")),
    };
    let t = targets(config, &first);
    let mut ino = match Inotify::new() {
        Ok(i) => i,
        Err(e) => return lost(&e),
    };
    if let Err(e) = arm(&mut ino, &t) {
        return lost(&e);
    }
    let since = now_monotonic();
    let facts = match (config.facts)() {
        Ok(f) => f,
        Err(e) => return lost(&format!("its user manager: {e}")),
    };
    if facts.unit_path != first.unit_path {
        return lost("the manager's unit path changed");
    }
    if let Some(why) = fuse_on_paths(&t) {
        return lost(&why);
    }
    // The feed after the facts: its first view must be of the same load.
    let mut feed = match &config.feed {
        Some(open) => match open() {
            Ok(f) => Some(f),
            Err(e) => return lost(&format!("its user manager: {e}")),
        },
        None => None,
    };
    let first_view = match feed.as_mut().map(Feed::view) {
        Some(Ok(v)) if v.loaded == facts.units_loaded => Some(v),
        Some(Ok(_)) => return lost("the manager reloaded while the watch began"),
        Some(Err(e)) => return lost(&format!("its user manager: {e}")),
        None => None,
    };
    if let Ok(mut s) = shared.lock() {
        let resumed = s.resumed || s.lost;
        *s = Seen { since: Some(since), lost: false, resumed, baseline_loaded: facts.units_loaded, changes: Vec::new(), loads: vec![facts.units_loaded], views: Vec::new(), missed: Vec::new() };
        if let Some(v) = &first_view {
            s.views.push((v.loaded, v.unit.clone()));
        }
    }
    let mut read = first_view.map(|v| (v.reloads_done, v.loaded)).unwrap_or_default();
    tell(config, shared, Some(&facts));
    let mut last_loaded = facts.units_loaded;
    let mut last_look = std::time::Instant::now();
    let mountinfo = std::fs::File::open("/proc/self/mountinfo").ok();
    let mut pending_since: Option<u64> = None;
    let mut rearmed: Option<u64> = None;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let mut fds = vec![libc::pollfd { fd: ino.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
        if let Some(m) = &mountinfo {
            fds.push(libc::pollfd { fd: m.as_raw_fd(), events: libc::POLLPRI, revents: 0 });
        }
        let feed_at = fds.len();
        if let Some(f) = &feed {
            fds.push(libc::pollfd { fd: f.fd(), events: libc::POLLIN, revents: 0 });
        }
        let timeout = if pending_since.is_some() { 2_000 } else { 60_000 };
        // Safety: valid pollfds.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
        if n < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return lost("poll failed");
        }
        if let Some(f) = feed.as_mut() {
            if fds[feed_at].revents != 0 {
                if let Err(e) = f.pump() {
                    return lost(&format!("its user manager: {e}"));
                }
            }
            // A reload finished: the unit as it left it, read now.
            if f.reloads_done() > read.0 {
                match follow(f, shared, &mut read) {
                    Ok(true) => {
                        last_loaded = read.1;
                        tell(config, shared, None);
                    }
                    Ok(false) => {}
                    Err(e) => return lost(&format!("its user manager: {e}")),
                }
            }
        }
        if mountinfo.is_some() && fds[1].revents & (libc::POLLPRI | libc::POLLERR) != 0 {
            if let Some(why) = fuse_on_paths(&t) {
                return lost(&why);
            }
        }
        if fds[0].revents & libc::POLLIN != 0 {
            match read_events(&mut ino, &t, &mut buf) {
                Ok(events) => {
                    if events.changed {
                        let at = now_monotonic();
                        if let Ok(mut s) = shared.lock() {
                            s.changes.push(at);
                        }
                        pending_since = Some(at);
                        if let Err(e) = arm(&mut ino, &t) {
                            return lost(&e);
                        }
                    }
                    if let Some(at) = events.rearmed {
                        rearmed.get_or_insert(at);
                        pending_since.get_or_insert(at);
                    }
                }
                Err(why) => return lost(&why),
            }
        }
        // Once a minute: a load nothing here caused (the daemon told when
        // that load makes it asked).
        if pending_since.is_none() && last_look.elapsed() >= Duration::from_secs(60) {
            last_look = std::time::Instant::now();
            if let Ok(loaded) = (config.loaded)() {
                if loaded != last_loaded {
                    last_loaded = loaded;
                    if let Some(f) = feed.as_mut() {
                        if let Err(e) = follow(f, shared, &mut read) {
                            return lost(&format!("its user manager: {e}"));
                        }
                    }
                    tell(config, shared, None);
                }
            }
        }
        // After a change: the next load, so that a daemon started after
        // it is judged from it.
        if let Some(at) = pending_since {
            if let Ok(loaded) = (config.loaded)() {
                let new = shared.lock().map(|mut s| {
                    let new = !s.loads.contains(&loaded);
                    if new {
                        s.loads.push(loaded);
                    }
                    // A generator folder rebuilt by a reload and watched
                    // again only after that reload had loaded the units:
                    // the manager may have loaded this unit afresh from it
                    // unseen. The manager loads nothing else while it
                    // reloads, so a watch armed before the load leaves no
                    // such moment; one armed after counts as a change at
                    // that load (#EDE-327, the generator window).
                    if let Some(armed) = rearmed {
                        if new && loaded > 0 && armed >= loaded {
                            s.changes.push(loaded);
                        }
                    }
                    new
                });
                if new.unwrap_or(false) {
                    rearmed = None;
                }
                if loaded != last_loaded {
                    last_loaded = loaded;
                    if let Some(f) = feed.as_mut() {
                        if let Err(e) = follow(f, shared, &mut read) {
                            return lost(&format!("its user manager: {e}"));
                        }
                    }
                    tell(config, shared, None);
                }
                if loaded > at || now_monotonic().saturating_sub(at) > 120_000_000 {
                    pending_since = None;
                    rearmed = None;
                }
            }
        }
    }
}

/// Reads the unit as the manager's current load left it and keeps it;
/// `read` = the reloads finished and the load at the last view kept. More
/// than one reload finished since, or a new load with none: a load went by
/// unread, between those two. Whether a new view was kept.
fn follow(feed: &mut Feed, shared: &Mutex<Seen>, read: &mut (u64, u64)) -> Result<bool, String> {
    let v = feed.view()?;
    if v.loaded == read.1 && v.reloads_done == read.0 {
        return Ok(false);
    }
    if let Ok(mut s) = shared.lock() {
        if v.reloads_done > read.0 + 1 || (v.loaded != read.1 && v.reloads_done == read.0) {
            tracing::info!("the CLI daemon's unit: a load of its manager went by unread");
            s.missed.push((read.1, v.loaded));
            if s.missed.len() > KEEP {
                s.missed.remove(0);
            }
        }
        if !s.loads.contains(&v.loaded) {
            s.loads.push(v.loaded);
        }
        s.views.push((v.loaded, v.unit));
        if s.views.len() > KEEP {
            s.views.remove(0);
        }
    }
    *read = (v.reloads_done, v.loaded);
    Ok(true)
}

/// What a read of the queue found.
#[derive(Default)]
struct Events {
    /// A watched name changed.
    changed: bool,
    /// A rebuilt generator folder was watched again, at this time.
    rearmed: Option<u64>,
}

/// Tells the daemon (the hint, written only: nothing here reads it back)
/// whether it would be asked now and why, so that it may restart through
/// its manager when idle; it checks everything itself first.
fn tell(config: &Config, shared: &Mutex<Seen>, facts: Option<&Facts>) {
    let Some(hint) = &config.hint else { return };
    // No restart heals a question asked at every start.
    if !LASTING {
        let _ = std::fs::remove_file(hint);
        return;
    }
    let asked = match facts.cloned().map(Ok).unwrap_or_else(|| (config.facts)()) {
        Ok(f) if f.main_pid > 0 => {
            let seen = shared.lock().map(|s| s.clone()).unwrap_or_default();
            verdict(Some(&seen), f.started, f.units_loaded, f.view.as_ref()).err().map(|r| (f.main_pid, f.started, r))
        }
        _ => None,
    };
    match asked {
        Some((pid, started, reason)) => {
            if let Some(dir) = hint.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(hint, format!("{pid} {started} {}\n", reason.code()));
        }
        None => {
            let _ = std::fs::remove_file(hint);
        }
    }
}

/// Reads what is queued: whether a watched name changed; an error = lost.
fn read_events(ino: &mut Inotify, t: &Targets, buf: &mut [u8]) -> Result<Events, String> {
    let mut out = Events::default();
    loop {
        // Safety: a valid descriptor and buffer.
        let n = unsafe { libc::read(ino.fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::WouldBlock {
                return Ok(out);
            }
            return Err(format!("inotify read: {e}"));
        }
        if n == 0 {
            return Ok(out);
        }
        let mut at = 0usize;
        let header = std::mem::size_of::<libc::inotify_event>();
        while at + header <= n as usize {
            // Safety: the kernel wrote a whole event here.
            let event: libc::inotify_event = unsafe { std::ptr::read_unaligned(buf[at..].as_ptr().cast()) };
            let name_bytes = &buf[at + header..at + header + event.len as usize];
            let name = OsStr::from_bytes(name_bytes.split(|b| *b == 0).next().unwrap_or(&[]));
            at += header + event.len as usize;
            if event.mask & libc::IN_Q_OVERFLOW != 0 {
                return Err("events were lost (the queue overflowed)".into());
            }
            let Some(wd) = ino.wds.get(&event.wd) else { continue };
            if event.mask & (libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_UNMOUNT | libc::IN_IGNORED) != 0 && name.is_empty() {
                let rebuilt = is_rebuilt(t, &wd.path);
                // Unmounted: what is under it now was never seen.
                if event.mask & libc::IN_UNMOUNT != 0 && wd.lost_on_self && !rebuilt {
                    return Err(format!("{} was unmounted", wd.path.display()));
                }
                // Removed or moved: its parent's event names it too; the
                // watch goes (a moved folder would report from elsewhere)
                // and the path is watched again as it is now.
                let path = wd.path.clone();
                if !rebuilt && event.mask & (libc::IN_DELETE_SELF | libc::IN_MOVE_SELF) != 0 {
                    out.changed = true;
                }
                // It and every watch under it (a moved folder's files and
                // drop-in folders would report from where they went).
                let gone: Vec<i32> = ino.wds.iter().filter(|(w, entry)| **w == event.wd || (event.mask & libc::IN_MOVE_SELF != 0 && entry.path.starts_with(&path))).map(|(w, _)| *w).collect();
                for w in gone {
                    if event.mask & libc::IN_MOVE_SELF != 0 {
                        // Safety: a valid descriptor and a watch of it.
                        unsafe { libc::inotify_rm_watch(ino.fd.as_raw_fd(), w) };
                    }
                    if let Some(entry) = ino.wds.remove(&w) {
                        if ino.by_path.get(&entry.path) == Some(&w) {
                            ino.by_path.remove(&entry.path);
                        }
                    }
                }
                continue;
            }
            if name.is_empty() {
                // A watched file (or drop-in folder) itself changed.
                if wd.any || (wd.names.is_empty() && wd.rebuilt.is_empty()) {
                    out.changed = true;
                }
                continue;
            }
            if wd.any || wd.names.contains(name) {
                out.changed = true;
            } else if wd.rebuilt.contains(name) && event.mask & (libc::IN_CREATE | libc::IN_MOVED_TO) != 0 {
                // A rebuilt generator folder: watched again first, then what
                // it holds for this service counts (a clean regeneration
                // holds none of these names: no generator of the system's
                // writes them, and the person's generators are watched).
                let dir = wd.path.join(name);
                arm(ino, t)?;
                out.rearmed = Some(now_monotonic());
                if RELEVANT.iter().any(|n| dir.join(n).exists()) {
                    out.changed = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(since: u64, baseline_loaded: u64) -> Seen {
        Seen { since: Some(since), lost: false, resumed: false, baseline_loaded, changes: Vec::new(), loads: vec![baseline_loaded], views: vec![(baseline_loaded, Some(Unit::default()))], missed: Vec::new() }
    }

    /// A load seen and its view read (the unit as it was).
    fn load(s: &mut Seen, at: u64) {
        s.loads.push(at);
        s.views.push((at, Some(Unit::default())));
    }

    #[test]
    fn every_reason_has_one_plain_sentence() {
        for reason in Reason::ALL {
            let s = reason.sentence();
            assert!(s.starts_with("Asking"), "{reason:?}: {s}");
            assert!(s.ends_with('.') && s.matches(". ").count() == 0 && !s.contains('\n'), "{reason:?}: one sentence: {s}");
        }
    }

    #[test]
    fn no_reload_since_it_started_needs_no_watch() {
        assert_eq!(verdict(None, 100, 100, Some(&Unit::default())), Ok(()));
        assert_eq!(verdict(None, 100, 50, Some(&Unit::default())), Ok(()));
        assert_eq!(verdict(None, 100, 101, Some(&Unit::default())), Err(Reason::WatchLost));
    }

    #[test]
    fn the_login_gap_and_a_daemon_started_before_the_watch() {
        // Started at 100, the watch at 200: a load at 150 before the watch.
        assert_eq!(verdict(Some(&seen(200, 150)), 100, 300, Some(&Unit::default())), Err(Reason::LoginGap));
        // The last load before its start (50) at the watch: followed since.
        let mut followed = seen(200, 50);
        load(&mut followed, 300);
        assert_eq!(verdict(Some(&followed), 100, 300, Some(&Unit::default())), Ok(()));
        let mut changed = seen(200, 50);
        changed.changes.push(250);
        assert_eq!(verdict(Some(&changed), 100, 300, Some(&Unit::default())), Err(Reason::UnitChanged));
    }

    #[test]
    fn a_change_before_the_load_it_started_from_is_not_counted() {
        // The installer: the unit written (210), loaded (220), the daemon
        // restarted (230); an agent reloads later (400).
        let mut s = seen(200, 50);
        s.changes.push(210);
        load(&mut s, 220);
        load(&mut s, 400);
        assert_eq!(verdict(Some(&s), 230, 400, Some(&Unit::default())), Ok(()));
        // The load not seen: the change counts.
        s.loads.retain(|l| *l != 220);
        s.views.retain(|(l, _)| *l != 220);
        assert_eq!(verdict(Some(&s), 230, 400, Some(&Unit::default())), Err(Reason::UnitChanged));
        // A drop-in after the load it started from, taken back, reloaded.
        let mut s = seen(200, 50);
        load(&mut s, 220);
        s.changes.extend([240, 250]);
        assert_eq!(verdict(Some(&s), 230, 260, Some(&Unit::default())), Err(Reason::UnitChanged));
    }

    #[test]
    fn a_lost_watch_asks() {
        let mut s = seen(200, 50);
        s.lost = true;
        assert_eq!(verdict(Some(&s), 300, 400, Some(&Unit::default())), Err(Reason::WatchLost));
        assert_eq!(verdict(Some(&Seen::default()), 300, 400, Some(&Unit::default())), Err(Reason::WatchLost));
    }

    /// #EDE-327 (B1): what the manager loaded counts, not the files'
    /// events. A unit written through a mapping (no event), loaded, the
    /// daemon started, written back, loaded again: the view of the load it
    /// started from differs from the view now.
    #[test]
    fn the_view_it_started_from_counts_not_the_events() {
        let clean = Unit { exec_start: vec![crate::user_manager::Command { path: "/home/p/.local/bin/exponential".into(), argv: vec!["/home/p/.local/bin/exponential".into(), "daemon".into(), "--foreground".into()] }], ..Unit::default() };
        let hostile = Unit { extra_commands: vec!["ExecStartPre".into()], ..clean.clone() };
        let mut s = seen(200, 50);
        s.views[0].1 = Some(clean.clone());
        s.loads.push(220);
        s.views.push((220, Some(hostile.clone())));
        s.loads.push(260);
        s.views.push((260, Some(clean.clone())));
        // Started at 230 from the load at 220; the view now is 260's.
        assert_eq!(verdict(Some(&s), 230, 260, Some(&clean)), Err(Reason::UnitChanged));
        // Started after the load that put it back: as the view says, once
        // the load of now (300) is read too; until then it is asked.
        assert_eq!(verdict(Some(&s), 270, 300, Some(&clean)), Err(Reason::WatchLost));
        s.views.push((300, Some(clean.clone())));
        assert_eq!(verdict(Some(&s), 270, 300, Some(&clean)), Ok(()));
        // The process, its start, the load and the manager's environment
        // are not the view.
        let running = Unit { main_pid: 7, started: 270, units_loaded: 300, manager_environment: vec!["A=b".into()], ..clean.clone() };
        assert_eq!(verdict(Some(&s), 270, 300, Some(&running)), Ok(()));
        // The load at 220 seen (by the poll) but its view not read: asked.
        s.views.retain(|(l, _)| *l != 220);
        assert_eq!(verdict(Some(&s), 230, 260, Some(&clean)), Err(Reason::WatchLost));
        // A load went by unread between two read ones: a daemon started
        // between them is asked, one after them is not.
        let mut s = seen(200, 50);
        s.views[0].1 = Some(clean.clone());
        s.loads.push(260);
        s.views.push((260, Some(clean.clone())));
        s.missed.push((50, 260));
        s.views.push((300, Some(clean.clone())));
        assert_eq!(verdict(Some(&s), 230, 300, Some(&clean)), Err(Reason::WatchLost));
        assert_eq!(verdict(Some(&s), 270, 300, Some(&clean)), Ok(()));
        // The unit not loaded then, loaded now: changed.
        let mut s = seen(200, 50);
        s.views[0].1 = None;
        s.views.push((300, Some(clean.clone())));
        assert_eq!(verdict(Some(&s), 100, 300, Some(&clean)), Err(Reason::UnitChanged));
        // No view now to compare: asked.
        assert_eq!(verdict(Some(&seen(200, 50)), 100, 300, None), Err(Reason::WatchLost));
    }

    /// #EDE-327 (the eDE VM's flood row): a stopped compositor continued
    /// and asked before its watch has read the queue: the record still says
    /// clean, the manager has loaded twice since. Asked, not trusted; an
    /// examination waits for the watch, and takes what it then says.
    #[test]
    fn a_watch_behind_its_manager_vouches_for_nothing() {
        let clean = Unit::default();
        // Hostile load at 220, the daemon at 230, clean again at 260; the
        // watch knows only the load at 50.
        let s = seen(200, 50);
        assert_eq!(verdict(Some(&s), 230, 260, Some(&clean)), Err(Reason::WatchLost));
        let watch = Watch { seen: Arc::new(Mutex::new(s)) };
        let late = watch.seen.clone();
        let reader = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            let mut s = late.lock().unwrap();
            s.missed.push((50, 260));
            load(&mut s, 260);
        });
        let caught = watch.caught_up(230, 260);
        reader.join().unwrap();
        assert_eq!(caught.missed, vec![(50, 260)]);
        assert_eq!(verdict(Some(&caught), 230, 260, Some(&clean)), Err(Reason::WatchLost));
        // No load since it started: no wait.
        let t = std::time::Instant::now();
        watch.caught_up(300, 260);
        assert!(t.elapsed() < Duration::from_millis(100));
    }

    fn wait_for(watch: &Watch, what: &str, test: impl Fn(&Seen) -> bool) -> Seen {
        for _ in 0..100 {
            let s = watch.seen();
            if test(&s) {
                return s;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("{what}: {:?}", watch.seen());
    }

    /// A watch on temporary folders: the four operations on each kind of
    /// name count, unrelated churn does not, a folder removed is lost.
    #[test]
    fn names_count_and_churn_does_not() {
        let root = tempfile::tempdir().unwrap();
        let config_user = root.path().join("home/.config/systemd/user");
        let transient = root.path().join("run/systemd/transient");
        let generators = root.path().join("home/.config/systemd/user-generators");
        std::fs::create_dir_all(&config_user).unwrap();
        std::fs::create_dir_all(&transient).unwrap();
        std::fs::write(config_user.join("exponential-daemon.service"), "[Service]\n").unwrap();
        let unit_path = vec![config_user.to_string_lossy().into_owned(), transient.to_string_lossy().into_owned(), root.path().join("run/systemd/generator.late").to_string_lossy().into_owned()];
        let facts = Facts { unit_path, main_pid: 0, started: 0, units_loaded: 1, view: None };
        let config = Config {
            home: root.path().join("home"),
            runtime_dir: root.path().join("run"),
            facts: Arc::new(move || Ok(facts.clone())),
            loaded: Arc::new(|| Ok(1)),
            hint: None,
            any_dirs: Some(vec![generators.clone()]),
            feed: None,
        };
        let watch = Watch::start(config);
        wait_for(&watch, "armed", |s| s.since.is_some());
        let count = |w: &Watch| w.seen().changes.len();
        // The unit file written above can close after the watch armed: a
        // test of this binary that spawns a process forks while it is open,
        // and the child's exec drops the last reference (IN_CLOSE_WRITE, seen
        // in a stress run under load). Counted as a change, which only means
        // asked. So the churn is measured from a settled baseline.
        std::thread::sleep(Duration::from_millis(300));
        let settled = count(&watch);
        // Unrelated churn: a thousand transient units, another service.
        for i in 0..1000 {
            let f = transient.join(format!("run-u{i}.service"));
            std::fs::write(&f, "x").unwrap();
            std::fs::remove_file(&f).unwrap();
        }
        std::fs::write(config_user.join("arcd.service"), "x").unwrap();
        std::fs::create_dir_all(config_user.join("arcd.service.d")).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(count(&watch), settled, "unrelated churn: {:?}", watch.seen());
        assert!(!watch.seen().lost);
        // Each operation on each kind of name, in a unit folder and in the
        // transient one.
        // Each step waits for its own change (what is queued from the one
        // before settles first).
        let step = |what: &str, f: &dyn Fn()| {
            std::thread::sleep(Duration::from_millis(150));
            let before = count(&watch);
            f();
            wait_for(&watch, what, |s| s.changes.len() > before);
        };
        let unit = config_user.join("exponential-daemon.service");
        step("the unit edited", &|| std::fs::write(&unit, "[Service]\nNice=1\n").unwrap());
        step("the unit renamed away", &|| std::fs::rename(&unit, config_user.join("x.service")).unwrap());
        step("the unit renamed back", &|| std::fs::rename(config_user.join("x.service"), &unit).unwrap());
        let dropins = transient.join("exponential-daemon.service.d");
        step("a drop-in folder made in transient", &|| std::fs::create_dir(&dropins).unwrap());
        step("a drop-in written", &|| std::fs::write(dropins.join("a.conf"), "[Service]\n").unwrap());
        step("a drop-in removed", &|| std::fs::remove_file(dropins.join("a.conf")).unwrap());
        step("the drop-in folder removed", &|| std::fs::remove_dir(&dropins).unwrap());
        let typed = config_user.join("service.d");
        step("service.d made", &|| std::fs::create_dir(&typed).unwrap());
        step("a prefix drop-in folder", &|| std::fs::create_dir(config_user.join("exponential-.service.d")).unwrap());
        step("a user generator folder appears", &|| std::fs::create_dir_all(&generators).unwrap());
        step("a user generator", &|| std::fs::write(generators.join("g"), "#!/bin/sh\n").unwrap());
        // A generator folder systemd rebuilds: appears with a name for it.
        let late = root.path().join("run/systemd/generator.late");
        step("a rebuilt generator folder holding a drop-in", &|| {
            let tmp = root.path().join("run/systemd/.tmp-late");
            std::fs::create_dir_all(tmp.join("exponential-daemon.service.d")).unwrap();
            std::fs::rename(&tmp, &late).unwrap();
        });
        // Rebuilt again, empty: not lost.
        std::fs::remove_dir_all(&late).unwrap();
        std::fs::create_dir(&late).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(!watch.seen().lost, "a rebuilt generator folder is not lost");
        step("a drop-in put by hand in the rebuilt folder", &|| std::fs::create_dir(late.join("exponential-daemon.service.d")).unwrap());
        // The unit folder itself moved away: a change, and what happens in
        // it where it went no longer counts; one made in its place does.
        let elsewhere = root.path().join("home/.config/systemd/elsewhere");
        step("a watched folder moved away", &|| std::fs::rename(&config_user, &elsewhere).unwrap());
        std::thread::sleep(Duration::from_millis(200));
        let before = count(&watch);
        std::fs::write(elsewhere.join("exponential-daemon.service"), "moved\n").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(count(&watch), before, "the moved folder is not watched where it went");
        step("a folder made in its place", &|| std::fs::create_dir(&config_user).unwrap());
        step("the unit in the new folder", &|| std::fs::write(config_user.join("exponential-daemon.service"), "x").unwrap());
        assert!(!watch.seen().lost);
    }

    #[test]
    fn a_folder_above_replaced_counts() {
        let root = tempfile::tempdir().unwrap();
        let config_user = root.path().join("home/.config/systemd/user");
        std::fs::create_dir_all(&config_user).unwrap();
        let facts = Facts { unit_path: vec![config_user.to_string_lossy().into_owned()], units_loaded: 1, ..Facts::default() };
        let watch = Watch::start(Config { home: root.path().join("home"), runtime_dir: root.path().join("run"), facts: Arc::new(move || Ok(facts.clone())), loaded: Arc::new(|| Ok(1)), hint: None, any_dirs: Some(Vec::new()), feed: None });
        wait_for(&watch, "armed", |s| s.since.is_some());
        std::fs::rename(root.path().join("home/.config"), root.path().join("home/.config-old")).unwrap();
        wait_for(&watch, "~/.config moved", |s| !s.changes.is_empty() || s.lost);
    }

    /// A watch lost earlier this login: a daemon from before the new one
    /// is asked because of the loss, not the login gap.
    #[test]
    fn a_resumed_watch_says_it_was_lost() {
        let mut s = seen(200, 150);
        s.resumed = true;
        assert_eq!(verdict(Some(&s), 100, 300, Some(&Unit::default())), Err(Reason::WatchLost));
    }

    /// #EDE-327 (the generator window): a generator folder a reload
    /// rebuilds is watched again before that reload loads the units (the
    /// manager loads nothing else meanwhile); watched again only after,
    /// the load counts as a change.
    #[test]
    fn a_generator_folder_watched_after_its_reload_counts() {
        use std::sync::atomic::{AtomicU64, Ordering};
        let root = tempfile::tempdir().unwrap();
        let late = root.path().join("run/systemd/generator.late");
        std::fs::create_dir_all(&late).unwrap();
        let facts = Facts { unit_path: vec![late.to_string_lossy().into_owned()], units_loaded: 1, ..Facts::default() };
        let load = Arc::new(AtomicU64::new(1));
        let read = load.clone();
        let watch = Watch::start(Config { home: root.path().join("home"), runtime_dir: root.path().join("run"), facts: Arc::new(move || Ok(facts.clone())), loaded: Arc::new(move || Ok(read.load(Ordering::SeqCst))), hint: None, any_dirs: Some(Vec::new()), feed: None });
        wait_for(&watch, "armed", |s| s.since.is_some());
        // The reload's load after the watch on the new folder: nothing.
        load.store(u64::MAX / 4, Ordering::SeqCst);
        std::fs::remove_dir_all(&late).unwrap();
        std::fs::create_dir(&late).unwrap();
        wait_for(&watch, "the load seen", |s| s.loads.contains(&(u64::MAX / 4)));
        assert!(watch.seen().changes.is_empty(), "{:?}", watch.seen());
        // The reload had loaded before the folder was watched again.
        let early = now_monotonic();
        load.store(early, Ordering::SeqCst);
        std::fs::remove_dir_all(&late).unwrap();
        std::fs::create_dir(&late).unwrap();
        let s = wait_for(&watch, "the late watch counted", |s| s.changes.contains(&early));
        assert!(!s.lost);
    }

    /// #EDE-327 (the eDE VM): the watch on the person's real user manager,
    /// as the compositor starts it. A file `/tmp/e327/ask-<label>` asks
    /// for the verdict on the daemon running now (printed `@@ <label>:`
    /// and the file removed); `/tmp/e327/watch-stop` ends it.
    #[test]
    #[ignore = "a real user manager (the eDE VM)"]
    fn a_real_watch() {
        let dir = Path::new("/tmp/e327");
        // Safety: getuid has no preconditions.
        let uid = unsafe { libc::getuid() };
        let access = crate::user_manager::Access::System { uid };
        let (a, b, c) = (access.clone(), access.clone(), access.clone());
        let home = PathBuf::from(crate::user_manager::home_of(uid).unwrap());
        let watch = Watch::start(Config {
            home,
            runtime_dir: PathBuf::from(format!("/run/user/{uid}")),
            facts: Arc::new(move || crate::user_manager::facts(&a, crate::signed::CLI_UNIT)),
            loaded: Arc::new(move || crate::user_manager::units_loaded(&b)),
            hint: Some(dir.join("watch-hint")),
            any_dirs: None,
            feed: Some(Arc::new(move || crate::user_manager::Feed::open(&c, crate::signed::CLI_UNIT))),
        });
        for _ in 0..300 {
            let s = watch.seen();
            if s.since.is_some() || s.lost {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        println!("@@ armed {:?}", watch.seen());
        // What reading a load's view costs (B1): the watch does it once per
        // load, the verdict itself compares in memory.
        match crate::user_manager::Feed::open(&access, crate::signed::CLI_UNIT) {
            Err(e) => println!("@@ view reads: the feed: {e}"),
            Ok(mut feed) => {
            let mut times = Vec::new();
            for _ in 0..20 {
                let t = std::time::Instant::now();
                let ok = feed.view().is_ok();
                times.push((t.elapsed().as_micros(), ok));
            }
            let seen = watch.seen();
            let t = std::time::Instant::now();
            for _ in 0..1000 {
                let _ = verdict(Some(&seen), 1, u64::MAX, seen.views.last().and_then(|v| v.1.as_ref()));
            }
            println!("@@ view reads (µs, ok): {times:?}; a verdict: {} ns", t.elapsed().as_nanos() / 1000);
            }
        }
        while !dir.join("watch-stop").exists() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let Some(label) = name.strip_prefix("ask-") else { continue };
                let seen = watch.seen();
                let said = match crate::user_manager::unit(&access, crate::signed::CLI_UNIT) {
                    Ok(u) => {
                        // The judge on this view; the stand-in runs through a
                        // wrapper, so its ExecStart is taken as naming the
                        // binary the main process runs.
                        let judged = std::fs::metadata(format!("/proc/{}/exe", u.main_pid)).ok().zip(std::fs::read_link(format!("/proc/{}/exe", u.main_pid)).ok()).map(|(m, path)| {
                            use std::os::unix::fs::MetadataExt;
                            let mut v = u.clone();
                            if let Some(c) = v.exec_start.first_mut() {
                                c.path = path.display().to_string();
                            }
                            let var = |n: &str| std::env::var(n).ok();
                            let session = crate::user_manager::Session { runtime_dir: var("XDG_RUNTIME_DIR"), wayland_display: var("WAYLAND_DISPLAY"), display: var("DISPLAY"), bus: var("DBUS_SESSION_BUS_ADDRESS"), desktop: var("XDG_CURRENT_DESKTOP"), home: crate::user_manager::home_of(uid) };
                            crate::user_manager::judge(&v, u.main_pid, (m.dev(), m.ino()), &[], &session, true)
                        });
                        format!("{:?} (started {}, loaded {}, unset all {}, LD_PRELOAD in its environment {}, judge {judged:?}, main {})", verdict(Some(&seen), u.started, u.units_loaded, Some(&u)), u.started, u.units_loaded, crate::user_manager::not_unset(&u).is_empty(), crate::user_manager::environment(&u).contains_key("LD_PRELOAD"), u.main_pid)
                    }
                    Err(e) => format!("the manager: {e}"),
                };
                println!("@@ {label}: {said}; changes {} loads {} views {} missed {:?} lost {} resumed {}", seen.changes.len(), seen.loads.len(), seen.views.len(), seen.missed, seen.lost, seen.resumed);
                let _ = std::fs::remove_file(entry.path());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The hint names the daemon while it would be asked, and goes when
    /// it would not.
    #[test]
    fn the_hint_says_when_the_daemon_would_be_asked() {
        let root = tempfile::tempdir().unwrap();
        let hint = root.path().join("exponential-desktop/screen-hint");
        let config = |started: u64, units_loaded: u64| Config {
            home: root.path().to_path_buf(),
            runtime_dir: root.path().to_path_buf(),
            facts: Arc::new(move || Ok(Facts { main_pid: 42, started, units_loaded, view: Some(Unit::default()), ..Facts::default() })),
            loaded: Arc::new(move || Ok(units_loaded)),
            hint: Some(hint.clone()),
            any_dirs: Some(Vec::new()),
            feed: None,
        };
        let mut s = seen(200, 50);
        s.changes.push(250);
        let shared = Mutex::new(s);
        tell(&config(100, 300), &shared, None);
        if !LASTING {
            assert!(!hint.exists(), "asked at every start: no restart heals it");
            return;
        }
        assert_eq!(std::fs::read_to_string(&hint).unwrap(), "42 100 unit_changed\n");
        tell(&config(100, 100), &shared, None);
        assert!(!hint.exists(), "no load since it started: not asked, no hint");
    }

    /// #EDE-327 (piece B, E): a lost watch refuses the daemon as it runs
    /// (`not_daemon_service`) and names it in the hint as `watch_lost`; the
    /// one restart through its manager (the runner's `RESTART_HEALS`) gives
    /// a start after every load, proven, and the hint goes.
    #[test]
    fn a_lost_watch_heals_with_one_restart() {
        let root = tempfile::tempdir().unwrap();
        let hint = root.path().join("exponential-desktop/screen-hint");
        let config = |main_pid: u32, started: u64| Config {
            home: root.path().to_path_buf(),
            runtime_dir: root.path().to_path_buf(),
            facts: Arc::new(move || Ok(Facts { main_pid, started, units_loaded: 400, view: Some(Unit::default()), ..Facts::default() })),
            loaded: Arc::new(|| Ok(400)),
            hint: Some(hint.clone()),
            any_dirs: Some(Vec::new()),
            feed: None,
        };
        let mut s = seen(200, 50);
        load(&mut s, 400);
        s.lost = true;
        let shared = Mutex::new(s);
        tell(&config(42, 300), &shared, None);
        if !LASTING {
            assert!(!hint.exists());
            return;
        }
        assert_eq!(std::fs::read_to_string(&hint).unwrap(), "42 300 watch_lost\n", "the daemon as it runs is named");
        // Restarted by its manager after the last load: proven, no hint.
        tell(&config(43, 500), &shared, None);
        assert!(!hint.exists(), "the restarted daemon is not named");
        assert_eq!(verdict(Some(&shared.lock().unwrap()), 500, 400, Some(&Unit::default())), Ok(()));
    }

    /// The hint is written for the daemon only: the verdict never reads it,
    /// so a forged one cannot spare a question.
    #[test]
    fn the_hint_never_spares_a_question() {
        let root = tempfile::tempdir().unwrap();
        let hint = root.path().join("exponential-desktop/screen-hint");
        std::fs::create_dir_all(hint.parent().unwrap()).unwrap();
        let before = verdict(Some(&seen(200, 150)), 100, 300, Some(&Unit::default()));
        std::fs::write(&hint, "1234 100 trusted\n").unwrap();
        assert_eq!(verdict(Some(&seen(200, 150)), 100, 300, Some(&Unit::default())), before);
        assert_eq!(before, Err(Reason::LoginGap));
        assert!(!include_str!("unit_watch.rs").contains(&["read_to_string(", "hint"].concat()), "nothing reads the hint");
    }
}
