//! #VAPP-318: LOCAL APPS. Signed format 7 (App Express) packages installed
//! on this device from a file (New → App → Install from file…), never
//! synced (the server path arrives with the format 7 flag day, #VAPP-315).
//! An install is keyed by the envelope's `id` + its full `hash`
//! (`blake3:<hex>`, what `uses[].hash` pins).
//!
//! - **Check** ([`LocalApps::check`]): the envelope's refusals
//!   (`check_package_envelope` against this host's port kinds), its content
//!   address and Ed25519 signature (`verify_envelope`; unsigned is refused),
//!   and its `uses` pinned to installed packages.
//! - **Consent**: the sheet generated from the package's ports
//!   (`eengine::ports::consent_sheet`, genUI components only), painted by
//!   [`crate::local_app_screen`]; its answer becomes the grants.
//! - **Run**: every action through `eengine::express` (one transaction,
//!   rollback, the effects outbox, triggers, cross-app imports); `ui`
//!   effects land in the app's screen data. Triggers and the outbox run on
//!   [`LocalApps::tick`].
//!
//! Stored under `<data dir>/local-apps/<id>/`: `package.json` (the signed
//! envelope as installed), `grants.json` (the consent answer) and
//! `state.json` (the records, the JSON form).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eengine::express::{ExpressApp, RunContext, RunResult, UiEffect, UiHost};
use eengine::ports::broker::{consent_grants, consent_sheet, InstalledApp};
use eengine::ports::decl::PortDecl;
use eengine::ports::effects::{EffectEntry, EffectOutbox, MemoryEffectStore};
use eengine::ports::trigger::{Fire, TriggerRunner};
use eengine::ports::{PortError, PortRegistry};
use eengine::providers::BlobStore;
use eengine::stores::FsBlobStore;
use eengine_core::eval::State;
use eengine_core::run::{Invocation, Origin};
use eui_core::host::package7::{check_package_envelope, check_uses, verify_envelope, Verification, BUILTIN_PORT_KINDS, ENGINE_VERSION};
use serde_json::{json, Map, Value};

/// A local app's `Screen::AppRun` id: `local:<package id>` (server app ids
/// are uuids or slugs, never with a colon).
pub(crate) const PREFIX: &str = "local:";

pub(crate) fn screen_id(id: &str) -> String {
    format!("{PREFIX}{id}")
}

/// The package id of a `local:<id>` app id.
pub(crate) fn package_id(app: &str) -> Option<&str> {
    app.strip_prefix(PREFIX)
}

/// A checked package not installed yet (its consent is pending).
#[derive(Clone, Debug)]
pub(crate) struct Candidate {
    pub(crate) env: Value,
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) hash: String,
    /// The signer's Ed25519 key (base64url).
    pub(crate) signer: String,
}

/// What a run answered, for the screen.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ran {
    Committed,
    /// Rolled back or refused: the package's message, else the code.
    Failed { code: String, message: Option<String> },
}

struct Installed {
    env: Value,
    hash: String,
    app: ExpressApp,
    state: State,
}

/// The screens' data: `ui.setSurface` writes, toasts queue for the window.
#[derive(Default)]
struct Surfaces {
    data: Mutex<BTreeMap<String, Value>>,
    toasts: Mutex<Vec<(String, String, String)>>,
}

impl UiHost for Surfaces {
    fn apply(&self, app: &str, effect: &UiEffect) {
        match effect.op.as_str() {
            "setSurface" => {
                let path = effect.args["path"].as_str().unwrap_or("/");
                let mut data = self.data.lock().unwrap();
                set_path(data.entry(app.to_string()).or_insert_with(|| json!({})), path, effect.args["value"].clone());
            }
            "toast" => self.toasts.lock().unwrap().push((
                app.to_string(),
                effect.args["message"].as_str().unwrap_or_default().to_string(),
                effect.args["tone"].as_str().unwrap_or("info").to_string(),
            )),
            _ => {}
        }
    }
}

/// Set `value` at the JSON pointer `path` (objects made on the way).
pub(crate) fn set_path(root: &mut Value, path: &str, value: Value) {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let Some((last, head)) = parts.split_last() else {
        *root = value;
        return;
    };
    let mut cur = root;
    for p in head {
        if !cur.is_object() {
            *cur = json!({});
        }
        cur = cur.as_object_mut().expect("object").entry(p.to_string()).or_insert_with(|| json!({}));
    }
    if !cur.is_object() {
        *cur = json!({});
    }
    cur.as_object_mut().expect("object").insert(last.to_string(), value);
}

