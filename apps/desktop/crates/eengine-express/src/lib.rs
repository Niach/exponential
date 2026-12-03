//! eengine-express (#VAPP-317): App Express's engine (`eengine-core`) as
//! JSON in, JSON out, the one surface the bindings wrap: UniFFI
//! (`eengine-ffi`, Swift and Kotlin) and wasm (`eengine-express-wasm`, the
//! web). `no_std` + `alloc` like the core, so the wasm stays small.
//!
//! Every answer is the shape `packages/eengine/fixtures/express-*.json`
//! expects, so each host replays the fixtures by comparing JSON:
//!
//! | call | answers | fixture |
//! |---|---|---|
//! | [`load`] | `{ok, kind, id}` or `{refused, detail?}` | express-package `envelopeCases` |
//! | [`parse_ir`] | `{ok}` or `{refused: "ir", detail}` | express-grammar `cases` |
//! | [`check`] | `{ok, warnings?, disabled?}`, `{errors}` or `{refused}` | express-check |
//! | [`run`] | `{outcome: committed, state, preRoot, postRoot, argsHash, outbox, inputs, blobs}` or `{outcome: refused\|rolledBack, code, message?, path?, invariant?, field?, prepared?}` | express-actions |
//! | [`eval`] | `{value, type}` or `{error}` | express-values `celCases` |
//! | [`decimal`] | `{value}` or `{error}` | express-values `decimalCases` |
//! | [`cve_hex`], [`root`], [`entry_hash`], [`empty_root`] | hex | express-log |
//!
//! A malformed request (not the JSON the call takes) is an `Err` with the
//! reason; everything the engine decides is an `Ok` answer.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

/// #VAPP-324: the host boundary of a synced format 7 app (express-host.json).
pub mod host;

use alloc::borrow::ToOwned;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use eengine_core::cel;
use eengine_core::check::{Diag, Grant, Installed, LoadContext, UseEntry, Verdict};
use eengine_core::dec::{Dec, DecError};
use eengine_core::eval::{Ctx, Env, Record, State};
use eengine_core::ir::{builtin_kinds, parse_body, parse_port_kinds, Body, PortKind};
use eengine_core::run::{Failure, Imported, Invocation, Origin, Outcome};
use eengine_core::typeck::{shape_fields, Scope, Typer, Var};
use eengine_core::value::{cve_bytes, from_json, hash32, hex, parse_datetime, to_json, unhex, File, Shapes, Ty, Value};
use serde_json::{json, Map, Value as Json};

pub use eengine_core::run::PortHost;
pub use eengine_core::ENGINE;

/// A request the call cannot read.
pub type Bad = String;

fn parse(text: &str, what: &str) -> Result<Json, Bad> {
    serde_json::from_str(text).map_err(|e| format!("{what}: {e}"))
}

fn str_of<'a>(j: &'a Json, key: &str) -> Result<&'a str, Bad> {
    j.get(key).and_then(Json::as_str).ok_or_else(|| format!("`{key}`: a string"))
}

fn strings(j: &Json, key: &str) -> Result<Vec<String>, Bad> {
    j.as_array()
        .ok_or_else(|| format!("`{key}`: a list"))?
        .iter()
        .map(|x| x.as_str().map(ToOwned::to_owned).ok_or_else(|| format!("`{key}`: strings")))
        .collect()
}

/// The host's port kinds: the builtins (`seq`, `app`) plus `portKinds`
/// (the express-check.json `portKinds` shape; a builtin there is ignored).
fn host_kinds(j: Option<&Json>) -> Result<BTreeMap<String, PortKind>, Bad> {
    let mut kinds = builtin_kinds();
    if let Some(j) = j.filter(|j| !j.is_null()) {
        let parsed = parse_port_kinds(j).map_err(|e| format!("`portKinds`{}", e.path))?;
        for (k, v) in parsed {
            if !v.builtin {
                kinds.insert(k, v);
            }
        }
    }
    Ok(kinds)
}

fn body_of(j: &Json) -> Result<Body, Bad> {
    parse_body(j.get("body").ok_or("`body`: the IR")?).map_err(|e| format!("`body`: ir {}", e.path))
}

