//! Store semantics tests (masterplan-v3 §5.4 / §5.6c): batch atomicity, the
//! 409 no-flicker dance, the known-column allowlist (apply-level fixture
//! tolerance), scalar binding, and hydrate coercion.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use serde::Deserialize;
use serde_json::{json, Map, Value};
use sync::protocol::{parse_messages, RowKey, ShapeMessage, ShapeState};
use sync::shapes::{shape_by_name, ShapeSpec};
use sync::store::{tolerant_i64, tolerant_opt_f64, ShapeStore};

// ---------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------

/// A unique on-disk SQLite path per test (WAL needs a real file; in-memory
/// DBs aren't shared across the writer/reader connections). Cleaned on drop.
struct TempDb {
    path: PathBuf,
}

impl TempDb {
    fn new() -> TempDb {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "exp-sync-store-test-{}-{n}/sync.sqlite",
            std::process::id()
        ));
        TempDb { path }
    }

    fn open(&self) -> ShapeStore {
        ShapeStore::open(&self.path).expect("store opens")
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn issues() -> &'static ShapeSpec {
    shape_by_name("issues").unwrap()
}

fn insert(id: &str, value: Value) -> ShapeMessage {
    ShapeMessage::Insert {
        key: RowKey::Single(id.into()),
        value: value.as_object().cloned().expect("object"),
    }
}

fn state(handle: &str, offset: &str, is_live: bool) -> ShapeState {
    ShapeState {
        handle: handle.into(),
        offset: offset.into(),
        needs_refetch: false,
        is_live,
    }
}

fn row_by_id<'a>(rows: &'a [Map<String, Value>], id: &str) -> &'a Map<String, Value> {
    rows.iter()
        .find(|r| r.get("id").and_then(Value::as_str) == Some(id))
        .unwrap_or_else(|| panic!("row {id} missing"))
}

/// Load a single-message fixture (camel-case.json / snake-case.json /
/// unknown-columns.json) and decode it through the real parser.
fn fixture_message(name: &str) -> ShapeMessage {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../packages/electric-protocol/fixtures")
        .join(name);
    let fixture: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("fixture")).unwrap();
    let body = serde_json::to_vec(&Value::Array(vec![fixture])).unwrap();
    let mut msgs = parse_messages(&body, false);
    assert_eq!(msgs.len(), 1);
    msgs.remove(0)
}

// ---------------------------------------------------------------------------
// §5.4 apply-level fixture tolerance (known-column allowlist)
// ---------------------------------------------------------------------------

/// The shared casing fixtures push through the REAL apply path: both casings
/// normalize to the same row, and the current wire (board_id, plain GFM
/// description) lands verbatim.
#[test]
fn apply_accepts_both_casing_fixtures() {
    let db = TempDb::new();
    let store = db.open();

    for name in ["snake-case.json", "camel-case.json"] {
        let msg = fixture_message(name);
        store
            .apply_batch(issues(), &[msg], Some(&state("h-1", "0_0", true)))
            .unwrap_or_else(|e| panic!("{name} must apply cleanly: {e}"));
    }

    let rows = store.read_all(issues()).unwrap();
    assert_eq!(rows.len(), 1, "both casings upsert the SAME row");
    let row = row_by_id(&rows, "01J9K0A0X3CB4E5F6G7H8J9K0L");
    assert_eq!(row.get("title").and_then(Value::as_str), Some("First issue"));
    assert_eq!(
        row.get("board_id").and_then(Value::as_str),
        Some("01J9K0A0X3CB4E5F6G7H8J9K0M")
    );
    assert_eq!(row.get("due_date").and_then(Value::as_str), Some("2026-05-20"));
    assert_eq!(
        row.get("description").and_then(Value::as_str),
        Some("Body **content** in plain GFM markdown.")
    );
}

