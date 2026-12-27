//! The SQLite adapter: the store on disk, answering exactly like
//! [`crate::MemoryStore`] (it replays the same fixture).
//!
//! The index is an FTS5 TRIGRAM table over each doc's folded text
//! ([`crate::text::folded`]): a query of three or more folded chars narrows
//! the candidates through it, a shorter one through `instr`; either way the
//! core ([`crate::collect_hits`]) does the matching, so the answers never
//! drift from the reference. Blocking: callers run it off their UI thread.
//!
//! #EXP-2803 SPACE: a doc's text is kept ONCE (`doc_rows.text`; the folded
//! form the index and the short queries need is the `fold()` SQL function,
//! the `docs` view gives it to the external-content FTS table), state slots
//! keep only their newest, [`SqliteStore::maintain`] holds the size cap and
//! hands freed pages back to the disk (incremental auto-vacuum; an older
//! store converts by one compaction once it has room). Writes go through a write
//! gate, so a long maintenance step (an index build, the compaction) runs on its
//! own connection while reads go on.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rusqlite::backup::{Backup, StepResult};
use rusqlite::functions::FunctionFlags;
use rusqlite::{params, Connection, OptionalExtension};

use crate::catchup::{self, Answer, Ask, SeqRun};
use crate::{
    all_result, below_floor, chat_result, collect_hits, docs_of_event, docs_of_message, slot_of, text, AllResult, ChatResult, Doc,
    DocKind, Hit, StoredEvent, StoredMessage, ToolKey,
};

