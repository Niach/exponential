//! #VAPP-347 (event core P4, plan #VAPP-346; docs/spec/apps.md §7): an app
//! LISTENS and EMITS on the team event log, the Rust twin of
//! `@exp/eengine/express-events` (the spec is the `$comment` of
//! `packages/eengine/fixtures/express-events.json`, replayed by
//! `tests/events.rs`; Swift and Kotlin replay it through eengine-ffi
//! `expressEvents`). Two body keys of a format 7 app, read by the hosts and
//! the server, never by the engine:
//!
//! - `events: [{name, payloadSchema?}]`: what the app emits. An action's
//!   `exponential` port call `events.emit(name, payload)` lands on the log as
//!   `app.<slug>.<name>` ([`emit_name`]); its record writes as
//!   `app.<slug>.record.<op>`, its webhook deliveries as `hook.<slug>.<hook>`.
//! - `on: [{event, args?, run?}]`: what it listens to. `event` is a name
//!   pattern ([`pattern_matches`]), `args` filters on the event's fields,
//!   `$params.<p>` binds an open screen's param, `run` names an action. A
//!   handler without `$params` and with `run` is an APP handler (the server
//!   runs it once per event seq); one with `$params` is a SCREEN handler
//!   ([`match_handlers`]).
//!
//! Pure and deterministic, JSON (`serde_json::Value`) in and out in the
//! shapes of the fixture; [`express_events`] is the one JSON entry the FFI wraps.

use serde_json::{json, Map, Value};

/// `EVENTS_LIMITS` (fixture `limits`).
pub const EVENTS_MAX: usize = 32;
pub const HANDLERS_MAX: usize = 16;
pub const NAME_MAX: usize = 64;
pub const PATTERN_MAX: usize = 128;
pub const SCHEMA_DEPTH: usize = 8;

/// The limits as the fixture spells them.
pub fn events_limits() -> Value {
    json!({ "events": EVENTS_MAX, "handlers": HANDLERS_MAX, "nameMax": NAME_MAX, "patternMax": PATTERN_MAX, "schemaDepth": SCHEMA_DEPTH })
}

/// The first segments only the host writes (`app.<slug>.record.<op>`, `hook.<slug>.<hook>`).
const RESERVED: [&str; 2] = ["record", "hook"];
const SCHEMA_TYPES: [&str; 7] = ["object", "string", "number", "integer", "boolean", "array", "null"];
const SCHEMA_KEYS: [&str; 10] = ["type", "properties", "required", "items", "enum", "additionalProperties", "maxLength", "maxItems", "title", "description"];

static EMPTY: std::sync::LazyLock<Map<String, Value>> = std::sync::LazyLock::new(Map::new);

fn obj(v: &Value) -> Option<&Map<String, Value>> {
    v.as_object()
}

fn obj_or_empty(v: Option<&Value>) -> &Map<String, Value> {
    v.and_then(Value::as_object).unwrap_or(&EMPTY)
}

fn sorted_keys(m: &Map<String, Value>) -> Vec<&String> {
    let mut keys: Vec<&String> = m.keys().collect();
    // JS sorts by UTF-16 code units.
    keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    keys
}

fn diag(code: &str, path: impl Into<String>) -> Value {
    json!({ "code": code, "path": path.into() })
}

// ── The grammar (the TS regexes) ────────────────────────────────────────────

