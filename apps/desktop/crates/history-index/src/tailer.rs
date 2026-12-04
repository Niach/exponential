//! The tailer both hosts run (`history-index.json` SOURCES, RETENTION):
//! find the raw files, project what is new, resolve sessions, keep the raw
//! files under the cap.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::mask::Masker;
use crate::project::Agent;
use crate::retention::{cap_bytes, plan_drops, RawFile};
use crate::stats::Stats;
use crate::store::HistoryIndex;
use crate::throttle::{decide, unit_patterns, Gate, Governor, Probes, Reason, SystemProbes};

/// Bytes one pass projects at most (a backfill continues on the next pass).
pub const PASS_BUDGET_BYTES: u64 = 64 * 1024 * 1024;
const IDLE: Duration = Duration::from_secs(60);
const BACKLOG: Duration = Duration::from_secs(2);
const SWITCH_POLL: Duration = Duration::from_secs(1);
const CAP_EVERY: Duration = Duration::from_secs(60 * 60);

/// `{data_dir}/history/index.sqlite`.
pub fn index_path(data_dir: &Path) -> PathBuf {
    data_dir.join("history").join("index.sqlite")
}

/// Every raw file the index reads, newest first.
pub fn discover(data_dir: &Path) -> Vec<(Agent, PathBuf)> {
    let mut out = Vec::new();
    let claude = eagent::claude_store::store_entry(&data_dir.join("agents").join("claude"), "projects");
    walk(&claude, 0, 3, &mut |path| {
        if is_jsonl(path) {
            out.push((Agent::Claude, path.to_path_buf()));
        }
    });
    if let Ok(profiles) = std::fs::read_dir(data_dir.join("agents").join("codex")) {
        for profile in profiles.flatten() {
            walk(&profile.path().join("sessions"), 0, 4, &mut |path| {
                let rollout = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("rollout-"));
                if rollout && is_jsonl(path) {
                    out.push((Agent::Codex, path.to_path_buf()));
                }
            });
        }
    }
    if let Ok(journals) = std::fs::read_dir(data_dir.join("journal")) {
        for entry in journals.flatten() {
            let path = entry.path();
            if is_jsonl(&path) {
                out.push((Agent::Journal, path));
            }
        }
    }
    let mut stamped: Vec<(i64, Agent, PathBuf)> =
        out.into_iter().map(|(agent, path)| (mtime_ms(&path).unwrap_or(0), agent, path)).collect();
    stamped.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
    stamped.into_iter().map(|(_, agent, path)| (agent, path)).collect()
}

fn walk(dir: &Path, depth: usize, max: usize, visit: &mut dyn FnMut(&Path)) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            // claude's auto-memory lives beside the transcripts.
            if depth < max && entry.file_name() != "memory" {
                walk(&path, depth + 1, max, visit);
            }
        } else if kind.is_file() {
            visit(&path);
        }
    }
}

fn is_jsonl(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "jsonl")
}

fn mtime_ms(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(modified.duration_since(UNIX_EPOCH).ok()?.as_millis() as i64)
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// `runs.json`: native (claude/codex) session id → Exponential session id.
pub fn native_sessions(data_dir: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(raw) = std::fs::read_to_string(data_dir.join("runs.json")) else { return map };
    let Ok(Value::Array(runs)) = serde_json::from_str::<Value>(&raw) else { return map };
    for run in runs {
        let session = run.get("sessionId").and_then(Value::as_str);
        let native = run.get("agentNativeSessionId").and_then(Value::as_str);
        if let (Some(session), Some(native)) = (session, native) {
            map.insert(native.to_string(), session.to_string());
        }
    }
    map
}

/// What one [`Tailer::pass`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pass {
    pub files: u64,
    pub bytes: u64,
    pub rows: u64,
    /// Bytes are left for the next pass (a backfill).
    pub pending: bool,
    pub errors: u64,
}

pub struct Tailer {
    pub data_dir: PathBuf,
    pub index: HistoryIndex,
    pub masker: Masker,
    pub budget: u64,
    /// Files fully projected up to a partial last line (a crashed writer
    /// never finishes it): they count as indexed for the cap.
    settled: HashSet<String>,
    /// Counters since the last [`crate::stats::flush`] (counts only).
    pub stats: Stats,
}

impl Tailer {
    pub fn open(data_dir: &Path) -> rusqlite::Result<Self> {
        Ok(Self::with_index(data_dir, HistoryIndex::open(&index_path(data_dir))?))
    }