/// §5.4: `unknown-columns.json` carries columns that do NOT exist in the
/// desktop `issues` table (`some_future_column`) plus an object-valued
/// `description`. The apply must tolerate-and-drop the unknowns and land the
/// row with NO error — an unfiltered `INSERT … some_future_column …` would
/// roll back every batch and wedge the shape forever.
#[test]
fn apply_tolerates_and_drops_unknown_fixture_columns() {
    let db = TempDb::new();
    let store = db.open();

    let msg = fixture_message("unknown-columns.json");
    store
        .apply_batch(issues(), &[msg], Some(&state("h-1", "0_0", true)))
        .unwrap_or_else(|e| panic!("unknown-columns.json must apply cleanly: {e}"));

    let rows = store.read_all(issues()).unwrap();
    let row = row_by_id(&rows, "01J9K0A0X3CB4E5F6G7H8J9K0L");
    assert_eq!(
        row.get("board_id").and_then(Value::as_str),
        Some("01J9K0A0X3CB4E5F6G7H8J9K0M")
    );
    // Dropped, not stored — the column doesn't even exist locally.
    assert!(!row.contains_key("some_future_column"));
    // The object-valued description IS a known column → JSON text
    // (bind_value's Array/Object branch), never a crash.
    assert_eq!(
        row.get("description").and_then(Value::as_str),
        Some(r#"{"text":"Body content"}"#)
    );
}

/// §5.4 forward-compat, disk side: a build that grows a ShapeSpec column must
/// heal a pre-existing (older) table at open — `CREATE TABLE IF NOT EXISTS`
/// alone would leave the on-disk table narrow and every upsert carrying the
/// new column would `no such column` → roll back → wedge the shape forever.
#[test]
fn open_heals_missing_columns_from_an_older_schema() {
    let db = TempDb::new();
    if let Some(dir) = db.path.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    // Simulate an older build's narrower `issues` table (+ existing data).
    {
        let conn = rusqlite::Connection::open(&db.path).unwrap();
        conn.execute_batch(
            r#"CREATE TABLE "issues" ("id" TEXT NOT NULL, "title" TEXT, PRIMARY KEY ("id"));
               INSERT INTO "issues" ("id", "title") VALUES ('old', 'Old row');"#,
        )
        .unwrap();
    }

    let store = db.open();
    // A wire row carrying columns the old table lacked applies cleanly…
    store
        .apply_batch(
            issues(),
            &[insert(
                "a",
                json!({"id": "a", "title": "A", "status": "backlog", "description": "d"}),
            )],
            None,
        )
        .unwrap();

    let rows = store.read_all(issues()).unwrap();
    assert_eq!(rows.len(), 2);
    let row = row_by_id(&rows, "a");
    assert_eq!(row.get("status").and_then(Value::as_str), Some("backlog"));
    assert_eq!(row.get("description").and_then(Value::as_str), Some("d"));
    // …and the pre-existing row survives with the healed columns as NULL.
    let old = row_by_id(&rows, "old");
    assert_eq!(old.get("title").and_then(Value::as_str), Some("Old row"));
    assert_eq!(old.get("status"), Some(&Value::Null));

    // Healing must also stamp the shape's refetch marker: the healed columns
    // are NULL on every pre-existing row and incremental sync never backfills
    // them (Electric only sends rows that change), so the next poll must be a
    // full re-snapshot — the 0.8.4→0.8.5 vanishing-boards upgrade bug.
    let st = store.shape_state("issues").unwrap().unwrap();
    assert!(st.needs_refetch, "healed shape must force a re-snapshot");
    // A freshly created table (full column set from ddl()) heals nothing and
    // gets NO marker — a clean first open starts a plain initial snapshot.
    assert!(store.shape_state("boards").unwrap().is_none());
}

/// #EXP-1990: an older build's `agents` table (no `group_chat_id`) heals at
/// open: the column is added, the shape re-snapshots (every agent row's
/// group chat arrives), and a row naming its group chat applies.
#[test]
fn open_heals_the_agents_group_chat_column() {
    let db = TempDb::new();
    if let Some(dir) = db.path.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    {
        let conn = rusqlite::Connection::open(&db.path).unwrap();
        conn.execute_batch(
            r#"CREATE TABLE "agents" ("id" TEXT NOT NULL, "team_id" TEXT, "name" TEXT, "instructions_updated_at" TEXT, "created_at" TEXT, "updated_at" TEXT, PRIMARY KEY ("id"));
               INSERT INTO "agents" ("id", "team_id", "name") VALUES ('ag-old', 't1', 'Release');"#,
        )
        .unwrap();
    }
    let store = db.open();
    let agents = shape_by_name("agents").unwrap();
    assert!(store.shape_state("agents").unwrap().unwrap().needs_refetch, "the healed agents shape re-snapshots");
    store
        .apply_batch(
            agents,
            &[insert("ag-new", json!({"id": "ag-new", "team_id": "t1", "name": "Designer", "group_chat_id": "g1"}))],
            None,
        )
        .unwrap();
    let rows = store.read_all(agents).unwrap();
    assert_eq!(row_by_id(&rows, "ag-new").get("group_chat_id").and_then(Value::as_str), Some("g1"));
    assert_eq!(row_by_id(&rows, "ag-old").get("group_chat_id"), Some(&Value::Null));
    let decoded: domain::rows::AgentDefRow = serde_json::from_value(Value::Object(row_by_id(&rows, "ag-new").clone())).unwrap();
    assert_eq!(decoded.group_chat_id.as_deref(), Some("g1"));
    let old: domain::rows::AgentDefRow = serde_json::from_value(Value::Object(row_by_id(&rows, "ag-old").clone())).unwrap();
    assert_eq!(old.group_chat_id, None);
}

/// #EXP-2411: an older build's `sessions` table (no `background`) heals at
/// open and re-snapshots; a busy session on background tasks then keeps its
/// `background` flag through the store, so the Dock's Background banner shows.
#[test]
fn open_heals_the_sessions_background_column() {
    let db = TempDb::new();
    if let Some(dir) = db.path.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    {
        let conn = rusqlite::Connection::open(&db.path).unwrap();
        conn.execute_batch(
            r#"CREATE TABLE "sessions" ("id" TEXT NOT NULL, "team_id" TEXT, "status" TEXT, "busy" TEXT, PRIMARY KEY ("id"));
               INSERT INTO "sessions" ("id", "team_id", "status", "busy") VALUES ('s-old', 't1', 'running', 'true');"#,
        )
        .unwrap();
    }
    let store = db.open();
    let sessions = shape_by_name("sessions").unwrap();
    assert!(sessions.columns.contains(&"background"));
    assert!(store.shape_state("sessions").unwrap().unwrap().needs_refetch, "the healed sessions shape re-snapshots");
    store
        .apply_batch(
            sessions,
            &[insert("s-bg", json!({"id": "s-bg", "team_id": "t1", "status": "running", "busy": true, "background": true}))],
            None,
        )
        .unwrap();
    let rows = store.read_all(sessions).unwrap();
    let bg: domain::rows::SessionRow = serde_json::from_value(Value::Object(row_by_id(&rows, "s-bg").clone())).unwrap();
    assert!(bg.background);
    let banner = domain::session_tree::session_banner(&bg).expect("a busy background session shows a banner");
    assert_eq!(banner.id, domain::session_tree::SessionBannerId::Background);
    let old: domain::rows::SessionRow = serde_json::from_value(Value::Object(row_by_id(&rows, "s-old").clone())).unwrap();
    assert!(!old.background);
    assert!(domain::session_tree::session_banner(&old).is_none());
}

/// SLOP-17 + EXP-1294 + NEW-8: open drops the tables of shapes that left the
/// registry (`automations`, `coding_sessions`, `threads`, `thread_items`,
/// `actions`)
/// together with their cursor rows, idempotently (a second open is a no-op).
#[test]
fn open_drops_the_legacy_shape_tables() {
    let db = TempDb::new();
    if let Some(dir) = db.path.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    {
        let conn = rusqlite::Connection::open(&db.path).unwrap();
        conn.execute_batch(
            r#"CREATE TABLE electric_offsets (
                 shape TEXT PRIMARY KEY, handle TEXT NOT NULL, "offset" TEXT NOT NULL,
                 needs_refetch INTEGER NOT NULL DEFAULT 0, is_live INTEGER NOT NULL DEFAULT 0);
               INSERT INTO electric_offsets (shape, handle, "offset") VALUES ('automations', 'h', '0_0');
               INSERT INTO electric_offsets (shape, handle, "offset") VALUES ('coding_sessions', 'h', '0_0');
               INSERT INTO electric_offsets (shape, handle, "offset") VALUES ('thread_items', 'h', '0_0');
               INSERT INTO electric_offsets (shape, handle, "offset") VALUES ('actions', 'h', '0_0');
               INSERT INTO electric_offsets (shape, handle, "offset") VALUES ('pins', 'h', '0_0');
               CREATE TABLE "automations" ("id" TEXT NOT NULL, PRIMARY KEY ("id"));
               INSERT INTO "automations" ("id") VALUES ('au-1');
               CREATE TABLE "coding_sessions" ("id" TEXT NOT NULL, "automation_id" TEXT, PRIMARY KEY ("id"));
               INSERT INTO "coding_sessions" ("id", "automation_id") VALUES ('s-1', 'tr-1');
               CREATE TABLE "threads" ("id" TEXT NOT NULL, PRIMARY KEY ("id"));
               CREATE TABLE "thread_items" ("id" TEXT NOT NULL, PRIMARY KEY ("id"));
               CREATE TABLE "actions" ("id" TEXT NOT NULL, "name" TEXT, PRIMARY KEY ("id"));
               INSERT INTO "actions" ("id", "name") VALUES ('a-1', 'Groom');
               CREATE TABLE "pins" ("id" TEXT NOT NULL, "issue_id" TEXT, PRIMARY KEY ("id"));
               INSERT INTO "pins" ("id", "issue_id") VALUES ('p-1', 'i-1');"#,
        )
        .unwrap();
    }

    for _ in 0..2 {
        let store = db.open();
        for gone in ["automations", "coding_sessions", "threads", "thread_items", "actions", "pins"] {
            assert!(store.shape_state(gone).unwrap().is_none(), "{gone} cursor dropped");
        }
        // The new tree's table exists from the registry.
        assert!(store.read_all(shape_by_name("sessions").unwrap()).unwrap().is_empty());
        drop(store);
        let conn = rusqlite::Connection::open(&db.path).unwrap();
        let tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('automations', 'coding_sessions', 'threads', 'thread_items', 'actions', 'pins')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables, 0, "the orphaned tables are dropped");
    }
}

