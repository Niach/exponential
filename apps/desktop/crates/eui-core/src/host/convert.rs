//! VAPP-315 (epic VAPP-310, docs/spec/apps.md Part I): THE MECHANICAL
//! CONVERTER FROM FORMAT 6 TO FORMAT 7, a line-by-line twin of
//! `packages/exponential-ui/src/host/convert6to7.ts`. What has a format 7
//! form is rewritten; everything else is left out and reported as a coded
//! issue at its JSON pointer in the INPUT. The rules are
//! `packages/eengine/fixtures/express-convert.json` (its `$comment`), which
//! both replay. The output is unsigned.

use serde_json::{json, Map, Value};

use super::expressions::record_row_type;
use super::package7::asset_entry;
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
    "abs", "all", "ceil", "contains", "date", "dateAdd", "dateDiff", "day", "dec", "distinct", "encode", "endsWith", "exists", "exists_one", "fill", "filter", "floor", "fold", "formatDate", "groupBy", "int", "isoWeek", "join", "lower", "map", "max", "min", "money", "month", "replace", "round", "size", "sortBy", "split",
    "startsWith", "sum", "text", "trim", "upper", "weekday", "year",
];
const NET_OPS: &[&str] = &["https.get", "https.post"];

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
pub struct Rewrite {
    pub expr: String,
    pub vars: Vec<String>,
    pub fns: Vec<String>,
}

/// Format 6 action CEL → format 7 (see convert6to7.ts `rewriteCel`).
pub fn rewrite_cel(src: &str) -> Rewrite {
    let s: Vec<char> = src.chars().collect();
    let mut out = String::new();
    let mut vars: Vec<String> = Vec::new();
    let mut fns: Vec<String> = Vec::new();
    let mut last = '\0';
    let mut i = 0;
    let read_ident = |at: usize| -> String { s[at.min(s.len())..].iter().take_while(|c| is_part(**c)).collect() };
    let starts_with = |at: usize, pat: &str| -> bool {
        let p: Vec<char> = pat.chars().collect();
        at + p.len() <= s.len() && s[at..at + p.len()] == p[..]
    };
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
                let call = s.get(next) == Some(&'(');
                if (name == "data" || name == "me" || ((name == "now" || name == "today") && call)) && !vars.contains(&name) {
                    vars.push(name.clone());
                }
            }
            if s.get(next) == Some(&'(') && name != "has" && name != "now" && name != "today" && !STDLIB_FUNCTIONS.contains(&name.as_str()) && !fns.contains(&name) {
                fns.push(name.clone());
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
    Rewrite { expr: out, vars, fns }
}

struct FieldOut {
    ty: Option<String>,
    max: Option<Value>,
    issue: Option<&'static str>,
}

fn base_type(s: &Map<String, Value>) -> FieldOut {
    let types: Vec<&Value> = match s.get("type") {
        Some(Value::Array(a)) => a.iter().filter(|t| t.as_str() != Some("null")).collect(),
        Some(t) => vec![t],
        None => vec![&Value::Null],
    };
    let ty = if types.len() == 1 { types[0].as_str() } else { None };
    let simple = |t: &str| FieldOut { ty: Some(t.into()), max: None, issue: None };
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
                return FieldOut { ty: Some("Text".into()), max: None, issue: Some("enumValue") };
            }
            match s.get("format").and_then(Value::as_str) {
                Some("date") => simple("Date"),
                Some("date-time") => simple("DateTime"),
                Some("attachment") => FieldOut { ty: Some("Text".into()), max: None, issue: Some("attachment") },
                _ => simple("Text"),
            }
        }
        Some("array") => {
            let item = match s.get("items").and_then(Value::as_object) {
                Some(i) => base_type(i),
                None => FieldOut { ty: None, max: None, issue: Some("fieldType") },
            };
            match item.ty {
                Some(t) if !t.starts_with("List<") => match s.get("maxLength").filter(|v| v.is_number()) {
                    None => FieldOut { ty: Some(format!("List<{t}>")), max: None, issue: Some("listBound") },
                    Some(m) => FieldOut { ty: Some(format!("List<{t}>")), max: Some(m.clone()), issue: item.issue },
                },
                _ => FieldOut { ty: None, max: None, issue: Some(item.issue.unwrap_or("fieldType")) },
            }
        }
        _ => FieldOut { ty: None, max: None, issue: Some("fieldType") },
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

