//! #EXP-2518: the disk keeper keeps [`Config::free_disk_gb`] (30 GB by
//! default, settings.json `cargoSweep`) free on the device.
//!
//! The MacBook ran out of disk three times in two days with the cargo sweep
//! ([`crate::cargo_target_gc`]) on: what filled it was never a stale unit of
//! a profile it sweeps but whole things nobody used any more. The callers of
//! the sweep (the CLI daemon's beat, the IDE's AutoSync pass, the lanes
//! through `exponential sweep-target --if-low`) run the keeper right after
//! it, so the order of one low-disk pass is, stopping as soon as the volume
//! has the goal free (re-measured after every deletion):
//!
//! a. the shared cargo target sweep (its own rules and cadence, unchanged);
//! b. **unused triples**: a `<target>/<triple>/` dir (`aarch64-apple-ios`,
//!    `wasm32-unknown-unknown`, ... holding a profile dir) whose newest
//!    `*/.fingerprint` mtime (its last build) is older than [`TRIPLE_MIN_AGE`],
//!    the oldest of all targets first, deleted whole while WE hold every
//!    cargo lock of its profiles (one held past [`LOCK_WAIT`] = a build's:
//!    that triple stays and the next oldest is tried);
//! s. **simulators** (macOS only; 2026-12-06 the MacBook lost 23 GB in hours,
//!    ~43 GB of per-session CoreSimulator devices): first `xcrun simctl
//!    delete unavailable` (devices of uninstalled runtimes), then each
//!    SHUT-DOWN device of `xcrun simctl list --json` ([`simulators_to_delete`])
//!    recorded by an ended session's manifest ([`SIM_MANIFEST_MIN_AGE`] old,
//!    no live run of it here), else unused for [`SIM_MIN_AGE`]
//!    (`lastBootedAt`, else its device dir's mtime), biggest first. Never a
//!    booted one, an `exp-store` one, one a live session lists, nor per
//!    (runtime, device type) the one "plain" device named like its type;
//! c. **stale DerivedData** (macOS only): a
//!    `~/Library/Developer/Xcode/DerivedData/<entry>/` whose own and its
//!    immediate children's mtimes are older than [`DERIVED_DATA_MIN_AGE`]
//!    (`ModuleCache.noindex` included, by the same rule);
//! d. **ended sessions' temp dirs**: a dir directly under `/tmp` or the temp
//!    dir named `<id8>`, `<id8>-*`, `exp-<id8>`, `exp-<id8>-*`
//!    ([`crate::session_manifest::temp_dir_id8`]) whose `<id8>` is no live
//!    run's on this host ([`crate::run_registry::live_host_runs`]), untouched
//!    (anything under it) for [`SESSION_DIR_MIN_AGE`].
//!
//! Nothing a process holds open (a file under it, a cwd, a mapped binary)
//! ever goes; an unreadable open-file list deletes nothing. The order is
//! b, s, c, d: a simulator frees the most (5-30 GB) for a device anybody
//! can `simctl create` again. Steps b-d run
//! when the volume is under the floor (at most every [`LOW_INTERVAL`], goal
//! = the floor) and, before it gets there, under the floor plus
//! [`HEADROOM_GB`] (at most every [`HEADROOM_INTERVAL`], goal = floor plus
//! headroom). The cadence is shared by every process through
//! `<data_dir>/disk-keeper.json`; `disk-keeper.lock` keeps two passes
//! apart. Each deletion is logged with its bytes, each pass in one line.
//! `cargoSweep.enabled: false` turns it off, `dryRun` reports only.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use crate::cargo_target_gc::{self, Config, HeldLock};

/// Above the floor by less than this (decimal GB), steps b-d already run,
/// hourly, so the floor is held before it is crossed.
pub const HEADROOM_GB: u64 = 10;

/// How often a pass runs while the volume is under the floor.
pub const LOW_INTERVAL: Duration = Duration::from_secs(15 * 60);

/// How often a pass runs while the volume is within [`HEADROOM_GB`] of it.
pub const HEADROOM_INTERVAL: Duration = Duration::from_secs(60 * 60);

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// A triple not built for this long is unused.
pub const TRIPLE_MIN_AGE: Duration = Duration::from_secs(3 * 24 * 60 * 60);

/// #EXP-2846: how long a triple's locks may be held before it counts as
/// building. A lock held for a moment (another process's sweep looking, a
/// forked child that has not exec'd yet) must not cost the oldest triple its
/// turn and a younger one its life.
pub const LOCK_WAIT: Duration = Duration::from_secs(2);

/// How often the locks are tried within [`LOCK_WAIT`].
const LOCK_POLL: Duration = Duration::from_millis(20);

/// A DerivedData entry untouched for this long is stale.
pub const DERIVED_DATA_MIN_AGE: Duration = Duration::from_secs(3 * 24 * 60 * 60);

/// An ended session's temp dir untouched for this long goes.
pub const SESSION_DIR_MIN_AGE: Duration = DAY;

/// A shut-down simulator not booted for this long goes.
pub const SIM_MIN_AGE: Duration = Duration::from_secs(2 * 24 * 60 * 60);

/// A session manifest untouched for this long, of a session without a live
/// run here, is an ended session's: the simulators it lists go.
pub const SIM_MANIFEST_MIN_AGE: Duration = Duration::from_secs(60 * 60);

/// The cadence's record (unix seconds of the last pass), under the data dir.
const STAMP_FILE: &str = "disk-keeper.json";

/// Held for the length of a pass (the daemon and the IDE run it both).
const LOCK_FILE: &str = "disk-keeper.lock";

/// The first part of a target triple (`<arch>[-…]`), by prefix.
const ARCHES: [&str; 17] = [
    "x86_64", "aarch64", "arm", "thumb", "i386", "i586", "i686", "wasm32", "wasm64", "riscv32", "riscv64",
    "powerpc", "mips", "s390x", "loongarch64", "sparc", "nvptx64",
];

/// Why a pass runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Under the floor: work back up to it.
    Low,
    /// Within [`HEADROOM_GB`] of it: work up to floor + headroom.
    Headroom,
}

/// Whether a pass is due with `free` bytes on the volume, a `floor` (bytes)
/// and the last pass at `last` (none yet = due).
pub fn due(free: u64, floor: u64, last: Option<SystemTime>, now: SystemTime) -> Option<Mode> {
    let since = |interval: Duration| {
        last.is_none_or(|last| now.duration_since(last).is_ok_and(|since| since >= interval))
    };
    if free < floor {
        since(LOW_INTERVAL).then_some(Mode::Low)
    } else if free < floor.saturating_add(HEADROOM_GB * 1_000_000_000) {
        since(HEADROOM_INTERVAL).then_some(Mode::Headroom)
    } else {
        None
    }
}

/// The bytes a pass works up to.
pub fn goal(mode: Mode, floor: u64) -> u64 {
    match mode {
        Mode::Low => floor,
        Mode::Headroom => floor.saturating_add(HEADROOM_GB * 1_000_000_000),
    }
}

/// One step of a pass, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Triple,
    Simulator,
    DerivedData,
    SessionDir,
}

impl Step {
    fn label(self) -> &'static str {
        match self {
            Step::Triple => "unused triple",
            Step::Simulator => "simulator",
            Step::DerivedData => "stale DerivedData",
            Step::SessionDir => "ended session's temp dir",
        }
    }
}

/// One dir a pass deleted (or, dry, would delete).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removal {
    pub step: Step,
    pub path: PathBuf,
    pub bytes: u64,
}

