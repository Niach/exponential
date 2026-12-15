//! What one call may use.

use serde::{Deserialize, Serialize};

/// The limits of one call. The defaults are `host-api.json`'s `limits`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// Rhai operations (roughly: expressions evaluated).
    pub max_operations: u64,
    /// Nested function calls.
    pub max_call_depth: usize,
    /// Nesting of expressions (and of statements in functions).
    pub max_expr_depth: usize,
    /// Bytes in one string.
    pub max_string_bytes: usize,
    /// Items in one array.
    pub max_array_len: usize,
    /// Entries in one map.
    pub max_map_len: usize,
    /// Wall-clock time of the call, host calls included.
    pub timeout_ms: u64,
    /// Resident memory of the worker process.
    pub max_memory_mb: u64,
    /// Host function calls in one call.
    pub max_host_calls: u64,
    /// Bytes of one response body.
    pub max_http_body_bytes: usize,
    /// Bytes of one file.
    pub max_file_bytes: usize,
    /// Steps a call's trace keeps (then one step says how many it dropped).
    pub max_trace_steps: usize,
    /// Port calls of an instance that may still hang after their call ended
    /// (each holds a thread); then the instance refuses calls.
    pub max_hung_port_calls: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_operations: 10_000_000,
            max_call_depth: 32,
            max_expr_depth: 64,
            max_string_bytes: 8 << 20,
            max_array_len: 100_000,
            max_map_len: 10_000,
            timeout_ms: 30_000,
            max_memory_mb: 256,
            max_host_calls: 1000,
            max_http_body_bytes: 8 << 20,
            max_file_bytes: 8 << 20,
            max_trace_steps: 256,
            max_hung_port_calls: 8,
        }
    }
}
