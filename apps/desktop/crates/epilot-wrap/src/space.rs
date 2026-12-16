//! Where the wrapped app runs: behind [`SpaceHost`]. eDE's host launches
//! it into the instance's agent space and hands back that space's
//! accessibility tree; the tests use [`RecordedSpace`] (a recorded tree
//! that a test can change between calls) and [`StaticSpace`] (any backend,
//! already running).
//!
//! The package pins language, theme and window size; it never sets an
//! environment variable. [`launch_env`] is the one translation of the pins
//! ([`ACCESSIBILITY_SWITCHES`] are the host's: eDE's compositor sets them). Protected apps stay the
//! compositor's and epilot-tree's to refuse: nothing here weakens that.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use eengine_provider::body::UiApp;
use epilot_tree::recorded::RecordedBackend;
use epilot_tree::{ActOutcome, Action, AppInfo, EventStream, Located, NodeRef, Scope, Snapshot, Table, TreeBackend, TreeError};

/// A launched app: the tree of its space (only that app runs there) and
/// its process when the host knows it.
pub struct Launched {
    pub backend: Arc<dyn TreeBackend>,
    /// The app's process: the app is recognised by it on the bus. A real
    /// host must know it: without it (and without `by_window_name`) every
    /// call fails `unavailable`. An app that re-execs (an Electron
    /// launcher) may never show this pid: not tested.
    pub pid: Option<u32>,
    /// Recognise the app by its main window's name instead: a test's
    /// recorded space only, opted into explicitly.
    pub by_window_name: bool,
    /// Ends the app (and what the host started for it).
    pub stop: Box<dyn FnOnce() + Send>,
}

/// Launches the app of a package's `app` block into a space of its own.
pub trait SpaceHost: Send + Sync {
    /// Starts `app.argv` with `env` (from [`launch_env`]) in a space of
    /// `app.width` x `app.height`.
    fn launch(&self, app: &UiApp, env: &BTreeMap<String, String>) -> Result<Launched, String>;
}

/// The accessibility switches a wrapped app needs (app-wrappers.md 3.4:
/// without them Qt and Electron show no tree). eDE's compositor sets them on
/// every launch into a space itself and refuses them from a caller
/// (`ede-compositor` `spaces::launch::ACCESSIBILITY`); a host without that
/// adds these.
pub const ACCESSIBILITY_SWITCHES: [(&str, &str); 2] = [("QT_LINUX_ACCESSIBILITY_ALWAYS_ON", "1"), ("ACCESSIBILITY_ENABLED", "1")];

/// The environment of a wrapped app: its pinned language and theme.
/// Nothing of it comes from the package as text: `language` matched
/// `^[a-z]{2,3}(_[A-Z]{2})?$` at load and `theme` is `light` or `dark`.
/// The accessibility switches are the host's ([`ACCESSIBILITY_SWITCHES`]).
pub fn launch_env(app: &UiApp) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    let lang = if app.language.contains('_') { format!("{}.UTF-8", app.language) } else { "C.UTF-8".to_string() };
    env.insert("LANGUAGE".into(), app.language.clone());
    env.insert("LANG".into(), lang.clone());
    env.insert("LC_ALL".into(), lang);
    let dark = app.theme == "dark";
    env.insert("GTK_THEME".into(), if dark { "Adwaita:dark".into() } else { "Adwaita".into() });
    env.insert("QT_STYLE_OVERRIDE".into(), "Fusion".into());
    env
}

/// A recorded tree as the app's space: launching hands it back; a test
/// replaces it between calls (a rename, a dialog, a new language).
#[derive(Clone)]
pub struct RecordedSpace {
    current: Arc<Mutex<Arc<RecordedBackend>>>,
    pid: Option<u32>,
    by_window_name: bool,
    launches: Arc<Mutex<Vec<(Vec<String>, BTreeMap<String, String>)>>>,
}

impl RecordedSpace {
    pub fn new(snapshot: Snapshot) -> Self {
        Self { current: Arc::new(Mutex::new(Arc::new(RecordedBackend::new(snapshot)))), pid: None, by_window_name: false, launches: Arc::default() }
    }

    /// The app is recognised by this process.
    pub fn with_pid(mut self, pid: u32) -> Self {
        self.pid = Some(pid);
        self
    }

    /// The app is recognised by its main window's name (a recording that
    /// names no process).
    pub fn by_window_name(mut self) -> Self {
        self.by_window_name = true;
        self
    }

    /// The app's tree from now on.
    pub fn replace(&self, snapshot: Snapshot) {
        *self.current.lock().unwrap_or_else(|p| p.into_inner()) = Arc::new(RecordedBackend::new(snapshot));
    }

    /// Every launch: its argv and environment.
    pub fn launches(&self) -> Vec<(Vec<String>, BTreeMap<String, String>)> {
        self.launches.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn now(&self) -> Arc<RecordedBackend> {
        self.current.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

impl TreeBackend for RecordedSpace {
    fn apps(&self) -> Result<Vec<AppInfo>, TreeError> {
        self.now().apps()
    }
    fn snapshot(&self, scope: &Scope, max_depth: u32) -> Result<Snapshot, TreeError> {
        self.now().snapshot(scope, max_depth)
    }
    fn act(&self, node: &NodeRef, action: &Action) -> Result<ActOutcome, TreeError> {
        self.now().act(node, action)
    }
    fn table(&self, node: &NodeRef) -> Result<Table, TreeError> {
        self.now().table(node)
    }
    fn focus(&self) -> Result<Option<NodeRef>, TreeError> {
        self.now().focus()
    }
    fn events(&self, app: &NodeRef) -> Result<EventStream, TreeError> {
        self.now().events(app)
    }
    fn locate(&self, node: &NodeRef) -> Result<Located, TreeError> {
        self.now().locate(node)
    }
}

impl SpaceHost for RecordedSpace {
    fn launch(&self, app: &UiApp, env: &BTreeMap<String, String>) -> Result<Launched, String> {
        self.launches.lock().unwrap_or_else(|p| p.into_inner()).push((app.argv.clone(), env.clone()));
        Ok(Launched { backend: Arc::new(self.clone()), pid: self.pid, by_window_name: self.by_window_name, stop: Box::new(|| {}) })
    }
}

/// An app that already runs: launching hands back its tree (a live test
/// that launched it itself, a hostile backend in a test).
pub struct StaticSpace {
    backend: Arc<dyn TreeBackend>,
    pid: Option<u32>,
    stop: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl StaticSpace {
    pub fn new(backend: Arc<dyn TreeBackend>, pid: Option<u32>) -> Self {
        Self { backend, pid, stop: Mutex::new(None) }
    }

    /// What stopping the instance does (once).
    pub fn on_stop(self, stop: impl FnOnce() + Send + 'static) -> Self {
        *self.stop.lock().unwrap_or_else(|p| p.into_inner()) = Some(Box::new(stop));
        self
    }
}

impl SpaceHost for StaticSpace {
    fn launch(&self, _: &UiApp, _: &BTreeMap<String, String>) -> Result<Launched, String> {
        let stop = self.stop.lock().unwrap_or_else(|p| p.into_inner()).take();
        Ok(Launched { backend: self.backend.clone(), pid: self.pid, by_window_name: false, stop: Box::new(move || stop.into_iter().for_each(|f| f())) })
    }
}
