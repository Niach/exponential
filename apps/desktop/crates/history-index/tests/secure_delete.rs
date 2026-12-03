//! #EXP-2340 schema 2: `secure_delete` (a replaced or deleted row leaves
//! none of its bytes in the file), the porter tool-call index + the scoped
//! scan, and the in-place migration of a schema-1 (trigram) index.

mod common;

use std::fs;
use std::path::Path;

use common::temp_dir;
use history_index::store::SCHEMA_VERSION;
use history_index::{Agent, HistoryIndex, Masker, Scope, TextMatch};
use serde_json::json;

fn line(value: serde_json::Value) -> String {
    serde_json::to_string(&value).unwrap() + "\n"
}

fn user(ts: &str, text: &str) -> String {
    line(json!({"type": "user", "sessionId": "native-sd", "cwd": "/w", "timestamp": ts,
                "message": {"role": "user", "content": text}}))
}

fn call(ts: &str, id: &str, command: &str) -> String {
    line(json!({"type": "assistant", "timestamp": ts, "message": {"role": "assistant",
                "content": [{"type": "tool_use", "id": id, "name": "Bash", "input": {"command": command}}]}}))
}

fn result(ts: &str, id: &str, output: &str) -> String {
    line(json!({"type": "user", "timestamp": ts,
                "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": output}]}}))
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle.as_bytes())
}

/// The db and its WAL, as raw bytes.
fn file_bytes(db: &Path) -> Vec<u8> {
    let mut bytes = fs::read(db).unwrap();
    if let Ok(wal) = fs::read(format!("{}-wal", db.display())) {
        bytes.extend(wal);
    }
    bytes
}

fn checkpoint(index: &HistoryIndex) {
    index.connection().execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
}

fn ingest_all(index: &mut HistoryIndex, path: &Path) {
    let masker = Masker::default();
    while !index.ingest_file(&masker, Agent::Claude, path, 1 << 20).unwrap().done {}
}

// Distinctive, non-secret words (so the masker keeps them), each also
// checked lowercased: porter stores lowercased stems.
const OLD_TURN: &str = "Quokkaturnmarker";
const OLD_RESULT: &str = "Wombatresultmarker";
const OLD_INPUT: &str = "Platypusinputmarker";
const REPLACED_RESULT: &str = "Echidnafirstresultmarker";

fn absent(bytes: &[u8], word: &str, what: &str) {
    for form in [word.to_string(), word.to_lowercase()] {
        // Porter may cut a suffix: check the stem-safe head too.
        let head = &form[..form.len() - 3];
        assert!(!contains(bytes, head), "`{word}` ({what}) left bytes behind");
    }
}

fn present(bytes: &[u8], word: &str) -> bool {
    contains(bytes, word) || contains(bytes, &word.to_lowercase()[..word.len() - 3])
}

