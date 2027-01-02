//! Apps on the Engine (#VAPP-273): the shell hosts `eengine` for every
//! package in `$XDG_CONFIG_HOME/arcos/apps/*.app.json` (next
//! to the `ui/` documents; `EDE_APPS_DIR` overrides). One `SqliteRecordStore`
//! and one `FsBlobStore` per computer ([`computer_dir`]) serve them all, keyed by
//! app id, signed in or not; the identity is `local` (this device, no account); the host kind
//! is `ede`. Every app runs the desktop runner's core (`eengine_runner`:
//! the same `app`, `consent`, `permissions` and `toast` surfaces as an
//! exported app) in ONE genUI host per app; its window is a plain toplevel
//! of the shell process (the compositor and the taskbar see it by its app
//! id), and a `screens[].widget` the person placed paints on a surface of its
//! own (`widgets.rs`), live while the window is closed. Every app is a format 7
//! envelope; an older package is only listed, for its toast.

// #EDE-239: the Local desktop agent's MCP tools (#EDE-58); its runner went
// with the chat overlay, the tools stay for its return.
#[allow(dead_code)]
pub mod exposes;
#[allow(dead_code)]
pub mod shell_edit;
pub mod synced;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use eengine::{FormFactor, FsBlobStore, NetworkPolicy, RunnerConfig, SqliteRecordStore};
use eengine_runner::paint::{self, Ctx, Inbound, RunnerView};
use eengine_runner::runner::{is_envelope, local_zone, Providers, Runner};
use eengine_runner::vault::RunnerVault;
use eui_core::host::{ParsedSource, ResolvedScreen};
use eui_core::theme::ResolvedTheme;
use eui_gpui::host::HostPlugin;
use eui_gpui::runtime::{sync_function, Emit, ExponentialHost, ZoneFn};
use gpui::{prelude::*, px, size, AnyWindowHandle, App, Bounds, Subscription, Task, TitlebarOptions, WindowBounds, WindowId, WindowKind, WindowOptions};
use serde_json::{json, Value};
use uicore_data::apps;
use uicore_model::layout::shell_layout;

/// One package file of the apps directory.
#[derive(Debug, Clone)]
pub struct EngineApp {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub path: PathBuf,
    /// The format 7 envelope as read.
    pub file: Value,
    /// #VAPP-273: on a connected team, the server's app id (the key of its
    /// records in the synced store); `None` on a Local desktop.
    pub store_key: Option<String>,
    /// #EXP-2782: on the login, the name of the app's team.
    pub team: Option<String>,
    /// The store installed this very file ([`app_host::store::is_from_store`]).
    pub from_store: bool,
}

/// The factory Notes was `at.exponential.notes` before format 7, whose ids
/// take no dots: its records, folder, keystore entry and pins stay under that id.
const KEPT_ID: (&str, &str) = ("at-exponential-notes", "at.exponential.notes");

impl EngineApp {
    /// The app of a format 7 envelope; `None` = another format or no id.
    fn of(file: Value, path: PathBuf) -> Option<EngineApp> {
        let text = |k: &str| file.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let id = Some(text("id")).filter(|id| is_envelope(&file) && !id.is_empty())?;
        let (name, version) = (text("name"), text("packageVersion"));
        Some(EngineApp {
            name: if name.is_empty() { id.clone() } else { name },
            description: text("description"),
            version: if version.is_empty() { "0.0.0".into() } else { version },
            id,
            path,
            file,
            store_key: None,
            team: None,
            from_store: false,
        })
    }

    /// The app of an older format's package: named, never run.
    fn older(file: &Value, path: PathBuf) -> Option<EngineApp> {
        let id = file.get("id").and_then(Value::as_str).filter(|id| !id.is_empty() && file.get("formatVersion").is_some())?;
        let text = |k: &str| file.get(k).and_then(Value::as_str).filter(|t| !t.is_empty());
        Some(EngineApp {
            id: id.into(),
            name: text("name").unwrap_or(id).into(),
            description: text("description").unwrap_or_default().into(),
            version: String::new(),
            path,
            file: Value::Null,
            store_key: None,
            team: None,
            from_store: false,
        })
    }

    /// #EXP-2782: the one running app this is: the server's app id on the
    /// login (two teams may publish the same package), else the package id.
    pub fn key(&self) -> &str {
        self.store_key.as_deref().unwrap_or(&self.id)
    }

    /// Is this the app a window, a pin or a menu entry names (`app`): its
    /// key or its package, Notes also by the id it was pinned under before.
    pub fn is(&self, app: &str) -> bool {
        self.key() == app || self.id == app || (self.id == KEPT_ID.0 && app == KEPT_ID.1)
    }

    /// The app's entry in the platform keystore: a team's app has its own
    /// grants, never another team's (nor a Local desktop's) of the same package.
    pub fn vault_id(&self) -> String {
        match &self.store_key {
            Some(key) => format!("{}:{key}", self.id),
            None => self.id.clone(),
        }
    }

    /// An app without a format 7 package: no client runs it until it is
    /// published again.
    pub fn outdated(&self) -> bool {
        !is_envelope(&self.file)
    }

    /// Does the app read this computer (the `system` port)? Such an app is
    /// its widgets and their details alone: no window, no start menu entry.
    pub fn reads_system(&self) -> bool {
        self.file["body"]["ports"].as_object().is_some_and(|ports| ports.values().any(|p| p["kind"] == "system"))
    }

    /// Does the app get the person's mail? Only the Email the store
    /// installed: no other package, and none that says it is Email but came
    /// some other way.
    pub fn gets_mail(&self) -> bool {
        self.id == crate::mailbox::EMAIL && self.from_store && self.store_key.is_none() && self.file["body"]["ports"].as_object().is_some_and(|ports| ports.values().any(|p| p["kind"] == "mail"))
    }

    /// Does the shell serve everything the app uses: its own records and the
    /// `ui` port? An app that also reads or calls Exponential, a team's MCP
    /// server or another app's records, or that has files (they live on the
    /// server), would open here with empty parts, so it opens in the
    /// Exponential app ([`Self::holder_key`]).
    pub fn served(&self) -> bool {
        let body = &self.file["body"];
        let records = |s: &Value| s.as_str().is_some_and(|s| s.starts_with("records:"));
        let file_field = |f: &Value| f["type"].as_str().is_some_and(|t| matches!(t.trim_end_matches('?'), "File" | "List<File>"));
        !self.outdated()
            && body["sources"].as_array().is_none_or(|sources| sources.iter().all(records))
            && body["ports"].as_object().is_none_or(|ports| ports.values().all(|p| p["kind"] == "ui"))
            && body["records"].as_object().is_none_or(|kinds| !kinds.values().filter_map(|k| k["fields"].as_object()).flat_map(|f| f.values()).any(file_field))
            && !reaches_out(&body["templates"])
            && !reaches_out(&body["queries"])
    }

    /// Does the app run for the shell's life, signed in or not, whatever
    /// desktop is open? One that reads this computer, and every one the shell
    /// serves (#AOS-5).
    pub fn lasts(&self) -> bool {
        self.reads_system() || self.gets_mail() || self.served()
    }

    /// Does the app have records of its own (a saved screen has none)?
    pub fn keeps_records(&self) -> bool {
        self.file["body"]["records"].as_object().is_some_and(|kinds| !kinds.is_empty())
    }

    /// The app's page in the Exponential app, as its window key.
    pub fn holder_key(app: &str) -> String {
        format!("app:{app}")
    }
}

/// Does a screen (any part of its JSON) read another app's records (a
/// `records:` source's `app`, bound as its param, or a query's) or use
/// the app's files (a `FileUpload`, an `app-file:` picture)?
fn reaches_out(v: &Value) -> bool {
    match v {
        Value::String(s) => s.contains("app-file:") || eui_core::host::parse_source(s).is_some_and(|s| s.scheme == "records" && s.params.contains_key("app")),
        Value::Array(items) => items.iter().any(reaches_out),
        Value::Object(o) => {
            o.get("component").is_some_and(|c| c == "FileUpload")
                || (o.get("source").and_then(Value::as_str).is_some_and(|s| s.starts_with("records:")) && o.get("params").is_some_and(|p| p.get("app").is_some()))
                || (o.contains_key("from") && o.contains_key("app"))
                || o.values().any(reaches_out)
        }
        _ => false,
    }
}

/// The Exponential app's component catalogue, the definition every client installs.
fn app_catalog() -> Option<eui_core::ExtensionDef> {
    eui_core::extension::parse_extension(app_painters::APP_EXTENSION_JSON).map_err(|e| tracing::error!("the app catalogue does not parse: {e}")).ok()
}

/// The factory apps the package installs (`$EDE_FACTORY_APPS_DIR`, else
/// `/usr/share/arcos/apps`); a person's file of the same name
/// or app in [`apps_dir`] replaces one.
pub const FACTORY_APPS_DIR: &str = "/usr/share/arcos/apps";

pub fn factory_apps_dir() -> PathBuf {
    std::env::var_os("EDE_FACTORY_APPS_DIR").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(FACTORY_APPS_DIR))
}

/// `$EDE_APPS_DIR`, else the `apps` directory next to the shell's `ui` one.
pub fn apps_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("EDE_APPS_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    let ui = ede_ui::default_dir();
    ui.parent().map(Path::to_path_buf).unwrap_or(ui).join("apps")
}

/// `$EDE_APPS_DATA_DIR`, else `$XDG_DATA_HOME/arcos/apps`: the
/// records store, the files and each app's vault file.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("EDE_APPS_DATA_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local").join("share"));
    data.join("arcos").join("apps")
}

/// The installed apps' records, files and vaults: one set per computer,
/// signed in or not, whatever desktop is open (#AOS-5).
pub fn computer_dir() -> PathBuf {
    data_dir().join("system")
}

/// Beside the oldest store ([`data_dir`] itself) once a Local desktop took a copy of it.
const CLAIMED_MARKER: &str = "claimed-by.json";

/// Where an installed app's records were before [`computer_dir`], the first
/// to ask first: the current Local desktop's folder (`<desktop>/apps`), the
/// one store from before the desktops had their own (`shared`) unless a
/// desktop took it, then the other desktops', the last used first,
/// archived ones too.
pub fn earlier_stores(desktops: &elocal::Desktops, shared: &Path) -> Vec<PathBuf> {
    let used = |dir: &Path| std::fs::metadata(dir.join("records.sqlite")).and_then(|m| m.modified()).ok();
    let (mut current, mut others) = (Vec::new(), Vec::new());
    for desktop in desktops.all() {
        let dir = desktops.desktop_dir(&desktop.id).join("apps");
        let Some(at) = used(&dir) else { continue };
        if desktops.current() == Some(desktop.id.as_str()) {
            current.push(dir);
        } else {
            others.push((at, dir));
        }
    }
    others.sort_by(|a, b| b.0.cmp(&a.0));
    if !shared.join(CLAIMED_MARKER).exists() && used(shared).is_some() {
        current.push(shared.to_path_buf());
    }
    current.extend(others.into_iter().map(|(_, dir)| dir));
    current
}

