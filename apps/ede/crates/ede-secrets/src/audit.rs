//! The log (design v4 §8, #EDE-316): one JSON line per attempt (allowed,
//! asked, approved, denied with its reason, revoked, spent, expired) with
//! the time, the consumer, the item (backend, id, name), the operation, the
//! destination, what the consumer could read, the outcome, the grant's
//! lifetime and the ticket id.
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
//! reordered line. A crash in the middle of a write leaves a partial last
//! line: [`Audit::open`] ends it and writes a `recovered` line that names
//! its hash (`damaged`) and continues the chain from the last whole line;
//! `verify` accepts exactly that pattern and nothing else.
//!
//! **What the chain alone cannot see:** lines cut from the END of the log,
//! the newest month's file deleted, or the whole log emptied (`verify_dir`
//! then says `Ok(0)`). A [`HeadStore`] keeps the last `seq` and hash
//! somewhere else (the service decides where); [`Audit::open`] refuses a log
//! that does not reach its head. [`NoHead`] keeps nothing and checks
//! nothing. And a process of the person's user can rewrite the log and its
//! head together until agent sessions are sandboxed (design v4 §9): the
//! chain shows tampering, it does not prevent it.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::{
        fs::{DirBuilderExt, OpenOptionsExt},
        io::AsRawFd,
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{
    adapter::{BackendId, ItemId},
    grants::{check_private, GrantId, Holder, Lifetime},
    policy::{to_hex, Consumer, ConsumerKind, DenyReason, Destination, DestinationKind, Operation, Readable, TicketId, UnixTime},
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
    /// The log was opened after a crash left a partial line (`damaged`).
    Recovered,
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
    /// What the consumer could read.
    pub readable: Option<Readable>,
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
        Self { consumer: None, item: None, folder: None, operation: None, destination: None, readable: None, destination_kind: None, holder: None, outcome, reason: None, lifetime: None, ticket: None, grant: None, setting: None, field: None }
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
/// they do not apply); the others only on the lines they belong to.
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
    pub readable: Option<Readable>,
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
    /// A `recovered` line: the hash of the partial line before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damaged: Option<String>,
    /// SHA-256 (hex) of the previous whole line's bytes.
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
        match c.kind() {
            ConsumerKind::Session { id } => Self::Session { id: id.0.clone() },
            ConsumerKind::Package { id, hash } => Self::Package { id: id.clone(), hash: hash.clone() },
            ConsumerKind::Person => Self::Person,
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

/// The end of a log as a sink holds it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tail {
    /// The last (up to) three lines, oldest first, without newlines.
    pub lines: Vec<String>,
    /// The last line ends with a newline (no partial write).
    pub complete: bool,
}

/// Where lines go.
pub trait AuditSink: Send {
    /// Appends one line (`line` has no newline) to the log for `time`, and
    /// returns only once it is durable (written and synced). An error =
    /// the line may not be there; the use it was for is refused.
    fn append(&mut self, time: UnixTime, line: &str) -> io::Result<()>;
    /// The end of the log, to continue the chain after a restart.
    fn tail(&self) -> io::Result<Tail>;
    /// Ends a partial last line with a newline (durably).
    fn terminate(&mut self) -> io::Result<()>;
}

/// The last line's place, kept outside the log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    pub seq: u64,
    pub hash: String,
}

/// Where the head is kept (the service decides: another file, another
/// user's service, the TPM). Stored after every line; a failure refuses
/// the use like a failed line.
pub trait HeadStore: Send {
    fn load(&self) -> io::Result<Option<Head>>;
    fn store(&mut self, head: &Head) -> io::Result<()>;
}

/// No head: a cut tail or an emptied log goes unseen.
pub struct NoHead;

impl HeadStore for NoHead {
    fn load(&self) -> io::Result<Option<Head>> {
        Ok(None)
    }
    fn store(&mut self, _: &Head) -> io::Result<()> {
        Ok(())
    }
}

/// In memory; clones share it.
#[derive(Clone, Default)]
pub struct MemoryHead(pub Arc<Mutex<Option<Head>>>);

impl HeadStore for MemoryHead {
    fn load(&self) -> io::Result<Option<Head>> {
        Ok(self.0.lock().map_err(|_| io::Error::other("poisoned"))?.clone())
    }
    fn store(&mut self, head: &Head) -> io::Result<()> {
        *self.0.lock().map_err(|_| io::Error::other("poisoned"))? = Some(head.clone());
        Ok(())
    }
}

