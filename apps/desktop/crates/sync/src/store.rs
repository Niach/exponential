//! Local store (masterplan-v3 §5.4) — rusqlite/WAL per-account SQLite with a
//! Zig-style generic column upsert. gpui-free.
//!
//! Semantics ported from the proven iOS engine (`ShapeClient.swift` 121-180 +
//! `SyncManager.applyBatch`) and the Zig generic upsert:
//!
//! * **One transaction per batch, never per row** — per-row writes were the
//!   iOS write-starvation bug. The writer lock is held only for the ~ms it
//!   takes to apply one batch; the HTTP long-poll happens entirely outside it.
//! * **The cursor is persisted in the SAME transaction as the rows it
//!   describes** — a rolled-back batch never advances the offset
//!   (at-least-once delivery + idempotent upserts).
//! * **The 409 path never deletes rows eagerly** (§5.6c): `mark_needs_refetch`
//!   only rewrites the `electric_offsets` row (persisting Electric's
//!   replacement handle when present) so stale rows stay readable; the refetch
//!   batch gets a synthetic [`ShapeMessage::MustRefetch`] prepended and
//!   `apply_batch` runs the `DELETE FROM {table}` + fresh `INSERT`s inside ONE
//!   commit — a reader never observes an empty table.
//! * **Known-column allowlist** (§5.4): incoming keys are filtered to the
//!   [`ShapeSpec::columns`] set and unknowns silently dropped — the
//!   conformance fixtures themselves carry a column no build models
//!   (`some_future_column`), and an unfiltered `INSERT` would wedge the shape
//!   in a permanent rollback/retry loop.
//! * **Scalars are bound as scalars** (§5.4 CRITICAL): never route
//!   `serde_json::Value` through its blanket `ToSql` impl — that JSON-encodes,
//!   storing `"title"` WITH quotes and `null` as the TEXT `null`. We match the
//!   variant and bind text / SQL `NULL`, pinning ONE canonical storage form —
//!   TEXT (§5.5); hydrate coerces to native types.

use std::fmt;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::types::Value as SqlValue;
use rusqlite::{params, Connection, OpenFlags, Row, TransactionBehavior};
use serde_json::{Map, Value};

use domain::app_records::{OutboxCall, OutboxEntry, OutboxState};

use crate::protocol::{RowKey, ShapeMessage, ShapeState};
use crate::shapes::{PkKind, ShapeSpec, SHAPES};

// The tolerant hydrate deserializers moved to `domain::hydrate` (§5.5 — the
// typed row structs live in `domain` and must not depend on `sync`);
// re-exported here so store-level callers/tests keep one import path.
pub use domain::hydrate::{
    tolerant_bool, tolerant_f64, tolerant_i64, tolerant_opt_bool, tolerant_opt_f64,
    tolerant_opt_i64, tolerant_opt_json,
};

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub enum StoreError {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    /// A message's key shape does not match the table's PK kind (e.g. a
    /// composite key on an `id` table) — the batch rolls back.
    KeyMismatch { table: &'static str },
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Sqlite(e) => write!(f, "sqlite: {e}"),
            StoreError::Io(e) => write!(f, "io: {e}"),
            StoreError::KeyMismatch { table } => {
                write!(f, "row key does not match pk kind of table {table}")
            }
        }
    }
}

impl std::error::Error for StoreError {}

impl StoreError {
    /// The file itself is broken: opening it again never helps.
    pub fn is_damaged(&self) -> bool {
        use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
        matches!(self, StoreError::Sqlite(err) if matches!(err.sqlite_error_code(), Some(DatabaseCorrupt | NotADatabase)))
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Sqlite(e)
    }
}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        StoreError::Io(e)
    }
}

type Result<T> = std::result::Result<T, StoreError>;

// ---------------------------------------------------------------------------
// Store
// ---------------------------------------------------------------------------

/// Cursor-state table DDL (§5.4 `electric_offsets`, extended with the iOS
/// `needs_refetch`/`is_live` markers so a quit between a 409 and its refetch
/// still resumes into the atomic replacement). `"offset"` is a SQLite
/// keyword: always quoted.
const OFFSETS_DDL: &str = r#"CREATE TABLE IF NOT EXISTS electric_offsets (
  shape          TEXT PRIMARY KEY,
  handle         TEXT NOT NULL,
  "offset"       TEXT NOT NULL,
  needs_refetch  INTEGER NOT NULL DEFAULT 0,
  is_live        INTEGER NOT NULL DEFAULT 0
)"#;

/// VAPP-235 (app-records.json `outbox`): the app record OUTBOX, local only
/// (no shape): one row per queued host call (`records_upsert` / `delete` /
/// `batch`), oldest first by `seq`, kept per account (this file) across a
/// restart. `writes` = the entry's writes as JSON.
const OUTBOX_DDL: &str = r#"CREATE TABLE IF NOT EXISTS app_record_outbox (
  write_id  TEXT PRIMARY KEY,
  seq       INTEGER NOT NULL,
  app_id    TEXT NOT NULL,
  call      TEXT NOT NULL,
  writes    TEXT NOT NULL,
  at        TEXT NOT NULL,
  state     TEXT NOT NULL DEFAULT 'pending',
  acked_at  TEXT
)"#;

/// #EXP-1380 (chats.json WINDOW): a chat reads its NEWEST messages by
/// `root_id` ([`ShapeStore::read_newest_messages`]) and its result cards
/// ([`ShapeStore::read_result_cards`]); without this every chat open was a
/// scan of the whole table (only the pk was indexed).
pub const MESSAGES_ROOT_INDEX: &str =
    r#"CREATE INDEX IF NOT EXISTS "messages_root_created" ON "messages" ("root_id", "created_at", "id")"#;

