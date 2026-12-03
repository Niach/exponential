//! Gate 7: the package's `tests` pass against recorded port fixtures.
//!
//! One truth: every test runs through eengine-core's install-time runner
//! (`packtest::run_tests`), which reads the one test shape the compiler
//! (a2ui-express ≥ 0.4.1) and the 6 → 7 converter both write. On top of it,
//! this gate answers a port call the test did not record from the caller's
//! recorded fixtures (IMAP, HTTP, codec…), in call order; a call nobody
//! recorded fails the test (`noFixture`).

use serde_json::{json, Value as Json};

use eengine_core::packtest::run_tests;

use crate::{App, GateResult, Options, Reason};

const NO_INPUT: &str = "no recorded input for ";

fn one(app: &App, opts: &Options, t: &Json) -> Result<(), String> {
    let mut t = t.clone();
    let mut body = app.body_json.clone();
    for _ in 0..64 {
        body["tests"] = json!([t]);
        let res = run_tests(&app.package, &body, &app.body, app.kinds);
        let Some(f) = res.first().and_then(|r| r.failure.clone()) else { return Ok(()) };
        let Some(call) = f.strip_prefix(NO_INPUT) else { return Err(f) };
        let (port, op) = call.split_once('.').ok_or_else(|| f.clone())?;
        let kind = app.body.ports.get(port).map(|p| p.kind.as_str()).unwrap_or("");
        let hit = opts.fixtures.iter().find(|r| (r.port == port || r.port == kind) && r.op == op).ok_or_else(|| format!("no recorded fixture for {call}"))?;
        let mut input = json!({"port": port, "op": op});
        match &hit.result {
            Ok(v) => input["result"] = v.clone(),
            Err(e) => input["error"] = json!(e),
        }
        // the runner reads `given.inputs` before `run.inputs`: the fallback goes after both
        if !t["run"]["inputs"].is_array() {
            t["run"]["inputs"] = json!([]);
        }
        t["run"]["inputs"].as_array_mut().expect("an array").push(input);
    }
    Err("more than 64 port calls".into())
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
