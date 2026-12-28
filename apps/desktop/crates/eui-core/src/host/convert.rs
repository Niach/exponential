//! VAPP-315 (epic VAPP-310, docs/spec/apps.md Part I): THE MECHANICAL
//! CONVERTER FROM FORMAT 6 TO FORMAT 7, a line-by-line twin of
//! `packages/exponential-ui/src/host/convert6to7.ts`. What has a format 7
//! form is rewritten; everything else is left out and reported as a coded
//! issue at its JSON pointer in the INPUT. The rules are
//! `packages/eengine/fixtures/express-convert.json` (its `$comment`), which
//! both replay. The output is unsigned.

use serde_json::{json, Map, Value};

use super::expressions::record_row_type;
use super::package7::{asset_entry, envelope_hash};
use super::signature::canonical_json;
use crate::cel::is_optional;
use crate::json::number_to_string;

/// #VAPP-313 ports.json `capabilityPorts.kinds`.
pub const CAPABILITY_PORT_KINDS: &[(&str, &str)] = &[
    ("files", "device.files"),
    ("focus", "device.focus"),
    ("http", "net"),
    ("launch", "device.launch"),
    ("notifications", "device.notifications"),
    ("photos", "device.photos"),
    ("print", "device.print"),
    ("share", "device.share"),
    ("windows", "device.windows"),
];
/// #VAPP-313 ports.json `capabilityPorts.unmapped`.
pub const CAPABILITY_UNMAPPED: &[(&str, &str)] = &[("camera", "no v1 tool definition"), ("clipboard", "no v1 tool definition"), ("location", "no v1 tool definition"), ("shell", "host only")];
/// capabilities.json: a scope id → its tools.
pub const CAPABILITY_SCOPE_TOOLS: &[(&str, &[&str])] = &[
    ("camera.capture", &["capture"]),
    ("clipboard.read", &["read"]),
    ("clipboard.write", &["write"]),
    ("files.read", &["open"]),
    ("files.write", &["save"]),
    ("focus.window", &["window"]),
    ("http.fetch", &["fetch"]),
    ("launch.app", &["app"]),
    ("location.read", &["current"]),
    ("notifications.post", &["cancel", "post"]),
    ("photos.read", &["get", "list", "pick"]),
    ("print.pdf", &["pdf", "print"]),
    ("share.send", &["send"]),
    ("shell.edit", &["edit"]),
    ("windows.read", &["list"]),
];
/// express-values.json `stdlib` names (+ CEL's `has` macro, handled apart).
pub const STDLIB_FUNCTIONS: &[&str] = &[
    "abs", "all", "ceil", "coalesce", "contains", "date", "dateAdd", "dateDiff", "day", "dec", "distinct", "encode", "endsWith", "exists", "exists_one", "fill", "filter", "floor", "fold", "formatDate", "groupBy", "int", "isoWeek", "join", "lower", "map", "max", "min", "money", "month", "orElse", "replace", "round", "size", "sortBy", "split",
    "startsWith", "streak", "sum", "text", "trim", "upper", "weekday", "year",
];
const NET_OPS: &[&str] = &["https.get", "https.post"];
/// express-convert.json `listMax`: the bound a format 6 list without `maxLength` gets.
pub const CONVERT_LIST_MAX: u64 = 1000;
const QUERY_LIMIT_DEFAULT: u64 = 100;
const QUERY_LIMIT_MAX: u64 = 500;
/// The action inputs format 6 ambient names become, with their types.
pub const ACTION_INPUTS: &[(&str, &str)] = &[("now", "DateTime"), ("today", "Date"), ("me", "Text")];
const RENAMED_FUNCTIONS: &[(&str, &str)] = &[("string", "text")];
/// The engine's own port kinds (never in `requires`).
const ENGINE_PORT_KINDS: &[&str] = &["seq", "app", "ui"];
const UI_CALLS: &[(&str, &str)] = &[("harness_toast", "toast"), ("app_toast", "toast"), ("harness_navigate", "navigate"), ("app_navigate", "navigate")];
const FORMAT_DURATION_EXPR: &str = r#"(hours < 0 && int(round(abs(hours) * 60, 0)) > 0 ? "-" : "") + (format == "hh:mm" && int(round(abs(hours) * 60, 0)) / 60 < 10 ? "0" : "") + text(int(floor(int(round(abs(hours) * 60, 0)) / 60))) + ":" + (int(round(abs(hours) * 60, 0)) % 60 < 10 ? "0" : "") + text(int(round(abs(hours) * 60, 0)) % 60)"#;

/// Format 6 functions engine 1 dropped, added to the body's `fns` when called.
pub fn added_fn(name: &str) -> Option<Value> {
    (name == "formatDuration").then(|| json!({ "params": [{ "name": "hours", "type": "Dec" }, { "name": "format", "type": "Text" }], "result": "Text", "expr": FORMAT_DURATION_EXPR }))
}

fn push(list: &mut Vec<String>, v: &str) {
    if !list.iter().any(|x| x == v) {
        list.push(v.into());
    }
}

/// A JSON literal as CEL source.
fn json_cel(v: &Value) -> String {
    match v {
        Value::String(s) => cel_string(s),
        Value::Number(_) => number_text(v),
        Value::Bool(b) => b.to_string(),
        Value::Null => "null".into(),
        Value::Array(a) => format!("[{}]", a.iter().map(json_cel).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!("{{{}}}", o.iter().map(|(k, x)| format!("{}: {}", cel_string(k), json_cel(x))).collect::<Vec<_>>().join(", ")),
    }
}

fn lookup<'a>(table: &'a [(&str, &'a str)], key: &str) -> Option<&'a str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}
fn scope_tools(id: &str) -> Option<&'static [&'static str]> {
    CAPABILITY_SCOPE_TOOLS.iter().find(|(k, _)| *k == id).map(|(_, v)| *v)
}

fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}
fn is_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}
fn is_part(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}
fn is_ident(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(is_start) && s.chars().count() <= 64 && cs.all(is_part)
}
/// `^[a-z][A-Za-z0-9_.]*$`
fn is_op(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_lowercase()) && cs.all(|c| is_part(c) || c == '.')
}
fn is_semver(s: &str) -> bool {
    crate::regex::regex_test(&Value::String(s.into()), "^(0|[1-9][0-9]*)\\.(0|[1-9][0-9]*)\\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$").unwrap_or(false)
}

/// `entry` → `Entry`, `time_entry` → `TimeEntry`.
pub fn kind_name7(kind: &str) -> String {
    kind.split('_')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut cs = p.chars();
            let first = cs.next().unwrap();
            first.to_uppercase().chain(cs).collect::<String>()
        })
        .collect()
}

/// A format 6 id → a format 7 id.
pub fn package_id7(id: &str) -> String {
    let mut out = String::new();
    for c in id.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
            if c == '-' && out.ends_with('-') {
                continue;
            }
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let mut out = out.trim_matches('-').to_string();
    if !out.starts_with(|c: char| c.is_ascii_lowercase()) {
        out = format!("app-{out}");
    }
    let cut: String = out.chars().take(64).collect();
    cut.trim_end_matches('-').to_string()
}

/// A port or action name from a free name: every run outside [A-Za-z0-9_] → `_`.
fn ident(name: &str) -> String {
    let out = collapse_runs(name);
    if out.starts_with(is_start) {
        out.chars().take(64).collect()
    } else {
        format!("_{out}").chars().take(64).collect()
    }
}

/// Every run of chars outside [A-Za-z0-9_] → one `_`.
fn collapse_runs(name: &str) -> String {
    let mut out = String::new();
    let mut in_run = false;
    for c in name.chars() {
        if is_part(c) {
            out.push(c);
            in_run = false;
        } else if !in_run {
            out.push('_');
            in_run = true;
        }
    }
    out
}

fn number_text(v: &Value) -> String {
    number_to_string(v.as_f64().unwrap_or(0.0))
}
fn cel_string(s: &str) -> String {
    canonical_json(&Value::String(s.into()))
}

/// The rewrite of one format 6 action expression.
#[derive(Default)]
pub struct Rewrite {
    pub expr: String,
    pub vars: Vec<String>,
    pub fns: Vec<String>,
    pub renamed: Vec<String>,
    pub surface: Vec<String>,
    pub inputs: Vec<String>,
}

/// Format 6 action CEL → format 7 (see convert6to7.ts `rewriteCel`).
pub fn rewrite_cel(src: &str, surface: &[String], input_names: &[(String, String)]) -> Rewrite {
    let s: Vec<char> = src.chars().collect();
    let mut out = String::new();
    let mut r = Rewrite::default();
    let mut last = '\0';
    let mut i = 0;
    let read_ident = |at: usize| -> String { s[at.min(s.len())..].iter().take_while(|c| is_part(**c)).collect() };
    let starts_with = |at: usize, pat: &str| -> bool {
        let p: Vec<char> = pat.chars().collect();
        at + p.len() <= s.len() && s[at..at + p.len()] == p[..]
    };
    let input_name = |n: &str| -> String { input_names.iter().find(|(k, _)| k == n).map_or(n.to_string(), |(_, v)| v.clone()) };
    while i < s.len() {
        let c = s[i];
        if c == '"' || c == '\'' {
            let mut j = i + 1;
            while j < s.len() && s[j] != c {
                j += if s[j] == '\\' { 2 } else { 1 };
            }
            out.extend(&s[i..(j + 1).min(s.len())]);
            i = j + 1;
            last = c;
            continue;
        }
        if c.is_ascii_digit() {
            let mut j = i;
            while j < s.len() && (is_part(s[j]) || s[j] == '.') && !(s[j] == '.' && !s.get(j + 1).is_some_and(char::is_ascii_digit)) {
                j += 1;
            }
            out.extend(&s[i..j]);
            i = j;
            last = '0';
            continue;
        }
        if is_start(c) {
            let name = read_ident(i);
            let next = i + name.chars().count();
            if last != '.' {
                if name == "has" && starts_with(next, "(params.") {
                    let field = read_ident(next + 8);
                    if !field.is_empty() && s.get(next + 8 + field.chars().count()) == Some(&')') {
                        out.push_str(&format!("({field} != null)"));
                        i = next + 8 + field.chars().count() + 1;
                        last = ')';
                        continue;
                    }
                }
                if (name == "params" || name == "results") && s.get(next) == Some(&'.') && s.get(next + 1).is_some_and(|c| is_start(*c)) {
                    let field = read_ident(next + 1);
                    out.push_str(&field);
                    i = next + 1 + field.chars().count();
                    last = 'a';
                    continue;
                }
                if (name == "now" || name == "today") && starts_with(next, "()") {
                    out.push_str(&input_name(&name));
                    push(&mut r.inputs, &name);
                    i = next + 2;
                    last = ')';
                    continue;
                }
                if name == "data" && s.get(next) == Some(&'.') && s.get(next + 1).is_some_and(|c| is_start(*c)) {
                    let p = read_ident(next + 1);
                    let after = next + 1 + p.chars().count();
                    if surface.contains(&p) && starts_with(after, ".rows") && !s.get(after + 5).is_some_and(|c| is_part(*c)) {
                        out.push_str(&format!("_d_{p}"));
                        push(&mut r.surface, &p);
                        i = after + 5;
                        last = 'a';
                        continue;
                    }
                }
                let call = s.get(next) == Some(&'(');
                if name == "me" && !call {
                    push(&mut r.inputs, "me");
                    out.push_str(&input_name("me"));
                    i = next;
                    last = 'a';
                    continue;
                }
                if name == "data" || ((name == "now" || name == "today") && call) {
                    push(&mut r.vars, &name);
                }
                if let Some(to) = lookup(RENAMED_FUNCTIONS, &name).filter(|_| call) {
                    out.push_str(to);
                    push(&mut r.renamed, &name);
                    i = next;
                    last = 'a';
                    continue;
                }
            }
            if s.get(next) == Some(&'(') && name != "has" && name != "now" && name != "today" && !STDLIB_FUNCTIONS.contains(&name.as_str()) {
                push(&mut r.fns, &name);
            }
            out.push_str(&name);
            i = next;
            last = 'a';
            continue;
        }
        out.push(c);
        if c != ' ' && c != '\t' && c != '\n' {
            last = c;
        }
        i += 1;
    }
    r.expr = out;
    r
}

#[derive(Default)]
struct FieldOut {
    ty: Option<String>,
    max: Option<Value>,
    issue: Option<&'static str>,
    warn: Option<&'static str>,
    values: Option<Vec<String>>,
}

fn base_type(s: &Map<String, Value>) -> FieldOut {
    let types: Vec<&Value> = match s.get("type") {
        Some(Value::Array(a)) => a.iter().filter(|t| t.as_str() != Some("null")).collect(),
        Some(t) => vec![t],
        None => vec![&Value::Null],
    };
    let ty = if types.len() == 1 { types[0].as_str() } else { None };
    let simple = |t: &str| FieldOut { ty: Some(t.into()), ..Default::default() };
    match ty {
        Some("integer") => simple("Int"),
        Some("number") => simple("Dec"),
        Some("boolean") => simple("Bool"),
        Some("string") => {
            if let Some(e) = s.get("enum").and_then(Value::as_array) {
                if !e.is_empty() && e.iter().all(|x| x.as_str().is_some_and(is_ident)) {
                    let names: Vec<&str> = e.iter().filter_map(Value::as_str).collect();
                    return simple(&format!("enum({})", names.join(", ")));
                }
                if !e.is_empty() && e.iter().all(Value::is_string) {
                    return FieldOut { ty: Some("Text".into()), warn: Some("enumValue"), values: Some(e.iter().filter_map(Value::as_str).map(String::from).collect()), ..Default::default() };
                }
                return FieldOut { ty: Some("Text".into()), issue: Some("enumValue"), ..Default::default() };
            }
            match s.get("format").and_then(Value::as_str) {
                Some("date") => simple("Date"),
                Some("date-time") => simple("DateTime"),
                Some("attachment") => FieldOut { ty: Some("Text".into()), issue: Some("attachment"), ..Default::default() },
                _ => simple("Text"),
            }
        }
        Some("array") => {
            let item = match s.get("items").and_then(Value::as_object) {
                Some(i) => base_type(i),
                None => FieldOut { issue: Some("fieldType"), ..Default::default() },
            };
            match item.ty {
                Some(t) if !t.starts_with("List<") => match s.get("maxLength").filter(|v| v.is_number()) {
                    None => FieldOut { ty: Some(format!("List<{t}>")), max: Some(json!(CONVERT_LIST_MAX)), warn: Some("listBound"), issue: item.issue, ..Default::default() },
                    Some(m) => FieldOut { ty: Some(format!("List<{t}>")), max: Some(m.clone()), issue: item.issue, ..Default::default() },
                },
                _ => FieldOut { issue: Some(item.issue.unwrap_or("fieldType")), ..Default::default() },
            }
        }
        _ => FieldOut { issue: Some("fieldType"), ..Default::default() },
    }
}

/// A format 6 expression type → a format 7 type, or None.
fn expr_type7(t: Option<&Value>) -> Option<String> {
    let t = t?;
    if is_optional(t) {
        let inner = expr_type7(t.get("?"))?;
        return if inner.ends_with('?') { None } else { Some(format!("{inner}?")) };
    }
    match t.as_str()? {
        "number" => Some("Dec".into()),
        "string" => Some("Text".into()),
        "bool" => Some("Bool".into()),
        "date" => Some("Date".into()),
        "timestamp" => Some("DateTime".into()),
        _ => None,
    }
}

/// A literal in a field's JSON form: Dec numbers as text.
fn json_form(ty: &str, v: &Value) -> Value {
    let t = ty.strip_suffix('?').unwrap_or(ty);
    match v {
        Value::Number(_) if t == "Dec" => Value::String(number_text(v)),
        Value::Array(a) if t == "List<Dec>" => Value::Array(a.iter().map(|x| if x.is_number() { Value::String(number_text(x)) } else { x.clone() }).collect()),
        _ => v.clone(),
    }
}

struct Port {
    kind: String,
    ops: Vec<String>,
    scope: Option<Value>,
    why: Option<String>,
}

/// A surface binding an action may read as a query (a plain records binding,
/// or a named query with a current-month window, #VAPP-328).
#[derive(Clone)]
struct SurfaceQuery {
    kind: String,
    order_by: Vec<(String, bool)>,
    limit: u64,
    /// The month view's date field: the rows of the current month only.
    month: Option<String>,
}

/// What one action being converted collects.
struct Scope {
    surface: Vec<String>,
    inputs: Vec<String>,
    names: Vec<(String, String)>,
}

#[derive(Default)]
struct Ctx {
    issues: Vec<Value>,
    warnings: Vec<Value>,
    kinds: Map<String, Value>,
    fields: Vec<(String, Vec<String>)>,
    ports: Vec<(String, Port)>,
    surface: Vec<(String, SurfaceQuery)>,
    scope: Option<Scope>,
    last_surface: Vec<String>,
    /// Format 6 kinds whose surface rows an action reads `.authorId` of (#VAPP-328).
    author_kinds: Vec<String>,
    /// The optional fields per format 6 kind (a month window's null guard).
    optional: Vec<(String, Vec<String>)>,
    counter: usize,
    added_fns: Vec<String>,
}

