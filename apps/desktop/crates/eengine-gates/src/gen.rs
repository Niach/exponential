//! Inputs from the schema: a seeded PRNG, values of every IR type (random
//! and small-domain), records, stores, and the port host the runs answer
//! through (recorded fixtures first, else a value of the op's result type).

use std::collections::BTreeMap;

use serde_json::{json, Map, Value as Json};

use eengine_core::eval::{Record, State};
use eengine_core::ir::{Body, OpClass, PortKind};
use eengine_core::run::PortHost;
use eengine_core::typeck::shape_fields;
use eengine_core::value::{from_json, Shapes, Ty};

use crate::Recorded;

/// splitmix64: small, seedable, the same on every platform.
#[derive(Debug, Clone)]
pub struct Prng(u64);

impl Prng {
    pub fn new(seed: u64) -> Prng {
        Prng(seed)
    }
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next() % n
        }
    }
    pub fn chance(&mut self, num: u64, den: u64) -> bool {
        self.below(den) < num
    }
    pub fn pick<'a, T>(&mut self, xs: &'a [T]) -> Option<&'a T> {
        if xs.is_empty() {
            None
        } else {
            Some(&xs[self.below(xs.len() as u64) as usize])
        }
    }
}

pub struct Shp<'a>(pub &'a Body, pub &'a BTreeMap<String, PortKind>);
impl Shapes for Shp<'_> {
    fn fields(&self, name: &str) -> Option<Vec<(String, Ty)>> {
        shape_fields(self.0, self.1, name)
    }
}

const WORDS: [&str; 10] = ["Ada GmbH", "a", "RE-1", "ada@example.org", "Beratung", "x", "Grüße", "2026", "inbox", "Zahlung"];
const FILE_HASH: &str = "blake3:af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262";

/// The store's ids per kind, for `Ref` values.
pub type Ids = BTreeMap<String, Vec<String>>;

pub fn ids_of(state: &State) -> Ids {
    state.kinds.iter().map(|(k, rows)| (k.clone(), rows.keys().cloned().collect())).collect()
}

/// Random generation over realistic ranges (no i64 extremes: a real app's
/// numbers are small; overflow is its own finding when it happens there).
pub struct Gen<'a> {
    pub body: &'a Body,
    pub kinds: &'a BTreeMap<String, PortKind>,
    pub rng: &'a mut Prng,
}

impl Gen<'_> {
    /// A JSON-form value of `ty`; None when none exists (a `Ref` with no record).
    pub fn value(&mut self, ty: &Ty, ids: &Ids, depth: u32) -> Option<Json> {
        Some(match ty {
            Ty::Opt(inner) => {
                if self.rng.chance(1, 5) {
                    Json::Null
                } else {
                    return self.value(inner, ids, depth).or(Some(Json::Null));
                }
            }
            Ty::Int => json!(match self.rng.below(4) {
                0 => [0i64, 1, -1, 2][self.rng.below(4) as usize],
                1 => self.rng.below(100) as i64,
                2 => self.rng.below(2001) as i64 - 1000,
                _ => self.rng.below(100_000) as i64,
            }),
            Ty::Dec => {
                let m = self.rng.below(2_000_001) as i64 - 1_000_000;
                let scale = self.rng.below(3) as u32;
                json!(dec_text(m, scale))
            }
            Ty::Text => {
                let w = *self.rng.pick(&WORDS).unwrap_or(&"a");
                json!(if self.rng.chance(1, 2) { format!("{w} {}", self.rng.below(1000)) } else { w.to_string() })
            }
            Ty::Bool => json!(self.rng.chance(1, 2)),
            Ty::Date => json!(date_text(20_454 + self.rng.below(730) as i64)),
            Ty::DateTime => json!(datetime_text(1_767_225_600_000 + self.rng.below(63_072_000_000) as i64)),
            Ty::File => json!({"hash": FILE_HASH, "name": "a.pdf", "mime": "application/pdf", "size": 4}),
            Ty::Enum(vals) => json!(self.rng.pick(vals)?.clone()),
            Ty::Ref(k) => json!(self.rng.pick(ids.get(k).map(Vec::as_slice).unwrap_or(&[]))?.clone()),
            Ty::List(inner, bound) => {
                let max = bound.unwrap_or(3).min(3);
                let n = if depth > 2 { 0 } else { self.rng.below(max + 1) };
                let mut out = Vec::new();
                for _ in 0..n {
                    if let Some(v) = self.value(inner, ids, depth + 1) {
                        out.push(v);
                    }
                }
                Json::Array(out)
            }
            Ty::Named(n) => {
                let fields = shape_fields(self.body, self.kinds, n)?;
                let computed = |f: &str| self.body.records.get(n).and_then(|k| k.fields.get(f)).is_some_and(|f| f.computed.is_some());
                let fields: Vec<(String, Ty)> = fields.into_iter().filter(|(f, _)| !computed(f)).collect();
                let mut o = Map::new();
                for (f, t) in fields {
                    o.insert(f, self.value(&t, ids, depth + 1)?);
                }
                Json::Object(o)
            }
            Ty::Struct(fs) => {
                let mut o = Map::new();
                for (f, t) in fs {
                    o.insert(f.clone(), self.value(t, ids, depth + 1)?);
                }
                Json::Object(o)
            }
            Ty::Null => Json::Null,
            Ty::Never | Ty::Any => json!("x"),
        })
    }
}

