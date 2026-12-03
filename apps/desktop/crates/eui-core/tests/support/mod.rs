//! Shared by `host_fixtures.rs` and `conformance.rs`: the host fixtures
//! replayed case by case (the structure of `src/host/host.test.ts`), each case
//! a name and `Err(first difference)` on failure.

#![allow(dead_code)]

pub mod round2;

use eui_core::host::{
    client_capabilities, combine_decisions, decide_function, decide_url, media_request, messages_from_mcp_result, parse_source,
    source_with_params, supported_catalog_ids, validate_package, validate_record, Decoded, FunctionDecision, FunctionPolicy, HostRouter, JsonlDecoder, MediaOptions, SseDecoder, UrlPolicy,
};
use eui_core::json;
use serde_json::{json, Value};

pub const PKG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/exponential-ui");

pub fn read(rel: &str) -> Value {
    let path = format!("{PKG}/{rel}");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

pub fn fixture(name: &str) -> Value {
    read(&format!("fixtures/{name}"))
}

/// The first path where two documents differ, or `None`.
pub fn first_diff(a: &Value, b: &Value, at: &str) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            for k in keys {
                match (x.get(k), y.get(k)) {
                    (Some(xv), Some(yv)) => {
                        if let Some(d) = first_diff(xv, yv, &format!("{at}.{k}")) {
                            return Some(d);
                        }
                    }
                    (xv, yv) => {
                        let show = |v: Option<&Value>| v.map(|v| v.to_string()).unwrap_or_else(|| "(absent)".into());
                        return Some(format!("{at}.{k}: got {} / expected {}", show(xv), show(yv)));
                    }
                }
            }
            None
        }
        (Value::Array(x), Value::Array(y)) => {
            for (i, (xv, yv)) in x.iter().zip(y).enumerate() {
                if let Some(d) = first_diff(xv, yv, &format!("{at}[{i}]")) {
                    return Some(d);
                }
            }
            (x.len() != y.len()).then(|| format!("{at}: got {} items / expected {}", x.len(), y.len()))
        }
        _ => (!json::equal(a, b)).then(|| format!("{at}: got {a} / expected {b}")),
    }
}

pub fn same(got: &Value, expected: &Value) -> Result<(), String> {
    if json::equal(got, expected) {
        Ok(())
    } else {
        Err(first_diff(got, expected, "$").unwrap_or_else(|| "differs".into()))
    }
}

fn to_value<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("serializable")
}

pub type Case = (String, Result<(), String>);

pub trait Decoder {
    fn push_chunk(&mut self, chunk: &str) -> Decoded;
    fn finish(&mut self) -> Decoded;
}

impl Decoder for JsonlDecoder {
    fn push_chunk(&mut self, chunk: &str) -> Decoded {
        self.push(chunk)
    }
    fn finish(&mut self) -> Decoded {
        self.end()
    }
}

impl Decoder for SseDecoder {
    fn push_chunk(&mut self, chunk: &str) -> Decoded {
        self.push(chunk)
    }
    fn finish(&mut self) -> Decoded {
        self.end()
    }
}

/// Every chunk through ONE decoder, then `end`.
pub fn feed(d: &mut dyn Decoder, chunks: &[Value]) -> Decoded {
    let mut out = Decoded::default();
    for c in chunks {
        out.extend(d.push_chunk(c.as_str().expect("chunk")));
    }
    out.extend(d.finish());
    out
}

fn list<'a>(f: &'a Value, key: &str) -> &'a Vec<Value> {
    f[key].as_array().unwrap_or_else(|| panic!("{key}"))
}

