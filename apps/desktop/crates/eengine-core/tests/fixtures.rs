//! Replays every `packages/eengine/fixtures/express-*.json` case (VAPP-311)
//! against eengine-core. The fixtures are the spec; a failure here is a
//! divergence from it.

use std::collections::{BTreeMap, BTreeSet};

use eengine_core::cel;
use eengine_core::check::{check, Grant, Installed, LoadContext, UseEntry, Verdict};
use eengine_core::dec::{Dec, DecError};
use eengine_core::envelope;
use eengine_core::eval::{Ctx, Env, Record, State};
use eengine_core::ir::{builtin_kinds, parse_body, parse_port_kinds, Body, PortKind};
use eengine_core::log::entry_hash;
use eengine_core::root::{empty_root, leaf, root_of};
use eengine_core::run::{run, Invocation, Origin, Outcome, PortHost};
use eengine_core::typeck::{Scope, Typer, Var};
use eengine_core::value::{cve_bytes, from_json, hash32, hex, parse_date, parse_datetime, to_json, unhex, File, Ty, Value};
use serde_json::{json, Map, Value as Json};

fn fixture(name: &str) -> Json {
    let path = format!("{}/../../../../packages/eengine/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))).expect("fixture parses")
}

// ---------------------------------------------------------------- package

#[test]
fn envelope_cases() {
    let f = fixture("express-package.json");
    for c in f["envelopeCases"].as_array().unwrap() {
        let id = c["id"].as_str().unwrap();
        let kinds: BTreeSet<String> = match c.get("hostPortKinds") {
            Some(k) => k.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect(),
            None => ["seq", "app"].iter().map(|s| s.to_string()).collect(),
        };
        let got = envelope::load(&c["package"], &kinds);
        let exp = &c["expect"];
        if exp.get("ok").is_some() {
            assert!(got.is_ok(), "{id}: {got:?}");
        } else {
            let r = got.err().unwrap_or_else(|| panic!("{id}: loaded"));
            assert_eq!(r.code, exp["refused"].as_str().unwrap(), "{id}");
            if let Some(d) = exp.get("detail") {
                assert_eq!(r.detail.as_deref(), d.as_str(), "{id}");
            }
        }
    }
}

#[test]
fn grammar_cases_lower_to_valid_ir() {
    let f = fixture("express-grammar.json");
    for c in f["cases"].as_array().unwrap() {
        let id = c["id"].as_str().unwrap();
        parse_body(&c["ir"]["body"]).unwrap_or_else(|e| panic!("{id}: {e:?}"));
    }
}

// ---------------------------------------------------------------- values

fn dec_op(a: Dec, op: &str, b: &str) -> Result<Dec, DecError> {
    match op {
        "+" => a.add(Dec::parse(b)?),
        "-" => a.sub(Dec::parse(b)?),
        "*" => a.mul(Dec::parse(b)?),
        "/" => a.div(Dec::parse(b)?),
        "round" => a.round(b.parse().unwrap()),
        _ => panic!("op {op}"),
    }
}

#[test]
fn decimal_cases() {
    let f = fixture("express-values.json");
    for c in f["decimalCases"].as_array().unwrap() {
        let id = c["id"].as_str().unwrap();
        let a = Dec::parse(c["a"].as_str().unwrap()).unwrap();
        let got = dec_op(a, c["op"].as_str().unwrap(), c["b"].as_str().unwrap());
        match (c.get("value"), got) {
            (Some(v), Ok(d)) => assert_eq!(d.to_text(), v.as_str().unwrap(), "{id}"),
            (None, Err(e)) => {
                let code = match e {
                    DecError::Overflow => "overflow",
                    DecError::DivisionByZero => "divisionByZero",
                    DecError::Parse => "parse",
                };
                assert_eq!(code, c["error"].as_str().unwrap(), "{id}");
            }
            (exp, got) => panic!("{id}: expected {exp:?}, got {got:?}"),
        }
    }
}

fn shapes_body(shapes: &Json) -> Body {
    let mut records = Map::new();
    for (k, v) in shapes.as_object().unwrap() {
        records.insert(k.clone(), v.clone());
    }
    parse_body(&json!({ "records": records })).unwrap()
}

#[test]
fn cel_cases() {
    let f = fixture("express-values.json");
    let body = shapes_body(&f["shapes"]);
    let kinds = BTreeMap::new();
    let typer = Typer::new(&body, &kinds);
    for c in f["celCases"].as_array().unwrap() {
        let id = c["id"].as_str().unwrap();
        let mut tvars = Vec::new();
        let mut vars = Vec::new();
        for (name, v) in c["env"].as_object().unwrap() {
            let ty = Ty::parse(v["type"].as_str().unwrap()).unwrap();
            let ty = match ty {
                Ty::List(i, _) => Ty::List(i, Some(100)),
                t => t,
            };
            vars.push((name.clone(), from_json(&v["value"], &ty, &typer).unwrap_or_else(|e| panic!("{id}: {e:?}"))));
            tvars.push(Var { name: name.clone(), ty, labels: vec![] });
        }
        let exp = &c["expect"];
        let ast = cel::parse(c["expr"].as_str().unwrap()).unwrap_or_else(|e| panic!("{id}: {e:?}"));
        let typed = typer.infer(&ast, &Scope { vars: &tvars, this: None }, None);
        let typed = match typed {
            Err(code) => {
                assert_eq!(Some(code), exp["error"].as_str(), "{id}: type error");
                continue;
            }
            Ok(t) => t,
        };
        let state = State::default();
        let mut fuel = 1_000_000u64;
        let mut blobs = BTreeMap::new();
        let mut ctx = Ctx { body: &body, state: &state, fuel: &mut fuel, blobs: &mut blobs };
        match (ctx.eval(&ast, &Env { vars: &vars, this: None }), exp.get("error")) {
            (Err(e), Some(code)) => assert_eq!(e.code, code.as_str().unwrap(), "{id}"),
            (Ok(v), None) => {
                assert_eq!(to_json(&v), exp["value"], "{id}");
                let want = Ty::parse(exp["type"].as_str().unwrap()).unwrap();
                let got = match &typed.ty {
                    Ty::List(i, _) => Ty::List(i.clone(), None),
                    Ty::Enum(_) => typed.ty.clone(),
                    t => t.clone(),
                };
                let want = match want {
                    Ty::Opt(t) => *t,
                    t => t,
                };
                let got = match got {
                    Ty::Opt(t) => *t,
                    t => t,
                };
                assert_eq!(got.name(), want.name(), "{id}: type");
            }
            (got, exp) => panic!("{id}: got {got:?}, expected error {exp:?}"),
        }
    }
}

// ---------------------------------------------------------------- check

fn merged(base: &Json, body: Option<&Json>) -> Json {
    let mut b = base.clone();
    if let Some(body) = body {
        for (k, v) in body.as_object().unwrap() {
            match k.as_str() {
                "invariants" => {
                    let arr = b["invariants"].as_array_mut().unwrap();
                    if v.as_array().unwrap().is_empty() {
                        arr.clear();
                    } else {
                        arr.extend(v.as_array().unwrap().iter().cloned());
                    }
                }
                _ => {
                    let section = b.as_object_mut().unwrap().entry(k.clone()).or_insert(json!({}));
                    for (name, def) in v.as_object().unwrap() {
                        section[name] = def.clone();
                    }
                }
            }
        }
    }
    b
}

fn host_kinds(port_kinds: &Json) -> BTreeMap<String, PortKind> {
    let mut kinds = builtin_kinds();
    let parsed = parse_port_kinds(port_kinds).unwrap();
    for (k, v) in parsed {
        if !v.builtin {
            kinds.insert(k, v);
        }
    }
    kinds
}

fn diags(list: &Json) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = list.as_array().unwrap().iter().map(|e| (e["code"].as_str().unwrap().into(), e["path"].as_str().unwrap().into())).collect();
    v.sort();
    v
}