// ---------------------------------------------------------------- envelope

/// Load a package envelope against the host's port kind names (spec A3):
/// `{ok: true, kind, id}` or `{refused, detail?}`, the first refusal.
pub fn load(package_json: &str, host_port_kinds_json: &str) -> Result<String, Bad> {
    let pkg = parse(package_json, "package")?;
    let kinds: BTreeSet<String> = strings(&parse(host_port_kinds_json, "hostPortKinds")?, "hostPortKinds")?.into_iter().collect();
    Ok(match eengine_core::envelope::load(&pkg, &kinds) {
        Ok(l) => json!({ "ok": true, "kind": l.kind, "id": l.id }),
        Err(r) => {
            let mut o = Map::new();
            o.insert("refused".into(), Json::String(r.code.into()));
            if let Some(d) = r.detail {
                o.insert("detail".into(), Json::String(d));
            }
            Json::Object(o)
        }
    }
    .to_string())
}

/// Read a body as IR (spec A4): `{ok: true}` or `{refused: "ir", detail}`.
pub fn parse_ir(body_json: &str) -> Result<String, Bad> {
    Ok(match parse_body(&parse(body_json, "body")?) {
        Ok(_) => json!({ "ok": true }),
        Err(e) => json!({ "refused": "ir", "detail": e.path }),
    }
    .to_string())
}

// ---------------------------------------------------------------- check

fn diags(list: Vec<Diag>) -> Json {
    let mut v: Vec<(String, String)> = list.into_iter().map(|d| (d.code, d.path)).collect();
    v.sort();
    Json::Array(v.into_iter().map(|(code, path)| json!({ "code": code, "path": path })).collect())
}

fn load_context(j: &Json) -> Result<LoadContext, Bad> {
    let mut ctx = LoadContext::default();
    if let Some(uses) = j.get("uses").and_then(Json::as_array) {
        for u in uses {
            ctx.uses.push(UseEntry {
                kind: str_of(u, "kind")?.into(),
                id: str_of(u, "id")?.into(),
                major: u.get("major").and_then(Json::as_u64).ok_or("`uses[].major`: a number")?,
                hash: str_of(u, "hash")?.into(),
            });
        }
    }
    if let Some(inst) = j.get("installed").and_then(Json::as_object) {
        for (k, i) in inst {
            ctx.installed.insert(
                k.clone(),
                Installed {
                    hash: str_of(i, "hash")?.into(),
                    records: strings(i.get("records").unwrap_or(&Json::Null), "installed.records")?,
                    actions: strings(i.get("actions").unwrap_or(&Json::Null), "installed.actions")?,
                },
            );
        }
    }
    if let Some(g) = j.get("grants").and_then(Json::as_object) {
        let mut grants = BTreeMap::new();
        for (k, v) in g {
            grants.insert(
                k.clone(),
                Grant { ops: strings(v.get("ops").unwrap_or(&Json::Null), "grants.ops")?, scope: v.get("scope").and_then(Json::as_object).cloned().unwrap_or_default() },
            );
        }
        ctx.grants = Some(grants);
    }
    Ok(ctx)
}

/// Check an app body at load (spec A5, A7, A8). The request:
/// `{body, portKinds?, uses?, installed?, grants?}`. The answer:
/// `{ok: true, warnings?, disabled?}`, `{errors}` or `{refused}`, the
/// diagnostics `{code, path}` sorted.
pub fn check(request_json: &str) -> Result<String, Bad> {
    let req = parse(request_json, "request")?;
    let body = body_of(&req)?;
    let kinds = host_kinds(req.get("portKinds"))?;
    let ctx = load_context(&req)?;
    Ok(match eengine_core::check::check(&body, &kinds, &ctx) {
        Verdict::Ok { warnings, disabled } => {
            let mut o = Map::new();
            o.insert("ok".into(), Json::Bool(true));
            if !warnings.is_empty() {
                o.insert("warnings".into(), diags(warnings));
            }
            if !disabled.is_empty() {
                o.insert("disabled".into(), Json::Array(disabled.into_iter().map(Json::String).collect()));
            }
            Json::Object(o)
        }
        Verdict::Errors(e) => json!({ "errors": diags(e) }),
        Verdict::Refused(e) => json!({ "refused": diags(e) }),
    }
    .to_string())
}