/// Suite `a2ui10`: `a2ui10-messages.json` (the wire, §1–§2, §5.2, §6.9, §13).
pub fn a2ui10_cases() -> Vec<Case> {
    use eui_core::host::{action_message_with, error_message_to, ErrorTarget, RouteOptions};
    let f = fixture("a2ui10-messages.json");
    let names = |v: &Value| -> Vec<String> { v.as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect()).unwrap_or_default() };
    let mut out: Vec<Case> = Vec::new();
    for c in list(&f, "ids") {
        let id = c["id"].as_str().unwrap();
        let got = json!({"identifier": eui_core::ident::is_identifier(id), "mangle": eui_core::ident::mangle(id)});
        out.push((format!("id {id}"), same(&got, &c["expected"])));
    }
    for flow in list(&f, "flows") {
        let mut router = HostRouter::new(&names(&flow["extensionIds"]));
        for id in names(&flow["inlineCatalogs"]) {
            router.register_inline_catalog(&id);
        }
        for id in names(&flow["packages"]) {
            router.install_package(&f["packages"][&id]);
        }
        let mut result = Ok(());
        for s in list(flow, "steps") {
            let options = RouteOptions { trusted: s["trusted"] == json!(true) };
            let got = Value::Array(router.route(&s["message"], options));
            result = result.and_then(|()| same(&got, &s["expected"]));
        }
        out.push((format!("flow: {}", flow["name"].as_str().unwrap()), result));
    }
    for c in list(&f, "errors") {
        let target = match c["target"].get("functionCallId").and_then(Value::as_str) {
            Some(id) => ErrorTarget::FunctionCall(id),
            None => ErrorTarget::Surface(c["target"]["surfaceId"].as_str().unwrap()),
        };
        let got = error_message_to(c["code"].as_str().unwrap(), target, c["message"].as_str().unwrap(), c.get("path").and_then(Value::as_str));
        out.push((format!("error: {}", c["name"].as_str().unwrap()), same(&got, &c["expected"])));
    }
    for c in list(&f, "actions") {
        let i = &c["input"];
        let s = |k: &str| i[k].as_str().unwrap();
        let got = action_message_with(s("surfaceId"), s("sourceComponentId"), s("name"), i["context"].clone(), i.get("payload").cloned(), s("timestamp"), i.get("userMessage").and_then(Value::as_str));
        out.push((format!("action: {}", c["name"].as_str().unwrap()), same(&got, &c["expected"])));
    }
    for c in list(&f, "rendererCalls") {
        let available: Option<Vec<String>> = c.get("available").map(names);
        let got = eui_core::host::answer_renderer_call(&c["op"], c.get("data").unwrap_or(&json!({})), available.as_deref());
        out.push((format!("rendererCall: {}", c["name"].as_str().unwrap()), same(&got, &c["expected"])));
    }
    for c in list(&f, "mint") {
        let mut r = HostRouter::new::<&str>(&[]);
        let mut result = Ok(());
        for s in list(c, "steps") {
            let names = |ops: Vec<Value>| Value::Array(ops.iter().map(|o| o["op"].clone()).collect());
            let got = if let Some(id) = s.get("create") {
                names(r.route(&json!({"version": "1.0", "createSurface": {"surfaceId": id, "catalogId": eui_core::CORE_CATALOG_ID}}), RouteOptions::default()))
            } else if let Some(id) = s.get("delete") {
                names(r.route(&json!({"version": "1.0", "deleteSurface": {"surfaceId": id}}), RouteOptions::default()))
            } else {
                json!(r.mint_surface_id(s["mint"].as_str().unwrap()))
            };
            result = result.and_then(|()| same(&got, &s["expected"]));
        }
        out.push((format!("mint: {}", c["name"].as_str().unwrap()), result));
    }
    for c in list(&f, "cards") {
        let got = match eui_core::reducer::card_v10(&c["input"]) {
            Err(error) => json!({"error": error}),
            Ok(card) => {
                let root: eui_core::NestedNode = serde_json::from_value(card["root"].clone()).unwrap();
                let r = eui_core::reducer::reduce_nested(&root, &eui_core::reducer::ReduceOptions::new(eui_core::CORE_CATALOG_ID));
                json!({"card": card, "problems": eui_core::reducer::card_problems(&card["root"]), "issues": r.issues, "root": r.root})
            }
        };
        out.push((format!("card: {}", c["name"].as_str().unwrap()), same(&got, &c["expected"])));
    }
    out
}

