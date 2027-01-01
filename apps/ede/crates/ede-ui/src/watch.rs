//! Hot reload: inotify on the ui directory (notify), debounced, then
//! [`Runtime::reload`](crate::Runtime::reload). Where the system has no
//! watcher left (inotify allows 128 instances per person by default, shared
//! by every program), the directory is listed every [`POLL`] instead: the
//! desktop never stays without its shell over a watcher.

use std::{
    collections::HashMap,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex, Once},
    thread,
    time::{Duration, SystemTime},
};

use notify::{RecursiveMode, Watcher as _};

use crate::{Change, Runtime};

/// Edits that land this close together reload once (an editor's write +
/// rename, `git revert` touching several files).
pub const DEBOUNCE: Duration = Duration::from_millis(120);
/// A burst of edits never holds a reload off for longer than this.
pub const DEBOUNCE_MAX: Duration = Duration::from_millis(500);
/// A reload that failed (its commit could not run: another git held the
/// repository) is tried again this often, this many times (#EDE-153): no new
/// file event comes for what it read.
pub const RETRY: Duration = Duration::from_millis(250);
pub const RETRIES: u32 = 40;

/// How often a directory is listed when the system can't watch it.
pub const POLL: Duration = Duration::from_secs(2);

/// Watches while it lives; dropping it closes the channel and the
/// reload thread ends.
pub struct Watcher {
    _inner: Inner,
}