/// `[a-z][a-z0-9_]{0,47}`
fn name_segment(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && b.len() <= 48 && b[0].is_ascii_lowercase() && b[1..].iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

/// A declared name: 1 to 4 dot-separated lowercase segments (`EVENT_NAME`).
fn event_name_ok(s: &str) -> bool {
    let segs: Vec<&str> = s.split('.').collect();
    segs.len() <= 4 && segs.iter().all(|x| name_segment(x))
}

/// A pattern segment: a literal (`[a-z0-9][a-z0-9_-]{0,63}`), `*` or `$app`.
fn pattern_segment(s: &str) -> bool {
    if s == "*" || s == "$app" {
        return true;
    }
    let b = s.as_bytes();
    !b.is_empty() && b.len() <= 64 && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit()) && b[1..].iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

/// `[A-Za-z_][A-Za-z0-9_]{0,63}`
fn ident(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && b.len() <= 64 && (b[0].is_ascii_alphabetic() || b[0] == b'_') && b[1..].iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

/// `$params.<ident>` → the param.
fn param_ref(s: &str) -> Option<&str> {
    s.strip_prefix("$params.").filter(|p| ident(p))
}

/// An `on` pattern: ≤ 128 characters of segments; `$app` only right after `app` or `hook`.
pub fn pattern_valid(pattern: &Value) -> bool {
    let Some(p) = pattern.as_str() else { return false };
    let len = p.encode_utf16().count();
    if len == 0 || len > PATTERN_MAX {
        return false;
    }
    let segs: Vec<&str> = p.split('.').collect();
    segs.iter().enumerate().all(|(i, s)| pattern_segment(s) && (*s != "$app" || (i == 1 && (segs[0] == "app" || segs[0] == "hook"))))
}

/// The `$params` a handler's args bind, in key order.
pub fn handler_params(handler: &Value) -> Vec<String> {
    let args = obj_or_empty(handler.get("args"));
    sorted_keys(args).into_iter().filter_map(|k| args[k].as_str().and_then(param_ref).map(str::to_string)).collect()
}

// ── Declare ─────────────────────────────────────────────────────────────────

fn is_integer(v: &Value) -> bool {
    v.as_f64().is_some_and(|f| f.is_finite() && f.fract() == 0.0)
}

fn schema_errors(schema: &Value, path: &str, depth: usize, out: &mut Vec<Value>) {
    let Some(s) = obj(schema).filter(|_| depth <= SCHEMA_DEPTH) else {
        out.push(diag("badPayloadSchema", path));
        return;
    };
    for key in sorted_keys(s) {
        let at = format!("{path}/{key}");
        let v = &s[key];
        let bad = match key.as_str() {
            k if !SCHEMA_KEYS.contains(&k) => true,
            "type" => !v.as_str().is_some_and(|t| SCHEMA_TYPES.contains(&t)),
            "properties" => match obj(v) {
                None => true,
                Some(props) => {
                    for p in sorted_keys(props) {
                        schema_errors(&props[p], &format!("{at}/{p}"), depth + 1, out);
                    }
                    false
                }
            },
            "items" => {
                schema_errors(v, &at, depth + 1, out);
                false
            }
            "required" => !v.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
            "enum" => !v.is_array(),
            "additionalProperties" => !v.is_boolean(),
            "maxLength" | "maxItems" => !(is_integer(v) && v.as_f64().is_some_and(|f| f >= 0.0)),
            "title" | "description" => !v.is_string(),
            _ => false,
        };
        if bad {
            out.push(diag("badPayloadSchema", at));
        }
    }
}

/// The body's `events` and `on`, checked (fixture `declareCases`): `{ok:
/// true}` or `{errors: [{code, path}]}`, errors in document order (`path` =
/// a pointer into the body).
pub fn event_decls(body: &Value) -> Value {
    let mut errors: Vec<Value> = Vec::new();
    let body_obj = obj(body).unwrap_or(&EMPTY);
    if let Some(events) = body_obj.get("events") {
        match events.as_array() {
            None => errors.push(diag("badEvents", "/events")),
            Some(events) => {
                if events.len() > EVENTS_MAX {
                    errors.push(diag("tooManyEvents", "/events"));
                }
                let mut seen: Vec<&str> = Vec::new();
                for (i, e) in events.iter().enumerate() {
                    let at = format!("/events/{i}");
                    let Some(e) = obj(e).filter(|e| e.keys().all(|k| k == "name" || k == "payloadSchema")) else {
                        errors.push(diag("badEvent", at));
                        continue;
                    };
                    match e.get("name").and_then(Value::as_str) {
                        Some(name) if event_name_ok(name) && name.encode_utf16().count() <= NAME_MAX => {
                            if RESERVED.contains(&name.split('.').next().unwrap_or("")) {
                                errors.push(diag("reservedEventName", format!("{at}/name")));
                            } else if seen.contains(&name) {
                                errors.push(diag("duplicateEvent", format!("{at}/name")));
                            } else {
                                seen.push(name);
                            }
                        }
                        _ => errors.push(diag("badEventName", format!("{at}/name"))),
                    }
                    if let Some(schema) = e.get("payloadSchema") {
                        let sp = format!("{at}/payloadSchema");
                        if obj(schema).is_none() || schema.get("type") != Some(&Value::String("object".into())) {
                            errors.push(diag("badPayloadSchema", sp));
                        } else {
                            schema_errors(schema, &sp, 0, &mut errors);
                        }
                    }
                }
            }
        }
    }
    if let Some(on) = body_obj.get("on") {
        let actions = obj_or_empty(body_obj.get("actions"));
        match on.as_array() {
            None => errors.push(diag("badHandlers", "/on")),
            Some(on) => {
                if on.len() > HANDLERS_MAX {
                    errors.push(diag("tooManyHandlers", "/on"));
                }
                for (i, h) in on.iter().enumerate() {
                    let at = format!("/on/{i}");
                    let Some(h) = obj(h).filter(|h| h.keys().all(|k| k == "event" || k == "args" || k == "run")) else {
                        errors.push(diag("badHandler", at));
                        continue;
                    };
                    if !pattern_valid(h.get("event").unwrap_or(&Value::Null)) {
                        errors.push(diag("badEventPattern", format!("{at}/event")));
                    }
                    if let Some(args) = h.get("args") {
                        match obj(args) {
                            None => errors.push(diag("badHandlerArg", format!("{at}/args"))),
                            Some(args) => {
                                for k in sorted_keys(args) {
                                    let v = &args[k];
                                    let scalar = v.is_null() || v.is_boolean() || v.is_number() || v.is_string();
                                    let bad_ref = v.as_str().is_some_and(|s| s.starts_with('$') && param_ref(s).is_none());
                                    if !ident(k) || !scalar || bad_ref {
                                        errors.push(diag("badHandlerArg", format!("{at}/args/{k}")));
                                    }
                                }
                            }
                        }
                    }
                    if let Some(run) = h.get("run") {
                        if !run.as_str().is_some_and(|r| actions.contains_key(r)) {
                            errors.push(diag("unknownAction", format!("{at}/run")));
                        }
                    }
                }
            }
        }
    }
    if errors.is_empty() {
        json!({ "ok": true })
    } else {
        json!({ "errors": errors })
    }
}

// ── Emit ────────────────────────────────────────────────────────────────────

pub fn app_event_name(slug: &str, name: &str) -> String {
    format!("app.{slug}.{name}")
}

/// `op` ∈ create · update · delete.
pub fn record_event_name(slug: &str, op: &str) -> String {
    format!("app.{slug}.record.{op}")
}

pub fn hook_event_name(slug: &str, hook: &str) -> String {
    format!("hook.{slug}.{hook}")
}

/// The origin a handler's or trigger's run stamps on what it writes: the
/// loop guard (nothing such a run causes runs anything).
pub fn run_origin(app_id: &str) -> String {
    format!("run:{app_id}")
}

/// JS `deepEqual`: numbers compare as numbers (`1 == 1.0`).
fn deep_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x == y || x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| deep_equal(a, b)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| deep_equal(v, w))),
        _ => a == b,
    }
}

