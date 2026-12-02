//! The format 7 IR of an `app` body (spec A4, `express-package.json`
//! `schema`) and the host's port kinds (`express-check.json` `portKinds`),
//! read from JSON. Shape errors are `ir` refusals with a JSON pointer.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde_json::{Map, Value as Json};

use crate::cel::{self, Expr, ParseError};
use crate::value::{is_ident, is_kind_name, Ty};

/// A CEL source with its parse.
#[derive(Debug, Clone)]
pub struct Cel {
    pub src: String,
    pub ast: Result<Expr, ParseError>,
    pub path: String,
}

impl Cel {
    fn new(src: &str, path: String) -> Cel {
        Cel { src: src.to_string(), ast: cel::parse(src), path }
    }
}

#[derive(Debug, Clone)]
pub struct Field {
    pub type_src: String,
    pub ty: Option<Ty>,
    pub default: Option<Json>,
    pub unique: Option<String>,
    pub max: Option<u64>,
    pub computed: Option<Cel>,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Kind {
    pub fields: BTreeMap<String, Field>,
    pub sync: String,
    pub singleton: bool,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub type_src: String,
    pub ty: Option<Ty>,
}

#[derive(Debug, Clone)]
pub struct FnDef {
    pub params: Vec<Param>,
    pub result_src: String,
    pub result: Option<Ty>,
    pub expr: Cel,
}

#[derive(Debug, Clone)]
pub enum InvariantRule {
    Expr(Cel),
    Transition { field: String, edges: Vec<(String, String)> },
}

#[derive(Debug, Clone)]
pub struct Invariant {
    pub name: String,
    pub kind: String,
    pub rule: InvariantRule,
}

#[derive(Debug, Clone)]
pub struct Target {
    pub id: String,
    pub major: u64,
    pub hash: String,
}

#[derive(Debug, Clone)]
pub struct Port {
    pub kind: String,
    pub ops: Vec<String>,
    pub scope: Map<String, Json>,
    pub optional: bool,
    pub clearance: Option<Vec<String>>,
    pub target: Option<Target>,
    pub import_records: Vec<String>,
    pub import_actions: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Query {
    pub kind: String,
    pub where_: Option<Cel>,
    pub order_by: Vec<(String, bool)>,
    pub limit: u64,
}

#[derive(Debug, Clone)]
pub struct Branch {
    pub steps: Vec<Step>,
    pub value: Cel,
}

#[derive(Debug, Clone)]
pub enum LetSource {
    Expr(Cel),
    Query(Query),
    Singleton(String),
    If { cond: Cel, then: Box<Branch>, else_: Box<Branch> },
}

#[derive(Debug, Clone)]
pub enum StepKind {
    Let { name: String, source: LetSource },
    Require { expr: Cel, else_: Option<Cel> },
    Set { target: String, field: String, expr: Cel },
    Insert { kind: String, fields: Vec<(String, Cel)>, by: Vec<String>, let_: Option<String> },
    Update { target: String, fields: Vec<(String, Cel)> },
    Delete { target: String },
    Port { port: String, call: String, args: Vec<(String, Cel)>, let_: Option<String> },
    Call { action: String, port: Option<String>, args: Vec<(String, Cel)> },
    For { var: String, in_: Cel, where_: Option<Cel>, steps: Vec<Step> },
    If { cond: Cel, then: Vec<Step>, else_: Vec<Step> },
    Declassify { name: String, expr: Cel, drop: Vec<String> },
}

#[derive(Debug, Clone)]
pub struct Step {
    pub path: String,
    pub kind: StepKind,
}

#[derive(Debug, Clone)]
pub struct Action {
    pub params: Vec<Param>,
    pub requires: Option<Cel>,
    pub uses: Vec<String>,
    pub has_on: bool,
    /// The webhook ports its `on` clauses name (`on hook` = `{webhook: hook}`): a use of the port.
    pub webhooks: Vec<String>,
    pub expose: bool,
    pub steps: Vec<Step>,
    pub ensures: Option<Cel>,
}

#[derive(Debug, Clone, Default)]
pub struct Body {
    pub records: BTreeMap<String, Kind>,
    pub fns: BTreeMap<String, FnDef>,
    pub invariants: Vec<Invariant>,
    pub ports: BTreeMap<String, Port>,
    pub actions: BTreeMap<String, Action>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrError {
    pub path: String,
}

type R<T> = Result<T, IrError>;

fn bad<T>(path: &str) -> R<T> {
    Err(IrError { path: path.to_string() })
}

fn obj<'a>(j: &'a Json, path: &str) -> R<&'a Map<String, Json>> {
    j.as_object().map_or_else(|| bad(path), Ok)
}

fn only(o: &Map<String, Json>, keys: &[&str], path: &str) -> R<()> {
    for k in o.keys() {
        if !keys.contains(&k.as_str()) {
            return bad(&format!("{path}/{k}"));
        }
    }
    Ok(())
}

fn string<'a>(o: &'a Map<String, Json>, key: &str, path: &str) -> R<&'a str> {
    o.get(key).and_then(Json::as_str).map_or_else(|| bad(&format!("{path}/{key}")), Ok)
}

