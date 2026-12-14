//! #EXP-2341, the one-week trial's counters (`sessions-history.json`
//! `stats`): `{data_dir}/history/op-stats.json`, owner-only, written by the
//! device gateway after every `history` call while this host keeps the
//! index. COUNTS ONLY: no query, ref, session id, SQL or text is ever
//! written. The file sits beside the index, so switching `historyIndex`
//! off deletes it with the rest of `history/`.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use history_index::history::{self, Mode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The file, beside the index.
pub const FILE: &str = "op-stats.json";
/// Latency buckets: upper edges in ms; one more, open bucket after them.
pub const BUCKETS_MS: [u64; 14] = [1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 30000];
const VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Calls {
    pub search: u64,
    pub read: u64,
    pub query: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefix {
    pub calls: u64,
    pub hits: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Latency {
    pub buckets_ms: Vec<u64>,
    pub counts: Vec<u64>,
    pub p50: Option<u64>,
    pub p95: Option<u64>,
}

impl Default for Latency {
    fn default() -> Self {
        Latency { buckets_ms: BUCKETS_MS.to_vec(), counts: vec![0; BUCKETS_MS.len() + 1], p50: None, p95: None }
    }
}

impl Latency {
    fn add(&mut self, ms: u64) {
        if self.buckets_ms != BUCKETS_MS || self.counts.len() != BUCKETS_MS.len() + 1 {
            *self = Latency::default();
        }
        let bucket = BUCKETS_MS.iter().position(|edge| ms <= *edge).unwrap_or(BUCKETS_MS.len());
        self.counts[bucket] += 1;
        self.p50 = self.rank(0.50);
        self.p95 = self.rank(0.95);
    }

    /// The upper edge of the bucket holding rank `ceil(q * n)` (the open
    /// bucket reads its lower edge).
    fn rank(&self, q: f64) -> Option<u64> {
        let n: u64 = self.counts.iter().sum();
        if n == 0 {
            return None;
        }
        let want = ((q * n as f64).ceil() as u64).max(1);
        let mut seen = 0;
        for (i, count) in self.counts.iter().enumerate() {
            seen += count;
            if seen >= want {
                return Some(BUCKETS_MS[i.min(BUCKETS_MS.len() - 1)]);
            }
        }
        BUCKETS_MS.last().copied()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OpStats {
    pub version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    pub calls: Calls,
    pub hits: u64,
    pub hits_used: u64,
    pub empty: u64,
    pub prefix: Prefix,
    pub errors: BTreeMap<String, u64>,
    /// #EXP-2343: calls another of the owner's devices answered in part.
    pub cross_device: u64,
    pub latency_ms: Latency,
}

impl Default for OpStats {
    fn default() -> Self {
        OpStats {
            version: VERSION,
            since: None,
            updated_at: None,
            calls: Calls::default(),
            hits: 0,
            hits_used: 0,
            empty: 0,
            prefix: Prefix::default(),
            errors: BTreeMap::new(),
            cross_device: 0,
            latency_ms: Latency::default(),
        }
    }
}

/// Why a call failed, as counted (`stats` `errors`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Invalid,
    NoRow,
    NoIndex,
    Query,
    Index,
    Reach,
    Server,
    Unreached,
}

impl ErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::Invalid => "invalid",
            ErrorKind::NoRow => "noRow",
            ErrorKind::NoIndex => "noIndex",
            ErrorKind::Query => "query",
            ErrorKind::Index => "index",
            ErrorKind::Reach => "reach",
            ErrorKind::Server => "server",
            ErrorKind::Unreached => "unreached",
        }
    }

    /// A device-side error text's kind; `otherwise` when none matches
    /// (`Invalid` before sending, `Index` while answering).
    pub fn of(text: &str, otherwise: ErrorKind) -> ErrorKind {
        if text.starts_with("history: the device ") || text.starts_with("history: only the owner's own devices") {
            ErrorKind::Unreached
        } else if text.starts_with("history: no row") {
            ErrorKind::NoRow
        } else if text.starts_with("history query") && !text.starts_with("history query: pass") {
            ErrorKind::Query
        } else if text.ends_with("is not in your reach.") {
            ErrorKind::Reach
        } else if text == history::NO_INDEX || text.contains("keeps no history index") {
            ErrorKind::NoIndex
        } else if text.contains("the index could not be") {
            ErrorKind::Index
        } else {
            otherwise
        }
    }
}

/// What one call came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// The refs of the hits it returned, and how many came from the prefix pass.
    Search { refs: Vec<String>, prefix_hits: u64 },
    Read { row: String },
    Query { rows: u64 },
    Error(ErrorKind),
}

/// One finished (or refused) call. `mode` = None when its arguments did not
/// parse; `ms` = None when it was refused before anything was sent;
/// `cross_device` = another of the owner's devices answered part of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub mode: Option<Mode>,
    pub ms: Option<u64>,
    pub outcome: Outcome,
    pub cross_device: bool,
}

