//! The mount's audit (`packages/emcp/fixtures/provider-acts.json` `audit`):
//! one row per refusal, two per effect (`sending` BEFORE it starts, whose
//! failed write refuses the call, then its outcome) and one per read whose
//! arguments leave the device; never an argument. `mcp_calls`
//! (audit.json) does not fit: it has no root, provider hash, destination,
//! labels or grant, and it requires a hash of the arguments, which for a
//! short argument can be guessed.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::io;

use serde_json::{json, Value};

/// `<data dir>/provider-acts.jsonl`, one row per line.
pub const FILE: &str = "provider-acts.jsonl";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActRow {
    pub id: String,
    pub created_at: String,
    pub root_id: String,
    pub session_id: String,
    pub provider: String,
    pub provider_hash: String,
    pub op: String,
    pub class: Option<String>,
    pub destination_kind: Option<String>,
    /// None for kind `none` and for an id that was refused.
    pub destination_id: Option<String>,
    pub labels: Vec<String>,
    pub grant_id: Option<String>,
    pub lifetime: Option<String>,
    pub outcome: &'static str,
    /// Why it was refused, or the failure's kind.
    pub reason: Option<String>,
}

impl ActRow {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "created_at": self.created_at,
            "root_id": self.root_id,
            "session_id": self.session_id,
            "provider": self.provider,
            "provider_hash": self.provider_hash,
            "op": self.op,
            "class": self.class,
            "destination_kind": self.destination_kind,
            "destination_id": self.destination_id,
            "labels": self.labels,
            "grant_id": self.grant_id,
            "lifetime": self.lifetime,
            "outcome": self.outcome,
            "reason": self.reason,
        })
    }
}

pub trait ActAudit: Send + Sync {
    /// `Err` = the row is not on record: a call that needs it is refused.
    fn record(&self, row: &ActRow) -> io::Result<()>;
}

/// Rows appended to a file only the person reads.
pub struct JsonlActs {
    file: PathBuf,
}

impl JsonlActs {
    pub fn new(data_dir: &Path) -> Self {
        Self { file: data_dir.join(FILE) }
    }
}

impl ActAudit for JsonlActs {
    fn record(&self, row: &ActRow) -> io::Result<()> {
        super::labels::append_private(&self.file, &format!("{}\n", row.to_json()))
    }
}

/// Rows kept in memory (tests); `failing` = the outcome whose rows cannot be
/// written, like a full disk.
#[derive(Default)]
pub struct MemoryActs {
    pub rows: Mutex<Vec<ActRow>>,
    pub failing: Mutex<Option<&'static str>>,
}

impl ActAudit for MemoryActs {
    fn record(&self, row: &ActRow) -> io::Result<()> {
        if *self.failing.lock().unwrap_or_else(|e| e.into_inner()) == Some(row.outcome) {
            return Err(io::Error::other("synthetic: the disk is full"));
        }
        self.rows.lock().unwrap_or_else(|e| e.into_inner()).push(row.clone());
        Ok(())
    }
}