pub use rusqlite::Error;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS events (
    session_id TEXT NOT NULL,
    device_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    root_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    at INTEGER NOT NULL,
    stored_at INTEGER NOT NULL,
    event TEXT NOT NULL,
    PRIMARY KEY (session_id, device_id, seq)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS events_root ON events (root_id);
-- OPEN, bounded (`read_open`): the latest state slot of each kind by seek.
CREATE INDEX IF NOT EXISTS events_kind ON events (session_id, device_id, kind, seq);
CREATE TABLE IF NOT EXISTS tools (
    session_id TEXT NOT NULL,
    device_id TEXT NOT NULL,
    tool_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    PRIMARY KEY (session_id, device_id, tool_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS messages (
    id TEXT PRIMARY KEY,
    root_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    author_kind TEXT NOT NULL,
    body TEXT,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS messages_root ON messages (root_id);
-- #EXP-2803: the text ONCE. `folded` stays empty (a store from before kept
-- it filled; maintenance empties it); the folded form is `fold(text)`.
CREATE TABLE IF NOT EXISTS doc_rows (
    id INTEGER PRIMARY KEY,
    root_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    device_id TEXT,
    kind TEXT NOT NULL,
    at INTEGER NOT NULL,
    seq INTEGER,
    tool_id TEXT,
    message_id TEXT,
    text TEXT NOT NULL,
    folded TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS docs_event ON doc_rows (session_id, device_id, seq);
CREATE INDEX IF NOT EXISTS docs_message ON doc_rows (message_id);
CREATE INDEX IF NOT EXISTS docs_root ON doc_rows (root_id);
-- The FTS table's external content (it reads `folded` from here).
CREATE VIEW IF NOT EXISTS docs AS
    SELECT id, root_id, session_id, device_id, kind, at, seq, tool_id, message_id, text, fold(text) AS folded FROM doc_rows;
CREATE VIRTUAL TABLE IF NOT EXISTS docs_fts USING fts5(folded, content='docs', content_rowid='id', tokenize='trigram');
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
"#;

/// A session's stored span on one device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub first_seq: u64,
    pub last_seq: u64,
    pub count: u64,
}

/// The store on disk (one per account).
pub struct SqliteStore {
    conn: Mutex<Connection>,
    /// #EXP-2803 THE WRITE GATE: every write takes it before the connection,
    /// so maintenance can hold it over a long step on its own connection
    /// while reads go on.
    writes: Mutex<()>,
    /// The file (`None` = in memory).
    path: Option<PathBuf>,
    /// #EXP-2803 FLOORS (`retention.floorCases`), per device.
    floors: Mutex<HashMap<String, i64>>,
    /// The longest a maintenance step held the store (ms), per step, this pass.
    holds: Mutex<std::collections::BTreeMap<&'static str, u64>>,
    /// #EXP-2803 REINDEX: `Some(cursor)` while a fresh full-text index
    /// (`docs_fts_new`) is built up to `cursor` beside the old one, which
    /// still answers (it may hold docs that are gone: the core matches every
    /// candidate again) and is no longer told of deletes.
    reindex: Mutex<Option<i64>>,
}

/// The `meta` key of a running REINDEX (its cursor).
const REINDEX_KEY: &str = "maintenance.reindex";

/// The `meta` key prefix of a device's floor.
const FLOOR_KEY: &str = "retention.floor.";
/// One-time sweeps, done once their key is set.
const SLOTS_SWEPT: &str = "maintenance.slots.v1";
const FOLDED_EMPTIED: &str = "maintenance.folded.v1";
/// #ERR-59: when the running compaction began (ms); left behind by one that
/// was killed or failed.
const COMPACT_BEGAN: &str = "maintenance.compact.began";
/// How long after such a compaction the next one waits.
const COMPACT_AGAIN_MS: i64 = 24 * 60 * 60 * 1000;
/// Pages one incremental-vacuum step hands back (4 MB at 4 KB pages).
const VACUUM_STEP_PAGES: i64 = 1024;
/// Pages one step of the compaction's way back takes (16 MB at 4 KB pages).
const BACKUP_STEP_PAGES: i32 = 4096;
/// Room left on the disk beyond what a compaction needs.
const DISK_MARGIN_BYTES: u64 = 256 * 1024 * 1024;
/// The cap drops tool steps down to this share of it (no drop per write).
const CAP_TARGET_PERCENT: u64 = 90;

/// #EXP-2803 PACING of a maintenance step: each batch aims at
/// [`PACE_TARGET`] of holding the store (its size halves after a slow one,
/// doubles after a quick one), and the step then rests as long as the batch
/// took, so a waiting read or write always gets its turn.
struct Pace {
    size: usize,
    max: usize,
}

const PACE_TARGET: Duration = Duration::from_millis(150);

impl Pace {
    fn new(size: usize, max: usize) -> Pace {
        Pace { size, max }
    }

    fn took(&mut self, started: Instant) {
        let took = started.elapsed();
        if took > PACE_TARGET * 2 {
            self.size = (self.size / 2).max(1);
        } else if took < PACE_TARGET / 2 {
            self.size = (self.size * 2).min(self.max);
        }
        std::thread::sleep(took.max(Duration::from_millis(5)));
    }
}

/// #EXP-2803 What one maintenance pass may do.
#[derive(Clone, Debug, Default)]
pub struct Maintenance {
    /// Ms now.
    pub now_ms: i64,
    /// RETENTION window of tool steps (`None` = no window; phones and web).
    pub window_days: Option<u32>,
    /// SIZE CAP of the store's live bytes (`None` = no cap; the desktop).
    pub cap_bytes: Option<u64>,
    /// The ELIGIBLE devices: whose tool steps the cap may drop (their journal
    /// still holds them).
    pub eligible_devices: Vec<String>,
}

/// #EXP-2803 What a pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Maintained {
    /// Superseded state slots dropped (the one-time sweep).
    pub slots_dropped: usize,
    /// Tool steps the window or the cap dropped.
    pub steps_dropped: usize,
    /// Bytes the file gave back to the disk.
    pub freed_bytes: u64,
    /// The one-time compaction ran.
    pub compacted: bool,
    /// An older store waits for room to compact (tried again next pass).
    pub waiting_for_room: bool,
    /// The store's live bytes after the pass.
    pub live_bytes: u64,
    /// Per step: how long it took and the longest it held the store at
    /// once (ms): what a write (or, for the steps on the store's own
    /// connection, a read) waited at most.
    pub steps: Vec<(&'static str, u64, u64)>,
}

impl SqliteStore {
    /// Opens (creating) the store at `path`; on unix the file is the user's
    /// only (0600): the bodies in it are opened (DECRYPTED ONLY WHERE THE
    /// PLATFORM STORE IS PROTECTED).
    pub fn open(path: &Path) -> Result<SqliteStore, Error> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = connect(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        SqliteStore::with(conn, Some(path.to_path_buf()))
    }

    /// A store in memory (tests, benches).
    pub fn open_in_memory() -> Result<SqliteStore, Error> {
        let conn = Connection::open_in_memory()?;
        register_fold(&conn)?;
        conn.execute_batch("PRAGMA auto_vacuum=INCREMENTAL;")?;
        SqliteStore::with(conn, None)
    }

    fn with(conn: Connection, path: Option<PathBuf>) -> Result<SqliteStore, Error> {
        // #EXP-2803: a store from before kept its docs in a TABLE `docs`
        // (text + folded): it becomes `doc_rows` (a rename, no copy) and
        // `docs` the view over it.
        let old_docs: bool =
            conn.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'docs')", [], |row| row.get(0))?;
        if old_docs {
            conn.execute_batch("ALTER TABLE docs RENAME TO doc_rows;")?;
        }
        conn.execute_batch(SCHEMA)?;
        let floors = read_floors(&conn)?;
        let reindex: Option<i64> =
            conn.query_row("SELECT value FROM meta WHERE key = ?1", params![REINDEX_KEY], |row| row.get::<_, String>(0)).optional()?.and_then(|value| value.parse().ok());
        Ok(SqliteStore {
            conn: Mutex::new(conn),
            writes: Mutex::new(()),
            path,
            floors: Mutex::new(floors),
            holds: Mutex::default(),
            reindex: Mutex::new(reindex),
        })
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// THE WRITE GATE (held before [`Self::conn`], never after).
    fn gate(&self) -> std::sync::MutexGuard<'_, ()> {
        self.writes.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn reindexing(&self) -> Option<i64> {
        *self.reindex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn floors(&self) -> HashMap<String, i64> {
        self.floors.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    /// Stores the events it does not hold yet (DEDUP by session + device +
    /// seq, first write wins) and indexes them; returns how many were new.
    pub fn put_events<'e>(&self, events: impl IntoIterator<Item = &'e StoredEvent>) -> Result<usize, Error> {
        let floors = self.floors();
        let _gate = self.gate();
        let reindex = self.reindexing();
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut added = 0;
        {
            // #EXP-2803 STATE SLOTS: a newer one of the slot already held.
            let mut newer = tx.prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM events WHERE session_id = ?1 AND device_id = ?2 AND kind = ?3 AND seq > ?4 AND (?3 != 'workflow' OR ifnull(json_extract(event, '$.id'), '') = ?5))",
            )?;
            let mut superseded = tx.prepare_cached(
                "DELETE FROM events WHERE session_id = ?1 AND device_id = ?2 AND kind = ?3 AND seq < ?4 AND (?3 != 'workflow' OR ifnull(json_extract(event, '$.id'), '') = ?5)",
            )?;
            let mut insert = tx.prepare_cached(
                "INSERT OR IGNORE INTO events (session_id, device_id, seq, root_id, kind, at, stored_at, event) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            let mut tool = tx.prepare_cached(
                "INSERT INTO tools (session_id, device_id, tool_id, seq) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (session_id, device_id, tool_id) DO UPDATE SET seq = min(seq, excluded.seq)",
            )?;
            for event in events {
                // #EXP-2803 FLOOR: a tool step the cap dropped comes in again.
                if below_floor(event, &floors) {
                    continue;
                }
                let slot = slot_of(event);
                if let Some((kind, id)) = slot {
                    if newer.query_row(params![event.session_id, event.device_id, kind, event.seq as i64, id], |row| row.get::<_, bool>(0))? {
                        continue;
                    }
                }
                let json = serde_json::to_string(&event.event).unwrap_or_default();
                let inserted = insert.execute(params![
                    event.session_id,
                    event.device_id,
                    event.seq as i64,
                    event.root_id,
                    event.kind(),
                    event.at(),
                    event.stored_at,
                    json
                ])?;
                if inserted == 0 {
                    continue;
                }
                added += 1;
                if let Some((kind, id)) = slot {
                    superseded.execute(params![event.session_id, event.device_id, kind, event.seq as i64, id])?;
                }
                if let Some(id) = event.tool_id() {
                    tool.execute(params![event.session_id, event.device_id, id, event.seq as i64])?;
                }
                if let Some(doc) = docs_of_event(event) {
                    insert_doc(&tx, &doc, reindex)?;
                }
            }
        }
        tx.commit()?;
        Ok(added)
    }

    /// Stores messages (latest wins, by id) and re-indexes them.
    pub fn put_messages<'m>(&self, messages: impl IntoIterator<Item = &'m StoredMessage>) -> Result<(), Error> {
        let _gate = self.gate();
        let reindex = self.reindexing();
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        {
            let mut current = tx.prepare_cached("SELECT body, created_at, root_id FROM messages WHERE id = ?1")?;
            let mut upsert = tx.prepare_cached(
                "INSERT OR REPLACE INTO messages (id, root_id, session_id, author_kind, body, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for message in messages {
                let held: Option<(Option<String>, i64, String)> =
                    current.query_row(params![message.id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).optional()?;
                if held.as_ref().is_some_and(|(body, at, root)| {
                    *body == message.body && *at == message.created_at && *root == message.root_id
                }) {
                    continue;
                }
                if held.is_some() {
                    delete_docs(&tx, reindex, "message_id = ?1", params![message.id])?;
                }
                upsert.execute(params![
                    message.id,
                    message.root_id,
                    message.session_id,
                    message.author_kind,
                    message.body,
                    message.created_at
                ])?;
                if let Some(doc) = docs_of_message(message) {
                    insert_doc(&tx, &doc, reindex)?;
                }
            }
        }
        tx.commit()
    }

    /// A session's events on `device_id` in seq order (`before` = only below
    /// that seq; the newest `limit` of them when given).
    pub fn read_events(
        &self,
        session_id: &str,
        device_id: &str,
        before: Option<u64>,
        limit: Option<usize>,
    ) -> Result<Vec<StoredEvent>, Error> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT root_id, seq, stored_at, event FROM events WHERE session_id = ?1 AND device_id = ?2 AND seq < ?3 ORDER BY seq DESC LIMIT ?4",
        )?;
        let before = before.map_or(i64::MAX, |seq| seq as i64);
        let limit = limit.map_or(-1, |limit| limit as i64);
        let mut out: Vec<StoredEvent> = stmt
            .query_map(params![session_id, device_id, before, limit], |row| {
                let json: String = row.get(3)?;
                Ok(StoredEvent {
                    root_id: row.get(0)?,
                    session_id: session_id.to_string(),
                    device_id: device_id.to_string(),
                    seq: row.get::<_, i64>(1)? as u64,
                    stored_at: row.get(2)?,
                    event: serde_json::from_str(&json).unwrap_or_default(),
                })
            })?
            .collect::<Result<_, _>>()?;
        out.reverse();
        Ok(out)
    }

    /// OPEN, bounded: what [`crate::open::replay_tail`] of `tail` needs from
    /// a session's events on `device_id`, without reading its whole history:
    /// every event from the `2 × tail`-th newest LOG event on (the cut never
    /// moves further back) plus, below that, only the LATEST of each state
    /// slot (per id for `workflow`), which is all a feed applies of them.
    /// Seq order. A big chat (17k events) opens in a few ms instead of
    /// parsing every stored event.
    pub fn read_open(&self, session_id: &str, device_id: &str, tail: usize) -> Result<Vec<StoredEvent>, Error> {
        // The window's floor: the `2 × tail`-th newest LOG event, walking the
        // primary key down from the newest (never the whole session).
        let floor: Option<u64> = {
            let conn = self.conn();
            let mut stmt = conn.prepare_cached(
                "SELECT seq, kind FROM events WHERE session_id = ?1 AND device_id = ?2 ORDER BY seq DESC",
            )?;
            let mut rows = stmt.query(params![session_id, device_id])?;
            let (mut log, mut floor) = (0usize, None);
            while let Some(row) = rows.next()? {
                let kind: String = row.get(1)?;
                if !crate::open::SLOT_KINDS.contains(&kind.as_str()) {
                    log += 1;
                    if log == tail.max(1) * 2 {
                        floor = Some(row.get::<_, i64>(0)? as u64);
                        break;
                    }
                }
            }
            floor
        };
        let Some(floor) = floor else { return self.read_events(session_id, device_id, None, None) };
        // Below the window: the latest of each slot (an index seek per kind),
        // `workflow` per id.
        let mut older: Vec<u64> = Vec::new();
        {
            let conn = self.conn();
            let mut latest = conn.prepare_cached(
                "SELECT max(seq) FROM events INDEXED BY events_kind WHERE session_id = ?1 AND device_id = ?2 AND kind = ?3 AND seq < ?4",
            )?;
            for kind in crate::open::SLOT_KINDS.iter().filter(|kind| **kind != "workflow") {
                if let Some(seq) = latest.query_row(params![session_id, device_id, kind, floor as i64], |row| row.get::<_, Option<i64>>(0))? {
                    older.push(seq as u64);
                }
            }
            let mut workflows = conn.prepare_cached(
                "SELECT seq, json_extract(event, '$.id') FROM events INDEXED BY events_kind WHERE session_id = ?1 AND device_id = ?2 AND kind = 'workflow' AND seq < ?3",
            )?;
            let mut by_id: HashMap<Option<String>, u64> = HashMap::new();
            for row in workflows.query_map(params![session_id, device_id, floor as i64], |row| Ok((row.get::<_, i64>(0)? as u64, row.get::<_, Option<String>>(1)?)))? {
                let (seq, id) = row?;
                let held = by_id.entry(id).or_insert(seq);
                *held = (*held).max(seq);
            }
            older.extend(by_id.into_values());
        }
        older.sort_unstable();
        let mut out = Vec::new();
        for seq in older {
            out.extend(self.read_range(session_id, device_id, seq, seq + 1)?);
        }
        out.extend(self.read_range(session_id, device_id, floor, u64::MAX >> 1)?);
        Ok(out)
    }

    /// The events with `from <= seq < to`, in seq order.
    fn read_range(&self, session_id: &str, device_id: &str, from: u64, to: u64) -> Result<Vec<StoredEvent>, Error> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT root_id, seq, stored_at, event FROM events WHERE session_id = ?1 AND device_id = ?2 AND seq >= ?3 AND seq < ?4 ORDER BY seq",
        )?;
        let out = stmt
            .query_map(params![session_id, device_id, from as i64, to as i64], |row| {
                let json: String = row.get(3)?;
                Ok(StoredEvent {
                    root_id: row.get(0)?,
                    session_id: session_id.to_string(),
                    device_id: device_id.to_string(),
                    seq: row.get::<_, i64>(1)? as u64,
                    stored_at: row.get(2)?,
                    event: serde_json::from_str(&json).unwrap_or_default(),
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(out)
    }

    /// The span of `session_id`'s stored events on `device_id` (`None` =
    /// none stored).
    pub fn span(&self, session_id: &str, device_id: &str) -> Result<Option<Span>, Error> {
        let conn = self.conn();
        let (first, last, count): (Option<i64>, Option<i64>, i64) = conn.query_row(
            "SELECT min(seq), max(seq), count(*) FROM events WHERE session_id = ?1 AND device_id = ?2",
            params![session_id, device_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        Ok(match (first, last) {
            (Some(first), Some(last)) => Some(Span { first_seq: first as u64, last_seq: last as u64, count: count as u64 }),
            _ => None,
        })
    }

    /// The candidates of the folded `query` (every doc that matches is among
    /// them), with the tool rows their outputs land on.
    fn hits(&self, query: &[char], root_id: Option<&str>) -> Result<Vec<Hit>, Error> {
        let needle: String = query.iter().collect();
        let conn = self.conn();
        let root_filter = if root_id.is_some() { " AND d.root_id = ?2" } else { "" };
        let sql = if query.len() >= 3 {
            format!(
                "SELECT d.root_id, d.session_id, d.device_id, d.kind, d.at, d.seq, d.tool_id, d.message_id, d.text FROM docs_fts JOIN doc_rows d ON d.id = docs_fts.rowid WHERE docs_fts MATCH ?1{root_filter}"
            )
        } else {
            format!(
                "SELECT d.root_id, d.session_id, d.device_id, d.kind, d.at, d.seq, d.tool_id, d.message_id, d.text FROM doc_rows d WHERE instr(fold(d.text), ?1) > 0{root_filter}"
            )
        };
        let pattern = if query.len() >= 3 { format!("\"{}\"", needle.replace('"', "\"\"")) } else { needle };
        let mut stmt = conn.prepare_cached(&sql)?;
        let map = |row: &rusqlite::Row<'_>| -> rusqlite::Result<Option<Doc>> {
            let kind: String = row.get(3)?;
            let Some(kind) = DocKind::parse(&kind) else { return Ok(None) };
            Ok(Some(Doc {
                root_id: row.get(0)?,
                session_id: row.get(1)?,
                device_id: row.get(2)?,
                kind,
                at: row.get(4)?,
                seq: row.get::<_, Option<i64>>(5)?.map(|seq| seq as u64),
                tool_id: row.get(6)?,
                message_id: row.get(7)?,
                text: row.get(8)?,
            }))
        };
        let docs: Vec<Doc> = match root_id {
            Some(root) => stmt.query_map(params![pattern, root], map)?.collect::<Result<Vec<_>, _>>()?,
            None => stmt.query_map(params![pattern], map)?.collect::<Result<Vec<_>, _>>()?,
        }
        .into_iter()
        .flatten()
        .collect();
        let mut tool_rows: HashMap<ToolKey, u64> = HashMap::new();
        {
            let mut lookup =
                conn.prepare_cached("SELECT seq FROM tools WHERE session_id = ?1 AND device_id = ?2 AND tool_id = ?3")?;
            for doc in &docs {
                let Some(tool) = &doc.tool_id else { continue };
                let key = (doc.session_id.clone(), doc.device_id.clone().unwrap_or_default(), tool.clone());
                if tool_rows.contains_key(&key) {
                    continue;
                }
                if let Some(seq) = lookup.query_row(params![key.0, key.1, key.2], |row| row.get::<_, i64>(0)).optional()? {
                    tool_rows.insert(key, seq as u64);
                }
            }
        }
        Ok(collect_hits(docs, &tool_rows, query))
    }

    /// FIND IN CHAT.
    pub fn search_chat(&self, root_id: &str, query: &str, limit: usize) -> Result<ChatResult, Error> {
        let query = text::fold_query(query);
        if query.is_empty() {
            return Ok(ChatResult::default());
        }
        Ok(chat_result(self.hits(&query, Some(root_id))?, limit))
    }

    /// GLOBAL.
    pub fn search_all(&self, query: &str, limit: usize) -> Result<AllResult, Error> {
        let query = text::fold_query(query);
        if query.is_empty() {
            return Ok(AllResult::default());
        }
        Ok(all_result(self.hits(&query, None)?, limit))
    }

    /// Applies RETENTION (`window_days` `None` = keep everything); returns
    /// how many events went.
    pub fn apply_retention(&self, now_ms: i64, window_days: Option<u32>) -> Result<usize, Error> {
        Ok(self.apply_window(now_ms, window_days, &|| false)?.unwrap_or(0))
    }

    /// The window in one transaction; `None` = `stop` said so halfway, nothing went.
    fn apply_window(&self, now_ms: i64, window_days: Option<u32>, stop: &dyn Fn() -> bool) -> Result<Option<usize>, Error> {
        let Some(days) = window_days else { return Ok(Some(0)) };
        let cutoff = now_ms - i64::from(days) * 86_400_000;
        let _gate = self.gate();
        let mut conn = self.conn();
        let stopping = Stopping::on(&conn, stop);
        let gone = unless_stopped(self.drop_window(&mut conn, cutoff));
        drop(stopping);
        gone
    }

    fn drop_window(&self, conn: &mut Connection, cutoff: i64) -> Result<usize, Error> {
        let reindex = self.reindexing();
        let tx = conn.transaction()?;
        // Prose always stays; any other event goes once its time is past.
        delete_docs(
            &tx,
            reindex,
            "seq IS NOT NULL AND EXISTS (SELECT 1 FROM events e WHERE e.session_id = doc_rows.session_id AND e.device_id = doc_rows.device_id \
             AND e.seq = doc_rows.seq \
             AND e.kind NOT IN ('user_message', 'narration') AND e.at < ?1)",
            params![cutoff],
        )?;
        let removed =
            tx.execute("DELETE FROM events WHERE kind NOT IN ('user_message', 'narration') AND at < ?1", params![cutoff])?;
        tx.execute(
            "DELETE FROM tools WHERE NOT EXISTS (SELECT 1 FROM events e WHERE e.session_id = tools.session_id \
             AND e.device_id = tools.device_id AND e.seq = tools.seq)",
            [],
        )?;
        tx.commit()?;
        Ok(removed)
    }

    /// #EXP-2803 MAINTENANCE (one pass; desktop: off the UI thread, now and
    /// then; phones: with their retention): drops superseded state slots and
    /// empties the old `folded` copies once, applies the window, holds the
    /// cap, compacts an older store once it has room and hands free pages
    /// back to the disk. Every step is short transactions ([`Pace`]),
    /// so a kill loses at most one batch and the next pass goes on; `stop`
    /// is asked between them, and all through the two long ones (the window,
    /// the compaction): cut short, those leave the store as it was.
    pub fn maintain(&self, plan: &Maintenance, stop: &dyn Fn() -> bool) -> Result<Maintained, Error> {
        let mut done = Maintained::default();
        self.holds.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
        let mut timed: Vec<(&'static str, u64)> = Vec::new();
        let mut time = |step: &'static str, started: Instant| timed.push((step, started.elapsed().as_millis() as u64));
        // What a killed compaction left (never this process's running one: it
        // holds the gate; another process's gives up, see `compact_through`).
        if let Some(path) = &self.path {
            let _gate = self.gate();
            remove_copy(&compact_copy(path));
        }
        let file_at_start = self.file_bytes()?;
        let started = Instant::now();
        done.slots_dropped = self.sweep_slots(stop)?;
        time("slots", started);
        let started = Instant::now();
        self.empty_folded(stop)?;
        time("folded", started);
        if plan.window_days.is_some() && !stop() {
            let started = Instant::now();
            done.steps_dropped += self.apply_window(plan.now_ms, plan.window_days, stop)?.unwrap_or(0);
            self.held("window", started);
            time("window", started);
        }
        let incremental = self.auto_vacuum()? == 2;
        if let Some(cap) = plan.cap_bytes.filter(|_| !stop()) {
            let (mut over, mut target) = (cap, cap / 100 * CAP_TARGET_PERCENT);
            // An older store compacts only with room for twice what is left:
            // on a nearly full disk the cap goes lower, so it fits.
            if !incremental {
                if let Some(free) = self.path.as_deref().and_then(free_disk_bytes) {
                    let fits = free.saturating_sub(DISK_MARGIN_BYTES) / 2;
                    if fits < target {
                        (over, target) = (fits, fits);
                    }
                }
            }
            let started = Instant::now();
            done.steps_dropped += self.enforce_cap(over, target, !incremental, &plan.eligible_devices, stop)?;
            time("cap", started);
        }
        // REINDEX (begun by the cap of an older store, or by a pass a kill
        // cut short), before the compaction copies the store.
        if self.reindexing().is_some() && !stop() {
            let started = Instant::now();
            self.build_index(stop)?;
            time("reindex", started);
        }
        if self.reindexing().is_none() && !stop() {
            let started = Instant::now();
            self.drop_old_index(stop)?;
            time("reindex.drop", started);
        }
        if !incremental && self.reindexing().is_none() && !self.has_table("docs_fts_old")? && !stop() {
            let started = Instant::now();
            self.compact(plan.now_ms, &mut done, stop)?;
            time("compact", started);
            // Compacted, the live bytes are exact: the cap once more.
            if let Some(cap) = plan.cap_bytes.filter(|_| done.compacted && !stop()) {
                let started = Instant::now();
                done.steps_dropped += self.enforce_cap(cap, cap / 100 * CAP_TARGET_PERCENT, false, &plan.eligible_devices, stop)?;
                time("cap", started);
            }
        }
        let started = Instant::now();
        self.vacuum_steps(stop)?;
        time("vacuum", started);
        let (count, free, size) = pages(&self.conn())?;
        done.live_bytes = (count - free) * size;
        done.freed_bytes = file_at_start.saturating_sub(count * size);
        let holds = self.holds.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        for (step, ms) in timed {
            match done.steps.iter_mut().find(|(name, _, _)| *name == step) {
                Some(entry) => entry.1 += ms,
                None => done.steps.push((step, ms, holds.get(step).copied().unwrap_or(0))),
            }
        }
        for (step, held) in holds {
            if !done.steps.iter().any(|(name, _, _)| *name == step) {
                done.steps.push((step, 0, held));
            }
        }
        Ok(done)
    }

    /// Notes how long `step` held the store at once.
    fn held(&self, step: &'static str, started: Instant) {
        let ms = started.elapsed().as_millis() as u64;
        let mut holds = self.holds.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let longest = holds.entry(step).or_insert(0);
        *longest = (*longest).max(ms);
    }

    /// The store's live bytes (pages in use).
    pub fn live_bytes(&self) -> Result<u64, Error> {
        let (count, free, size) = pages(&self.conn())?;
        Ok((count - free) * size)
    }

    /// The main file's bytes.
    pub fn file_bytes(&self) -> Result<u64, Error> {
        let (count, _, size) = pages(&self.conn())?;
        Ok(count * size)
    }

    /// 0 = none (an older store), 1 = full, 2 = incremental.
    fn auto_vacuum(&self) -> Result<i64, Error> {
        self.conn().query_row("PRAGMA auto_vacuum", [], |row| row.get(0))
    }

    /// #EXP-2803 FLOORS: the catch-up's `minAt` for `device_id` (floor + 1).
    pub fn min_at(&self, device_id: &str) -> Option<i64> {
        self.floors().get(device_id).map(|floor| floor + 1)
    }

    /// ONE-TIME: every superseded state slot of a store from before (a newer
    /// one of its slot is held), per session and device.
    fn sweep_slots(&self, stop: &dyn Fn() -> bool) -> Result<usize, Error> {
        if self.meta(SLOTS_SWEPT)?.is_some() {
            return Ok(0);
        }
        // The list off a connection of its own (reads go on).
        let listed = Instant::now();
        let list = "SELECT DISTINCT session_id, device_id FROM events INDEXED BY events_kind";
        let read = |conn: &Connection| -> Result<Vec<(String, String)>, Error> {
            let mut stmt = conn.prepare(list)?;
            let pairs = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?;
            Ok(pairs)
        };
        let pairs = match &self.path {
            Some(path) => read(&connect(path)?)?,
            None => read(&self.conn())?,
        };
        self.held("slots.list", listed);
        // Work: (pair, kind), `workflow` last; each transaction drops at most
        // the pace's rows (a diff snapshot is hundreds of KB).
        let mut work: Vec<(usize, &str)> = Vec::new();
        for ix in 0..pairs.len() {
            for kind in crate::open::SLOT_KINDS {
                work.push((ix, kind));
            }
        }
        let (mut dropped, mut next, mut pace) = (0, 0, Pace::new(32, 512));
        while next < work.len() {
            if stop() {
                return Ok(dropped);
            }
            let started = Instant::now();
            {
                let _gate = self.gate();
                let mut conn = self.conn();
                let tx = conn.transaction()?;
                {
                    let mut older = tx.prepare_cached(
                        "DELETE FROM events WHERE (session_id, device_id, seq) IN (SELECT session_id, device_id, seq FROM events \
                         WHERE session_id = ?1 AND device_id = ?2 AND kind = ?3 AND seq < (SELECT max(seq) FROM events WHERE session_id = ?1 AND device_id = ?2 AND kind = ?3) LIMIT ?4)",
                    )?;
                    let mut workflows = tx.prepare_cached(
                        "DELETE FROM events WHERE session_id = ?1 AND device_id = ?2 AND kind = 'workflow' AND seq < (SELECT max(e.seq) FROM events e \
                         WHERE e.session_id = ?1 AND e.device_id = ?2 AND e.kind = 'workflow' AND ifnull(json_extract(e.event, '$.id'), '') = ifnull(json_extract(events.event, '$.id'), ''))",
                    )?;
                    let mut budget = pace.size;
                    while next < work.len() && budget > 0 && started.elapsed() < PACE_TARGET {
                        let (ix, kind) = work[next];
                        let (session, device) = &pairs[ix];
                        let gone = if kind == "workflow" {
                            workflows.execute(params![session, device])?
                        } else {
                            older.execute(params![session, device, kind, budget as i64])?
                        };
                        dropped += gone;
                        // This slot is done once a delete took less than it could.
                        if kind == "workflow" || gone < budget {
                            next += 1;
                        }
                        budget = budget.saturating_sub(gone.max(1));
                    }
                }
                tx.commit()?;
            }
            self.held("slots", started);
            pace.took(started);
        }
        let _gate = self.gate();
        self.conn().execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, '1')", params![SLOTS_SWEPT])?;
        Ok(dropped)
    }

    /// ONE-TIME: empties the `folded` copies a store from before kept (the
    /// index's folded form is `fold(text)` now), a range of ids at a time.
    fn empty_folded(&self, stop: &dyn Fn() -> bool) -> Result<(), Error> {
        if self.meta(FOLDED_EMPTIED)?.is_some() {
            return Ok(());
        }
        let cursor_key = format!("{FOLDED_EMPTIED}.cursor");
        let mut cursor: i64 = self.meta(&cursor_key)?.and_then(|value| value.parse().ok()).unwrap_or(0);
        let last: i64 = self.conn().query_row("SELECT ifnull(max(id), 0) FROM doc_rows", [], |row| row.get(0))?;
        let mut pace = Pace::new(256, 1024);
        while cursor < last {
            if stop() {
                return Ok(());
            }
            let next = cursor + pace.size as i64;
            let started = Instant::now();
            {
                let _gate = self.gate();
                let mut conn = self.conn();
                let tx = conn.transaction()?;
                tx.execute("UPDATE doc_rows SET folded = '' WHERE id > ?1 AND id <= ?2 AND folded != ''", params![cursor, next])?;
                tx.execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)", params![cursor_key, next.to_string()])?;
                tx.commit()?;
            }
            self.held("folded", started);
            cursor = next;
            pace.took(started);
        }
        let _gate = self.gate();
        let conn = self.conn();
        conn.execute("DELETE FROM meta WHERE key = ?1", params![cursor_key])?;
        conn.execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, '1')", params![FOLDED_EMPTIED])?;
        Ok(())
    }

    /// SIZE CAP (`retention.evictCases`): over `over` live bytes, drops tool
    /// steps of the eligible devices oldest first (time, session, device,
    /// seq: the `events_at` index's own order, walked on from where the last
    /// batch stopped) until the live bytes are at `target`; in a
    /// `fragmented` store (not compacted yet: its pages free up later than
    /// its rows go) also only until what it dropped (estimated: the event,
    /// its doc thrice for the row and the index) covers the excess. Sets
    /// each device's FLOOR. Returns how many events went.
    fn enforce_cap(&self, over: u64, target: u64, fragmented: bool, eligible: &[String], stop: &dyn Fn() -> bool) -> Result<usize, Error> {
        let live = self.live_bytes()?;
        if live <= over || eligible.is_empty() {
            return Ok(0);
        }
        self.ensure_at_index()?;
        // A store from before drops most of its index at once: deleting entry
        // by entry from the full-text index is slow and leaves it as big; a
        // fresh one is built beside it instead (REINDEX).
        if fragmented && self.reindexing().is_none() {
            self.begin_reindex()?;
        }
        let excess = live - target;
        let pick = format!(
            "SELECT e.session_id, e.device_id, e.seq, e.at, e.kind, length(CAST(e.event AS BLOB)), \
             ifnull((SELECT sum(length(CAST(d.text AS BLOB))) FROM doc_rows d WHERE d.session_id = e.session_id AND d.device_id = e.device_id AND d.seq = e.seq), 0) \
             FROM events e INDEXED BY events_at WHERE (e.at, e.session_id, e.device_id, e.seq) > (?1, ?2, ?3, ?4) \
             ORDER BY e.at, e.session_id, e.device_id, e.seq LIMIT ?5"
        );
        let (mut dropped, mut estimated, mut pace) = (0usize, 0u64, Pace::new(64, 1024));
        let mut cursor: (i64, String, String, i64) = (i64::MIN, String::new(), String::new(), i64::MIN);
        while !stop() && !(fragmented && estimated >= excess) && self.live_bytes()? > target {
            let started = Instant::now();
            let mut done_walking = false;
            {
                let _gate = self.gate();
                let reindex = self.reindexing();
                let mut conn = self.conn();
                let tx = conn.transaction()?;
                // The next rows in time order; prose and the devices not
                // eligible are walked past, never dropped.
                let rows: Vec<(String, String, i64, i64, String, i64, i64)> = {
                    let mut stmt = tx.prepare_cached(&pick)?;
                    let rows = stmt
                        .query_map(params![cursor.0, cursor.1, cursor.2, cursor.3, (pace.size * 4) as i64], |row| {
                            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?))
                        })?
                        .collect::<Result<_, _>>()?;
                    rows
                };
                self.held("cap.pick", started);
                if rows.is_empty() {
                    done_walking = true;
                }
                let mut floors: HashMap<String, i64> = HashMap::new();
                let mut taken = 0;
                {
                    let mut tool = tx.prepare_cached("DELETE FROM tools WHERE session_id = ?1 AND device_id = ?2 AND seq = ?3")?;
                    let mut event = tx.prepare_cached("DELETE FROM events WHERE session_id = ?1 AND device_id = ?2 AND seq = ?3")?;
                    for (session, device, seq, at, kind, event_len, doc_len) in &rows {
                        cursor = (*at, session.clone(), device.clone(), *seq);
                        if crate::is_prose(kind) || !eligible.contains(device) {
                            continue;
                        }
                        delete_docs(&tx, reindex, "session_id = ?1 AND device_id = ?2 AND seq = ?3", params![session, device, seq])?;
                        tool.execute(params![session, device, seq])?;
                        event.execute(params![session, device, seq])?;
                        estimated += (*event_len + 3 * *doc_len).max(0) as u64;
                        let floor = floors.entry(device.clone()).or_insert(*at);
                        *floor = (*floor).max(*at);
                        taken += 1;
                        if taken == pace.size {
                            break;
                        }
                    }
                }
                let mut held = self.floors.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                for (device, at) in floors {
                    let floor = held.entry(device.clone()).or_insert(at);
                    *floor = (*floor).max(at);
                    tx.execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)", params![format!("{FLOOR_KEY}{device}"), floor.to_string()])?;
                }
                tx.commit()?;
                dropped += taken;
            }
            self.held("cap", started);
            if done_walking {
                break;
            }
            pace.took(started);
        }
        Ok(dropped)
    }

    /// The cap's index (time order; a WITHOUT ROWID table's index carries
    /// the key after it, so it is time, session, device, seq), built once,
    /// under the write gate on a connection of its own so reads go on.
    fn ensure_at_index(&self) -> Result<(), Error> {
        let held: bool = self.conn().query_row("SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'index' AND name = 'events_at')", [], |row| row.get(0))?;
        if held {
            return Ok(());
        }
        let _gate = self.gate();
        let started = Instant::now();
        let sql = "CREATE INDEX IF NOT EXISTS events_at ON events (at)";
        match &self.path {
            Some(path) => connect(path)?.execute_batch(sql)?,
            None => self.conn().execute_batch(sql)?,
        }
        self.held("cap.index", started);
        Ok(())
    }

    fn has_table(&self, name: &str) -> Result<bool, Error> {
        self.conn().query_row("SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = ?1)", params![name], |row| row.get(0))
    }

    /// REINDEX begins: the new index beside the old one.
    fn begin_reindex(&self) -> Result<(), Error> {
        let _gate = self.gate();
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute_batch(
            "CREATE VIRTUAL TABLE IF NOT EXISTS docs_fts_new USING fts5(folded, content='docs', content_rowid='id', tokenize='trigram');",
        )?;
        tx.execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, '0')", params![REINDEX_KEY])?;
        tx.commit()?;
        *self.reindex.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(0);
        Ok(())
    }

    /// REINDEX: takes the docs into the new index in small steps, then puts
    /// it in the old one's place (one transaction on a connection of its
    /// own: reads go on). A kill leaves the cursor; the next pass goes on.
    fn build_index(&self, stop: &dyn Fn() -> bool) -> Result<(), Error> {
        let mut pace = Pace::new(256, 2048);
        while let Some(cursor) = self.reindexing() {
            if stop() {
                return Ok(());
            }
            let started = Instant::now();
            {
                let _gate = self.gate();
                let mut conn = self.conn();
                let last: i64 = conn.query_row("SELECT ifnull(max(id), 0) FROM doc_rows", [], |row| row.get(0))?;
                if cursor >= last {
                    drop(conn);
                    // The old index moves aside (a rename, no copy) and is
                    // emptied in small steps after ([`Self::drop_old_index`]).
                    let swap = "BEGIN IMMEDIATE; ALTER TABLE docs_fts RENAME TO docs_fts_old; ALTER TABLE docs_fts_new RENAME TO docs_fts; \
                                DELETE FROM meta WHERE key = 'maintenance.reindex'; COMMIT;";
                    match &self.path {
                        Some(path) => connect(path)?.execute_batch(swap)?,
                        None => self.conn().execute_batch(swap)?,
                    }
                    *self.reindex.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
                    self.held("reindex.swap", started);
                    return Ok(());
                }
                let next = cursor + pace.size as i64;
                let tx = conn.transaction()?;
                tx.execute("INSERT INTO docs_fts_new (rowid, folded) SELECT id, fold(text) FROM doc_rows WHERE id > ?1 AND id <= ?2", params![cursor, next])?;
                tx.execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)", params![REINDEX_KEY, next.to_string()])?;
                tx.commit()?;
                *self.reindex.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(next);
            }
            self.held("reindex", started);
            pace.took(started);
        }
        Ok(())
    }

    /// REINDEX, last: the old index (moved aside) emptied in small steps,
    /// then dropped. Nothing reads it any more.
    fn drop_old_index(&self, stop: &dyn Fn() -> bool) -> Result<(), Error> {
        let held: bool = self.conn().query_row("SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'docs_fts_old')", [], |row| row.get(0))?;
        if !held {
            return Ok(());
        }
        let mut pace = Pace::new(64, 512);
        loop {
            if stop() {
                return Ok(());
            }
            let started = Instant::now();
            let gone = {
                let _gate = self.gate();
                let conn = self.conn();
                // Its own shadow table: the index is never asked again.
                // Apple's SQLite guards shadow tables (defensive mode, on by default there).
                let guard = rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE;
                let was = conn.db_config(guard)?;
                conn.set_db_config(guard, false)?;
                let gone = conn.execute("DELETE FROM docs_fts_old_data WHERE id IN (SELECT id FROM docs_fts_old_data LIMIT ?1)", params![pace.size as i64]);
                conn.set_db_config(guard, was)?;
                gone?
            };
            self.held("reindex.drop", started);
            if gone == 0 {
                break;
            }
            pace.took(started);
        }
        let _gate = self.gate();
        self.conn().execute_batch("DROP TABLE docs_fts_old;")
    }

    /// ONE-TIME COMPACTION of a store from before (no auto-vacuum): turns
    /// incremental auto-vacuum on and drops the free pages, only with room
    /// for twice the live bytes (its copy and the WAL); without, it waits
    /// for a later pass. On connections of its own: reads go on, writes wait
    /// for it (the write gate).
    ///
    /// #ERR-59: never a plain VACUUM. That one builds its copy in SQLite's
    /// temp store, and Android's SQLite is compiled to keep it in MEMORY
    /// whatever the pragma says (`SQLITE_TEMP_STORE=3`): the whole store
    /// went to the native heap and the app died of it. The copy is a file
    /// beside the store instead ([`compact_through`]).
    ///
    /// A compaction that never came to its end (the app was killed, or it
    /// failed) is tried again only after [`COMPACT_AGAIN_MS`], so no start
    /// can run into the same end as the one before. One that `stop` ended is
    /// no such end: the next pass tries again.
    fn compact(&self, now_ms: i64, done: &mut Maintained, stop: &dyn Fn() -> bool) -> Result<(), Error> {
        let live = self.live_bytes()?;
        let Some(path) = self.path.clone() else {
            let _gate = self.gate();
            self.conn().execute_batch("PRAGMA auto_vacuum=INCREMENTAL; VACUUM;")?;
            done.compacted = true;
            return Ok(());
        };
        if let Some(began) = self.meta(COMPACT_BEGAN)?.and_then(|mark| mark.split('.').next()?.parse::<i64>().ok()) {
            if (began..began.saturating_add(COMPACT_AGAIN_MS)).contains(&now_ms) {
                return Ok(());
            }
        }
        if free_disk_bytes(&path).is_some_and(|free| free < 2 * live + DISK_MARGIN_BYTES) {
            done.waiting_for_room = true;
            return Ok(());
        }
        let copy = compact_copy(&path);
        let gate = self.gate();
        if self.auto_vacuum()? == 2 {
            // Another pass of this process just did it.
            return Ok(());
        }
        let started = Instant::now();
        let compacted = compact_through(&path, &copy, &format!("{now_ms}.{}", std::process::id()), &|| (), stop);
        remove_copy(&copy);
        drop(gate);
        match compacted {
            Err(err) if interrupted(&err) => {}
            Ok(true) => done.compacted = true,
            Ok(false) => done.waiting_for_room = true,
            Err(rusqlite::Error::SqliteFailure(err, _)) if matches!(err.code, rusqlite::ErrorCode::DiskFull | rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => {
                done.waiting_for_room = true;
            }
            Err(err) => return Err(err),
        }
        self.conn().execute("DELETE FROM meta WHERE key = ?1", params![COMPACT_BEGAN])?;
        self.held("compact", started);
        Ok(())
    }

    /// INCREMENTAL: hands the free pages back, a few MB at a time.
    fn vacuum_steps(&self, stop: &dyn Fn() -> bool) -> Result<(), Error> {
        if self.auto_vacuum()? != 2 {
            return Ok(());
        }
        let mut pace = Pace::new(256, VACUUM_STEP_PAGES as usize * 4);
        loop {
            if stop() {
                return Ok(());
            }
            let started = Instant::now();
            {
                let _gate = self.gate();
                let conn = self.conn();
                let (_, free, _) = pages(&conn)?;
                if free == 0 {
                    break;
                }
                conn.execute_batch(&format!("PRAGMA incremental_vacuum({});", pace.size))?;
            }
            self.held("vacuum", started);
            pace.took(started);
        }
        let _gate = self.gate();
        let _ = self.conn().execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        Ok(())
    }

    /// The messages stored without a body (their chat key was missing): the
    /// ones a catch-up tries to open again.
    pub fn locked_message_ids(&self) -> Result<Vec<String>, Error> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached("SELECT id FROM messages WHERE body IS NULL")?;
        let ids = stmt.query_map([], |row| row.get(0))?.collect();
        ids
    }

    /// #EXP-2138: every session the store holds rows of.
    pub fn session_ids(&self) -> Result<Vec<String>, Error> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT session_id FROM events UNION SELECT session_id FROM messages",
        )?;
        let ids = stmt.query_map([], |row| row.get(0))?.collect();
        ids
    }

    /// #EXP-2138: whether the store holds rows of the session.
    pub fn names(&self, id: &str) -> Result<bool, Error> {
        self.conn().query_row(
            "SELECT EXISTS (SELECT 1 FROM events WHERE session_id = ?1) OR EXISTS (SELECT 1 FROM messages WHERE session_id = ?1)",
            params![id],
            |row| row.get(0),
        )
    }

    /// #EXP-2138 (held-gone.json REMOVED): everything of one session
    /// that was deleted or is not readable any more:
    /// its messages, events, docs, tools and bookkeeping. A root's children
    /// are sessions of their own.
    pub fn forget_session(&self, session_id: &str) -> Result<(), Error> {
        let _gate = self.gate();
        let reindex = self.reindexing();
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        delete_docs(&tx, reindex, "session_id = ?1", params![session_id])?;
        for table in ["events", "tools", "messages"] {
            tx.execute(&format!("DELETE FROM {table} WHERE session_id = ?1"), params![session_id])?;
        }
        let complete = complete_key(session_id, "");
        tx.execute(
            "DELETE FROM meta WHERE key = ?1 OR substr(key, 1, ?2) = ?3",
            params![format!("journal.{session_id}"), complete.len() as i64, complete],
        )?;
        tx.commit()
    }

    /// A value of the store's own bookkeeping (catch-up watermarks).
    pub fn meta(&self, key: &str) -> Result<Option<String>, Error> {
        self.conn().query_row("SELECT value FROM meta WHERE key = ?1", params![key], |row| row.get(0)).optional()
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<(), Error> {
        let _gate = self.gate();
        self.conn().execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)", params![key, value]).map(|_| ())
    }

    // -- #EDE-108 S2 CATCH-UP (`catchUp` in the fixture) ---------------------

    /// How far this store holds every event of `session_id` on `device_id`
    /// (`completeTo`; `None` = not known complete anywhere).
    pub fn complete_to(&self, session_id: &str, device_id: &str) -> Result<Option<u64>, Error> {
        Ok(self.meta(&complete_key(session_id, device_id))?.and_then(|value| value.parse().ok()))
    }

    pub fn set_complete_to(&self, session_id: &str, device_id: &str, seq: u64) -> Result<(), Error> {
        self.set_meta(&complete_key(session_id, device_id), &seq.to_string())
    }

    /// The asker's `have`: the runs of seqs it holds above `after_seq`, the
    /// lowest `max`.
    pub fn have_runs(&self, session_id: &str, device_id: &str, after_seq: Option<u64>, max: usize) -> Result<Vec<SeqRun>, Error> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached("SELECT seq FROM events WHERE session_id = ?1 AND device_id = ?2 AND seq > ?3 ORDER BY seq")?;
        let after = after_seq.map_or(-1, |seq| seq as i64);
        let mut rows = stmt.query(params![session_id, device_id, after])?;
        let mut runs: Vec<SeqRun> = Vec::new();
        while let Some(row) = rows.next()? {
            let seq = row.get::<_, i64>(0)? as u64;
            if let Some(last) = runs.last_mut().filter(|last| last[1] + 1 == seq) {
                last[1] = seq;
            } else if runs.len() == max {
                break;
            } else {
                runs.push([seq, seq]);
            }
        }
        Ok(runs)
    }

    /// THE HOLDER's page off this store (`fullTo` = its own `completeTo`):
    /// the answer and the events it takes, in seq order.
    pub fn answer_page(&self, session_id: &str, device_id: &str, ask: &Ask) -> Result<(Answer, Vec<StoredEvent>), Error> {
        let full_to = self.complete_to(session_id, device_id)?;
        let conn = self.conn();
        let last: Option<i64> = conn.query_row(
            "SELECT max(seq) FROM events WHERE session_id = ?1 AND device_id = ?2",
            params![session_id, device_id],
            |row| row.get(0),
        )?;
        let mut sql = String::from(
            "SELECT root_id, seq, stored_at, event FROM events WHERE session_id = ?1 AND device_id = ?2 AND seq > ?3",
        );
        for [from, to] in &ask.have {
            sql.push_str(&format!(" AND seq NOT BETWEEN {from} AND {to}"));
        }
        if let Some(min_at) = ask.min_at {
            sql.push_str(&format!(" AND (kind IN ('user_message', 'narration') OR at >= {min_at})"));
        }
        sql.push_str(" ORDER BY seq LIMIT ?4");
        let after = ask.after_seq.map_or(-1, |seq| seq as i64);
        let limit = ask.limit();
        let mut stmt = conn.prepare(&sql)?;
        let events: Vec<StoredEvent> = stmt
            .query_map(params![session_id, device_id, after, limit as i64], |row| {
                let json: String = row.get(3)?;
                Ok(StoredEvent {
                    root_id: row.get(0)?,
                    session_id: session_id.to_string(),
                    device_id: device_id.to_string(),
                    seq: row.get::<_, i64>(1)? as u64,
                    stored_at: row.get(2)?,
                    event: serde_json::from_str(&json).unwrap_or_default(),
                })
            })?
            .collect::<Result<_, _>>()?;
        let seqs = events.iter().map(|event| event.seq).collect();
        Ok((catchup::finish(seqs, limit, last.map(|seq| seq as u64), full_to, ask), events))
    }
}

