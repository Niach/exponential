//! A package's own `tests` (spec A4; shape: `express-package.json`
//! `$defs.test.$comment`, VAPP-315 + VAPP-314): `given` {state?, inputs?},
//! `run` {action, args, inputs?, origin?, now?, rand?, device?, fuel?},
//! `expect` {outcome: committed | rolledBack | refused, code?, message?,
//! state?, outbox?, records?, effects?, checks?}. `checks` see the run's args,
//! `now` and every record kind's name as the list of its committed rows.
//! Run at install and in the dataset gates.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde_json::{Map, Value as Json};

use crate::eval::{Ctx, Env, State};
use crate::ir::{Body, PortKind};
use crate::run::{bind_args, run, Invocation, Origin, Outcome, PortHost, Shp};
use crate::value::{from_json, hash32, parse_datetime, to_json, Ty, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResult {
    pub name: String,
    /// None = passed.
    pub failure: Option<String>,
}

struct Given {
    inputs: Vec<Json>,
    next: usize,
    mismatch: Option<String>,
}

impl PortHost for Given {
    fn call(&mut self, _package: &str, port: &str, op: &str, args: &Json) -> Result<Json, String> {
        let Some(i) = self.inputs.get(self.next).cloned() else {
            self.mismatch.get_or_insert_with(|| format!("no recorded input for {port}.{op}"));
            return Err("no recorded input".into());
        };
        self.next += 1;
        let same = i.get("port").and_then(Json::as_str) == Some(port) && i.get("op").and_then(Json::as_str) == Some(op) && i.get("args").is_none_or(|a| a == args);
        if !same {
            self.mismatch.get_or_insert_with(|| format!("input {} does not match {port}.{op}", self.next - 1));
            return Err("input mismatch".into());
        }
        match i.get("error") {
            Some(e) => Err(e.as_str().unwrap_or("").to_string()),
            None => Ok(i.get("result").cloned().unwrap_or(Json::Null)),
        }
    }
}

/// The store in the JSON form: kind -> rows with `id`, by id.
pub fn state_json(st: &State) -> Json {
    let mut out = Map::new();
    for (kind, rows) in &st.kinds {
        if rows.is_empty() {
            continue;
        }
        let list = rows
            .iter()
            .map(|(id, r)| {
                let mut o = match to_json(&Value::Record(r.clone())) {
                    Json::Object(o) => o,
                    _ => Map::new(),
                };
                o.insert("id".into(), Json::String(id.clone()));
                Json::Object(o)
            })
            .collect();
        out.insert(kind.clone(), Json::Array(list));
    }
    Json::Object(out)
}

/// Read a store from the JSON form through the package's shapes.
pub fn state_from_json(j: &Json, body: &Body, kinds: &BTreeMap<String, PortKind>) -> Result<State, String> {
    let mut st = State::default();
    let Some(o) = j.as_object() else { return Ok(st) };
    for (kind, rows) in o {
        for r in rows.as_array().ok_or_else(|| format!("state.{kind}"))? {
            let id = r.get("id").and_then(Json::as_str).ok_or_else(|| format!("state.{kind}: a row without id"))?.to_string();
            let rec = match body.records.get(kind) {
                // a package kind: missing stored fields take their default
                // (null when optional), computed fields are never stored
                Some(k) => {
                    let row = r.as_object().ok_or_else(|| format!("state.{kind}.{id}"))?;
                    for key in row.keys() {
                        if key != "id" && !k.fields.contains_key(key) {
                            return Err(format!("state.{kind}.{id}.{key}"));
                        }
                    }
                    let mut rec = crate::eval::Record::new();
                    for (name, f) in &k.fields {
                        if f.computed.is_some() {
                            continue;
                        }
                        let ty = f.ty.clone().ok_or_else(|| format!("state.{kind}.{id}.{name}"))?;
                        let j = match (row.get(name), &f.default) {
                            (Some(v), _) => v.clone(),
                            (None, Some(d)) => d.clone(),
                            (None, None) => Json::Null,
                        };
                        let v = from_json(&j, &ty, &Shp(body, kinds)).map_err(|_| format!("state.{kind}.{id}.{name}"))?;
                        rec.insert(name.clone(), v);
                    }
                    rec
                }
                None => match from_json(r, &Ty::Named(kind.clone()), &Shp(body, kinds)) {
                    Ok(Value::Record(rec)) => rec,
                    _ => return Err(format!("state.{kind}.{id}")),
                },
            };
            st.kinds.entry(kind.clone()).or_default().insert(id, rec);
        }
    }
    Ok(st)
}

fn partial_eq(want: &Json, got: &Json) -> bool {
    match (want, got) {
        (Json::Null, Json::Null) => true,
        (Json::Object(w), Json::Object(g)) => w.iter().all(|(k, v)| match g.get(k) {
            Some(x) => partial_eq(v, x),
            None => v.is_null(),
        }),
        (Json::Array(w), Json::Array(g)) => w.len() == g.len() && w.iter().zip(g).all(|(a, b)| partial_eq(a, b)),
        (w, g) => w == g,
    }
}

/// Each partial row matches a DISTINCT row (greedy is enough for tests);
/// `exact` = as many rows as partials.
fn multiset(partials: &[Json], rows: &[Json], exact: bool) -> bool {
    if exact && partials.len() != rows.len() {
        return false;
    }
    let mut used = alloc::vec![false; rows.len()];
    partials.iter().all(|p| match rows.iter().enumerate().position(|(i, r)| !used[i] && partial_eq(p, r)) {
        Some(i) => {
            used[i] = true;
            true
        }
        None => false,
    })
}

fn one(package: &str, body: &Body, kinds: &BTreeMap<String, PortKind>, t: &Json) -> Result<(), String> {
    let given = t.get("given").cloned().unwrap_or(Json::Null);
    let state = state_from_json(given.get("state").unwrap_or(&Json::Null), body, kinds)?;
    let r = t.get("run").ok_or("no run")?;
    let inv = Invocation {
        action: r.get("action").and_then(Json::as_str).ok_or("run.action")?.to_string(),
        args: r.get("args").and_then(Json::as_object).cloned().unwrap_or_default(),
        origin: Origin::parse(r.get("origin").and_then(Json::as_str).unwrap_or("gesture")).ok_or("run.origin")?,
        now: r.get("now").and_then(Json::as_str).map_or(Some(0), parse_datetime).ok_or("run.now")?,
        rand: r.get("rand").and_then(Json::as_str).map_or(Some([0; 32]), hash32).ok_or("run.rand")?,
        device: r.get("device").and_then(Json::as_str).unwrap_or("test").to_string(),
        fuel: r.get("fuel").and_then(Json::as_u64),
    };
    // port answers: `given.inputs` (converter) or `run.inputs` (compiler), in call order
    let mut inputs = given.get("inputs").and_then(Json::as_array).cloned().unwrap_or_default();
    inputs.extend(r.get("inputs").and_then(Json::as_array).cloned().unwrap_or_default());
    let mut host = Given { inputs, next: 0, mismatch: None };
    let outcome = run(package, body, kinds, &state, &BTreeMap::new(), &inv, &mut host);
    if let Some(m) = host.mismatch {
        return Err(m);
    }
    let e = t.get("expect").ok_or("no expect")?;
    let want = e.get("outcome").and_then(Json::as_str).unwrap_or("committed");
    let (got, failure, committed) = match &outcome {
        Outcome::Committed(c) => ("committed", None, Some(c)),
        Outcome::RolledBack { failure, .. } => ("rolledBack", Some(failure), None),
        Outcome::Refused(f) => ("refused", Some(f), None),
    };
    if got != want {
        return Err(format!("outcome {got}{}, expected {want}", failure.map(|f| format!(" ({})", f.code)).unwrap_or_default()));
    }
    if let Some(f) = failure {
        if let Some(code) = e.get("code").and_then(Json::as_str) {
            if f.code != code {
                return Err(format!("code {}, expected {code}", f.code));
            }
        }
        if let Some(m) = e.get("message").and_then(Json::as_str) {
            if f.message.as_deref() != Some(m) {
                return Err(format!("message {:?}, expected {m}", f.message));
            }
        }
    }
    let Some(c) = committed else { return Ok(()) };
    let st = state_json(&c.state);
    if let Some(s) = e.get("state") {
        if !partial_eq(s, &st) || s.as_object().map(|o| o.len()) != st.as_object().map(|o| o.len()) {
            return Err("state differs".into());
        }
    }
    if let Some(recs) = e.get("records").and_then(Json::as_object) {
        for (kind, partials) in recs {
            let rows = st.get(kind).and_then(Json::as_array).cloned().unwrap_or_default();
            if !multiset(partials.as_array().map(|a| a.as_slice()).unwrap_or(&[]), &rows, true) {
                return Err(format!("records.{kind} differ"));
            }
        }
    }
    let outbox: Vec<Json> = c.outbox.iter().map(|o| serde_json::json!({"port": o.port, "op": o.op, "args": o.args})).collect();
    if let Some(ob) = e.get("outbox").and_then(Json::as_array) {
        if !multiset(ob, &outbox, true) {
            return Err("outbox differs".into());
        }
    }
    if let Some(eff) = e.get("effects").and_then(Json::as_array) {
        if !multiset(eff, &outbox, false) {
            return Err("effects missing".into());
        }
    }
    // `checks`: CEL Bools over the committed state, the run's args and `now` in scope
    if let Some(checks) = e.get("checks").and_then(Json::as_array) {
        let action = body.actions.get(&inv.action).ok_or("run.action")?;
        let mut vars = bind_args(body, kinds, action, &inv.args).map_err(|f| format!("run.args ({})", f.code))?;
        vars.push(("now".into(), Value::DateTime(inv.now)));
        // every record kind is a name for its rows after the commit (refs
        // in id order): `size(Incoming) == 1`, `BackupState[0].cursor == "c"`,
        // `Invoice.exists(i, i.number == "RE-1")`
        for kind in body.records.keys() {
            let refs = c.state.kinds.get(kind).map(|m| m.keys().map(|id| Value::Ref(kind.clone(), id.clone())).collect()).unwrap_or_default();
            vars.push((kind.clone(), Value::List(refs)));
        }
        for (i, chk) in checks.iter().enumerate() {
            let src = chk.as_str().ok_or_else(|| format!("checks/{i}"))?;
            let ast = crate::cel::parse(src).map_err(|e| format!("checks/{i}: {}", e.code))?;
            let mut fuel = crate::typeck::FUEL;
            let mut blobs = BTreeMap::new();
            let mut ctx = Ctx { body, state: &c.state, fuel: &mut fuel, blobs: &mut blobs };
            match ctx.eval(&ast, &Env { vars: &vars, this: None }) {
                Ok(Value::Bool(true)) => {}
                Ok(_) => return Err(format!("check failed: {src}")),
                Err(e) => return Err(format!("check {src}: {}", e.code)),
            }
        }
    }
    Ok(())
}

/// Run every test of a body (its JSON, as loaded).
pub fn run_tests(package: &str, body_json: &Json, body: &Body, kinds: &BTreeMap<String, PortKind>) -> Vec<TestResult> {
    let tests = body_json.get("tests").and_then(Json::as_array).cloned().unwrap_or_default();
    tests
        .iter()
        .enumerate()
        .map(|(i, t)| TestResult { name: t.get("name").and_then(Json::as_str).map(|s| s.to_string()).unwrap_or_else(|| format!("test {i}")), failure: one(package, body, kinds, t).err() })
        .collect()
}
