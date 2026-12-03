//! The tailer end to end over a synthetic data dir laid out like a device's:
//! the claude store (a main transcript + a subagent), a codex rollout, a
//! journal and `runs.json`; then appends, a replaced file, the cap.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use history_index::{HistoryIndex, Tailer};
use serde_json::json;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "exp-history-sample-{tag}-{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn line(value: serde_json::Value) -> String {
    serde_json::to_string(&value).unwrap() + "\n"
}

fn claude_user(native: &str, ts: &str, text: &str) -> String {
    line(json!({"type": "user", "sessionId": native, "cwd": "/w", "gitBranch": "exp/session-0a1b2c3d",
                "timestamp": ts, "message": {"role": "user", "content": text}}))
}

fn claude_call(ts: &str, id: &str, command: &str) -> String {
    line(json!({"type": "assistant", "timestamp": ts, "message": {"role": "assistant",
                "content": [{"type": "tool_use", "id": id, "name": "Bash", "input": {"command": command}}]}}))
}

fn claude_result(ts: &str, id: &str, output: &str) -> String {
    line(json!({"type": "user", "timestamp": ts, "toolUseResult": {"stdout": output},
                "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": output}]}}))
}

fn set_old(path: &Path, days: u64) {
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(days * 86_400)).unwrap();
}

