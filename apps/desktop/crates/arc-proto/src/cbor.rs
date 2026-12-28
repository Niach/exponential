//! Small CBOR helpers shared by the message modules (`ciborium::Value`).
//!
//! Encoders build maps in the order the spec lists the fields (`"t"` first),
//! definite-length, shortest integer forms; decoders look keys up in any
//! order and ignore keys they don't know.

use ciborium::Value;

use crate::{Error, Result};

/// The cap on every text field of COMMAND, EVENT and LOCAL messages.
pub const MAX_TEXT: usize = 1000;

pub fn to_bytes(v: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    ciborium::into_writer(v, &mut out).expect("writing CBOR to a Vec cannot fail");
    out
}

pub fn from_bytes(bytes: &[u8], what: &'static str) -> Result<Value> {
    ciborium::from_reader(bytes).map_err(|_| Error::Malformed(what))
}

/// A map's entries, or `Malformed`.
pub fn map<'a>(v: &'a Value, what: &'static str) -> Result<&'a [(Value, Value)]> {
    match v {
        Value::Map(m) => Ok(m),
        _ => Err(Error::Malformed(what)),
    }
}

/// The value under text key `k`.
pub fn get<'a>(m: &'a [(Value, Value)], k: &str) -> Option<&'a Value> {
    m.iter().find(|(key, _)| key.as_text() == Some(k)).map(|(_, v)| v)
}

/// The value under integer key `k`.
pub fn get_int<'a>(m: &'a [(Value, Value)], k: u64) -> Option<&'a Value> {
    m.iter()
        .find(|(key, _)| key.as_integer().and_then(|i| u64::try_from(i).ok()) == Some(k))
        .map(|(_, v)| v)
}

pub fn text(k: &str) -> Value {
    Value::Text(k.to_owned())
}

pub fn uint(n: u64) -> Value {
    Value::Integer(n.into())
}

pub fn entry(k: &str, v: Value) -> (Value, Value) {
    (text(k), v)
}

/// A text field: present, a string, ≤ [`MAX_TEXT`] bytes.
pub fn req_text(m: &[(Value, Value)], k: &str, what: &'static str) -> Result<String> {
    opt_text(m, k, what)?.ok_or(Error::Malformed(what))
}

pub fn opt_text(m: &[(Value, Value)], k: &str, what: &'static str) -> Result<Option<String>> {
    match get(m, k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Text(s)) if s.len() <= MAX_TEXT => Ok(Some(s.clone())),
        Some(Value::Text(s)) => Err(Error::TooLarge(s.len())),
        Some(_) => Err(Error::Malformed(what)),
    }
}

pub fn req_uint(m: &[(Value, Value)], k: &str, what: &'static str) -> Result<u64> {
    opt_uint(m, k, what)?.ok_or(Error::Malformed(what))
}

pub fn opt_uint(m: &[(Value, Value)], k: &str, what: &'static str) -> Result<Option<u64>> {
    match get(m, k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Integer(i)) => u64::try_from(*i).map(Some).map_err(|_| Error::Malformed(what)),
        Some(_) => Err(Error::Malformed(what)),
    }
}

pub fn req_bool(m: &[(Value, Value)], k: &str, what: &'static str) -> Result<bool> {
    match get(m, k) {
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(Error::Malformed(what)),
    }
}

/// A missing or null field is `false`.
pub fn opt_bool(m: &[(Value, Value)], k: &str, what: &'static str) -> Result<bool> {
    match get(m, k) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(Error::Malformed(what)),
    }
}

/// A 32-byte key as a byte string.
pub fn key32(v: &Value, what: &'static str) -> Result<[u8; 32]> {
    match v {
        Value::Bytes(b) => b.as_slice().try_into().map_err(|_| Error::Malformed(what)),
        _ => Err(Error::Malformed(what)),
    }
}

/// Checks a text field against [`MAX_TEXT`] before encoding.
pub fn check_text(s: &str) -> Result<()> {
    if s.len() > MAX_TEXT {
        return Err(Error::TooLarge(s.len()));
    }
    Ok(())
}
