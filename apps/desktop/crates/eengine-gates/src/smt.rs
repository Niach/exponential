//! Gate 5's proofs for linear arithmetic: for an expression invariant over
//! one kind's Int, Dec, Bool and enum fields and a straight-line action
//! (`let`, `require`, `set`/`update`/`insert`/`delete` on that kind, effect
//! port calls), the SMT-LIB query "the invariant held on every record the
//! action reads (and `requires` and every `require` hold), yet one record
//! it writes breaks it". `unsat` = preserved for every input, not just the
//! sampled ones; `sat` = a counterexample (a hard reason). Anything outside
//! the fragment is `NotLinear` and left to the runs.
//!
//! The encoding is always built (and unit-tested); feature `z3` runs it
//! through the `z3` binary on PATH (no linking, no system library).
//! Int is unbounded here: an overflow rolls the run back in the engine,
//! so a proof over unbounded integers is sound for the committed runs.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use eengine_core::cel::{BinOp, Expr, Lit};
use eengine_core::ir::{Action, Body, InvariantRule, LetSource, StepKind};
use eengine_core::value::Ty;

use crate::{GateResult, Reason};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Int,
    Real,
    Bool,
    /// An enum, encoded as an Int index.
    Enum,
}

#[derive(Debug, Clone)]
struct Term {
    sort: Sort,
    smt: String,
    /// The enum symbols when `sort == Enum`.
    symbols: Option<Vec<String>>,
}

/// A record the action can see: its current field terms.
#[derive(Debug, Clone)]
struct Rec {
    fields: BTreeMap<String, Term>,
    touched: bool,
    alive: bool,
}

struct Enc<'a> {
    body: &'a Body,
    kind: &'a str,
    decls: Vec<String>,
    asserts: Vec<String>,
    fresh: u32,
    /// Ref<kind> params and inserted records by variable name.
    recs: BTreeMap<String, Rec>,
    /// Inserted records without a name.
    anon: Vec<Rec>,
    /// Scalar params and lets.
    vars: BTreeMap<String, Term>,
}

type R<T> = Result<T, String>;

fn sort_of(ty: &Ty) -> Option<(Sort, Option<Vec<String>>)> {
    Some(match ty {
        Ty::Int => (Sort::Int, None),
        Ty::Dec => (Sort::Real, None),
        Ty::Bool => (Sort::Bool, None),
        Ty::Enum(v) => (Sort::Enum, Some(v.clone())),
        _ => return None,
    })
}

fn smt_sort(s: Sort) -> &'static str {
    match s {
        Sort::Int | Sort::Enum => "Int",
        Sort::Real => "Real",
        Sort::Bool => "Bool",
    }
}

fn ident_ok(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect()
}

