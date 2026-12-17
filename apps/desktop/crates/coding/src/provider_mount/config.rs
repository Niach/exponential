//! THE DEVELOPER SWITCH: `developerProviders` in `{data_dir}/settings.json`,
//! a list of provider packages. Absent or empty (the default) = the mount is
//! attached to no session and nothing changes. There is no consent screen
//! yet (#VAPP-354): naming a package here IS granting its reads. It grants
//! no more than that: a `files` slot reads only a directory named here for
//! it (never `/`, the home directory or anything holding the app's data),
//! and `net`, `secret`, `open` and `ui` stay unbound. The file is writable
//! by any shell of the person's, an agent's too: before a broker, `net` or
//! `secret` is wired, packages must come through consent, not this switch
//! (README "Honest limits").
//!
//! ```json
//! { "developerProviders": ["/abs/package", { "path": "/abs/other", "files": { "slot": "/abs/dir" } }] }
//! ```
//!
//! Read at every launch straight from the file, not through
//! [`crate::settings::Settings`]: a running app saving its own settings
//! keeps keys it does not know, and would write an old list over a new one.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eengine_provider::host::Ports;
use eengine_provider::ports::DirFiles;
use eengine_provider::{load_dir, Grants, Instance, LoadOptions, Runner};
use serde_json::Value;

/// The `settings.json` key.
pub const SETTINGS_KEY: &str = "developerProviders";

/// One listed package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeveloperProvider {
    pub path: PathBuf,
    /// Its `files` slots, bound to directories.
    pub files: BTreeMap<String, PathBuf>,
}

/// The list; garbage is no entry, never a guess.
pub fn parse(value: Option<&Value>) -> Vec<DeveloperProvider> {
    let absolute = |v: &Value| v.as_str().map(PathBuf::from).filter(|p| p.is_absolute());
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| match entry {
            Value::String(_) => Some(DeveloperProvider { path: absolute(entry)?, files: BTreeMap::new() }),
            Value::Object(o) => {
                let files = o.get("files").and_then(Value::as_object).into_iter().flatten().filter_map(|(slot, dir)| Some((slot.clone(), absolute(dir)?))).collect();
                Some(DeveloperProvider { path: absolute(o.get("path")?)?, files })
            }
            _ => None,
        })
        .collect()
}

pub fn load(data_dir: &Path) -> Vec<DeveloperProvider> {
    let root = std::fs::read_to_string(data_dir.join("settings.json")).ok().and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
    parse(root.as_ref().and_then(|r| r.get(SETTINGS_KEY)))
}

/// The worker beside this executable. Not shipped yet: a developer builds
/// it (`cargo build -p eengine-provider`). Without it no provider runs;
/// never in this process instead.
fn worker() -> Option<PathBuf> {
    let file = std::env::current_exe().ok()?.with_file_name(format!("eengine-provider-worker{}", std::env::consts::EXE_SUFFIX));
    file.is_file().then_some(file)
}

/// One instance per package and bindings for the whole process: its calls
/// run one at a time whichever session makes them.
static INSTANCES: Mutex<Option<HashMap<String, Arc<Instance>>>> = Mutex::new(None);

/// The listed packages as instances; one that does not load is skipped with
/// a warning. `net`, `secret`, `open` and `ui` ports are not bound: a call
/// that needs one fails typed.
pub fn instances(listed: &[DeveloperProvider], data_dir: &Path) -> Vec<Arc<Instance>> {
    if listed.is_empty() {
        return Vec::new();
    }
    let Some(worker) = worker() else {
        log::warn!("[providers] {SETTINGS_KEY} is set but eengine-provider-worker is not beside this executable; no provider is mounted");
        return Vec::new();
    };
    build(listed, data_dir, &|| Runner::process(&worker))
}

/// The directory a `files` slot may be bound to: the CANONICAL path that
/// was checked (a symlink swapped in later is not followed), or why not.
fn bindable(dir: &Path, data_dir: &Path) -> Result<PathBuf, &'static str> {
    let Ok(real) = dir.canonicalize() else { return Err("it does not exist") };
    if !real.is_dir() {
        return Err("it is no directory");
    }
    if real.parent().is_none() {
        return Err("it is the root of the file system");
    }
    if std::env::var_os("HOME").and_then(|h| PathBuf::from(h).canonicalize().ok()).is_some_and(|home| home == real) {
        return Err("it is the home directory");
    }
    let data = data_dir.canonicalize().unwrap_or_else(|_| data_dir.to_path_buf());
    if data.starts_with(&real) || real.starts_with(&data) {
        return Err("it holds the app's own data");
    }
    Ok(real)
}

/// The `files` slots of a package, each bound to the directory listed for
/// it; a slot the package does not declare, or a directory that may not be
/// bound, is left unbound with a warning.
pub(super) fn bindings(entry: &DeveloperProvider, provider: &eengine_provider::Provider, data_dir: &Path) -> BTreeMap<String, PathBuf> {
    let declared: Vec<&str> = provider.spec.ports.values().filter_map(|p| match &p.scope {
        eengine_provider::PortScope::Files { slot } => Some(slot.as_str()),
        _ => None,
    }).collect();
    entry
        .files
        .iter()
        .filter_map(|(slot, dir)| {
            let bound = if declared.contains(&slot.as_str()) { bindable(dir, data_dir) } else { Err("the package has no such slot") };
            match bound {
                Ok(real) => Some((slot.clone(), real)),
                Err(why) => {
                    log::warn!("[providers] {}: the slot {slot} stays unbound: {why}", provider.id);
                    None
                }
            }
        })
        .collect()
}

/// The ports a listed package gets: its bound `files` slots, nothing else.
pub(super) fn ports(files: &BTreeMap<String, PathBuf>) -> Ports {
    let files = files.iter().fold(DirFiles::new(), |files, (slot, dir)| files.bind(slot, dir));
    Ports { files: Arc::new(files), ..Ports::default() }
}

pub(super) fn build(listed: &[DeveloperProvider], data_dir: &Path, runner: &dyn Fn() -> Runner) -> Vec<Arc<Instance>> {
    let mut cache = INSTANCES.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    listed
        .iter()
        .filter_map(|entry| {
            let provider = load_dir(&entry.path, LoadOptions { allow_unsigned: true }).map_err(|r| log::warn!("[providers] {} does not load: {r}", entry.path.display())).ok()?;
            let files = bindings(entry, &provider, data_dir);
            let key = format!("{} {:?}", provider.hash, files);
            if let Some(instance) = cache.get(&key) {
                return Some(instance.clone());
            }
            let instance = Instance::new(provider.clone(), Grants::all(&provider), ports(&files), runner()).map_err(|r| log::warn!("[providers] {}: {r}", provider.id)).ok()?;
            Some(cache.entry(key).or_insert(Arc::new(instance)).clone())
        })
        .collect()
}