fn complete_key(session_id: &str, device_id: &str) -> String {
    format!("catchup.complete.{session_id}.{device_id}")
}

fn insert_doc(tx: &rusqlite::Transaction<'_>, doc: &Doc, reindex: Option<i64>) -> Result<(), Error> {
    let folded = text::folded(&doc.text);
    tx.prepare_cached(
        "INSERT INTO doc_rows (root_id, session_id, device_id, kind, at, seq, tool_id, message_id, text, folded) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, '')",
    )?
    .execute(params![
        doc.root_id,
        doc.session_id,
        doc.device_id,
        doc.kind.as_str(),
        doc.at,
        doc.seq.map(|seq| seq as i64),
        doc.tool_id,
        doc.message_id,
        doc.text
    ])?;
    let id = tx.last_insert_rowid();
    tx.prepare_cached("INSERT INTO docs_fts (rowid, folded) VALUES (?1, ?2)")?.execute(params![id, folded])?;
    // REINDEX: the walk takes every id above its cursor; one at or below it
    // (an id used again) goes into the new index here.
    if reindex.is_some_and(|cursor| id <= cursor) {
        tx.prepare_cached("INSERT INTO docs_fts_new (rowid, folded) VALUES (?1, ?2)")?.execute(params![id, folded])?;
    }
    Ok(())
}