/// The device's local app runtime.
pub(crate) struct Runtime {
    dir: PathBuf,
    registry: PortRegistry,
    blobs: FsBlobStore,
    outbox: EffectOutbox,
    triggers: Mutex<TriggerRunner>,
    apps: BTreeMap<String, Installed>,
    pending: BTreeMap<String, Candidate>,
    surfaces: Surfaces,
    device: String,
    rand: u64,
    /// Ports that live as long as the runtime (the sample's mail server).
    _keep: Vec<Box<dyn std::any::Any + Send>>,
}

fn ed25519(key: &[u8], msg: &[u8], sig: &[u8]) -> bool {
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(msg, sig).is_ok()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl Runtime {
    /// A runtime over `dir` with this host's ports; loads what is installed.
    pub(crate) fn new(dir: PathBuf, registry: PortRegistry, keep: Vec<Box<dyn std::any::Any + Send>>) -> Runtime {
        let device = std::fs::read_to_string(dir.join("device")).ok().map(|d| d.trim().to_string()).filter(|d| !d.is_empty()).unwrap_or_else(|| {
            let id = uuid::Uuid::new_v4().to_string();
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join("device"), &id);
            id
        });
        let mut rt = Runtime {
            blobs: FsBlobStore::new(dir.join("files")),
            dir,
            registry,
            outbox: EffectOutbox::new(Arc::new(MemoryEffectStore::default())),
            triggers: Mutex::new(TriggerRunner::new(chrono_offset_minutes())),
            apps: BTreeMap::new(),
            pending: BTreeMap::new(),
            surfaces: Surfaces::default(),
            device,
            rand: 0,
            _keep: keep,
        };
        rt.load_installed();
        rt
    }

    fn load_installed(&mut self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        let mut found: Vec<(String, Value, Value, Value)> = Vec::new();
        for e in entries.flatten() {
            let path = e.path();
            let read = |name: &str| std::fs::read_to_string(path.join(name)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
            let (Some(env), Some(answers)) = (read("package.json"), read("grants.json")) else { continue };
            let id = env["id"].as_str().unwrap_or_default().to_string();
            found.push((id, env, answers, read("state.json").unwrap_or(Value::Null)));
        }
        // dependencies first: an app's imports must be loaded before it
        found.sort_by_key(|(_, env, _, _)| env["uses"].as_array().map_or(0, Vec::len));
        for (id, env, answers, state) in found {
            if let Err(e) = self.activate(&env, answers, Some(&state)) {
                log::warn!("[local-apps] {id} does not load: {e}");
            }
        }
    }

    fn installed_apps(&self) -> Vec<InstalledApp> {
        self.apps
            .iter()
            .map(|(id, a)| InstalledApp {
                id: id.clone(),
                hash: a.hash.clone(),
                records: a.env["body"]["records"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default(),
                actions: a.env["body"]["actions"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default(),
                imports: a.app.decls.iter().filter_map(|d| d.target.as_ref().map(|t| t.id.clone())).collect(),
            })
            .collect()
    }

    /// This host's port kinds as the envelope check reads them.
    fn kinds(&self) -> Vec<String> {
        let mut k = self.registry.kinds();
        k.extend(BUILTIN_PORT_KINDS.iter().map(|s| s.to_string()));
        k
    }

    /// Check a package file: envelope, address, signature, pinned uses.
    pub(crate) fn check(&self, text: &str) -> Result<Candidate, String> {
        let env: Value = serde_json::from_str(text).map_err(|e| format!("not a package: {e}"))?;
        check_package_envelope(&env, Some(&self.kinds()), ENGINE_VERSION).map_err(|r| match r.detail {
            Some(d) => format!("{}: {d}", r.code),
            None => r.code,
        })?;
        let (signer, hash) = match verify_envelope(&env, None, false, &ed25519) {
            Verification::Valid { key, hash } => (key, hash),
            Verification::Unsigned { .. } => return Err("unsigned".into()),
            Verification::Invalid { code, detail } => return Err(detail.map_or(code.clone(), |d| format!("{code}: {d}"))),
        };
        let installed: Vec<Value> = self.apps.iter().map(|(id, a)| json!({"kind": "app", "id": id, "packageVersion": a.env["packageVersion"], "hash": a.hash})).collect();
        check_uses(env["uses"].as_array().map_or(&[][..], Vec::as_slice), &installed).map_err(|r| match r.detail {
            Some(d) => format!("{}: {d}", r.code),
            None => r.code,
        })?;
        let id = env["id"].as_str().unwrap_or_default().to_string();
        let name = env["name"].as_str().unwrap_or(&id).to_string();
        Ok(Candidate { env, id, name, hash, signer })
    }

    /// Hold a checked package for its consent sheet.
    pub(crate) fn hold(&mut self, candidate: Candidate) {
        self.pending.insert(candidate.id.clone(), candidate);
    }

    pub(crate) fn drop_pending(&mut self, id: &str) {
        self.pending.remove(id);
    }

    /// The consent sheet of a held package (components + data): the sheet
    /// generated from its ports, led by who signed it (key, version, address).
    pub(crate) fn consent(&self, id: &str) -> Option<(Vec<Value>, Value)> {
        let c = self.pending.get(id)?;
        let (mut components, mut data) = consent_sheet(&c.name, &PortDecl::of_body(&c.env["body"]), &self.registry);
        if let Some(children) = components.first_mut().and_then(|root| root["children"].as_array_mut()) {
            children.insert(0, json!("signer"));
        }
        components.push(json!({"id": "signer", "component": "Row", "icon": "shield-check", "title": {"@path": "/package/signed"},
            "subtitle": {"@path": "/package/hash"}, "meta": {"@path": "/package/version"}}));
        let short = |s: &str, n: usize| s.chars().take(n).collect::<String>();
        data["package"] = json!({
            "signed": format!("Signed · ed25519:{}…", short(&c.signer, 12)),
            "hash": format!("{}…", short(&c.hash, 23)),
            "version": c.env["packageVersion"],
        });
        Some((components, data))
    }

    /// Install a held package under the consent answer (`{binding: bool}`).
    pub(crate) fn install(&mut self, id: &str, answers: &Value) -> Result<(), String> {
        let c = self.pending.get(id).cloned().ok_or("nothing to install")?;
        self.activate(&c.env, answers.clone(), None)?;
        let dir = self.dir.join(id);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("package.json"), serde_json::to_string_pretty(&c.env).unwrap_or_default()).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("grants.json"), answers.to_string()).map_err(|e| e.to_string())?;
        self.pending.remove(id);
        self.save(id);
        Ok(())
    }

    fn activate(&mut self, env: &Value, answers: Value, state: Option<&Value>) -> Result<(), String> {
        let id = env["id"].as_str().unwrap_or_default().to_string();
        let grants = consent_grants(&PortDecl::of_body(&env["body"]), &answers);
        let app = ExpressApp::load(&id, &env["body"], &self.registry, &self.installed_apps(), grants)
            .map_err(|issues| issues.iter().map(|i| format!("{} {}", i.code, i.path)).collect::<Vec<_>>().join("; "))?;
        let state = match state.filter(|s| !s.is_null()) {
            Some(s) => eengine_core::packtest::state_from_json(s, &app.body, &app.kinds)?,
            None => State::default(),
        };
        self.triggers.lock().unwrap().remove(&id);
        app.arm(&mut self.triggers.lock().unwrap(), now_ms())?;
        let hash = env["hash"].as_str().unwrap_or_default().to_string();
        let _ = answers;
        self.apps.insert(id, Installed { env: env.clone(), hash, app, state });
        Ok(())
    }

    fn save(&self, id: &str) {
        let Some(a) = self.apps.get(id) else { return };
        let state = eengine_core::packtest::state_json(&a.state);
        if let Err(e) = std::fs::write(self.dir.join(id).join("state.json"), state.to_string()) {
            log::warn!("[local-apps] {id}: state not saved: {e}");
        }
    }

    /// Installed apps: (id, name), by name.
    pub(crate) fn list(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = self.apps.iter().map(|(id, a)| (id.clone(), a.env["name"].as_str().unwrap_or(id).to_string())).collect();
        out.sort_by(|a, b| a.1.cmp(&b.1));
        out
    }

    pub(crate) fn name(&self, id: &str) -> Option<String> {
        self.apps.get(id).map(|a| &a.env).or_else(|| self.pending.get(id).map(|c| &c.env)).and_then(|e| e["name"].as_str().map(str::to_string))
    }

    pub(crate) fn is_installed(&self, id: &str) -> bool {
        self.apps.contains_key(id)
    }

    /// The app's main screen: its first template's components and data,
    /// the data merged with what `ui.setSurface` wrote.
    pub(crate) fn screen(&self, id: &str) -> Option<(Vec<Value>, Value)> {
        let a = self.apps.get(id)?;
        let body = &a.env["body"];
        let template = body["screens"].get(0).and_then(|s| s["template"].as_str()).unwrap_or("main");
        let t = &body["templates"][template];
        let components = t["components"].as_array()?.clone();
        let mut data = t.get("data").cloned().unwrap_or_else(|| json!({}));
        if let Some(Value::Object(written)) = self.surfaces.data.lock().unwrap().get(id) {
            for (k, v) in written {
                set_path(&mut data, &format!("/{k}"), v.clone());
            }
        }
        Some((components, data))
    }

    /// The toasts `ui.toast` queued, oldest first (drained).
    pub(crate) fn take_toasts(&self) -> Vec<(String, String, String)> {
        std::mem::take(&mut *self.surfaces.toasts.lock().unwrap())
    }

    /// The action `name`'s params of type `File` that `args` lacks (the
    /// screen asks the person for a file).
    pub(crate) fn missing_files(&self, id: &str, action: &str, args: &Map<String, Value>) -> Vec<String> {
        let Some(a) = self.apps.get(id) else { return Vec::new() };
        a.env["body"]["actions"][action]["params"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["type"] == "File" && !args.contains_key(p["name"].as_str().unwrap_or_default()))
            .filter_map(|p| p["name"].as_str().map(str::to_string))
            .collect()
    }

    /// Store a picked file for app `id`; answers its `File` value.
    pub(crate) fn file(&self, id: &str, path: &Path) -> Result<Value, String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
        let mime = match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("pdf") => "application/pdf",
            Some("xml") => "application/xml",
            Some("csv") => "text/csv",
            Some("json") => "application/json",
            _ => "application/octet-stream",
        };
        let hash = self.blobs.put_content(id, &name, mime, &bytes).map_err(|f| f.message)?;
        Ok(json!({"hash": hash, "name": name, "mime": mime, "size": bytes.len()}))
    }

    fn next_rand(&mut self) -> [u8; 32] {
        self.rand += 1;
        *blake3::hash(format!("{}:{}:{}", self.device, now_ms(), self.rand).as_bytes()).as_bytes()
    }

    /// Run one action, then what its commit fired, then the due effects.
    pub(crate) fn run(&mut self, id: &str, action: &str, args: Map<String, Value>, origin: Origin) -> Ran {
        let rand = self.next_rand();
        let inv = Invocation { action: action.into(), args, origin, now: now_ms(), rand, device: self.device.clone(), fuel: None };
        let (ran, fires) = self.invoke(id, inv);
        self.fire(fires);
        self.run_effects();
        ran
    }

    /// The screen opened: `event("screen.open")`.
    pub(crate) fn open(&mut self, id: &str) {
        let fires = self.triggers.lock().unwrap().event(id, "screen.open", &json!({}), now_ms());
        self.fire(fires);
    }

    /// Due schedules and effects (the window's timer).
    pub(crate) fn tick(&mut self) {
        let fires = self.triggers.lock().unwrap().tick(now_ms());
        self.fire(fires);
        self.run_effects();
    }

    fn fire(&mut self, mut queue: Vec<Fire>) {
        let mut guard = 0;
        while !queue.is_empty() && guard < 64 {
            guard += 1;
            let f = queue.remove(0);
            let rand = self.next_rand();
            let device = self.device.clone();
            let Some(inv) = self.apps.get(&f.app).and_then(|a| a.app.invocation_for(&f, rand, &device)) else { continue };
            let (ran, more) = self.invoke(&f.app, inv);
            if let Ran::Failed { code, message } = ran {
                log::info!("[local-apps] {} {} from {}: {code} {message:?}", f.app, f.action, f.kind);
            }
            queue.extend(more);
        }
    }

    fn invoke(&mut self, id: &str, inv: Invocation) -> (Ran, Vec<Fire>) {
        let Some(me) = self.apps.get(id) else { return (Ran::Failed { code: "notInstalled".into(), message: None }, Vec::new()) };
        let mut imports = BTreeMap::new();
        let mut targets = BTreeMap::new();
        for d in me.app.decls.iter().filter(|d| d.is_app()) {
            if let Some(t) = d.target.as_ref() {
                targets.insert(d.name.clone(), t.id.clone());
                if let Some(a) = self.apps.get(&t.id) {
                    imports.insert(d.name.clone(), (&a.app, &a.state));
                }
            }
        }
        let cx = RunContext { registry: &self.registry, blobs: Some(&self.blobs), outbox: Some(&self.outbox), triggers: Some(&self.triggers), ui: Some(&self.surfaces) };
        let result = me.app.run(&cx, &me.state, &imports, &inv);
        match result {
            RunResult::Committed { state, imported, fires, .. } => {
                let mut fires = fires;
                self.apps.get_mut(id).expect("installed").state = state;
                self.save(id);
                for (binding, side) in imported {
                    if let Some(t) = targets.get(&binding).cloned() {
                        if let Some(a) = self.apps.get_mut(&t) {
                            a.state = side.state;
                            fires.extend(side.fires);
                        }
                        self.save(&t);
                    }
                }
                (Ran::Committed, fires)
            }
            RunResult::RolledBack { code, message, .. } | RunResult::Refused { code, message, .. } => (Ran::Failed { code, message }, Vec::new()),
        }
    }

    fn run_effects(&self) {
        let resolve = |e: &EffectEntry| match self.apps.get(&e.app) {
            Some(a) => a.app.resolve(&self.registry, e),
            None => Err(PortError::denied("noApp")),
        };
        self.outbox.run_due(now_ms(), &resolve, Some(&self.blobs));
    }

    /// The capture hook's script for `id`: its steps run in order; a string
    /// arg `$new:<Kind>` names the id the script's latest step inserted of
    /// that kind. Answers each step's outcome.
    pub(crate) fn run_script(&mut self, id: &str, steps: &[Value]) -> Vec<Ran> {
        let mut newest: BTreeMap<String, String> = BTreeMap::new();
        let mut out = Vec::new();
        for step in steps.iter().filter(|s| s["app"].as_str().unwrap_or(id) == id) {
            let Some(action) = step["action"].as_str() else { continue };
            let mut args = step["args"].as_object().cloned().unwrap_or_default();
            for v in args.values_mut() {
                if let Some(kind) = v.as_str().and_then(|s| s.strip_prefix("$new:")) {
                    if let Some(found) = newest.get(kind) {
                        *v = Value::String(found.clone());
                    }
                }
            }
            let before = self.apps.get(id).map(|a| eengine_core::packtest::state_json(&a.state)).unwrap_or_default();
            out.push(self.run(id, action, args, Origin::Gesture));
            let after = self.apps.get(id).map(|a| eengine_core::packtest::state_json(&a.state)).unwrap_or_default();
            for (kind, rows) in after.as_object().into_iter().flatten() {
                for row in rows.as_array().into_iter().flatten() {
                    let rid = row["id"].as_str().unwrap_or_default();
                    let existed = before[kind].as_array().is_some_and(|r| r.iter().any(|b| b["id"] == rid));
                    if !existed {
                        newest.insert(kind.clone(), rid.to_string());
                    }
                }
            }
        }
        out
    }
}