fn opt_string<'a>(o: &'a Map<String, Json>, key: &str, path: &str) -> R<Option<&'a str>> {
    match o.get(key) {
        None => Ok(None),
        Some(Json::String(s)) => Ok(Some(s)),
        Some(_) => bad(&format!("{path}/{key}")),
    }
}

fn strings(o: &Map<String, Json>, key: &str, path: &str) -> R<Vec<String>> {
    match o.get(key) {
        None => Ok(Vec::new()),
        Some(Json::Array(a)) => a
            .iter()
            .enumerate()
            .map(|(i, x)| x.as_str().map(|s| s.to_string()).map_or_else(|| bad(&format!("{path}/{key}/{i}")), Ok))
            .collect(),
        Some(_) => bad(&format!("{path}/{key}")),
    }
}

fn cel_at(o: &Map<String, Json>, key: &str, path: &str) -> R<Cel> {
    let p = format!("{path}/{key}");
    match o.get(key) {
        Some(Json::String(s)) if !s.is_empty() => Ok(Cel::new(s, p)),
        _ => bad(&p),
    }
}

fn opt_cel(o: &Map<String, Json>, key: &str, path: &str) -> R<Option<Cel>> {
    if o.contains_key(key) {
        cel_at(o, key, path).map(Some)
    } else {
        Ok(None)
    }
}

fn ident_at(o: &Map<String, Json>, key: &str, path: &str) -> R<String> {
    let s = string(o, key, path)?;
    if !is_ident(s) {
        return bad(&format!("{path}/{key}"));
    }
    Ok(s.to_string())
}

fn kind_at(o: &Map<String, Json>, key: &str, path: &str) -> R<String> {
    let s = string(o, key, path)?;
    if !is_kind_name(s) {
        return bad(&format!("{path}/{key}"));
    }
    Ok(s.to_string())
}

fn cel_map(o: &Map<String, Json>, key: &str, path: &str) -> R<Vec<(String, Cel)>> {
    let m = obj(o.get(key).unwrap_or(&Json::Null), &format!("{path}/{key}"))?;
    let mut out = Vec::new();
    for (k, v) in m {
        let p = format!("{path}/{key}/{k}");
        if !is_ident(k) {
            return bad(&p);
        }
        match v {
            Json::String(s) if !s.is_empty() => out.push((k.clone(), Cel::new(s, p))),
            _ => return bad(&p),
        }
    }
    Ok(out)
}

fn params(o: &Map<String, Json>, path: &str) -> R<Vec<Param>> {
    let p = format!("{path}/params");
    let arr = o.get("params").and_then(Json::as_array).map_or_else(|| bad(&p), Ok)?;
    arr.iter()
        .enumerate()
        .map(|(i, x)| {
            let pp = format!("{p}/{i}");
            let m = obj(x, &pp)?;
            only(m, &["name", "type", "max"], &pp)?;
            let type_src = string(m, "type", &pp)?.to_string();
            let max = m.get("max").and_then(Json::as_u64);
            let ty = Ty::parse(&type_src).map(|t| with_bound(t, max));
            Ok(Param { name: ident_at(m, "name", &pp)?, type_src, ty })
        })
        .collect()
}