#[test]
fn check_cases() {
    let f = fixture("express-check.json");
    let kinds = host_kinds(&f["portKinds"]);
    let mut n = 0;
    for list in ["typeCases", "totalityCases", "portCases", "labelCases", "syncCases"] {
        for c in f[list].as_array().unwrap() {
            n += 1;
            let id = c["id"].as_str().unwrap();
            let body = parse_body(&merged(&f["base"], c.get("body"))).unwrap_or_else(|e| panic!("{id}: ir {e:?}"));
            let ctx = LoadContext {
                uses: c.get("uses").and_then(Json::as_array).map(|a| {
                    a.iter().map(|u| UseEntry { kind: u["kind"].as_str().unwrap().into(), id: u["id"].as_str().unwrap().into(), major: u["major"].as_u64().unwrap(), hash: u["hash"].as_str().unwrap().into() }).collect()
                }).unwrap_or_default(),
                installed: c.get("installed").and_then(Json::as_object).map(|m| {
                    m.iter().map(|(k, i)| (k.clone(), Installed {
                        hash: i["hash"].as_str().unwrap().into(),
                        records: i["records"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().into()).collect(),
                        actions: i["actions"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().into()).collect(),
                    })).collect()
                }).unwrap_or_default(),
                grants: c.get("grants").and_then(Json::as_object).map(|g| {
                    g.iter().map(|(k, v)| (k.clone(), Grant {
                        ops: v["ops"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().into()).collect(),
                        scope: v["scope"].as_object().cloned().unwrap_or_default(),
                    })).collect()
                }),
            };
            let got = check(&body, &kinds, &ctx);
            let exp = &c["expect"];
            match got {
                Verdict::Ok { warnings, disabled } => {
                    assert!(exp.get("ok").is_some(), "{id}: ok (warnings {warnings:?}), expected {exp}");
                    let w: Vec<(String, String)> = warnings.into_iter().map(|d| (d.code, d.path)).collect();
                    assert_eq!(w, exp.get("warnings").map(diags).unwrap_or_default(), "{id}: warnings");
                    let want: Vec<String> = exp.get("disabled").and_then(Json::as_array).map(|a| a.iter().map(|x| x.as_str().unwrap().into()).collect()).unwrap_or_default();
                    assert_eq!(disabled, want, "{id}: disabled");
                }
                Verdict::Errors(e) => {
                    let got: Vec<(String, String)> = e.into_iter().map(|d| (d.code, d.path)).collect();
                    assert_eq!(Some(got.clone()), exp.get("errors").map(diags), "{id}: errors {got:?}");
                }
                Verdict::Refused(e) => {
                    let got: Vec<(String, String)> = e.into_iter().map(|d| (d.code, d.path)).collect();
                    assert_eq!(Some(got.clone()), exp.get("refused").map(diags), "{id}: refused {got:?}");
                }
            }
        }
    }
    assert!(n > 60);
}