#[test]
fn secure_delete_is_on_and_freed_rows_leave_no_bytes() {
    let dir = temp_dir("secure-delete");
    let raw = dir.join("t.jsonl");
    let db = dir.join("history/index.sqlite");
    fs::write(
        &raw,
        [
            user("2026-11-01T09:00:00Z", &format!("first prompt {OLD_TURN} here")),
            call("2026-11-01T09:00:01Z", "a", &format!("echo {OLD_INPUT}")),
            result("2026-11-01T09:00:02Z", "a", &format!("{OLD_RESULT} {}", "line of output ".repeat(40))),
            call("2026-11-01T09:00:03Z", "b", "cargo test"),
            result("2026-11-01T09:00:04Z", "b", &format!("{REPLACED_RESULT} {}", "running tests ".repeat(40))),
        ]
        .concat(),
    )
    .unwrap();
    let mut index = HistoryIndex::open(&db).unwrap();
    let on: i64 = index.connection().query_row("PRAGMA secure_delete", [], |r| r.get(0)).unwrap();
    assert_eq!(on, 1, "secure_delete is on");
    assert_eq!(index.schema_version().unwrap(), SCHEMA_VERSION);
    ingest_all(&mut index, &raw);
    checkpoint(&index);
    // The control: every marker IS in the file before anything is freed.
    let before = file_bytes(&db);
    for word in [OLD_TURN, OLD_RESULT, OLD_INPUT, REPLACED_RESULT] {
        assert!(present(&before, word), "control: `{word}` is not in the index file");
    }

    // An UPDATE: a later result of call `b` replaces the earlier one.
    let mut text = fs::read_to_string(&raw).unwrap();
    text.push_str(&result("2026-11-01T09:00:05Z", "b", &format!("second run ok {}", "passed ".repeat(30))));
    fs::write(&raw, &text).unwrap();
    ingest_all(&mut index, &raw);
    // A DELETE: the file is replaced by a shorter one, its rows projected again.
    fs::write(&raw, user("2026-11-02T08:00:00Z", "a fresh start")).unwrap();
    ingest_all(&mut index, &raw);
    checkpoint(&index);

    let after = file_bytes(&db);
    for (word, what) in [(OLD_TURN, "deleted turn"), (OLD_RESULT, "deleted result"), (OLD_INPUT, "deleted input"), (REPLACED_RESULT, "replaced result")] {
        absent(&after, word, what);
    }
    assert!(present(&after, "fresh start"), "the new row is there");
    drop(index);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tool_calls_use_porter_and_substrings_inside_words_are_a_scoped_scan() {
    let dir = temp_dir("porter");
    let raw = dir.join("t.jsonl");
    fs::write(
        &raw,
        [
            user("2026-11-01T09:00:00Z", "why does the parser fail"),
            call("2026-11-01T09:00:01Z", "a", "cargo test -p parser"),
            result("2026-11-01T09:00:02Z", "a", "error[E0425]: cannot find value `tokenizer_state` in this scope"),
        ]
        .concat(),
    )
    .unwrap();
    let mut index = HistoryIndex::open(&dir.join("history/index.sqlite")).unwrap();
    ingest_all(&mut index, &raw);
    let sql: String = index
        .connection()
        .query_row("SELECT sql FROM sqlite_master WHERE name = 'tool_calls_fts'", [], |r| r.get(0))
        .unwrap();
    assert!(sql.contains("porter unicode61") && sql.contains("detail='full'"), "{sql}");
    let turns_sql: String = index
        .connection()
        .query_row("SELECT sql FROM sqlite_master WHERE name = 'turns_fts'", [], |r| r.get(0))
        .unwrap();
    assert!(turns_sql.contains("trigram"), "{turns_sql}");

    // Words and phrases are found (literal, case-insensitive).
    let hits = index.search("cannot find value", 10).unwrap();
    assert_eq!(hits.len(), 1, "{hits:#?}");
    assert_eq!(hits[0].table, "tool_call");
    assert_eq!(index.search("CANNOT FIND", 10).unwrap().len(), 1);
    // The porter stem narrows, the literal decides: `find values` is not in it.
    assert!(index.search("find values", 10).unwrap().is_empty());
    // Turns stay trigram: any substring.
    assert_eq!(index.search("arser fai", 10).unwrap().len(), 1);
    // Part of a word in tool output: not the index, the scoped scan.
    assert!(index.search("okenizer_st", 10).unwrap().is_empty());
    let (hits, capped) = index.scan_tool_calls(&Scope::default(), &TextMatch::Substring("OKENIZER_ST"), 10).unwrap();
    assert!(!capped);
    assert_eq!(hits.len(), 1);
    assert!(hits[0].snippet.contains("[okenizer_st]"), "{}", hits[0].snippet);
    let re = regex::Regex::new(r"E\d{4}").unwrap();
    let (hits, _) = index.scan_tool_calls(&Scope::default(), &TextMatch::Regex(&re), 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].snippet.contains("[E0425]"), "{}", hits[0].snippet);
    // The scope narrows: another session or a window before the rows.
    let other = Scope { session_id: Some("nobody"), ..Scope::default() };
    assert!(index.scan_tool_calls(&other, &TextMatch::Regex(&re), 10).unwrap().0.is_empty());
    let early = Scope { before: Some(1), ..Scope::default() };
    assert!(index.scan_tool_calls(&early, &TextMatch::Regex(&re), 10).unwrap().0.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

/// The schema-1 layout (trigram over tool calls), as #3905's first version
/// wrote it.
const SCHEMA_V1_FTS: &str = r#"
CREATE VIRTUAL TABLE turns_fts USING fts5(text, content='turns', content_rowid='id', tokenize='trigram');
CREATE VIRTUAL TABLE tool_calls_fts USING fts5(name, input, result, content='tool_calls', content_rowid='id', tokenize='trigram');
"#;

#[test]
fn a_schema_1_index_is_migrated_in_place() {
    let dir = temp_dir("migrate");
    let db = dir.join("history/index.sqlite");
    let raw = dir.join("t.jsonl");
    fs::write(
        &raw,
        [
            user("2026-11-01T09:00:00Z", "list the bucket keys"),
            call("2026-11-01T09:00:01Z", "a", "garage key info dev"),
            result("2026-11-01T09:00:02Z", "a", "Key name: dev\nSecret key: PLACEHOLDER"),
        ]
        .concat(),
    )
    .unwrap();
    let hex = concat!("5e0c9a2f7b4d1e8a", "3c6f9b2e5a8d0c7f", "1b4e7a0d3f6c9b2e", "8a5d1c4f7e0b3a6d");
    {
        // Build an index, then turn it into a schema-1 one holding a text
        // the old masker let through.
        let mut index = HistoryIndex::open(&db).unwrap();
        ingest_all(&mut index, &raw);
        let conn = index.connection();
        conn.execute_batch(&format!(
            "DROP TABLE turns_fts; DROP TABLE tool_calls_fts; {SCHEMA_V1_FTS}
             UPDATE tool_calls SET result = replace(result, 'PLACEHOLDER', '{hex}');
             INSERT INTO turns_fts(turns_fts) VALUES('rebuild');
             INSERT INTO tool_calls_fts(tool_calls_fts) VALUES('rebuild');
             UPDATE meta SET value = '1' WHERE key = 'schema';"
        ))
        .unwrap();
        assert_eq!(index.schema_version().unwrap(), 1);
    }
    let index = HistoryIndex::open(&db).unwrap();
    assert_eq!(index.schema_version().unwrap(), SCHEMA_VERSION);
    let sql: String = index
        .connection()
        .query_row("SELECT sql FROM sqlite_master WHERE name = 'tool_calls_fts'", [], |r| r.get(0))
        .unwrap();
    assert!(sql.contains("porter"), "{sql}");
    // Nothing was dropped; the old text is masked again.
    assert_eq!(index.counts().unwrap().tool_calls, 1);
    let stored: String = index.connection().query_row("SELECT result FROM tool_calls", [], |r| r.get(0)).unwrap();
    assert_eq!(stored, "Key name: dev\nSecret key: [redacted]");
    // The rebuilt FTS answers.
    assert_eq!(index.search("garage key info", 10).unwrap().len(), 1);
    assert_eq!(index.search("bucket keys", 10).unwrap().len(), 1);
    checkpoint(&index);
    absent(&file_bytes(&db), &hex[..24], "the unmasked hex of schema 1");
    // Opening again does not migrate twice.
    drop(index);
    assert_eq!(HistoryIndex::open(&db).unwrap().schema_version().unwrap(), SCHEMA_VERSION);
    let _ = fs::remove_dir_all(&dir);
}
