//! #EXP-3019: the daemon's shape store (`sync-cli.sqlite`) and its pipeline.
//! Opened at the start; one that can't be opened (locked, a full or read-only
//! disk) is tried again until it opens, on a thread of its own, and
//! [`DaemonSync::closed`] says so meanwhile: the device's readiness report
//! names it and offers no agent. A DAMAGED file never opens again: it is only a
//! cache of the server's rows, so it is put aside and a new one starts.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// The first wait before another try; doubles up to [`RETRY_MAX`].
const RETRY: Duration = Duration::from_secs(5);
const RETRY_MAX: Duration = Duration::from_secs(60);

pub(crate) struct DaemonSync {
    pub(crate) manager: Arc<sync::SyncManager>,
    open: Arc<AtomicBool>,
    stopping: Arc<AtomicBool>,
}

impl DaemonSync {
    /// Opens the store and starts its pipeline. `config` is asked for every
    /// try; `changed` runs once a store that was closed is open.
    pub(crate) fn start(
        manager: Arc<sync::SyncManager>,
        config: impl Fn() -> sync::AccountSyncConfig + Send + 'static,
        changed: impl FnOnce() + Send + 'static,
    ) -> Self {
        Self::start_every(manager, config, changed, RETRY)
    }

    fn start_every(
        manager: Arc<sync::SyncManager>,
        config: impl Fn() -> sync::AccountSyncConfig + Send + 'static,
        changed: impl FnOnce() + Send + 'static,
        first_wait: Duration,
    ) -> Self {
        let this = Self { manager: Arc::clone(&manager), open: Arc::default(), stopping: Arc::default() };
        if open(&manager, config()) {
            this.open.store(true, Ordering::SeqCst);
            return this;
        }
        let (opened, stopping) = (Arc::clone(&this.open), Arc::clone(&this.stopping));
        let spawned = std::thread::Builder::new().name("exp-store-open".to_string()).spawn(move || {
            let mut wait = first_wait;
            loop {
                std::thread::sleep(wait);
                if stopping.load(Ordering::SeqCst) {
                    return;
                }
                if open(&manager, config()) {
                    log::info!("daemon sync: the store opened: this computer takes sessions again");
                    opened.store(true, Ordering::SeqCst);
                    // A stop that came while it opened saw no pipeline.
                    if stopping.load(Ordering::SeqCst) {
                        manager.stop_all();
                    }
                    changed();
                    return;
                }
                wait = (wait * 2).min(RETRY_MAX.max(first_wait));
            }
        });
        if let Err(err) = spawned {
            log::error!("daemon sync: no thread to try the store again: {err}");
        }
        this
    }

    /// The store can't be opened right now: no session can start here.
    pub(crate) fn closed(&self) -> bool {
        !self.open.load(Ordering::SeqCst)
    }

    /// Raised once the store is open.
    pub(crate) fn open_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.open)
    }

    pub(crate) fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.manager.stop_all();
    }
}

fn open(manager: &sync::SyncManager, config: sync::AccountSyncConfig) -> bool {
    let path = config.db_path.clone();
    match manager.start_account(config) {
        Ok(_) => true,
        Err(err) => {
            log::warn!("daemon sync: the store can't be opened ({err}): no session starts here until it does");
            if err.is_damaged() {
                put_aside(&path);
            }
            false
        }
    }
}

/// Renames a damaged store and its journals to `<name>.damaged`, over an
/// earlier one.
fn put_aside(path: &Path) {
    for suffix in ["-wal", "-shm", ""] {
        let named = |end: &str| -> PathBuf {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            name.push(end);
            name.into()
        };
        let (from, to) = (named(""), named(".damaged"));
        match std::fs::rename(&from, &to) {
            Ok(()) => log::warn!("daemon sync: {} is damaged, kept as {}", from.display(), to.display()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => log::warn!("daemon sync: {} is damaged and can't be put aside: {err}", from.display()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("exp-store-open-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A store at `db` whose pipeline syncs nothing.
    fn start(db: &Path, told: &Arc<AtomicBool>) -> DaemonSync {
        let (db, told) = (db.to_path_buf(), Arc::clone(told));
        let config = move || sync::AccountSyncConfig {
            account_id: "a".to_string(),
            base_url: "http://127.0.0.1:9".to_string(),
            db_path: db.clone(),
            token: Arc::new(|| None),
            shapes: Some(&[]),
        };
        let manager = Arc::new(sync::SyncManager::new());
        DaemonSync::start_every(manager, config, move || told.store(true, Ordering::SeqCst), Duration::from_millis(20))
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_store_that_cannot_be_opened_is_tried_again_until_it_opens() {
        let dir = Dir::new("retry");
        let db = dir.0.join("accounts/a/sync-cli.sqlite");
        // Something else sits where the store belongs.
        std::fs::create_dir_all(&db).unwrap();
        let told = Arc::new(AtomicBool::new(false));
        let sync = start(&db, &told);
        assert!(sync.closed());
        assert!(sync.manager.store("a").is_none());
        std::thread::sleep(Duration::from_millis(100));
        assert!(sync.closed() && !told.load(Ordering::SeqCst), "still closed after more tries");
        std::fs::remove_dir(&db).unwrap();
        until("the store opens", || !sync.closed() && told.load(Ordering::SeqCst));
        assert!(sync.manager.store("a").is_some());
        sync.stop();
    }

    #[test]
    fn a_damaged_store_is_put_aside_and_a_new_one_starts() {
        let dir = Dir::new("damaged");
        let db = dir.0.join("sync-cli.sqlite");
        std::fs::write(&db, [7u8; 8192]).unwrap();
        let sync = start(&db, &Arc::default());
        until("a new store opens", || !sync.closed());
        assert_eq!(std::fs::read(dir.0.join("sync-cli.sqlite.damaged")).unwrap(), [7u8; 8192]);
        sync.stop();
    }

    #[test]
    fn a_store_that_opens_is_open_at_once() {
        let dir = Dir::new("open");
        let told = Arc::new(AtomicBool::new(false));
        let sync = start(&dir.0.join("sync-cli.sqlite"), &told);
        assert!(!sync.closed() && !told.load(Ordering::SeqCst));
        sync.stop();
        // Nobody holds it any more.
        assert!(sync.manager.store("a").is_none());
        std::fs::remove_file(dir.0.join("sync-cli.sqlite")).unwrap();
    }
}