/// Attach a declared bound to a list type (through `?`).
pub fn with_bound(t: Ty, max: Option<u64>) -> Ty {
    match t {
        Ty::List(inner, _) => Ty::List(inner, max),
        Ty::Opt(inner) => Ty::Opt(Box::new(with_bound(*inner, max))),
        t => t,
    }
}

fn steps(arr: &Json, path: &str) -> R<Vec<Step>> {
    let a = arr.as_array().map_or_else(|| bad(path), Ok)?;
    if a.len() > 1000 {
        return bad(path);
    }
    a.iter().enumerate().map(|(i, s)| step(s, &format!("{path}/{i}"))).collect()
}

fn branch(j: &Json, path: &str) -> R<Branch> {
    let o = obj(j, path)?;
    only(o, &["steps", "value"], path)?;
    Ok(Branch { steps: steps(o.get("steps").unwrap_or(&Json::Null), &format!("{path}/steps"))?, value: cel_at(o, "value", path)? })
}

fn step(j: &Json, path: &str) -> R<Step> {
    let o = obj(j, path)?;
    let op = o.get("op").and_then(Json::as_str).map_or_else(|| bad(path), Ok)?;
    let fail = || IrError { path: path.to_string() };
    let kind = match op {
        "let" => {
            only(o, &["op", "name", "type", "expr", "query", "singleton", "if"], path).map_err(|_| fail())?;
            let name = ident_at(o, "name", path)?;
            let sources = ["expr", "query", "singleton", "if"].iter().filter(|k| o.contains_key(**k)).count();
            if sources != 1 {
                return Err(fail());
            }
            let source = if o.contains_key("expr") {
                LetSource::Expr(cel_at(o, "expr", path)?)
            } else if let Some(q) = o.get("query") {
                let qp = format!("{path}/query");
                let qo = obj(q, &qp)?;
                only(qo, &["kind", "where", "orderBy", "limit"], &qp)?;
                let limit = qo.get("limit").and_then(Json::as_u64).filter(|l| (1..=100_000).contains(l)).map_or_else(|| bad(&format!("{qp}/limit")), Ok)?;
                let mut order_by = Vec::new();
                if let Some(ob) = qo.get("orderBy") {
                    for (i, x) in ob.as_array().map_or_else(|| bad(&format!("{qp}/orderBy")), Ok)?.iter().enumerate() {
                        let op = format!("{qp}/orderBy/{i}");
                        let xo = obj(x, &op)?;
                        only(xo, &["field", "desc"], &op)?;
                        order_by.push((ident_at(xo, "field", &op)?, xo.get("desc").and_then(Json::as_bool).unwrap_or(false)));
                    }
                }
                LetSource::Query(Query { kind: kind_at(qo, "kind", &qp)?, where_: opt_cel(qo, "where", &qp)?, order_by, limit })
            } else if o.contains_key("singleton") {
                LetSource::Singleton(kind_at(o, "singleton", path)?)
            } else {
                let ip = format!("{path}/if");
                let io = obj(o.get("if").unwrap_or(&Json::Null), &ip)?;
                only(io, &["cond", "then", "else"], &ip)?;
                LetSource::If {
                    cond: cel_at(io, "cond", &ip)?,
                    then: Box::new(branch(io.get("then").unwrap_or(&Json::Null), &format!("{ip}/then"))?),
                    else_: Box::new(branch(io.get("else").unwrap_or(&Json::Null), &format!("{ip}/else"))?),
                }
            };
            StepKind::Let { name, source }
        }
        "require" => {
            only(o, &["op", "expr", "else"], path).map_err(|_| fail())?;
            StepKind::Require { expr: cel_at(o, "expr", path)?, else_: opt_cel(o, "else", path)? }
        }
        "set" => {
            only(o, &["op", "target", "field", "expr"], path).map_err(|_| fail())?;
            StepKind::Set { target: ident_at(o, "target", path)?, field: ident_at(o, "field", path)?, expr: cel_at(o, "expr", path)? }
        }
        "insert" => {
            only(o, &["op", "kind", "fields", "by", "let"], path).map_err(|_| fail())?;
            let let_ = if o.contains_key("let") { Some(ident_at(o, "let", path)?) } else { None };
            StepKind::Insert { kind: kind_at(o, "kind", path)?, fields: cel_map(o, "fields", path)?, by: strings(o, "by", path)?, let_ }
        }
        "update" => {
            only(o, &["op", "target", "fields"], path).map_err(|_| fail())?;
            StepKind::Update { target: ident_at(o, "target", path)?, fields: cel_map(o, "fields", path)? }
        }
        "delete" => {
            only(o, &["op", "target"], path).map_err(|_| fail())?;
            StepKind::Delete { target: ident_at(o, "target", path)? }
        }
        "port" => {
            only(o, &["op", "port", "call", "args", "let"], path).map_err(|_| fail())?;
            let let_ = if o.contains_key("let") { Some(ident_at(o, "let", path)?) } else { None };
            StepKind::Port { port: ident_at(o, "port", path)?, call: string(o, "call", path)?.to_string(), args: cel_map(o, "args", path)?, let_ }
        }
        "call" => {
            only(o, &["op", "action", "port", "args"], path).map_err(|_| fail())?;
            let port = if o.contains_key("port") { Some(ident_at(o, "port", path)?) } else { None };
            StepKind::Call { action: ident_at(o, "action", path)?, port, args: cel_map(o, "args", path)? }
        }
        "for" => {
            only(o, &["op", "var", "in", "where", "steps"], path).map_err(|_| fail())?;
            StepKind::For {
                var: ident_at(o, "var", path)?,
                in_: cel_at(o, "in", path)?,
                where_: opt_cel(o, "where", path)?,
                steps: steps(o.get("steps").unwrap_or(&Json::Null), &format!("{path}/steps"))?,
            }
        }
        "if" => {
            only(o, &["op", "cond", "then", "else"], path).map_err(|_| fail())?;
            StepKind::If {
                cond: cel_at(o, "cond", path)?,
                then: steps(o.get("then").unwrap_or(&Json::Null), &format!("{path}/then"))?,
                else_: match o.get("else") {
                    Some(e) => steps(e, &format!("{path}/else"))?,
                    None => Vec::new(),
                },
            }
        }
        "declassify" => {
            only(o, &["op", "name", "expr", "drop"], path).map_err(|_| fail())?;
            StepKind::Declassify { name: ident_at(o, "name", path)?, expr: cel_at(o, "expr", path)?, drop: strings(o, "drop", path)? }
        }
        _ => return Err(fail()),
    };
    Ok(Step { path: path.to_string(), kind })
}