fn coded(path: &str, code: &str, detail: Option<&str>) -> Value {
    let mut m = Map::new();
    m.insert("path".into(), Value::String(path.into()));
    m.insert("code".into(), Value::String(code.into()));
    if let Some(d) = detail {
        m.insert("detail".into(), Value::String(d.into()));
    }
    Value::Object(m)
}

#[derive(Clone)]
struct Param {
    name: String,
    ty: String,
    /// A list param's bound (express-convert.json: params take the field rule, #VAPP-338).
    max: Option<u64>,
}

impl Ctx {
    fn issue(&mut self, path: &str, code: &str, detail: Option<&str>) {
        self.issues.push(coded(path, code, detail));
    }
    fn warn(&mut self, path: &str, code: &str, detail: Option<&str>) {
        self.warnings.push(coded(path, code, detail));
    }
    fn surface_of(&self, p: &str) -> Option<&SurfaceQuery> {
        self.surface.iter().find(|(k, _)| k == p).map(|(_, q)| q)
    }
    fn kind7(&self, kind: &str) -> Option<String> {
        self.kinds.get(kind).and_then(Value::as_str).map(String::from)
    }
    fn add_port(&mut self, name: &str, kind: &str, ops: &[&str], scope: Option<Value>, why: Option<String>) {
        if !self.ports.iter().any(|(n, _)| n == name) {
            self.ports.push((name.into(), Port { kind: kind.into(), ops: vec![], scope, why }));
        }
        let port = &mut self.ports.iter_mut().find(|(n, _)| n == name).unwrap().1;
        for op in ops {
            if !port.ops.iter().any(|o| o == op) {
                port.ops.push((*op).into());
            }
        }
    }

    /// A record schema's fields as format 7 fields (+ min/max invariants).
    fn fields7(&mut self, schema: &Map<String, Value>, at: &str, kind7: Option<&str>, invariants: &mut Vec<Value>) -> Map<String, Value> {
        let empty = Map::new();
        let props = schema.get("properties").and_then(Value::as_object).unwrap_or(&empty);
        let required: Vec<&str> = schema.get("required").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let mut out = Map::new();
        for (name, raw) in props {
            let p = format!("{at}/properties/{}", escape(name));
            if !is_ident(name) {
                self.issue(&p, "fieldName", None);
                continue;
            }
            let s = raw.as_object().cloned().unwrap_or_default();
            let f = base_type(&s);
            if let Some(i) = f.issue {
                self.issue(&p, i, None);
            }
            if let Some(w) = f.warn {
                let detail = match (&f.values, &f.max) {
                    (Some(v), _) => v.join(", "),
                    (None, Some(m)) => number_text(m),
                    _ => "undefined".into(),
                };
                self.warn(&p, w, Some(&detail));
            }
            let Some(base) = f.ty else { continue };
            let optional = !required.contains(&name.as_str());
            let ty = if optional { format!("{base}?") } else { base.clone() };
            let mut field = Map::new();
            field.insert("type".into(), Value::String(ty.clone()));
            if let Some(m) = f.max {
                field.insert("max".into(), m);
            }
            if let Some(d) = s.get("default") {
                field.insert("default".into(), json_form(&ty, d));
            }
            out.insert(name.clone(), Value::Object(field));
            if let (Some(k7), Some(values)) = (kind7, &f.values) {
                let list: Vec<String> = values.iter().map(|v| cel_string(v)).collect();
                let cond = format!("{name} in [{}]", list.join(", "));
                let expr = if optional { format!("{name} == null || {cond}") } else { cond };
                invariants.push(json!({ "name": format!("{k7}.{name}_enum"), "kind": k7, "expr": expr }));
            }
            if let Some(k7) = kind7.filter(|_| base == "Int" || base == "Dec") {
                for (key, op, suffix) in [("minimum", ">=", "min"), ("maximum", "<=", "max")] {
                    if let Some(n) = s.get(key).filter(|v| v.is_number()) {
                        let cond = format!("{name} {op} {}", number_text(n));
                        let expr = if optional { format!("{name} == null || {cond}") } else { cond };
                        invariants.push(json!({ "name": format!("{k7}.{name}_{suffix}"), "kind": k7, "expr": expr }));
                    }
                }
            }
        }
        out
    }

    fn params7(&mut self, schema: Option<&Value>, at: &str) -> Vec<Param> {
        let Some(s) = schema.and_then(Value::as_object) else { return vec![] };
        let fields = self.fields7(s, at, None, &mut Vec::new());
        fields.iter().map(|(name, f)| Param { name: name.clone(), ty: f["type"].as_str().unwrap_or("").into(), max: f.get("max").and_then(Value::as_u64) }).collect()
    }

    /// A format 6 literal or CEL slot → format 7 CEL.
    fn cel_slot(&mut self, v: &Value, at: &str) -> Option<String> {
        self.last_surface = vec![];
        match v {
            Value::String(src) => {
                let surface: Vec<String> = if self.scope.is_some() { self.surface.iter().map(|(k, _)| k.clone()).collect() } else { vec![] };
                let names = self.scope.as_ref().map(|sc| sc.names.clone()).unwrap_or_default();
                let r = rewrite_cel(src, &surface, &names);
                for name in &r.vars {
                    self.issue(at, if name == "data" { "surfaceVar" } else { "clock" }, Some(name));
                }
                for name in &r.fns {
                    if added_fn(name).is_some() {
                        push(&mut self.added_fns, name);
                    } else {
                        self.issue(at, "celFunction", Some(name));
                    }
                }
                for name in &r.renamed {
                    let d = format!("{name} → {}", lookup(RENAMED_FUNCTIONS, name).unwrap_or(""));
                    self.warn(at, "celRenamed", Some(&d));
                }
                if let Some(sc) = self.scope.as_mut() {
                    for p in &r.surface {
                        push(&mut sc.surface, p);
                    }
                    for n in &r.inputs {
                        push(&mut sc.inputs, n);
                    }
                } else {
                    for n in &r.inputs {
                        self.issue(at, if n == "me" { "actorVar" } else { "clock" }, Some(n));
                    }
                }
                self.last_surface = r.surface.clone();
                let guarded = guard_indexes(&r.expr);
                if guarded != r.expr {
                    self.warn(at, "indexGuard", None);
                }
                Some(guarded)
            }
            Value::Number(_) => Some(number_text(v)),
            Value::Bool(b) => Some(b.to_string()),
            Value::Null => Some("null".into()),
            _ => {
                self.issue(at, "literal", None);
                None
            }
        }
    }

    /// A `${…}` template string → CEL.
    fn template7(&mut self, v: &Value, at: &str, roots: &[(&str, &str)]) -> Option<String> {
        let Value::String(text) = v else { return self.cel_slot(v, at) };
        let mut parts: Vec<(String, Option<String>)> = vec![];
        let mut rest = text.as_str();
        let mut lit = String::new();
        let mut bad = false;
        loop {
            let Some(start) = rest.find("${") else { break };
            let Some(len) = rest[start + 2..].find('}') else { break };
            lit.push_str(&rest[..start]);
            let raw = crate::host::js_trim(&rest[start + 2..start + 2 + len]).to_string();
            let (root, tail) = match raw.find('.') {
                Some(d) => (&raw[..d], Some(&raw[d + 1..])),
                None => (raw.as_str(), None),
            };
            let path_ok = |t: &str| t.split('.').all(is_ident_any);
            let path = match (roots.iter().find(|(r, _)| *r == root), tail) {
                (Some((_, prefix)), Some(t)) if !t.is_empty() && path_ok(t) => Some(format!("{prefix}{t}")),
                _ if raw == "firedAt" && self.scope.is_some() => {
                    let sc = self.scope.as_mut().unwrap();
                    push(&mut sc.inputs, "now");
                    let now = sc.names.iter().find(|(k, _)| k == "now").map_or("now".to_string(), |(_, v)| v.clone());
                    Some(format!("text({now})"))
                }
                _ => {
                    self.issue(at, "templateVar", Some(&raw));
                    bad = true;
                    None
                }
            };
            parts.push((std::mem::take(&mut lit), path));
            rest = &rest[start + 2 + len + 1..];
        }
        if bad {
            return None;
        }
        let tail = rest;
        if parts.is_empty() {
            return Some(cel_string(text));
        }
        if parts.len() == 1 && parts[0].0.is_empty() && tail.is_empty() {
            return parts[0].1.clone();
        }
        let esc = |s: &str| s.replace('{', "{{").replace('}', "}}");
        let mut t = String::new();
        let mut args = vec![];
        for (i, (l, p)) in parts.iter().enumerate() {
            t.push_str(&format!("{}{{p{i}}}", esc(l)));
            args.push(format!("p{i}: {}", p.as_deref().unwrap_or("")));
        }
        t.push_str(&esc(tail));
        Some(format!("fill({}, {{{}}})", cel_string(&t), args.join(", ")))
    }

    fn slot(&mut self, kind: &Slot, v: &Value, at: &str) -> Option<String> {
        match kind {
            Slot::Cel => self.cel_slot(v, at),
            Slot::Template(roots) => {
                let r: Vec<(&str, &str)> = roots.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
                self.template7(v, at, &r)
            }
        }
    }

    fn cel_map(&mut self, data: Option<&Value>, at: &str, slot: &Slot) -> Map<String, Value> {
        let mut out = Map::new();
        if let Some(obj) = data.and_then(Value::as_object) {
            for (k, v) in obj {
                if let Some(e) = self.slot(slot, v, &format!("{at}/{}", escape(k))) {
                    out.insert(k.clone(), Value::String(e));
                }
            }
        }
        out
    }

    /// One host or capability call → a port step.
    fn call_step(&mut self, name: &str, args: Option<&Value>, at: &str, slot: &Slot, result: Option<&str>) -> Option<Value> {
        let port = |p: &str, call: &str, mapped: Map<String, Value>| {
            let mut m = Map::new();
            m.insert("op".into(), json!("port"));
            m.insert("port".into(), json!(p));
            m.insert("call".into(), json!(call));
            m.insert("args".into(), Value::Object(mapped));
            if let Some(r) = result {
                m.insert("let".into(), json!(r));
            }
            Value::Object(m)
        };
        let args_at = format!("{at}/args");
        if let Some(op) = lookup(UI_CALLS, name) {
            let empty = Map::new();
            let a = args.and_then(Value::as_object).unwrap_or(&empty);
            if op == "toast" {
                let mut one = Map::new();
                if let Some(m) = a.get("message") {
                    one.insert("message".into(), m.clone());
                }
                let mapped = self.cel_map(Some(&Value::Object(one)), &args_at, slot);
                return Some(self.ui_step("toast", mapped));
            }
            let mut one = Map::new();
            if let Some(m) = a.get("screen") {
                one.insert("screen".into(), m.clone());
            }
            let mut mapped = self.cel_map(Some(&Value::Object(one)), &args_at, slot);
            match a.get("params") {
                Some(Value::Object(_)) => {
                    let entries = self.cel_map(a.get("params"), &format!("{at}/args/params"), slot);
                    let text: Vec<String> = entries.iter().map(|(k, e)| format!("{}: {}", cel_string(k), e.as_str().unwrap_or(""))).collect();
                    mapped.insert("params".into(), Value::String(format!("{{{}}}", text.join(", "))));
                }
                Some(other) => {
                    if let Some(e) = self.slot(slot, other, &format!("{at}/args/params")) {
                        mapped.insert("params".into(), Value::String(e));
                    }
                }
                None => {}
            }
            return Some(self.ui_step("navigate", mapped));
        }
        if name.starts_with("harness_") || name.starts_with("app_") || matches!(name, "set" | "openUrl" | "bind") {
            self.issue(at, "uiStep", Some(name));
            return None;
        }
        if let Some(rest) = name.strip_prefix("exponential_") {
            let op = match rest.find('_') {
                Some(u) if u > 0 => format!("{}.{}", &rest[..u], &rest[u + 1..]),
                _ => rest.to_string(),
            };
            if !is_op(&op) {
                self.issue(at, "opName", Some(name));
                return None;
            }
            self.add_port("exponential", "exponential", &[&op], None, None);
            let m = self.cel_map(args, &args_at, slot);
            return Some(port("exponential", &op, m));
        }
        if name.starts_with("tools_") && name.contains("__") {
            let sep = name.find("__").unwrap();
            let tool = &name[sep + 2..];
            let id = ident(&name["tools_".len()..sep]);
            if !is_op(tool) {
                self.issue(at, "opName", Some(name));
                return None;
            }
            self.add_port(&id, "mcp", &[tool], None, None);
            let m = self.cel_map(args, &args_at, slot);
            return Some(port(&id, tool, m));
        }
        let (cap, tool) = match name.find('_') {
            Some(u) if u > 0 => (&name[..u], &name[u + 1..]),
            _ => ("", &name[name.find('_').map_or(0, |u| u + 1)..]),
        };
        if lookup(CAPABILITY_UNMAPPED, cap).is_some() {
            self.issue(at, "unmappedCapability", Some(cap));
            return None;
        }
        if cap == "http" && tool == "fetch" {
            let empty = Map::new();
            let a = args.and_then(Value::as_object).unwrap_or(&empty);
            let method = match a.get("method").and_then(Value::as_str) {
                Some(m) => strip_quotes(crate::host::js_trim(m)).to_uppercase(),
                None => "GET".into(),
            };
            if method != "GET" && method != "POST" {
                self.issue(&format!("{at}/args/method"), "httpMethod", None);
            }
            let op = if method == "POST" { "https.post" } else { "https.get" };
            let allowed: &[&str] = if op == "https.post" { &["url", "body", "contentType"] } else { &["url"] };
            let mut kept = Map::new();
            for (k, v) in a {
                if allowed.contains(&k.as_str()) {
                    kept.insert(k.clone(), v.clone());
                } else if k != "method" {
                    self.issue(&format!("{at}/args/{}", escape(k)), "httpArg", None);
                }
            }
            self.add_port("http", "net", NET_OPS, Some(json!({ "origins": [] })), None);
            let m = self.cel_map(Some(&Value::Object(kept)), &args_at, slot);
            return Some(port("http", op, m));
        }
        if let Some(kind) = lookup(CAPABILITY_PORT_KINDS, cap) {
            self.add_port(cap, kind, &[tool], Some(json!({})), None);
            let m = self.cel_map(args, &args_at, slot);
            return Some(port(cap, tool, m));
        }
        self.issue(at, "unknownCall", Some(name));
        None
    }

    /// A `ui` port step.
    fn ui_step(&mut self, op: &str, args: Map<String, Value>) -> Value {
        self.add_port("ui", "ui", &[op], Some(json!({})), None);
        json!({ "op": "port", "port": "ui", "call": op, "args": args })
    }

    /// The query of the one record whose id is `expr`: (let name, loop var, step).
    fn by_id_query(&mut self, kind7: &str, expr: &str) -> (String, String, Value) {
        let n = self.counter;
        self.counter += 1;
        let name = format!("_u{n}");
        let step = json!({ "op": "let", "name": name, "query": { "kind": kind7, "where": format!("id == ({expr})"), "limit": 1 } });
        (name, format!("_r{n}"), step)
    }

    /// A records write → its steps.
    fn write_steps(&mut self, up: &Map<String, Value>, at: &str, params: &mut [Param], slot: &Slot, template: bool) -> Option<Vec<Value>> {
        let kind = up.get("kind").and_then(Value::as_str).unwrap_or("");
        let Some(kind7) = self.kind7(kind) else {
            self.issue(&format!("{at}/kind"), "unknownKind", Some(kind));
            return None;
        };
        let fields = self.cel_map(up.get("data"), &format!("{at}/data"), slot);
        let Some(id) = up.get("id") else {
            return Some(vec![json!({ "op": "insert", "kind": kind7, "fields": fields })]);
        };
        if let Some(target) = param_ref(id, template) {
            if ref_param(params, &target, &kind7) {
                // #VAPP-334: an OPTIONAL id param creates when it is left out or "" (VAPP-206), patches when it names a row.
                if params.iter().any(|p| p.name == target && p.ty.ends_with('?')) {
                    return Some(vec![json!({ "op": "if", "cond": format!("{target} != null"), "then": [{ "op": "update", "target": target, "fields": fields }], "else": [{ "op": "insert", "kind": kind7, "fields": fields }] })]);
                }
                return Some(vec![json!({ "op": "update", "target": target, "fields": fields })]);
            }
        }
        let expr = self.slot(slot, id, &format!("{at}/id"))?;
        let (name, each, step) = self.by_id_query(&kind7, &expr);
        self.warn(&format!("{at}/id"), "upsertQuery", None);
        Some(vec![
            step,
            json!({ "op": "if", "cond": format!("size({name}) > 0"), "then": [{ "op": "for", "var": each, "in": name, "steps": [{ "op": "update", "target": each, "fields": fields }] }], "else": [{ "op": "insert", "kind": kind7, "fields": fields }] }),
        ])
    }

