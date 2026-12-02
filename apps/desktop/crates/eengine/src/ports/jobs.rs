//! Long-running jobs: a big import or a backup runs as BATCHES. Each batch
//! is one action transaction under a fuel budget (ports.json
//! `jobs.fuelPerBatch`) that consumes a cursor and answers the next one;
//! the job persists the cursor after every committed batch, so a restart
//! resumes where it stopped ([`JobRunner::resumable`]). Progress is the
//! batches' processed counts (against a total when the source knows it).
//! Cancel takes effect before the next batch: the batch in flight commits
//! or rolls back whole (ports.json `jobCases`).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::contract::PORTS;
use crate::ports::port::{PortError, PortErrorCode};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    Running,
    Cancelled,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub app: String,
    pub action: String,
    pub args: Value,
    /// Where the next batch starts (`null` = the beginning).
    pub cursor: Value,
    pub processed: u64,
    pub total: Option<u64>,
    pub batches: u64,
    pub state: JobState,
    pub cancel_requested: bool,
    /// The last batch's failure (a retryable one keeps the job running).
    pub error: Option<PortError>,
    pub started_ms: i64,
    pub updated_ms: i64,
}

impl Job {
    /// Progress in per mille, when the total is known.
    pub fn permille(&self) -> Option<u64> {
        self.total.filter(|t| *t > 0).map(|t| (self.processed.min(t) * 1000) / t)
    }
}

/// What one batch answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Batch {
    /// The cursor after this batch (persisted only because the batch committed).
    pub next: Value,
    pub processed: u64,
    #[serde(default)]
    pub total: Option<u64>,
    /// No more batches.
    pub finished: bool,
}

pub trait JobStore: Send + Sync {
    fn get(&self, id: &str) -> Option<Job>;
    fn put(&self, job: Job);
    fn all(&self) -> Vec<Job>;
}

#[derive(Default)]
pub struct MemoryJobStore {
    jobs: Mutex<BTreeMap<String, Job>>,
}

impl JobStore for MemoryJobStore {
    fn get(&self, id: &str) -> Option<Job> {
        self.jobs.lock().unwrap().get(id).cloned()
    }
    fn put(&self, job: Job) {
        self.jobs.lock().unwrap().insert(job.id.clone(), job);
    }
    fn all(&self) -> Vec<Job> {
        self.jobs.lock().unwrap().values().cloned().collect()
    }
}

/// The fuel one batch gets (ports.json `jobs.fuelPerBatch`).
pub fn fuel_per_batch() -> u64 {
    PORTS["jobs"]["fuelPerBatch"].as_u64().expect("ports.json jobs.fuelPerBatch")
}

pub struct JobRunner {
    store: Arc<dyn JobStore>,
}

impl JobRunner {
    pub fn new(store: Arc<dyn JobStore>) -> Self {
        JobRunner { store }
    }

    /// Start a job (`id` from the host; an id already known answers that job unchanged).
    pub fn start(&self, id: &str, app: &str, action: &str, args: Value, now_ms: i64) -> Job {
        if let Some(job) = self.store.get(id) {
            return job;
        }
        let job = Job {
            id: id.into(),
            app: app.into(),
            action: action.into(),
            args,
            cursor: Value::Null,
            processed: 0,
            total: None,
            batches: 0,
            state: JobState::Running,
            cancel_requested: false,
            error: None,
            started_ms: now_ms,
            updated_ms: now_ms,
        };
        self.store.put(job.clone());
        job
    }

    pub fn get(&self, id: &str) -> Option<Job> {
        self.store.get(id)
    }

    /// Run one batch of a running job: `run(job, fuel)` executes the
    /// action's batch from `job.cursor` and commits it. Answers the job after.
    pub fn step(&self, id: &str, now_ms: i64, run: &mut dyn FnMut(&Job, u64) -> Result<Batch, PortError>) -> Option<Job> {
        let mut job = self.store.get(id)?;
        if job.state != JobState::Running {
            return Some(job);
        }
        job.updated_ms = now_ms;
        if job.cancel_requested {
            job.state = JobState::Cancelled;
            self.store.put(job.clone());
            return Some(job);
        }
        match run(&job, fuel_per_batch()) {
            Ok(batch) => {
                job.cursor = batch.next;
                job.processed += batch.processed;
                job.total = batch.total.or(job.total);
                job.batches += 1;
                job.error = None;
                if batch.finished {
                    job.state = JobState::Done;
                }
            }
            Err(e) if e.code == PortErrorCode::Cancelled => job.state = JobState::Cancelled,
            Err(e) if e.code.retryable() => job.error = Some(e),
            Err(e) => {
                job.state = JobState::Failed;
                job.error = Some(e);
            }
        }
        self.store.put(job.clone());
        Some(job)
    }

    /// The person's Cancel: the job stops before its next batch.
    pub fn cancel(&self, id: &str) -> bool {
        let Some(mut job) = self.store.get(id).filter(|j| j.state == JobState::Running) else { return false };
        job.cancel_requested = true;
        self.store.put(job);
        true
    }

    /// Jobs still running (after a restart: resume each from its cursor).
    pub fn resumable(&self) -> Vec<Job> {
        let mut jobs: Vec<Job> = self.store.all().into_iter().filter(|j| j.state == JobState::Running).collect();
        jobs.sort_by(|a, b| a.started_ms.cmp(&b.started_ms).then(a.id.cmp(&b.id)));
        jobs
    }
}
