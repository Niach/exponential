//! Typing CEL against the package (spec A5.3): one type per expression,
//! the static cost (fuel units), the labels that flow in and whether it
//! dereferences a `Ref` (sync classes).

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use crate::cel::{node_count, BinOp, Expr, Lit};
use crate::ir::{Body, PortKind};
use crate::value::{Shapes, Ty};

pub const FUEL: u64 = 10_000_000;

/// A typed expression's facts.
#[derive(Debug, Clone)]
pub struct T {
    pub ty: Ty,
    pub cost: u64,
    pub labels: Vec<String>,
    pub derefs: bool,
    /// The computed fields (kind, field) it reads (#VAPP-324: the checker's
    /// DAG of computed fields and fns).
    pub reads: Vec<(String, String)>,
}

impl T {
    fn new(ty: Ty) -> T {
        T { ty, cost: 1, labels: Vec::new(), derefs: false, reads: Vec::new() }
    }
    fn absorb(&mut self, o: &T) {
        self.cost = self.cost.saturating_add(o.cost);
        self.absorb_facts(o);
    }
    /// Labels, derefs and reads, without the cost.
    fn absorb_facts(&mut self, o: &T) {
        for l in &o.labels {
            if !self.labels.contains(l) {
                self.labels.push(l.clone());
            }
        }
        self.derefs |= o.derefs;
        for r in &o.reads {
            if !self.reads.contains(r) {
                self.reads.push(r.clone());
            }
        }
    }
}

pub type E = &'static str;

/// A variable in scope.
#[derive(Debug, Clone)]
pub struct Var {
    pub name: String,
    pub ty: Ty,
    pub labels: Vec<String>,
}

pub struct Typer<'a> {
    pub body: &'a Body,
    pub kinds: &'a BTreeMap<String, PortKind>,
    /// A fn's body cost (its call costs this plus the call node and args).
    pub fn_costs: BTreeMap<String, u64>,
    /// A computed field's expression facts (#VAPP-324): a read costs its
    /// expression and carries its labels and derefs.
    pub computed: BTreeMap<(String, String), T>,
}

impl<'a> Typer<'a> {
    pub fn new(body: &'a Body, kinds: &'a BTreeMap<String, PortKind>) -> Typer<'a> {
        Typer { body, kinds, fn_costs: BTreeMap::new(), computed: BTreeMap::new() }
    }
}

impl Shapes for Typer<'_> {
    fn fields(&self, name: &str) -> Option<Vec<(String, Ty)>> {
        shape_fields(self.body, self.kinds, name)
    }
    fn default(&self, name: &str, field: &str) -> Option<serde_json::Value> {
        self.body.records.get(name)?.fields.get(field)?.default.clone()
    }
    fn computed(&self, name: &str, field: &str) -> bool {
        is_computed(self.body, name, field)
    }
}

/// Is `kind.field` a computed field of the package?
pub fn is_computed(body: &Body, kind: &str, field: &str) -> bool {
    body.records.get(kind).and_then(|k| k.fields.get(field)).is_some_and(|f| f.computed.is_some())
}

/// Fields of a record kind or a port-kind shape.
pub fn shape_fields(body: &Body, kinds: &BTreeMap<String, PortKind>, name: &str) -> Option<Vec<(String, Ty)>> {
    if let Some(k) = body.records.get(name) {
        return Some(k.fields.iter().filter_map(|(n, f)| Some((n.clone(), f.ty.clone()?))).collect());
    }
    if name == "$seq" {
        return Some(vec![
            ("device".into(), Ty::Text),
            ("end".into(), Ty::Int),
            ("name".into(), Ty::Text),
            ("next".into(), Ty::Int),
            ("prefix".into(), Ty::Text),
        ]);
    }
    kinds.values().find_map(|k| k.types.get(name).cloned())
}

