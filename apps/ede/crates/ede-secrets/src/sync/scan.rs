//! Finding the conflict copies of the known files, and noticing when they
//! change. The watcher polls: portable (macOS and Linux alike), no inotify
//! dependency, and Syncthing itself waits ~10 s before it writes.

use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::JoinHandle,
    time::Duration,
};

use super::naming::{conflict_of, sort_oldest_first, ConflictCopy};

/// Per known file, its conflict copies oldest first.
pub type Scan = BTreeMap<PathBuf, Vec<ConflictCopy>>;

/// The conflict copies of one known file. A missing folder has none (the
/// file's own state is the adapter's to report).
pub fn conflicts_of(known: &Path) -> io::Result<Vec<ConflictCopy>> {
    let dir = match known.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry?;
        // Regular files only: a directory or a symlink with the right name is
        // not something Syncthing wrote.
        if !entry.file_type()?.is_file() {
            continue;
        }
        if let Some(copy) = conflict_of(known, &known.with_file_name(entry.file_name())) {
            out.push(copy);
        }
    }
    sort_oldest_first(&mut out);
    Ok(out)
}

pub fn scan(known: &[PathBuf]) -> io::Result<Scan> {
    known.iter().map(|k| Ok((k.clone(), conflicts_of(k)?))).collect()
}

/// The paths of a scan, what "the set changed" compares.
fn paths(scan: &Scan) -> BTreeMap<&PathBuf, Vec<&PathBuf>> {
    scan.iter().map(|(k, v)| (k, v.iter().map(|c| &c.path).collect())).collect()
}

/// Reports a scan when the set of conflict copies differs from the last one
/// it reported (the first poll always reports).
pub struct Watcher {
    known: Vec<PathBuf>,
    last: Option<Scan>,
}

impl Watcher {
    pub fn new(known: Vec<PathBuf>) -> Self {
        Self { known, last: None }
    }

    pub fn poll(&mut self) -> io::Result<Option<Scan>> {
        let now = scan(&self.known)?;
        if self.last.as_ref().is_some_and(|last| paths(last) == paths(&now)) {
            return Ok(None);
        }
        self.last = Some(now.clone());
        Ok(Some(now))
    }

    /// Polls every `interval` on its own thread and calls `on_change` with
    /// each new set (a failed look is skipped; the next one retries). Stops
    /// when the handle drops.
    pub fn spawn(mut self, interval: Duration, mut on_change: impl FnMut(Scan) + Send + 'static) -> WatchHandle {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("ede-secrets-watch".into())
            .spawn(move || {
                while !flag.load(Ordering::Relaxed) {
                    if let Ok(Some(scan)) = self.poll() {
                        on_change(scan);
                    }
                    std::thread::park_timeout(interval);
                }
            })
            .expect("spawn the conflict watcher");
        WatchHandle { stop, thread: Some(thread) }
    }
}

pub struct WatchHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}
