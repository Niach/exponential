//! The log (design v4 §8, #EDE-316): one JSON line per attempt (allowed,
//! asked, approved, denied with its reason, revoked, spent, expired) with
//! the time, the consumer, the item (backend, id, name), the operation, the
//! destination, the outcome, the grant's lifetime and the ticket id.
//!
//! **No value ever.** [`Entry`] and [`LogLine`] hold only ids, names and
//! closed enums; [`crate::adapter::Secret`] has no `Serialize`, so no field
//! here can take one and a log line cannot be built from one.
//!
//! **Written before the use.** [`crate::policy::Policy`] records the line
//! through [`AuditSink::append`], which returns only once the line is
//! durable (written and synced); if it fails, the use is refused. The
//! [`crate::policy::Cleared`] the adapters need exists only after that
//! line, so the broker cannot skip it.
//!
//! **Chained.** Each line carries `prev`, the SHA-256 of the previous line's
//! bytes (the first line ever: 64 zeros), and `seq`, one more than the
//! previous line's. [`verify`] and [`verify_dir`] find a changed, removed or
//! reordered line. They cannot see lines cut from the END of the log, and
//! a process of the person's user can rewrite the whole chain until agent
//! sessions are sandboxed (design v4 §9): the chain shows tampering, it does
//! not prevent it.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{
    adapter::{BackendId, ItemId},
    grants::{check_private, GrantId, Holder, Lifetime},
    policy::{to_hex, Consumer, DenyReason, Destination, DestinationKind, Operation, TicketId, UnixTime},
};

pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Allowed,
    Asked,
    Approved,
    Denied,
    Revoked,
    Spent,
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogItem {
    pub backend: BackendId,
    pub id: ItemId,
    /// The catalog's name; empty when the item is unknown.
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogFolder {
    pub backend: BackendId,
    pub path: Vec<String>,
}

/// One attempt, before the log gives it its place (`seq`, `time`, `prev`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub consumer: Option<Consumer>,
    pub item: Option<LogItem>,
    pub folder: Option<LogFolder>,
    pub operation: Option<Operation>,
    pub destination: Option<Destination>,
    /// A grant's destination kind (grant lines).
    pub destination_kind: Option<DestinationKind>,
    /// A grant's holder (grant lines).
    pub holder: Option<Holder>,
    pub outcome: Outcome,
    pub reason: Option<DenyReason>,
    pub lifetime: Option<Lifetime>,
    pub ticket: Option<TicketId>,
    pub grant: Option<GrantId>,
    /// A setting change's new value: `never`, `ask`, `inherit`.
    pub setting: Option<String>,
    /// A `fill` grant's field (grant lines).
    pub field: Option<String>,
}

impl Entry {
    pub fn new(outcome: Outcome) -> Self {
        Self { consumer: None, item: None, folder: None, operation: None, destination: None, destination_kind: None, holder: None, outcome, reason: None, lifetime: None, ticket: None, grant: None, setting: None, field: None }
    }
    pub fn consumer(mut self, c: &Consumer) -> Self {
        self.consumer = Some(c.clone());
        self
    }
    pub fn operation(mut self, o: Operation) -> Self {
        self.operation = Some(o);
        self
    }
    pub fn destination(mut self, d: &Destination) -> Self {
        self.destination = Some(d.clone());
        self
    }
    pub fn reason(mut self, r: DenyReason) -> Self {
        self.reason = Some(r);
        self
    }
    pub fn lifetime(mut self, l: Lifetime) -> Self {
        self.lifetime = Some(l);
        self
    }
    pub fn ticket(mut self, t: TicketId) -> Self {
        self.ticket = Some(t);
        self
    }
    pub fn grant(mut self, g: GrantId) -> Self {
        self.grant = Some(g);
        self
    }
}

/// One line as written. The first fields are always present (`null` when
/// they do not apply); the grant and setting fields only on those lines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogLine {
    pub seq: u64,
    /// UTC, `YYYY-MM-DDTHH:MM:SSZ`.
    pub time: String,
    pub consumer: Option<ConsumerLine>,
    pub item: Option<LogItem>,
    pub operation: Option<Operation>,
    pub destination: Option<DestinationLine>,
    pub outcome: Outcome,
    pub reason: Option<DenyReason>,
    pub lifetime: Option<Lifetime>,
    pub ticket: Option<TicketId>,
    pub grant: Option<GrantId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<LogFolder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder: Option<Holder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination_kind: Option<DestinationKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setting: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// SHA-256 (hex) of the previous line's bytes.
    pub prev: String,
}

/// A consumer as a line holds it (readable back, unlike [`Consumer`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConsumerLine {
    Session { id: String },
    Package { id: String, hash: String },
    Person,
}

impl From<&Consumer> for ConsumerLine {
    fn from(c: &Consumer) -> Self {
        match c {
            Consumer::Session { id } => Self::Session { id: id.0.clone() },
            Consumer::Package { id, hash } => Self::Package { id: id.clone(), hash: hash.clone() },
            Consumer::Person => Self::Person,
        }
    }
}

