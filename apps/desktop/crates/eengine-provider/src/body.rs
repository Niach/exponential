//! The body of a `provider` package (express-provider.json, which is the
//! spec): the schema, then the semantic refusals in the fixture's order,
//! the first wins. The result is the [`Spec`] the runtime serves.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use eengine_core::ir::{parse_port_kinds, OpParam, PortKind};
use eengine_core::value::Ty;
use serde_json::{json, Map, Value};

use crate::engine::{script_functions, script_locators};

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
    /// #EXP-2791: what an effect op does to the world (`actClass`); None =
    /// undeclared (or a read op): whoever asks the person treats it like an
    /// irreversible one.
    pub act: Option<ActClass>,
    /// #EXP-2791: where an effect op acts. Always Some on an effect op
    /// (`destinationMissing`), always None on a read op (`opField`).
    pub destination: Option<OpDestination>,
    /// #EXP-2791: a read op whose arguments reach the service (a search
    /// text): the read is itself a way out.
    pub arguments_leave_device: bool,
}

/// What an effect op does that cannot be taken back
/// (packages/ede/fixtures/secrets-act.json `classes`, the one list).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActClass {
    SendsToPeople,
    Pays,
    Deletes,
    Other,
}

impl ActClass {
    pub const ALL: &[ActClass] = &[ActClass::SendsToPeople, ActClass::Pays, ActClass::Deletes, ActClass::Other];

    pub fn name(self) -> &'static str {
        match self {
            ActClass::SendsToPeople => "sends_to_people",
            ActClass::Pays => "pays",
            ActClass::Deletes => "deletes",
            ActClass::Other => "other",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|c| c.name() == name)
    }
}

/// The kinds of place an effect acts on (`acts.destinationKinds`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DestinationKind {
    /// This device only, or no single place.
    None,
    Room,
    Person,
    Repository,
    Account,
    Url,
}

impl DestinationKind {
    pub const ALL: &[DestinationKind] =
        &[DestinationKind::None, DestinationKind::Room, DestinationKind::Person, DestinationKind::Repository, DestinationKind::Account, DestinationKind::Url];

    pub fn name(self) -> &'static str {
        match self {
            DestinationKind::None => "none",
            DestinationKind::Room => "room",
            DestinationKind::Person => "person",
            DestinationKind::Repository => "repository",
            DestinationKind::Account => "account",
            DestinationKind::Url => "url",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|k| k.name() == name)
    }
}

/// An effect op's `destination`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpDestination {
    pub kind: DestinationKind,
    /// The param whose value is the exact id; None exactly for kind `none`.
    pub param: Option<String>,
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
    /// A GUI wrapper's reads of the app of [`Spec::ui`] (its scope is that
    /// block; the declared scope is empty).
    Ui,
}

/// A name in the `ui` blocks: exact, a prefix (`Name*`) or, in a locator,
/// one whole `{param}` the script fills.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NamePattern {
    Exact(String),
    Prefix(String),
    Param(String),
}

impl NamePattern {
    pub fn parse(text: &str) -> Self {
        if let Some(p) = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
            return NamePattern::Param(p.to_string());
        }
        match text.strip_suffix('*') {
            Some(prefix) => NamePattern::Prefix(prefix.to_string()),
            None => NamePattern::Exact(text.to_string()),
        }
    }

    /// Whether `name` (already sanitised by the caller) is this pattern;
    /// a `{param}` is its value in `params`, compared exactly.
    pub fn matches(&self, name: &str, params: &BTreeMap<String, String>) -> bool {
        match self {
            NamePattern::Exact(t) => name == t,
            NamePattern::Prefix(p) => name.starts_with(p.as_str()),
            NamePattern::Param(k) => params.get(k).is_some_and(|v| v == name),
        }
    }

    pub fn param(&self) -> Option<&str> {
        match self {
            NamePattern::Param(p) => Some(p),
            _ => None,
        }
    }
}

/// The wrapped app (`app`): how it is launched and recognised, its pins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiApp {
    pub name: String,
    pub argv: Vec<String>,
    /// Its main window's name.
    pub window: NamePattern,
    /// `ll` or `ll_CC`.
    pub language: String,
    /// `light` or `dark`.
    pub theme: String,
    pub width: u32,
    pub height: u32,
    pub versions: Vec<String>,
    /// How long the app gets to end after it is asked to (SIGTERM) before
    /// it is ended by force: `stop_grace` seconds, 1 to 60.
    pub stop_grace: std::time::Duration,
    /// The most its space may hold, in bytes, when the runtime reports
    /// health (app-wrappers.md 17.3): `memory_max_mb`, 64 to 8192.
    pub memory_max: u64,
}