/// Each of `apps` that never wrote to the computer's store gets its set from
/// the first of the `earlier` stores that has one: no merging, and the
/// originals stay as they are. Before the apps run. A store that can't be
/// read ends the search for that app, so that it never settles for an older
/// set; the next start tries again.
pub fn take_over(apps: &[EngineApp], stores: &Stores, earlier: &[PathBuf]) {
    let missing: Vec<&EngineApp> = apps.iter().filter(|a| a.keeps_records() && matches!(stores.storage.has_app(&a.id), Ok(false))).collect();
    if missing.is_empty() || earlier.is_empty() {
        return;
    }
    let staging = stores.data_dir.join(".earlier");
    let mut opened: Vec<Option<SqliteRecordStore>> = Vec::new();
    for app in missing {
        for (n, dir) in earlier.iter().enumerate() {
            if opened.len() == n {
                opened.push(open_copy(dir, &staging.join(n.to_string())).map_err(|e| tracing::warn!(dir = %dir.display(), "the apps' earlier records: {e}")).ok());
            }
            let Some(store) = &opened[n] else { break };
            match take_from(app, stores, dir, store) {
                Ok(false) => {}
                Ok(true) => {
                    tracing::info!(app = %app.id, from = %dir.display(), "the app's records are the computer's now");
                    break;
                }
                Err(e) => {
                    tracing::warn!(app = %app.id, dir = %dir.display(), "the app's earlier records: {e}");
                    break;
                }
            }
        }
    }
    drop(opened);
    let _ = std::fs::remove_dir_all(&staging);
}

/// A copy of the store in `dir`, opened: an interrupted write is finished in
/// the copy (its journal comes along), never in the original.
fn open_copy(dir: &Path, staging: &Path) -> Result<SqliteRecordStore, String> {
    let _ = std::fs::remove_dir_all(staging);
    std::fs::create_dir_all(staging).map_err(|e| e.to_string())?;
    for name in ["records.sqlite", "records.sqlite-journal", "records.sqlite-wal"] {
        if dir.join(name).exists() {
            std::fs::copy(dir.join(name), staging.join(name)).map_err(|e| e.to_string())?;
        }
    }
    SqliteRecordStore::open(staging.join("records.sqlite")).map_err(|e| e.to_string())
}

/// The app's set out of `dir`, its records last: they are what says that the
/// computer has the set. False = `dir` has none.
fn take_from(app: &EngineApp, stores: &Stores, dir: &Path, store: &SqliteRecordStore) -> Result<bool, String> {
    if !store.has_app(&app.id).map_err(|e| e.to_string())? {
        return Ok(false);
    }
    let files = Path::new("files").join(&app.id);
    if dir.join(&files).is_dir() {
        copy_dir(&dir.join(&files), &stores.data_dir.join(&files)).map_err(|e| e.to_string())?;
    }
    let vault = Path::new(app.key()).join("vault.json");
    if dir.join(&vault).is_file() && !stores.data_dir.join(&vault).exists() {
        std::fs::create_dir_all(stores.data_dir.join(app.key())).map_err(|e| e.to_string())?;
        std::fs::copy(dir.join(&vault), stores.data_dir.join(&vault)).map_err(|e| e.to_string())?;
    }
    stores.storage.take_app(&app.id, store).map_err(|e| e.to_string())?;
    Ok(true)
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        if entry.file_name() == CLAIMED_MARKER {
            continue;
        }
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// The apps of the factory directory, then the person's own, one with the
/// same file name or id in the person's directory replacing the factory one
/// (never an older format's: it would not open; nor, by its id, an older
/// version: arcOS brought a newer one since); by file name.
pub fn scan_installed(factory: &Path, personal: &Path) -> Vec<EngineApp> {
    let mut apps = scan(factory);
    let personal = scan(personal);
    for app in &personal {
        // The store's own, whatever else says it is that app.
        if !app.from_store && personal.iter().any(|a| a.from_store && a.is(&app.id)) {
            continue;
        }
        let app = app.clone();
        if app.outdated() && apps.iter().any(|a| a.path.file_name() == app.path.file_name() || a.is(&app.id)) {
            continue;
        }
        if apps.iter().any(|a| a.path.file_name() != app.path.file_name() && a.is(&app.id) && app_host::store::is_newer(&a.version, &app.version)) {
            continue;
        }
        apps.retain(|a| a.path.file_name() != app.path.file_name() && !a.is(&app.id));
        apps.push(app);
    }
    apps.sort_by(|a, b| a.path.file_name().cmp(&b.path.file_name()));
    apps
}

/// Is it an app package's file (by name)?
pub fn is_package_file(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(".app.json"))
}

/// The key the store signs with: this build's own, none in a build without.
#[cfg(not(test))]
fn store_key() -> Option<&'static str> {
    app_host::store::pinned_pubkey()
}

/// The one `tests/fixtures/email` was signed with, thrown away since.
#[cfg(test)]
fn store_key() -> Option<&'static str> {
    Some("RWToouV1qeOFm6oIMgh2ixTB5NFcwuTxrMjQqKOI506KKG1XsuVLMFC8")
}

/// Every `*.app.json` of `dir` with an id, by file name: a format 7 envelope
/// (whether it VALIDATES is the Engine's call at boot: a refused one is
/// logged and skipped, the others run), an older format as [`EngineApp::outdated`].
pub fn scan(dir: &Path) -> Vec<EngineApp> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| is_package_file(p)).collect();
    files.sort();
    let mut out = Vec::new();
    for path in files {
        // Read once: what is checked is what runs.
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let file: Value = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(path = %path.display(), "not an app package: {e}");
                continue;
            }
        };
        let Some(mut app) = EngineApp::of(file.clone(), path.clone()).or_else(|| EngineApp::older(&file, path.clone())) else {
            tracing::warn!(path = %path.display(), "not an app package");
            continue;
        };
        app.from_store = app_host::store::is_from_store(&path, &bytes, store_key());
        if app.id == KEPT_ID.0 {
            app.id = KEPT_ID.1.into();
        }
        out.push(app);
    }
    out
}

/// The launcher's entry for an app: the start menu lists it with the
/// installed applications; `ede_launch {app: <id>}` opens its window.
pub fn launcher_entry(app: &EngineApp) -> apps::App {
    apps::App {
        id: app.id.clone(),
        name: app.name.clone(),
        comment: app.description.clone(),
        exec: String::new(),
        exec_url: None,
        icon: None,
        concept: app.file["body"]["screens"][0]["icon"].as_str().filter(|i| crate::assets::icon_path(i).is_some()).map(String::from),
        keywords: format!("{} {}", app.name, app.id).to_lowercase(),
        categories: vec!["Utility".into()],
        wm_class: None,
        steam_app: None,
    }
}

/// The installed apps with records of their own, by package id.
pub fn kept_here(apps: &[EngineApp]) -> Vec<String> {
    apps.iter().filter(|a| a.lasts() && a.keeps_records()).map(|a| a.id.clone()).collect()
}

/// #EXP-2782: the start menu's entries of the login's published team apps
/// (`synced::login_apps`): one per team app under its key (the server's app
/// id: [`open_app`] opens that team's window), named like its window: the
/// team's name after the app's when another team publishes the same package
/// or the computer has it too, with records of its own (`here`, package ids).
pub fn team_entries(apps: &[synced::TeamApp], here: &[String]) -> Vec<apps::App> {
    apps.iter()
        .map(|t| {
            let shared = apps.iter().filter(|o| o.app.id == t.app.id).count() > 1 || here.iter().any(|id| t.app.is(id));
            let name = match &t.app.team {
                Some(team) if shared => format!("{} · {team}", t.app.name),
                _ => t.app.name.clone(),
            };
            let keywords = format!("{} {} {}", name, t.app.id, t.app.team.as_deref().unwrap_or("")).to_lowercase();
            apps::App { id: t.app.key().to_string(), name, keywords, ..launcher_entry(&t.app) }
        })
        .collect()
}

/// Icons by concept from the shell's embedded set; an `app-file:` src from
/// the app's own files (VAPP-271).
struct Plugin {
    files: Arc<dyn eui_gpui::host::AppFiles>,
}

impl HostPlugin for Plugin {
    fn icon(&self, name: &str) -> Option<gpui::SharedString> {
        crate::assets::icon_path(name)
    }

    fn app_files(&self) -> Option<Arc<dyn eui_gpui::host::AppFiles>> {
        Some(self.files.clone())
    }
}

/// What the shell does for the apps it runs.
pub trait Desk {
    /// A press in the widget `placement` (`details`: in its details) goes to
    /// a screen; false = the app's window shows it.
    fn navigate(&self, app: &str, placement: &str, details: bool, screen: &str, params: &serde_json::Map<String, Value>, cx: &mut App) -> bool;
    /// The app follows a `system:` source; the subscription's id.
    fn bind(&self, app: &str, source: &ParsedSource, emit: Emit) -> Option<u64>;
    fn unbind(&self, id: u64);
    /// The `system` port's `call` (`eengine_runner::runner::SYSTEM_CALLS`)
    /// from the widget `placement`.
    fn call(&self, app: &str, placement: &str, call: &str, cx: &mut App) -> Result<(), String>;
    /// The person's mail, for [`EngineApp::gets_mail`].
    fn mailbox(&self) -> crate::mailbox::Shared;
}

/// The surfaces of a placed widget: its own and its details'.
pub fn widget_surface(placement: &str) -> String {
    format!("widget-{placement}")
}

pub fn details_surface(placement: &str) -> String {
    format!("details-{placement}")
}

/// The placement whose widget (or details: true) paints on a live surface.
fn placement_of(ctx: &Ctx, live: &str) -> Option<(String, bool)> {
    let surfaces = ctx.surfaces.borrow();
    let name = surfaces.name(live);
    name.strip_prefix("widget-").map(|id| (id.to_string(), false)).or_else(|| Some((name.strip_prefix("details-")?.to_string(), true)))
}

/// One app as it runs: its runner context and its window (when open).
pub struct Running {
    pub app: EngineApp,
    pub ctx: Rc<Ctx>,
    /// The viewer the instance writes as (the device id on a Local desktop).
    pub me: String,
    pub theme: Arc<ResolvedTheme>,
    pub window: Option<AnyWindowHandle>,
    _store: Option<eengine::Subscription>,
    /// The host's handle on the context (its functions and sources reach
    /// the app through it); emptied at shutdown (#EDE-141).
    ctx_slot: Rc<RefCell<Option<Rc<Ctx>>>>,
    /// The app's inbound events on the main thread; it ends with the app (#EDE-141).
    _pump: Task<()>,
}