/// What a pass found and did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeeperReport {
    pub mode: Option<Mode>,
    pub goal: u64,
    pub dry_run: bool,
    pub free_before: Option<u64>,
    pub free_after: Option<u64>,
    pub removed: Vec<Removal>,
    /// Candidates kept because a process holds something under them.
    pub kept_open: usize,
    /// Triples kept because a build held one of their profiles' locks.
    pub kept_locked: usize,
    /// The open-file probe failed: nothing was deleted.
    pub probe_failed: bool,
    /// A live run without a session id: step d was skipped.
    pub session_dirs_skipped: bool,
    /// The volume had the goal free when the pass ended.
    pub reached_goal: bool,
}

impl KeeperReport {
    pub fn freed(&self) -> u64 {
        self.removed.iter().map(|removal| removal.bytes).sum()
    }

    fn freed_by(&self, step: Step) -> (usize, u64) {
        let of_step = self.removed.iter().filter(|removal| removal.step == step);
        (of_step.clone().count(), of_step.map(|removal| removal.bytes).sum())
    }

    /// The pass's log line.
    pub fn summary(&self) -> String {
        let size = crate::worktree_lifecycle::format_free;
        let free = |bytes: Option<u64>| bytes.map_or_else(|| "?".to_string(), size);
        let (triples, triple_bytes) = self.freed_by(Step::Triple);
        let (sims, sim_bytes) = self.freed_by(Step::Simulator);
        let (derived, derived_bytes) = self.freed_by(Step::DerivedData);
        let (sessions, session_bytes) = self.freed_by(Step::SessionDir);
        let mut line = format!(
            "disk keeper ({} pass, goal {} free): {} {} ({} triples {}, {} simulators {}, {} DerivedData {}, {} session dirs {}); free {} → {}",
            match self.mode {
                Some(Mode::Low) => "low",
                Some(Mode::Headroom) => "headroom",
                None => "forced",
            },
            size(self.goal),
            if self.dry_run { "would free" } else { "freed" },
            size(self.freed()),
            triples,
            size(triple_bytes),
            sims,
            size(sim_bytes),
            derived,
            size(derived_bytes),
            sessions,
            size(session_bytes),
            free(self.free_before),
            free(self.free_after),
        );
        if self.kept_open > 0 || self.kept_locked > 0 {
            line.push_str(&format!("; kept {} open, {} building", self.kept_open, self.kept_locked));
        }
        if self.probe_failed {
            line.push_str("; couldn't list open files, deleted nothing");
        }
        if self.session_dirs_skipped {
            line.push_str("; a live run has no session id, temp dirs skipped");
        }
        if !self.reached_goal {
            line.push_str("; goal not reached");
        }
        if self.dry_run {
            line.push_str(" (dry run)");
        }
        line
    }
}

/// Where a pass looks and by what clock.
#[derive(Clone, Debug)]
pub struct Plan<'a> {
    /// Shared cargo targets (step b).
    pub targets: &'a [PathBuf],
    /// The simulators to delete, in order ([`simulators_to_delete`]); `None`
    /// = skip step s (not macOS, or simctl could not list them).
    pub simulators: Option<&'a [SimCandidate]>,
    /// Xcode's DerivedData (step c); `None` = skip (Linux).
    pub derived_data: Option<&'a Path>,
    /// The temp roots (step d).
    pub temp_roots: &'a [PathBuf],
    /// The live runs' session ids; `None` = one has no id, skip step d.
    pub live_ids: Option<&'a [String]>,
    pub now: SystemTime,
    pub goal: u64,
    pub dry_run: bool,
    /// How long to wait for a triple's locks ([`LOCK_WAIT`]).
    pub lock_wait: Duration,
}

/// One dir a step may delete, by age (oldest first).
struct Candidate {
    step: Step,
    path: PathBuf,
    age_mtime: SystemTime,
    /// Step s: the device (deleted by simctl, its bytes measured already).
    sim: Option<SimCandidate>,
}

/// Steps b-d over `plan`. `free(freed)` = the volume's free bytes now
/// (`freed` = what this pass deleted so far, for a dry run's estimate);
/// `open_files()` = every file a process holds (asked once, at the first
/// candidate; `None` = unknown, nothing goes); `simctl_delete(arg)` = `xcrun
/// simctl delete <arg>` (a UDID, or `unavailable`), whether it succeeded.
pub fn run_steps(
    plan: &Plan,
    free: &mut dyn FnMut(u64) -> Option<u64>,
    open_files: &mut dyn FnMut() -> Option<Vec<PathBuf>>,
    simctl_delete: &mut dyn FnMut(&str) -> bool,
) -> KeeperReport {
    let mut report = KeeperReport { goal: plan.goal, dry_run: plan.dry_run, ..KeeperReport::default() };
    report.free_before = free(0);
    let enough = |free: Option<u64>| free.is_some_and(|free| free >= plan.goal);
    if enough(report.free_before) {
        report.free_after = report.free_before;
        report.reached_goal = true;
        return report;
    }
    let mut open: Option<Vec<PathBuf>> = None;
    for step in [Step::Triple, Step::Simulator, Step::DerivedData, Step::SessionDir] {
        let candidates: Vec<Candidate> = match step {
            Step::Triple => by_age(plan.targets.iter().flat_map(|target| unused_triples(target, plan.now)).collect()),
            Step::Simulator => match plan.simulators {
                Some(sims) => {
                    // Cheap, and nobody's: the devices of uninstalled runtimes.
                    if !plan.dry_run {
                        let ok = simctl_delete("unavailable");
                        log::info!("disk keeper: simctl delete unavailable → {}", if ok { "ok" } else { "failed" });
                        let now_free = free(report.freed());
                        if enough(now_free) {
                            report.free_after = now_free;
                            report.reached_goal = true;
                            return report;
                        }
                    }
                    sims.iter()
                        .map(|sim| Candidate {
                            step: Step::Simulator,
                            path: sim.path.clone(),
                            age_mtime: sim.last_used.unwrap_or(plan.now),
                            sim: Some(sim.clone()),
                        })
                        .collect()
                }
                None => Vec::new(),
            },
            Step::DerivedData => plan.derived_data.map(|root| stale_derived_data(root, plan.now)).unwrap_or_default(),
            Step::SessionDir => match plan.live_ids {
                Some(live) => ended_session_dirs(plan.temp_roots, live, plan.now),
                None => {
                    report.session_dirs_skipped = true;
                    Vec::new()
                }
            },
        };
        for candidate in candidates {
            if open.is_none() {
                match open_files() {
                    Some(files) => open = Some(files),
                    None => {
                        report.probe_failed = true;
                        report.free_after = free(report.freed());
                        return report;
                    }
                }
            }
            let Some(bytes) = take(&candidate, plan, open.as_deref().unwrap_or_default(), &mut report, simctl_delete)
            else {
                continue;
            };
            let what = match &candidate.sim {
                Some(sim) => format!("\"{}\" {} ({})", sim.name, sim.udid, sim.reason.label()),
                None => candidate.path.display().to_string(),
            };
            log::info!(
                "disk keeper: {} {} {what} ({}, {bytes} bytes)",
                if plan.dry_run { "would remove" } else { "removed" },
                candidate.step.label(),
                crate::worktree_lifecycle::format_free(bytes),
            );
            report.removed.push(Removal { step: candidate.step, path: candidate.path, bytes });
            let now_free = free(report.freed());
            if enough(now_free) {
                report.free_after = now_free;
                report.reached_goal = true;
                return report;
            }
        }
    }
    report.free_after = free(report.freed());
    report.reached_goal = enough(report.free_after);
    report
}