// ---------------------------------------------------------------- run

struct Shp<'a>(&'a Body, &'a BTreeMap<String, PortKind>);
impl Shapes for Shp<'_> {
    fn fields(&self, name: &str) -> Option<Vec<(String, Ty)>> {
        shape_fields(self.0, self.1, name)
    }
    fn computed(&self, name: &str, field: &str) -> bool {
        eengine_core::typeck::is_computed(self.0, name, field)
    }
}

/// The store in its JSON form: `{Kind: [{id, ...fields}]}`. A package
/// kind's row is read as eengine-core's packtest reads it (#VAPP-324): its
/// `computed` fields are never stored (a host does not send them; one sent
/// is ignored), a missing stored field takes its default, else null. Other
/// kinds (`$seq`) read through their shape.
fn load_state(j: &Json, body: &Body, kinds: &BTreeMap<String, PortKind>) -> Result<State, Bad> {
    let mut st = State::default();
    let Some(o) = j.as_object() else { return Ok(st) };
    for (kind, rows) in o {
        for r in rows.as_array().ok_or_else(|| format!("`state.{kind}`: a list"))? {
            let id = str_of(r, "id").map_err(|_| format!("`state.{kind}[].id`: a string"))?.to_string();
            let rec = match body.records.get(kind) {
                Some(k) => {
                    let row = r.as_object().ok_or_else(|| format!("`state.{kind}`: a row is an object"))?;
                    if let Some(key) = row.keys().find(|key| *key != "id" && !k.fields.contains_key(*key)) {
                        return Err(format!("`state.{kind}`: unknown field {key}"));
                    }
                    let mut rec = Record::new();
                    for (name, f) in &k.fields {
                        if f.computed.is_some() {
                            continue;
                        }
                        let ty = f.ty.clone().ok_or_else(|| format!("`state.{kind}`: {name} has no type"))?;
                        let v = match (row.get(name), &f.default) {
                            (Some(v), _) => v.clone(),
                            (None, Some(d)) => d.clone(),
                            (None, None) => Json::Null,
                        };
                        rec.insert(name.clone(), from_json(&v, &ty, &Shp(body, kinds)).map_err(|e| format!("`state.{kind}`: {name}: {}", e.0))?);
                    }
                    rec
                }
                None => match from_json(r, &Ty::Named(kind.clone()), &Shp(body, kinds)).map_err(|e| format!("`state.{kind}`: {}", e.0))? {
                    Value::Record(rec) => rec,
                    _ => return Err(format!("`state.{kind}`: not a record kind")),
                },
            };
            st.kinds.entry(kind.clone()).or_default().insert(id, rec);
        }
    }
    Ok(st)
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

fn invocation(j: &Json) -> Result<Invocation, Bad> {
    Ok(Invocation {
        action: str_of(j, "action")?.into(),
        args: j.get("args").and_then(Json::as_object).cloned().unwrap_or_default(),
        origin: Origin::parse(str_of(j, "origin")?).ok_or("`origin`: gesture | trigger | agent | call")?,
        now: parse_datetime(str_of(j, "now")?).ok_or("`now`: an RFC 3339 UTC time")?,
        rand: hash32(str_of(j, "rand")?).ok_or("`rand`: 64 hex digits")?,
        device: str_of(j, "device")?.into(),
        fuel: j.get("fuel").and_then(Json::as_u64),
    })
}

fn failure(outcome: &str, f: Failure) -> Map<String, Json> {
    let mut o = Map::new();
    o.insert("outcome".into(), Json::String(outcome.into()));
    o.insert("code".into(), Json::String(f.code));
    for (k, v) in [("message", f.message), ("path", f.path), ("invariant", f.invariant), ("field", f.field)] {
        if let Some(v) = v {
            o.insert(k.into(), Json::String(v));
        }
    }
    o
}

/// Run one action as a transaction (spec A6). The request:
/// `{package, body, portKinds?, state, imports?: {binding: {package, body,
/// state}}, invocation: {action, args, origin, now, rand, device, fuel?},
/// screenForms?}` (`screenForms: true` = every outbox entry also carries
/// `screenArgs`, express-host.json)
/// (`imports` = the installed apps its `app` ports bind, spec A7); `ports`
/// answers the `read`/`reserve` ops, named with the package that calls them.
/// The answer is `{outcome: "committed", state, preRoot, postRoot,
/// argsHash, outbox: [{port, op, args, key}], inputs: [{port, op, hash}],
/// blobs: [{hash, size, bytes}], declassify, imported: {binding: {package,
/// state, preRoot, postRoot, outbox, inputs?}}}`, or `{outcome: "refused" |
/// "rolledBack", code, message?, path?, invariant?, field?}` (+ `prepared`,
/// the inputs the host aborts, on a rollback). The state is unchanged
/// unless committed.
pub fn run(request_json: &str, ports: &mut dyn PortHost) -> Result<String, Bad> {
    let req = parse(request_json, "request")?;
    let body = body_of(&req)?;
    let kinds = host_kinds(req.get("portKinds"))?;
    let state = load_state(req.get("state").unwrap_or(&Json::Null), &body, &kinds)?;
    let inv = invocation(req.get("invocation").ok_or("`invocation`")?)?;
    let package = str_of(&req, "package")?;
    // The installed dependencies the invoked package's `app` ports bind.
    let mut deps: Vec<(String, String, Body, State)> = Vec::new();
    if let Some(im) = req.get("imports").and_then(Json::as_object) {
        for (binding, i) in im {
            let b = body_of(i).map_err(|e| format!("`imports.{binding}`: {e}"))?;
            let st = load_state(i.get("state").unwrap_or(&Json::Null), &b, &kinds).map_err(|e| format!("`imports.{binding}`: {e}"))?;
            deps.push((binding.clone(), str_of(i, "package")?.into(), b, st));
        }
    }
    let imports: BTreeMap<String, Imported> =
        deps.iter().map(|(binding, package, body, state)| (binding.clone(), Imported { package, body, kinds: &kinds, state })).collect();
    let inputs = |list: &[eengine_core::run::InputRecord]| -> Json {
        Json::Array(list.iter().map(|i| json!({ "port": i.port, "op": i.op, "hash": hex(&i.hash) })).collect())
    };
    // #VAPP-337: `screenForms: true` = each entry also carries its args in
    // the screens' JSON forms (`host::screen_value`: Dec a number, Ref a
    // uuid), which the host applies for the `ui` port.
    let screen_forms = req.get("screenForms") == Some(&Json::Bool(true));
    let outbox = |list: &[eengine_core::run::OutboxEntry], ids: &BTreeSet<String>| -> Json {
        Json::Array(
            list.iter()
                .map(|o| {
                    let mut e = json!({ "port": o.port, "op": o.op, "args": o.args, "key": o.key });
                    if screen_forms {
                        e["screenArgs"] = host::screen_value(&o.args_value, ids);
                    }
                    e
                })
                .collect(),
        )
    };
    // The engine ids a run's Text may name (the records before and after it).
    let ids_of = |sts: &[&State]| -> BTreeSet<String> { sts.iter().flat_map(|s| s.kinds.values().flat_map(|rows| rows.keys().cloned())).collect() };
    Ok(match eengine_core::run::run(package, &body, &kinds, &state, &imports, &inv, ports) {
        Outcome::Committed(cm) => {
            let ids = if screen_forms { ids_of(&[&state, &cm.state]) } else { BTreeSet::new() };
            json!({
            "outcome": "committed",
            "state": dump_state(&cm.state),
            "preRoot": hex(&cm.pre_root),
            "postRoot": hex(&cm.post_root),
            "argsHash": hex(&cm.args_hash),
            "outbox": outbox(&cm.outbox, &ids),
            "inputs": inputs(&cm.inputs),
            "blobs": cm.blobs.iter().map(|(h, b)| json!({ "hash": format!("blake3:{}", hex(h)), "size": b.len(), "bytes": hex(b) })).collect::<Vec<_>>(),
            "declassify": cm.declassify.iter().map(|(f, l)| json!({ "field": f, "labels": l })).collect::<Vec<_>>(),
            "imported": cm.imported.iter().map(|(b, i)| {
                let mut o = json!({
                    "package": i.package, "state": dump_state(&i.state), "preRoot": hex(&i.pre_root), "postRoot": hex(&i.post_root),
                    "outbox": outbox(&i.outbox, &ids),
                });
                // The import's recorded reads, when it made any.
                if !i.inputs.is_empty() {
                    o["inputs"] = inputs(&i.inputs);
                }
                (b.clone(), o)
            }).collect::<Map<String, Json>>(),
            })
        }
        Outcome::Refused(f) => Json::Object(failure("refused", f)),
        Outcome::RolledBack { failure: f, prepared } => {
            let mut o = failure("rolledBack", f);
            o.insert("prepared".into(), inputs(&prepared));
            Json::Object(o)
        }
    }
    .to_string())
}

// ---------------------------------------------------------------- values

fn dec_error(e: DecError) -> &'static str {
    match e {
        DecError::Overflow => "overflow",
        DecError::DivisionByZero => "divisionByZero",
        DecError::Parse => "parse",
    }
}

