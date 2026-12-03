//! The host port SDK: one [`Port`] trait, the [`PortRegistry`] a host
//! registers its ports in, and [`HostProfile`]s.
//!
//! A port is a KIND of authority (`files`, `net`, `invoice`, `mail`, …)
//! with named ops. A package declares instances of a kind under its own
//! binding names (`port out: files(write, scope: "picked-folder")`); the
//! port sees each call with that declaration's scope and decides whether the
//! call stays inside it ([`Port::admits`]): attenuation is the port's
//! job, amplification is impossible because the scope comes from the
//! signed package and the grant, never from the call.
//!
//! Op classes (ports.json `opClasses`, decision 6 "effects only via the
//! outbox"):
//! - `read`: no change outside; the result is a logged INPUT of the action
//!   (replay needs no port), e.g. `codec.validate`, `inbox.fetch`, `https.get`.
//! - `reserve`: runs now as a prepare that joins the action's transaction:
//!   the port sees [`Port::commit`] or [`Port::abort`] with the transaction
//!   id, e.g. an archive put (docs/spec/apps.md A6.2; `seq.next` is the
//!   engine's own reserve op).
//! - `effect`: a change outside the device. It never runs inside the
//!   action: the outbox releases it after commit with an idempotency key
//!   ([`crate::ports::effects`]), e.g. `mail.smtp.send`, `files.write`.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::contract::{strings, PORTS};
use crate::providers::BlobStore;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpClass {
    Read,
    Reserve,
    Effect,
}

/// One op a port kind offers: docs/spec/apps.md A7's op shape (`class`,
/// named `params` in positional order with optional `default`, `result`
/// = a type or none, and the optional `maxItems`, `maxItemsArg`, `source`,
/// `clearance` in `more`) plus the consent copy's `verb`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpSpec {
    pub name: String,
    pub class: OpClass,
    /// The consent copy's verb (`send mail`).
    pub verb: String,
    #[serde(default)]
    pub params: Vec<Value>,
    #[serde(default)]
    pub result: Option<String>,
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

impl OpSpec {
    pub fn new(name: &str, class: OpClass, verb: &str) -> Self {
        OpSpec { name: name.into(), class, verb: verb.into(), params: Vec::new(), result: None, more: Map::new() }
    }

    /// A positional param (`{name, type}`).
    pub fn param(mut self, name: &str, ty: &str) -> Self {
        self.params.push(json!({"name": name, "type": ty}));
        self
    }

    pub fn returns(mut self, ty: &str) -> Self {
        self.result = Some(ty.into());
        self
    }
}

/// What a port kind is: what a host registers and the checker reads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PortSpec {
    pub kind: String,
    /// The consent sheet's name of the kind (`Mail`).
    pub label: String,
    pub ops: Vec<OpSpec>,
    /// Named shapes the op signatures use (`{Message: {fields: {…}}}`).
    #[serde(default)]
    pub types: Map<String, Value>,
    /// The scope keys a declaration may set: `{key: {type, required}}`.
    #[serde(default)]
    pub scope: Map<String, Value>,
}

impl PortSpec {
    pub fn op(&self, name: &str) -> Option<&OpSpec> {
        self.ops.iter().find(|o| o.name == name)
    }

    /// The kind as the checker's host profile reads it (express-check.json
    /// `portKinds`): `{ops: {op: {class, params, result, …}}, types, scope}`.
    pub fn kind_json(&self) -> Value {
        let ops: Map<String, Value> = self
            .ops
            .iter()
            .map(|o| {
                let mut op = Map::new();
                op.insert("class".into(), serde_json::to_value(o.class).expect("class"));
                op.insert("params".into(), Value::Array(o.params.clone()));
                op.insert("result".into(), o.result.clone().map_or(Value::Null, Value::String));
                op.extend(o.more.clone());
                (o.name.clone(), Value::Object(op))
            })
            .collect();
        let mut kind = Map::new();
        kind.insert("ops".into(), Value::Object(ops));
        if !self.types.is_empty() {
            kind.insert("types".into(), Value::Object(self.types.clone()));
        }
        kind.insert("scope".into(), Value::Object(self.scope.clone()));
        Value::Object(kind)
    }
}