/// `host-transport.json`: jsonl, sse, mcp, mcpAction.
pub fn transport_cases() -> Vec<Case> {
    let f = fixture("host-transport.json");
    let mut out = Vec::new();
    for c in list(&f, "jsonl") {
        let got = feed(&mut JsonlDecoder::new(), list(c, "chunks"));
        out.push((format!("jsonl: {}", c["name"].as_str().unwrap()), same(&to_value(&got), &c["expected"])));
    }
    for c in list(&f, "sse") {
        let got = feed(&mut SseDecoder::new(), list(c, "chunks"));
        out.push((format!("sse: {}", c["name"].as_str().unwrap()), same(&to_value(&got), &c["expected"])));
    }
    for c in list(&f, "mcp") {
        out.push((format!("mcp: {}", c["name"].as_str().unwrap()), same(&to_value(&messages_from_mcp_result(&c["result"])), &c["expected"])));
    }
    for c in list(&f, "mcpAction") {
        let got = eui_core::host::mcp_action_call_with(&c["message"], c.get("tool").and_then(Value::as_str), c.get("metadata"));
        out.push((format!("mcpAction: {}", c["name"].as_str().unwrap()), same(&got, &c["expected"])));
    }
    out
}

/// Suite `host-express` (#AXC-12): `host-transport.json` `express*`. Needs
/// eui-core `express`; built without it every case fails, naming the feature.
pub fn express_cases() -> Vec<Case> {
    let f = fixture("host-transport.json");
    let keys = ["express", "expressOpen", "expressSse", "expressWs", "expressMcp", "expressContentTypes", "expressCapabilities"];
    let mut out = Vec::new();
    for key in keys {
        for c in list(&f, key) {
            out.push((format!("{key}: {}", c["name"].as_str().unwrap()), express_case(key, c)));
        }
    }
    out
}

#[cfg(not(feature = "express"))]
fn express_case(_key: &str, _c: &Value) -> Result<(), String> {
    Err("eui-core built without the `express` feature (cargo test --features express)".into())
}

#[cfg(feature = "express")]
fn express_case(key: &str, c: &Value) -> Result<(), String> {
    use eui_core::host::{inference_format_of, messages_from_mcp_result_with, renderer_capabilities_with, ExpressDecoder, FrameDecoder};
    let strs = |v: &Value| -> Vec<String> { v.as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect()).unwrap_or_default() };
    let run = |mut push: Box<dyn FnMut(&str) -> Decoded + '_>, chunks: Vec<String>| -> Decoded {
        let mut out = Decoded::default();
        for ch in &chunks {
            out.extend(push(ch));
        }
        out
    };
    let got = match key {
        // #VAPP-300: the open block after every push, then after end().
        "expressOpen" => {
            let chunks = strs(&c["chunks"]);
            let sid = c["surfaceId"].as_str();
            let opens: Vec<Value> = match c["decoder"].as_str() {
                Some("sse") => {
                    let mut d = SseDecoder::with_surface(sid);
                    chunks.iter().map(|ch| d.push(ch)).collect::<Vec<_>>().into_iter().chain(std::iter::once(d.end())).map(|o| json!(o.open)).collect()
                }
                Some("ws") => {
                    let mut d = FrameDecoder::new(sid);
                    chunks.iter().map(|ch| d.push(ch)).collect::<Vec<_>>().into_iter().chain(std::iter::once(d.end())).map(|o| json!(o.open)).collect()
                }
                _ => {
                    let mut d = ExpressDecoder::new(c["wrapped"].as_bool().unwrap_or(false), sid.unwrap_or("main"));
                    chunks.iter().map(|ch| d.push(ch)).collect::<Vec<_>>().into_iter().chain(std::iter::once(d.end())).map(|o| json!(o.open)).collect()
                }
            };
            Value::Array(opens)
        }
        "express" => {
            let mut d = ExpressDecoder::new(c["wrapped"].as_bool().unwrap_or(false), c["surfaceId"].as_str().unwrap_or("main"));
            let mut out = run(Box::new(|s| d.push(s)), strs(&c["chunks"]));
            out.extend(d.end());
            out.to_json()
        }
        "expressSse" => {
            let mut d = SseDecoder::with_surface(c["surfaceId"].as_str());
            let mut out = run(Box::new(|s| d.push(s)), strs(&c["chunks"]));
            out.extend(d.end());
            out.to_json()
        }
        "expressWs" => {
            let mut d = FrameDecoder::new(c["surfaceId"].as_str());
            let mut out = run(Box::new(|s| d.push(s)), strs(&c["frames"]));
            out.extend(d.end());
            out.to_json()
        }
        "expressMcp" => messages_from_mcp_result_with(&c["result"], c["surfaceId"].as_str()).to_json(),
        "expressContentTypes" => serde_json::json!(inference_format_of(c["contentType"].as_str().unwrap_or_default())),
        _ => {
            let ids = strs(&c["extensionIds"]);
            let formats = c.get("inferenceFormats").map(strs);
            let formats: Option<Vec<&str>> = formats.as_ref().map(|f| f.iter().map(String::as_str).collect());
            renderer_capabilities_with(&ids, None, formats.as_deref())
        }
    };
    same(&got, &c["expected"])
}