/// Removes the docs `filter` selects, from the index first (an external
/// content table forgets a row only when told its old value).
fn delete_docs(tx: &rusqlite::Transaction<'_>, reindex: Option<i64>, filter: &str, args: impl rusqlite::Params + Clone) -> Result<(), Error> {
    match reindex {
        // REINDEX: the old index is no longer told (it is dropped whole);
        // the new one forgets what it took already.
        Some(cursor) => {
            tx.execute(
                &format!("INSERT INTO docs_fts_new (docs_fts_new, rowid, folded) SELECT 'delete', id, fold(text) FROM doc_rows WHERE ({filter}) AND id <= {cursor}"),
                args.clone(),
            )?;
        }
        None => {
            tx.execute(
                &format!("INSERT INTO docs_fts (docs_fts, rowid, folded) SELECT 'delete', id, fold(text) FROM doc_rows WHERE {filter}"),
                args.clone(),
            )?;
        }
    }
    tx.execute(&format!("DELETE FROM doc_rows WHERE {filter}"), args)?;
    Ok(())
}

/// A connection to the store's file, set up like every other: `fold()`,
/// WAL, incremental auto-vacuum (taking effect on a new file; an older one
/// converts by [`SqliteStore::maintain`]'s compaction), a WAL truncated back
/// after a big step.
fn connect(path: &Path) -> Result<Connection, Error> {
    let conn = Connection::open(path)?;
    register_fold(&conn)?;
    conn.execute_batch(
        "PRAGMA auto_vacuum=INCREMENTAL; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000; PRAGMA journal_size_limit=67108864;",
    )?;
    Ok(conn)
}

