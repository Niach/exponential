//! #VAPP-313 part 3: the host driver of an App Express (format 7) app. It
//! wraps the pure core (`eengine-core`, #VAPP-312) with the host's duties
//! (docs/spec/apps.md A6, A7; ports.json `expressCases`):
//!
//! - **Load** ([`ExpressApp::load`]): the host check (registered kinds,
//!   scope values, `app` targets; [`crate::ports::broker::host_check`]),
//!   then the core's checker with this host's `portKinds`, the install's
//!   grants and the installed targets. Actions the core disables (an
//!   optional port without a grant) never run and never trigger.
//! - **Each call** ([`ExpressApp::run`]): the core answers `read` and
//!   `reserve` ops through [`PortHost`]; every call goes through
//!   [`port_decide`] (declared, granted, inside the effective scope) before
//!   the port sees it; `reserve` ops run with the transaction's id.
//! - **Commit**: the prepared reservations commit, the blobs are stored
//!   (their `File` hashes in the outbox args become the store's handles),
//!   the outbox entries are released to the [`EffectOutbox`] under the
//!   core's keys, and the record changes hit the `record` triggers.
//!   **Rollback**: every prepared reservation aborts; nothing is released.
//! - **Effects** ([`ExpressApp::resolve`]): when the outbox runs an entry,
//!   the call is decided again (a revoked grant answers `denied`).
//! - **Triggers** ([`ExpressApp::arm`]): the app's `on` clauses are armed at
//!   install; a [`Fire`] becomes an [`Invocation`] with origin `trigger`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use eengine_core::check::{check, Grant, Installed as CoreInstalled, LoadContext, UseEntry, Verdict};
use eengine_core::eval::State;
use eengine_core::ir::{builtin_kinds, parse_body, parse_port_kinds, Body, OpClass as CoreClass, PortKind};
use eengine_core::run::{run, Invocation, Origin, Outcome, PortHost};
use eengine_core::value::hex;
use serde_json::{json, Map, Value};

use crate::broker::VerdictKind;
use crate::ports::broker::{effective_scope, engine_kind, host_check, port_decide, Installed, LoadIssue, PortGrants};
use crate::ports::decl::PortDecl;
use crate::ports::effects::{EffectEntry, EffectOutbox, PendingEffect};
use crate::ports::port::{Port, PortContext, PortError, PortErrorCode, PortRegistry};
use crate::ports::trigger::{Fire, TriggerRunner};
use crate::providers::BlobStore;

/// A loaded format 7 app on this host.
pub struct ExpressApp {
    pub id: String,
    pub body_json: Value,
    pub body: Body,
    pub kinds: BTreeMap<String, PortKind>,
    pub decls: Vec<PortDecl>,
    pub grants: PortGrants,
    /// Actions the checker disabled (sorted): they never run nor trigger.
    pub disabled: Vec<String>,
    /// The checker's warnings (`unusedPort`, `labelFlow`, …).
    pub warnings: Vec<LoadIssue>,
}

/// What one run answers.
#[derive(Debug, Clone, PartialEq)]
pub enum RunResult {
    Committed {
        state: State,
        /// The transition log's roots (hex).
        pre_root: String,
        post_root: String,
        /// The released outbox keys, in step order.
        outbox: Vec<String>,
        /// What the commit's record changes fired.
        fires: Vec<Fire>,
    },
    Refused { code: String, message: Option<String>, path: Option<String> },
    RolledBack { code: String, message: Option<String>, path: Option<String> },
}

fn issue(code: &str, path: &str) -> LoadIssue {
    LoadIssue { code: code.into(), path: path.into(), detail: String::new() }
}

/// This host's kinds as the core reads them: the engine's built-ins plus the registry's.
pub fn host_kinds(registry: &PortRegistry) -> Result<BTreeMap<String, PortKind>, LoadIssue> {
    let mut kinds = builtin_kinds();
    let registered = parse_port_kinds(&Value::Object(registry.port_kinds())).map_err(|e| LoadIssue { code: "portKindInvalid".into(), path: e.path.clone(), detail: String::new() })?;
    kinds.extend(registered);
    Ok(kinds)
}

