//! An action as one transaction (spec A6, `express-actions.json`).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde_json::{Map, Value as Json};

use crate::eval::{err, text_of, Ctx, Env, EvalError, Record, State, This};
use crate::ir::{Action, Body, Cel, InvariantRule, LetSource, OpClass, PortKind, Step, StepKind};
use crate::root::state_root;
use crate::typeck::{shape_fields, FUEL};
use crate::value::{blake3, from_json, hex, text_bytes, to_json, value_hash, Shapes, Ty, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Gesture,
    Trigger,
    Agent,
    Call,
}

impl Origin {
    pub fn parse(s: &str) -> Option<Origin> {
        Some(match s {
            "gesture" => Origin::Gesture,
            "trigger" => Origin::Trigger,
            "agent" => Origin::Agent,
            "call" => Origin::Call,
            _ => return None,
        })
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Origin::Gesture => "gesture",
            Origin::Trigger => "trigger",
            Origin::Agent => "agent",
            Origin::Call => "call",
        }
    }
}

/// One invocation: everything the run may read besides the state and ports.
#[derive(Debug, Clone)]
pub struct Invocation {
    pub action: String,
    /// The args in the JSON form, by param name.
    pub args: Map<String, Json>,
    pub origin: Origin,
    /// The only clock (ms since the epoch).
    pub now: i64,
    /// The only randomness.
    pub rand: [u8; 32],
    pub device: String,
    pub fuel: Option<u64>,
}

/// The host side of `read` and `reserve` ops (`prepare`). The answer is the
/// op's result in the JSON form, or the host's error text.
pub trait PortHost {
    fn call(&mut self, package: &str, port: &str, op: &str, args: &Json) -> Result<Json, String>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutboxEntry {
    pub key: String,
    /// The package whose port this is (an import's, for a cross-app call).
    pub package: String,
    pub port: String,
    pub op: String,
    pub args: Json,
    pub args_value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InputRecord {
    pub package: String,
    pub port: String,
    pub op: String,
    pub hash: [u8; 32],
    pub class: OpClass,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Committed {
    pub state: State,
    pub outbox: Vec<OutboxEntry>,
    pub inputs: Vec<InputRecord>,
    pub blobs: BTreeMap<[u8; 32], Vec<u8>>,
    pub pre_root: [u8; 32],
    pub post_root: [u8; 32],
    pub args_hash: [u8; 32],
    pub declassify: Vec<(String, Vec<String>)>,
    /// Each import's side, by binding (the log carries every package's roots).
    pub imported: BTreeMap<String, ImportedCommit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub code: String,
    pub message: Option<String>,
    pub path: Option<String>,
    pub invariant: Option<String>,
    pub field: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Committed(Committed),
    /// Nothing ran: origin, args or `requires`.
    Refused(Failure),
    /// Steps ran and were dropped; the host aborts what it prepared.
    RolledBack { failure: Failure, prepared: Vec<InputRecord> },
}

fn fail(code: &str) -> Failure {
    Failure { code: code.to_string(), message: None, path: None, invariant: None, field: None }
}

fn at(e: EvalError, path: &str) -> Failure {
    Failure { code: e.code.to_string(), message: e.message, path: Some(path.to_string()), invariant: None, field: None }
}

pub const SEQ: &str = "$seq";
pub const SEQ_END: i64 = i64::MAX;

pub fn seq_id(name: &str, prefix: &str, device: &str) -> String {
    hex(&blake3(&[b"exp.seq.v1", &text_bytes(name), &text_bytes(prefix), &text_bytes(device)]))[..32].to_string()
}

pub fn record_id(rand: &[u8; 32], n: u32) -> String {
    hex(&blake3(&[b"exp.id.v1", rand, &n.to_be_bytes()]))[..32].to_string()
}

pub fn outbox_key(pre: &[u8; 32], args_hash: &[u8; 32], index: u32) -> String {
    hex(&blake3(&[b"exp.outbox.v1", pre, args_hash, &index.to_be_bytes()]))[..32].to_string()
}

pub(crate) struct Shp<'a>(pub &'a Body, pub &'a BTreeMap<String, PortKind>);
impl Shapes for Shp<'_> {
    fn fields(&self, name: &str) -> Option<Vec<(String, Ty)>> {
        shape_fields(self.0, self.1, name)
    }
    fn default(&self, name: &str, field: &str) -> Option<serde_json::Value> {
        self.0.records.get(name)?.fields.get(field)?.default.clone()
    }
    fn computed(&self, name: &str, field: &str) -> bool {
        crate::typeck::is_computed(self.0, name, field)
    }
}

/// One package's side of a transaction: the caller's, or an import's.
struct Pkg<'a> {
    package: &'a str,
    body: &'a Body,
    kinds: &'a BTreeMap<String, PortKind>,
    pre: State,
    state: State,
    touched: BTreeSet<(String, String)>,
}

struct Tx<'a> {
    pkgs: Vec<Pkg<'a>>,
    /// The package whose steps run now (0 = the invoked one).
    cur: usize,
    /// The invoked package's `app` port bindings -> their index in `pkgs`.
    bindings: BTreeMap<String, usize>,
    fuel: u64,
    inv: &'a Invocation,
    host: &'a mut dyn PortHost,
    inserts: u32,
    outbox: Vec<(usize, String, String, Value)>,
    inputs: Vec<InputRecord>,
    blobs: BTreeMap<[u8; 32], Vec<u8>>,
    declassify: Vec<(String, Vec<String>)>,
}

