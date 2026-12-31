//! #EXP-3018: what a CI job writes to the disk.
//!
//! - **A temp folder per job** ([`JobTmp`]): `TMPDIR` of every step, removed
//!   when the job ends. What a killed runner leaves is swept before the next
//!   job ([`sweep_leftovers`]): its name holds the pid that made it.
//! - **A floor under the disk** ([`Guard`]): a runner takes no job below
//!   [`floor`] free bytes, and while steps run below it, the job that wrote
//!   the most is stopped, one at a time ([`Jobs::pick`]). 2026-12-30: mint
//!   fell from 39 GB free to 0 in six minutes, and every session and the
//!   database on it failed with it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use crate::memory::{scope_dir, GIB};

const POLL: Duration = Duration::from_secs(2);
/// The default floor.
const FLOOR_GIB: f64 = 5.;
/// A job that wrote less than this is not why the disk is full.
const BLAME: u64 = GIB;

/// When a running job is stopped for the disk.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Free bytes the machine keeps; 0 = off.
    pub floor: u64,
    /// A job that wrote less is never the one.
    pub blame: u64,
}

impl Limits {
    pub(crate) fn here() -> Self {
        Self { floor: floor(), blame: BLAME }
    }
}

/// What a stopped job held takes a moment to come back, counted from its end.
const PAUSE: Duration = Duration::from_secs(30);
/// A stopped job that doesn't end holds the next stop up no longer than this.
const STOPPING: Duration = Duration::from_secs(120);
/// A leftover's owner is dead and nothing changed in it for this long.
const LEFTOVER_AGE: Duration = Duration::from_secs(600);
const TMP_PREFIX: &str = "exp-ci-";

/// `EXP_CI_DISK_FLOOR_GB` (decimals allowed, 0 = off), else [`FLOOR_GIB`].
pub(crate) fn floor() -> u64 {
    static FLOOR: OnceLock<u64> = OnceLock::new();
    *FLOOR.get_or_init(|| floor_from(std::env::var("EXP_CI_DISK_FLOOR_GB").ok().as_deref()))
}

fn floor_from(value: Option<&str>) -> u64 {
    let gib = value.and_then(|value| value.trim().parse::<f64>().ok()).filter(|gib| gib.is_finite() && *gib >= 0.);
    (gib.unwrap_or(FLOOR_GIB) * GIB as f64) as u64
}

/// The free bytes of the volume holding `path` (its nearest existing
/// ancestor); `None` = unreadable.
#[cfg(unix)]
pub(crate) fn free_bytes(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = path.ancestors().find(|path| path.exists())?;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: a NUL-terminated path and an out-parameter statvfs fills.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    #[allow(clippy::unnecessary_cast)]
    Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

#[cfg(not(unix))]
pub(crate) fn free_bytes(_: &Path) -> Option<u64> {
    None
}

pub(crate) fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / GIB as f64)
}

/// Why this machine takes no job now; the server reads the `Paused:` prefix.
pub(crate) fn too_full(free: Option<u64>, floor: u64) -> Option<String> {
    let free = free.filter(|free| *free < floor)?;
    Some(format!("Paused: this computer has only {} of free disk space.", gb(free)))
}

/// A job's own temp folder, removed when dropped.
#[derive(Debug)]
pub(crate) struct JobTmp(PathBuf);

