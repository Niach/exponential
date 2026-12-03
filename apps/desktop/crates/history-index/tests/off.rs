//! OFF BY DEFAULT (`history-index.json` `enabled.cases`): without
//! `historyIndex: true` in settings.json nothing starts: no tailer, no index
//! file, no profile edit, no raw-file deletion.

mod common;

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use common::temp_dir;
use history_index::{index_path, retention, spawn};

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
    let handle = spawn(dir.clone()).unwrap();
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
    // Off again: the running tailer stops before its next pass (it sleeps a
    // minute between passes; the process ending here ends it too).
    fs::write(dir.join("settings.json"), r#"{"historyIndex":false}"#).unwrap();
    assert!(!retention::enabled_in(&dir));
}