fn type_ok(t: &str, v: &Value) -> bool {
    match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "null" => v.is_null(),
        "integer" => is_integer(v),
        "number" => v.is_number(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        _ => false,
    }
}

/// The first pointer at which `value` breaks `schema` (`None` = it holds).
/// Keys in order: type, enum, maxLength, maxItems, required, properties
/// (sorted), additionalProperties, items.
pub fn payload_error(schema: &Value, value: &Value, path: &str) -> Option<String> {
    if let Some(t) = schema.get("type").and_then(Value::as_str) {
        if !type_ok(t, value) {
            return Some(path.to_string());
        }
    }
    if let Some(e) = schema.get("enum").and_then(Value::as_array) {
        if !e.iter().any(|e| deep_equal(e, value)) {
            return Some(path.to_string());
        }
    }
    if let (Some(s), Some(max)) = (value.as_str(), schema.get("maxLength").and_then(Value::as_f64)) {
        if s.chars().count() as f64 > max {
            return Some(path.to_string());
        }
    }
    if let (Some(a), Some(max)) = (value.as_array(), schema.get("maxItems").and_then(Value::as_f64)) {
        if a.len() as f64 > max {
            return Some(path.to_string());
        }
    }
    if let Some(o) = value.as_object() {
        let props = obj_or_empty(schema.get("properties"));
        if let Some(req) = schema.get("required").and_then(Value::as_array) {
            for r in req.iter().filter_map(Value::as_str) {
                if !o.contains_key(r) {
                    return Some(format!("{path}/{r}"));
                }
            }
        }
        for k in sorted_keys(props) {
            let (Some(v), true) = (o.get(k.as_str()), props[k].is_object()) else { continue };
            if let Some(bad) = payload_error(&props[k], v, &format!("{path}/{k}")) {
                return Some(bad);
            }
        }
        if schema.get("additionalProperties") == Some(&Value::Bool(false)) {
            for k in sorted_keys(o) {
                if !props.contains_key(k.as_str()) {
                    return Some(format!("{path}/{k}"));
                }
            }
        }
    }
    if let (Some(a), Some(items)) = (value.as_array(), schema.get("items").filter(|i| i.is_object())) {
        for (i, v) in a.iter().enumerate() {
            if let Some(bad) = payload_error(items, v, &format!("{path}/{i}")) {
                return Some(bad);
            }
        }
    }
    None
}

