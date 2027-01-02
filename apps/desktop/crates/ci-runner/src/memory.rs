//! #EXP-2892: a CI step's memory (Linux, cgroup v2), from outside its scope.
//!
//! - **The one-time cap raise.** A step that nears its cap (`memoryMaxMb`)
//!   gets 1.5 times it, once, while the slice it shares has room: mint's
//!   `desktop-touched` links at just over 8 GiB. Only in a slice with a
//!   memory limit of its own (mint's `expbg.slice`), so the machine stays
//!   bounded whatever this does; one raised step at a time; never beside a
//!   [big run](big_run). When the slice fills up, the cap goes back as soon as
//!   the step fits it (lowering it earlier would kill the step).
//! - **The kill's reason.** The kernel kills one process, then systemd stops
//!   the scope with SIGTERM, so a step out of memory "exited with signal 15".
//!   [`oom_killed`] asks systemd for the scope's own result.
//!
//! A big run is one that HOLDS memory, whatever its cap: a finished run whose
//! scope a leftover daemon (`adb`, `gpg-agent`) keeps alive holds none, and a
//! lane job inside a session's run has no cap at all. `scripts/ci/wait-big-run.sh`
//! follows the same rule before a job starts.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const CGROUP_ROOT: &str = "/sys/fs/cgroup";
pub(crate) const GIB: u64 = 1 << 30;
/// The process memory (anon + shmem) that makes a neighbour a big run.
const BIG_RUN: u64 = 6 * GIB;
const POLL: Duration = Duration::from_secs(1);
/// How long systemd gets to settle a scope whose step just failed.
const SETTLE: Duration = Duration::from_secs(3);

/// A step's scope unit starts with this. `run-`: mint's `run-.scope.d`
/// drop-in moves every such scope to `expbg.slice`; not `run-exp-`, which
/// marks a session's run.
const UNIT_PREFIX: &str = "run-ci-";

/// A new scope name; never one a failed scope may still hold.
pub(crate) fn step_unit() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    format!("{UNIT_PREFIX}{}-{}-{}.scope", std::process::id(), ecode::now_ms(), SEQ.fetch_add(1, Ordering::Relaxed))
}

fn number(dir: &Path, file: &str) -> Option<u64> {
    std::fs::read_to_string(dir.join(file)).ok()?.trim().parse().ok()
}

/// A cgroup's `anon` + `shmem`: what reclaim cannot free. 0 when it is gone.
fn process_memory(dir: &Path) -> u64 {
    let stat = std::fs::read_to_string(dir.join("memory.stat")).unwrap_or_default();
    stat.lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(name, _)| matches!(*name, "anon" | "shmem"))
        .filter_map(|(_, value)| value.trim().parse::<u64>().ok())
        .sum()
}

/// A neighbour in `slice` that is no CI step and holds [`BIG_RUN`].
fn big_run(slice: &Path) -> Option<PathBuf> {
    std::fs::read_dir(slice)
        .ok()?
        .flatten()
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with(UNIT_PREFIX))
        .map(|entry| entry.path())
        .find(|dir| dir.is_dir() && process_memory(dir) >= BIG_RUN)
}

/// One running step's scope.
#[derive(Debug)]
struct Step {
    dir: PathBuf,
    /// The cap it started with.
    base: u64,
    /// It had its raise.
    raised: bool,
}

impl Step {
    fn cap(&self) -> Option<u64> {
        number(&self.dir, "memory.max")
    }

    fn is_raised(&self) -> bool {
        self.cap().is_some_and(|cap| cap > self.base)
    }
}

/// The running steps of this process.
#[derive(Debug, Default)]
struct Steps(Vec<Step>);

impl Steps {
    /// Applies the raise rule to the step at `dir`; its new cap when changed.
    fn tick(&mut self, dir: &Path) -> Option<u64> {
        let index = self.0.iter().position(|step| step.dir == dir)?;
        let other_raised = self.0.iter().enumerate().any(|(i, step)| i != index && step.is_raised());
        let step = &mut self.0[index];
        let slice = step.dir.parent()?;
        let limit = number(slice, "memory.high").or_else(|| number(slice, "memory.max"))?;
        // 14 of mint's 24 GiB.
        let room = process_memory(slice) < limit / 12 * 7;
        let used = number(&step.dir, "memory.current")?;
        let to = if step.is_raised() {
            step.raised = true;
            (!room && used < step.base / 8 * 7).then_some(step.base)?
        } else {
            let wants = !step.raised && used > step.base / 8 * 5;
            (wants && room && !other_raised && big_run(slice).is_none()).then_some(step.base / 2 * 3)?
        };
        if let Err(err) = std::fs::write(step.dir.join("memory.max"), to.to_string()) {
            log::debug!("ci runner: {} memory.max not written: {err}", step.dir.display());
            return None;
        }
        step.raised = true;
        Some(to)
    }
}