impl JobTmp {
    /// Short on purpose: a test's socket path below it has to fit 104 bytes.
    pub(crate) fn new(root: &Path) -> std::io::Result<Self> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        // A restarted container's runner has its predecessor's pid, and finds
        // that one's folders.
        for _ in 0..1000 {
            let dir = root.join(format!("{TMP_PREFIX}{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
            match builder.create(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(err) => return Err(err),
            }
        }
        Err(std::io::ErrorKind::AlreadyExists.into())
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for JobTmp {
    fn drop(&mut self) {
        if let Err(err) = std::fs::remove_dir_all(&self.0) {
            log::debug!("ci runner: {} not removed whole: {err}", self.0.display());
        }
    }
}

/// The pid in a runner's own temp name: a job's folder `exp-ci-<pid>-<n>` or
/// ecode's scratch `ecode-<pid>-<n>-<what>`.
fn owner_pid(name: &str) -> Option<u32> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let (pid, seq) = if let Some(rest) = name.strip_prefix(TMP_PREFIX) {
        rest.split_once('-')?
    } else {
        let (pid, rest) = name.strip_prefix("ecode-")?.split_once('-')?;
        (pid, rest.split_once('-').filter(|(_, what)| !what.is_empty())?.0)
    };
    (digits(pid) && digits(seq)).then(|| pid.parse().ok())?
}

#[cfg(unix)]
fn gone(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
    // SAFETY: signal 0 only asks whether the process exists.
    pid > 0 && unsafe { libc::kill(pid, 0) } != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

#[cfg(not(unix))]
fn gone(_: u32) -> bool {
    false
}

/// Whether this process sees every process that may use the same temp folder.
/// In a pid namespace (a job's sandbox, a container) a live runner outside
/// looks dead.
fn sees_all_pids() -> bool {
    // PROC_PID_INIT_INO: the first namespace's fixed number.
    !cfg!(target_os = "linux") || std::fs::read_link("/proc/self/ns/pid").is_ok_and(|ns| ns.as_os_str() == "pid:[4026531836]")
}

/// Removes what dead runners left in the machine's temp folder.
pub(crate) fn sweep_temp(root: &Path) {
    if sees_all_pids() {
        sweep_leftovers(root, SystemTime::now());
    }
}

/// How many entries of dead runners in `root` went.
fn sweep_leftovers(root: &Path, now: SystemTime) -> usize {
    let Ok(entries) = std::fs::read_dir(root) else { return 0 };
    let mut removed = 0;
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(owner_pid) else { continue };
        // `DirEntry::metadata` never follows a link.
        let Ok(meta) = entry.metadata() else { continue };
        let quiet = meta.modified().ok().and_then(|at| now.duration_since(at).ok()).is_some_and(|age| age >= LEFTOVER_AGE);
        if !quiet || !gone(pid) {
            continue;
        }
        let path = entry.path();
        let done = if meta.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        removed += usize::from(done.is_ok());
    }
    if removed > 0 {
        log::info!("ci runner: removed {removed} leftovers of ended runners from {}", root.display());
    }
    removed
}

/// The bytes on disk below `dirs` (links not followed).
fn held(dirs: &[PathBuf]) -> u64 {
    let mut total = 0;
    let mut open = dirs.to_vec();
    while let Some(dir) = open.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                open.push(entry.path());
            } else {
                #[cfg(unix)]
                let size = std::os::unix::fs::MetadataExt::blocks(&meta) * 512;
                #[cfg(not(unix))]
                let size = meta.len();
                total += size;
            }
        }
    }
    total
}

/// What a scope's processes wrote (each counts its ended children too), so
/// output outside the job's folders counts: a shared cargo target.
fn written(scope: &Path) -> u64 {
    let pids = std::fs::read_to_string(scope.join("cgroup.procs")).unwrap_or_default();
    let of = |pid: &str| -> Option<u64> {
        let io = std::fs::read_to_string(format!("/proc/{pid}/io")).ok()?;
        io.lines().find_map(|line| line.strip_prefix("write_bytes: "))?.trim().parse().ok()
    };
    pids.lines().filter_map(of).sum()
}

#[derive(Debug)]
struct Job {
    id: u64,
    dirs: Vec<PathBuf>,
    scope: Option<PathBuf>,
    stop: Arc<Mutex<Option<String>>>,
    limits: Limits,
}

/// The steps this process runs now.
#[derive(Debug, Default)]
struct Jobs {
    running: Vec<Job>,
    last_stop: Option<Instant>,
}