// ---------------------------------------------------------------- actions

struct Replay {
    inputs: Vec<Json>,
    next: usize,
}

impl PortHost for Replay {
    fn call(&mut self, _package: &str, port: &str, op: &str, args: &Json) -> Result<Json, String> {
        let i = self.inputs.get(self.next).unwrap_or_else(|| panic!("no recorded input for {port}.{op}")).clone();
        self.next += 1;
        assert_eq!((i["port"].as_str(), i["op"].as_str()), (Some(port), Some(op)), "input order");
        assert_eq!(&i["args"], args, "input args");
        match i.get("error") {
            Some(e) => Err(e.as_str().unwrap().into()),
            None => Ok(i["result"].clone()),
        }
    }
}

struct Shp<'a>(&'a Body, &'a BTreeMap<String, PortKind>);
impl eengine_core::value::Shapes for Shp<'_> {
    fn fields(&self, name: &str) -> Option<Vec<(String, Ty)>> {
        eengine_core::typeck::shape_fields(self.0, self.1, name)
    }
    fn default(&self, name: &str, field: &str) -> Option<serde_json::Value> {
        self.0.records.get(name)?.fields.get(field)?.default.clone()
    }
    fn computed(&self, name: &str, field: &str) -> bool {
        eengine_core::typeck::is_computed(self.0, name, field)
    }
}

fn load_state(j: &Json, body: &Body, kinds: &BTreeMap<String, PortKind>) -> State {
    let mut st = State::default();
    for (kind, rows) in j.as_object().unwrap() {
        for r in rows.as_array().unwrap() {
            let id = r["id"].as_str().unwrap().to_string();
            let Value::Record(rec) = from_json(r, &Ty::Named(kind.clone()), &Shp(body, kinds)).unwrap_or_else(|e| panic!("state {kind}: {e:?}")) else { unreachable!() };
            st.kinds.entry(kind.clone()).or_default().insert(id, rec);
        }
    }
    st
}

fn dump_state(st: &State) -> Json {
    let mut out = Map::new();
    for (kind, rows) in &st.kinds {
        if rows.is_empty() {
            continue;
        }
        let list: Vec<Json> = rows
            .iter()
            .map(|(id, r)| {
                let mut o = match to_json(&Value::Record(r.clone())) {
                    Json::Object(o) => o,
                    _ => unreachable!(),
                };
                o.insert("id".into(), Json::String(id.clone()));
                Json::Object(o)
            })
            .collect();
        out.insert(kind.clone(), Json::Array(list));
    }
    Json::Object(out)
}