impl Enc<'_> {
    fn declare(&mut self, base: &str, sort: Sort, symbols: Option<Vec<String>>) -> Term {
        self.fresh += 1;
        let name = format!("{}_{}", ident_ok(base), self.fresh);
        self.decls.push(format!("(declare-const {name} {})", smt_sort(sort)));
        if let Some(s) = &symbols {
            self.asserts.push(format!("(and (<= 0 {name}) (< {name} {}))", s.len()));
        }
        Term { sort, smt: name, symbols }
    }

    /// A fresh record of the kind with unknown fields (a pre state).
    fn fresh_record(&mut self, base: &str) -> R<Rec> {
        let mut fields = BTreeMap::new();
        for (f, fd) in &self.body.records[self.kind].fields {
            if fd.computed.is_some() {
                continue;
            }
            if let Some((s, sym)) = fd.ty.as_ref().and_then(sort_of) {
                fields.insert(f.clone(), self.declare(&format!("{base}_{f}"), s, sym));
            }
        }
        Ok(Rec { fields, touched: false, alive: true })
    }

    fn num(a: Term, want_real: bool) -> R<String> {
        match (a.sort, want_real) {
            (Sort::Int, true) => Ok(format!("(to_real {})", a.smt)),
            (Sort::Int, false) | (Sort::Real, true) => Ok(a.smt),
            _ => Err("not a number".into()),
        }
    }

    fn arith(op: &str, a: Term, b: Term) -> R<Term> {
        let real = a.sort == Sort::Real || b.sort == Sort::Real;
        Ok(Term { sort: if real { Sort::Real } else { Sort::Int }, smt: format!("({op} {} {})", Enc::num(a, real)?, Enc::num(b, real)?), symbols: None })
    }

    fn is_const(e: &Expr) -> bool {
        match e {
            Expr::Lit(Lit::Int(_) | Lit::Dec(_)) => true,
            Expr::Neg(x) => Enc::is_const(x),
            _ => false,
        }
    }

    /// `expected` = the enum a bare symbol resolves against.
    fn term(&self, e: &Expr, rec: Option<&Rec>, expected: Option<&[String]>) -> R<Term> {
        let bool_t = |smt: String| Term { sort: Sort::Bool, smt, symbols: None };
        match e {
            Expr::Lit(Lit::Int(i)) => Ok(Term { sort: Sort::Int, smt: if *i < 0 { format!("(- {})", i.unsigned_abs()) } else { i.to_string() }, symbols: None }),
            Expr::Lit(Lit::Dec(d)) => {
                let t = d.to_text();
                let neg = t.starts_with('-');
                let t = t.trim_start_matches('-');
                let smt = match t.split_once('.') {
                    Some((a, b)) => {
                        let digits = format!("{a}{b}");
                        let digits = digits.trim_start_matches('0');
                        format!("(/ {}.0 1{}.0)", if digits.is_empty() { "0" } else { digits }, "0".repeat(b.len()))
                    }
                    None => format!("{t}.0"),
                };
                Ok(Term { sort: Sort::Real, smt: if neg { format!("(- {smt})") } else { smt }, symbols: None })
            }
            Expr::Lit(Lit::Bool(b)) => Ok(bool_t(b.to_string())),
            Expr::Ident(n) => {
                if let Some(t) = self.vars.get(n) {
                    return Ok(t.clone());
                }
                if let Some(t) = rec.and_then(|r| r.fields.get(n)) {
                    return Ok(t.clone());
                }
                if let Some(syms) = expected {
                    if let Some(i) = syms.iter().position(|s| s == n) {
                        return Ok(Term { sort: Sort::Enum, smt: i.to_string(), symbols: Some(syms.to_vec()) });
                    }
                }
                Err(format!("`{n}` is outside the fragment"))
            }
            Expr::Field(t, f) => match t.as_ref() {
                Expr::Ident(v) => {
                    let r = self.recs.get(v).ok_or_else(|| format!("`{v}.{f}` is outside the fragment"))?;
                    r.fields.get(f).cloned().ok_or_else(|| format!("`{v}.{f}` is no linear field"))
                }
                _ => Err("a nested field read".into()),
            },
            Expr::Not(x) => {
                let a = self.term(x, rec, None)?;
                if a.sort != Sort::Bool {
                    return Err("`!` on a non-Bool".into());
                }
                Ok(bool_t(format!("(not {})", a.smt)))
            }
            Expr::Neg(x) => {
                let a = self.term(x, rec, None)?;
                match a.sort {
                    Sort::Int | Sort::Real => Ok(Term { smt: format!("(- {})", a.smt), ..a }),
                    _ => Err("`-` on a non-number".into()),
                }
            }
            Expr::Cond(c, a, b) => {
                let c = self.term(c, rec, None)?;
                let a = self.term(a, rec, expected)?;
                let b = self.term(b, rec, expected.or(a.symbols.as_deref()))?;
                if c.sort != Sort::Bool {
                    return Err("a non-Bool condition".into());
                }
                if a.sort == b.sort {
                    Ok(Term { smt: format!("(ite {} {} {})", c.smt, a.smt, b.smt), ..a })
                } else if matches!((a.sort, b.sort), (Sort::Int, Sort::Real) | (Sort::Real, Sort::Int)) {
                    Ok(Term { sort: Sort::Real, smt: format!("(ite {} {} {})", c.smt, Enc::num(a, true)?, Enc::num(b, true)?), symbols: None })
                } else {
                    Err("branches of different sorts".into())
                }
            }
            Expr::Bin(op, a, b) => {
                use BinOp::*;
                match op {
                    And | Or => {
                        let (x, y) = (self.term(a, rec, None)?, self.term(b, rec, None)?);
                        if x.sort != Sort::Bool || y.sort != Sort::Bool {
                            return Err("a non-Bool operand".into());
                        }
                        Ok(bool_t(format!("({} {} {})", if *op == And { "and" } else { "or" }, x.smt, y.smt)))
                    }
                    Add | Sub => Enc::arith(if *op == Add { "+" } else { "-" }, self.term(a, rec, None)?, self.term(b, rec, None)?),
                    Mul => {
                        if !(Enc::is_const(a) || Enc::is_const(b)) {
                            return Err("a product of two variables".into());
                        }
                        Enc::arith("*", self.term(a, rec, None)?, self.term(b, rec, None)?)
                    }
                    Eq | Ne | Lt | Le | Gt | Ge => {
                        // enums: resolve a bare symbol against the other side
                        let x0 = self.term(a, rec, None);
                        let (x, y) = match x0 {
                            Ok(x) => {
                                let y = self.term(b, rec, x.symbols.as_deref())?;
                                (x, y)
                            }
                            Err(_) => {
                                let y = self.term(b, rec, None)?;
                                let x = self.term(a, rec, y.symbols.as_deref())?;
                                (x, y)
                            }
                        };
                        let f = match op {
                            Eq => "=",
                            Ne => "distinct",
                            Lt => "<",
                            Le => "<=",
                            Gt => ">",
                            _ => ">=",
                        };
                        if x.sort == Sort::Enum || y.sort == Sort::Enum {
                            if x.sort != y.sort || !matches!(op, Eq | Ne) {
                                return Err("an enum compared to a non-enum".into());
                            }
                            return Ok(bool_t(format!("({f} {} {})", x.smt, y.smt)));
                        }
                        if x.sort == Sort::Bool || y.sort == Sort::Bool {
                            if x.sort != y.sort || !matches!(op, Eq | Ne) {
                                return Err("Bool ordering".into());
                            }
                            return Ok(bool_t(format!("({f} {} {})", x.smt, y.smt)));
                        }
                        let real = x.sort == Sort::Real || y.sort == Sort::Real;
                        Ok(bool_t(format!("({f} {} {})", Enc::num(x, real)?, Enc::num(y, real)?)))
                    }
                    _ => Err(format!("operator {op:?} is outside the fragment")),
                }
            }
            _ => Err("a call, list, map or index is outside the fragment".into()),
        }
    }

    fn default_term(&self, field: &str) -> R<Term> {
        let fd = &self.body.records[self.kind].fields[field];
        let (sort, sym) = fd.ty.as_ref().and_then(sort_of).ok_or("a non-linear field")?;
        let d = fd.default.as_ref().ok_or_else(|| format!("`{field}` has no default"))?;
        let smt = match (sort, d) {
            (Sort::Int, serde_json::Value::Number(n)) => n.as_i64().ok_or("default")?.to_string(),
            (Sort::Real, serde_json::Value::String(s)) => {
                let dec = eengine_core::dec::Dec::parse(s).map_err(|_| "default")?;
                return self.term(&Expr::Lit(Lit::Dec(dec)), None, None);
            }
            (Sort::Real, serde_json::Value::Number(n)) => format!("{}.0", n.as_i64().ok_or("default")?),
            (Sort::Bool, serde_json::Value::Bool(b)) => b.to_string(),
            (Sort::Enum, serde_json::Value::String(s)) => sym.as_ref().and_then(|v| v.iter().position(|x| x == s)).ok_or("default")?.to_string(),
            _ => return Err("a default outside the fragment".into()),
        };
        Ok(Term { sort, smt, symbols: sym })
    }

    fn bool_of(&self, e: &Expr) -> R<String> {
        let t = self.term(e, None, None)?;
        if t.sort != Sort::Bool {
            return Err("a non-Bool condition".into());
        }
        Ok(t.smt)
    }

    fn assign(&mut self, target: &str, field: &str, e: &Expr) -> R<()> {
        let Some(r) = self.recs.get(target) else { return Ok(()) }; // another kind: irrelevant
        let Some(old) = r.fields.get(field).cloned() else {
            return if self.body.records[self.kind].fields.contains_key(field) { Err(format!("`{field}` is no linear field")) } else { Ok(()) };
        };
        let t = self.term(e, None, old.symbols.as_deref())?;
        let t = match (old.sort, t.sort) {
            (Sort::Real, Sort::Int) => Term { sort: Sort::Real, smt: format!("(to_real {})", t.smt), symbols: None },
            (a, b) if a == b => t,
            _ => return Err(format!("`{target}.{field}` gets another sort")),
        };
        let v = self.declare(&format!("{target}_{field}"), old.sort, old.symbols.clone());
        self.asserts.push(format!("(= {} {})", v.smt, t.smt));
        let r = self.recs.get_mut(target).expect("checked");
        r.fields.insert(field.to_string(), v);
        r.touched = true;
        Ok(())
    }

    fn steps(&mut self, steps: &[eengine_core::ir::Step]) -> R<()> {
        for s in steps {
            match &s.kind {
                StepKind::Let { name, source: LetSource::Expr(c) } => {
                    let ast = c.ast.as_ref().map_err(|_| "parse")?;
                    match self.term(ast, None, None) {
                        Ok(t) => {
                            let v = self.declare(name, t.sort, t.symbols.clone());
                            self.asserts.push(format!("(= {} {})", v.smt, t.smt));
                            self.vars.insert(name.clone(), v);
                        }
                        // an unusable let only matters if read later (then that read fails)
                        Err(_) => {}
                    }
                }
                StepKind::Require { expr, .. } => {
                    let ast = expr.ast.as_ref().map_err(|_| "parse")?;
                    let b = self.bool_of(ast)?;
                    self.asserts.push(b);
                }
                StepKind::Set { target, field, expr } => {
                    let ast = expr.ast.as_ref().map_err(|_| "parse")?;
                    self.assign(target, field, ast)?;
                }
                StepKind::Update { target, fields } => {
                    // all right-hand sides read the state before the update
                    let snapshot = self.recs.clone();
                    let mut news = Vec::new();
                    for (f, c) in fields {
                        news.push((f.clone(), c.ast.clone().map_err(|_| "parse")?));
                    }
                    for (f, e) in news {
                        let now = std::mem::replace(&mut self.recs, snapshot.clone());
                        let r = self.assign(target, &f, &e);
                        let updated = self.recs.get(target).and_then(|r| r.fields.get(&f)).cloned();
                        self.recs = now;
                        r?;
                        if let (Some(u), Some(rec)) = (updated, self.recs.get_mut(target)) {
                            rec.fields.insert(f, u);
                            rec.touched = true;
                        }
                    }
                }
                StepKind::Delete { target } => {
                    if let Some(r) = self.recs.get_mut(target) {
                        r.alive = false;
                    }
                }
                StepKind::Insert { kind, fields, by, let_ } => {
                    if kind != self.kind {
                        continue;
                    }
                    if !by.is_empty() {
                        return Err("an upsert".into());
                    }
                    let mut rec = Rec { fields: BTreeMap::new(), touched: true, alive: true };
                    let given: BTreeMap<&str, &eengine_core::ir::Cel> = fields.iter().map(|(f, c)| (f.as_str(), c)).collect();
                    for (f, fd) in &self.body.records[self.kind].fields {
                        if fd.computed.is_some() {
                            continue;
                        }
                        let Some((sort, sym)) = fd.ty.as_ref().and_then(sort_of) else { continue };
                        let t = match given.get(f.as_str()) {
                            Some(c) => self.term(c.ast.as_ref().map_err(|_| "parse")?, None, sym.as_deref())?,
                            None => self.default_term(f)?,
                        };
                        let t = if sort == Sort::Real && t.sort == Sort::Int { Term { sort, smt: format!("(to_real {})", t.smt), symbols: None } } else { t };
                        if t.sort != sort {
                            return Err(format!("`{f}` gets another sort"));
                        }
                        rec.fields.insert(f.clone(), t);
                    }
                    match let_ {
                        Some(n) => {
                            self.recs.insert(n.clone(), rec);
                        }
                        None => self.anon.push(rec),
                    }
                }
                StepKind::Port { let_: None, .. } => {}
                _ => return Err("a branch, loop, query, call or port read".into()),
            }
        }
        Ok(())
    }
}