impl Jobs {
    /// Below the floor: stops the job that wrote the most, one per [`PAUSE`].
    fn pick(&mut self, free: u64, now: Instant, wrote: impl Fn(&Job) -> u64) -> Option<u64> {
        let since = self.last_stop.map(|at| now.saturating_duration_since(at));
        let ending = self.running.iter().any(|job| job.stop.lock().unwrap_or_else(|e| e.into_inner()).is_some());
        if ending && since.is_some_and(|since| since < STOPPING) {
            return None;
        }
        if self.last_stop.is_some_and(|at| now.saturating_duration_since(at) < PAUSE) {
            return None;
        }
        let (amount, job) = self
            .running
            .iter()
            .filter(|job| free < job.limits.floor && job.stop.lock().unwrap_or_else(|e| e.into_inner()).is_none())
            .map(|job| (wrote(job), job))
            .filter(|(amount, job)| *amount >= job.limits.blame)
            .max_by_key(|(amount, _)| *amount)?;
        let reason = format!(
            "stopped: this computer's disk was nearly full ({} free), and of its CI jobs this one had written the most ({})",
            gb(free),
            gb(amount)
        );
        *job.stop.lock().unwrap_or_else(|e| e.into_inner()) = Some(reason);
        self.last_stop = Some(now);
        Some(job.id)
    }

    /// A step ended; a stopped one's room comes back from now on.
    fn ended(&mut self, stop: &Arc<Mutex<Option<String>>>, now: Instant) {
        self.running.retain(|job| !Arc::ptr_eq(&job.stop, stop));
        if stop.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            self.last_stop = Some(now);
        }
    }
}

static JOBS: Mutex<Jobs> = Mutex::new(Jobs { running: vec![], last_stop: None });

fn jobs() -> MutexGuard<'static, Jobs> {
    JOBS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Watches the disk while one step runs, until dropped.
#[derive(Debug)]
pub(crate) struct Guard {
    end: Option<Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
    stop: Arc<Mutex<Option<String>>>,
}