/// Deletes one candidate unless it is held open, a build holds its locks or
/// it was written since the walk; the bytes it freed (dry: would free).
fn take(
    candidate: &Candidate,
    plan: &Plan,
    open: &[PathBuf],
    report: &mut KeeperReport,
    simctl_delete: &mut dyn FnMut(&str) -> bool,
) -> Option<u64> {
    let real = fs::canonicalize(&candidate.path).ok()?;
    if open.iter().any(|file| file.starts_with(&real)) {
        report.kept_open += 1;
        return None;
    }
    if let Some(sim) = &candidate.sim {
        if plan.dry_run {
            return Some(sim.bytes);
        }
        if simctl_delete(&sim.udid) {
            return Some(sim.bytes);
        }
        log::warn!("disk keeper: couldn't delete simulator \"{}\" {}", sim.name, sim.udid);
        return None;
    }
    let _locks = match candidate.step {
        Step::Triple => match lock_triple_within(&candidate.path, plan.lock_wait) {
            Some(locks) => locks,
            None => {
                report.kept_locked += 1;
                return None;
            }
        },
        _ => Vec::new(),
    };
    // Under the locks: a triple a build used since the walk stays.
    let (mtime, min_age) = match candidate.step {
        Step::Triple => (triple_last_build(&candidate.path)?, TRIPLE_MIN_AGE),
        Step::Simulator => return None,
        Step::DerivedData => (shallow_mtime(&candidate.path)?, DERIVED_DATA_MIN_AGE),
        Step::SessionDir => (cargo_target_gc::newest_mtime(&candidate.path)?, SESSION_DIR_MIN_AGE),
    };
    if !older_than(mtime, plan.now, min_age) {
        return None;
    }
    let bytes = cargo_target_gc::tree_size(&candidate.path);
    if plan.dry_run {
        return Some(bytes);
    }
    match fs::remove_dir_all(&candidate.path) {
        Ok(()) => Some(bytes),
        Err(err) => {
            log::warn!("disk keeper: couldn't remove {}: {err}", candidate.path.display());
            None
        }
    }
}

fn older_than(mtime: SystemTime, now: SystemTime, age: Duration) -> bool {
    now.duration_since(mtime).is_ok_and(|since| since >= age)
}

/// Whether `name` is a target triple's (`<arch>-<rest>`, a known arch).
pub fn looks_like_triple(name: &str) -> bool {
    let Some((arch, rest)) = name.split_once('-') else { return false };
    !rest.is_empty()
        && ARCHES.iter().any(|known| arch.starts_with(known))
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// A profile dir of a triple: cargo's lock or fingerprints in it.
fn is_profile(dir: &Path) -> bool {
    dir.join(".cargo-lock").is_file() || dir.join(".fingerprint").is_dir()
}

fn real_dirs(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
        .collect();
    out.sort();
    out
}

fn profiles_of(triple: &Path) -> Vec<PathBuf> {
    real_dirs(triple).into_iter().map(|(_, path)| path).filter(|path| is_profile(path)).collect()
}

/// A triple's last build: the newest mtime in its profiles' `.fingerprint`
/// dirs (none = its own and its children's mtimes).
fn triple_last_build(triple: &Path) -> Option<SystemTime> {
    profiles_of(triple)
        .iter()
        .map(|profile| profile.join(".fingerprint"))
        .filter(|dir| dir.is_dir())
        .filter_map(|dir| cargo_target_gc::newest_mtime(&dir))
        .max()
        .or_else(|| shallow_mtime(triple))
}

/// The newest of a dir's own mtime and its immediate children's.
fn shallow_mtime(dir: &Path) -> Option<SystemTime> {
    let own = dir.symlink_metadata().ok()?.modified().ok()?;
    let children = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.path().symlink_metadata().ok()?.modified().ok());
    Some(children.fold(own, SystemTime::max))
}

/// Every cargo lock of the triple's profiles, held until dropped; `None` =
/// a build or a lane job holds one.
fn lock_triple(triple: &Path) -> Option<Vec<HeldLock>> {
    let mut held = Vec::new();
    // The target's own, a lane job's (#EXP-2995).
    if let Some(target) = triple.parent() {
        held.extend(cargo_target_gc::lane_guard(target)?);
    }
    for profile in profiles_of(triple) {
        held.extend(cargo_target_gc::try_lock_profile(&profile)?);
    }
    Some(held)
}

/// [`lock_triple`], tried again until `wait` is over.
fn lock_triple_within(triple: &Path, wait: Duration) -> Option<Vec<HeldLock>> {
    let deadline = Instant::now() + wait;
    loop {
        if let Some(locks) = lock_triple(triple) {
            return Some(locks);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(LOCK_POLL);
    }
}

fn by_age(mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    candidates.sort_by(|a, b| (a.age_mtime, &a.path).cmp(&(b.age_mtime, &b.path)));
    candidates
}

/// Step b: the target's triple dirs not built for [`TRIPLE_MIN_AGE`].
fn unused_triples(target: &Path, now: SystemTime) -> Vec<Candidate> {
    by_age(
        real_dirs(target)
            .into_iter()
            .filter(|(name, path)| looks_like_triple(name) && !profiles_of(path).is_empty())
            .filter_map(|(_, path)| {
                let last = triple_last_build(&path)?;
                older_than(last, now, TRIPLE_MIN_AGE).then_some(Candidate { step: Step::Triple, path, age_mtime: last, sim: None })
            })
            .collect(),
    )
}

/// Step c: DerivedData entries untouched for [`DERIVED_DATA_MIN_AGE`].
fn stale_derived_data(root: &Path, now: SystemTime) -> Vec<Candidate> {
    by_age(
        real_dirs(root)
            .into_iter()
            .filter_map(|(_, path)| {
                let mtime = shallow_mtime(&path)?;
                older_than(mtime, now, DERIVED_DATA_MIN_AGE).then_some(Candidate {
                    step: Step::DerivedData,
                    path,
                    age_mtime: mtime,
                    sim: None,
                })
            })
            .collect(),
    )
}

/// Step d: the dirs under `roots` named after a session no live run is of,
/// untouched for [`SESSION_DIR_MIN_AGE`].
fn ended_session_dirs(roots: &[PathBuf], live: &[String], now: SystemTime) -> Vec<Candidate> {
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut out = Vec::new();
    for root in roots {
        for (name, path) in real_dirs(root) {
            let Some(id8) = crate::session_manifest::temp_dir_id8(&name) else { continue };
            if live.iter().any(|id| id.starts_with(id8)) {
                continue;
            }
            let real = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if seen.contains(&real) {
                continue;
            }
            seen.push(real);
            let Some(mtime) = cargo_target_gc::newest_mtime(&path) else { continue };
            if older_than(mtime, now, SESSION_DIR_MIN_AGE) {
                out.push(Candidate { step: Step::SessionDir, path, age_mtime: mtime, sim: None });
            }
        }
    }
    by_age(out)
}

/// One device of `xcrun simctl list --json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimDevice {
    pub udid: String,
    pub name: String,
    /// `Shutdown`, `Booted`, `Booting`, `Shutting Down`, `Creating`, ...
    pub state: String,
    /// The runtime identifier (the key it is listed under).
    pub runtime: String,
    /// `deviceTypeIdentifier` (empty when absent).
    pub device_type: String,
    pub last_booted_at: Option<SystemTime>,
}

/// What `xcrun simctl list --json` lists that step s needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SimList {
    pub devices: Vec<SimDevice>,
    /// `devicetypes`' (identifier, name) (not in `list devices --json`).
    pub device_types: Vec<(String, String)>,
}