    /// The kind a delete names when the format 6 step does not.
    fn delete_kind(&self, param: Option<&str>, surface: &[String]) -> Option<String> {
        if let Some(k) = param.and_then(|p| self.kind7(p)) {
            return Some(k);
        }
        let mut kinds: Vec<String> = vec![];
        for p in surface {
            if let Some(q) = self.surface_of(p) {
                push(&mut kinds, &q.kind);
            }
        }
        if kinds.len() == 1 {
            return self.kind7(&kinds[0]);
        }
        let all: Vec<&Value> = self.kinds.values().collect();
        if all.len() == 1 {
            all[0].as_str().map(String::from)
        } else {
            None
        }
    }

    fn convert_steps(&mut self, steps: Option<&Value>, at: &str, params: &mut Vec<Param>) -> Vec<Value> {
        let mut out: Vec<Value> = vec![];
        let Some(steps) = steps.and_then(Value::as_array) else { return out };
        let mut deletes: Vec<(usize, String, String)> = vec![];
        for (i, step) in steps.iter().enumerate() {
            let p = format!("{at}/{i}");
            let Some(st) = step.as_object() else {
                self.issue(&p, "step", None);
                continue;
            };
            if let Some(req) = st.get("require") {
                let Some(expr) = self.cel_slot(req, &format!("{p}/require")) else { continue };
                let mut m = Map::new();
                m.insert("op".into(), json!("require"));
                m.insert("expr".into(), json!(expr));
                if let Some(msg) = st.get("message").and_then(Value::as_str) {
                    m.insert("else".into(), json!(cel_string(msg)));
                }
                out.push(Value::Object(m));
            } else if let Some(up) = st.get("records_upsert").and_then(Value::as_object) {
                if let Some(s) = self.write_steps(up, &format!("{p}/records_upsert"), params, &Slot::Cel, false) {
                    out.extend(s);
                }
            } else if let Some(del) = st.get("records_delete").and_then(Value::as_object) {
                let id_at = format!("{p}/records_delete/id");
                let Some(id) = del.get("id").cloned() else {
                    self.issue(&id_at, "literal", None);
                    continue;
                };
                if let Some(target) = param_ref(&id, false) {
                    deletes.push((out.len(), id_at, target.clone()));
                    out.push(json!({ "op": "delete", "target": target }));
                    continue;
                }
                let Some(expr) = self.cel_slot(&id, &id_at) else { continue };
                let surface = self.last_surface.clone();
                let Some(kind7) = self.delete_kind(None, &surface) else {
                    self.issue(&id_at, "deleteKind", None);
                    continue;
                };
                let (name, each, step) = self.by_id_query(&kind7, &expr);
                self.warn(&id_at, "deleteQuery", Some(&kind7));
                out.push(step);
                out.push(json!({ "op": "for", "var": each, "in": name, "steps": [{ "op": "delete", "target": each }] }));
            } else if let Some(set) = st.get("set").and_then(Value::as_object) {
                let Some(path) = set.get("path").and_then(Value::as_str) else {
                    self.issue(&p, "step", None);
                    continue;
                };
                let value = match set.get("value") {
                    Some(Value::String(_)) => self.cel_slot(&set["value"], &format!("{p}/set/value")),
                    Some(v) => Some(json_cel(v)),
                    None => Some("null".into()),
                };
                let Some(value) = value else { continue };
                let mut args = Map::new();
                args.insert("path".into(), json!(cel_string(path)));
                args.insert("value".into(), json!(value));
                let s = self.ui_step("setSurface", args);
                out.push(s);
            } else if let Some(call) = st.get("call").and_then(Value::as_str) {
                let empty = json!({});
                let args = st.get("args").filter(|a| !a.is_null()).unwrap_or(&empty);
                if let Some(s) = self.call_step(call, Some(args), &p, &Slot::Cel, st.get("result").and_then(Value::as_str)) {
                    out.push(s);
                }
            } else {
                self.issue(&p, "step", None);
            }
        }
        for (i, id_at, target) in deletes.into_iter().rev() {
            if params.iter().find(|x| x.name == target).is_some_and(|x| x.ty.starts_with("Ref<")) {
                continue;
            }
            let kind7 = if params.iter().any(|x| x.name == target) { self.delete_kind(Some(&target), &[]) } else { None };
            match kind7 {
                Some(k) => {
                    ref_param(params, &target, &k);
                    self.warn(&id_at, "deleteKind", Some(&k));
                }
                None => {
                    self.issue(&id_at, "deleteKind", None);
                    out.remove(i);
                }
            }
        }
        out
    }

    /// Run `convert` as one action: surface queries first, inputs as params.
    fn in_action(&mut self, at: &str, params: &mut Vec<Param>, convert: impl FnOnce(&mut Ctx, &mut Vec<Param>) -> Option<Vec<Value>>) -> Option<Vec<Value>> {
        let names: Vec<(String, String)> = ACTION_INPUTS.iter().map(|(n, _)| ((*n).to_string(), if params.iter().any(|x| x.name == *n) { format!("_{n}") } else { (*n).to_string() })).collect();
        self.scope = Some(Scope { surface: vec![], inputs: vec![], names: names.clone() });
        let steps = convert(self, params);
        let scope = self.scope.take().unwrap();
        let steps = steps?;
        let mut lets: Vec<Value> = vec![];
        let mut scope = scope;
        let reads = Value::Array(steps.clone()).to_string();
        for p in &scope.surface.clone() {
            let q = self.surface_of(p).cloned().unwrap();
            let fields = self.fields.iter().find(|(k, _)| *k == q.kind).map(|(_, f)| f.clone()).unwrap_or_default();
            let order_by: Vec<&(String, bool)> = q.order_by.iter().filter(|(f, _)| fields.contains(f)).collect();
            if order_by.len() < q.order_by.len() {
                self.warn(at, "surfaceOrder", Some(p));
            }
            let mut query = Map::new();
            query.insert("kind".into(), json!(self.kind7(&q.kind)));
            // The month view: the rows whose field starts with this month (`${month}` = the host's today).
            if let Some(m) = &q.month {
                push(&mut scope.inputs, "today");
                let today = names.iter().find(|(k, _)| k == "today").map(|(_, v)| v.clone()).unwrap();
                // `self.` so an action param of the field's name does not shadow it.
                let f = format!("self.{m}");
                let mut wh = format!("startsWith(text({f}), formatDate({today}, \"yyyy-MM\"))");
                if self.optional.iter().any(|(k, o)| *k == q.kind && o.contains(m)) {
                    wh = format!("{f} != null && {wh}");
                }
                query.insert("where".into(), Value::String(wh));
            }
            if !order_by.is_empty() {
                query.insert("orderBy".into(), Value::Array(order_by.iter().map(|(f, d)| json!({ "field": f, "desc": d })).collect()));
            }
            query.insert("limit".into(), json!(q.limit));
            lets.push(json!({ "op": "let", "name": format!("_d_{p}"), "query": query }));
            self.warn(at, "surfaceQuery", Some(p));
            // A row's author (a format 6 row key): the host fills the kind's `authorId` (#VAPP-328).
            if reads_author(&reads) {
                push(&mut self.author_kinds, &q.kind);
            }
        }
        for n in &scope.inputs {
            let name = names.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone()).unwrap();
            params.push(Param { name: name.clone(), ty: lookup(ACTION_INPUTS, n).unwrap_or("").into(), max: None });
            self.warn(at, "inputParam", Some(&name));
        }
        lets.extend(steps);
        Some(lets)
    }

    /// A binding run → the steps of its action (`Err(())` = a records read of an expose).
    fn run_steps(&mut self, run: Option<&Value>, at: &str, params: &mut [Param], roots: Vec<(String, String)>) -> Result<Option<Vec<Value>>, ()> {
        let expose = roots.iter().any(|(r, _)| r == "input");
        let slot = Slot::Template(roots);
        let Some(run) = run.and_then(Value::as_object) else {
            self.issue(at, "run", None);
            return Ok(None);
        };
        if let Some(r) = run.get("records").and_then(Value::as_object) {
            if r.get("op").and_then(Value::as_str) != Some("upsert") {
                if expose && matches!(r.get("op").and_then(Value::as_str), Some("list" | "get")) {
                    return Err(());
                }
                let op = match r.get("op") {
                    Some(Value::String(s)) => s.clone(),
                    Some(v) => crate::json::to_js_string(v),
                    None => "undefined".into(),
                };
                self.issue(&format!("{at}/records"), "exposeRead", Some(&op));
                return Ok(None);
            }
            return Ok(self.write_steps(r, &format!("{at}/records"), params, &slot, true));
        }
        if let Some(action) = run.get("action").and_then(Value::as_str) {
            let empty = json!({});
            let args = run.get("args").filter(|a| !a.is_null()).unwrap_or(&empty);
            return Ok(self.call_step(action, Some(args), &format!("{at}/action"), &slot, None).map(|s| vec![s]));
        }
        if let (Some(up), Some(tool)) = (run.get("upstream").and_then(Value::as_str), run.get("tool").and_then(Value::as_str)) {
            let name = ident(up);
            if !is_op(tool) {
                self.issue(&format!("{at}/tool"), "opName", Some(tool));
                return Ok(None);
            }
            self.add_port(&name, "mcp", &[tool], Some(json!({ "server": up })), None);
            let args = self.cel_map(run.get("args"), &format!("{at}/args"), &slot);
            return Ok(Some(vec![json!({ "op": "port", "port": name, "call": tool, "args": args })]));
        }
        if let Some(agent) = run.get("agent").and_then(Value::as_str) {
            self.issue(&format!("{at}/agent"), "agentHandoff", Some(agent));
            return Ok(None);
        }
        self.issue(at, "run", None);
        Ok(None)
    }

    /// The surface bindings an action may read as a query (see convert6to7.ts `surfaceQueries`).
    fn surface_queries(&self, templates: Option<&Value>, queries: Option<&Map<String, Value>>) -> Vec<(String, SurfaceQuery)> {
        let mut seen: Vec<(String, Option<String>)> = vec![];
        if let Some(t) = templates.and_then(Value::as_object) {
            for tpl in t.values() {
                for b in tpl.get("bindings").and_then(Value::as_array).into_iter().flatten() {
                    let (Some(path), Some(source)) = (b.get("path").and_then(Value::as_str), b.get("source").and_then(Value::as_str)) else { continue };
                    let Some(p) = path.strip_prefix('/').filter(|p| is_ident_any(p)) else { continue };
                    match seen.iter_mut().find(|(k, _)| k == p) {
                        Some((_, v)) => {
                            if v.as_deref() != Some(source) {
                                *v = None;
                            }
                        }
                        None => seen.push((p.into(), Some(source.into()))),
                    }
                }
            }
        }
        let mut out = vec![];
        for (p, source) in seen {
            let Some(rest) = source.as_deref().and_then(|s| s.strip_prefix("records:")) else { continue };
            let (kind, query) = match rest.find('?') {
                Some(q) => (&rest[..q], &rest[q + 1..]),
                None => (rest, ""),
            };
            if !kind.starts_with(|c: char| c.is_ascii_lowercase()) || !kind.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') || self.kind7(kind).is_none() {
                continue;
            }
            let params = form_params(query);
            if params.len() == 1 && params[0].0 == "query" {
                if let Some(q) = self.named_query(kind, queries.and_then(|q| q.get(&params[0].1))) {
                    out.push((p, q));
                }
                continue;
            }
            if params.iter().any(|(k, _)| k != "sort" && k != "order" && k != "limit") {
                continue;
            }
            let get = |k: &str| params.iter().find(|(x, _)| x == k).map(|(_, v)| v.clone());
            let limit = match get("limit") {
                None => QUERY_LIMIT_DEFAULT,
                Some(l) => match js_number(&l) {
                    Some(n) if n.fract() == 0.0 && n >= 1.0 => (n as u64).min(QUERY_LIMIT_MAX),
                    _ => QUERY_LIMIT_DEFAULT,
                },
            };
            out.push((p, SurfaceQuery { kind: kind.into(), order_by: vec![(get("sort").unwrap_or("createdAt".into()), get("order").as_deref().unwrap_or("desc") != "asc")], limit, month: None }));
        }
        out
    }

    /// A named format 6 query (`queries.<name>`) a surface query keeps (see convert6to7.ts `namedQuery`).
    fn named_query(&self, kind: &str, q: Option<&Value>) -> Option<SurfaceQuery> {
        let q = q?.as_object()?;
        if q.get("from").and_then(Value::as_str) != Some(kind) || q.keys().any(|k| !["from", "sort", "limit", "month"].contains(&k.as_str())) {
            return None;
        }
        let mut order_by = vec![];
        match q.get("sort") {
            None => order_by.push(("createdAt".to_string(), true)),
            Some(sort) => {
                let list: Vec<Value> = match sort {
                    Value::String(_) => vec![sort.clone()],
                    Value::Array(a) => a.clone(),
                    _ => return None,
                };
                for e in &list {
                    let (field, order) = match e {
                        Value::String(f) => (Some(f.clone()), Some("asc".to_string())),
                        Value::Array(a) if a.len() <= 2 => (a.first().and_then(Value::as_str).map(String::from), if a.len() > 1 { a[1].as_str().map(String::from) } else { Some("asc".into()) }),
                        _ => (None, None),
                    };
                    let (Some(field), Some(order)) = (field, order) else { return None };
                    if order != "asc" && order != "desc" {
                        return None;
                    }
                    order_by.push((field, order == "desc"));
                }
            }
        }
        let limit = match q.get("limit") {
            None => QUERY_LIMIT_DEFAULT,
            Some(Value::Number(n)) => {
                let f = n.as_f64()?;
                if f.fract() != 0.0 || f < 1.0 {
                    return None;
                }
                (f as u64).min(QUERY_LIMIT_MAX)
            }
            Some(_) => return None,
        };
        let month = match q.get("month") {
            None => None,
            Some(v) => {
                let v = v.as_object()?;
                let field = v.get("field").and_then(Value::as_str)?;
                let known = self.fields.iter().find(|(k, _)| k == kind).is_some_and(|(_, f)| f.iter().any(|x| x == field));
                if v.keys().any(|k| k != "field" && k != "key") || !known {
                    return None;
                }
                if v.get("key").is_some_and(|k| k.as_str() != Some("${month}")) {
                    return None;
                }
                Some(field.to_string())
            }
        };
        Some(SurfaceQuery { kind: kind.into(), order_by, limit, month })
    }

    fn rewrite_ui(&self, v: &Value) -> Value {
        match v {
            Value::String(s) => Value::String(self.records_source(s)),
            Value::Array(a) => Value::Array(a.iter().map(|x| self.rewrite_ui(x)).collect()),
            Value::Object(o) => {
                // a RecordForm's or RecordTable's `kind` naming a kind → its format 7 name
                let is_macro = matches!(o.get("component").and_then(Value::as_str), Some("RecordForm" | "RecordTable"));
                Value::Object(
                o.iter()
                    .map(|(k, x)| {
                        let nv = match (k.as_str(), x.as_str()) {
                            ("@call", Some(name)) if name.starts_with("harness_") => Value::String(format!("app_{}", &name[8..])),
                            ("kind", Some(kind)) if is_macro && self.kind7(kind).is_some() => Value::String(self.kind7(kind).unwrap()),
                            _ => self.rewrite_ui(x),
                        };
                        (k.clone(), nv)
                    })
                    .collect(),
                )
            }
            _ => v.clone(),
        }
    }

    fn records_source(&self, s: &str) -> String {
        let Some(rest) = s.strip_prefix("records:") else { return s.into() };
        let n = rest.chars().take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_').count();
        let kind = &rest[..n];
        if !kind.starts_with(|c: char| c.is_ascii_lowercase()) {
            return s.into();
        }
        match self.kind7(kind) {
            Some(k7) => format!("records:{k7}{}", &rest[n..]),
            None => s.into(),
        }
    }
}

/// `[A-Za-z_][A-Za-z0-9_]*` without the 64 cap.
fn is_ident_any(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(is_start) && cs.all(is_part)
}

/// Strip one leading and one trailing quote (`'`/`"`), like the TS regex.
fn strip_quotes(s: &str) -> String {
    let s = s.strip_prefix(['\'', '"']).unwrap_or(s);
    s.strip_suffix(['\'', '"']).unwrap_or(s).to_string()
}

enum Slot {
    Cel,
    Template(Vec<(String, String)>),
}

/// `params.x` alone (or `${input.x}`) → `x`.
fn param_ref(v: &Value, template: bool) -> Option<String> {
    let t = crate::host::js_trim(v.as_str()?);
    let rest = if template { t.strip_prefix("${input.")?.strip_suffix('}')? } else { t.strip_prefix("params.")? };
    is_ident_any(rest).then(|| rest.to_string())
}

