//! The SQLite adapter (`history-index.json` INDEX): `sources`, `turns`,
//! `tool_calls` and their FTS5 trigram tables, filled incrementally from
//! the raw files by [`HistoryIndex::ingest_file`].

use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::Serialize;

use crate::mask::Masker;
use crate::project::{Agent, Meta, Pointer, Projector, Row, Stats};

const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS sources(
  id INTEGER PRIMARY KEY,
  path TEXT NOT NULL UNIQUE,
  agent TEXT NOT NULL,
  native_id TEXT,
  session_id TEXT,
  subagent TEXT,
  cwd TEXT,
  branch TEXT,
  offset INTEGER NOT NULL DEFAULT 0,
  line INTEGER NOT NULL DEFAULT 0,
  size INTEGER NOT NULL DEFAULT 0,
  mtime INTEGER,
  first_at INTEGER,
  last_at INTEGER,
  repaired INTEGER NOT NULL DEFAULT 0,
  skipped INTEGER NOT NULL DEFAULT 0,
  raw_dropped_at INTEGER
);
CREATE INDEX IF NOT EXISTS sources_session ON sources(session_id);
CREATE INDEX IF NOT EXISTS sources_native ON sources(native_id);
CREATE TABLE IF NOT EXISTS turns(
  id INTEGER PRIMARY KEY,
  source_id INTEGER NOT NULL,
  line INTEGER NOT NULL,
  byte_start INTEGER NOT NULL,
  byte_len INTEGER NOT NULL,
  at INTEGER,
  role TEXT NOT NULL,
  kind TEXT NOT NULL,
  text TEXT NOT NULL,
  truncated INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS turns_source ON turns(source_id, id);
CREATE INDEX IF NOT EXISTS turns_at ON turns(at);
CREATE TABLE IF NOT EXISTS tool_calls(
  id INTEGER PRIMARY KEY,
  source_id INTEGER NOT NULL,
  call_id TEXT NOT NULL,
  name TEXT,
  line INTEGER,
  byte_start INTEGER,
  byte_len INTEGER,
  at INTEGER,
  input TEXT,
  input_truncated INTEGER NOT NULL DEFAULT 0,
  result_line INTEGER,
  result_start INTEGER,
  result_len INTEGER,
  result_at INTEGER,
  result TEXT,
  result_truncated INTEGER NOT NULL DEFAULT 0,
  result_hash TEXT,
  result_dup_of TEXT
);
CREATE INDEX IF NOT EXISTS tool_calls_source ON tool_calls(source_id, call_id);
CREATE INDEX IF NOT EXISTS tool_calls_at ON tool_calls(at);
CREATE VIRTUAL TABLE IF NOT EXISTS turns_fts USING fts5(
  text, content='turns', content_rowid='id', tokenize='trigram');
CREATE VIRTUAL TABLE IF NOT EXISTS tool_calls_fts USING fts5(
  name, input, result, content='tool_calls', content_rowid='id', tokenize='trigram');
"#;

/// What one [`HistoryIndex::ingest_file`] call did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ingest {
    pub bytes: u64,
    pub lines: u64,
    pub rows: u64,
    /// The file is fully projected (up to its last complete line).
    pub done: bool,
    /// The file shrank or was replaced: its rows were projected again.
    pub reset: bool,
}

/// Row counts (the proof prints these, never content).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub sources: u64,
    pub sources_with_session: u64,
    pub raw_dropped: u64,
    pub turns: u64,
    pub summaries: u64,
    pub tool_calls: u64,
    pub results: u64,
    pub results_deduped: u64,
    pub truncated: u64,
    pub repaired_lines: u64,
    pub skipped_lines: u64,
}

/// One search hit.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    /// `turn` or `tool_call`.
    pub table: &'static str,
    pub id: i64,
    pub path: String,
    pub agent: String,
    pub session_id: Option<String>,
    pub native_id: Option<String>,
    pub at: Option<i64>,
    /// A turn's `role/kind`, a call's tool name.
    pub label: String,
    pub snippet: String,
    pub line: Option<i64>,
    pub start: Option<i64>,
    pub len: Option<i64>,
}

pub struct HistoryIndex {
    conn: Connection,
}