/// The SMT-LIB query for (action, invariant), or why it is outside the fragment.
pub fn encode(body: &Body, action: &Action, inv_expr: &Expr, kind: &str) -> Result<Option<String>, String> {
    let mut e = Enc { body, kind, decls: Vec::new(), asserts: Vec::new(), fresh: 0, recs: BTreeMap::new(), anon: Vec::new(), vars: BTreeMap::new() };
    let mut refs = 0;
    for p in &action.params {
        match p.ty.as_ref() {
            Some(Ty::Ref(k)) if k == kind => {
                refs += 1;
                let r = e.fresh_record(&p.name)?;
                // the invariant held before
                let pre = e.term(inv_expr, Some(&r), None)?;
                e.asserts.push(pre.smt);
                e.recs.insert(p.name.clone(), r);
            }
            Some(t) => {
                if let Some((s, sym)) = sort_of(t) {
                    let v = e.declare(&p.name, s, sym);
                    e.vars.insert(p.name.clone(), v);
                }
            }
            None => return Err("an untyped param".into()),
        }
    }
    if refs > 1 {
        return Err("two refs of the kind may alias".into());
    }
    if let Some(req) = &action.requires {
        let ast = req.ast.as_ref().map_err(|_| "parse")?;
        let b = e.bool_of(ast)?;
        e.asserts.push(b);
    }
    e.steps(&action.steps)?;
    let mut broken = Vec::new();
    let touched: Vec<Rec> = e.recs.values().filter(|r| r.touched && r.alive).cloned().chain(e.anon.iter().cloned()).collect();
    for r in &touched {
        let post = e.term(inv_expr, Some(r), None)?;
        broken.push(format!("(not {})", post.smt));
    }
    if broken.is_empty() {
        return Ok(None); // writes no record of the kind
    }
    let mut out = String::from("(set-logic ALL)\n");
    for d in &e.decls {
        let _ = writeln!(out, "{d}");
    }
    for a in &e.asserts {
        let _ = writeln!(out, "(assert {a})");
    }
    let _ = writeln!(out, "(assert (or false {}))", broken.join(" "));
    out.push_str("(check-sat)\n(get-model)\n");
    Ok(Some(out))
}