// ---------------------------------------------------------------------------
// §5.4 scalar binding round-trip
// ---------------------------------------------------------------------------

/// §5.4 CRITICAL round-trip: a string binds WITHOUT surrounding quotes, JSON
/// null becomes real SQL NULL (not the TEXT `null`), numbers keep their text
/// form, bools land as `t`/`f`.
#[test]
fn bind_scalars_not_json_blobs() {
    let db = TempDb::new();
    let store = db.open();

    store
        .apply_batch(
            issues(),
            &[insert(
                "row-1",
                json!({
                    "id": "row-1",
                    "title": "First issue",
                    "description": null,
                    "number": 1,
                    "sort_order": 1.5
                }),
            )],
            None,
        )
        .unwrap();

    let rows = store.read_all(issues()).unwrap();
    let row = row_by_id(&rows, "row-1");
    // NO quotes around the stored text.
    assert_eq!(row.get("title"), Some(&Value::String("First issue".into())));
    // Real SQL NULL, not the string "null".
    assert_eq!(row.get("description"), Some(&Value::Null));
    // Numbers pinned to their TEXT form (ONE canonical storage form, §5.5).
    assert_eq!(row.get("number"), Some(&Value::String("1".into())));
    assert_eq!(row.get("sort_order"), Some(&Value::String("1.5".into())));

    // Bools → canonical "t"/"f" (teams.yolo_mode is a bool column).
    let teams = shape_by_name("teams").unwrap();
    store
        .apply_batch(
            teams,
            &[
                insert("w-1", json!({"id": "w-1", "name": "A", "yolo_mode": true})),
                insert("w-2", json!({"id": "w-2", "name": "B", "yolo_mode": false})),
            ],
            None,
        )
        .unwrap();
    let rows = store.read_all(teams).unwrap();
    assert_eq!(
        row_by_id(&rows, "w-1").get("yolo_mode"),
        Some(&Value::String("t".into()))
    );
    assert_eq!(
        row_by_id(&rows, "w-2").get("yolo_mode"),
        Some(&Value::String("f".into()))
    );
}

