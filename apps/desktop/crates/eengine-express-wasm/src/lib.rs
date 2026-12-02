//! The wasm-bindgen facade over `eengine-express` (#VAPP-317): App
//! Express's engine (`eengine-core`) for the web. JSON strings in and out,
//! the shapes of `packages/eengine/fixtures/express-*.json` (the
//! `eengine-express` docs list them); a malformed request throws.
//!
//! ```js
//! import init, { run } from "./eengine_express_wasm.js"
//! const ports = { call: (pkg, port, op, argsJson) => JSON.stringify({ result: answer }) } // or { error: "text" }
//! const outcome = JSON.parse(run(JSON.stringify({ package, body, state, invocation }), ports))
//! ```

use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    /// The host's ports: `call(package, port, op, argsJson)` answers
    /// `{"result": …}` or `{"error": "…"}` as JSON text.
    pub type ExpressPorts;
    #[wasm_bindgen(method)]
    fn call(this: &ExpressPorts, package: &str, port: &str, op: &str, args_json: &str) -> String;
}

struct Ports<'a>(&'a ExpressPorts);

impl eengine_express::PortHost for Ports<'_> {
    fn call(&mut self, package: &str, port: &str, op: &str, args: &serde_json::Value) -> Result<serde_json::Value, String> {
        let answer: serde_json::Value = serde_json::from_str(&self.0.call(package, port, op, &args.to_string())).map_err(|e| format!("port answer: {e}"))?;
        match (answer.get("result"), answer.get("error")) {
            (_, Some(e)) => Err(e.as_str().map(str::to_string).unwrap_or_else(|| e.to_string())),
            (Some(r), None) => Ok(r.clone()),
            (None, None) => Err("port answer: {result} or {error}".into()),
        }
    }
}

fn js(r: Result<String, String>) -> Result<String, JsError> {
    r.map_err(|e| JsError::new(&e))
}

/// The engine version App Express packages declare (`engine`).
#[wasm_bindgen]
pub fn engine() -> u32 {
    eengine_express::ENGINE as u32
}

/// Load an envelope against the host's port kind names (JSON list).
#[wasm_bindgen]
pub fn load(package_json: &str, host_port_kinds_json: &str) -> Result<String, JsError> {
    js(eengine_express::load(package_json, host_port_kinds_json))
}

/// Read a body as IR: `{ok}` or `{refused: "ir", detail}`.
#[wasm_bindgen(js_name = parseIr)]
pub fn parse_ir(body_json: &str) -> Result<String, JsError> {
    js(eengine_express::parse_ir(body_json))
}

/// Check a body: `{ok, warnings?, disabled?}`, `{errors}` or `{refused}`.
#[wasm_bindgen]
pub fn check(request_json: &str) -> Result<String, JsError> {
    js(eengine_express::check(request_json))
}

/// Run one action as a transaction with the host's ports.
#[wasm_bindgen]
pub fn run(request_json: &str, ports: &ExpressPorts) -> Result<String, JsError> {
    js(eengine_express::run(request_json, &mut Ports(ports)))
}

/// Type and evaluate one CEL expression: `{value, type}` or `{error}`
/// (`evalExpr`: `eval` is not a JavaScript export name).
#[wasm_bindgen(js_name = evalExpr)]
pub fn eval(request_json: &str) -> Result<String, JsError> {
    js(eengine_express::eval(request_json))
}

/// One Decimal operation (`+ - * / round`): `{value}` or `{error}`.
#[wasm_bindgen]
pub fn decimal(a: &str, op: &str, b: &str) -> Result<String, JsError> {
    js(eengine_express::decimal(a, op, b))
}

/// The canonical value encoding of a tagged value `{t, v}`, as hex.
#[wasm_bindgen(js_name = cveHex)]
pub fn cve_hex(tagged_json: &str) -> Result<String, JsError> {
    js(eengine_express::cve_hex(tagged_json))
}

/// The state root over `[{package, kind, id, value}]`: `{leaves, root}`.
#[wasm_bindgen]
pub fn root(records_json: &str) -> Result<String, JsError> {
    js(eengine_express::root(records_json))
}

/// The empty state's root, as hex.
#[wasm_bindgen(js_name = emptyRoot)]
pub fn empty_root() -> String {
    eengine_express::empty_root()
}

/// A transition-log entry's hash, as hex.
#[wasm_bindgen(js_name = entryHash)]
pub fn entry_hash(entry_json: &str) -> Result<String, JsError> {
    js(eengine_express::entry_hash(entry_json))
}