#[test]
fn action_cases() {
    let check = fixture("express-check.json");
    let f = fixture("express-actions.json");
    let kinds = host_kinds(&check["portKinds"]);
    let mut base = check["base"].clone();
    for (k, v) in f["extraPorts"].as_object().unwrap() {
        base["ports"][k] = v.clone();
    }
    for (k, v) in f["extraActions"].as_object().unwrap() {
        base["actions"][k] = v.clone();
    }
    let package = f["package"].as_str().unwrap();
    for c in f["cases"].as_array().unwrap() {
        let id = c["id"].as_str().unwrap();
        let body = parse_body(&merged(&base, c.get("body"))).unwrap_or_else(|e| panic!("{id}: ir {e:?}"));
        assert!(matches!(eengine_core::check::check(&body, &kinds, &LoadContext::default()), Verdict::Ok { .. }), "{id}: the case package checks");
        let state = load_state(&c["state"], &body, &kinds);
        let iv = &c["invocation"];
        let inv = Invocation {
            action: iv["action"].as_str().unwrap().into(),
            args: iv["args"].as_object().unwrap().clone(),
            origin: Origin::parse(iv["origin"].as_str().unwrap()).unwrap(),
            now: parse_datetime(iv["now"].as_str().unwrap()).unwrap(),
            rand: hash32(iv["rand"].as_str().unwrap()).unwrap(),
            device: iv["device"].as_str().unwrap().into(),
            fuel: iv.get("fuel").and_then(Json::as_u64),
        };
        let mut host = Replay { inputs: c.get("inputs").and_then(Json::as_array).cloned().unwrap_or_default(), next: 0 };
        let exp = &c["expect"];
        let outcome = run(package, &body, &kinds, &state, &BTreeMap::new(), &inv, &mut host);
        let failure_matches = |fl: &eengine_core::run::Failure| {
            assert_eq!(fl.code, exp["code"].as_str().unwrap(), "{id}: code ({fl:?})");
            for (key, got) in [("message", &fl.message), ("path", &fl.path), ("invariant", &fl.invariant), ("field", &fl.field)] {
                if let Some(want) = exp.get(key) {
                    assert_eq!(got.as_deref(), want.as_str(), "{id}: {key}");
                }
            }
        };
        match outcome {
            Outcome::Refused(fl) => {
                assert_eq!(exp["outcome"], "refused", "{id}: refused {fl:?}");
                failure_matches(&fl);
            }
            Outcome::RolledBack { failure, .. } => {
                assert_eq!(exp["outcome"], "rolledBack", "{id}: rolled back {failure:?}");
                failure_matches(&failure);
            }
            Outcome::Committed(cm) => {
                assert_eq!(exp["outcome"], "committed", "{id}: committed");
                assert_eq!(dump_state(&cm.state), exp["state"], "{id}: state");
                assert_eq!(hex(&cm.pre_root), exp["preRoot"].as_str().unwrap(), "{id}: preRoot");
                assert_eq!(hex(&cm.post_root), exp["postRoot"].as_str().unwrap(), "{id}: postRoot");
                assert_eq!(hex(&cm.args_hash), exp["argsHash"].as_str().unwrap(), "{id}: argsHash");
                let outbox: Vec<Json> = cm.outbox.iter().map(|o| json!({"port": o.port, "op": o.op, "args": o.args, "key": o.key})).collect();
                assert_eq!(Json::Array(outbox), exp["outbox"], "{id}: outbox");
                if let Some(inputs) = exp.get("inputs") {
                    let got: Vec<Json> = cm.inputs.iter().map(|i| json!({"port": i.port, "op": i.op, "hash": hex(&i.hash)})).collect();
                    assert_eq!(&Json::Array(got), inputs, "{id}: inputs");
                }
                if let Some(blobs) = exp.get("blobs") {
                    let got: Vec<Json> = cm.blobs.iter().map(|(h, b)| json!({"hash": format!("blake3:{}", hex(h)), "size": b.len(), "bytes": hex(b)})).collect();
                    assert_eq!(&Json::Array(got), blobs, "{id}: blobs");
                }
                assert_eq!(host.next, host.inputs.len(), "{id}: every input consumed");
            }
        }
    }
}