/// The small domain of a type (gate 5's bounded exhaustive check).
pub fn small(ty: &Ty, body: &Body, kinds: &BTreeMap<String, PortKind>, ids: &Ids, depth: u32) -> Vec<Json> {
    match ty {
        Ty::Opt(inner) => {
            let mut v = vec![Json::Null];
            v.extend(small(inner, body, kinds, ids, depth));
            v
        }
        Ty::Int => vec![json!(0), json!(1), json!(-1)],
        Ty::Dec => vec![json!("0"), json!("1.5"), json!("-1")],
        Ty::Text => vec![json!(""), json!("a")],
        Ty::Bool => vec![json!(false), json!(true)],
        Ty::Date => vec![json!("2026-01-01"), json!("2026-12-31")],
        Ty::DateTime => vec![json!("2026-01-01T00:00:00.000Z")],
        Ty::File => vec![json!({"hash": FILE_HASH, "name": "a.pdf", "mime": "application/pdf", "size": 4})],
        Ty::Enum(vals) => vals.iter().map(|v| json!(v)).collect(),
        Ty::Ref(k) => ids.get(k).map(|v| v.iter().map(|i| json!(i)).collect()).unwrap_or_default(),
        Ty::List(inner, _) => {
            let mut v = vec![json!([])];
            if depth < 2 {
                if let Some(x) = small(inner, body, kinds, ids, depth + 1).into_iter().next() {
                    v.push(json!([x]));
                }
            }
            v
        }
        Ty::Named(n) => {
            let Some(fields) = shape_fields(body, kinds, n) else { return Vec::new() };
            let mut o = Map::new();
            for (f, t) in fields {
                if body.records.get(n).and_then(|k| k.fields.get(&f)).is_some_and(|x| x.computed.is_some()) {
                    continue;
                }
                match small(&t, body, kinds, ids, depth + 1).into_iter().next() {
                    Some(x) => {
                        o.insert(f, x);
                    }
                    None => return Vec::new(),
                }
            }
            vec![Json::Object(o)]
        }
        Ty::Struct(_) | Ty::Null | Ty::Never | Ty::Any => vec![Json::Null],
    }
}

pub fn dec_text(m: i64, scale: u32) -> String {
    if scale == 0 {
        return m.to_string();
    }
    let neg = m < 0;
    let a = m.unsigned_abs();
    let p = 10u64.pow(scale);
    format!("{}{}.{:0width$}", if neg { "-" } else { "" }, a / p, a % p, width = scale as usize)
}