    pub fn with_index(data_dir: &Path, index: HistoryIndex) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            index,
            masker: Masker::default(),
            budget: PASS_BUDGET_BYTES,
            settled: HashSet::new(),
            stats: Stats::default(),
        }
    }

    /// Project what is new in every raw file, newest file first, up to the
    /// pass budget; then resolve sessions.
    pub fn pass(&mut self) -> Pass {
        let mut pass = Pass::default();
        for (agent, path) in discover(&self.data_dir) {
            if pass.bytes >= self.budget {
                pass.pending = true;
                break;
            }
            match self.index.ingest_file(&self.masker, agent, &path, self.budget - pass.bytes) {
                Ok(ingest) => {
                    if ingest.lines > 0 {
                        pass.files += 1;
                    }
                    pass.bytes += ingest.bytes;
                    pass.rows += ingest.rows;
                    let key = path.to_string_lossy().to_string();
                    if ingest.done {
                        self.settled.insert(key.clone());
                    } else {
                        pass.pending = true;
                    }
                    if agent == Agent::Journal {
                        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                            let _ = self.index.set_session(&key, stem);
                        }
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    pass.errors += 1;
                    self.stats.error(format!("ingest.{:?}", err.kind()));
                    log::warn!("history index: {}: {err}", path.display());
                }
            }
        }
        let map = native_sessions(&self.data_dir);
        if let Err(err) = self.index.resolve_sessions(&|native| map.get(native).cloned()) {
            self.stats.error("resolve");
            log::warn!("history index: resolving sessions: {err}");
        }
        self.stats.rows += pass.rows;
        self.stats.bytes += pass.bytes;
        self.stats.add_masked(self.masker.take_counts());
        pass
    }

    /// Keep the raw files under the cap: the oldest go first; the index
    /// rows stay. Also marks sources whose raw file vanished otherwise.
    /// Returns the paths deleted.
    pub fn enforce_cap(&mut self, now: i64) -> Vec<String> {
        self.enforce_cap_bytes(cap_bytes(&crate::retention::settings_root(&self.data_dir)), now)
    }

    /// [`Self::enforce_cap`] with the cap given.
    pub fn enforce_cap_bytes(&mut self, cap: u64, now: i64) -> Vec<String> {
        let offsets = self.index.offsets().unwrap_or_default();
        let mut files = Vec::new();
        let mut present = HashSet::new();
        for (_, path) in discover(&self.data_dir) {
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let key = path.to_string_lossy().to_string();
            let projected = offsets.get(&key).map(|(offset, _)| *offset).unwrap_or(0);
            files.push(RawFile {
                path: key.clone(),
                bytes: meta.len(),
                mtime: mtime_ms(&path).unwrap_or(now),
                indexed: projected >= meta.len() || (projected > 0 && self.settled.contains(&key)),
            });
            present.insert(key);
        }
        for (path, (_, dropped)) in &offsets {
            if dropped.is_none() && !present.contains(path) {
                let _ = self.index.mark_dropped(path, now);
            }
        }
        let mut deleted = Vec::new();
        for path in plan_drops(&files, cap, now) {
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    let _ = self.index.mark_dropped(&path, now);
                    deleted.push(path);
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    let _ = self.index.mark_dropped(&path, now);
                }
                Err(err) => {
                    self.stats.error(format!("cap.{:?}", err.kind()));
                    log::warn!("history index: dropping raw {path}: {err}");
                }
            }
        }
        if !deleted.is_empty() {
            log::info!("history index: dropped {} raw file(s) over the {cap}-byte cap; their index rows stay", deleted.len());
        }
        deleted
    }
}

/// What one [`Runner::tick`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    /// No pass (nor cap, nor pin): check again after `throttle::RECHECK_MS`.
    Paused(Reason),
    Ran(Pass),
}

/// The loop body both hosts run, with the probes injected: the resource
/// cap, one pass, the hourly cap + pin, and the counters.
pub struct Runner {
    pub tailer: Tailer,
    pub governor: Governor,
    last_cap: Option<std::time::Instant>,
    /// The CPU µs below one ms not yet counted.
    cpu_carry_us: u64,
}

impl Runner {
    pub fn new(tailer: Tailer) -> Self {
        Self { tailer, governor: Governor::default(), last_cap: None, cpu_carry_us: 0 }
    }

