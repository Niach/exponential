//! NEW-57 RESIDENCY: the raw meeting segments stay on the device, in
//! `<data dir>/meeting.sqlite` (`meeting_segments`: meeting id, channel,
//! label, start/end ms, text, words), for
//! `etalk::meeting::LOCAL_RETENTION_DAYS` days, pruned at start and
//! hourly. Audio is never stored here. #FEED-163 RESTART: beside them,
//! `meeting_listened` remembers the one `meetingStartedAt` this IDE listened
//! to last, so the next process start can tell "the same sitting" apart.
//! F22: `meeting_account` remembers the account the segments belong to, so a
//! process that started signed out still purges them for another account.
//! #EXP-2653: every call runs on the log's own thread ([`LogWriter`]): a
//! commit, a prune or a sign-out's VACUUM on a slow disk never holds the UI
//! thread.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection};

/// The log's file under the IDE's data dir.
pub const FILE: &str = "meeting.sqlite";

/// One finalized segment as the log keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoggedSegment {
    pub meeting_id: String,
    pub channel: String,
    pub label: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    /// The words with their timestamps, JSON (`[]` = the runtime gave none).
    pub words: String,
}

pub struct SegmentLog {
    conn: Connection,
}

fn sql(err: rusqlite::Error) -> String {
    format!("meeting log: {err}")
}

impl SegmentLog {
    pub fn open(data_dir: &Path) -> Result<SegmentLog, String> {
        std::fs::create_dir_all(data_dir).map_err(|err| format!("meeting log: {err}"))?;
        Self::with(Connection::open(data_dir.join(FILE)).map_err(sql)?)
    }

    fn with(conn: Connection) -> Result<SegmentLog, String> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;
             CREATE TABLE IF NOT EXISTS meeting_segments (
                 meeting_id TEXT NOT NULL,
                 channel TEXT NOT NULL,
                 label TEXT NOT NULL,
                 start_ms INTEGER NOT NULL,
                 end_ms INTEGER NOT NULL,
                 text TEXT NOT NULL,
                 words TEXT NOT NULL DEFAULT '[]'
             );
             CREATE INDEX IF NOT EXISTS meeting_segments_end ON meeting_segments (end_ms);
             CREATE INDEX IF NOT EXISTS meeting_segments_meeting ON meeting_segments (meeting_id, start_ms);
             CREATE TABLE IF NOT EXISTS meeting_listened (
                 id INTEGER PRIMARY KEY CHECK (id = 1),
                 started_at TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS meeting_account (
                 id INTEGER PRIMARY KEY CHECK (id = 1),
                 account TEXT NOT NULL
             );",
        )
        .map_err(sql)?;
        Ok(SegmentLog { conn })
    }

    pub fn insert(&self, segment: &LoggedSegment) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO meeting_segments (meeting_id, channel, label, start_ms, end_ms, text, words)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    segment.meeting_id,
                    segment.channel,
                    segment.label,
                    segment.start_ms,
                    segment.end_ms,
                    segment.text,
                    segment.words
                ],
            )
            .map(|_| ())
            .map_err(sql)
    }

    /// Drop every segment that ended more than `days` before `now_ms`;
    /// answers how many went.
    pub fn prune(&self, now_ms: i64, days: i64) -> Result<usize, String> {
        let cutoff = now_ms - days * 86_400_000;
        self.conn.execute("DELETE FROM meeting_segments WHERE end_ms < ?1", params![cutoff]).map_err(sql)
    }

    /// meeting.json: a sign-out or an account switch deletes every segment
    /// (and VACUUMs, so nothing lingers in free pages); answers how many went.
    pub fn clear(&self) -> Result<usize, String> {
        let gone = self.conn.execute("DELETE FROM meeting_segments", []).map_err(sql)?;
        let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;");
        Ok(gone)
    }

    /// #FEED-163 RESTART: the `meetingStartedAt` this IDE listened to last.
    pub fn listened(&self) -> Result<Option<String>, String> {
        let mut statement = self.conn.prepare("SELECT started_at FROM meeting_listened WHERE id = 1").map_err(sql)?;
        let mut rows = statement.query([]).map_err(sql)?;
        match rows.next().map_err(sql)? {
            Some(row) => row.get(0).map(Some).map_err(sql),
            None => Ok(None),
        }
    }

    /// #FEED-163 RESTART: remember that this IDE listens to `started_at`.
    pub fn set_listened(&self, started_at: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO meeting_listened (id, started_at) VALUES (1, ?1)
                 ON CONFLICT (id) DO UPDATE SET started_at = excluded.started_at",
                params![started_at],
            )
            .map(|_| ())
            .map_err(sql)
    }

    /// F22: the account the logged segments belong to (None = none known).
    pub fn account(&self) -> Result<Option<String>, String> {
        let mut statement = self.conn.prepare("SELECT account FROM meeting_account WHERE id = 1").map_err(sql)?;
        let mut rows = statement.query([]).map_err(sql)?;
        match rows.next().map_err(sql)? {
            Some(row) => row.get(0).map(Some).map_err(sql),
            None => Ok(None),
        }
    }

    /// F22: remember `account` as the log's owner (None forgets it).
    pub fn set_account(&self, account: Option<&str>) -> Result<(), String> {
        match account {
            Some(account) => self.conn.execute(
                "INSERT INTO meeting_account (id, account) VALUES (1, ?1)
                 ON CONFLICT (id) DO UPDATE SET account = excluded.account",
                params![account],
            ),
            None => self.conn.execute("DELETE FROM meeting_account", []),
        }
        .map(|_| ())
        .map_err(sql)
    }

    #[cfg(test)]
    pub(super) fn all(&self) -> Vec<LoggedSegment> {
        let mut statement = self
            .conn
            .prepare("SELECT meeting_id, channel, label, start_ms, end_ms, text, words FROM meeting_segments ORDER BY start_ms")
            .unwrap();
        statement
            .query_map([], |row| {
                Ok(LoggedSegment {
                    meeting_id: row.get(0)?,
                    channel: row.get(1)?,
                    label: row.get(2)?,
                    start_ms: row.get(3)?,
                    end_ms: row.get(4)?,
                    text: row.get(5)?,
                    words: row.get(6)?,
                })
            })
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }
}