/// Where a compaction builds its copy: beside the store, so it is as
/// protected and goes with a sign-out ([`crate::leave::DESKTOP_STORE_FILES`]).
fn compact_copy(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push("-compact");
    PathBuf::from(name)
}

/// While it lives, `stop` is asked every few thousand steps of whatever runs
/// on the connection; true ends the statement with `SQLITE_INTERRUPT`.
struct Stopping<'s> {
    db: *mut rusqlite::ffi::sqlite3,
    _stop: Box<&'s dyn Fn() -> bool>,
}

impl<'s> Stopping<'s> {
    fn on(conn: &Connection, stop: &'s dyn Fn() -> bool) -> Self {
        unsafe extern "C" fn ask(stop: *mut std::ffi::c_void) -> std::ffi::c_int {
            // SAFETY: the box `Stopping` keeps until the handler is gone.
            let stop = unsafe { &*stop.cast::<&dyn Fn() -> bool>() };
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(stop)).unwrap_or(true).into()
        }
        let stop = Box::new(stop);
        let arg = std::ptr::from_ref(&*stop).cast_mut().cast();
        // SAFETY: the connection's own handle; its callers hold the connection
        // for as long as this lives, and `drop` takes the handler off.
        let db = unsafe { conn.handle() };
        unsafe { rusqlite::ffi::sqlite3_progress_handler(db, 10_000, Some(ask), arg) };
        Self { db, _stop: stop }
    }
}

impl Drop for Stopping<'_> {
    fn drop(&mut self) {
        // SAFETY: see `on`.
        unsafe { rusqlite::ffi::sqlite3_progress_handler(self.db, 0, None, std::ptr::null_mut()) };
    }
}

fn interrupted(err: &Error) -> bool {
    matches!(err, Error::SqliteFailure(err, _) if err.code == rusqlite::ErrorCode::OperationInterrupted)
}

/// `None` = ended by [`Stopping`].
fn unless_stopped<T>(done: Result<T, Error>) -> Result<Option<T>, Error> {
    match done {
        Ok(done) => Ok(Some(done)),
        Err(err) if interrupted(&err) => Ok(None),
        Err(err) => Err(err),
    }
}

/// Removes the copy (also one a killed compaction left) and its journal.
fn remove_copy(copy: &Path) {
    let _ = std::fs::remove_file(copy);
    let mut journal = copy.as_os_str().to_owned();
    journal.push("-journal");
    let _ = std::fs::remove_file(PathBuf::from(journal));
}

/// Writes the store at `path` compacted (incremental auto-vacuum) to `copy`,
/// then takes the copy's pages back into the store in ONE transaction: cut
/// short at any point (killed, the disk full) the store stays as it was.
/// Page caches aside, nothing is held in memory. `false` = another process
/// wrote to the store meanwhile (its write is not in the copy) or holds it:
/// nothing changed, a later pass tries again. `copied` runs once the copy is
/// written (the tests write to the store there). `mark` is noted in the store
/// as [`COMPACT_BEGAN`]; the caller clears it at a clean end. `stop` ends it
/// at any point with `SQLITE_INTERRUPT`.
fn compact_through(path: &Path, copy: &Path, mark: &str, copied: &dyn Fn(), stop: &dyn Fn() -> bool) -> Result<bool, Error> {
    let mut store = connect(path)?;
    store.execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)", params![COMPACT_BEGAN, mark])?;
    // `data_version` moves when ANOTHER connection commits.
    let watch = connect(path)?;
    let version = || watch.query_row("PRAGMA data_version", [], |row| row.get::<_, i64>(0));
    let before = version()?;
    // An empty file is a fine target, so the copy is the user's only from
    // its first byte on (it holds the bodies opened). Apple's SQLite (iOS,
    // not `bundled`) refuses any file that exists, an empty one too; there
    // the app's sandbox and the directory's protection keep the copy.
    #[cfg(feature = "bundled")]
    {
        let mut create = std::fs::OpenOptions::new();
        create.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut create, 0o600);
        create.open(copy).map_err(|_| cannot_open(copy))?;
    }
    let target = copy.to_str().ok_or_else(|| cannot_open(copy))?;
    let stopping = Stopping::on(&store, stop);
    store.execute("VACUUM INTO ?1", params![target])?;
    drop(stopping);
    copied();
    {
        // Only ever the copy made here: complete, and with this mark in it (another
        // process may have removed it, or put its own in its place).
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let compact = Connection::open_with_flags(copy, flags)?;
        let held: String = compact.query_row("SELECT value FROM meta WHERE key = ?1", params![COMPACT_BEGAN], |row| row.get(0))?;
        if held != mark {
            return Ok(false);
        }
        let back = Backup::new(&compact, &mut store)?;
        // The first step takes the store's write lock: from here on nobody
        // else writes, so what `watch` sees now is all there was.
        if !matches!(back.step(1)?, StepResult::More | StepResult::Done) || version()? != before {
            return Ok(false);
        }
        // Dropped before its last step, the backup rolls the store back.
        loop {
            if stop() {
                return Err(Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_INTERRUPT), None));
            }
            match back.step(BACKUP_STEP_PAGES)? {
                StepResult::Done => break,
                StepResult::More => {}
                _ => return Ok(false),
            }
        }
    }
    drop(watch);
    let _ = store.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    Ok(true)
}

fn cannot_open(path: &Path) -> Error {
    Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN), Some(format!("cannot create {}", path.display())))
}

/// `fold(text)`: the folded form the index holds ([`text::folded`]).
fn register_fold(conn: &Connection) -> Result<(), Error> {
    conn.create_scalar_function("fold", 1, FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC, |ctx| {
        Ok(ctx.get::<Option<String>>(0)?.map(|text| text::folded(&text)))
    })
}

fn read_floors(conn: &Connection) -> Result<HashMap<String, i64>, Error> {
    let mut stmt = conn.prepare("SELECT key, value FROM meta WHERE substr(key, 1, ?1) = ?2")?;
    let rows = stmt.query_map(params![FLOOR_KEY.len() as i64, FLOOR_KEY], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
    let mut floors = HashMap::new();
    for row in rows {
        let (key, value) = row?;
        if let Ok(at) = value.parse() {
            floors.insert(key[FLOOR_KEY.len()..].to_string(), at);
        }
    }
    Ok(floors)
}

/// (page_count, freelist_count, page_size).
fn pages(conn: &Connection) -> Result<(u64, u64, u64), Error> {
    let get = |pragma: &str| conn.query_row(&format!("PRAGMA {pragma}"), [], |row| row.get::<_, i64>(0)).map(|n| n.max(0) as u64);
    Ok((get("page_count")?, get("freelist_count")?, get("page_size")?))
}

/// The free bytes of the disk holding `path` (`None` = unknown).
fn free_disk_bytes(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let dir = path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        // SAFETY: statvfs fills a zeroed struct of its own type.
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut stat) } != 0 {
            return None;
        }
        #[allow(clippy::unnecessary_cast)]
        Some(stat.f_bavail as u64 * stat.f_frsize as u64)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// #EDE-120 SIGN-OUT: deletes `account`'s store files under `data_dir`