fn decision(v: &Value) -> FunctionDecision {
    FunctionDecision::parse(v.as_str().expect("decision")).expect("a decision")
}

/// `host-policy.json`: functions, combine, urls, media, sources, negotiation.
pub fn policy_cases() -> Vec<Case> {
    let f = fixture("host-policy.json");
    let mut out = Vec::new();
    for c in list(&f, "functions") {
        let policy: Option<FunctionPolicy> = c.get("policy").map(|p| serde_json::from_value(p.clone()).expect("policy"));
        let got = decide_function(policy.as_ref(), c["fn"].as_str().unwrap(), c["registered"].as_bool().unwrap());
        out.push((format!("function: {}", c["name"].as_str().unwrap()), same(&Value::from(got.as_str()), &c["expected"])));
    }
    for c in list(&f, "combine") {
        let got = combine_decisions(decision(&c["a"]), decision(&c["b"]));
        out.push((format!("combine: {} + {}", c["a"].as_str().unwrap(), c["b"].as_str().unwrap()), same(&Value::from(got.as_str()), &c["expected"])));
    }
    for c in list(&f, "urls") {
        let policy: Option<UrlPolicy> = c.get("policy").map(|p| serde_json::from_value(p.clone()).expect("url policy"));
        let got = decide_url(policy.as_ref(), c["url"].as_str().unwrap());
        out.push((format!("url: {}", c["name"].as_str().unwrap()), same(&to_value(&got), &c["expected"])));
    }
    for c in list(&f, "media") {
        let options: MediaOptions = serde_json::from_value(c["options"].clone()).expect("media options");
        let got = media_request(c["url"].as_str().unwrap(), &options);
        out.push((format!("media: {}", c["name"].as_str().unwrap()), same(&to_value(&got), &c["expected"])));
    }
    for c in list(&f, "sources") {
        let uri = c["uri"].as_str().unwrap();
        out.push((format!("source: {uri}"), same(&to_value(&parse_source(uri)), &c["expected"])));
    }
    for c in list(&f, "sourceParams") {
        let got = source_with_params(c["source"].as_str().unwrap(), c.get("params"));
        out.push((format!("sourceParams: {}", c["expected"].as_str().unwrap_or("")), same(&Value::String(got), &c["expected"])));
    }
    for c in list(&f, "negotiation") {
        let ids: Vec<String> = serde_json::from_value(c["extensionIds"].clone()).unwrap();
        let result = same(&to_value(&supported_catalog_ids(&ids)), &c["expected"]["supportedCatalogIds"])
            .and_then(|_| same(&client_capabilities(&ids), &c["expected"]["rendererCapabilities"]));
        out.push((format!("negotiation: {} extension ids", ids.len()), result));
    }
    out
}

