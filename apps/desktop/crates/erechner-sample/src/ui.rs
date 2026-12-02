//! The host's `ui` port (the core's built-in kind: toast, navigate,
//! setSurface, all effects) as a registered port until the Engine serves
//! it itself: setSurface writes into the app's surface data, toast and
//! navigate are recorded for the host's chrome.

use std::collections::BTreeMap;
use std::sync::Mutex;

use eengine::ports::{OpClass, OpSpec, Port, PortContext, PortError, PortSpec};
use serde_json::{json, Map, Value};

#[derive(Default)]
pub struct UiPort {
    /// app → its surface's data model.
    pub data: Mutex<BTreeMap<String, Value>>,
    /// (app, message, tone), oldest first.
    pub toasts: Mutex<Vec<(String, String, String)>>,
    pub navigations: Mutex<Vec<(String, String, Value)>>,
}

impl UiPort {
    pub fn data(&self, app: &str) -> Value {
        self.data.lock().unwrap().get(app).cloned().unwrap_or_else(|| json!({}))
    }
}

/// Set `value` at the JSON pointer `path` inside `root` (objects created on the way).
pub fn set_path(root: &mut Value, path: &str, value: Value) {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        *root = value;
        return;
    }
    let mut cur = root;
    for p in &parts[..parts.len() - 1] {
        if !cur.is_object() {
            *cur = json!({});
        }
        cur = cur.as_object_mut().unwrap().entry(p.to_string()).or_insert_with(|| json!({}));
    }
    if !cur.is_object() {
        *cur = json!({});
    }
    cur.as_object_mut().unwrap().insert(parts[parts.len() - 1].to_string(), value);
}

impl Port for UiPort {
    fn spec(&self) -> PortSpec {
        let mut toast = OpSpec::new("toast", OpClass::Effect, "show notices").param("message", "Text");
        toast.params.push(json!({"name": "tone", "type": "Text", "default": "info"}));
        let mut navigate = OpSpec::new("navigate", OpClass::Effect, "change screens").param("screen", "Text");
        navigate.params.push(json!({"name": "params", "type": "Any", "default": {}}));
        PortSpec {
            kind: "ui".into(),
            label: "Bildschirm".into(),
            ops: vec![toast, navigate, OpSpec::new("setSurface", OpClass::Effect, "update its screen").param("path", "Text").param("value", "Any")],
            types: Map::new(),
            scope: Map::new(),
        }
    }
    fn call(&self, cx: &PortContext, op: &str, args: &Value) -> Result<Value, PortError> {
        match op {
            "setSurface" => {
                let path = args["path"].as_str().ok_or_else(|| PortError::invalid("path"))?;
                let mut data = self.data.lock().unwrap();
                set_path(data.entry(cx.app.to_string()).or_insert_with(|| json!({})), path, args["value"].clone());
                Ok(Value::Null)
            }
            "toast" => {
                self.toasts.lock().unwrap().push((cx.app.into(), args["message"].as_str().unwrap_or("").into(), args["tone"].as_str().unwrap_or("info").into()));
                Ok(Value::Null)
            }
            "navigate" => {
                self.navigations.lock().unwrap().push((cx.app.into(), args["screen"].as_str().unwrap_or("").into(), args["params"].clone()));
                Ok(Value::Null)
            }
            _ => Err(PortError::invalid(format!("unknown op {op}"))),
        }
    }
}
