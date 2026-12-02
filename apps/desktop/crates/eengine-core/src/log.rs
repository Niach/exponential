//! The transition-log entry hash (spec A10, `express-log.json` `entryCases`):
//! `blake3("exp.entry.v1" || JCS(entry without hash and sig))`. The host
//! signs the 32 bytes with the device key; the core never holds keys.

use alloc::string::String;
use alloc::vec::Vec;

use serde_json::Value as Json;

use crate::value::blake3;

/// RFC 8785 for the entry's value space (objects, arrays, strings,
/// integers, booleans, null): keys sorted by their UTF-16 units (ASCII here,
/// so bytes), no whitespace.
pub fn jcs(v: &Json, out: &mut String) {
    match v {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Number(n) => out.push_str(&alloc::format!("{n}")),
        Json::String(s) => {
            out.push('"');
            for c in s.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\u{8}' => out.push_str("\\b"),
                    '\t' => out.push_str("\\t"),
                    '\n' => out.push_str("\\n"),
                    '\u{c}' => out.push_str("\\f"),
                    '\r' => out.push_str("\\r"),
                    c if (c as u32) < 0x20 => out.push_str(&alloc::format!("\\u{:04x}", c as u32)),
                    c => out.push(c),
                }
            }
            out.push('"');
        }
        Json::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                jcs(x, out);
            }
            out.push(']');
        }
        Json::Object(o) => {
            let mut keys: Vec<&String> = o.keys().collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            out.push('{');
            for (i, k) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                jcs(&Json::String(k.clone()), out);
                out.push(':');
                jcs(&o[k], out);
            }
            out.push('}');
        }
    }
}

/// The entry hash; `hash` and `sig` are left out whether present or not.
pub fn entry_hash(entry: &Json) -> [u8; 32] {
    let mut e = entry.clone();
    if let Json::Object(o) = &mut e {
        o.remove("hash");
        o.remove("sig");
    }
    let mut s = String::new();
    jcs(&e, &mut s);
    blake3(&[b"exp.entry.v1", s.as_bytes()])
}
