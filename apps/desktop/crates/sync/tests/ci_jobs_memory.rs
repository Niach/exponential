//! #EXP-2445: what the synced `ci_jobs` table holds in memory, and what a
//! §5.6c refetch of it holds at its peak, counted by this binary's own
//! global allocator. "Before" = the jsonb columns (`steps`, `needs`,
//! `matrix`; `runs_on` stays a `Value` either way) as `serde_json::Value`
//! trees and the wholesale refetch (the whole table's raw maps, then a
//! second decoded table beside the live one); "after" = [`CiJobRow`]'s
//! compact JSON text and the paged refetch (`ShapeStore::read_page`, each
//! page written over the live rows).
//!
//! ```sh
//! cargo test -p sync --release --test ci_jobs_memory -- --ignored --nocapture
//! ```
//! (`CI_JOBS_ROWS` = how many rows, default 41,890: the real store's count.)

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::Mutex;

use domain::hydrate::{tolerant_opt_i64, tolerant_opt_json};
use domain::rows::CiJobRow;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sync::collections::decode_rows;
use sync::protocol::{RowKey, ShapeMessage, ShapeState};
use sync::shapes::shape_by_name;
use sync::store::ShapeStore;

struct Counting;

static LIVE: AtomicIsize = AtomicIsize::new(0);
static PEAK: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            grew(layout.size() as isize);
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size() as isize, Ordering::Relaxed);
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let out = unsafe { System.realloc(ptr, layout, new_size) };
        if !out.is_null() {
            grew(new_size as isize - layout.size() as isize);
        }
        out
    }
}

