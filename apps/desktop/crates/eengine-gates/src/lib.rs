//! eengine-gates (#VAPP-319): the whole-app gates 1–9 of plan v3 §2.9.6, the
//! deterministic filter of the #GEN-6 dataset loop for App Express apps.
//!
//! | gate | id | what |
//! |---|---|---|
//! | 1 | `app:1` compiles | `.express` → format 7 envelope (a2ui-express), envelope refusals, IR shape |
//! | 2 | `app:2` typeChecks | the checker (eengine-core) on the IR: every code but ports and totality |
//! | 3 | `app:3` ports | used ⊆ declared ⊆ the host allow-list; no unused port, op, `uses` entry or `requires` kind |
//! | 4 | `app:4` total | the checker's totality codes; the stats are logged |
//! | 5 | `app:5` invariants | property runs on schema-generated states and args, random walks, a bounded exhaustive check over small domains, z3 for linear invariants (feature `z3`) |
//! | 6 | `app:6` contracts | on the same runs: a run `requires` admits never faults and always meets `ensures` |
//! | 7 | `app:7` packageTests | the package's `tests` against their recorded port answers (+ the caller's recorded port fixtures) |
//! | 8 | `app:8` function | every spec field shown or bound, every spec action reachable from a screen event or trigger |
//! | 9 | `app:9` screens | tokens built in; layout + a11y through [`ScreenGates`] (or the caller, from the emitted screens) |
//!
//! Every gate answers a [`GateResult`]: `pass`, `fail` (with reasons: a hard
//! negative) or `skipped` (with why). A report passes only when all nine ran
//! and passed ([`Report::passed`]); any `fail` rejects it ([`Report::rejected`]).
//! Nothing reads a clock, the environment or an OS random source: the runs
//! draw from a PRNG seeded by the package hash (or [`Options::seed`]).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Map, Value as Json};

use eengine_core::check::{self, Diag, LoadContext, UseEntry, Verdict};
use eengine_core::ir::{self, Body, PortKind};

mod compile;
mod function;
mod gen;
mod ports;
mod props;
mod screens;
pub mod smt;
mod tests_gate;
mod walk;

pub use screens::{check_tokens, screen_messages};

/// The gates' version, recorded in every report (the pipeline pins it).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The nine gates: number and name.
pub const GATES: [(u8, &str); 9] = [
    (1, "compiles"),
    (2, "typeChecks"),
    (3, "ports"),
    (4, "total"),
    (5, "invariants"),
    (6, "contracts"),
    (7, "packageTests"),
    (8, "function"),
    (9, "screens"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pass,
    Fail,
    Skipped,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Pass => "pass",
            Status::Fail => "fail",
            Status::Skipped => "skipped",
        }
    }
}

/// Why a gate failed (or was skipped): a stable code, a JSON pointer into
/// the body (or the source position `line:column`), and a detail for people.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Reason {
    pub code: String,
    pub path: String,
    pub detail: Option<String>,
}

impl Reason {
    pub fn new(code: &str, path: impl Into<String>) -> Reason {
        Reason { code: code.to_string(), path: path.into(), detail: None }
    }
    pub fn with(code: &str, path: impl Into<String>, detail: impl Into<String>) -> Reason {
        Reason { code: code.to_string(), path: path.into(), detail: Some(detail.into()) }
    }
    fn from_diag(d: &Diag) -> Reason {
        Reason::new(&d.code, d.path.clone())
    }
    pub fn to_json(&self) -> Json {
        let mut o = Map::new();
        o.insert("code".into(), json!(self.code));
        o.insert("path".into(), json!(self.path));
        if let Some(d) = &self.detail {
            o.insert("detail".into(), json!(d));
        }
        Json::Object(o)
    }
}

