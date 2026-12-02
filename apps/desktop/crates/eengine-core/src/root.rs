//! The state root (spec A10, `express-log.json` `rootCases`): a binary
//! BLAKE3 Merkle tree over the records sorted by (package, kind, id).

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::eval::State;
use crate::ir::{Body, PortKind};
use crate::value::{blake3, cve, text_bytes, Value};

/// One leaf: `blake3("exp.leaf.v1" || text(package) || text(kind) || text(id) || CVE(record))`.
pub fn leaf(package: &str, kind: &str, id: &str, record: &Value) -> [u8; 32] {
    let mut bytes = Vec::new();
    cve(record, &mut bytes);
    blake3(&[b"exp.leaf.v1", &text_bytes(package), &text_bytes(kind), &text_bytes(id), &bytes])
}

pub fn empty_root() -> [u8; 32] {
    blake3(&[b"exp.empty.v1"])
}

/// The root over leaves already in (package, kind, id) order.
pub fn merkle(mut level: Vec<[u8; 32]>) -> [u8; 32] {
    if level.is_empty() {
        return empty_root();
    }
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        for pair in level.chunks(2) {
            match pair {
                [a, b] => next.push(blake3(&[b"exp.node.v1", a, b])),
                [a] => next.push(*a),
                _ => {}
            }
        }
        level = next;
    }
    level[0]
}

/// Leaves for records of several packages: sorted by the byte order of (package, kind, id).
pub fn root_of(mut records: Vec<(&str, &str, &str, &Value)>) -> [u8; 32] {
    records.sort_by(|a, b| (a.0.as_bytes(), a.1.as_bytes(), a.2.as_bytes()).cmp(&(b.0.as_bytes(), b.1.as_bytes(), b.2.as_bytes())));
    merkle(records.into_iter().map(|(p, k, i, v)| leaf(p, k, i, v)).collect())
}

/// The root of one package's store.
pub fn state_root(package: &str, state: &State, _body: &Body, _kinds: &BTreeMap<alloc::string::String, PortKind>) -> [u8; 32] {
    let values: Vec<(&str, &str, Value)> = state
        .kinds
        .iter()
        .flat_map(|(k, m)| m.iter().map(move |(id, r)| (k.as_str(), id.as_str(), Value::Record(r.clone()))))
        .collect();
    root_of(values.iter().map(|(k, id, v)| (package, *k, *id, v)).collect())
}