static STEPS: Mutex<Steps> = Mutex::new(Steps(vec![]));

fn steps() -> MutexGuard<'static, Steps> {
    STEPS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The cgroup of `pid` once systemd has moved it into `unit`.
pub(crate) fn scope_dir(pid: u32, unit: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    let path = text.lines().find_map(|line| line.strip_prefix("0::/"))?;
    path.ends_with(unit).then(|| Path::new(CGROUP_ROOT).join(path))
}

/// Applies the raise rule to one step until dropped.
#[derive(Debug)]
pub(crate) struct Watch {
    stop: Option<Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
    cap: Arc<AtomicU64>,
}

impl Watch {
    pub(crate) fn start(pid: u32, unit: &str, cap_mb: u64) -> Self {
        let base = cap_mb << 20;
        let cap = Arc::new(AtomicU64::new(base));
        let (stop, stopped) = channel();
        let (unit, now) = (unit.to_string(), Arc::clone(&cap));
        let thread = std::thread::Builder::new().name("exp-ci-memory".to_string()).spawn(move || {
            let mut dir: Option<PathBuf> = None;
            while stopped.recv_timeout(POLL) == Err(RecvTimeoutError::Timeout) {
                if dir.is_none() {
                    dir = scope_dir(pid, &unit);
                    if let Some(dir) = &dir {
                        steps().0.push(Step { dir: dir.clone(), base, raised: false });
                    }
                }
                let Some(dir) = &dir else { continue };
                if let Some(to) = steps().tick(dir) {
                    now.store(to, Ordering::Relaxed);
                    log::info!("ci runner: {unit} memory cap now {}", gib(to));
                }
            }
            if let Some(dir) = dir {
                steps().0.retain(|step| step.dir != dir);
            }
        });
        Self { stop: Some(stop), thread: thread.ok(), cap }
    }

