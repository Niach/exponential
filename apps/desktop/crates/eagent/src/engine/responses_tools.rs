//! Flatten Codex namespace tools for Responses servers that only implement
//! ordinary function tools (for example llama.cpp's Responses endpoint).
//!
//! The caller retains the returned map for the lifetime of a request/stream
//! and passes every response chunk through [`restore_response`].

use std::collections::{BTreeMap, HashSet};

use serde_json::{Value, json};

/// Mapping from backend-visible function names to the Codex namespace/name.
pub type ToolNames = BTreeMap<String, (String, String)>;

/// Rewrite namespace definitions and previous namespaced calls in a request.
/// Hosted tools unsupported by local backends are removed. Returns `None` for
/// malformed/non-object requests.
pub fn flatten_request(request: &mut Value) -> Option<ToolNames> {
    let object = request.as_object_mut()?;
    let mut names = ToolNames::new();
    let mut used = HashSet::new();
    if let Some(tools) = object.get_mut("tools").and_then(Value::as_array_mut) {
        used.extend(
            tools
                .iter()
                .filter(|tool| tool.get("type").and_then(Value::as_str) == Some("function"))
                .filter_map(|tool| tool.get("name").and_then(Value::as_str).map(str::to_owned)),
        );

        let mut flattened = Vec::new();
        for tool in std::mem::take(tools) {
            match tool.get("type").and_then(Value::as_str) {
                Some("namespace") => {
                    let Some(namespace) = tool.get("name").and_then(Value::as_str) else { continue };
                    let Some(children) = tool.get("tools").and_then(Value::as_array) else { continue };
                    for child in children {
                        if child.get("type").and_then(Value::as_str) != Some("function") { continue; }
                        let Some(name) = child.get("name").and_then(Value::as_str) else { continue };
                        let flat = flat_name(namespace, name, &used);
                        used.insert(flat.clone());
                        names.insert(flat.clone(), (namespace.to_owned(), name.to_owned()));
                        let mut child = child.clone();
                        child["name"] = Value::String(flat);
                        flattened.push(child);
                    }
                }
                Some("web_search") => {} // Not implemented by local Responses servers.
                _ => flattened.push(tool),
            }
        }
        *tools = flattened;
    }

    if let Some(input) = object.get_mut("input").and_then(Value::as_array_mut) {
        for item in input {
            if item.get("type").and_then(Value::as_str) != Some("function_call") { continue; }
            let (Some(namespace), Some(name)) = (
                item.get("namespace").and_then(Value::as_str),
                item.get("name").and_then(Value::as_str),
            ) else { continue };
            let flat = names.iter().find_map(|(flat, pair)| {
                (pair.0 == namespace && pair.1 == name).then(|| flat.clone())
            }).unwrap_or_else(|| {
                let flat = flat_name(namespace, name, &used);
                used.insert(flat.clone());
                names.insert(flat.clone(), (namespace.to_owned(), name.to_owned()));
                flat
            });
            item["name"] = Value::String(flat);
            item.as_object_mut()?.remove("namespace");
        }
    }
    Some(names)
}

/// Restore flattened function calls in a final response or any Responses SSE
/// event (including `response.output_item.added` and `.done`).
pub fn restore_response(response: &mut Value, names: &ToolNames) {
    fn visit(value: &mut Value, names: &ToolNames) {
        match value {
            Value::Object(object) => {
                if object.get("type").and_then(Value::as_str) == Some("function_call") {
                    if let Some(name) = object.get("name").and_then(Value::as_str) {
                        if let Some((namespace, original)) = names.get(name) {
                            object.insert("name".into(), json!(original));
                            object.insert("namespace".into(), json!(namespace));
                        }
                    }
                }
                for child in object.values_mut() { visit(child, names); }
            }
            Value::Array(values) => for child in values { visit(child, names); },
            _ => {}
        }
    }
    visit(response, names);
}

fn flat_name(namespace: &str, name: &str, used: &HashSet<String>) -> String {
    let joined = format!("{namespace}__{name}");
    if valid_name(&joined) && !used.contains(&joined) { return joined; }

    // Hash the full UTF-8 input to disambiguate truncation and invalid chars.
    let hash = stable_hash(joined.as_bytes());
    let suffix = format!("_{hash:016x}");
    let prefix: String = joined.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).take(64 - suffix.len()).collect();
    let mut candidate = format!("{prefix}{suffix}");
    let mut counter = 0u32;
    while used.contains(&candidate) {
        counter += 1;
        let tail = format!("_{hash:016x}_{counter}");
        let prefix: String = joined.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).take(64 - tail.len()).collect();
        candidate = format!("{prefix}{tail}");
    }
    candidate
}

fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

fn stable_hash(bytes: &[u8]) -> u64 {
    // FNV-1a is stable across processes and Rust releases.
    bytes.iter().fold(0xcbf29ce484222325u64, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flattens_namespaces_and_drops_unsupported_hosted_tools() {
        let mut request = json!({
            "input": [{"type":"function_call", "namespace":"mcp__demo", "name":"issue_get", "call_id":"c1"}],
            "tools": [
                {"type":"namespace", "name":"mcp__demo", "tools":[{"type":"function", "name":"issue_get", "parameters":{"type":"object"}}]},
                {"type":"web_search"},
                {"type":"function", "name":"exec_command"}
            ]
        });
        let names = flatten_request(&mut request).unwrap();
        assert_eq!(request["tools"][0]["name"], "mcp__demo__issue_get");
        assert_eq!(request["tools"][1]["name"], "exec_command");
        assert_eq!(request["tools"].as_array().unwrap().len(), 2);
        assert_eq!(request["input"][0]["name"], "mcp__demo__issue_get");
        assert!(request["input"][0].get("namespace").is_none());
        assert_eq!(names["mcp__demo__issue_get"], ("mcp__demo".into(), "issue_get".into()));
    }

    #[test]
    fn rewrites_prior_namespaced_calls_even_without_current_tools() {
        let mut request = json!({
            "input": [{"type":"function_call", "namespace":"mcp__demo", "name":"issue_get", "call_id":"c1"}]
        });
        let names = flatten_request(&mut request).unwrap();
        assert_eq!(request["input"][0]["name"], "mcp__demo__issue_get");
        assert!(request["input"][0].get("namespace").is_none());
        assert_eq!(names["mcp__demo__issue_get"], ("mcp__demo".into(), "issue_get".into()));
    }

    #[test]
    fn restores_final_and_streamed_function_calls_and_bounds_names() {
        let mut request = json!({"tools":[{"type":"namespace", "name":"mcp__very_long_namespace_name_😀", "tools":[{"type":"function", "name":"a_very_long_tool_name_that_makes_the_total_tool_name_far_too_long_for_the_responses_api"}]}]});
        let names = flatten_request(&mut request).unwrap();
        let (flat, (namespace, original)) = names.iter().next().unwrap();
        assert!(flat.len() <= 64);
        assert!(valid_name(flat));
        let mut response = json!({"type":"response.output_item.done", "item":{"type":"function_call", "name":flat, "call_id":"c1"}});
        restore_response(&mut response, &names);
        assert_eq!(response["item"]["name"], json!(original));
        assert_eq!(response["item"]["namespace"], json!(namespace));
    }
}