/// What an app's `events.emit(name, payload)` writes to the log (fixture
/// `emitCases`): `{name}`, `{error: "undeclaredEvent"}` or `{error:
/// "badPayload", path}`. A body declaring no `events` emits the name as
/// given; otherwise a declared name becomes `app.<slug>.<name>` once its
/// payload (null = `{}`) holds the schema.
pub fn emit_name(slug: &str, body: &Value, name: &str, payload: &Value) -> Value {
    let Some(events) = body.get("events").and_then(Value::as_array) else { return json!({ "name": name }) };
    let Some(decl) = events.iter().find(|e| e.is_object() && e.get("name").and_then(Value::as_str) == Some(name)) else {
        return json!({ "error": "undeclaredEvent" });
    };
    if let Some(schema) = decl.get("payloadSchema").filter(|s| s.is_object()) {
        let empty = Value::Object(Map::new());
        let payload = if payload.is_null() { &empty } else { payload };
        if let Some(bad) = payload_error(schema, payload, "") {
            return json!({ "error": "badPayload", "path": bad });
        }
    }
    json!({ "name": app_event_name(slug, name) })
}

/// A record event's payload: ids only (the row is read under its policy).
pub fn record_event_schema() -> Value {
    json!({
        "type": "object",
        "required": ["appId", "kind", "recordId"],
        "properties": { "appId": { "type": "string" }, "kind": { "type": "string" }, "recordId": { "type": "string" } },
    })
}

/// A webhook delivery's payload: which hook (the body stays with the delivery).
pub fn hook_event_schema() -> Value {
    json!({ "type": "object", "required": ["appId", "hook"], "properties": { "appId": { "type": "string" }, "hook": { "type": "string" } } })
}

/// The names an app adds to the team's event list (fixture
/// `descriptorCases`): `[{name, payloadSchema?}]`, its declared events, then
/// its record ops when it declares records, then one hook per webhook port
/// in name order.
pub fn app_event_descriptors(slug: &str, body: &Value) -> Value {
    let mut out: Vec<Value> = Vec::new();
    for e in body.get("events").and_then(Value::as_array).into_iter().flatten() {
        let Some(name) = e.get("name").and_then(Value::as_str).filter(|_| e.is_object()) else { continue };
        let mut d = json!({ "name": app_event_name(slug, name) });
        if let Some(s) = e.get("payloadSchema").filter(|s| s.is_object()) {
            d["payloadSchema"] = s.clone();
        }
        out.push(d);
    }
    if body.get("records").and_then(Value::as_object).is_some_and(|r| !r.is_empty()) {
        for op in ["create", "update", "delete"] {
            out.push(json!({ "name": record_event_name(slug, op), "payloadSchema": record_event_schema() }));
        }
    }
    let ports = obj_or_empty(body.get("ports"));
    for p in sorted_keys(ports) {
        if ports[p].is_object() && ports[p].get("kind").and_then(Value::as_str) == Some("webhook") {
            out.push(json!({ "name": hook_event_name(slug, p), "payloadSchema": hook_event_schema() }));
        }
    }
    Value::Array(out)
}