impl Running {
    /// The package as the screens see it.
    pub fn package(&self) -> Value {
        self.ctx.runner.borrow().as_ref().map(|r| r.instance().package().clone()).unwrap_or(Value::Null)
    }

    /// The app's screen `screen` with `params` over its own.
    pub fn screen(&self, screen: &str, params: &serde_json::Map<String, Value>) -> Option<ResolvedScreen> {
        eui_core::host::resolve_screen(&self.package(), Some(screen), Some(&Value::Object(params.clone()))).filter(|s| s.screen == screen)
    }
}

/// Paints `template`, without the window's navigation, on `surface` of a
/// running app, live from now on.
pub fn paint(ctx: &Ctx, surface: &str, template: &str, params: &serde_json::Map<String, Value>, cx: &mut App) {
    let Some(app_id) = ctx.runner.borrow().as_ref().map(|r| r.app_id().to_string()) else { return };
    ctx.always_live.set(true);
    ctx.receive(&json!({"version": eui_core::catalog::A2UI_VERSION, "applyTemplate": {"surfaceId": surface, "templateId": eengine_runner::runner::bare_template(template), "packageId": app_id, "data": {"params": params}}}), cx);
}

#[derive(Default)]
pub struct Engine {
    pub running: Vec<Running>,
    /// The shell the apps run on (none in a test that needs none).
    pub desk: Option<Rc<dyn Desk>>,
    /// The most an app window takes (the ground's free area: the output
    /// minus the sidebar, the taskbar and the panel margins); the runner's
    /// 1024×720 when it fits. The shell sets it at start and on an output change.
    pub window_max: (u32, u32),
    /// The computer's own apps with records ([`kept_here`]) beside a login's team apps.
    pub here: Vec<String>,
    /// The packages the Engine refused, by key: not tried again until another one comes.
    refused: HashMap<String, Value>,
    /// A closed app window sends its app to the background; it ends with the engine (#EDE-141).
    _closed: Option<Subscription>,
}

/// The default window of an exported app (the desktop runner's).
pub const WINDOW_SIZE: (u32, u32) = (1024, 720);

pub type SharedEngine = Rc<RefCell<Engine>>;

impl Engine {
    /// An app of this package id (or key) runs.
    pub fn has(&self, app: &str) -> bool {
        self.running.iter().any(|r| r.app.is(app))
    }

    /// Runs already, or was refused, as this very package.
    fn settled(&self, app: &EngineApp) -> bool {
        self.running.iter().any(|r| r.app.key() == app.key() && r.app.file == app.file && r.app.from_store == app.from_store) || self.refused.get(app.key()) == Some(&app.file)
    }

    /// The window's title: the app's name, with its team's when another
    /// running app, or one of the computer's own, is the same package.
    fn title(&self, i: usize) -> String {
        let app = &self.running[i].app;
        match &app.team {
            Some(team) if self.running.iter().filter(|r| r.app.id == app.id).count() > 1 || self.here.iter().any(|id| app.is(id)) => format!("{} · {team}", app.name),
            _ => app.name.clone(),
        }
    }
}

/// What every app shares: the stores under the data directory; a team's (#VAPP-273 `synced`) have the viewer and the
/// login's synced store instead of the local records. Every team has its
/// own (#EXP-2782: files, vaults and viewer), the synced store is the login's.
pub struct Stores {
    pub data_dir: PathBuf,
    pub storage: Arc<SqliteRecordStore>,
    pub blobs: Arc<FsBlobStore>,
    pub identity: Option<Arc<dyn eengine::Identity>>,
    pub synced: Option<Arc<synced::LoginStores>>,
    /// The zone the apps' days are in: the team's, else the computer's.
    pub zone: ZoneFn,
    /// An app's vault in its folder: the platform keystore, `vault.json`
    /// beside it ([`RunnerVault::platform`]); a test's stays in memory.
    pub vault: fn(&EngineApp, &Path) -> Arc<dyn eengine::Vault>,
}

fn platform_vault(app: &EngineApp, app_dir: &Path) -> Arc<dyn eengine::Vault> {
    Arc::new(RunnerVault::platform(&app.vault_id(), &app.name, app_dir))
}

impl Stores {
    /// Opens (or creates) the stores under `data_dir`.
    pub fn open(data_dir: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
        let storage = SqliteRecordStore::open(data_dir.join("records.sqlite")).map_err(|e| e.to_string())?;
        let blobs = FsBlobStore::new(data_dir.join("files"));
        Ok(Stores { data_dir, storage: Arc::new(storage), blobs: Arc::new(blobs), identity: None, synced: None, zone: local_zone(), vault: platform_vault })
    }

    /// The same stores for a team of the login: the viewer and the login's synced store.
    pub fn connected(mut self, identity: Arc<synced::MemberIdentity>, login: Arc<synced::LoginStores>) -> Self {
        self.zone = identity.zone();
        self.identity = Some(identity);
        self.synced = Some(login);
        self
    }
}

/// Boots every app: one Engine instance and one genUI host each, the
/// first screen opened on `app` (the window shows it when it opens). A
/// package the Engine refuses is logged and left out.
#[cfg(test)]
pub fn boot(apps: Vec<EngineApp>, stores: &Stores, cx: &mut App) -> SharedEngine {
    let engine = empty(cx);
    add(&engine, apps, stores, cx);
    engine
}

/// Boots `apps` into a running engine (#EXP-2782: a team's, next to the
/// other teams'), leaving out those that already run or were refused. A
/// newly published package replaces the one that runs, in its open window.
/// True = the running set moved.
pub fn add(engine: &SharedEngine, apps: Vec<EngineApp>, stores: &Stores, cx: &mut App) -> bool {
    let mut moved = false;
    let catalog = app_catalog();
    for app in apps {
        if engine.borrow().settled(&app) {
            continue;
        }
        // Its window stays where it is for the new package.
        let window = engine.borrow_mut().running.iter_mut().find(|r| r.app.key() == app.key()).and_then(|r| r.window.take());
        moved |= retain(engine, |a| a.key() != app.key(), cx);
        let (tx, rx) = flume::unbounded::<Inbound>();
        let app_dir = stores.data_dir.join(app.key());
        let _ = std::fs::create_dir_all(&app_dir);
        let synced = match (&stores.synced, &app.store_key) {
            (Some(login), Some(key)) => Some(eengine_runner::runner::Synced { store: login.store.clone(), app: key.clone(), online: login.online.clone() }),
            _ => None,
        };
        let vault = (stores.vault)(&app, &app_dir);
        // The viewer: the member of the app's team, else this device.
        let me = match &stores.identity {
            Some(identity) => eengine::providers::engine_viewer(&identity.identity()).id,
            None => eengine_runner::vault::device_id(vault.as_ref()),
        };
        let providers = Providers {
            host_kind: "ede".into(),
            platform: "linux".into(),
            locale: paint::locale(),
            storage: stores.storage.clone(),
            blobs: stores.blobs.clone(),
            vault,
            // A format 7 app declares none (its permissions are ports).
            capabilities: Vec::new(),
            identity: stores.identity.clone(),
            synced,
            extensions: catalog.iter().map(|c| c.id.clone()).collect(),
            zone: stores.zone.clone(),
        };
        if let Some(login) = &stores.synced {
            login.pumps.lock().unwrap_or_else(|p| p.into_inner()).push(tx.clone());
        }
        let config = RunnerConfig { id: app.id.clone(), name: app.name.clone(), version: app.version.clone(), network: NetworkPolicy::Any };
        let mut runner = match Runner::boot(config, &app.file, providers, FormFactor::Wide) {
            Ok(r) => r,
            Err(kind) => {
                tracing::warn!(app = %app.id, path = %app.path.display(), ?kind, "the Engine refused the package");
                engine.borrow_mut().refused.insert(app.key().to_string(), app.file.clone());
                if let Some(window) = window {
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                }
                continue;
            }
        };
        let theme = paint::theme_of(Some(runner.instance().package()));
        let ctx_slot: Rc<RefCell<Option<Rc<Ctx>>>> = Rc::new(RefCell::new(None));
        let plugin = Rc::new(Plugin { files: runner.app_files() });
        let mut options = paint::host_options(theme.clone(), plugin, Some(&runner), tx.clone(), ctx_slot.clone());
        options.extensions = catalog.iter().cloned().collect();
        options.painters = app_painters::painters(Rc::new(crate::assets::icon_path));
        let desk = engine.borrow().desk.clone();
        if let Some(desk) = desk {
            serve(&mut options, &app, desk, &ctx_slot);
        }
        let host = cx.new(|cx| ExponentialHost::new(options, cx));
        let ctx = Rc::new(Ctx::new(host, tx.clone()));
        *ctx_slot.borrow_mut() = Some(ctx.clone());
        let store = {
            let tx = tx.clone();
            runner.storage().subscribe(runner.app_id(), Box::new(move |_| {
                let _ = tx.send(Inbound::StoreChanged);
            }))
        };
        let paints = runner.launch(Vec::new());
        let app_id = runner.app_id().to_string();
        *ctx.runner.borrow_mut() = Some(runner);
        ctx.apply(paints, cx);
        if app.reads_system() {
            // No window will show it, and what no widget shows is not read.
            ctx.receive(&eengine_runner::runner::delete_message(eengine_runner::runner::APP), cx);
        }
        tracing::info!(app = %app_id, "app booted");
        // The pump: every inbound event of this app on the main thread, in
        // order; a navigation (a widget's press the shell left to the app)
        // opens the window. #EDE-141: its task is the app's ([`Running`]): the
        // context's own sender keeps the channel open, so the loop never ends
        // by itself.
        let pump = {
            let (ctx, engine, key) = (ctx.clone(), Rc::downgrade(engine), app.key().to_string());
            cx.spawn(async move |cx| {
                while let Ok(event) = rx.recv_async().await {
                    let navigated = matches!(event, Inbound::Navigate { .. } | Inbound::Link(_));
                    let _ = cx.update(|cx| {
                        ctx.handle(event, cx);
                        if let Some(engine) = engine.upgrade().filter(|_| navigated) {
                            open_window(&engine, &key, cx);
                        }
                    });
                }
            })
        };
        let key = app.key().to_string();
        engine.borrow_mut().refused.remove(&key);
        engine.borrow_mut().running.push(Running { app, ctx, me, theme, window: None, _store: Some(store), ctx_slot, _pump: pump });
        if let Some(window) = window {
            take_window(engine, &key, window, cx);
        }
        moved = true;
    }
    moved
}