/// May a value of `a` stand where `b` is expected?
pub fn assignable(a: &Ty, b: &Ty) -> bool {
    match (a, b) {
        (Ty::Never, _) | (_, Ty::Any) => true,
        (Ty::Null, Ty::Opt(_)) => true,
        (a, Ty::Opt(b)) => assignable(a.strip_opt(), b),
        (Ty::Opt(a), b) => assignable(a, b),
        (Ty::Int, Ty::Dec) => true,
        (Ty::Ref(k), Ty::Named(n)) => k == n,
        (Ty::Enum(a), Ty::Enum(b)) => a.iter().all(|x| b.contains(x)),
        (Ty::List(a, _), Ty::List(b, _)) => assignable(a, b),
        (Ty::Struct(fs), Ty::Named(_)) => fs.is_empty(),
        (Ty::Struct(a), Ty::Struct(b)) => a.len() == b.len() && a.iter().zip(b).all(|((n1, t1), (n2, t2))| n1 == n2 && assignable(t1, t2)),
        (a, b) => a == b,
    }
}

/// The common type of two branches or list items.
pub fn unify(a: &Ty, b: &Ty) -> Option<Ty> {
    match (a, b) {
        (Ty::Null, Ty::Null) => Some(Ty::Null),
        (Ty::Null, t) | (t, Ty::Null) => Some(match t {
            Ty::Opt(_) => t.clone(),
            t => Ty::Opt(Box::new(t.clone())),
        }),
        // `c ? issued : draft`: two names of one expected enum
        (Ty::Enum(x), Ty::Enum(y)) if !x.iter().all(|v| y.contains(v)) && !y.iter().all(|v| x.contains(v)) => {
            let mut all = x.clone();
            all.extend(y.iter().filter(|v| !x.contains(v)).cloned());
            Some(Ty::Enum(all))
        }
        (Ty::List(x, n), Ty::List(y, m)) => {
            let inner = unify(x, y)?;
            Some(Ty::List(Box::new(inner), match (n, m) {
                (Some(n), Some(m)) => Some((*n).max(*m)),
                _ => None,
            }))
        }
        _ => {
            if assignable(a, b) {
                Some(b.clone())
            } else if assignable(b, a) {
                Some(a.clone())
            } else {
                None
            }
        }
    }
}

fn bound_add(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    Some(a?.saturating_add(b?))
}

/// The record kind a value of this type reads fields from.
fn record_name(t: &Ty) -> Option<(&str, bool)> {
    match t.strip_opt() {
        Ty::Ref(k) => Some((k, true)),
        Ty::Named(n) => Some((n, false)),
        _ => None,
    }
}

pub struct Scope<'s> {
    pub vars: &'s [Var],
    /// The record whose fields are bare names (`where`, invariants).
    pub this: Option<&'s str>,
}

const MACROS: &[&str] = &["map", "filter", "all", "exists", "exists_one", "fold", "groupBy", "sortBy"];

