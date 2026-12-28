//! A format 7 app's device ports on this host (#AOS-3, device-ports.json):
//! the capabilities the host provides as ports of kind `device.<capability>`;
//! one this platform has no native for answers `unavailable`.
//! A declared op runs (installing the app allowed it); the system's own
//! prompts may still say no, which fails the call with its reason. A call
//! blocks on its dialog: never on the main thread.

use std::sync::Arc;

use eengine::tools::{bridge_call, BridgeContext};
use eengine::{express_ports, BlobStore, Capability};
use serde_json::Value;

#[derive(Clone)]
pub struct Devices {
    app: String,
    /// The package's screens (a notification's tap opens one).
    screens: Vec<String>,
    blobs: Arc<dyn BlobStore>,
    capabilities: Vec<Arc<dyn Capability>>,
    /// The kinds this host serves.
    kinds: Vec<String>,
    /// What the app's ports declare of them (`photos_pick`).
    functions: Vec<String>,
}

impl Devices {
    /// Over the app's `envelope`; `None` = its format 6 package, which
    /// declares no ports. A host without capabilities (Exponential Desktop's
    /// shell) serves no device.
    pub fn new(app: &str, envelope: Option<&Value>, blobs: Arc<dyn BlobStore>, capabilities: Vec<Arc<dyn Capability>>) -> Devices {
        let kinds = if capabilities.is_empty() { Vec::new() } else { express_ports::exported_devices() };
        let functions = envelope.map_or_else(Vec::new, |e| {
            let of = |f: &String| kinds.iter().any(|k| f.split_once('_').is_some_and(|(cap, _)| k.strip_prefix("device.") == Some(cap)));
            express_ports::host_functions(&e["body"], &kinds).into_iter().filter(of).collect()
        });
        let screens = envelope.and_then(|e| e["body"]["screens"].as_array()).into_iter().flatten().filter_map(|s| s["template"].as_str().map(str::to_string)).collect();
        Devices { app: app.to_string(), screens, blobs, capabilities, kinds, functions }
    }

    pub fn kinds(&self) -> &[String] {
        &self.kinds
    }

    /// The functions the app's screens and actions reach here.
    pub fn functions(&self) -> &[String] {
        &self.functions
    }

    /// One call (`{function, args}` of `eengine::express_ports`): the tool's
    /// `structuredContent`, else its reason.
    pub fn call(&self, function: &str, args: &Value) -> Result<Value, String> {
        let Some((capability, tool)) = function.split_once('_').filter(|_| self.functions.iter().any(|f| f == function)) else {
            return Err(format!("{function} was not allowed"));
        };
        let native = self.capabilities.iter().find(|c| c.name() == capability).ok_or("unavailable")?;
        let cx = BridgeContext { app: &self.app, screens: &self.screens, blobs: self.blobs.as_ref() };
        let (result, _) = bridge_call(&cx, native.as_ref(), tool, args);
        if result["isError"] == true {
            return Err(result["content"][0]["text"].as_str().unwrap_or("failed").to_string());
        }
        Ok(result.get("structuredContent").cloned().unwrap_or(Value::Null))
    }

    /// The calls a committed action made, in order; the first that fails
    /// stops the ones behind it, and so does one the person cancelled
    /// (`Ok(false)`).
    pub fn run(&self, calls: &[Value]) -> Result<bool, String> {
        for c in calls {
            let function = c["function"].as_str().unwrap_or_default();
            if express_ports::cancelled(function, &self.call(function, &c["args"])?) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