fn chrono_offset_minutes() -> i32 {
    chrono::Local::now().offset().local_minus_utc() / 60
}

/// The global handle the views share (the runtime itself is not `Sync`-free
/// of I/O: calls that reach ports run off the main thread).
#[derive(Clone)]
pub(crate) struct LocalApps(pub(crate) Arc<Mutex<Runtime>>);

impl gpui::Global for LocalApps {}

impl LocalApps {
    pub(crate) fn global(cx: &gpui::App) -> Option<LocalApps> {
        cx.try_global::<LocalApps>().cloned()
    }

    /// Set up the device's runtime (once, at start).
    pub(crate) fn init(cx: &mut gpui::App) {
        let Some(dir) = crate::window_size::app_data_dir().map(|d| d.join("local-apps")) else { return };
        let (registry, keep) = host_ports(&dir);
        let mut rt = Runtime::new(dir, registry, keep);
        dev_seed(&mut rt);
        cx.set_global(LocalApps(Arc::new(Mutex::new(rt))));
    }
}

/// Capture hooks (packages/shots, `desktop-env.md`): `EXP_DEV_LOCAL_APP_FILE`
/// = package files (comma-separated) checked and held for consent;
/// `EXP_DEV_LOCAL_APP_ALLOW=1` installs them with every port granted.
fn dev_seed(rt: &mut Runtime) {
    let Ok(files) = std::env::var("EXP_DEV_LOCAL_APP_FILE") else { return };
    let allow = std::env::var("EXP_DEV_LOCAL_APP_ALLOW").is_ok_and(|v| v == "1");
    for path in files.split(',').filter(|p| !p.trim().is_empty()) {
        let checked = std::fs::read_to_string(path.trim()).map_err(|e| e.to_string()).and_then(|t| rt.check(&t));
        match checked {
            Ok(c) => {
                let id = c.id.clone();
                if rt.is_installed(&id) {
                    continue;
                }
                let all: Map<String, Value> = PortDecl::of_body(&c.env["body"]).iter().map(|d| (d.name.clone(), Value::Bool(true))).collect();
                rt.hold(c);
                if allow {
                    if let Err(e) = rt.install(&id, &Value::Object(all)) {
                        log::warn!("[local-apps] dev install {id}: {e}");
                    }
                }
            }
            Err(e) => log::warn!("[local-apps] dev file {path}: {e}"),
        }
    }
}