/// #EXP-1821: the CLI daemon's pickup reads only the messages of the
/// sessions it runs ([`ShapeStore::read_where_in`]), never the
/// whole table.
pub const MESSAGES_SESSION_INDEX: &str =
    r#"CREATE INDEX IF NOT EXISTS "messages_session" ON "messages" ("session_id")"#;

/// The per-account SQLite store. One writer connection behind a `Mutex` (WAL
/// single-writer) plus read-only WAL connections for hydration queries that
/// never block on the writer (§5.4): one the background threads share, and
/// one only the UI thread reads through.
pub struct ShapeStore {
    writer: Mutex<Connection>,
    reader: Mutex<Connection>,
    /// #EXP-2555: the UI thread's own read connection. Sharing the
    /// background's, the UI thread queued behind the off-main hydrate's page
    /// reads; on a cold start (the page cache empty after a reboot) it
    /// waited 3-35 s at a time for 1:45 min (`[hang] the main thread waited
    /// 34651 ms on sync.reader`). Only the thread `main_wait` marks locks
    /// it, so no other thread ever holds it.
    main_reader: Mutex<Connection>,
}

impl ShapeStore {
    /// Open (creating if needed) the store at `path` — e.g.
    /// `{data_dir}/accounts/{account_id}/sync-v2.sqlite` (§5.4). Applies the
    /// §5.4 pragmas and ensures the `electric_offsets` + 16 shape tables.
    ///
    /// Do NOT declare cross-table FOREIGN KEYs (§5.4): Electric delivers rows
    /// per-shape in independent streams, so a child can arrive before its
    /// parent; referential integrity is a query-time concern.
    pub fn open(path: &Path) -> Result<ShapeStore> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let writer = Connection::open(path)?;
        // execute_batch steps through (and discards) pragma result rows.
        writer.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000;",
        )?;
        writer.execute_batch(OFFSETS_DDL)?;
        writer.execute_batch(OUTBOX_DDL)?;
        for spec in &SHAPES {
            writer.execute_batch(&spec.ddl())?;
            // Additive schema healing: `CREATE TABLE IF NOT EXISTS` is a no-op
            // on a pre-existing table, so a build that grows a ShapeSpec column
            // would otherwise `INSERT` into a column the on-disk table lacks —
            // `no such column` → every batch rolls back → the shape wedges in
            // a permanent retry loop (the §5.4 wedge, from the disk side).
            // ALTER in any spec column the table is missing (all TEXT; removed
            // columns are left in place — hydrate ignores unknown fields).
            heal_missing_columns(&writer, spec)?;
        }
        // #EXP-1380: every store, a new one or an existing one (IF NOT
        // EXISTS), gets the chat page's index.
        writer.execute_batch(MESSAGES_ROOT_INDEX)?;
        writer.execute_batch(MESSAGES_SESSION_INDEX)?;
        let open_reader = || -> Result<Connection> {
            let reader = Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            reader.execute_batch("PRAGMA busy_timeout=5000;")?;
            Ok(reader)
        };
        Ok(ShapeStore {
            writer: Mutex::new(writer),
            reader: Mutex::new(open_reader()?),
            main_reader: Mutex::new(open_reader()?),
        })
    }

    /// #EXP-2653: the write connection; a main-thread wait here (behind a
    /// shape thread's whole batch transaction) reads `wait(sync.writer)`.
    fn lock_writer(&self) -> std::sync::MutexGuard<'_, Connection> {
        let _wait = main_wait::wait("sync.writer");
        self.writer.lock().expect("writer poisoned")
    }

    /// #EXP-2653: a read connection: the UI thread's own
    /// ([`Self::main_reader`], #EXP-2555), else the one the background
    /// threads share (the off-main page reads).
    fn lock_reader(&self) -> std::sync::MutexGuard<'_, Connection> {
        if main_wait::is_main_thread() {
            let _wait = main_wait::wait("sync.main_reader");
            return self.main_reader.lock().expect("main reader poisoned");
        }
        let _wait = main_wait::wait("sync.reader");
        self.reader.lock().expect("reader poisoned")
    }

    /// #EDE-238: a store another process syncs, opened READ-ONLY (both
    /// connections): eDE's shell reads the login's holder's store (one
    /// store, one sync per login) and never writes it; a write errors.
    /// `None`-free: the file must exist (the holder created it).
    pub fn open_read_only(path: &Path) -> Result<ShapeStore> {
        let open = || -> Result<Connection> {
            let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
            conn.execute_batch("PRAGMA busy_timeout=5000;")?;
            Ok(conn)
        };
        Ok(ShapeStore { writer: Mutex::new(open()?), reader: Mutex::new(open()?), main_reader: Mutex::new(open()?) })
    }

    // -- cursor state --------------------------------------------------------

    /// Read the persisted cursor state for a shape (read-only connection).
    /// #EXP-1727: a Local desktop's store is authoritative: every shape is
    /// live with no pipeline behind it.
    pub fn mark_live(&self, shapes: &[&str]) -> Result<()> {
        let conn = self.lock_writer();
        for shape in shapes {
            upsert_state(&conn, shape, &ShapeState { handle: String::new(), offset: String::new(), needs_refetch: false, is_live: true })?;
        }
        Ok(())
    }

    pub fn shape_state(&self, shape: &str) -> Result<Option<ShapeState>> {
        let conn = self.lock_reader();
        let mut stmt = conn.prepare_cached(
            r#"SELECT handle, "offset", needs_refetch, is_live
               FROM electric_offsets WHERE shape = ?1"#,
        )?;
        let mut rows = stmt.query(params![shape])?;
        match rows.next()? {
            Some(row) => Ok(Some(ShapeState {
                handle: row.get(0)?,
                offset: row.get(1)?,
                needs_refetch: row.get::<_, i64>(2)? != 0,
                is_live: row.get::<_, i64>(3)? != 0,
            })),
            None => Ok(None),
        }
    }

    /// The 409 / inline-must-refetch path (§5.6c step 1): persist the
    /// [`ShapeState::refetch_marker`] — replacement handle (when Electric sent
    /// one), `offset=-1`, `needs_refetch` — WITHOUT deleting any table rows.
    /// Stale rows stay visible until the refetch batch atomically replaces
    /// them; the marker survives a quit so a relaunch still resumes into the
    /// atomic replacement (iOS `ShapeClient.swift:121-135` parity).
    pub fn mark_needs_refetch(
        &self,
        shape: &str,
        replacement_handle: Option<&str>,
    ) -> Result<()> {
        let state = ShapeState::refetch_marker(replacement_handle);
        let conn = self.lock_writer();
        upsert_state(&conn, shape, &state)?;
        Ok(())
    }

    // -- batch apply ---------------------------------------------------------

    /// Atomically apply one decoded poll batch (§5.4): every message plus the
    /// new cursor `state` (when `Some`) inside ONE `BEGIN IMMEDIATE … COMMIT`.
    /// If anything fails the whole batch rolls back — rows and cursor stay
    /// exactly as they were, and the next poll re-requests the same offset.
    ///
    /// [`ShapeMessage::MustRefetch`] is handled as `DELETE FROM {table}` so
    /// the §5.6c synthetic head (prepended by the client on the post-409
    /// refetch) shares one commit with the fresh inserts — no empty-table
    /// flicker for readers.
    pub fn apply_batch(
        &self,
        spec: &ShapeSpec,
        msgs: &[ShapeMessage],
        state: Option<&ShapeState>,
    ) -> Result<()> {
        self.with_batch(spec, |tx| -> Result<((), bool)> {
            tx.apply(msgs)?;
            if let Some(state) = state {
                tx.set_state(state)?;
            }
            Ok(((), true))
        })
    }

    /// #ERR-54: one response's ONE `BEGIN IMMEDIATE … COMMIT`, written a
    /// bounded batch at a time. `f` applies batches through the [`BatchTx`]
    /// and returns `(value, commit)`: `commit == false` (or an error) rolls
    /// the whole response back, rows and cursor alike.
    pub fn with_batch<T, E: From<StoreError>>(
        &self,
        spec: &ShapeSpec,
        f: impl FnOnce(&mut BatchTx<'_>) -> std::result::Result<(T, bool), E>,
    ) -> std::result::Result<T, E> {
        let _span = tracing::debug_span!("sync.write_batch", shape = spec.name).entered();
        let mut conn = self.lock_writer();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StoreError::from)?;
        let mut batch = BatchTx { tx: &tx, spec_name: spec.name, spec };
        let (value, commit) = f(&mut batch)?;
        if commit {
            tx.commit().map_err(StoreError::from)?; // ONE commit per response — never per row
        }
        Ok(value)
    }

    // -- leaving a team (#FEED-328) -------------------------------------------

    /// #FEED-328 (team-leave.json): drop the left team from the store in ONE
    /// transaction: [`domain::team_leave::team_leave_drops`] over the synced
    /// tables (the shape registry's, in its order, each with its on-disk
    /// columns) = the `teams` row by `id` and, in every table with a
    /// `team_id` column, the team's rows. Local-only tables (the outbox, the
    /// cursors) are never touched. Answers each table's dropped keys, for
    /// the collections to drop the same rows.
    pub fn drop_team(&self, team_id: &str) -> Result<Vec<(&'static ShapeSpec, Vec<RowKey>)>> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut tables: Vec<(&'static str, Vec<String>)> = Vec::with_capacity(SHAPES.len());
        for spec in &SHAPES {
            let mut stmt = tx.prepare_cached("SELECT name FROM pragma_table_info(?1)")?;
            let columns = stmt
                .query_map(params![spec.name], |row| row.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<String>, _>>()?;
            tables.push((spec.name, columns));
        }
        let mut dropped = Vec::new();
        for (table, column) in domain::team_leave::team_leave_drops(&tables) {
            let Some(spec) = crate::shapes::shape_by_name(&table) else {
                continue;
            };
            let pk = spec.pk_columns();
            let select = format!(
                "SELECT {} FROM \"{}\" WHERE \"{column}\" = ?1",
                pk.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", "),
                spec.name
            );
            let keys = {
                let mut stmt = tx.prepare(&select)?;
                let keys = stmt
                    .query_map(params![team_id], |row| {
                        Ok(match spec.pk {
                            PkKind::Id => RowKey::Single(row.get(0)?),
                            PkKind::IssueLabelPair => RowKey::Pair(row.get(0)?, row.get(1)?),
                        })
                    })?
                    .collect::<std::result::Result<Vec<RowKey>, _>>()?;
                keys
            };
            if keys.is_empty() {
                continue;
            }
            tx.execute(&format!("DELETE FROM \"{}\" WHERE \"{column}\" = ?1", spec.name), params![team_id])?;
            dropped.push((spec, keys));
        }
        tx.commit()?;
        Ok(dropped)
    }

    // -- hydrate reads (§5.5) -------------------------------------------------

    /// Read every row of a shape as a JSON object (snake_case keys, TEXT/NULL
    /// values re-wrapped as JSON) for tolerant deserialization into `domain`
    /// structs. Uses the read-only WAL connection — never blocks the writer.
    pub fn read_all(&self, spec: &ShapeSpec) -> Result<Vec<Map<String, Value>>> {
        let conn = self.lock_reader();
        let mut stmt = conn.prepare_cached(&format!("SELECT * FROM \"{}\"", spec.name))?;
        let names: Vec<String> = stmt
            .column_names()
            .into_iter()
            .map(|s| s.to_string())
            .collect();
        let mut rows = stmt.query([])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(row_to_map(row, &names)?);
        }
        Ok(out)
    }

    /// #EXP-2445: one page of [`Self::read_all`]: at most `limit` rows in
    /// primary-key order, after the row keyed `after` (`None` = from the
    /// start); the next page starts after [`Self::page_key`] of this one's
    /// last row. A wholesale read held the whole table twice (the raw maps,
    /// then the decoded rows); paging holds one page of maps at a time.
    pub fn read_page(&self, spec: &ShapeSpec, after: Option<&RowKey>, limit: usize) -> Result<Vec<Map<String, Value>>> {
        let pk_list = spec.pk_columns().iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", ");
        let mut binds = match after {
            Some(key) => key_values(spec, key)?,
            None => Vec::new(),
        };
        let filter = if binds.is_empty() {
            String::new()
        } else {
            let placeholders = (1..=binds.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
            format!("WHERE ({pk_list}) > ({placeholders}) ")
        };
        binds.push(limit.to_string());
        let conn = self.lock_reader();
        let mut stmt = conn.prepare_cached(&format!("SELECT * FROM \"{}\" {filter}ORDER BY {pk_list} LIMIT CAST(?{} AS INTEGER)", spec.name, binds.len()))?;
        let names: Vec<String> = stmt.column_names().into_iter().map(|s| s.to_string()).collect();
        let mut rows = stmt.query(rusqlite::params_from_iter(binds))?;
        let mut out = Vec::with_capacity(limit.min(4096));
        while let Some(row) = rows.next()? {
            out.push(row_to_map(row, &names)?);
        }
        Ok(out)
    }

    /// #EXP-2445: the primary key of a row [`Self::read_page`] returned (the
    /// next page's `after`); `None` = a key column is not text.
    pub fn page_key(spec: &ShapeSpec, row: &Map<String, Value>) -> Option<RowKey> {
        let text = |column: &str| row.get(column).and_then(Value::as_str).map(str::to_string);
        match spec.pk {
            PkKind::Id => Some(RowKey::Single(text("id")?)),
            PkKind::IssueLabelPair => Some(RowKey::Pair(text("issue_id")?, text("label_id")?)),
        }
    }

    /// Point-read one row by its primary key (§5.8 — the foreground drain
    /// re-hydrates exactly the touched rows after a batch commits). `None`
    /// means the row no longer exists (it was a delete) — the collections
    /// layer removes it from the in-memory map.
    pub fn read_by_key(
        &self,
        spec: &ShapeSpec,
        key: &RowKey,
    ) -> Result<Option<Map<String, Value>>> {
        let pk_cols = spec.pk_columns();
        let pk_vals = key_values(spec, key)?;
        let where_clause = pk_cols
            .iter()
            .enumerate()
            .map(|(i, c)| format!("\"{c}\" = ?{}", i + 1))
            .collect::<Vec<_>>()
            .join(" AND ");
        let conn = self.lock_reader();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT * FROM \"{}\" WHERE {where_clause}",
            spec.name
        ))?;
        let names: Vec<String> = stmt
            .column_names()
            .into_iter()
            .map(|s| s.to_string())
            .collect();
        let mut rows = stmt.query(rusqlite::params_from_iter(pk_vals))?;
        match rows.next()? {
            Some(row) => Ok(Some(row_to_map(row, &names)?)),
            None => Ok(None),
        }
    }

    /// Rows whose TEXT `column` sorts at or after `bound` — the cheap
    /// pre-filter for time-windowed scans (EXP-562: the trigger hosts want
    /// the last ~25h of `issue_events`, not the whole table, on every 30s
    /// beat).
    ///
    /// The comparison is SQLite's raw byte compare over the ONE canonical
    /// storage form (§5.4 — every column is TEXT), which is a guaranteed
    /// **superset** of the real timestamp window for both wire forms Electric
    /// and Postgres emit: the space form `2026-08-18 06:00:00.123+00` sorts
    /// lexicographically exactly like it sorts chronologically, and the RFC
    /// 3339 form `2026-08-18T06:00:00Z` differs only at the separator, where
    /// `'T' > ' '` — so a T-form row can be over-included on the bound's own
    /// day, never excluded. Callers MUST re-filter exactly (parse the value
    /// and compare in ms); pass a `bound` rendered with a margin below the
    /// real cutoff to keep that guarantee. SQL NULLs never compare true, so
    /// timestamp-less rows are excluded — they carry no usable time anyway.
    ///
    /// No index backs this: the tables are small enough that a TEXT range
    /// scan beats maintaining one, and the alternative was hydrating every
    /// row. A covering index on the scanned column is the follow-up if a
    /// table ever grows past that.
    pub fn read_where_ge(
        &self,
        spec: &ShapeSpec,
        column: &str,
        bound: &str,
    ) -> Result<Vec<Map<String, Value>>> {
        // The column name is interpolated into the SQL, so it must come from
        // the shape's own allowlist — never from a caller's string.
        if !spec.columns.contains(&column) {
            return Err(StoreError::Sqlite(rusqlite::Error::InvalidColumnName(
                column.to_string(),
            )));
        }
        let conn = self.lock_reader();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT * FROM \"{}\" WHERE \"{column}\" >= ?1",
            spec.name
        ))?;
        let names: Vec<String> = stmt
            .column_names()
            .into_iter()
            .map(|s| s.to_string())
            .collect();
        let mut rows = stmt.query(params![bound])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(row_to_map(row, &names)?);
        }
        Ok(out)
    }

    // -- the chat store's arrival order (#EXP-2018) ---------------------------

    /// #EXP-2018 (chat-store.json MESSAGES BY ARRIVAL): up to `limit`
    /// `messages` rows from the local arrival position `from` on (the
    /// table's rowid, inclusive), in arrival order, each with its position.
    /// An upsert keeps a row's position; an insert takes the next one, so a
    /// row that reaches this device late is read here whatever its
    /// `created_at`.
    pub fn read_messages_by_arrival(&self, from: i64, limit: usize) -> Result<Vec<(i64, Map<String, Value>)>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let maps = self.read_rows(
            r#"SELECT rowid AS "__arrival", * FROM "messages" WHERE rowid >= ?1 ORDER BY rowid LIMIT ?2"#,
            &[&from as &dyn rusqlite::ToSql, &limit],
        )?;
        Ok(maps
            .into_iter()
            .filter_map(|mut map| {
                let at = map.remove("__arrival")?;
                let at = at.as_i64().or_else(|| at.as_str().and_then(|text| text.parse().ok()))?;
                Some((at, map))
            })
            .collect())
    }

    /// #EXP-2018: the newest arrival position of `messages` (0 = empty).
    pub fn messages_arrival_max(&self) -> Result<i64> {
        let conn = self.lock_reader();
        Ok(conn.query_row(r#"SELECT COALESCE(MAX(rowid), 0) FROM "messages""#, [], |row| row.get(0))?)
    }

    // -- the chat page (#EXP-1380) ------------------------------------------

    /// The newest `limit` messages of `root_id`'s tree, newest first
    /// (Android `rawObserveNewestByRoot`), off `messages_root_created`.
    pub fn read_newest_messages(&self, root_id: &str, limit: usize) -> Result<Vec<Map<String, Value>>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        self.read_rows(
            r#"SELECT * FROM "messages" WHERE "root_id" = ?1 ORDER BY "created_at" DESC, "id" DESC LIMIT ?2"#,
            &[&root_id as &dyn rusqlite::ToSql, &limit],
        )
    }

    /// The messages `ids` names (the ones that exist).
    pub fn read_messages_by_ids(&self, ids: &[&str]) -> Result<Vec<Map<String, Value>>> {
        let mut out = Vec::new();
        // Under SQLite's bound-parameter cap.
        for chunk in ids.chunks(500) {
            let marks = (1..=chunk.len()).map(|n| format!("?{n}")).collect::<Vec<_>>().join(", ");
            let params: Vec<&dyn rusqlite::ToSql> = chunk.iter().map(|id| id as &dyn rusqlite::ToSql).collect();
            out.extend(self.read_rows(&format!(r#"SELECT * FROM "messages" WHERE "id" IN ({marks})"#), &params)?);
        }
        Ok(out)
    }

    /// #EXP-1821: the rows whose TEXT `column` is one of `values` — a
    /// daemon pass's narrow read (the messages of its sessions, off
    /// [`MESSAGES_SESSION_INDEX`]; the move events) instead of hydrating
    /// the whole table with [`Self::read_all`]. No values = no rows.
    pub fn read_where_in(
        &self,
        spec: &ShapeSpec,
        column: &str,
        values: &[&str],
    ) -> Result<Vec<Map<String, Value>>> {
        // The column name is interpolated into the SQL: the shape's own
        // allowlist only, never a caller's string.
        if !spec.columns.contains(&column) {
            return Err(StoreError::Sqlite(rusqlite::Error::InvalidColumnName(column.to_string())));
        }
        let mut out = Vec::new();
        // Under SQLite's bound-parameter cap.
        for chunk in values.chunks(500) {
            let marks = (1..=chunk.len()).map(|n| format!("?{n}")).collect::<Vec<_>>().join(", ");
            let params: Vec<&dyn rusqlite::ToSql> = chunk.iter().map(|id| id as &dyn rusqlite::ToSql).collect();
            out.extend(self.read_rows(&format!(r#"SELECT * FROM "{}" WHERE "{column}" IN ({marks})"#, spec.name), &params)?);
        }
        Ok(out)
    }

    /// EXP-1930: the messages of ONE session created at or after `since`
    /// (an RFC 3339 instant): a voice call's reply watch reads only the
    /// call's own rows, never the whole conversation, off
    /// [`MESSAGES_SESSION_INDEX`].
    pub fn read_session_messages_since(&self, session_id: &str, since: &str) -> Result<Vec<Map<String, Value>>> {
        self.read_rows(
            r#"SELECT * FROM "messages" WHERE "session_id" = ?1 AND "created_at" >= ?2"#,
            &[&session_id as &dyn rusqlite::ToSql, &since],
        )
    }

    /// results-tab.json: `root_id`'s result CANDIDATES over the whole chat
    /// = its session-authored card rows, oldest first (Android
    /// `rawObserveResultCardsByRoot`).
    pub fn read_result_cards(&self, root_id: &str) -> Result<Vec<Map<String, Value>>> {
        self.read_rows(
            r#"SELECT * FROM "messages" WHERE "root_id" = ?1
               AND "author_session_id" IS NOT NULL AND "author_session_id" != ''
               AND "card" IS NOT NULL AND "card" != 'null'
               ORDER BY "created_at", "id""#,
            &[&root_id as &dyn rusqlite::ToSql],
        )
    }

    /// `sql`'s rows as JSON objects (the read-only connection).
    fn read_rows(&self, sql: &str, params: &[&dyn rusqlite::ToSql]) -> Result<Vec<Map<String, Value>>> {
        let conn = self.lock_reader();
        let mut stmt = conn.prepare_cached(sql)?;
        let names: Vec<String> = stmt.column_names().into_iter().map(|s| s.to_string()).collect();
        let mut rows = stmt.query(params)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(row_to_map(row, &names)?);
        }
        Ok(out)
    }

    /// The query plan SQLite picks for `sql` (tests: the index is used).
    pub fn explain(&self, sql: &str) -> Result<String> {
        let conn = self.lock_reader();
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
        let details = stmt
            .query_map([], |row| row.get::<_, String>(3))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        Ok(details.join("\n"))
    }

    // -- the app record outbox (VAPP-235) --------------------------------------

    /// Every outbox entry, oldest first (a row that no longer parses is
    /// skipped).
    pub fn outbox_entries(&self) -> Result<Vec<OutboxEntry>> {
        let conn = self.lock_reader();
        let mut stmt = conn.prepare_cached(
            "SELECT write_id, app_id, call, writes, at, state, acked_at FROM app_record_outbox ORDER BY seq",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (write_id, app_id, call, writes, at, state, acked_at) = row?;
            let (Some(call), Some(state), Ok(writes)) =
                (OutboxCall::parse(&call), OutboxState::parse(&state), serde_json::from_str(&writes))
            else {
                continue;
            };
            out.push(OutboxEntry { write_id, app_id, call, writes, at, state, acked_at });
        }
        Ok(out)
    }

    /// Queue an entry behind every other one.
    pub fn outbox_push(&self, entry: &OutboxEntry) -> Result<()> {
        let writes = serde_json::to_string(&entry.writes).unwrap_or_else(|_| "[]".into());
        let conn = self.lock_writer();
        conn.execute(
            "INSERT INTO app_record_outbox (write_id, seq, app_id, call, writes, at, state, acked_at)
             VALUES (?1, (SELECT COALESCE(MAX(seq), 0) + 1 FROM app_record_outbox), ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(write_id) DO NOTHING",
            params![
                entry.write_id,
                entry.app_id,
                entry.call.as_str(),
                writes,
                entry.at,
                entry.state.as_str(),
                entry.acked_at
            ],
        )?;
        Ok(())
    }

    /// An entry landed: `acked` at `acked_at` (it keeps overlaying until the
    /// shape reflects it).
    pub fn outbox_ack(&self, write_id: &str, acked_at: &str) -> Result<()> {
        let conn = self.lock_writer();
        conn.execute(
            "UPDATE app_record_outbox SET state = 'acked', acked_at = ?2 WHERE write_id = ?1",
            params![write_id, acked_at],
        )?;
        Ok(())
    }

    /// Drop entries (refused, dropped or pruned).
    pub fn outbox_remove(&self, write_ids: &[&str]) -> Result<()> {
        let mut conn = self.lock_writer();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for write_id in write_ids {
            tx.execute("DELETE FROM app_record_outbox WHERE write_id = ?1", params![write_id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Row count of a shape table (read-only connection) — cheap UI/test probe.
    pub fn count(&self, spec: &ShapeSpec) -> Result<i64> {
        let conn = self.lock_reader();
        let n = conn.query_row(
            &format!("SELECT COUNT(*) FROM \"{}\"", spec.name),
            [],
            |row| row.get(0),
        )?;
        Ok(n)
    }
}

/// Re-wrap one SQLite row as a JSON object (snake_case keys, TEXT/NULL values
/// as JSON) for the §5.5 tolerant hydrate into `domain` structs.
fn row_to_map(row: &Row<'_>, names: &[String]) -> Result<Map<String, Value>> {
    let mut obj = Map::with_capacity(names.len());
    for (i, name) in names.iter().enumerate() {
        let value = match row.get_ref(i)? {
            rusqlite::types::ValueRef::Null => Value::Null,
            rusqlite::types::ValueRef::Text(t) => {
                Value::String(String::from_utf8_lossy(t).into_owned())
            }
            rusqlite::types::ValueRef::Integer(n) => Value::from(n),
            rusqlite::types::ValueRef::Real(r) => Value::from(r),
            rusqlite::types::ValueRef::Blob(_) => Value::Null,
        };
        obj.insert(name.clone(), value);
    }
    Ok(obj)
}

// ---------------------------------------------------------------------------
// Generic apply internals (Zig-style, table-agnostic)
// ---------------------------------------------------------------------------

/// Bring an existing table up to the current [`ShapeSpec::columns`] set by
/// adding any missing columns as `TEXT` (see the §5.4 wedge note at the call
/// site). Purely additive — never drops or retypes.
///
/// When a column is actually added it starts as SQL NULL on every
/// pre-existing row, and incremental sync never backfills it (Electric only
/// sends rows that CHANGE) — so the shape's `needs_refetch` marker is stamped
/// in the same breath, forcing a full re-snapshot that repopulates real
/// values (the iOS v9 boards-migration parity; reuses the 409 refetch
/// path, so stale rows stay readable until the atomic swap). Without this, a
/// self-updated build hydrated e.g. a newly-added `icon` column as explicit
/// JSON null on every old row indefinitely.
fn heal_missing_columns(conn: &Connection, spec: &ShapeSpec) -> Result<()> {
    let existing: Vec<String> = {
        let mut stmt = conn.prepare(&format!("PRAGMA table_info(\"{}\")", spec.name))?;
        let names = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        names
    };
    let mut added_any = false;
    for col in spec.columns {
        if !existing.iter().any(|name| name == col) {
            conn.execute_batch(&format!(
                "ALTER TABLE \"{}\" ADD COLUMN \"{col}\" TEXT",
                spec.name
            ))?;
            added_any = true;
        }
    }
    if added_any {
        // No replacement handle: `request_params` then sends a bare
        // `offset=-1` — a brand-new snapshot of the same shape.
        upsert_state(conn, spec.name, &ShapeState::refetch_marker(None))?;
    }
    Ok(())
}

fn upsert_state(conn: &Connection, shape: &str, state: &ShapeState) -> Result<()> {
    conn.execute(
        r#"INSERT INTO electric_offsets (shape, handle, "offset", needs_refetch, is_live)
           VALUES (?1, ?2, ?3, ?4, ?5)
           ON CONFLICT(shape) DO UPDATE
             SET handle = ?2, "offset" = ?3, needs_refetch = ?4, is_live = ?5"#,
        params![
            shape,
            state.handle,
            state.offset,
            state.needs_refetch as i64,
            state.is_live as i64
        ],
    )?;
    Ok(())
}

/// The PK values a [`RowKey`] carries for this table, or a mismatch error.
fn key_values(spec: &ShapeSpec, key: &RowKey) -> Result<Vec<String>> {
    match (spec.pk, key) {
        (PkKind::Id, RowKey::Single(id)) => Ok(vec![id.clone()]),
        (PkKind::IssueLabelPair, RowKey::Pair(a, b)) => Ok(vec![a.clone(), b.clone()]),
        _ => Err(StoreError::KeyMismatch { table: spec.name }),
    }
}

/// Dynamic `INSERT … ON CONFLICT(pk) DO UPDATE SET col=excluded.col, …` over
/// exactly the allowlisted columns present in the message (§5.4). Partial
/// updates touch only the delivered columns; unknown wire columns are
/// silently dropped; PK values missing from the value object are injected
/// from the row key.
fn upsert_row(
    conn: &Connection,
    spec: &ShapeSpec,
    key: &RowKey,
    value: &Map<String, Value>,
) -> Result<()> {
    let pk_cols = spec.pk_columns();
    let pk_vals = key_values(spec, key)?;

    // Known-column allowlist filter (serde_json's BTreeMap iteration makes the
    // column order deterministic → stable prepared-statement cache hits).
    let mut cols: Vec<&str> = Vec::with_capacity(value.len());
    let mut binds: Vec<SqlValue> = Vec::with_capacity(value.len() + pk_cols.len());
    for (col, val) in value {
        if spec.columns.contains(&col.as_str()) {
            cols.push(col.as_str());
            binds.push(bind_value(val));
        }
    }
    // Inject PK values from the key when the value object lacks them (delete
    // markers aside, Electric always sends them — this covers partial rows).
    for (pk_col, pk_val) in pk_cols.iter().copied().zip(&pk_vals) {
        if !cols.contains(&pk_col) {
            cols.push(pk_col);
            binds.push(SqlValue::Text(pk_val.clone()));
        }
    }

    let col_list = cols
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let placeholders = (1..=cols.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let pk_list = pk_cols
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let updates = cols
        .iter()
        .filter(|c| !pk_cols.iter().any(|pk| pk == *c))
        .map(|c| format!("\"{c}\" = excluded.\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let conflict = if updates.is_empty() {
        "DO NOTHING".to_string()
    } else {
        format!("DO UPDATE SET {updates}")
    };
    let sql = format!(
        "INSERT INTO \"{}\" ({col_list}) VALUES ({placeholders}) ON CONFLICT({pk_list}) {conflict}",
        spec.name
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    stmt.execute(rusqlite::params_from_iter(binds))?;
    Ok(())
}

/// `DELETE … WHERE pk = ?` (or `issue_id = ? AND label_id = ?`) — the id
/// always comes from the key, never from the (possibly absent) value (§5.2).
fn delete_by_key(conn: &Connection, spec: &ShapeSpec, key: &RowKey) -> Result<()> {
    let pk_cols = spec.pk_columns();
    let pk_vals = key_values(spec, key)?;
    let where_clause = pk_cols
        .iter()
        .enumerate()
        .map(|(i, c)| format!("\"{c}\" = ?{}", i + 1))
        .collect::<Vec<_>>()
        .join(" AND ");
    let sql = format!("DELETE FROM \"{}\" WHERE {where_clause}", spec.name);
    let mut stmt = conn.prepare_cached(&sql)?;
    stmt.execute(rusqlite::params_from_iter(
        pk_vals.into_iter().map(SqlValue::Text),
    ))?;
    Ok(())
}

/// §5.4 CRITICAL: bind the underlying scalar, never `serde_json::Value`'s
/// blanket `ToSql` (which JSON-re-encodes: `"First issue"` WITH quotes, JSON
/// `null` as the TEXT `null`). Every scalar is normalized to its TEXT form —
/// the ONE canonical storage form (§5.5); real SQL `NULL` for JSON null;
/// arrays/objects (e.g. the stale fixture `description` object) as JSON text.
fn bind_value(v: &Value) -> SqlValue {
    match v {
        Value::String(s) => SqlValue::Text(s.clone()), // the text, NO quotes
        Value::Number(n) => SqlValue::Text(n.to_string()), // keep TEXT so hydrate coerces
        Value::Bool(b) => SqlValue::Text(if *b { "t" } else { "f" }.to_string()),
        Value::Null => SqlValue::Null, // real SQL NULL
        other => SqlValue::Text(serde_json::to_string(other).expect("serializing JSON value")),
    }
}

/// #ERR-54: the open transaction of [`ShapeStore::with_batch`].
pub struct BatchTx<'a> {
    tx: &'a rusqlite::Transaction<'a>,
    spec_name: &'static str,
    spec: &'a ShapeSpec,
}

impl BatchTx<'_> {
    /// Applies `msgs` inside the transaction. [`ShapeMessage::MustRefetch`]
    /// is `DELETE FROM {table}`, so the §5.6c synthetic head (prepended by
    /// the client on the post-409 refetch) shares one commit with the fresh
    /// inserts — no empty-table flicker for readers.
    pub fn apply(&mut self, msgs: &[ShapeMessage]) -> Result<()> {
        for msg in msgs {
            match msg {
                ShapeMessage::Insert { key, value } | ShapeMessage::Update { key, value } => {
                    upsert_row(self.tx, self.spec, key, value)?;
                }
                ShapeMessage::Delete { key } => {
                    delete_by_key(self.tx, self.spec, key)?;
                }
                ShapeMessage::MustRefetch => {
                    self.tx.execute(&format!("DELETE FROM \"{}\"", self.spec_name), [])?;
                }
                ShapeMessage::UpToDate => { /* no row effect */ }
            }
        }
        Ok(())
    }

    /// Persists the shape's new cursor inside the same transaction (§5.4).
    pub fn set_state(&mut self, state: &ShapeState) -> Result<()> {
        upsert_state(self.tx, self.spec_name, state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tolerant_helpers_reexported_from_domain() {
        // The definitions (and their exhaustive tests) live in
        // `domain::hydrate` (§5.5); this locks the store-level re-export path.
        #[derive(serde::Deserialize)]
        struct T {
            #[serde(deserialize_with = "tolerant_bool")]
            b: bool,
            #[serde(deserialize_with = "tolerant_i64")]
            n: i64,
            #[serde(deserialize_with = "tolerant_opt_f64")]
            f: Option<f64>,
        }
        let t: T = serde_json::from_value(json!({"b": "t", "n": "3", "f": 1.5})).unwrap();
        assert_eq!((t.b, t.n, t.f), (true, 3, Some(1.5)));
    }

    /// #EXP-2555: a background read holding the shared reader (a cold page
    /// read of a big table: seconds) never stalls the UI thread's reads.
    #[test]
    fn a_held_background_reader_never_stalls_the_main_thread() {
        let dir = tempfile::tempdir().unwrap();
        let store = std::sync::Arc::new(ShapeStore::open(&dir.path().join("sync-v2.sqlite")).unwrap());
        let spec = crate::shapes::shape_by_name("teams").unwrap();
        let insert = ShapeMessage::Insert { key: RowKey::Single("t1".into()), value: json!({"id": "t1", "name": "Acme"}).as_object().unwrap().clone() };
        store.apply_batch(spec, &[insert], None).unwrap();
        // The background's reader, held as a long page read holds it.
        let held = store.reader.lock().unwrap();
        let (sent, got) = std::sync::mpsc::channel();
        let main = {
            let store = std::sync::Arc::clone(&store);
            std::thread::spawn(move || {
                main_wait::mark_main_thread();
                let state = store.shape_state("teams").is_ok();
                let row = store.read_by_key(spec, &RowKey::Single("t1".into())).ok().flatten().is_some();
                let all = store.read_all(spec).map(|rows| rows.len()).unwrap_or(0);
                sent.send((state, row, all)).unwrap();
            })
        };
        let read = got.recv_timeout(std::time::Duration::from_secs(5));
        assert_eq!(read, Ok((true, true, 1)), "the main thread waited on the background's reader");
        main.join().unwrap();
        // Another background thread still queues behind the held reader.
        let (sent, got) = std::sync::mpsc::channel();
        let background = {
            let store = std::sync::Arc::clone(&store);
            std::thread::spawn(move || sent.send(store.read_all(spec).map(|rows| rows.len()).unwrap_or(0)).unwrap())
        };
        assert!(got.recv_timeout(std::time::Duration::from_millis(200)).is_err(), "the background thread got the main thread's connection");
        drop(held);
        assert_eq!(got.recv_timeout(std::time::Duration::from_secs(5)), Ok(1));
        background.join().unwrap();
    }

    /// #EDE-238: a reader of another process's store sees its rows and
    /// never writes.
    #[test]
    fn a_read_only_store_reads_the_writers_rows_and_refuses_writes() {
        let dir = std::env::temp_dir().join(format!("exp-ro-{}-{}", std::process::id(), line!()));
        let path = dir.join("sync-v2.sqlite");
        let writer = ShapeStore::open(&path).unwrap();
        let spec = crate::shapes::shape_by_name("teams").unwrap();
        let insert = |id: &str| ShapeMessage::Insert { key: crate::protocol::RowKey::Single(id.to_string()), value: json!({"id": id, "name": "Acme"}).as_object().unwrap().clone() };
        writer.apply_batch(spec, &[insert("t1")], None).unwrap();
        let reader = ShapeStore::open_read_only(&path).unwrap();
        assert_eq!(reader.read_all(spec).unwrap().len(), 1);
        writer.apply_batch(spec, &[insert("t2")], None).unwrap();
        assert_eq!(reader.read_all(spec).unwrap().len(), 2, "the writer's later commit is seen");
        assert!(reader.apply_batch(spec, &[insert("t3")], None).is_err(), "the reader never writes");
        assert!(ShapeStore::open_read_only(&dir.join("missing.sqlite")).is_err(), "no file, no store");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