/// The shell's part of an app's host: where its widgets' presses go and,
/// for an app with the `system` port, this computer's readings (never
/// stored: they reach the surface alone).
fn serve(options: &mut eui_gpui::runtime::HostOptions, app: &EngineApp, desk: Rc<dyn Desk>, ctx_slot: &Rc<RefCell<Option<Rc<Ctx>>>>) {
    let key = app.key().to_string();
    let placement = {
        let slot = ctx_slot.clone();
        move |live: &str| slot.borrow().as_ref().and_then(|ctx| placement_of(ctx, live))
    };
    {
        let (desk, key, placement, window) = (desk.clone(), key.clone(), placement.clone(), options.navigate.take());
        options.navigate = Some(Rc::new(move |to, cx| {
            let shown = placement(&to.surface_id).is_some_and(|(id, details)| desk.navigate(&key, &id, details, &to.screen, &to.params, cx));
            shown || window.as_ref().is_some_and(|window| window(to, cx))
        }));
    }
    if app.gets_mail() {
        serve_mail(options, &desk.mailbox(), ctx_slot);
    }
    if !app.reads_system() {
        return;
    }
    {
        let (desk, key) = (desk.clone(), key.clone());
        options.sources.insert(
            "system".into(),
            Box::new(move |source, emit| {
                let bound = desk.bind(&key, &source, emit);
                let desk = desk.clone();
                Box::new(move || {
                    if let Some(id) = bound {
                        desk.unbind(id);
                    }
                })
            }),
        );
    }
    for name in eengine_runner::runner::SYSTEM_CALLS {
        let (desk, key, placement) = (desk.clone(), key.clone(), placement.clone());
        let run = sync_function(move |_, call, cx| {
            let (id, _) = placement(&call.surface_id).ok_or("only a widget calls this computer")?;
            desk.call(&key, &id, name, cx).map(|()| Value::Null)
        });
        options.functions.insert(format!("system_{name}"), run);
    }
}

/// The `mail` port: its sources, its calls, and its links, which the person
/// is asked about first. Like `system`'s, none of it passes the engine: no
/// mail is in an app's records or its log. All of it ends with the app
/// (`ctx_slot` is emptied).
fn serve_mail(options: &mut eui_gpui::runtime::HostOptions, mailbox: &crate::mailbox::Shared, ctx_slot: &Rc<RefCell<Option<Rc<Ctx>>>>) {
    use crate::mailbox;
    let go: mailbox::Go = {
        let slot = ctx_slot.clone();
        Rc::new(move |screen, params| {
            // A closed window stays closed.
            if let Some(ctx) = slot.borrow().as_ref().filter(|c| c.window.get().is_some()) {
                let _ = ctx.tx.send(Inbound::Navigate { screen: screen.into(), params });
            }
        })
    };
    {
        let (mailbox, go, slot) = (mailbox.clone(), go, ctx_slot.clone());
        options.sources.insert(
            "mail".into(),
            Box::new(move |source, emit| {
                let bound = slot.borrow().is_some().then(|| mailbox::bind(&mailbox, &source, emit, go.clone())).flatten();
                let mailbox = mailbox.clone();
                Box::new(move || {
                    if let Some(id) = bound {
                        mailbox::unbind(&mailbox, id);
                    }
                })
            }),
        );
    }
    for name in eengine_runner::runner::MAIL_CALLS {
        let (mailbox, slot) = (mailbox.clone(), ctx_slot.clone());
        let run = sync_function(move |args, _, cx| {
            if slot.borrow().is_none() {
                return Err("closed".into());
            }
            mailbox::call(&mailbox, name, &args, cx).map(|()| Value::Null)
        });
        options.functions.insert(format!("mail_{name}"), run);
    }
    let mailbox = mailbox.clone();
    options.policy.open_url = Some(Rc::new(move |url: &str, cx: &mut App| mailbox::link(&mailbox, url, cx)));
}

/// An engine no app runs on yet.
pub fn empty(cx: &mut App) -> SharedEngine {
    let engine: SharedEngine = Rc::new(RefCell::new(Engine { window_max: WINDOW_SIZE, ..Default::default() }));
    // A closed window: the app goes to the background and may be opened
    // again. #EDE-141: one handler per engine, gone with it.
    let closed = {
        let engine = Rc::downgrade(&engine);
        cx.on_window_closed(move |_, id: WindowId| {
            let Some(engine) = engine.upgrade() else { return };
            let mut e = engine.borrow_mut();
            for r in &mut e.running {
                if r.window.is_some_and(|h| h.window_id() == id) {
                    r.window = None;
                    r.ctx.window.set(None);
                    let _ = r.ctx.tx.send(Inbound::Activation(false));
                }
            }
        })
    };
    engine.borrow_mut()._closed = Some(closed);
    engine
}

/// Every app's windows go (another desktop was picked); the
/// instances with them. #EDE-141: nothing of them stays: the runner (its
/// record store, vault and synced store) leaves its context, the host lets
/// go of the context, and the app's pump ends with its task.
pub fn shutdown(engine: &SharedEngine, cx: &mut App) {
    retain(engine, |_| false, cx);
}