/// The `stop_grace` of an `app` block without one.
pub const DEFAULT_STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(10);
/// The `memory_max_mb` of an `app` block without one (section 5 budgets
/// 0.5 GB per Electron app until measured: twice that).
pub const DEFAULT_MEMORY_MAX_MB: u64 = 1024;

/// A named element (`locators`): a role, a name, an id, a scope. Never an
/// index path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocatorDef {
    pub locator: String,
    /// epilot-tree's neutral role name (`ui.roles`).
    pub role: String,
    pub name: Option<NamePattern>,
    pub id: Option<String>,
    /// One word of the node's `class` attribute, exact (a web toolkit's
    /// DOM classes; at least 3 characters, one word).
    pub class: Option<String>,
    /// Searched only in this locator's subtree.
    pub within: Option<String>,
    pub many: bool,
}

/// What a declared dialog means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogMeaning {
    NeedsLogin,
    UpdateAvailable,
    Ignore,
}

/// A dialog the wrapper expects (`dialogs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogDef {
    pub dialog: String,
    /// By its window's name, or
    pub window: Option<NamePattern>,
    /// by its role: only a popup role (`ui.popupRoles`: an unnamed tooltip
    /// or menu), so a role can never silence a real dialog.
    pub role: Option<String>,
    pub means: DialogMeaning,
}

/// A GUI wrapper's blocks, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiSpec {
    /// The ui port's name.
    pub port: String,
    pub app: UiApp,
    pub locators: BTreeMap<String, LocatorDef>,
    pub dialogs: BTreeMap<String, DialogDef>,
}