impl HistoryIndex {
    /// Open (or create) the index file: dir 0700, file 0600, WAL.
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
            restrict(dir, 0o700);
        }
        // Create the file owner-only before SQLite opens it: its -wal and
        // -shm take the database file's mode.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let _ = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path);
        }
        let conn = Connection::open(path)?;
        restrict(path, 0o600);
        Self::init(conn, true)
    }

    pub fn open_in_memory() -> rusqlite::Result<Self> {
        Self::init(Connection::open_in_memory()?, false)
    }

    fn init(conn: Connection, wal: bool) -> rusqlite::Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        if wal {
            conn.pragma_update(None, "journal_mode", "WAL")?;
            conn.pragma_update(None, "synchronous", "NORMAL")?;
        }
        conn.execute_batch(SCHEMA)?;
        conn.execute(
            "INSERT OR IGNORE INTO meta(key, value) VALUES('schema', ?1)",
            params![SCHEMA_VERSION.to_string()],
        )?;
        Ok(Self { conn })
    }

    /// A consistent copy (`VACUUM INTO`), owner-only like the index. The
    /// only way this crate ever copies the index.
    pub fn backup_into(&self, path: &Path) -> rusqlite::Result<()> {
        let _ = std::fs::remove_file(path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Create it empty and owner-only first (`VACUUM INTO` fills an
        // existing empty file), so the copy is never readable by others.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let _ = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path);
        }
        self.conn.execute("VACUUM INTO ?1", params![path.to_string_lossy()])?;
        restrict(path, 0o600);
        Ok(())
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Project `path` from its stored offset on, at most about `budget`
    /// bytes (always at least one complete line), in ONE immediate
    /// transaction that re-reads the offset (two hosts never double a row).
    pub fn ingest_file(&mut self, masker: &Masker, agent: Agent, path: &Path, budget: u64) -> io::Result<Ingest> {
        let meta = std::fs::metadata(path)?;
        let size = meta.len();
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64);
        let key = path.to_string_lossy().to_string();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sql)?;
        let existing: Option<(i64, i64, i64)> = tx
            .query_row("SELECT id, offset, line FROM sources WHERE path = ?1", params![key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()
            .map_err(sql)?;
        let mut out = Ingest::default();
        let (source_id, mut offset, mut line_no) = match existing {
            Some(row) => row,
            None => {
                let subagent = path
                    .parent()
                    .filter(|dir| dir.file_name().is_some_and(|n| n == "subagents"))
                    .and_then(|_| path.file_stem())
                    .map(|s| s.to_string_lossy().to_string());
                tx.execute(
                    "INSERT INTO sources(path, agent, subagent) VALUES(?1, ?2, ?3)",
                    params![key, agent.as_str(), subagent],
                )
                .map_err(sql)?;
                (tx.last_insert_rowid(), 0, 0)
            }
        };
        if (size as i64) < offset {
            reset_source(&tx, source_id).map_err(sql)?;
            offset = 0;
            line_no = 0;
            out.reset = true;
        }
        if size as i64 == offset {
            tx.execute(
                "UPDATE sources SET size = ?2, mtime = ?3, raw_dropped_at = NULL WHERE id = ?1",
                params![source_id, size as i64, mtime],
            )
            .map_err(sql)?;
            tx.commit().map_err(sql)?;
            out.done = true;
            return Ok(out);
        }

        let mut projector = Projector::new(agent);
        {
            let (native_id, cwd, branch, repaired, skipped): (Option<String>, Option<String>, Option<String>, i64, i64) = tx
                .query_row(
                    "SELECT native_id, cwd, branch, repaired, skipped FROM sources WHERE id = ?1",
                    params![source_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .map_err(sql)?;
            projector.meta = Meta { native_id, cwd, branch };
            projector.stats = Stats { repaired: repaired as u64, skipped: skipped as u64 };
            let mut stmt = tx
                .prepare("SELECT call_id, result_hash FROM tool_calls WHERE source_id = ?1 ORDER BY id")
                .map_err(sql)?;
            let seeded = stmt
                .query_map(params![source_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))
                .map_err(sql)?;
            for row in seeded {
                let (call_id, hash) = row.map_err(sql)?;
                projector.seed_call(&call_id, hash.as_deref());
            }
        }

        let mut reader = BufReader::with_capacity(1 << 16, File::open(path)?);
        reader.seek(SeekFrom::Start(offset as u64))?;
        let mut buf = Vec::new();
        let (mut first_at, mut last_at): (Option<i64>, Option<i64>) = (None, None);
        loop {
            if out.bytes >= budget && out.lines > 0 {
                break;
            }
            buf.clear();
            let n = reader.read_until(b'\n', &mut buf)?;
            if n == 0 || buf.last() != Some(&b'\n') {
                // EOF, or a partial last line that waits for its newline.
                out.done = true;
                break;
            }
            let pointer = Pointer { line: line_no as u64, start: offset as u64, len: (n - 1) as u64 };
            for row in projector.line(masker, pointer, &buf[..n - 1]) {
                let at = match &row {
                    Row::Turn { at, .. } | Row::Call { at, .. } | Row::Result { at, .. } => *at,
                };
                if let Some(at) = at {
                    first_at = Some(first_at.map_or(at, |f: i64| f.min(at)));
                    last_at = Some(last_at.map_or(at, |l: i64| l.max(at)));
                }
                store_row(&tx, source_id, &row).map_err(sql)?;
                out.rows += 1;
            }
            offset += n as i64;
            line_no += 1;
            out.bytes += n as u64;
            out.lines += 1;
        }
        if !out.done && offset as u64 >= size {
            out.done = true;
        }
        let Meta { native_id, cwd, branch } = projector.meta;
        tx.execute(
            "UPDATE sources SET offset = ?2, line = ?3, size = ?4, mtime = ?5, native_id = ?6, cwd = ?7, branch = ?8,
               repaired = ?9, skipped = ?10, raw_dropped_at = NULL,
               first_at = CASE WHEN first_at IS NULL OR ?11 < first_at THEN ?11 ELSE first_at END,
               last_at = CASE WHEN last_at IS NULL OR ?12 > last_at THEN ?12 ELSE last_at END
             WHERE id = ?1",
            params![
                source_id,
                offset,
                line_no,
                size as i64,
                mtime,
                native_id,
                cwd,
                branch,
                projector.stats.repaired as i64,
                projector.stats.skipped as i64,
                first_at,
                last_at
            ],
        )
        .map_err(sql)?;
        tx.commit().map_err(sql)?;
        Ok(out)
    }

    /// Byte offset projected so far per path (the cap's `indexed` flag).
    pub fn offsets(&self) -> rusqlite::Result<std::collections::HashMap<String, (u64, Option<i64>)>> {
        let mut stmt = self.conn.prepare("SELECT path, offset, raw_dropped_at FROM sources")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64, r.get::<_, Option<i64>>(2)?)))?;
        rows.map(|r| r.map(|(p, o, d)| (p, (o, d)))).collect()
    }

    /// The raw file is gone (dropped over the cap, or pruned by the
    /// session-retention window): its rows stay.
    pub fn mark_dropped(&self, path: &str, at_ms: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE sources SET raw_dropped_at = ?2 WHERE path = ?1 AND raw_dropped_at IS NULL",
            params![path, at_ms],
        )?;
        Ok(())
    }

    /// Fill `session_id` from a native id → session id map (`runs.json`),
    /// or a journal's file name. Returns how many sources got one.
    pub fn resolve_sessions(&self, lookup: &dyn Fn(&str) -> Option<String>) -> rusqlite::Result<usize> {
        let pending: Vec<(i64, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id, native_id FROM sources WHERE session_id IS NULL AND native_id IS NOT NULL")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut n = 0;
        for (id, native) in pending {
            if let Some(session) = lookup(&native) {
                n += self
                    .conn
                    .execute("UPDATE sources SET session_id = ?2 WHERE id = ?1", params![id, session])?;
            }
        }
        Ok(n)
    }

    /// Set a source's session directly (journals: the file name).
    pub fn set_session(&self, path: &str, session_id: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE sources SET session_id = ?2, native_id = COALESCE(native_id, ?2) WHERE path = ?1 AND session_id IS NULL",
            params![path, session_id],
        )?;
        Ok(())
    }

    /// A literal, case-insensitive search over turns and tool calls, newest
    /// first. FTS5 trigram narrows; a query under 3 chars falls back to LIKE.
    pub fn search(&self, query: &str, limit: usize) -> rusqlite::Result<Vec<Hit>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let limit = limit.clamp(1, 200) as i64;
        let fts = query.chars().count() >= 3;
        let phrase = format!("\"{}\"", query.replace('"', "\"\""));
        let like = format!("%{}%", query.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let mut hits = Vec::new();
        let turn_sql = if fts {
            "SELECT t.id, s.path, s.agent, s.session_id, s.native_id, t.at, t.role || '/' || t.kind,
                    snippet(turns_fts, 0, '[', ']', '…', 24), t.line, t.byte_start, t.byte_len
               FROM turns_fts JOIN turns t ON t.id = turns_fts.rowid JOIN sources s ON s.id = t.source_id
              WHERE turns_fts MATCH ?1 ORDER BY t.at DESC LIMIT ?2"
        } else {
            "SELECT t.id, s.path, s.agent, s.session_id, s.native_id, t.at, t.role || '/' || t.kind,
                    substr(t.text, 1, 160), t.line, t.byte_start, t.byte_len
               FROM turns t JOIN sources s ON s.id = t.source_id
              WHERE t.text LIKE ?1 ESCAPE '\\' ORDER BY t.at DESC LIMIT ?2"
        };
        let call_sql = if fts {
            "SELECT c.id, s.path, s.agent, s.session_id, s.native_id, c.at, COALESCE(c.name, ''),
                    snippet(tool_calls_fts, -1, '[', ']', '…', 24), c.line, c.byte_start, c.byte_len
               FROM tool_calls_fts JOIN tool_calls c ON c.id = tool_calls_fts.rowid JOIN sources s ON s.id = c.source_id
              WHERE tool_calls_fts MATCH ?1 ORDER BY c.at DESC LIMIT ?2"
        } else {
            "SELECT c.id, s.path, s.agent, s.session_id, s.native_id, c.at, COALESCE(c.name, ''),
                    substr(COALESCE(c.input, '') || ' ' || COALESCE(c.result, ''), 1, 160), c.line, c.byte_start, c.byte_len
               FROM tool_calls c JOIN sources s ON s.id = c.source_id
              WHERE c.input LIKE ?1 ESCAPE '\\' OR c.result LIKE ?1 ESCAPE '\\' ORDER BY c.at DESC LIMIT ?2"
        };
        let arg = if fts { &phrase } else { &like };
        for (table, sql_text) in [("turn", turn_sql), ("tool_call", call_sql)] {
            let mut stmt = self.conn.prepare(sql_text)?;
            let rows = stmt.query_map(params![arg, limit], |r| {
                Ok(Hit {
                    table,
                    id: r.get(0)?,
                    path: r.get(1)?,
                    agent: r.get(2)?,
                    session_id: r.get(3)?,
                    native_id: r.get(4)?,
                    at: r.get(5)?,
                    label: r.get(6)?,
                    snippet: r.get(7)?,
                    line: r.get(8)?,
                    start: r.get(9)?,
                    len: r.get(10)?,
                })
            })?;
            for hit in rows {
                hits.push(hit?);
            }
        }
        hits.sort_by(|a, b| b.at.cmp(&a.at));
        hits.truncate(limit as usize);
        Ok(hits)
    }

    pub fn counts(&self) -> rusqlite::Result<Counts> {
        let one = |sql_text: &str| -> rusqlite::Result<u64> {
            self.conn.query_row(sql_text, [], |r| r.get::<_, i64>(0)).map(|n| n as u64)
        };
        Ok(Counts {
            sources: one("SELECT COUNT(*) FROM sources")?,
            sources_with_session: one("SELECT COUNT(*) FROM sources WHERE session_id IS NOT NULL")?,
            raw_dropped: one("SELECT COUNT(*) FROM sources WHERE raw_dropped_at IS NOT NULL")?,
            turns: one("SELECT COUNT(*) FROM turns")?,
            summaries: one("SELECT COUNT(*) FROM turns WHERE kind = 'summary'")?,
            tool_calls: one("SELECT COUNT(*) FROM tool_calls")?,
            results: one("SELECT COUNT(*) FROM tool_calls WHERE result_hash IS NOT NULL")?,
            results_deduped: one("SELECT COUNT(*) FROM tool_calls WHERE result_dup_of IS NOT NULL")?,
            truncated: one(
                "SELECT (SELECT COUNT(*) FROM turns WHERE truncated = 1)
                      + (SELECT COUNT(*) FROM tool_calls WHERE input_truncated = 1 OR result_truncated = 1)",
            )?,
            repaired_lines: one("SELECT COALESCE(SUM(repaired), 0) FROM sources")?,
            skipped_lines: one("SELECT COALESCE(SUM(skipped), 0) FROM sources")?,
        })
    }
}