/// Why a port refused or failed (ports.json `errorCodes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PortErrorCode {
    /// The arguments are malformed (never retried).
    Invalid,
    /// Outside the declared scope or not granted (never retried).
    Denied,
    /// This host cannot serve it now (no network, the device is offline): retried.
    Unavailable,
    /// A temporary failure (a 5xx, a timeout): retried.
    Transient,
    /// A permanent failure (a 4xx, a rejected mail): never retried.
    Failed,
    /// A job or call was cancelled.
    Cancelled,
}

impl PortErrorCode {
    /// Does the outbox try again?
    pub fn retryable(self) -> bool {
        matches!(self, PortErrorCode::Unavailable | PortErrorCode::Transient)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortError {
    pub code: PortErrorCode,
    pub message: String,
}

impl PortError {
    pub fn new(code: PortErrorCode, message: impl Into<String>) -> Self {
        PortError { code, message: message.into() }
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(PortErrorCode::Invalid, message)
    }
    pub fn denied(message: impl Into<String>) -> Self {
        Self::new(PortErrorCode::Denied, message)
    }
    pub fn transient(message: impl Into<String>) -> Self {
        Self::new(PortErrorCode::Transient, message)
    }
    pub fn failed(message: impl Into<String>) -> Self {
        Self::new(PortErrorCode::Failed, message)
    }
}

impl std::fmt::Display for PortError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for PortError {}

/// What one call carries besides its arguments.
pub struct PortContext<'a> {
    /// The calling package's app id.
    pub app: &'a str,
    /// The declaration's binding name (`outbox`).
    pub binding: &'a str,
    /// The declaration's scope (from the signed package, granted at install).
    pub scope: &'a Value,
    /// `reserve` ops: the action's transaction; [`Port::commit`]/[`Port::abort`] follow.
    pub txn: Option<&'a str>,
    /// `effect` ops: the outbox entry's idempotency key (the core's, A6.3); the same key = the same effect.
    pub idempotency_key: Option<&'a str>,
    /// The app's files (a `File` value is a handle into it).
    pub blobs: Option<&'a dyn BlobStore>,
}

impl<'a> PortContext<'a> {
    pub fn new(app: &'a str, binding: &'a str, scope: &'a Value) -> Self {
        PortContext { app, binding, scope, txn: None, idempotency_key: None, blobs: None }
    }
}

/// THE HOST PORT SDK. A host registers one per kind it serves.
pub trait Port: Send + Sync {
    fn spec(&self) -> PortSpec;
    /// Load: is a declaration's scope well-formed for this kind? (The
    /// broker refuses the package otherwise.)
    fn check_scope(&self, _scope: &Value) -> Result<(), PortError> {
        Ok(())
    }
    /// Call: does this call stay inside `scope`? (`net`: the URL's origin is
    /// declared; `files`: the path stays in the picked folder.)
    fn admits(&self, _scope: &Value, _op: &str, _args: &Value) -> Result<(), PortError> {
        Ok(())
    }
    /// The consent sheet's description of a scope (`https://api.example.com`); empty = none.
    fn describe(&self, _scope: &Value) -> String {
        String::new()
    }
    fn call(&self, cx: &PortContext, op: &str, args: &Value) -> Result<Value, PortError>;
    /// `reserve` ops: the action committed.
    fn commit(&self, _app: &str, _txn: &str) {}
    /// `reserve` ops: the action rolled back; undo what the transaction prepared.
    fn abort(&self, _app: &str, _txn: &str) {}
}

pub static RESERVED_KINDS: LazyLock<Vec<String>> = LazyLock::new(|| strings(&PORTS, "/reservedKinds"));

fn word(s: &str, max: usize) -> bool {
    let mut chars = s.chars();
    s.len() <= max && chars.next().is_some_and(|c| c.is_ascii_lowercase()) && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A binding name's form: lowercase, digits, `-`, ≤ 32.
pub fn name_valid(name: &str) -> bool {
    word(name, 32)
}

/// A port kind's form (ports.json `kindPattern`): one or two such words
/// joined by `.` (`net`, `test.mail`, `erechner.invoice`), ≤ 32 in all.
pub fn kind_valid(kind: &str) -> bool {
    let parts: Vec<&str> = kind.split('.').collect();
    kind.len() <= 32 && parts.len() <= 2 && parts.iter().all(|p| word(p, 32))
}

/// An op's form (ports.json `opPattern`): camelCase words joined by at most one `.` (`smtp.send`).
pub fn op_valid(op: &str) -> bool {
    let part = |p: &str| {
        let mut chars = p.chars();
        chars.next().is_some_and(|c| c.is_ascii_lowercase()) && chars.all(|c| c.is_ascii_alphanumeric())
    };
    let parts: Vec<&str> = op.split('.').collect();
    parts.len() <= 2 && parts.iter().all(|p| part(p))
}

/// Why a registration was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegisterError {
    BadKind,
    Reserved,
    Duplicate,
    BadOp(String),
}

impl RegisterError {
    pub fn code(&self) -> &'static str {
        match self {
            RegisterError::BadKind => "badKind",
            RegisterError::Reserved => "reservedKind",
            RegisterError::Duplicate => "duplicateKind",
            RegisterError::BadOp(_) => "badOp",
        }
    }
}