/// One gate's verdict.
#[derive(Debug, Clone, PartialEq)]
pub struct GateResult {
    pub gate: u8,
    pub status: Status,
    /// Fail: the hard reasons. Skipped: why it did not run.
    pub reasons: Vec<Reason>,
    /// Logged, never rejecting (warnings, truncations, inconclusive runs).
    pub notes: Vec<Reason>,
    /// Counters (runs, states, proofs…), for the log.
    pub stats: BTreeMap<String, u64>,
}

impl GateResult {
    fn new(gate: u8) -> GateResult {
        GateResult { gate, status: Status::Pass, reasons: Vec::new(), notes: Vec::new(), stats: BTreeMap::new() }
    }
    fn skipped(gate: u8, why: Reason) -> GateResult {
        GateResult { status: Status::Skipped, reasons: vec![why], ..GateResult::new(gate) }
    }
    /// Pass unless a reason was added.
    fn settle(mut self) -> GateResult {
        self.reasons.sort();
        self.reasons.dedup();
        self.notes.sort();
        self.notes.dedup();
        if self.status == Status::Pass && !self.reasons.is_empty() {
            self.status = Status::Fail;
        }
        self
    }
    pub fn id(&self) -> String {
        format!("app:{}", self.gate)
    }
    pub fn name(&self) -> &'static str {
        GATES[(self.gate - 1) as usize].1
    }
    pub fn to_json(&self) -> Json {
        json!({
            "gate": self.id(),
            "name": self.name(),
            "verdict": self.status.as_str(),
            "reasons": self.reasons.iter().map(Reason::to_json).collect::<Vec<_>>(),
            "notes": self.notes.iter().map(Reason::to_json).collect::<Vec<_>>(),
            "stats": self.stats,
        })
    }
}

/// The verdicts of one app.
#[derive(Debug, Clone)]
pub struct Report {
    /// The package id (from the envelope), when gate 1 got that far.
    pub package: Option<String>,
    /// `blake3:<hex>` of the envelope, when it compiled.
    pub hash: Option<String>,
    /// The PRNG seed the runs used.
    pub seed: u64,
    /// Gates 1..=9 in order.
    pub gates: Vec<GateResult>,
    /// Each screen template's A2UI messages, by template id, for a caller
    /// that runs the screen gates itself ([`Options::emit_screens`]).
    pub screens: Option<BTreeMap<String, Json>>,
    /// The compiled envelope (gate 1's output).
    pub envelope: Option<Json>,
}

impl Report {
    pub fn gate(&self, n: u8) -> &GateResult {
        &self.gates[(n - 1) as usize]
    }
    /// Any gate failed: a hard negative.
    pub fn rejected(&self) -> bool {
        self.gates.iter().any(|g| g.status == Status::Fail)
    }
    /// All nine ran and passed.
    pub fn passed(&self) -> bool {
        self.gates.iter().all(|g| g.status == Status::Pass)
    }
    pub fn failed(&self) -> Vec<String> {
        self.gates.iter().filter(|g| g.status == Status::Fail).map(GateResult::id).collect()
    }
    pub fn checked(&self) -> Vec<String> {
        self.gates.iter().filter(|g| g.status != Status::Skipped).map(GateResult::id).collect()
    }
    pub fn to_json(&self) -> Json {
        let mut o = Map::new();
        o.insert("gatesVersion".into(), json!(VERSION));
        o.insert("engine".into(), json!(eengine_core::ENGINE));
        o.insert("package".into(), json!(self.package));
        o.insert("hash".into(), json!(self.hash));
        o.insert("seed".into(), json!(self.seed));
        o.insert("ok".into(), json!(!self.rejected()));
        o.insert("passed".into(), json!(self.passed()));
        o.insert("failed".into(), json!(self.failed()));
        o.insert("checked".into(), json!(self.checked()));
        o.insert("gates".into(), Json::Array(self.gates.iter().map(GateResult::to_json).collect()));
        if let Some(s) = &self.screens {
            o.insert("screens".into(), json!(s));
        }
        Json::Object(o)
    }
}

/// The input: `.express` source or a format 7 envelope (JSON).
#[derive(Debug, Clone)]
pub enum Source {
    Express(String),
    Package(Json),
}

