//! THE RESOURCE CAP AND THE COUNTERS (`history-index.json` `throttle.cases`,
//! `stats.cases`) through the loop both hosts run, with the probes
//! injected: paused for memory, paused for a game, resumed; the counters in
//! `history/stats.json` hold counts only and go with the switch-off.

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;

use common::temp_dir;
use history_index::stats::{stats_path, utc_date, Stats};
use history_index::throttle::{self, parse_mem_available, Probes, Reason, SystemProbes};
use history_index::{Runner, Tailer, Tick};

const STEAM: &str = "app-steam-app570-412233.scope";
const STRIPE: &str = concat!("rk_", "live_", "Sh0rtStr1pe");
const CF_ID: &str = concat!("3f2a9c1e7b5d4a6f", "8e0c2b4d6f8a1c3e.access");

struct Fake {
    state: RefCell<(Option<u64>, Vec<String>)>,
}

impl Fake {
    fn new() -> Self {
        Self { state: RefCell::new((Some(32_000_000_000), Vec::new())) }
    }
    fn set(&self, mem: Option<u64>, units: &[&str]) {
        *self.state.borrow_mut() = (mem, units.iter().map(|u| u.to_string()).collect());
    }
}

impl Probes for Fake {
    fn mem_available(&self) -> Option<u64> {
        self.state.borrow().0
    }
    fn units(&self) -> Vec<String> {
        self.state.borrow().1.clone()
    }
}

fn layout(dir: &Path, settings: &str) -> std::path::PathBuf {
    let project = dir.join("agents/claude/store/projects/-w");
    fs::create_dir_all(&project).unwrap();
    let line = |v: serde_json::Value| serde_json::to_string(&v).unwrap() + "\n";
    let mut text = line(serde_json::json!({"type": "user", "sessionId": "n1", "timestamp": "2026-12-01T09:00:00Z",
        "message": {"role": "user", "content": "the stats question about the parser"}}));
    text += &line(serde_json::json!({"type": "assistant", "timestamp": "2026-12-01T09:00:01Z", "message": {"role": "assistant", "content": [
        {"type": "tool_use", "id": "b1", "name": "Bash", "input": {"command": format!("curl -H \"CF-Access-Client-Id: {CF_ID}\" https://h/x && pay {STRIPE}")}}
    ]}}));
    fs::write(project.join("n1.jsonl"), text).unwrap();
    let profile = dir.join("agents/claude/p1");
    fs::create_dir_all(profile.join("projects")).unwrap();
    fs::write(profile.join("settings.json"), "{\"theme\":\"dark\"}").unwrap();
    fs::write(dir.join("settings.json"), settings).unwrap();
    profile
}

fn read_stats(dir: &Path) -> Stats {
    serde_json::from_str(&fs::read_to_string(stats_path(dir)).unwrap()).unwrap()
}

