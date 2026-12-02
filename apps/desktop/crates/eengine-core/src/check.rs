//! The checker on the IR (spec A5.3, A7, A8, A12; `express-check.json`):
//! typing, totality, ports, labels and sync classes, then the install's
//! grants. It never sees source.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde_json::Value as Json;

use crate::cel::Expr;
use crate::ir::{Action, Body, InvariantRule, LetSource, OpClass, PortKind, Step, StepKind};
use crate::typeck::{assignable, called_fns, unify, Scope, Typer, Var, FUEL, T};
use crate::value::{from_json, Shapes, Ty};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Diag {
    pub code: String,
    pub path: String,
}

fn d(code: &str, path: impl Into<String>) -> Diag {
    Diag { code: code.to_string(), path: path.into() }
}

/// What the install grants a port: ops and scope.
#[derive(Debug, Clone)]
pub struct Grant {
    pub ops: Vec<String>,
    pub scope: serde_json::Map<String, Json>,
}

#[derive(Debug, Clone)]
pub struct UseEntry {
    pub kind: String,
    pub id: String,
    pub major: u64,
    pub hash: String,
}

#[derive(Debug, Clone)]
pub struct Installed {
    pub hash: String,
    pub records: Vec<String>,
    pub actions: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct LoadContext {
    pub uses: Vec<UseEntry>,
    pub installed: BTreeMap<String, Installed>,
    /// None = everything declared is granted as declared.
    pub grants: Option<BTreeMap<String, Grant>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Ok { warnings: Vec<Diag>, disabled: Vec<String> },
    Errors(Vec<Diag>),
    Refused(Vec<Diag>),
}

pub const LABEL_MAX_DEPTH: usize = 4;

pub fn label_valid(l: &str) -> bool {
    let (tag, sub) = match l.split_once(':') {
        Some((a, b)) => (a, Some(b)),
        None => (l, None),
    };
    let mut b = tag.bytes();
    let head = matches!(b.next(), Some(c) if c.is_ascii_lowercase());
    let tail = b.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'.' | b'-'));
    let sub_ok = sub.is_none_or(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-')));
    head && tail && sub_ok
}

/// The type of a field or param source, or the code that refuses it.
fn resolve_type(src: &str, ty: &Option<Ty>, body: &Body, kinds: &BTreeMap<String, PortKind>) -> Result<Ty, &'static str> {
    let t = ty.clone().ok_or("typeSyntax")?;
    fn known(t: &Ty, body: &Body, kinds: &BTreeMap<String, PortKind>) -> bool {
        match t {
            // an `app` port's imported kinds are refs the caller may hold and pass on
            Ty::Ref(k) => body.records.contains_key(k) || body.ports.values().any(|p| p.import_records.contains(k)),
            Ty::Named(n) => body.records.contains_key(n) || kinds.values().any(|k| k.types.contains_key(n)),
            Ty::List(i, _) | Ty::Opt(i) => known(i, body, kinds),
            _ => true,
        }
    }
    let _ = src;
    if known(&t, body, kinds) {
        Ok(t)
    } else {
        Err("unknownKind")
    }
}

fn list_unbounded(t: &Ty) -> bool {
    match t {
        Ty::List(_, None) => true,
        Ty::List(i, Some(_)) | Ty::Opt(i) => list_unbounded(i),
        _ => false,
    }
}

struct Checker<'a> {
    body: &'a Body,
    kinds: &'a BTreeMap<String, PortKind>,
    typer: Typer<'a>,
    errors: Vec<Diag>,
    warnings: Vec<Diag>,
    /// Ports any step uses.
    used_ports: BTreeSet<String>,
    /// action -> (port, op) pairs its steps call (deep).
    action_ops: BTreeMap<String, BTreeSet<(String, String)>>,
    /// action -> actions it calls (local).
    action_calls: BTreeMap<String, BTreeSet<String>>,
    action_cost: BTreeMap<String, u64>,
}

struct Frame {
    vars: Vec<Var>,
}

/// A node of the fn / computed-field graph; computed fields sort first.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Node {
    Computed(String, String),
    Fn(String),
}

impl Node {
    fn path(&self) -> String {
        match self {
            Node::Computed(k, f) => format!("/records/{k}/fields/{f}/computed"),
            Node::Fn(n) => format!("/fns/{n}"),
        }
    }
}