/// meeting.json: a sign-out or an account switch deletes the local log.
/// `stored` = the account the log belongs to (kept in it), `last` = the one
/// this process saw signed in last. A sign-out = `last` signed out; a switch
/// = another account than the log's, even after a start signed out.
pub(super) fn purges_log(stored: Option<&str>, last: Option<&str>, now: Option<&str>) -> bool {
    match now {
        None => last.is_some(),
        Some(now) => last.or(stored).is_some_and(|before| before != now),
    }
}

/// One call for the log's thread.
enum Op {
    Insert(LoggedSegment),
    /// Prune at this `now_ms`.
    Prune(i64),
    /// `now` is signed in, `last` was ([`purges_log`]).
    Account { last: Option<String>, now: Option<String> },
    Listened(String),
    /// Answers once every earlier call ran.
    Flushed(flume::Sender<()>),
}

/// #EXP-2653: the [`SegmentLog`] on its own thread. Calls queue and return
/// at once; the thread opens the file, reads what the host needs at start
/// (the listened meeting, sent on [`LogWriter::spawn`]'s receiver) and runs
/// them in order. The log's account lives there too: the purge decides on
/// what the file says.
pub struct LogWriter {
    tx: flume::Sender<Op>,
}

impl LogWriter {
    /// Starts the thread; the receiver answers the meeting the previous
    /// process listened to once the log is open (`None` too when it could
    /// not be).
    pub fn spawn(data_dir: PathBuf) -> (LogWriter, flume::Receiver<Option<String>>) {
        let (tx, rx) = flume::unbounded();
        let (ready_tx, ready_rx) = flume::bounded(1);
        let spawned = std::thread::Builder::new().name("meeting-log".into()).spawn(move || {
            let log = match SegmentLog::open(&data_dir) {
                Ok(log) => Some(log),
                Err(err) => {
                    ::log::warn!("[meeting] the local segment log is unavailable: {err}");
                    None
                }
            };
            let listened = log.as_ref().and_then(|log| {
                log.listened().unwrap_or_else(|err| {
                    ::log::warn!("[meeting] reading the listened meeting failed: {err}");
                    None
                })
            });
            let _ = ready_tx.send(listened);
            let mut stored = log.as_ref().and_then(|log| {
                log.account().unwrap_or_else(|err| {
                    ::log::warn!("[meeting] reading the log's account failed: {err}");
                    None
                })
            });
            while let Ok(op) = rx.recv() {
                let Some(log) = log.as_ref() else {
                    if let Op::Flushed(done) = op {
                        let _ = done.send(());
                    }
                    continue;
                };
                run(log, &mut stored, op);
            }
        });
        if let Err(err) = spawned {
            ::log::warn!("[meeting] the local segment log's thread did not start: {err}");
        }
        (LogWriter { tx }, ready_rx)
    }

    pub fn insert(&self, segment: LoggedSegment) {
        let _ = self.tx.send(Op::Insert(segment));
    }

    pub fn prune(&self, now_ms: i64) {
        let _ = self.tx.send(Op::Prune(now_ms));
    }

    /// `now` is signed in, `last` was: purge per [`purges_log`] and
    /// remember whose the log is.
    pub fn account(&self, last: Option<String>, now: Option<String>) {
        let _ = self.tx.send(Op::Account { last, now });
    }

    /// #FEED-163 RESTART: this IDE listens to `started_at`.
    pub fn listened(&self, started_at: &str) {
        let _ = self.tx.send(Op::Listened(started_at.to_string()));
    }