impl OpStats {
    /// Counts `call`; `seen` = the refs earlier searches of the SAME session
    /// returned (in memory only).
    pub fn record(&mut self, call: &Call, seen: &mut HashSet<String>) {
        match call.mode {
            Some(Mode::Search) => self.calls.search += 1,
            Some(Mode::Read) => self.calls.read += 1,
            Some(Mode::Query) => self.calls.query += 1,
            None => {}
        }
        if let Some(ms) = call.ms {
            self.latency_ms.add(ms);
        }
        if call.cross_device {
            self.cross_device += 1;
        }
        match &call.outcome {
            Outcome::Search { refs, prefix_hits } => {
                self.hits += refs.len() as u64;
                if refs.is_empty() {
                    self.empty += 1;
                }
                if *prefix_hits > 0 {
                    self.prefix.calls += 1;
                    self.prefix.hits += prefix_hits;
                }
                seen.extend(refs.iter().cloned());
            }
            Outcome::Read { row } => {
                if seen.contains(row) {
                    self.hits_used += 1;
                }
            }
            Outcome::Query { rows } => {
                if *rows == 0 {
                    self.empty += 1;
                }
            }
            Outcome::Error(kind) => *self.errors.entry(kind.as_str().to_string()).or_default() += 1,
        }
    }
}

/// A ref as `seen` keeps it: `device/ref` for another device's (#EXP-2343),
/// so only a read on that same device uses it.
pub fn seen_ref(device: Option<&str>, reference: &str) -> String {
    match device {
        Some(device) => format!("{device}/{reference}"),
        None => reference.to_string(),
    }
}

/// The outcome of an answer the gateway handed the agent, and whether
/// another device answered part of it (a hit or the answer carries `device`).
pub fn outcome_of(mode: Mode, args_sent: &Value, answer: &Value) -> (Outcome, bool) {
    let device = |value: &Value| value.get("device").and_then(Value::as_str).map(str::to_string);
    match mode {
        Mode::Search => {
            let hits = answer.get("hits").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
            let outcome = Outcome::Search {
                refs: hits
                    .iter()
                    .filter_map(|hit| hit.get("ref").and_then(Value::as_str).map(|r| seen_ref(device(hit).as_deref(), r)))
                    .collect(),
                prefix_hits: hits.iter().filter(|hit| hit.get("match").and_then(Value::as_str) == Some("prefix")).count() as u64,
            };
            (outcome, hits.iter().any(|hit| device(hit).is_some()))
        }
        Mode::Read => {
            let reference = args_sent.get("ref").and_then(Value::as_str).unwrap_or_default();
            (Outcome::Read { row: seen_ref(device(answer).as_deref(), reference) }, device(answer).is_some())
        }
        Mode::Query => (
            Outcome::Query { rows: answer.get("rows").and_then(Value::as_array).map_or(0, |rows| rows.len() as u64) },
            device(answer).is_some(),
        ),
    }
}

/// The counters file of this host, while it keeps the index.
pub fn path() -> Option<PathBuf> {
    history::shared_index().and_then(|index| index.parent().map(|dir| dir.join(FILE)))
}

static WRITE: Mutex<()> = Mutex::new(());

/// Adds `call` to the file at `path` (read, count, written whole, 0600).
pub fn record_at(path: &Path, call: &Call, seen: &mut HashSet<String>, now: &str) -> std::io::Result<()> {
    let _guard = WRITE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut stats: OpStats = std::fs::read(path).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
    stats.version = VERSION;
    stats.record(call, seen);
    stats.since.get_or_insert_with(|| now.to_string());
    stats.updated_at = Some(now.to_string());
    let tmp = path.with_extension("json.tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    {
        use std::io::Write;
        let mut file = options.open(&tmp)?;
        file.write_all(serde_json::to_string_pretty(&stats).unwrap_or_default().as_bytes())?;
        file.write_all(b"\n")?;
    }
    std::fs::rename(&tmp, path)
}

