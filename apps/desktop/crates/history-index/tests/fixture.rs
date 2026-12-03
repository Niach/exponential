//! Replays `packages/domain-contract/fixtures/history-index.json`: the pure
//! core case by case, and every projection case again through the SQLite
//! adapter (the stored rows must be the projected ones).

use history_index::mask::{self, Masker};
use history_index::project::{self, Agent, Pointer, Projector, Row};
use history_index::retention::{self, RawFile};
use history_index::HistoryIndex;
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/history-index.json"))
        .expect("fixture parses")
}

#[test]
fn constants_match_the_crate() {
    let f = fixture();
    let c = &f["constants"];
    assert_eq!(c["headBytes"], project::HEAD_BYTES as u64);
    assert_eq!(c["maskSlackBytes"], project::MASK_SLACK_BYTES as u64);
    assert_eq!(c["hashHexChars"], project::HASH_HEX_CHARS as u64);
    assert_eq!(c["enabledSettingsKey"], retention::ENABLED_KEY);
    assert_eq!(c["capSettingsKey"], retention::CAP_SETTINGS_KEY);
    assert_eq!(c["defaultCapGb"], retention::DEFAULT_CAP_GB);
    assert_eq!(c["bytesPerGb"], retention::BYTES_PER_GB);
    assert_eq!(c["liveGuardMs"], retention::LIVE_GUARD_MS);
    assert_eq!(c["cleanupPeriodDays"], retention::CLEANUP_PERIOD_DAYS);
    assert_eq!(c["entropy"]["minLen"], mask::ENTROPY_MIN_LEN as u64);
    assert_eq!(c["entropy"]["minBits"], mask::ENTROPY_MIN_BITS);
    assert_eq!(c["entropy"]["pathMaxBits"], mask::PATH_MAX_BITS);
    assert_eq!(c["entropy"]["blobMinLen"], mask::BLOB_MIN_LEN as u64);
    assert_eq!(c["markers"]["secret"], mask::SECRET);
    assert_eq!(c["markers"]["email"], mask::EMAIL);
    assert_eq!(c["markers"]["blob"], mask::BLOB);
    let keep: Vec<&str> = c["keepEmails"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(keep, mask::KEEP_EMAILS);
    let t = &c["throttle"];
    assert_eq!(t["nice"], history_index::throttle::NICE);
    assert_eq!(t["ioClass"], "idle");
    assert_eq!(t["memMinBytes"], history_index::throttle::MEM_MIN_BYTES);
    assert_eq!(t["recheckMs"], history_index::throttle::RECHECK_MS);
    assert_eq!(t["unitsSettingsKey"], history_index::throttle::UNITS_KEY);
    let units: Vec<&str> = t["defaultUnits"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(units, history_index::throttle::DEFAULT_UNITS);
    assert_eq!(
        t["unitsDir"].as_str().unwrap().replace("{uid}", "1000"),
        history_index::throttle::units_dir(1000).to_string_lossy()
    );
    let s = &c["stats"];
    assert_eq!(s["version"], history_index::stats::VERSION);
    assert_eq!(s["maxPassDurations"], history_index::stats::MAX_PASS_DURATIONS as u64);
    let rules: Vec<&str> = s["maskRules"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(rules, mask::RULES);
    assert_eq!(
        history_index::stats::stats_path(std::path::Path::new("/d")),
        std::path::Path::new("/d/history/stats.json")
    );
    assert_eq!(
        history_index::index_path(std::path::Path::new("/d")),
        std::path::Path::new("/d/history/index.sqlite")
    );
}

#[test]
fn mask_cases() {
    let masker = Masker::default();
    for case in fixture()["mask"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let out = masker.mask(case["input"].as_str().unwrap());
        assert_eq!(out, case["expected"].as_str().unwrap(), "mask case `{name}`");
    }
}

fn lines_of(case: &Value) -> Vec<String> {
    case["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect()
}

fn expected_rows(case: &Value) -> Vec<Row> {
    serde_json::from_value(case["expected"]["rows"].clone()).expect("rows parse")
}

#[test]
fn project_cases() {
    let masker = Masker::default();
    for case in fixture()["project"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let agent = Agent::parse(case["agent"].as_str().unwrap()).unwrap();
        let mut projector = Projector::new(agent);
        let mut rows = Vec::new();
        let mut start = 0u64;
        for (i, line) in lines_of(case).iter().enumerate() {
            let pointer = Pointer { line: i as u64, start, len: line.len() as u64 };
            rows.extend(projector.line(&masker, pointer, line.as_bytes()));
            start += line.len() as u64 + 1;
        }
        let expected = expected_rows(case);
        assert_eq!(rows.len(), expected.len(), "case `{name}`: row count\n{rows:#?}");
        for (got, want) in rows.iter().zip(&expected) {
            assert_eq!(got, want, "case `{name}`");
        }
        let meta = serde_json::to_value(&projector.meta).unwrap();
        assert_eq!(meta, case["expected"]["meta"], "case `{name}`: meta");
        let stats = serde_json::to_value(projector.stats).unwrap();
        assert_eq!(stats, case["expected"]["stats"], "case `{name}`: stats");
    }
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "exp-history-index-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The same cases through the adapter, written in one go and again line by
/// line (the incremental tailer must store the same rows).
#[test]
fn project_cases_through_sqlite() {
    let masker = Masker::default();
    let dir = temp_dir("replay");
    for (n, case) in fixture()["project"]["cases"].as_array().unwrap().iter().enumerate() {
        let name = case["name"].as_str().unwrap();
        let agent = Agent::parse(case["agent"].as_str().unwrap()).unwrap();
        let lines = lines_of(case);
        let expected = expected_rows(case);
        for incremental in [false, true] {
            let path = dir.join(format!("{n}-{incremental}.jsonl"));
            let mut index = HistoryIndex::open_in_memory().unwrap();
            if incremental {
                std::fs::write(&path, "").unwrap();
                for line in &lines {
                    let mut text = std::fs::read_to_string(&path).unwrap();
                    text.push_str(line);
                    // The line lands first without its newline: nothing is
                    // consumed until it is complete.
                    std::fs::write(&path, &text).unwrap();
                    index.ingest_file(&masker, agent, &path, 1).unwrap();
                    text.push('\n');
                    std::fs::write(&path, &text).unwrap();
                    index.ingest_file(&masker, agent, &path, 1).unwrap();
                }
            } else {
                std::fs::write(&path, lines.join("\n") + "\n").unwrap();
                let ingest = index.ingest_file(&masker, agent, &path, u64::MAX).unwrap();
                assert!(ingest.done, "case `{name}`");
            }
            let stored = stored_rows(&index);
            let want = merged(&expected);
            assert_eq!(stored, want, "case `{name}` (incremental: {incremental})");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// What the store holds for the expected rows: a result lands on its call's
/// row (the latest result per call).
#[derive(Debug, PartialEq)]
enum Stored {
    Turn(u64, Option<i64>, String, String, String, bool),
    Call(String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>),
}

fn merged(rows: &[Row]) -> Vec<Stored> {
    let mut turns = Vec::new();
    let mut calls: Vec<Stored> = Vec::new();
    for row in rows {
        match row {
            Row::Turn { at_line, at, role, kind, text, truncated } => {
                turns.push(Stored::Turn(at_line.line, *at, role.clone(), kind.clone(), text.clone(), *truncated))
            }
            Row::Call { call_id, name, input, .. } => {
                calls.push(Stored::Call(call_id.clone(), Some(name.clone()), Some(input.clone()), None, None, None))
            }
            Row::Result { call_id, text, hash, dup_of, .. } => {
                let slot = calls.iter_mut().rev().find(|c| matches!(c, Stored::Call(id, ..) if id == call_id));
                match slot {
                    Some(Stored::Call(_, _, _, r, h, d)) => {
                        *r = text.clone();
                        *h = Some(hash.clone());
                        *d = dup_of.clone();
                    }
                    _ => calls.push(Stored::Call(call_id.clone(), None, None, text.clone(), Some(hash.clone()), dup_of.clone())),
                }
            }
        }
    }
    turns.extend(calls);
    turns
}

fn stored_rows(index: &HistoryIndex) -> Vec<Stored> {
    let conn = index.connection();
    let mut out = Vec::new();
    let mut stmt = conn.prepare("SELECT line, at, role, kind, text, truncated FROM turns ORDER BY id").unwrap();
    for row in stmt
        .query_map([], |r| {
            Ok(Stored::Turn(r.get::<_, i64>(0)? as u64, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
        })
        .unwrap()
    {
        out.push(row.unwrap());
    }
    let mut stmt = conn
        .prepare("SELECT call_id, name, input, result, result_hash, result_dup_of FROM tool_calls ORDER BY id")
        .unwrap();
    for row in stmt
        .query_map([], |r| Ok(Stored::Call(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))
        .unwrap()
    {
        out.push(row.unwrap());
    }
    out
}

#[test]
fn retention_cases() {
    for case in fixture()["retention"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let files: Vec<RawFile> = serde_json::from_value(case["files"].clone()).unwrap();
        let drops = retention::plan_drops(&files, case["capBytes"].as_u64().unwrap(), case["now"].as_i64().unwrap());
        let expected: Vec<String> = serde_json::from_value(case["expected"].clone()).unwrap();
        assert_eq!(drops, expected, "retention case `{name}`");
    }
}

#[test]
fn enabled_cases() {
    for case in fixture()["enabled"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        assert_eq!(retention::enabled(&case["settings"]), case["expected"].as_bool().unwrap(), "enabled case `{name}`");
    }
}

#[test]
fn settings_cases() {
    for case in fixture()["settings"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        assert_eq!(
            retention::cap_bytes(&case["settings"]),
            case["expectedCapBytes"].as_u64().unwrap(),
            "settings case `{name}`"
        );
    }
}

#[test]
fn pin_cleanup_cases() {
    let dir = temp_dir("pin");
    for (n, case) in fixture()["pinCleanup"]["cases"].as_array().unwrap().iter().enumerate() {
        let name = case["name"].as_str().unwrap();
        let profile = dir.join(format!("p{n}"));
        std::fs::create_dir_all(&profile).unwrap();
        let path = profile.join("settings.json");
        match &case["before"] {
            Value::Null => {}
            Value::String(raw) => std::fs::write(&path, raw).unwrap(),
            other => std::fs::write(&path, serde_json::to_string(other).unwrap()).unwrap(),
        }
        retention::pin_cleanup_period(&profile).unwrap();
        let after = std::fs::read_to_string(&path).unwrap();
        match &case["expected"] {
            Value::String(raw) => assert_eq!(&after, raw, "pin case `{name}`"),
            expected => {
                let got: Value = serde_json::from_str(&after).unwrap();
                assert_eq!(&got, expected, "pin case `{name}`");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn throttle_cases() {
    use history_index::throttle::{decide, unit_patterns, Gate, Governor, PauseTotal};
    use std::collections::BTreeMap;
    for case in fixture()["throttle"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let patterns = unit_patterns(&case["settings"]);
        let mut governor = Governor::default();
        let mut pauses: BTreeMap<String, PauseTotal> = BTreeMap::new();
        for step in case["steps"].as_array().unwrap() {
            let units: Vec<String> = serde_json::from_value(step["units"].clone()).unwrap();
            let gate = decide(step["memAvailableBytes"].as_u64(), &units, &patterns);
            let (gate, _) = governor.step(step["at"].as_i64().unwrap(), gate, &mut pauses);
            let got = match gate {
                Gate::Run => "run",
                Gate::Pause(reason) => reason.as_str(),
            };
            assert_eq!(got, step["expected"].as_str().unwrap(), "case `{name}` at {}", step["at"]);
        }
        assert_eq!(serde_json::to_value(&pauses).unwrap(), case["expectedPauses"], "case `{name}`: pauses");
    }
}

#[test]
fn stats_cases() {
    use history_index::stats::{merge, Stats};
    for case in fixture()["stats"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let existing: Option<Stats> = serde_json::from_value(case["existing"].clone()).unwrap();
        let delta: Stats = serde_json::from_value(case["delta"].clone()).unwrap();
        let merged = merge(existing, &delta, case["now"].as_i64().unwrap());
        assert_eq!(serde_json::to_value(&merged).unwrap(), case["expected"], "case `{name}`");
    }
}