    /// Waits until every earlier call ran, at most `timeout` (a quit's
    /// last segments); answers whether they did.
    pub fn flush(&self, timeout: std::time::Duration) -> bool {
        let (done, wait) = flume::bounded(1);
        self.tx.send(Op::Flushed(done)).is_ok() && wait.recv_timeout(timeout).is_ok()
    }
}

/// One call, on the log's thread. `stored` = the log's account.
fn run(log: &SegmentLog, stored: &mut Option<String>, op: Op) {
    match op {
        Op::Insert(segment) => {
            if let Err(err) = log.insert(&segment) {
                ::log::warn!("[meeting] the segment was not logged: {err}");
            }
        }
        Op::Prune(now) => match log.prune(now, etalk::meeting::LOCAL_RETENTION_DAYS) {
            Ok(0) => {}
            Ok(pruned) => ::log::info!("[meeting] pruned {pruned} local segment(s) past {} days", etalk::meeting::LOCAL_RETENTION_DAYS),
            Err(err) => ::log::warn!("[meeting] pruning the local log failed: {err}"),
        },
        Op::Account { last, now } => {
            let purge = purges_log(stored.as_deref(), last.as_deref(), now.as_deref());
            if purge {
                match log.clear() {
                    Ok(gone) => ::log::info!("[meeting] signed out or switched accounts: deleted {gone} local segment(s)"),
                    Err(err) => ::log::warn!("[meeting] deleting the local log failed: {err}"),
                }
            }
            let owner = if now.is_some() || purge { now } else { stored.clone() };
            if owner != *stored {
                if let Err(err) = log.set_account(owner.as_deref()) {
                    ::log::warn!("[meeting] remembering the log's account failed: {err}");
                }
                *stored = owner;
            }
        }
        Op::Listened(started_at) => {
            if let Err(err) = log.set_listened(&started_at) {
                ::log::warn!("[meeting] remembering the listened meeting failed: {err}");
            }
        }
        Op::Flushed(done) => {
            let _ = done.send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(start_ms: i64, text: &str) -> LoggedSegment {
        LoggedSegment {
            meeting_id: "2026-10-28T09:00:00Z".into(),
            channel: "you".into(),
            label: "You".into(),
            start_ms,
            end_ms: start_ms + 1_000,
            text: text.into(),
            words: "[]".into(),
        }
    }

    #[test]
    fn the_meeting_log_keeps_segments_for_30_days() {
        let log = SegmentLog::with(Connection::open_in_memory().unwrap()).unwrap();
        let day = 86_400_000;
        let now = 100 * day;
        log.insert(&segment(now - 31 * day, "too old")).unwrap();
        log.insert(&segment(now - 29 * day, "kept")).unwrap();
        log.insert(&segment(now - 1_000, "fresh")).unwrap();
        assert_eq!(log.prune(now, etalk::meeting::LOCAL_RETENTION_DAYS).unwrap(), 1);
        let texts: Vec<String> = log.all().into_iter().map(|row| row.text).collect();
        assert_eq!(texts, ["kept", "fresh"]);
        assert_eq!(log.prune(now, etalk::meeting::LOCAL_RETENTION_DAYS).unwrap(), 0);
    }

    #[test]
    fn clear_deletes_every_segment() {
        let log = SegmentLog::with(Connection::open_in_memory().unwrap()).unwrap();
        log.insert(&segment(5, "one")).unwrap();
        log.insert(&segment(6, "two")).unwrap();
        assert_eq!(log.clear().unwrap(), 2);
        assert!(log.all().is_empty());
        assert_eq!(log.clear().unwrap(), 0);
    }

    #[test]
    fn the_listened_meeting_survives_a_reopen() {
        let dir = std::env::temp_dir().join(format!("meeting-listened-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = SegmentLog::open(&dir).unwrap();
        assert_eq!(log.listened().unwrap(), None);
        log.set_listened("2026-10-27T09:00:00.000Z").unwrap();
        log.set_listened("2026-10-28T10:00:00.000Z").unwrap();
        drop(log);
        let reopened = SegmentLog::open(&dir).unwrap();
        assert_eq!(reopened.listened().unwrap().as_deref(), Some("2026-10-28T10:00:00.000Z"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_log_remembers_its_account() {
        let log = SegmentLog::with(Connection::open_in_memory().unwrap()).unwrap();
        assert_eq!(log.account().unwrap(), None);
        log.set_account(Some("acct-1")).unwrap();
        log.set_account(Some("acct-2")).unwrap();
        assert_eq!(log.account().unwrap().as_deref(), Some("acct-2"));
        log.set_account(None).unwrap();
        assert_eq!(log.account().unwrap(), None);
    }

    #[test]
    fn the_meeting_log_lives_in_the_data_dir() {
        let dir = std::env::temp_dir().join(format!("meeting-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = SegmentLog::open(&dir).unwrap();
        log.insert(&segment(5, "hello")).unwrap();
        drop(log);
        let reopened = SegmentLog::open(&dir).unwrap();
        assert_eq!(reopened.all(), [segment(5, "hello")]);
        assert!(dir.join(FILE).is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
