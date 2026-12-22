//! Evaluating checked CEL (spec A5): Decimal arithmetic, the engine 1
//! stdlib, `Ref` dereference against the transaction's state, fuel.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cmp::Ordering;

use crate::cel::{BinOp, Expr, Lit};
use crate::dec::{Dec, DecError};
use crate::ir::Body;
use crate::value::{blake3, Ty, civil_from_days, days_from_civil, days_in_month, format_date, format_datetime, Value, DAY_MS, File, MAX_DAY, MIN_DAY};

pub type Record = BTreeMap<String, Value>;

/// The store: kind -> id -> record (fields without `id`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub kinds: BTreeMap<String, BTreeMap<String, Record>>,
}

impl State {
    pub fn get(&self, kind: &str, id: &str) -> Option<&Record> {
        self.kinds.get(kind)?.get(id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalError {
    pub code: &'static str,
    pub message: Option<String>,
}

pub fn err(code: &'static str) -> EvalError {
    EvalError { code, message: None }
}

impl From<DecError> for EvalError {
    fn from(e: DecError) -> EvalError {
        err(match e {
            DecError::Overflow => "overflow",
            DecError::DivisionByZero => "divisionByZero",
            DecError::Parse => "parse",
        })
    }
}

pub type R = Result<Value, EvalError>;

pub const TEXT_BYTES_MAX: usize = 1 << 20;
pub const BLOB_BYTES_MAX: usize = 16 << 20;

/// What an expression may read and what it spends.
pub struct Ctx<'a> {
    pub body: &'a Body,
    pub state: &'a State,
    pub fuel: &'a mut u64,
    /// Blobs `encode` made (hash -> bytes), with the running total.
    pub blobs: &'a mut BTreeMap<[u8; 32], Vec<u8>>,
}

pub struct Env<'v> {
    pub vars: &'v [(String, Value)],
    /// Bare field names read this record (`where`, invariants, computed fields).
    pub this: Option<This<'v>>,
}

/// A stored record in scope: its kind and id let a computed field be
/// evaluated against it (#VAPP-324).
#[derive(Debug, Clone, Copy)]
pub struct This<'v> {
    pub kind: &'v str,
    pub id: &'v str,
    pub rec: &'v Record,
}