/// One Decimal operation (spec A2): `op` is `+ - * /` or `round` (`b` =
/// the scale). `{value}` (canonical text) or `{error}`.
pub fn decimal(a: &str, op: &str, b: &str) -> Result<String, Bad> {
    let got = (|| -> Result<Dec, DecError> {
        let a = Dec::parse(a)?;
        match op {
            "+" => a.add(Dec::parse(b)?),
            "-" => a.sub(Dec::parse(b)?),
            "*" => a.mul(Dec::parse(b)?),
            "/" => a.div(Dec::parse(b)?),
            "round" => a.round(b.parse().map_err(|_| DecError::Parse)?),
            _ => Err(DecError::Parse),
        }
    })();
    if !matches!(op, "+" | "-" | "*" | "/" | "round") {
        return Err(format!("op `{op}`: + - * / round"));
    }
    Ok(match got {
        Ok(d) => json!({ "value": d.to_text() }),
        Err(e) => json!({ "error": dec_error(e) }),
    }
    .to_string())
}

/// Type and evaluate one CEL expression (spec A2). The request:
/// `{records?, expr, env: {name: {type, value}}}` (`records` = the kinds it
/// may read, the IR's `records` shape). `{value, type}` (the type without
/// list bounds) or `{error}` (a type error or a run-time one).
pub fn eval(request_json: &str) -> Result<String, Bad> {
    let req = parse(request_json, "request")?;
    let records = req.get("records").cloned().unwrap_or_else(|| json!({}));
    let body = parse_body(&json!({ "records": records })).map_err(|e| format!("`records`: ir {}", e.path))?;
    let kinds = BTreeMap::new();
    let typer = Typer::new(&body, &kinds);
    let mut tvars = Vec::new();
    let mut vars = Vec::new();
    if let Some(env) = req.get("env").and_then(Json::as_object) {
        for (name, v) in env {
            let ty = Ty::parse(str_of(v, "type")?).ok_or_else(|| format!("`env.{name}.type`"))?;
            // An argument's list is bounded like an action's (the checker's default).
            let ty = match ty {
                Ty::List(i, _) => Ty::List(i, Some(100)),
                t => t,
            };
            vars.push((name.clone(), from_json(v.get("value").unwrap_or(&Json::Null), &ty, &typer).map_err(|e| format!("`env.{name}`: {}", e.0))?));
            tvars.push(Var { name: name.clone(), ty, labels: Vec::new() });
        }
    }
    let ast = match cel::parse(str_of(&req, "expr")?) {
        Ok(a) => a,
        Err(_) => return Ok(json!({ "error": "parse" }).to_string()),
    };
    let typed = match typer.infer(&ast, &Scope { vars: &tvars, this: None }, None) {
        Ok(t) => t,
        Err(code) => return Ok(json!({ "error": code }).to_string()),
    };
    let state = State::default();
    let mut fuel = 1_000_000u64;
    let mut blobs = BTreeMap::new();
    let mut ctx = Ctx { body: &body, state: &state, fuel: &mut fuel, blobs: &mut blobs };
    Ok(match ctx.eval(&ast, &Env { vars: &vars, this: None }) {
        Ok(v) => {
            let ty = match typed.ty {
                Ty::List(i, _) => Ty::List(i, None),
                t => t,
            };
            json!({ "value": to_json(&v), "type": ty.name() })
        }
        Err(e) => json!({ "error": e.code }),
    }
    .to_string())
}