impl Checker<'_> {
    fn expr(&mut self, cel: &crate::ir::Cel, vars: &[Var], this: Option<&str>, expected: Option<&Ty>) -> Option<T> {
        let ast = match &cel.ast {
            Ok(a) => a,
            Err(e) => {
                self.errors.push(d(e.code, cel.path.clone()));
                return None;
            }
        };
        match self.typer.infer(ast, &Scope { vars, this }, expected) {
            Ok(t) => Some(t),
            Err(code) => {
                self.errors.push(d(code, cel.path.clone()));
                None
            }
        }
    }

    fn expect(&mut self, cel: &crate::ir::Cel, vars: &[Var], this: Option<&str>, want: &Ty, code: &str) -> Option<T> {
        let t = self.expr(cel, vars, this, Some(want))?;
        if !assignable(&t.ty, want) {
            let c = match (want.strip_opt(), &cel.ast) {
                (Ty::Enum(_), Ok(Expr::Ident(_))) => "enumValue",
                _ => code,
            };
            self.errors.push(d(c, cel.path.clone()));
            return None;
        }
        Some(t)
    }

    fn field_ty(&self, kind: &str, field: &str) -> Option<Ty> {
        self.body.records.get(kind)?.fields.get(field)?.ty.clone()
    }

    fn records(&mut self) {
        for (kname, k) in &self.body.records {
            let kp = format!("/records/{kname}");
            for (i, l) in k.labels.iter().enumerate() {
                if !label_valid(l) {
                    self.errors.push(d("labelSyntax", format!("{kp}/labels/{i}")));
                }
            }
            for (fname, f) in &k.fields {
                let fp = format!("{kp}/fields/{fname}");
                let ty = match resolve_type(&f.type_src, &f.ty, self.body, self.kinds) {
                    Ok(t) => t,
                    Err(code) => {
                        self.errors.push(d(code, format!("{fp}/type")));
                        continue;
                    }
                };
                if list_unbounded(&ty) {
                    self.errors.push(d("unboundedList", fp.clone()));
                    continue;
                }
                if let Some(def) = &f.default {
                    if from_json(def, &ty, &self.typer).is_err() {
                        self.errors.push(d("defaultType", format!("{fp}/default")));
                        continue;
                    }
                }
                if f.unique.is_some() {
                    // a computed field is never stored: nothing to index
                    if f.computed.is_some() || matches!(ty.strip_opt(), Ty::List(..) | Ty::File | Ty::Named(_) | Ty::Struct(_)) {
                        self.errors.push(d("uniqueType", format!("{fp}/unique")));
                        continue;
                    }
                    if k.sync == "mergeable" {
                        self.errors.push(d("syncClass", format!("{fp}/unique")));
                        continue;
                    }
                }
                for (i, l) in f.labels.iter().enumerate() {
                    if !label_valid(l) {
                        self.errors.push(d("labelSyntax", format!("{fp}/labels/{i}")));
                    }
                }
                if k.singleton && f.default.is_none() && !matches!(ty, Ty::Opt(_)) && f.computed.is_none() {
                    self.errors.push(d("singletonKind", fp.clone()));
                }
                if let Some(c) = &f.computed {
                    let vars = Vec::new();
                    self.expect(c, &vars, Some(kname), &ty, "typeMismatch");
                }
            }
        }
    }

    /// The facts of one node of the fn / computed-field graph: a fn's body
    /// over its params, a computed field's expression over its record.
    fn node_facts(&self, n: &Node) -> Option<T> {
        match n {
            Node::Fn(name) => {
                let f = &self.body.fns[name];
                let vars: Vec<Var> = f.params.iter().filter_map(|p| Some(Var { name: p.name.clone(), ty: p.ty.clone()?, labels: Vec::new() })).collect();
                self.typer.infer(f.expr.ast.as_ref().ok()?, &Scope { vars: &vars, this: None }, None).ok()
            }
            Node::Computed(kind, field) => {
                let f = &self.body.records[kind].fields[field];
                let ast = f.computed.as_ref()?.ast.as_ref().ok()?;
                self.typer.infer(ast, &Scope { vars: &[], this: Some(kind) }, f.ty.as_ref()).ok()
            }
        }
    }

    /// Fns and computed fields form ONE DAG (#VAPP-324): a fn calls fns and
    /// reads computed fields through `Ref`s; a computed field reads its own
    /// kind's and (through `Ref`s) other kinds' computed fields and calls
    /// fns. A cycle is `recursion` at its first member (computed fields in
    /// (kind, field) order, then fns), so no read can loop over the data.
    /// Then each node's facts (cost, labels, derefs) in dependency order;
    /// a cycle's members cost 0.
    fn fn_order_and_costs(&mut self) {
        let mut nodes: Vec<Node> = Vec::new();
        for (kname, k) in &self.body.records {
            for (fname, f) in &k.fields {
                if f.computed.is_some() {
                    nodes.push(Node::Computed(kname.clone(), fname.clone()));
                }
            }
        }
        nodes.extend(self.body.fns.keys().map(|n| Node::Fn(n.clone())));
        let mut graph: BTreeMap<Node, Vec<Node>> = BTreeMap::new();
        for n in &nodes {
            let mut deps: Vec<Node> = Vec::new();
            let ast = match n {
                Node::Fn(name) => self.body.fns[name].expr.ast.as_ref().ok(),
                Node::Computed(k, f) => self.body.records[k].fields[f].computed.as_ref().and_then(|c| c.ast.as_ref().ok()),
            };
            if let Some(a) = ast {
                let mut calls = Vec::new();
                called_fns(a, &mut calls);
                deps.extend(calls.into_iter().filter(|c| self.body.fns.contains_key(c)).map(Node::Fn));
            }
            if let Some(t) = self.node_facts(n) {
                deps.extend(t.reads.into_iter().map(|(k, f)| Node::Computed(k, f)));
            }
            deps.sort();
            deps.dedup();
            graph.insert(n.clone(), deps);
        }
        let mut reported: BTreeSet<Node> = BTreeSet::new();
        for start in graph.keys() {
            if !reported.contains(start) && cycle_from(start, &graph) {
                let members = cycle_members(start, &graph);
                if let Some(first) = members.iter().next() {
                    self.errors.push(d("recursion", first.path()));
                }
                reported.extend(members);
            }
        }
        let mut fn_costs: BTreeMap<String, u64> = BTreeMap::new();
        let mut computed: BTreeMap<(String, String), T> = BTreeMap::new();
        let mut done: BTreeSet<Node> = BTreeSet::new();
        for _ in 0..=nodes.len() {
            for n in &nodes {
                if done.contains(n) || !(reported.contains(n) || graph[n].iter().all(|c| done.contains(c) || reported.contains(c))) {
                    continue;
                }
                self.typer.fn_costs = fn_costs.clone();
                self.typer.computed = computed.clone();
                let facts = if reported.contains(n) { None } else { self.node_facts(n) };
                match n {
                    Node::Fn(name) => {
                        fn_costs.insert(name.clone(), facts.map_or(0, |t| t.cost));
                    }
                    Node::Computed(k, f) => {
                        let mut t = facts.unwrap_or_else(|| T { ty: Ty::Never, cost: 0, labels: Vec::new(), derefs: false, reads: Vec::new() });
                        if reported.contains(n) {
                            t.cost = 0;
                        }
                        computed.insert((k.clone(), f.clone()), t);
                    }
                }
                done.insert(n.clone());
            }
        }
        self.typer.fn_costs = fn_costs;
        self.typer.computed = computed;
    }

    fn fns(&mut self) {
        for (name, f) in &self.body.fns {
            let p = format!("/fns/{name}");
            let mut vars = Vec::new();
            let mut ok = true;
            for (i, prm) in f.params.iter().enumerate() {
                match resolve_type(&prm.type_src, &prm.ty, self.body, self.kinds) {
                    Ok(t) => vars.push(Var { name: prm.name.clone(), ty: t, labels: Vec::new() }),
                    Err(code) => {
                        self.errors.push(d(code, format!("{p}/params/{i}/type")));
                        ok = false;
                    }
                }
            }
            let result = match resolve_type(&f.result_src, &f.result, self.body, self.kinds) {
                Ok(t) => t,
                Err(code) => {
                    self.errors.push(d(code, format!("{p}/result")));
                    continue;
                }
            };
            if ok {
                self.expect(&f.expr, &vars, None, &result, "typeMismatch");
            }
        }
    }

    fn invariants(&mut self) {
        for (i, inv) in self.body.invariants.iter().enumerate() {
            let p = format!("/invariants/{i}");
            let Some(kind) = self.body.records.get(&inv.kind) else {
                self.errors.push(d("unknownKind", format!("{p}/kind")));
                continue;
            };
            match &inv.rule {
                InvariantRule::Expr(c) => {
                    let vars = Vec::new();
                    if let Some(t) = self.expect(c, &vars, Some(&inv.kind), &Ty::Bool, "notBool") {
                        if kind.sync == "mergeable" && t.derefs {
                            self.errors.push(d("syncClass", c.path.clone()));
                        }
                    }
                }
                InvariantRule::Transition { field, edges } => {
                    if kind.sync == "mergeable" {
                        self.errors.push(d("syncClass", p.clone()));
                        continue;
                    }
                    // a computed field is never written, so it has no transitions
                    match kind.fields.get(field).filter(|f| f.computed.is_none()).and_then(|f| f.ty.clone()) {
                        Some(Ty::Enum(vals)) => {
                            'edges: for (k, (a, b)) in edges.iter().enumerate() {
                                for (j, s) in [a, b].iter().enumerate() {
                                    if !vals.contains(s) {
                                        self.errors.push(d("transitionState", format!("{p}/transition/edges/{k}/{j}")));
                                        break 'edges;
                                    }
                                }
                            }
                        }
                        _ => self.errors.push(d("transitionField", format!("{p}/transition/field"))),
                    }
                }
            }
        }
    }

    fn ports(&mut self, ctx: &LoadContext) {
        for (name, port) in &self.body.ports {
            let p = format!("/ports/{name}");
            let Some(kind) = self.kinds.get(&port.kind) else {
                self.errors.push(d("portKindUnknown", format!("{p}/kind")));
                continue;
            };
            for (i, op) in port.ops.iter().enumerate() {
                if !kind.ops.contains_key(op) {
                    self.errors.push(d("opUnknown", format!("{p}/ops/{i}")));
                }
            }
            if port.kind != "app" {
                for (key, required) in &kind.scope {
                    if *required && !port.scope.contains_key(key) {
                        self.errors.push(d("scopeInvalid", format!("{p}/scope/{key}")));
                    }
                }
                for key in port.scope.keys() {
                    if !kind.scope.contains_key(key) {
                        self.errors.push(d("scopeInvalid", format!("{p}/scope/{key}")));
                    }
                }
            } else {
                let Some(t) = &port.target else {
                    self.errors.push(d("appTargetMissing", format!("{p}/target")));
                    continue;
                };
                if !ctx.uses.iter().any(|u| u.kind == "app" && u.id == t.id && u.major == t.major && u.hash == t.hash) {
                    self.errors.push(d("appTargetMissing", format!("{p}/target")));
                    continue;
                }
                if let Some(inst) = ctx.installed.get(&t.id) {
                    if inst.hash == t.hash {
                        for (i, r) in port.import_records.iter().enumerate() {
                            if !inst.records.contains(r) {
                                self.errors.push(d("importUnknown", format!("{p}/imports/records/{i}")));
                            }
                        }
                        for (i, a) in port.import_actions.iter().enumerate() {
                            if !inst.actions.contains(a) {
                                self.errors.push(d("importUnknown", format!("{p}/imports/actions/{i}")));
                            }
                        }
                    }
                }
            }
            if let Some(c) = &port.clearance {
                for (i, l) in c.iter().enumerate() {
                    if !label_valid(l) {
                        self.errors.push(d("labelSyntax", format!("{p}/clearance/{i}")));
                    }
                }
            }
        }
    }

    fn actions(&mut self) {
        for (name, a) in &self.body.actions {
            let p = format!("/actions/{name}");
            let mut vars = Vec::new();
            for (i, prm) in a.params.iter().enumerate() {
                match resolve_type(&prm.type_src, &prm.ty, self.body, self.kinds) {
                    Ok(t) => vars.push(Var { name: prm.name.clone(), ty: t, labels: Vec::new() }),
                    Err(code) => self.errors.push(d(code, format!("{p}/params/{i}/type"))),
                }
            }
            vars.push(Var { name: "now".into(), ty: Ty::DateTime, labels: Vec::new() });
            for (i, u) in a.uses.iter().enumerate() {
                if !self.body.ports.contains_key(u) {
                    self.errors.push(d("portNotDeclared", format!("{p}/uses/{i}")));
                }
            }
            let mut cost: u64 = 0;
            if let Some(r) = &a.requires {
                if let Some(t) = self.expect(r, &vars, None, &Ty::Bool, "notBool") {
                    cost = cost.saturating_add(t.cost);
                }
            }
            let mut frame = Frame { vars };
            let mut ops = BTreeSet::new();
            let mut calls = BTreeSet::new();
            cost = cost.saturating_add(self.steps(name, a, &a.steps, &mut frame, 0, &mut ops, &mut calls));
            if let Some(e) = &a.ensures {
                if let Some(t) = self.expect(e, &frame.vars, None, &Ty::Bool, "notBool") {
                    cost = cost.saturating_add(t.cost);
                }
            }
            self.action_ops.insert(name.clone(), ops);
            self.action_calls.insert(name.clone(), calls);
            self.action_cost.insert(name.clone(), cost);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn steps(&mut self, action: &str, a: &Action, steps: &[Step], frame: &mut Frame, depth: usize, ops: &mut BTreeSet<(String, String)>, calls: &mut BTreeSet<String>) -> u64 {
        let mark = frame.vars.len();
        let mut cost: u64 = 0;
        for s in steps {
            cost = cost.saturating_add(1).saturating_add(self.step(action, a, s, frame, depth, ops, calls));
        }
        frame.vars.truncate(mark);
        cost
    }

    fn bind(&mut self, frame: &mut Frame, name: &str, ty: Ty, labels: Vec<String>, path: String) {
        if frame.vars.iter().any(|v| v.name == name) {
            self.errors.push(d("duplicateName", path));
            return;
        }
        frame.vars.push(Var { name: name.to_string(), ty, labels });
    }

    fn target_kind(&mut self, frame: &Frame, target: &str, path: String) -> Option<String> {
        match frame.vars.iter().rev().find(|v| v.name == target) {
            None => {
                self.errors.push(d("unknownName", path));
                None
            }
            Some(v) => match v.ty.strip_opt() {
                Ty::Ref(k) => Some(k.clone()),
                _ => {
                    self.errors.push(d("notARecord", path));
                    None
                }
            },
        }
    }

    fn field_write(&mut self, kind: &str, field: &str, cel: &crate::ir::Cel, frame: &Frame, field_path: String) -> u64 {
        let rec = self.body.records.get(kind);
        if field == "id" || rec.and_then(|k| k.fields.get(field)).is_some_and(|f| f.computed.is_some()) {
            self.errors.push(d("readOnlyField", field_path));
            return 0;
        }
        let Some(ty) = self.field_ty(kind, field) else {
            self.errors.push(d("unknownField", field_path));
            return 0;
        };
        self.expect(cel, &frame.vars, None, &ty, "typeMismatch").map_or(0, |t| t.cost)
    }

    #[allow(clippy::too_many_arguments)]
    fn step(&mut self, action: &str, a: &Action, s: &Step, frame: &mut Frame, depth: usize, ops: &mut BTreeSet<(String, String)>, calls: &mut BTreeSet<String>) -> u64 {
        let p = &s.path;
        match &s.kind {
            StepKind::Let { name, source } => {
                let (ty, cost, labels) = match source {
                    LetSource::Expr(c) => match self.expr(c, &frame.vars, None, None) {
                        Some(t) => (Some(t.ty), t.cost, t.labels),
                        None => (None, 0, Vec::new()),
                    },
                    LetSource::Query(q) => {
                        if !self.body.records.contains_key(&q.kind) {
                            self.errors.push(d("unknownKind", format!("{p}/query/kind")));
                            (None, 0, Vec::new())
                        } else {
                            let mut c = q.limit;
                            if let Some(w) = &q.where_ {
                                if let Some(t) = self.expect(w, &frame.vars, Some(&q.kind), &Ty::Bool, "notBool") {
                                    c = c.saturating_add(q.limit.saturating_mul(t.cost));
                                }
                            }
                            for (i, (f, _)) in q.order_by.iter().enumerate() {
                                if self.field_ty(&q.kind, f).is_none() {
                                    self.errors.push(d("unknownField", format!("{p}/query/orderBy/{i}/field")));
                                }
                                // a computed sort key is evaluated per hit
                                if let Some(t) = self.typer.computed.get(&(q.kind.clone(), f.clone())) {
                                    c = c.saturating_add(q.limit.saturating_mul(t.cost));
                                }
                            }
                            (Some(Ty::List(alloc::boxed::Box::new(Ty::Ref(q.kind.clone())), Some(q.limit))), c, Vec::new())
                        }
                    }
                    LetSource::Singleton(k) => match self.body.records.get(k) {
                        Some(kind) if kind.singleton => (Some(Ty::Ref(k.clone())), 1, Vec::new()),
                        _ => {
                            self.errors.push(d("singletonKind", format!("{p}/singleton")));
                            (None, 0, Vec::new())
                        }
                    },
                    LetSource::If { cond, then, else_ } => {
                        let mut c = self.expect(cond, &frame.vars, None, &Ty::Bool, "notBool").map_or(0, |t| t.cost);
                        let mut tys = Vec::new();
                        let mut labels = Vec::new();
                        for br in [then, else_] {
                            let mark = frame.vars.len();
                            for st in &br.steps {
                                c = c.saturating_add(1).saturating_add(self.step(action, a, st, frame, depth, ops, calls));
                            }
                            if let Some(t) = self.expr(&br.value, &frame.vars, None, None) {
                                c = c.saturating_add(t.cost);
                                labels.extend(t.labels.clone());
                                tys.push(t.ty);
                            }
                            frame.vars.truncate(mark);
                        }
                        let ty = if tys.len() == 2 {
                            match unify(&tys[0], &tys[1]) {
                                Some(t) => Some(t),
                                None => {
                                    self.errors.push(d("typeMismatch", format!("{p}/if/else/value")));
                                    None
                                }
                            }
                        } else {
                            None
                        };
                        (ty, c, labels)
                    }
                };
                if let Some(ty) = ty {
                    self.bind(frame, name, ty, labels, format!("{p}/name"));
                } else {
                    // keep the name bound so later steps don't cascade
                    if !frame.vars.iter().any(|v| v.name == *name) {
                        frame.vars.push(Var { name: name.clone(), ty: Ty::Never, labels: Vec::new() });
                    } else {
                        self.errors.push(d("duplicateName", format!("{p}/name")));
                    }
                }
                cost
            }
            StepKind::Require { expr, else_ } => {
                let mut c = self.expect(expr, &frame.vars, None, &Ty::Bool, "notBool").map_or(0, |t| t.cost);
                if let Some(e) = else_ {
                    c = c.saturating_add(self.expect(e, &frame.vars, None, &Ty::Text, "typeMismatch").map_or(0, |t| t.cost));
                }
                c
            }
            StepKind::Set { target, field, expr } => match self.target_kind(frame, target, format!("{p}/target")) {
                Some(k) => self.field_write(&k, field, expr, frame, format!("{p}/field")),
                None => 0,
            },
            StepKind::Update { target, fields } => match self.target_kind(frame, target, format!("{p}/target")) {
                Some(k) => fields.iter().map(|(f, c)| self.field_write(&k, f, c, frame, format!("{p}/fields/{f}"))).fold(0u64, |a, b| a.saturating_add(b)),
                None => 0,
            },
            StepKind::Delete { target } => {
                self.target_kind(frame, target, format!("{p}/target"));
                1
            }
            StepKind::Insert { kind, fields, by, let_ } => {
                let Some(k) = self.body.records.get(kind) else {
                    self.errors.push(d("unknownKind", format!("{p}/kind")));
                    return 0;
                };
                let mut c = 1u64;
                for (f, cel) in fields {
                    c = c.saturating_add(self.field_write(kind, f, cel, frame, format!("{p}/fields/{f}")));
                }
                for (fname, f) in &k.fields {
                    let optional = matches!(f.ty, Some(Ty::Opt(_)));
                    if f.default.is_none() && !optional && f.computed.is_none() && !fields.iter().any(|(n, _)| n == fname) {
                        self.errors.push(d("missingField", format!("{p}/fields/{fname}")));
                    }
                }
                for (i, b) in by.iter().enumerate() {
                    if k.fields.get(b).and_then(|f| f.unique.as_ref()).is_none() {
                        self.errors.push(d("upsertKey", format!("{p}/by/{i}")));
                    }
                }
                if let Some(l) = let_ {
                    self.bind(frame, l, Ty::Ref(kind.clone()), Vec::new(), format!("{p}/let"));
                }
                c
            }
            StepKind::Port { port, call, args, let_ } => {
                if !a.uses.contains(port) {
                    self.errors.push(d("portNotInUses", format!("{p}/port")));
                    if let Some(l) = let_ {
                        frame.vars.push(Var { name: l.clone(), ty: Ty::Never, labels: Vec::new() });
                    }
                    return 0;
                }
                let Some(decl) = self.body.ports.get(port) else { return 0 };
                self.used_ports.insert(port.clone());
                let Some(kind) = self.kinds.get(&decl.kind) else { return 0 };
                if !decl.ops.contains(call) {
                    self.errors.push(d("opNotDeclared", format!("{p}/call")));
                    return 0;
                }
                let Some(sig) = kind.ops.get(call) else { return 0 };
                ops.insert((port.clone(), call.clone()));
                let clearance = decl.clearance.clone().or_else(|| sig.clearance.clone());
                let mut c = 1u64;
                let mut bound = sig.max_items;
                for (name, cel) in args {
                    let ap = format!("{p}/args/{name}");
                    let Some(param) = sig.params.iter().find(|x| &x.name == name) else {
                        self.errors.push(d("unknownArg", ap));
                        continue;
                    };
                    if let Some(t) = self.expect(cel, &frame.vars, None, &param.ty, "typeMismatch") {
                        c = c.saturating_add(t.cost);
                        if let Some(cl) = &clearance {
                            let own = |l: &String| l.starts_with("pkg:");
                            if t.labels.iter().any(|l| !own(l) && !cl.contains(l)) {
                                self.warnings.push(d("labelFlow", ap.clone()));
                            }
                        }
                    }
                    if sig.max_items_arg.as_deref() == Some(name.as_str()) {
                        let lit = match &cel.ast {
                            Ok(Expr::Lit(crate::cel::Lit::Int(n))) if *n >= 1 => Some(*n as u64),
                            _ => None,
                        };
                        match (lit, sig.max_items) {
                            (Some(n), Some(max)) if n <= max => bound = Some(n),
                            (Some(n), None) => bound = Some(n),
                            _ => self.errors.push(d("boundArg", ap.clone())),
                        }
                    }
                }
                for param in &sig.params {
                    if param.default.is_none() && !args.iter().any(|(n, _)| n == &param.name) && !matches!(param.ty, Ty::Opt(_)) {
                        self.errors.push(d("missingArg", format!("{p}/args/{}", param.name)));
                    }
                }
                if let Some(l) = let_ {
                    if sig.class == OpClass::Effect || sig.result.is_none() {
                        self.errors.push(d("effectResultUsed", format!("{p}/let")));
                    } else if let Some(r) = &sig.result {
                        let ty = crate::ir::with_bound(r.clone(), match r {
                            Ty::List(..) => bound,
                            _ => None,
                        });
                        self.bind(frame, l, ty, sig.source.clone(), format!("{p}/let"));
                    }
                }
                c
            }
            StepKind::Call { action: callee, port, args } => {
                if let Some(port) = port {
                    if !a.uses.contains(port) {
                        self.errors.push(d("portNotInUses", format!("{p}/port")));
                    } else if !self.body.ports.get(port).is_some_and(|d| d.kind == "app" && d.import_actions.contains(callee)) {
                        self.errors.push(d("importUnknown", format!("{p}/action")));
                    }
                    self.used_ports.insert(port.clone());
                    let mut c = 1u64;
                    for (_, cel) in args {
                        c = c.saturating_add(self.expr(cel, &frame.vars, None, None).map_or(0, |t| t.cost));
                    }
                    return c;
                }
                let Some(target) = self.body.actions.get(callee) else {
                    self.errors.push(d("unknownName", format!("{p}/action")));
                    return 0;
                };
                calls.insert(callee.clone());
                let mut c = 1u64;
                for prm in &target.params {
                    let ap = format!("{p}/args/{}", prm.name);
                    match args.iter().find(|(n, _)| n == &prm.name) {
                        None => self.errors.push(d("missingArg", ap)),
                        Some((_, cel)) => {
                            if let Some(ty) = &prm.ty {
                                c = c.saturating_add(self.expect(cel, &frame.vars, None, ty, "typeMismatch").map_or(0, |t| t.cost));
                            }
                        }
                    }
                }
                for (n, _) in args {
                    if !target.params.iter().any(|x| &x.name == n) {
                        self.errors.push(d("unknownArg", format!("{p}/args/{n}")));
                    }
                }
                c
            }
            StepKind::For { var, in_, where_, steps } => {
                if depth + 1 > LABEL_MAX_DEPTH {
                    self.errors.push(d("forTooDeep", p.clone()));
                    return 0;
                }
                let Some(t) = self.expr(in_, &frame.vars, None, None) else { return 0 };
                let (elem, bound) = match t.ty.strip_opt() {
                    Ty::List(e, b) => ((**e).clone(), *b),
                    _ => {
                        self.errors.push(d("typeMismatch", in_.path.clone()));
                        return 0;
                    }
                };
                let Some(n) = bound else {
                    self.errors.push(d("unboundedList", in_.path.clone()));
                    return 0;
                };
                let mark = frame.vars.len();
                self.bind(frame, var, elem, t.labels.clone(), format!("{p}/var"));
                let mut body_cost = 1u64;
                if let Some(w) = where_ {
                    body_cost = body_cost.saturating_add(self.expect(w, &frame.vars, None, &Ty::Bool, "notBool").map_or(0, |t| t.cost));
                }
                body_cost = body_cost.saturating_add(self.steps(action, a, steps, frame, depth + 1, ops, calls));
                frame.vars.truncate(mark);
                t.cost.saturating_add(n.saturating_mul(body_cost))
            }
            StepKind::If { cond, then, else_ } => {
                let c = self.expect(cond, &frame.vars, None, &Ty::Bool, "notBool").map_or(0, |t| t.cost);
                let a1 = self.steps(action, a, then, frame, depth, ops, calls);
                let a2 = self.steps(action, a, else_, frame, depth, ops, calls);
                c.saturating_add(a1.max(a2))
            }
            StepKind::Declassify { name, expr, drop } => {
                for (i, l) in drop.iter().enumerate() {
                    if !label_valid(l) {
                        self.errors.push(d("labelSyntax", format!("{p}/drop/{i}")));
                    }
                }
                match self.expr(expr, &frame.vars, None, None) {
                    Some(t) => {
                        let labels = t.labels.into_iter().filter(|l| !drop.contains(l)).collect();
                        self.bind(frame, name, t.ty, labels, format!("{p}/name"));
                        t.cost
                    }
                    None => 0,
                }
            }
        }
    }

    fn action_recursion_and_cost(&mut self) {
        let graph: BTreeMap<String, Vec<String>> = self.action_calls.iter().map(|(k, v)| (k.clone(), v.iter().cloned().collect())).collect();
        let mut reported = BTreeSet::new();
        for start in graph.keys() {
            if !reported.contains(start) && cycle_from(start, &graph) {
                let members = cycle_members(start, &graph);
                if let Some(first) = members.iter().next() {
                    self.errors.push(d("recursion", format!("/actions/{first}")));
                }
                reported.extend(members);
            }
        }
        // total cost: own + callees' (recursive ones are already errors)
        fn total(name: &str, own: &BTreeMap<String, u64>, graph: &BTreeMap<String, Vec<String>>, seen: &mut BTreeSet<String>) -> u64 {
            if !seen.insert(name.to_string()) {
                return 0;
            }
            let mut c = *own.get(name).unwrap_or(&0);
            for callee in graph.get(name).map(|v| v.as_slice()).unwrap_or(&[]) {
                c = c.saturating_add(total(callee, own, graph, seen));
            }
            seen.remove(name);
            c
        }
        for name in self.body.actions.keys() {
            if reported.contains(name) {
                continue;
            }
            let c = total(name, &self.action_cost, &graph, &mut BTreeSet::new());
            if c > FUEL {
                self.errors.push(d("costBound", format!("/actions/{name}")));
            }
        }
    }

    fn gesture(&mut self) {
        let called: BTreeSet<String> = self.action_calls.values().flatten().cloned().collect();
        for (name, a) in &self.body.actions {
            if a.has_on || a.expose || called.contains(name) {
                let mut found = Vec::new();
                declassify_steps(&a.steps, &mut found);
                for path in found {
                    self.errors.push(d("declassifyNeedsGesture", path));
                }
            }
        }
    }
}

fn declassify_steps(steps: &[Step], out: &mut Vec<String>) {
    for s in steps {
        match &s.kind {
            StepKind::Declassify { .. } => out.push(s.path.clone()),
            StepKind::For { steps, .. } => declassify_steps(steps, out),
            StepKind::If { then, else_, .. } => {
                declassify_steps(then, out);
                declassify_steps(else_, out);
            }
            StepKind::Let { source: LetSource::If { then, else_, .. }, .. } => {
                declassify_steps(&then.steps, out);
                declassify_steps(&else_.steps, out);
            }
            _ => {}
        }
    }
}

fn reach<N: Ord + Clone>(from: &N, graph: &BTreeMap<N, Vec<N>>, seen: &mut BTreeSet<N>) {
    for n in graph.get(from).map(|v| v.as_slice()).unwrap_or(&[]) {
        if seen.insert(n.clone()) {
            reach(n, graph, seen);
        }
    }
}

fn cycle_from<N: Ord + Clone>(start: &N, graph: &BTreeMap<N, Vec<N>>) -> bool {
    let mut seen = BTreeSet::new();
    reach(start, graph, &mut seen);
    seen.contains(start)
}

fn cycle_members<N: Ord + Clone>(start: &N, graph: &BTreeMap<N, Vec<N>>) -> BTreeSet<N> {
    let mut from = BTreeSet::new();
    reach(start, graph, &mut from);
    from.into_iter()
        .filter(|n| {
            let mut s = BTreeSet::new();
            reach(n, graph, &mut s);
            s.contains(start)
        })
        .collect()
}

/// Check a body under the host's port kinds and the install.
pub fn check(body: &Body, kinds: &BTreeMap<String, PortKind>, ctx: &LoadContext) -> Verdict {
    let mut c = Checker {
        body,
        kinds,
        typer: Typer::new(body, kinds),
        errors: Vec::new(),
        warnings: Vec::new(),
        used_ports: BTreeSet::new(),
        action_ops: BTreeMap::new(),
        action_calls: BTreeMap::new(),
        action_cost: BTreeMap::new(),
    };
    c.records();
    c.fn_order_and_costs();
    c.fns();
    c.invariants();
    c.ports(ctx);
    c.actions();
    c.action_recursion_and_cost();
    c.gesture();
    // a webhook port an `on` clause names is used by that trigger
    for a in body.actions.values() {
        for hook in &a.webhooks {
            c.used_ports.insert(hook.clone());
        }
    }
    for name in body.ports.keys() {
        if !c.used_ports.contains(name) {
            c.warnings.push(d("unusedPort", format!("/ports/{name}")));
        }
    }
    if !c.errors.is_empty() {
        c.errors.sort();
        c.errors.dedup();
        return Verdict::Errors(c.errors);
    }
    // the install: app hashes and grants
    let mut refused = Vec::new();
    for (name, port) in &body.ports {
        if let Some(t) = &port.target {
            if let Some(inst) = ctx.installed.get(&t.id) {
                if inst.hash != t.hash {
                    refused.push(d("appHash", format!("/ports/{name}/target/hash")));
                }
            }
        }
    }
    let mut disabled = BTreeSet::new();
    if let Some(grants) = &ctx.grants {
        for (name, port) in &body.ports {
            let users = |pred: &dyn Fn(&(String, String)) -> bool| -> Vec<String> {
                c.action_ops.iter().filter(|(_, ops)| ops.iter().any(pred)).map(|(a, _)| a.clone()).collect()
            };
            match grants.get(name) {
                None => {
                    if port.optional {
                        disabled.extend(users(&|(p, _)| p == name));
                    } else {
                        refused.push(d("portNotGranted", format!("/ports/{name}")));
                    }
                }
                Some(g) => {
                    if g.ops.iter().any(|o| !port.ops.contains(o)) {
                        refused.push(d("grantExceedsDeclared", format!("/ports/{name}")));
                    } else {
                        disabled.extend(users(&|(p, o)| p == name && !g.ops.contains(o)));
                    }
                }
            }
        }
    }
    if !refused.is_empty() {
        refused.sort();
        return Verdict::Refused(refused);
    }
    c.warnings.sort();
    Verdict::Ok { warnings: c.warnings, disabled: disabled.into_iter().collect() }
}

impl Shapes for Body {
    fn fields(&self, name: &str) -> Option<Vec<(String, Ty)>> {
        self.records.get(name).map(|k| k.fields.iter().filter_map(|(n, f)| Some((n.clone(), f.ty.clone()?))).collect())
    }
    fn default(&self, name: &str, field: &str) -> Option<serde_json::Value> {
        self.records.get(name)?.fields.get(field)?.default.clone()
    }
    fn computed(&self, name: &str, field: &str) -> bool {
        crate::typeck::is_computed(self, name, field)
    }
}