/// The log: the chain's state over a sink and a head.
pub struct Audit {
    sink: Box<dyn AuditSink>,
    head: Box<dyn HeadStore>,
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

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

impl Audit {
    /// Continues the chain the sink holds. A partial or unreadable last line
    /// (a crash mid-write) is ended and followed by a `recovered` line at
    /// `now`; a parsed last line is never changed. With a head, the log must
    /// reach it: its last whole line is the head, or the head is the whole
    /// line before (a crash between the line and the head).
    pub fn open(mut sink: Box<dyn AuditSink>, head: Box<dyn HeadStore>, now: UnixTime) -> io::Result<Self> {
        let tail = sink.tail()?;
        let parsed: Vec<Option<LogLine>> = tail.lines.iter().map(|l| serde_json::from_str(l).ok()).collect();
        let damaged = matches!(parsed.last(), Some(None));
        if damaged && parsed.len() >= 2 && parsed[parsed.len() - 2].is_none() {
            return Err(invalid("two damaged lines at the end of the log"));
        }
        // The whole lines at the end, newest last.
        let whole: Vec<(&String, &LogLine)> = tail.lines.iter().zip(&parsed).filter_map(|(raw, p)| p.as_ref().map(|p| (raw, p))).collect();
        let (prev, seq) = match whole.last() {
            Some((raw, line)) => (line_hash(raw), line.seq + 1),
            None => (GENESIS.to_owned(), 0),
        };
        if let Some(h) = head.load()? {
            let reaches = whole.iter().rev().take(2).any(|(raw, line)| line.seq == h.seq && line_hash(raw) == h.hash);
            if !reaches {
                return Err(invalid("the log does not reach its head: lines were cut, or the log was replaced"));
            }
        }
        if !tail.complete && !tail.lines.is_empty() {
            sink.terminate()?;
        }
        let mut audit = Self { sink, head, prev, seq };
        if damaged {
            let hash = line_hash(tail.lines.last().expect("damaged = a last line"));
            audit.write(Entry::new(Outcome::Recovered), now, Some(hash)).map_err(|e| e.0)?;
        }
        Ok(audit)
    }

    /// Writes one line; the chain moves only when the sink says it is durable,
    /// then the head is stored.
    pub(crate) fn record(&mut self, entry: Entry, now: UnixTime) -> Result<(), AuditError> {
        self.write(entry, now, None)
    }

