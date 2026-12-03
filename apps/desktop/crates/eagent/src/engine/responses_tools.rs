//! Rewrite Codex Responses requests for servers that only implement plain
//! `function` tools and the basic input items (for example llama.cpp's
//! Responses endpoint), and restore Codex's shapes in their answers.
//!
//! What Codex sends that such servers reject or drop (#EXP-2317, #EXP-2337):
//! - `namespace` tools (MCP servers, code mode, subagents);
//! - since 0.160 its tools ride in an `additional_tools` INPUT item, not in
//!   `tools` (llama.cpp: "Cannot determine type of 'item'");
//! - `custom` (freeform) tools, e.g. code mode's `exec`, and their
//!   `custom_tool_call` / `custom_tool_call_output` history items;
//! - `agent_message` items (subagent mailboxes), reasoning items carrying
//!   only `encrypted_content`, and bookkeeping items (`compaction`,
//!   `tool_search_*`, …);
//! - the hosted `web_search` tool.
//!
//! The caller retains the returned map for the lifetime of a request/stream
//! and passes every response chunk through [`restore_response`].

use std::collections::{BTreeMap, HashSet};

use serde_json::{Map, Value, json};

/// One flattened tool: what Codex calls it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatTool {
    /// The namespace it lived in (`None` = a top-level tool).
    pub namespace: Option<String>,
    pub name: String,
    /// A freeform `custom` tool, sent to the backend as a function taking
    /// one string argument [`CUSTOM_INPUT`].
    pub custom: bool,
}

/// Mapping from backend-visible function names to Codex's tools.
pub type ToolNames = BTreeMap<String, FlatTool>;

/// The one argument a `custom` tool becomes.
pub const CUSTOM_INPUT: &str = "input";

/// Input item types every Responses server knows; anything else is converted
/// or dropped.
const PLAIN_ITEMS: [&str; 4] = ["message", "function_call", "function_call_output", "reasoning"];

/// Rewrite a request in place. Returns `None` for a malformed/non-object
/// request.
pub fn flatten_request(request: &mut Value) -> Option<ToolNames> {
    let object = request.as_object_mut()?;
    let mut names = ToolNames::new();
    let mut used = HashSet::new();

    // 1. Tools: `additional_tools` input items join `tools`.
    let mut tools: Vec<Value> = object.get_mut("tools").and_then(Value::as_array_mut).map(std::mem::take).unwrap_or_default();
    if let Some(input) = object.get_mut("input").and_then(Value::as_array_mut) {
        input.retain(|item| {
            if item.get("type").and_then(Value::as_str) != Some("additional_tools") {
                return true;
            }
            tools.extend(item.get("tools").and_then(Value::as_array).cloned().unwrap_or_default());
            false
        });
    }
    let had_tools = object.contains_key("tools") || !tools.is_empty();
    used.extend(
        tools
            .iter()
            .filter(|tool| tool.get("type").and_then(Value::as_str) == Some("function"))
            .filter_map(|tool| tool.get("name").and_then(Value::as_str).map(str::to_owned)),
    );
    let mut flattened = Vec::new();
    for tool in tools {
        match tool.get("type").and_then(Value::as_str) {
            Some("namespace") => {
                let Some(namespace) = tool.get("name").and_then(Value::as_str) else { continue };
                for child in tool.get("tools").and_then(Value::as_array).into_iter().flatten() {
                    if let Some(function) = as_function(child, Some(namespace), &mut names, &mut used) {
                        flattened.push(function);
                    }
                }
            }
            Some("custom") => {
                if let Some(function) = as_function(&tool, None, &mut names, &mut used) {
                    flattened.push(function);
                }
            }
            Some("web_search") => {} // Hosted: not served by these backends.
            _ => flattened.push(tool),
        }
    }
    for function in &mut flattened {
        declare_documented_fields(function);
    }
    if had_tools {
        object.insert("tools".into(), Value::Array(flattened));
    }

    // 2. History items.
    if let Some(input) = object.get_mut("input").and_then(Value::as_array_mut) {
        let items = std::mem::take(input);
        for item in items {
            if let Some(item) = plain_item(item, &mut names, &mut used) {
                input.push(item);
            }
        }
    }
    Some(names)
}