enum Inner {
    System(#[allow(dead_code)] notify::RecommendedWatcher),
    /// Dropped, it ends the polling thread.
    Polling(#[allow(dead_code)] mpsc::Sender<()>),
}

/// Does an event on `path` concern a document or the theme? (`.git/`,
/// the atomic-write temporaries and editor swap files do not.)
fn relevant(dir: &Path, path: &Path) -> bool {
    path.parent() == Some(dir)
        && path.file_name().and_then(|f| f.to_str()).is_some_and(|f| (f.ends_with(crate::express::SUFFIX) || f == crate::THEME_FILE) && !f.starts_with('.'))
}

/// Reload `runtime` whenever a file in its directory changes and hand the
/// changes (never empty) to `on_change`. A reload that fails is tried again
/// ([`RETRY`], #EDE-153); one that keeps failing (the directory went away,
/// git broke) reports nothing and the last good state stays.
pub fn watch(runtime: Arc<Mutex<Runtime>>, mut on_change: impl FnMut(Vec<Change>) + Send + 'static) -> io::Result<Watcher> {
    let dir = runtime.lock().unwrap_or_else(|p| p.into_inner()).dir().to_path_buf();
    watch_dir(&dir, relevant, move || {
        let mut changes = runtime.lock().unwrap_or_else(|p| p.into_inner()).reload();
        let mut tries = 0;
        while changes.is_err() && tries < RETRIES {
            thread::sleep(RETRY);
            tries += 1;
            changes = runtime.lock().unwrap_or_else(|p| p.into_inner()).reload();
        }
        if let Ok(changes) = changes {
            if !changes.is_empty() {
                on_change(changes);
            }
        }
    })
}

/// `on_change` (on a thread of its own) after the files of `dir` that are
/// `relevant` settled ([`DEBOUNCE`]).
pub fn watch_dir(dir: &Path, relevant: fn(&Path, &Path) -> bool, on_change: impl FnMut() + Send + 'static) -> io::Result<Watcher> {
    watch_with(dir, relevant, on_change, POLL, |handler| notify::recommended_watcher(handler))
}

type Handler = Box<dyn FnMut(notify::Result<notify::Event>) + Send>;

/// [`watch_dir`] with the system's watcher from `system`, polling every
/// `poll` when it can't watch `dir`.
fn watch_with(
    dir: &Path,
    relevant: fn(&Path, &Path) -> bool,
    mut on_change: impl FnMut() + Send + 'static,
    poll: Duration,
    system: impl FnOnce(Handler) -> notify::Result<notify::RecommendedWatcher>,
) -> io::Result<Watcher> {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let (tx, rx) = mpsc::channel::<()>();
    let filter_dir = dir.clone();
    let changed = tx.clone();
    let handler: Handler = Box::new(move |event| {
        if let Ok(event) = event {
            // Reads are not edits: a shell or an agent re-reading the files
            // (inotify reports opens and closes) must not hold reloads off.
            if matches!(event.kind, notify::EventKind::Access(_)) {
                return;
            }
            if event.paths.iter().any(|p| relevant(&filter_dir, p)) {
                let _ = changed.send(());
            }
        }
    });
    let watching = system(handler).and_then(|mut inner| inner.watch(&dir, RecursiveMode::NonRecursive).map(|()| inner));
    let inner = match watching {
        Ok(inner) => Inner::System(inner),
        Err(e) => {
            // A directory that can't be read (it is not there) is the caller's.
            let polling = poll_dir(dir.clone(), relevant, tx, poll)?;
            static SAID: Once = Once::new();
            SAID.call_once(|| eprintln!("ede-ui: the system can't watch {} ({e}); it is read every {} s instead", dir.display(), poll.as_secs()));
            Inner::Polling(polling)
        }
    };
    thread::Builder::new().name("ede-ui-watch".into()).spawn(move || {
        while rx.recv().is_ok() {
            let started = std::time::Instant::now();
            while rx.recv_timeout(DEBOUNCE).is_ok() && started.elapsed() < DEBOUNCE_MAX {}
            on_change();
        }
    })?;
    Ok(Watcher { _inner: inner })
}

/// A file as an edit changes it: written in place, or another one renamed
/// over it.
#[derive(PartialEq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
    #[cfg(unix)]
    inode: u64,
}

fn stamps(dir: &Path, relevant: fn(&Path, &Path) -> bool) -> io::Result<HashMap<OsString, Stamp>> {
    let mut stamps = HashMap::new();
    for entry in std::fs::read_dir(dir)?.flatten().filter(|e| relevant(dir, &e.path())) {
        // Gone since it was listed: the next listing has it so.
        let Ok(meta) = entry.metadata() else { continue };
        let stamp = Stamp {
            modified: meta.modified().ok(),
            len: meta.len(),
            #[cfg(unix)]
            inode: std::os::unix::fs::MetadataExt::ino(&meta),
        };
        stamps.insert(entry.file_name(), stamp);
    }
    Ok(stamps)
}

/// Sends to `changed` when a listing of `dir` differs from the one before
/// it, until the returned sender is dropped.
fn poll_dir(dir: PathBuf, relevant: fn(&Path, &Path) -> bool, changed: mpsc::Sender<()>, every: Duration) -> io::Result<mpsc::Sender<()>> {
    let mut last = stamps(&dir, relevant)?;
    let (alive, ended) = mpsc::channel::<()>();
    thread::Builder::new().name("ede-ui-poll".into()).spawn(move || {
        while let Err(mpsc::RecvTimeoutError::Timeout) = ended.recv_timeout(every) {
            let Ok(now) = stamps(&dir, relevant) else { continue };
            if now != last {
                last = now;
                if changed.send(()).is_err() {
                    return;
                }
            }
        }
    })?;
    Ok(alive)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMFILE: i32 = 24;

    fn none_left(_: Handler) -> notify::Result<notify::RecommendedWatcher> {
        Err(notify::Error::io(io::Error::from_raw_os_error(EMFILE)))
    }

    /// No inotify instance left: edits, new files, renames over a file and
    /// removals are still seen, other files are not, and dropping it ends it.
    #[test]
    fn a_directory_the_system_cant_watch_is_polled() {
        let tmp = tempfile::tempdir().unwrap();
        let panel = tmp.path().join("panel.express");
        std::fs::write(&panel, "a").unwrap();
        let (tx, rx) = mpsc::channel();
        let on_change = move || {
            let _ = tx.send(());
        };
        let watcher = watch_with(tmp.path(), relevant, on_change, Duration::from_millis(20), none_left).unwrap();
        let seen = |what: &str| {
            rx.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| panic!("{what} is seen"));
            while rx.recv_timeout(Duration::from_millis(400)).is_ok() {}
        };
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err(), "what was there is no change");
        std::fs::write(&panel, "b").unwrap();
        seen("an edit of the same length");
        std::fs::write(tmp.path().join("dock.express"), "a").unwrap();
        seen("a new file");
        std::fs::write(tmp.path().join(".panel.tmp"), "c").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err(), "a temporary is no document");
        std::fs::rename(tmp.path().join(".panel.tmp"), &panel).unwrap();
        seen("a file renamed over it");
        std::fs::remove_file(&panel).unwrap();
        seen("a removal");
        drop(watcher);
        assert!(matches!(rx.recv_timeout(Duration::from_secs(10)), Err(mpsc::RecvTimeoutError::Disconnected)), "both threads ended");
    }

    #[test]
    fn a_directory_that_is_not_there_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(watch_with(&tmp.path().join("gone"), relevant, || {}, POLL, none_left).is_err());
        assert!(watch_dir(&tmp.path().join("gone"), relevant, || {}).is_err());
    }
}
