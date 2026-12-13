//! #ERR-54 (desktop): what a whole-account sync holds in memory at its peak,
//! against a REAL instance, counted by this binary's own global allocator
//! (plus the process's VmHWM on Linux).
//!
//! Run it twice against one store to measure the handle-rotation case: once
//! on a fresh store (the initial snapshot), then rotate every Electric
//! handle (restart Electric on a wiped storage dir), then again on the same
//! store with `SHAPE_MEM_EXPECT_REFETCH=1` (every shape 409s and
//! re-snapshots).
//!
//! ```sh
//! SHAPE_MEM_URL=http://localhost:5193 SHAPE_MEM_TOKEN=<session token> \
//! SHAPE_MEM_DB=/path/sync-v2.sqlite \
//!   cargo test -p sync --no-default-features --release --test shape_memory -- --ignored --nocapture
//! ```

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sync::client::{HttpTransport, ShapeDelta, ShapeTransport, TransportError, TransportResponse};
use sync::manager::{AccountSyncConfig, SyncManager};
use sync::shapes::SHAPES;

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

/// Counts requests and the bytes of the bodies they returned.
struct CountingTransport {
    inner: HttpTransport,
    requests: AtomicUsize,
    snapshot_requests: AtomicUsize,
}

impl ShapeTransport for CountingTransport {
    fn fetch(&self, url: &str, bearer: &str, timeout: Duration) -> Result<TransportResponse, TransportError> {
        self.requests.fetch_add(1, Ordering::Relaxed);
        if url.contains("offset=-1") {
            self.snapshot_requests.fetch_add(1, Ordering::Relaxed);
        }
        self.inner.fetch(url, bearer, timeout)
    }
}

fn vm_hwm_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find(|l| l.starts_with("VmHWM:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

#[test]
#[ignore = "needs a real instance: SHAPE_MEM_URL, SHAPE_MEM_TOKEN, SHAPE_MEM_DB"]
fn whole_account_sync_peak_memory() {
    let url = std::env::var("SHAPE_MEM_URL").expect("SHAPE_MEM_URL");
    let token = std::env::var("SHAPE_MEM_TOKEN").expect("SHAPE_MEM_TOKEN");
    let db = PathBuf::from(std::env::var("SHAPE_MEM_DB").expect("SHAPE_MEM_DB"));
    let expect_refetch = std::env::var_os("SHAPE_MEM_EXPECT_REFETCH").is_some();
    let timeout = Duration::from_secs(
        std::env::var("SHAPE_MEM_TIMEOUT_S").ok().and_then(|v| v.parse().ok()).unwrap_or(300),
    );

    let transport = Arc::new(CountingTransport {
        inner: HttpTransport::new(),
        requests: AtomicUsize::new(0),
        snapshot_requests: AtomicUsize::new(0),
    });
    let base = LIVE.load(Ordering::Relaxed);
    PEAK.store(base, Ordering::Relaxed);
    let started = Instant::now();
    let manager = SyncManager::with_transport(transport.clone());
    let deltas = manager.deltas();
    let token = Arc::new(token);
    assert!(manager
        .start_account(AccountSyncConfig {
            account_id: "mem".into(),
            base_url: url,
            db_path: db,
            token: Arc::new(move || Some(token.as_str().to_string())),
            shapes: None,
        })
        .unwrap());

    let wanted: HashSet<&str> = SHAPES.iter().filter(|s| !s.may_be_absent()).map(|s| s.name).collect();
    let mut replaced: HashSet<&str> = HashSet::new();
    let mut synced: HashSet<&str> = HashSet::new();
    let mut failures = 0usize;
    while synced.len() < wanted.len() && started.elapsed() < timeout {
        match deltas.recv_timeout(Duration::from_millis(200)) {
            Ok(ShapeDelta::Applied { shape, full_replace, up_to_date, .. }) => {
                if full_replace {
                    replaced.insert(shape);
                }
                if up_to_date && (!expect_refetch || replaced.contains(shape)) && wanted.contains(shape) {
                    synced.insert(shape);
                }
            }
            Ok(ShapeDelta::PollFailed { shape, error, .. }) => {
                failures += 1;
                eprintln!("poll failed {shape}: {error}");
            }
            _ => {}
        }
    }
    let elapsed = started.elapsed();
    let peak = PEAK.load(Ordering::Relaxed) - base;
    manager.stop_all();
    let missing: Vec<&&str> = wanted.difference(&synced).collect();
    println!(
        "shape_memory: synced {}/{} shapes in {:.2}s, peak heap {:.1} MB, VmHWM {} MB, requests {} ({} snapshot), refetched {}, poll failures {}, missing {:?}",
        synced.len(),
        wanted.len(),
        elapsed.as_secs_f64(),
        peak as f64 / 1_048_576.0,
        vm_hwm_kb().map(|k| (k / 1024).to_string()).unwrap_or_else(|| "?".into()),
        transport.requests.load(Ordering::Relaxed),
        transport.snapshot_requests.load(Ordering::Relaxed),
        replaced.len(),
        failures,
        missing,
    );
    assert!(missing.is_empty(), "not every shape synced within {timeout:?}");
}