/// A destination as a line holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DestinationLine {
    Pipe,
    Fill { space: u32, field: String },
    Clipboard,
    View,
}

impl From<&Destination> for DestinationLine {
    fn from(d: &Destination) -> Self {
        match d {
            Destination::Pipe => Self::Pipe,
            Destination::Fill { space, field } => Self::Fill { space: *space, field: field.clone() },
            Destination::Clipboard => Self::Clipboard,
            Destination::View => Self::View,
        }
    }
}

/// Where lines go.
pub trait AuditSink: Send {
    /// Appends one line (`line` has no newline) to the log for `time`, and
    /// returns only once it is durable (written and synced). An error =
    /// the line may not be there; the use it was for is refused.
    fn append(&mut self, time: UnixTime, line: &str) -> io::Result<()>;
    /// The last line written, to continue the chain after a restart.
    fn last(&self) -> io::Result<Option<String>>;
}

/// The log: the chain's state over a sink.
pub struct Audit {
    sink: Box<dyn AuditSink>,
    prev: String,
    seq: u64,
}

#[derive(Debug)]
pub struct AuditError(pub io::Error);

impl std::fmt::Display for AuditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the log line could not be written: {}", self.0)
    }
}

impl std::error::Error for AuditError {}

impl Audit {
    /// Continues the chain the sink holds.
    pub fn open(sink: Box<dyn AuditSink>) -> io::Result<Self> {
        let (prev, seq) = match sink.last()? {
            None => (GENESIS.to_owned(), 0),
            Some(last) => {
                let seq = serde_json::from_str::<LogLine>(&last).map(|l| l.seq + 1).unwrap_or(0);
                (line_hash(&last), seq)
            }
        };
        Ok(Self { sink, prev, seq })
    }

    /// Writes one line; the chain moves only when the sink says it is durable.
    pub(crate) fn record(&mut self, entry: Entry, now: UnixTime) -> Result<(), AuditError> {
        let line = LogLine {
            seq: self.seq,
            time: utc(now),
            consumer: entry.consumer.as_ref().map(ConsumerLine::from),
            item: entry.item,
            operation: entry.operation,
            destination: entry.destination.as_ref().map(DestinationLine::from),
            outcome: entry.outcome,
            reason: entry.reason,
            lifetime: entry.lifetime,
            ticket: entry.ticket,
            grant: entry.grant,
            folder: entry.folder,
            holder: entry.holder,
            destination_kind: entry.destination_kind,
            setting: entry.setting,
            field: entry.field,
            prev: self.prev.clone(),
        };
        let text = serde_json::to_string(&line).map_err(|e| AuditError(io::Error::other(e)))?;
        if text.contains('\n') {
            return Err(AuditError(io::Error::other("a log line with a newline")));
        }
        self.sink.append(now, &text).map_err(AuditError)?;
        self.prev = line_hash(&text);
        self.seq += 1;
        Ok(())
    }
}

pub fn line_hash(line: &str) -> String {
    to_hex(&Sha256::digest(line.as_bytes()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyError {
    /// 1-based, over every line verified.
    pub line: usize,
    pub problem: String,
}

impl std::fmt::Display for VerifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.problem)
    }
}

impl std::error::Error for VerifyError {}

/// Checks a chain from its first line: every line parses, its `prev` is the
/// previous line's hash and its `seq` the previous one's plus one. Returns
/// the number of lines.
pub fn verify<I: IntoIterator<Item = S>, S: AsRef<str>>(lines: I) -> Result<usize, VerifyError> {
    let mut prev = GENESIS.to_owned();
    let mut seq = 0u64;
    let mut n = 0;
    for (i, line) in lines.into_iter().enumerate() {
        let line = line.as_ref();
        let err = |problem: &str| VerifyError { line: i + 1, problem: problem.into() };
        let parsed: LogLine = serde_json::from_str(line).map_err(|e| err(&format!("not a log line ({e})")))?;
        if parsed.prev != prev {
            return Err(err("prev is not the previous line's hash: a line before it was changed, removed or moved"));
        }
        if parsed.seq != seq {
            return Err(err("seq does not follow the previous line's"));
        }
        prev = line_hash(line);
        seq += 1;
        n += 1;
    }
    Ok(n)
}

/// In memory, for tests: clones share the lines; `fail` makes every append
/// fail.
#[derive(Clone, Default)]
pub struct MemorySink(pub Arc<Mutex<MemoryLog>>);

#[derive(Default)]
pub struct MemoryLog {
    pub lines: Vec<String>,
    pub fail: bool,
}

impl MemorySink {
    pub fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap().lines.clone()
    }
    pub fn set_failing(&self, fail: bool) {
        self.0.lock().unwrap().fail = fail;
    }
}

