//! Replays `packages/domain-contract/fixtures/sessions-history.json`'s
//! device half (#EXP-2341): the argument check, the quotes, and every
//! device case over one index (reach sent, the server's answer merged).

use history_index::history::{self, Matcher};
use history_index::HistoryIndex;
use rusqlite::params;
use serde_json::{json, Value};

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/sessions-history.json"))
        .expect("fixture parses")
}

#[test]
fn constants_match_the_crate() {
    let f = fixture();
    let c = &f["constants"];
    assert_eq!(c["searchLimit"], history::SEARCH_LIMIT as u64);
    assert_eq!(c["searchLimitMax"], history::SEARCH_LIMIT_MAX as u64);
    assert_eq!(c["serverHits"], history::SERVER_HITS as u64);
    assert_eq!(c["reachMax"], history::REACH_MAX as u64);
    assert_eq!(c["readLimit"], history::READ_LIMIT as u64);
    assert_eq!(c["readLimitMax"], history::READ_LIMIT_MAX as u64);
    assert_eq!(c["snippetChars"], history::SNIPPET_CHARS as u64);
    assert_eq!(c["snippetBefore"], history::SNIPPET_BEFORE as u64);
    assert_eq!(c["scanRows"], history::SCAN_ROWS as u64);
    assert_eq!(c["scopeNote"], history::SCOPE_NOTE);
    assert_eq!(c["rawMaxBytes"], history::RAW_MAX_BYTES as u64);
    assert_eq!(c["queryRows"], history::QUERY_ROWS as u64);
    assert_eq!(c["queryCellChars"], history::QUERY_CELL_CHARS as u64);
    assert_eq!(c["queryMillis"], history::QUERY_MILLIS);
    assert_eq!(c["untrusted"], history::UNTRUSTED);
    assert_eq!(c["noIndex"], history::NO_INDEX);
}

#[test]
fn plan_cases() {
    for case in fixture()["plan"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let got = match history::parse(&case["args"]) {
            Ok(args) => json!({ "serverHits": args.server_hits() }),
            Err(error) => json!({ "error": error }),
        };
        assert_eq!(got, case["out"], "plan case `{name}`");
    }
}

#[test]
fn snippet_cases() {
    for case in fixture()["snippet"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let matcher = case["query"].as_str().and_then(|q| Matcher::new(q, case["regex"] == true));
        let out = history::snippet(case["text"].as_str().unwrap(), matcher.as_ref());
        assert_eq!(out, case["out"].as_str().unwrap(), "snippet case `{name}`");
    }
}

