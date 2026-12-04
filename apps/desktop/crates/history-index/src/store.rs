//! The SQLite adapter (`history-index.json` INDEX): `sources`, `turns`,
//! `tool_calls` and their FTS5 tables (`turns_fts` trigram, `tool_calls_fts`
//! porter), filled incrementally from
//! the raw files by [`HistoryIndex::ingest_file`].

use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::Serialize;

use crate::mask::Masker;
use crate::project::{Agent, Meta, Pointer, Projector, Row, Stats};

/// 2 = `tool_calls_fts` on `porter unicode61`, `secure_delete`, the
/// masker of the real-store scan. An older index is migrated on open.
pub const SCHEMA_VERSION: i64 = 2;

/// Rows a scoped substring / regex scan reads at most.
pub const SCAN_ROWS: usize = 200_000;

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
"#;

/// Trigram over prose (any substring); porter over tool output, the bulk of
/// the text: words, stems and phrases at about half the size.
const FTS: &str = r#"
CREATE VIRTUAL TABLE IF NOT EXISTS turns_fts USING fts5(
  text, content='turns', content_rowid='id', tokenize='trigram');
CREATE VIRTUAL TABLE IF NOT EXISTS tool_calls_fts USING fts5(
  name, input, result, content='tool_calls', content_rowid='id', tokenize='porter unicode61', detail='full');
"#;

/// FTS5 `secure-delete` (a delete rewrites the index leaves instead of
/// adding a tombstone) for the deletes that DROP content: a replaced file
/// and a replaced result. Off otherwise: a call row is deleted and
/// re-inserted with the same text when its result arrives (nothing
/// dropped), and secure-delete there made the build 7x slower.
fn fts_secure_delete(tx: &Connection, on: bool) -> rusqlite::Result<()> {
    let on = i64::from(on);
    tx.execute("INSERT INTO turns_fts(turns_fts, rank) VALUES('secure-delete', ?1)", params![on])?;
    tx.execute("INSERT INTO tool_calls_fts(tool_calls_fts, rank) VALUES('secure-delete', ?1)", params![on])?;
    Ok(())
}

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

/// Which tool calls [`HistoryIndex::scan_tool_calls`] reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scope<'a> {
    pub session_id: Option<&'a str>,
    /// `at` >= this (ms).
    pub after: Option<i64>,
    /// `at` < this (ms).
    pub before: Option<i64>,
}