/// (pure) `xcrun simctl list --json` (or `list devices --json`); `None` =
/// not its JSON. Devices without a UDID, name or state are skipped.
pub fn parse_simctl_list(json: &str) -> Option<SimList> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let mut list = SimList::default();
    for (runtime, devices) in value.get("devices")?.as_object()? {
        for device in devices.as_array().into_iter().flatten() {
            let text = |key: &str| device.get(key).and_then(|value| value.as_str()).map(str::to_string);
            let (Some(udid), Some(name), Some(state)) = (text("udid"), text("name"), text("state")) else { continue };
            if udid.len() != 36 || !udid.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
                continue;
            }
            let last_booted_at = text("lastBootedAt")
                .and_then(|at| chrono::DateTime::parse_from_rfc3339(&at).ok())
                .map(SystemTime::from);
            list.devices.push(SimDevice {
                udid,
                name,
                state,
                runtime: runtime.clone(),
                device_type: text("deviceTypeIdentifier").unwrap_or_default(),
                last_booted_at,
            });
        }
    }
    for kind in value.get("devicetypes").and_then(|kinds| kinds.as_array()).into_iter().flatten() {
        let text = |key: &str| kind.get(key).and_then(|value| value.as_str()).map(str::to_string);
        if let (Some(identifier), Some(name)) = (text("identifier"), text("name")) {
            list.device_types.push((identifier, name));
        }
    }
    Some(list)
}

/// (pure) The name of a device type's own device: `devicetypes`' name, else
/// the identifier's tail (`…SimDeviceType.iPhone-17-Pro-Max` → `iPhone 17
/// Pro Max`).
pub fn device_type_name(list: &SimList, identifier: &str) -> Option<String> {
    if let Some((_, name)) = list.device_types.iter().find(|(id, _)| id == identifier) {
        return Some(name.clone());
    }
    let tail = identifier.strip_prefix("com.apple.CoreSimulator.SimDeviceType.")?;
    (!tail.is_empty()).then(|| tail.replace('-', " "))
}

/// Why step s deletes a simulator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SimReason {
    /// An ended session's manifest lists it.
    EndedSession,
    /// Not booted for [`SIM_MIN_AGE`].
    Unused,
}

impl SimReason {
    fn label(self) -> &'static str {
        match self {
            SimReason::EndedSession => "its session ended",
            SimReason::Unused => "unused",
        }
    }
}

/// A simulator step s deletes, its bytes measured before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimCandidate {
    pub udid: String,
    pub name: String,
    /// Its device dir (`~/Library/Developer/CoreSimulator/Devices/<udid>`).
    pub path: PathBuf,
    pub reason: SimReason,
    pub last_used: Option<SystemTime>,
    pub bytes: u64,
}

/// The simulators one session manifest lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimManifest {
    pub session: String,
    /// The manifest file's mtime.
    pub modified: SystemTime,
    pub udids: Vec<String>,
}

/// What [`simulators_to_delete`] decides by, injected.
pub struct SimFacts<'a> {
    pub now: SystemTime,
    /// The live runs' session ids on this host; `None` = a live run has no
    /// id: every listed simulator stays.
    pub live: Option<&'a [String]>,
    pub manifests: &'a [SimManifest],
    pub devices_root: &'a Path,
    /// `lastBootedAt`, else its device dir's mtime.
    pub last_used: &'a dyn Fn(&SimDevice) -> Option<SystemTime>,
    /// Its device dir's bytes (asked only of what goes).
    pub size: &'a dyn Fn(&SimDevice) -> u64,
}

/// (pure) Step s's simulators, in order: an ended session's first, then
/// the unused ones, each biggest first. Only SHUT-DOWN devices; never one
/// named `*exp-store*`, one a live (or under [`SIM_MANIFEST_MIN_AGE`] old)
/// manifest lists, nor per (runtime, device type) the one "plain" device
/// named like its type (the most recently used of several).
pub fn simulators_to_delete(list: &SimList, facts: &SimFacts) -> Vec<SimCandidate> {
    let last_used: Vec<Option<SystemTime>> = list.devices.iter().map(|device| (facts.last_used)(device)).collect();
    // Per (runtime, type): the plain device kept.
    let mut plain: Vec<((&str, String), usize)> = Vec::new();
    for (at, device) in list.devices.iter().enumerate() {
        let type_name = device_type_name(list, &device.device_type);
        if type_name.as_deref().is_some_and(|name| name != device.name) {
            continue;
        }
        // No type to tell by: its own name is its group (keeps one each).
        let group = (device.runtime.as_str(), if device.device_type.is_empty() { device.name.clone() } else { device.device_type.clone() });
        match plain.iter_mut().find(|(key, _)| *key == group) {
            Some((_, kept)) => {
                let newer = (last_used[at], std::cmp::Reverse(&device.udid))
                    > (last_used[*kept], std::cmp::Reverse(&list.devices[*kept].udid));
                if newer {
                    *kept = at;
                }
            }
            None => plain.push((group, at)),
        }
    }
    let ended = |manifest: &SimManifest| {
        facts.live.is_some_and(|live| {
            !live.iter().any(|id| *id == manifest.session) && older_than(manifest.modified, facts.now, SIM_MANIFEST_MIN_AGE)
        })
    };
    let mut out: Vec<SimCandidate> = Vec::new();
    for (at, device) in list.devices.iter().enumerate() {
        if device.state != "Shutdown" || device.name.contains("exp-store") || plain.iter().any(|(_, kept)| *kept == at) {
            continue;
        }
        let listed: Vec<&SimManifest> = facts
            .manifests
            .iter()
            .filter(|manifest| manifest.udids.iter().any(|udid| udid.eq_ignore_ascii_case(&device.udid)))
            .collect();
        if listed.iter().any(|manifest| !ended(manifest)) {
            continue;
        }
        let reason = if !listed.is_empty() {
            SimReason::EndedSession
        } else if last_used[at].is_some_and(|used| older_than(used, facts.now, SIM_MIN_AGE)) {
            SimReason::Unused
        } else {
            continue;
        };
        out.push(SimCandidate {
            udid: device.udid.clone(),
            name: device.name.clone(),
            path: facts.devices_root.join(&device.udid),
            reason,
            last_used: last_used[at],
            bytes: (facts.size)(device),
        });
    }
    out.sort_by(|a, b| (a.reason, std::cmp::Reverse(a.bytes), &a.udid).cmp(&(b.reason, std::cmp::Reverse(b.bytes), &b.udid)));
    out
}

/// The sessions' manifests that list simulators.
fn sim_manifests() -> Vec<SimManifest> {
    let Some(dir) = crate::session_manifest::manifest_dir() else { return Vec::new() };
    crate::session_manifest::sessions_with_manifests(&dir)
        .into_iter()
        .filter_map(|session| {
            let path = dir.join(&session);
            let modified = path.metadata().ok()?.modified().ok()?;
            let udids: Vec<String> = crate::session_manifest::parse(&fs::read_to_string(&path).ok()?)
                .into_iter()
                .filter_map(|entry| match entry {
                    crate::session_manifest::Entry::Simulator(udid) => Some(udid),
                    _ => None,
                })
                .collect();
            (!udids.is_empty()).then_some(SimManifest { session, modified, udids })
        })
        .collect()
}