impl Guard {
    /// `dirs`: the job's checkout and temp folder; the checkout's volume is the
    /// one watched, like before a job is taken (a small tmpfs is no full
    /// disk). `unit`: the step's scope.
    pub(crate) fn start(pid: u32, unit: Option<String>, dirs: Vec<PathBuf>, limits: Limits) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let stop = Arc::<Mutex<Option<String>>>::default();
        let (end, ended) = channel();
        jobs().running.push(Job { id, dirs: dirs.clone(), scope: None, stop: Arc::clone(&stop), limits });
        let thread = std::thread::Builder::new().name("exp-ci-disk".to_string()).spawn(move || {
            let mut unit = unit;
            while ended.recv_timeout(POLL) == Err(RecvTimeoutError::Timeout) {
                if let Some(dir) = unit.as_deref().and_then(|unit| scope_dir(pid, unit)) {
                    unit = None;
                    if let Some(job) = jobs().running.iter_mut().find(|job| job.id == id) {
                        job.scope = Some(dir);
                    }
                }
                let Some(free) = dirs.first().and_then(|dir| free_bytes(dir)) else { continue };
                let wrote = |job: &Job| held(&job.dirs).max(job.scope.as_deref().map_or(0, written));
                if let Some(stopped) = jobs().pick(free, Instant::now(), wrote) {
                    log::warn!("ci runner: {} of free disk left, stopping the step that wrote the most (#{stopped})", gb(free));
                }
            }
        });
        Self { end: Some(end), thread: thread.ok(), stop }
    }

    /// Why the step has to stop, once it has to.
    pub(crate) fn reason(&self) -> Option<String> {
        self.stop.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        drop(self.end.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        jobs().ended(&self.stop, Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("exp-ci-disk-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn job(id: u64) -> Job {
        Job { id, dirs: vec![], scope: None, stop: Arc::default(), limits: Limits { floor: 5 * GIB, blame: BLAME } }
    }

    #[test]
    fn below_the_floor_the_job_that_wrote_the_most_is_stopped_one_at_a_time() {
        let mut jobs = Jobs { running: vec![job(1), job(2), job(3)], last_stop: None };
        let wrote = |job: &Job| [0, 2 * GIB, 9 * GIB, GIB / 2][job.id as usize];
        let now = Instant::now();
        assert_eq!(jobs.pick(5 * GIB, now, wrote), None, "at the floor nothing stops");
        assert_eq!(jobs.pick(4 * GIB, now, wrote), Some(2));
        let reason = jobs.running[1].stop.lock().unwrap().clone().unwrap();
        assert!(reason.contains("4.0 GB free") && reason.contains("9.0 GB"), "{reason}");
        assert_eq!(jobs.pick(4 * GIB, now + PAUSE, wrote), None, "it still ends");
        let stop = Arc::clone(&jobs.running[1].stop);
        let end = now + 2 * PAUSE;
        jobs.ended(&stop, end);
        assert_eq!(jobs.pick(4 * GIB, end + PAUSE / 2, wrote), None, "its folders go first");
        assert_eq!(jobs.pick(4 * GIB, end + PAUSE, wrote), Some(1));
        assert_eq!(jobs.pick(4 * GIB, end + PAUSE + STOPPING, wrote), None, "job 3 wrote too little to blame");
        jobs.running.push(job(2));
        assert_eq!(jobs.pick(4 * GIB, end + PAUSE + STOPPING, wrote), Some(2), "job 1 never ended");
    }

    #[test]
    fn a_full_machine_takes_no_job() {
        assert_eq!(too_full(Some(5 * GIB), 5 * GIB), None);
        assert_eq!(too_full(None, 5 * GIB), None);
        assert_eq!(too_full(Some(0), 0), None, "0 turns it off");
        assert!(too_full(Some(3 * GIB), 5 * GIB).unwrap().starts_with("Paused: this computer has only 3.0 GB"));
        assert_eq!(floor_from(None), 5 * GIB);
        assert_eq!(floor_from(Some("0.5")), GIB / 2);
        assert_eq!(floor_from(Some("-1")), 5 * GIB);
        assert_eq!(floor_from(Some("much")), 5 * GIB);
    }

    #[test]
    fn a_job_folder_goes_with_its_job() {
        let root = Dir::new("tmp");
        let tmp = JobTmp::new(&root.0).unwrap();
        let other = JobTmp::new(&root.0).unwrap();
        std::fs::create_dir_all(tmp.path().join("a/b")).unwrap();
        std::fs::write(tmp.path().join("a/b/file"), [1u8; 9000]).unwrap();
        assert!(held(&[tmp.path().to_path_buf()]) >= 9000);
        let path = tmp.path().to_path_buf();
        drop(tmp);
        assert!(!path.exists());
        assert!(other.path().exists());
    }

    #[test]
    fn only_a_dead_runners_quiet_leftovers_go() {
        assert_eq!(owner_pid("exp-ci-12-3"), Some(12));
        assert_eq!(owner_pid("ecode-12-3-push.pack"), Some(12));
        for name in ["exp-ci-12", "exp-ci-memory-12-a", "exp-ci-12-3-x", "ecode-12-3", "ecode-12-3-", "ecode-runner-a-12-3", "ecode--3-x", "exp-ci--3"] {
            assert_eq!(owner_pid(name), None, "{name}");
        }
        let root = Dir::new("left");
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let dead = child.id();
        child.wait().unwrap();
        let own = std::process::id();
        std::fs::create_dir(root.0.join(format!("exp-ci-{dead}-1"))).unwrap();
        std::fs::write(root.0.join(format!("exp-ci-{dead}-1/file")), "x").unwrap();
        std::fs::write(root.0.join(format!("ecode-{dead}-2-push.pack")), "x").unwrap();
        std::fs::write(root.0.join(format!("ecode-{own}-2-push.pack")), "x").unwrap();
        std::fs::write(root.0.join("notes"), "x").unwrap();
        assert_eq!(sweep_leftovers(&root.0, SystemTime::now()), 0, "just written");
        assert_eq!(sweep_leftovers(&root.0, SystemTime::now() + 2 * LEFTOVER_AGE), 2);
        let mut left: Vec<_> = std::fs::read_dir(&root.0).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, [format!("ecode-{own}-2-push.pack"), "notes".to_string()]);
    }
}
