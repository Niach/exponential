//! #VAPP-340: the PORTS a synced format 7 host serves, the Rust twin of
//! `@exp/eengine/express-host`'s `hostPortCall` / `hostOutbox` /
//! `replayPorts` (the spec is the `$comment` of
//! `packages/eengine/fixtures/express-host.json`, `portCallCases` and
//! `outboxCases` replayed by `tests/express_ports.rs`). Desktop (crate ui
//! `app_express`), iOS and Android (eengine-ffi `express_host_*`) run a
//! synced app's ports with these functions:
//!
//! - [`port_kinds`]: the run request's `portKinds`: the `exponential` kind
//!   (`packages/eengine/fixtures/exponential-port.json`, generated from the
//!   MCP operations an app may call).
//! - [`port_call`]: an engine call of an `exponential` port → the format 6
//!   function (`exponential_<noun>_<op>`) and its args in stored forms; the
//!   host gates it (the app's grants, else the consent card) and runs it as
//!   a tools/call as the viewer.
//! - [`outbox`]: a committed run's outbox → the `ui` effects and the calls.
//! - [`Replay`]: answers a run's `read` calls from the answers the host
//!   already fetched; the first one past them is pending.
//!
//! Kept out of crate eengine-express so the committed engine wasm (its
//! source hash) does not move.

use std::sync::LazyLock;

use serde_json::{json, Map, Number, Value};

/// The generated `exponential` port kind (+ its `$comment`).
pub const EXPONENTIAL_PORT_JSON: &str = include_str!("../../../../../packages/eengine/fixtures/exponential-port.json");

static PORT_KINDS: LazyLock<Value> = LazyLock::new(|| {
    let v: Value = serde_json::from_str(EXPONENTIAL_PORT_JSON).expect("exponential-port.json parses");
    v["portKinds"].clone()
});

/// The port kinds EVERY synced format 7 host serves (express-host.json
/// `servedKinds`): a package declaring any other kind does not run there.
pub const SERVED_KINDS: [&str; 2] = ["exponential", "ui"];

/// The run request's `portKinds` (`{exponential: {ops, scope}}`).
pub fn port_kinds() -> &'static Value {
    &PORT_KINDS
}

const PREFIX: &str = "exponential_";

/// `exponential_issues_update_status` → `issues.update_status` (the converter's op name).
pub fn exponential_op(function: &str) -> String {
    let rest = function.strip_prefix(PREFIX).unwrap_or(function);
    match rest.find('_') {
        Some(u) if u > 0 => format!("{}.{}", &rest[..u], &rest[u + 1..]),
        _ => rest.to_string(),
    }
}

/// `issues.update_status` → `exponential_issues_update_status`.
pub fn exponential_function(op: &str) -> String {
    format!("{PREFIX}{}", op.replacen('.', "_", 1))
}

fn port_kind<'a>(body: &'a Value, port: &str) -> Option<&'a str> {
    body.get("ports")?.get(port)?.get("kind")?.as_str()
}

/// A Dec text as the JSON number `Number(text)` reads (an integer stays one).
fn number_of(s: &str) -> Value {
    if let Ok(i) = s.parse::<i64>() {
        return Value::Number(i.into());
    }
    s.parse::<f64>().ok().and_then(Number::from_f64).map_or_else(|| Value::String(s.to_string()), Value::Number)
}

/// The engine's JSON form → the stored form, by the op's param type.
fn stored(ty: &str, v: &Value) -> Value {
    let t = ty.trim().trim_end_matches('?');
    match v {
        Value::String(s) if t == "Dec" || t == "Money" => number_of(s),
        Value::Array(items) => match t.strip_prefix("List<").and_then(|r| r.strip_suffix('>')) {
            Some(item) => Value::Array(items.iter().map(|x| stored(item, x)).collect()),
            None => v.clone(),
        },
        _ => v.clone(),
    }
}