impl AuditSink for MemorySink {
    fn append(&mut self, _: UnixTime, line: &str) -> io::Result<()> {
        let mut log = self.0.lock().map_err(|_| io::Error::other("poisoned"))?;
        if log.fail {
            return Err(io::Error::other("the log is failing"));
        }
        log.lines.push(line.to_owned());
        Ok(())
    }
    fn last(&self) -> io::Result<Option<String>> {
        Ok(self.0.lock().map_err(|_| io::Error::other("poisoned"))?.lines.last().cloned())
    }
}

pub const FILE_PREFIX: &str = "secrets-audit-";
pub const FILE_SUFFIX: &str = ".jsonl";

/// `secrets-audit-YYYY-MM.jsonl` files in one folder (0700), one per month,
/// each 0600 and opened append-only; every line is synced before `append`
/// returns. A line never goes to a month older than the newest file (a
/// clock gone back keeps writing the newest), so the files in name order
/// are the chain. After a failed write the sink refuses every append until
/// it is opened again: the tail may hold a partial line, which [`verify_dir`]
/// then reports.
pub struct FileSink {
    dir: PathBuf,
    broken: bool,
}

impl FileSink {
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<Self> {
        let dir = dir.into();
        match fs::symlink_metadata(&dir) {
            Ok(m) if m.file_type().is_dir() => {
                use std::os::unix::fs::MetadataExt;
                if m.mode() & 0o077 != 0 {
                    return Err(io::Error::other(format!("{} is open to others", dir.display())));
                }
            }
            Ok(_) => return Err(io::Error::other(format!("{} is not a folder", dir.display()))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?,
            Err(e) => return Err(e),
        }
        Ok(Self { dir, broken: false })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn write(&mut self, time: UnixTime, line: &str) -> io::Result<()> {
        let month = format!("{FILE_PREFIX}{}{FILE_SUFFIX}", &utc(time)[..7]);
        let name = match log_files(&self.dir)?.pop() {
            Some(newest) if newest.file_name().is_some_and(|n| n.to_string_lossy().as_ref() > month.as_str()) => newest,
            _ => self.dir.join(month),
        };
        let fresh = !name.exists();
        // `O_NOFOLLOW`: a symlink planted where the month's file goes fails the open.
        let mut f = OpenOptions::new().append(true).create(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(&name)?;
        check_private(&name, &f.metadata()?)?;
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        f.write_all(&bytes)?;
        f.sync_data()?;
        if fresh {
            File::open(&self.dir)?.sync_all()?;
        }
        Ok(())
    }
}

impl AuditSink for FileSink {
    fn append(&mut self, time: UnixTime, line: &str) -> io::Result<()> {
        if self.broken {
            return Err(io::Error::other("an earlier line failed; reopen the log"));
        }
        let result = self.write(time, line);
        if result.is_err() {
            self.broken = true;
        }
        result
    }

    fn last(&self) -> io::Result<Option<String>> {
        for file in log_files(&self.dir)?.into_iter().rev() {
            let mut f = File::open(&file)?;
            let len = f.metadata()?.len();
            // The last line: read the tail backwards in growing windows.
            let mut window = 4096u64;
            loop {
                let start = len.saturating_sub(window);
                f.seek(SeekFrom::Start(start))?;
                let mut buf = Vec::new();
                f.read_to_end(&mut buf)?;
                let text = String::from_utf8_lossy(&buf);
                let trimmed = text.strip_suffix('\n').unwrap_or(&text);
                if let Some(i) = trimmed.rfind('\n') {
                    return Ok(Some(trimmed[i + 1..].to_owned()));
                }
                if start == 0 {
                    if trimmed.is_empty() {
                        break;
                    }
                    return Ok(Some(trimmed.to_owned()));
                }
                window *= 4;
            }
        }
        Ok(None)
    }
}

/// The log files in `dir`, oldest first.
pub fn log_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.file_name().map(|n| n.to_string_lossy()).is_some_and(|n| n.starts_with(FILE_PREFIX) && n.ends_with(FILE_SUFFIX) && n.len() == FILE_PREFIX.len() + 7 + FILE_SUFFIX.len()))
        .collect();
    out.sort();
    Ok(out)
}

/// [`verify`] over every month file in `dir`, oldest first, as one chain.
/// A file whose last line has no newline (a partial write) fails.
pub fn verify_dir(dir: &Path) -> Result<usize, VerifyError> {
    let mut lines = Vec::new();
    for file in log_files(dir).map_err(|e| VerifyError { line: 0, problem: e.to_string() })? {
        let text = fs::read_to_string(&file).map_err(|e| VerifyError { line: lines.len() + 1, problem: format!("{}: {e}", file.display()) })?;
        if !text.is_empty() && !text.ends_with('\n') {
            let n = lines.len() + text.lines().count();
            return Err(VerifyError { line: n, problem: format!("{} ends in a partial line", file.display()) });
        }
        lines.extend(text.lines().map(str::to_owned));
    }
    verify(lines)
}

/// `YYYY-MM-DDTHH:MM:SSZ` for `t` (proleptic Gregorian, UTC).
pub fn utc(t: UnixTime) -> String {
    let days = (t.0 / 86_400) as i64;
    let secs = t.0 % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs / 60 % 60, secs % 60)
}
