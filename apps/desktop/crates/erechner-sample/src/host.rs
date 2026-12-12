//! A whole test host for the erechner packages: erechner's test ports
//! registered through the port SDK, a content-addressed blob store, the
//! local mail server, the Engine's effects outbox and trigger runner, and
//! the installed apps with their states, all driven through
//! `eengine::express` (#VAPP-313 part 3). The tests use it end to end; it
//! is what the desktop app's "Install from file" does with its own stores.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eengine::express::{ExpressApp, RunContext, RunResult};
use eengine::ports::broker::{consent_grants, InstalledApp, LoadIssue};
use eengine::ports::decl::PortDecl;
use eengine::ports::inbound::{hooks_of, route, InboundRequest, Install, Refusal};
use eengine::ports::effects::{EffectEntry, EffectOutbox, MemoryEffectStore};
use eengine::ports::trigger::{Fire, TriggerRunner};
use eengine::providers::BlobStore;
use eengine_core::eval::State;
use eengine_core::run::{Invocation, Origin};
use serde_json::{json, Value};

use crate::blobs::put_file;
use eengine::stores::FsBlobStore;
use crate::mail::Account;
use crate::mailserver::TestMailServer;
use crate::{package_hash, test_ports, TestPorts};

pub const DEVICE: &str = "erechner-test";

pub struct Installed {
    pub ir: Value,
    pub hash: String,
    pub app: ExpressApp,
    pub state: State,
}

pub struct SampleHost {
    pub root: PathBuf,
    pub blobs: FsBlobStore,
    pub mail: TestMailServer,
    pub ports: TestPorts,
    pub outbox: EffectOutbox,
    pub triggers: Mutex<TriggerRunner>,
    pub apps: BTreeMap<String, Installed>,
    /// The screens' surface (`ui` effects).
    pub ui: crate::ui::UiSurface,
    rand: u64,
}

impl SampleHost {
    /// A host under `root` (blobs, the backup target, the picked DATEV folder).
    pub fn new(root: &Path) -> std::io::Result<SampleHost> {
        let mail = TestMailServer::start("erechner", "test-password")?;
        let ports = test_ports(mail.imap, mail.smtp, root.join("nas"));
        for (name, address) in [("Rechnungseingang", "eingang@erechner.test"), ("Versand", "rechnung@erechner.test")] {
            ports.mail.set_account(name, Account { user: "erechner".into(), password: "test-password".into(), address: address.into() });
        }
        std::fs::create_dir_all(root.join("datev"))?;
        ports.files.set_folder("rechnungen", "out", root.join("datev"));
        Ok(SampleHost {
            root: root.to_path_buf(),
            blobs: FsBlobStore::new(root.join("blobs")),
            mail,
            ports,
            outbox: EffectOutbox::new(Arc::new(MemoryEffectStore::default())),
            triggers: Mutex::new(TriggerRunner::new(60)),
            apps: BTreeMap::new(),
            ui: Default::default(),
            rand: 0,
        })
    }