#[test]
fn paused_for_memory_and_a_game_then_resumed() {
    let dir = temp_dir("throttle");
    let profile = layout(&dir, r#"{"historyIndex":true}"#);
    let probes = Fake::new();
    let mut runner = Runner::new(Tailer::open(&dir).unwrap());

    // Short of memory: no pass, no pin.
    probes.set(Some(7_900_000_000), &["app-org.chromium.Chromium-1.scope"]);
    assert_eq!(runner.tick(&probes, 0), Tick::Paused(Reason::Memory));
    assert_eq!(runner.tailer.index.counts().unwrap().turns, 0, "nothing indexed while paused");
    assert_eq!(fs::read_to_string(profile.join("settings.json")).unwrap(), "{\"theme\":\"dark\"}", "no pin while paused");

    // A game starts (it wins over memory): still no pass.
    probes.set(Some(7_900_000_000), &["app-org.chromium.Chromium-1.scope", STEAM]);
    assert_eq!(runner.tick(&probes, 60_000), Tick::Paused(Reason::Game));
    probes.set(Some(32_000_000_000), &[STEAM]);
    assert_eq!(runner.tick(&probes, 120_000), Tick::Paused(Reason::Game));
    assert_eq!(runner.tailer.index.counts().unwrap().turns, 0);

    // The game ends, memory is back: the pass runs, the pin with it.
    probes.set(Some(32_000_000_000), &[]);
    let Tick::Ran(pass) = runner.tick(&probes, 180_000) else { panic!("resumed") };
    assert!(pass.rows >= 2, "{pass:?}");
    assert!(fs::read_to_string(profile.join("settings.json")).unwrap().contains("cleanupPeriodDays"));
    runner.flush(180_000);

    let stats = read_stats(&dir);
    assert_eq!(stats.version, Some(history_index::stats::VERSION));
    assert_eq!(stats.since, Some(180_000));
    assert_eq!(stats.pauses["memory"].count, 1);
    assert_eq!(stats.pauses["memory"].ms, 60_000);
    assert_eq!(stats.pauses["game"].count, 1);
    assert_eq!(stats.pauses["game"].ms, 120_000);
    assert_eq!(stats.passes.count, 1);
    assert_eq!(stats.passes.durations_ms.len(), 1);
    assert_eq!(stats.rows, pass.rows);
    assert_eq!(stats.bytes, pass.bytes);
    assert_eq!(stats.masked.get("token.stripe"), Some(&1), "{:?}", stats.masked);
    assert_eq!(stats.masked.get("cfAccess"), Some(&1), "{:?}", stats.masked);
    assert!(stats.errors.is_empty(), "{:?}", stats.errors);
    assert_eq!(stats.index_size.len(), 1);
    assert_eq!(stats.index_size[0].date, "1970-01-01");
    assert!(stats.index_size[0].bytes > 0);

    // Counts only: no text, value or path in the file; owner-only.
    let raw = fs::read_to_string(stats_path(&dir)).unwrap();
    for leak in [STRIPE, "Sh0rtStr1pe", "3f2a9c1e7b5d4a6f", "parser", "stats question", "-w", "n1.jsonl", dir.to_str().unwrap()] {
        assert!(!raw.contains(leak), "stats.json holds `{leak}`");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(stats_path(&dir)).unwrap().permissions().mode() & 0o777, 0o600);
    }

    // A configured pattern: another launcher's scope pauses, Steam no more.
    fs::write(dir.join("settings.json"), r#"{"historyIndex":true,"historyPauseUnits":["app-lutris-*.scope"]}"#).unwrap();
    probes.set(Some(32_000_000_000), &[STEAM]);
    assert!(matches!(runner.tick(&probes, 240_000), Tick::Ran(_)));
    probes.set(Some(32_000_000_000), &["app-lutris-7.scope"]);
    assert_eq!(runner.tick(&probes, 300_000), Tick::Paused(Reason::Game));
    probes.set(Some(32_000_000_000), &[]);
    assert!(matches!(runner.tick(&probes, 360_000), Tick::Ran(_)));
    runner.flush(360_000);
    let stats = read_stats(&dir);
    assert_eq!(stats.pauses["game"].count, 2, "the delta merged into the file");
    assert_eq!(stats.pauses["game"].ms, 180_000);
    assert_eq!(stats.passes.count, 3);
    assert_eq!(stats.since, Some(180_000), "since stays the first write");
    assert_eq!(stats.index_size.len(), 1, "one sample per day");

    // The switch-off deletes history/: the counters reset, and a later
    // flush never recreates the dir.
    drop(runner);
    history_index::pin::disable(&dir).unwrap();
    assert!(!stats_path(&dir).exists());
    let mut delta = Stats::default();
    delta.error("resolve");
    history_index::stats::flush(&dir, &mut delta, 420_000).unwrap();
    assert!(!dir.join("history").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn two_hosts_add_up_in_one_file() {
    let dir = temp_dir("stats-two");
    fs::create_dir_all(dir.join("history")).unwrap();
    for host in 0..2u64 {
        let mut delta = Stats::default();
        delta.pass(10 + host, 5);
        delta.rows = 7;
        delta.error("ingest.PermissionDenied");
        history_index::stats::flush(&dir, &mut delta, 1_000 + host as i64).unwrap();
        assert!(delta.is_empty(), "a flushed delta is cleared");
    }
    let stats = read_stats(&dir);
    assert_eq!(stats.passes.count, 2);
    assert_eq!(stats.passes.durations_ms, vec![10, 11]);
    assert_eq!(stats.passes.cpu_ms, 10);
    assert_eq!(stats.rows, 14);
    assert_eq!(stats.errors["ingest.PermissionDenied"], 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pass_durations_keep_the_newest() {
    let mut existing = Stats::default();
    existing.passes.durations_ms = (0..history_index::stats::MAX_PASS_DURATIONS as u64).collect();
    let mut delta = Stats::default();
    delta.pass(999_999, 0);
    let merged = history_index::stats::merge(Some(existing), &delta, 0);
    assert_eq!(merged.passes.durations_ms.len(), history_index::stats::MAX_PASS_DURATIONS);
    assert_eq!(merged.passes.durations_ms[0], 1);
    assert_eq!(*merged.passes.durations_ms.last().unwrap(), 999_999);
}

#[test]
fn system_probes_read_meminfo_and_the_unit_dirs() {
    assert_eq!(parse_mem_available("MemTotal: 64000000 kB\nMemAvailable:   48036484 kB\n"), Some(48_036_484 * 1024));
    assert_eq!(parse_mem_available("MemTotal: 1 kB\n"), None);
    let dir = temp_dir("probes");
    fs::write(dir.join("meminfo"), "MemTotal: 16 kB\nMemAvailable: 4 kB\n").unwrap();
    let units = dir.join("app.slice");
    fs::create_dir_all(units.join(STEAM)).unwrap();
    fs::create_dir_all(units.join("dconf.service")).unwrap();
    fs::write(units.join("memory.current"), "1").unwrap();
    let probes = SystemProbes { meminfo: dir.join("meminfo"), units_dir: units };
    assert_eq!(probes.mem_available(), Some(4096));
    let mut names = probes.units();
    names.sort();
    assert_eq!(names, vec![STEAM.to_string(), "dconf.service".to_string()], "cgroup files are not units");
    let missing = SystemProbes { meminfo: dir.join("none"), units_dir: dir.join("none") };
    assert_eq!(missing.mem_available(), None);
    assert!(missing.units().is_empty());
    assert_eq!(
        throttle::units_dir(1000),
        Path::new("/sys/fs/cgroup/user.slice/user-1000.slice/user@1000.service/app.slice")
    );
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(target_os = "linux")]
#[test]
fn the_tailer_thread_runs_at_the_lowest_cpu_and_io_priority() {
    std::thread::spawn(|| {
        assert_eq!(throttle::lower_current_thread(), (true, true));
        // nice 19, IO class 3 = idle.
        assert_eq!(throttle::current_thread_priority(), (throttle::NICE, 3));
    })
    .join()
    .unwrap();
}

#[test]
fn utc_dates() {
    assert_eq!(utc_date(0), "1970-01-01");
    assert_eq!(utc_date(951_782_400_000), "2000-02-29");
    assert_eq!(utc_date(1_764_720_000_000), "2025-12-03");
    assert_eq!(utc_date(1_796_169_599_999), "2026-12-01");
}