/// A solver's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Unsat,
    Sat(String),
    Unknown(String),
}

/// Read z3's stdout.
pub fn parse_answer(out: &str) -> Answer {
    let mut lines = out.lines();
    match lines.next().map(str::trim) {
        Some("unsat") => Answer::Unsat,
        Some("sat") => Answer::Sat(lines.collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ")),
        other => Answer::Unknown(other.unwrap_or("").to_string()),
    }
}

#[cfg(feature = "z3")]
fn solve(query: &str) -> Result<Answer, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new("z3").args(["-in", "-T:20"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("z3: {e}"))?;
    child.stdin.take().ok_or("z3 stdin")?.write_all(query.as_bytes()).map_err(|e| format!("z3: {e}"))?;
    let out = child.wait_with_output().map_err(|e| format!("z3: {e}"))?;
    Ok(parse_answer(&String::from_utf8_lossy(&out.stdout)))
}

#[cfg(not(feature = "z3"))]
fn solve(_query: &str) -> Result<Answer, String> {
    Err("built without feature `z3`".into())
}

/// Every (action, linear expression invariant) pair through the solver.
pub fn prove_all(body: &Body, g: &mut GateResult) {
    let count = |g: &mut GateResult, k: &str| *g.stats.entry(k.into()).or_default() += 1;
    for (an, action) in &body.actions {
        for inv in &body.invariants {
            let InvariantRule::Expr(c) = &inv.rule else { continue };
            let Ok(ast) = c.ast.as_ref() else { continue };
            match encode(body, action, ast, &inv.kind) {
                Err(_) => count(g, "z3NotLinear"),
                Ok(None) => count(g, "z3Untouched"),
                Ok(Some(q)) => match solve(&q) {
                    Err(why) => {
                        g.notes.push(Reason::with("z3Unavailable", "", why));
                        return;
                    }
                    Ok(Answer::Unsat) => count(g, "z3Proven"),
                    Ok(Answer::Sat(model)) => {
                        count(g, "z3Counterexamples");
                        g.reasons.push(Reason::with("z3Counterexample", format!("/actions/{an}"), format!("{} can break: {model}", inv.name)));
                    }
                    Ok(Answer::Unknown(s)) => {
                        count(g, "z3Unknown");
                        g.notes.push(Reason::with("z3Unknown", format!("/actions/{an}"), format!("{}: {s}", inv.name)));
                    }
                },
            }
        }
    }
}
