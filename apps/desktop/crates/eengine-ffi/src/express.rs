//! #VAPP-317: App Express's engine (`eengine-core`, through the JSON
//! surface of `eengine-express`) for Swift and Kotlin. JSON text in and
//! out, the shapes of `packages/eengine/fixtures/express-*.json`; the
//! host answers an action's `read`/`reserve` port ops through
//! [`ExpressPorts`]. The calls are pure: no store, no clock, no I/O.

use std::sync::Arc;

use serde_json::Value;

use crate::{invalid, EngineError};

/// A port op's answer: its result (JSON) or the host's error text.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PortAnswer {
    Result { json: String },
    Error { message: String },
}

/// The host's ports for one run: answers a `read` or `reserve` op of
/// `package` (the invoked app or an import it calls into; `argsJson` = the
/// op's arguments). Runs on the caller's thread.
#[uniffi::export(with_foreign)]
pub trait ExpressPorts: Send + Sync {
    fn call(&self, package: String, port: String, op: String, args_json: String) -> PortAnswer;
}

struct Ports(Arc<dyn ExpressPorts>);

impl eengine_express::PortHost for Ports {
    fn call(&mut self, package: &str, port: &str, op: &str, args: &Value) -> Result<Value, String> {
        match self.0.call(package.into(), port.into(), op.into(), args.to_string()) {
            PortAnswer::Result { json } => serde_json::from_str(&json).map_err(|e| format!("port answer: {e}")),
            PortAnswer::Error { message } => Err(message),
        }
    }
}

fn ok(r: Result<String, String>) -> Result<String, EngineError> {
    r.map_err(invalid)
}

/// The engine version App Express packages declare (`engine`).
#[uniffi::export]
pub fn express_engine() -> u64 {
    eengine_express::ENGINE
}

/// Load a format 7 envelope against the host's port kind names (JSON list):
/// `{ok, kind, id}` or `{refused, detail?}`.
#[uniffi::export]
pub fn express_load(package_json: String, host_port_kinds_json: String) -> Result<String, EngineError> {
    ok(eengine_express::load(&package_json, &host_port_kinds_json))
}

/// Read a body as IR: `{ok}` or `{refused: "ir", detail}`.
#[uniffi::export]
pub fn express_parse_ir(body_json: String) -> Result<String, EngineError> {
    ok(eengine_express::parse_ir(&body_json))
}

/// Check a body (`{body, portKinds?, uses?, installed?, grants?}`):
/// `{ok, warnings?, disabled?}`, `{errors}` or `{refused}`.
#[uniffi::export]
pub fn express_check(request_json: String) -> Result<String, EngineError> {
    ok(eengine_express::check(&request_json))
}

/// Run one action as a transaction (`{package, body, portKinds?, state,
/// imports?, invocation}`): `{outcome: committed, state, preRoot, postRoot,
/// argsHash, outbox, inputs, blobs, declassify, imported}` or `{outcome: refused | rolledBack,
/// code, …}`. The host commits the state and releases the outbox.
#[uniffi::export]
pub fn express_run(request_json: String, ports: Arc<dyn ExpressPorts>) -> Result<String, EngineError> {
    ok(eengine_express::run(&request_json, &mut Ports(ports)))
}

/// Type and evaluate one CEL expression (`{records?, expr, env}`):
/// `{value, type}` or `{error}`.
#[uniffi::export]
pub fn express_eval(request_json: String) -> Result<String, EngineError> {
    ok(eengine_express::eval(&request_json))
}

/// One Decimal operation (`+ - * / round`): `{value}` or `{error}`.
#[uniffi::export]
pub fn express_decimal(a: String, op: String, b: String) -> Result<String, EngineError> {
    ok(eengine_express::decimal(&a, &op, &b))
}

/// The canonical value encoding of a tagged value `{t, v}`, as hex.
#[uniffi::export]
pub fn express_cve_hex(tagged_json: String) -> Result<String, EngineError> {
    ok(eengine_express::cve_hex(&tagged_json))
}

/// The state root over `[{package, kind, id, value}]`: `{leaves, root}`.
#[uniffi::export]
pub fn express_root(records_json: String) -> Result<String, EngineError> {
    ok(eengine_express::root(&records_json))
}

/// The empty state's root, as hex.
#[uniffi::export]
pub fn express_empty_root() -> String {
    eengine_express::empty_root()
}

/// A transition-log entry's hash, as hex.
#[uniffi::export]
pub fn express_entry_hash(entry_json: String) -> Result<String, EngineError> {
    ok(eengine_express::entry_hash(&entry_json))
}