impl ExpressApp {
    /// Load `body` (the IR) as app `id` under `grants`. `Err` = why it
    /// cannot load here: the host check's issues, an IR error, or the
    /// checker's errors and refusals (code + path).
    pub fn load(id: &str, body_json: &Value, registry: &PortRegistry, installed: &dyn Installed, grants: PortGrants) -> Result<ExpressApp, Vec<LoadIssue>> {
        let decls = PortDecl::of_body(body_json);
        let issues = host_check(id, &decls, registry, installed);
        if !issues.is_empty() {
            return Err(issues);
        }
        let body = parse_body(body_json).map_err(|e| vec![LoadIssue { code: "irInvalid".into(), path: e.path.clone(), detail: String::new() }])?;
        let kinds = host_kinds(registry).map_err(|i| vec![i])?;
        let mut ctx = LoadContext::default();
        for d in decls.iter().filter(|d| d.is_app()) {
            let Some(t) = &d.target else { continue };
            ctx.uses.push(UseEntry { kind: "app".into(), id: t.id.clone(), major: t.major, hash: t.hash.clone() });
            if let Some(app) = installed.app(&t.id) {
                ctx.installed.insert(t.id.clone(), CoreInstalled { hash: app.hash, records: app.records, actions: app.actions });
            }
        }
        ctx.grants = Some(grants.iter().map(|(name, g)| (name.clone(), Grant { ops: g.ops.clone(), scope: g.scope.clone() })).collect());
        match check(&body, &kinds, &ctx) {
            Verdict::Ok { warnings, disabled } => Ok(ExpressApp {
                id: id.into(),
                body_json: body_json.clone(),
                body,
                kinds,
                decls,
                grants,
                disabled,
                warnings: warnings.iter().map(|w| issue(&w.code, &w.path)).collect(),
            }),
            Verdict::Errors(d) | Verdict::Refused(d) => Err(d.iter().map(|d| issue(&d.code, &d.path)).collect()),
        }
    }

    /// Arm the app's triggers (its enabled actions' `on`).
    pub fn arm(&self, runner: &mut TriggerRunner, now_ms: i64) -> Result<(), String> {
        let mut body = self.body_json.clone();
        if let Some(actions) = body.get_mut("actions").and_then(Value::as_object_mut) {
            for name in &self.disabled {
                actions.remove(name);
            }
        }
        runner.install_body(&self.id, &body, now_ms)
    }

    /// The invocation a trigger fire runs: origin `trigger`, `now` = the
    /// fire's time, args = the payload's fields the action declares.
    pub fn invocation_for(&self, fire: &Fire, rand: [u8; 32], device: &str) -> Option<Invocation> {
        let action = self.body.actions.get(&fire.action)?;
        let mut args = Map::new();
        for p in &action.params {
            if let Some(v) = fire.payload.get(&p.name) {
                args.insert(p.name.clone(), v.clone());
            }
        }
        Some(Invocation { action: fire.action.clone(), args, origin: Origin::Trigger, now: fire.at_ms, rand, device: device.into(), fuel: None })
    }

    fn kind_of(&self, binding: &str) -> Option<&PortDecl> {
        self.decls.iter().find(|d| d.name == binding)
    }

    /// Run one action as a transaction over `state`. Disabled actions are refused (`disabled`).
    pub fn run(&self, cx: &RunContext, state: &State, inv: &Invocation) -> RunResult {
        if self.disabled.contains(&inv.action) {
            return RunResult::Refused { code: "disabled".into(), message: None, path: None };
        }
        let txn = format!("{}:{}", inv.now, hex(&inv.rand[..8]));
        let mut host = Host { app: self, registry: cx.registry, txn: &txn, blobs: cx.blobs };
        match run(&self.id, &self.body, &self.kinds, state, inv, &mut host) {
            Outcome::Refused(f) => RunResult::Refused { code: f.code, message: f.message, path: f.path },
            Outcome::RolledBack { failure, prepared } => {
                for port in self.reserve_ports(cx.registry, prepared.iter().map(|i| i.port.as_str())) {
                    port.abort(&self.id, &txn);
                }
                RunResult::RolledBack { code: failure.code, message: failure.message, path: failure.path }
            }
            Outcome::Committed(c) => {
                let reserved: Vec<&str> = c.inputs.iter().filter(|i| i.class == CoreClass::Reserve).map(|i| i.port.as_str()).collect();
                for port in self.reserve_ports(cx.registry, reserved.into_iter()) {
                    port.commit(&self.id, &txn);
                }
                // The blobs the transaction made, stored; their hashes → the store's handles.
                let mut handles: BTreeMap<String, String> = BTreeMap::new();
                if let Some(blobs) = cx.blobs {
                    for (hash, bytes) in &c.blobs {
                        if let Ok(id) = blobs.put(&self.id, "", "application/octet-stream", bytes) {
                            handles.insert(hex(hash), id);
                        }
                    }
                }
                let effects: Vec<PendingEffect> =
                    c.outbox.iter().map(|e| PendingEffect { key: e.key.clone(), port: e.port.clone(), op: e.op.clone(), args: with_handles(&e.args, &handles) }).collect();
                let commit = hex(&c.post_root);
                let outbox = cx.outbox.map(|o| o.release(&self.id, &commit, &effects, inv.now)).unwrap_or_default();
                let fires = match cx.triggers {
                    Some(runner) => {
                        let mut runner = runner.lock().unwrap();
                        record_changes(state, &c.state).into_iter().flat_map(|(kind, change, id)| runner.record(&self.id, &kind, change, &json!({"id": id}), inv.now)).collect()
                    }
                    None => Vec::new(),
                };
                RunResult::Committed { state: c.state, pre_root: hex(&c.pre_root), post_root: commit, outbox, fires }
            }
        }
    }