/// The host profile the app targets: its port kinds (the port SDK's shape,
/// `express-check.json` `portKinds`) and the dataset's allow-list of port
/// kinds and their ops (absent = every kind the profile offers, every op).
#[derive(Debug, Clone)]
pub struct HostProfile {
    pub port_kinds: Json,
    pub kinds: BTreeMap<String, PortKind>,
    pub allow: Option<BTreeMap<String, Option<BTreeSet<String>>>>,
}

impl HostProfile {
    /// `{portKinds: {...}, allow?: {kind: [op] | "*"}}` or the bare
    /// `portKinds` map. Engine 1's built-in kinds (`seq`, `app`, `ui`) are
    /// always offered.
    pub fn from_json(j: &Json) -> Result<HostProfile, String> {
        let (pk, allow) = match j.get("portKinds") {
            Some(pk) => (pk.clone(), j.get("allow")),
            None => (j.clone(), None),
        };
        let pk = if pk.is_null() { json!({}) } else { pk };
        let parsed = ir::parse_port_kinds(&pk).map_err(|e| format!("portKinds{}: not a port kind", e.path))?;
        let mut kinds = ir::builtin_kinds();
        for (k, v) in parsed {
            if !v.builtin {
                kinds.insert(k, v);
            }
        }
        let allow = match allow {
            None | Some(Json::Null) => None,
            Some(Json::Object(m)) => {
                let mut out = BTreeMap::new();
                for (k, v) in m {
                    let ops = match v {
                        Json::String(s) if s == "*" => None,
                        Json::Array(a) => Some(a.iter().filter_map(Json::as_str).map(str::to_string).collect()),
                        _ => return Err(format!("allow/{k}: a list of ops or \"*\"")),
                    };
                    out.insert(k.clone(), ops);
                }
                Some(out)
            }
            Some(_) => return Err("allow: an object".into()),
        };
        Ok(HostProfile { port_kinds: pk, kinds, allow })
    }

    /// Engine 1's built-ins only.
    pub fn builtin() -> HostProfile {
        HostProfile { port_kinds: json!({}), kinds: ir::builtin_kinds(), allow: None }
    }
}

/// What the app must preserve of its request (gate 8): record fields
/// (`Kind.field`, or a bare `field` in any kind) and actions.
#[derive(Debug, Clone, Default)]
pub struct AppSpec {
    pub fields: Vec<String>,
    pub actions: Vec<String>,
}

impl AppSpec {
    /// `{fields: ["Invoice.number", …], actions: ["issue", …]}`, or
    /// `{records: {Invoice: ["number"]}, actions: [...]}`.
    pub fn from_json(j: &Json) -> Result<AppSpec, String> {
        let mut spec = AppSpec::default();
        if let Some(a) = j.get("fields") {
            for f in a.as_array().ok_or("fields: a list")? {
                spec.fields.push(f.as_str().ok_or("fields: strings")?.to_string());
            }
        }
        if let Some(r) = j.get("records") {
            for (k, fs) in r.as_object().ok_or("records: an object")? {
                for f in fs.as_array().ok_or("records: lists of fields")? {
                    spec.fields.push(format!("{k}.{}", f.as_str().ok_or("records: field names")?));
                }
            }
        }
        if let Some(a) = j.get("actions") {
            for x in a.as_array().ok_or("actions: a list")? {
                spec.actions.push(x.as_str().ok_or("actions: strings")?.to_string());
            }
        }
        Ok(spec)
    }
}

/// One recorded port answer: `{port, op, args?, result}` or `{…, error}`.
/// `port` is the app's binding name or the port kind; `args` absent = any.
#[derive(Debug, Clone)]
pub struct Recorded {
    pub port: String,
    pub op: String,
    pub args: Option<Json>,
    pub result: Result<Json, String>,
}