/// VAPP-221: `host-router.json` `attachments` = record_attachment_ids (TS +
/// Rust only; not a conformance suite case).
pub fn router_attachment_cases() -> Vec<Case> {
    let f = fixture("host-router.json");
    let packages = &f["packages"];
    list(&f, "attachments")
        .iter()
        .map(|c| {
            let schema = &packages[c["package"].as_str().unwrap()]["records"][c["kind"].as_str().unwrap()]["schema"];
            let got = eui_core::host::record_attachment_ids(schema, &c["data"]);
            (format!("attachments: {}", c["name"].as_str().unwrap()), same(&to_value(&got), &c["expected"]))
        })
        .collect()
}

/// `host-router.json`: validation, then flows.
pub fn router_cases() -> Vec<Case> {
    let f = fixture("host-router.json");
    let packages = &f["packages"];
    let mut out = Vec::new();
    for v in list(&f, "validation") {
        let id = v["package"].as_str().unwrap();
        let got = validate_package(&packages[id], &supported_catalog_ids::<&str>(&[]));
        out.push((format!("validation: {id}"), same(&to_value(&got), &v["expected"])));
    }
    for c in list(&f, "records") {
        let schema = &packages[c["package"].as_str().unwrap()]["records"][c["kind"].as_str().unwrap()]["schema"];
        let got = validate_record(schema, &c["data"]);
        out.push((format!("records: {}", c["name"].as_str().unwrap()), same(&to_value(&got), &c["expected"])));
    }
    // VAPP-218: the screens a host opens, the navigate targets.
    for c in list(&f, "screens") {
        let pkg = &packages[c["package"].as_str().unwrap()];
        let got = eui_core::host::resolve_screen(pkg, c["screen"].as_str(), Some(&c["params"]));
        out.push((format!("screens: {}", c["name"].as_str().unwrap()), same(&to_value(&got), &c["expected"])));
    }
    for c in list(&f, "navigate") {
        let pkg = &packages[c["package"].as_str().unwrap()];
        let got = eui_core::host::navigate_target_value(pkg, &c["args"]);
        out.push((format!("navigate: {}", c["name"].as_str().unwrap()), same(&got, &c["expected"])));
    }
    // #EXP-1674: what a link from another app may open.
    for c in list(&f, "crossApp") {
        let pkg = &packages[c["package"].as_str().unwrap()];
        let got = eui_core::host::cross_app_target_value(pkg, c["screen"].as_str(), Some(&c["params"]));
        out.push((format!("crossApp: {}", c["name"].as_str().unwrap()), same(&got, &c["expected"])));
    }
    for flow in list(&f, "flows") {
        let name = flow["name"].as_str().unwrap();
        let ext: Vec<String> = flow.get("extensionIds").map(|e| serde_json::from_value(e.clone()).unwrap()).unwrap_or_default();
        let mut router = HostRouter::new(&ext);
        let mut result = Ok(());
        for id in flow.get("packages").and_then(Value::as_array).into_iter().flatten() {
            let id = id.as_str().unwrap();
            let got = router.install_package(&packages[id]);
            result = result.and_then(|_| same(&to_value(&got), &flow["installIssues"][id]).map_err(|e| format!("install {id}: {e}")));
        }
        for (i, step) in list(flow, "steps").iter().enumerate() {
            let trusted = step.get("trusted").or(flow.get("trusted")).and_then(Value::as_bool).unwrap_or(false);
            let got = if let Some(base) = step.get("mint").and_then(Value::as_str) {
                json!(router.mint_surface_id(base))
            } else {
                Value::Array(router.route(&step["message"], eui_core::host::RouteOptions { trusted }))
            };
            result = result.and_then(|_| same(&got, &step["expected"]).map_err(|e| format!("step {i}: {e}")));
        }
        out.push((format!("flow: {name}"), result));
    }
    out
}