    fn write(&mut self, entry: Entry, now: UnixTime, damaged: Option<String>) -> Result<(), AuditError> {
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
            readable: entry.readable,
            folder: entry.folder,
            holder: entry.holder,
            destination_kind: entry.destination_kind,
            setting: entry.setting,
            field: entry.field,
            damaged,
            prev: self.prev.clone(),
        };
        let text = serde_json::to_string(&line).map_err(|e| AuditError(io::Error::other(e)))?;
        if text.contains('\n') {
            return Err(AuditError(io::Error::other("a log line with a newline")));
        }
        self.sink.append(now, &text).map_err(AuditError)?;
        self.prev = line_hash(&text);
        self.seq += 1;
        self.head.store(&Head { seq: line.seq, hash: self.prev.clone() }).map_err(AuditError)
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

/// Checks a chain from its first line: every whole line parses, its `prev`
/// is the previous whole line's hash and its `seq` the previous one's plus
/// one. A line that does not parse is accepted only when the next line is
/// the `recovered` line naming its hash. Returns the number of whole lines.
pub fn verify<I: IntoIterator<Item = S>, S: AsRef<str>>(lines: I) -> Result<usize, VerifyError> {
    let mut prev = GENESIS.to_owned();
    let mut seq = 0u64;
    let mut n = 0;
    let mut damaged: Option<(usize, String)> = None;
    for (i, line) in lines.into_iter().enumerate() {
        let line = line.as_ref();
        let err = |problem: &str| VerifyError { line: i + 1, problem: problem.into() };
        let Ok(parsed) = serde_json::from_str::<LogLine>(line) else {
            if damaged.is_some() {
                return Err(err("not a log line, after another damaged line"));
            }
            damaged = Some((i + 1, line_hash(line)));
            continue;
        };
        match (damaged.take(), parsed.outcome) {
            (Some((_, hash)), Outcome::Recovered) if parsed.damaged.as_deref() == Some(hash.as_str()) => {}
            (Some((at, _)), _) => return Err(VerifyError { line: at, problem: "not a log line, and no recovered line names it".into() }),
            (None, Outcome::Recovered) => return Err(err("a recovered line without a damaged line before it")),
            (None, _) => {}
        }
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
    if let Some((at, _)) = damaged {
        return Err(VerifyError { line: at, problem: "the log ends in a damaged line".into() });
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
    fn tail(&self) -> io::Result<Tail> {
        let log = self.0.lock().map_err(|_| io::Error::other("poisoned"))?;
        let from = log.lines.len().saturating_sub(3);
        Ok(Tail { lines: log.lines[from..].to_vec(), complete: true })
    }
    fn terminate(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub const FILE_PREFIX: &str = "secrets-audit-";
pub const FILE_SUFFIX: &str = ".jsonl";
pub const LOCK_FILE: &str = ".secrets-audit.lock";

/// `secrets-audit-YYYY-MM.jsonl` files in one folder (0700), one per month,
/// each 0600, opened append-only and never through a symlink; every line is
/// synced before `append` returns. A line never goes to a month older than
/// the newest file (a clock gone back keeps writing the newest), so the
/// files in name order are the chain. One writer per folder: `open` takes
/// an exclusive `flock` on [`LOCK_FILE`] for the sink's life; a second
/// opener fails. After a failed write the sink refuses every append until
/// it is opened again (and [`Audit::open`] recovers the tail).
pub struct FileSink {
    dir: PathBuf,
    broken: bool,
    _lock: File,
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
        let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(dir.join(LOCK_FILE))?;
        // SAFETY: flock on a descriptor this function owns.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(io::Error::new(io::ErrorKind::WouldBlock, format!("another log writer holds {}", dir.display())));
        }
        Ok(Self { dir, broken: false, _lock: lock })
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

    /// The newest file with anything in it.
    fn newest(&self) -> io::Result<Option<PathBuf>> {
        for file in log_files(&self.dir)?.into_iter().rev() {
            if fs::symlink_metadata(&file)?.len() > 0 {
                return Ok(Some(file));
            }
        }
        Ok(None)
    }
}

fn read_private(path: &Path) -> io::Result<String> {
    use std::io::Read;
    let mut f = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path)?;
    check_private(path, &f.metadata()?)?;
    let mut text = String::new();
    f.read_to_string(&mut text)?;
    Ok(text)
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

    fn tail(&self) -> io::Result<Tail> {
        let mut lines: Vec<String> = Vec::new();
        let mut complete = true;
        let mut newest = true;
        for file in log_files(&self.dir)?.into_iter().rev() {
            let text = read_private(&file)?;
            if text.is_empty() {
                continue;
            }
            if newest {
                complete = text.ends_with('\n');
                newest = false;
            }
            let body = text.strip_suffix('\n').unwrap_or(&text);
            let mut these: Vec<String> = body.split('\n').map(str::to_owned).collect();
            these.append(&mut lines);
            lines = these;
            if lines.len() >= 3 {
                break;
            }
        }
        let from = lines.len().saturating_sub(3);
        Ok(Tail { lines: lines.split_off(from), complete })
    }

    fn terminate(&mut self) -> io::Result<()> {
        let Some(file) = self.newest()? else { return Ok(()) };
        let mut f = OpenOptions::new().append(true).custom_flags(libc::O_NOFOLLOW).open(&file)?;
        check_private(&file, &f.metadata()?)?;
        f.write_all(b"\n")?;
        f.sync_data()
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
/// A file whose last line has no newline (a partial write not yet
/// recovered) fails. An empty folder is `Ok(0)`: see the module docs.
pub fn verify_dir(dir: &Path) -> Result<usize, VerifyError> {
    let mut lines = Vec::new();
    for file in log_files(dir).map_err(|e| VerifyError { line: 0, problem: e.to_string() })? {
        let text = read_private(&file).map_err(|e| VerifyError { line: lines.len() + 1, problem: format!("{}: {e}", file.display()) })?;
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