// ---------------------------------------------------------------- log

fn typed(v: &Json) -> Value {
    let x = &v["v"];
    match v["t"].as_str().unwrap() {
        "null" => Value::Null,
        "bool" => Value::Bool(x.as_bool().unwrap()),
        "int" => Value::Int(x.as_i64().unwrap()),
        "dec" => Value::Dec(Dec::parse(x.as_str().unwrap()).unwrap()),
        "text" => Value::Text(x.as_str().unwrap().into()),
        "date" => Value::Date(x.as_i64().unwrap() as i32),
        "datetime" => Value::DateTime(x.as_i64().unwrap()),
        "enum" => Value::Enum(x.as_str().unwrap().into()),
        "ref" => Value::Ref("K".into(), x.as_str().unwrap().into()),
        "list" => Value::List(x.as_array().unwrap().iter().map(typed).collect()),
        "record" => Value::Record(x.as_object().unwrap().iter().map(|(k, v)| (k.clone(), typed(v))).collect::<Record>()),
        "file" => Value::File(File {
            hash: unhex(x["hash"].as_str().unwrap()).unwrap().try_into().unwrap(),
            name: x["name"].as_str().unwrap().into(),
            mime: x["mime"].as_str().unwrap().into(),
            size: x["size"].as_u64().unwrap(),
        }),
        t => panic!("tag {t}"),
    }
}

#[test]
fn log_cases() {
    let f = fixture("express-log.json");
    assert_eq!(hex(&empty_root()), f["emptyRoot"].as_str().unwrap());
    for c in f["cveCases"].as_array().unwrap() {
        assert_eq!(hex(&cve_bytes(&typed(&c["value"]))), c["hex"].as_str().unwrap(), "{}", c["id"]);
    }
    for c in f["rootCases"].as_array().unwrap() {
        let recs: Vec<(String, String, String, Value)> = c["records"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (r["package"].as_str().unwrap().into(), r["kind"].as_str().unwrap().into(), r["id"].as_str().unwrap().into(), typed(&r["value"])))
            .collect();
        let mut sorted: Vec<_> = recs.iter().collect();
        sorted.sort_by(|a, b| (a.0.as_bytes(), a.1.as_bytes(), a.2.as_bytes()).cmp(&(b.0.as_bytes(), b.1.as_bytes(), b.2.as_bytes())));
        let leaves: Vec<String> = sorted.iter().map(|r| hex(&leaf(&r.0, &r.1, &r.2, &r.3))).collect();
        let want: Vec<String> = c["leaves"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().into()).collect();
        assert_eq!(leaves, want, "{} leaves", c["id"]);
        let root = root_of(recs.iter().map(|r| (r.0.as_str(), r.1.as_str(), r.2.as_str(), &r.3)).collect());
        assert_eq!(hex(&root), c["root"].as_str().unwrap(), "{} root", c["id"]);
    }
    for c in f["entryCases"].as_array().unwrap() {
        let e = &c["entry"];
        assert_eq!(hex(&entry_hash(e)), e["hash"].as_str().unwrap(), "{}", c["id"]);
    }
    let _ = parse_date("2026-12-02").unwrap();
}

/// The log's entries reuse the action cases' roots: they stay in step.
#[test]
fn log_entries_match_action_cases() {
    let f = fixture("express-log.json");
    let a = fixture("express-actions.json");
    let first = a["cases"].as_array().unwrap().iter().find(|c| c["id"] == "issue-commits").unwrap();
    let e = &f["entryCases"][0]["entry"];
    assert_eq!(e["pre"], first["expect"]["preRoot"]);
    assert_eq!(e["post"], first["expect"]["postRoot"]);
    assert_eq!(e["args"], first["expect"]["argsHash"]);
}

/// VAPP-315: the format 6 keys the converter carries over load without meaning.
#[test]
fn format_6_carry_over_keys_load() {
    let body = json!({
        "catalogId": "https://ui.exponential.at/catalogs/core/v1", "theme": {}, "sources": [], "queries": {}, "share": {},
        "records": { "Note": { "title": "Note", "description": "A note", "policy": { "read": "member" }, "fields": { "text": { "type": "Text" } } } }
    });
    parse_body(&body).expect("carry-over keys load");
}