pub fn date_text(days: i64) -> String {
    eengine_core::value::format_date(days as i32)
}

pub fn datetime_text(ms: i64) -> String {
    eengine_core::value::format_datetime(ms)
}

/// A stored record from a JSON row: every stored field (computed ones are
/// never stored) from the row, else its default, else null.
pub fn record_of(body: &Body, kinds: &BTreeMap<String, PortKind>, kind: &str, row: &Json) -> Result<Record, String> {
    let k = body.records.get(kind).ok_or_else(|| format!("unknown kind {kind}"))?;
    let shp = Shp(body, kinds);
    let mut rec = Record::new();
    for (name, f) in &k.fields {
        if f.computed.is_some() {
            continue;
        }
        let Some(ty) = &f.ty else { return Err(format!("{kind}.{name}: no type")) };
        let j = row.get(name).cloned().or_else(|| f.default.clone()).unwrap_or(Json::Null);
        let v = from_json(&j, ty, &shp).map_err(|e| format!("{kind}.{name}: {}", e.0))?;
        rec.insert(name.clone(), v);
    }
    if let Some(o) = row.as_object() {
        for key in o.keys() {
            if key != "id" && !k.fields.contains_key(key) {
                return Err(format!("{kind}.{key}: unknown field"));
            }
        }
    }
    Ok(rec)
}

pub fn test_id(s: &str) -> String {
    eengine_core::value::hex(&eengine_core::value::blake3(&[b"exp.test.id.v1", s.as_bytes()]))[..32].to_string()
}

/// Kinds in an order where every `Ref` field's target comes first (cycles
/// broken in name order).
pub fn kind_order(body: &Body) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut left: Vec<&String> = body.records.keys().collect();
    while !left.is_empty() {
        let pos = left
            .iter()
            .position(|k| {
                body.records[*k].fields.values().all(|f| match f.ty.as_ref().map(Ty::strip_opt) {
                    Some(Ty::Ref(t)) => t == *k || out.contains(t) || !body.records.contains_key(t),
                    _ => true,
                })
            })
            .unwrap_or(0);
        out.push(left.remove(pos).clone());
    }
    out
}

/// The port host of the generated runs.
pub struct GenHost<'a> {
    pub body: &'a Body,
    pub kinds: &'a BTreeMap<String, PortKind>,
    pub fixtures: &'a [Recorded],
    pub rng: Prng,
    pub ids: Ids,
    /// Set when no fixture answered and no value of the result type existed.
    pub unanswered: Option<String>,
}

impl PortHost for GenHost<'_> {
    fn call(&mut self, _package: &str, port: &str, op: &str, args: &Json) -> Result<Json, String> {
        let kind = self.body.ports.get(port).map(|p| p.kind.clone()).unwrap_or_default();
        let matches = |r: &&Recorded| (r.port == port || r.port == kind) && r.op == op;
        let exact = self.fixtures.iter().filter(matches).find(|r| r.args.as_ref() == Some(args));
        let any = self.fixtures.iter().filter(matches).find(|r| r.args.is_none());
        if let Some(r) = exact.or(any) {
            return r.result.clone();
        }
        let Some(sig) = self.kinds.get(&kind).and_then(|k| k.ops.get(op)) else {
            self.unanswered = Some(format!("{port}.{op}"));
            return Err("no port".into());
        };
        if sig.class == OpClass::Effect {
            return Ok(Json::Null);
        }
        let Some(ty) = sig.result.clone() else { return Ok(Json::Null) };
        let ids = self.ids.clone();
        let mut rng = self.rng.clone();
        let v = Gen { body: self.body, kinds: self.kinds, rng: &mut rng }.value(&ty, &ids, 0);
        self.rng = rng;
        match v {
            Some(v) => Ok(v),
            None => {
                self.unanswered = Some(format!("{port}.{op}"));
                Err("no value".into())
            }
        }
    }
}