impl Ctx<'_> {
    fn spend(&mut self) -> Result<(), EvalError> {
        if *self.fuel == 0 {
            return Err(err("fuel"));
        }
        *self.fuel -= 1;
        Ok(())
    }

    pub fn eval(&mut self, e: &Expr, env: &Env) -> R {
        let mut extra: Vec<(String, Value)> = Vec::new();
        self.ev(e, env, &mut extra)
    }

    fn var(name: &str, env: &Env, extra: &[(String, Value)]) -> Option<Value> {
        if let Some((_, v)) = extra.iter().rev().find(|(n, _)| n == name) {
            return Some(v.clone());
        }
        env.vars.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.clone())
    }

    /// A field of a stored record: `id`, a stored field, or a computed one
    /// evaluated now against the record's current fields (spec A4, #VAPP-324).
    /// None = the kind has no such field.
    pub fn this_field(&mut self, t: This, f: &str) -> Option<R> {
        if f == "id" {
            return Some(Ok(Value::Text(t.id.to_string())));
        }
        if let Some(v) = t.rec.get(f) {
            return Some(Ok(v.clone()));
        }
        let body = self.body;
        let field = body.records.get(t.kind)?.fields.get(f)?;
        let c = field.computed.as_ref()?;
        Some(self.computed(t, c, field.ty.as_ref()))
    }

    fn computed(&mut self, t: This, c: &crate::ir::Cel, ty: Option<&Ty>) -> R {
        let ast = c.ast.as_ref().map_err(|_| err("syntax"))?;
        let v = self.eval(ast, &Env { vars: &[], this: Some(t) })?;
        // the field's type, as a write would hold it: Int widens to a Dec
        // field, a list keeps its bound, null only in an optional field
        match (ty, v) {
            (Some(Ty::Opt(_)), Value::Null) => Ok(Value::Null),
            (_, Value::Null) => Err(err("null")),
            (Some(ty), Value::Int(i)) if matches!(ty.strip_opt(), Ty::Dec) => Ok(Value::Dec(Dec::from_int(i))),
            (Some(ty), Value::List(l)) => match ty.strip_opt() {
                Ty::List(_, Some(max)) if l.len() as u64 > *max => Err(err("listBound")),
                _ => Ok(Value::List(l)),
            },
            (_, v) => Ok(v),
        }
    }

    /// A record's field, dereferencing a `Ref`.
    pub fn field(&mut self, v: &Value, f: &str) -> R {
        match v {
            Value::Null => Err(err("null")),
            Value::Ref(kind, id) => {
                if f == "id" {
                    return Ok(Value::Text(id.clone()));
                }
                let state = self.state;
                let rec = state.get(kind, id).ok_or(err("dangling"))?;
                self.this_field(This { kind, id, rec }, f).unwrap_or(Ok(Value::Null))
            }
            Value::Record(r) => Ok(r.get(f).cloned().unwrap_or(Value::Null)),
            Value::File(file) => Ok(match f {
                "name" => Value::Text(file.name.clone()),
                "mime" => Value::Text(file.mime.clone()),
                "size" => Value::Int(file.size as i64),
                "hash" => Value::Text(format!("blake3:{}", crate::value::hex(&file.hash))),
                _ => Value::Null,
            }),
            _ => Err(err("typeMismatch")),
        }
    }

    fn ev(&mut self, e: &Expr, env: &Env, extra: &mut Vec<(String, Value)>) -> R {
        self.spend()?;
        match e {
            Expr::Lit(l) => Ok(match l {
                Lit::Null => Value::Null,
                Lit::Bool(b) => Value::Bool(*b),
                Lit::Int(i) => Value::Int(*i),
                Lit::Dec(d) => Value::Dec(*d),
                Lit::Text(s) => Value::Text(s.clone()),
            }),
            Expr::Ident(n) => {
                if let Some(v) = Self::var(n, env, extra) {
                    return Ok(v);
                }
                if let Some(t) = env.this {
                    if n == "self" {
                        return Ok(Value::Record(t.rec.clone()));
                    }
                    if let Some(r) = self.this_field(t, n) {
                        return r;
                    }
                }
                // an unbound name is an enum symbol (the checker resolved it)
                Ok(Value::Enum(n.clone()))
            }
            Expr::Field(t, f) => {
                // `self.f` reads the record in scope, computed fields included
                if let (Expr::Ident(n), Some(this)) = (&**t, env.this) {
                    if n == "self" && Self::var(n, env, extra).is_none() {
                        self.spend()?;
                        return self.this_field(this, f).unwrap_or(Ok(Value::Null));
                    }
                }
                let v = self.ev(t, env, extra)?;
                self.field(&v, f)
            }
            Expr::Index(t, i) => {
                let v = self.ev(t, env, extra)?;
                let i = self.ev(i, env, extra)?;
                match (v, i) {
                    (Value::List(l), Value::Int(i)) => usize::try_from(i).ok().and_then(|i| l.get(i).cloned()).ok_or(err("index")),
                    (Value::Null, _) | (_, Value::Null) => Err(err("null")),
                    _ => Err(err("typeMismatch")),
                }
            }
            Expr::Not(a) => match self.ev(a, env, extra)? {
                Value::Bool(b) => Ok(Value::Bool(!b)),
                Value::Null => Err(err("null")),
                _ => Err(err("typeMismatch")),
            },
            Expr::Neg(a) => match self.ev(a, env, extra)? {
                Value::Int(i) => i.checked_neg().map(Value::Int).ok_or(err("overflow")),
                Value::Dec(d) => Ok(Value::Dec(d.neg())),
                Value::Null => Err(err("null")),
                _ => Err(err("typeMismatch")),
            },
            Expr::Cond(c, a, b) => match self.ev(c, env, extra)? {
                Value::Bool(true) => self.ev(a, env, extra),
                Value::Bool(false) => self.ev(b, env, extra),
                Value::Null => Err(err("null")),
                _ => Err(err("typeMismatch")),
            },
            Expr::List(items) => {
                let mut out = Vec::with_capacity(items.len());
                for i in items {
                    out.push(self.ev(i, env, extra)?);
                }
                Ok(Value::List(out))
            }
            Expr::Map(items) => {
                let mut out = BTreeMap::new();
                for (k, v) in items {
                    out.insert(k.clone(), self.ev(v, env, extra)?);
                }
                Ok(Value::Record(out))
            }
            Expr::Bin(op, l, r) => self.binary(*op, l, r, env, extra),
            Expr::Call(t, name, args) => self.call(t.as_deref(), name, args, env, extra),
        }
    }

    fn bool_of(&mut self, e: &Expr, env: &Env, extra: &mut Vec<(String, Value)>) -> Result<bool, EvalError> {
        match self.ev(e, env, extra)? {
            Value::Bool(b) => Ok(b),
            Value::Null => Err(err("null")),
            _ => Err(err("typeMismatch")),
        }
    }

    fn binary(&mut self, op: BinOp, l: &Expr, r: &Expr, env: &Env, extra: &mut Vec<(String, Value)>) -> R {
        match op {
            BinOp::And => {
                return Ok(Value::Bool(self.bool_of(l, env, extra)? && self.bool_of(r, env, extra)?));
            }
            BinOp::Or => {
                return Ok(Value::Bool(self.bool_of(l, env, extra)? || self.bool_of(r, env, extra)?));
            }
            BinOp::Coalesce => {
                let a = self.ev(l, env, extra)?;
                return if a.is_null() { self.ev(r, env, extra) } else { Ok(a) };
            }
            _ => {}
        }
        let a = self.ev(l, env, extra)?;
        let b = self.ev(r, env, extra)?;
        match op {
            BinOp::Eq => return Ok(Value::Bool(a.equals(&b))),
            BinOp::Ne => return Ok(Value::Bool(!a.equals(&b))),
            BinOp::In => {
                return match b {
                    Value::List(l) => Ok(Value::Bool(l.iter().any(|x| x.equals(&a)))),
                    Value::Null => Err(err("null")),
                    _ => Err(err("typeMismatch")),
                }
            }
            _ => {}
        }
        if a.is_null() || b.is_null() {
            return Err(err("null"));
        }
        match op {
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let o = a.compare(&b).ok_or(err("typeMismatch"))?;
                Ok(Value::Bool(match op {
                    BinOp::Lt => o == Ordering::Less,
                    BinOp::Le => o != Ordering::Greater,
                    BinOp::Gt => o == Ordering::Greater,
                    _ => o != Ordering::Less,
                }))
            }
            _ => arith(op, a, b),
        }
    }

    fn call(&mut self, target: Option<&Expr>, name: &str, args: &[Expr], env: &Env, extra: &mut Vec<(String, Value)>) -> R {
        const MACROS: &[&str] = &["map", "filter", "all", "exists", "exists_one", "fold", "groupBy", "sortBy"];
        if let (Some(t), true) = (target, MACROS.contains(&name)) {
            return self.macro_call(t, name, args, env, extra);
        }
        let mut vals = Vec::new();
        if let Some(t) = target {
            vals.push(self.ev(t, env, extra)?);
        }
        for a in args {
            vals.push(self.ev(a, env, extra)?);
        }
        if let Some(f) = self.body.fns.get(name) {
            let vars: Vec<(String, Value)> = f.params.iter().map(|p| p.name.clone()).zip(vals).collect();
            let ast = f.expr.ast.as_ref().map_err(|_| err("syntax"))?;
            return self.eval(ast, &Env { vars: &vars, this: None });
        }
        self.builtin(name, vals)
    }

    fn macro_call(&mut self, target: &Expr, name: &str, args: &[Expr], env: &Env, extra: &mut Vec<(String, Value)>) -> R {
        let list = match self.ev(target, env, extra)? {
            Value::List(l) => l,
            Value::Null => return Err(err("null")),
            _ => return Err(err("typeMismatch")),
        };
        let var = |e: &Expr| match e {
            Expr::Ident(n) => Ok(n.clone()),
            _ => Err(err("syntax")),
        };
        let x = var(args.first().ok_or(err("arity"))?)?;
        if name == "fold" {
            let acc_name = var(&args[1])?;
            let mut acc = self.ev(&args[2], env, extra)?;
            for item in list {
                extra.push((x.clone(), item));
                extra.push((acc_name.clone(), acc));
                let r = self.ev(&args[3], env, extra);
                extra.pop();
                extra.pop();
                acc = r?;
            }
            return Ok(acc);
        }
        let body = &args[1];
        let mut results = Vec::with_capacity(list.len());
        for item in &list {
            extra.push((x.clone(), item.clone()));
            let r = self.ev(body, env, extra);
            extra.pop();
            results.push(r?);
        }
        let truth = |v: &Value| match v {
            Value::Bool(b) => Ok(*b),
            Value::Null => Err(err("null")),
            _ => Err(err("typeMismatch")),
        };
        Ok(match name {
            "map" => Value::List(results),
            "filter" => {
                let mut out = Vec::new();
                for (item, r) in list.into_iter().zip(&results) {
                    if truth(r)? {
                        out.push(item);
                    }
                }
                Value::List(out)
            }
            "all" => Value::Bool(results.iter().map(truth).collect::<Result<Vec<_>, _>>()?.iter().all(|b| *b)),
            "exists" => Value::Bool(results.iter().map(truth).collect::<Result<Vec<_>, _>>()?.iter().any(|b| *b)),
            "exists_one" => Value::Bool(results.iter().map(truth).collect::<Result<Vec<_>, _>>()?.iter().filter(|b| **b).count() == 1),
            "groupBy" => {
                let mut groups: Vec<(Value, Vec<Value>)> = Vec::new();
                for (item, key) in list.into_iter().zip(results) {
                    match groups.iter_mut().find(|(k, _)| k.equals(&key)) {
                        Some((_, items)) => items.push(item),
                        None => groups.push((key, alloc::vec![item])),
                    }
                }
                Value::List(
                    groups
                        .into_iter()
                        .map(|(k, items)| {
                            let mut r = BTreeMap::new();
                            r.insert("key".to_string(), k);
                            r.insert("items".to_string(), Value::List(items));
                            Value::Record(r)
                        })
                        .collect(),
                )
            }
            _ => {
                // sortBy: stable ascending by key
                let mut pairs: Vec<(Value, Value)> = results.into_iter().zip(list).collect();
                let mut bad = false;
                pairs.sort_by(|a, b| match a.0.compare(&b.0) {
                    Some(o) => o,
                    None => {
                        if let (Value::Enum(x), Value::Enum(y)) = (&a.0, &b.0) {
                            x.as_bytes().cmp(y.as_bytes())
                        } else {
                            bad = true;
                            Ordering::Equal
                        }
                    }
                });
                if bad {
                    return Err(err("typeMismatch"));
                }
                Value::List(pairs.into_iter().map(|(_, v)| v).collect())
            }
        })
    }

    fn builtin(&mut self, name: &str, v: Vec<Value>) -> R {
        match name {
            "orElse" => return Ok(if v[0].is_null() { v[1].clone() } else { v[0].clone() }),
            "coalesce" => {
                let Value::List(l) = &v[0] else { return Err(err("typeMismatch")) };
                return Ok(l.iter().find(|x| !x.is_null()).cloned().unwrap_or(Value::Null));
            }
            _ => {}
        }
        if v.iter().any(Value::is_null) && !matches!(name, "text" | "string") {
            return Err(err("null"));
        }
        let text = |x: &Value| match x {
            Value::Text(s) => Ok(s.clone()),
            _ => Err(err("typeMismatch")),
        };
        let int = |x: &Value| match x {
            Value::Int(i) => Ok(*i),
            _ => Err(err("typeMismatch")),
        };
        let date = |x: &Value| match x {
            Value::Date(d) => Ok(*d),
            _ => Err(err("typeMismatch")),
        };
        let dec = |x: &Value| match x {
            Value::Int(i) => Ok(Dec::from_int(*i)),
            Value::Dec(d) => Ok(*d),
            _ => Err(err("typeMismatch")),
        };
        Ok(match name {
            "size" => Value::Int(match &v[0] {
                Value::Text(s) => s.chars().count() as i64,
                Value::List(l) => l.len() as i64,
                _ => return Err(err("typeMismatch")),
            }),
            "dec" | "money" => Value::Dec(match &v[0] {
                Value::Text(s) => Dec::parse(s).map_err(|_| err("parse"))?,
                x => dec(x)?,
            }),
            "int" => Value::Int(match &v[0] {
                Value::Int(i) => *i,
                Value::Dec(d) => {
                    if !d.is_integral() {
                        return Err(err("fraction"));
                    }
                    d.to_int().ok_or(err("overflow"))?
                }
                Value::Text(s) => s.parse::<i64>().map_err(|_| err("parse"))?,
                _ => return Err(err("typeMismatch")),
            }),
            "text" | "string" => Value::Text(text_of(&v[0])),
            "round" => {
                let n = int(&v[1])?;
                let n = u8::try_from(n).ok().filter(|n| *n <= 18).ok_or(err("overflow"))?;
                Value::Dec(dec(&v[0])?.round(n)?)
            }
            "floor" => Value::Dec(dec(&v[0])?.floor()?),
            "ceil" => Value::Dec(dec(&v[0])?.ceil()?),
            "abs" => match &v[0] {
                Value::Int(i) => Value::Int(i.checked_abs().ok_or(err("overflow"))?),
                x => Value::Dec(dec(x)?.abs()),
            },
            "min" | "max" => {
                let mut best = v[0].clone();
                for x in &v[1..] {
                    let o = x.compare(&best).ok_or(err("typeMismatch"))?;
                    if (name == "min" && o == Ordering::Less) || (name == "max" && o == Ordering::Greater) {
                        best = x.clone();
                    }
                }
                if v.iter().any(|x| matches!(x, Value::Dec(_))) {
                    Value::Dec(dec(&best)?)
                } else {
                    best
                }
            }
            "sum" => {
                let Value::List(l) = &v[0] else { return Err(err("typeMismatch")) };
                let mut acc = Value::Int(0);
                for x in l {
                    if x.is_null() {
                        return Err(err("null"));
                    }
                    acc = arith(BinOp::Add, acc, x.clone())?;
                }
                acc
            }
            "distinct" => {
                let Value::List(l) = &v[0] else { return Err(err("typeMismatch")) };
                let mut out: Vec<Value> = Vec::new();
                for x in l {
                    if !out.iter().any(|y| y.equals(x)) {
                        out.push(x.clone());
                    }
                }
                Value::List(out)
            }
            // VAPP-359: the days in a row up to `today`, at most `grace` missed
            // between two (eui-core `dates::streak_of`, the same rule).
            "streak" => {
                let Value::List(l) = &v[0] else { return Err(err("typeMismatch")) };
                let today = date(&v[1])?;
                let grace = v.get(2).map_or(Ok(0), int)?;
                if !(0..=365).contains(&grace) {
                    return Err(err("overflow"));
                }
                let mut past: Vec<i32> = l.iter().filter(|x| !x.is_null()).map(date).collect::<Result<_, _>>()?;
                past.retain(|d| *d <= today);
                past.sort_unstable_by(|a, b| b.cmp(a));
                past.dedup();
                let (mut count, mut next) = (0, today);
                for day in past {
                    if i64::from(next) - i64::from(day) > grace + 1 {
                        break;
                    }
                    count += 1;
                    next = day;
                }
                Value::Int(count)
            }
            "join" => {
                let Value::List(l) = &v[0] else { return Err(err("typeMismatch")) };
                let sep = if v.len() > 1 { text(&v[1])? } else { String::new() };
                let parts: Vec<String> = l.iter().map(text).collect::<Result<_, _>>()?;
                bounded(parts.join(&sep))?
            }
            "split" => Value::List(text(&v[0])?.split(text(&v[1])?.as_str()).map(|s| Value::Text(s.to_string())).collect()),
            "replace" => {
                let (s, from, to) = (text(&v[0])?, text(&v[1])?, text(&v[2])?);
                if from.is_empty() {
                    return Err(err("replace"));
                }
                bounded(s.replace(&from, &to))?
            }
            "fill" => {
                let Value::Record(params) = &v[1] else { return Err(err("typeMismatch")) };
                bounded(fill(&text(&v[0])?, params)?)?
            }
            "startsWith" => Value::Bool(text(&v[0])?.starts_with(text(&v[1])?.as_str())),
            "endsWith" => Value::Bool(text(&v[0])?.ends_with(text(&v[1])?.as_str())),
            "contains" => Value::Bool(text(&v[0])?.contains(text(&v[1])?.as_str())),
            "trim" => Value::Text(text(&v[0])?.trim().to_string()),
            "lower" => Value::Text(text(&v[0])?.to_ascii_lowercase()),
            "upper" => Value::Text(text(&v[0])?.to_ascii_uppercase()),
            "formatDate" => {
                let ms = match &v[0] {
                    Value::Date(d) => *d as i64 * DAY_MS,
                    Value::DateTime(t) => *t,
                    _ => return Err(err("typeMismatch")),
                };
                Value::Text(format_pattern(ms, &text(&v[1])?))
            }
            "encode" => {
                let (s, cs) = (text(&v[0])?, text(&v[1])?);
                let bytes = encode(&s, &cs)?;
                let total: usize = self.blobs.values().map(Vec::len).sum::<usize>() + bytes.len();
                if total > BLOB_BYTES_MAX {
                    return Err(err("blobBound"));
                }
                let hash = blake3(&[&bytes]);
                let file = File { hash, name: String::new(), mime: format!("text/plain;charset={cs}"), size: bytes.len() as u64 };
                self.blobs.insert(hash, bytes);
                Value::File(file)
            }
            "year" | "month" | "day" => {
                let (y, m, d) = civil_from_days(date(&v[0])? as i64);
                Value::Int(match name {
                    "year" => y,
                    "month" => m as i64,
                    _ => d as i64,
                })
            }
            "weekday" => Value::Int((date(&v[0])? as i64 + 3).rem_euclid(7) + 1),
            "isoWeek" => Value::Int(iso_week(date(&v[0])? as i64)),
            "date" => {
                let Value::DateTime(t) = v[0] else { return Err(err("typeMismatch")) };
                let off = int(&v[1])?.checked_mul(60_000).ok_or(err("overflow"))?;
                day_value(t.checked_add(off).ok_or(err("overflow"))?.div_euclid(DAY_MS))?
            }
            "dateAdd" => {
                let (d, n, unit) = (date(&v[0])? as i64, int(&v[1])?, text(&v[2])?);
                let n = i64::from(i32::try_from(n).map_err(|_| err("overflow"))?);
                day_value(match unit.as_str() {
                    "day" => d + n,
                    "week" => d + 7 * n,
                    "month" => add_months(d, n)?,
                    "quarter" => add_months(d, 3 * n)?,
                    "year" => add_months(d, 12 * n)?,
                    _ => return Err(err("unit")),
                })?
            }
            "dateDiff" => {
                let (a, b, unit) = (date(&v[0])? as i64, date(&v[1])? as i64, text(&v[2])?);
                Value::Int(match unit.as_str() {
                    "day" => b - a,
                    "week" => (b - a) / 7,
                    "month" => months_between(a, b),
                    "quarter" => months_between(a, b) / 3,
                    "year" => months_between(a, b) / 12,
                    _ => return Err(err("unit")),
                })
            }
            _ => return Err(err("unknownName")),
        })
    }
}