impl Recorded {
    pub fn from_json(j: &Json) -> Result<Recorded, String> {
        let port = j.get("port").and_then(Json::as_str).ok_or("a fixture needs `port`")?.to_string();
        let op = j.get("op").and_then(Json::as_str).ok_or("a fixture needs `op`")?.to_string();
        let result = match (j.get("result"), j.get("error")) {
            (_, Some(e)) => Err(e.as_str().unwrap_or("error").to_string()),
            (Some(r), None) => Ok(r.clone()),
            (None, None) => Ok(Json::Null),
        };
        Ok(Recorded { port, op, args: j.get("args").cloned(), result })
    }
    pub fn list_from_json(j: &Json) -> Result<Vec<Recorded>, String> {
        let arr = j.get("fixtures").unwrap_or(j);
        arr.as_array().ok_or("fixtures: a list")?.iter().map(Recorded::from_json).collect()
    }
}

/// Gate 9's layout and accessibility checks, supplied by the caller (the
/// dataset pipeline's render farm; in-repo callers may plug their own).
pub trait ScreenGates {
    /// Problems with one screen; `messages` are its A2UI messages.
    fn check(&mut self, template: &str, messages: &[Json]) -> Vec<Reason>;
}

/// How hard the gates look.
#[derive(Debug, Clone)]
pub struct Options {
    pub profile: HostProfile,
    pub spec: Option<AppSpec>,
    /// Recorded port fixtures (IMAP, HTTP, codec…): gate 7's fallback for a
    /// test without its own answer, and the answers of gates 5–6's runs.
    pub fixtures: Vec<Recorded>,
    /// Property runs per action (gates 5–6).
    pub runs: u32,
    /// Random walks over the app's own actions, and their length.
    pub walks: u32,
    pub walk_len: u32,
    /// The bounded exhaustive check: at most this many (state, args) runs per action.
    pub exhaustive_cap: u32,
    /// None = derived from the package hash.
    pub seed: Option<u64>,
    /// Gate 5's z3 proofs (needs feature `z3` and `z3` on PATH; else noted).
    pub z3: bool,
    /// Put each screen's A2UI messages in the report.
    pub emit_screens: bool,
    /// An app without `tests` passes gate 7 (default: it fails, `noTests`).
    pub allow_no_tests: bool,
}

impl Options {
    pub fn new(profile: HostProfile) -> Options {
        Options {
            profile,
            spec: None,
            fixtures: Vec::new(),
            runs: 64,
            walks: 8,
            walk_len: 8,
            exhaustive_cap: 512,
            seed: None,
            z3: false,
            emit_screens: false,
            allow_no_tests: false,
        }
    }
}

/// The checker's codes by gate (express-check.json `totalityCases`,
/// `portCases`; spec A12 limits). Everything else is gate 2's.
pub const TOTALITY_CODES: [&str; 11] = [
    "boundArg",
    "costBound",
    "exprTooLong",
    "forTooDeep",
    "recursion",
    "unboundedList",
    "missingLimit",
    "tooManySteps",
    "tooManyKinds",
    "tooManyFields",
    "packageTooLarge",
];
pub const PORT_CODES: [&str; 12] = [
    "appHash",
    "appTargetMissing",
    "grantExceedsDeclared",
    "importUnknown",
    "opNotDeclared",
    "opUnknown",
    "portKindUnknown",
    "portNotDeclared",
    "portNotGranted",
    "portNotInUses",
    "scopeInvalid",
    "unusedPort",
];

fn gate_of(code: &str) -> u8 {
    if TOTALITY_CODES.contains(&code) {
        4
    } else if PORT_CODES.contains(&code) {
        3
    } else {
        2
    }
}

/// What gates 5–8 share: the checked app.
pub(crate) struct App<'a> {
    pub package: String,
    pub body_json: Json,
    pub body: Body,
    pub kinds: &'a BTreeMap<String, PortKind>,
}