/// `xcrun simctl <args>` on the login shell's PATH, bounded: (success,
/// stdout); `None` = never started or timed out (killed).
fn simctl(args: &[&str], timeout: Duration) -> Option<(bool, String)> {
    use std::io::Read as _;
    use wait_timeout::ChildExt as _;
    let mut child = terminal::process::background_command(terminal::process::system_tool("xcrun"))
        .arg("simctl")
        .args(args)
        .env("PATH", terminal::pty::login_path())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut out = String::new();
        let _ = stdout.read_to_string(&mut out);
        out
    });
    let status = match child.wait_timeout(timeout) {
        Ok(Some(status)) => status,
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
    };
    Some((status.success(), reader.join().ok()?))
}

/// Step s's simulators on this Mac (`None` elsewhere, or unlistable).
fn simulator_plan(live: Option<&[String]>, now: SystemTime) -> Option<Vec<SimCandidate>> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let devices_root = PathBuf::from(std::env::var_os("HOME")?).join("Library/Developer/CoreSimulator/Devices");
    let (ok, json) = simctl(&["list", "--json"], Duration::from_secs(60))?;
    let list = parse_simctl_list(&json).filter(|_| ok)?;
    let manifests = sim_manifests();
    let mtime = |path: &Path| path.symlink_metadata().ok()?.modified().ok();
    Some(simulators_to_delete(
        &list,
        &SimFacts {
            now,
            live,
            manifests: &manifests,
            devices_root: &devices_root,
            last_used: &|device| device.last_booted_at.or_else(|| mtime(&devices_root.join(&device.udid))),
            size: &|device| cargo_target_gc::tree_size(&devices_root.join(&device.udid)),
        },
    ))
}

#[derive(Serialize, Deserialize)]
struct Stamp {
    at: u64,
}

fn last_pass(data_dir: &Path) -> Option<SystemTime> {
    let raw = fs::read_to_string(data_dir.join(STAMP_FILE)).ok()?;
    let stamp: Stamp = serde_json::from_str(&raw).ok()?;
    Some(SystemTime::UNIX_EPOCH + Duration::from_secs(stamp.at))
}

fn stamp(data_dir: &Path, now: SystemTime) {
    let at = now.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    if let Ok(rendered) = serde_json::to_string(&Stamp { at }) {
        if let Err(err) = api::atomic_file::write_atomic(&data_dir.join(STAMP_FILE), &rendered) {
            log::warn!("disk keeper: couldn't record the pass: {err}");
        }
    }
}

/// The live runs' session ids (`None` = a live run has no id to compare).
fn live_ids(data_dir: &Path) -> Option<Vec<String>> {
    let ids: Vec<String> = crate::run_registry::live_host_runs(data_dir).into_iter().map(|(id, _)| id).collect();
    ids.iter().all(|id| id.len() >= 8).then_some(ids)
}

fn derived_data_root() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Developer/Xcode/DerivedData"))
}

fn temp_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for root in [PathBuf::from("/tmp"), std::env::temp_dir()] {
        let real = fs::canonicalize(&root).unwrap_or(root);
        if !roots.contains(&real) {
            roots.push(real);
        }
    }
    roots
}

/// The pass the callers run right after the cargo sweep of `targets`, when
/// due ([`due`], the cadence every process shares). `None` = off, not due,
/// the volume unreadable or another process's pass running.
pub fn keep_if_due(targets: &[PathBuf], data_dir: &Path) -> Option<KeeperReport> {
    keep(targets, data_dir, false, false)
}

/// `exponential sweep-target` without `--if-low`: a pass now whenever the
/// volume is within the headroom, whatever the cadence.
pub fn keep_now(targets: &[PathBuf], data_dir: &Path, dry_run: bool) -> Option<KeeperReport> {
    keep(targets, data_dir, true, dry_run)
}

