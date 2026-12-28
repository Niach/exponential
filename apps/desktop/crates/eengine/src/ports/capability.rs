//! Format 6 capabilities become ports (#VAPP-313's migration; ports.json
//! `capabilityPorts`). A host's existing [`Capability`] (photos, files,
//! notifications, …) registers as a port kind `device.<capability>` through
//! [`CapabilityPort`]: its ops are the capability's tools, their classes
//! come from `capabilityPorts.classes`, and their checker signatures are
//! generated from the v1 tools' app-facing JSON Schemas
//! ([`schema_type`]): string → Text, integer → Int, number → Dec,
//! boolean → Bool, an array → `List<T>` with its `maxItems` as the bound,
//! an object → a named type (`Any` in a param), a nullable type → `T?`. A call runs through the same bridge as a
//! format 6 call ([`crate::tools::bridge_call`]): validated, mapped to the
//! native arguments, its result checked. `http` is the builtin `net`;
//! `shell` (host only) and the tools without a v1 definition stay
//! unmapped (`capabilityPorts.unmapped`).

use std::sync::Arc;

use serde_json::{json, Map, Value};

use crate::broker::CallOutcome;
use crate::capability::Capability;
use crate::contract::{strings, PORTS};
use crate::ports::port::{OpClass, OpSpec, Port, PortContext, PortError, PortErrorCode, PortSpec};
use crate::tools::{bridge_call, tool_def, BridgeContext};

/// The port kind a format 6 capability migrates to (`photos` → `device.photos`,
/// `http` → `net`), or `None` when it stays unmapped.
pub fn capability_kind(capability: &str) -> Option<String> {
    PORTS["capabilityPorts"]["kinds"].get(capability).and_then(Value::as_str).map(str::to_string)
}

fn pascal(text: &str) -> String {
    text.split(|c: char| c == '_' || c == '.' || c == '-')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut chars = p.chars();
            chars.next().map_or(String::new(), |c| c.to_ascii_uppercase().to_string() + chars.as_str())
        })
        .collect()
}

/// `T?` of a type, once.
fn optional(ty: String) -> String {
    if ty.ends_with('?') { ty } else { format!("{ty}?") }
}

/// A JSON Schema (the tools' subset) → a checker type; object shapes are
/// added to `types` under `hint` (PascalCase).
pub fn schema_type(schema: &Value, hint: &str, types: &mut Map<String, Value>) -> String {
    // A nullable type (`["string", "null"]`) is optional.
    if let Some(kinds) = schema["type"].as_array().filter(|kinds| kinds.iter().any(|k| k == "null")) {
        let mut one = schema.clone();
        one["type"] = kinds.iter().find(|k| *k != "null").cloned().unwrap_or(Value::Null);
        return optional(schema_type(&one, hint, types));
    }
    match schema.get("type").and_then(Value::as_str) {
        Some("string") => "Text".into(),
        Some("integer") => "Int".into(),
        Some("number") => "Dec".into(),
        Some("boolean") => "Bool".into(),
        Some("array") => format!("List<{}>", schema_type(&schema["items"], hint, types)),
        Some("object") => {
            let name = pascal(hint);
            let mut fields = Map::new();
            let required = strings(schema, "/required");
            for (key, prop) in schema["properties"].as_object().cloned().unwrap_or_default() {
                let ty = schema_type(&prop, &format!("{hint}_{key}"), types);
                let mut field = json!({"type": if required.contains(&key) { ty } else { optional(ty) }});
                if let Some(max) = prop.get("maxItems") {
                    field["max"] = max.clone();
                }
                fields.insert(key, field);
            }
            types.insert(name.clone(), json!({"fields": fields}));
            name
        }
        _ => "Text".into(),
    }
}

/// A param's type: a record inside it is `Any`. An action writes one as a map
/// (`[{'heading': title}]`), which is never of a kind's named type; the tool's
/// own schema checks its shape at the call.
fn param_type(ty: &str, types: &Map<String, Value>) -> String {
    if let Some(inner) = ty.strip_suffix('?') {
        return optional(param_type(inner, types));
    }
    match ty.strip_prefix("List<").and_then(|t| t.strip_suffix('>')) {
        Some(item) => format!("List<{}>", param_type(item, types)),
        None if types.contains_key(ty) => "Any".into(),
        None => ty.into(),
    }
}

/// The port spec of a capability (`None` = unmapped or not every tool has a v1 definition).
pub fn capability_spec(capability: &str) -> Option<PortSpec> {
    let kind = capability_kind(capability).filter(|k| k.starts_with("device."))?;
    let def = crate::broker::capability_def(capability)?;
    let mut types = Map::new();
    let mut ops = Vec::new();
    for scope in &def.scopes {
        for tool in &scope.tools {
            let t = tool_def(capability, tool)?;
            let class: OpClass = serde_json::from_value(PORTS["capabilityPorts"]["classes"].get(format!("{capability}.{tool}"))?.clone()).ok()?;
            let mut op = OpSpec::new(tool, class, &scope.verb.replace("{origins}", ""));
            let required = strings(&t.input_schema, "/required");
            for (key, prop) in t.input_schema["properties"].as_object().cloned().unwrap_or_default() {
                let ty = schema_type(&prop, &format!("{tool}_{key}"), &mut types);
                let ty = param_type(&ty, &types);
                let mut param = json!({"name": key, "type": ty});
                if let Some(default) = prop.get("default") {
                    param["default"] = default.clone();
                } else if !required.contains(&key) {
                    param["type"] = json!(optional(param["type"].as_str().unwrap_or_default().to_string()));
                    param["default"] = Value::Null;
                }
                op.params.push(param);
            }
            if class != OpClass::Effect {
                op.result = Some(schema_type(&t.output_schema, &format!("{tool}_result"), &mut types));
            }
            ops.push(op);
        }
    }
    Some(PortSpec { kind, label: def.label.clone(), ops, types, scope: Map::new() })
}

/// A format 6 [`Capability`] as a port.
pub struct CapabilityPort {
    native: Arc<dyn Capability>,
    spec: PortSpec,
    /// The package's screen names (a notification's tap opens one).
    screens: Vec<String>,
}

impl CapabilityPort {
    /// `None` when the capability stays unmapped.
    pub fn new(native: Arc<dyn Capability>, screens: Vec<String>) -> Option<Self> {
        let spec = capability_spec(native.name())?;
        Some(CapabilityPort { native, spec, screens })
    }
}

impl Port for CapabilityPort {
    fn spec(&self) -> PortSpec {
        self.spec.clone()
    }
    fn call(&self, cx: &PortContext, op: &str, args: &Value) -> Result<Value, PortError> {
        let blobs = cx.blobs.ok_or_else(|| PortError::new(PortErrorCode::Unavailable, "no blob store"))?;
        // The core passes every param; the format 6 schemas want absent, not null.
        let args = match args {
            Value::Object(m) => Value::Object(m.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect()),
            other => other.clone(),
        };
        let bridge = BridgeContext { app: cx.app, screens: &self.screens, blobs };
        let (result, outcome) = bridge_call(&bridge, self.native.as_ref(), op, &args);
        let message = || result["content"][0]["text"].as_str().unwrap_or_default().to_string();
        match outcome {
            CallOutcome::Ok => Ok(result.get("structuredContent").cloned().unwrap_or(Value::Null)),
            CallOutcome::InvalidParams => Err(PortError::invalid(message())),
            CallOutcome::IsError => Err(PortError::failed(message())),
            CallOutcome::RpcError | CallOutcome::Unreachable | CallOutcome::Timeout => Err(PortError::transient(message())),
        }
    }
}
