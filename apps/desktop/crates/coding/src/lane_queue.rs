//! #EXP-2582: the device job queue, hosted on this machine
//! (`packages/eagent/fixtures/lanes.json`, the pure rules in
//! [`eagent::lanes`]).
//!
//! One queue per machine, beside the lane lock files: a JSON file under
//! `${EXP_LANE_LOCK_ROOT:-/tmp}/exp-lane-queue` (a reboot ends every job, and
//! the queue with them), every change under an exclusive `flock`. Every
//! caller settles it first with the machine's reading, so it moves whether
//! or not a host runs: `exponential lane …` (the CLI `scripts/lanes/lane.sh`
//! asks) and the hosts' beat ([`tick`], which also drains the wakes the
//! server turns into `lane:<class>` watch firings).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub use eagent::lanes;
use eagent::lanes::{AskResult, LaneClass, LaneConfig, LaneDevice, LaneEffect, LaneEvent, LaneJob, LaneState};
use serde::{Deserialize, Serialize};

/// The queue file's directory (beside the lane lock dirs).
pub fn queue_dir() -> PathBuf {
    let root = std::env::var_os("EXP_LANE_LOCK_ROOT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    root.join("exp-lane-queue")
}

/// What the file holds: the reducer's state and the wakes no host has
/// reported yet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueFile {
    #[serde(default)]
    pub state: LaneState,
    /// `(sessionId, class)` granted while queued, oldest first.
    #[serde(default)]
    pub wakes: Vec<Wake>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wake {
    pub session_id: String,
    pub class: LaneClass,
}

/// The machine's slots: `~/.config/exponential/lane-slots` (`heavy=2`), a
/// `${EXP_LANE_LOCK_ROOT:-/tmp}/exp-lane-slots` file overriding it for one
/// boot (lane.sh's `lane_slots`), else the fixture's defaults.
pub fn config() -> LaneConfig {
    let mut config = LaneConfig::default();
    let root = std::env::var_os("EXP_LANE_LOCK_ROOT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    let files = [dirs::config_dir().map(|dir| dir.join("exponential").join("lane-slots")), Some(root.join("exp-lane-slots"))];
    for file in files.into_iter().flatten() {
        if let Ok(text) = std::fs::read_to_string(&file) {
            apply_slots(&mut config, &text);
        }
    }
    config
}

/// `class=n` lines (lane.sh's format); anything else is ignored.
pub fn apply_slots(config: &mut LaneConfig, text: &str) {
    for line in text.lines() {
        let Some((name, value)) = line.split_once('=') else { continue };
        let Ok(slots) = value.trim().parse::<u32>() else { continue };
        let class = LaneClass::ALL.into_iter().find(|class| class.as_str() == name.trim());
        if let (Some(class), true) = (class, slots > 0) {
            config.slots.insert(class, slots);
        }
    }
}

/// The machine's reading: MemAvailable, free GB where builds land
/// (`build_dir`), whether the session slice is throttled, and which of the
/// queue's pids still live.
pub fn reading(build_dir: &Path, state: &LaneState) -> LaneDevice {
    let pids: HashSet<u32> = state.holders.iter().map(|h| h.job.pid).chain(state.waiters.iter().map(|w| w.job.pid)).collect();
    LaneDevice {
        available_gb: mem_available_gb().unwrap_or(f64::MAX),
        free_gb: crate::worktree_lifecycle::free_bytes(build_dir).map(|bytes| bytes as f64 / 1_073_741_824.).unwrap_or(f64::MAX),
        memory_high: crate::memory_pressure::throttled_slice().is_some(),
        alive: pids.into_iter().filter(|pid| pid_alive(*pid)).collect(),
    }
}

fn mem_available_gb() -> Option<f64> {
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
    parse_mem_available_gb(&meminfo)
}

/// `MemAvailable:` of a `/proc/meminfo`, in GiB.
pub fn parse_mem_available_gb(meminfo: &str) -> Option<f64> {
    let line = meminfo.lines().find(|line| line.starts_with("MemAvailable:"))?;
    let kb: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1_048_576.)
}

fn pid_alive(pid: u32) -> bool {
    pid > 0 && Path::new(&format!("/proc/{pid}")).exists()
}

/// #EXP-2868: how long a host's beat waits for `queue.lock`. The `lane`
/// commands take it from inside sessions, whose slice can crawl at its
/// memory limit; the beat never waits on them past this (it sends the last
/// lanes instead, [`beat_lanes`]).
pub const BEAT_WAIT: Duration = Duration::from_secs(2);

/// Run `f` on the queue file under its lock and write the result back.
/// Waits for the lock as long as it takes (the `lane` commands).
fn with_queue<T>(dir: &Path, f: impl FnOnce(&mut QueueFile) -> T) -> std::io::Result<T> {
    with_queue_within(dir, None, f)
}

/// [`with_queue`], giving up after `wait` (`Some`) with `TimedOut`.
fn with_queue_within<T>(dir: &Path, wait: Option<Duration>, f: impl FnOnce(&mut QueueFile) -> T) -> std::io::Result<T> {
    std::fs::create_dir_all(dir)?;
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("queue.lock"))?;
    // flock on unix, LockFileEx on Windows; released when `lock` drops.
    let deadline = wait.map(|wait| Instant::now() + wait);
    loop {
        let Some(deadline) = deadline else {
            match lock.lock() {
                Ok(()) => break,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        };
        match lock.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "queue.lock is held"));
            }
            Err(std::fs::TryLockError::Error(err)) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(std::fs::TryLockError::Error(err)) => return Err(err),
        }
    }
    let path = dir.join("queue.json");
    let mut file: QueueFile = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    let out = f(&mut file);
    let tmp = dir.join("queue.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&file).map_err(std::io::Error::other)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(out)
}

