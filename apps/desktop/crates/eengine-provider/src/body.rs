//! The body of a `provider` package (express-provider.json, which is the
//! spec): the schema, then the semantic refusals in the fixture's order,
//! the first wins. The result is the [`Spec`] the runtime serves.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use eengine_core::ir::{parse_port_kinds, OpParam, PortKind};
use eengine_core::value::Ty;
use serde_json::{json, Map, Value};

use crate::engine::script_functions;

/// A refusal: `code` and an optional `detail` (`{refused, detail?}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: String,
    pub detail: Option<String>,
}

impl Refusal {
    pub fn new(code: &str, detail: impl Into<String>) -> Self {
        Self { code: code.into(), detail: Some(detail.into()) }
    }

    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("refused".into(), Value::String(self.code.clone()));
        if let Some(d) = &self.detail {
            m.insert("detail".into(), Value::String(d.clone()));
        }
        Value::Object(m)
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.detail {
            Some(d) => write!(f, "{} ({d})", self.code),
            None => f.write_str(&self.code),
        }
    }
}

impl std::error::Error for Refusal {}

/// The fixture, parsed once.
pub fn fixture() -> &'static Value {
    static F: OnceLock<Value> = OnceLock::new();
    F.get_or_init(|| serde_json::from_str(crate::PROVIDER_FIXTURE).expect("express-provider.json is JSON"))
}

/// The two op classes a provider offers (A6.2 without `reserve`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpClass {
    Read,
    Effect,
}

impl OpClass {
    pub fn name(self) -> &'static str {
        match self {
            OpClass::Read => "read",
            OpClass::Effect => "effect",
        }
    }
}

/// One op of the interface.
#[derive(Debug, Clone)]
pub struct Op {
    pub name: String,
    pub class: OpClass,
    pub description: Option<String>,
    pub params: Vec<OpParam>,
    /// None for an effect.
    pub result: Option<Ty>,
    pub max_items: Option<u64>,
    /// The labels of its results (default `["untrusted:<id>"]`).
    pub source: Vec<String>,
    /// The permission group of the op itself.
    pub group: String,
}

/// A port's scope by kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortScope {
    Files { slot: String },
    /// `local`: the origins include IP literals or localhost, as declared.
    Net { origins: Vec<String>, local: bool },
    /// `paths`: URL path prefixes (empty = any path of the origins).
    Secret { slot: String, origins: Vec<String>, positions: Vec<String>, paths: Vec<String> },
    Open { templates: Vec<Template> },
}

/// A piece of an `open` URL template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    /// `{int}`: 1 to 19 digits.
    Int,
    /// `{word}`: 1 to 64 of `A-Z a-z 0-9 _ -`.
    Word,
}

impl Piece {
    fn alphabet(&self) -> fn(char) -> bool {
        match self {
            Piece::Int => |c| c.is_ascii_digit(),
            _ => |c| c.is_ascii_alphanumeric() || c == '_' || c == '-',
        }
    }

    fn max_len(&self) -> usize {
        if *self == Piece::Int {
            19
        } else {
            64
        }
    }
}

/// An `open` URL template: a URL matches it EXACTLY or not at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    pub source: String,
    pub pieces: Vec<Piece>,
}

impl Template {
    /// Parse a template; None = a brace that is no known placeholder, or a
    /// scheme this runtime never opens.
    pub fn parse(source: &str) -> Option<Template> {
        let fx = fixture();
        let scheme = source.split_once(':')?.0;
        if strings(&fx["forbiddenSchemes"]).iter().any(|s| s == scheme) || strings(&fx["forbiddenSchemePrefixes"]).iter().any(|p| scheme.starts_with(p.as_str())) {
            return None;
        }
        let mut pieces = Vec::new();
        let mut rest = source;
        while !rest.is_empty() {
            match rest.find(['{', '}']) {
                Some(0) => {
                    let (piece, tail) = if let Some(t) = rest.strip_prefix("{int}") {
                        (Piece::Int, t)
                    } else if let Some(t) = rest.strip_prefix("{word}") {
                        (Piece::Word, t)
                    } else {
                        return None;
                    };
                    pieces.push(piece);
                    rest = tail;
                }
                Some(i) => {
                    pieces.push(Piece::Text(rest[..i].into()));
                    rest = &rest[i..];
                }
                None => {
                    pieces.push(Piece::Text(rest.into()));
                    rest = "";
                }
            }
        }
        // A placeholder ends at the end or at text outside its alphabet:
        // then the longest run is the only way to match (one pass).
        for pair in pieces.windows(2) {
            let own = match &pair[0] {
                Piece::Text(_) => continue,
                p => p.alphabet(),
            };
            match &pair[1] {
                Piece::Text(t) if !t.chars().next().is_some_and(own) => {}
                _ => return None,
            }
        }
        Some(Template { source: source.into(), pieces })
    }

