//! One app action through the format 7 engine (as the desktop app runs one,
//! `ui/src/app_express.rs` `plan`): over the app's rows, into the
//! `apps.records.batch` writes. Its `ui` effects (a toast, the screen's
//! draft) are the app's own screens' and are left out here.

use eengine::express_ports;
use eengine_express::host;
use serde_json::{json, Value};

struct Ports(express_ports::Replay);

impl eengine_express::PortHost for Ports {
    fn call(&mut self, _package: &str, port: &str, op: &str, args: &Value) -> Result<Value, String> {
        self.0.answer(port, op, args)
    }
}

/// Why an action landed nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The app said no: its message (a `require`), else the code.
    App(String),
    /// It needs something this host can't give (an `exponential` read, a
    /// format it doesn't know).
    Host(String),
}

/// `{op: insert|update|delete, kind, id, data?}` → an `apps.records.batch`
/// write.
fn batch_write(change: &Value) -> Option<Value> {
    let (kind, id) = (change.get("kind")?.as_str()?, change.get("id")?.as_str()?);
    let data = change.get("data").cloned().unwrap_or_else(|| json!({}));
    Some(match change.get("op")?.as_str()? {
        "insert" => json!({ "op": "upsert", "kind": kind, "data": data, "newId": id }),
        "update" => json!({ "op": "upsert", "kind": kind, "id": id, "data": data }),
        "delete" => json!({ "op": "delete", "id": id }),
        _ => return None,
    })
}

/// Runs `action` of the app (`app_id` = its apps row; `envelope` = the
/// published format 7 package) over its `rows` (`{id, kind, data}`): the
/// writes to commit as one batch. Empty = nothing changes.
#[allow(clippy::too_many_arguments)]
pub fn plan(app_id: &str, envelope: &Value, rows: &[Value], action: &str, args: &Value, now_ms: i64, rand_hex: &str, device: &str) -> Result<Vec<Value>, Refused> {
    let view = host::view(envelope);
    if let Some(why) = view.get("refused").and_then(Value::as_str) {
        return Err(Refused::Host(format!("the app's package: {why}")));
    }
    let body = &envelope["body"];
    let package = envelope.get("id").and_then(Value::as_str).unwrap_or_default();
    let rows = Value::Array(rows.iter().map(|r| json!({ "id": r["id"], "kind": r["kind"], "data": r["data"] })).collect());
    let state = host::state(&json!({ "body": body, "rows": rows })).map_err(Refused::Host)?;
    let args = host::args(&json!({ "body": body, "action": action, "args": args, "rows": rows })).map_err(Refused::App)?;
    let request = json!({
        "package": package,
        "body": view["engineBody"],
        "portKinds": express_ports::port_kinds(),
        "state": state,
        "invocation": {
            "action": action,
            "args": args,
            "origin": "gesture",
            "now": eengine_core::value::format_datetime(now_ms),
            "rand": rand_hex,
            "device": device,
        },
        "screenForms": true,
    });
    let mut ports = Ports(express_ports::Replay::new(body.clone(), Vec::new()));
    let answer = eengine_express::run(&request.to_string(), &mut ports).map_err(Refused::Host)?;
    let answer: Value = serde_json::from_str(&answer).map_err(|e| Refused::Host(e.to_string()))?;
    if ports.0.pending.take().is_some() {
        return Err(Refused::Host("the action reads from Exponential, which this screen can't do yet".into()));
    }
    if answer["outcome"] != "committed" {
        let code = answer["code"].as_str().unwrap_or("rolledBack");
        return Err(Refused::App(answer["message"].as_str().unwrap_or(code).to_string()));
    }
    let released = express_ports::outbox(body, &answer["outbox"]);
    if let Some(error) = released["error"].as_str() {
        return Err(Refused::Host(error.to_string()));
    }
    if released["calls"].as_array().is_some_and(|c| !c.is_empty()) {
        return Err(Refused::Host("the action calls Exponential, which this screen can't do yet".into()));
    }
    let changes = host::changes(&json!({ "app": app_id, "body": body, "rows": rows, "post": answer["state"] })).map_err(Refused::Host)?;
    Ok(changes["changes"].as_array().into_iter().flatten().filter_map(batch_write).collect())
}
