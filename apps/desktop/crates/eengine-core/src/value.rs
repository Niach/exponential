//! Values, types, the JSON form and the canonical value encoding (CVE)
//! (spec A5.1, A10; `express-values.json` `jsonForms`, `express-log.json`).

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cmp::Ordering;

use serde_json::Value as Json;

use crate::dec::Dec;

/// A type of the one type grammar (`express-grammar.json` `typeGrammar`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ty {
    Int,
    Dec,
    Text,
    Bool,
    Date,
    DateTime,
    File,
    Enum(Vec<String>),
    Ref(String),
    /// A list with its static bound (None = unbounded).
    List(Box<Ty>, Option<u64>),
    Opt(Box<Ty>),
    /// A record kind or port-kind shape by name (an embedded value).
    Named(String),
    /// A map literal / group: fields known statically.
    Struct(Vec<(String, Ty)>),
    /// `null`.
    Null,
    /// The element type of an empty list literal; fits every type.
    Never,
    /// Port params only (`ui.setSurface` value, `ui.navigate` params): any
    /// value, carried in its JSON form, typed per call.
    Any,
}

impl Ty {
    /// Parse a type string; `Money` is `Dec`.
    pub fn parse(s: &str) -> Option<Ty> {
        let s = s.trim();
        if let Some(inner) = s.strip_suffix('?') {
            let t = Ty::parse(inner)?;
            if matches!(t, Ty::Opt(_)) {
                return None;
            }
            return Some(Ty::Opt(Box::new(t)));
        }
        Some(match s {
            "Int" => Ty::Int,
            "Dec" | "Money" => Ty::Dec,
            "Text" => Ty::Text,
            "Bool" => Ty::Bool,
            "Date" => Ty::Date,
            "DateTime" => Ty::DateTime,
            "File" => Ty::File,
            "Any" => Ty::Any,
            _ => {
                if let Some(rest) = s.strip_prefix("enum(").and_then(|r| r.strip_suffix(')')) {
                    let vals: Vec<String> = rest.split(',').map(|v| v.trim().to_string()).collect();
                    if vals.is_empty() || vals.iter().any(|v| !is_ident(v)) {
                        return None;
                    }
                    Ty::Enum(vals)
                } else if let Some(rest) = s.strip_prefix("Ref<").and_then(|r| r.strip_suffix('>')) {
                    if !is_kind_name(rest) {
                        return None;
                    }
                    Ty::Ref(rest.to_string())
                } else if let Some(rest) = s.strip_prefix("List<").and_then(|r| r.strip_suffix('>')) {
                    Ty::List(Box::new(Ty::parse(rest)?), None)
                } else if is_kind_name(s) {
                    Ty::Named(s.to_string())
                } else {
                    return None;
                }
            }
        })
    }

    pub fn strip_opt(&self) -> &Ty {
        match self {
            Ty::Opt(t) => t,
            t => t,
        }
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self.strip_opt(), Ty::Int | Ty::Dec)
    }

    pub fn name(&self) -> String {
        match self {
            Ty::Int => "Int".into(),
            Ty::Dec => "Dec".into(),
            Ty::Text => "Text".into(),
            Ty::Bool => "Bool".into(),
            Ty::Date => "Date".into(),
            Ty::DateTime => "DateTime".into(),
            Ty::File => "File".into(),
            Ty::Enum(v) => format!("enum({})", v.join(",")),
            Ty::Ref(k) => format!("Ref<{k}>"),
            Ty::List(t, _) => format!("List<{}>", t.name()),
            Ty::Opt(t) => format!("{}?", t.name()),
            Ty::Named(n) => n.clone(),
            Ty::Struct(_) => "struct".into(),
            Ty::Null => "null".into(),
            Ty::Never => "never".into(),
            Ty::Any => "Any".into(),
        }
    }
}

pub fn is_ident(s: &str) -> bool {
    let mut b = s.bytes();
    matches!(b.next(), Some(c) if c.is_ascii_alphabetic() || c == b'_') && b.all(|c| c.is_ascii_alphanumeric() || c == b'_') && s.len() <= 64
}

pub fn is_kind_name(s: &str) -> bool {
    let mut b = s.bytes();
    matches!(b.next(), Some(c) if c.is_ascii_uppercase()) && b.all(|c| c.is_ascii_alphanumeric() || c == b'_') && s.len() <= 64
}