#[test]
fn cross_app_cases() {
    use eengine_core::run::Imported;
    let check = fixture("express-check.json");
    let f = fixture("express-actions.json");
    let kinds = host_kinds(&check["portKinds"]);
    let mut base = check["base"].clone();
    for (k, v) in f["extraPorts"].as_object().unwrap() {
        base["ports"][k] = v.clone();
    }
    for (k, v) in f["extraActions"].as_object().unwrap() {
        base["actions"][k] = v.clone();
    }
    let base_body = parse_body(&base).unwrap();
    let caller = parse_body(&f["crossAppBody"]).unwrap();
    for c in f["crossAppCases"].as_array().unwrap() {
        let id = c["id"].as_str().unwrap();
        let uses = c["uses"].as_array().unwrap().iter().map(|u| UseEntry { kind: u["kind"].as_str().unwrap().into(), id: u["id"].as_str().unwrap().into(), major: u["major"].as_u64().unwrap(), hash: u["hash"].as_str().unwrap().into() }).collect();
        assert!(matches!(check_fn(&caller, &kinds, uses), Verdict::Ok { .. }), "{id}: the caller checks");
        let states: BTreeMap<String, State> = c["imports"].as_object().unwrap().iter().map(|(b, im)| (b.clone(), load_state(&im["state"], &base_body, &kinds))).collect();
        let packages: BTreeMap<String, String> = c["imports"].as_object().unwrap().iter().map(|(b, im)| (b.clone(), im["package"].as_str().unwrap().to_string())).collect();
        let imports: BTreeMap<String, Imported> = states.iter().map(|(b, st)| (b.clone(), Imported { package: &packages[b], body: &base_body, kinds: &kinds, state: st })).collect();
        let state = load_state(&c["state"], &caller, &kinds);
        let iv = &c["invocation"];
        let inv = Invocation {
            action: iv["action"].as_str().unwrap().into(),
            args: iv["args"].as_object().unwrap().clone(),
            origin: Origin::parse(iv["origin"].as_str().unwrap()).unwrap(),
            now: parse_datetime(iv["now"].as_str().unwrap()).unwrap(),
            rand: hash32(iv["rand"].as_str().unwrap()).unwrap(),
            device: iv["device"].as_str().unwrap().into(),
            fuel: None,
        };
        let mut host = Replay { inputs: vec![], next: 0 };
        let exp = &c["expect"];
        match run(c["callerPackage"].as_str().unwrap(), &caller, &kinds, &state, &imports, &inv, &mut host) {
            Outcome::Committed(cm) => {
                assert_eq!(exp["outcome"], "committed", "{id}");
                assert_eq!(dump_state(&cm.state), exp["state"], "{id}: state");
                assert_eq!(hex(&cm.pre_root), exp["preRoot"].as_str().unwrap(), "{id}");
                assert_eq!(hex(&cm.post_root), exp["postRoot"].as_str().unwrap(), "{id}");
                assert_eq!(hex(&cm.args_hash), exp["argsHash"].as_str().unwrap(), "{id}");
                for (b, want) in exp["imported"].as_object().unwrap() {
                    let got = &cm.imported[b];
                    assert_eq!(got.package, want["package"].as_str().unwrap(), "{id}");
                    assert_eq!(dump_state(&got.state), want["state"], "{id}: {b} state");
                    assert_eq!(hex(&got.pre_root), want["preRoot"].as_str().unwrap(), "{id}: {b}");
                    assert_eq!(hex(&got.post_root), want["postRoot"].as_str().unwrap(), "{id}: {b}");
                    assert_eq!(got.outbox.len(), want["outbox"].as_array().unwrap().len(), "{id}: {b} outbox");
                }
            }
            Outcome::RolledBack { failure, .. } => {
                assert_eq!(exp["outcome"], "rolledBack", "{id}: {failure:?}");
                assert_eq!(failure.code, exp["code"].as_str().unwrap(), "{id}");
                assert_eq!(failure.path.as_deref(), exp["path"].as_str(), "{id}");
            }
            Outcome::Refused(f) => panic!("{id}: refused {f:?}"),
        }
    }
}

fn check_fn(body: &Body, kinds: &BTreeMap<String, PortKind>, uses: Vec<UseEntry>) -> Verdict {
    check(body, kinds, &LoadContext { uses, ..Default::default() })
}