fn bounded(s: String) -> R {
    if s.len() > TEXT_BYTES_MAX {
        return Err(err("textBound"));
    }
    Ok(Value::Text(s))
}

fn day_value(d: i64) -> R {
    if !(MIN_DAY..=MAX_DAY).contains(&d) {
        return Err(err("overflow"));
    }
    Ok(Value::Date(d as i32))
}

fn add_months(d: i64, n: i64) -> Result<i64, EvalError> {
    let (y, m, day) = civil_from_days(d);
    let total = y * 12 + (m as i64 - 1) + n;
    let (ny, nm) = (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32);
    if !(1..=9999).contains(&ny) {
        return Err(err("overflow"));
    }
    Ok(days_from_civil(ny, nm, day.min(days_in_month(ny, nm))))
}

fn months_between(a: i64, b: i64) -> i64 {
    let (ya, ma, da) = civil_from_days(a);
    let (yb, mb, db) = civil_from_days(b);
    let mut m = (yb - ya) * 12 + (mb as i64 - ma as i64);
    if m > 0 && db < da {
        m -= 1;
    } else if m < 0 && db > da {
        m += 1;
    }
    m
}

fn iso_week(d: i64) -> i64 {
    let wd = (d + 3).rem_euclid(7) + 1; // 1 = Monday
    let thursday = d - wd + 4;
    let (y, _, _) = civil_from_days(thursday);
    let jan1 = days_from_civil(y, 1, 1);
    (thursday - jan1) / 7 + 1
}

