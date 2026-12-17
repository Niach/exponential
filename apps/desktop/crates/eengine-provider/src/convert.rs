//! Rhai values <-> JSON: maps, arrays, strings, INT, bools, `()`. The
//! capabilities cross as `{"$slot": name}`, `{"$secret": slot}` and
//! `{"$locator": {name, params}}`; a map a
//! script builds with a `$` key is refused, so only the typed values make
//! them.

use rhai::{Array, Dynamic, Map};
use serde_json::{Map as JsonMap, Value};

use crate::engine::{Locator, PathSlot, SecretHandle};
use crate::error::HostError;

/// The JSON key of a path slot.
pub const SLOT: &str = "$slot";
/// The JSON key of a secret handle.
pub const SECRET: &str = "$secret";
/// The JSON key of a locator (`{"$locator": {name, params}}`).
pub const LOCATOR: &str = "$locator";

/// How deep data may nest when it crosses.
pub const MAX_DEPTH: usize = 64;

/// A Rhai value as JSON (at most [`MAX_DEPTH`] deep).
pub fn to_json(d: &Dynamic) -> Result<Value, HostError> {
    to_json_at(d, 0)
}

fn to_json_at(d: &Dynamic, depth: usize) -> Result<Value, HostError> {
    if depth > MAX_DEPTH {
        return Err(HostError::invalid(format!("data nested deeper than {MAX_DEPTH}")));
    }
    if d.is_unit() {
        return Ok(Value::Null);
    }
    if let Ok(b) = d.as_bool() {
        return Ok(Value::Bool(b));
    }
    if let Ok(i) = d.as_int() {
        return Ok(Value::from(i));
    }
    if let Ok(c) = d.as_char() {
        return Ok(Value::String(c.to_string()));
    }
    if d.is_string() {
        return Ok(Value::String(d.clone().into_string().unwrap_or_default()));
    }
    if let Some(s) = d.read_lock::<PathSlot>() {
        return Ok(marker(SLOT, &s.0));
    }
    if let Some(s) = d.read_lock::<SecretHandle>() {
        return Ok(marker(SECRET, &s.0));
    }
    if let Some(l) = d.read_lock::<Locator>() {
        return Ok(locator_json(&l));
    }
    if d.is_array() {
        let a = d.read_lock::<Array>().map(|a| a.clone()).unwrap_or_default();
        return a.iter().map(|x| to_json_at(x, depth + 1)).collect::<Result<_, _>>().map(Value::Array);
    }
    if d.is_map() {
        let m = d.read_lock::<Map>().map(|m| m.clone()).unwrap_or_default();
        let mut o = JsonMap::new();
        for (k, v) in &m {
            if k.starts_with('$') {
                return Err(HostError::invalid(format!("the key {k} is reserved for capabilities")));
            }
            o.insert(k.to_string(), to_json_at(v, depth + 1)?);
        }
        return Ok(Value::Object(o));
    }
    Err(HostError::invalid(format!("a {} cannot cross to the host", d.type_name())))
}

/// Whether a JSON value holds a capability anywhere.
pub fn holds_capability(v: &Value) -> bool {
    match v {
        Value::Object(o) => o.contains_key(SLOT) || o.contains_key(SECRET) || o.contains_key(LOCATOR) || o.values().any(holds_capability),
        Value::Array(a) => a.iter().any(holds_capability),
        _ => false,
    }
}

/// A locator's wire form.
pub fn locator_json(l: &Locator) -> Value {
    let params: JsonMap<String, Value> = l.params.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
    let mut inner = JsonMap::new();
    inner.insert("name".into(), Value::String(l.name.clone()));
    inner.insert("params".into(), Value::Object(params));
    let mut m = JsonMap::new();
    m.insert(LOCATOR.into(), Value::Object(inner));
    Value::Object(m)
}

fn marker(key: &str, name: &str) -> Value {
    let mut m = JsonMap::new();
    m.insert(key.into(), Value::String(name.into()));
    Value::Object(m)
}

/// The name in `{"$slot": name}` / `{"$secret": slot}`.
pub fn capability<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    let o = v.as_object().filter(|o| o.len() == 1)?;
    o.get(key)?.as_str()
}

/// JSON as a Rhai value: a number with a fraction becomes its text (no
/// floats); a capability marker stays a plain map (data, never authority).
pub fn from_json(v: &Value) -> Dynamic {
    match v {
        Value::Null => Dynamic::UNIT,
        Value::Bool(b) => Dynamic::from_bool(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => Dynamic::from_int(i),
            None => Dynamic::from(n.to_string()),
        },
        Value::String(s) => Dynamic::from(s.clone()),
        Value::Array(a) => Dynamic::from_array(a.iter().map(from_json).collect()),
        Value::Object(o) => {
            let mut m = Map::new();
            for (k, x) in o {
                m.insert(k.as_str().into(), from_json(x));
            }
            Dynamic::from_map(m)
        }
    }
}