fn same_text(got: &str, expected: &str) -> Result<(), String> {
    if got == expected {
        Ok(())
    } else {
        Err(format!("got {got:?} / expected {expected:?}"))
    }
}

/// VAPP-189 `records-query.json`: parseCases, sourceCases, valueCases;
/// VAPP-190 jsonCases, bucketCases, expandCases.
pub fn records_query_cases() -> Vec<Case> {
    use eui_core::host::{expand_query_source, parse_records_json, parse_records_query, parse_records_source, records_value_owned, RecordRow, RecordsContext};
    use std::collections::{BTreeMap, HashMap};
    let f = fixture("records-query.json");
    let params_of = |c: &Value| -> BTreeMap<String, String> { serde_json::from_value(c["params"].clone()).unwrap() };
    let mut out = Vec::new();
    for c in list(&f, "parseCases") {
        let got = parse_records_query(&params_of(c), c["kind"].as_str());
        out.push((format!("parse: {}", c["name"].as_str().unwrap()), same(&to_value(&got), &c["expected"])));
    }
    for c in list(&f, "sourceCases") {
        let got = parse_source(c["source"].as_str().unwrap()).and_then(|s| parse_records_source(&s));
        out.push((format!("source: {}", c["name"].as_str().unwrap()), same(&to_value(&got), &c["expected"])));
    }
    for c in list(&f, "jsonCases") {
        let (query, issues) = parse_records_json(&c["query"], c["kind"].as_str());
        let got = serde_json::json!({"query": to_value(&query), "issues": to_value(&issues)});
        out.push((format!("json: {}", c["name"].as_str().unwrap()), same(&got, &c["expected"])));
    }
    for c in list(&f, "bucketCases") {
        let bucket = eui_core::dates::DateBucket::parse(c["bucket"].as_str().unwrap()).unwrap();
        let got = eui_core::dates::date_bucket(c["date"].as_str().unwrap(), bucket);
        out.push((format!("bucket: {} by {}", c["date"], c["bucket"]), same(&to_value(&got), &c["expected"])));
    }
    for c in list(&f, "expandCases") {
        let got = expand_query_source(c["source"].as_str().unwrap(), c.get("queries"));
        out.push((format!("expand: {}", c["name"].as_str().unwrap()), same_text(&got, c["expected"].as_str().unwrap())));
    }
    for c in list(&f, "valueCases") {
        let query = match c.get("query") {
            Some(json) => parse_records_json(json, c["kind"].as_str()).0,
            None => parse_records_query(&params_of(c), c["kind"].as_str()),
        };
        let rows: Vec<RecordRow> = serde_json::from_value(c["rows"].clone()).unwrap();
        let names: HashMap<String, String> = serde_json::from_value(c["names"].clone()).unwrap();
        let computed: Option<BTreeMap<String, String>> = c.get("computed").map(|v| serde_json::from_value(v.clone()).unwrap());
        let transitions = c.get("transitions").and_then(|t| eui_core::host::kind_transitions(Some(&serde_json::json!({ "transitions": t }))));
        let ctx = RecordsContext { me: c["me"].as_str(), now: c["now"].as_str().unwrap(), today: c["today"].as_str(), names: &names, computed: computed.as_ref(), refs: c.get("refs"), issues: c.get("issues").and_then(Value::as_object), transitions: transitions.as_ref(), role: c["role"].as_str() };
        let got = records_value_owned(&rows, &query, ctx).unwrap_or(Value::Null);
        out.push((format!("value: {}", c["name"].as_str().unwrap()), same(&got, &c["expected"])));
    }
    out
}