fn ref_param(params: &mut [Param], name: &str, kind7: &str) -> bool {
    match params.iter_mut().find(|p| p.name == name) {
        Some(p) => {
            p.ty = if p.ty.ends_with('?') { format!("Ref<{kind7}>?") } else { format!("Ref<{kind7}>") };
            true
        }
        None => false,
    }
}

fn uses_of(steps: &[Value]) -> Vec<Value> {
    fn walk(steps: &[Value], out: &mut Vec<Value>) {
        for s in steps {
            if s["op"] == "port" && !out.contains(&s["port"]) {
                out.push(s["port"].clone());
            }
            for key in ["steps", "then", "else"] {
                if let Some(a) = s.get(key).and_then(Value::as_array) {
                    walk(a, out);
                }
            }
        }
    }
    let mut out = vec![];
    walk(steps, &mut out);
    out
}

/// `application/x-www-form-urlencoded` pairs, as `URLSearchParams` reads them.
fn form_params(query: &str) -> Vec<(String, String)> {
    let decode = |s: &str| -> String {
        let b = s.replace('+', " ").into_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
            out.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| match p.find('=') {
            Some(e) => (decode(&p[..e]), decode(&p[e + 1..])),
            None => (decode(p), String::new()),
        })
        .collect()
}

/// JavaScript's `Number(text)` for plain decimal text (else None).
fn js_number(text: &str) -> Option<f64> {
    let t = crate::host::js_trim(text);
    if t.is_empty() {
        return Some(0.0);
    }
    t.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn params_json(params: &[Param]) -> Value {
    Value::Array(
        params
            .iter()
            .map(|p| match p.max {
                Some(max) => json!({ "name": p.name, "type": p.ty, "max": max }),
                None => json!({ "name": p.name, "type": p.ty }),
            })
            .collect(),
    )
}

/// Upstream tools the templates read (`upstream:<server>/<tool>…`).
fn upstream_tools(v: &Value, out: &mut Vec<(String, Vec<String>)>) {
    match v {
        Value::String(s) => {
            if let Some(rest) = s.strip_prefix("upstream:") {
                let server_end = rest.find(['/', '?']);
                if let Some(e) = server_end.filter(|e| *e > 0 && rest.as_bytes()[*e] == b'/') {
                    let server = &rest[..e];
                    let tail = &rest[e + 1..];
                    let tool = &tail[..tail.find('?').unwrap_or(tail.len())];
                    if !tool.is_empty() {
                        let entry = match out.iter().position(|(k, _)| k == server) {
                            Some(i) => &mut out[i].1,
                            None => {
                                out.push((server.into(), vec![]));
                                &mut out.last_mut().unwrap().1
                            }
                        };
                        if !entry.iter().any(|t| t == tool) {
                            entry.push(tool.into());
                        }
                    }
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| upstream_tools(x, out)),
        Value::Object(o) => o.values().for_each(|x| upstream_tools(x, out)),
        _ => {}
    }
}

/// A format 6 test row id → a format 7 record id (32 hex).
pub fn test_record_id(id: &str) -> String {
    blake3::hash(format!("exp.test.id.v1{id}").as_bytes()).to_hex()[..32].to_string()
}
const TEST_NOW: &str = "2026-01-01T00:00:00.000Z";
const TEST_AS: &str = "member";

/// The port and op a format 6 capability or tool call becomes, or None.
fn port_of(name: &str) -> Option<(String, String)> {
    if name.starts_with("tools_") && name.contains("__") {
        let sep = name.find("__").unwrap();
        return Some((ident(&name["tools_".len()..sep]), name[sep + 2..].to_string()));
    }
    if let Some(rest) = name.strip_prefix("exponential_") {
        let u = rest.find('_').filter(|u| *u > 0)?;
        return Some(("exponential".into(), format!("{}.{}", &rest[..u], &rest[u + 1..])));
    }
    let u = name.find('_').filter(|u| *u > 0)?;
    let cap = &name[..u];
    (lookup(CAPABILITY_PORT_KINDS, cap).is_some() && cap != "http").then(|| (cap.to_string(), name[u + 1..].to_string()))
}

/// Every string equal to a given format 6 id → its format 7 id.
fn map_ids(v: &Value, ids: &Map<String, Value>) -> Value {
    match v {
        Value::String(s) => ids.get(s).cloned().unwrap_or_else(|| v.clone()),
        Value::Array(a) => Value::Array(a.iter().map(|x| map_ids(x, ids)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), map_ids(x, ids))).collect()),
        _ => v.clone(),
    }
}

/// A format 6 row → its format 7 JSON form.
fn test_row(row: &Map<String, Value>, fields: &Map<String, Value>, ids: &Map<String, Value>, partial: bool) -> Map<String, Value> {
    let mut out = Map::new();
    for (k, v) in row {
        if k == "id" {
            if let Some(m) = v.as_str().and_then(|s| ids.get(s)) {
                out.insert("id".into(), m.clone());
            }
            continue;
        }
        let Some(f) = fields.get(k) else { continue };
        if f.get("computed").is_some() {
            continue;
        }
        out.insert(k.clone(), map_ids(&json_form(f["type"].as_str().unwrap_or(""), v), ids));
    }
    if !partial && !out.contains_key("id") {
        if let Some(id) = row.get("id").and_then(Value::as_str) {
            out.insert("id".into(), Value::String(test_record_id(id)));
        }
    }
    out
}

impl Ctx {
    fn has_issue_at(&self, at: &str) -> bool {
        let prefix = format!("{at}/");
        self.issues.iter().any(|x| x["path"].as_str().is_some_and(|p| p == at || p.starts_with(&prefix)))
    }

    /// Format 6 action tests → format 7 `tests`; expression and query tests → `query_tests`.
    fn convert_tests(&mut self, tests: &[Value], pkg: &Map<String, Value>, records: &Map<String, Value>, actions: &[(String, Value)], query_tests: &mut Vec<Value>) -> Vec<Value> {
        let mut out = vec![];
        let empty = Map::new();
        let actions6 = pkg.get("actions").and_then(Value::as_object).unwrap_or(&empty);
        let fields_of = |kind7: &str| -> Map<String, Value> { records.get(kind7).and_then(|r| r.get("fields")).and_then(Value::as_object).cloned().unwrap_or_default() };
        for (i, raw) in tests.iter().enumerate() {
            let at = format!("/tests/{i}");
            let t = raw.as_object().cloned().unwrap_or_default();
            if t.get("expr").is_some() || t.get("query").is_some() {
                let mut kept = self.rewrite_ui(&Value::Object(t.clone()));
                if let Some(recs) = kept.get("records").and_then(Value::as_object) {
                    let renamed: Map<String, Value> = recs.iter().map(|(k, v)| (self.kind7(k).unwrap_or_else(|| k.clone()), v.clone())).collect();
                    kept["records"] = Value::Object(renamed);
                }
                query_tests.push(kept);
                self.warn(&at, "queryTest", None);
                continue;
            }
            let Some(run) = t.get("action").and_then(Value::as_object) else {
                self.issue(&at, "test", None);
                continue;
            };
            let name = run.get("name").and_then(Value::as_str).unwrap_or("");
            let Some((_, action7)) = actions.iter().find(|(n, _)| n == name) else {
                self.issue(&at, "test", None);
                continue;
            };
            if t.get("as").is_some() || t.get("role").is_some() {
                self.issue(&at, "testAccess", None);
                continue;
            }
            let steps6: Vec<Value> = actions6.get(name).and_then(|a| a.get("steps")).and_then(Value::as_array).cloned().unwrap_or_default();
            // Port answers.
            let mut inputs: Vec<Value> = vec![];
            if let Some(res) = run.get("results") {
                let results = res.as_object().cloned().unwrap_or_default();
                let mut bad = false;
                for s in &steps6 {
                    let (Some(call), Some(result)) = (s.get("call").and_then(Value::as_str), s.get("result").and_then(Value::as_str)) else { continue };
                    let Some(answer) = results.get(result) else { continue };
                    match port_of(call) {
                        Some((port, op)) => inputs.push(json!({ "port": port, "op": op, "result": answer })),
                        None => {
                            self.issue(&format!("{at}/action/results/{}", escape(result)), "testPortResult", None);
                            bad = true;
                            break;
                        }
                    }
                }
                if bad {
                    continue;
                }
                if inputs.len() != results.len() {
                    self.issue(&format!("{at}/action/results"), "testPortResult", None);
                    continue;
                }
            }
            // Given.
            let mut ids = Map::new();
            let seed = t.get("records").and_then(Value::as_object).cloned().unwrap_or_default();
            for rows in seed.values() {
                for r in rows.as_array().into_iter().flatten() {
                    if let Some(id) = r.get("id").and_then(Value::as_str) {
                        ids.insert(id.into(), Value::String(test_record_id(id)));
                    }
                }
            }
            let mut state: Vec<(String, Vec<Map<String, Value>>)> = vec![];
            let push_row = |state: &mut Vec<(String, Vec<Map<String, Value>>)>, k: &str, row: Map<String, Value>| match state.iter_mut().find(|(n, _)| n == k) {
                Some((_, rows)) => rows.push(row),
                None => state.push((k.into(), vec![row])),
            };
            let mut bad = false;
            for (kind, rows) in &seed {
                let (Some(kind7), Some(rows)) = (self.kind7(kind), rows.as_array()) else {
                    self.issue(&format!("{at}/records/{}", escape(kind)), "test", None);
                    bad = true;
                    break;
                };
                let fields = fields_of(&kind7);
                // A row the test's member could not read (format 6 filtered it by the kind's read policy) is not in the state.
                let author_only = records.get(&kind7).and_then(|r| r.get("policy")).and_then(Value::as_object).is_some_and(|p| p.get("read").and_then(Value::as_str) == Some("author"));
                for (j, r) in rows.iter().enumerate() {
                    let Some(r) = r.as_object() else { continue };
                    if author_only && r.get("author").and_then(Value::as_str).is_some_and(|a| a != TEST_AS) {
                        continue;
                    }
                    let mut row = test_row(r, &fields, &ids, false);
                    if !row.contains_key("id") {
                        row.insert("id".into(), Value::String(test_record_id(&format!("{kind}/{j}"))));
                    }
                    push_row(&mut state, &kind7, row);
                }
            }
            if bad {
                continue;
            }
            let data = run.get("data").and_then(Value::as_object).cloned().unwrap_or_default();
            for (p, v) in &data {
                let q = self.surface_of(p).cloned();
                let rows = v.get("rows").and_then(Value::as_array);
                let (Some(q), Some(rows)) = (q, rows.filter(|_| v.as_object().is_some_and(|o| o.len() == 1))) else {
                    self.issue(&format!("{at}/action/data/{}", escape(p)), "testSurface", None);
                    bad = true;
                    break;
                };
                let kind7 = self.kind7(&q.kind).unwrap();
                let fields = fields_of(&kind7);
                for (j, r) in rows.iter().enumerate() {
                    let Some(r) = r.as_object() else { continue };
                    let mut row = test_row(r, &fields, &ids, true);
                    // A surface row is a view of a seeded record: one with its id, or the first whose fields it all equals.
                    let seeded: &[Map<String, Value>] = state.iter().find(|(n, _)| *n == kind7).map_or(&[], |(_, rows)| rows.as_slice());
                    let same = match row.get("id") {
                        Some(id) => seeded.iter().any(|x| x.get("id") == Some(id)),
                        None => seeded.iter().any(|x| row.iter().all(|(k, v)| x.get(k).is_some_and(|xv| canonical_json(xv) == canonical_json(v)))),
                    };
                    if same {
                        continue;
                    }
                    if !row.contains_key("id") {
                        let key = r.get("id").and_then(Value::as_str).map_or(format!("{p}/{j}"), String::from);
                        row.insert("id".into(), Value::String(test_record_id(&key)));
                    }
                    push_row(&mut state, &kind7, row);
                }
            }
            if bad || self.has_issue_at(&at) {
                continue;
            }
            for (_, rows) in state.iter_mut() {
                rows.sort_by(|a, b| a["id"].as_str().unwrap_or("").cmp(b["id"].as_str().unwrap_or("")));
            }
            // Run.
            let now = t.get("now").and_then(Value::as_str).unwrap_or(TEST_NOW).to_string();
            let params = run.get("params").and_then(Value::as_object).cloned().unwrap_or_default();
            let mut args = Map::new();
            for p in action7["params"].as_array().into_iter().flatten() {
                let (pname, ptype) = (p["name"].as_str().unwrap_or(""), p["type"].as_str().unwrap_or(""));
                let base = pname.strip_prefix('_').unwrap_or(pname);
                let input = lookup(ACTION_INPUTS, base).filter(|ty| *ty == ptype && !params.contains_key(pname));
                if input.is_some() {
                    let v = match base {
                        "now" => now.clone(),
                        "today" => now.chars().take(10).collect(),
                        _ => TEST_AS.into(),
                    };
                    args.insert(pname.into(), Value::String(v));
                } else if pname == CLEARED_INPUT.0 && ptype == CLEARED_INPUT.1 {
                    let emptied: Vec<&Value> = action7["params"].as_array().into_iter().flatten().filter(|x| x["type"].as_str().is_some_and(|t| t.ends_with('?')) && x["name"].as_str().and_then(|n| params.get(n)).and_then(Value::as_str) == Some("")).map(|x| &x["name"]).collect();
                    if !emptied.is_empty() {
                        args.insert(pname.into(), json!(emptied));
                    }
                } else if ptype.ends_with('?') && params.get(pname).and_then(Value::as_str) == Some("") {
                    args.insert(pname.into(), Value::Null);
                } else if let Some(v) = params.get(pname) {
                    args.insert(pname.into(), map_ids(&json_form(ptype, v), &ids));
                }
            }
            // Expect.
            let e = t.get("expect").and_then(Value::as_object).cloned().unwrap_or_default();
            let mut expect = Map::new();
            if let Some(err) = e.get("error").and_then(Value::as_str) {
                if !steps6.iter().any(|s| s.get("message").and_then(Value::as_str) == Some(err)) {
                    self.issue(&format!("{at}/expect/error"), "testError", None);
                    continue;
                }
                expect.insert("outcome".into(), json!("rolledBack"));
                expect.insert("code".into(), json!("require"));
                expect.insert("message".into(), json!(err));
            } else {
                expect.insert("outcome".into(), json!("committed"));
                if let Some(recs) = e.get("records").and_then(Value::as_object) {
                    let mut out_recs = Map::new();
                    for (kind, rows) in recs {
                        let (Some(kind7), Some(rows)) = (self.kind7(kind), rows.as_array()) else {
                            self.issue(&format!("{at}/expect/records/{}", escape(kind)), "test", None);
                            bad = true;
                            break;
                        };
                        let fields = fields_of(&kind7);
                        out_recs.insert(kind7, Value::Array(rows.iter().map(|r| r.as_object().map_or(r.clone(), |o| Value::Object(test_row(o, &fields, &ids, true)))).collect()));
                    }
                    if bad {
                        continue;
                    }
                    expect.insert("records".into(), Value::Object(out_recs));
                }
                let mut effects: Vec<Value> = vec![];
                for s in e.get("sets").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object) {
                    let mut a = Map::new();
                    if let Some(p) = s.get("path") {
                        a.insert("path".into(), p.clone());
                    }
                    if let Some(v) = s.get("value") {
                        a.insert("value".into(), map_ids(v, &ids));
                    }
                    effects.push(json!({ "port": "ui", "op": "setSurface", "args": a }));
                }
                for c in e.get("calls").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object) {
                    let op = match c.get("name").and_then(Value::as_str) {
                        Some(n) => lookup(UI_CALLS, n),
                        None => Some("toast"),
                    };
                    let Some(op) = op else {
                        self.issue(&format!("{at}/expect/calls"), "testError", None);
                        bad = true;
                        break;
                    };
                    let args = c.get("args").filter(|a| !a.is_null()).map_or(json!({}), |a| map_ids(a, &ids));
                    effects.push(json!({ "port": "ui", "op": op, "args": args }));
                }
                if bad {
                    continue;
                }
                if !effects.is_empty() {
                    expect.insert("effects".into(), Value::Array(effects));
                }
                if e.get("calls").and_then(Value::as_array).is_some_and(|c| c.is_empty()) {
                    self.warn(&format!("{at}/expect/calls"), "testNoCalls", None);
                }
            }
            if self.has_issue_at(&at) {
                continue;
            }
            let mut given = Map::new();
            given.insert("state".into(), Value::Object(state.into_iter().map(|(k, rows)| (k, Value::Array(rows.into_iter().map(Value::Object).collect()))).collect()));
            if !inputs.is_empty() {
                // Port answers name seeded rows by their format 7 ids too (#VAPP-338).
                let inputs = inputs
                    .into_iter()
                    .map(|mut x| {
                        if let Some(r) = x.get_mut("result") {
                            *r = map_ids(r, &ids);
                        }
                        x
                    })
                    .collect();
                given.insert("inputs".into(), Value::Array(inputs));
            }
            let test_name = t.get("name").and_then(Value::as_str).map_or(format!("test {i}"), String::from);
            out.push(json!({ "name": test_name, "given": given, "run": { "action": name, "args": args, "origin": "gesture", "now": now, "rand": "0".repeat(64), "device": "test" }, "expect": expect }));
        }
        out
    }
}