/// What [`HistoryIndex::scan_tool_calls`] looks for.
pub enum TextMatch<'a> {
    Substring(&'a str),
    Regex(&'a regex::Regex),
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

    fn init(mut conn: Connection, wal: bool) -> rusqlite::Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        // Freed cells and pages are zeroed: a replaced or deleted row leaves
        // none of its bytes in the file.
        conn.pragma_update(None, "secure_delete", "ON")?;
        if wal {
            conn.pragma_update(None, "journal_mode", "WAL")?;
            conn.pragma_update(None, "synchronous", "NORMAL")?;
            // The WAL is truncated when it resets: no stale frames linger.
            conn.pragma_update(None, "journal_size_limit", 0)?;
        }
        conn.execute_batch(SCHEMA)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: Option<i64> = tx
            .query_row("SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'schema'", [], |r| r.get(0))
            .optional()?;
        match version {
            None => tx.execute_batch(FTS)?,
            Some(v) if v < SCHEMA_VERSION => migrate(&tx)?,
            Some(_) => {}
        }
        tx.execute(
            "INSERT INTO meta(key, value) VALUES('schema', ?1)
               ON CONFLICT(key) DO UPDATE SET value = excluded.value WHERE CAST(value AS INTEGER) < ?2",
            params![SCHEMA_VERSION.to_string(), SCHEMA_VERSION],
        )?;
        tx.commit()?;
        Ok(Self { conn })
    }

    /// The index schema version stored in the file.
    pub fn schema_version(&self) -> rusqlite::Result<i64> {
        self.conn.query_row("SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'schema'", [], |r| r.get(0))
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

    /// The `history` op's query installs an authorizer (#EXP-2341).
    pub fn connection_mut(&mut self) -> &mut Connection {
        &mut self.conn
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
    /// first. Turns: FTS5 trigram (any substring). Tool calls: the porter
    /// phrase of the query's words narrows, the literal query (`LIKE`) over
    /// name, input or result decides; a substring inside a word is
    /// [`Self::scan_tool_calls`]'s job. A query under 3 chars, or one with
    /// no word in it, is a `LIKE` scan.
    pub fn search(&self, query: &str, limit: usize) -> rusqlite::Result<Vec<Hit>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let limit = limit.clamp(1, 200) as i64;
        let fts = query.chars().count() >= 3 && query.chars().any(char::is_alphanumeric);
        let phrase = format!("\"{}\"", query.replace('"', "\"\""));
        let like = like_pattern(query);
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
              WHERE tool_calls_fts MATCH ?1
                AND (c.name LIKE ?3 ESCAPE '\\' OR c.input LIKE ?3 ESCAPE '\\' OR c.result LIKE ?3 ESCAPE '\\')
              ORDER BY c.at DESC LIMIT ?2"
        } else {
            "SELECT c.id, s.path, s.agent, s.session_id, s.native_id, c.at, COALESCE(c.name, ''),
                    substr(COALESCE(c.input, '') || ' ' || COALESCE(c.result, ''), 1, 160), c.line, c.byte_start, c.byte_len
               FROM tool_calls c JOIN sources s ON s.id = c.source_id
              WHERE (c.input LIKE ?1 ESCAPE '\\' OR c.result LIKE ?1 ESCAPE '\\') ORDER BY c.at DESC LIMIT ?2"
        };
        type Args<'a> = &'a [&'a dyn rusqlite::ToSql];
        let (turn_args, call_args): (Args, Args) = if fts {
            (params![phrase, limit], params![phrase, limit, like])
        } else {
            (params![like, limit], params![like, limit])
        };
        for (table, sql_text, args) in [("turn", turn_sql, turn_args), ("tool_call", call_sql, call_args)] {
            let mut stmt = self.conn.prepare(sql_text)?;
            let rows = stmt.query_map(args, |r| {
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

    /// A substring or regex INSIDE tool output (part of a word,
    /// punctuation: what the porter index cannot answer), as a SCOPED scan:
    /// the newest [`SCAN_ROWS`] tool calls of `scope` at most, newest first.
    /// A substring is case-insensitive (`instr` over the lowered name, input
    /// and result); a regex runs over them as written. `.1` = the scope held
    /// more rows than were scanned.
    pub fn scan_tool_calls(&self, scope: &Scope<'_>, text: &TextMatch<'_>, limit: usize) -> rusqlite::Result<(Vec<Hit>, bool)> {
        use rusqlite::types::Value as V;
        let limit = limit.clamp(1, 200);
        let mut filters = vec!["1 = 1".to_string()];
        let mut args: Vec<V> = Vec::new();
        if let Some(session) = scope.session_id {
            filters.push("s.session_id = ?".into());
            args.push(V::Text(session.to_string()));
        }
        if let Some(after) = scope.after {
            filters.push("c.at >= ?".into());
            args.push(V::Integer(after));
        }
        if let Some(before) = scope.before {
            filters.push("c.at < ?".into());
            args.push(V::Integer(before));
        }
        let body = "COALESCE(c.name, '') || char(10) || COALESCE(c.input, '') || char(10) || COALESCE(c.result, '')";
        let sql_text = format!(
            "SELECT c.id, s.path, s.agent, s.session_id, s.native_id, c.at, COALESCE(c.name, ''), {body},
                    c.line, c.byte_start, c.byte_len
               FROM tool_calls c JOIN sources s ON s.id = c.source_id
              WHERE {} ORDER BY c.at DESC, c.id DESC LIMIT {}",
            filters.join(" AND "),
            SCAN_ROWS + 1
        );
        let mut stmt = self.conn.prepare(&sql_text)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(args))?;
        let needle = match text {
            TextMatch::Substring(s) => Some(s.to_lowercase()),
            TextMatch::Regex(_) => None,
        };
        let (mut hits, mut scanned) = (Vec::new(), 0usize);
        while let Some(r) = rows.next()? {
            scanned += 1;
            if scanned > SCAN_ROWS {
                return Ok((hits, true));
            }
            let body: String = r.get(7)?;
            let found = match (text, &needle) {
                (TextMatch::Substring(_), Some(needle)) => {
                    body.to_lowercase().find(needle.as_str()).map(|at| (at, needle.len()))
                }
                (TextMatch::Regex(re), _) => re.find(&body).map(|m| (m.start(), m.len())),
                _ => None,
            };
            let Some((at, len)) = found else { continue };
            hits.push(Hit {
                table: "tool_call",
                id: r.get(0)?,
                path: r.get(1)?,
                agent: r.get(2)?,
                session_id: r.get(3)?,
                native_id: r.get(4)?,
                at: r.get(5)?,
                label: r.get(6)?,
                snippet: if needle.is_some() { window(&body.to_lowercase(), &body, at, len) } else { window(&body, &body, at, len) },
                line: r.get(8)?,
                start: r.get(9)?,
                len: r.get(10)?,
            });
            if hits.len() >= limit {
                break;
            }
        }
        Ok((hits, false))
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

/// About 60 chars either side of a match, the match in `[` `]`. `lowered`
/// is where `at` points when the match was found case-insensitively; a
/// window that would not land on char boundaries of `body` is cut from
/// `lowered` instead (lowercasing changed a byte length).
fn window(lowered: &str, body: &str, at: usize, len: usize) -> String {
    let text = if lowered.len() == body.len() { body } else { lowered };
    let floor = |mut i: usize| {
        while i > 0 && !text.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let (start, end) = (floor(at.saturating_sub(60)), floor((at + len + 60).min(text.len())));
    let (at, stop) = (floor(at), floor((at + len).min(text.len())));
    format!(
        "{}{}[{}]{}{}",
        if start > 0 { "…" } else { "" },
        &text[start..at],
        &text[at..stop],
        &text[stop..end],
        if end < text.len() { "…" } else { "" }
    )
}

/// `%query%` for `LIKE … ESCAPE '\\'`.
fn like_pattern(query: &str) -> String {
    format!("%{}%", query.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))
}

/// An older index, migrated in place (never dropped: the rows of raw files
/// the cap already deleted must stay): every stored text masked again with
/// the current masker, both FTS tables recreated and rebuilt.
fn migrate(tx: &Connection) -> rusqlite::Result<()> {
    let masker = Masker::default();
    tx.execute_batch("DROP TABLE IF EXISTS turns_fts; DROP TABLE IF EXISTS tool_calls_fts;")?;
    {
        let mut read = tx.prepare("SELECT id, text FROM turns")?;
        let mut write = tx.prepare("UPDATE turns SET text = ?2 WHERE id = ?1")?;
        let mut rows = read.query([])?;
        while let Some(r) = rows.next()? {
            let (id, text): (i64, String) = (r.get(0)?, r.get(1)?);
            let masked = masker.mask(&text);
            if masked != text {
                write.execute(params![id, masked])?;
            }
        }
    }
    {
        let mut read = tx.prepare("SELECT id, name, input, result FROM tool_calls")?;
        let mut write = tx.prepare("UPDATE tool_calls SET name = ?2, input = ?3, result = ?4 WHERE id = ?1")?;
        let mut rows = read.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let old: [Option<String>; 3] = [r.get(1)?, r.get(2)?, r.get(3)?];
            let new: [Option<String>; 3] = old.clone().map(|t| t.map(|t| masker.mask(&t)));
            if new != old {
                write.execute(params![id, new[0], new[1], new[2]])?;
            }
        }
    }
    tx.execute_batch(FTS)?;
    tx.execute_batch(
        "INSERT INTO turns_fts(turns_fts) VALUES('rebuild');
         INSERT INTO tool_calls_fts(tool_calls_fts) VALUES('rebuild');",
    )?;
    Ok(())
}

fn sql(err: rusqlite::Error) -> io::Error {
    io::Error::other(err)
}

fn reset_source(tx: &Connection, source_id: i64) -> rusqlite::Result<()> {
    fts_secure_delete(tx, true)?;
    tx.execute(
        "INSERT INTO turns_fts(turns_fts, rowid, text) SELECT 'delete', id, text FROM turns WHERE source_id = ?1",
        params![source_id],
    )?;
    tx.execute(
        "INSERT INTO tool_calls_fts(tool_calls_fts, rowid, name, input, result)
           SELECT 'delete', id, COALESCE(name, ''), COALESCE(input, ''), COALESCE(result, '') FROM tool_calls WHERE source_id = ?1",
        params![source_id],
    )?;
    fts_secure_delete(tx, false)?;
    tx.execute("DELETE FROM turns WHERE source_id = ?1", params![source_id])?;
    let calls = tx.execute("DELETE FROM tool_calls WHERE source_id = ?1", params![source_id])?;
    if calls > 0 {
        // A call's first version (no result yet) left a tombstone when its
        // result came: its terms stay in an old segment until a merge. A
        // replaced file is rare; merge now so none of its words survive.
        tx.execute("INSERT INTO tool_calls_fts(tool_calls_fts) VALUES('optimize')", [])?;
    }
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
                    // A result replacing an earlier one drops its text.
                    let drops = result.as_deref().is_some_and(|r| !r.is_empty());
                    if drops {
                        fts_secure_delete(tx, true)?;
                    }
                    tx.execute(
                        "INSERT INTO tool_calls_fts(tool_calls_fts, rowid, name, input, result) VALUES('delete', ?1, ?2, ?3, ?4)",
                        params![id, name.unwrap_or_default(), input.unwrap_or_default(), result.unwrap_or_default()],
                    )?;
                    if drops {
                        fts_secure_delete(tx, false)?;
                    }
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
