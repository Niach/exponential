//! App-wrappers.md 17.3 (#494): the runtime's memory limit. Past the
//! package's `memory_max_mb` (what the host's `memory_current` says), the
//! report stops the app the way the idle stop does: through the host's
//! managed stop (gracefully), and the next call launches it again.

mod common;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use eengine_provider::body::UiApp;
use eengine_provider::ports::UiFunction;
use epilot_wrap::{Health, Launched, ManagedApp, RecordedSpace, SpaceHost, Stopped, UiPort};

#[derive(Default)]
struct Held {
    bytes: AtomicU64,
    terminated: AtomicUsize,
}

impl ManagedApp for Held {
    fn terminate(&self, _: Duration) -> Stopped {
        self.terminated.fetch_add(1, Ordering::SeqCst);
        Stopped::Graceful { after: Duration::from_millis(5) }
    }
    fn memory_current(&self) -> Option<u64> {
        Some(self.bytes.load(Ordering::SeqCst))
    }
}

struct Host {
    held: Arc<Held>,
    launches: AtomicUsize,
}

impl SpaceHost for Host {
    fn launch(&self, _: &UiApp, _: &BTreeMap<String, String>) -> Result<Launched, String> {
        self.launches.fetch_add(1, Ordering::SeqCst);
        Ok(Launched { backend: Arc::new(RecordedSpace::new(desktop(vec![window()]))), pid: Some(PID), by_window_name: false, stop: Box::new(|| {}), signal: false, started: None, windows: None, managed: Some(self.held.clone()) })
    }
}

#[test]
fn past_its_memory_limit_the_app_is_stopped_gracefully_and_comes_back() {
    let p = package();
    let max = p.spec.ui.as_ref().unwrap().app.memory_max;
    let host = Arc::new(Host { held: Arc::default(), launches: AtomicUsize::new(0) });
    let port = UiPort::new(&p, host.clone()).unwrap();
    ui(&port, &call(UiFunction::Read, "status"), 2000).unwrap();
    // Under the limit: reported, nothing stopped.
    host.held.bytes.store(max / 2, Ordering::SeqCst);
    let report = port.report();
    assert_eq!((report.memory_current, report.memory_max, report.memory_stop), (Some(max / 2), max, None));
    assert_eq!(host.held.terminated.load(Ordering::SeqCst), 0);
    // Past it: the managed (graceful) stop, said in the report.
    host.held.bytes.store(max + 1, Ordering::SeqCst);
    let report = port.report();
    assert!(matches!(report.memory_stop, Some(Stopped::Graceful { .. })), "{report:?}");
    assert_eq!(host.held.terminated.load(Ordering::SeqCst), 1);
    assert_eq!(port.health(), Health::Starting, "a memory stop is no stop of the instance");
    // The next call launches it again.
    host.held.bytes.store(0, Ordering::SeqCst);
    ui(&port, &call(UiFunction::Read, "status"), 2000).unwrap();
    assert_eq!(host.launches.load(Ordering::SeqCst), 2);
}