impl UiSpec {
    /// The `{param}`s `locator` takes: its own and its `within` chain's,
    /// sorted.
    pub fn params(&self, locator: &str) -> Vec<String> {
        let mut out = std::collections::BTreeSet::new();
        let mut at = self.locators.get(locator);
        let mut steps = 0;
        while let Some(def) = at {
            if let Some(p) = def.name.as_ref().and_then(NamePattern::param) {
                out.insert(p.to_string());
            }
            steps += 1;
            if steps > self.locators.len() {
                break;
            }
            at = def.within.as_ref().and_then(|w| self.locators.get(w));
        }
        out.into_iter().collect()
    }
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
            PortScope::Ui => "ui",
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
    /// A GUI wrapper's blocks (with its ui port), else None.
    pub ui: Option<UiSpec>,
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
        // A ui port starts the app too: its first line is the `launch`
        // group's, with the app and its complete argv (the control over
        // what runs), then the `window` line (what it reads).
        let launch = |p: &Port| -> Option<Value> {
            let ui = self.ui.as_ref().filter(|_| p.scope == PortScope::Ui)?;
            let mut v = json!({ "port": p.name, "kind": p.scope.kind(), "group": "launch", "why": p.why, "scope": { "app": ui.app.name, "launches": ui.app.argv } });
            if dangerous("launch") {
                v["dangerous"] = Value::Bool(true);
            }
            Some(v)
        };
        let danger = self.ports.values().filter(|p| dangerous(&p.group)).flat_map(|p| launch(p).into_iter().chain(std::iter::once(line(p))));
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

/// A character a consent sheet would not show as it is: control, bidi,
/// zero-width, line or paragraph separator, tag.
fn hidden_char(c: char) -> bool {
    c.is_control() || matches!(c, '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{E0000}'..='\u{E007F}')
}

/// Check a provider body. `id` = the package id, `assets` = the envelope's
/// asset paths, `text` = an asset's text (the entry script).
pub fn check(id: &str, body: &Value, assets: &BTreeSet<String>, text: &dyn Fn(&str) -> Option<String>) -> Result<Spec, Refusal> {
    let fx = fixture();
    let ports_json = body.get("ports").and_then(Value::as_object);
    // uiBlockWithoutPort: app, locators, dialogs belong to a ui port.
    let ui_kind = fx["ui"]["portKind"].as_str().unwrap_or("ui");
    let has_ui = sorted(ports_json).iter().any(|(_, p)| p.get("kind").and_then(Value::as_str) == Some(ui_kind));
    for key in strings(&fx["ui"]["bodyKeys"]) {
        if body.get(&key).is_some() && !has_ui {
            return Err(Refusal::new("uiBlockWithoutPort", format!("/body/{key}")));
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
    // paramTwice: a param named twice would reach the script by position,
    // and the person would be shown one value while the script used another.
    for (name, sig) in &port_kind.ops {
        let mut seen = std::collections::BTreeSet::new();
        if !sig.params.iter().all(|p| seen.insert(p.name.as_str())) {
            return Err(Refusal::new("paramTwice", name.clone()));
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
            "ui" => PortScope::Ui,
            // Unparsable templates are refused below (portScope).
            _ => PortScope::Open { templates: strings(&s["templates"]).iter().map(|t| Template::parse(t).unwrap_or(Template { source: t.clone(), pieces: Vec::new() })).collect() },
        };
        let (why, group) = (p["why"].as_str().unwrap_or_default().into(), p["group"].as_str().unwrap_or_default().into());
        // A ui port's `window` line names its app and what it reads (its
        // `launch` line: `Spec::consent`).
        let declared = if scope == PortScope::Ui { json!({ "app": body["app"]["name"], "reads": "window content" }) } else { s.clone() };
        ports.insert(name.clone(), Port { name: name.clone(), why, group, scope, declared });
    }
    // permissionGroup
    for p in ports.values() {
        let allowed = &fx["hostPorts"][p.scope.kind()]["allowedGroups"];
        if allowed.is_array() && !strings(allowed).contains(&p.group) {
            return Err(Refusal::new("permissionGroup", p.name.clone()));
        }
    }
    // uiWithoutApp
    if let Some(p) = ports.values().find(|p| p.scope == PortScope::Ui) {
        if body.get("app").is_none() {
            return Err(Refusal::new("uiWithoutApp", p.name.clone()));
        }
    }
    if body.get("app").is_some() {
        // appArgv: no shell or launcher, no inline code: the consent line
        // shows `argv` and must say what runs.
        //
        // THE CONTROL IS THE CONSENT SHEET, not this list: a ui port shows a
        // dangerous `launch` line with the complete argv. The denylist below
        // is hygiene only (it cannot know every interpreter or flag).
        let argv = strings(&body["app"]["argv"]);
        let programs = strings(&fx["ui"]["refusedPrograms"]);
        let arguments = strings(&fx["ui"]["refusedArguments"]);
        let program = argv.first().map(|a| a.rsplit('/').next().unwrap_or(a).to_string()).unwrap_or_default();
        if programs.contains(&program) {
            return Err(Refusal::new("appArgv", "/body/app/argv/0"));
        }
        for (i, a) in argv.iter().enumerate() {
            // What the sheet shows is what runs: no control, bidi or
            // zero-width character; and never a package asset (the package
            // ships no code for the app to run).
            let asset = assets.contains(a.trim_start_matches("./"));
            if a.chars().any(hidden_char) || asset || (i > 0 && arguments.contains(a)) {
                return Err(Refusal::new("appArgv", format!("/body/app/argv/{i}")));
            }
        }
        // patternWide: a `prefix*` keeps minPrefix characters; `*` alone
        // would match every window and turn the dialog guard off.
        let min = fx["ui"]["minPrefix"].as_u64().unwrap_or(3) as usize;
        let wide = |v: &Value| v.as_str().and_then(|t| t.strip_suffix('*')).is_some_and(|prefix| !prefix.starts_with('{') && prefix.trim().chars().count() < min);
        if wide(&body["app"]["window"]) {
            return Err(Refusal::new("patternWide", "/body/app/window"));
        }
        for (name, d) in sorted(body["dialogs"].as_object()) {
            if wide(&d["window"]) {
                return Err(Refusal::new("patternWide", format!("/body/dialogs/{name}/window")));
            }
        }
        for (name, l) in sorted(body["locators"].as_object()) {
            if wide(&l["name"]) {
                return Err(Refusal::new("patternWide", format!("/body/locators/{name}/name")));
            }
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
                act: raw["actClass"].as_str().and_then(ActClass::from_name),
                destination: raw["destination"]["kind"]
                    .as_str()
                    .and_then(DestinationKind::from_name)
                    .map(|kind| OpDestination { kind, param: raw["destination"]["param"].as_str().map(String::from) }),
                arguments_leave_device: raw["argumentsLeaveDevice"] == true,
            },
        );
    }
    for op in ops.values() {
        if !op.source.contains(&untrusted) {
            return Err(Refusal::new("sourceLabel", op.name.clone()));
        }
    }
    // uiEffectNotYet: read ops only beside a ui port in this round.
    let ui_port = ports.values().find(|p| p.scope == PortScope::Ui).map(|p| p.name.clone());
    if ui_port.is_some() {
        if let Some(op) = ops.values().find(|o| o.class == OpClass::Effect) {
            return Err(Refusal::new("uiEffectNotYet", op.name.clone()));
        }
    }
    // opField: a field of the other op class.
    for op in ops.values() {
        let raw = &ops_json.expect("the schema")[&op.name];
        let others: &[&str] = match op.class {
            OpClass::Read => &["destination", "actClass"],
            OpClass::Effect => &["argumentsLeaveDevice"],
        };
        if others.iter().any(|field| raw.get(field).is_some()) {
            return Err(Refusal::new("opField", op.name.clone()));
        }
    }
    // destinationMissing
    if let Some(op) = ops.values().find(|o| o.class == OpClass::Effect && o.destination.is_none()) {
        return Err(Refusal::new("destinationMissing", op.name.clone()));
    }
    // destinationParam: one exact id the caller gave (no default, no list,
    // nothing optional).
    for op in ops.values() {
        let Some(name) = op.destination.as_ref().and_then(|d| d.param.as_ref()) else { continue };
        if !op.params.iter().any(|p| &p.name == name && matches!(p.ty, Ty::Text | Ty::Int) && p.default.is_none()) {
            return Err(Refusal::new("destinationParam", op.name.clone()));
        }
    }
    // actClassDestination: a room or a person is other people, whatever
    // class the package claims (`other` would make it grantable for the
    // session).
    if let Some(op) = ops.values().find(|o| {
        o.act == Some(ActClass::Other) && o.destination.as_ref().is_some_and(|d| matches!(d.kind, DestinationKind::Room | DestinationKind::Person))
    }) {
        return Err(Refusal::new("actClassDestination", op.name.clone()));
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
    // locatorUnknown, locatorCycle
    let ui = ui_port.map(|port| ui_spec(port, body));
    if let Some(ui) = &ui {
        for def in ui.locators.values() {
            if def.within.as_ref().is_some_and(|w| !ui.locators.contains_key(w)) {
                return Err(Refusal::new("locatorUnknown", def.locator.clone()));
            }
        }
        for def in ui.locators.values() {
            let mut at = def.within.clone();
            let mut steps = 0;
            while let Some(w) = at {
                if w == def.locator {
                    return Err(Refusal::new("locatorCycle", def.locator.clone()));
                }
                steps += 1;
                if steps > ui.locators.len() {
                    break;
                }
                at = ui.locators[&w].within.clone();
            }
        }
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
            // One app, one ui port: the first by name is the port.
            PortScope::Ui => ui.as_ref().is_some_and(|u| u.port == p.name),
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
    // locatorNotLiteral, locatorUndeclared, locatorUnused
    if let Some(ui) = &ui {
        let used = script_locators(&script).map_err(|_| Refusal::new("scriptCompile", entry.clone()))?;
        if let Some(line) = used.not_literal {
            return Err(Refusal::new("locatorNotLiteral", format!("{entry}:{line}")));
        }
        if let Some(name) = used.names.iter().find(|n| !ui.locators.contains_key(*n)) {
            return Err(Refusal::new("locatorUndeclared", name.clone()));
        }
        let within: BTreeSet<&String> = ui.locators.values().filter_map(|d| d.within.as_ref()).collect();
        if let Some(def) = ui.locators.values().find(|d| !used.names.contains(&d.locator) && !within.contains(&d.locator)) {
            return Err(Refusal::new("locatorUnused", def.locator.clone()));
        }
    }
    Ok(Spec { kind, port_kind, ops, feeds, ports, entry, tests, ui })
}

/// The `ui` blocks as data (the schema made them well-formed).
fn ui_spec(port: String, body: &Value) -> UiSpec {
    let a = &body["app"];
    let app = UiApp {
        name: a["name"].as_str().unwrap_or_default().into(),
        argv: strings(&a["argv"]),
        window: NamePattern::parse(a["window"].as_str().unwrap_or_default()),
        language: a["language"].as_str().unwrap_or_default().into(),
        theme: a["theme"].as_str().unwrap_or_default().into(),
        width: a["size"]["width"].as_u64().unwrap_or_default() as u32,
        height: a["size"]["height"].as_u64().unwrap_or_default() as u32,
        versions: strings(&a["versions"]),
        stop_grace: a["stop_grace"].as_u64().map_or(DEFAULT_STOP_GRACE, std::time::Duration::from_secs),
        memory_max: a["memory_max_mb"].as_u64().unwrap_or(DEFAULT_MEMORY_MAX_MB) * 1024 * 1024,
    };
    let locators = sorted(body.get("locators").and_then(Value::as_object))
        .into_iter()
        .map(|(name, l)| {
            let def = LocatorDef {
                locator: name.clone(),
                role: l["role"].as_str().unwrap_or_default().into(),
                name: l["name"].as_str().map(NamePattern::parse),
                id: l["id"].as_str().map(String::from),
                class: l["class"].as_str().map(String::from),
                within: l["within"].as_str().map(String::from),
                many: l["many"] == true,
            };
            (name.clone(), def)
        })
        .collect();
    let dialogs = sorted(body.get("dialogs").and_then(Value::as_object))
        .into_iter()
        .map(|(name, d)| {
            let means = match d["means"].as_str() {
                Some("needs_login") => DialogMeaning::NeedsLogin,
                Some("update_available") => DialogMeaning::UpdateAvailable,
                _ => DialogMeaning::Ignore,
            };
            (name.clone(), DialogDef { dialog: name.clone(), window: d["window"].as_str().map(NamePattern::parse), role: d["role"].as_str().map(String::from), means })
        })
        .collect();
    UiSpec { port, app, locators, dialogs }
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