    fn installed_list(&self) -> Vec<InstalledApp> {
        self.apps
            .iter()
            .map(|(id, a)| InstalledApp {
                id: id.clone(),
                hash: a.hash.clone(),
                records: a.ir["body"]["records"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default(),
                actions: a.ir["body"]["actions"].as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default(),
                imports: a.app.decls.iter().filter_map(|d| d.target.as_ref().map(|t| t.id.clone())).collect(),
            })
            .collect()
    }

    /// Install a compiled package with the consent answers (`{binding: true}`), arming its triggers.
    pub fn install(&mut self, ir: &Value, answers: &Value, now_ms: i64) -> Result<(), Vec<LoadIssue>> {
        let id = ir["id"].as_str().unwrap_or_default().to_string();
        let decls = PortDecl::of_body(&ir["body"]);
        let grants = consent_grants(&decls, answers);
        let app = ExpressApp::load(&id, &ir["body"], &self.ports.registry, &self.installed_list(), grants)?;
        app.arm(&mut self.triggers.lock().unwrap(), now_ms).map_err(|e| vec![LoadIssue { code: "trigger".into(), path: e, detail: String::new() }])?;
        self.apps.insert(id, Installed { ir: ir.clone(), hash: package_hash(ir), app, state: State::default() });
        Ok(())
    }

    /// Every port granted as declared.
    pub fn all(ir: &Value) -> Value {
        Value::Object(PortDecl::of_body(&ir["body"]).iter().map(|d| (d.name.clone(), json!(true))).collect())
    }

    fn next_rand(&mut self) -> [u8; 32] {
        self.rand += 1;
        let mut r = [0u8; 32];
        r[..8].copy_from_slice(&self.rand.to_be_bytes());
        r
    }

    /// Run one invocation; a commit replaces the app's (and each import's) state.
    pub fn run(&mut self, app: &str, action: &str, args: Value, origin: Origin, now_ms: i64) -> RunResult {
        let inv = Invocation { action: action.into(), args: args.as_object().cloned().unwrap_or_default(), origin, now: now_ms, rand: self.next_rand(), device: DEVICE.into(), fuel: None };
        self.invoke(app, inv)
    }

    pub fn invoke(&mut self, app: &str, inv: Invocation) -> RunResult {
        let me = &self.apps[app];
        let mut imports = BTreeMap::new();
        for d in me.app.decls.iter().filter(|d| d.is_app()) {
            if let Some(t) = d.target.as_ref().and_then(|t| self.apps.get(&t.id)) {
                imports.insert(d.name.clone(), (&t.app, &t.state));
            }
        }
        let cx = RunContext { registry: &self.ports.registry, blobs: Some(&self.blobs), outbox: Some(&self.outbox), triggers: Some(&self.triggers), ui: Some(&self.ui) };
        let result = me.app.run(&cx, &me.state, &imports, &inv);
        if let RunResult::Committed { state, imported, .. } = &result {
            let targets: BTreeMap<String, String> = me.app.decls.iter().filter_map(|d| d.target.as_ref().map(|t| (d.name.clone(), t.id.clone()))).collect();
            self.apps.get_mut(app).unwrap().state = state.clone();
            for (binding, side) in imported {
                if let Some(a) = targets.get(binding).and_then(|id| self.apps.get_mut(id)) {
                    a.state = side.state.clone();
                }
            }
        }
        result
    }

    /// Run the fires (origin `trigger`), and what their commits fire in turn.
    pub fn fire(&mut self, fires: Vec<Fire>) -> Vec<(Fire, RunResult)> {
        let mut out = Vec::new();
        let mut queue = fires;
        while let Some(f) = (!queue.is_empty()).then(|| queue.remove(0)) {
            let rand = self.next_rand();
            let Some(inv) = self.apps.get(&f.app).and_then(|a| a.app.invocation_for(&f, rand, DEVICE)) else { continue };
            let r = self.invoke(&f.app, inv);
            if let RunResult::Committed { fires, .. } = &r {
                queue.extend(fires.clone());
            }
            out.push((f, r));
        }
        out
    }

    /// #VAPP-325: one inbound webhook request, as the desktop's listener
    /// hands it over: routed under the installs' `tokens` to a GRANTED
    /// webhook port, its HMAC checked against `secret`, then that binding's
    /// triggers fired (and what their commits fire in turn).
    pub fn deliver(&mut self, tokens: &BTreeMap<String, String>, secret: &dyn Fn(&str, &str) -> Option<String>, req: &InboundRequest, now_ms: i64) -> Result<Vec<(Fire, RunResult)>, Refusal> {
        let installs: Vec<Install> = self
            .apps
            .iter()
            .filter_map(|(id, a)| Some(Install { app: id.clone(), token: tokens.get(id)?.clone(), hooks: hooks_of(&a.app.decls, &a.app.grants) }))
            .collect();
        let d = route(&installs, req, secret)?;
        let fires = self.triggers.lock().unwrap().webhook(&d.app, &d.binding, &d.payload, now_ms);
        Ok(self.fire(fires))
    }

    /// The schedule triggers due at `now_ms`.
    pub fn tick(&mut self, now_ms: i64) -> Vec<(Fire, RunResult)> {
        let fires = self.triggers.lock().unwrap().tick(now_ms);
        self.fire(fires)
    }

    /// Release every due outbox entry through its app's grants.
    pub fn run_effects(&self, now_ms: i64) -> Vec<String> {
        let resolve = |e: &EffectEntry| match self.apps.get(&e.app) {
            Some(a) => a.app.resolve(&self.ports.registry, e),
            None => Err(eengine::ports::PortError::denied("noApp")),
        };
        self.outbox.run_due(now_ms, &resolve, Some(&self.blobs))
    }

    /// Store bytes as a file of `app` (the person dropped it in).
    pub fn file(&self, app: &str, name: &str, mime: &str, bytes: &[u8]) -> Value {
        put_file(&self.blobs, app, name, mime, bytes).expect("blob")
    }

    pub fn bytes(&self, app: &str, file: &Value) -> Option<Vec<u8>> {
        self.blobs.get(app, file["hash"].as_str()?).ok().flatten()
    }

    /// The rows of a kind in the JSON form, by id order.
    pub fn rows(&self, app: &str, kind: &str) -> Vec<Value> {
        match eengine_core::packtest::state_json(&self.apps[app].state).get(kind) {
            Some(Value::Array(a)) => a.clone(),
            _ => Vec::new(),
        }
    }
}