type Vars = Vec<(String, Value)>;

impl<'a> Tx<'a> {
    fn eval(&mut self, cel: &Cel, vars: &[(String, Value)], this: Option<This>) -> Result<Value, Failure> {
        let ast = cel.ast.as_ref().map_err(|_| at(err("syntax"), &cel.path))?;
        let mut ctx = Ctx { body: self.pkgs[self.cur].body, state: &self.pkgs[self.cur].state, fuel: &mut self.fuel, blobs: &mut self.blobs };
        ctx.eval(ast, &Env { vars, this }).map_err(|e| at(e, &cel.path))
    }

    fn truth(&mut self, cel: &Cel, vars: &[(String, Value)], this: Option<This>) -> Result<bool, Failure> {
        match self.eval(cel, vars, this)? {
            Value::Bool(b) => Ok(b),
            Value::Null => Err(at(err("null"), &cel.path)),
            _ => Err(at(err("typeMismatch"), &cel.path)),
        }
    }

    fn spend(&mut self, path: &str) -> Result<(), Failure> {
        if self.fuel == 0 {
            return Err(at(err("fuel"), path));
        }
        self.fuel -= 1;
        Ok(())
    }

    fn field_ty(&self, kind: &str, field: &str) -> Option<Ty> {
        self.pkgs[self.cur].body.records.get(kind)?.fields.get(field)?.ty.clone()
    }

    /// Store a value into a field, checking list bounds and text size.
    fn check_bound(&self, kind: &str, field: &str, v: &Value, path: &str) -> Result<(), Failure> {
        if let (Some(Ty::List(_, Some(max))), Value::List(l)) = (self.field_ty(kind, field).map(|t| t.strip_opt().clone()), v) {
            if l.len() as u64 > max {
                return Err(at(err("listBound"), path));
            }
        }
        Ok(())
    }

    /// Write one field. A field under a `transition` invariant is checked AT
    /// THE WRITE (so one transaction may walk several edges): an update's
    /// old -> new must be an edge or unchanged; an insert's value must be the
    /// field's default. The failure's path is the writing step.
    fn write(&mut self, kind: &str, id: &str, field: &str, v: Value, path: &str, step: &str, inserting: bool) -> Result<(), Failure> {
        self.check_bound(kind, field, &v, path)?;
        let v = match (self.field_ty(kind, field), v) {
            (Some(t), Value::Int(i)) if matches!(t.strip_opt(), Ty::Dec) => Value::Dec(crate::dec::Dec::from_int(i)),
            (_, v) => v,
        };
        let body = self.pkgs[self.cur].body;
        for inv in body.invariants.iter().filter(|i| i.kind == kind) {
            let InvariantRule::Transition { field: tf, edges } = &inv.rule else { continue };
            if tf != field {
                continue;
            }
            let ok = if inserting {
                let def = self.defaults(kind)?.get(field).cloned().unwrap_or(Value::Null);
                def.is_null() || def.equals(&v)
            } else {
                let old = self.pkgs[self.cur].state.get(kind, id).and_then(|r| r.get(field)).cloned().unwrap_or(Value::Null);
                old.equals(&v) || edges.iter().any(|(a, b)| text_of(&old) == *a && text_of(&v) == *b)
            };
            if !ok {
                return Err(Failure { code: "transition".into(), message: None, path: Some(step.to_string()), invariant: Some(inv.name.clone()), field: None });
            }
        }
        let rec = self.pkgs[self.cur].state.kinds.get_mut(kind).and_then(|k| k.get_mut(id)).ok_or_else(|| at(err("dangling"), path))?;
        rec.insert(field.to_string(), v);
        self.pkgs[self.cur].touched.insert((kind.to_string(), id.to_string()));
        Ok(())
    }