impl Typer<'_> {
    fn kind_labels(&self, kind: &str, field: &str) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(k) = self.body.records.get(kind) {
            out.extend(k.labels.iter().cloned());
            if let Some(f) = k.fields.get(field) {
                out.extend(f.labels.iter().cloned());
            }
        }
        out
    }

    fn field_of(&self, t: &Ty, field: &str) -> Result<(Ty, Vec<String>, bool), E> {
        if let Some((kind, deref)) = record_name(t) {
            let fields = self.fields(kind).ok_or("unknownKind")?;
            if field == "id" {
                return Ok((Ty::Text, Vec::new(), false));
            }
            let (_, ty) = fields.into_iter().find(|(n, _)| n == field).ok_or("unknownField")?;
            return Ok((ty, self.kind_labels(kind, field), deref));
        }
        match t.strip_opt() {
            Ty::Struct(fs) => fs.iter().find(|(n, _)| n == field).map(|(_, t)| (t.clone(), Vec::new(), false)).ok_or("unknownField"),
            Ty::File => match field {
                "name" | "mime" | "hash" => Ok((Ty::Text, Vec::new(), false)),
                "size" => Ok((Ty::Int, Vec::new(), false)),
                _ => Err("unknownField"),
            },
            _ => Err("unknownField"),
        }
    }

    /// A read of `kind.field`: when it is computed, its expression's cost,
    /// labels and derefs join the read's.
    fn computed_read(&self, kind: &str, field: &str, t: &mut T) {
        if !is_computed(self.body, kind, field) {
            return;
        }
        let key = (kind.to_string(), field.to_string());
        if let Some(c) = self.computed.get(&key) {
            t.cost = t.cost.saturating_add(c.cost);
            t.absorb_facts(c);
        }
        if !t.reads.contains(&key) {
            t.reads.push(key);
        }
    }

    pub fn infer(&self, e: &Expr, scope: &Scope, expected: Option<&Ty>) -> Result<T, E> {
        let mut extra: Vec<Var> = Vec::new();
        self.infer_in(e, scope, &mut extra, expected)
    }

    fn lookup<'v>(&self, name: &str, scope: &'v Scope, extra: &'v [Var]) -> Option<&'v Var> {
        extra.iter().rev().find(|v| v.name == name).or_else(|| scope.vars.iter().rev().find(|v| v.name == name))
    }

    fn infer_in(&self, e: &Expr, scope: &Scope, extra: &mut Vec<Var>, expected: Option<&Ty>) -> Result<T, E> {
        match e {
            Expr::Lit(l) => Ok(T::new(match l {
                Lit::Null => Ty::Null,
                Lit::Bool(_) => Ty::Bool,
                Lit::Int(_) => Ty::Int,
                Lit::Dec(_) => Ty::Dec,
                Lit::Text(_) => Ty::Text,
            })),
            Expr::Ident(name) => {
                if let Some(v) = self.lookup(name, scope, extra) {
                    let mut t = T::new(v.ty.clone());
                    t.labels = v.labels.clone();
                    return Ok(t);
                }
                if let Some(kind) = scope.this {
                    if name == "self" {
                        return Ok(T::new(Ty::Named(kind.to_string())));
                    }
                    if let Ok((ty, labels, _)) = self.field_of(&Ty::Named(kind.to_string()), name) {
                        let mut t = T::new(ty);
                        t.labels = labels;
                        self.computed_read(kind, name, &mut t);
                        return Ok(t);
                    }
                }
                match expected.map(|t| t.strip_opt()) {
                    Some(Ty::Enum(vals)) if vals.contains(name) => Ok(T::new(Ty::Enum(vec![name.clone()]))),
                    Some(Ty::Enum(_)) => Err("enumValue"),
                    _ => Err("unknownName"),
                }
            }
            Expr::Field(target, field) => {
                let t = self.infer_in(target, scope, extra, None)?;
                let (ty, labels, deref) = self.field_of(&t.ty, field)?;
                let mut out = T::new(ty);
                out.absorb(&t);
                out.labels.extend(labels);
                out.derefs |= deref;
                if let Some((kind, _)) = record_name(&t.ty) {
                    if is_computed(self.body, kind, field) {
                        // a computed field is evaluated against a STORED
                        // record: through a `Ref`, or `self` in the kind's
                        // own scope; a record value (an embedded `Line`, a
                        // fn's `Invoice` param) carries none
                        let own = matches!(&**target, Expr::Ident(n) if n == "self") && scope.this == Some(kind) && self.lookup("self", scope, extra).is_none();
                        if !deref && !own {
                            return Err("computedNeedsRef");
                        }
                        self.computed_read(kind, field, &mut out);
                    }
                }
                Ok(out)
            }
            Expr::Index(target, index) => {
                let t = self.infer_in(target, scope, extra, None)?;
                let i = self.infer_in(index, scope, extra, None)?;
                let Ty::List(inner, _) = t.ty.strip_opt() else { return Err("typeMismatch") };
                if !assignable(&i.ty, &Ty::Int) {
                    return Err("typeMismatch");
                }
                let mut out = T::new((**inner).clone());
                out.absorb(&t);
                out.absorb(&i);
                Ok(out)
            }
            Expr::Not(a) => {
                let t = self.infer_in(a, scope, extra, Some(&Ty::Bool))?;
                if !assignable(&t.ty, &Ty::Bool) {
                    return Err("typeMismatch");
                }
                let mut out = T::new(Ty::Bool);
                out.absorb(&t);
                Ok(out)
            }
            Expr::Neg(a) => {
                let t = self.infer_in(a, scope, extra, None)?;
                if !t.ty.is_numeric() {
                    return Err("typeMismatch");
                }
                let mut out = T::new(t.ty.strip_opt().clone());
                out.absorb(&t);
                Ok(out)
            }
            Expr::Cond(c, a, b) => {
                let ct = self.infer_in(c, scope, extra, Some(&Ty::Bool))?;
                if !assignable(&ct.ty, &Ty::Bool) {
                    return Err("notBool");
                }
                let at = self.infer_in(a, scope, extra, expected)?;
                let bt = self.infer_in(b, scope, extra, expected)?;
                let ty = unify(&at.ty, &bt.ty).ok_or("typeMismatch")?;
                let mut out = T::new(ty);
                out.absorb(&ct);
                out.absorb(&at);
                out.absorb(&bt);
                Ok(out)
            }
            Expr::List(items) => {
                let mut ty = Ty::Never;
                let mut out = T::new(Ty::Never);
                for it in items {
                    let inner_expected = match expected.map(|t| t.strip_opt()) {
                        Some(Ty::List(t, _)) => Some(&**t),
                        _ => None,
                    };
                    let t = self.infer_in(it, scope, extra, inner_expected)?;
                    ty = unify(&ty, &t.ty).ok_or("typeMismatch")?;
                    out.absorb(&t);
                }
                out.ty = Ty::List(Box::new(ty), Some(items.len() as u64));
                Ok(out)
            }
            Expr::Map(items) => {
                let mut out = T::new(Ty::Never);
                let mut fields = Vec::new();
                for (k, v) in items {
                    let t = self.infer_in(v, scope, extra, None)?;
                    fields.push((k.clone(), t.ty.clone()));
                    out.absorb(&t);
                }
                fields.sort_by(|a, b| a.0.cmp(&b.0));
                out.ty = Ty::Struct(fields);
                Ok(out)
            }
            Expr::Bin(op, l, r) => self.binary(*op, l, r, scope, extra, expected),
            Expr::Call(target, name, args) => self.call(target.as_deref(), name, args, scope, extra, expected),
        }
    }

    fn binary(&self, op: BinOp, l: &Expr, r: &Expr, scope: &Scope, extra: &mut Vec<Var>, expected: Option<&Ty>) -> Result<T, E> {
        let both = |s: &Self, extra: &mut Vec<Var>, le: Option<&Ty>| -> Result<(T, T), E> {
            match s.infer_in(l, scope, extra, le) {
                Ok(lt) => {
                    let rexp = match op {
                        BinOp::In => None,
                        _ => Some(lt.ty.clone()),
                    };
                    let rt = s.infer_in(r, scope, extra, rexp.as_ref())?;
                    Ok((lt, rt))
                }
                Err("unknownName") if matches!(l, Expr::Ident(_)) => {
                    let rt = s.infer_in(r, scope, extra, None)?;
                    let lexp = match (op, rt.ty.strip_opt()) {
                        (BinOp::In, Ty::List(t, _)) => (**t).clone(),
                        _ => rt.ty.clone(),
                    };
                    let lt = s.infer_in(l, scope, extra, Some(&lexp))?;
                    Ok((lt, rt))
                }
                Err(e) => Err(e),
            }
        };
        let (lt, rt) = match op {
            BinOp::And | BinOp::Or => {
                let lt = self.infer_in(l, scope, extra, Some(&Ty::Bool))?;
                let rt = self.infer_in(r, scope, extra, Some(&Ty::Bool))?;
                if !assignable(&lt.ty, &Ty::Bool) || !assignable(&rt.ty, &Ty::Bool) {
                    return Err("typeMismatch");
                }
                (lt, rt)
            }
            BinOp::Coalesce => {
                let lt = self.infer_in(l, scope, extra, expected)?;
                let inner = lt.ty.strip_opt().clone();
                let rt = self.infer_in(r, scope, extra, Some(&inner))?;
                (lt, rt)
            }
            BinOp::Eq | BinOp::Ne | BinOp::In => both(self, extra, None)?,
            _ => {
                let lt = self.infer_in(l, scope, extra, None)?;
                let rt = self.infer_in(r, scope, extra, Some(&lt.ty))?;
                (lt, rt)
            }
        };
        let (a, b) = (lt.ty.strip_opt(), rt.ty.strip_opt());
        let ty = match op {
            BinOp::And | BinOp::Or => Ty::Bool,
            BinOp::Eq | BinOp::Ne => {
                let ok = unify(&lt.ty, &rt.ty).is_some() || (a.is_numeric() && b.is_numeric()) || matches!(a, Ty::Null) || matches!(b, Ty::Null);
                if !ok {
                    return Err("typeMismatch");
                }
                Ty::Bool
            }
            BinOp::In => {
                let Ty::List(inner, _) = b else { return Err("typeMismatch") };
                if unify(a, inner).is_none() && !(a.is_numeric() && inner.is_numeric()) {
                    return Err("typeMismatch");
                }
                Ty::Bool
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let ok = (a.is_numeric() && b.is_numeric()) || (a == b && matches!(a, Ty::Text | Ty::Date | Ty::DateTime));
                if !ok {
                    return Err("typeMismatch");
                }
                Ty::Bool
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => match (a, b) {
                (Ty::Int, Ty::Int) => {
                    if op == BinOp::Div {
                        Ty::Dec
                    } else {
                        Ty::Int
                    }
                }
                (x, y) if x.is_numeric() && y.is_numeric() && op != BinOp::Mod => Ty::Dec,
                (Ty::Text, Ty::Text) if op == BinOp::Add => Ty::Text,
                (Ty::List(x, n), Ty::List(y, m)) if op == BinOp::Add => Ty::List(Box::new(unify(x, y).ok_or("typeMismatch")?), bound_add(*n, *m)),
                _ => return Err("typeMismatch"),
            },
            BinOp::Coalesce => unify(lt.ty.strip_opt(), &rt.ty).ok_or("typeMismatch")?,
        };
        let mut out = T::new(ty);
        out.absorb(&lt);
        out.absorb(&rt);
        Ok(out)
    }

    fn call(&self, target: Option<&Expr>, name: &str, args: &[Expr], scope: &Scope, extra: &mut Vec<Var>, _expected: Option<&Ty>) -> Result<T, E> {
        if let (Some(t), true) = (target, MACROS.contains(&name)) {
            return self.macro_call(t, name, args, scope, extra);
        }
        // `x.f(a)` = `f(x, a)`
        let mut all: Vec<&Expr> = Vec::new();
        if let Some(t) = target {
            all.push(t);
        }
        all.extend(args.iter());
        if let Some(f) = self.body.fns.get(name) {
            if all.len() != f.params.len() {
                return Err("arity");
            }
            let mut out = T::new(f.result.clone().ok_or("typeMismatch")?);
            for (a, p) in all.iter().zip(&f.params) {
                let pty = p.ty.clone().ok_or("typeMismatch")?;
                let t = self.infer_in(a, scope, extra, Some(&pty))?;
                if !assignable(&t.ty, &pty) {
                    return Err("typeMismatch");
                }
                out.absorb(&t);
            }
            out.cost = out.cost.saturating_add(*self.fn_costs.get(name).unwrap_or(&0));
            return Ok(out);
        }
        let mut ts = Vec::new();
        for a in &all {
            ts.push(self.infer_in(a, scope, extra, None)?);
        }
        let tys: Vec<&Ty> = ts.iter().map(|t| t.ty.strip_opt()).collect();
        let n = tys.len();
        let arity = |min: usize, max: usize| if n < min || n > max { Err("arity") } else { Ok(()) };
        let is = |i: usize, f: &dyn Fn(&Ty) -> bool| if f(tys[i]) { Ok(()) } else { Err("typeMismatch") };
        let num = |t: &Ty| t.is_numeric();
        let text = |t: &Ty| matches!(t, Ty::Text);
        let int = |t: &Ty| matches!(t, Ty::Int);
        let date = |t: &Ty| matches!(t, Ty::Date);
        let ty = match name {
            // format 6 carry-overs (VAPP-315): `orElse(v, d)` = `v ?? d`;
            // `coalesce(list)` = the first non-null item, or null.
            "orElse" => {
                arity(2, 2)?;
                unify(tys[0], &ts[1].ty).ok_or("typeMismatch")?
            }
            "coalesce" => {
                arity(1, 1)?;
                match tys[0] {
                    Ty::List(t, _) => Ty::Opt(Box::new(t.strip_opt().clone())),
                    _ => return Err("typeMismatch"),
                }
            }
            "size" => {
                arity(1, 1)?;
                is(0, &|t| matches!(t, Ty::Text | Ty::List(..)))?;
                Ty::Int
            }
            "dec" | "money" | "int" => {
                arity(1, 1)?;
                is(0, &|t| matches!(t, Ty::Int | Ty::Dec | Ty::Text))?;
                if name == "int" {
                    Ty::Int
                } else {
                    Ty::Dec
                }
            }
            "text" | "string" => {
                arity(1, 1)?;
                is(0, &|t| matches!(t, Ty::Int | Ty::Dec | Ty::Bool | Ty::Date | Ty::DateTime | Ty::Enum(_) | Ty::Text))?;
                Ty::Text
            }
            "round" => {
                arity(2, 2)?;
                is(0, &num)?;
                is(1, &int)?;
                Ty::Dec
            }
            "floor" | "ceil" => {
                arity(1, 1)?;
                is(0, &num)?;
                Ty::Dec
            }
            "abs" => {
                arity(1, 1)?;
                is(0, &num)?;
                tys[0].clone()
            }
            "min" | "max" => {
                if n == 0 {
                    return Err("arity");
                }
                if !tys.iter().all(|t| t.is_numeric()) {
                    return Err("typeMismatch");
                }
                if tys.iter().all(|t| matches!(t, Ty::Int)) {
                    Ty::Int
                } else {
                    Ty::Dec
                }
            }
            "sum" => {
                arity(1, 1)?;
                match tys[0] {
                    Ty::List(t, _) if matches!(t.strip_opt(), Ty::Int | Ty::Never) => Ty::Int,
                    Ty::List(t, _) if t.is_numeric() => Ty::Dec,
                    _ => return Err("typeMismatch"),
                }
            }
            "distinct" => {
                arity(1, 1)?;
                is(0, &|t| matches!(t, Ty::List(..)))?;
                tys[0].clone()
            }
            "streak" => {
                arity(2, 3)?;
                is(0, &|t| matches!(t, Ty::List(x, _) if matches!(x.strip_opt(), Ty::Date | Ty::Never)))?;
                is(1, &date)?;
                if n == 3 {
                    is(2, &int)?;
                }
                Ty::Int
            }
            "join" => {
                arity(1, 2)?;
                is(0, &|t| matches!(t, Ty::List(x, _) if matches!(x.strip_opt(), Ty::Text | Ty::Never)))?;
                if n == 2 {
                    is(1, &text)?;
                }
                Ty::Text
            }
            "split" => {
                arity(2, 2)?;
                is(0, &text)?;
                is(1, &text)?;
                Ty::List(Box::new(Ty::Text), None)
            }
            "replace" => {
                arity(3, 3)?;
                for i in 0..3 {
                    is(i, &text)?;
                }
                Ty::Text
            }
            "fill" => {
                arity(2, 2)?;
                is(0, &text)?;
                is(1, &|t| matches!(t, Ty::Struct(_)))?;
                Ty::Text
            }
            "startsWith" | "endsWith" | "contains" => {
                arity(2, 2)?;
                is(0, &text)?;
                is(1, &text)?;
                Ty::Bool
            }
            "trim" | "lower" | "upper" => {
                arity(1, 1)?;
                is(0, &text)?;
                Ty::Text
            }
            "formatDate" => {
                arity(2, 2)?;
                is(0, &|t| matches!(t, Ty::Date | Ty::DateTime))?;
                is(1, &text)?;
                Ty::Text
            }
            "encode" => {
                arity(2, 2)?;
                is(0, &text)?;
                is(1, &text)?;
                Ty::File
            }
            "year" | "month" | "day" | "weekday" | "isoWeek" => {
                arity(1, 1)?;
                is(0, &date)?;
                Ty::Int
            }
            "date" => {
                arity(2, 2)?;
                is(0, &|t| matches!(t, Ty::DateTime))?;
                is(1, &int)?;
                Ty::Date
            }
            "dateAdd" => {
                arity(3, 3)?;
                is(0, &date)?;
                is(1, &int)?;
                is(2, &text)?;
                Ty::Date
            }
            "dateDiff" => {
                arity(3, 3)?;
                is(0, &date)?;
                is(1, &date)?;
                is(2, &text)?;
                Ty::Int
            }
            _ => return Err("unknownName"),
        };
        let mut out = T::new(ty);
        for t in &ts {
            out.absorb(t);
        }
        Ok(out)
    }

    fn macro_call(&self, target: &Expr, name: &str, args: &[Expr], scope: &Scope, extra: &mut Vec<Var>) -> Result<T, E> {
        let t = self.infer_in(target, scope, extra, None)?;
        let Ty::List(elem, bound) = t.ty.strip_opt().clone() else { return Err("typeMismatch") };
        let bound_n = bound.ok_or("unboundedList")?;
        let var = |e: &Expr| match e {
            Expr::Ident(n) => Ok(n.clone()),
            _ => Err("syntax"),
        };
        let want = if name == "fold" { 4 } else { 2 };
        if args.len() != want {
            return Err("arity");
        }
        let x = var(&args[0])?;
        let mut out = T::new(Ty::Never);
        out.absorb(&t);
        let body_t;
        let ty = if name == "fold" {
            let acc = var(&args[1])?;
            let init = self.infer_in(&args[2], scope, extra, None)?;
            out.absorb(&init);
            extra.push(Var { name: x, ty: (*elem).clone(), labels: t.labels.clone() });
            extra.push(Var { name: acc, ty: init.ty.clone(), labels: Vec::new() });
            let b = self.infer_in(&args[3], scope, extra, Some(&init.ty));
            extra.pop();
            extra.pop();
            body_t = b?;
            let ty = unify(&init.ty, &body_t.ty).ok_or("typeMismatch")?;
            ty
        } else {
            extra.push(Var { name: x, ty: (*elem).clone(), labels: t.labels.clone() });
            let b = self.infer_in(&args[1], scope, extra, None);
            extra.pop();
            body_t = b?;
            match name {
                "map" => Ty::List(Box::new(body_t.ty.clone()), bound),
                "filter" | "all" | "exists" | "exists_one" => {
                    if !assignable(&body_t.ty, &Ty::Bool) {
                        return Err("notBool");
                    }
                    if name == "filter" {
                        Ty::List(elem.clone(), bound)
                    } else {
                        Ty::Bool
                    }
                }
                "groupBy" => Ty::List(
                    Box::new(Ty::Struct(vec![("items".to_string(), Ty::List(elem.clone(), bound)), ("key".to_string(), body_t.ty.clone())])),
                    bound,
                ),
                _ => Ty::List(elem.clone(), bound), // sortBy
            }
        };
        out.ty = ty;
        out.cost = out.cost.saturating_add(bound_n.saturating_mul(body_t.cost));
        for l in &body_t.labels {
            if !out.labels.contains(l) {
                out.labels.push(l.clone());
            }
        }
        out.derefs |= body_t.derefs;
        for r in &body_t.reads {
            if !out.reads.contains(r) {
                out.reads.push(r.clone());
            }
        }
        Ok(out)
    }
}

/// Every fn a CEL expression calls by name.
pub fn called_fns(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Lit(_) | Expr::Ident(_) => {}
        Expr::Field(a, _) | Expr::Not(a) | Expr::Neg(a) => called_fns(a, out),
        Expr::Index(a, b) | Expr::Bin(_, a, b) => {
            called_fns(a, out);
            called_fns(b, out);
        }
        Expr::Call(t, name, args) => {
            out.push(name.clone());
            if let Some(t) = t {
                called_fns(t, out);
            }
            for a in args {
                called_fns(a, out);
            }
        }
        Expr::Cond(a, b, c) => {
            called_fns(a, out);
            called_fns(b, out);
            called_fns(c, out);
        }
        Expr::List(items) => items.iter().for_each(|i| called_fns(i, out)),
        Expr::Map(items) => items.iter().for_each(|(_, i)| called_fns(i, out)),
    }
}

/// The plain node count (no bound multiplication) of an expression.
pub fn nodes(e: &Expr) -> u64 {
    node_count(e)
}