/// Read an `app` body. Paths are pointers into the body.
pub fn parse_body(j: &Json) -> R<Body> {
    let o = obj(j, "")?;
    // VAPP-315: format 6 keys carried in format 7 shape; no engine semantics.
    only(o, &["records", "fns", "invariants", "ports", "actions", "screens", "templates", "tests", "queryTests", "catalogId", "theme", "sources", "queries", "share"], "")?;
    let mut body = Body::default();
    if let Some(r) = o.get("records") {
        for (name, k) in obj(r, "/records")? {
            let p = format!("/records/{name}");
            if !is_kind_name(name) {
                return bad(&p);
            }
            let ko = obj(k, &p)?;
            only(ko, &["fields", "sync", "singleton", "labels", "title", "description", "policy"], &p)?;
            let mut fields = BTreeMap::new();
            for (fname, f) in obj(ko.get("fields").unwrap_or(&Json::Null), &format!("{p}/fields"))? {
                let fp = format!("{p}/fields/{fname}");
                if !is_ident(fname) || fname == "id" {
                    return bad(&fp);
                }
                let fo = obj(f, &fp)?;
                only(fo, &["type", "default", "unique", "max", "computed", "labels"], &fp)?;
                let type_src = string(fo, "type", &fp)?.to_string();
                let max = match fo.get("max") {
                    None => None,
                    Some(m) => Some(m.as_u64().filter(|m| (1..=100_000).contains(m)).map_or_else(|| bad(&format!("{fp}/max")), Ok)?),
                };
                let unique = opt_string(fo, "unique", &fp)?.map(|s| s.to_string());
                if unique.as_deref().is_some_and(|u| u != "all" && u != "nonNull") {
                    return bad(&format!("{fp}/unique"));
                }
                fields.insert(
                    fname.clone(),
                    Field {
                        ty: Ty::parse(&type_src).map(|t| with_bound(t, max)),
                        type_src,
                        default: fo.get("default").cloned(),
                        unique,
                        max,
                        computed: opt_cel(fo, "computed", &fp)?,
                        labels: strings(fo, "labels", &fp)?,
                    },
                );
            }
            let sync = opt_string(ko, "sync", &p)?.unwrap_or("local").to_string();
            if !["local", "mergeable", "coordinated"].contains(&sync.as_str()) {
                return bad(&format!("{p}/sync"));
            }
            body.records.insert(
                name.clone(),
                Kind { fields, sync, singleton: ko.get("singleton").and_then(Json::as_bool).unwrap_or(false), labels: strings(ko, "labels", &p)? },
            );
        }
    }
    if let Some(f) = o.get("fns") {
        for (name, d) in obj(f, "/fns")? {
            let p = format!("/fns/{name}");
            if !is_ident(name) {
                return bad(&p);
            }
            let fo = obj(d, &p)?;
            only(fo, &["params", "result", "expr"], &p)?;
            let result_src = string(fo, "result", &p)?.to_string();
            body.fns.insert(name.clone(), FnDef { params: params(fo, &p)?, result: Ty::parse(&result_src), result_src, expr: cel_at(fo, "expr", &p)? });
        }
    }
    if let Some(inv) = o.get("invariants") {
        for (i, x) in inv.as_array().map_or_else(|| bad("/invariants"), Ok)?.iter().enumerate() {
            let p = format!("/invariants/{i}");
            let io = obj(x, &p)?;
            only(io, &["name", "kind", "expr", "transition"], &p)?;
            let name = string(io, "name", &p)?.to_string();
            let rule = match (io.get("expr"), io.get("transition")) {
                (Some(_), None) => InvariantRule::Expr(cel_at(io, "expr", &p)?),
                (None, Some(t)) => {
                    let tp = format!("{p}/transition");
                    let to = obj(t, &tp)?;
                    only(to, &["field", "edges"], &tp)?;
                    let mut edges = Vec::new();
                    for (k, e) in to.get("edges").and_then(Json::as_array).map_or_else(|| bad(&format!("{tp}/edges")), Ok)?.iter().enumerate() {
                        match e.as_array().map(|a| a.as_slice()) {
                            Some([Json::String(a), Json::String(b)]) => edges.push((a.clone(), b.clone())),
                            _ => return bad(&format!("{tp}/edges/{k}")),
                        }
                    }
                    InvariantRule::Transition { field: ident_at(to, "field", &tp)?, edges }
                }
                _ => return bad(&p),
            };
            body.invariants.push(Invariant { name, kind: kind_at(io, "kind", &p)?, rule });
        }
    }
    if let Some(ports) = o.get("ports") {
        for (name, d) in obj(ports, "/ports")? {
            let p = format!("/ports/{name}");
            if !is_ident(name) {
                return bad(&p);
            }
            let po = obj(d, &p)?;
            only(po, &["kind", "ops", "scope", "optional", "why", "clearance", "target", "imports"], &p)?;
            let target = match po.get("target") {
                None => None,
                Some(t) => {
                    let tp = format!("{p}/target");
                    let to = obj(t, &tp)?;
                    Some(Target {
                        id: string(to, "id", &tp)?.to_string(),
                        major: to.get("major").and_then(Json::as_u64).map_or_else(|| bad(&format!("{tp}/major")), Ok)?,
                        hash: string(to, "hash", &tp)?.to_string(),
                    })
                }
            };
            let (ir, ia) = match po.get("imports") {
                None => (Vec::new(), Vec::new()),
                Some(im) => {
                    let ip = format!("{p}/imports");
                    let io = obj(im, &ip)?;
                    (strings(io, "records", &ip)?, strings(io, "actions", &ip)?)
                }
            };
            body.ports.insert(
                name.clone(),
                Port {
                    kind: string(po, "kind", &p)?.to_string(),
                    ops: strings(po, "ops", &p)?,
                    scope: match po.get("scope") {
                        None => Map::new(),
                        Some(s) => obj(s, &format!("{p}/scope"))?.clone(),
                    },
                    optional: po.get("optional").and_then(Json::as_bool).unwrap_or(false),
                    clearance: if po.contains_key("clearance") { Some(strings(po, "clearance", &p)?) } else { None },
                    target,
                    import_records: ir,
                    import_actions: ia,
                },
            );
        }
    }
    if let Some(a) = o.get("actions") {
        for (name, d) in obj(a, "/actions")? {
            let p = format!("/actions/{name}");
            if !is_ident(name) {
                return bad(&p);
            }
            let ao = obj(d, &p)?;
            only(ao, &["params", "requires", "uses", "on", "expose", "steps", "ensures"], &p)?;
            body.actions.insert(
                name.clone(),
                Action {
                    params: params(ao, &p)?,
                    requires: opt_cel(ao, "requires", &p)?,
                    uses: strings(ao, "uses", &p)?,
                    has_on: ao.get("on").and_then(Json::as_array).is_some_and(|a| !a.is_empty()),
                    webhooks: ao
                        .get("on")
                        .and_then(Json::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|t| t.get("webhook").and_then(Json::as_str).map(String::from))
                        .collect(),
                    expose: ao.contains_key("expose"),
                    steps: steps(ao.get("steps").unwrap_or(&Json::Null), &format!("{p}/steps"))?,
                    ensures: opt_cel(ao, "ensures", &p)?,
                },
            );
        }
    }
    Ok(body)
}