/// Adds `call` to this host's counters; nothing when it keeps no index.
/// Best effort: a failed write never fails the call.
pub fn record(call: &Call, seen: &mut HashSet<String>) {
    let Some(path) = path() else { return };
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    if let Err(err) = record_at(&path, call, seen, &now) {
        log::warn!("history: the op counters could not be written ({err})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/sessions-history.json")).unwrap()
    }

    fn kind(name: &str) -> ErrorKind {
        [
            ErrorKind::Invalid,
            ErrorKind::NoRow,
            ErrorKind::NoIndex,
            ErrorKind::Query,
            ErrorKind::Index,
            ErrorKind::Reach,
            ErrorKind::Server,
            ErrorKind::Unreached,
        ]
            .into_iter()
            .find(|k| k.as_str() == name)
            .unwrap_or_else(|| panic!("unknown error kind {name}"))
    }

    fn call_of(event: &Value) -> Call {
        let mode = event.get("mode").and_then(Value::as_str).map(|mode| match mode {
            "search" => Mode::Search,
            "read" => Mode::Read,
            _ => Mode::Query,
        });
        let outcome = if let Some(error) = event.get("error").and_then(Value::as_str) {
            Outcome::Error(kind(error))
        } else {
            match mode.unwrap() {
                Mode::Search => Outcome::Search {
                    refs: event["hits"].as_array().unwrap().iter().map(|r| r.as_str().unwrap().to_string()).collect(),
                    prefix_hits: event.get("prefixHits").and_then(Value::as_u64).unwrap_or(0),
                },
                Mode::Read => Outcome::Read {
                    row: seen_ref(event.get("device").and_then(Value::as_str), event["ref"].as_str().unwrap()),
                },
                Mode::Query => Outcome::Query { rows: event["rows"].as_u64().unwrap() },
            }
        };
        let cross_device = event.get("crossDevice").and_then(Value::as_bool).unwrap_or(false);
        Call { mode, ms: event.get("ms").and_then(Value::as_u64), outcome, cross_device }
    }

    /// `sessions-history.json` `stats.cases`: the events in order → the file.
    #[test]
    fn the_fixture_counts() {
        let fx = fixture();
        assert_eq!(fx["stats"]["bucketsMs"], json!(BUCKETS_MS));
        assert_eq!(fx["stats"]["path"], json!(format!("history/{FILE}")));
        for case in fx["stats"]["cases"].as_array().unwrap() {
            let mut stats = OpStats::default();
            let mut seen: HashMap<String, HashSet<String>> = HashMap::new();
            for event in case["events"].as_array().unwrap() {
                let session = event["session"].as_str().unwrap().to_string();
                stats.record(&call_of(event), seen.entry(session).or_default());
            }
            assert_eq!(serde_json::to_value(&stats).unwrap(), case["out"], "{}", case["name"]);
        }
    }

    /// Written whole, owner-only, counts only.
    #[test]
    fn the_file_is_owner_only_and_counts_only() {
        let dir = std::env::temp_dir().join(format!("exp-op-stats-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let mut seen = HashSet::new();
        let search = Call { mode: Some(Mode::Search), ms: Some(7), outcome: Outcome::Search { refs: vec!["t42".into()], prefix_hits: 0 }, cross_device: false };
        record_at(&path, &search, &mut seen, "2026-12-03T10:00:00.000Z").unwrap();
        let read = Call { mode: Some(Mode::Read), ms: Some(2), outcome: Outcome::Read { row: "t42".into() }, cross_device: false };
        record_at(&path, &read, &mut seen, "2026-12-03T11:00:00.000Z").unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        let stats: OpStats = serde_json::from_str(&raw).unwrap();
        assert_eq!((stats.calls.search, stats.calls.read, stats.hits, stats.hits_used), (1, 1, 1, 1));
        assert_eq!(stats.since.as_deref(), Some("2026-12-03T10:00:00.000Z"));
        assert_eq!(stats.updated_at.as_deref(), Some("2026-12-03T11:00:00.000Z"));
        assert!(!raw.contains("t42"), "no ref is ever written");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(!path.with_extension("json.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn error_texts_map_to_kinds() {
        assert_eq!(ErrorKind::of("history: no row t9 on this device.", ErrorKind::Invalid), ErrorKind::NoRow);
        assert_eq!(ErrorKind::of("history query: only SELECT.", ErrorKind::Invalid), ErrorKind::Query);
        assert_eq!(ErrorKind::of(history::NO_INDEX, ErrorKind::Index), ErrorKind::NoIndex);
        assert_eq!(ErrorKind::of("history read: this device keeps no history index.", ErrorKind::Invalid), ErrorKind::NoIndex);
        assert_eq!(ErrorKind::of("history: the index could not be opened (x).", ErrorKind::Invalid), ErrorKind::Index);
        assert_eq!(ErrorKind::of("history search: kind is prose…", ErrorKind::Invalid), ErrorKind::Invalid);
        assert_eq!(ErrorKind::of("history query: pass sql (one SELECT…)", ErrorKind::Invalid), ErrorKind::Invalid);
        assert_eq!(ErrorKind::of("history read: t3 is not in your reach.", ErrorKind::Index), ErrorKind::Reach);
        let unreached = history_index::fanout::unreached_error("mac");
        assert_eq!(ErrorKind::of(&unreached, ErrorKind::Invalid), ErrorKind::Unreached);
        let refused = history_index::fanout::REFUSED_ERROR;
        assert_eq!(ErrorKind::of(refused, ErrorKind::Index), ErrorKind::Unreached);
    }
}