// ---------------------------------------------------------------------------
// §5.6c — 409 path: no flicker, atomic swap
// ---------------------------------------------------------------------------

#[test]
fn refetch_marker_keeps_stale_rows_readable() {
    let db = TempDb::new();
    let store = db.open();

    store
        .apply_batch(
            issues(),
            &[
                insert("a", json!({"id": "a", "title": "A"})),
                insert("b", json!({"id": "b", "title": "B"})),
                ShapeMessage::UpToDate,
            ],
            Some(&state("h-1", "0_0", true)),
        )
        .unwrap();

    // 409 arrives with a replacement handle: mark, do NOT delete.
    store.mark_needs_refetch("issues", Some("h-2")).unwrap();

    // Stale rows remain readable the whole time (the vanished-issues symptom was
    // exactly this window flashing empty).
    assert_eq!(store.count(issues()).unwrap(), 2);
    let st = store.shape_state("issues").unwrap().unwrap();
    assert_eq!(
        st,
        ShapeState {
            handle: "h-2".into(),
            offset: "-1".into(),
            needs_refetch: true,
            is_live: false,
        }
    );
    // The marker also survives a close/reopen (quit between 409 and refetch).
    drop(store);
    let store = db.open();
    assert_eq!(store.count(issues()).unwrap(), 2);
    assert!(store.shape_state("issues").unwrap().unwrap().needs_refetch);
}