#[derive(Default)]
struct Ctx {
    issues: Vec<Value>,
    kinds: Map<String, Value>,
    ports: Vec<(String, Port)>,
}

#[derive(Clone)]
struct Param {
    name: String,
    ty: String,
}

impl Ctx {
    fn issue(&mut self, path: &str, code: &str, detail: Option<&str>) {
        let mut m = Map::new();
        m.insert("path".into(), Value::String(path.into()));
        m.insert("code".into(), Value::String(code.into()));
        if let Some(d) = detail {
            m.insert("detail".into(), Value::String(d.into()));
        }
        self.issues.push(Value::Object(m));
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
        fields.iter().map(|(name, f)| Param { name: name.clone(), ty: f["type"].as_str().unwrap_or("").into() }).collect()
    }

    /// A format 6 literal or CEL slot → format 7 CEL.
    fn cel_slot(&mut self, v: &Value, at: &str) -> Option<String> {
        match v {
            Value::String(s) => {
                let r = rewrite_cel(s);
                for name in &r.vars {
                    let code = match name.as_str() {
                        "now" | "today" => "clock",
                        "me" => "actorVar",
                        _ => "surfaceVar",
                    };
                    self.issue(at, code, Some(name));
                }
                for name in &r.fns {
                    self.issue(at, "celFunction", Some(name));
                }
                Some(r.expr)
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

    /// A records write → an insert or update step.
    fn write_step(&mut self, up: &Map<String, Value>, at: &str, params: &mut [Param], slot: &Slot, template: bool) -> Option<Value> {
        let kind = up.get("kind").and_then(Value::as_str).unwrap_or("");
        let Some(kind7) = self.kind7(kind) else {
            self.issue(&format!("{at}/kind"), "unknownKind", Some(kind));
            return None;
        };
        let fields = self.cel_map(up.get("data"), &format!("{at}/data"), slot);
        let Some(id) = up.get("id") else {
            return Some(json!({ "op": "insert", "kind": kind7, "fields": fields }));
        };
        match param_ref(id, template) {
            Some(target) if ref_param(params, &target, &kind7) => Some(json!({ "op": "update", "target": target, "fields": fields })),
            _ => {
                self.issue(&format!("{at}/id"), "upsertId", None);
                None
            }
        }
    }

    fn convert_steps(&mut self, steps: Option<&Value>, at: &str, params: &mut [Param]) -> Vec<Value> {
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
                if let Some(s) = self.write_step(up, &format!("{p}/records_upsert"), params, &Slot::Cel, false) {
                    out.push(s);
                }
            } else if let Some(del) = st.get("records_delete").and_then(Value::as_object) {
                let at_id = format!("{p}/records_delete/id");
                match del.get("id").and_then(|v| param_ref(v, false)) {
                    None => self.issue(&at_id, "deleteKind", None),
                    Some(target) => {
                        deletes.push((out.len(), at_id, target.clone()));
                        out.push(json!({ "op": "delete", "target": target }));
                    }
                }
            } else if st.get("set").is_some_and(Value::is_object) {
                self.issue(&p, "uiStep", Some("set"));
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
        for (i, at_id, target) in deletes.into_iter().rev() {
            if !params.iter().find(|x| x.name == target).is_some_and(|x| x.ty.starts_with("Ref<")) {
                self.issue(&at_id, "deleteKind", None);
                out.remove(i);
            }
        }
        out
    }

    /// A binding run → the steps of its action.
    fn run_steps(&mut self, run: Option<&Value>, at: &str, params: &mut [Param], roots: Vec<(String, String)>) -> Option<Vec<Value>> {
        let slot = Slot::Template(roots);
        let Some(run) = run.and_then(Value::as_object) else {
            self.issue(at, "run", None);
            return None;
        };
        if let Some(r) = run.get("records").and_then(Value::as_object) {
            if r.get("op").and_then(Value::as_str) != Some("upsert") {
                let op = match r.get("op") {
                    Some(Value::String(s)) => s.clone(),
                    Some(v) => crate::json::to_js_string(v),
                    None => "undefined".into(),
                };
                self.issue(&format!("{at}/records"), "exposeRead", Some(&op));
                return None;
            }
            return self.write_step(r, &format!("{at}/records"), params, &slot, true).map(|s| vec![s]);
        }
        if let Some(action) = run.get("action").and_then(Value::as_str) {
            let empty = json!({});
            let args = run.get("args").filter(|a| !a.is_null()).unwrap_or(&empty);
            return self.call_step(action, Some(args), &format!("{at}/action"), &slot, None).map(|s| vec![s]);
        }
        if let (Some(up), Some(tool)) = (run.get("upstream").and_then(Value::as_str), run.get("tool").and_then(Value::as_str)) {
            let name = ident(up);
            if !is_op(tool) {
                self.issue(&format!("{at}/tool"), "opName", Some(tool));
                return None;
            }
            self.add_port(&name, "mcp", &[tool], Some(json!({ "server": up })), None);
            let args = self.cel_map(run.get("args"), &format!("{at}/args"), &slot);
            return Some(vec![json!({ "op": "port", "port": name, "call": tool, "args": args })]);
        }
        if let Some(agent) = run.get("agent").and_then(Value::as_str) {
            self.issue(&format!("{at}/agent"), "agentHandoff", Some(agent));
            return None;
        }
        self.issue(at, "run", None);
        None
    }

    fn rewrite_ui(&self, v: &Value) -> Value {
        match v {
            Value::String(s) => Value::String(self.records_source(s)),
            Value::Array(a) => Value::Array(a.iter().map(|x| self.rewrite_ui(x)).collect()),
            Value::Object(o) => Value::Object(
                o.iter()
                    .map(|(k, x)| {
                        let nv = match (k.as_str(), x.as_str()) {
                            ("@call", Some(name)) if name.starts_with("harness_") => Value::String(format!("app_{}", &name[8..])),
                            _ => self.rewrite_ui(x),
                        };
                        (k.clone(), nv)
                    })
                    .collect(),
            ),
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
    let mut out: Vec<Value> = vec![];
    for s in steps {
        if s["op"] == "port" && !out.contains(&s["port"]) {
            out.push(s["port"].clone());
        }
    }
    out
}

fn params_json(params: &[Param]) -> Value {
    Value::Array(params.iter().map(|p| json!({ "name": p.name, "type": p.ty })).collect())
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

const HANDLED: &[&str] = &[
    "formatVersion", "id", "name", "version", "catalogId", "templates", "functions", "sources", "theme", "icon", "description", "records", "tools", "extensions", "exposes", "upstreams", "queries", "migrations", "actions", "tests", "screens", "share", "capabilities",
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
        let mut rec = Map::new();
        rec.insert("fields".into(), Value::Object(fields));
        for key in ["title", "description", "policy"] {
            if let Some(v) = k.get(key) {
                rec.insert(key.into(), v.clone());
            }
        }
        if k.contains_key("transitions") {
            ctx.issue(&format!("{at}/transitions"), "transitions", None);
        }
        records.insert(kind7, Value::Object(rec));
    }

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
    if let Some(acts) = pkg.get("actions").and_then(Value::as_object) {
        for (name, raw) in acts {
            let at = format!("/actions/{}", escape(name));
            let mut params = ctx.params7(raw.get("params"), &format!("{at}/params"));
            let steps = ctx.convert_steps(raw.get("steps"), &format!("{at}/steps"), &mut params);
            actions.push((name.clone(), action_json(&params, &steps, None, None)));
        }
    }
    let add_action = |ctx: &mut Ctx, actions: &mut Vec<(String, Value)>, base: &str, at: &str, action: Value| {
        let mut name = ident(base);
        if actions.iter().any(|(n, _)| *n == name) {
            ctx.issue(at, "nameClash", Some(&name));
            name = format!("{name}_mcp");
        }
        actions.push((name, action));
    };
    if let Some(exposes) = pkg.get("exposes").and_then(Value::as_array) {
        for (i, raw) in exposes.iter().enumerate() {
            let at = format!("/exposes/{i}");
            let mut params = ctx.params7(raw.get("input"), &format!("{at}/input"));
            let Some(steps) = ctx.run_steps(raw.get("run"), &format!("{at}/run"), &mut params, vec![("input".into(), String::new())]) else { continue };
            let mut expose = Map::new();
            if let Some(d) = raw.get("description").and_then(Value::as_str) {
                expose.insert("description".into(), json!(d));
            }
            if let Some(a) = raw.get("access").and_then(Value::as_str).filter(|a| *a == "read" || *a == "write") {
                expose.insert("access".into(), json!(a));
            }
            let base = raw.get("name").and_then(Value::as_str).map(String::from).unwrap_or(format!("expose_{i}"));
            let action = action_json(&params, &steps, None, Some(Value::Object(expose)));
            add_action(&mut ctx, &mut actions, &base, &at, action);
        }
    }
    if let Some(triggers) = input.get("triggers").and_then(Value::as_array) {
        for (i, t) in triggers.iter().enumerate() {
            let at = format!("/triggers/{i}");
            if t.get("run").is_none_or(Value::is_null) {
                ctx.issue(&at, "agentWake", None);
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
                        params.push(Param { name: "record".into(), ty: format!("Ref<{k7}>") });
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
            let Some(steps) = ctx.run_steps(t.get("run"), &format!("{at}/run"), &mut params, roots) else { continue };
            let base = match (t.get("name").and_then(Value::as_str), kind) {
                (Some(n), k) if k != Some("event") && k != Some("webhook") => n.to_string(),
                _ => format!("on_{i}"),
            };
            let action = action_json(&params, &steps, Some(json!([on])), None);
            add_action(&mut ctx, &mut actions, &base, &at, action);
        }
    }

    // Reported, not converted.
    if pkg.contains_key("migrations") {
        ctx.issue("/migrations", "migrations", None);
    }
    if let Some(tests) = pkg.get("tests").and_then(Value::as_array).filter(|t| !t.is_empty()) {
        ctx.issue("/tests", "tests", Some(&tests.len().to_string()));
    }
    if let Some(ext) = pkg.get("extensions").and_then(Value::as_array) {
        for i in 0..ext.len() {
            ctx.issue(&format!("/extensions/{i}"), "extension", None);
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
    let version = pkg.get("version").and_then(Value::as_str).unwrap_or("");
    if !is_semver(version) {
        ctx.issue("/version", "packageVersion", Some(version));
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
        if p.kind != "app" && p.kind != "seq" && !requires.contains(&p.kind) {
            requires.push(p.kind.clone());
        }
    }
    requires.sort_by(|a, b| super::utf16_cmp(a, b));
    if !requires.is_empty() {
        env.insert("requires".into(), json!(requires));
    }
    if !asset_entries.is_empty() {
        env.insert("assets".into(), Value::Array(asset_entries));
    }
    env.insert("body".into(), Value::Object(body));
    json!({ "envelope": env, "assets": assets, "issues": ctx.issues })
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