/// A file handle: the content hash (32 bytes), name, mime, size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub hash: [u8; 32],
    pub name: String,
    pub mime: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Dec(Dec),
    Text(String),
    /// Days since 1970-01-01.
    Date(i32),
    /// Milliseconds since the epoch, UTC.
    DateTime(i64),
    Enum(String),
    /// A record reference: (kind, id). The JSON form and the CVE carry the id only.
    Ref(String, String),
    List(Vec<Value>),
    Record(BTreeMap<String, Value>),
    File(File),
}

impl Value {
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// Numeric equality across Int and Dec; structural otherwise.
    pub fn equals(&self, o: &Value) -> bool {
        match (self, o) {
            (Value::Int(a), Value::Dec(b)) => Dec::from_int(*a).cmp_num(b) == Ordering::Equal,
            (Value::Dec(a), Value::Int(b)) => a.cmp_num(&Dec::from_int(*b)) == Ordering::Equal,
            (Value::Dec(a), Value::Dec(b)) => a.cmp_num(b) == Ordering::Equal,
            (Value::List(a), Value::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.equals(y)),
            (Value::Record(a), Value::Record(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|((k1, v1), (k2, v2))| k1 == k2 && v1.equals(v2))
            }
            (Value::Enum(a), Value::Text(b)) | (Value::Text(a), Value::Enum(b)) => a == b,
            (a, b) => a == b,
        }
    }