    fn defaults(&self, kind: &str) -> Result<Record, Failure> {
        let shp = Shp(self.pkgs[self.cur].body, self.pkgs[self.cur].kinds);
        let mut rec = Record::new();
        for (name, f) in &self.pkgs[self.cur].body.records.get(kind).ok_or_else(|| fail("unknownKind"))?.fields {
            if f.computed.is_some() {
                continue;
            }
            let v = match (&f.default, &f.ty) {
                (Some(d), Some(t)) => from_json(d, t, &shp).map_err(|_| fail("defaultType"))?,
                _ => Value::Null,
            };
            rec.insert(name.clone(), v);
        }
        Ok(rec)
    }

    fn target(&self, vars: &Vars, name: &str, path: &str) -> Result<(String, String), Failure> {
        match vars.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v) {
            Some(Value::Ref(k, id)) => Ok((k.clone(), id.clone())),
            Some(Value::Null) => Err(at(err("null"), path)),
            _ => Err(at(err("notARecord"), path)),
        }
    }

    fn steps(&mut self, action: &str, steps: &[Step], vars: &mut Vars) -> Result<(), Failure> {
        let mark = vars.len();
        for s in steps {
            self.step(action, s, vars)?;
        }
        vars.truncate(mark);
        Ok(())
    }

    fn step(&mut self, action: &str, s: &Step, vars: &mut Vars) -> Result<(), Failure> {
        let p = s.path.as_str();
        self.spend(p)?;
        match &s.kind {
            StepKind::Let { name, source } => {
                let v = match source {
                    LetSource::Expr(c) => self.eval(c, vars, None)?,
                    LetSource::Query(q) => {
                        let rows: Vec<(String, Record)> = self.pkgs[self.cur].state.kinds.get(&q.kind).map(|m| m.iter().map(|(i, r)| (i.clone(), r.clone())).collect()).unwrap_or_default();
                        let mut hits: Vec<(String, Record)> = Vec::new();
                        for (id, rec) in rows {
                            self.spend(p)?;
                            let keep = match &q.where_ {
                                Some(w) => self.truth(w, vars, Some(This { kind: &q.kind, id: &id, rec: &rec }))?,
                                None => true,
                            };
                            if keep {
                                hits.push((id, rec));
                            }
                        }
                        let mut ids: Vec<String> = if q.order_by.is_empty() {
                            hits.into_iter().map(|(id, _)| id).collect()
                        } else {
                            // the sort keys, read once per hit: a computed
                            // field is evaluated (fuel-counted) like any read
                            let mut keyed: Vec<(Vec<Value>, String)> = Vec::with_capacity(hits.len());
                            for (id, rec) in hits {
                                let mut keys = Vec::with_capacity(q.order_by.len());
                                for (f, _) in &q.order_by {
                                    let body = self.pkgs[self.cur].body;
                                    let mut ctx = Ctx { body, state: &self.pkgs[self.cur].state, fuel: &mut self.fuel, blobs: &mut self.blobs };
                                    let v = ctx.this_field(This { kind: &q.kind, id: &id, rec: &rec }, f).unwrap_or(Ok(Value::Null)).map_err(|e| at(e, p))?;
                                    keys.push(v);
                                }
                                keyed.push((keys, id));
                            }
                            keyed.sort_by(|a, b| {
                                for ((x, y), (_, desc)) in a.0.iter().zip(&b.0).zip(&q.order_by) {
                                    let o = match (x, y) {
                                        (Value::Null, Value::Null) => core::cmp::Ordering::Equal,
                                        (Value::Null, _) => core::cmp::Ordering::Less,
                                        (_, Value::Null) => core::cmp::Ordering::Greater,
                                        (Value::Enum(x), Value::Enum(y)) => x.as_bytes().cmp(y.as_bytes()),
                                        _ => x.compare(y).unwrap_or(core::cmp::Ordering::Equal),
                                    };
                                    let o = if *desc { o.reverse() } else { o };
                                    if o != core::cmp::Ordering::Equal {
                                        return o;
                                    }
                                }
                                core::cmp::Ordering::Equal
                            });
                            keyed.into_iter().map(|(_, id)| id).collect()
                        };
                        ids.truncate(q.limit as usize);
                        Value::List(ids.into_iter().map(|id| Value::Ref(q.kind.clone(), id)).collect())
                    }
                    LetSource::Singleton(kind) => {
                        if self.pkgs[self.cur].state.get(kind, "singleton").is_none() {
                            let rec = self.defaults(kind).map_err(|f| Failure { path: Some(p.to_string()), ..f })?;
                            self.pkgs[self.cur].state.kinds.entry(kind.clone()).or_default().insert("singleton".into(), rec);
                            self.pkgs[self.cur].touched.insert((kind.clone(), "singleton".into()));
                        }
                        Value::Ref(kind.clone(), "singleton".into())
                    }
                    LetSource::If { cond, then, else_ } => {
                        let br = if self.truth(cond, vars, None)? { then } else { else_ };
                        let mark = vars.len();
                        for st in &br.steps {
                            self.step(action, st, vars)?;
                        }
                        let v = self.eval(&br.value, vars, None)?;
                        vars.truncate(mark);
                        v
                    }
                };
                vars.push((name.clone(), v));
            }
            StepKind::Require { expr, else_ } => {
                if !self.truth(expr, vars, None)? {
                    let message = match else_ {
                        Some(e) => text_of(&self.eval(e, vars, None)?),
                        None => "requirement failed".into(),
                    };
                    return Err(Failure { code: "require".into(), message: Some(message), path: Some(p.into()), invariant: None, field: None });
                }
            }
            StepKind::Set { target, field, expr } => {
                let (k, id) = self.target(vars, target, p)?;
                let v = self.eval(expr, vars, None)?;
                self.write(&k, &id, field, v, &expr.path, p, false)?;
            }
            StepKind::Update { target, fields } => {
                let (k, id) = self.target(vars, target, p)?;
                let mut vals = Vec::new();
                for (f, c) in fields {
                    vals.push((f.clone(), self.eval(c, vars, None)?, c.path.clone()));
                }
                for (f, v, path) in vals {
                    self.write(&k, &id, &f, v, &path, p, false)?;
                }
            }
            StepKind::Delete { target } => {
                let (k, id) = self.target(vars, target, p)?;
                let gone = self.pkgs[self.cur].state.kinds.get_mut(&k).and_then(|m| m.remove(&id));
                if gone.is_none() {
                    return Err(at(err("dangling"), p));
                }
                self.pkgs[self.cur].touched.remove(&(k, id));
            }
            StepKind::Insert { kind, fields, by, let_ } => {
                let mut vals = Vec::new();
                for (f, c) in fields {
                    vals.push((f.clone(), self.eval(c, vars, None)?, c.path.clone()));
                }
                let found = if by.is_empty() {
                    None
                } else {
                    self.pkgs[self.cur].state.kinds.get(kind).and_then(|m| {
                        m.iter().find(|(_, r)| by.iter().all(|b| vals.iter().find(|(f, _, _)| f == b).is_some_and(|(_, v, _)| !v.is_null() && r.get(b).is_some_and(|x| x.equals(v))))).map(|(id, _)| id.clone())
                    })
                };
                let inserted = found.is_none();
                let id = match found {
                    Some(id) => id,
                    None => {
                        let id = record_id(&self.inv.rand, self.inserts);
                        self.inserts += 1;
                        let rec = self.defaults(kind).map_err(|f| Failure { path: Some(p.to_string()), ..f })?;
                        self.pkgs[self.cur].state.kinds.entry(kind.clone()).or_default().insert(id.clone(), rec);
                        id
                    }
                };
                self.pkgs[self.cur].touched.insert((kind.clone(), id.clone()));
                for (f, v, path) in vals {
                    self.write(kind, &id, &f, v, &path, p, inserted)?;
                }
                if let Some(l) = let_ {
                    vars.push((l.clone(), Value::Ref(kind.clone(), id)));
                }
            }
            StepKind::Port { port, call, args, let_ } => {
                let decl = self.pkgs[self.cur].body.ports.get(port).ok_or_else(|| at(err("portNotDeclared"), p))?;
                let kind = self.pkgs[self.cur].kinds.get(&decl.kind).ok_or_else(|| at(err("portKindUnknown"), p))?;
                let sig = kind.ops.get(call).ok_or_else(|| at(err("opUnknown"), p))?.clone();
                let shp = Shp(self.pkgs[self.cur].body, self.pkgs[self.cur].kinds);
                // every param of the op, defaults filled
                let mut given = BTreeMap::new();
                for (name, c) in args {
                    given.insert(name.clone(), (self.eval(c, vars, None)?, c.path.clone()));
                }
                let mut record = BTreeMap::new();
                let mut json_given = Map::new();
                for prm in &sig.params {
                    let v = match given.remove(&prm.name) {
                        Some((v, _)) => {
                            json_given.insert(prm.name.clone(), to_json(&v));
                            v
                        }
                        None => match &prm.default {
                            Some(d) => from_json(d, &prm.ty, &shp).map_err(|_| at(err("defaultType"), p))?,
                            None => Value::Null,
                        },
                    };
                    record.insert(prm.name.clone(), v);
                }
                let args_value = Value::Record(record);
                if decl.kind == "seq" {
                    let v = self.seq_next(&args_value, p)?;
                    if let Some(l) = let_ {
                        vars.push((l.clone(), v));
                    }
                    return Ok(());
                }
                match sig.class {
                    OpClass::Effect => {
                        self.outbox.push((self.cur, port.clone(), call.clone(), args_value));
                    }
                    OpClass::Read | OpClass::Reserve => {
                        let answer = self.host.call(self.pkgs[self.cur].package, port, call, &Json::Object(json_given));
                        let result = match answer {
                            Ok(j) => j,
                            Err(msg) => return Err(Failure { code: "portFailed".into(), message: Some(msg), path: Some(p.into()), invariant: None, field: None }),
                        };
                        let ty = sig.result.clone().unwrap_or(Ty::Null);
                        let v = from_json(&result, &ty, &shp).map_err(|e| Failure { code: "portFailed".into(), message: Some(e.0), path: Some(p.into()), invariant: None, field: None })?;
                        // the bound: a literal limit arg, else maxItems
                        let bound = sig
                            .max_items_arg
                            .as_ref()
                            .and_then(|a| args.iter().find(|(n, _)| n == a))
                            .and_then(|(_, c)| match &c.ast {
                                Ok(crate::cel::Expr::Lit(crate::cel::Lit::Int(n))) => Some(*n as u64),
                                _ => None,
                            })
                            .or(sig.max_items);
                        if let (Some(b), Value::List(l)) = (bound, &v) {
                            if l.len() as u64 > b {
                                return Err(at(err("listBound"), p));
                            }
                        }
                        self.inputs.push(InputRecord { package: self.pkgs[self.cur].package.to_string(), port: port.clone(), op: call.clone(), hash: value_hash(&v), class: sig.class });
                        if let Some(l) = let_ {
                            vars.push((l.clone(), v));
                        }
                    }
                }
            }
            StepKind::Call { action: callee, port, args } => {
                // `port: Some(b)`: the callee lives in the import bound to `b`
                // (an `app` port of the invoked package); its steps run against
                // that package's state inside this transaction.
                let callee_pkg = match port {
                    None => self.cur,
                    Some(b) => {
                        let decl = self.pkgs[self.cur].body.ports.get(b).ok_or_else(|| at(err("portNotDeclared"), p))?;
                        if !decl.import_actions.contains(callee) {
                            return Err(at(err("importUnknown"), p));
                        }
                        if self.cur != 0 {
                            // an import's own imports are not wired in engine 1
                            return Err(at(err("crossAppUnavailable"), p));
                        }
                        *self.bindings.get(b).ok_or_else(|| at(err("crossAppUnavailable"), p))?
                    }
                };
                let callee_body: &'a Body = self.pkgs[callee_pkg].body;
                let target = callee_body.actions.get(callee).ok_or_else(|| at(err("unknownName"), p))?;
                let mut cvars: Vars = Vec::new();
                for prm in &target.params {
                    let c = args.iter().find(|(n, _)| n == &prm.name).map(|(_, c)| c).ok_or_else(|| at(err("args"), p))?;
                    let v = self.eval(c, vars, None)?;
                    cvars.push((prm.name.clone(), v));
                }
                let caller = self.cur;
                self.cur = callee_pkg;
                let r = self.run_call(callee, target, &mut cvars, p);
                self.cur = caller;
                r?;
            }
            StepKind::For { var, in_, where_, steps } => {
                let items = match self.eval(in_, vars, None)? {
                    Value::List(l) => l,
                    Value::Null => return Err(at(err("null"), &in_.path)),
                    _ => return Err(at(err("typeMismatch"), &in_.path)),
                };
                for item in items {
                    vars.push((var.clone(), item));
                    let keep = match where_ {
                        Some(w) => self.truth(w, vars, None)?,
                        None => true,
                    };
                    if keep {
                        self.steps(action, steps, vars)?;
                    }
                    vars.pop();
                }
            }
            StepKind::If { cond, then, else_ } => {
                if self.truth(cond, vars, None)? {
                    self.steps(action, then, vars)?;
                } else {
                    self.steps(action, else_, vars)?;
                }
            }
            StepKind::Declassify { name, expr, drop } => {
                if self.inv.origin != Origin::Gesture {
                    return Err(at(err("declassifyNeedsGesture"), p));
                }
                let v = self.eval(expr, vars, None)?;
                self.declassify.push((p.to_string(), drop.clone()));
                vars.push((name.clone(), v));
            }
        }
        Ok(())
    }


    fn run_call(&mut self, callee: &str, target: &Action, cvars: &mut Vars, p: &str) -> Result<(), Failure> {
        cvars.push(("now".into(), Value::DateTime(self.inv.now)));
        if let Some(r) = &target.requires {
            let ok = self.truth(r, cvars, None).map_err(|f| Failure { path: Some(p.into()), ..f })?;
            if !ok {
                return Err(Failure { code: "requires".into(), message: None, path: Some(p.into()), invariant: None, field: None });
            }
        }
        self.steps(callee, &target.steps, cvars)?;
        if let Some(e) = &target.ensures {
            if !self.truth(e, cvars, None)? {
                return Err(Failure { code: "ensures".into(), message: None, path: Some(e.path.clone()), invariant: None, field: None });
            }
        }
        Ok(())
    }

    /// Every package's invariants, the invoked one first, then the imports.
    fn all_invariants(&mut self) -> Result<(), Failure> {
        for i in 0..self.pkgs.len() {
            self.cur = i;
            let r = self.invariants();
            self.cur = 0;
            r?;
        }
        Ok(())
    }

    fn seq_next(&mut self, args: &Value, p: &str) -> Result<Value, Failure> {
        let Value::Record(a) = args else { return Err(at(err("args"), p)) };
        let name = text_of(a.get("name").unwrap_or(&Value::Null));
        let prefix = text_of(a.get("prefix").unwrap_or(&Value::Null));
        let width = match a.get("width") {
            Some(Value::Int(w)) => (*w).clamp(1, 32) as usize,
            _ => 1,
        };
        let id = seq_id(&name, &prefix, &self.inv.device);
        if self.pkgs[self.cur].state.get(SEQ, &id).is_none() {
            if self.pkgs[self.cur].body.records.values().any(|k| k.sync == "coordinated") {
                return Err(at(err("seqExhausted"), p));
            }
            let mut rec = Record::new();
            rec.insert("name".into(), Value::Text(name.clone()));
            rec.insert("prefix".into(), Value::Text(prefix.clone()));
            rec.insert("device".into(), Value::Text(self.inv.device.clone()));
            rec.insert("next".into(), Value::Int(1));
            rec.insert("end".into(), Value::Int(SEQ_END));
            self.pkgs[self.cur].state.kinds.entry(SEQ.into()).or_default().insert(id.clone(), rec);
        }
        let rec = self.pkgs[self.cur].state.kinds.get_mut(SEQ).and_then(|m| m.get_mut(&id)).ok_or_else(|| at(err("seqExhausted"), p))?;
        let (next, end) = match (rec.get("next"), rec.get("end")) {
            (Some(Value::Int(n)), Some(Value::Int(e))) => (*n, *e),
            _ => return Err(at(err("seqExhausted"), p)),
        };
        if next >= end {
            return Err(at(err("seqExhausted"), p));
        }
        rec.insert("next".into(), Value::Int(next + 1));
        let mut digits = format!("{next}");
        while digits.len() < width {
            digits.insert(0, '0');
        }
        Ok(Value::Text(format!("{prefix}{digits}")))
    }

    /// Expression invariants and unique, per touched record in (kind, id)
    /// order (transitions are checked at each write).
    fn invariants(&mut self) -> Result<(), Failure> {
        let touched: Vec<(String, String)> = self.pkgs[self.cur].touched.iter().cloned().collect();
        for (kind, id) in touched {
            if kind == SEQ {
                continue;
            }
            let Some(rec) = self.pkgs[self.cur].state.get(&kind, &id).cloned() else { continue };
            let invs: Vec<_> = self.pkgs[self.cur].body.invariants.iter().filter(|i| i.kind == kind).cloned().collect();
            for inv in &invs {
                if let InvariantRule::Expr(c) = &inv.rule {
                    let ok = self.truth(c, &[], Some(This { kind: &kind, id: &id, rec: &rec })).map_err(|f| Failure { invariant: Some(inv.name.clone()), ..f })?;
                    if !ok {
                        return Err(Failure { code: "invariant".into(), message: None, path: None, invariant: Some(inv.name.clone()), field: None });
                    }
                }
            }
            if let Some(k) = self.pkgs[self.cur].body.records.get(&kind) {
                for (fname, f) in &k.fields {
                    let Some(mode) = &f.unique else { continue };
                    let v = rec.get(fname).cloned().unwrap_or(Value::Null);
                    if v.is_null() && mode == "nonNull" {
                        continue;
                    }
                    let clash = self.pkgs[self.cur].state.kinds.get(&kind).is_some_and(|m| m.iter().any(|(other, r)| other != &id && r.get(fname).unwrap_or(&Value::Null).equals(&v)));
                    if clash {
                        return Err(Failure { code: "unique".into(), message: None, path: None, invariant: None, field: Some(format!("{kind}.{fname}")) });
                    }
                }
            }
        }
        Ok(())
    }
}