/// A call of `port.op` with the engine's JSON `args` → `{function, args}`
/// (express-host.json `portCallCases`); `Err` = the error code
/// (`portUnavailable`: the port is not declared with kind `exponential`;
/// `opUnknown`: the kind has no such op).
pub fn port_call(body: &Value, port: &str, op: &str, args: &Value) -> Result<Value, String> {
    if port_kind(body, port) != Some("exponential") {
        return Err("portUnavailable".into());
    }
    let sig = PORT_KINDS["exponential"]["ops"].get(op).ok_or_else(|| "opUnknown".to_string())?;
    let params = sig["params"].as_array().cloned().unwrap_or_default();
    let mut out = Map::new();
    for (name, v) in args.as_object().into_iter().flatten() {
        if v.is_null() {
            continue;
        }
        let ty = params.iter().find(|p| p["name"] == name.as_str()).and_then(|p| p["type"].as_str()).unwrap_or("Any");
        out.insert(name.clone(), stored(ty, v));
    }
    Ok(json!({ "function": exponential_function(op), "args": out }))
}

/// [`port_call`] in the fixture's JSON form (`{body, port, op, args}` →
/// `{function, args}` or `{error}`).
pub fn port_call_json(request: &Value) -> Value {
    let s = |k: &str| request[k].as_str().unwrap_or_default();
    port_call(&request["body"], s("port"), s("op"), &request["args"]).unwrap_or_else(|error| json!({ "error": error }))
}

/// A committed run's outbox → `{ui: [{op, args}], calls: [{function, args,
/// key}]}` in step order, or `{error: portUnavailable, port}` for a port this
/// host does not serve (express-host.json `outboxCases`). An entry's
/// `screenArgs` (#VAPP-337, stored forms) win over its `args`.
pub fn outbox(body: &Value, outbox: &Value) -> Value {
    let mut ui = Vec::new();
    let mut calls = Vec::new();
    for e in outbox.as_array().into_iter().flatten() {
        let port = e["port"].as_str().unwrap_or_default();
        let op = e["op"].as_str().unwrap_or_default();
        // #VAPP-337: `screenArgs` (stored forms) win over the engine's args.
        let given = e.get("screenArgs").filter(|a| !a.is_null()).unwrap_or(&e["args"]);
        if port_kind(body, port) == Some("ui") {
            let args = if given.is_object() { given.clone() } else { json!({}) };
            ui.push(json!({ "op": op, "args": args }));
            continue;
        }
        match port_call(body, port, op, given) {
            Ok(mut call) => {
                call["key"] = Value::String(e["key"].as_str().unwrap_or_default().to_string());
                calls.push(call);
            }
            Err(error) => return json!({ "error": error, "port": port }),
        }
    }
    json!({ "ui": ui, "calls": calls })
}

/// [`outbox`] in the fixture's JSON form (`{body, outbox}`).
pub fn outbox_json(request: &Value) -> Value {
    outbox(&request["body"], &request["outbox"])
}

/// One run's `read` answers, replayed: the i-th read call answers the i-th
/// answer; the first call past them is recorded as [`Replay::pending`] and
/// answers `Err("pending")` (the run rolls back; the host gates and runs the
/// call, then runs the action again with the same now, rand and args plus
/// that answer). A call [`port_call`] refuses answers its error code.
pub struct Replay {
    body: Value,
    answers: Vec<Result<Value, String>>,
    next: usize,
    /// The first unanswered call (`{function, args}`).
    pub pending: Option<Value>,
}

impl Replay {
    pub fn new(body: Value, answers: Vec<Result<Value, String>>) -> Replay {
        Replay { body, answers, next: 0, pending: None }
    }

    /// The engine's port callback.
    pub fn answer(&mut self, port: &str, op: &str, args: &Value) -> Result<Value, String> {
        let i = self.next;
        self.next += 1;
        if let Some(a) = self.answers.get(i) {
            return a.clone();
        }
        let call = port_call(&self.body, port, op, args)?;
        self.pending.get_or_insert(call);
        Err("pending".into())
    }
}