    /// Whether `url` is this template with its placeholders filled: one
    /// left-to-right pass, a placeholder taking the longest run of its
    /// alphabet (what [`Template::parse`] admits makes that the only match).
    pub fn matches(&self, url: &str) -> bool {
        let mut s = url;
        for piece in &self.pieces {
            match piece {
                Piece::Text(t) => match s.strip_prefix(t.as_str()) {
                    Some(tail) => s = tail,
                    None => return false,
                },
                p => {
                    // The alphabets are ASCII: a char is a byte.
                    let run = s.chars().take_while(|c| p.alphabet()(*c)).count();
                    if run == 0 || run > p.max_len() {
                        return false;
                    }
                    s = &s[run..];
                }
            }
        }
        s.is_empty()
    }
}

/// Whether an origin's host is an IP literal or localhost.
pub fn local_origin(origin: &str) -> bool {
    let host = origin.trim_start_matches("https://").split(':').next().unwrap_or_default();
    host == "localhost" || host.ends_with(".localhost") || host.chars().all(|c| c.is_ascii_digit() || c == '.')
}

impl PortScope {
    pub fn kind(&self) -> &'static str {
        match self {
            PortScope::Files { .. } => "files",
            PortScope::Net { .. } => "net",
            PortScope::Secret { .. } => "secret",
            PortScope::Open { .. } => "open",
        }
    }
}

/// A port the script uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    pub name: String,
    pub why: String,
    pub group: String,
    pub scope: PortScope,
    /// The scope as the package declares it (the consent sheet shows it).
    pub declared: Value,
}

/// A feed: a read op re-read on its signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feed {
    pub name: String,
    pub op: String,
    pub poll_seconds: u64,
}

/// A checked body.
#[derive(Debug, Clone)]
pub struct Spec {
    /// The port kind it offers.
    pub kind: String,
    /// The interface as a format 7 port kind (types, ops).
    pub port_kind: PortKind,
    pub ops: BTreeMap<String, Op>,
    pub feeds: BTreeMap<String, Feed>,
    pub ports: BTreeMap<String, Port>,
    pub entry: String,
    pub tests: Vec<String>,
}

/// Whether a permission group is dangerous (express-provider.json `groups`).
pub fn dangerous(group: &str) -> bool {
    fixture()["groups"][group]["dangerous"].as_bool().unwrap_or(true)
}

impl Spec {
    /// The consent sheet: normal ports first, then the dangerous ones, each
    /// by name (`{port, kind, group, why, scope, dangerous?}`): the person
    /// sees the origins, slots and URL templates, not only the package's
    /// own `why`.
    pub fn consent(&self) -> Vec<Value> {
        let line = |p: &Port| {
            let mut v = json!({ "port": p.name, "kind": p.scope.kind(), "group": p.group, "why": p.why, "scope": p.declared });
            if dangerous(&p.group) {
                v["dangerous"] = Value::Bool(true);
            }
            v
        };
        let normal = self.ports.values().filter(|p| !dangerous(&p.group)).map(line);
        let danger = self.ports.values().filter(|p| dangerous(&p.group)).map(line);
        normal.chain(danger).collect()
    }

    /// The ports of a kind.
    pub fn ports_of<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Port> + 'a {
        self.ports.values().filter(move |p| p.scope.kind() == kind)
    }
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default()
}

fn sorted(o: Option<&Map<String, Value>>) -> Vec<(&String, &Value)> {
    let mut v: Vec<_> = o.into_iter().flatten().collect();
    v.sort_by(|a, b| a.0.cmp(b.0));
    v
}

/// The first named type in `ty` that `types` lacks, or a type a provider
/// cannot produce (`File`, `Ref`).
fn type_problem(ty: &Ty, types: &BTreeMap<String, Vec<(String, Ty)>>) -> bool {
    match ty {
        Ty::Named(n) => !types.contains_key(n),
        Ty::List(t, _) | Ty::Opt(t) => type_problem(t, types),
        Ty::File | Ty::Ref(_) => true,
        _ => false,
    }
}