#[test]
fn refetch_swap_is_atomic_delete_plus_inserts() {
    let db = TempDb::new();
    let store = db.open();

    store
        .apply_batch(
            issues(),
            &[
                insert("a", json!({"id": "a", "title": "A"})),
                insert("b", json!({"id": "b", "title": "B"})),
            ],
            Some(&state("h-1", "0_0", true)),
        )
        .unwrap();
    store.mark_needs_refetch("issues", Some("h-2")).unwrap();

    // The refetch snapshot: synthetic MustRefetch head + fresh rows + new
    // cursor, all in ONE transaction.
    store
        .apply_batch(
            issues(),
            &[
                ShapeMessage::MustRefetch,
                insert("c", json!({"id": "c", "title": "C"})),
                ShapeMessage::UpToDate,
            ],
            Some(&state("h-2", "0_0", true)),
        )
        .unwrap();

    let rows = store.read_all(issues()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get("id").and_then(Value::as_str), Some("c"));
    let st = store.shape_state("issues").unwrap().unwrap();
    assert!(!st.needs_refetch);
    assert!(st.is_live);
    assert_eq!(st.handle, "h-2");
}

/// All-or-nothing: a batch that fails mid-way must leave rows AND cursor
/// untouched (the offset may only advance with the rows it describes).
#[test]
fn failed_batch_rolls_back_rows_and_cursor() {
    let db = TempDb::new();
    let store = db.open();

    let s0 = state("h-1", "0_0", true);
    store
        .apply_batch(
            issues(),
            &[insert("a", json!({"id": "a", "title": "A"}))],
            Some(&s0),
        )
        .unwrap();

    // A composite key on an `id` table is a hard error → whole batch rolls back.
    let bad = ShapeMessage::Delete {
        key: RowKey::Pair("x".into(), "y".into()),
    };
    let result = store.apply_batch(
        issues(),
        &[
            insert("b", json!({"id": "b", "title": "B"})),
            bad,
        ],
        Some(&state("h-1", "0_9", true)),
    );
    assert!(result.is_err());

    // Neither the valid insert nor the cursor advance survived.
    let rows = store.read_all(issues()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get("id").and_then(Value::as_str), Some("a"));
    assert_eq!(store.shape_state("issues").unwrap().unwrap(), s0);
}

// ---------------------------------------------------------------------------
// Generic upsert / delete semantics
// ---------------------------------------------------------------------------

/// Partial updates (a value carrying a subset of columns) touch exactly the
/// present columns and leave the rest intact (Zig-style generic upsert).
#[test]
fn partial_update_preserves_absent_columns() {
    let db = TempDb::new();
    let store = db.open();

    store
        .apply_batch(
            issues(),
            &[insert(
                "a",
                json!({"id": "a", "title": "A", "status": "backlog", "priority": "high"}),
            )],
            None,
        )
        .unwrap();
    store
        .apply_batch(
            issues(),
            &[ShapeMessage::Update {
                key: RowKey::Single("a".into()),
                value: json!({"id": "a", "title": "A (renamed)"})
                    .as_object()
                    .cloned()
                    .unwrap(),
            }],
            None,
        )
        .unwrap();

    let rows = store.read_all(issues()).unwrap();
    let row = row_by_id(&rows, "a");
    assert_eq!(row.get("title").and_then(Value::as_str), Some("A (renamed)"));
    assert_eq!(row.get("status").and_then(Value::as_str), Some("backlog"));
    assert_eq!(row.get("priority").and_then(Value::as_str), Some("high"));
}

/// The PK is injected from the row key when the value object lacks it, and
/// deletes never rely on the value at all (§5.2).
#[test]
fn pk_comes_from_key_when_value_lacks_it() {
    let db = TempDb::new();
    let store = db.open();

    store
        .apply_batch(
            issues(),
            &[ShapeMessage::Update {
                key: RowKey::Single("k-1".into()),
                value: json!({"title": "Keyed"}).as_object().cloned().unwrap(),
            }],
            None,
        )
        .unwrap();
    let rows = store.read_all(issues()).unwrap();
    assert_eq!(rows[0].get("id").and_then(Value::as_str), Some("k-1"));

    store
        .apply_batch(
            issues(),
            &[ShapeMessage::Delete {
                key: RowKey::Single("k-1".into()),
            }],
            None,
        )
        .unwrap();
    assert_eq!(store.count(issues()).unwrap(), 0);
}