/// The ports one host serves, by kind.
#[derive(Clone, Default)]
pub struct PortRegistry {
    ports: BTreeMap<String, Arc<dyn Port>>,
}

impl PortRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a port under its kind. Refuses a malformed or reserved kind,
    /// a kind already registered (one port per kind per host) and malformed
    /// or repeated op names.
    pub fn register(&mut self, port: Arc<dyn Port>) -> Result<(), RegisterError> {
        let spec = port.spec();
        if !kind_valid(&spec.kind) {
            return Err(RegisterError::BadKind);
        }
        if RESERVED_KINDS.iter().any(|r| *r == spec.kind) {
            return Err(RegisterError::Reserved);
        }
        if self.ports.contains_key(&spec.kind) {
            return Err(RegisterError::Duplicate);
        }
        for (i, op) in spec.ops.iter().enumerate() {
            if !op_valid(&op.name) || spec.ops[..i].iter().any(|o| o.name == op.name) {
                return Err(RegisterError::BadOp(op.name.clone()));
            }
        }
        self.ports.insert(spec.kind.clone(), port);
        Ok(())
    }

    pub fn get(&self, kind: &str) -> Option<&Arc<dyn Port>> {
        self.ports.get(kind)
    }

    pub fn spec(&self, kind: &str) -> Option<PortSpec> {
        self.ports.get(kind).map(|p| p.spec())
    }

    /// The kinds registered, sorted.
    pub fn kinds(&self) -> Vec<String> {
        self.ports.keys().cloned().collect()
    }

    /// The registered kinds as the checker reads them (express-check.json
    /// `portKinds`, without the engine's own `seq` and `app`).
    pub fn port_kinds(&self) -> Map<String, Value> {
        self.ports.iter().map(|(k, p)| (k.clone(), p.spec().kind_json())).collect()
    }

    /// This host's profile: its registered kinds plus the engine's own (`app`, `seq`).
    pub fn profile(&self, name: &str) -> HostProfile {
        let mut kinds = self.kinds();
        kinds.extend(strings(&PORTS, "/engineKinds"));
        kinds.sort();
        kinds.dedup();
        HostProfile { name: name.into(), kinds }
    }
}

/// Which port kinds a host offers (ports.json `profiles`: the first-party
/// baselines per host class; a host's own profile is its registry's).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostProfile {
    pub name: String,
    pub kinds: Vec<String>,
}

impl HostProfile {
    /// The baseline profile named `name` (`desktop`, `phone`, `web`, `server`).
    pub fn baseline(name: &str) -> Option<HostProfile> {
        let kinds = PORTS["profiles"].get(name)?.as_array()?.iter().filter_map(|k| k.as_str().map(str::to_string)).collect();
        Some(HostProfile { name: name.into(), kinds })
    }

    /// The package's `requires` this profile lacks, in order (empty = installable here).
    pub fn missing(&self, requires: &[String]) -> Vec<String> {
        requires.iter().filter(|r| !self.kinds.contains(r)).cloned().collect()
    }

    pub fn installable(&self, requires: &[String]) -> bool {
        self.missing(requires).is_empty()
    }
}
