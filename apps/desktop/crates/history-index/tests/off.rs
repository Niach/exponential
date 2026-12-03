//! OFF BY DEFAULT (`history-index.json` `enabled.cases`): without
//! `historyIndex: true` in settings.json nothing starts: no tailer, no index
//! file, no profile edit, no raw-file deletion.

mod common;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use common::temp_dir;
use history_index::throttle::Probes;
use history_index::{index_path, retention, spawn, spawn_with};

/// Plenty of memory and no game, whatever the test machine has: the
/// resource cap never pauses these tailers (`tests/throttle.rs` covers it).
struct Roomy;

impl Probes for Roomy {
    fn mem_available(&self) -> Option<u64> {
        Some(64_000_000_000)
    }
    fn units(&self) -> Vec<String> {
        Vec::new()
    }
}

/// A data dir with a claude profile, an old transcript in the store and a
/// cap far below it (were anything running, the transcript would go).
fn layout(dir: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let project = dir.join("agents/claude/store/projects/-w");
    fs::create_dir_all(&project).unwrap();
    let transcript = project.join("old.jsonl");
    fs::write(
        &transcript,
        r#"{"type":"user","timestamp":"2026-10-01T09:00:00Z","message":{"role":"user","content":"an old question"}}"#.to_string() + "\n",
    )
    .unwrap();
    let file = fs::OpenOptions::new().write(true).open(&transcript).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(90 * 86_400)).unwrap();
    let profile = dir.join("agents/claude/p1");
    fs::create_dir_all(profile.join("projects")).unwrap();
    fs::write(profile.join("settings.json"), "{\"theme\":\"dark\"}").unwrap();
    (transcript, profile)
}

fn untouched(dir: &Path, transcript: &Path, profile: &Path) {
    assert!(!dir.join("history").exists(), "no index dir");
    assert!(!index_path(dir).exists(), "no index file");
    assert!(transcript.exists(), "no raw file deleted");
    assert_eq!(fs::read_to_string(profile.join("settings.json")).unwrap(), "{\"theme\":\"dark\"}", "no profile edit");
}