/// issue_labels — the ONLY composite-PK, id-less table — upserts and deletes
/// by the (issue_id, label_id) pair.
#[test]
fn composite_pk_issue_labels() {
    let db = TempDb::new();
    let store = db.open();
    let spec = shape_by_name("issue_labels").unwrap();

    let key = RowKey::Pair("iss-1".into(), "lab-1".into());
    store
        .apply_batch(
            spec,
            &[ShapeMessage::Insert {
                key: key.clone(),
                value: json!({"issue_id": "iss-1", "label_id": "lab-1", "team_id": "w-1"})
                    .as_object()
                    .cloned()
                    .unwrap(),
            }],
            None,
        )
        .unwrap();
    assert_eq!(store.count(spec).unwrap(), 1);

    // Upsert (same pair) does not duplicate.
    store
        .apply_batch(
            spec,
            &[ShapeMessage::Insert {
                key: key.clone(),
                value: json!({"issue_id": "iss-1", "label_id": "lab-1", "team_id": "w-2"})
                    .as_object()
                    .cloned()
                    .unwrap(),
            }],
            None,
        )
        .unwrap();
    let rows = store.read_all(spec).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get("team_id").and_then(Value::as_str), Some("w-2"));

    store
        .apply_batch(spec, &[ShapeMessage::Delete { key }], None)
        .unwrap();
    assert_eq!(store.count(spec).unwrap(), 0);
}

// ---------------------------------------------------------------------------
// §5.5 hydrate coercion over the real fixtures
// ---------------------------------------------------------------------------

/// Hydrate test over the snake/camel fixtures (§5.5): the TEXT-pinned columns
/// coerce back to native numerics through the tolerant deserializers.
#[test]
fn hydrate_coerces_text_to_native() {
    #[derive(Deserialize)]
    struct IssueLite {
        id: String,
        #[serde(deserialize_with = "tolerant_i64")]
        number: i64,
        #[serde(deserialize_with = "tolerant_opt_f64")]
        sort_order: Option<f64>,
        assignee_id: Option<String>,
        due_date: Option<String>,
    }

    let db = TempDb::new();
    let store = db.open();
    store
        .apply_batch(issues(), &[fixture_message("snake-case.json")], None)
        .unwrap();

    let rows = store.read_all(issues()).unwrap();
    let issue: IssueLite =
        serde_json::from_value(Value::Object(rows[0].clone())).expect("tolerant hydrate");
    assert_eq!(issue.id, "01J9K0A0X3CB4E5F6G7H8J9K0L");
    assert_eq!(issue.number, 1); // "1" → 1
    assert_eq!(issue.sort_order, Some(1.0)); // "1.0"/"1" → 1.0
    assert_eq!(issue.assignee_id, None); // SQL NULL → None
    assert_eq!(issue.due_date.as_deref(), Some("2026-05-20"));
}

// ---------------------------------------------------------------------------
// Time-windowed reads (EXP-562)
// ---------------------------------------------------------------------------

/// `read_where_ge` is a raw TEXT-order pre-filter, and the contract it owes
/// its callers is SUPERSET-ness: never drop a row that is really inside the
/// window, over-include freely. The two wire forms differ only at the
/// separator (`'T' > ' '`), so a same-day RFC 3339 row rides along below the
/// bound — the caller re-filters exactly — while the previous day's row and
/// SQL NULLs are excluded.
#[test]
fn read_where_ge_is_a_text_order_superset() {
    let db = TempDb::new();
    let store = db.open();
    let events = shape_by_name("issue_events").unwrap();

    store
        .apply_batch(
            events,
            &[
                insert(
                    "space-above",
                    json!({"id": "space-above", "issue_id": "i1", "created_at": "2026-08-18 08:00:00+00"}),
                ),
                insert(
                    "space-below",
                    json!({"id": "space-below", "issue_id": "i1", "created_at": "2026-08-18 06:00:00+00"}),
                ),
                insert(
                    "t-form",
                    json!({"id": "t-form", "issue_id": "i1", "created_at": "2026-08-18T06:00:00Z"}),
                ),
                insert(
                    "yesterday",
                    json!({"id": "yesterday", "issue_id": "i1", "created_at": "2026-08-17 23:00:00+00"}),
                ),
                insert(
                    "timeless",
                    json!({"id": "timeless", "issue_id": "i1", "created_at": null}),
                ),
            ],
            None,
        )
        .unwrap();

    let mut ids: Vec<String> = store
        .read_where_ge(events, "created_at", "2026-08-18 07:00:00")
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_string())
        .collect();
    ids.sort();
    assert_eq!(
        ids,
        vec!["space-above".to_string(), "t-form".to_string()],
        "the space form filters exactly; the same-day T form is over-included, never lost"
    );

    // A column outside the shape's allowlist is a programming error, not a
    // silently empty scan — the name is interpolated into the SQL.
    assert!(store.read_where_ge(events, "not_a_column", "x").is_err());
}

