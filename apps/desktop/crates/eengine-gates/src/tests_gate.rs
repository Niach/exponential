//! Gate 7: the package's `tests` pass against recorded port fixtures.
//!
//! One truth: every test runs through eengine-core's install-time runner
//! (`packtest::run_tests`, the #VAPP-315 shape `{given: {state, inputs?},
//! run, expect: {outcome, code?, message?, state?, outbox?, records?,
//! effects?}}`). On top of it, this gate:
//! - reads the compiler's `test` blocks too (a2ui-express 0.4: `given:
//!   {Kind: [rows]}`, `run.inputs`, `expect.checks`), normalized to that
//!   shape: rows get their defaults and, without `id`,
//!   `hex(blake3("exp.test.id.v1" ‖ "Kind/i"))[..32]`; `run.inputs` move to
//!   `given.inputs`;
//! - answers a port call the test did not record from the caller's
//!   recorded fixtures (IMAP, HTTP, codec…), in call order; nobody = `noFixture`;
//! - evaluates `checks` (CEL over the action's params) on the post-state,
//!   as `require` steps of a probe action with the same params, so `Ref`s
//!   read the committed records.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value as Json};

use eengine_core::eval::State;
use eengine_core::ir::parse_body;
use eengine_core::packtest::{run_tests, state_from_json};
use eengine_core::run::{run as run_action, Invocation, Origin, Outcome, PortHost};
use eengine_core::value::{hash32, parse_datetime, to_json, Value};

use crate::gen::{record_of, test_id};
use crate::{App, GateResult, Options, Reason};

const PROBE: &str = "_gate_check";
const NO_INPUT: &str = "no recorded input for ";

/// A test in the #VAPP-315 shape.
fn normalize(app: &App, t: &Json) -> Result<Json, String> {
    let mut t = t.clone();
    let given = t.get("given").cloned().unwrap_or(json!({}));
    if given.get("state").is_none() {
        let mut state = Map::new();
        for (kind, rows) in given.as_object().cloned().unwrap_or_default() {
            let mut out = Vec::new();
            for (i, r) in rows.as_array().ok_or_else(|| format!("given.{kind}: a list"))?.iter().enumerate() {
                let rec = record_of(&app.body, app.kinds, &kind, r).map_err(|e| format!("given: {e}"))?;
                let mut o = match to_json(&Value::Record(rec)) {
                    Json::Object(o) => o,
                    _ => Map::new(),
                };
                let id = r.get("id").and_then(Json::as_str).map(str::to_string).unwrap_or_else(|| test_id(&format!("{kind}/{i}")));
                o.insert("id".into(), json!(id));
                out.push(Json::Object(o));
            }
            state.insert(kind, Json::Array(out));
        }
        t["given"] = json!({"state": state});
    }
    if let Some(inputs) = t.pointer("/run/inputs").cloned() {
        t["given"]["inputs"] = inputs;
        if let Some(r) = t.get_mut("run").and_then(Json::as_object_mut) {
            r.remove("inputs");
        }
    }
    Ok(t)
}

fn one(app: &App, opts: &Options, raw: &Json) -> Result<(), String> {
    let mut t = normalize(app, raw)?;
    let mut body = app.body_json.clone();
    for _ in 0..64 {
        body["tests"] = json!([t]);
        let res = run_tests(&app.package, &body, &app.body, app.kinds);
        match res.first().and_then(|r| r.failure.clone()) {
            None => return checks(app, &t),
            Some(f) => {
                let Some(call) = f.strip_prefix(NO_INPUT) else { return Err(f) };
                let (port, op) = call.split_once('.').ok_or_else(|| f.clone())?;
                let kind = app.body.ports.get(port).map(|p| p.kind.as_str()).unwrap_or("");
                let hit = opts.fixtures.iter().find(|r| (r.port == port || r.port == kind) && r.op == op).ok_or_else(|| format!("no recorded fixture for {call}"))?;
                let mut input = json!({"port": port, "op": op});
                match &hit.result {
                    Ok(v) => input["result"] = v.clone(),
                    Err(e) => input["error"] = json!(e),
                }
                if !t["given"]["inputs"].is_array() {
                    t["given"]["inputs"] = json!([]);
                }
                t["given"]["inputs"].as_array_mut().expect("an array").push(input);
            }
        }
    }
    Err("more than 64 port calls".into())
}