/// VAPP-161 `host-package.json`: consent (rows + keys), toolCalls,
/// extensions, canonical and signatures (`signedText`; the Ed25519 verdicts
/// stay with the hosts' own curves).
pub fn package_cases() -> Vec<Case> {
    use eui_core::host::{canonical_json, package_file_signed_bytes, tool_call, tool_consent, tool_consent_key, validate_package_with, AvailableExtension};
    let f = fixture("host-package.json");
    let mut out = Vec::new();
    for c in list(&f, "consent") {
        let package_id = c["packageId"].as_str().unwrap();
        let mut result = same(&to_value(&tool_consent(&c["package"])), &c["expected"]);
        let tools = c["package"].get("tools").and_then(Value::as_object).cloned().unwrap_or_default();
        let keys: serde_json::Map<String, Value> = tools.iter().map(|(id, tool)| (id.clone(), Value::String(tool_consent_key(package_id, id, tool)))).collect();
        result = result.and_then(|_| same(&Value::Object(keys), &c["keys"]).map_err(|e| format!("keys: {e}")));
        out.push((format!("consent: {package_id}"), result));
    }
    for c in list(&f, "toolCalls") {
        let name = c["name"].as_str().unwrap();
        out.push((format!("toolCalls: {name}"), same(&to_value(&tool_call(name)), &c["expected"])));
    }
    for c in list(&f, "extensions") {
        let ids: Vec<String> = serde_json::from_value(c["extensionIds"].clone()).unwrap();
        let available: Option<Vec<AvailableExtension>> = c.get("available").map(|a| serde_json::from_value(a.clone()).unwrap());
        let catalog_ids = supported_catalog_ids(&ids);
        let pkg = serde_json::json!({"formatVersion": 6, "id": "x", "name": "X", "version": "1.0.0", "catalogId": catalog_ids[0], "templates": {"t": {"components": [{"id": "root", "component": "Text", "text": "Hi"}]}}, "extensions": c["extensions"]});
        let got = validate_package_with(&pkg, &catalog_ids, available.as_deref());
        out.push((format!("extensions: {}", c["name"].as_str().unwrap()), same(&to_value(&got), &c["expected"])));
    }
    // #VAPP-316: bundled catalogs, pins and package themes.
    for c in list(&f, "catalogs") {
        let ids: Vec<String> = c.get("extensionIds").map(|v| serde_json::from_value(v.clone()).unwrap()).unwrap_or_default();
        let available: Option<Vec<AvailableExtension>> = c.get("available").map(|a| serde_json::from_value(a.clone()).unwrap());
        let catalog_ids = supported_catalog_ids(&ids);
        let components = c.get("components").cloned().unwrap_or_else(|| serde_json::json!([{"id": "root", "component": "Text", "text": "Hi"}]));
        let mut pkg = serde_json::json!({"formatVersion": 6, "id": "x", "name": "X", "version": "1.0.0", "catalogId": catalog_ids[0], "templates": {"t": {"components": components}}, "catalogs": c["catalogs"]});
        for key in ["extensions", "theme"] {
            if let Some(v) = c.get(key) {
                pkg[key] = v.clone();
            }
        }
        let got = validate_package_with(&pkg, &catalog_ids, available.as_deref());
        out.push((format!("catalogs: {}", c["name"].as_str().unwrap()), same(&to_value(&got), &c["expected"])));
    }
    for (i, c) in list(&f, "canonical").iter().enumerate() {
        let value: Value = serde_json::from_str(c["text"].as_str().unwrap()).unwrap();
        out.push((format!("canonical: {i}"), same_text(&canonical_json(&value), c["expected"].as_str().unwrap())));
    }
    for c in list(&f, "signatures") {
        let bytes = package_file_signed_bytes(c["signed"].as_object().unwrap());
        out.push((format!("signedText: {}", c["name"].as_str().unwrap()), same_text(&String::from_utf8(bytes).unwrap(), c["signedText"].as_str().unwrap())));
    }
    out
}