/// (`accounts/<account>/chat-store.sqlite` and its `-wal`/`-shm`/`-journal`,
/// picked by [`crate::leave::plan`]: never the account's sync store, never
/// another account's). Call it only after the store is closed. Returns the
/// files that are gone; one that would not go is left (logged by the caller).
pub fn delete_account_store(data_dir: &Path, account: &str) -> Result<Vec<PathBuf>, (Vec<PathBuf>, std::io::Error)> {
    if !crate::leave::safe_account(account) {
        return Ok(Vec::new());
    }
    let dir = data_dir.join("accounts").join(account);
    let files: Vec<String> = match std::fs::read_dir(&dir) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .map(|name| format!("accounts/{account}/{name}"))
            .collect(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err((Vec::new(), err)),
    };
    let plan = crate::leave::plan(crate::leave::LeaveReason::SignOut, account, &files);
    let mut gone = Vec::new();
    let mut failed = None;
    for relative in plan.delete {
        let path = relative.split('/').fold(data_dir.to_path_buf(), |path, part| path.join(part));
        match std::fs::remove_file(&path) {
            Ok(()) => gone.push(path),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => failed = Some(err),
        }
    }
    match failed {
        Some(err) => Err((gone, err)),
        None => Ok(gone),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{from, spec};
    use serde_json::json;

    /// #EXP-2138: a deleted session leaves nothing behind, search included;
    /// the rest of its tree and the other chats stay.
    #[test]
    fn a_deleted_session_is_forgotten_whole() {
        let event = |session: &str, seq: u64, event: serde_json::Value| StoredEvent {
            root_id: "r".into(),
            session_id: session.into(),
            device_id: "d".into(),
            seq,
            stored_at: 1,
            event,
        };
        let message = |id: &str, session: &str| StoredMessage {
            id: id.into(),
            root_id: "r".into(),
            session_id: session.into(),
            author_kind: "user".into(),
            body: Some(format!("wombat in {session}")),
            created_at: 1,
        };
        let store = SqliteStore::open_in_memory().unwrap();
        for session in ["r", "s"] {
            store
                .put_events(&[
                    event(session, 1, json!({"kind": "narration", "text": "a wombat"})),
                    event(session, 2, json!({"kind": "tool", "name": "Bash", "id": "t1", "detail": "wombat"})),
                ])
                .unwrap();
            store.put_messages(&[message(&format!("m-{session}"), session)]).unwrap();
            store.set_complete_to(session, "d", 2).unwrap();
            store.set_meta(&format!("journal.{session}"), "1:1").unwrap();
        }
        let before = store.search_chat("r", "wombat", 50).unwrap().total;
        assert_eq!(store.session_ids().unwrap(), vec!["r".to_string(), "s".to_string()]);
        store.forget_session("s").unwrap();
        assert_eq!(store.session_ids().unwrap(), vec!["r".to_string()]);
        assert!(!store.names("s").unwrap() && store.names("r").unwrap());
        assert_eq!(store.search_chat("r", "wombat", 50).unwrap().total * 2, before);
        assert_eq!((store.complete_to("s", "d").unwrap(), store.meta("journal.s").unwrap()), (None, None));
        assert_eq!((store.complete_to("r", "d").unwrap(), store.meta("journal.r").unwrap().is_some()), (Some(2), true));
        let left: i64 = store.conn().query_row("SELECT (SELECT count(*) FROM tools WHERE session_id = 's') + (SELECT count(*) FROM docs WHERE session_id = 's')", [], |row| row.get(0)).unwrap();
        assert_eq!(left, 0);
        store.conn().execute("INSERT INTO docs_fts (docs_fts) VALUES ('integrity-check')", []).unwrap();
    }

    fn store_of(events: &[StoredEvent], messages: &[StoredMessage]) -> SqliteStore {
        let store = SqliteStore::open_in_memory().unwrap();
        store.put_events(events).unwrap();
        store.put_messages(messages).unwrap();
        store
    }

    /// The fixture's search cases, answered by the adapter.
    #[test]
    fn search_cases() {
        let f = spec();
        let events: Vec<StoredEvent> = from(&f["search"]["state"]["events"]);
        let messages: Vec<StoredMessage> = from(&f["search"]["state"]["messages"]);
        let store = store_of(&events, &messages);
        for case in f["search"]["chatCases"].as_array().unwrap() {
            let got = store.search_chat(case["rootId"].as_str().unwrap(), case["query"].as_str().unwrap(), case["limit"].as_u64().unwrap() as usize).unwrap();
            assert_eq!(serde_json::to_value(got).unwrap(), case["expect"], "{}", case["name"]);
        }
        for case in f["search"]["allCases"].as_array().unwrap() {
            let got = store.search_all(case["query"].as_str().unwrap(), case["limit"].as_u64().unwrap() as usize).unwrap();
            assert_eq!(serde_json::to_value(got).unwrap(), case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn ingest_cases() {
        for case in spec()["ingest"]["cases"].as_array().unwrap() {
            let store = SqliteStore::open_in_memory().unwrap();
            for batch in case["batches"].as_array().unwrap() {
                if let Some(events) = batch.get("events") {
                    store.put_events(&from::<Vec<StoredEvent>>(events)).unwrap();
                }
                if let Some(messages) = batch.get("messages") {
                    store.put_messages(&from::<Vec<StoredMessage>>(messages)).unwrap();
                }
            }
            let conn_events = |device| store.read_events("s1", device, None, None).unwrap();
            let events: Vec<StoredEvent> = conn_events("d1").into_iter().chain(conn_events("d2")).collect();
            let conn = store.conn();
            let messages: Vec<Value> = conn
                .prepare("SELECT id, body FROM messages ORDER BY id")
                .unwrap()
                .query_map([], |row| Ok(json!({ "id": row.get::<_, String>(0)?, "body": row.get::<_, Option<String>>(1)? })))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            let got = json!({
                "events": events.iter().map(|e| json!({ "sessionId": e.session_id, "deviceId": e.device_id, "seq": e.seq, "text": e.event.get("text") })).collect::<Vec<_>>(),
                "messages": messages,
            });
            assert_eq!(got, case["expect"], "{}", case["name"]);
        }
    }

    use serde_json::Value;

    #[test]
    fn retention_cases() {
        let f = spec();
        let events: Vec<StoredEvent> = from(&f["retention"]["events"]);
        for case in f["retention"]["cases"].as_array().unwrap() {
            let store = store_of(&events, &[]);
            store.apply_retention(case["now"].as_i64().unwrap(), case["windowDays"].as_u64().map(|d| d as u32)).unwrap();
            let kept: Vec<u64> = store.read_events("s1", "d1", None, None).unwrap().iter().map(|e| e.seq).collect();
            assert_eq!(json!(kept), case["expect"], "{}", case["name"]);
            // The index forgot what went: the old output is not found any more.
            let found = store.search_chat("r1", "old output", 50).unwrap().total;
            assert_eq!(found, usize::from(kept.contains(&3)), "{}", case["name"]);
        }
    }

    /// A re-synced message (opened once its key arrived) is found, the stale
    /// doc is not; short queries narrow through `instr`.
    #[test]
    fn messages_reindex_and_short_queries() {
        let store = SqliteStore::open_in_memory().unwrap();
        let sealed = StoredMessage {
            id: "m1".into(),
            root_id: "r1".into(),
            session_id: "s1".into(),
            author_kind: "agent".into(),
            body: Some("first draft".into()),
            created_at: 1,
        };
        store.put_messages([&sealed]).unwrap();
        let opened = StoredMessage { body: Some("Ok, fixed".into()), ..sealed };
        store.put_messages([&opened]).unwrap();
        assert_eq!(store.search_chat("r1", "draft", 10).unwrap().total, 0);
        assert_eq!(store.search_chat("r1", "ok", 10).unwrap().total, 1);
        assert!(store.locked_message_ids().unwrap().is_empty());
        store.put_messages([&StoredMessage { id: "m2".into(), body: None, ..opened.clone() }]).unwrap();
        assert_eq!(store.locked_message_ids().unwrap(), ["m2"]);
        assert_eq!(store.search_all("\"", 10).unwrap().total, 0);
        assert_eq!(store.search_all("fixed\"", 10).unwrap().total, 0);
    }

    #[test]
    fn spans_and_pages() {
        let events: Vec<StoredEvent> = (1..=10)
            .map(|seq| StoredEvent {
                root_id: "r".into(),
                session_id: "s".into(),
                device_id: "d".into(),
                seq,
                stored_at: 0,
                event: json!({ "kind": "narration", "text": format!("n{seq}") }),
            })
            .collect();
        let store = store_of(&events, &[]);
        assert_eq!(store.span("s", "d").unwrap(), Some(Span { first_seq: 1, last_seq: 10, count: 10 }));
        assert_eq!(store.span("s", "other").unwrap(), None);
        let page: Vec<u64> = store.read_events("s", "d", Some(8), Some(3)).unwrap().iter().map(|e| e.seq).collect();
        assert_eq!(page, [5, 6, 7]);
        assert_eq!(store.put_events(&events).unwrap(), 0);
    }

    /// #EDE-108: the fixture's catch-up answers, off the store (its
    /// `completeTo` = the case's `fullTo`), and the asker's runs.
    #[test]
    fn catch_up_answer_cases() {
        for case in spec()["catchUp"]["answerCases"].as_array().unwrap() {
            let events: Vec<StoredEvent> = crate::catchup::tests::case_events(case)
                .into_iter()
                .map(|(seq, kind, at)| StoredEvent {
                    root_id: "r".into(),
                    session_id: "s".into(),
                    device_id: "d".into(),
                    seq,
                    stored_at: at,
                    event: json!({ "kind": kind, "at": at, "text": "x" }),
                })
                .collect();
            let store = store_of(&events, &[]);
            if let Some(full) = case["fullTo"].as_u64() {
                store.set_complete_to("s", "d", full).unwrap();
            }
            let ask: Ask = from(&case["ask"]);
            let (answer, taken) = store.answer_page("s", "d", &ask).unwrap();
            assert_eq!(serde_json::to_value(&answer).unwrap(), case["expect"], "{}", case["name"]);
            assert_eq!(taken.iter().map(|e| e.seq).collect::<Vec<_>>(), answer.seqs, "{}", case["name"]);
        }
        for case in spec()["catchUp"]["haveRunsCases"].as_array().unwrap() {
            let seqs: Vec<u64> = from(&case["seqs"]);
            let events: Vec<StoredEvent> = seqs
                .iter()
                .map(|seq| StoredEvent { root_id: "r".into(), session_id: "s".into(), device_id: "d".into(), seq: *seq, stored_at: 0, event: json!({ "kind": "narration" }) })
                .collect();
            let store = store_of(&events, &[]);
            let got = store.have_runs("s", "d", from(&case["afterSeq"]), from(&case["max"])).unwrap();
            assert_eq!(json!(got), case["expect"], "{}", case["name"]);
        }
    }

    /// On disk the store is the user's only.
    #[cfg(unix)]
    #[test]
    fn the_file_is_user_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("chat-store-{}-{}", std::process::id(), line!()));
        let path = dir.join("chat-store.sqlite");
        let store = SqliteStore::open(&path).unwrap();
        store.set_meta("k", "v").unwrap();
        assert_eq!(store.meta("k").unwrap().as_deref(), Some("v"));
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// OPEN, bounded: the tail cut off the bounded read equals the cut off
    /// every stored event, less only the slots a later one of their kind
    /// supersedes.
    #[test]
    fn the_bounded_open_read_cuts_the_same_tail() {
        let store = SqliteStore::open_in_memory().unwrap();
        let mut events = Vec::new();
        for seq in 0..3000u64 {
            let event = match seq % 7 {
                0 => json!({ "kind": "tool", "id": format!("t{seq}"), "name": "Bash" }),
                1 => json!({ "kind": "tool_update", "id": format!("t{}", seq.saturating_sub(if seq % 70 == 1 { 351 } else { 1 })), "output": "ok" }),
                2 => json!({ "kind": "turn", "state": format!("s{seq}") }),
                3 if seq % 21 == 3 => json!({ "kind": "workflow", "id": format!("w{}", seq % 2), "state": seq }),
                4 if seq % 500 == 4 => json!({ "kind": "question", "id": format!("q{seq}"), "text": "?", "options": [] }),
                _ => json!({ "kind": "narration", "text": format!("n{seq}") }),
            };
            events.push(StoredEvent { root_id: "r".into(), session_id: "s".into(), device_id: "d".into(), seq, stored_at: 0, event });
        }
        store.put_events(&events).unwrap();
        for tail in [5, 100, 500, 5000] {
            let full = store.read_events("s", "d", None, None).unwrap();
            let refs: Vec<&Value> = full.iter().map(|event| &event.event).collect();
            let (kept, _) = crate::open::replay_tail(&refs, tail);
            let latest_slot = |ix: usize| {
                let event = &full[ix].event;
                !crate::open::is_state_slot(event)
                    || !full[ix + 1..].iter().any(|later| later.event["kind"] == event["kind"] && later.event.get("id") == event.get("id"))
            };
            let want: Vec<u64> = kept.iter().map(|ix| full[*ix].seq).collect();
            let bounded = store.read_open("s", "d", tail).unwrap();
            let refs: Vec<&Value> = bounded.iter().map(|event| &event.event).collect();
            let (got, _) = crate::open::replay_tail(&refs, tail);
            let got: Vec<u64> = got.into_iter().map(|ix| bounded[ix].seq).collect();
            // Every kept log row and every latest slot; nothing the full cut does not keep.
            assert!(got.iter().all(|seq| want.contains(seq)), "tail {tail}");
            for (ix, seq) in kept.iter().map(|ix| (*ix, full[*ix].seq)) {
                if latest_slot(ix) {
                    assert!(got.contains(&seq), "tail {tail}: seq {seq} missing");
                }
            }
            assert!(bounded.len() <= full.len());
        }
    }

    /// #EDE-120: a deliberate sign-out deletes the account's store, its WAL
    /// and SHM, and nothing else: not its sync store, not another account's.
    #[test]
    fn sign_out_deletes_only_the_accounts_store() {
        let data_dir = std::env::temp_dir().join(format!("chat-store-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&data_dir);
        let store = SqliteStore::open(&data_dir.join("accounts/u1/chat-store.sqlite")).unwrap();
        store.set_meta("k", "v").unwrap();
        let other = SqliteStore::open(&data_dir.join("accounts/u10/chat-store.sqlite")).unwrap();
        other.set_meta("k", "v").unwrap();
        std::fs::write(data_dir.join("accounts/u1/sync.sqlite"), b"sync").unwrap();
        assert!(data_dir.join("accounts/u1/chat-store.sqlite-wal").exists());
        drop(store);
        // The WAL/SHM a closed store left (a crash leaves them behind too).
        std::fs::write(data_dir.join("accounts/u1/chat-store.sqlite-wal"), b"").unwrap();
        std::fs::write(data_dir.join("accounts/u1/chat-store.sqlite-shm"), b"").unwrap();
        let mut gone = delete_account_store(&data_dir, "u1").unwrap();
        gone.sort();
        let expect: Vec<PathBuf> = ["chat-store.sqlite", "chat-store.sqlite-shm", "chat-store.sqlite-wal"]
            .iter()
            .map(|name| data_dir.join("accounts/u1").join(name))
            .collect();
        assert_eq!(gone, expect);
        assert!(data_dir.join("accounts/u1/sync.sqlite").exists());
        assert!(data_dir.join("accounts/u10/chat-store.sqlite").exists());
        assert_eq!(other.meta("k").unwrap().as_deref(), Some("v"));
        // Nothing there (or no such account) is not an error.
        assert_eq!(delete_account_store(&data_dir, "u1").unwrap(), Vec::<PathBuf>::new());
        assert_eq!(delete_account_store(&data_dir, "nobody").unwrap(), Vec::<PathBuf>::new());
        assert_eq!(delete_account_store(&data_dir, "../u10").unwrap(), Vec::<PathBuf>::new());
        drop(other);
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    /// #EDE-120 follow-up: a REAL desktop account dir (`<host>--<userId>`,
    /// api `account_id_for`, dots in the host) is deleted too. The first test
    /// above used bare ids (`u1`) that never occur in production, so the
    /// dot-rejecting rule passed it while no real sign-out deleted anything.
    #[test]
    fn delete_account_store_takes_a_real_shaped_account_dir() {
        let data_dir = std::env::temp_dir().join(format!("chat-store-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&data_dir);
        for account in ["app.exponential.at--8Jk3xQ2Lm9", "localhost-3000--u1"] {
            let store = SqliteStore::open(&data_dir.join("accounts").join(account).join("chat-store.sqlite")).unwrap();
            store.set_meta("k", "v").unwrap();
            drop(store);
            let gone = delete_account_store(&data_dir, account).unwrap();
            assert!(!gone.is_empty(), "{account}");
            assert!(!data_dir.join("accounts").join(account).join("chat-store.sqlite").exists(), "{account}");
        }
        assert_eq!(delete_account_store(&data_dir, "..").unwrap(), Vec::<PathBuf>::new());
        assert_eq!(delete_account_store(&data_dir, ".").unwrap(), Vec::<PathBuf>::new());
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    /// The schema of a store from before #EXP-2803 (docs kept twice).
    const OLD_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS events (
    session_id TEXT NOT NULL,
    device_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    root_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    at INTEGER NOT NULL,
    stored_at INTEGER NOT NULL,
    event TEXT NOT NULL,
    PRIMARY KEY (session_id, device_id, seq)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS events_root ON events (root_id);
-- OPEN, bounded (`read_open`): the latest state slot of each kind by seek.
CREATE INDEX IF NOT EXISTS events_kind ON events (session_id, device_id, kind, seq);
CREATE TABLE IF NOT EXISTS tools (
    session_id TEXT NOT NULL,
    device_id TEXT NOT NULL,
    tool_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    PRIMARY KEY (session_id, device_id, tool_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS messages (
    id TEXT PRIMARY KEY,
    root_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    author_kind TEXT NOT NULL,
    body TEXT,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS messages_root ON messages (root_id);
CREATE TABLE IF NOT EXISTS docs (
    id INTEGER PRIMARY KEY,
    root_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    device_id TEXT,
    kind TEXT NOT NULL,
    at INTEGER NOT NULL,
    seq INTEGER,
    tool_id TEXT,
    message_id TEXT,
    text TEXT NOT NULL,
    folded TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS docs_event ON docs (session_id, device_id, seq);
CREATE INDEX IF NOT EXISTS docs_message ON docs (message_id);
CREATE INDEX IF NOT EXISTS docs_root ON docs (root_id);
CREATE VIRTUAL TABLE IF NOT EXISTS docs_fts USING fts5(folded, content='docs', content_rowid='id', tokenize='trigram');
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
"#;

    fn temp_store_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("chat-store-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Generated chats: per session prose, tool steps with output, and a
    /// big `diff` snapshot after every tool.
    fn generated(session: &str, device: &str, at: i64, steps: u64, output: usize) -> Vec<StoredEvent> {
        let mut out = Vec::new();
        let mut seq = 0;
        let mut push = |event: Value| {
            seq += 1;
            out.push(StoredEvent { root_id: format!("root-{session}"), session_id: session.into(), device_id: device.into(), seq, stored_at: at, event });
        };
        push(json!({ "kind": "user_message", "text": format!("please fix the wombat in {session}"), "at": at }));
        for step in 0..steps {
            let at = at + step as i64;
            push(json!({ "kind": "tool", "name": "Bash", "id": format!("t{step}"), "detail": format!("cargo test {step}"), "at": at }));
            let body: String = (0..output).map(|i| char::from(b'a' + ((i as u64 * 7 + step) % 26) as u8)).collect();
            push(json!({ "kind": "tool_update", "id": format!("t{step}"), "status": "completed", "output": format!("step {step} of {session}: {body}"), "at": at }));
            push(json!({ "kind": "diff", "text": format!("diff {step}"), "files": body.repeat(8), "at": at }));
            push(json!({ "kind": "usage", "used": step, "at": at }));
        }
        push(json!({ "kind": "narration", "text": format!("Fixed the wombat in {session}."), "at": at + steps as i64 }));
        out
    }

    /// Writes `events` the way a store from before did: every slot kept,
    /// each doc's text twice, no auto-vacuum.
    fn write_old_store(path: &Path, events: &[StoredEvent]) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
        conn.execute_batch(OLD_SCHEMA).unwrap();
        conn.execute_batch("BEGIN;").unwrap();
        for event in events {
            conn.execute(
                "INSERT OR IGNORE INTO events (session_id, device_id, seq, root_id, kind, at, stored_at, event) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![event.session_id, event.device_id, event.seq as i64, event.root_id, event.kind(), event.at(), event.stored_at, event.event.to_string()],
            )
            .unwrap();
            if let Some(id) = event.tool_id() {
                conn.execute(
                    "INSERT INTO tools (session_id, device_id, tool_id, seq) VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING",
                    params![event.session_id, event.device_id, id, event.seq as i64],
                )
                .unwrap();
            }
            if let Some(doc) = docs_of_event(event) {
                let folded = text::folded(&doc.text);
                conn.execute(
                    "INSERT INTO docs (root_id, session_id, device_id, kind, at, seq, tool_id, message_id, text, folded) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![doc.root_id, doc.session_id, doc.device_id, doc.kind.as_str(), doc.at, doc.seq.map(|seq| seq as i64), doc.tool_id, doc.message_id, doc.text, folded],
                )
                .unwrap();
                conn.execute("INSERT INTO docs_fts (rowid, folded) VALUES (last_insert_rowid(), ?1)", params![folded]).unwrap();
            }
        }
        conn.execute_batch("COMMIT; PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    }

    fn file_len(path: &Path) -> u64 {
        std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
            + std::fs::metadata(path.with_extension("sqlite-wal")).map(|meta| meta.len()).unwrap_or(0)
    }

    fn integrity(store: &SqliteStore) {
        let conn = store.conn();
        let ok: String = conn.query_row("PRAGMA integrity_check", [], |row| row.get(0)).unwrap();
        assert_eq!(ok, "ok");
        conn.execute("INSERT INTO docs_fts (docs_fts) VALUES ('integrity-check')", []).unwrap();
    }

    /// #EXP-2803: a LARGE STORE FROM BEFORE shrinks after the update: the
    /// superseded slots and the second copy of each text go, the file is
    /// compacted (and incremental from then on), nothing a reader sees is
    /// lost: every chat answers its searches exactly like the reference,
    /// every slot's newest is there. A pass killed halfway goes on.
    #[test]
    fn a_large_old_store_shrinks_after_the_update() {
        let dir = temp_store_dir("old-store");
        let path = dir.join("chat-store.sqlite");
        let mut events = Vec::new();
        for n in 0..24 {
            events.extend(generated(&format!("s{n:02}"), if n % 3 == 0 { "phone" } else { "laptop" }, 1_000 + n * 100, 40, 600));
        }
        write_old_store(&path, &events);
        let before = file_len(&path);
        assert!(before > 8 * 1024 * 1024, "the generated store is large: {before}");

        // The reference: what a store following the rules holds.
        let mut reference = crate::MemoryStore::new();
        reference.put_events(events.clone());

        // Killed halfway: the pass stops after the slot sweep, before the
        // folded copies are all emptied; nothing breaks.
        {
            let store = SqliteStore::open(&path).unwrap();
            let stop = || store.meta(SLOTS_SWEPT).unwrap().is_some();
            store.maintain(&Maintenance { now_ms: 10_000, ..Maintenance::default() }, &stop).unwrap();
            integrity(&store);
            assert_eq!(store.auto_vacuum().unwrap(), 0, "not compacted yet");
            assert!(store.meta(FOLDED_EMPTIED).unwrap().is_none() && store.meta(SLOTS_SWEPT).unwrap().is_some());
        }
        let store = SqliteStore::open(&path).unwrap();
        let done = store.maintain(&Maintenance { now_ms: 10_000, ..Maintenance::default() }, &|| false).unwrap();
        assert!(done.compacted && !done.waiting_for_room, "{done:?}");
        integrity(&store);
        let after = file_len(&path);
        assert!(after * 2 < before, "{before} -> {after}");
        assert_eq!(store.auto_vacuum().unwrap(), 2);
        let empty: i64 = store.conn().query_row("SELECT count(*) FROM doc_rows WHERE folded != ''", [], |row| row.get(0)).unwrap();
        assert_eq!(empty, 0);

        // Every event the reference keeps, nothing else; the same answers.
        for n in 0..24 {
            let (session, device) = (format!("s{n:02}"), if n % 3 == 0 { "phone" } else { "laptop" });
            let held: Vec<u64> = store.read_events(&session, device, None, None).unwrap().iter().map(|e| e.seq).collect();
            let want: Vec<u64> = reference.read_events(&session, device, None, None).iter().map(|e| e.seq).collect();
            assert_eq!(held, want, "{session}");
            for query in ["wombat", "step 39 of", "cargo test 7", "zz", "fixed the"] {
                assert_eq!(
                    serde_json::to_value(store.search_chat(&format!("root-{session}"), query, 50).unwrap()).unwrap(),
                    serde_json::to_value(reference.search_chat(&format!("root-{session}"), query, 50)).unwrap(),
                    "{session} {query}"
                );
            }
        }
        assert_eq!(
            serde_json::to_value(store.search_all("wombat", 50).unwrap()).unwrap(),
            serde_json::to_value(reference.search_all("wombat", 50)).unwrap()
        );
        // A second pass has nothing left to do.
        let again = store.maintain(&Maintenance { now_ms: 10_000, ..Maintenance::default() }, &|| false).unwrap();
        assert_eq!((again.slots_dropped, again.steps_dropped, again.compacted), (0, 0, false));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An old store swept and ready to be compacted, with synced messages in
    /// it and `mb` MB of tool steps.
    fn store_to_compact(name: &str, mb: i64) -> (PathBuf, PathBuf) {
        let dir = temp_store_dir(name);
        let path = dir.join("chat-store.sqlite");
        let events: Vec<StoredEvent> = (0..3).flat_map(|n| generated(&format!("s{n:02}"), "laptop", 1_000, 20, 600)).collect();
        write_old_store(&path, &events);
        Connection::open(&path)
            .unwrap()
            .execute(
                "WITH RECURSIVE n (seq) AS (SELECT 1 UNION ALL SELECT seq + 1 FROM n WHERE seq < ?1 * 300) \
                 INSERT INTO events (session_id, device_id, seq, root_id, kind, at, stored_at, event) \
                 SELECT 'bulk', 'laptop', seq, 'root-bulk', 'tool', 1000, 1000, json_object('kind', 'tool', 'at', 1000, 'output', hex(randomblob(1600))) FROM n",
                params![mb],
            )
            .unwrap();
        let store = SqliteStore::open(&path).unwrap();
        let messages: Vec<StoredMessage> = (0..500)
            .map(|n| {
                serde_json::from_value(json!({
                    "id": format!("m{n}"), "rootId": "root-s00", "sessionId": "s00", "authorKind": "user", "body": format!("synced wombat {n}"), "createdAt": 1_000 + n,
                }))
                .unwrap()
            })
            .collect();
        store.put_messages(&messages).unwrap();
        let stop = || store.meta(FOLDED_EMPTIED).unwrap().is_some();
        store.maintain(&Maintenance { now_ms: 10_000, ..Maintenance::default() }, &stop).unwrap();
        assert_eq!(store.auto_vacuum().unwrap(), 0, "not compacted yet");
        (dir, path)
    }

    /// Rows per table: what no compaction may change.
    fn rows(store: &SqliteStore) -> Vec<i64> {
        let conn = store.conn();
        ["events", "tools", "messages", "doc_rows"]
            .iter()
            .map(|table| conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get(0)).unwrap())
            .collect()
    }

    fn day(n: i64) -> Maintenance {
        Maintenance { now_ms: 10_000 + n * COMPACT_AGAIN_MS, ..Maintenance::default() }
    }

    /// Not a test of its own: the process the tests below measure and kill.
    #[test]
    #[ignore = "run by the compaction tests in a process of its own"]
    fn compaction_child() {
        let Some(path) = std::env::var_os("CHAT_STORE_CHILD") else { return };
        #[cfg(unix)]
        if let Ok(limit) = std::env::var("CHAT_STORE_CHILD_FILE_LIMIT") {
            let limit = limit.parse().unwrap();
            // SAFETY: plain libc calls on this child process alone.
            unsafe {
                libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
                assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &libc::rlimit { rlim_cur: limit, rlim_max: limit }), 0);
            }
        }
        let store = SqliteStore::open(Path::new(&path)).unwrap();
        // SAFETY: resets SQLite's own high-water mark.
        unsafe { rusqlite::ffi::sqlite3_memory_highwater(1) };
        let done = store.maintain(&day(0), &|| false);
        let compacted = done.map(|done| done.compacted);
        println!("child: peak={} compacted={compacted:?}", unsafe { rusqlite::ffi::sqlite3_memory_highwater(0) });
    }

    fn child(path: &Path) -> std::process::Command {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "sqlite::tests::compaction_child", "--ignored", "--nocapture"]).env("CHAT_STORE_CHILD", path);
        command.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
        command
    }

    /// #ERR-59: a compaction holds page caches in memory, never the store.
    #[test]
    fn a_compaction_never_takes_the_store_into_memory() {
        let (dir, path) = store_to_compact("compact-memory", 40);
        let size = file_len(&path) as i64;
        assert!(size > 24 * 1024 * 1024, "{size}");
        let out = String::from_utf8(child(&path).output().unwrap().stdout).unwrap();
        let peak: i64 = out.split("peak=").nth(1).and_then(|rest| rest.split(' ').next()).unwrap().parse().unwrap();
        assert!(out.contains("compacted=Ok(true)"), "{out}");
        assert!(peak < 12 * 1024 * 1024, "SQLite held {peak} bytes for a store of {size}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #ERR-59: killed at any point of the compaction the store is whole
    /// (the old one or the new one), the next start does not compact again,
    /// and the pass that does finishes it and leaves no copy behind.
    #[test]
    fn a_compaction_killed_halfway_loses_nothing_and_does_not_loop() {
        let (dir, path) = store_to_compact("compact-kill", 40);
        let old = std::fs::read(&path).unwrap();
        let want = rows(&SqliteStore::open(&path).unwrap());
        let (mut cut, mut wait) = (0, 0);
        loop {
            for suffix in ["-wal", "-shm", "-compact", "-compact-journal"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
            }
            std::fs::write(&path, &old).unwrap();
            let mut process = child(&path).spawn().unwrap();
            while !compact_copy(&path).exists() && process.try_wait().unwrap().is_none() {
                std::thread::sleep(Duration::from_millis(1));
            }
            std::thread::sleep(Duration::from_millis(wait));
            wait += 20;
            let _ = process.kill();
            process.wait().unwrap();

            let store = SqliteStore::open(&path).unwrap();
            integrity(&store);
            assert_eq!(rows(&store), want, "killed after {wait} ms");
            if store.meta(COMPACT_BEGAN).unwrap().is_none() {
                // It came to its end before the kill.
                assert_eq!(store.auto_vacuum().unwrap(), 2);
                break;
            }
            cut += 1;
            let whole = store.auto_vacuum().unwrap() == 2;
            // The next start: no second try yet, and no copy left.
            let next = store.maintain(&day(0), &|| false).unwrap();
            assert!(!next.compacted);
            assert!(!compact_copy(&path).exists(), "the leftover copy is gone");
            let later = store.maintain(&day(1), &|| false).unwrap();
            assert_eq!(later.compacted, !whole);
            assert_eq!(store.auto_vacuum().unwrap(), 2);
            assert!(!compact_copy(&path).exists());
            integrity(&store);
            assert_eq!(rows(&store), want);
        }
        assert!(cut >= 3, "only {cut} kills fell into the compaction");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #ERR-59: the app went to the background: `stop` ends the window and the
    /// compaction at any point, the store stays whole, and the next pass
    /// finishes at once (no day's wait, unlike after a kill).
    #[test]
    fn a_pass_stopped_anywhere_loses_nothing_and_goes_on_next_time() {
        let (dir, path) = store_to_compact("compact-stop", 40);
        let old = std::fs::read(&path).unwrap();
        let want = rows(&SqliteStore::open(&path).unwrap());
        let mut cut = 0;
        for after in 0.. {
            for suffix in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
            }
            std::fs::write(&path, &old).unwrap();
            let store = SqliteStore::open(&path).unwrap();
            // Counted from the compaction's start: every place it asks.
            let asked = std::cell::Cell::new(0);
            let stop = || {
                if !compact_copy(&path).exists() {
                    return false;
                }
                asked.set(asked.get() + 1);
                asked.get() > after * 7
            };
            let done = store.maintain(&day(0), &stop).unwrap();
            integrity(&store);
            assert_eq!(rows(&store), want, "stopped after {after}");
            assert!(!compact_copy(&path).exists());
            assert!(store.meta(COMPACT_BEGAN).unwrap().is_none());
            if done.compacted {
                break;
            }
            assert_ne!(store.auto_vacuum().unwrap(), 2);
            cut += 1;
            assert!(store.maintain(&day(0), &|| false).unwrap().compacted, "the next pass finishes");
            assert_eq!(store.auto_vacuum().unwrap(), 2);
            assert_eq!(rows(&store), want);
        }
        assert!(cut >= 3, "stopped only {cut} times");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stopped_window_drops_nothing() {
        let (dir, path) = store_to_compact("window-stop", 10);
        let store = SqliteStore::open(&path).unwrap();
        let want = rows(&store);
        let far = 400 * 86_400_000 + i64::from(u32::MAX);
        assert_eq!(store.apply_window(far, Some(1), &|| true).unwrap(), None);
        assert_eq!(rows(&store), want);
        assert!(store.apply_window(far, Some(1), &|| false).unwrap().unwrap() > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #ERR-59: the disk full halfway (here: a file size limit) leaves the
    /// store as it was and no copy.
    #[cfg(unix)]
    #[test]
    fn a_compaction_without_room_changes_nothing() {
        let (dir, path) = store_to_compact("compact-full", 40);
        let want = rows(&SqliteStore::open(&path).unwrap());
        let out = child(&path).env("CHAT_STORE_CHILD_FILE_LIMIT", "8000000").output().unwrap();
        let out = String::from_utf8(out.stdout).unwrap();
        assert!(out.contains("child:") && !out.contains("Ok(true)"), "{out}");
        assert!(!compact_copy(&path).exists());
        let store = SqliteStore::open(&path).unwrap();
        integrity(&store);
        assert_eq!((rows(&store), store.auto_vacuum().unwrap()), (want, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #ERR-59: what another process writes while the copy is built is never
    /// lost: that compaction is given up and the next one takes it along.
    #[test]
    fn a_write_during_the_compaction_is_kept() {
        let (dir, path) = store_to_compact("compact-write", 4);
        let copy = compact_copy(&path);
        let other = SqliteStore::open(&path).unwrap();
        assert!(!compact_through(&path, &copy, "10000.1", &|| other.set_meta("other", "kept").unwrap(), &|| false).unwrap());
        remove_copy(&copy);
        assert_eq!((other.meta("other").unwrap().as_deref(), other.auto_vacuum().unwrap()), (Some("kept"), 0));
        let want = rows(&other);
        // The copy gone, or somebody else's (a second process compacting):
        // never taken for the store.
        assert!(compact_through(&path, &copy, "10000.1", &|| remove_copy(&copy), &|| false).is_err());
        let foreign = || {
            remove_copy(&copy);
            SqliteStore::open(&copy).unwrap().set_meta(COMPACT_BEGAN, "10000.2").unwrap();
        };
        assert!(!compact_through(&path, &copy, "10000.1", &foreign, &|| false).unwrap());
        remove_copy(&copy);
        integrity(&other);
        assert_eq!((rows(&other), other.auto_vacuum().unwrap()), (want.clone(), 0));
        // Another connection reading on does not stop it.
        assert!(compact_through(&path, &copy, "10000.1", &|| drop(rows(&other)), &|| false).unwrap());
        remove_copy(&copy);
        integrity(&other);
        assert_eq!((other.meta("other").unwrap().as_deref(), other.auto_vacuum().unwrap()), (Some("kept"), 2));
        assert_eq!(rows(&other), want);
        // And it goes on writing.
        other.set_meta("other", "again").unwrap();
        integrity(&SqliteStore::open(&path).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #EXP-2803: the SIZE CAP holds while chats keep coming in: after each
    /// pass the store is under its cap and the file gives the space back;
    /// prose stays and stays searchable, an ineligible device's steps stay,
    /// a dropped step is not taken in again.
    #[test]
    fn the_size_cap_holds() {
        let dir = temp_store_dir("cap");
        let path = dir.join("chat-store.sqlite");
        let store = SqliteStore::open(&path).unwrap();
        let cap: u64 = 4 * 1024 * 1024;
        let plan = |now: i64| Maintenance { now_ms: now, cap_bytes: Some(cap), eligible_devices: vec!["laptop".into()], ..Maintenance::default() };
        let mut all = Vec::new();
        for day in 0..12i64 {
            let mut batch = Vec::new();
            for n in 0..4 {
                batch.extend(generated(&format!("d{day:02}-{n}"), "laptop", day * DAY, 30, 900));
            }
            store.put_events(&batch).unwrap();
            all.extend(batch);
            let done = store.maintain(&plan(day * DAY + 1), &|| false).unwrap();
            assert!(done.live_bytes <= cap, "day {day}: {done:?}");
            assert!(file_len(&path) <= cap + 70 * 1024 * 1024, "day {day}: the file gave the space back");
        }
        integrity(&store);
        assert!(store.file_bytes().unwrap() <= cap + VACUUM_STEP_PAGES as u64 * 4096);
        // Prose of every chat is held and found; the newest tool steps too.
        for day in 0..12i64 {
            let session = format!("d{day:02}-0");
            let held = store.read_events(&session, "laptop", None, None).unwrap();
            assert!(held.iter().any(|e| e.kind() == "user_message") && held.iter().any(|e| e.kind() == "narration"), "{session}");
            assert_eq!(store.search_chat(&format!("root-{session}"), "wombat", 50).unwrap().total, 2, "{session}");
        }
        let newest = store.read_events("d11-3", "laptop", None, None).unwrap();
        assert!(newest.iter().any(|e| e.kind() == "tool_update"));
        let oldest = store.read_events("d00-0", "laptop", None, None).unwrap();
        assert!(!oldest.iter().any(|e| e.kind() == "tool_update"), "the oldest steps went");
        // A dropped step is not taken in again (a journal re-read, a page).
        let old_steps: Vec<StoredEvent> = all.iter().filter(|e| e.session_id == "d00-0").cloned().collect();
        assert_eq!(store.put_events(&old_steps).unwrap(), 0);
        assert!(store.min_at("laptop").is_some() && store.min_at("phone").is_none());
        // Another device's (not eligible) steps stay, whatever the cap.
        store.put_events(&generated("other", "phone", 0, 30, 900)).unwrap();
        store.maintain(&plan(12 * DAY), &|| false).unwrap();
        let other = store.read_events("other", "phone", None, None).unwrap();
        assert_eq!(other.iter().filter(|e| e.kind() == "tool_update").count(), 30);
        // The floor survives a reopen.
        drop(store);
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.put_events(&old_steps).unwrap(), 0);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    const DAY: i64 = 86_400_000;

    /// #EXP-2803: an older store over the cap drops most of its tool steps
    /// at once: its full-text index is built anew beside the old one (a kill
    /// halfway goes on), searches answer all along, and the old index's
    /// space comes back.
    #[test]
    fn an_old_store_over_the_cap_reindexes() {
        let dir = temp_store_dir("reindex");
        let path = dir.join("chat-store.sqlite");
        let mut events = Vec::new();
        for n in 0..24 {
            events.extend(generated(&format!("s{n:02}"), "laptop", n * DAY, 40, 600));
        }
        write_old_store(&path, &events);
        let fts_pages = |store: &SqliteStore| -> i64 {
            store.conn().query_row("SELECT count(*) FROM docs_fts_data", [], |row| row.get(0)).unwrap()
        };
        let plan = Maintenance { now_ms: 30 * DAY, cap_bytes: Some(2 * 1024 * 1024), eligible_devices: vec!["laptop".into()], ..Maintenance::default() };
        let before = {
            let store = SqliteStore::open(&path).unwrap();
            let before = fts_pages(&store);
            // Killed while the new index is built.
            let stop = || store.reindexing().is_some_and(|cursor| cursor > 0);
            store.maintain(&plan, &stop).unwrap();
            assert!(store.reindexing().is_some());
            // Meanwhile: the old index answers, a new doc is found, a gone one is not.
            assert_eq!(store.search_chat("root-s23", "wombat", 50).unwrap().total, 2);
            store.put_events(&generated("late", "laptop", 29 * DAY, 2, 50)).unwrap();
            assert_eq!(store.search_chat("root-late", "step 1 of late", 50).unwrap().total, 1);
            assert_eq!(store.search_chat("root-s00", "step 3 of s00", 50).unwrap().total, 0);
            store.forget_session("s22").unwrap();
            before
        };
        let store = SqliteStore::open(&path).unwrap();
        assert!(store.reindexing().is_some(), "the cursor survived");
        let done = store.maintain(&plan, &|| false).unwrap();
        assert!(store.reindexing().is_none() && done.compacted, "{done:?}");
        integrity(&store);
        assert!(fts_pages(&store) * 2 < before, "{} -> {}", before, fts_pages(&store));
        for n in 0..24 {
            let want = if n == 22 { 0 } else { 2 };
            assert_eq!(store.search_chat(&format!("root-s{n:02}"), "wombat", 50).unwrap().total, want, "s{n:02}");
        }
        assert_eq!(store.search_chat("root-late", "step 1 of late", 50).unwrap().total, 1);
        assert!(done.live_bytes <= 2 * 1024 * 1024, "{done:?}");
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #EXP-2803: a slot keeps only its newest; the store's text is kept once.
    #[test]
    fn slots_keep_their_newest_and_text_is_kept_once() {
        let store = SqliteStore::open_in_memory().unwrap();
        store.put_events(&generated("s", "d", 0, 10, 100)).unwrap();
        let held = store.read_events("s", "d", None, None).unwrap();
        assert_eq!(held.iter().filter(|e| e.kind() == "diff").count(), 1);
        assert_eq!(held.iter().filter(|e| e.kind() == "usage").count(), 1);
        assert_eq!(held.iter().find(|e| e.kind() == "diff").unwrap().event["text"], "diff 9");
        let doubled: i64 = store.conn().query_row("SELECT count(*) FROM doc_rows WHERE folded != ''", [], |row| row.get(0)).unwrap();
        assert_eq!(doubled, 0);
        assert_eq!(store.search_chat("root-s", "STEP 3 OF S", 50).unwrap().total, 1);
        integrity(&store);
    }
}
