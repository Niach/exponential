//! Files for the test ports: stored content-addressed
//! (`BlobStore::put_content`, the id = the hex BLAKE3 of the bytes), so a
//! handle a port hands out is also a valid App Express `File` hash.

use eengine::providers::BlobStore;
use eengine::Failure;
use serde_json::{json, Value};

pub fn hash_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// Store `bytes` and answer the `File` value for them.
pub fn put_file(blobs: &dyn BlobStore, app: &str, name: &str, mime: &str, bytes: &[u8]) -> Result<Value, Failure> {
    let id = blobs.put_content(app, name, mime, bytes)?;
    Ok(json!({"hash": id, "name": name, "mime": mime, "size": bytes.len()}))
}