#[test]
fn off_unless_settings_say_true() {
    for settings in [None, Some("{}"), Some(r#"{"historyIndex":false}"#), Some(r#"{"historyIndex":"yes"}"#), Some(r#"{"historyIndex":1}"#), Some("not json")] {
        let dir = temp_dir("off");
        let (transcript, profile) = layout(&dir);
        if let Some(settings) = settings {
            fs::write(dir.join("settings.json"), settings).unwrap();
        }
        assert!(!retention::enabled_in(&dir), "{settings:?}");
        let handle = spawn(dir.clone()).unwrap();
        assert!(handle.is_none(), "{settings:?}: a tailer started");
        std::thread::sleep(Duration::from_millis(300));
        untouched(&dir, &transcript, &profile);
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn on_builds_the_index_and_pins_profiles() {
    let dir = temp_dir("on");
    let (transcript, profile) = layout(&dir);
    fs::write(dir.join("settings.json"), r#"{"historyIndex":true}"#).unwrap();
    assert!(retention::enabled_in(&dir));
    let handle = spawn_with(dir.clone(), Box::new(Roomy)).unwrap();
    assert!(handle.is_some());
    let deadline = Instant::now() + Duration::from_secs(20);
    let pinned = || {
        fs::read_to_string(profile.join("settings.json"))
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .is_some_and(|v| v["cleanupPeriodDays"] == retention::CLEANUP_PERIOD_DAYS && v["theme"] == "dark")
    };
    while !(index_path(&dir).exists() && pinned()) {
        assert!(Instant::now() < deadline, "the tailer did not index and pin in time");
        std::thread::sleep(Duration::from_millis(50));
    }
    // Under the default 20 GB cap the old transcript stays.
    assert!(transcript.exists());
    // Off again: the running tailer sees it within a second, undoes the pin
    // (the theme stays, the key goes), deletes the index and stops.
    fs::write(dir.join("settings.json"), r#"{"historyIndex":false}"#).unwrap();
    handle.unwrap().join().unwrap();
    assert!(!dir.join("history").exists());
    assert_eq!(fs::read_to_string(profile.join("settings.json")).unwrap().parse::<serde_json::Value>().unwrap(), serde_json::json!({"theme": "dark"}));
    assert!(transcript.exists());
    let _ = fs::remove_dir_all(&dir);
}

// ── UNPIN (`history-index.json` `unpin.cases`) ─────────────────────────────

fn fixture() -> serde_json::Value {
    serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/history-index.json")).unwrap()
}

fn write_json(path: &Path, value: &serde_json::Value) {
    match value {
        serde_json::Value::Null => {
            let _ = fs::remove_file(path);
        }
        other => fs::write(path, serde_json::to_string(other).unwrap()).unwrap(),
    }
}

fn read_json(path: &Path) -> serde_json::Value {
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap(),
        Err(_) => serde_json::Value::Null,
    }
}

fn set_switch(dir: &Path, on: bool) {
    fs::write(dir.join("settings.json"), format!("{{\"historyIndex\":{on}}}")).unwrap();
}

fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn unpin_cases() {
    for case in fixture()["unpin"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let dir = temp_dir("unpin");
        let (transcript, profile) = layout(&dir);
        let settings = profile.join("settings.json");
        write_json(&settings, &case["before"]);
        let history = dir.join("history");
        let cycles = case.get("cycles").and_then(serde_json::Value::as_u64).unwrap_or(1);
        for cycle in 0..cycles {
            let pinned = || read_json(&settings)["cleanupPeriodDays"] == retention::CLEANUP_PERIOD_DAYS;
            match case["offAt"].as_str().unwrap() {
                "running" => {
                    set_switch(&dir, true);
                    let handle = spawn_with(dir.clone(), Box::new(Roomy)).unwrap().expect("on: a tailer starts");
                    wait_for(&format!("{name}: index + pin (cycle {cycle})"), || index_path(&dir).exists() && pinned());
                    assert!(history.join("pins.json").exists(), "{name}: the pin is recorded");
                    if !case["personEdit"].is_null() {
                        write_json(&settings, &case["personEdit"]);
                    }
                    set_switch(&dir, false);
                    // The running tailer sees the switch within a second,
                    // undoes the pin, deletes the index and stops.
                    handle.join().unwrap();
                }
                "startup" => {
                    // An earlier run left a pin and an index; no host runs now.
                    set_switch(&dir, true);
                    let mut tailer = history_index::Tailer::open(&dir).unwrap();
                    tailer.pass();
                    history_index::pin::pin_profiles(&dir);
                    drop(tailer);
                    assert!(pinned() && index_path(&dir).exists(), "{name}: the earlier run");
                    if !case["personEdit"].is_null() {
                        write_json(&settings, &case["personEdit"]);
                    }
                    set_switch(&dir, false);
                    // A host starts with the switch off.
                    assert!(spawn(dir.clone()).unwrap().is_none(), "{name}: off starts nothing");
                }
                other => panic!("unknown offAt {other}"),
            }
            assert!(!history.exists(), "{name}: the index dir is gone (cycle {cycle})");
            assert_eq!(read_json(&settings), case["expected"], "{name}: the profile after off (cycle {cycle})");
        }
        assert!(transcript.exists(), "{name}: raw transcripts stay");
        // Off with nothing left over is a no-op.
        assert!(spawn(dir.clone()).unwrap().is_none());
        assert_eq!(read_json(&settings), case["expected"], "{name}: a second off changes nothing");
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_restart_while_on_keeps_the_first_record() {
    let dir = temp_dir("restart");
    let (_transcript, profile) = layout(&dir);
    let settings = profile.join("settings.json");
    fs::write(&settings, r#"{"cleanupPeriodDays":30}"#).unwrap();
    history_index::pin::pin_profiles(&dir);
    // A second host start while on: the profile already holds our value.
    history_index::pin::pin_profiles(&dir);
    let pins = history_index::pin::load_pins(&dir);
    assert_eq!(pins.profiles["p1"], history_index::pin::Previous::Value(serde_json::json!(30)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir.join("history")), 0o700);
        assert_eq!(mode(&dir.join("history/pins.json")), 0o600);
    }
    history_index::disable(&dir).unwrap();
    assert_eq!(read_json(&settings), serde_json::json!({"cleanupPeriodDays": 30}));
    let _ = fs::remove_dir_all(&dir);
}