#[test]
fn iso_times() {
    assert_eq!(history::iso_ms(1762074000000), "2025-11-02T09:00:00.000Z");
    assert_eq!(history::iso_ms(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(history::iso_ms(951_782_400_123), "2000-02-29T00:00:00.123Z");
}

fn opt<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get(key).filter(|v| !v.is_null())
}

fn seeded() -> HistoryIndex {
    seed(HistoryIndex::open_in_memory().unwrap())
}

fn seed(index: HistoryIndex) -> HistoryIndex {
    let conn = index.connection();
    let f = fixture();
    let ix = &f["device"]["index"];
    for s in ix["sources"].as_array().unwrap() {
        conn.execute(
            "INSERT INTO sources(id, path, agent, session_id, subagent, cwd, branch, first_at, last_at) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                s["id"].as_i64(),
                s["path"].as_str(),
                s["agent"].as_str(),
                opt(s, "sessionId").and_then(Value::as_str),
                opt(s, "subagent").and_then(Value::as_str),
                opt(s, "cwd").and_then(Value::as_str),
                opt(s, "branch").and_then(Value::as_str),
                opt(s, "firstAt").and_then(Value::as_i64),
                opt(s, "lastAt").and_then(Value::as_i64),
            ],
        )
        .unwrap();
    }
    for t in ix["turns"].as_array().unwrap() {
        conn.execute(
            "INSERT INTO turns(id, source_id, line, byte_start, byte_len, at, role, kind, text, truncated) VALUES(?1, ?2, ?3, 0, 0, ?4, ?5, ?6, ?7, ?8)",
            params![
                t["id"].as_i64(),
                t["source"].as_i64(),
                t["line"].as_i64(),
                opt(t, "at").and_then(Value::as_i64),
                t["role"].as_str(),
                t["kind"].as_str(),
                t["text"].as_str(),
                t["truncated"] == true,
            ],
        )
        .unwrap();
        conn.execute("INSERT INTO turns_fts(rowid, text) VALUES(?1, ?2)", params![t["id"].as_i64(), t["text"].as_str()]).unwrap();
    }
    for c in ix["toolCalls"].as_array().unwrap() {
        conn.execute(
            "INSERT INTO tool_calls(id, source_id, call_id, name, line, byte_start, byte_len, at, input, result_line, result_start, result_len, result_at, result, result_dup_of)
             VALUES(?1, ?2, ?3, ?4, ?5, 0, 0, ?6, ?7, ?8, 0, 0, ?9, ?10, ?11)",
            params![
                c["id"].as_i64(),
                c["source"].as_i64(),
                c["callId"].as_str(),
                opt(c, "name").and_then(Value::as_str),
                opt(c, "line").and_then(Value::as_i64),
                opt(c, "at").and_then(Value::as_i64),
                opt(c, "input").and_then(Value::as_str),
                opt(c, "resultLine").and_then(Value::as_i64),
                opt(c, "resultAt").and_then(Value::as_i64),
                opt(c, "result").and_then(Value::as_str),
                opt(c, "resultDupOf").and_then(Value::as_str),
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tool_calls_fts(rowid, name, input, result) VALUES(?1, ?2, ?3, ?4)",
            params![
                c["id"].as_i64(),
                opt(c, "name").and_then(Value::as_str).unwrap_or(""),
                opt(c, "input").and_then(Value::as_str).unwrap_or(""),
                opt(c, "result").and_then(Value::as_str).unwrap_or(""),
            ],
        )
        .unwrap();
    }
    index
}

#[test]
fn device_cases() {
    let mut index = seeded();
    for case in fixture()["device"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let args = history::parse(&case["args"]).unwrap_or_else(|e| panic!("`{name}`: args refused: {e}"));
        let reach = history::reach(index.connection(), &args);
        if case["refused"] == true {
            assert_eq!(reach, Err(case["error"].as_str().unwrap().to_string()), "device case `{name}`: refused");
            continue;
        }
        let reach = reach.unwrap_or_else(|e| panic!("`{name}`: reach failed: {e}"));
        assert_eq!(json!(reach), case["reach"], "device case `{name}`: reach");
        let out = history::answer(index.connection_mut(), &args, &case["server"]);
        if let Some(error) = case["error"].as_str() {
            assert_eq!(out, Err(error.to_string()), "device case `{name}`: error");
        } else if let Some(prefix) = case["errorStartsWith"].as_str() {
            let err = out.expect_err(&format!("`{name}` must fail"));
            assert!(err.starts_with(prefix), "device case `{name}`: {err}");
        } else {
            assert_eq!(out.unwrap_or_else(|e| panic!("`{name}`: {e}")), case["out"], "device case `{name}`");
        }
    }
}

#[test]
fn query_never_reads_a_dropped_session_or_writes() {
    let mut index = seeded();
    let kept = json!({ "reach": ["5f0c2a1e-0000-4000-8000-000000000001"] });
    let run = |index: &mut HistoryIndex, sql: &str| {
        let args = history::parse(&json!({ "mode": "query", "sql": sql })).unwrap();
        history::answer(index.connection_mut(), &args, &kept)
    };
    // Only the kept session's rows, whatever the query asks.
    let out = run(&mut index, "SELECT DISTINCT session_id FROM turns UNION SELECT session_id FROM sessions").unwrap();
    assert_eq!(out["rows"], json!([["5f0c2a1e-0000-4000-8000-000000000001"]]));
    for sql in [
        "SELECT * FROM sources",
        "SELECT * FROM main.tool_calls",
        "SELECT * FROM turns_fts WHERE turns_fts MATCH 'backoff'",
        "SELECT * FROM temp.history_reach",
        "WITH x AS (SELECT * FROM main.turns) SELECT * FROM x",
        "INSERT INTO temp.history_reach VALUES('x')",
        "ATTACH DATABASE ':memory:' AS other",
        "SELECT 1; DELETE FROM turns",
        "SELECT load_extension('x')",
    ] {
        let err = run(&mut index, sql).expect_err(sql);
        assert!(err.starts_with("history query: "), "{sql}: {err}");
    }
    // The connection works normally again afterwards.
    assert!(index.connection().query_row("SELECT count(*) FROM main.turns", [], |r| r.get::<_, i64>(0)).unwrap() > 0);
}

#[test]
fn read_full_opens_the_raw_line_masked() {
    let dir = std::env::temp_dir().join(format!("exp-history-read-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.jsonl");
    let line = r#"{"type":"assistant","note":"token sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA here"}"#;
    std::fs::write(&path, format!("{line}\n")).unwrap();
    let mut index = HistoryIndex::open_in_memory().unwrap();
    let conn = index.connection();
    conn.execute(
        "INSERT INTO sources(id, path, agent, session_id) VALUES(1, ?1, 'claude', '5f0c2a1e-0000-4000-8000-000000000001')",
        [path.to_string_lossy()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO turns(id, source_id, line, byte_start, byte_len, at, role, kind, text, truncated) VALUES(1, 1, 0, 0, ?1, 0, 'assistant', 'prose', 'x', 1)",
        [line.len() as i64],
    )
    .unwrap();
    let args = history::parse(&json!({ "mode": "read", "ref": "t1", "full": true })).unwrap();
    let out = history::answer(index.connection_mut(), &args, &json!({ "reach": ["5f0c2a1e-0000-4000-8000-000000000001"] })).unwrap();
    let raw = out["raw"]["text"].as_str().unwrap();
    assert!(raw.contains("\"note\""), "{raw}");
    assert!(!raw.contains("AAAAAAAAAAAAAAAAAAAAAAAA"), "the raw line is masked: {raw}");
    assert_eq!(out["raw"]["truncated"], false);
    std::fs::remove_file(&path).unwrap();
    let out = history::answer(index.connection_mut(), &args, &json!({ "reach": ["5f0c2a1e-0000-4000-8000-000000000001"] })).unwrap();
    assert_eq!(out["raw"], Value::Null, "the raw file is gone");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_gateway_reads_the_index_file_read_only() {
    let dir = std::env::temp_dir().join(format!("exp-history-ro-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("index.sqlite");
    drop(seed(HistoryIndex::open(&path).unwrap()));
    let mut conn = history::open_read_only(&path).unwrap();
    let kept = json!({ "reach": ["5f0c2a1e-0000-4000-8000-000000000001"] });
    let search = history::parse(&json!({ "mode": "search", "query": "backoff" })).unwrap();
    assert_eq!(history::reach(&conn, &search).unwrap().len(), 3);
    let out = history::answer(&mut conn, &search, &kept).unwrap();
    assert_eq!(out["hits"].as_array().unwrap().len(), 5);
    let query = history::parse(&json!({ "mode": "query", "sql": "SELECT count(*) FROM turns" })).unwrap();
    assert_eq!(history::answer(&mut conn, &query, &kept).unwrap()["rows"], json!([[4]]));
    // A search after a query on the same connection still reads the tables.
    assert_eq!(history::answer(&mut conn, &search, &kept).unwrap()["hits"].as_array().unwrap().len(), 5);
    let _ = std::fs::remove_dir_all(&dir);
}