/// The text form used by `text()` and `fill`.
pub fn text_of(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => if *b { "true" } else { "false" }.into(),
        Value::Int(i) => format!("{i}"),
        Value::Dec(d) => d.to_text(),
        Value::Text(s) | Value::Enum(s) | Value::Ref(_, s) => s.clone(),
        Value::Date(d) => format_date(*d),
        Value::DateTime(t) => format_datetime(*t),
        Value::List(_) | Value::Record(_) | Value::File(_) => "".into(),
    }
}

fn fill(template: &str, params: &BTreeMap<String, Value>) -> Result<String, EvalError> {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                out.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                out.push('}');
            }
            '{' => {
                let mut name = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(x) => name.push(x),
                        None => return Err(err("fill")),
                    }
                }
                out.push_str(&text_of(params.get(&name).ok_or(err("fill"))?));
            }
            c => out.push(c),
        }
    }
    Ok(out)
}

fn format_pattern(ms: i64, pattern: &str) -> String {
    let day = ms.div_euclid(DAY_MS);
    let rest = ms.rem_euclid(DAY_MS);
    let (y, m, d) = civil_from_days(day);
    let mut out = String::new();
    let mut i = 0;
    let p = pattern.as_bytes();
    const TOKENS: &[&str] = &["yyyy", "SSS", "yy", "MM", "dd", "HH", "mm", "ss"];
    while i < p.len() {
        match TOKENS.iter().find(|t| pattern[i..].starts_with(**t)) {
            Some(t) => {
                out.push_str(&match *t {
                    "yyyy" => format!("{y:04}"),
                    "yy" => format!("{:02}", y.rem_euclid(100)),
                    "MM" => format!("{m:02}"),
                    "dd" => format!("{d:02}"),
                    "HH" => format!("{:02}", rest / 3_600_000),
                    "mm" => format!("{:02}", rest / 60_000 % 60),
                    "ss" => format!("{:02}", rest / 1000 % 60),
                    _ => format!("{:03}", rest % 1000),
                });
                i += t.len();
            }
            None => {
                let c = pattern[i..].chars().next().unwrap_or(' ');
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    out
}

/// windows-1252's 0x80..0x9F block (0 = unmapped).
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013,
    0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

fn encode(s: &str, charset: &str) -> Result<Vec<u8>, EvalError> {
    match charset {
        "utf-8" => Ok(s.as_bytes().to_vec()),
        "iso-8859-1" => s.chars().map(|c| u8::try_from(c as u32).map_err(|_| err("encode"))).collect(),
        "windows-1252" => s
            .chars()
            .map(|c| {
                let u = c as u32;
                if u < 0x80 || (0xA0..=0xFF).contains(&u) {
                    Ok(u as u8)
                } else {
                    CP1252_HIGH.iter().position(|x| *x as u32 == u && *x != 0).map(|i| 0x80 + i as u8).ok_or(err("encode"))
                }
            })
            .collect(),
        _ => Err(err("encode")),
    }
}

/// Int `+ - * %` (checked; `/` makes a Dec). The error is the code.
pub fn int_arith(op: BinOp, x: i64, y: i64) -> Result<i64, &'static str> {
    match op {
        BinOp::Add => x.checked_add(y).ok_or("overflow"),
        BinOp::Sub => x.checked_sub(y).ok_or("overflow"),
        BinOp::Mul => x.checked_mul(y).ok_or("overflow"),
        BinOp::Mod => {
            if y == 0 {
                return Err("divisionByZero");
            }
            x.checked_rem(y).ok_or("overflow")
        }
        _ => Err("typeMismatch"),
    }
}

/// `+ - * / %` over Int and Dec (spec A5.2).
pub fn arith(op: BinOp, a: Value, b: Value) -> R {
    match (op, &a, &b) {
        (BinOp::Add, Value::Text(x), Value::Text(y)) => {
            let mut s = x.clone();
            s.push_str(y);
            bounded(s)
        }
        (BinOp::Add, Value::List(x), Value::List(y)) => {
            let mut l = x.clone();
            l.extend(y.iter().cloned());
            Ok(Value::List(l))
        }
        (_, Value::Int(x), Value::Int(y)) => {
            let (x, y) = (*x, *y);
            if op == BinOp::Div {
                return Ok(Value::Dec(Dec::from_int(x).div(Dec::from_int(y))?));
            }
            int_arith(op, x, y).map(Value::Int).map_err(err)
        }
        (_, Value::Int(_) | Value::Dec(_), Value::Int(_) | Value::Dec(_)) => {
            let to = |v: &Value| match v {
                Value::Int(i) => Dec::from_int(*i),
                Value::Dec(d) => *d,
                _ => Dec::ZERO,
            };
            let (x, y) = (to(&a), to(&b));
            Ok(Value::Dec(match op {
                BinOp::Add => x.add(y)?,
                BinOp::Sub => x.sub(y)?,
                BinOp::Mul => x.mul(y)?,
                BinOp::Div => x.div(y)?,
                _ => return Err(err("typeMismatch")),
            }))
        }
        _ => Err(err("typeMismatch")),
    }
}