fn layout(dir: &Path) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let project = dir.join("agents/claude/store/projects/-w");
    fs::create_dir_all(project.join("native-1/subagents")).unwrap();
    let main = project.join("native-1.jsonl");
    fs::write(
        &main,
        [
            claude_user("native-1", "2026-11-01T09:00:00Z", "Why does the flaky gate time out?"),
            line(json!({"type": "api-request-blob", "timestamp": "2026-11-01T09:00:00Z", "message": {"content": "Why does the flaky gate time out?"}})),
            claude_call("2026-11-01T09:00:01Z", "a", "bun run test --shard 3/4"),
            claude_result("2026-11-01T09:00:02Z", "a", "error: timed out after 300000ms in sync.test.ts"),
            claude_call("2026-11-01T09:00:03Z", "b", "bun run test --shard 3/4"),
            claude_result("2026-11-01T09:00:04Z", "b", "error: timed out after 300000ms in sync.test.ts"),
        ]
        .concat(),
    )
    .unwrap();
    let sub = project.join("native-1/subagents/agent-x.jsonl");
    fs::write(&sub, claude_user("native-1", "2026-11-01T09:01:00Z", "Search the CI logs for the shard timeout")).unwrap();
    // claude's auto-memory is not a transcript.
    fs::create_dir_all(project.join("memory")).unwrap();
    fs::write(project.join("memory/notes.jsonl"), claude_user("m", "2026-11-01T00:00:00Z", "memory line")).unwrap();

    let rollouts = dir.join("agents/codex/p1/sessions/2026/11/01");
    fs::create_dir_all(&rollouts).unwrap();
    let rollout = rollouts.join("rollout-2026-11-01T10-00-00-cx.jsonl");
    fs::write(
        &rollout,
        [
            line(json!({"timestamp": "2026-11-01T10:00:00Z", "type": "session_meta", "payload": {"id": "native-cx", "cwd": "/c"}})),
            line(json!({"timestamp": "2026-11-01T10:00:01Z", "type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "Bump the codex model pin"}]}})),
        ]
        .concat(),
    )
    .unwrap();

    fs::create_dir_all(dir.join("journal")).unwrap();
    let journal = dir.join("journal/sess-j.jsonl");
    fs::write(&journal, line(json!({"kind": "narration", "text": "Opened the release checklist", "at": 1_793_000_000_000i64}))).unwrap();

    fs::write(
        dir.join("runs.json"),
        serde_json::to_string(&json!([
            {"sessionId": "sess-claude", "agentNativeSessionId": "native-1"},
            {"sessionId": "sess-codex", "agentNativeSessionId": "native-cx"}
        ]))
        .unwrap(),
    )
    .unwrap();
    (main, sub, rollout, journal)
}

#[test]
fn a_sample_store_indexes_resolves_and_searches() {
    let dir = temp_dir("e2e");
    let (main, _sub, _rollout, _journal) = layout(&dir);
    let mut tailer = Tailer::open(&dir).unwrap();
    let pass = tailer.pass();
    assert_eq!(pass.files, 4, "the memory dir is skipped");
    assert!(!pass.pending);

    let counts = tailer.index.counts().unwrap();
    assert_eq!(counts.sources, 4);
    assert_eq!(counts.sources_with_session, 4, "runs.json + the journal's file name");
    assert_eq!(counts.turns, 4);
    assert_eq!(counts.tool_calls, 2);
    assert_eq!(counts.results_deduped, 1);

    let hits = tailer.index.search("timed out after", 10).unwrap();
    assert_eq!(hits.len(), 1, "the duplicate result is not indexed twice: {hits:#?}");
    assert_eq!(hits[0].session_id.as_deref(), Some("sess-claude"));
    assert!(hits[0].snippet.contains("[timed out after]"), "{}", hits[0].snippet);
    // The pointer opens the verbatim raw line.
    let raw = fs::read(&main).unwrap();
    let call_line = &raw[hits[0].start.unwrap() as usize..][..hits[0].len.unwrap() as usize];
    assert!(String::from_utf8_lossy(call_line).contains("\"tool_use\""));
    // Case-insensitive, short queries fall back to LIKE.
    assert_eq!(tailer.index.search("SHARD TIMEOUT", 10).unwrap().len(), 1);
    assert!(!tailer.index.search("ci", 10).unwrap().is_empty());
    let codex = tailer.index.search("codex model pin", 10).unwrap();
    assert_eq!(codex[0].session_id.as_deref(), Some("sess-codex"));
    assert_eq!(tailer.index.search("release checklist", 10).unwrap()[0].session_id.as_deref(), Some("sess-j"));
    assert!(tailer.index.search("memory line", 10).unwrap().is_empty());

    // Appends are picked up from the stored offset; nothing is doubled.
    let mut text = fs::read_to_string(&main).unwrap();
    text.push_str(&claude_user("native-1", "2026-11-01T09:05:00Z", "Raise the shard timeout to 600s"));
    fs::write(&main, &text).unwrap();
    let pass = tailer.pass();
    assert_eq!(pass.rows, 1);
    assert_eq!(tailer.index.counts().unwrap().turns, 5);

    // A replaced (shorter) file is projected again from 0.
    fs::write(&main, claude_user("native-1", "2026-11-02T08:00:00Z", "fresh start")).unwrap();
    tailer.pass();
    let counts = tailer.index.counts().unwrap();
    assert_eq!(counts.turns, 4, "the main file's two turns were replaced by its one");
    assert_eq!(counts.tool_calls, 0);
    assert!(tailer.index.search("timed out", 10).unwrap().is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn over_the_cap_the_oldest_raw_goes_and_the_index_stays() {
    let dir = temp_dir("cap");
    let (main, sub, rollout, journal) = layout(&dir);
    for (path, days) in [(&main, 30), (&sub, 20), (&rollout, 10), (&journal, 0)] {
        set_old(path, days);
    }
    let mut tailer = Tailer::open(&dir).unwrap();
    tailer.pass();
    let before = tailer.index.counts().unwrap();

    // Under the default 20 GB cap nothing goes.
    assert!(tailer.enforce_cap(history_index::tailer::now_ms()).is_empty());

    // A 1 GB cap is still far above this store: nothing goes either.
    fs::write(dir.join("settings.json"), r#"{"historyRawCapGb":1}"#).unwrap();
    assert!(tailer.enforce_cap(history_index::tailer::now_ms()).is_empty());

    // A cap one byte under the store: the oldest raw file (30 days) goes.
    let total: u64 = [&main, &sub, &rollout, &journal].iter().map(|p| fs::metadata(p).unwrap().len()).sum();
    let deleted = tailer.enforce_cap_bytes(total - 1, history_index::tailer::now_ms());
    assert_eq!(deleted, vec![main.to_string_lossy().to_string()], "the oldest file goes first");
    assert!(!main.exists());
    // A cap under everything: the journal is live (written today), never dropped.
    let deleted = tailer.enforce_cap_bytes(1, history_index::tailer::now_ms());
    assert_eq!(deleted.len(), 2);
    assert!(journal.exists());
    for kept in [&sub, &rollout] {
        assert!(!kept.exists());
    }
    let after = tailer.index.counts().unwrap();
    assert_eq!(after.raw_dropped, 3, "the dropped raw files are marked");
    assert_eq!(after.turns, before.turns, "the index always stays");
    assert_eq!(after.tool_calls, before.tool_calls);
    assert_eq!(tailer.index.search("timed out after", 10).unwrap().len(), 1);
    // A later pass does not resurrect or double anything.
    tailer.pass();
    assert_eq!(tailer.index.counts().unwrap().turns, before.turns);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn two_hosts_on_one_data_dir_never_double_a_row() {
    let dir = temp_dir("two-hosts");
    layout(&dir);
    let index_path = history_index::index_path(&dir);
    let mut a = Tailer::with_index(&dir, HistoryIndex::open(&index_path).unwrap());
    let mut b = Tailer::with_index(&dir, HistoryIndex::open(&index_path).unwrap());
    a.budget = 200;
    b.budget = 200;
    for _ in 0..50 {
        a.pass();
        b.pass();
    }
    let counts = a.index.counts().unwrap();
    assert_eq!(counts.turns, 4);
    assert_eq!(counts.tool_calls, 2);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&index_path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(index_path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
    }
    let _ = fs::remove_dir_all(&dir);
}
