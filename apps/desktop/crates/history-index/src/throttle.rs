//! THE RESOURCE CAP (`history-index.json` `throttle.cases`,
//! `constants.throttle`): the tailer runs at the lowest CPU and IO
//! priority, and pauses while memory is short or a game runs.
//!
//! The decision is pure ([`decide`], [`Governor`]); the probes are a trait
//! ([`Probes`]) so tests inject them and the hosts read the system
//! ([`SystemProbes`]).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Under this much MemAvailable a pass waits (8 GB).
pub const MEM_MIN_BYTES: u64 = 8_000_000_000;
/// A paused tailer checks again after this long.
pub const RECHECK_MS: u64 = 60_000;
/// `settings.json` key: the game unit globs.
pub const UNITS_KEY: &str = "historyPauseUnits";
/// The scope Steam starts per game (Dota 2 = `app-steam-app570-<pid>.scope`).
pub const DEFAULT_UNITS: &[&str] = &["app-steam-*.scope"];
pub const NICE: i32 = 19;

/// Why a pass waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    Memory,
    Game,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Memory => "memory",
            Reason::Game => "game",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    Run,
    Pause(Reason),
}

/// What the tailer looks at before a pass.
pub trait Probes {
    /// MemAvailable in bytes; `None` = unknown (never a pause).
    fn mem_available(&self) -> Option<u64>;
    /// The names of the person's systemd user units in `app.slice`.
    fn units(&self) -> Vec<String>;
}

/// The game patterns from the shared `settings.json` root: a list of
/// strings; absent or anything else = [`DEFAULT_UNITS`]; `[]` = none.
pub fn unit_patterns(settings: &Value) -> Vec<String> {
    let configured = settings.get(UNITS_KEY).and_then(Value::as_array).and_then(|list| {
        list.iter().map(|v| v.as_str().map(str::to_string)).collect::<Option<Vec<_>>>()
    });
    configured.unwrap_or_else(|| DEFAULT_UNITS.iter().map(|s| s.to_string()).collect())
}

/// A glob over a whole name: `*` = any run (also empty), `?` = one char.
pub fn glob_match(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut pi, mut ni) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ni));
            pi += 1;
        } else if let Some((sp, sn)) = star {
            pi = sp + 1;
            ni = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

/// A game first, then memory, else run.
pub fn decide(mem_available: Option<u64>, units: &[String], patterns: &[String]) -> Gate {
    if units.iter().any(|unit| patterns.iter().any(|p| glob_match(p, unit))) {
        Gate::Pause(Reason::Game)
    } else if mem_available.is_some_and(|bytes| bytes < MEM_MIN_BYTES) {
        Gate::Pause(Reason::Memory)
    } else {
        Gate::Run
    }
}

/// One reason's pauses (`stats.json` `pauses.<reason>`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PauseTotal {
    pub count: u64,
    pub ms: u64,
}

/// Remembers the current pause and counts pauses into a map keyed by
/// [`Reason::as_str`].
#[derive(Clone, Debug, Default)]
pub struct Governor {
    paused: Option<(Reason, i64)>,
}

impl Governor {
    /// Account a check at `now_ms` that decided `gate`: the time since the
    /// previous check goes to the reason paused then; a pause for a reason
    /// the previous check did not pause for counts once. Returns `gate`
    /// and whether it differs from the previous check's.
    pub fn step(&mut self, now_ms: i64, gate: Gate, pauses: &mut BTreeMap<String, PauseTotal>) -> (Gate, bool) {
        let before = self.paused.map(|(reason, _)| reason);
        if let Some((reason, since)) = self.paused {
            pauses.entry(reason.as_str().to_string()).or_default().ms += now_ms.saturating_sub(since).max(0) as u64;
        }
        self.paused = match gate {
            Gate::Pause(reason) => {
                if before != Some(reason) {
                    pauses.entry(reason.as_str().to_string()).or_default().count += 1;
                }
                Some((reason, now_ms))
            }
            Gate::Run => None,
        };
        let changed = before != self.paused.map(|(reason, _)| reason);
        (gate, changed)
    }

    pub fn paused(&self) -> Option<Reason> {
        self.paused.map(|(reason, _)| reason)
    }
}

/// The real probes: `/proc/meminfo` and the user's `app.slice` (Linux);
/// elsewhere unknown memory and no units, so nothing ever pauses.
#[derive(Clone, Debug)]
pub struct SystemProbes {
    pub meminfo: PathBuf,
    pub units_dir: PathBuf,
}

/// `/sys/fs/cgroup/user.slice/user-<uid>.slice/user@<uid>.service/app.slice`.
pub fn units_dir(uid: u32) -> PathBuf {
    PathBuf::from(format!("/sys/fs/cgroup/user.slice/user-{uid}.slice/user@{uid}.service/app.slice"))
}

impl SystemProbes {
    pub fn current() -> Self {
        #[cfg(unix)]
        let uid = unsafe { libc::getuid() } as u32;
        #[cfg(not(unix))]
        let uid = 0;
        Self { meminfo: PathBuf::from("/proc/meminfo"), units_dir: units_dir(uid) }
    }
}

/// `MemAvailable:   48036484 kB` → bytes.
pub fn parse_mem_available(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find(|l| l.starts_with("MemAvailable:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb.saturating_mul(1024))
}

impl Probes for SystemProbes {
    fn mem_available(&self) -> Option<u64> {
        parse_mem_available(&std::fs::read_to_string(&self.meminfo).ok()?)
    }

    fn units(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&self.units_dir) else { return Vec::new() };
        entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .collect()
    }
}

/// The calling thread at the lowest CPU and IO priority (Linux: nice 19 and
/// the idle IO class; both are per thread there). Returns whether each took.
#[cfg(target_os = "linux")]
pub fn lower_current_thread() -> (bool, bool) {
    const IOPRIO_WHO_PROCESS: libc::c_int = 1;
    const IOPRIO_CLASS_IDLE: libc::c_int = 3;
    const IOPRIO_CLASS_SHIFT: libc::c_int = 13;
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        let nice = libc::setpriority(libc::PRIO_PROCESS, tid, NICE) == 0;
        let io = libc::syscall(libc::SYS_ioprio_set, IOPRIO_WHO_PROCESS, tid as libc::c_int, IOPRIO_CLASS_IDLE << IOPRIO_CLASS_SHIFT) == 0;
        (nice, io)
    }
}

#[cfg(not(target_os = "linux"))]
pub fn lower_current_thread() -> (bool, bool) {
    (false, false)
}

/// The calling thread's (nice, IO class) on Linux, for tests.
#[cfg(target_os = "linux")]
pub fn current_thread_priority() -> (i32, i32) {
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        *libc::__errno_location() = 0;
        let nice = libc::getpriority(libc::PRIO_PROCESS, tid);
        let io = libc::syscall(libc::SYS_ioprio_get, 1 as libc::c_int, tid as libc::c_int) as i32;
        (nice, io >> 13)
    }
}

/// The calling thread's CPU time in µs (Unix; 0 elsewhere).
pub fn thread_cpu_us() -> u64 {
    #[cfg(unix)]
    unsafe {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        if libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) == 0 {
            return ts.tv_sec as u64 * 1_000_000 + ts.tv_nsec as u64 / 1_000;
        }
    }
    0
}