fn keep(targets: &[PathBuf], data_dir: &Path, force: bool, dry_flag: bool) -> Option<KeeperReport> {
    let config = Config::load(data_dir);
    if !config.enabled {
        return None;
    }
    let floor = config.threshold_bytes();
    let probes: Vec<PathBuf> = targets.iter().cloned().chain([data_dir.to_path_buf()]).collect();
    let free_now = || probes.iter().filter_map(|probe| crate::worktree_lifecycle::free_bytes(probe)).min();
    let now = SystemTime::now();
    // Cheap first: a volume well above the floor never takes the lock.
    due(free_now()?, floor, None, now)?;
    fs::create_dir_all(data_dir).ok()?;
    let lock = OpenOptions::new().create(true).truncate(false).write(true).open(data_dir.join(LOCK_FILE)).ok()?;
    let _lock = HeldLock::try_take(lock)?;
    let mode = due(free_now()?, floor, if force { None } else { last_pass(data_dir) }, now)?;
    // #FEED-387: a dry run (`--dry-run`) never pushes the next real pass back.
    if !dry_flag {
        stamp(data_dir, now);
    }
    let dry_run = dry_flag || config.dry_run;
    let live = live_ids(data_dir);
    let derived = derived_data_root();
    let roots = temp_roots();
    let sims = simulator_plan(live.as_deref(), now);
    let plan = Plan {
        targets,
        simulators: sims.as_deref(),
        derived_data: derived.as_deref(),
        temp_roots: &roots,
        live_ids: live.as_deref(),
        now,
        goal: goal(mode, floor),
        dry_run,
        lock_wait: LOCK_WAIT,
    };
    let mut report = run_steps(
        &plan,
        &mut |freed| free_now().map(|free| if dry_run { free.saturating_add(freed) } else { free }),
        &mut || cargo_target_gc::open_files_under(Path::new("/")),
        &mut |arg| simctl(&["delete", arg], Duration::from_secs(180)).is_some_and(|(ok, _)| ok),
    );
    report.mode = (!force).then_some(mode);
    log::info!("{}", report.summary());
    Some(report)
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(tag: &str) -> TempDir {
        let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("exp-disk-keeper-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        TempDir(fs::canonicalize(&path).unwrap())
    }

    const HOUR: Duration = Duration::from_secs(60 * 60);

    fn write(path: &Path, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![0u8; bytes]).unwrap();
    }

    /// Set the mtime of `path` and everything under it to `hours` ago.
    fn age(path: &Path, hours: u32) {
        if path.symlink_metadata().unwrap().is_dir() {
            for entry in fs::read_dir(path).unwrap().flatten() {
                age(&entry.path(), hours);
            }
        }
        File::open(path).unwrap().set_modified(SystemTime::now() - HOUR * hours).unwrap();
    }

    /// A triple dir with one built profile (`debug`): a 100-byte rlib, its
    /// fingerprint and cargo's locks, all `hours` old.
    fn triple(target: &Path, name: &str, hours: u32) -> PathBuf {
        let dir = target.join(name);
        let debug = dir.join("debug");
        for lock in [".cargo-build-lock", ".cargo-lock", ".cargo-artifact-lock"] {
            write(&debug.join(lock), 0);
        }
        write(&debug.join("deps/libfoo-0123456789abcdef.rlib"), 100);
        write(&debug.join(".fingerprint/foo-0123456789abcdef/lib-foo"), 1);
        age(&dir, hours);
        dir
    }

    fn plan<'a>(targets: &'a [PathBuf], roots: &'a [PathBuf], live: Option<&'a [String]>, goal: u64) -> Plan<'a> {
        Plan {
            targets,
            simulators: None,
            derived_data: None,
            temp_roots: roots,
            live_ids: live,
            now: SystemTime::now(),
            goal,
            dry_run: false,
            lock_wait: Duration::ZERO,
        }
    }

    /// A volume with 0 bytes free that gains what the pass deletes.
    fn run(plan: &Plan, open: Vec<PathBuf>) -> KeeperReport {
        run_steps(plan, &mut |freed| Some(freed), &mut || Some(open.clone()), &mut |_| panic!("no simctl"))
    }

    fn names(report: &KeeperReport) -> Vec<String> {
        report.removed.iter().map(|removal| removal.path.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn triples_are_told_by_their_arch() {
        for name in [
            "aarch64-apple-ios",
            "aarch64-apple-ios-sim",
            "x86_64-apple-darwin",
            "wasm32-unknown-unknown",
            "aarch64-linux-android",
            "armv7-linux-androideabi",
            "x86_64-unknown-linux-gnu",
            "wasm32-wasip1",
        ] {
            assert!(looks_like_triple(name), "{name}");
        }
        for name in ["debug", "release", "release-lto", "doc", "tmp", "flycheck0", "x86_64", "foo-bar-baz", "aarch64-apple ios"] {
            assert!(!looks_like_triple(name), "{name}");
        }
    }

    #[test]
    fn a_pass_is_due_under_the_floor_or_within_the_headroom() {
        let floor = 30_000_000_000;
        let now = SystemTime::now();
        let ago = |minutes: u64| Some(now - Duration::from_secs(minutes * 60));
        assert_eq!(due(floor - 1, floor, None, now), Some(Mode::Low));
        assert_eq!(due(floor - 1, floor, ago(14), now), None);
        assert_eq!(due(floor - 1, floor, ago(15), now), Some(Mode::Low));
        assert_eq!(due(floor, floor, ago(30), now), None);
        assert_eq!(due(floor + 9_999_999_999, floor, ago(60), now), Some(Mode::Headroom));
        assert_eq!(due(floor + 10_000_000_000, floor, None, now), None);
        assert_eq!(goal(Mode::Low, floor), floor);
        assert_eq!(goal(Mode::Headroom, floor), 40_000_000_000);
    }

    #[test]
    fn unused_triples_go_unless_young_open_or_building() {
        let tmp = temp_dir("triples");
        let target = tmp.0.join("repo.cargo-target");
        write(&target.join("CACHEDIR.TAG"), 0);
        // The host's own profile: never a triple.
        triple(&target, "debug-host", 100);
        let host = target.join("debug");
        write(&host.join(".cargo-lock"), 0);
        write(&host.join("deps/libbar-0123456789abcdef.rlib"), 10);
        age(&host, 200);
        let ios = triple(&target, "aarch64-apple-ios", 4 * 24);
        let _darwin = triple(&target, "x86_64-apple-darwin", 2 * 24);
        let wasm = triple(&target, "wasm32-unknown-unknown", 5 * 24);
        let android = triple(&target, "aarch64-linux-android", 6 * 24);
        // An old dir with no profile in it is no build output of ours.
        write(&target.join("aarch64-apple-ios-sim/notes.txt"), 5);
        age(&target.join("aarch64-apple-ios-sim"), 10 * 24);
        // A build holds android's lock; a process holds a wasm file.
        let held = File::open(android.join("debug/.cargo-lock")).unwrap();
        held.try_lock().unwrap();
        let open = vec![wasm.join("debug/deps/libfoo-0123456789abcdef.rlib")];
        let targets = [target.clone()];
        let report = run(&plan(&targets, &[], Some(&[]), u64::MAX), open);
        assert_eq!(names(&report), vec!["aarch64-apple-ios"]);
        assert_eq!(report.removed[0].bytes, 100 + 1);
        assert_eq!((report.kept_open, report.kept_locked), (1, 1));
        assert!(!ios.exists());
        for kept in ["debug", "debug-host", "x86_64-apple-darwin", "wasm32-unknown-unknown", "aarch64-linux-android", "aarch64-apple-ios-sim"] {
            assert!(target.join(kept).exists(), "{kept}");
        }
        assert!(!report.reached_goal);
        drop(held);
    }

    #[test]
    fn a_triple_ages_by_its_fingerprints() {
        let tmp = temp_dir("fingerprint");
        let target = tmp.0.join("t");
        let ios = triple(&target, "aarch64-apple-ios", 5 * 24);
        // A fresh fingerprint = built today, however old the rest.
        write(&ios.join("debug/.fingerprint/foo-fedcba9876543210/lib-foo"), 1);
        let targets = [target.clone()];
        assert!(run(&plan(&targets, &[], Some(&[]), u64::MAX), Vec::new()).removed.is_empty());
        assert!(ios.exists());
    }

    #[test]
    fn ended_sessions_temp_dirs_go_unless_live_young_or_open() {
        let tmp = temp_dir("sessions");
        let root = tmp.0.join("tmp");
        for (name, hours) in [
            ("d239f874-dd", 48),        // a live run's
            ("abcdef01", 48),           // ended: goes
            ("exp-abcdef02-stack", 30), // ended: goes
            ("abcdef03-x", 2),          // touched today
            ("ABCDEF04", 48),           // not a session's name
            ("abcdef0", 48),            // too short
            ("abcdef06", 48),           // held open
            ("exp-coding-gc-1", 48),    // not hex
        ] {
            write(&root.join(name).join("log.txt"), 10);
            age(&root.join(name), hours);
        }
        write(&root.join("abcdef05.txt"), 10);
        age(&root.join("abcdef05.txt"), 48);
        // Touched deep inside: not untouched.
        write(&root.join("abcdef07/a/b/c.txt"), 10);
        age(&root.join("abcdef07"), 48);
        write(&root.join("abcdef07/a/b/new.txt"), 1);
        let live = vec!["d239f874-aaaa-4bbb-8ccc-000000000000".to_string()];
        let roots = [root.clone(), root.clone()];
        let open = vec![root.join("abcdef06/log.txt")];
        let report = run(&plan(&[], &roots, Some(&live), u64::MAX), open);
        assert_eq!(names(&report), vec!["abcdef01", "exp-abcdef02-stack"]);
        assert_eq!(report.kept_open, 1);
        for kept in ["d239f874-dd", "abcdef03-x", "ABCDEF04", "abcdef0", "abcdef05.txt", "abcdef06", "abcdef07", "exp-coding-gc-1"] {
            assert!(root.join(kept).exists(), "{kept}");
        }
        // A live run without an id: the step is skipped.
        write(&root.join("abcdef08/log.txt"), 10);
        age(&root.join("abcdef08"), 48);
        let report = run(&plan(&[], &roots, None, u64::MAX), Vec::new());
        assert!(report.removed.is_empty() && report.session_dirs_skipped);
        assert!(root.join("abcdef08").exists());
    }

    #[test]
    fn derived_data_goes_by_its_top_level_mtimes() {
        let tmp = temp_dir("derived");
        let root = tmp.0.join("DerivedData");
        for (name, hours) in [("App-abc", 4 * 24), ("Live-def", 4 * 24), ("ModuleCache.noindex", 24)] {
            write(&root.join(name).join("Build/Intermediates.noindex/x.o"), 10);
            age(&root.join(name), hours);
        }
        // A fresh log at the top of Live: in use.
        write(&root.join("Live-def/Logs"), 1);
        let mut plan = plan(&[], &[], Some(&[]), u64::MAX);
        plan.derived_data = Some(&root);
        let report = run(&plan, Vec::new());
        assert_eq!(names(&report), vec!["App-abc"]);
        assert!(root.join("Live-def").exists() && root.join("ModuleCache.noindex").exists());
    }

    #[test]
    fn a_pass_stops_once_the_goal_is_free() {
        let tmp = temp_dir("stop");
        let target = tmp.0.join("t");
        triple(&target, "aarch64-apple-ios", 9 * 24);
        triple(&target, "x86_64-apple-darwin", 8 * 24);
        let root = tmp.0.join("tmp");
        write(&root.join("abcdef01/log.txt"), 10);
        age(&root.join("abcdef01"), 48);
        let targets = [target.clone()];
        let roots = [root.clone()];
        // Already enough: nothing touched.
        let report = run(&plan(&targets, &roots, Some(&[]), 0), Vec::new());
        assert!(report.removed.is_empty() && report.reached_goal);
        // Dry: the oldest triple is enough, nothing deleted.
        let mut dry = plan(&targets, &roots, Some(&[]), 101);
        dry.dry_run = true;
        let report = run(&dry, Vec::new());
        assert_eq!(names(&report), vec!["aarch64-apple-ios"]);
        assert!(target.join("aarch64-apple-ios").exists());
        // The oldest triple is enough: the rest stays.
        let report = run(&plan(&targets, &roots, Some(&[]), 101), Vec::new());
        assert_eq!(report.kept_locked, 0);
        assert_eq!(names(&report), vec!["aarch64-apple-ios"]);
        assert!(report.reached_goal);
        assert!(target.join("x86_64-apple-darwin").exists() && root.join("abcdef01").exists());
        // Not enough after the (last) triple: on to the session dirs.
        let report = run(&plan(&targets, &roots, Some(&[]), 111), Vec::new());
        assert_eq!(names(&report), vec!["x86_64-apple-darwin", "abcdef01"]);
        assert!(report.reached_goal);
        assert!(report.summary().contains("1 triples"), "{}", report.summary());
        assert!(report.summary().contains("1 session dirs"), "{}", report.summary());
    }

    /// #EXP-2846: a lock held for a moment used to send the pass on to the
    /// next oldest triple.
    #[test]
    fn a_lock_held_for_a_moment_never_costs_a_younger_triple() {
        let tmp = temp_dir("moment");
        let target = tmp.0.join("t");
        let ios = triple(&target, "aarch64-apple-ios", 9 * 24);
        let darwin = triple(&target, "x86_64-apple-darwin", 8 * 24);
        let targets = [target.clone()];
        let held = HeldLock::try_take(File::open(ios.join("debug/.cargo-lock")).unwrap()).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(held);
        });
        let mut plan = plan(&targets, &[], Some(&[]), 101);
        plan.lock_wait = Duration::from_secs(60);
        let report = run(&plan, Vec::new());
        release.join().unwrap();
        assert_eq!(names(&report), vec!["aarch64-apple-ios"]);
        assert_eq!(report.kept_locked, 0);
        assert!(report.reached_goal && darwin.exists());
    }

    #[test]
    fn the_oldest_triple_of_all_targets_goes_first() {
        let tmp = temp_dir("targets");
        let targets = [tmp.0.join("a"), tmp.0.join("b")];
        let younger = triple(&targets[0], "aarch64-apple-ios", 5 * 24);
        let oldest = triple(&targets[1], "x86_64-apple-darwin", 9 * 24);
        let report = run(&plan(&targets, &[], Some(&[]), 101), Vec::new());
        assert_eq!(names(&report), vec!["x86_64-apple-darwin"]);
        assert!(younger.exists() && !oldest.exists());
    }

    #[test]
    fn an_unreadable_open_file_list_deletes_nothing() {
        let tmp = temp_dir("probe");
        let target = tmp.0.join("t");
        let ios = triple(&target, "aarch64-apple-ios", 9 * 24);
        let targets = [target.clone()];
        let report =
            run_steps(&plan(&targets, &[], Some(&[]), u64::MAX), &mut |freed| Some(freed), &mut || None, &mut |_| false);
        assert!(report.probe_failed && report.removed.is_empty());
        assert!(ios.exists());
    }

    /// A trimmed `xcrun simctl list --json` (Xcode 26), as recorded.
    const SIMCTL_LIST: &str = r#"{
      "devicetypes" : [
        { "productFamily" : "iPhone", "identifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro-Max", "name" : "iPhone 17 Pro Max" },
        { "productFamily" : "iPad", "identifier" : "com.apple.CoreSimulator.SimDeviceType.iPad-Pro-13-inch-M4-8GB", "name" : "iPad Pro 13-inch (M4)" }
      ],
      "runtimes" : [],
      "devices" : {
        "com.apple.CoreSimulator.SimRuntime.iOS-26-0" : [
          { "lastBootedAt" : "2026-12-05T09:12:44Z", "dataPath" : "/Users/x/Library/Developer/CoreSimulator/Devices/11111111-0000-4000-8000-000000000001/data", "dataPathSize" : 9000000000, "logPath" : "/Users/x/Library/Logs/CoreSimulator/11111111-0000-4000-8000-000000000001", "udid" : "11111111-0000-4000-8000-000000000001", "isAvailable" : true, "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro-Max", "state" : "Shutdown", "name" : "iPhone 17 Pro Max" },
          { "lastBootedAt" : "2026-11-20T10:00:00Z", "udid" : "11111111-0000-4000-8000-000000000002", "isAvailable" : true, "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro-Max", "state" : "Shutdown", "name" : "iPhone 17 Pro Max" },
          { "lastBootedAt" : "2026-11-20T10:00:00Z", "udid" : "11111111-0000-4000-8000-000000000003", "isAvailable" : true, "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro-Max", "state" : "Shutdown", "name" : "exp-9894c609-iPhone" },
          { "lastBootedAt" : "2026-11-20T10:00:00Z", "udid" : "11111111-0000-4000-8000-000000000004", "isAvailable" : true, "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro-Max", "state" : "Booted", "name" : "exp-d239f874-iPhone" },
          { "lastBootedAt" : "2026-11-20T10:00:00Z", "udid" : "11111111-0000-4000-8000-000000000005", "isAvailable" : true, "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro-Max", "state" : "Shutdown", "name" : "exp-store iPhone 6.9" },
          { "udid" : "11111111-0000-4000-8000-000000000006", "isAvailable" : true, "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro-Max", "state" : "Shutdown", "name" : "exp-6a1224a0-iPhone" },
          { "udid" : "11111111-0000-4000-8000-000000000007", "isAvailable" : true, "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro-Max", "state" : "Shutdown", "name" : "exp-4d96941c-iPhone" },
          { "lastBootedAt" : "2026-12-06T08:00:00Z", "udid" : "11111111-0000-4000-8000-000000000008", "isAvailable" : true, "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro-Max", "state" : "Shutdown", "name" : "exp-aaaa0001-iPhone" },
          { "lastBootedAt" : "2026-11-01T10:00:00Z", "udid" : "11111111-0000-4000-8000-000000000009", "isAvailable" : true, "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPad-Pro-13-inch-M4-8GB", "state" : "Shutdown", "name" : "iPad Pro 13-inch (M4)" },
          { "udid" : "not-a-udid", "state" : "Shutdown", "name" : "broken" }
        ],
        "com.apple.CoreSimulator.SimRuntime.iOS-18-6" : [
          { "lastBootedAt" : "2026-10-01T10:00:00.123Z", "udid" : "22222222-0000-4000-8000-000000000001", "isAvailable" : true, "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro-Max", "state" : "Shutdown", "name" : "iPhone 17 Pro Max" },
          { "lastBootedAt" : "2026-10-01T10:00:00Z", "udid" : "22222222-0000-4000-8000-000000000002", "isAvailable" : true, "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-16", "state" : "Shutdown", "name" : "iPhone 16" },
          { "lastBootedAt" : "2026-10-01T10:00:00Z", "udid" : "22222222-0000-4000-8000-000000000003", "isAvailable" : true, "deviceTypeIdentifier" : "com.apple.CoreSimulator.SimDeviceType.iPhone-16", "state" : "Booting", "name" : "old phone" }
        ]
      }
    }"#;

    fn at(text: &str) -> SystemTime {
        SystemTime::from(chrono::DateTime::parse_from_rfc3339(text).unwrap())
    }

    #[test]
    fn simctls_device_list_parses() {
        let list = parse_simctl_list(SIMCTL_LIST).unwrap();
        assert_eq!(list.devices.len(), 12, "the broken UDID is skipped");
        let first = list.devices.iter().find(|device| device.udid.ends_with("000000000001") && device.udid.starts_with('1')).unwrap();
        assert_eq!(first.name, "iPhone 17 Pro Max");
        assert_eq!(first.state, "Shutdown");
        assert_eq!(first.runtime, "com.apple.CoreSimulator.SimRuntime.iOS-26-0");
        assert_eq!(first.last_booted_at, Some(at("2026-12-05T09:12:44Z")));
        let fractional = list.devices.iter().find(|device| device.udid.starts_with("22222222-0000-4000-8000-000000000001")).unwrap();
        assert_eq!(fractional.last_booted_at, Some(at("2026-10-01T10:00:00.123Z")));
        assert!(list.devices.iter().any(|device| device.last_booted_at.is_none()));
        assert_eq!(device_type_name(&list, "com.apple.CoreSimulator.SimDeviceType.iPad-Pro-13-inch-M4-8GB").as_deref(), Some("iPad Pro 13-inch (M4)"));
        // Not in `devicetypes` (`list devices --json`): from the identifier.
        assert_eq!(device_type_name(&list, "com.apple.CoreSimulator.SimDeviceType.iPhone-16").as_deref(), Some("iPhone 16"));
        assert_eq!(device_type_name(&list, ""), None);
        assert_eq!(parse_simctl_list("not json"), None);
        assert_eq!(parse_simctl_list("{}"), None);
    }

    /// Step s's decision at 2026-12-06 12:00 UTC: device dirs' mtimes = 3
    /// days ago for `…06`/`…07`, sizes = the UDID's last digit in GB.
    fn decide(live: Option<&[String]>, manifests: &[SimManifest]) -> Vec<(String, SimReason)> {
        let list = parse_simctl_list(SIMCTL_LIST).unwrap();
        let now = at("2026-12-06T12:00:00Z");
        let facts = SimFacts {
            now,
            live,
            manifests,
            devices_root: Path::new("/Devices"),
            last_used: &|device| device.last_booted_at.or(Some(now - DAY * 3)),
            size: &|device| u64::from(device.udid.as_bytes()[35] - b'0') * 1_000_000_000,
        };
        let out = simulators_to_delete(&list, &facts);
        for sim in &out {
            assert_eq!(sim.path, Path::new("/Devices").join(&sim.udid));
        }
        out.into_iter().map(|sim| (format!("{}:{}", &sim.udid[..1], &sim.udid[34..]), sim.reason)).collect()
    }

    #[test]
    fn simulators_go_when_unused_unless_protected_plain_or_booted() {
        // …1/…2: plain iPhone 17 Pro Max on iOS 26, …1 used yesterday kept,
        // …2 a second plain one unused: goes. …3 unused: goes. …4 booted,
        // …5 exp-store, …8 booted today: kept. …6/…7 no lastBootedAt, dir 3
        // days old: go. …9 the iPad's only plain device: kept. iOS 18: the
        // plain iPhone 17 Pro Max and iPhone 16 kept (one per runtime), the
        // Booting one kept.
        let gone = decide(Some(&[]), &[]);
        use SimReason::Unused;
        assert_eq!(
            gone,
            vec![("1:07".into(), Unused), ("1:06".into(), Unused), ("1:03".into(), Unused), ("1:02".into(), Unused)],
            "biggest first"
        );
    }

    #[test]
    fn an_ended_sessions_simulators_go_first_and_a_live_ones_stay() {
        let now = at("2026-12-06T12:00:00Z");
        let manifest = |session: &str, age: Duration, udid: &str| SimManifest {
            session: session.into(),
            modified: now - age,
            udids: vec![udid.to_lowercase()],
        };
        let manifests = [
            // Ended (no live run, 2 h): …8 goes, though booted today.
            manifest("aaaa0001-0000-4000-8000-000000000000", 2 * HOUR, "11111111-0000-4000-8000-000000000008"),
            // Live: …3 stays, though unused.
            manifest("9894c609-0000-4000-8000-000000000000", 30 * HOUR, "11111111-0000-4000-8000-000000000003"),
            // No live run but written 10 minutes ago: …6 stays.
            manifest("6a1224a0-0000-4000-8000-000000000000", Duration::from_secs(600), "11111111-0000-4000-8000-000000000006"),
            // Ended, but it lists the store simulator and a booted one: kept.
            manifest("4d96941c-0000-4000-8000-000000000000", 5 * HOUR, "11111111-0000-4000-8000-000000000005"),
            manifest("d239f874-0000-4000-8000-000000000000", 5 * HOUR, "11111111-0000-4000-8000-000000000004"),
        ];
        let live = vec!["9894c609-0000-4000-8000-000000000000".to_string()];
        use SimReason::{EndedSession, Unused};
        assert_eq!(
            decide(Some(&live), &manifests),
            vec![("1:08".into(), EndedSession), ("1:07".into(), Unused), ("1:02".into(), Unused)]
        );
        // A live run without an id: whatever a manifest lists stays.
        assert_eq!(decide(None, &manifests), vec![("1:07".into(), Unused), ("1:02".into(), Unused)]);
    }

    #[test]
    fn simulators_are_deleted_by_simctl_until_enough() {
        let tmp = temp_dir("sims");
        let sim = |n: u8, bytes: u64| {
            let udid = format!("33333333-0000-4000-8000-00000000000{n}");
            write(&tmp.0.join(&udid).join("data/x"), 1);
            SimCandidate {
                udid,
                name: format!("exp-{n}"),
                path: tmp.0.join(format!("33333333-0000-4000-8000-00000000000{n}")),
                reason: SimReason::Unused,
                last_used: None,
                bytes,
            }
        };
        let sims = [sim(1, 50), sim(2, 40), sim(3, 30)];
        let open = vec![sims[1].path.join("data/x")];
        let mut plan = plan(&[], &[], Some(&[]), 75);
        plan.simulators = Some(&sims);
        let mut calls: Vec<String> = Vec::new();
        let report = run_steps(&plan, &mut |freed| Some(freed), &mut || Some(open.clone()), &mut |arg| {
            calls.push(arg.to_string());
            true
        });
        // Unavailable first; …2 is held open; …1 + …3 reach 75.
        assert_eq!(calls, vec!["unavailable", "33333333-0000-4000-8000-000000000001", "33333333-0000-4000-8000-000000000003"]);
        assert_eq!(report.freed(), 80);
        assert_eq!(report.kept_open, 1);
        assert!(report.reached_goal);
        assert!(report.summary().contains("2 simulators"), "{}", report.summary());
        // Dry: nothing runs, the estimate counts.
        plan.dry_run = true;
        let mut called = false;
        let report = run_steps(&plan, &mut |freed| Some(freed), &mut || Some(Vec::new()), &mut |_| {
            called = true;
            true
        });
        assert!(!called);
        assert_eq!(report.removed.len(), 2);
        // A failed delete frees nothing.
        plan.dry_run = false;
        let report = run_steps(&plan, &mut |freed| Some(freed), &mut || Some(Vec::new()), &mut |arg| arg == "unavailable");
        assert!(report.removed.is_empty() && !report.reached_goal);
    }
}
