//! THE OUTBOX RUNNER for port effects (decision 6: effects only via the
//! outbox). An action's `effect` calls never run inside it: when its
//! transaction commits, [`EffectOutbox::release`] queues them with an
//! idempotency key (the same commit and index = the same key, so a replayed
//! release queues nothing twice and a port that saw the key before answers
//! without repeating the effect). [`EffectOutbox::run_due`] runs what is due,
//! in order per (app, port), retrying `unavailable`/`transient` failures with
//! a deterministic exponential backoff (ports.json `backoff`); a permanent
//! failure, a refusal or the last attempt makes the entry `dead`, which the
//! UI shows ([`EffectOutbox::summary`]) with Retry ([`EffectOutbox::retry`])
//! and Dismiss. Times are inputs (unix ms), never read here.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::broker::args_hash;
use crate::contract::PORTS;
use crate::ports::port::{Port, PortContext, PortError, PortErrorCode};
use crate::providers::BlobStore;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EffectStatus {
    /// Waiting for its first run.
    Pending,
    /// Failed with a retryable error; runs again at `next_at_ms`.
    Retrying,
    Done,
    /// Given up (permanent failure, refused, or out of attempts).
    Dead,
}

/// One queued effect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectEntry {
    /// = the idempotency key.
    pub id: String,
    pub app: String,
    /// The committed transaction it belongs to (the transition log's entry).
    pub commit: String,
    /// Its place among the commit's effects.
    pub index: u32,
    /// The port's binding name in the package.
    pub port: String,
    pub op: String,
    pub args: Value,
    pub status: EffectStatus,
    pub attempts: u32,
    pub next_at_ms: i64,
    pub created_ms: i64,
    /// Release order (FIFO per app and port).
    pub seq: u64,
    pub last_error: Option<PortError>,
    pub result: Option<Value>,
}

/// One effect call the action made, in call order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PendingEffect {
    pub port: String,
    pub op: String,
    pub args: Value,
}

/// Where queued effects persist (survive a restart: the host's store).
pub trait EffectStore: Send + Sync {
    fn all(&self) -> Vec<EffectEntry>;
    fn put(&self, entry: EffectEntry);
    fn remove(&self, id: &str);
}

#[derive(Default)]
pub struct MemoryEffectStore {
    entries: Mutex<BTreeMap<String, EffectEntry>>,
}

impl EffectStore for MemoryEffectStore {
    fn all(&self) -> Vec<EffectEntry> {
        self.entries.lock().unwrap().values().cloned().collect()
    }
    fn put(&self, entry: EffectEntry) {
        self.entries.lock().unwrap().insert(entry.id.clone(), entry);
    }
    fn remove(&self, id: &str) {
        self.entries.lock().unwrap().remove(id);
    }
}

fn backoff_param(key: &str) -> u64 {
    PORTS["backoff"][key].as_u64().unwrap_or_else(|| panic!("ports.json backoff.{key}"))
}

/// The most attempts an effect gets (ports.json `backoff.maxAttempts`).
pub fn max_attempts() -> u32 {
    backoff_param("maxAttempts") as u32
}

/// The wait after the `failures`-th failure (1-based): `baseMs × factor^(failures−1)`, capped.
pub fn backoff_ms(failures: u32) -> u64 {
    let (base, factor, cap) = (backoff_param("baseMs"), backoff_param("factor"), backoff_param("capMs"));
    let mut ms = base;
    for _ in 1..failures.max(1) {
        ms = ms.saturating_mul(factor);
        if ms >= cap {
            return cap;
        }
    }
    ms.min(cap)
}

/// The idempotency key of a commit's `index`-th effect: `sha256:` over the
/// canonical `{app, commit, index}` (ports.json `keyCases`).
pub fn effect_key(app: &str, commit: &str, index: u32) -> String {
    args_hash(&json!({"app": app, "commit": commit, "index": index}))
}

/// What the UI shows for one app's effects.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectsSummary {
    pub pending: usize,
    pub retrying: usize,
    pub dead: usize,
    pub done: usize,
    /// `3 actions waiting to send` / `1 action failed` (ports.json copy); `None` = nothing to say.
    pub label: Option<String>,
}

/// Resolves an entry to the port that runs it and the declaration's scope,
/// re-checking the grant at run time (a revoked grant answers `denied`).
pub type Resolve<'a> = dyn Fn(&EffectEntry) -> Result<(Arc<dyn Port>, Value), PortError> + 'a;

pub struct EffectOutbox {
    store: Arc<dyn EffectStore>,
}

impl EffectOutbox {
    pub fn new(store: Arc<dyn EffectStore>) -> Self {
        EffectOutbox { store }
    }

    fn sorted(&self) -> Vec<EffectEntry> {
        let mut all = self.store.all();
        all.sort_by_key(|e| e.seq);
        all
    }

    pub fn entries(&self, app: &str) -> Vec<EffectEntry> {
        self.sorted().into_iter().filter(|e| e.app == app).collect()
    }