/// The apps `keep` refuses go as [`shutdown`] has them go (#EXP-2782: an
/// unpublished app's, a left team's), the others stay; true = one went.
pub fn retain(engine: &SharedEngine, keep: impl Fn(&EngineApp) -> bool, cx: &mut App) -> bool {
    let gone: Vec<Running> = {
        let mut e = engine.borrow_mut();
        let (stay, gone) = std::mem::take(&mut e.running).into_iter().partition(|r| keep(&r.app));
        e.running = stay;
        gone
    };
    let any = !gone.is_empty();
    for r in gone {
        if let Some(handle) = r.window {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        let runner = r.ctx.runner.borrow_mut().take();
        if let Some(mut runner) = runner {
            let paints = runner.terminate();
            r.ctx.apply(paints, cx);
        }
        if r.app.gets_mail() {
            // Now, not when its window has drawn something else.
            r.ctx.receive(&eengine_runner::runner::delete_message(eengine_runner::runner::APP), cx);
        }
        r.ctx_slot.borrow_mut().take();
    }
    any
}

/// Every running app's seat on the desktop agent's hub (`exposes`),
/// writing through each app's pump (#EDE-141: [`exposes::Seats`], replaced
/// at every boot). An installed app without records has nothing to offer.
pub fn app_seats(engine: &Engine) -> Vec<Arc<exposes::AppTools>> {
    let names = exposes::server_names(&engine.running.iter().map(|r| &r.app).collect::<Vec<_>>());
    engine
        .running
        .iter()
        .zip(names)
        .filter(|(r, _)| r.app.store_key.is_some() || r.app.keeps_records())
        .map(|(r, server)| {
            let storage = r.ctx.runner.borrow().as_ref().map(|runner| runner.storage().clone());
            let package = r.ctx.runner.borrow().as_ref().map(|runner| runner.instance().package().clone()).unwrap_or(Value::Null);
            (r, server, storage, package)
        })
        .filter_map(|(r, server, storage, package)| {
            Some(Arc::new(exposes::AppTools { id: r.app.id.clone(), server, package: exposes::with_actions(package, &r.app.file["body"]), storage: storage?, me: r.me.clone(), writes: Arc::new(exposes::PumpWrites(r.ctx.tx.clone())) }))
        })
        .collect()
}

/// The window of every running app of package `app` (or the one of that
/// key): #EXP-2782: a package several teams publish opens each team's
/// (their titles name the team), none is picked for the person.
pub fn open_app(engine: &SharedEngine, app: &str, cx: &mut App) -> Vec<String> {
    let keys: Vec<String> = engine.borrow().running.iter().filter(|r| r.app.is(app)).map(|r| r.app.key().to_string()).collect();
    for key in &keys {
        open_window(engine, key, cx);
    }
    keys
}

/// The app's window: a plain toplevel of the shell process (its app id is
/// the app's key, so the taskbar groups it under its pin and entry);
/// an open one comes to the front.
pub fn open_window(engine: &SharedEngine, key: &str, cx: &mut App) {
    let Some(i) = engine.borrow().running.iter().position(|r| r.app.key() == key) else { return };
    let (ctx, app_id, theme, title, existing) = {
        let e = engine.borrow();
        let r = &e.running[i];
        (r.ctx.clone(), key.to_string(), r.theme.clone(), e.title(i), r.window)
    };
    if let Some(window) = existing {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let max = engine.borrow().window_max;
    let (w, h) = (WINDOW_SIZE.0.min(max.0.max(320)), WINDOW_SIZE.1.min(max.1.max(240)));
    let bounds = Bounds::centered(None, size(px(w as f32), px(h as f32)), cx);
    let options = WindowOptions {
        kind: WindowKind::Normal,
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions { title: Some(title.into()), ..Default::default() }),
        app_id: Some(app_id),
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| cx.new(|cx| window_view(&ctx, theme, window, cx)));
    match opened {
        Ok(handle) => {
            let any: AnyWindowHandle = handle.into();
            ctx.window.set(Some(any));
            engine.borrow_mut().running[i].window = Some(any);
            let _ = any.update(cx, |_, window, _| window.activate_window());
            tracing::info!(key, "app window opened");
        }
        Err(e) => tracing::warn!(key, "app window: {e}"),
    }
}

/// What an app's window shows.
fn window_view(ctx: &Rc<Ctx>, theme: Arc<ResolvedTheme>, window: &mut gpui::Window, cx: &mut gpui::Context<RunnerView>) -> RunnerView {
    let mut subs = vec![cx.observe(&ctx.host, |_, _, cx| cx.notify())];
    let tx = ctx.tx.clone();
    subs.push(cx.observe_window_activation(window, move |_, window, _| {
        let _ = tx.send(Inbound::Activation(window.is_window_active()));
    }));
    RunnerView::new(ctx.clone(), theme, None, subs)
}

/// The app takes over the window of the package it replaces: same place,
/// same size, no focus asked for.
fn take_window(engine: &SharedEngine, key: &str, window: AnyWindowHandle, cx: &mut App) {
    let Some(i) = engine.borrow().running.iter().position(|r| r.app.key() == key) else { return };
    let (ctx, theme, title) = {
        let e = engine.borrow();
        (e.running[i].ctx.clone(), e.running[i].theme.clone(), e.title(i))
    };
    let taken = window.update(cx, |_, window, cx| {
        window.replace_root(cx, |window, cx| window_view(&ctx, theme, window, cx));
        window.set_window_title(&title);
        window.is_window_active()
    });
    if let Ok(active) = taken {
        ctx.window.set(Some(window));
        engine.borrow_mut().running[i].window = Some(window);
        if active {
            let _ = ctx.tx.send(Inbound::Activation(true));
        }
    }
}

/// The most an app window takes on an output of `out` px: the ground's
/// free area above the taskbar inside the panel margins (shell-layout.json;
/// #EDE-238: no rail), never below 320×240.
pub fn window_max(out: (u32, u32)) -> (u32, u32) {
    let layout = shell_layout();
    (out.0.saturating_sub(2 * layout.panel_margin).max(320), out.1.saturating_sub(layout.taskbar_height + 2 * layout.panel_margin).max(240))
}

/// Where the `n`th widget of the desktop's column goes: its size for its class and
/// the top and right margins from the output's edges (the panel's margin,
/// then the widgets' own, then the widgets above it with the gap).
pub fn widget_slot(n: usize, sizes: &[String]) -> (uicore_model::layout::Size, u32, u32) {
    let layout = shell_layout();
    let margin = layout.panel_margin + layout.widgets.margin;
    let above: u32 = sizes.iter().take(n).map(|s| layout.widgets.size_px(s).height + layout.widgets.gap).sum();
    (layout.widgets.size_px(sizes.get(n).map(String::as_str).unwrap_or("s")), margin + above, margin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eengine::RecordStore as _;

    const SAMPLE: &str = include_str!("../../../../../ede/apps/notes.app.json");

    fn sample() -> EngineApp {
        let mut app = EngineApp::of(serde_json::from_str(SAMPLE).unwrap(), PathBuf::from("notes")).unwrap();
        app.id = KEPT_ID.1.into();
        app
    }

    fn write(store: &SqliteRecordStore, app: &str, write_id: &str, write: eengine::RecordWrite) {
        store.write(app, &eengine::WriteBatch { write_id: write_id.into(), writes: vec![write], at: "2026-12-01T10:00:00.000Z".into() }, Some("me")).unwrap();
    }

    fn note(store: &SqliteRecordStore, app: &str, id: &str, text: &str) {
        let data = json!({"text": text}).as_object().unwrap().clone();
        write(store, app, &format!("w-{id}"), eengine::RecordWrite::Upsert { id: id.into(), kind: "Note".into(), data, create: true });
    }

    fn texts(store: &SqliteRecordStore, app: &str) -> Vec<String> {
        store.rows(app).unwrap().iter().map(|r| r.data["text"].as_str().unwrap().to_string()).collect()
    }

    /// A store as one was before, with one note of Notes, last used at `at`.
    fn earlier(dir: &Path, text: &str, at: u64) {
        let app = sample().id;
        let stores = Stores::open(dir.to_path_buf()).unwrap();
        note(&stores.storage, &app, "n-1", text);
        std::fs::create_dir_all(dir.join("files").join(&app)).unwrap();
        std::fs::write(dir.join("files").join(&app).join("f1"), text).unwrap();
        std::fs::create_dir_all(dir.join(&app)).unwrap();
        std::fs::write(dir.join(&app).join("vault.json"), text).unwrap();
        drop(stores);
        used(dir, at);
    }

    fn used(dir: &Path, at: u64) {
        let file = std::fs::File::options().write(true).open(dir.join("records.sqlite")).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(at)).unwrap();
    }

    /// #AOS-5: an installed app's records are the computer's: its set comes
    /// once out of the current Local desktop, the original stays, and what
    /// becomes of that desktop is nothing to the app.
    #[test]
    fn an_apps_earlier_records_become_the_computers_once() {
        let root = tempfile::tempdir().unwrap();
        let shared = root.path().join("shared");
        let mut desktops = elocal::Desktops::open(root.path().join("desktops")).unwrap();
        let other = desktops.current().unwrap().to_string();
        let current = desktops.create("Second").unwrap().id;
        let apps_of = |desktops: &elocal::Desktops, id: &str| desktops.desktop_dir(id).join("apps");
        let (old, dir) = (apps_of(&desktops, &other), apps_of(&desktops, &current));
        earlier(&old, "the other desktop's", 2_000);
        earlier(&dir, "the current desktop's", 1_000);
        note(&Stores::open(dir.clone()).unwrap().storage, "another", "a-1", "another app's");
        let original = std::fs::read(dir.join("records.sqlite")).unwrap();

        let app = sample();
        let apps = [app.clone()];
        let stores = Stores::open(shared.join("system")).unwrap();
        take_over(&apps, &stores, &earlier_stores(&desktops, &shared));
        assert_eq!(texts(&stores.storage, &app.id), ["the current desktop's"], "not the other's, used later");
        assert_eq!(stores.storage.history(&app.id, "n-1").unwrap().len(), 1, "with its history");
        assert!(!stores.storage.has_app("another").unwrap(), "only the apps asked for");
        for file in [Path::new("files").join(&app.id).join("f1"), Path::new(&app.id).join("vault.json")] {
            assert_eq!(std::fs::read_to_string(stores.data_dir.join(file)).unwrap(), "the current desktop's");
        }
        assert!(!stores.data_dir.join(".earlier").exists());
        assert_eq!(std::fs::read(dir.join("records.sqlite")).unwrap(), original, "the original stays as it was");

        // Once: what the person does now is not undone by the next start.
        write(&stores.storage, &app.id, "gone", eengine::RecordWrite::Delete { id: "n-1".into() });
        drop(stores);
        let stores = Stores::open(shared.join("system")).unwrap();
        take_over(&apps, &stores, &earlier_stores(&desktops, &shared));
        assert!(texts(&stores.storage, &app.id).is_empty(), "a deleted note stays deleted");
        note(&stores.storage, &app.id, "n-2", "new");

        // The desktop is shared as a team, later its folder goes.
        desktops.archive(&current, None).unwrap();
        take_over(&apps, &stores, &earlier_stores(&desktops, &shared));
        std::fs::remove_dir_all(desktops.desktop_dir(&current)).unwrap();
        take_over(&apps, &stores, &earlier_stores(&desktops, &shared));
        assert_eq!(texts(&stores.storage, &app.id), ["new"]);
    }

    /// Without a set on the current desktop: the store from before the
    /// desktops unless one of them took it, then the desktop used last,
    /// archived or not. One that can't be read is not passed over.
    #[test]
    fn an_app_takes_the_set_used_last() {
        let root = tempfile::tempdir().unwrap();
        let shared = root.path().join("shared");
        let mut desktops = elocal::Desktops::open(root.path().join("desktops")).unwrap();
        let first = desktops.current().unwrap().to_string();
        let archived = desktops.create("Archived").unwrap().id;
        desktops.create("Current").unwrap();
        desktops.archive(&archived, None).unwrap();
        let dir = |id: &str| desktops.desktop_dir(id).join("apps");
        earlier(&dir(&first), "first", 1_000);
        earlier(&dir(&archived), "archived", 2_000);
        // The current desktop ran apps, never Notes.
        let current = dir(desktops.current().unwrap());
        drop(Stores::open(current.clone()).unwrap());

        let app = sample();
        let mut fresh = 0;
        let mut taken = || {
            fresh += 1;
            let stores = Stores::open(root.path().join(format!("computer-{fresh}"))).unwrap();
            take_over(&[app.clone()], &stores, &earlier_stores(&desktops, &shared));
            texts(&stores.storage, &app.id)
        };
        assert_eq!(taken(), ["archived"]);
        used(&dir(&first), 3_000);
        assert_eq!(taken(), ["first"]);
        earlier(&shared, "before the desktops", 500);
        assert_eq!(taken(), ["before the desktops"]);
        std::fs::write(shared.join(CLAIMED_MARKER), "{}").unwrap();
        assert_eq!(taken(), ["first"], "a desktop took that store");
        std::fs::write(current.join("records.sqlite"), "not a store, and long enough to be read as one: ".repeat(40)).unwrap();
        assert!(taken().is_empty(), "no older set instead of one that can't be read");
    }

    #[test]
    fn the_sample_app_scans_and_validates() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.app.json"), SAMPLE).unwrap();
        std::fs::write(dir.path().join("broken.app.json"), "{").unwrap();
        std::fs::write(dir.path().join("nameless.app.json"), "{\"format\": \"exponential-app\", \"version\": 7}").unwrap();
        std::fs::write(dir.path().join("six.app.json"), "{\"formatVersion\": 6, \"id\": \"six\"}").unwrap();
        std::fs::write(dir.path().join("readme.json"), "{}").unwrap();
        let apps = scan(dir.path());
        assert_eq!(apps.iter().map(|a| (a.id.as_str(), a.outdated())).collect::<Vec<_>>(), [("at.exponential.notes", false), ("six", true)], "an older format is only listed");
        let app = &apps[0];
        assert_eq!((app.name.as_str(), app.version.as_str()), ("Notes", "1.1.1"));
        assert_eq!(eui_core::host::package7::check_package_envelope(&app.file, None, eui_core::host::package7::ENGINE_VERSION), Ok(()));
        let entry = launcher_entry(app);
        assert_eq!((entry.id.as_str(), entry.name.as_str(), entry.exec.as_str()), ("at.exponential.notes", "Notes", ""));
        assert!(entry.keywords.contains("notes"));
        assert_eq!(entry.concept.as_deref(), Some("ui-file"), "the icon its package names");
        let mut odd = app.clone();
        odd.file["body"]["screens"][0]["icon"] = json!("no-such-icon");
        assert_eq!(launcher_entry(&odd).concept, None);
    }

    #[test]
    fn an_app_window_fits_the_ground() {
        assert_eq!(window_max((1920, 1080)), (1900, 1020));
        assert_eq!(window_max((1280, 720)), (1260, 660));
        assert_eq!(window_max((300, 200)), (320, 240));
    }

    #[test]
    fn a_persons_app_replaces_the_factory_one_by_file_name() {
        let factory = tempfile::tempdir().unwrap();
        let personal = tempfile::tempdir().unwrap();
        std::fs::write(factory.path().join("notes.app.json"), SAMPLE).unwrap();
        std::fs::write(factory.path().join("clock.app.json"), SAMPLE.replace("at-exponential-notes", "clock")).unwrap();
        std::fs::write(personal.path().join("notes.app.json"), SAMPLE.replace("\"name\": \"Notes\"", "\"name\": \"My notes\"")).unwrap();
        let apps = scan_installed(factory.path(), personal.path());
        assert_eq!(apps.iter().map(|a| (a.id.as_str(), a.name.as_str())).collect::<Vec<_>>(), [("clock", "Notes"), ("at.exponential.notes", "My notes")]);
        assert!(apps[1].path.starts_with(personal.path()));
        assert!(scan_installed(Path::new("/nonexistent"), personal.path()).len() == 1);
        // A copy of the old Notes does not hide the one that runs.
        std::fs::write(personal.path().join("notes.app.json"), r#"{"formatVersion": 6, "id": "at.exponential.notes", "name": "Notes"}"#).unwrap();
        std::fs::write(personal.path().join("todo.app.json"), r#"{"formatVersion": 6, "id": "todo", "name": "To do"}"#).unwrap();
        let apps = scan_installed(factory.path(), personal.path());
        assert_eq!(apps.iter().map(|a| (a.name.as_str(), a.outdated())).collect::<Vec<_>>(), [("Notes", false), ("Notes", false), ("To do", true)]);
    }

    /// Stands for the store's Email, which changes too often to be signed here.
    const EMAIL: &str = include_str!("../../tests/fixtures/email/at-exponential-email.app.json");
    const NOTE: &str = include_str!("../../tests/fixtures/email/at-exponential-email.from-store");

    /// As the store's install leaves it: the package and the note.
    fn from_store(dir: &Path) {
        std::fs::write(dir.join("at-exponential-email.from-store"), NOTE).unwrap();
        std::fs::write(dir.join("at-exponential-email.app.json"), EMAIL).unwrap();
    }

    /// #AOS-5: only the package the store installed gets the mail. One with
    /// Email's id that came some other way doesn't, and doesn't take its place.
    #[test]
    fn only_the_stores_email_gets_the_mail() {
        let (none, dir) = (Path::new("/nonexistent"), tempfile::tempdir().unwrap());
        let apps = || scan_installed(none, dir.path()).into_iter().map(|a| (a.name.clone(), a.gets_mail())).collect::<Vec<_>>();
        let other = EMAIL.replace("\"name\": \"Email\"", "\"name\": \"Mine\"").replace("\"packageVersion\": \"1.0.0\"", "\"packageVersion\": \"99.0.0\"");
        assert_ne!(other, EMAIL);
        // Put there by hand: it runs, without the mail.
        std::fs::write(dir.path().join("at-exponential-email.app.json"), EMAIL).unwrap();
        assert_eq!(apps(), [("Email".to_string(), false)]);
        from_store(dir.path());
        assert_eq!(apps(), [("Email".to_string(), true)]);
        for name in ["a.app.json", "z.app.json"] {
            std::fs::write(dir.path().join(name), &other).unwrap();
            assert_eq!(apps(), [("Email".to_string(), true)], "{name}");
            std::fs::remove_file(dir.path().join(name)).unwrap();
        }
        // Its own file written over: the note is about other bytes.
        std::fs::write(dir.path().join("at-exponential-email.app.json"), &other).unwrap();
        assert_eq!(apps(), [("Mine".to_string(), false)]);
        // A note with the right sum: only the signature is missing.
        use sha2::Digest as _;
        let sum: String = sha2::Sha256::digest(other.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        let mut note: Value = serde_json::from_str(NOTE).unwrap();
        note["sums"] = json!(format!("{sum}  at-exponential-email.app.json\n"));
        for note in [note.to_string(), sum, String::new()] {
            std::fs::write(dir.path().join("at-exponential-email.from-store"), &note).unwrap();
            assert_eq!(apps(), [("Mine".to_string(), false)], "{note:?}");
        }
        // Another app of the store, and a team's.
        let other = EMAIL.replace("at-exponential-email", "at-exponential-mail");
        let mut app = EngineApp::of(serde_json::from_str(&other).unwrap(), "x".into()).unwrap();
        app.from_store = true;
        assert!(!app.gets_mail());
        let mut app = EngineApp::of(serde_json::from_str(EMAIL).unwrap(), "x".into()).unwrap();
        assert!(!app.gets_mail());
        app.from_store = true;
        assert!(app.gets_mail());
        app.store_key = Some("a1".into());
        assert!(!app.gets_mail());
    }

    /// Email's inbox follows the mail while it runs, and not once it is
    /// replaced by one that isn't the store's.
    #[gpui::test]
    fn email_has_the_mail_until_it_is_replaced(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        let mut stores = Stores::open(dir.path().join("data")).unwrap();
        stores.vault = |_, _| Arc::new(eengine::MemoryVault::default());
        let desk = Rc::new(Noted::default());
        let engine: SharedEngine = Rc::new(RefCell::new(Engine { desk: Some(desk.clone()), ..Default::default() }));
        let folder = dir.path().join("apps");
        std::fs::create_dir_all(&folder).unwrap();
        from_store(&folder);
        cx.update(|cx| add(&engine, scan(&folder), &stores, cx));
        cx.update(|cx| open_app(&engine, crate::mailbox::EMAIL, cx));
        cx.run_until_parked();
        assert_eq!(engine.borrow().running.len(), 1, "{:?}", engine.borrow().refused);
        let follows = || desk.mailbox().borrow().followed();
        assert!(follows() > 0);
        std::fs::write(folder.join("at-exponential-email.from-store"), "").unwrap();
        cx.update(|cx| add(&engine, scan(&folder), &stores, cx));
        cx.run_until_parked();
        assert_eq!((engine.borrow().running.len(), follows()), (1, 0), "the same file, no longer the store's");
        cx.update(|cx| shutdown(&engine, cx));
    }

    /// The store names a file after its app, the factory's are short.
    #[test]
    fn a_persons_app_replaces_the_factory_one_by_id_until_it_goes() {
        let factory = tempfile::tempdir().unwrap();
        let personal = tempfile::tempdir().unwrap();
        std::fs::write(factory.path().join("notes.app.json"), SAMPLE).unwrap();
        let store = personal.path().join("at-exponential-notes.app.json");
        std::fs::write(&store, SAMPLE.replace("\"name\": \"Notes\"", "\"name\": \"New notes\"")).unwrap();
        let names = || scan_installed(factory.path(), personal.path()).into_iter().map(|a| a.name).collect::<Vec<_>>();
        assert_eq!(names(), ["New notes"]);
        // An arcOS update may bring a newer one than the store's.
        std::fs::write(factory.path().join("notes.app.json"), SAMPLE.replace("1.1.1", "1.10.0")).unwrap();
        assert_eq!(names(), ["Notes"]);
        std::fs::write(factory.path().join("notes.app.json"), SAMPLE).unwrap();
        assert_eq!(names(), ["New notes"]);
        std::fs::remove_file(store).unwrap();
        assert_eq!(names(), ["Notes"]);
    }

    #[test]
    fn widgets_stack_down_the_top_right_of_the_panel() {
        let sizes: Vec<String> = ["s", "m", "l"].iter().map(|s| s.to_string()).collect();
        let (first, top, right) = widget_slot(0, &sizes);
        assert_eq!((first.width, first.height, top, right), (160, 160, 26, 26));
        let (second, top, _) = widget_slot(1, &sizes);
        assert_eq!((second.width, second.height, top), (336, 160, 26 + 160 + 16));
        let (third, top, _) = widget_slot(2, &sizes);
        assert_eq!((third.width, third.height, top), (336, 336, 26 + 160 + 16 + 160 + 16));
    }

    /// #EDE-141: every switcher pick shuts the Engine down and boots
    /// another one. Counted after three picks: none of the shut-down apps'
    /// contexts (their runners, vaults), hosts or engines is alive, and
    /// nothing but the test holds the record store. Before, each app's pump
    /// held its context, whose sender kept the pump's channel open for
    /// good, the host's options held the context, and each boot left a
    /// window-closed handler holding its engine.
    #[gpui::test]
    fn a_shut_down_engine_leaves_nothing_alive(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.app.json"), SAMPLE).unwrap();
        let apps = scan(dir.path());
        let mut stores = Stores::open(dir.path().join("data")).unwrap();
        stores.vault = |_, _| Arc::new(eengine::MemoryVault::default());
        let (mut contexts, mut hosts, mut engines) = (Vec::new(), Vec::new(), Vec::new());
        // The desktop agent's seats on the apps, as the shell holds them.
        let seats = exposes::seats(Vec::new());
        for _pick in 0..3 {
            let engine = cx.update(|cx| boot(apps.clone(), &stores, cx));
            *seats.write().unwrap() = app_seats(&engine.borrow());
            cx.run_until_parked();
            {
                let e = engine.borrow();
                assert_eq!(e.running.len(), 1, "the notes app runs");
                contexts.extend(e.running.iter().map(|r| Rc::downgrade(&r.ctx)));
                hosts.extend(e.running.iter().map(|r| r.ctx.host.downgrade()));
            }
            assert_eq!(seats.read().unwrap().len(), 1, "the notes app's seat");
            engines.push(Rc::downgrade(&engine));
            cx.update(|cx| shutdown(&engine, cx));
            seats.write().unwrap().clear();
            drop(engine);
            cx.run_until_parked();
        }
        let contexts_alive = contexts.iter().filter(|c| c.strong_count() > 0).count();
        let hosts_alive = hosts.iter().filter(|h| h.upgrade().is_some()).count();
        let engines_alive = engines.iter().filter(|e| e.strong_count() > 0).count();
        assert_eq!((contexts_alive, hosts_alive, engines_alive), (0, 0, 0), "alive after three picks: (contexts, hosts, engines)");
        assert_eq!(Arc::strong_count(&stores.storage), 1, "the record store's holders after three picks");
    }

    /// A desk that notes what the widgets ask of it.
    #[derive(Default)]
    struct Noted {
        bound: RefCell<Vec<(u64, String, String, std::collections::BTreeMap<String, String>)>>,
        next: std::cell::Cell<u64>,
        mailbox: RefCell<Option<crate::mailbox::Shared>>,
    }

    impl Desk for Noted {
        fn navigate(&self, _: &str, _: &str, _: bool, _: &str, _: &serde_json::Map<String, Value>, _: &mut App) -> bool {
            true
        }
        fn bind(&self, app: &str, source: &ParsedSource, emit: Emit) -> Option<u64> {
            emit(json!({"title": "", "icon": "", "value": "1", "values": [], "rows": [], "empty": false}));
            self.next.set(self.next.get() + 1);
            self.bound.borrow_mut().push((self.next.get(), app.to_string(), source.name.clone(), source.params.clone().into_iter().filter(|(_, v)| !v.is_empty()).collect()));
            Some(self.next.get())
        }
        fn unbind(&self, id: u64) {
            self.bound.borrow_mut().retain(|b| b.0 != id);
        }
        fn call(&self, _: &str, _: &str, _: &str, _: &mut App) -> Result<(), String> {
            Ok(())
        }
        fn mailbox(&self) -> crate::mailbox::Shared {
            self.mailbox.borrow_mut().get_or_insert_with(|| crate::mailbox::Mailbox::new(Rc::new(|_, _, _| {}))).clone()
        }
    }

    /// #AOS-3: the shipped widgets run without a sheet, each old widget kind
    /// is a screen of one that takes its slot, and one reads only while a
    /// surface shows it.
    #[gpui::test]
    fn the_shipped_widgets_read_what_they_show(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../ede/apps");
        let apps: Vec<EngineApp> = scan(&shipped).into_iter().filter(|a| a.reads_system()).collect();
        assert_eq!(apps.len(), 5);
        let mut stores = Stores::open(dir.path().join("data")).unwrap();
        stores.vault = |_, _| Arc::new(eengine::MemoryVault::default());
        let desk = Rc::new(Noted::default());
        let engine: SharedEngine = Rc::new(RefCell::new(Engine { desk: Some(desk.clone()), ..Default::default() }));
        cx.update(|cx| add(&engine, apps, &stores, cx));
        cx.run_until_parked();
        assert_eq!(engine.borrow().running.len(), 5);
        assert!(desk.bound.borrow().is_empty(), "nothing shown, nothing read");
        let kinds: Value = serde_json::from_str(include_str!("../../../../../../packages/eengine/fixtures/widget-slots.json")).unwrap();
        for (kind, reads) in [("cpu", "cpu"), ("ram", "memory"), ("temp", "temperature"), ("gpu", "gpu"), ("color", "color"), ("weather", "weather")] {
            let (app, screen) = (kinds["kinds"][kind]["app"].as_str().unwrap(), kinds["kinds"][kind]["screen"].as_str().unwrap());
            let (ctx, widget, params) = {
                let e = engine.borrow();
                let r = e.running.iter().find(|r| r.app.is(app)).unwrap();
                let widget = eui_core::host::package_widgets(&r.package()).into_iter().find(|w| w.screen == screen).unwrap();
                (r.ctx.clone(), widget, r.screen(screen, &serde_json::Map::from_iter([("placement".to_string(), json!("w-1")), ("sensor".to_string(), json!("k10"))])).unwrap().params)
            };
            assert!(widget.slots.iter().any(|s| s == "dock-right"), "{kind}");
            cx.update(|cx| paint(&ctx, "widget-w-1", &widget.template, &params, cx));
            cx.run_until_parked();
            let bound: Vec<(String, String)> = desk.bound.borrow().iter().map(|b| (b.1.clone(), b.2.clone())).collect();
            assert_eq!(bound, [(app.to_string(), reads.to_string())], "{kind}");
            if kind == "temp" {
                assert_eq!(desk.bound.borrow()[0].3.get("sensor").map(String::as_str), Some("k10"), "the placement's sensor");
            }
            cx.update(|cx| ctx.receive(&eengine_runner::runner::delete_message("widget-w-1"), cx));
            cx.run_until_parked();
            assert!(desk.bound.borrow().is_empty(), "{kind}: gone, read no more");
        }
    }

    /// #EXP-2782: two teams publish the same package: both run at once, each
    /// on its own records, viewer, folder, grants and hub name; a team that
    /// goes takes only its own app, one that comes joins the running ones.
    #[gpui::test]
    fn every_teams_apps_run_at_once_and_stay_apart(cx: &mut gpui::TestAppContext) {
        use eengine::providers::{EngineIdentity, Pushed, SyncTransport};
        use eengine::outbox::OutboxResult;
        struct Offline;
        impl SyncTransport for Offline {
            fn push(&self, _: &str, _: &str, _: &Value) -> OutboxResult {
                OutboxResult::Transport
            }
            fn send(&self, app: &str, call: &str, input: &Value) -> Pushed {
                Pushed::of(self.push(app, call, input))
            }
        }
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        let package: Value = serde_json::from_str(SAMPLE).unwrap();
        let row = |v: Value| v.as_object().cloned().unwrap();
        let rows = vec![
            row(json!({"id": "11111111-aaaa", "team_id": "t-1", "slug": "notes", "name": "Notes", "express": package.to_string(), "published_version": 1, "deleted_at": null})),
            row(json!({"id": "22222222-bbbb", "team_id": "t-2", "slug": "notes", "name": "Notes", "express": package.to_string(), "published_version": 1, "deleted_at": null})),
        ];
        let note = |id: &str, app: &str, team: &str, text: &str| row(json!({"id": id, "app_id": app, "team_id": team, "kind": "note", "data": {"text": text}, "created_by": "u1", "author_id": "u1", "created_at": "2026-12-15T10:00:00Z", "updated_at": "2026-12-15T10:00:00Z"}));
        let records = vec![note("r1", "11111111-aaaa", "t-1", "Acme's"), note("r2", "22222222-bbbb", "t-2", "Side's"), note("r3", "11111111-aaaa", "t-2", "misfiled")];
        let teams = vec![("t-1".to_string(), "Acme".to_string()), ("t-2".to_string(), "Side".to_string())];
        let apps = synced::login_apps(&rows, &teams);
        let outbox = Arc::new(sync::store::ShapeStore::open(&dir.path().join("outbox.sqlite")).unwrap());
        let login = Arc::new(synced::LoginStores::with(outbox, Arc::default(), Arc::new(Offline)).unwrap());
        login.set_apps(&apps);
        login.store.set_all_rows(synced::record_rows(&records, &login.app_teams()));
        let stores = |team: &str, role: &str| {
            let mut s = Stores::open(dir.path().join(team)).unwrap();
            s.vault = |_, _| Arc::new(eengine::MemoryVault::default());
            let viewer = EngineIdentity::Member { user_id: "u1".into(), role: Some(role.into()), access: None };
            let names = Arc::new(HashMap::from([("u1".to_string(), "Mia Weber".to_string())]));
            s.connected(Arc::new(synced::MemberIdentity::new(synced::Membership { viewer, names, zone: None })), login.clone())
        };
        let (acme, side) = (stores("t-1", "owner"), stores("t-2", "member"));
        let of = |team: &str| apps.iter().filter(|a| a.team_id == team).map(|a| a.app.clone()).collect::<Vec<_>>();

        let engine = cx.update(|cx| boot(of("t-1"), &acme, cx));
        assert!(cx.update(|cx| add(&engine, of("t-2"), &side, cx)));
        assert!(!cx.update(|cx| add(&engine, of("t-2"), &side, cx)), "a running app is not booted twice");
        cx.run_until_parked();
        let texts = |i: usize| {
            let e = engine.borrow();
            let runner = e.running[i].ctx.runner.borrow();
            let notes = runner.as_ref().unwrap().records("records:Note").unwrap();
            notes["rows"].as_array().unwrap().iter().map(|r| r["text"].as_str().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert_eq!((texts(0), texts(1)), (vec!["Acme's".to_string()], vec!["Side's".to_string()]));
        assert_eq!(engine.borrow().running[0].ctx.runner.borrow().as_ref().unwrap().records("records:Note").unwrap()["rows"][0]["author"], "Mia Weber");
        {
            let e = engine.borrow();
            assert!(e.has("at-exponential-notes") && e.has("22222222-bbbb"));
            assert_eq!((e.title(0), e.title(1)), ("Notes · Acme".to_string(), "Notes · Side".to_string()));
            // The start menu lists each team's, named like its window, opening that one.
            let entries = team_entries(&apps, &[]);
            assert_eq!(entries.iter().map(|a| (a.id.as_str(), a.name.as_str())).collect::<Vec<_>>(), [("11111111-aaaa", "Notes · Acme"), ("22222222-bbbb", "Notes · Side")]);
            assert!(entries.iter().all(|a| e.has(&a.id)));
            assert_eq!(team_entries(&apps[..1], &[])[0].name, "Notes", "one team's package: the app's own name");
            assert_eq!(team_entries(&apps[..1], &[KEPT_ID.1.into()])[0].name, "Notes · Acme", "the computer's own Notes is listed too");
            assert_ne!(e.running[0].app.vault_id(), e.running[1].app.vault_id(), "each team's grants are its own");
            assert_ne!(e.running[0].app.vault_id(), e.running[0].app.id, "nor a Local desktop's");
            let seats = app_seats(&e);
            assert_eq!(seats.iter().map(|s| s.server.as_str()).collect::<Vec<_>>(), ["at-exponential-notes-11111111", "at-exponential-notes-22222222"]);
        }
        assert!(dir.path().join("t-1").join("11111111-aaaa").is_dir() && dir.path().join("t-2").join("22222222-bbbb").is_dir());
        // A write of one team's app shows in that app only, under its server id.
        let dispatched = engine.borrow().running[1].ctx.runner.borrow_mut().as_mut().unwrap().dispatch("actions_add_note", &json!({"text": "New"}));
        let eengine_runner::runner::Dispatch::Synced { entry, .. } = dispatched else { panic!("an action's writes go through the outbox") };
        assert_eq!(entry.app_id, "22222222-bbbb");
        login.store.enqueue(entry, false).unwrap();
        assert_eq!((texts(0).len(), texts(1).len()), (1, 2));

        // The person leaves Acme: its app goes, Side's keeps running.
        let stays = engine.borrow().running[1].ctx.clone();
        assert!(cx.update(|cx| retain(&engine, |a| a.key() != "11111111-aaaa", cx)));
        assert_eq!(engine.borrow().running.len(), 1);
        assert!(Rc::ptr_eq(&engine.borrow().running[0].ctx, &stays), "not booted again");
        assert_eq!(engine.borrow().title(0), "Notes");
        engine.borrow_mut().here = kept_here(&[sample()]);
        assert_eq!(engine.borrow().title(0), "Notes · Side", "the computer's own Notes has a window too");
        drop(stays);
        cx.update(|cx| shutdown(&engine, cx));
    }

    /// An app built on the Exponential app's catalogue runs here; one that
    /// needs more than its own records opens in the Exponential app.
    #[gpui::test]
    fn a_team_app_on_the_app_catalogue_boots_and_one_the_shell_cant_serve_is_the_holders(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        let mut file: Value = serde_json::from_str(SAMPLE).unwrap();
        file["body"]["catalogId"] = json!(app_catalog().unwrap().id);
        let of = |file: &Value| EngineApp::of(file.clone(), PathBuf::from("app")).unwrap();
        let mut stores = Stores::open(dir.path().join("data")).unwrap();
        stores.vault = |_, _| Arc::new(eengine::MemoryVault::default());
        let engine = cx.update(|cx| boot(vec![of(&file)], &stores, cx));
        assert_eq!(engine.borrow().running.len(), 1, "the catalogue is served");
        cx.update(|cx| shutdown(&engine, cx));

        assert!(of(&file).served());
        for (source, port) in [("exp:issues", json!({})), ("upstream:linear/whoami", json!({})), ("records:Note", json!({"api": {"kind": "exponential", "ops": ["issues.create"]}})), ("records:Note", json!({"web": {"kind": "net", "ops": ["https.get"]}}))] {
            let mut file = file.clone();
            file["body"]["sources"] = json!(["records:*", source]);
            file["body"]["ports"] = port.clone();
            assert!(!of(&file).served(), "{source} {port}");
        }
        // What `sources` does not show: another app's records, files.
        let bound = |source: &str| json!([{"path": "/notes", "source": source}]);
        for (at, part) in [
            ("/body/templates/notes/bindings", bound("records:Note?app=crm")),
            ("/body/templates/notes/bindings", bound("records:Note?query=recent&app=crm")),
            ("/body/templates/notes/components/0", json!({"id": "root", "component": "Button", "label": "CRM", "on": {"press": {"bind": {"path": "/notes", "source": "records:Note", "params": {"app": "crm"}}}}})),
            ("/body/templates/notes/components/0", json!({"id": "root", "component": "FileUpload", "name": "scan", "label": "Scan"})),
            ("/body/templates/notes/components/0", json!({"id": "root", "component": "Image", "src": {"@call": "concat", "args": {"values": ["app-file:", {"@path": "/id"}]}}})),
            ("/body/queries/recent", json!({"from": "Note", "app": "crm"})),
            ("/body/records/Note/fields/text", json!({"type": "File?"})),
        ] {
            let mut file = file.clone();
            *file.pointer_mut(at).unwrap() = part.clone();
            assert!(!of(&file).served(), "{part}");
        }
        let mut own = file.clone();
        *own.pointer_mut("/body/templates/notes/bindings").unwrap() = bound("records:Note?query=recent&limit=5");
        assert!(of(&own).served());
    }

    /// #AOS-5: a screen an agent saved is found, runs whatever desktop is
    /// open and has a window; saved again it is replaced there.
    #[gpui::test]
    fn a_saved_screen_runs_as_an_app(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("apps");
        let save = |temp: &str| {
            let screen = json!({"name": "Weather", "data": {"temp": temp}, "components": [{"id": "root", "component": "Heading", "text": {"@path": "/temp"}}]});
            app_host::save::save(&folder, &screen, |_, _| true).unwrap();
            scan(&folder)
        };
        let mut stores = Stores::open(dir.path().join("data")).unwrap();
        stores.vault = |_, _| Arc::new(eengine::MemoryVault::default());
        let apps = save("12°");
        assert!(apps.len() == 1 && apps[0].lasts() && !apps[0].reads_system());
        assert_eq!(launcher_entry(&apps[0]).name, "Weather");
        let engine = cx.update(|cx| boot(apps.clone(), &stores, cx));
        assert_eq!(cx.update(|cx| open_app(&engine, "saved-weather", cx)), ["saved-weather"]);
        let window = engine.borrow().running[0].window;
        assert!(window.is_some());
        assert!(cx.update(|cx| add(&engine, save("9°"), &stores, cx)));
        assert_eq!(engine.borrow().running[0].window, window, "in the same window");
        assert!(!apps[0].keeps_records() && app_seats(&engine.borrow()).is_empty(), "nothing for the agent");
        assert!(sample().lasts() && sample().keeps_records(), "so does an app with records");
        cx.update(|cx| shutdown(&engine, cx));
    }

    /// A team publishes a new version: the running app is replaced at once,
    /// its window with it; a refused one is tried again when another comes.
    #[gpui::test]
    fn a_newly_published_package_replaces_the_running_one(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_component::init);
        let dir = tempfile::tempdir().unwrap();
        let mut stores = Stores::open(dir.path().join("data")).unwrap();
        stores.vault = |_, _| Arc::new(eengine::MemoryVault::default());
        let of = |change: &dyn Fn(&mut Value)| {
            let mut file: Value = serde_json::from_str(SAMPLE).unwrap();
            change(&mut file);
            EngineApp::of(file, PathBuf::from("app")).unwrap()
        };
        let (first, second) = (of(&|_| ()), of(&|f| f["body"]["screens"][0]["title"] = json!("My notes")));
        let engine = cx.update(|cx| boot(vec![first.clone()], &stores, cx));
        cx.update(|cx| open_app(&engine, &first.id, cx));
        let window = engine.borrow().running[0].window.unwrap();
        // The person is in another window.
        let other = cx.update(|cx| cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| gpui::Empty)).unwrap());
        other.update(cx, |_, window, _| window.activate_window()).unwrap();
        let ctx = engine.borrow().running[0].ctx.clone();
        assert!(!cx.update(|cx| add(&engine, vec![first.clone()], &stores, cx)), "the same package stays");
        assert!(Rc::ptr_eq(&engine.borrow().running[0].ctx, &ctx));
        assert_eq!(first.version, second.version, "whatever its version says");
        assert!(cx.update(|cx| add(&engine, vec![second.clone()], &stores, cx)));
        {
            let e = engine.borrow();
            assert_eq!(e.running.len(), 1);
            assert_eq!(e.running[0].ctx.runner.borrow().as_ref().unwrap().instance().package()["screens"][0]["title"], "My notes");
            assert_eq!(e.running[0].window, Some(window), "in the same window");
            assert!(window.downcast::<RunnerView>().is_some());
        }
        cx.run_until_parked();
        assert!(other.update(cx, |_, window, _| window.is_window_active()).unwrap(), "the focus stays");
        let broken = of(&|f| f["body"]["templates"] = json!({}));
        assert!(cx.update(|cx| add(&engine, vec![broken.clone()], &stores, cx)), "the old version does not write on");
        assert!(engine.borrow().running.is_empty());
        assert!(!cx.update(|cx| add(&engine, vec![broken.clone()], &stores, cx)), "refused once");
        assert!(cx.update(|cx| add(&engine, vec![second], &stores, cx)));
        assert!(cx.update(|cx| add(&engine, vec![broken], &stores, cx)), "published again: the other one stops");
        assert!(engine.borrow().running.is_empty());
        cx.update(|cx| shutdown(&engine, cx));
    }

    /// An action's `today` and the day a calendar marks are the
    /// zone's day, not UTC's: 25 hours apart, these two never agree.
    #[test]
    fn an_apps_day_is_its_zones() {
        let dir = tempfile::tempdir().unwrap();
        let mut file: Value = serde_json::from_str(SAMPLE).unwrap();
        file["body"]["actions"]["add_note"]["params"].as_array_mut().unwrap().push(json!({"name": "today", "type": "Date"}));
        file["body"]["actions"]["add_note"]["steps"][1]["fields"]["text"] = json!("string(today)");
        let app = EngineApp::of(file, PathBuf::from("app")).unwrap();
        let mut days = Vec::new();
        for hours in [14, -11] {
            let stores = Stores::open(dir.path().join(hours.to_string())).unwrap();
            let providers = Providers {
                host_kind: "ede".into(),
                platform: "linux".into(),
                locale: "en-US".into(),
                storage: stores.storage.clone(),
                blobs: stores.blobs.clone(),
                vault: Arc::new(eengine::MemoryVault::default()),
                capabilities: Vec::new(),
                identity: None,
                synced: None,
                extensions: Vec::new(),
                zone: Arc::new(move |_| hours * 60),
            };
            let config = RunnerConfig { id: app.id.clone(), name: app.name.clone(), version: app.version.clone(), network: NetworkPolicy::Any };
            let runner = Runner::boot(config, &app.file, providers, FormFactor::Wide).expect("boots");
            let day = || (chrono::Utc::now() + chrono::Duration::hours(hours.into())).format("%Y-%m-%d").to_string();
            let before = day();
            let planned = runner.plan("add_note", &json!({"text": "x"})).unwrap();
            let written = planned.writes[0]["data"]["text"].as_str().unwrap().to_string();
            assert!([before, day()].contains(&written), "{written} at {hours} h");
            assert_eq!((runner.zone())(0.0), hours * 60, "the screens' zone");
            assert_eq!(runner.records("records:Note?by=createdAt").unwrap()["month"]["today"], written.as_str(), "a calendar's");
            days.push(written);
        }
        assert_ne!(days[0], days[1]);
    }

    /// Notes was a format 6 package before: what a person wrote then (kind
    /// `note`, app `at.exponential.notes`) shows next to what they add now.
    #[test]
    fn the_sample_app_boots_on_the_engine_and_keeps_the_notes_of_format_6() {
        use eengine::providers::RecordStore as _;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.app.json"), SAMPLE).unwrap();
        let app = scan(dir.path()).remove(0);
        let stores = Stores::open(dir.path().join("data")).unwrap();
        let old = eengine::providers::RecordWrite::Upsert { id: "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0".into(), kind: "note".into(), data: json!({"text": "From before"}).as_object().cloned().unwrap(), create: true };
        stores.storage.write("at.exponential.notes", &eengine::providers::WriteBatch { write_id: "w1".into(), writes: vec![old], at: "2026-12-01T10:00:00.000Z".into() }, None).unwrap();
        let providers = Providers {
            host_kind: "ede".into(),
            platform: "linux".into(),
            locale: "en-US".into(),
            storage: stores.storage.clone(),
            blobs: stores.blobs.clone(),
            vault: Arc::new(eengine::MemoryVault::default()),
            capabilities: Vec::new(),
            identity: None,
            synced: None,
            extensions: Vec::new(),
            zone: local_zone(),
        };
        let config = RunnerConfig { id: app.id.clone(), name: app.name.clone(), version: app.version.clone(), network: NetworkPolicy::Any };
        let mut runner = Runner::boot(config, &app.file, providers, FormFactor::Wide).expect("boots");
        let paints = runner.launch(Vec::new());
        assert!(paints.iter().any(|p| matches!(p, eengine_runner::runner::Paint::Install(_))));
        assert_eq!(runner.instance().state().screen.as_deref(), Some("notes"));
        let widgets = eui_core::host::package_widgets(runner.instance().package());
        assert_eq!(widgets.iter().map(|w| (w.screen.as_str(), w.template.as_str(), w.size.as_str())).collect::<Vec<_>>(), [("notes", "tile", "s")]);
        assert_eq!(runner.plan("add_note", &json!({"text": ""})).unwrap_err(), "Write something first");
        let answer = runner.dispatch("actions_add_note", &json!({"text": "Buy milk"}));
        let eengine_runner::runner::Dispatch::Done(eengine::CallResult::Value(_)) = answer else { panic!("the write lands") };
        let notes = runner.records("records:Note").expect("a records source");
        assert_eq!(notes["rows"].as_array().unwrap().iter().map(|r| r["text"].as_str().unwrap()).collect::<Vec<_>>(), ["Buy milk", "From before"]);
        // An old note is still that note: a write changes it in place.
        let edit = runner.dispatch("records_upsert", &json!({"kind": "Note", "id": "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0", "data": {"text": "Edited"}}));
        assert!(matches!(edit, eengine_runner::runner::Dispatch::Done(eengine::CallResult::Value(_))));
        assert_eq!(runner.records("records:Note").unwrap()["count"], 2);
    }
}