/// A tool definition as a plain function (recorded in `names`).
fn as_function(tool: &Value, namespace: Option<&str>, names: &mut ToolNames, used: &mut HashSet<String>) -> Option<Value> {
    let kind = tool.get("type").and_then(Value::as_str)?;
    let name = tool.get("name").and_then(Value::as_str)?;
    let custom = match kind {
        "function" => false,
        "custom" => true,
        _ => return None,
    };
    let flat = match namespace {
        Some(namespace) => flat_name(namespace, name, used),
        None => name.to_owned(),
    };
    used.insert(flat.clone());
    names.insert(flat.clone(), FlatTool { namespace: namespace.map(str::to_owned), name: name.to_owned(), custom });
    let mut function = tool.clone();
    function["name"] = Value::String(flat);
    if custom {
        let object = function.as_object_mut()?;
        let format = object.remove("format");
        object.insert("type".into(), json!("function"));
        let mut hint = "The tool's whole input as one string.".to_owned();
        if let Some(definition) = format.as_ref().and_then(|format| format.get("definition")).and_then(Value::as_str) {
            hint.push_str(&format!(" It must match this grammar:\n{definition}"));
        }
        object.insert(
            "parameters".into(),
            json!({"type": "object", "properties": {CUSTOM_INPUT: {"type": "string", "description": hint}}, "required": [CUSTOM_INPUT]}),
        );
    }
    Some(function)
}

/// An open-schema function (`additionalProperties` not `false`) whose
/// description documents its fields as `op = create{issueId, body?} | …`
/// (Exponential's MCP nouns declare only `op`) gets those fields declared,
/// untyped. Grammar-constrained backends (llama.cpp's tool-call parsers)
/// only let a model emit DECLARED arguments, so without this every call
/// arrives as `{"op": "create"}` and fails validation.
fn declare_documented_fields(function: &mut Value) {
    if function.get("type").and_then(Value::as_str) != Some("function") {
        return;
    }
    let fields = documented_fields(function.get("description").and_then(Value::as_str).unwrap_or_default());
    if fields.is_empty() {
        return;
    }
    let Some(parameters) = function.get_mut("parameters").and_then(Value::as_object_mut) else { return };
    if parameters.get("type").and_then(Value::as_str) != Some("object") || parameters.get("additionalProperties") == Some(&Value::Bool(false)) {
        return;
    }
    let properties = parameters.entry("properties").or_insert_with(|| json!({}));
    let Some(properties) = properties.as_object_mut() else { return };
    for field in fields {
        properties.entry(field).or_insert_with(|| json!({}));
    }
}

/// The field names of every `word{a, b?, c}` group in an `op = …` line.
fn documented_fields(description: &str) -> Vec<String> {
    let Some(start) = description.find("op = ") else { return Vec::new() };
    let text = &description[start..];
    let mut fields: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let named = rest[..open].chars().last().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        let Some(close) = rest[open..].find('}') else { break };
        if named {
            for field in rest[open + 1..open + close].split(',') {
                let field = field.trim().trim_end_matches('?');
                if !field.is_empty() && field.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !fields.iter().any(|seen| seen == field) {
                    fields.push(field.to_owned());
                }
            }
        }
        rest = &rest[open + close + 1..];
    }
    fields
}

/// The flattened name of Codex's `(namespace, name)`, recorded if new.
fn flat_of(namespace: Option<&str>, name: &str, custom: bool, names: &mut ToolNames, used: &mut HashSet<String>) -> String {
    if let Some((flat, _)) = names.iter().find(|(_, tool)| tool.namespace.as_deref() == namespace && tool.name == name) {
        return flat.clone();
    }
    let flat = match namespace {
        Some(namespace) => flat_name(namespace, name, used),
        None => name.to_owned(),
    };
    used.insert(flat.clone());
    names.insert(flat.clone(), FlatTool { namespace: namespace.map(str::to_owned), name: name.to_owned(), custom });
    flat
}