/// Typed args of an action from their JSON form.
pub fn bind_args(body: &Body, kinds: &BTreeMap<String, PortKind>, action: &Action, args: &Map<String, Json>) -> Result<Vars, Failure> {
    let shp = Shp(body, kinds);
    let mut vars = Vec::new();
    for prm in &action.params {
        let path = format!("/{}", prm.name);
        let ty = prm.ty.clone().ok_or_else(|| Failure { path: Some(path.clone()), ..fail("args") })?;
        let j = args.get(&prm.name).cloned().unwrap_or(Json::Null);
        let v = from_json(&j, &ty, &shp).map_err(|_| Failure { path: Some(path.clone()), ..fail("args") })?;
        vars.push((prm.name.clone(), v));
    }
    for k in args.keys() {
        if !action.params.iter().any(|p| &p.name == k) {
            return Err(Failure { path: Some(format!("/{k}")), ..fail("args") });
        }
    }
    Ok(vars)
}

/// Run one top-level action as a transaction over `state`.
/// An installed dependency an `app` port of the invoked package binds:
/// its package id (the state root's leaves), body, port kinds and state.
pub struct Imported<'a> {
    pub package: &'a str,
    pub body: &'a Body,
    pub kinds: &'a BTreeMap<String, PortKind>,
    pub state: &'a State,
}