/// #VAPP-316: `https://ui.exponential.at/catalogs/packages/<id>/v<major>` →
/// (id, major): a bundled catalog's format 7 name.
fn catalog_url(url: &str) -> Option<(String, u64)> {
    let rest = url.strip_prefix("https://ui.exponential.at/catalogs/packages/")?;
    let (id, v) = rest.split_once("/v")?;
    let mut chars = id.chars();
    let id_ok = id.len() <= 64 && chars.next().is_some_and(|c| c.is_ascii_lowercase()) && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let v_ok = !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()) && (v == "0" || !v.starts_with('0'));
    if id_ok && v_ok {
        v.parse().ok().map(|m| (id.to_string(), m))
    } else {
        None
    }
}

const HANDLED: &[&str] = &[
    "formatVersion", "id", "name", "version", "catalogId", "templates", "functions", "sources", "theme", "icon", "description", "records", "tools", "extensions", "catalogs", "exposes", "upstreams", "queries", "migrations", "actions", "tests", "screens", "share", "capabilities",
];

/// What [`convert_package6`] answers: `{envelope, assets, issues}`.
pub fn convert_package6(input: &Value) -> Value {
    let mut ctx = Ctx::default();
    let file = input.get("file").and_then(Value::as_object);
    let empty = Map::new();
    let pkg: &Map<String, Value> = file.and_then(|f| f.get("package")).and_then(Value::as_object).or_else(|| input.get("package").and_then(Value::as_object)).unwrap_or(&empty);
    let app = file.and_then(|f| f.get("app")).and_then(Value::as_object).unwrap_or(&empty);
    let fv = pkg.get("formatVersion");
    if !fv.is_some_and(|v| v.as_f64() == Some(6.0)) {
        let d = match fv {
            None => "undefined".into(),
            Some(v) => crate::json::to_js_string(v),
        };
        ctx.issue("/formatVersion", "formatVersion", Some(&d));
    }
    for key in pkg.keys() {
        if !HANDLED.contains(&key.as_str()) {
            ctx.issue(&format!("/{}", escape(key)), "unknownKey", None);
        }
    }

    // Records.
    let records6 = pkg.get("records").and_then(Value::as_object).cloned().unwrap_or_default();
    for kind in records6.keys() {
        ctx.kinds.insert(kind.clone(), Value::String(kind_name7(kind)));
    }
    let mut records = Map::new();
    let mut invariants: Vec<Value> = vec![];
    for (kind, raw) in &records6 {
        let at = format!("/records/{}", escape(kind));
        let k = raw.as_object().cloned().unwrap_or_default();
        let kind7 = ctx.kind7(kind).unwrap();
        let schema = k.get("schema").and_then(Value::as_object).cloned().unwrap_or_default();
        let mut fields = ctx.fields7(&schema, &format!("{at}/schema"), Some(&kind7), &mut invariants);
        if let Some(computed) = k.get("computed").and_then(Value::as_object) {
            let row = record_row_type(Some(raw));
            for (name, expr) in computed {
                match (expr_type7(row.get(name)), expr.as_str()) {
                    (Some(t), Some(e)) => {
                        fields.insert(name.clone(), json!({ "type": t, "computed": e }));
                    }
                    _ => ctx.issue(&format!("{at}/computed/{}", escape(name)), "computedType", None),
                }
            }
        }
        ctx.fields.push((kind.clone(), fields.keys().cloned().collect()));
        ctx.optional.push((kind.clone(), fields.iter().filter(|(_, f)| f["type"].as_str().is_some_and(|t| t.ends_with('?'))).map(|(n, _)| n.clone()).collect()));
        let mut rec = Map::new();
        rec.insert("fields".into(), Value::Object(fields));
        for key in ["title", "description", "policy"] {
            if let Some(v) = k.get(key) {
                rec.insert(key.into(), v.clone());
            }
        }
        if let Some(t) = k.get("transitions") {
            transitions7(&mut ctx, t, rec["fields"].as_object().unwrap(), &kind7, &format!("{at}/transitions"), &mut invariants);
        }
        records.insert(kind7, Value::Object(rec));
    }
    ctx.surface = ctx.surface_queries(pkg.get("templates"), pkg.get("queries").and_then(Value::as_object));

    // Ports from the capability manifest.
    if let Some(caps) = pkg.get("capabilities").and_then(Value::as_array) {
        for (i, c) in caps.iter().enumerate() {
            let at = format!("/capabilities/{i}");
            let id = c.get("id").and_then(Value::as_str).unwrap_or("");
            let cap = id.split('.').next().unwrap_or("");
            let why = c.get("why").and_then(Value::as_str).map(String::from);
            let tools = scope_tools(id);
            if lookup(CAPABILITY_UNMAPPED, cap).is_some() || tools.is_none() {
                ctx.issue(&at, "unmappedCapability", Some(id));
                continue;
            }
            if cap == "http" {
                let origins = c.get("origins").filter(|o| o.is_array()).cloned().unwrap_or(json!([]));
                ctx.add_port("http", "net", NET_OPS, Some(json!({ "origins": origins })), why);
                continue;
            }
            ctx.add_port(cap, lookup(CAPABILITY_PORT_KINDS, cap).unwrap_or(cap), tools.unwrap(), Some(json!({})), why);
        }
    }
    // MCP servers.
    let functions: Vec<String> = pkg.get("functions").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
    if let Some(tools) = pkg.get("tools").and_then(Value::as_object) {
        for (id, tool) in tools {
            let name = ident(id);
            let prefix = format!("tools_{id}__");
            let ops: Vec<String> = functions.iter().filter(|f| f.starts_with(&prefix) && !f.ends_with('*')).map(|f| f[prefix.len()..].to_string()).filter(|o| is_op(o)).collect();
            let ops: Vec<&str> = ops.iter().map(String::as_str).collect();
            let scope = match tool.get("url").and_then(Value::as_str) {
                Some(u) => json!({ "url": u }),
                None => json!({}),
            };
            ctx.add_port(&name, "mcp", &ops, Some(scope), None);
        }
    }
    let mut upstream_ops: Vec<(String, Vec<String>)> = vec![];
    if let Some(t) = pkg.get("templates") {
        upstream_tools(t, &mut upstream_ops);
    }
    if let Some(ups) = pkg.get("upstreams").and_then(Value::as_array) {
        for u in ups.iter().filter_map(Value::as_str) {
            let ops: Vec<String> = upstream_ops.iter().find(|(k, _)| k == u).map(|(_, v)| v.iter().filter(|o| is_op(o)).cloned().collect()).unwrap_or_default();
            let ops: Vec<&str> = ops.iter().map(String::as_str).collect();
            ctx.add_port(&ident(u), "mcp", &ops, Some(json!({ "server": u })), None);
        }
    }
    for f in &functions {
        if let Some(rest) = f.strip_prefix("exponential_").filter(|_| !f.contains('*')) {
            if let Some(u) = rest.find('_').filter(|u| *u > 0) {
                ctx.add_port("exponential", "exponential", &[&format!("{}.{}", &rest[..u], &rest[u + 1..])], None, None);
            }
        }
    }

    // Actions.
    let mut actions: Vec<(String, Value)> = vec![];
    let mut action_at: Vec<String> = vec![];
    if let Some(acts) = pkg.get("actions").and_then(Value::as_object) {
        for (name, raw) in acts {
            let at = format!("/actions/{}", escape(name));
            let mut params = ctx.params7(raw.get("params"), &format!("{at}/params"));
            let steps_at = format!("{at}/steps");
            let steps = ctx.in_action(&at, &mut params, |c, ps| Some(c.convert_steps(raw.get("steps"), &steps_at, ps))).unwrap_or_default();
            actions.push((name.clone(), action_json(&params, &steps, None, None)));
            action_at.push(at);
        }
    }
    let add_action = |ctx: &mut Ctx, actions: &mut Vec<(String, Value)>, action_at: &mut Vec<String>, base: &str, at: &str, action: Value| {
        let mut name = ident(base);
        if actions.iter().any(|(n, _)| *n == name) {
            ctx.issue(at, "nameClash", Some(&name));
            name = format!("{name}_mcp");
        }
        actions.push((name, action));
        action_at.push(at.to_string());
    };
    let mut read_exposes: Vec<Value> = vec![];
    if let Some(exposes) = pkg.get("exposes").and_then(Value::as_array) {
        for (i, raw) in exposes.iter().enumerate() {
            let at = format!("/exposes/{i}");
            let mut params = ctx.params7(raw.get("input"), &format!("{at}/input"));
            let mut read = false;
            let run_at = format!("{at}/run");
            let steps = ctx.in_action(&at, &mut params, |c, ps| match c.run_steps(raw.get("run"), &run_at, ps, vec![("input".into(), String::new())]) {
                Err(()) => {
                    read = true;
                    None
                }
                Ok(s) => s,
            });
            if read {
                let mut e = raw.clone();
                let r = &mut e["run"]["records"];
                if let Some(k7) = r.get("kind").and_then(Value::as_str).and_then(|k| ctx.kind7(k)) {
                    r["kind"] = Value::String(k7);
                }
                let op = match r.get("op") {
                    Some(Value::String(s)) => s.clone(),
                    Some(v) => crate::json::to_js_string(v),
                    None => "undefined".into(),
                };
                read_exposes.push(e);
                ctx.warn(&format!("{at}/run/records"), "exposeRecords", Some(&op));
                continue;
            }
            let Some(steps) = steps else { continue };
            let mut expose = Map::new();
            if let Some(d) = raw.get("description").and_then(Value::as_str) {
                expose.insert("description".into(), json!(d));
            }
            if let Some(a) = raw.get("access").and_then(Value::as_str).filter(|a| *a == "read" || *a == "write") {
                expose.insert("access".into(), json!(a));
            }
            let base = raw.get("name").and_then(Value::as_str).map(String::from).unwrap_or(format!("expose_{i}"));
            let action = action_json(&params, &steps, None, Some(Value::Object(expose)));
            add_action(&mut ctx, &mut actions, &mut action_at, &base, &at, action);
        }
    }
    if let Some(triggers) = input.get("triggers").and_then(Value::as_array) {
        for (i, t) in triggers.iter().enumerate() {
            let at = format!("/triggers/{i}");
            if t.get("run").is_none_or(Value::is_null) {
                ctx.warn(&at, "agentTrigger", None);
                continue;
            }
            let mut params: Vec<Param> = vec![];
            let mut roots: Vec<(String, String)> = vec![];
            let kind = t.get("kind").and_then(Value::as_str);
            let mut on: Option<Value> = None;
            match kind {
                Some("schedule") if t.get("cron").is_some_and(Value::is_string) => {
                    on = Some(json!({ "schedule": t["cron"] }));
                    if let Some(tz) = t.get("tz").and_then(Value::as_str).filter(|tz| *tz != "UTC") {
                        ctx.issue(&format!("{at}/tz"), "scheduleTz", Some(tz));
                    }
                }
                Some("event") if t.get("name").is_some_and(Value::is_string) => on = Some(json!({ "event": t["name"] })),
                Some("record") if t.get("record").and_then(Value::as_str).is_some_and(|r| ctx.kind7(r).is_some()) => {
                    let k7 = ctx.kind7(t["record"].as_str().unwrap()).unwrap();
                    let change = match t.get("op").and_then(Value::as_str) {
                        Some("create") => Some("insert"),
                        Some(c @ ("insert" | "update" | "delete")) => Some(c),
                        _ => None,
                    };
                    if let Some(change) = change {
                        on = Some(json!({ "record": { "kind": k7, "change": change } }));
                        params.push(Param { name: "record".into(), ty: format!("Ref<{k7}>"), max: None });
                        roots.push(("record".into(), "record.".into()));
                    }
                }
                Some("webhook") if t.get("name").is_some_and(Value::is_string) => {
                    let hook = ident(t["name"].as_str().unwrap());
                    on = Some(json!({ "webhook": hook }));
                    ctx.add_port(&hook, "webhook", &["receive"], Some(json!({})), None);
                }
                _ => {}
            }
            let Some(on) = on else {
                ctx.issue(&at, "trigger", None);
                continue;
            };
            let run_at = format!("{at}/run");
            let Some(steps) = ctx.in_action(&at, &mut params, |c, ps| c.run_steps(t.get("run"), &run_at, ps, roots).unwrap_or(None)) else { continue };
            let base = match (t.get("name").and_then(Value::as_str), kind) {
                (Some(n), k) if k != Some("event") && k != Some("webhook") => n.to_string(),
                _ => format!("on_{i}"),
            };
            let action = action_json(&params, &steps, Some(json!([on])), None);
            add_action(&mut ctx, &mut actions, &mut action_at, &base, &at, action);
        }
    }

    // #VAPP-328: the host-filled `authorId: Text?` on a kind whose surface rows an action reads `.authorId` of.
    for kind in ctx.author_kinds.clone() {
        let kind7 = ctx.kind7(&kind).unwrap();
        let Some(fields) = records.get_mut(&kind7).and_then(|r| r.get_mut("fields")).and_then(Value::as_object_mut) else { continue };
        if fields.contains_key("authorId") {
            continue;
        }
        fields.insert("authorId".into(), json!({ "type": "Text?" }));
        ctx.warn(&format!("/records/{}", escape(&kind)), "authorField", None);
    }

    // The typed rewrites: computed fields over their kind's fields, then the actions.
    let mut kind_types = Map::new();
    for (kind7, rec) in &records {
        let fields: Map<String, Value> = rec["fields"].as_object().into_iter().flatten().map(|(k, f)| (k.clone(), f["type"].clone())).collect();
        kind_types.insert(kind7.clone(), Value::Object(fields));
    }
    for (kind, kind7) in ctx.kinds.clone() {
        let Some(kind7) = kind7.as_str() else { continue };
        let Some(fields) = records.get_mut(kind7).and_then(|r| r.get_mut("fields")).and_then(Value::as_object_mut) else { continue };
        let vars = kind_types[kind7].as_object().cloned().unwrap_or_default();
        for (name, f) in fields.iter_mut() {
            let Some(expr) = f.get("computed").and_then(Value::as_str).map(String::from) else { continue };
            let mut notes = vec![];
            let ty = f["type"].as_str().map(String::from);
            f["computed"] = Value::String(type_fix(&expr, &TypeEnv { vars: &vars, kinds: &kind_types }, ty.as_deref(), &mut notes));
            if !notes.is_empty() {
                ctx.warn(&format!("/records/{}/computed/{}", escape(&kind), escape(name)), "celTyped", Some(&notes.join(", ")));
            }
        }
    }
    for (k, (_, a)) in actions.iter_mut().enumerate() {
        type_fix_action(&mut ctx, &action_at[k], a, &kind_types);
        keep_stored(&mut ctx, &action_at[k], a);
    }

    // Reported, not converted.
    if pkg.contains_key("migrations") {
        ctx.issue("/migrations", "migrations", None);
    }
    let mut query_tests: Vec<Value> = vec![];
    let tests = match pkg.get("tests").and_then(Value::as_array) {
        Some(t) => ctx.convert_tests(t, pkg, &records, &actions, &mut query_tests),
        None => vec![],
    };
    // #VAPP-316: bundled catalogs → catalog envelopes in `body.catalogs`,
    // each pinning the earlier ones it `uses`; an `extensions` entry naming
    // one becomes the app's `uses` pin (TS `convertPackage6`).
    let mut catalog_envs: Vec<Value> = vec![];
    let mut catalog_pins: Vec<(String, Value)> = vec![];
    if let Some(list) = pkg.get("catalogs").and_then(Value::as_array) {
        for (i, c) in list.iter().enumerate() {
            let parsed = c.as_object().and_then(|o| o.get("id")).and_then(Value::as_str).and_then(catalog_url);
            let (Some(o), Some((cid, major))) = (c.as_object(), parsed) else {
                ctx.issue(&format!("/catalogs/{i}"), "catalogId", None);
                continue;
            };
            let mut cenv = Map::new();
            cenv.insert("format".into(), json!("exponential-app"));
            cenv.insert("version".into(), json!(7));
            cenv.insert("kind".into(), json!("catalog"));
            cenv.insert("id".into(), json!(cid));
            cenv.insert("packageVersion".into(), json!(o.get("version").and_then(Value::as_str).unwrap_or("0.0.0")));
            cenv.insert("engine".into(), json!(1));
            cenv.insert("name".into(), json!(o.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).unwrap_or(&cid)));
            let uses: Vec<Value> = o
                .get("uses")
                .and_then(Value::as_array)
                .map(|l| l.iter().filter_map(|u| u.get("id").and_then(Value::as_str)).filter_map(|id| catalog_pins.iter().find(|(k, _)| k == id).map(|(_, p)| p.clone())).collect())
                .unwrap_or_default();
            if !uses.is_empty() {
                cenv.insert("uses".into(), Value::Array(uses));
            }
            let mut cbody = Map::new();
            for key in ["components", "macros", "enums", "defs", "instructions"] {
                if let Some(v) = o.get(key) {
                    cbody.insert(key.into(), v.clone());
                }
            }
            cenv.insert("body".into(), Value::Object(cbody));
            let hash = envelope_hash(&Value::Object(cenv.clone()));
            cenv.insert("hash".into(), json!(hash));
            catalog_envs.push(Value::Object(cenv));
            catalog_pins.push((o["id"].as_str().unwrap_or_default().to_string(), json!({ "kind": "catalog", "id": cid, "major": major, "hash": hash })));
        }
    }
    let mut app_uses: Vec<Value> = vec![];
    if let Some(ext) = pkg.get("extensions").and_then(Value::as_array) {
        for (i, e) in ext.iter().enumerate() {
            let pin = e.get("id").and_then(Value::as_str).and_then(|id| catalog_pins.iter().find(|(k, _)| k == id)).map(|(_, p)| p.clone());
            match pin {
                None => ctx.issue(&format!("/extensions/{i}"), "extension", None),
                Some(p) => {
                    if !app_uses.iter().any(|u| u["id"] == p["id"]) {
                        app_uses.push(p);
                    }
                }
            }
        }
    }
    let empty_ports: Vec<String> = ctx.ports.iter().filter(|(_, p)| p.ops.is_empty()).map(|(n, _)| n.clone()).collect();
    for name in empty_ports {
        ctx.issue(&format!("/ports/{name}"), "noOps", None);
    }

    // The body.
    let mut body = Map::new();
    if !records.is_empty() {
        body.insert("records".into(), Value::Object(records.clone()));
    }
    if !ctx.added_fns.is_empty() {
        let mut fns = Map::new();
        for name in ctx.added_fns.clone() {
            fns.insert(name.clone(), added_fn(&name).unwrap());
            ctx.warn(&format!("/fns/{name}"), "fnAdded", Some(&name));
        }
        body.insert("fns".into(), Value::Object(fns));
    }
    if !invariants.is_empty() {
        body.insert("invariants".into(), Value::Array(invariants));
    }
    if !ctx.ports.is_empty() {
        let mut ports = Map::new();
        for (name, p) in &ctx.ports {
            let mut m = Map::new();
            m.insert("kind".into(), json!(p.kind));
            m.insert("ops".into(), json!(p.ops));
            if let Some(s) = &p.scope {
                m.insert("scope".into(), s.clone());
            }
            if let Some(w) = &p.why {
                m.insert("why".into(), json!(w));
            }
            ports.insert(name.clone(), Value::Object(m));
        }
        body.insert("ports".into(), Value::Object(ports));
    }
    if !actions.is_empty() {
        body.insert("actions".into(), Value::Object(actions.into_iter().collect()));
    }
    if let Some(s) = pkg.get("screens").filter(|s| s.is_array()) {
        body.insert("screens".into(), ctx.rewrite_ui(s));
    }
    if let Some(t) = pkg.get("templates").filter(|t| t.is_object()) {
        body.insert("templates".into(), ctx.rewrite_ui(t));
    }
    if let Some(c) = pkg.get("catalogId").filter(|c| c.is_string()) {
        body.insert("catalogId".into(), c.clone());
    }
    if let Some(t) = pkg.get("theme") {
        body.insert("theme".into(), t.clone());
    }
    if let Some(src) = pkg.get("sources").and_then(Value::as_array) {
        body.insert("sources".into(), Value::Array(src.iter().map(|s| s.as_str().map_or(s.clone(), |x| Value::String(ctx.records_source(x)))).collect()));
    }
    if let Some(q) = pkg.get("queries").and_then(Value::as_object) {
        let mut out = Map::new();
        for (name, v) in q {
            let mut v = v.clone();
            if let Some(k7) = v.get("from").and_then(Value::as_str).and_then(|f| ctx.kind7(f)) {
                v["from"] = Value::String(k7);
            }
            out.insert(name.clone(), v);
        }
        body.insert("queries".into(), Value::Object(out));
    }
    if let Some(share) = pkg.get("share").and_then(Value::as_array) {
        let out = share
            .iter()
            .map(|s| {
                let mut s = s.clone();
                if let Some(k7) = s.get("kind").and_then(Value::as_str).and_then(|k| ctx.kind7(k)) {
                    s["kind"] = Value::String(k7);
                }
                s
            })
            .collect();
        body.insert("share".into(), Value::Array(out));
    }
    if !read_exposes.is_empty() {
        body.insert("exposes".into(), Value::Array(read_exposes));
    }
    if !tests.is_empty() {
        body.insert("tests".into(), Value::Array(tests));
    }
    if !query_tests.is_empty() {
        body.insert("queryTests".into(), Value::Array(query_tests));
    }
    if !catalog_envs.is_empty() {
        body.insert("catalogs".into(), Value::Array(catalog_envs));
    }

    // Seed records → `seed.json`.
    let mut assets = Map::new();
    let mut asset_entries: Vec<Value> = vec![];
    if let Some(rows) = file.and_then(|f| f.get("records")).and_then(Value::as_array).filter(|r| !r.is_empty()) {
        let mut seed: Vec<Value> = vec![];
        for (i, r) in rows.iter().enumerate() {
            let kind = r.get("kind").and_then(Value::as_str).unwrap_or("");
            let (Some(k7), Some(data)) = (ctx.kind7(kind), r.get("data").and_then(Value::as_object)) else {
                ctx.issue(&format!("/file/records/{i}"), "seedRecord", None);
                continue;
            };
            let fields = &records[k7.as_str()]["fields"];
            let mut out = Map::new();
            for (k, v) in data {
                let nv = match fields.get(k).and_then(|f| f["type"].as_str()) {
                    Some(t) => json_form(t, v),
                    None => v.clone(),
                };
                out.insert(k.clone(), nv);
            }
            seed.push(json!({ "kind": k7, "data": out }));
        }
        if !seed.is_empty() {
            let text = canonical_json(&Value::Array(seed));
            asset_entries.push(asset_entry("seed.json", "application/json", text.as_bytes()));
            assets.insert("seed.json".into(), Value::String(text));
        }
    }

    // The envelope.
    let id6 = pkg.get("id").and_then(Value::as_str).unwrap_or("");
    let mut version = pkg.get("version").and_then(Value::as_str).unwrap_or("").to_string();
    if !is_semver(&version) {
        let parts: Vec<&str> = version.split('.').collect();
        let num = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) && (p == "0" || !p.starts_with('0'));
        if parts.len() <= 2 && parts.iter().all(|p| num(p)) {
            let coerced = format!("{}.{}.0", parts[0], parts.get(1).copied().unwrap_or("0"));
            ctx.warn("/version", "packageVersion", Some(&format!("{version} → {coerced}")));
            version = coerced;
        } else {
            ctx.issue("/version", "packageVersion", Some(&version));
        }
    }
    let mut env = Map::new();
    env.insert("format".into(), json!("exponential-app"));
    env.insert("version".into(), json!(7));
    env.insert("kind".into(), json!("app"));
    env.insert("id".into(), json!(package_id7(id6)));
    env.insert("packageVersion".into(), json!(version));
    env.insert("engine".into(), json!(1));
    let name = pkg.get("name").and_then(Value::as_str).or_else(|| app.get("name").and_then(Value::as_str)).unwrap_or("");
    env.insert("name".into(), json!(name));
    if let Some(d) = pkg.get("description").and_then(Value::as_str).or_else(|| app.get("description").and_then(Value::as_str)) {
        env.insert("description".into(), json!(d));
    }
    if let Some(icon) = pkg.get("icon").filter(|i| i.is_object()) {
        env.insert("icon".into(), icon.clone());
    } else if let Some(glyph) = app.get("icon").and_then(Value::as_str) {
        let mut icon = Map::new();
        icon.insert("glyph".into(), json!(glyph));
        if let Some(c) = app.get("color").and_then(Value::as_str) {
            icon.insert("color".into(), json!(c));
        }
        env.insert("icon".into(), Value::Object(icon));
    }
    let mut requires: Vec<String> = vec![];
    for (_, p) in &ctx.ports {
        if !ENGINE_PORT_KINDS.contains(&p.kind.as_str()) && !requires.contains(&p.kind) {
            requires.push(p.kind.clone());
        }
    }
    requires.sort_by(|a, b| super::utf16_cmp(a, b));
    if !requires.is_empty() {
        env.insert("requires".into(), json!(requires));
    }
    if !app_uses.is_empty() {
        env.insert("uses".into(), Value::Array(app_uses));
    }
    if !asset_entries.is_empty() {
        env.insert("assets".into(), Value::Array(asset_entries));
    }
    env.insert("body".into(), Value::Object(body));
    json!({ "envelope": env, "assets": assets, "issues": ctx.issues, "warnings": ctx.warnings })
}