/// VAPP-235: the app record outbox survives a restart, oldest first; an ack
/// and a removal persist.
#[test]
fn the_record_outbox_persists_in_order() {
    use domain::app_records::{OutboxCall, OutboxEntry, OutboxState, OutboxWrite};
    let db = TempDb::new();
    let entry = |write_id: &str, call: OutboxCall, writes: Vec<OutboxWrite>| OutboxEntry {
        write_id: write_id.into(),
        app_id: "a1".into(),
        call,
        writes,
        at: "2026-11-03T10:00:00.000Z".into(),
        state: OutboxState::Pending,
        acked_at: None,
    };
    let create = OutboxWrite::Create {
        id: "n1".into(),
        kind: "log".into(),
        data: json!({"hours": 2}).as_object().unwrap().clone(),
    };
    let w1 = entry("w1", OutboxCall::Upsert, vec![create]);
    let w2 = entry("w2", OutboxCall::Delete, vec![OutboxWrite::Delete { id: "r1".into() }]);
    let w3 = entry("w3", OutboxCall::Delete, vec![OutboxWrite::Delete { id: "r2".into() }]);
    {
        let store = db.open();
        assert!(store.outbox_entries().unwrap().is_empty());
        store.outbox_push(&w2).unwrap();
        store.outbox_push(&w1).unwrap();
        store.outbox_push(&w3).unwrap();
        // A replayed push keeps the first one's place.
        store.outbox_push(&w2).unwrap();
        store.outbox_ack("w2", "2026-11-03T10:00:05.000Z").unwrap();
        store.outbox_remove(&["w3"]).unwrap();
    }
    let store = db.open();
    let got = store.outbox_entries().unwrap();
    let acked = OutboxEntry { state: OutboxState::Acked, acked_at: Some("2026-11-03T10:00:05.000Z".into()), ..w2 };
    assert_eq!(got, vec![acked, w1]);
}

// ---------------------------------------------------------------------------
// #FEED-328 leaving a team (team-leave.json)
// ---------------------------------------------------------------------------

fn ids_of(store: &ShapeStore, table: &str) -> Vec<String> {
    let mut ids: Vec<String> = store
        .read_all(shape_by_name(table).unwrap())
        .unwrap()
        .iter()
        .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    ids.sort();
    ids
}

