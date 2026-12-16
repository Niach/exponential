//! The worker protocol: JSON-RPC 2.0, one message per line over stdio.
//!
//! 1. The host sends `run` (id 0) with a [`Job`].
//! 2. While the script runs, the worker sends a request per host function
//!    call (ids from 1; method = the function, params = its arguments as
//!    JSON) and waits for the answer; `log` is a notification.
//! 3. The worker answers `run` with a [`Done`], or an error whose `data` is
//!    a [`crate::Failure`].
//!
//! Host errors travel as JSON-RPC errors with code [`HOST_ERROR`] and the
//! [`crate::HostError`] as `data`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Limits;

/// The JSON-RPC error code of a host error.
pub const HOST_ERROR: i64 = -32000;
/// The JSON-RPC error code of a failed run.
pub const RUN_FAILED: i64 = -32001;
/// The id of the `run` request.
pub const RUN_ID: u64 = 0;
/// The longest line either side accepts.
pub const MAX_LINE: usize = 16 << 20;

/// One JSON-RPC message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub jsonrpc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

/// A JSON-RPC error.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl Message {
    fn empty(id: Option<u64>) -> Self {
        Self { jsonrpc: "2.0".into(), id, method: None, params: None, result: None, error: None }
    }

    pub fn request(id: u64, method: &str, params: Value) -> Self {
        Self { method: Some(method.into()), params: Some(params), ..Self::empty(Some(id)) }
    }

    pub fn notification(method: &str, params: Value) -> Self {
        Self { method: Some(method.into()), params: Some(params), ..Self::empty(None) }
    }

    pub fn ok(id: u64, result: Value) -> Self {
        Self { result: Some(result), ..Self::empty(Some(id)) }
    }

    pub fn err(id: u64, code: i64, message: String, data: Option<Value>) -> Self {
        Self { error: Some(RpcError { code, message, data }), ..Self::empty(Some(id)) }
    }

    /// The message as one line (with the newline).
    pub fn line(&self) -> String {
        let mut s = serde_json::to_string(self).unwrap_or_default();
        s.push('\n');
        s
    }
}

/// What the worker runs: one op.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// The entry script's source.
    pub script: String,
    /// Its asset path, for error positions.
    pub entry: String,
    /// The op = the fn to call.
    pub function: String,
    /// Its arguments, in the op's param order, checked by the host.
    pub args: Vec<Value>,
    /// The path slots `path_slot()` may hand out (declared, granted, bound).
    pub files: Vec<String>,
    /// The secret slots `secret()` may hand out (declared, granted).
    pub secrets: Vec<String>,
    /// The locators `locator()` may hand out (declared, the ui port granted).
    #[serde(default)]
    pub locators: Vec<JobLocator>,
    pub limits: Limits,
}

/// A locator a script may name, with the params it takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobLocator {
    pub name: String,
    /// Sorted.
    pub params: Vec<String>,
}

/// A finished call, as the worker reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Done {
    /// What the fn returned.
    pub value: Value,
    /// Operations used.
    pub operations: u64,
}