struct Replay(Vec<Json>, usize);
impl PortHost for Replay {
    fn call(&mut self, _: &str, _: &str, _: &str, _: &Json) -> Result<Json, String> {
        let i = self.0.get(self.1).cloned().unwrap_or(Json::Null);
        self.1 += 1;
        match i.get("error") {
            Some(e) => Err(e.as_str().unwrap_or("").to_string()),
            None => Ok(i.get("result").cloned().unwrap_or(Json::Null)),
        }
    }
}

/// `expect.checks`: re-run (same invocation, same answers) for the post-state, then the probe.
fn checks(app: &App, t: &Json) -> Result<(), String> {
    let list = t.pointer("/expect/checks").and_then(Json::as_array).cloned().unwrap_or_default();
    if list.is_empty() {
        return Ok(());
    }
    let state = state_from_json(t.pointer("/given/state").unwrap_or(&Json::Null), &app.body, app.kinds)?;
    let r = &t["run"];
    let inv = Invocation {
        action: r.get("action").and_then(Json::as_str).ok_or("run.action")?.to_string(),
        args: r.get("args").and_then(Json::as_object).cloned().unwrap_or_default(),
        origin: Origin::parse(r.get("origin").and_then(Json::as_str).unwrap_or("gesture")).ok_or("run.origin")?,
        now: r.get("now").and_then(Json::as_str).map_or(Some(0), parse_datetime).ok_or("run.now")?,
        rand: r.get("rand").and_then(Json::as_str).map_or(Some([0; 32]), hash32).ok_or("run.rand")?,
        device: r.get("device").and_then(Json::as_str).unwrap_or("test").to_string(),
        fuel: r.get("fuel").and_then(Json::as_u64),
    };
    let inputs = t.pointer("/given/inputs").and_then(Json::as_array).cloned().unwrap_or_default();
    let post = match run_action(&app.package, &app.body, app.kinds, &state, &BTreeMap::new(), &inv, &mut Replay(inputs, 0)) {
        Outcome::Committed(c) => c.state,
        // rolled back or refused: the checks read the unchanged store
        _ => state,
    };
    probe(app, &inv, &post, &list)
}

/// Run `checks` as `require` steps of a probe action over the post-state.
fn probe(app: &App, run: &Invocation, state: &State, checks: &[Json]) -> Result<(), String> {
    let mut body = app.body_json.clone();
    let params = body.pointer(&format!("/actions/{}/params", run.action)).cloned().unwrap_or(json!([]));
    let steps: Vec<Json> = checks.iter().enumerate().map(|(i, c)| json!({"op": "require", "expr": c, "else": format!("\"{i}\"")})).collect();
    body["actions"][PROBE] = json!({"params": params, "uses": [], "steps": steps});
    let body = parse_body(&body).map_err(|e| format!("checks: {}", e.path))?;
    let inv = Invocation { action: PROBE.into(), origin: Origin::Gesture, rand: [1u8; 32], ..run.clone() };
    match run_action(&app.package, &body, app.kinds, state, &BTreeMap::new(), &inv, &mut Replay(Vec::new(), 0)) {
        Outcome::Committed(_) => Ok(()),
        Outcome::RolledBack { failure, .. } if failure.code == "require" => {
            let i: usize = failure.message.as_deref().and_then(|m| m.parse().ok()).unwrap_or(0);
            Err(format!("check failed: {}", checks.get(i).and_then(Json::as_str).unwrap_or("?")))
        }
        Outcome::RolledBack { failure, .. } | Outcome::Refused(failure) => {
            Err(format!("check could not run: {}{}", failure.code, failure.path.map(|p| format!(" at {p}")).unwrap_or_default()))
        }
    }
}

pub fn run(app: &App, opts: &Options) -> GateResult {
    let mut g = GateResult::new(7);
    let tests = app.body_json.get("tests").and_then(Json::as_array).cloned().unwrap_or_default();
    g.stats.insert("tests".into(), tests.len() as u64);
    if tests.is_empty() {
        if opts.allow_no_tests {
            g.notes.push(Reason::new("noTests", "/tests"));
        } else {
            g.reasons.push(Reason::new("noTests", "/tests"));
        }
        return g.settle();
    }
    let mut passed = 0;
    for (i, t) in tests.iter().enumerate() {
        let name = t.get("name").and_then(Json::as_str).unwrap_or("?");
        match one(app, opts, t) {
            Ok(()) => passed += 1,
            Err(why) => {
                let code = if why.starts_with("no recorded fixture") { "noFixture" } else { "testFailed" };
                g.reasons.push(Reason::with(code, format!("/tests/{i}"), format!("{name}: {why}")));
            }
        }
    }
    g.stats.insert("passed".into(), passed);
    g.settle()
}