// ---------------------------------------------------------------- log

/// A value in the log fixture's tagged form `{t, v}` (t = null bool int dec
/// text date datetime enum ref list record file).
fn tagged(v: &Json) -> Result<Value, Bad> {
    let x = v.get("v").unwrap_or(&Json::Null);
    let bad = || format!("tagged value {v}");
    Ok(match str_of(v, "t")? {
        "null" => Value::Null,
        "bool" => Value::Bool(x.as_bool().ok_or_else(bad)?),
        "int" => Value::Int(x.as_i64().ok_or_else(bad)?),
        "dec" => Value::Dec(Dec::parse(x.as_str().ok_or_else(bad)?).map_err(|_| bad())?),
        "text" => Value::Text(x.as_str().ok_or_else(bad)?.into()),
        "date" => Value::Date(i32::try_from(x.as_i64().ok_or_else(bad)?).map_err(|_| bad())?),
        "datetime" => Value::DateTime(x.as_i64().ok_or_else(bad)?),
        "enum" => Value::Enum(x.as_str().ok_or_else(bad)?.into()),
        "ref" => Value::Ref(String::new(), x.as_str().ok_or_else(bad)?.into()),
        "list" => Value::List(x.as_array().ok_or_else(bad)?.iter().map(tagged).collect::<Result<_, _>>()?),
        "record" => Value::Record(x.as_object().ok_or_else(bad)?.iter().map(|(k, v)| Ok((k.clone(), tagged(v)?))).collect::<Result<Record, Bad>>()?),
        "file" => Value::File(File {
            hash: unhex(str_of(x, "hash")?).and_then(|h| h.try_into().ok()).ok_or_else(bad)?,
            name: str_of(x, "name")?.into(),
            mime: str_of(x, "mime")?.into(),
            size: x.get("size").and_then(Json::as_u64).ok_or_else(bad)?,
        }),
        _ => return Err(bad()),
    })
}

