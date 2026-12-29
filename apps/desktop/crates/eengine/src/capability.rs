//! A host's native tool providers (photos, files, share, …), which an app
//! reaches through its `device.<capability>` ports (device-ports.json).

use serde_json::Value;

use crate::providers::Failure;

/// A native tool provider with every native tool of its capability
/// (device-ports.json `tools`; one it cannot serve answers isError
/// `unavailable`). The Engine's bridge ([`crate::tools`]) validates the app's
/// arguments, maps them to the native ones and checks the native's result
/// against the tool's `nativeOutputSchema`.
pub trait Capability: Send + Sync {
    /// The name it is mounted under (`photos`).
    fn name(&self) -> &str;
    /// Its own tool objects, informational only.
    fn tools(&self) -> Vec<Value>;
    /// One call with the NATIVE arguments; `Ok` = an MCP call result
    /// (`structuredContent` per `nativeOutputSchema`, or `isError`).
    fn call(&self, tool: &str, arguments: &Value) -> Result<Value, Failure>;
}