    /// A committed transaction's effects, in call order. Answers their keys;
    /// a key already queued is not queued again (a replayed commit).
    pub fn release(&self, app: &str, commit: &str, effects: &[PendingEffect], now_ms: i64) -> Vec<String> {
        let all = self.store.all();
        let mut seq = all.iter().map(|e| e.seq).max().map_or(0, |s| s + 1);
        let mut keys = Vec::new();
        for (index, effect) in effects.iter().enumerate() {
            let id = effect_key(app, commit, index as u32);
            if !all.iter().any(|e| e.id == id) {
                self.store.put(EffectEntry {
                    id: id.clone(),
                    app: app.into(),
                    commit: commit.into(),
                    index: index as u32,
                    port: effect.port.clone(),
                    op: effect.op.clone(),
                    args: effect.args.clone(),
                    status: EffectStatus::Pending,
                    attempts: 0,
                    next_at_ms: now_ms,
                    created_ms: now_ms,
                    seq,
                    last_error: None,
                    result: None,
                });
                seq += 1;
            }
            keys.push(id);
        }
        keys
    }

    /// Run every due entry once, oldest first; an entry waits while an
    /// earlier one of the same app and port is unfinished (order holds:
    /// `move` after `fetch`). Answers the ids it ran.
    pub fn run_due(&self, now_ms: i64, resolve: &Resolve, blobs: Option<&dyn BlobStore>) -> Vec<String> {
        let mut blocked: BTreeSet<(String, String)> = BTreeSet::new();
        let mut ran = Vec::new();
        for mut e in self.sorted() {
            if matches!(e.status, EffectStatus::Done | EffectStatus::Dead) {
                continue;
            }
            let lane = (e.app.clone(), e.port.clone());
            if blocked.contains(&lane) || e.next_at_ms > now_ms {
                blocked.insert(lane);
                continue;
            }
            e.attempts += 1;
            let outcome = resolve(&e).and_then(|(port, scope)| {
                let cx = PortContext { app: &e.app, binding: &e.port, scope: &scope, txn: None, idempotency_key: Some(&e.id), blobs };
                port.call(&cx, &e.op, &e.args)
            });
            match outcome {
                Ok(result) => {
                    e.status = EffectStatus::Done;
                    e.result = Some(result);
                    e.last_error = None;
                }
                Err(err) if err.code.retryable() && e.attempts < max_attempts() => {
                    e.status = EffectStatus::Retrying;
                    e.next_at_ms = now_ms + backoff_ms(e.attempts) as i64;
                    e.last_error = Some(err);
                    blocked.insert(lane);
                }
                Err(err) => {
                    e.status = EffectStatus::Dead;
                    e.last_error = Some(err);
                }
            }
            ran.push(e.id.clone());
            self.store.put(e);
        }
        ran
    }

    /// When the host should wake next (the earliest pending or retrying entry), or `None`.
    /// Only each (app, port) lane's first unfinished entry counts: the ones behind it wait for it.
    pub fn next_wake_ms(&self) -> Option<i64> {
        let mut heads: BTreeSet<(String, String)> = BTreeSet::new();
        self.sorted()
            .into_iter()
            .filter(|e| matches!(e.status, EffectStatus::Pending | EffectStatus::Retrying))
            .filter(|e| heads.insert((e.app.clone(), e.port.clone())))
            .map(|e| e.next_at_ms)
            .min()
    }

    /// The person's Retry on a dead entry: a fresh set of attempts, due now.
    pub fn retry(&self, id: &str, now_ms: i64) -> bool {
        let Some(mut e) = self.store.all().into_iter().find(|e| e.id == id && e.status == EffectStatus::Dead) else { return false };
        e.status = EffectStatus::Pending;
        e.attempts = 0;
        e.next_at_ms = now_ms;
        self.store.put(e);
        true
    }

    /// The person's Dismiss on a dead entry: dropped, never sent.
    pub fn dismiss(&self, id: &str) -> bool {
        let found = self.store.all().iter().any(|e| e.id == id && e.status == EffectStatus::Dead);
        if found {
            self.store.remove(id);
        }
        found
    }

    /// Forget done entries created before `before_ms` (their keys can't recur: commits are unique).
    pub fn prune_done(&self, before_ms: i64) {
        for e in self.store.all() {
            if e.status == EffectStatus::Done && e.created_ms < before_ms {
                self.store.remove(&e.id);
            }
        }
    }

    pub fn summary(&self, app: &str) -> EffectsSummary {
        let mut s = EffectsSummary::default();
        for e in self.entries(app) {
            match e.status {
                EffectStatus::Pending => s.pending += 1,
                EffectStatus::Retrying => s.retrying += 1,
                EffectStatus::Dead => s.dead += 1,
                EffectStatus::Done => s.done += 1,
            }
        }
        s.label = effects_label(s.pending + s.retrying, s.dead);
        s
    }
}

/// The status line (ports.json `copy`): failures first, then what waits.
pub fn effects_label(waiting: usize, dead: usize) -> Option<String> {
    let pick = |n: usize, one: &str, many: &str| {
        let key = if n == 1 { one } else { many };
        PORTS["copy"][key].as_str().unwrap_or_default().replace("{n}", &n.to_string())
    };
    if dead > 0 {
        Some(pick(dead, "deadOne", "dead"))
    } else if waiting > 0 {
        Some(pick(waiting, "waitingOne", "waiting"))
    } else {
        None
    }
}

/// A retryable code? (Re-exported for hosts mapping their own errors.)
pub fn retryable(code: PortErrorCode) -> bool {
    code.retryable()
}