/// An import's side of a committed transaction.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedCommit {
    pub package: String,
    pub state: State,
    pub pre_root: [u8; 32],
    pub post_root: [u8; 32],
    /// The import's effects; keys from ITS pre root and its own index.
    pub outbox: Vec<OutboxEntry>,
    /// The import's read/reserve results, in call order.
    pub inputs: Vec<InputRecord>,
}

/// Run one top-level action as a transaction over `state` and the states of
/// its `imports` (keyed by the invoked package's `app` port binding). A
/// cross-app `call` runs the callee's steps against its own package's state;
/// a rollback drops every side; each package's invariants are checked at
/// the end.
pub fn run(package: &str, body: &Body, kinds: &BTreeMap<String, PortKind>, state: &State, imports: &BTreeMap<String, Imported>, inv: &Invocation, host: &mut dyn PortHost) -> Outcome {
    let Some(action) = body.actions.get(&inv.action) else { return Outcome::Refused(fail("unknownAction")) };
    let allowed = match inv.origin {
        Origin::Gesture => true,
        Origin::Trigger => action.has_on,
        Origin::Agent => action.expose,
        Origin::Call => false,
    };
    if !allowed {
        return Outcome::Refused(fail("origin"));
    }
    let mut vars = match bind_args(body, kinds, action, &inv.args) {
        Ok(v) => v,
        Err(f) => return Outcome::Refused(f),
    };
    let args_hash = value_hash(&Value::Record(vars.iter().cloned().collect()));
    vars.push(("now".into(), Value::DateTime(inv.now)));
    let mut pkgs = alloc::vec![Pkg { package, body, kinds, pre: state.clone(), state: state.clone(), touched: BTreeSet::new() }];
    let mut bindings = BTreeMap::new();
    for (binding, im) in imports {
        bindings.insert(binding.clone(), pkgs.len());
        pkgs.push(Pkg { package: im.package, body: im.body, kinds: im.kinds, pre: im.state.clone(), state: im.state.clone(), touched: BTreeSet::new() });
    }
    let mut tx = Tx {
        pkgs,
        cur: 0,
        bindings,
        fuel: inv.fuel.unwrap_or(FUEL),
        inv,
        host,
        inserts: 0,
        outbox: Vec::new(),
        inputs: Vec::new(),
        blobs: BTreeMap::new(),
        declassify: Vec::new(),
    };
    if let Some(r) = &action.requires {
        match tx.truth(r, &vars, None) {
            Ok(true) => {}
            Ok(false) => return Outcome::Refused(fail("requires")),
            Err(f) => return Outcome::Refused(Failure { path: None, ..f }),
        }
    }
    let result = tx.steps(&inv.action, &action.steps, &mut vars).and_then(|_| tx.all_invariants()).and_then(|_| match &action.ensures {
        Some(e) => {
            if tx.truth(e, &vars, None)? {
                Ok(())
            } else {
                Err(Failure { code: "ensures".into(), message: None, path: Some(e.path.clone()), invariant: None, field: None })
            }
        }
        None => Ok(()),
    });
    if let Err(failure) = result {
        let prepared = tx.inputs.iter().filter(|i| i.class == OpClass::Reserve).cloned().collect();
        return Outcome::RolledBack { failure, prepared };
    }
    let roots: Vec<([u8; 32], [u8; 32])> = tx.pkgs.iter().map(|p| (state_root(p.package, &p.pre, p.body, p.kinds), state_root(p.package, &p.state, p.body, p.kinds))).collect();
    let (pre_root, post_root) = roots[0];
    // per package: its outbox (keys from its own pre root) and its inputs
    let mut outboxes: Vec<Vec<OutboxEntry>> = tx.pkgs.iter().map(|_| Vec::new()).collect();
    for (pk, port, op, v) in &tx.outbox {
        let index = outboxes[*pk].len() as u32;
        outboxes[*pk].push(OutboxEntry {
            key: outbox_key(&roots[*pk].0, &args_hash, index),
            package: tx.pkgs[*pk].package.to_string(),
            port: port.clone(),
            op: op.clone(),
            args: to_json(v),
            args_value: v.clone(),
        });
    }
    let mut inputs: Vec<Vec<InputRecord>> = tx.pkgs.iter().map(|_| Vec::new()).collect();
    for i in tx.inputs {
        let pk = tx.pkgs.iter().position(|p| p.package == i.package).unwrap_or(0);
        inputs[pk].push(i);
    }
    let mut outboxes = outboxes.into_iter();
    let mut inputs = inputs.into_iter();
    let outbox = outboxes.next().unwrap_or_default();
    let main_inputs = inputs.next().unwrap_or_default();
    let mut pkgs = tx.pkgs.into_iter();
    let main = pkgs.next().map(|p| p.state).unwrap_or_default();
    let mut imported = BTreeMap::new();
    for ((binding, idx), p) in tx.bindings.iter().zip(pkgs) {
        let (pre, post) = roots[*idx];
        imported.insert(
            binding.clone(),
            ImportedCommit { package: p.package.to_string(), state: p.state, pre_root: pre, post_root: post, outbox: outboxes.next().unwrap_or_default(), inputs: inputs.next().unwrap_or_default() },
        );
    }
    Outcome::Committed(Committed { state: main, outbox, inputs: main_inputs, blobs: tx.blobs, pre_root, post_root, args_hash, declassify: tx.declassify, imported })
}