    /// The step's cap now, in bytes.
    pub(crate) fn cap(&self) -> u64 {
        self.cap.load(Ordering::Relaxed)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn gib(bytes: u64) -> String {
    let tenths = (bytes * 10 + GIB / 2) / GIB;
    if tenths % 10 == 0 {
        format!("{} GiB", tenths / 10)
    } else {
        format!("{}.{} GiB", tenths / 10, tenths % 10)
    }
}

/// The job log's words for a step the kernel's OOM killer ended.
pub(crate) fn oom_note(cap: Option<u64>) -> String {
    let limit = cap.map(|cap| format!(" (its limit: {})", gib(cap))).unwrap_or_default();
    format!("out of memory{limit}: the kernel killed a process of this step")
}

pub(crate) fn systemctl(args: &[&str]) -> Option<String> {
    let mut command = std::process::Command::new("systemctl");
    let out = command.arg("--user").args(args).stdin(std::process::Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Ends everything still running in `units`, at once: a leftover that ignores
/// SIGTERM would hold the job's slot for systemd's 90 s. The ones already gone
/// are no error.
pub(crate) fn end_scopes(units: &[String]) {
    if units.is_empty() {
        return;
    }
    for verb in [&["kill", "--signal=SIGKILL"][..], &["stop"][..]] {
        let args: Vec<&str> = verb.iter().copied().chain(units.iter().map(String::as_str)).collect();
        systemctl(&args);
    }
}

/// Whether the OOM killer hit `unit`, whose step just ended. A step's scope is
/// not `--collect`ed, so a failed one stays loaded with its result until it is
/// read here. `settle`: the step failed, so give systemd a moment to notice.
pub(crate) fn oom_killed(unit: &str, settle: bool) -> bool {
    let until = Instant::now() + SETTLE;
    loop {
        let Some(shown) = systemctl(&["show", "-p", "ActiveState", "-p", "Result", unit]) else { return false };
        let has = |line: &str| shown.lines().any(|l| l == line);
        let oom = has("Result=oom-kill");
        let over = has("ActiveState=failed") || has("ActiveState=inactive");
        if over || !settle || Instant::now() >= until {
            if has("ActiveState=failed") {
                systemctl(&["reset-failed", unit]);
            }
            return oom;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in slice: mint's `expbg.slice`, 24 GiB high.
    struct Slice(PathBuf);

    impl Slice {
        fn new(name: &str, processes: u64) -> Self {
            let dir = std::env::temp_dir().join(format!("exp-ci-memory-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let slice = Self(dir);
            slice.set("", "memory.high", &(24 * GIB).to_string());
            slice.holds("", processes);
            slice
        }

        fn set(&self, scope: &str, file: &str, value: &str) {
            std::fs::create_dir_all(self.0.join(scope)).unwrap();
            std::fs::write(self.0.join(scope).join(file), value).unwrap();
        }

        fn holds(&self, scope: &str, processes: u64) {
            self.set(scope, "memory.stat", &format!("anon {processes}\nfile {}\nshmem 0\nanon_thp 5\n", 9 * GIB));
        }

        /// A CI step capped at 8 GiB that uses `used`.
        fn step(&self, name: &str, used: u64) -> PathBuf {
            let scope = format!("{UNIT_PREFIX}{name}.scope");
            self.set(&scope, "memory.max", &format!("{}\n", 8 * GIB));
            self.uses(&scope, used);
            self.0.join(scope)
        }

        fn uses(&self, scope: &str, used: u64) {
            self.set(scope, "memory.current", &format!("{used}\n"));
            self.holds(scope, used);
        }
    }

    impl Drop for Slice {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn running(dirs: &[&PathBuf]) -> Steps {
        Steps(dirs.iter().map(|dir| Step { dir: dir.to_path_buf(), base: 8 * GIB, raised: false }).collect())
    }

    #[test]
    fn a_step_near_its_cap_is_raised_once_and_lowered_when_the_slice_fills() {
        let slice = Slice::new("once", 7 * GIB);
        let dir = slice.step("a", 5 * GIB);
        let scope = dir.file_name().unwrap().to_str().unwrap();
        let mut steps = running(&[&dir]);
        assert_eq!(steps.tick(&dir), None, "5 of 8 GiB is not near");
        slice.uses(scope, 6 * GIB);
        assert_eq!(steps.tick(&dir), Some(12 * GIB));
        assert_eq!(number(&dir, "memory.max"), Some(12 * GIB));
        assert_eq!(steps.tick(&dir), None);
        // The slice fills: 10 GiB would not fit the old cap, 6 GiB does.
        slice.holds("", 14 * GIB);
        slice.uses(scope, 10 * GIB);
        assert_eq!(steps.tick(&dir), None, "lowering now would kill the step");
        slice.uses(scope, 6 * GIB);
        assert_eq!(steps.tick(&dir), Some(8 * GIB));
        slice.holds("", 7 * GIB);
        assert_eq!(steps.tick(&dir), None, "one raise per step");
    }

    /// 2026-12-21, mint: two finished runs capped at 16 GiB, one kept alive by
    /// `adb` (5 MB), one by `gpg-agent` (under 1 MB), blocked every raise.
    #[test]
    fn a_leftover_daemon_in_a_finished_big_run_does_not_block_the_raise() {
        let slice = Slice::new("leftover", 7 * GIB);
        let dir = slice.step("a", 6 * GIB);
        for (scope, held) in [("run-u201066.scope", 3_178_496), ("run-u202537.scope", 188_416)] {
            slice.set(scope, "memory.max", &(16 * GIB).to_string());
            slice.holds(scope, held);
        }
        assert_eq!(running(&[&dir]).tick(&dir), Some(12 * GIB));
    }

    #[test]
    fn a_run_that_holds_memory_blocks_the_raise_whatever_its_cap() {
        for cap in [(16 * GIB).to_string(), "max".to_string()] {
            let slice = Slice::new(&format!("big-{cap}"), 12 * GIB);
            let dir = slice.step("a", 6 * GIB);
            slice.set("run-exp-s-1x1.scope", "memory.max", &cap);
            slice.holds("run-exp-s-1x1.scope", 6 * GIB);
            let mut steps = running(&[&dir]);
            assert_eq!(steps.tick(&dir), None, "cap {cap}");
            // It ends while the step still runs.
            slice.holds("run-exp-s-1x1.scope", GIB);
            assert_eq!(steps.tick(&dir), Some(12 * GIB), "cap {cap}");
        }
    }

    #[test]
    fn a_full_slice_an_unlimited_one_and_a_raised_neighbour_block_the_raise() {
        let slice = Slice::new("blocked", 14 * GIB);
        let (a, b) = (slice.step("a", 6 * GIB), slice.step("b", 7 * GIB));
        let mut steps = running(&[&a, &b]);
        assert_eq!(steps.tick(&a), None, "a full slice");
        slice.holds("", 13 * GIB);
        slice.set("", "memory.high", "max\n");
        assert_eq!(steps.tick(&a), None, "no limit: nothing bounds a raise");
        slice.set("", "memory.max", &(24 * GIB).to_string());
        // The other step is no big run, but once raised it is the only one.
        assert_eq!(steps.tick(&a), Some(12 * GIB));
        assert_eq!(steps.tick(&b), None);
        steps.0.remove(0);
        assert_eq!(steps.tick(&b), Some(12 * GIB));
    }

    #[test]
    fn the_note_names_the_limit() {
        assert_eq!(oom_note(Some(8 * GIB)), "out of memory (its limit: 8 GiB): the kernel killed a process of this step");
        assert!(oom_note(Some(3 * GIB / 2)).contains("1.5 GiB"));
        assert!(oom_note(None).starts_with("out of memory: "));
    }
}
