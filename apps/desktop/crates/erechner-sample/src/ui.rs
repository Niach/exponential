//! The test host's surface for the engine's `ui` kind (toast, navigate,
//! setSurface: applied right after commit, eengine's [`UiHost`]):
//! setSurface writes into the app's surface data, toast and navigate are
//! recorded for the host's chrome.

use std::collections::BTreeMap;
use std::sync::Mutex;

use eengine::express::{UiEffect, UiHost};
use serde_json::{json, Value};

#[derive(Default)]
pub struct UiSurface {
    /// app → its surface's data model.
    pub data: Mutex<BTreeMap<String, Value>>,
    /// (app, message, tone), oldest first.
    pub toasts: Mutex<Vec<(String, String, String)>>,
    pub navigations: Mutex<Vec<(String, String, Value)>>,
}

impl UiSurface {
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

impl UiHost for UiSurface {
    fn apply(&self, app: &str, effect: &UiEffect) {
        let args = &effect.args;
        match effect.op.as_str() {
            "setSurface" => {
                let path = args["path"].as_str().unwrap_or("/");
                let mut data = self.data.lock().unwrap();
                set_path(data.entry(app.to_string()).or_insert_with(|| json!({})), path, args["value"].clone());
            }
            "toast" => self.toasts.lock().unwrap().push((app.into(), args["message"].as_str().unwrap_or("").into(), args["tone"].as_str().unwrap_or("info").into())),
            "navigate" => self.navigations.lock().unwrap().push((app.into(), args["screen"].as_str().unwrap_or("").into(), args["params"].clone())),
            _ => {}
        }
    }
}