/// Check a provider body. `id` = the package id, `assets` = the envelope's
/// asset paths, `text` = an asset's text (the entry script).
pub fn check(id: &str, body: &Value, assets: &BTreeSet<String>, text: &dyn Fn(&str) -> Option<String>) -> Result<Spec, Refusal> {
    let fx = fixture();
    let ports_json = body.get("ports").and_then(Value::as_object);
    // guiReserved
    for key in strings(&fx["reserved"]["bodyKeys"]) {
        if body.get(&key).is_some() {
            return Err(Refusal::new("guiReserved", format!("/body/{key}")));
        }
    }
    let reserved_kinds = strings(&fx["reserved"]["portKinds"]);
    for (name, p) in sorted(ports_json) {
        if p.get("kind").and_then(Value::as_str).is_some_and(|k| reserved_kinds.iter().any(|r| r == k)) {
            return Err(Refusal::new("guiReserved", format!("/body/ports/{name}")));
        }
    }
    // unknownPort
    for (name, p) in sorted(ports_json) {
        if let Some(k) = p.get("kind").and_then(Value::as_str) {
            if fx["hostPorts"].get(k).is_none() {
                return Err(Refusal::new("unknownPort", name.clone()));
            }
        }
    }
    // ir: the schema, then the interface's types
    if let Some(at) = eui_core::host::package7::schema_violation(&fx["schema"], body, "/body") {
        return Err(Refusal::new("ir", at));
    }
    let iface = &body["interface"];
    let kind = iface["kind"].as_str().unwrap_or_default().to_string();
    let mut kinds = Map::new();
    kinds.insert(kind.clone(), iface.clone());
    let port_kind = parse_port_kinds(&Value::Object(kinds)).map_err(|e| Refusal::new("ir", format!("/body/interface{}", e.path.strip_prefix(&format!("/{kind}")).unwrap_or(&e.path))))?;
    let port_kind = port_kind.into_values().next().expect("one kind");
    for (tn, fields) in &port_kind.types {
        for (f, ty) in fields {
            if type_problem(ty, &port_kind.types) {
                return Err(Refusal::new("ir", format!("/body/interface/types/{tn}/fields/{f}/type")));
            }
        }
    }
    for (name, sig) in &port_kind.ops {
        for (i, p) in sig.params.iter().enumerate() {
            if type_problem(&p.ty, &port_kind.types) {
                return Err(Refusal::new("ir", format!("/body/interface/ops/{name}/params/{i}/type")));
            }
        }
        if sig.result.as_ref().is_some_and(|t| type_problem(t, &port_kind.types)) {
            return Err(Refusal::new("ir", format!("/body/interface/ops/{name}/result")));
        }
    }
    // The ports, parsed (the schema made every scope well-formed).
    let mut ports = BTreeMap::new();
    for (name, p) in sorted(ports_json) {
        let s = &p["scope"];
        let scope = match p["kind"].as_str().unwrap_or_default() {
            "files" => PortScope::Files { slot: s["slot"].as_str().unwrap_or_default().into() },
            "net" => PortScope::Net { origins: strings(&s["origins"]), local: s["local"] == true },
            "secret" => PortScope::Secret { slot: s["slot"].as_str().unwrap_or_default().into(), origins: strings(&s["origins"]), positions: strings(&s["in"]), paths: strings(&s["paths"]) },
            // Unparsable templates are refused below (portScope).
            _ => PortScope::Open { templates: strings(&s["templates"]).iter().map(|t| Template::parse(t).unwrap_or(Template { source: t.clone(), pieces: Vec::new() })).collect() },
        };
        let (why, group) = (p["why"].as_str().unwrap_or_default().into(), p["group"].as_str().unwrap_or_default().into());
        ports.insert(name.clone(), Port { name: name.clone(), why, group, scope, declared: s.clone() });
    }
    // permissionGroup
    for p in ports.values() {
        let allowed = &fx["hostPorts"][p.scope.kind()]["allowedGroups"];
        if allowed.is_array() && !strings(allowed).contains(&p.group) {
            return Err(Refusal::new("permissionGroup", p.name.clone()));
        }
    }
    // The ops; effectResultUsed, sourceLabel
    let untrusted = format!("untrusted:{id}");
    let ops_json = iface["ops"].as_object();
    let mut ops = BTreeMap::new();
    for (name, sig) in &port_kind.ops {
        let raw = &ops_json.expect("the schema")[name];
        let class = if raw["class"] == "effect" { OpClass::Effect } else { OpClass::Read };
        if class == OpClass::Effect && sig.result.is_some() {
            return Err(Refusal::new("effectResultUsed", name.clone()));
        }
        ops.insert(
            name.clone(),
            Op {
                name: name.clone(),
                class,
                description: raw["description"].as_str().map(String::from),
                params: sig.params.clone(),
                result: sig.result.clone(),
                max_items: sig.max_items,
                source: if raw.get("source").is_some() { sig.source.clone() } else { vec![untrusted.clone()] },
                group: raw["group"].as_str().unwrap_or("normal").into(),
            },
        );
    }
    for op in ops.values() {
        if !op.source.contains(&untrusted) {
            return Err(Refusal::new("sourceLabel", op.name.clone()));
        }
    }
    // feedOp
    let mut feeds = BTreeMap::new();
    for (name, f) in sorted(body.get("feeds").and_then(Value::as_object)) {
        let op = f["op"].as_str().unwrap_or_default();
        match ops.get(op) {
            Some(o) if o.class == OpClass::Read && o.params.iter().all(|p| p.default.is_some()) => {}
            _ => return Err(Refusal::new("feedOp", name.clone())),
        }
        feeds.insert(name.clone(), Feed { name: name.clone(), op: op.into(), poll_seconds: f["change"]["poll"].as_u64().unwrap_or(60) });
    }
    // portScope
    let net_origins: BTreeSet<&String> = ports.values().filter_map(|p| if let PortScope::Net { origins, .. } = &p.scope { Some(origins) } else { None }).flatten().collect();
    let (mut file_slots, mut secret_slots) = (BTreeSet::new(), BTreeSet::new());
    for p in ports.values() {
        let ok = match &p.scope {
            PortScope::Files { slot } => file_slots.insert(slot.clone()),
            // An IP literal or localhost only when declared `local`, and
            // `local` only for such an origin: the sheet says it.
            PortScope::Net { origins, local } => *local == origins.iter().any(|o| local_origin(o)),
            PortScope::Secret { slot, origins, .. } => secret_slots.insert(slot.clone()) && origins.iter().all(|o| net_origins.contains(o)),
            PortScope::Open { templates } => templates.iter().all(|t| !t.pieces.is_empty()),
        };
        if !ok {
            return Err(Refusal::new("portScope", p.name.clone()));
        }
    }
    // assetUndeclared
    let entry = body["entry"].as_str().unwrap_or_default().to_string();
    let tests = strings(&body["tests"]);
    for path in std::iter::once(&entry).chain(tests.iter()) {
        if !assets.contains(path) {
            return Err(Refusal::new("assetUndeclared", path.clone()));
        }
    }
    // scriptCompile, missingFunction, functionArity, undeclaredFunction
    let script = text(&entry).ok_or_else(|| Refusal::new("scriptCompile", entry.clone()))?;
    let fns = script_functions(&script).map_err(|_| Refusal::new("scriptCompile", entry.clone()))?;
    let public: Vec<_> = fns.iter().filter(|f| f.public).collect();
    for op in ops.values() {
        if !public.iter().any(|f| f.name == op.name) {
            return Err(Refusal::new("missingFunction", op.name.clone()));
        }
    }
    for op in ops.values() {
        if !public.iter().any(|f| f.name == op.name && f.arity == op.params.len()) {
            return Err(Refusal::new("functionArity", op.name.clone()));
        }
    }
    let mut extra: Vec<&String> = public.iter().filter(|f| ops.get(&f.name).is_none_or(|o| o.params.len() != f.arity)).map(|f| &f.name).collect();
    extra.sort();
    if let Some(name) = extra.first() {
        return Err(Refusal::new("undeclaredFunction", (*name).clone()));
    }
    Ok(Spec { kind, port_kind, ops, feeds, ports, entry, tests })
}

