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
//!    deleted whole while WE hold every cargo lock of its profiles;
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
//! ever goes; an unreadable open-file list deletes nothing. Steps b-d run
//! when the volume is under the floor (at most every [`LOW_INTERVAL`], goal
//! = the floor) and, before it gets there, under the floor plus
//! [`HEADROOM_GB`] (at most every [`HEADROOM_INTERVAL`], goal = floor plus
//! headroom). The cadence is shared by every process through
//! `<data_dir>/disk-keeper.json`; `disk-keeper.lock` keeps two passes
//! apart. Each deletion is logged with its bytes, each pass in one line.
//! `cargoSweep.enabled: false` turns it off, `dryRun` reports only.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::cargo_target_gc::{self, Config};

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

/// A DerivedData entry untouched for this long is stale.
pub const DERIVED_DATA_MIN_AGE: Duration = Duration::from_secs(3 * 24 * 60 * 60);

/// An ended session's temp dir untouched for this long goes.
pub const SESSION_DIR_MIN_AGE: Duration = DAY;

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
    DerivedData,
    SessionDir,
}

impl Step {
    fn label(self) -> &'static str {
        match self {
            Step::Triple => "unused triple",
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
        let (derived, derived_bytes) = self.freed_by(Step::DerivedData);
        let (sessions, session_bytes) = self.freed_by(Step::SessionDir);
        let mut line = format!(
            "disk keeper ({} pass, goal {} free): {} {} ({} triples {}, {} DerivedData {}, {} session dirs {}); free {} → {}",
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
    /// Xcode's DerivedData (step c); `None` = skip (Linux).
    pub derived_data: Option<&'a Path>,
    /// The temp roots (step d).
    pub temp_roots: &'a [PathBuf],
    /// The live runs' session ids; `None` = one has no id, skip step d.
    pub live_ids: Option<&'a [String]>,
    pub now: SystemTime,
    pub goal: u64,
    pub dry_run: bool,
}

/// One dir a step may delete, by age (oldest first).
struct Candidate {
    step: Step,
    path: PathBuf,
    age_mtime: SystemTime,
}

/// Steps b-d over `plan`. `free(freed)` = the volume's free bytes now
/// (`freed` = what this pass deleted so far, for a dry run's estimate);
/// `open_files()` = every file a process holds (asked once, at the first
/// candidate; `None` = unknown, nothing goes).
pub fn run_steps(
    plan: &Plan,
    free: &mut dyn FnMut(u64) -> Option<u64>,
    open_files: &mut dyn FnMut() -> Option<Vec<PathBuf>>,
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
    for step in [Step::Triple, Step::DerivedData, Step::SessionDir] {
        let candidates: Vec<Candidate> = match step {
            Step::Triple => plan.targets.iter().flat_map(|target| unused_triples(target, plan.now)).collect(),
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
            let Some(bytes) = take(&candidate, plan, open.as_deref().unwrap_or_default(), &mut report) else {
                continue;
            };
            log::info!(
                "disk keeper: {} {} {} ({}, {bytes} bytes)",
                if plan.dry_run { "would remove" } else { "removed" },
                candidate.step.label(),
                candidate.path.display(),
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
fn take(candidate: &Candidate, plan: &Plan, open: &[PathBuf], report: &mut KeeperReport) -> Option<u64> {
    let real = fs::canonicalize(&candidate.path).ok()?;
    if open.iter().any(|file| file.starts_with(&real)) {
        report.kept_open += 1;
        return None;
    }
    let _locks = match candidate.step {
        Step::Triple => match lock_triple(&candidate.path) {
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
/// a build holds one.
fn lock_triple(triple: &Path) -> Option<Vec<File>> {
    let mut held = Vec::new();
    for profile in profiles_of(triple) {
        held.extend(cargo_target_gc::try_lock_profile(&profile)?);
    }
    Some(held)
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
                older_than(last, now, TRIPLE_MIN_AGE).then_some(Candidate { step: Step::Triple, path, age_mtime: last })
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
                out.push(Candidate { step: Step::SessionDir, path, age_mtime: mtime });
            }
        }
    }
    by_age(out)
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
    lock.try_lock().ok()?;
    let mode = due(free_now()?, floor, if force { None } else { last_pass(data_dir) }, now)?;
    stamp(data_dir, now);
    let dry_run = dry_flag || config.dry_run;
    let live = live_ids(data_dir);
    let derived = derived_data_root();
    let roots = temp_roots();
    let plan = Plan {
        targets,
        derived_data: derived.as_deref(),
        temp_roots: &roots,
        live_ids: live.as_deref(),
        now,
        goal: goal(mode, floor),
        dry_run,
    };
    let mut report = run_steps(
        &plan,
        &mut |freed| free_now().map(|free| if dry_run { free.saturating_add(freed) } else { free }),
        &mut || cargo_target_gc::open_files_under(Path::new("/")),
    );
    report.mode = (!force).then_some(mode);
    log::info!("{}", report.summary());
    Some(report)
}

#[cfg(test)]
mod tests {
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
        Plan { targets, derived_data: None, temp_roots: roots, live_ids: live, now: SystemTime::now(), goal, dry_run: false }
    }

    /// A volume with 0 bytes free that gains what the pass deletes.
    fn run(plan: &Plan, open: Vec<PathBuf>) -> KeeperReport {
        run_steps(plan, &mut |freed| Some(freed), &mut || Some(open.clone()))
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

    #[test]
    fn an_unreadable_open_file_list_deletes_nothing() {
        let tmp = temp_dir("probe");
        let target = tmp.0.join("t");
        let ios = triple(&target, "aarch64-apple-ios", 9 * 24);
        let targets = [target.clone()];
        let report = run_steps(&plan(&targets, &[], Some(&[]), u64::MAX), &mut |freed| Some(freed), &mut || None);
        assert!(report.probe_failed && report.removed.is_empty());
        assert!(ios.exists());
    }
}
