//! One action of a FORMAT 7 app over its stored records, the one way every
//! Rust host runs it: the IDE's app screen (crate ui `app_express`), Exponential
//! Desktop's shell (crate eengine-runner) and the round screen (crate app-host).
//!
//! - [`project`]: the envelope → the screens' package (`host::view` of crate
//!   eengine-express: the format 6 shape the eUI host paints, MARKED with
//!   `express: {actions}`) + the body the engine runs (`engineBody`).
//! - [`plan`]: a press of one of the view's engine actions runs the action
//!   through the engine over the app's rows; a commit becomes the
//!   `records_batch` writes (`host::changes`, PascalCase kinds), the `ui`
//!   effects and the ports' calls ([`Planned`]). A refusal or a
//!   rollback lands nothing ([`Refused`]).
//!
//! The engine's ports (#VAPP-340, express-host.json `portCallCases` /
//! `outboxCases`): the built-in `ui` kind, the `exponential` kind and the
//! device kinds this host serves (`eengine::express_ports`, device-ports.json);
//! any other answers `portUnavailable`. A `read`
//! is answered by the host, one at a time ([`Step::Read`]).
//!
//! Tested where it runs: crate ui `app_express`, over the same envelopes.

mod app;
mod devices;

pub use app::{add_shell_calls, is_envelope, view, ActionRun, App, Kinds7, MAIL_CALLS, SYSTEM_CALLS};
pub use devices::Devices;

use eengine::express_ports;
use eengine_express::host;
use serde_json::{json, Map, Value};

/// A format 7 envelope projected for this host.
#[derive(Debug, Clone, PartialEq)]
pub struct Projected {
    /// The screens' package (format 6 shape, marked).
    pub view: Value,
    /// The body the engine runs (the keys engine 1 parses).
    pub engine_body: Value,
}

/// The envelope's projection, `Err(why)` = refused (`format`, `version`,
/// `kind`, `body`): the host paints nothing of it. `devices` = the device
/// port kinds this host serves (#AOS-3).
pub fn project(envelope: &Value, devices: &[String]) -> Result<Projected, String> {
    let v = host::view(envelope);
    if let Some(why) = v.get("refused").and_then(Value::as_str) {
        return Err(why.to_string());
    }
    // #VAPP-340: the screens' direct `exponential_*` calls the body declares
    // run as format 6 ran them (express-host.json `functionCases`).
    let mut view = v["view"].clone();
    view["functions"] = json!(express_ports::host_functions(&envelope["body"], devices));
    Ok(Projected { view, engine_body: v["engineBody"].clone() })
}

/// What a committed run lands (the pure part of [`plan`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Planned {
    /// `apps.records.batch` writes.
    pub writes: Vec<Value>,
    /// `ui.setSurface` writes, in step order.
    pub sets: Vec<(String, Value)>,
    /// `ui.toast`: (message, tone).
    pub toasts: Vec<(String, String)>,
    /// `ui.navigate`: the last one (screen, params).
    pub navigate: Option<(String, Map<String, Value>)>,
    /// #VAPP-340: the ports' calls (`{function, args}`), in step
    /// order: each gated before the commit, run after it.
    pub calls: Vec<Value>,
}

/// One engine run of [`plan`]: a `read` call it needs answered first
/// (`{function, args}`; then run again with one more answer), or done.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Read(Value),
    Done(Planned),
}

/// Why an action landed nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The app said no: its message (a `require`), else the code.
    App(String),
    /// This host can't run it (a package or a port it doesn't serve).
    Host(String),
}

impl From<Refused> for String {
    fn from(r: Refused) -> String {
        match r {
            Refused::App(m) | Refused::Host(m) => m,
        }
    }
}

/// One run's inputs that are not the app's.
pub struct RunInputs<'a> {
    pub now_ms: i64,
    pub rand_hex: &'a str,
    pub device: &'a str,
    /// The day and the member an action's own `today` and `me` inputs get
    /// (#VAPP-328; `now` is the clock's); `None` = not filled.
    pub today: Option<&'a str>,
    pub me: Option<&'a str>,
    /// The device port kinds this host serves (#AOS-3).
    pub devices: &'a [String],
}

/// The engine's ports on this host: the `exponential` reads, replayed
/// ([`express_ports::Replay`]); `ui` ops are effects (never called here).
struct Ports(express_ports::Replay);

impl eengine_express::PortHost for Ports {
    fn call(&mut self, _package: &str, port: &str, op: &str, args: &Value) -> Result<Value, String> {
        self.0.answer(port, op, args)
    }
}

/// Past this many `read` answers a run stops (a loop that never settles).
pub const MAX_PORT_READS: usize = 32;

