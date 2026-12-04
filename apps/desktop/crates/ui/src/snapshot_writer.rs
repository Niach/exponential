//! #EXP-2395: ONE writer per persisted file. A thread per write (the
//! outbox's old `persist`) raced itself on the shared `*.tmp` (one rename
//! moved the other's temp away: "No such file or directory") and could land
//! an OLDER snapshot last. Here every `submit` replaces the pending snapshot
//! and at most one worker thread runs at a time, writing the newest snapshot
//! until none is pending: writes never overlap, and the last snapshot
//! submitted is the last one written (older pending ones are skipped).
//!
//! std only (no gpui), so its tests run without the ui crate's graphics stack.

use std::sync::{Arc, Condvar, Mutex};

type WriteFn<T> = dyn Fn(&T) + Send + Sync;

pub(crate) struct SnapshotWriter<T> {
    shared: Arc<Shared<T>>,
}

struct Shared<T> {
    state: Mutex<State<T>>,
    idle: Condvar,
    write: Box<WriteFn<T>>,
}

struct State<T> {
    pending: Option<T>,
    running: bool,
}

impl<T: Send + 'static> SnapshotWriter<T> {
    /// `write` persists one snapshot (and reports its own failure).
    pub(crate) fn new(write: impl Fn(&T) + Send + Sync + 'static) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State { pending: None, running: false }),
                idle: Condvar::new(),
                write: Box::new(write),
            }),
        }
    }

    /// Queue `snapshot` (replacing any not yet written); never blocks on IO.
    pub(crate) fn submit(&self, snapshot: T) {
        let mut state = self.shared.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        state.pending = Some(snapshot);
        if state.running {
            return;
        }
        state.running = true;
        drop(state);
        let shared = Arc::clone(&self.shared);
        std::thread::spawn(move || loop {
            let next = {
                let mut state = shared.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                match state.pending.take() {
                    Some(next) => next,
                    None => {
                        state.running = false;
                        shared.idle.notify_all();
                        return;
                    }
                }
            };
            (shared.write)(&next);
        });
    }

    /// Wait until every submitted snapshot is written (tests, shutdown).
    #[allow(dead_code)]
    pub(crate) fn flush(&self) {
        let mut state = self.shared.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        while state.running || state.pending.is_some() {
            state = self.shared.idle.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The outbox's old file write: one shared `*.tmp`, then rename.
    fn write_via_shared_tmp(path: &Path, body: &str) -> std::io::Result<()> {
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, body)?;
        std::fs::rename(&tmp, path)
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("exp-snapshot-writer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("outbox.json")
    }

    const WRITES: usize = 400;

    /// The race #EXP-2395 saw: a thread per write on the shared temp file
    /// fails some writes ("No such file or directory").
    #[test]
    fn a_thread_per_write_races_on_the_shared_temp() {
        let path = scratch("race");
        let failures = Arc::new(AtomicUsize::new(0));
        let mut tries = 0;
        while failures.load(Ordering::SeqCst) == 0 && tries < 20 {
            tries += 1;
            let threads: Vec<_> = (0..WRITES)
                .map(|n| {
                    let (path, failures) = (path.clone(), Arc::clone(&failures));
                    std::thread::spawn(move || {
                        if write_via_shared_tmp(&path, &format!("{{\"n\":{n}}}")).is_err() {
                            failures.fetch_add(1, Ordering::SeqCst);
                        }
                    })
                })
                .collect();
            for thread in threads {
                thread.join().unwrap();
            }
        }
        assert!(failures.load(Ordering::SeqCst) > 0, "the old pattern should race");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// The fix: the same write behind one writer never fails, never
    /// overlaps, and the newest snapshot is the one on disk.
    #[test]
    fn one_writer_never_races_and_the_last_snapshot_lands() {
        let path = scratch("writer");
        let failures = Arc::new(AtomicUsize::new(0));
        let busy = Arc::new(AtomicUsize::new(0));
        let overlaps = Arc::new(AtomicUsize::new(0));
        let writer = {
            let (path, failures, busy, overlaps) =
                (path.clone(), Arc::clone(&failures), Arc::clone(&busy), Arc::clone(&overlaps));
            SnapshotWriter::new(move |n: &usize| {
                if busy.fetch_add(1, Ordering::SeqCst) != 0 {
                    overlaps.fetch_add(1, Ordering::SeqCst);
                }
                if write_via_shared_tmp(&path, &format!("{{\"n\":{n}}}")).is_err() {
                    failures.fetch_add(1, Ordering::SeqCst);
                }
                busy.fetch_sub(1, Ordering::SeqCst);
            })
        };
        // Submitted from many threads at once, then a final one in order.
        let writer = Arc::new(writer);
        let threads: Vec<_> = (0..WRITES)
            .map(|n| {
                let writer = Arc::clone(&writer);
                std::thread::spawn(move || writer.submit(n))
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        for n in WRITES..WRITES + 50 {
            writer.submit(n);
        }
        writer.flush();
        assert_eq!(failures.load(Ordering::SeqCst), 0);
        assert_eq!(overlaps.load(Ordering::SeqCst), 0);
        let last = WRITES + 49;
        assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("{{\"n\":{last}}}"));
        assert!(!path.with_extension("json.tmp").exists());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_later_submit_after_idle_writes_again() {
        let written = Arc::new(Mutex::new(Vec::new()));
        let writer = {
            let written = Arc::clone(&written);
            SnapshotWriter::new(move |n: &u32| written.lock().unwrap().push(*n))
        };
        writer.submit(1);
        writer.flush();
        writer.submit(2);
        writer.flush();
        assert_eq!(*written.lock().unwrap(), vec![1, 2]);
    }
}