/// Run the nine gates on one app.
pub fn check_app(source: &Source, opts: &Options, screens: Option<&mut dyn ScreenGates>) -> Report {
    let mut gates: Vec<GateResult> = Vec::new();
    let compiled = compile::compile(source, &opts.profile);
    let (g1, envelope) = compiled;
    let blocked = |gate: u8, by: u8| GateResult::skipped(gate, Reason::with("blocked", "", format!("gate app:{by} failed")));
    let Some((envelope, loaded_id, body)) = envelope else {
        gates.push(g1);
        for n in 2..=9 {
            gates.push(blocked(n, 1));
        }
        return Report { package: None, hash: None, seed: opts.seed.unwrap_or(0), gates, screens: None, envelope: None };
    };
    gates.push(g1);
    let hash = eengine_core::envelope::package_hash(&envelope);
    let seed = opts.seed.unwrap_or_else(|| {
        let h = eengine_core::value::blake3(&[b"exp.gates.seed.v1", hash.as_bytes()]);
        u64::from_be_bytes([h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]])
    });
    let body_json = envelope.get("body").cloned().unwrap_or(Json::Null);

    // ---- gates 2, 3, 4: the checker, partitioned by code
    let uses: Vec<UseEntry> = envelope
        .get("uses")
        .and_then(Json::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|u| {
                    Some(UseEntry {
                        kind: u.get("kind")?.as_str()?.into(),
                        id: u.get("id")?.as_str()?.into(),
                        major: u.get("major")?.as_u64()?,
                        hash: u.get("hash")?.as_str()?.into(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let verdict = check::check(&body, &opts.profile.kinds, &LoadContext { uses, ..LoadContext::default() });
    let mut g2 = GateResult::new(2);
    let mut g3 = GateResult::new(3);
    let mut g4 = GateResult::new(4);
    let mut checker_ok = true;
    {
        let mut put = |d: &Diag, hard: bool| {
            let g = match gate_of(&d.code) {
                2 => &mut g2,
                3 => &mut g3,
                _ => &mut g4,
            };
            if hard {
                g.reasons.push(Reason::from_diag(d));
            } else {
                g.notes.push(Reason::from_diag(d));
            }
        };
        match &verdict {
            Verdict::Ok { warnings, disabled } => {
                for w in warnings {
                    // Plan v3 §2.9.6: minimality is a gate, not a warning.
                    let hard = w.code == "unusedPort";
                    put(w, hard);
                }
                for a in disabled {
                    g3.notes.push(Reason::new("disabled", format!("/actions/{a}")));
                }
            }
            Verdict::Errors(es) | Verdict::Refused(es) => {
                checker_ok = false;
                for e in es {
                    put(e, true);
                }
            }
        }
    }
    ports::extra(&envelope, &body, &opts.profile, &mut g3);
    walk::totality_stats(&body, &mut g4);
    gates.push(g2.settle());
    gates.push(g3.settle());
    gates.push(g4.settle());

    let app = App { package: loaded_id.clone(), body_json: body_json.clone(), body, kinds: &opts.profile.kinds };

    // ---- gates 5, 6: runs; 7: package tests (need a checked app)
    if checker_ok {
        let (g5, g6) = props::run(&app, opts, seed);
        gates.push(g5);
        gates.push(g6);
        gates.push(tests_gate::run(&app, opts));
    } else {
        let by = if gates[1].status == Status::Fail { 2 } else if gates[2].status == Status::Fail { 3 } else { 4 };
        for n in 5..=7 {
            gates.push(blocked(n, by));
        }
    }

    // ---- gate 8 and 9 read the IR only
    gates.push(match &opts.spec {
        Some(spec) => function::run(&app, spec),
        None => GateResult::skipped(8, Reason::new("noSpec", "")),
    });
    let msgs = screens::screen_messages(&body_json);
    gates.push(screens::run(&msgs, screens));
    Report {
        package: Some(loaded_id),
        hash: Some(hash),
        seed,
        gates,
        screens: if opts.emit_screens { Some(msgs.into_iter().map(|(k, v)| (k, Json::Array(v))).collect()) } else { None },
        envelope: Some(envelope),
    }
}
