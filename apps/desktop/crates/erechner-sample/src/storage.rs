//! erechner's `storage` port, TEST edition: the backup target is a local
//! folder (`<root>/<target>/…`) instead of SMB/WebDAV/SFTP; `put` is an
//! effect (released after commit, atomic, the same key twice = the same
//! file), `list` a read.

use std::path::PathBuf;

use eengine::ports::builtin::relative_path_ok;
use eengine::ports::{OpClass, OpSpec, Port, PortContext, PortError, PortErrorCode, PortSpec};
use serde_json::{json, Map, Value};

pub struct StoragePort {
    root: PathBuf,
}

pub const TARGETS: &[&str] = &["smb", "webdav", "sftp"];

pub fn storage_spec() -> PortSpec {
    let mut types = Map::new();
    types.insert("Entry".into(), json!({"fields": {"path": {"type": "Text"}, "size": {"type": "Int"}}}));
    let mut list = OpSpec::new("list", OpClass::Read, "see the backup").returns("List<Entry>");
    list.params.push(json!({"name": "prefix", "type": "Text", "default": ""}));
    list.more.insert("maxItems".into(), json!(1000));
    PortSpec {
        kind: "storage".into(),
        label: "Sicherung".into(),
        ops: vec![OpSpec::new("put", OpClass::Effect, "copy files to the backup").param("path", "Text").param("file", "File"), list],
        types,
        scope: serde_json::from_value(json!({"target": {"type": "Text", "required": true}})).unwrap(),
    }
}

impl StoragePort {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        StoragePort { root: root.into() }
    }

    fn dir(&self, scope: &Value) -> Result<PathBuf, PortError> {
        let t = scope.get("target").and_then(Value::as_str).filter(|t| TARGETS.contains(t)).ok_or_else(|| PortError::invalid("target"))?;
        Ok(self.root.join(t))
    }
}

impl Port for StoragePort {
    fn spec(&self) -> PortSpec {
        storage_spec()
    }
    fn check_scope(&self, scope: &Value) -> Result<(), PortError> {
        self.dir(scope).map(|_| ())
    }
    fn admits(&self, _scope: &Value, op: &str, args: &Value) -> Result<(), PortError> {
        let path = args.get(if op == "list" { "prefix" } else { "path" }).and_then(Value::as_str).unwrap_or("");
        if (op == "list" && path.is_empty()) || relative_path_ok(path) {
            Ok(())
        } else {
            Err(PortError::denied("pathOutsideTarget"))
        }
    }
    fn describe(&self, scope: &Value) -> String {
        scope.get("target").and_then(Value::as_str).map(|t| t.to_uppercase()).unwrap_or_default()
    }
    fn call(&self, cx: &PortContext, op: &str, args: &Value) -> Result<Value, PortError> {
        self.admits(cx.scope, op, args)?;
        let dir = self.dir(cx.scope)?.join(cx.app);
        let io = |e: std::io::Error| PortError::new(PortErrorCode::Transient, e.to_string());
        match op {
            "put" => {
                let path = args["path"].as_str().unwrap_or("");
                let id = args["file"]["hash"].as_str().ok_or_else(|| PortError::invalid("file is required"))?;
                let blobs = cx.blobs.ok_or_else(|| PortError::new(PortErrorCode::Unavailable, "no blob store"))?;
                let bytes = blobs.get(cx.app, id).map_err(|f| PortError::transient(f.message))?.ok_or_else(|| PortError::failed("file not found"))?;
                let target = dir.join(path);
                std::fs::create_dir_all(target.parent().unwrap_or(&dir)).map_err(io)?;
                let tmp = target.with_extension("exp-partial");
                std::fs::write(&tmp, &bytes).map_err(io)?;
                std::fs::rename(&tmp, &target).map_err(io)?;
                Ok(Value::Null)
            }
            "list" => {
                let mut out = Vec::new();
                let mut stack = vec![dir.clone()];
                while let Some(d) = stack.pop() {
                    let Ok(rd) = std::fs::read_dir(&d) else { continue };
                    for e in rd.flatten() {
                        let p = e.path();
                        if p.is_dir() {
                            stack.push(p);
                        } else if let Ok(rel) = p.strip_prefix(&dir) {
                            let rel = rel.to_string_lossy().replace('\\', "/");
                            if rel.starts_with(args["prefix"].as_str().unwrap_or("")) {
                                out.push(json!({"path": rel, "size": e.metadata().map(|m| m.len()).unwrap_or(0)}));
                            }
                        }
                    }
                }
                out.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
                out.truncate(1000);
                Ok(Value::Array(out))
            }
            _ => Err(PortError::invalid(format!("unknown op {op}"))),
        }
    }
}