    pub fn tick(&mut self, probes: &dyn Probes, now: i64) -> Tick {
        let data_dir = self.tailer.data_dir.clone();
        let patterns = unit_patterns(&crate::retention::settings_root(&data_dir));
        let gate = decide(probes.mem_available(), &probes.units(), &patterns);
        let (gate, changed) = self.governor.step(now, gate, &mut self.tailer.stats.pauses);
        if changed {
            match gate {
                Gate::Pause(reason) => log::info!("history index: paused ({})", reason.as_str()),
                Gate::Run => log::info!("history index: resumed"),
            }
        }
        if let Gate::Pause(reason) = gate {
            return Tick::Paused(reason);
        }
        let (wall, cpu) = (std::time::Instant::now(), crate::throttle::thread_cpu_us());
        let pass = self.tailer.pass();
        if !pass.pending && self.last_cap.is_none_or(|at| at.elapsed() >= CAP_EVERY) {
            crate::pin::pin_profiles(&data_dir);
            self.tailer.enforce_cap(now);
            self.last_cap = Some(std::time::Instant::now());
        }
        let cpu_us = crate::throttle::thread_cpu_us().saturating_sub(cpu) + self.cpu_carry_us;
        self.cpu_carry_us = cpu_us % 1000;
        self.tailer.stats.pass(wall.elapsed().as_millis() as u64, cpu_us / 1000);
        self.tailer
            .stats
            .sample_size(crate::stats::utc_date(now), crate::stats::index_bytes(&index_path(&data_dir)));
        Tick::Ran(pass)
    }

    /// Merge the counters into `history/stats.json`.
    pub fn flush(&mut self, now: i64) {
        if let Err(err) = crate::stats::flush(&self.tailer.data_dir, &mut self.tailer.stats, now) {
            log::warn!("history index: writing stats: {err}");
        }
    }
}

/// Run the tailer on a background thread (lowest CPU and IO priority on
/// Linux) IF the feature is on (`settings.json` `historyIndex: true`); off,
/// the default, starts nothing: no thread, no index file, no profile edits,
/// no raw-file deletion (`Ok(None)`), and undoes what an earlier "on" left
/// ([`crate::pin::disable`]). The thread re-reads the switch every second;
/// once it is off it closes the index, undoes the pins, deletes the index
/// (and the counters with it) and stops. Before every pass it checks the
/// resource cap ([`crate::throttle`]): short of memory or a game running,
/// it skips the pass and checks again a minute later. Both hosts call this
/// at start; two on one data dir share the work through the index's
/// transactions.
pub fn spawn(data_dir: PathBuf) -> std::io::Result<Option<std::thread::JoinHandle<()>>> {
    spawn_with(data_dir, Box::new(SystemProbes::current()))
}

/// [`spawn`] with the resource-cap probes given (tests).
pub fn spawn_with(
    data_dir: PathBuf,
    probes: Box<dyn Probes + Send>,
) -> std::io::Result<Option<std::thread::JoinHandle<()>>> {
    if !crate::retention::enabled_in(&data_dir) {
        // Turned off while no host ran: undo what is left (pins, index).
        if let Err(err) = crate::pin::disable(&data_dir) {
            log::warn!("history index: cleaning up after the switch went off: {err}");
        }
        return Ok(None);
    }
    // #EXP-2341: the `history` op reads this index (`history::shared_index`).
    crate::history::note_index(index_path(&data_dir));
    std::thread::Builder::new().name("history-index".into()).spawn(move || {
        let (nice, io) = crate::throttle::lower_current_thread();
        if cfg!(target_os = "linux") && !(nice && io) {
            log::warn!("history index: lowering priority: nice {nice}, idle io {io}");
        }
        let mut runner = match Tailer::open(&data_dir) {
            Ok(tailer) => Runner::new(tailer),
            Err(err) => {
                log::warn!("history index: cannot open {}: {err}", index_path(&data_dir).display());
                let mut stats = Stats::default();
                stats.error("open");
                let _ = crate::stats::flush(&data_dir, &mut stats, now_ms());
                return;
            }
        };
        loop {
            if !crate::retention::enabled_in(&data_dir) {
                // Close the index first, then undo the pins and delete it.
                drop(runner);
                if let Err(err) = crate::pin::disable(&data_dir) {
                    log::warn!("history index: turning off: {err}");
                }
                return;
            }
            let wait = match runner.tick(probes.as_ref(), now_ms()) {
                Tick::Paused(_) => Duration::from_millis(crate::throttle::RECHECK_MS),
                Tick::Ran(pass) if pass.pending => BACKLOG,
                Tick::Ran(_) => IDLE,
            };
            runner.flush(now_ms());
            // Wait in one-second steps so switching off is seen at once.
            let until = std::time::Instant::now() + wait;
            while std::time::Instant::now() < until && crate::retention::enabled_in(&data_dir) {
                std::thread::sleep(SWITCH_POLL.min(until.saturating_duration_since(std::time::Instant::now())));
            }
        }
    }).map(Some)
}