/// Leave team drops, in one transaction, the `teams` row by `id` and every
/// synced table's rows of that team by `team_id`; the other team's rows, the
/// tables without `team_id` (users, issues), rows with no team and the local-only outbox
/// stay; each table's dropped keys come back for the collections.
#[test]
fn drop_team_drops_the_left_teams_rows_and_keeps_the_rest() {
    use domain::app_records::{OutboxCall, OutboxEntry, OutboxState};
    let db = TempDb::new();
    let store = db.open();
    let put = |table: &str, rows: Vec<ShapeMessage>| store.apply_batch(shape_by_name(table).unwrap(), &rows, None).unwrap();
    put("teams", vec![insert("t1", json!({"id": "t1", "name": "Left"})), insert("t2", json!({"id": "t2", "name": "Kept"}))]);
    put("boards", vec![insert("b1", json!({"id": "b1", "team_id": "t1", "name": "B1"})), insert("b2", json!({"id": "b2", "team_id": "t2", "name": "B2"}))]);
    put("issues", vec![insert("i1", json!({"id": "i1", "board_id": "b1", "team_id": "t1"})), insert("i2", json!({"id": "i2", "board_id": "b2", "team_id": "t2"}))]);
    put("team_members", vec![insert("m1", json!({"id": "m1", "team_id": "t1", "user_id": "u1"})), insert("m2", json!({"id": "m2", "team_id": "t2", "user_id": "u1"}))]);
    put("sessions", vec![insert("s1", json!({"id": "s1", "team_id": "t1"})), insert("s2", json!({"id": "s2", "team_id": "t2"}))]);
    put("users", vec![insert("u1", json!({"id": "u1", "name": "Me"}))]);
    put(
        "issue_labels",
        vec![ShapeMessage::Insert { key: RowKey::Pair("i1".into(), "l1".into()), value: json!({"issue_id": "i1", "label_id": "l1"}).as_object().unwrap().clone() }],
    );
    let entry = OutboxEntry { write_id: "w1".into(), app_id: "a1".into(), call: OutboxCall::Delete, writes: vec![], at: "2026-11-29T10:00:00.000Z".into(), state: OutboxState::Pending, acked_at: None };
    store.outbox_push(&entry).unwrap();

    let dropped = store.drop_team("t1").unwrap();
    let dropped: Vec<(&str, Vec<RowKey>)> = dropped.into_iter().map(|(spec, keys)| (spec.name, keys)).collect();
    assert_eq!(
        dropped,
        vec![
            ("teams", vec![RowKey::Single("t1".into())]),
            ("boards", vec![RowKey::Single("b1".into())]),
            ("team_members", vec![RowKey::Single("m1".into())]),
            ("sessions", vec![RowKey::Single("s1".into())]),
        ]
    );

    assert_eq!(ids_of(&store, "teams"), vec!["t2"]);
    assert_eq!(ids_of(&store, "boards"), vec!["b2"]);
    // The local `issues` table has no `team_id` (board-scoped): the refetch drops them.
    assert_eq!(ids_of(&store, "issues"), vec!["i1", "i2"]);
    assert_eq!(ids_of(&store, "team_members"), vec!["m2"]);
    assert_eq!(ids_of(&store, "sessions"), vec!["s2"]);
    assert_eq!(ids_of(&store, "users"), vec!["u1"]);
    assert_eq!(store.count(shape_by_name("issue_labels").unwrap()).unwrap(), 1);
    assert_eq!(store.outbox_entries().unwrap(), vec![entry]);

    // Leaving it again drops nothing.
    assert!(store.drop_team("t1").unwrap().is_empty());
}

/// #EXP-2445: `read_page` walks a table in key order, `page_key` of a page's
/// last row starting the next: every row once, single and composite keys.
#[test]
fn read_page_walks_every_row_once_in_key_order() {
    let db = TempDb::new();
    let store = db.open();
    let ids = ["i5", "i1", "i4", "i2", "i3"];
    let msgs: Vec<ShapeMessage> = ids.iter().map(|id| insert(id, json!({"id": id, "board_id": "b1", "title": id}))).collect();
    store.apply_batch(issues(), &msgs, Some(&state("h-1", "0_0", true))).unwrap();
    let pairs = [("a", "2"), ("b", "1"), ("a", "1")];
    let labels = shape_by_name("issue_labels").unwrap();
    let msgs: Vec<ShapeMessage> = pairs
        .iter()
        .map(|(i, l)| ShapeMessage::Insert { key: RowKey::Pair((*i).into(), (*l).into()), value: json!({"issue_id": i, "label_id": l}).as_object().unwrap().clone() })
        .collect();
    store.apply_batch(labels, &msgs, Some(&state("h-2", "0_0", true))).unwrap();

    let walk = |spec: &ShapeSpec| {
        let mut keys = Vec::new();
        let mut after: Option<RowKey> = None;
        loop {
            let page = store.read_page(spec, after.as_ref(), 2).unwrap();
            assert!(page.len() <= 2);
            keys.extend(page.iter().map(|row| ShapeStore::page_key(spec, row).unwrap()));
            if page.len() < 2 {
                return keys;
            }
            after = page.last().and_then(|row| ShapeStore::page_key(spec, row));
        }
    };
    let single: Vec<RowKey> = ["i1", "i2", "i3", "i4", "i5"].iter().map(|id| RowKey::Single((*id).into())).collect();
    assert_eq!(walk(issues()), single);
    let pair = |i: &str, l: &str| RowKey::Pair(i.into(), l.into());
    assert_eq!(walk(labels), vec![pair("a", "1"), pair("a", "2"), pair("b", "1")]);
}