// ── Listen ──────────────────────────────────────────────────────────────────

/// Does `name` match `pattern` (`$app` = the app's slug)? `*` is one
/// segment, a trailing `*` one or more.
pub fn pattern_matches(pattern: &str, name: &str, slug: &str) -> bool {
    let p: Vec<&str> = pattern.split('.').map(|s| if s == "$app" { slug } else { s }).collect();
    let n: Vec<&str> = name.split('.').collect();
    for i in 0..p.len() {
        if p[i] == "*" && i == p.len() - 1 {
            return n.len() >= p.len();
        }
        if i >= n.len() {
            return false;
        }
        if p[i] != "*" && p[i] != n[i] {
            return false;
        }
    }
    n.len() == p.len()
}

/// The field a handler arg filters on: `boardId` and `subject` are the
/// row's columns (absent = null), anything else the payload's top-level
/// field (`None` = missing, which never equals anything).
fn event_field(event: &Value, key: &str) -> Option<Value> {
    match key {
        "boardId" | "subject" => Some(event.get(key).cloned().unwrap_or(Value::Null)),
        _ => event.get("payload").and_then(Value::as_object).and_then(|p| p.get(key)).cloned(),
    }
}

/// The run's args: each param the action declares, from the payload by name.
fn run_args(body: &Value, run: &str, event: &Value) -> Value {
    let actions = obj_or_empty(body.get("actions"));
    let action = obj_or_empty(actions.get(run));
    let payload = event.get("payload").and_then(Value::as_object);
    let mut out = Map::new();
    for p in action.get("params").and_then(Value::as_array).into_iter().flatten() {
        let Some(name) = p.get("name").and_then(Value::as_str).filter(|_| p.is_object()) else { continue };
        match name {
            "eventName" => {
                out.insert(name.into(), event.get("name").cloned().unwrap_or(Value::Null));
            }
            "eventSeq" => {
                out.insert(name.into(), event.get("seq").cloned().unwrap_or(Value::Null));
            }
            _ => {
                if let Some(v) = payload.and_then(|p| p.get(name)) {
                    out.insert(name.into(), v.clone());
                }
            }
        }
    }
    Value::Object(out)
}

/// The handlers one event fires (fixture `matchCases`), in `on` order:
/// `[{handler, run, args}]`. `params` null = the SERVER: only app handlers
/// (no `$params`, a `run`), never for an event a run wrote (origin `run:`,
/// the loop guard). `params` anything else = a VIEW with those screen params
/// (a non-object binds nothing): every handler whose `$params` it binds (a
/// null or missing one = inactive); `run` only for screen handlers.
pub fn match_handlers(slug: &str, body: &Value, event: &Value, params: &Value) -> Vec<Value> {
    let server = params.is_null();
    if server && event.get("origin").and_then(Value::as_str).is_some_and(|o| o.starts_with("run:")) {
        return Vec::new();
    }
    let name = event.get("name").and_then(Value::as_str).unwrap_or("");
    let mut fires = Vec::new();
    for (i, h) in body.get("on").and_then(Value::as_array).into_iter().flatten().enumerate() {
        let Some(pattern) = h.get("event").and_then(Value::as_str).filter(|_| h.is_object()) else { continue };
        let bound = handler_params(h);
        let run = h.get("run").and_then(Value::as_str);
        if server && (!bound.is_empty() || run.is_none()) {
            continue;
        }
        if !pattern_matches(pattern, name, slug) {
            continue;
        }
        let filters = obj_or_empty(h.get("args"));
        let pass = sorted_keys(filters).into_iter().all(|k| {
            let mut want = &filters[k];
            if let Some(p) = want.as_str().and_then(param_ref) {
                match params.get(p) {
                    None | Some(Value::Null) => return false,
                    Some(v) => want = v,
                }
            }
            event_field(event, k).is_some_and(|got| deep_equal(&got, want))
        });
        if !pass {
            continue;
        }
        let run = run.filter(|_| server || !bound.is_empty());
        // TS `run ? runArgs(…) : {}`: an empty name runs with no args.
        let args = match run {
            Some(r) if !r.is_empty() => run_args(body, r, event),
            _ => Value::Object(Map::new()),
        };
        fires.push(json!({ "handler": i, "run": run, "args": args }));
    }
    fires
}