// ---- port kinds (the host profile) ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpClass {
    Read,
    Reserve,
    Effect,
}

#[derive(Debug, Clone)]
pub struct OpParam {
    pub name: String,
    pub ty: Ty,
    pub default: Option<Json>,
}

#[derive(Debug, Clone)]
pub struct OpSig {
    pub class: OpClass,
    pub params: Vec<OpParam>,
    pub result: Option<Ty>,
    pub max_items: Option<u64>,
    pub max_items_arg: Option<String>,
    pub source: Vec<String>,
    pub clearance: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct PortKind {
    pub builtin: bool,
    pub ops: BTreeMap<String, OpSig>,
    pub types: BTreeMap<String, Vec<(String, Ty)>>,
    pub scope: BTreeMap<String, bool>,
}

/// Read the host's port kinds (`express-check.json` `portKinds` shape).
pub fn parse_port_kinds(j: &Json) -> Result<BTreeMap<String, PortKind>, IrError> {
    let mut out = BTreeMap::new();
    for (name, k) in obj(j, "")? {
        let p = format!("/{name}");
        let ko = obj(k, &p)?;
        let mut ops = BTreeMap::new();
        for (op, s) in obj(ko.get("ops").unwrap_or(&Json::Null), &format!("{p}/ops"))? {
            let op_p = format!("{p}/ops/{op}");
            let so = obj(s, &op_p)?;
            let class = match string(so, "class", &op_p)? {
                "read" => OpClass::Read,
                "reserve" => OpClass::Reserve,
                "effect" => OpClass::Effect,
                _ => return bad(&format!("{op_p}/class")),
            };
            let mut params = Vec::new();
            for (i, x) in so.get("params").and_then(Json::as_array).map_or_else(|| bad(&format!("{op_p}/params")), Ok)?.iter().enumerate() {
                let pp = format!("{op_p}/params/{i}");
                let xo = obj(x, &pp)?;
                let ty = Ty::parse(string(xo, "type", &pp)?).map_or_else(|| bad(&format!("{pp}/type")), Ok)?;
                let max = xo.get("max").and_then(Json::as_u64);
                params.push(OpParam { name: string(xo, "name", &pp)?.to_string(), ty: with_bound(ty, max), default: xo.get("default").cloned() });
            }
            let result = match so.get("result") {
                None | Some(Json::Null) => None,
                Some(Json::String(s)) => Some(Ty::parse(s).map_or_else(|| bad(&format!("{op_p}/result")), Ok)?),
                Some(_) => return bad(&format!("{op_p}/result")),
            };
            ops.insert(
                op.clone(),
                OpSig {
                    class,
                    params,
                    result,
                    max_items: so.get("maxItems").and_then(Json::as_u64),
                    max_items_arg: so.get("maxItemsArg").and_then(Json::as_str).map(|s| s.to_string()),
                    source: strings(so, "source", &op_p)?,
                    clearance: if so.contains_key("clearance") { Some(strings(so, "clearance", &op_p)?) } else { None },
                },
            );
        }
        let mut types = BTreeMap::new();
        if let Some(t) = ko.get("types") {
            for (tn, td) in obj(t, &format!("{p}/types"))? {
                let tp = format!("{p}/types/{tn}");
                let mut fields = Vec::new();
                for (fname, f) in obj(obj(td, &tp)?.get("fields").unwrap_or(&Json::Null), &format!("{tp}/fields"))? {
                    let fp = format!("{tp}/fields/{fname}");
                    let fo = obj(f, &fp)?;
                    let ty = Ty::parse(string(fo, "type", &fp)?).map_or_else(|| bad(&format!("{fp}/type")), Ok)?;
                    fields.push((fname.clone(), with_bound(ty, fo.get("max").and_then(Json::as_u64))));
                }
                types.insert(tn.clone(), fields);
            }
        }
        let mut scope = BTreeMap::new();
        if let Some(s) = ko.get("scope") {
            for (key, d) in obj(s, &format!("{p}/scope"))? {
                scope.insert(key.clone(), d.get("required").and_then(Json::as_bool).unwrap_or(false));
            }
        }
        out.insert(name.clone(), PortKind { builtin: ko.get("builtin").and_then(Json::as_bool).unwrap_or(false), ops, types, scope });
    }
    Ok(out)
}

/// Engine 1's built-in kinds: `seq`, `app` and `ui`.
pub fn builtin_kinds() -> BTreeMap<String, PortKind> {
    let mut seq_ops = BTreeMap::new();
    seq_ops.insert(
        "next".to_string(),
        OpSig {
            class: OpClass::Reserve,
            params: alloc::vec![
                OpParam { name: "name".into(), ty: Ty::Text, default: None },
                OpParam { name: "prefix".into(), ty: Ty::Text, default: Some(Json::String(String::new())) },
                OpParam { name: "width".into(), ty: Ty::Int, default: Some(Json::from(1)) },
            ],
            result: Some(Ty::Text),
            max_items: None,
            max_items_arg: None,
            source: Vec::new(),
            clearance: None,
        },
    );
    // `ui` (VAPP-315): format 6 UI actions as effects, applied by a host
    // with a surface after commit (dropped for trigger and agent origins).
    let effect = |params: Vec<OpParam>| OpSig { class: OpClass::Effect, params, result: None, max_items: None, max_items_arg: None, source: Vec::new(), clearance: None };
    let p = |name: &str, ty: Ty, default: Option<Json>| OpParam { name: name.into(), ty, default };
    let mut ui_ops = BTreeMap::new();
    ui_ops.insert("toast".to_string(), effect(alloc::vec![p("message", Ty::Text, None), p("tone", Ty::Text, Some(Json::String("info".into())))]));
    ui_ops.insert("navigate".to_string(), effect(alloc::vec![p("screen", Ty::Text, None), p("params", Ty::Any, Some(Json::Object(Map::new())))]));
    ui_ops.insert("setSurface".to_string(), effect(alloc::vec![p("path", Ty::Text, None), p("value", Ty::Any, None)]));
    let mut out = BTreeMap::new();
    out.insert("ui".to_string(), PortKind { builtin: true, ops: ui_ops, types: BTreeMap::new(), scope: BTreeMap::new() });
    out.insert("seq".to_string(), PortKind { builtin: true, ops: seq_ops, types: BTreeMap::new(), scope: BTreeMap::new() });
    out.insert("app".to_string(), PortKind { builtin: true, ops: BTreeMap::new(), types: BTreeMap::new(), scope: BTreeMap::new() });
    out
}