/// Fold a step's effects into the file: queued grants become wakes; an
/// overdue holder's lane.sh is sent TERM (it ends its own process tree,
/// #FEED-306). Returns the effects.
fn apply(file: &mut QueueFile, step: lanes::LaneStep, ended: &dyn Fn(&LaneJob)) -> Vec<LaneEffect> {
    let before: Vec<LaneJob> = file.state.holders.iter().map(|h| h.job.clone()).collect();
    for effect in &step.effects {
        match effect {
            LaneEffect::Wake { session_id, watch } => {
                if let Some(class) = LaneClass::ALL.into_iter().find(|class| class.watch() == *watch) {
                    file.wakes.push(Wake { session_id: session_id.clone(), class });
                }
            }
            LaneEffect::End { job_id, why: lanes::EndWhy::Overdue } => {
                if let Some(job) = before.iter().find(|job| &job.id == job_id) {
                    ended(job);
                }
            }
            _ => {}
        }
    }
    file.state = step.state;
    step.effects
}

/// TERM to an overdue holder's lane.sh (its pid, recorded at its ask).
fn end_overdue(job: &LaneJob) {
    if job.pid > 1 && pid_alive(job.pid) {
        log::warn!("lane queue: {} held the {} lane past its max hold: ending its lane.sh (pid {})", job.owner, job.class.as_str(), job.pid);
        // SAFETY: a plain signal to the pid the job registered as its own.
        #[cfg(unix)]
        unsafe {
            libc::kill(job.pid as i32, libc::SIGTERM)
        };
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// An ask: granted at once, queued with its place, or refused (disk).
pub fn ask(dir: &Path, build_dir: &Path, job: LaneJob) -> std::io::Result<AskResult> {
    let config = config();
    with_queue(dir, |file| {
        let mut probe = file.state.clone();
        probe.holders.retain(|h| h.job.id != job.id);
        probe.waiters.retain(|w| w.job.id != job.id);
        let mut device = reading(build_dir, &probe);
        if pid_alive(job.pid) {
            device.alive.push(job.pid);
        }
        let step = lanes::reduce(&probe, &LaneEvent::Ask { at: now_ms(), job, device }, &config);
        let result = step.result.clone().unwrap_or(AskResult::Queued(0));
        file.state = probe;
        apply(file, step, &end_overdue);
        result
    })
}

/// A job's command ended (or it stopped waiting).
pub fn release(dir: &Path, build_dir: &Path, job_id: &str) -> std::io::Result<()> {
    let config = config();
    with_queue(dir, |file| {
        let device = reading(build_dir, &file.state);
        let step = lanes::reduce(&file.state, &LaneEvent::Release { at: now_ms(), job_id: job_id.to_string(), device }, &config);
        apply(file, step, &end_overdue);
    })
}

/// Settle the queue with the machine's reading; returns the state after.
pub fn tick(dir: &Path, build_dir: &Path) -> std::io::Result<LaneState> {
    tick_within(dir, build_dir, None)
}

/// [`tick`], giving up after `wait` (`Some`) with `TimedOut`.
pub fn tick_within(dir: &Path, build_dir: &Path, wait: Option<Duration>) -> std::io::Result<LaneState> {
    let config = config();
    with_queue_within(dir, wait, |file| {
        let device = reading(build_dir, &file.state);
        let step = lanes::reduce(&file.state, &LaneEvent::Tick { at: now_ms(), device }, &config);
        apply(file, step, &end_overdue);
        file.state.clone()
    })
}

/// The last `doctor.lanes` a beat read ([`beat_lanes`]).
static LAST_LANES: std::sync::Mutex<Option<Vec<crate::device_doctor::DoctorLane>>> = std::sync::Mutex::new(None);

/// #EXP-2868: the hosts' beat: [`tick`] waiting at most [`BEAT_WAIT`] for
/// the lock; while a `lane` command holds it longer the doctor carries the
/// last lanes read (none before the first), and the wait is logged.
pub fn beat_lanes(dir: &Path, build_dir: &Path) -> Option<Vec<crate::device_doctor::DoctorLane>> {
    let ticked = tick_within(dir, build_dir, Some(BEAT_WAIT));
    let mut last = LAST_LANES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match ticked {
        Ok(state) => {
            *last = Some(doctor_lanes(&state));
        }
        Err(err) if err.kind() == std::io::ErrorKind::TimedOut => {
            log::warn!("lane queue: {} held over {}s: the doctor sends the last lanes", dir.join("queue.lock").display(), BEAT_WAIT.as_secs());
        }
        Err(err) => {
            log::warn!("lane queue: tick failed: {err}");
            *last = None;
        }
    }
    last.clone()
}

/// Where a job stands: `Some(Ok(slot))` holding, `Some(Err(place))`
/// waiting, `None` = not in the queue (released, ended, or never asked).
pub fn position(state: &LaneState, job_id: &str) -> Option<Result<u32, usize>> {
    if let Some(holder) = state.holders.iter().find(|h| h.job.id == job_id) {
        return Some(Ok(holder.slot));
    }
    let waiter = state.waiters.iter().find(|w| w.job.id == job_id)?;
    let mut line: Vec<_> = state.waiters.iter().filter(|w| w.job.class == waiter.job.class).collect();
    line.sort_by_key(|w| w.ticket);
    line.iter().position(|w| w.job.id == job_id).map(|i| Err(i + 1))
}

/// The wakes no host has reported yet, taken out of the file (a host that
/// fails to report them puts them back with [`requeue_wakes`]).
pub fn take_wakes(dir: &Path) -> std::io::Result<Vec<Wake>> {
    with_queue_within(dir, Some(BEAT_WAIT), |file| std::mem::take(&mut file.wakes))
}

pub fn requeue_wakes(dir: &Path, wakes: Vec<Wake>) -> std::io::Result<()> {
    with_queue_within(dir, Some(BEAT_WAIT), |file| {
        let mut back = wakes;
        back.append(&mut file.wakes);
        file.wakes = back;
    })
}

/// #EXP-2868: wakes a failed report could not put back into the file (its
/// lock held past [`BEAT_WAIT`]): the next beat reports them first.
static UNREPORTED: std::sync::Mutex<Vec<Wake>> = std::sync::Mutex::new(Vec::new());

/// #EXP-2582: the hosts' beat: the grants made to waiting sessions since the
/// last beat go to the server (`devices.laneGrants`), which fires their
/// `lane:<class>` watches. A failed report puts them back for the next beat;
/// grants for sessions without a uuid id (a person's shell) never leave.
pub fn report_wakes(trpc: &api::TrpcClient) {
    let dir = queue_dir();
    let mut wakes = std::mem::take(&mut *UNREPORTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    match take_wakes(&dir) {
        Ok(mut taken) => wakes.append(&mut taken),
        Err(err) if err.kind() == std::io::ErrorKind::TimedOut => {
            log::warn!("lane queue: {} held over {}s: its grants wait for the next beat", dir.join("queue.lock").display(), BEAT_WAIT.as_secs());
        }
        Err(_) => {}
    }
    let grants: Vec<api::devices::LaneGrant> = wakes
        .iter()
        .filter(|wake| uuid::Uuid::parse_str(&wake.session_id).is_ok())
        .map(|wake| api::devices::LaneGrant { session_id: wake.session_id.clone(), lane: wake.class.as_str().to_string() })
        .collect();
    if grants.is_empty() {
        return;
    }
    match api::devices::lane_grants(trpc, &grants) {
        Ok(woken) => log::info!("lane queue: {} grant(s) reported, {} session(s) woken", grants.len(), woken.len()),
        Err(err) => {
            log::warn!("lane queue: reporting {} grant(s) failed, retrying next beat: {err}", grants.len());
            if let Err(err) = requeue_wakes(&dir, wakes.clone()) {
                log::warn!("lane queue: the grants stay in memory for the next beat: {err}");
                UNREPORTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).extend(wakes);
            }
        }
    }
}

/// Whether the machine takes new session starts (`lanes.json` SATURATED):
/// `None` = yes, else why not.
pub fn saturated(build_dir: &Path) -> Option<lanes::Saturated> {
    saturated_reading(build_dir).map(|reading| reading.why)
}

/// Why the machine is saturated, with what the doctor's `saturated` row
/// says (device-doctor.json).
#[derive(Clone, Debug, PartialEq)]
pub struct SaturatedReading {
    pub why: lanes::Saturated,
    /// Free GB on the build disk, and the lanes' floor.
    pub free_gb: f64,
    pub floor_gb: f64,
    /// The throttled cgroup (`why` = memory).
    pub slice: Option<String>,
}

pub fn saturated_reading(build_dir: &Path) -> Option<SaturatedReading> {
    let config = config();
    let free_gb = crate::worktree_lifecycle::free_bytes(build_dir).map(|bytes| bytes as f64 / 1_073_741_824.).unwrap_or(f64::MAX);
    let slice = crate::memory_pressure::throttled_slice().map(|slice| slice.name);
    let why = lanes::saturated(free_gb, slice.is_some(), &config)?;
    Some(SaturatedReading { why, free_gb, floor_gb: config.min_free_gb, slice })
}

/// The last doctor run's [`saturated_reading`] (the hosts build the doctor
/// on every beat): what pickup holds new starts on ([`crate::pickup::drop_memory_held`]).
static LAST_SATURATED: std::sync::Mutex<Option<SaturatedReading>> = std::sync::Mutex::new(None);

pub fn note_saturated(reading: Option<SaturatedReading>) {
    *LAST_SATURATED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = reading;
}

pub fn last_saturated() -> Option<SaturatedReading> {
    LAST_SATURATED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

/// `doctor.lanes` (device-doctor.json): per class in `rules.classes` order
/// its holders by slot, then its waiters by ticket (place 1 = next), a class
/// with neither one `free` entry. Times are ISO instants.
pub fn doctor_lanes(state: &LaneState) -> Vec<crate::device_doctor::DoctorLane> {
    use crate::device_doctor::DoctorLane;
    let iso = |ms: i64| chrono::DateTime::from_timestamp_millis(ms).map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    let mut out = Vec::new();
    for class in LaneClass::ALL {
        let mut holders: Vec<_> = state.holders.iter().filter(|h| h.job.class == class).collect();
        holders.sort_by_key(|h| h.slot);
        let mut waiters: Vec<_> = state.waiters.iter().filter(|w| w.job.class == class).collect();
        waiters.sort_by_key(|w| w.ticket);
        if holders.is_empty() && waiters.is_empty() {
            out.push(DoctorLane { class: class.as_str().to_string(), state: "free".into(), owner: None, session_id: None, since: None, place: None });
            continue;
        }
        for holder in holders {
            out.push(DoctorLane {
                class: class.as_str().to_string(),
                state: "running".into(),
                owner: Some(holder.job.owner.clone()),
                session_id: holder.job.session_id.clone(),
                since: iso(holder.since),
                place: None,
            });
        }
        for (i, waiter) in waiters.into_iter().enumerate() {
            out.push(DoctorLane {
                class: class.as_str().to_string(),
                state: "waiting".into(),
                owner: Some(waiter.job.owner.clone()),
                session_id: waiter.job.session_id.clone(),
                since: iso(waiter.since),
                place: Some(i as u32 + 1),
            });
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("exp-lane-queue-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn job(id: &str, class: LaneClass, session: Option<&str>) -> LaneJob {
        LaneJob { id: id.into(), class, session_id: session.map(str::to_string), owner: id.into(), pid: std::process::id() }
    }

    /// #EXP-2582 `doctor.lanes`: per class its holders by slot, its waiters
    /// by ticket with their place, a class with neither one free entry.
    #[test]
    fn doctor_lanes_list_jobs_then_free_classes() {
        use eagent::lanes::{LaneHolder, LaneWaiter};
        let state = LaneState {
            next: 9,
            holders: vec![LaneHolder { job: job("h1", LaneClass::Heavy, Some("d4ef444c")), slot: 1, since: 1_765_195_680_000 }],
            waiters: vec![
                LaneWaiter { job: job("w2", LaneClass::Heavy, None), ticket: 8, since: 1_765_195_920_000 },
                LaneWaiter { job: job("w1", LaneClass::Heavy, Some("e9738662")), ticket: 5, since: 1_765_195_800_000 },
            ],
        };
        let lanes = doctor_lanes(&state);
        let summary: Vec<(String, String, Option<String>, Option<u32>)> =
            lanes.iter().map(|lane| (lane.class.clone(), lane.state.clone(), lane.owner.clone(), lane.place)).collect();
        let row = |class: &str, state: &str, owner: Option<&str>, place: Option<u32>| (class.to_string(), state.to_string(), owner.map(str::to_string), place);
        assert_eq!(
            summary,
            vec![
                row("ios", "free", None, None),
                row("android", "free", None, None),
                row("heavy", "running", Some("h1"), None),
                row("heavy", "waiting", Some("w1"), Some(1)),
                row("heavy", "waiting", Some("w2"), Some(2)),
                row("light", "free", None, None),
            ]
        );
        assert_eq!(lanes[2].since.as_deref(), Some("2025-12-08T12:08:00.000Z"));
        assert_eq!(lanes[2].session_id.as_deref(), Some("d4ef444c"));
        let json = serde_json::to_value(&lanes[0]).unwrap();
        assert_eq!(json, serde_json::json!({"class": "ios", "state": "free"}), "a free entry carries only its class");
    }

    #[test]
    fn slots_and_meminfo_parse() {
        let mut config = LaneConfig::default();
        apply_slots(&mut config, "heavy=2\nlight = 5\nbogus=3\nandroid=0\n# comment\n");
        assert_eq!(config.slots[&LaneClass::Heavy], 2);
        assert_eq!(config.slots[&LaneClass::Light], 5);
        assert_eq!(config.slots[&LaneClass::Android], 1, "0 is no slot count");
        let gb = parse_mem_available_gb("MemTotal: 1 kB\nMemAvailable:    8388608 kB\n").unwrap();
        assert!((gb - 8.).abs() < 1e-9);
        assert_eq!(parse_mem_available_gb("MemTotal: 1 kB\n"), None);
    }

    /// The file round trip: an ask granted, a second queued, the release
    /// grants it and leaves one wake for the host to report.
    #[test]
    fn a_release_hands_the_slot_on_and_leaves_a_wake() {
        let dir = temp("handover");
        // The ios lane: no memory floor, one slot.
        let build = std::env::temp_dir();
        if saturated(&build) == Some(lanes::Saturated::Disk) {
            return; // a nearly full /tmp would refuse every ask
        }
        assert_eq!(ask(&dir, &build, job("a", LaneClass::Ios, Some("s1"))).unwrap(), AskResult::Granted(true));
        assert_eq!(ask(&dir, &build, job("b", LaneClass::Ios, Some("s2"))).unwrap(), AskResult::Queued(1));
        let state = tick(&dir, &build).unwrap();
        assert_eq!(position(&state, "b"), Some(Err(1)));
        release(&dir, &build, "a").unwrap();
        let state = tick(&dir, &build).unwrap();
        assert_eq!(position(&state, "b"), Some(Ok(1)));
        assert_eq!(position(&state, "a"), None);
        let wakes = take_wakes(&dir).unwrap();
        assert_eq!(wakes, vec![Wake { session_id: "s2".into(), class: LaneClass::Ios }]);
        assert!(take_wakes(&dir).unwrap().is_empty(), "taken once");
        requeue_wakes(&dir, wakes.clone()).unwrap();
        assert_eq!(take_wakes(&dir).unwrap(), wakes);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Holds `dir`'s `queue.lock` the way a `lane` command does.
    pub(crate) fn hold_lock(dir: &Path) -> std::fs::File {
        std::fs::create_dir_all(dir).unwrap();
        let held = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("queue.lock")).unwrap();
        held.lock().unwrap();
        held
    }

    /// #EXP-2868: a `lane` command holding the lock never holds the beat:
    /// it gives up after [`BEAT_WAIT`] and the doctor keeps the last lanes.
    #[test]
    fn the_beat_never_waits_on_a_held_lock_past_its_limit() {
        let dir = temp("held");
        let build = std::env::temp_dir();
        let before = beat_lanes(&dir, &build).expect("lanes while free");
        let held = hold_lock(&dir);
        let started = Instant::now();
        let err = tick_within(&dir, &build, Some(Duration::from_millis(200))).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(2), "gave up on time: {:?}", started.elapsed());
        assert!(take_wakes(&dir).is_err_and(|err| err.kind() == std::io::ErrorKind::TimedOut));
        let started = Instant::now();
        assert_eq!(beat_lanes(&dir, &build), Some(before), "the last lanes ride");
        assert!(started.elapsed() < BEAT_WAIT + Duration::from_secs(2), "beat waited {:?}", started.elapsed());
        drop(held);
        assert!(tick_within(&dir, &build, Some(BEAT_WAIT)).is_ok(), "free again");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