/// The server's replay of a batch (fixture `replayCases`): `{fires,
/// cursor}`, the events in seq order, each seq once, none at or below
/// `cursor`; each fire carries its `seq`, and the cursor moves to the
/// highest seq seen (fired or not).
pub fn replay_handlers(slug: &str, body: &Value, cursor: &Value, events: &[Value]) -> Value {
    let seq = |e: &Value| e.get("seq").and_then(Value::as_f64).unwrap_or(f64::NAN);
    let start = cursor.as_f64().unwrap_or(f64::NAN);
    let mut sorted: Vec<&Value> = events.iter().collect();
    sorted.sort_by(|a, b| seq(a).partial_cmp(&seq(b)).unwrap_or(std::cmp::Ordering::Equal));
    let mut seen: Vec<f64> = Vec::new();
    let mut fires = Vec::new();
    let (mut high, mut out_cursor) = (start, cursor.clone());
    for event in sorted {
        let s = seq(event);
        if s <= start || seen.contains(&s) {
            continue;
        }
        seen.push(s);
        if s > high || high.is_nan() {
            high = s;
            out_cursor = event["seq"].clone();
        }
        for mut fire in match_handlers(slug, body, event, &Value::Null) {
            fire["seq"] = event["seq"].clone();
            fires.push(fire);
        }
    }
    json!({ "fires": fires, "cursor": out_cursor })
}

// ── The JSON entry (eengine-ffi `express_events`) ───────────────────────────

/// One call of this module as JSON, dispatching on `request.fn`, each
/// answering exactly what the TS function returns:
///
/// - `{fn: "decls", body}` → `{ok: true}` | `{errors}` ([`event_decls`])
/// - `{fn: "emit", slug, body, name, payload?}` → `{name}` | `{error, path?}` ([`emit_name`])
/// - `{fn: "descriptors", slug, body}` → `[{name, payloadSchema?}]` ([`app_event_descriptors`])
/// - `{fn: "pattern", pattern, name, slug}` → `{matches}` ([`pattern_matches`])
/// - `{fn: "match", app: {slug}, body, event, params}` → `[{handler, run, args}]`
///   (`params` null or absent = the server) ([`match_handlers`])
/// - `{fn: "replay", app: {slug}, body, cursor, events}` → `{fires, cursor}` ([`replay_handlers`])
/// - `{fn: "names", slug?, name?, op?, hook?, appId?}` → `{appEventName,
///   recordEventName, hookEventName, runOrigin}` (absent inputs = `""`)
/// - `{fn: "limits"}` → `EVENTS_LIMITS`
///
/// An unknown `fn` is an `Err`.
pub fn express_events(request: &Value) -> Result<Value, String> {
    let text = |k: &str| request.get(k).and_then(Value::as_str).unwrap_or("");
    let null = Value::Null;
    let empty = Value::Object(Map::new());
    let body = request.get("body").filter(|b| b.is_object()).unwrap_or(&empty);
    let app_slug = || request.get("app").and_then(|a| a.get("slug")).and_then(Value::as_str).unwrap_or("");
    Ok(match text("fn") {
        "decls" => event_decls(body),
        "emit" => emit_name(text("slug"), body, text("name"), request.get("payload").unwrap_or(&null)),
        "descriptors" => app_event_descriptors(text("slug"), body),
        "pattern" => json!({ "matches": pattern_matches(text("pattern"), text("name"), text("slug")) }),
        "match" => Value::Array(match_handlers(app_slug(), body, request.get("event").unwrap_or(&empty), request.get("params").unwrap_or(&null))),
        "replay" => {
            let events = request.get("events").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
            replay_handlers(app_slug(), body, request.get("cursor").unwrap_or(&json!(0)), events)
        }
        "names" => json!({
            "appEventName": app_event_name(text("slug"), text("name")),
            "recordEventName": record_event_name(text("slug"), text("op")),
            "hookEventName": hook_event_name(text("slug"), text("hook")),
            "runOrigin": run_origin(text("appId")),
        }),
        "limits" => events_limits(),
        other => return Err(format!("unknown fn {other:?}")),
    })
}