/// The name prefixes of host calls a template's `functionCall` can make
/// (eui-core `HOST_FUNCTION_PREFIXES`).
pub const HOST_CALL_PREFIXES: [&str; 15] =
    ["actions_", "harness_", "exponential_", "tools_", "upstream_", "camera_", "clipboard_", "files_", "http_", "location_", "notifications_", "photos_", "print_", "share_", "app_"];
const SCREEN_BUILTINS: [&str; 2] = ["app_navigate", "app_toast"];

/// The format 6 functions a format 7 view lets its screens call
/// (express-host.json `functionCases`): `records_*`, then
/// `exponential_<noun>_<op>` for every op declared on a port of kind
/// `exponential` (deduplicated, sorted). A host adds them to the view's
/// `functions`; a press runs as format 6 ran it (grants, else consent).
pub fn host_functions(body: &Value) -> Vec<String> {
    let mut fns: Vec<String> = Vec::new();
    for p in body.get("ports").and_then(Value::as_object).into_iter().flat_map(|m| m.values()) {
        if p["kind"] != "exponential" {
            continue;
        }
        for op in p["ops"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let f = exponential_function(op);
            if !fns.contains(&f) {
                fns.push(f);
            }
        }
    }
    fns.sort();
    let mut out = vec!["records_*".to_string()];
    out.extend(fns);
    out
}

/// Every host call a template's action makes (`functionCall` `@call`, a
/// records write or a host prefix), sorted, each with whether a format 7
/// view serves it (express-host.json `screenCallCases`).
pub fn screen_calls(body: &Value) -> Vec<(String, bool)> {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(m) => {
                if let Some(name) = m.get("functionCall").and_then(|f| f.get("@call")).and_then(Value::as_str) {
                    if (name.starts_with("records_") || HOST_CALL_PREFIXES.iter().any(|p| name.starts_with(p))) && !out.iter().any(|n| n == name) {
                        out.push(name.to_string());
                    }
                }
                m.values().for_each(|x| walk(x, out));
            }
            _ => {}
        }
    }
    let mut names = Vec::new();
    walk(&body["templates"], &mut names);
    names.sort();
    let fns = host_functions(body);
    names
        .into_iter()
        .map(|name| {
            let served = name.strip_prefix("actions_").is_some_and(|a| body["actions"].get(a).is_some())
                || name.starts_with("records_")
                || SCREEN_BUILTINS.contains(&name.as_str())
                || fns.contains(&name);
            (name, served)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for op in port_kinds()["exponential"]["ops"].as_object().unwrap().keys() {
            assert_eq!(&exponential_op(&exponential_function(op)), op);
        }
        assert_eq!(exponential_op("exponential_sessions_send"), "sessions.send");
    }

    #[test]
    fn replay_answers_then_pends() {
        let body = json!({ "ports": { "exponential": { "kind": "exponential", "ops": ["issues.list"] } } });
        let mut r = Replay::new(body, vec![Ok(json!([]))]);
        assert_eq!(r.answer("exponential", "issues.list", &json!({ "limit": 1 })), Ok(json!([])));
        assert_eq!(r.answer("exponential", "issues.list", &json!({ "limit": 2 })), Err("pending".into()));
        assert_eq!(r.answer("exponential", "issues.list", &json!({ "limit": 3 })), Err("pending".into()));
        assert_eq!(r.pending, Some(json!({ "function": "exponential_issues_list", "args": { "limit": 2 } })));
        assert_eq!(r.answer("http", "https.get", &json!({})), Err("portUnavailable".into()));
    }

    #[test]
    fn dec_text_becomes_a_number() {
        assert_eq!(stored("Dec?", &json!("1.5")), json!(1.5));
        assert_eq!(stored("List<Dec>", &json!(["2", "0.25"])), json!([2, 0.25]));
        assert_eq!(stored("Text", &json!("1.5")), json!("1.5"));
    }
}