    /// Order for `<`, sortBy; `None` when not comparable.
    pub fn compare(&self, o: &Value) -> Option<Ordering> {
        Some(match (self, o) {
            (Value::Int(a), Value::Int(b)) => a.cmp(b),
            (Value::Int(a), Value::Dec(b)) => Dec::from_int(*a).cmp_num(b),
            (Value::Dec(a), Value::Int(b)) => a.cmp_num(&Dec::from_int(*b)),
            (Value::Dec(a), Value::Dec(b)) => a.cmp_num(b),
            (Value::Text(a), Value::Text(b)) => a.as_bytes().cmp(b.as_bytes()),
            (Value::Date(a), Value::Date(b)) => a.cmp(b),
            (Value::DateTime(a), Value::DateTime(b)) => a.cmp(b),
            (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
            _ => return None,
        })
    }
}

// ---- dates (proleptic Gregorian, Howard Hinnant's algorithms) ----

pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

/// The bounds of a Date: 0001-01-01 ..= 9999-12-31.
pub const MIN_DAY: i64 = -719_162;
pub const MAX_DAY: i64 = 2_932_896;

fn num(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

pub fn parse_date(s: &str) -> Option<i32> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let (y, m, d) = (num(&s[0..4])?, num(&s[5..7])?, num(&s[8..10])?);
    if y < 1 || !(1..=12).contains(&m) || d < 1 || d > days_in_month(y as i64, m) {
        return None;
    }
    Some(days_from_civil(y as i64, m, d) as i32)
}

pub fn format_date(days: i32) -> String {
    let (y, m, d) = civil_from_days(days as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

pub const DAY_MS: i64 = 86_400_000;

pub fn parse_datetime(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 24 || b[10] != b'T' || b[13] != b':' || b[16] != b':' || b[19] != b'.' || b[23] != b'Z' {
        return None;
    }
    let day = parse_date(&s[0..10])? as i64;
    let (h, mi, se, ms) = (num(&s[11..13])?, num(&s[14..16])?, num(&s[17..19])?, num(&s[20..23])?);
    if h > 23 || mi > 59 || se > 59 {
        return None;
    }
    Some(day * DAY_MS + (h as i64) * 3_600_000 + (mi as i64) * 60_000 + (se as i64) * 1000 + ms as i64)
}

pub fn format_datetime(ms: i64) -> String {
    let day = ms.div_euclid(DAY_MS);
    let rest = ms.rem_euclid(DAY_MS);
    let (y, m, d) = civil_from_days(day);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3_600_000,
        rest / 60_000 % 60,
        rest / 1000 % 60,
        rest % 1000
    )
}

// ---- hex ----

pub fn hex(bytes: &[u8]) -> String {
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(H[(b >> 4) as usize] as char);
        s.push(H[(b & 15) as usize] as char);
    }
    s
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let v = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    s.as_bytes().chunks(2).map(|p| Some(v(p[0])? << 4 | v(p[1])?)).collect()
}

pub fn hash32(s: &str) -> Option<[u8; 32]> {
    let v = unhex(s.strip_prefix("blake3:").unwrap_or(s))?;
    v.try_into().ok()
}

// ---- the JSON form ----

/// Shapes by name: records and port-kind types (`{fields: {name: {type, max?}}}`).
pub trait Shapes {
    fn fields(&self, name: &str) -> Option<Vec<(String, Ty)>>;
    /// A field's declared default in the JSON form (a missing field of an
    /// embedded record value takes it, like an insert does).
    fn default(&self, _name: &str, _field: &str) -> Option<Json> {
        None
    }
    /// A computed field (#VAPP-324): never part of a record's JSON form
    /// (a sent one is ignored); reads evaluate it.
    fn computed(&self, _name: &str, _field: &str) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormError(pub String);

/// JSON form -> Value, checked against `ty` (bounds are checked by the caller).
pub fn from_json(j: &Json, ty: &Ty, shapes: &dyn Shapes) -> Result<Value, FormError> {
    let bad = || FormError(format!("expected {}", ty.name()));
    match ty {
        Ty::Opt(inner) => {
            if j.is_null() {
                Ok(Value::Null)
            } else {
                from_json(j, inner, shapes)
            }
        }
        Ty::Int => j.as_i64().filter(|_| j.is_i64() || j.is_u64()).map(Value::Int).ok_or_else(bad),
        Ty::Dec => match j {
            Json::String(s) => Dec::parse(s).map(Value::Dec).map_err(|_| bad()),
            Json::Number(n) if n.is_i64() => Ok(Value::Dec(Dec::from_int(n.as_i64().unwrap_or(0)))),
            _ => Err(bad()),
        },
        Ty::Text => j.as_str().map(|s| Value::Text(s.to_string())).ok_or_else(bad),
        Ty::Bool => j.as_bool().map(Value::Bool).ok_or_else(bad),
        Ty::Date => j.as_str().and_then(parse_date).map(Value::Date).ok_or_else(bad),
        Ty::DateTime => j.as_str().and_then(parse_datetime).map(Value::DateTime).ok_or_else(bad),
        Ty::Enum(vals) => j.as_str().filter(|s| vals.iter().any(|v| v == s)).map(|s| Value::Enum(s.to_string())).ok_or_else(bad),
        Ty::Ref(kind) => j.as_str().map(|s| Value::Ref(kind.clone(), s.to_string())).ok_or_else(bad),
        Ty::List(inner, _) => {
            let arr = j.as_array().ok_or_else(bad)?;
            arr.iter().map(|x| from_json(x, inner, shapes)).collect::<Result<_, _>>().map(Value::List)
        }
        Ty::File => {
            let o = j.as_object().ok_or_else(bad)?;
            Ok(Value::File(File {
                hash: o.get("hash").and_then(Json::as_str).and_then(hash32).ok_or_else(bad)?,
                name: o.get("name").and_then(Json::as_str).ok_or_else(bad)?.to_string(),
                mime: o.get("mime").and_then(Json::as_str).ok_or_else(bad)?.to_string(),
                size: o.get("size").and_then(Json::as_u64).ok_or_else(bad)?,
            }))
        }
        Ty::Named(name) => {
            let o = j.as_object().ok_or_else(bad)?;
            let fields = shapes.fields(name).ok_or_else(bad)?;
            let mut out = BTreeMap::new();
            for (f, fty) in &fields {
                if shapes.computed(name, f) {
                    continue;
                }
                match o.get(f) {
                    Some(v) => {
                        out.insert(f.clone(), from_json(v, fty, shapes)?);
                    }
                    None => match shapes.default(name, f) {
                        Some(d) => {
                            out.insert(f.clone(), from_json(&d, fty, shapes)?);
                        }
                        None => {
                            if !matches!(fty, Ty::Opt(_)) {
                                return Err(FormError(format!("missing {name}.{f}")));
                            }
                            out.insert(f.clone(), Value::Null);
                        }
                    },
                }
            }
            for k in o.keys() {
                if k != "id" && !fields.iter().any(|(f, _)| f == k) {
                    return Err(FormError(format!("unknown field {name}.{k}")));
                }
            }
            Ok(Value::Record(out))
        }
        Ty::Struct(fields) => {
            let o = j.as_object().ok_or_else(bad)?;
            let mut out = BTreeMap::new();
            for (f, fty) in fields {
                out.insert(f.clone(), from_json(o.get(f).unwrap_or(&Json::Null), fty, shapes)?);
            }
            Ok(Value::Record(out))
        }
        Ty::Null => {
            if j.is_null() {
                Ok(Value::Null)
            } else {
                Err(bad())
            }
        }
        Ty::Never => Err(bad()),
        Ty::Any => Ok(any_from_json(j)),
    }
}

/// A JSON value as a Value without a type: integers are Int, other numbers
/// are refused as Text of their source, strings Text, objects records.
pub fn any_from_json(j: &Json) -> Value {
    match j {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => match n.as_i64() {
            Some(i) => Value::Int(i),
            None => Value::Text(format!("{n}")),
        },
        Json::String(s) => Value::Text(s.clone()),
        Json::Array(a) => Value::List(a.iter().map(any_from_json).collect()),
        Json::Object(o) => Value::Record(o.iter().map(|(k, v)| (k.clone(), any_from_json(v))).collect()),
    }
}

/// Value -> the JSON form (type-free: every variant names its form).
pub fn to_json(v: &Value) -> Json {
    match v {
        Value::Null => Json::Null,
        Value::Bool(b) => Json::Bool(*b),
        Value::Int(i) => Json::from(*i),
        Value::Dec(d) => Json::String(d.to_text()),
        Value::Text(s) | Value::Enum(s) | Value::Ref(_, s) => Json::String(s.clone()),
        Value::Date(d) => Json::String(format_date(*d)),
        Value::DateTime(t) => Json::String(format_datetime(*t)),
        Value::List(l) => Json::Array(l.iter().map(to_json).collect()),
        Value::Record(r) => Json::Object(r.iter().map(|(k, v)| (k.clone(), to_json(v))).collect()),
        Value::File(f) => {
            let mut m = serde_json::Map::new();
            m.insert("hash".into(), Json::String(format!("blake3:{}", hex(&f.hash))));
            m.insert("name".into(), Json::String(f.name.clone()));
            m.insert("mime".into(), Json::String(f.mime.clone()));
            m.insert("size".into(), Json::from(f.size));
            Json::Object(m)
        }
    }
}

// ---- CVE ----

fn text_payload(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u32).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

pub fn text_bytes(s: &str) -> Vec<u8> {
    let mut v = Vec::with_capacity(s.len() + 4);
    text_payload(&mut v, s);
    v
}

/// The canonical value encoding (`express-log.json` `cveTags`).
pub fn cve(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Null => out.push(0x00),
        Value::Bool(b) => {
            out.push(0x01);
            out.push(*b as u8);
        }
        Value::Int(i) => {
            out.push(0x02);
            out.extend_from_slice(&i.to_be_bytes());
        }
        Value::Dec(d) => {
            out.push(0x03);
            out.push(d.scale);
            out.extend_from_slice(&d.mantissa.to_be_bytes());
        }
        Value::Text(s) => {
            out.push(0x04);
            text_payload(out, s);
        }
        Value::Date(d) => {
            out.push(0x05);
            out.extend_from_slice(&d.to_be_bytes());
        }
        Value::DateTime(t) => {
            out.push(0x06);
            out.extend_from_slice(&t.to_be_bytes());
        }
        Value::Enum(s) => {
            out.push(0x07);
            text_payload(out, s);
        }
        Value::Ref(_, s) => {
            out.push(0x08);
            text_payload(out, s);
        }
        Value::List(l) => {
            out.push(0x09);
            out.extend_from_slice(&(l.len() as u32).to_be_bytes());
            for x in l {
                cve(x, out);
            }
        }
        Value::Record(r) => {
            out.push(0x0a);
            // BTreeMap<String> iterates in byte order of the keys.
            let present: Vec<_> = r.iter().filter(|(k, v)| !v.is_null() && k.as_str() != "id").collect();
            out.extend_from_slice(&(present.len() as u32).to_be_bytes());
            for (k, v) in present {
                text_payload(out, k);
                cve(v, out);
            }
        }
        Value::File(f) => {
            out.push(0x0b);
            out.extend_from_slice(&f.hash);
            text_payload(out, &f.name);
            text_payload(out, &f.mime);
            out.extend_from_slice(&f.size.to_be_bytes());
        }
    }
}

pub fn cve_bytes(v: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    cve(v, &mut out);
    out
}

pub fn blake3(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = ::blake3::Hasher::new();
    for p in parts {
        h.update(p);
    }
    *h.finalize().as_bytes()
}

pub fn value_hash(v: &Value) -> [u8; 32] {
    blake3(&[&cve_bytes(v)])
}