/// `EXP_DEV_LOCAL_APP_SCRIPT`: a JSON file `[{app?, action, args}]` the
/// app's screen runs once when it opens (capture states, a rollback's toast).
pub(crate) fn dev_script() -> Option<Vec<Value>> {
    let path = std::env::var("EXP_DEV_LOCAL_APP_SCRIPT").ok()?;
    serde_json::from_str::<Value>(&std::fs::read_to_string(path).ok()?).ok()?.as_array().cloned()
}

/// This desktop's ports: the Engine's `files` (a folder per app under
/// `<dir>/folders`), plus, in a build with the `erechner-sample` feature,
/// erechner's TEST ports (#VAPP-318: invoice/pdf/archive stubs, mail to an
/// in-process IMAP/SMTP test server, storage to a folder, a recorded Shopify).
fn host_ports(dir: &Path) -> (PortRegistry, Vec<Box<dyn std::any::Any + Send>>) {
    #[cfg(feature = "erechner-sample")]
    {
        match sample_ports(dir) {
            Ok(got) => return got,
            Err(e) => log::warn!("[local-apps] the erechner sample ports did not start: {e}"),
        }
    }
    let mut registry = PortRegistry::new();
    let files = Arc::new(eengine::ports::builtin::FilesPort::new());
    let _ = registry.register(files);
    let _ = dir;
    (registry, Vec::new())
}