/// The canonical value encoding (CVE, spec A10) of a tagged value, as hex.
pub fn cve_hex(tagged_json: &str) -> Result<String, Bad> {
    Ok(hex(&cve_bytes(&tagged(&parse(tagged_json, "value")?)?)))
}

/// The state root (spec A10) over `[{package, kind, id, value}]` (tagged
/// values, any order): `{leaves, root}`, the leaves in (package, kind, id)
/// byte order.
pub fn root(records_json: &str) -> Result<String, Bad> {
    let list = parse(records_json, "records")?;
    let mut recs: Vec<(String, String, String, Value)> = Vec::new();
    for r in list.as_array().ok_or("records: a list")? {
        recs.push((str_of(r, "package")?.into(), str_of(r, "kind")?.into(), str_of(r, "id")?.into(), tagged(r.get("value").unwrap_or(&Json::Null))?));
    }
    recs.sort_by(|a, b| (a.0.as_bytes(), a.1.as_bytes(), a.2.as_bytes()).cmp(&(b.0.as_bytes(), b.1.as_bytes(), b.2.as_bytes())));
    let leaves: Vec<Json> = recs.iter().map(|r| Json::String(hex(&eengine_core::root::leaf(&r.0, &r.1, &r.2, &r.3)))).collect();
    let root = eengine_core::root::root_of(recs.iter().map(|r| (r.0.as_str(), r.1.as_str(), r.2.as_str(), &r.3)).collect());
    Ok(json!({ "leaves": leaves, "root": hex(&root) }).to_string())
}

/// The root of an empty state, as hex.
pub fn empty_root() -> String {
    hex(&eengine_core::root::empty_root())
}

/// A transition-log entry's hash (spec A10; `hash` and `sig` left out), as hex.
pub fn entry_hash(entry_json: &str) -> Result<String, Bad> {
    Ok(hex(&eengine_core::log::entry_hash(&parse(entry_json, "entry")?)))
}