fn action_json(params: &[Param], steps: &[Value], on: Option<Value>, expose: Option<Value>) -> Value {
    let mut m = Map::new();
    m.insert("params".into(), params_json(params));
    m.insert("uses".into(), Value::Array(uses_of(steps)));
    if let Some(o) = on {
        m.insert("on".into(), o);
    }
    if let Some(e) = expose {
        m.insert("expose".into(), e);
    }
    m.insert("steps".into(), Value::Array(steps.to_vec()));
    Value::Object(m)
}

// ---- typed rewrites (VAPP-324): the twin of `typeFix` / `typeFixAction` ----

#[derive(Clone, Copy, PartialEq)]
enum TokKind {
    Str,
    Num,
    Id,
    Op,
}

struct Tok {
    t: TokKind,
    s: usize,
    e: usize,
    text: String,
}

const OPS2: &[&str] = &["==", "!=", "<=", ">=", "&&", "||", "??"];
const KEYWORDS: &[&str] = &["in", "true", "false", "null"];
const HIGH: &[&str] = &["+", "-", "*", "/", "%"];
const MUL: &[&str] = &["*", "/", "%"];
const CMP: &[&str] = &["==", "!=", "<", "<=", ">", ">="];

fn tokenize(src: &[char]) -> Vec<Tok> {
    let mut out = vec![];
    let mut i = 0;
    while i < src.len() {
        let c = src[i];
        if matches!(c, ' ' | '\t' | '\n' | '\r') {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        let mut t = TokKind::Op;
        if c == '"' || c == '\'' {
            while j < src.len() && src[j] != c {
                j += if src[j] == '\\' { 2 } else { 1 };
            }
            j = (j + 1).min(src.len());
            t = TokKind::Str;
        } else if c.is_ascii_digit() {
            while j < src.len() && (is_part(src[j]) || src[j] == '.') && !(src[j] == '.' && !src.get(j + 1).is_some_and(char::is_ascii_digit)) {
                j += 1;
            }
            t = TokKind::Num;
        } else if is_start(c) {
            while j < src.len() && is_part(src[j]) {
                j += 1;
            }
            t = TokKind::Id;
        } else if i + 1 < src.len() && OPS2.contains(&src[i..i + 2].iter().collect::<String>().as_str()) {
            j = i + 2;
        }
        out.push(Tok { t, s: i, e: j, text: src[i..j].iter().collect() });
        i = j;
    }
    out
}

// ---- index guards (VAPP-360; TS `guardIndexes`) ----
// Format 6 read a list index past either end as null, and a field of that
// null as null; engine 1 refuses both, so `L[i].f` is converted to
// `(size(L) > i ? L[i].f : null)`.

const LIST_CALLS: &[&str] = &["filter", "map", "sortBy", "split", "distinct"];
const MACROS: &[&str] = &["all", "exists", "exists_one", "filter", "fold", "groupBy", "map", "sortBy"];

/// `list` (its tokens joined) is known to be longer than `index`.
#[derive(Clone)]
struct SizeFact {
    list: String,
    index: u64,
}

struct Guard<'a> {
    src: &'a [char],
    toks: Vec<Tok>,
}

impl Guard<'_> {
    fn text(&self, i: usize) -> &str {
        self.toks.get(i).filter(|t| t.t != TokKind::Str).map_or("", |t| t.text.as_str())
    }
    fn is_id(&self, i: usize) -> bool {
        self.toks.get(i).is_some_and(|t| t.t == TokKind::Id)
    }
    fn joined(&self, a: usize, b: usize) -> String {
        self.toks[a..b].iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" ")
    }
    fn slice(&self, a: usize, b: usize) -> String {
        self.src[a..b].iter().collect()
    }
    fn gap(&self, i: usize) -> String {
        self.slice(if i > 0 { self.toks[i - 1].e } else { 0 }, self.toks[i].s)
    }
    fn number(&self, i: usize) -> Option<u64> {
        Some(self.text(i)).filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()
    }
    fn close(&self, a: usize) -> usize {
        let mut depth = 0;
        for k in a..self.toks.len() {
            match self.text(k) {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    depth -= 1;
                    if depth == 0 {
                        return k;
                    }
                }
                _ => {}
            }
        }
        self.toks.len()
    }
    /// The tokens in [a, b) outside brackets with one of these texts.
    fn tops(&self, a: usize, b: usize, what: &[&str]) -> Vec<usize> {
        let mut out = vec![];
        let mut k = a;
        while k < b {
            let x = self.text(k);
            if what.contains(&x) {
                out.push(k);
            }
            if matches!(x, "(" | "[" | "{") {
                k = self.close(k);
            }
            k += 1;
        }
        out
    }
    fn facts_of(&self, a: usize, b: usize) -> Vec<SizeFact> {
        if !self.tops(a, b, &["||"]).is_empty() {
            return vec![];
        }
        let mut out = vec![];
        let mut at = a;
        let mut ends = self.tops(a, b, &["&&"]);
        ends.push(b);
        for end in ends {
            if at + 1 < end && self.text(at) == "size" && self.text(at + 1) == "(" {
                let c = self.close(at + 1);
                if end == c + 3 && self.text(c + 1) == ">" {
                    if let Some(index) = self.number(c + 2) {
                        out.push(SizeFact { list: self.joined(at + 2, c), index });
                    }
                }
            }
            at = end + 1;
        }
        out
    }
    /// [a, b) with its guards, without the space before it.
    fn emit(&self, a: usize, b: usize, facts: &[SizeFact]) -> String {
        if a >= b {
            return String::new();
        }
        if let Some(&comma) = self.tops(a, b, &[","]).first() {
            let gap = if comma + 1 < b { self.gap(comma + 1) } else { String::new() };
            return format!("{}{},{gap}{}", self.emit(a, comma, facts), self.gap(comma), self.emit(comma + 1, b, facts));
        }
        if let Some(&q) = self.tops(a, b, &["?"]).first() {
            let from = self.tops(a, q, &[":"]).last().map_or(a, |k| k + 1);
            let mut nested = 0;
            let colon = self.tops(q + 1, b, &["?", ":"]).into_iter().find(|&k| {
                if self.text(k) == "?" {
                    nested += 1;
                    return false;
                }
                nested -= 1;
                nested < 0
            });
            if let Some(colon) = colon.filter(|&c| c + 1 < b && q + 1 < c) {
                let known: Vec<SizeFact> = facts.iter().cloned().chain(self.facts_of(from, q)).collect();
                return format!(
                    "{}{}?{}{}{}:{}{}",
                    self.emit(a, q, facts),
                    self.gap(q),
                    self.gap(q + 1),
                    self.emit(q + 1, colon, &known),
                    self.gap(colon),
                    self.gap(colon + 1),
                    self.emit(colon + 1, b, facts)
                );
            }
        }
        let mut out = String::new();
        let mut k = a;
        while k < b {
            if k > a {
                out += &self.gap(k);
            }
            let tok = &self.toks[k];
            let primary = tok.t == TokKind::Str || (tok.t == TokKind::Id && !KEYWORDS.contains(&tok.text.as_str())) || matches!(self.text(k), "(" | "[");
            if !primary {
                out += &tok.text;
                k += 1;
                continue;
            }
            let (chain, next) = self.chain_at(k, b, facts);
            out += &chain;
            k = next;
        }
        out
    }
    fn group(&self, open: usize, facts: &[SizeFact]) -> String {
        let c = self.close(open).min(self.toks.len() - 1);
        let (o, e) = (&self.toks[open].text, &self.toks[c].text);
        if open + 1 < c {
            format!("{o}{}{}{}{e}", self.gap(open + 1), self.emit(open + 1, c, facts), self.gap(c))
        } else {
            format!("{o}{}{e}", self.gap(c))
        }
    }
    fn call(&self, name: usize, facts: &[SizeFact]) -> String {
        // A macro's variable hides what was known about a list of that name.
        let var = self.text(name + 2);
        let known: Vec<SizeFact> = if MACROS.contains(&self.toks[name].text.as_str()) { facts.iter().filter(|f| !f.list.split(' ').any(|t| t == var)).cloned().collect() } else { facts.to_vec() };
        format!("{}{}{}", self.toks[name].text, self.gap(name + 1), self.group(name + 1, &known))
    }
    /// The operand starting at `start` with everything read off it, and the token after it.
    fn chain_at(&self, start: usize, b: usize, facts: &[SizeFact]) -> (String, usize) {
        let first = &self.toks[start];
        let (mut out, mut k, mut is_list);
        if first.t == TokKind::Id && self.text(start + 1) == "(" {
            out = self.call(start, facts);
            k = self.close(start + 1) + 1;
            is_list = LIST_CALLS.contains(&first.text.as_str()) || (first.text == "orElse" && self.text(k - 2) == "]" && self.text(k - 3) == "[");
        } else if first.t == TokKind::Op {
            out = self.group(start, facts);
            k = self.close(start) + 1;
            is_list = first.text == "[";
        } else {
            out = first.text.clone();
            k = start + 1;
            is_list = out.starts_with("_d_");
        }
        while k < b {
            if self.text(k) == "." && self.is_id(k + 1) {
                out += &format!("{}.{}", self.gap(k), self.gap(k + 1));
                if self.text(k + 2) == "(" {
                    out += &self.call(k + 1, facts);
                    is_list = LIST_CALLS.contains(&self.toks[k + 1].text.as_str());
                    k = self.close(k + 2) + 1;
                } else {
                    out += &self.toks[k + 1].text;
                    is_list = false;
                    k += 2;
                }
                continue;
            }
            if self.text(k) != "[" {
                break;
            }
            let c = self.close(k);
            let index = self.group(k, facts);
            let literal = if c == k + 2 { self.number(k + 1) } else { None };
            let mut end = c + 1;
            let mut fields = String::new();
            while self.text(end) == "." && self.is_id(end + 1) && self.text(end + 2) != "(" {
                fields += &format!(".{}", self.toks[end + 1].text);
                end += 2;
            }
            let list = self.joined(start, k);
            let text_key = self.toks.get(k + 1).is_some_and(|t| t.t == TokKind::Str);
            if text_key || c >= b || literal.is_some_and(|n| facts.iter().any(|f| f.list == list && f.index >= n)) {
                out += &format!("{}{index}", self.gap(k));
                if end > c + 1 {
                    out += &self.slice(self.toks[c].e, self.toks[end - 1].e);
                }
            } else {
                let of = if is_list { out } else { format!("orElse({out}, [])") };
                let i = crate::host::js_trim(&index[1..index.len() - 1]).to_string();
                let cond = if literal.is_some() { format!("size({of}) > {i}") } else { format!("({i}) >= 0 && size({of}) > ({i})") };
                out = format!("({cond} ? {of}[{i}]{fields} : null)");
            }
            is_list = false;
            k = end;
        }
        (out, k)
    }
}