fn grew(by: isize) {
    let live = LIVE.fetch_add(by, Ordering::Relaxed) + by;
    PEAK.fetch_max(live, Ordering::Relaxed);
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// One measurement at a time (the counters are process-wide).
static SERIAL: Mutex<()> = Mutex::new(());

fn live() -> isize {
    LIVE.load(Ordering::Relaxed)
}

/// Peak bytes above the live count at the call, while `f` runs.
fn peak_during<R>(f: impl FnOnce() -> R) -> (R, isize) {
    let base = live();
    PEAK.store(base, Ordering::Relaxed);
    let out = f();
    (out, PEAK.load(Ordering::Relaxed) - base)
}

/// The row as it decoded before #EXP-2445 (the generated struct of
/// 7fc7da1c8c: the jsonb columns as `Value`).
#[allow(dead_code)]
#[derive(Debug, Deserialize)]
struct ValueCiJobRow {
    id: String,
    #[serde(default)]
    team_id: Option<String>,
    #[serde(default)]
    run_id: String,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    check: String,
    #[serde(default, deserialize_with = "tolerant_opt_i64")]
    position: Option<i64>,
    #[serde(default, deserialize_with = "tolerant_opt_json")]
    runs_on: Option<Value>,
    #[serde(default, deserialize_with = "tolerant_opt_json")]
    needs: Option<Value>,
    #[serde(default, deserialize_with = "tolerant_opt_json")]
    matrix: Option<Value>,
    #[serde(default, deserialize_with = "tolerant_opt_i64")]
    timeout_min: Option<i64>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    runner_device_id: Option<String>,
    #[serde(default, deserialize_with = "tolerant_opt_json")]
    steps: Option<Value>,
    #[serde(default)]
    log_key: Option<String>,
    #[serde(default, deserialize_with = "tolerant_opt_i64")]
    log_bytes: Option<i64>,
    #[serde(default)]
    queued_at: Option<String>,
    #[serde(default)]
    started_at: Option<String>,
    #[serde(default)]
    completed_at: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    external_id: Option<String>,
    #[serde(default)]
    external_url: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
}

struct TempDb(PathBuf);

impl TempDb {
    fn new() -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        Self(std::env::temp_dir().join(format!("exp-ci-jobs-memory-{}-{n}/sync.sqlite", std::process::id())))
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        if let Some(dir) = self.0.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn uuid(kind: u32, n: usize) -> String {
    format!("{kind:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}", n % 0xffff, n % 0xfff, (n / 7) % 0xfff, n * 2654435761 % 0xffff_ffff_ffff)
}

const STEP_NAMES: [&str; 8] = ["Checkout", "Install", "Typecheck", "Unit tests (shard 1/4)", "Build web", "Migrations from scratch", "cargo check -p ui", "Upload results"];

/// A real-shaped job: 10–30 steps of name/status/conclusion/startedAt/completedAt.
fn job(n: usize) -> Map<String, Value> {
    let start = 1_794_564_000_000_i64 + n as i64 * 60_000;
    let steps: Vec<Value> = (0..10 + n % 21)
        .map(|i| {
            json!({
                "name": format!("{} {i}", STEP_NAMES[i % STEP_NAMES.len()]),
                "status": "completed",
                "conclusion": if i % 9 == 8 { "skipped" } else { "success" },
                "startedAt": start + i as i64 * 4_000,
                "completedAt": start + i as i64 * 4_000 + 3_500,
            })
        })
        .collect();
    let row = json!({
        "id": uuid(0xc1, n), "team_id": uuid(0x7e, 1), "run_id": uuid(0x2a, n / 12), "key": format!("test-{}", n % 12),
        "check": format!("test ({})", n % 12), "position": n % 12, "runs_on": ["self-hosted", "linux", "x64"], "needs": ["build"],
        "matrix": {"shard": format!("{}/4", n % 4 + 1)}, "timeout_min": 30, "status": "completed", "conclusion": "success",
        "reason": null, "runner_device_id": uuid(0xde, n % 3), "steps": steps, "log_key": format!("ci/{}/log.txt", uuid(0xc1, n)),
        "log_bytes": 182_734, "queued_at": "2026-12-01 10:00:00.123+00", "started_at": "2026-12-01 10:00:03.456+00",
        "completed_at": "2026-12-01 10:04:12.789+00", "provider": "exponential", "external_id": null, "external_url": null,
        "created_at": "2026-12-01 10:00:00.123+00", "updated_at": "2026-12-01 10:04:12.789+00",
    });
    row.as_object().cloned().unwrap()
}

fn seeded_store(db: &TempDb, rows: usize) -> ShapeStore {
    let store = ShapeStore::open(&db.0).expect("store opens");
    let spec = shape_by_name("ci_jobs").unwrap();
    let state = ShapeState { handle: "h".into(), offset: "0_0".into(), needs_refetch: false, is_live: true };
    for chunk in (0..rows).collect::<Vec<_>>().chunks(2000) {
        let msgs: Vec<ShapeMessage> = chunk.iter().map(|&n| ShapeMessage::Insert { key: RowKey::Single(uuid(0xc1, n)), value: job(n) }).collect();
        store.apply_batch(spec, &msgs, Some(&state)).expect("batch");
    }
    store
}

fn value_table(store: &ShapeStore) -> HashMap<RowKey, ValueCiJobRow> {
    let maps = store.read_all(shape_by_name("ci_jobs").unwrap()).expect("rows");
    maps.into_iter()
        .map(|map| serde_json::from_value::<ValueCiJobRow>(Value::Object(map)).expect("decodes"))
        .map(|row| (RowKey::Single(row.id.clone()), row))
        .collect()
}

/// Before: the wholesale refetch (`read_all`, decode, swap) beside the live table.
fn wholesale_refetch(store: &ShapeStore, live: &mut HashMap<RowKey, ValueCiJobRow>) {
    let fresh = value_table(store);
    let old = std::mem::replace(live, fresh);
    drop(old);
}

/// After: the paged refetch (`refetch_into`): each page over the live rows,
/// then the rows no page held go.
fn paged_refetch(store: &ShapeStore, live: &mut HashMap<RowKey, CiJobRow>) {
    let spec = shape_by_name("ci_jobs").unwrap();
    let mut seen = HashSet::new();
    let mut after: Option<RowKey> = None;
    loop {
        let maps = store.read_page(spec, after.as_ref(), 2048).expect("page");
        let next = if maps.len() < 2048 { None } else { maps.last().and_then(|row| ShapeStore::page_key(spec, row)) };
        for (key, row) in decode_rows::<CiJobRow>(maps) {
            seen.insert(key.clone());
            live.insert(key, row);
        }
        match next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    live.retain(|key, _| seen.contains(key));
}

struct Numbers {
    rows: usize,
    held_before: isize,
    held_after: isize,
    refetch_before: isize,
    refetch_after: isize,
}

fn measure(rows: usize) -> Numbers {
    let _serial = SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let db = TempDb::new();
    let store = seeded_store(&db, rows);

    let base = live();
    let mut before = value_table(&store);
    let held_before = live() - base;
    let (_, refetch_before) = peak_during(|| wholesale_refetch(&store, &mut before));
    assert_eq!(before.len(), rows);
    drop(before);

    let base = live();
    let spec = shape_by_name("ci_jobs").unwrap();
    let mut after: HashMap<RowKey, CiJobRow> = decode_rows::<CiJobRow>(store.read_all(spec).expect("rows")).into_iter().collect();
    let held_after = live() - base;
    let (_, refetch_after) = peak_during(|| paged_refetch(&store, &mut after));
    assert_eq!(after.len(), rows);
    let steps = after.values().map(|job| domain::ci_run::ci_steps_of(job.steps.as_ref()).len()).sum::<usize>();
    assert_eq!(steps, (0..rows).map(|n| 10 + n % 21).sum::<usize>(), "every step reads back");
    Numbers { rows, held_before, held_after, refetch_before, refetch_after }
}

fn mb(bytes: isize) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

#[test]
fn ci_jobs_hold_their_jsonb_as_text_and_refetch_a_page_at_a_time() {
    let n = measure(16_000);
    assert!(n.held_after * 4 < n.held_before, "held {} vs {}", n.held_after, n.held_before);
    // The paged refetch holds a page (raw + decoded) and the seen keys, never a second table.
    assert!(n.refetch_after * 3 < n.held_after, "refetch peak {} vs table {}", n.refetch_after, n.held_after);
    assert!(n.refetch_before >= n.held_before, "the wholesale refetch held a second table");
}

#[test]
#[ignore = "a bench: prints the numbers"]
fn ci_jobs_memory_bench() {
    let rows = std::env::var("CI_JOBS_ROWS").ok().and_then(|n| n.parse().ok()).unwrap_or(41_890);
    let n = measure(rows);
    println!(
        "[ci_jobs] {} rows · held: before {} ({} B/row) → after {} ({} B/row) · refetch peak above the held table: before {} → after {}",
        n.rows,
        mb(n.held_before),
        n.held_before / n.rows as isize,
        mb(n.held_after),
        n.held_after / n.rows as isize,
        mb(n.refetch_before),
        mb(n.refetch_after),
    );
}