#[cfg(feature = "erechner-sample")]
fn sample_ports(dir: &Path) -> std::io::Result<(PortRegistry, Vec<Box<dyn std::any::Any + Send>>)> {
    use erechner_sample::mail::Account;
    let server = erechner_sample::mailserver::TestMailServer::start("erechner", "test-password")?;
    let ports = erechner_sample::test_ports(server.imap, server.smtp, dir.join("nas"));
    for (name, address) in [("Rechnungseingang", "eingang@erechner.test"), ("Versand", "rechnung@erechner.test")] {
        ports.mail.set_account(name, Account { user: "erechner".into(), password: "test-password".into(), address: address.into() });
    }
    let datev = dir.join("folders/rechnungen/out");
    std::fs::create_dir_all(&datev)?;
    ports.files.set_folder("rechnungen", "out", datev);
    // A supplier's e-invoice waits in the test inbox.
    let xml = include_bytes!("../../../../../samples/apps/erechner/fixtures/incoming-L-77.xml");
    server.deliver(
        "INBOX",
        &erechner_sample::mime::write(&erechner_sample::mime::Mail {
            from: "rechnung@lieferant.example".into(),
            to: "eingang@erechner.test".into(),
            subject: "Rechnung L-77".into(),
            message_id: "<l77@lieferant.example>".into(),
            body: "Anbei unsere Rechnung.".into(),
            attachments: vec![erechner_sample::mime::Attachment { name: "L-77.xml".into(), mime: "application/xml".into(), bytes: xml.to_vec() }],
        }),
    );
    Ok((ports.registry, vec![Box::new(server)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_path_makes_objects_on_the_way() {
        let mut v = json!({"a": 1});
        set_path(&mut v, "/b/c", json!([1]));
        set_path(&mut v, "/a", json!(2));
        assert_eq!(v, json!({"a": 2, "b": {"c": [1]}}));
    }

    #[test]
    fn local_ids_round_trip() {
        assert_eq!(package_id(&screen_id("rechnungen")), Some("rechnungen"));
        assert_eq!(package_id("a1b2"), None);
    }

    #[test]
    fn an_unsigned_or_unknown_kind_package_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let rt = Runtime::new(dir.path().to_path_buf(), PortRegistry::new(), Vec::new());
        assert!(rt.check("{}").is_err());
        let env = json!({"format": "exponential-app", "version": 7, "kind": "app", "id": "notes", "packageVersion": "1.0.0", "engine": 1, "name": "Notes", "body": {}});
        assert_eq!(rt.check(&env.to_string()).unwrap_err(), "unsigned");
    }
}