fn sql(err: rusqlite::Error) -> io::Error {
    io::Error::other(err)
}

fn reset_source(tx: &Connection, source_id: i64) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO turns_fts(turns_fts, rowid, text) SELECT 'delete', id, text FROM turns WHERE source_id = ?1",
        params![source_id],
    )?;
    tx.execute(
        "INSERT INTO tool_calls_fts(tool_calls_fts, rowid, name, input, result)
           SELECT 'delete', id, COALESCE(name, ''), COALESCE(input, ''), COALESCE(result, '') FROM tool_calls WHERE source_id = ?1",
        params![source_id],
    )?;
    tx.execute("DELETE FROM turns WHERE source_id = ?1", params![source_id])?;
    tx.execute("DELETE FROM tool_calls WHERE source_id = ?1", params![source_id])?;
    tx.execute(
        "UPDATE sources SET offset = 0, line = 0, native_id = NULL, cwd = NULL, branch = NULL, repaired = 0, skipped = 0,
           first_at = NULL, last_at = NULL WHERE id = ?1",
        params![source_id],
    )?;
    Ok(())
}

fn store_row(tx: &Connection, source_id: i64, row: &Row) -> rusqlite::Result<()> {
    match row {
        Row::Turn { at_line, at, role, kind, text, truncated } => {
            tx.execute(
                "INSERT INTO turns(source_id, line, byte_start, byte_len, at, role, kind, text, truncated)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![source_id, at_line.line as i64, at_line.start as i64, at_line.len as i64, at, role, kind, text, truncated],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute("INSERT INTO turns_fts(rowid, text) VALUES(?1, ?2)", params![id, text])?;
        }
        Row::Call { at_line, at, call_id, name, input, truncated } => {
            tx.execute(
                "INSERT INTO tool_calls(source_id, call_id, name, line, byte_start, byte_len, at, input, input_truncated)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![source_id, call_id, name, at_line.line as i64, at_line.start as i64, at_line.len as i64, at, input, truncated],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO tool_calls_fts(rowid, name, input, result) VALUES(?1, ?2, ?3, '')",
                params![id, name, input],
            )?;
        }
        Row::Result { at_line, at, call_id, text, truncated, hash, dup_of } => {
            let existing: Option<(i64, Option<String>, Option<String>, Option<String>)> = tx
                .query_row(
                    "SELECT id, name, input, result FROM tool_calls WHERE source_id = ?1 AND call_id = ?2 ORDER BY id DESC LIMIT 1",
                    params![source_id, call_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            let id = match existing {
                Some((id, name, input, result)) => {
                    tx.execute(
                        "INSERT INTO tool_calls_fts(tool_calls_fts, rowid, name, input, result) VALUES('delete', ?1, ?2, ?3, ?4)",
                        params![id, name.unwrap_or_default(), input.unwrap_or_default(), result.unwrap_or_default()],
                    )?;
                    tx.execute(
                        "UPDATE tool_calls SET result_line = ?2, result_start = ?3, result_len = ?4, result_at = ?5, result = ?6,
                           result_truncated = ?7, result_hash = ?8, result_dup_of = ?9 WHERE id = ?1",
                        params![id, at_line.line as i64, at_line.start as i64, at_line.len as i64, at, text, truncated, hash, dup_of],
                    )?;
                    id
                }
                None => {
                    tx.execute(
                        "INSERT INTO tool_calls(source_id, call_id, result_line, result_start, result_len, result_at, result,
                           result_truncated, result_hash, result_dup_of)
                         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                        params![source_id, call_id, at_line.line as i64, at_line.start as i64, at_line.len as i64, at, text, truncated, hash, dup_of],
                    )?;
                    tx.last_insert_rowid()
                }
            };
            tx.execute(
                "INSERT INTO tool_calls_fts(rowid, name, input, result)
                   SELECT id, COALESCE(name, ''), COALESCE(input, ''), COALESCE(result, '') FROM tool_calls WHERE id = ?1",
                params![id],
            )?;
        }
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) fn restrict(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
pub(crate) fn restrict(_path: &Path, _mode: u32) {}