#[cfg(test)]
mod tests {
    use super::{Piece, Template};

    /// Matching is one pass: a hostile template (built past the body check)
    /// against a long URL that does not match still answers at once.
    #[test]
    fn matching_is_linear() {
        let mut pieces = vec![Piece::Text("demo:".into())];
        pieces.extend(std::iter::repeat(Piece::Word).take(30));
        pieces.push(Piece::Text("!".into()));
        let hostile = Template { source: String::new(), pieces };
        let url = format!("demo:{}", "a".repeat(2000));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(hostile.matches(&url));
        });
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(2)), Ok(false));
    }

    #[test]
    fn a_placeholder_is_followed_by_text_outside_its_alphabet() {
        for t in ["demo:{word}{word}!", "demo:{int}{word}", "demo://run/{word}-x", "demo://run/{word}_", "demo://run/{int}0", "demo://run/{word}7"] {
            assert!(Template::parse(t).is_none(), "{t}");
        }
        for t in ["demo://run/{int}", "demo://run/{int}x", "demo://page/{word}?tab=main", "demo://a/{word}/{int}"] {
            assert!(Template::parse(t).is_some(), "{t}");
        }
        let t = Template::parse("demo://a/{word}/{int}").unwrap();
        assert!(t.matches("demo://a/x-y_z/42"));
        assert!(!t.matches("demo://a/x/y/42"));
        assert!(!t.matches(&format!("demo://a/{}/1", "w".repeat(65))));
    }
}