/// One history item as the plain items a basic server takes; `None` = drop.
fn plain_item(mut item: Value, names: &mut ToolNames, used: &mut HashSet<String>) -> Option<Value> {
    let kind = item.get("type").and_then(Value::as_str).unwrap_or("message").to_owned();
    match kind.as_str() {
        "function_call" => {
            let namespace = item.get("namespace").and_then(Value::as_str).map(str::to_owned);
            if let (Some(namespace), Some(name)) = (namespace, item.get("name").and_then(Value::as_str).map(str::to_owned)) {
                let flat = flat_of(Some(&namespace), &name, false, names, used);
                item["name"] = Value::String(flat);
                item.as_object_mut()?.remove("namespace");
            }
            Some(item)
        }
        "custom_tool_call" => {
            let object = item.as_object()?;
            let name = object.get("name").and_then(Value::as_str)?;
            let namespace = object.get("namespace").and_then(Value::as_str);
            let flat = flat_of(namespace, name, true, names, used);
            let input = object.get("input").and_then(Value::as_str).unwrap_or_default();
            let mut call = Map::new();
            call.insert("type".into(), json!("function_call"));
            for key in ["id", "status", "call_id"] {
                if let Some(value) = object.get(key) {
                    call.insert(key.into(), value.clone());
                }
            }
            call.insert("name".into(), json!(flat));
            call.insert("arguments".into(), json!(json!({CUSTOM_INPUT: input}).to_string()));
            Some(Value::Object(call))
        }
        "custom_tool_call_output" => {
            let object = item.as_object()?;
            Some(json!({"type": "function_call_output", "call_id": object.get("call_id")?, "output": object.get("output").cloned().unwrap_or(json!(""))}))
        }
        // A subagent's mailbox message: a user turn naming its author.
        "agent_message" => {
            let object = item.as_object()?;
            let author = object.get("author").and_then(Value::as_str).unwrap_or("agent");
            let text: Vec<&str> = object
                .get("content")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect();
            Some(json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": format!("[message from {author}]\n{}", text.join("\n"))}]}))
        }
        "reasoning" => {
            // Only readable reasoning goes back; an encrypted blob means
            // nothing to another server.
            let has_content = item.get("content").and_then(Value::as_array).is_some_and(|content| !content.is_empty());
            has_content.then_some(item)
        }
        kind if PLAIN_ITEMS.contains(&kind) => Some(item),
        _ => None,
    }
}

/// Restore flattened calls in a final response or any Responses SSE event
/// (including `response.output_item.added` and `.done`): the original
/// `namespace` + `name`, and a `custom_tool_call` for a freeform tool.
pub fn restore_response(response: &mut Value, names: &ToolNames) {
    fn visit(value: &mut Value, names: &ToolNames) {
        match value {
            Value::Object(object) => {
                if object.get("type").and_then(Value::as_str) == Some("function_call") {
                    if let Some(tool) = object.get("name").and_then(Value::as_str).and_then(|name| names.get(name)) {
                        object.insert("name".into(), json!(tool.name));
                        if let Some(namespace) = &tool.namespace {
                            object.insert("namespace".into(), json!(namespace));
                        }
                        if tool.custom {
                            let arguments = object.remove("arguments");
                            let input = arguments
                                .as_ref()
                                .and_then(Value::as_str)
                                .map(|raw| match serde_json::from_str::<Value>(raw) {
                                    Ok(Value::Object(parsed)) => parsed.get(CUSTOM_INPUT).and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| raw.to_owned()),
                                    _ => raw.to_owned(),
                                })
                                .unwrap_or_default();
                            object.insert("type".into(), json!("custom_tool_call"));
                            object.insert("input".into(), json!(input));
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

    fn tool(namespace: &str, name: &str) -> FlatTool {
        FlatTool { namespace: Some(namespace.into()), name: name.into(), custom: false }
    }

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
        assert_eq!(names["mcp__demo__issue_get"], tool("mcp__demo", "issue_get"));
    }

    #[test]
    fn rewrites_prior_namespaced_calls_even_without_current_tools() {
        let mut request = json!({
            "input": [{"type":"function_call", "namespace":"mcp__demo", "name":"issue_get", "call_id":"c1"}]
        });
        let names = flatten_request(&mut request).unwrap();
        assert_eq!(request["input"][0]["name"], "mcp__demo__issue_get");
        assert!(request["input"][0].get("namespace").is_none());
        assert_eq!(names["mcp__demo__issue_get"], tool("mcp__demo", "issue_get"));
        assert!(request.get("tools").is_none());
    }

    #[test]
    fn restores_final_and_streamed_function_calls_and_bounds_names() {
        let mut request = json!({"tools":[{"type":"namespace", "name":"mcp__very_long_namespace_name_😀", "tools":[{"type":"function", "name":"a_very_long_tool_name_that_makes_the_total_tool_name_far_too_long_for_the_responses_api"}]}]});
        let names = flatten_request(&mut request).unwrap();
        let (flat, original) = names.iter().next().unwrap();
        assert!(flat.len() <= 64);
        assert!(valid_name(flat));
        let mut response = json!({"type":"response.output_item.done", "item":{"type":"function_call", "name":flat, "call_id":"c1"}});
        restore_response(&mut response, &names);
        assert_eq!(response["item"]["name"], json!(original.name));
        assert_eq!(response["item"]["namespace"], json!(original.namespace));
    }

    /// #EXP-2337: codex 0.160 sends its tools as an `additional_tools` input
    /// item, code mode's `exec` among them as a freeform `custom` tool.
    #[test]
    fn hoists_additional_tools_and_turns_custom_tools_into_functions() {
        let mut request = json!({
            "input": [
                {"type":"additional_tools", "role":"developer", "tools":[
                    {"type":"namespace", "name":"functions", "tools":[
                        {"type":"custom", "name":"exec", "description":"Run JS", "format":{"type":"grammar", "syntax":"lark", "definition":"start: /.+/"}},
                        {"type":"function", "name":"wait", "parameters":{"type":"object"}}
                    ]}
                ]},
                {"type":"message", "role":"user", "content":[{"type":"input_text", "text":"hi"}]}
            ]
        });
        let names = flatten_request(&mut request).unwrap();
        let tools = request["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0]["type"], "function");
        assert_eq!(tools[0]["name"], "functions__exec");
        assert!(tools[0].get("format").is_none());
        assert_eq!(tools[0]["parameters"]["required"], json!(["input"]));
        assert!(tools[0]["parameters"]["properties"]["input"]["description"].as_str().unwrap().contains("start: /.+/"));
        assert_eq!(request["input"].as_array().unwrap().len(), 1);
        assert!(names["functions__exec"].custom);

        let mut response = json!({"output":[{"type":"function_call", "name":"functions__exec", "call_id":"c1", "arguments":"{\"input\":\"return 1\"}"}]});
        restore_response(&mut response, &names);
        assert_eq!(response["output"][0], json!({"type":"custom_tool_call", "name":"exec", "namespace":"functions", "call_id":"c1", "input":"return 1"}));
    }

    /// #EXP-2337: llama.cpp only lets the model emit declared arguments.
    #[test]
    fn declares_the_fields_an_op_line_documents() {
        let mut request = json!({"tools": [
            {"type":"namespace", "name":"mcp__exponential", "tools":[{"type":"function", "name":"exponential_comments_write",
                "description":"Issue comments. op = create{issueId, body, attachmentIds?, parentId?} | update{id, body} | delete{id}",
                "parameters":{"type":"object", "properties":{"op":{"type":"string", "enum":["create","update","delete"]}}, "required":["op"], "additionalProperties":{}}}]},
            {"type":"function", "name":"closed", "description":"op = get{id}", "parameters":{"type":"object", "properties":{}, "additionalProperties":false}},
            {"type":"function", "name":"plain", "description":"A tool {not an op line}", "parameters":{"type":"object", "properties":{}}}
        ]});
        flatten_request(&mut request).unwrap();
        let properties = request["tools"][0]["parameters"]["properties"].as_object().unwrap();
        let keys: Vec<&str> = properties.keys().map(String::as_str).collect();
        for key in ["op", "issueId", "body", "attachmentIds", "parentId", "id"] {
            assert!(keys.contains(&key), "{keys:?}");
        }
        assert_eq!(properties["body"], json!({}));
        assert_eq!(properties["op"]["enum"], json!(["create","update","delete"]));
        assert_eq!(request["tools"][1]["parameters"]["properties"], json!({}));
        assert_eq!(request["tools"][2]["parameters"]["properties"], json!({}));
    }

    #[test]
    fn rewrites_custom_calls_agent_messages_and_drops_what_basic_servers_reject() {
        let mut request = json!({
            "input": [
                {"type":"custom_tool_call", "call_id":"c1", "name":"exec", "namespace":"functions", "input":"return 1", "status":"completed"},
                {"type":"custom_tool_call_output", "call_id":"c1", "name":"exec", "output":"1"},
                {"type":"agent_message", "author":"/root/worker", "recipient":"/root", "content":[{"type":"input_text", "text":"391"}]},
                {"type":"reasoning", "summary":[], "encrypted_content":"opaque"},
                {"type":"reasoning", "summary":[], "content":[{"type":"reasoning_text", "text":"think"}]},
                {"type":"compaction", "encrypted_content":"opaque"},
                {"type":"tool_search_call", "call_id":"t1"}
            ]
        });
        let names = flatten_request(&mut request).unwrap();
        let input = request["input"].as_array().unwrap();
        assert_eq!(input.len(), 4, "{input:?}");
        assert_eq!(input[0], json!({"type":"function_call", "call_id":"c1", "status":"completed", "name":"functions__exec", "arguments":"{\"input\":\"return 1\"}"}));
        assert_eq!(input[1], json!({"type":"function_call_output", "call_id":"c1", "output":"1"}));
        assert_eq!(input[2]["role"], "user");
        assert!(input[2]["content"][0]["text"].as_str().unwrap().contains("391"));
        assert_eq!(input[3]["content"][0]["text"], "think");
        assert!(names["functions__exec"].custom);
    }
}