/// `src` with every list index that may be past the end guarded; one its
/// author already guarded (`size(L) > n ? … L[n] … : …`) stays as it is.
pub fn guard_indexes(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let g = Guard { src: &chars, toks: tokenize(&chars) };
    if !g.toks.iter().skip(1).any(|t| t.text == "[") {
        return src.to_string();
    }
    let n = g.toks.len();
    format!("{}{}{}", g.gap(0), g.emit(0, n, &[]), g.slice(g.toks[n - 1].e, chars.len()))
}

fn base7(t: &str) -> String {
    t.strip_suffix('?').unwrap_or(t).to_string()
}
fn enum_values(t: &str) -> Option<Vec<String>> {
    let inner = t.strip_prefix("enum(")?.strip_suffix(')')?;
    Some(inner.split(',').map(|v| crate::host::js_trim(v).to_string()).collect())
}
fn is_textual(t: Option<&str>) -> bool {
    t.is_some_and(|t| t == "Date" || t == "DateTime" || enum_values(t).is_some())
}
fn is_scalar(t: Option<&str>) -> bool {
    matches!(t, Some("Int" | "Dec" | "Bool"))
}
/// A Text literal's value when it has no escapes.
fn lit_value(tok: &Tok) -> Option<String> {
    if tok.t != TokKind::Str {
        return None;
    }
    let cs: Vec<char> = tok.text.chars().collect();
    let inner: String = if cs.len() >= 2 { cs[1..cs.len() - 1].iter().collect() } else { String::new() };
    (!inner.contains('\\')).then_some(inner)
}
/// `Ref<K>`, `K` (optional or not) → `K`, as the TS regex reads it.
fn kind_of_type(t: &str) -> Option<String> {
    let t = t.strip_prefix("Ref<").unwrap_or(t);
    let t = t.strip_suffix('?').unwrap_or(t);
    let t = t.strip_suffix('>').unwrap_or(t);
    is_ident_any(t).then(|| t.to_string())
}

type Kinds = Map<String, Value>;

struct TypeEnv<'a> {
    vars: &'a Map<String, Value>,
    kinds: &'a Kinds,
}

fn field_type(kinds: &Kinds, kind: &str, field: &str) -> Option<String> {
    kinds.get(kind)?.get(field)?.as_str().map(String::from)
}

fn chain_type(env: &TypeEnv, toks: &[Tok], a: usize, b: usize) -> Option<String> {
    if a == b {
        return env.vars.get(&toks[a].text).and_then(Value::as_str).map(base7);
    }
    if b != a + 2 {
        return None;
    }
    let (head, field) = (&toks[a].text, &toks[b].text);
    if let Some(t) = env.vars.get(head) {
        let k = kind_of_type(t.as_str().unwrap_or("")).filter(|k| env.kinds.contains_key(k))?;
        return field_type(env.kinds, &k, field).map(|f| base7(&f));
    }
    let mut seen: Vec<String> = vec![];
    for fields in env.kinds.values() {
        if let Some(f) = fields.get(field).and_then(Value::as_str) {
            let f = base7(f);
            if !seen.contains(&f) {
                seen.push(f);
            }
        }
    }
    (seen.len() == 1).then(|| seen.remove(0))
}

fn text_at(toks: &[Tok], i: isize) -> &str {
    if i < 0 {
        return "";
    }
    toks.get(i as usize).map_or("", |t| t.text.as_str())
}

fn operand_end(toks: &[Tok], i: usize) -> isize {
    let tok = &toks[i];
    if tok.t == TokKind::Str {
        return i as isize;
    }
    if tok.t != TokKind::Id || KEYWORDS.contains(&tok.text.as_str()) || text_at(toks, i as isize - 1) == "." {
        return -1;
    }
    let mut j = i;
    while text_at(toks, j as isize + 1) == "." && toks.get(j + 2).is_some_and(|t| t.t == TokKind::Id) {
        j += 2;
    }
    let n = text_at(toks, j as isize + 1);
    if n == "(" || n == "[" || n == "." {
        -1
    } else {
        j as isize
    }
}

fn operand_start(toks: &[Tok], j: isize) -> isize {
    if j < 0 {
        return -1;
    }
    let ju = j as usize;
    if toks[ju].t == TokKind::Str {
        return if text_at(toks, j - 1) == "." { -1 } else { j };
    }
    if toks[ju].t != TokKind::Id {
        return -1;
    }
    let mut i = j;
    while text_at(toks, i - 1) == "." && i >= 2 && toks[(i - 2) as usize].t == TokKind::Id {
        i -= 2;
    }
    if text_at(toks, i - 1) == "." || operand_end(toks, i as usize) != j {
        -1
    } else {
        i
    }
}

fn operand_type(env: &TypeEnv, toks: &[Tok], a: usize, b: usize) -> Option<String> {
    if toks[a].t == TokKind::Str {
        Some("Text".into())
    } else {
        chain_type(env, toks, a, b)
    }
}

fn is_open(x: &str) -> bool {
    matches!(x, "(" | "[" | "{")
}
fn is_close(x: &str) -> bool {
    matches!(x, ")" | "]" | "}")
}

struct Edits<'a> {
    src: &'a [char],
    toks: &'a [Tok],
    pre: Vec<String>,
    post: Vec<String>,
    repl: Vec<Option<String>>,
    notes: &'a mut Vec<String>,
}

impl Edits<'_> {
    fn span(&self, a: usize, b: usize) -> String {
        self.src[self.toks[a].s..self.toks[b].e].iter().collect()
    }
    fn wrap(&mut self, a: usize, b: usize, f: &str) {
        if self.pre[a].ends_with('(') && self.post[b].starts_with(')') {
            return;
        }
        self.pre[a] = format!("{f}({}", self.pre[a]);
        self.post[b] = format!("{})", self.post[b]);
        let s = self.span(a, b);
        self.notes.push(format!("{s} → {f}({s})"));
    }
    fn name(&mut self, i: usize, v: &str) {
        if self.repl[i].is_some() {
            return;
        }
        self.repl[i] = Some(v.to_string());
        self.notes.push(format!("{} → {v}", self.toks[i].text));
    }
}

/// A bare name that a variable shadows would read the variable: such a literal stays.
fn enum_name(env: &TypeEnv, t: Option<&str>, tok: &Tok) -> Option<String> {
    let vals = enum_values(t?)?;
    let v = lit_value(tok)?;
    (vals.contains(&v) && is_ident(&v) && !env.vars.contains_key(&v)).then_some(v)
}

/// `src` with the typed rewrites for a slot expecting `expected` (None = any); `notes` gets `old → new` per rewrite.
fn type_fix(src_text: &str, env: &TypeEnv, expected: Option<&str>, notes: &mut Vec<String>) -> String {
    let src: Vec<char> = src_text.chars().collect();
    let toks = tokenize(&src);
    let n_toks = toks.len();
    let mut ed = Edits { src: &src, toks: &toks, pre: vec![String::new(); n_toks], post: vec![String::new(); n_toks], repl: vec![None; n_toks], notes };
    let mut i = 0;
    while i < n_toks {
        let tok = &toks[i];
        if tok.t == TokKind::Id && tok.text == "round" && text_at(&toks, i as isize - 1) != "." && text_at(&toks, i as isize + 1) == "(" {
            let mut depth = 0i32;
            let mut commas = 0;
            let mut k = i + 1;
            while k < n_toks {
                let x = toks[k].text.as_str();
                if is_open(x) {
                    depth += 1;
                } else if is_close(x) {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                } else if x == "," && depth == 1 {
                    commas += 1;
                }
                k += 1;
            }
            if k < n_toks && commas == 0 && k > i + 2 {
                ed.pre[k] = format!(", 0{}", ed.pre[k]);
                ed.notes.push("round(…) → round(…, 0)".into());
            }
        }
        let j = operand_end(&toks, i);
        if j < 0 {
            i += 1;
            continue;
        }
        let j = j as usize;
        let ty = operand_type(env, &toks, i, j);
        let p = text_at(&toks, i as isize - 1);
        let n = text_at(&toks, j as isize + 1);
        // A string `+`.
        let plus_left = p == "+" && !MUL.contains(&n);
        let plus_right = n == "+" && !MUL.contains(&p) && p != "-" && p != "!" && p != "+";
        if tok.t == TokKind::Id && (plus_left || plus_right) {
            if is_textual(ty.as_deref()) {
                ed.wrap(i, j, "text");
            } else if is_scalar(ty.as_deref()) {
                let mut partner: Option<String> = None;
                if plus_left {
                    let a = operand_start(&toks, i as isize - 2);
                    if a >= 0 {
                        partner = operand_type(env, &toks, a as usize, i - 2);
                    }
                }
                if partner.as_deref() != Some("Text") && plus_right {
                    let b = if j + 2 < n_toks { operand_end(&toks, j + 2) } else { -1 };
                    if b >= 0 && !MUL.contains(&text_at(&toks, b + 1)) {
                        partner = operand_type(env, &toks, j + 2, b as usize);
                    }
                }
                if partner.as_deref() == Some("Text") {
                    ed.wrap(i, j, "text");
                }
            }
        }
        // A comparison.
        if CMP.contains(&n) && !HIGH.contains(&p) && p != "!" && p != "." {
            let r = j + 2;
            let r_end = if r < n_toks { operand_end(&toks, r) } else { -1 };
            let after = if r_end >= 0 { text_at(&toks, r_end + 1) } else { "" };
            if r_end >= 0 && !HIGH.contains(&after) && after != "." && after != "(" && after != "[" {
                let r_end = r_end as usize;
                let rt = operand_type(env, &toks, r, r_end);
                let ln = if toks[i].t == TokKind::Str { enum_name(env, rt.as_deref(), &toks[i]) } else { None };
                let rn = if toks[r].t == TokKind::Str { enum_name(env, ty.as_deref(), &toks[r]) } else { None };
                let is_date = |t: Option<&str>| matches!(t, Some("Date" | "DateTime"));
                if let Some(v) = ln {
                    ed.name(i, &v);
                } else if let Some(v) = rn {
                    ed.name(r, &v);
                } else if ty.as_deref() == Some("Text") && is_date(rt.as_deref()) && toks[r].t == TokKind::Id {
                    ed.wrap(r, r_end, "text");
                } else if rt.as_deref() == Some("Text") && is_date(ty.as_deref()) && tok.t == TokKind::Id {
                    ed.wrap(i, j, "text");
                }
            }
        }
        i = j + 1;
    }
    // The slot's value positions.
    if let Some(want) = expected.map(base7) {
        if n_toks > 0 {
            value_positions(&mut ed, env, &want, 0, n_toks);
        }
    }
    let mut out = String::new();
    let mut last = 0;
    for (k, tok) in toks.iter().enumerate() {
        out.extend(&src[last..tok.s]);
        out.push_str(&ed.pre[k]);
        out.push_str(ed.repl[k].as_deref().unwrap_or(&tok.text));
        out.push_str(&ed.post[k]);
        last = tok.e;
    }
    out.extend(&src[last..]);
    out
}

fn close_of(toks: &[Tok], a: usize) -> isize {
    let mut depth = 0i32;
    for (k, t) in toks.iter().enumerate().skip(a) {
        if is_open(&t.text) {
            depth += 1;
        } else if is_close(&t.text) {
            depth -= 1;
            if depth == 0 {
                return k as isize;
            }
        }
    }
    -1
}

fn top_of(toks: &[Tok], from: usize, b: usize, what: &str) -> isize {
    let mut depth = 0i32;
    for k in from..b {
        let x = toks[k].text.as_str();
        if is_open(x) {
            depth += 1;
        } else if is_close(x) {
            depth -= 1;
        } else if depth == 0 && x == what {
            return k as isize;
        }
    }
    -1
}

fn value_positions(ed: &mut Edits, env: &TypeEnv, want: &str, a: usize, b: usize) {
    let toks = ed.toks;
    if a >= b {
        return;
    }
    if toks[a].text == "(" && close_of(toks, a) == b as isize - 1 {
        return value_positions(ed, env, want, a + 1, b - 1);
    }
    let q = top_of(toks, a, b, "?");
    if q >= 0 {
        let q = q as usize;
        let mut depth = 0i32;
        let mut nested = 0;
        for k in q + 1..b {
            let x = toks[k].text.as_str();
            if is_open(x) {
                depth += 1;
            } else if is_close(x) {
                depth -= 1;
            } else if depth == 0 && x == "?" {
                nested += 1;
            } else if depth == 0 && x == ":" {
                if nested == 0 {
                    value_positions(ed, env, want, q + 1, k);
                    value_positions(ed, env, want, k + 1, b);
                    return;
                }
                nested -= 1;
            }
        }
        return;
    }
    if toks[a].text == "orElse" && text_at(toks, a as isize + 1) == "(" && close_of(toks, a + 1) == b as isize - 1 {
        let c = top_of(toks, a + 2, b - 1, ",");
        if c >= 0 && top_of(toks, c as usize + 1, b - 1, ",") < 0 {
            let c = c as usize;
            let before = ed.notes.len();
            value_positions(ed, env, want, a + 2, c);
            value_positions(ed, env, want, c + 1, b - 1);
            // A bare enum name needs the expected type, which `orElse`'s arguments never get: `orElse(x, d)` → `(x ?? d)`.
            if ed.notes.len() > before && enum_values(want).is_some() {
                ed.repl[a] = Some(String::new());
                ed.repl[c] = Some(" ??".into());
                ed.notes.push("orElse(…) → (… ?? …)".into());
            }
        }
        return;
    }
    if operand_end(toks, a) != b as isize - 1 {
        return;
    }
    let ty = operand_type(env, toks, a, b - 1);
    let en = if toks[a].t == TokKind::Str { enum_name(env, Some(want), &toks[a]) } else { None };
    if let Some(v) = en {
        ed.name(a, &v);
    } else if want == "Text" && toks[a].t == TokKind::Id && (is_textual(ty.as_deref()) || is_scalar(ty.as_deref())) {
        ed.wrap(a, b - 1, "text");
    } else if want == "Text" && a == b - 1 && env.vars.get(&toks[a].text).and_then(Value::as_str).is_some_and(|t| t.starts_with("Ref<") && t.ends_with('>')) {
        // A record id kept in a Text field: the Ref's own.
        ed.post[a] = format!(".id{}", ed.post[a]);
        ed.notes.push(format!("{0} → {0}.id", toks[a].text));
    }
}

// ---- left-out values of a patch (VAPP-360; the TS `keepStored`) ----

