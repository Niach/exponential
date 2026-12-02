//! A content-addressed blob store: a file's id IS the hex BLAKE3 of its
//! bytes, so a handle a port hands out is also a valid App Express `File`
//! hash (32 bytes, express-values.json `File`).

use std::path::PathBuf;

use eengine::providers::BlobStore;
use eengine::Failure;
use serde_json::{json, Value};

#[derive(Clone, Debug)]
pub struct HashBlobStore {
    root: PathBuf,
}

impl HashBlobStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        HashBlobStore { root: root.into() }
    }

    fn path(&self, app: &str, id: &str) -> Option<PathBuf> {
        let id = id.strip_prefix("blake3:").unwrap_or(id);
        let ok = !app.is_empty() && !app.contains(['/', '\\']) && !app.starts_with('.') && id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit());
        ok.then(|| self.root.join(app).join(id))
    }
}

pub fn hash_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// Store `bytes` and answer the `File` value for them.
pub fn put_file(blobs: &dyn BlobStore, app: &str, name: &str, mime: &str, bytes: &[u8]) -> Result<Value, Failure> {
    let id = blobs.put_content(app, name, mime, bytes)?;
    Ok(json!({"hash": id, "name": name, "mime": mime, "size": bytes.len()}))
}

impl BlobStore for HashBlobStore {
    fn put(&self, app: &str, _name: &str, _mime: &str, bytes: &[u8]) -> Result<String, Failure> {
        let id = hash_hex(bytes);
        let path = self.path(app, &id).ok_or_else(|| Failure::new("BAD_REQUEST", "not an app id"))?;
        std::fs::create_dir_all(path.parent().expect("app dir")).map_err(|e| Failure::new("IO", e.to_string()))?;
        std::fs::write(&path, bytes).map_err(|e| Failure::new("IO", e.to_string()))?;
        Ok(id)
    }

    fn put_content(&self, app: &str, name: &str, mime: &str, bytes: &[u8]) -> Result<String, Failure> {
        self.put(app, name, mime, bytes)
    }

    fn get(&self, app: &str, id: &str) -> Result<Option<Vec<u8>>, Failure> {
        let Some(path) = self.path(app, id) else { return Ok(None) };
        match std::fs::read(path) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Failure::new("IO", e.to_string())),
        }
    }

    fn delete(&self, app: &str, id: &str) -> Result<(), Failure> {
        if let Some(path) = self.path(app, id) {
            let _ = std::fs::remove_file(path);
        }
        Ok(())
    }
}
