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

/// #VAPP-324: a synced format 7 app's screens: `{ok, id, hash, actions, view}`
/// (view = the format 6 package shape the renderers paint) or `{refused}`
/// (express-host.json `viewCases`).
#[uniffi::export]
pub fn express_host_view(envelope_json: String) -> Result<String, EngineError> {
    ok(eengine_express::host::view_json(&envelope_json))
}

/// #VAPP-324: stored `app_records` rows → the engine state (`{body, rows}`
/// → `{Kind: [records]}`, express-host.json `stateCases`).
#[uniffi::export]
pub fn express_host_state(request_json: String) -> Result<String, EngineError> {
    ok(eengine_express::host::state_json(&request_json))
}

/// #VAPP-324: a committed run's post state → the record writes in stored
/// forms (`{app, body, rows, post}` → `{changes}`, express-host.json `changeCases`).
#[uniffi::export]
pub fn express_host_changes(request_json: String) -> Result<String, EngineError> {
    ok(eengine_express::host::changes_json(&request_json))
}

/// #VAPP-324: an action's arguments in the engine's JSON forms (`{body,
/// action, args}` → the args: a screen's Dec numbers → text, stored uuids → Refs).
#[uniffi::export]
pub fn express_host_args(request_json: String) -> Result<String, EngineError> {
    ok(eengine_express::host::args_json(&request_json))
}

/// #VAPP-324: the stored spelling of a format 7 kind (express-host.json `storedKindCases`).
#[uniffi::export]
pub fn express_host_stored_kind(kind: String, stored: Vec<String>) -> String {
    eengine_express::host::stored_kind(&kind, &stored)
}

/// #VAPP-340: the run request's `portKinds` (JSON): the `exponential` kind
/// every synced format 7 host serves (packages/eengine/fixtures/exponential-port.json).
#[uniffi::export]
pub fn express_host_port_kinds() -> String {
    eengine::express_ports::port_kinds().to_string()
}

/// #VAPP-340: an engine call of an `exponential` port (`{body, port, op,
/// args}`) → `{function, args}` (the format 6 function to gate and run as
/// the viewer, args in stored forms) or `{error}` (express-host.json `portCallCases`).
#[uniffi::export]
pub fn express_host_port_call(request_json: String) -> Result<String, EngineError> {
    let request: Value = serde_json::from_str(&request_json).map_err(|e| invalid(format!("request: {e}")))?;
    Ok(eengine::express_ports::port_call_json(&request).to_string())
}

/// #VAPP-340: a committed run's outbox (`{body, outbox}`) → `{ui, calls}` or
/// `{error, port}` (express-host.json `outboxCases`).
#[uniffi::export]
pub fn express_host_outbox(request_json: String) -> Result<String, EngineError> {
    let request: Value = serde_json::from_str(&request_json).map_err(|e| invalid(format!("request: {e}")))?;
    Ok(eengine::express_ports::outbox_json(&request).to_string())
}

/// #VAPP-340: the format 6 functions a format 7 view lets its screens call
/// (`body` JSON → JSON list: `records_*` + `exponential_<op>` per declared
/// `exponential` op; express-host.json `functionCases`): a host sets them as
/// the view's `functions`.
#[uniffi::export]
pub fn express_host_functions(body_json: String) -> Result<String, EngineError> {
    let body: Value = serde_json::from_str(&body_json).map_err(|e| invalid(format!("body: {e}")))?;
    Ok(serde_json::to_string(&eengine::express_ports::host_functions(&body, &[])).unwrap_or_default())
}

/// #VAPP-347: an app's events on the team log (packages/eengine/fixtures/
/// express-events.json), one JSON request dispatching on `fn` (crate eengine
/// `events::express_events`): `decls` {body} → `{ok}` | `{errors}`; `emit`
/// {slug, body, name, payload?} → `{name}` | `{error, path?}`; `descriptors`
/// {slug, body} → `[{name, payloadSchema?}]`; `pattern` {pattern, name, slug}
/// → `{matches}`; `match` {app: {slug}, body, event, params} → `[{handler,
/// run, args}]` (params null = the server); `replay` {app: {slug}, body,
/// cursor, events} → `{fires, cursor}`; `names` {slug, name, op, hook, appId}
/// → `{appEventName, recordEventName, hookEventName, runOrigin}`; `limits`.
#[uniffi::export]
pub fn express_events(request_json: String) -> Result<String, EngineError> {
    let request: Value = serde_json::from_str(&request_json).map_err(|e| invalid(format!("request: {e}")))?;
    eengine::events::express_events(&request).map(|v| v.to_string()).map_err(invalid)
}