    /// The registered ports behind the given bindings (deduplicated, kind order).
    fn reserve_ports<'a>(&self, registry: &PortRegistry, bindings: impl Iterator<Item = &'a str>) -> Vec<Arc<dyn Port>> {
        let kinds: BTreeSet<String> = bindings.filter_map(|b| self.kind_of(b)).filter(|d| !engine_kind(&d.kind)).map(|d| d.kind.clone()).collect();
        kinds.iter().filter_map(|k| registry.get(k).cloned()).collect()
    }

    /// The outbox's resolver for this app's entries: the call is decided
    /// again (grant, scope) and answers the port with the effective scope.
    pub fn resolve(&self, registry: &PortRegistry, entry: &EffectEntry) -> Result<(Arc<dyn Port>, Value), PortError> {
        let verdict = port_decide(&self.decls, &self.grants, registry, &entry.port, &entry.op, &entry.args);
        if verdict.verdict != VerdictKind::Call {
            let code = if verdict.verdict == VerdictKind::Unavailable { PortErrorCode::Unavailable } else { PortErrorCode::Denied };
            return Err(PortError::new(code, verdict.reason.unwrap_or_default()));
        }
        let decl = self.kind_of(&entry.port).ok_or_else(|| PortError::denied("undeclaredPort"))?;
        let grant = self.grants.get(&entry.port).ok_or_else(|| PortError::denied("portNotGranted"))?;
        let port = registry.get(&decl.kind).cloned().ok_or_else(|| PortError::new(PortErrorCode::Unavailable, "unavailable"))?;
        Ok((port, effective_scope(decl, grant)))
    }
}

/// What a run needs from the host.
pub struct RunContext<'a> {
    pub registry: &'a PortRegistry,
    pub blobs: Option<&'a dyn BlobStore>,
    pub outbox: Option<&'a EffectOutbox>,
    pub triggers: Option<&'a std::sync::Mutex<TriggerRunner>>,
}

/// The core's port host for one run.
struct Host<'a> {
    app: &'a ExpressApp,
    registry: &'a PortRegistry,
    txn: &'a str,
    blobs: Option<&'a dyn BlobStore>,
}

impl PortHost for Host<'_> {
    fn call(&mut self, port: &str, op: &str, args: &Value) -> Result<Value, String> {
        let app = self.app;
        let verdict = port_decide(&app.decls, &app.grants, self.registry, port, op, args);
        if verdict.verdict != VerdictKind::Call {
            return Err(verdict.reason.unwrap_or_else(|| "denied".into()));
        }
        let decl = app.kind_of(port).ok_or("undeclaredPort")?;
        let grant = app.grants.get(port).ok_or("portNotGranted")?;
        let native = self.registry.get(&decl.kind).ok_or("unavailable")?;
        let scope = effective_scope(decl, grant);
        let reserve = native.spec().op(op).is_some_and(|o| o.class == crate::ports::port::OpClass::Reserve);
        let cx = PortContext { app: &app.id, binding: port, scope: &scope, txn: reserve.then_some(self.txn), idempotency_key: None, blobs: self.blobs };
        native.call(&cx, op, args).map_err(|e| format!("{}: {}", serde_json::to_value(e.code).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(), e.message))
    }
}

/// Replace each `File` (`{hash, …}`) whose hash the commit stored with the store's handle.
fn with_handles(v: &Value, handles: &BTreeMap<String, String>) -> Value {
    match v {
        Value::Object(m) => {
            let mut out: Map<String, Value> = m.iter().map(|(k, v)| (k.clone(), with_handles(v, handles))).collect();
            if let Some(id) = m.get("hash").and_then(Value::as_str).and_then(|h| handles.get(h)) {
                out.insert("hash".into(), Value::String(id.clone()));
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(|v| with_handles(v, handles)).collect()),
        other => other.clone(),
    }
}

/// The record changes between two states, in (kind, id) order:
/// `(kind, insert|update|delete, id)`; engine kinds (`$seq`) excluded.
pub fn record_changes(pre: &State, post: &State) -> Vec<(String, &'static str, String)> {
    let mut out = Vec::new();
    let kinds: BTreeSet<&String> = pre.kinds.keys().chain(post.kinds.keys()).filter(|k| !k.starts_with('$')).collect();
    for kind in kinds {
        let empty = BTreeMap::new();
        let (a, b) = (pre.kinds.get(kind).unwrap_or(&empty), post.kinds.get(kind).unwrap_or(&empty));
        let ids: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        for id in ids {
            let change = match (a.get(id), b.get(id)) {
                (None, Some(_)) => "insert",
                (Some(_), None) => "delete",
                (Some(x), Some(y)) if x != y => "update",
                _ => continue,
            };
            out.push((kind.clone(), change, id.clone()));
        }
    }
    out
}