/// VAPP-315's builtin `ui` port: effects with an `Any` param land in the outbox.
#[test]
fn ui_port_effects() {
    let kinds = builtin_kinds();
    let body = parse_body(&json!({
        "ports": { "ui": { "kind": "ui", "ops": ["toast", "navigate", "setSurface"], "scope": {} } },
        "actions": { "go": { "params": [], "uses": ["ui"], "steps": [
            { "op": "port", "port": "ui", "call": "toast", "args": { "message": "\"Saved\"" } },
            { "op": "port", "port": "ui", "call": "navigate", "args": { "screen": "\"detail\"", "params": "{\"id\": 7}" } },
            { "op": "port", "port": "ui", "call": "setSurface", "args": { "path": "\"/form/open\"", "value": "[1, 2]" } }
        ] } }
    }))
    .unwrap();
    assert!(matches!(check(&body, &kinds, &LoadContext::default()), Verdict::Ok { .. }));
    let inv = Invocation { action: "go".into(), args: Map::new(), origin: Origin::Gesture, now: 0, rand: [0; 32], device: "d".into(), fuel: None };
    let Outcome::Committed(cm) = run("p", &body, &kinds, &State::default(), &BTreeMap::new(), &inv, &mut Replay { inputs: vec![], next: 0 }) else { panic!("commits") };
    let got: Vec<Json> = cm.outbox.iter().map(|o| json!({"op": o.op, "args": o.args})).collect();
    assert_eq!(
        got,
        vec![
            json!({"op": "toast", "args": {"message": "Saved", "tone": "info"}}),
            json!({"op": "navigate", "args": {"screen": "detail", "params": {"id": 7}}}),
            json!({"op": "setSurface", "args": {"path": "/form/open", "value": [1, 2]}}),
        ]
    );
}

/// A package's own `tests` (VAPP-315's shape) run against the core.
#[test]
fn package_tests_run() {
    let check = fixture("express-check.json");
    let kinds = host_kinds(&check["portKinds"]);
    let mut b = check["base"].clone();
    b["queryTests"] = json!([]);
    b["tests"] = json!([
        { "name": "issue numbers the invoice",
          "given": { "state": {
              "Contact": [{ "id": "cccccccccccccccccccccccccccccccc", "name": "Ada" }],
              "Invoice": [{ "id": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "buyer": "cccccccccccccccccccccccccccccccc", "lines": [] }] } },
          "run": { "action": "issue", "args": { "inv": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" } },
          "expect": { "outcome": "committed", "records": { "Invoice": [{ "number": "RE-1", "status": "issued" }] }, "checks": ["inv.number == \"RE-1\"", "inv.status == issued", "size(Invoice) == 1", "Invoice[0].number == \"RE-1\"", "Contact.exists(c, c.name == \"Ada\")"] } },
        { "name": "a wrong expectation fails",
          "given": { "state": {
              "Contact": [{ "id": "cccccccccccccccccccccccccccccccc", "name": "Ada", "email": null, "isPublic": false, "leitwegId": null }],
              "Invoice": [{ "id": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "number": null, "issued": null, "buyer": "cccccccccccccccccccccccccccccccc", "lines": [], "status": "draft" }] } },
          "run": { "action": "issue", "args": { "inv": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" } },
          "expect": { "outcome": "committed", "records": { "Invoice": [{ "number": "RE-2" }] } } }
    ]);
    let body = parse_body(&b).unwrap();
    let results = eengine_core::packtest::run_tests("fixture", &b, &body, &kinds);
    assert_eq!(results[0].failure, None, "{results:?}");
    assert_eq!(results[1].failure.as_deref(), Some("records.Invoice differ"));
}

/// A missing field of an embedded record value takes its declared default.
#[test]
fn embedded_record_defaults() {
    let body = parse_body(&json!({ "records": {
        "Line": { "fields": { "text": { "type": "Text" }, "unit": { "type": "Text", "default": "C62" } } },
        "Doc": { "fields": { "lines": { "type": "List<Line>", "max": 5 } } }
    } })).unwrap();
    let kinds = builtin_kinds();
    let st = eengine_core::packtest::state_from_json(&json!({ "Doc": [{ "id": "d", "lines": [{ "text": "a" }] }] }), &body, &kinds).unwrap();
    let Value::List(lines) = &st.kinds["Doc"]["d"]["lines"] else { panic!() };
    let Value::Record(line) = &lines[0] else { panic!() };
    assert_eq!(line["unit"], Value::Text("C62".into()));
}