/// The words of an action that draws a `seq` number (express-host.json `seqRefused`).
pub const SEQ_REFUSED: &str = "This app can't give out numbers yet.";

/// `{op: insert|update|delete, kind, id, data?}` (`host::changes`) → the
/// `apps.records.batch` write.
pub fn batch_write(change: &Value) -> Option<Value> {
    let (kind, id) = (change.get("kind")?.as_str()?, change.get("id")?.as_str()?);
    let data = change.get("data").cloned().unwrap_or_else(|| json!({}));
    Some(match change.get("op")?.as_str()? {
        "insert" => json!({ "op": "upsert", "kind": kind, "data": data, "newId": id }),
        "update" => json!({ "op": "upsert", "kind": kind, "id": id, "data": data }),
        "delete" => json!({ "op": "delete", "id": id }),
        _ => return None,
    })
}

/// Run `action` of the app (`app_id` = the apps row) over its stored `rows`
/// (`{id, kind, data}`) with the `read` answers so far: `Ok(Done)` =
/// committed (what to land), `Ok(Read)` = a read to answer first, `Err` =
/// why nothing lands.
pub fn plan(app_id: &str, envelope: &Value, rows: &[Value], action: &str, args: &Value, inputs: &RunInputs<'_>, answers: &[Result<Value, String>]) -> Result<Step, Refused> {
    let projected = project(envelope, inputs.devices).map_err(|why| Refused::Host(format!("the app's package: {why}")))?;
    let body = &envelope["body"];
    let package = envelope.get("id").and_then(Value::as_str).unwrap_or_default();
    let rows = Value::Array(rows.to_vec());
    let state = host::state(&json!({ "body": body, "rows": rows })).map_err(Refused::Host)?;
    let now = eengine_core::value::format_datetime(inputs.now_ms);
    let filled = json!({ "now": now, "today": inputs.today, "me": inputs.me });
    let args = host::args(&json!({ "body": body, "action": action, "args": args, "rows": rows, "inputs": filled })).map_err(Refused::App)?;
    let request = json!({
        "package": package,
        "body": projected.engine_body,
        "portKinds": express_ports::served_kinds(inputs.devices),
        "state": state,
        "invocation": {
            "action": action,
            "args": args,
            "origin": "gesture",
            "now": now,
            "rand": inputs.rand_hex,
            "device": inputs.device,
        },
        // #VAPP-337: the ui effects in the screens' forms (`screenArgs`).
        "screenForms": true,
    });
    let mut ports = Ports(express_ports::Replay::new(body.clone(), inputs.devices.to_vec(), answers.to_vec()));
    let answer = eengine_express::run(&request.to_string(), &mut ports).map_err(Refused::Host)?;
    let answer: Value = serde_json::from_str(&answer).map_err(|e| Refused::Host(e.to_string()))?;
    if let Some(call) = ports.0.pending.take() {
        return Ok(Step::Read(call));
    }
    if answer["outcome"] != "committed" {
        let code = answer["code"].as_str().unwrap_or("rolledBack");
        return Err(Refused::App(answer["message"].as_str().unwrap_or(code).to_string()));
    }
    // No host stores `$seq` yet: a number drawn here would be drawn again.
    if answer["state"]["$seq"].as_array().is_some_and(|s| !s.is_empty()) {
        return Err(Refused::Host(SEQ_REFUSED.into()));
    }
    let released = express_ports::outbox(body, inputs.devices, &answer["outbox"]);
    if let Some(error) = released["error"].as_str() {
        return Err(Refused::Host(error.to_string()));
    }
    let changes = host::changes(&json!({ "app": app_id, "body": body, "rows": rows, "post": answer["state"] })).map_err(Refused::Host)?;
    let mut out = Planned { writes: changes["changes"].as_array().into_iter().flatten().filter_map(batch_write).collect(), ..Planned::default() };
    out.calls = released["calls"].as_array().into_iter().flatten().map(|c| json!({ "function": c["function"], "args": c["args"] })).collect();
    for e in released["ui"].as_array().into_iter().flatten() {
        let a = &e["args"];
        match e["op"].as_str() {
            Some("setSurface") => out.sets.push((a["path"].as_str().unwrap_or_default().to_string(), a.get("value").cloned().unwrap_or(Value::Null))),
            Some("toast") => out.toasts.push((a["message"].as_str().unwrap_or_default().to_string(), a["tone"].as_str().unwrap_or("info").to_string())),
            Some("navigate") => {
                out.navigate = Some((a["screen"].as_str().unwrap_or_default().to_string(), a["params"].as_object().cloned().unwrap_or_default()));
            }
            _ => {}
        }
    }
    Ok(Step::Done(out))
}