/// The host-filled param naming the optional params a screen passed as "".
pub const CLEARED_INPUT: (&str, &str) = ("_cleared", "List<Text>?");

/// Format 6's patch rule (VAPP-206) for a converted action's `update`s: an
/// expression that is null leaves the stored value, an optional param passed
/// as "" clears it, a literal null clears it.
fn keep_stored(ctx: &mut Ctx, at: &str, action: &mut Value) {
    struct Keep {
        optional: Vec<String>,
        kept: bool,
        cleared: bool,
    }
    impl Keep {
        fn field(&mut self, expr: &str, stored: &str) -> String {
            let toks = tokenize(&expr.chars().collect::<Vec<_>>());
            let optional = |t: &Tok| self.optional.contains(&t.text);
            if toks.len() == 1 && optional(&toks[0]) {
                (self.kept, self.cleared) = (true, true);
                let p = &toks[0].text;
                return format!("\"{p}\" in orElse({}, []) ? {p} : orElse({p}, {stored})", CLEARED_INPUT.0);
            }
            if toks.len() < 2 || !toks.iter().any(|t| t.t != TokKind::Str && (optional(t) || ["null", ".", "[", "coalesce"].contains(&t.text.as_str()))) {
                return expr.to_string();
            }
            self.kept = true;
            format!("orElse({expr}, {stored})")
        }
        fn walk(&mut self, steps: &mut [Value]) {
            for s in steps {
                if s["op"].as_str() == Some("update") {
                    let target = s["target"].as_str().unwrap_or("").to_string();
                    if let Some(fields) = s.get_mut("fields").and_then(Value::as_object_mut) {
                        for (f, v) in fields.iter_mut() {
                            if let Some(e) = v.as_str() {
                                *v = Value::String(self.field(e, &format!("{target}.{f}")));
                            }
                        }
                    }
                }
                for key in ["steps", "then", "else"] {
                    if let Some(inner) = s.get_mut(key).and_then(Value::as_array_mut) {
                        self.walk(inner);
                    }
                }
            }
        }
    }
    let optional = action["params"].as_array().into_iter().flatten().filter(|p| p["type"].as_str().is_some_and(|t| t.ends_with('?'))).filter_map(|p| p["name"].as_str().map(String::from)).collect();
    let mut keep = Keep { optional, kept: false, cleared: false };
    if let Some(steps) = action.get_mut("steps").and_then(Value::as_array_mut) {
        keep.walk(steps);
    }
    if keep.cleared {
        if let Some(params) = action.get_mut("params").and_then(Value::as_array_mut) {
            params.push(json!({ "name": CLEARED_INPUT.0, "type": CLEARED_INPUT.1 }));
        }
    }
    if keep.kept {
        ctx.warn(at, "keepStored", None);
    }
}

/// The typed rewrites over a converted action (`celTyped` at `at`).
fn type_fix_action(ctx: &mut Ctx, at: &str, action: &mut Value, kinds: &Kinds) {
    retype_date_params(ctx, at, action, kinds);
    let mut notes: Vec<String> = vec![];
    let mut vars = Map::new();
    for p in action["params"].as_array().cloned().unwrap_or_default() {
        if let Some(name) = p["name"].as_str() {
            vars.insert(name.into(), p["type"].clone());
        }
    }
    let mut lists: Vec<(String, String)> = vec![];
    let Some(steps) = action.get_mut("steps").and_then(Value::as_array_mut) else { return };
    type_fix_walk(steps, &mut vars, &mut lists, kinds, &mut notes);
    if !notes.is_empty() {
        ctx.warn(at, "celTyped", Some(&notes.join(", ")));
    }
}

fn type_fix_walk(steps: &mut [Value], vars: &mut Map<String, Value>, lists: &mut Vec<(String, String)>, kinds: &Kinds, notes: &mut Vec<String>) {
    let fix = |v: &mut Value, vars: &Map<String, Value>, expected: Option<&str>, notes: &mut Vec<String>| {
        if let Some(s) = v.as_str() {
            *v = Value::String(type_fix(s, &TypeEnv { vars, kinds }, expected, notes));
        }
    };
    let kind_of = |name: &Value, vars: &Map<String, Value>| -> Option<String> {
        let t = vars.get(name.as_str()?)?.as_str()?;
        kind_of_type(t).filter(|k| kinds.contains_key(k))
    };
    for s in steps.iter_mut() {
        let op = s["op"].as_str().unwrap_or("").to_string();
        let mut fields_kind: Option<Option<String>> = None;
        if op == "require" {
            if let Some(e) = s.get_mut("expr") {
                fix(e, vars, Some("Bool"), notes);
            }
        } else if op == "insert" {
            fields_kind = Some(s["kind"].as_str().filter(|k| kinds.contains_key(*k)).map(String::from));
        } else if op == "update" {
            fields_kind = Some(kind_of(&s["target"], vars));
        } else if op == "let" {
            let q_kind = s.get("query").and_then(Value::as_object).and_then(|q| q.get("kind")).and_then(Value::as_str).map(String::from);
            match (q_kind, s["name"].as_str()) {
                (Some(k), Some(n)) => {
                    let n = n.to_string();
                    match lists.iter_mut().find(|(x, _)| *x == n) {
                        Some(e) => e.1 = k,
                        None => lists.push((n, k)),
                    }
                }
                _ => {
                    if let Some(e) = s.get_mut("expr") {
                        fix(e, vars, None, notes);
                    }
                }
            }
        } else if op == "port" && s["args"].is_object() {
            let ui = s["port"] == "ui";
            for (k, v) in s["args"].as_object_mut().unwrap().iter_mut() {
                let text = ui && (k == "message" || k == "screen");
                fix(v, vars, if text { Some("Text") } else { None }, notes);
            }
        } else if op == "if" {
            if let Some(e) = s.get_mut("cond") {
                fix(e, vars, Some("Bool"), notes);
            }
        } else if op == "for" {
            if let (Some(var), Some(inn)) = (s["var"].as_str(), s["in"].as_str()) {
                if let Some((_, k)) = lists.iter().find(|(x, _)| x == inn) {
                    vars.insert(var.into(), Value::String(k.clone()));
                }
            }
        }
        if let Some(kind) = fields_kind {
            if let Some(fields) = s.get_mut("fields").and_then(Value::as_object_mut) {
                for (k, v) in fields.iter_mut() {
                    let expected = kind.as_deref().and_then(|kd| field_type(kinds, kd, k));
                    fix(v, vars, expected.as_deref(), notes);
                }
            }
        }
        for key in ["steps", "then", "else"] {
            if let Some(a) = s.get_mut(key).and_then(Value::as_array_mut) {
                type_fix_walk(a, vars, lists, kinds, notes);
            }
        }
    }
}


// ---- #VAPP-328: the twins of `transitions7`, `retypeDateParams`, the author read ----

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `/\.authorId\b/` over the converted steps' JSON.
fn reads_author(json: &str) -> bool {
    json.match_indices(".authorId").any(|(i, m)| !json[i + m.len()..].starts_with(is_word))
}

/// A kind's format 6 `transitions` → the transition invariant (see convert6to7.ts `transitions7`).
fn transitions7(ctx: &mut Ctx, t: &Value, fields: &Map<String, Value>, kind7: &str, at: &str, invariants: &mut Vec<Value>) {
    let Some(t) = t.as_object() else { return ctx.issue(at, "transitions", None) };
    let (Some(field), Some(from)) = (t.get("field").and_then(Value::as_str), t.get("from").and_then(Value::as_object)) else { return ctx.issue(at, "transitions", None) };
    if t.keys().any(|k| !["field", "from", "initial", "who"].contains(&k.as_str())) {
        return ctx.issue(at, "transitions", None);
    }
    let f = fields.get(field);
    let states: Option<Vec<String>> = f.and_then(|f| f["type"].as_str()).and_then(|ty| {
        let ty = ty.strip_suffix('?').unwrap_or(ty);
        ty.strip_prefix("enum(").and_then(|r| r.strip_suffix(')')).map(|inner| inner.split(", ").map(String::from).collect())
    });
    let Some(states) = states else { return ctx.issue(at, "transitions", Some("field")) };
    let mut keys: Vec<&String> = from.keys().collect();
    keys.sort();
    let mut edges: Vec<(String, String)> = vec![];
    for a in &keys {
        let Some(next) = from[a.as_str()].as_array() else { return ctx.issue(at, "transitions", Some("states")) };
        if !states.contains(a) || next.iter().any(|b| !b.as_str().is_some_and(|b| states.iter().any(|s| s == b))) {
            return ctx.issue(at, "transitions", Some("states"));
        }
        for b in next {
            edges.push(((*a).clone(), b.as_str().unwrap().to_string()));
        }
    }
    if let Some(init) = t.get("initial") {
        let ok = init.as_array().is_some_and(|l| !l.is_empty() && l.iter().all(|s| s.as_str().is_some_and(|s| states.iter().any(|x| x == s))));
        if !ok {
            return ctx.issue(at, "transitions", Some("states"));
        }
    }
    let from_states: Vec<String> = keys.iter().map(|k| (*k).clone()).collect();
    let initial: Vec<String> = match t.get("initial").and_then(Value::as_array) {
        Some(l) => {
            let mut v: Vec<String> = l.iter().filter_map(Value::as_str).map(String::from).collect();
            v.sort();
            v.dedup();
            v
        }
        None => {
            let unentered: Vec<String> = from_states.iter().filter(|s| !edges.iter().any(|(_, b)| b == *s)).cloned().collect();
            if unentered.is_empty() { from_states.clone() } else { unentered }
        }
    };
    let mut kept: Vec<&str> = vec![];
    match f.and_then(|f| f.get("default")).and_then(Value::as_str) {
        Some(d) => {
            if initial.len() != 1 || initial[0] != d {
                return ctx.issue(at, "transitions", Some("initial"));
            }
        }
        None => kept.push("initial"),
    }
    if t.contains_key("who") {
        kept.push("who");
    }
    let edges: Vec<Value> = edges.into_iter().map(|(a, b)| json!([a, b])).collect();
    invariants.push(json!({ "name": format!("{kind7}.{field}_transition"), "kind": kind7, "transition": { "field": field, "edges": edges } }));
    if !kept.is_empty() {
        ctx.warn(at, "transitionsKept", Some(&kept.join(", ")));
    }
}

fn ident_at_end(s: &str) -> Option<(&str, &str)> {
    let start = s.char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map(|(i, _)| i)?;
    let id = &s[start..];
    (id.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')).then_some((&s[..start], id))
}

/// The param names a field value writes: a bare name, or the branches of a trailing `? a : b`.
fn written_names(v: &str) -> Vec<String> {
    let t = v.trim();
    if !t.is_empty() && t.chars().all(is_word) && t.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        return vec![t.to_string()];
    }
    let Some((rest, b)) = ident_at_end(v.trim_end()) else { return vec![] };
    let Some(rest) = rest.trim_end().strip_suffix(':') else { return vec![] };
    let Some((rest, a)) = ident_at_end(rest.trim_end()) else { return vec![] };
    if rest.trim_end().ends_with('?') { vec![a.to_string(), b.to_string()] } else { vec![] }
}

/// `x == ''` / `'' != x` (or `""`) for a retyped `x` → a null check (the TS regex's replace).
fn empty_to_null(src: &str, names: &[String]) -> String {
    let c: Vec<char> = src.chars().collect();
    let text = |a: usize, b: usize| -> String { c[a..b].iter().collect() };
    let ws = |mut i: usize| {
        while i < c.len() && c[i].is_whitespace() {
            i += 1;
        }
        i
    };
    let op = |i: usize| -> Option<&'static str> {
        if i + 1 < c.len() && c[i + 1] == '=' {
            match c[i] {
                '=' => Some("=="),
                '!' => Some("!="),
                _ => None,
            }
        } else {
            None
        }
    };
    let empty = |i: usize| i + 1 < c.len() && ((c[i] == '\'' && c[i + 1] == '\'') || (c[i] == '"' && c[i + 1] == '"'));
    // The names that start at `i` on a word boundary, in the alternation's order.
    let names_at = |i: usize| -> Vec<&String> {
        if i > 0 && is_word(c[i - 1]) {
            return vec![];
        }
        names.iter().filter(|n| text(i, (i + n.chars().count()).min(c.len())) == **n).collect()
    };
    let mut out = String::new();
    let mut i = 0;
    'scan: while i < c.len() {
        // name op ''
        for n in names_at(i) {
            let j = ws(i + n.chars().count());
            if let Some(o) = op(j) {
                let k = ws(j + 2);
                if empty(k) {
                    out.push_str(&format!("{n} {o} null"));
                    i = k + 2;
                    continue 'scan;
                }
            }
        }
        // '' op name
        if empty(i) {
            let j = ws(i + 2);
            if let Some(o) = op(j) {
                let k = ws(j + 2);
                for n in names_at(k) {
                    let e = k + n.chars().count();
                    if e >= c.len() || !is_word(c[e]) {
                        out.push_str(&format!("null {o} {n}"));
                        i = e;
                        continue 'scan;
                    }
                }
            }
        }
        out.push(c[i]);
        i += 1;
    }
    out
}

/// A Text param written into a Date/DateTime field takes that type (see convert6to7.ts `retypeDateParams`).
fn retype_date_params(ctx: &mut Ctx, at: &str, action: &mut Value, kinds: &Kinds) {
    let params: Vec<(String, String)> = action["params"].as_array().into_iter().flatten().filter_map(|p| Some((p["name"].as_str()?.to_string(), p["type"].as_str()?.to_string()))).collect();
    let mut retyped: Vec<(String, String, String)> = vec![];
    fn visit(steps: &[Value], params: &[(String, String)], kinds: &Kinds, retyped: &mut Vec<(String, String, String)>) {
        for s in steps {
            let kind = match s["op"].as_str() {
                Some("insert") => s["kind"].as_str().map(String::from),
                Some("update") => s["target"].as_str().and_then(|t| params.iter().find(|(n, _)| n == t)).and_then(|(_, ty)| {
                    let ty = ty.strip_suffix('?').unwrap_or(ty);
                    ty.strip_prefix("Ref<").and_then(|r| r.strip_suffix('>')).map(String::from)
                }),
                _ => None,
            };
            if let (Some(kind), Some(fields)) = (kind, s["fields"].as_object()) {
                if let Some(kt) = kinds.get(&kind).and_then(Value::as_object) {
                    for (field, v) in fields {
                        let want = kt.get(field).and_then(Value::as_str).unwrap_or("");
                        let want = want.strip_suffix('?').unwrap_or(want);
                        let Some(v) = v.as_str() else { continue };
                        if want != "Date" && want != "DateTime" {
                            continue;
                        }
                        for name in written_names(v) {
                            let Some((_, ty)) = params.iter().find(|(n, t)| *n == name && (t == "Text" || t == "Text?")) else { continue };
                            if !retyped.iter().any(|(n, _, _)| *n == name) {
                                let to = format!("{want}{}", if ty.ends_with('?') { "?" } else { "" });
                                retyped.push((name, ty.clone(), to));
                            }
                        }
                    }
                }
            }
            for key in ["steps", "then", "else"] {
                if let Some(inner) = s[key].as_array() {
                    visit(inner, params, kinds, retyped);
                }
            }
        }
    }
    visit(action["steps"].as_array().map(Vec::as_slice).unwrap_or(&[]), &params, kinds, &mut retyped);
    if retyped.is_empty() {
        return;
    }
    if let Some(ps) = action["params"].as_array_mut() {
        for p in ps {
            if let Some((_, _, to)) = retyped.iter().find(|(n, _, _)| p["name"].as_str() == Some(n)) {
                p["type"] = Value::String(to.clone());
            }
        }
    }
    let names: Vec<String> = retyped.iter().map(|(n, _, _)| n.clone()).collect();
    fn walk(steps: &mut [Value], names: &[String]) {
        let fix = |v: &mut Value| {
            if let Some(s) = v.as_str() {
                *v = Value::String(empty_to_null(s, names));
            }
        };
        for s in steps.iter_mut() {
            for key in ["expr", "cond", "in"] {
                if s.get(key).is_some() {
                    fix(&mut s[key]);
                }
            }
            for key in ["fields", "args"] {
                if let Some(m) = s.get_mut(key).and_then(Value::as_object_mut) {
                    for v in m.values_mut() {
                        fix(v);
                    }
                }
            }
            if let Some(w) = s.get_mut("query").and_then(|q| q.get_mut("where")) {
                fix(w);
            }
            for key in ["steps", "then", "else"] {
                if let Some(inner) = s.get_mut(key).and_then(Value::as_array_mut) {
                    walk(inner, names);
                }
            }
        }
    }
    if let Some(steps) = action.get_mut("steps").and_then(Value::as_array_mut) {
        walk(steps, &names);
    }
    ctx.warn(at, "paramRetyped", Some(&retyped.iter().map(|(n, from, to)| format!("{n}: {from} → {to}")).collect::<Vec<_>>().join(", ")));
}
