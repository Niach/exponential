//! Gates 5 and 6 on the same runs.
//!
//! - **States:** stores built by inserting schema-generated records through
//!   the engine itself (a synthetic insert action per kind), so every
//!   seeded record already holds its kind's invariants, transitions
//!   (inserts hold the default) and `@unique`; plus the states the app's
//!   own actions reach on random walks.
//! - **Runs:** every action with schema-generated args on those states
//!   (property runs), and over the small domains of its params on small
//!   states (the bounded exhaustive check, capped).
//! - **Gate 5 (invariants preserved):** a run `requires` admitted must not
//!   end in `invariant` or `transition`: the action itself has to keep its
//!   kinds' invariants (the engine's rollback is the backstop, not the
//!   design). `unique` rollbacks are notes. z3 proves linear invariants
//!   for straight-line actions (feature `z3`).
//! - **Gate 6 (requires/ensures hold):** a run `requires` admitted ends in a
//!   commit or a `require` step, never `ensures` or a fault (`null`,
//!   `dangling`, `divisionByZero`, `overflow`, bounds, fuel); `requires`
//!   itself never faults. Runs a port could not answer are inconclusive.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Map, Value as Json};

use eengine_core::eval::State;
use eengine_core::ir::{parse_body, Body};
use eengine_core::run::{run as run_action, Failure, Invocation, Origin, Outcome};
use eengine_core::value::{blake3, Ty};

use crate::gen::{ids_of, kind_order, small, Gen, GenHost, Ids, Prng};
use crate::{App, GateResult, Options, Reason};

const SEED_PREFIX: &str = "_gate_seed_";
const NOW0: i64 = 1_767_225_600_000; // 2026-01-01T00:00:00.000Z

enum Class {
    Committed(State),
    Guarded,
    Unique(Failure),
    Invariant(Failure),
    Contract(Failure),
    Inconclusive(String),
}

fn classify(o: Outcome) -> Class {
    match o {
        Outcome::Committed(c) => Class::Committed(c.state),
        Outcome::Refused(f) => match f.code.as_str() {
            "requires" | "args" | "origin" => Class::Guarded,
            _ => Class::Contract(Failure { code: format!("requires:{}", f.code), ..f }),
        },
        Outcome::RolledBack { failure: f, .. } => match f.code.as_str() {
            "require" => Class::Guarded,
            "unique" => Class::Unique(f),
            "invariant" | "transition" => Class::Invariant(f),
            "portFailed" | "crossAppUnavailable" | "portNotGranted" | "seqExhausted" => Class::Inconclusive(f.code),
            _ => Class::Contract(f),
        },
    }
}

/// The body plus one synthetic insert action per (non-singleton) kind.
fn seeding_body(app: &App) -> Option<Body> {
    let mut j = app.body_json.clone();
    let actions = j.as_object_mut()?.entry("actions").or_insert(json!({}));
    for (kind, k) in &app.body.records {
        if k.singleton {
            continue;
        }
        let mut params = Vec::new();
        let mut fields = Map::new();
        for (f, fd) in &k.fields {
            if fd.computed.is_some() {
                continue;
            }
            // a transition field starts at its default (spec A6.1 4)
            let transition = app.body.invariants.iter().any(|i| {
                i.kind == *kind && matches!(&i.rule, eengine_core::ir::InvariantRule::Transition { field, .. } if field == f)
            });
            if transition && fd.default.is_some() {
                continue;
            }
            let mut p = json!({"name": f, "type": fd.type_src});
            if let Some(m) = fd.max {
                p["max"] = json!(m);
            }
            params.push(p);
            fields.insert(f.clone(), json!(f));
        }
        actions[format!("{SEED_PREFIX}{kind}")] = json!({"params": params, "uses": [], "steps": [{"op": "insert", "kind": kind, "fields": fields}]});
    }
    parse_body(&j).ok()
}

struct Runner<'a> {
    app: &'a App<'a>,
    opts: &'a Options,
    rng: Prng,
    n: u64,
    g5: GateResult,
    g6: GateResult,
    seen: BTreeSet<(u8, String, String)>,
}

impl Runner<'_> {
    fn invocation(&mut self, action: &str, args: Map<String, Json>) -> Invocation {
        self.n += 1;
        let r = blake3(&[b"exp.gates.rand.v1", &self.rng.next().to_be_bytes()]);
        Invocation { action: action.into(), args, origin: Origin::Gesture, now: NOW0 + self.n as i64 * 60_000, rand: r, device: "gate".into(), fuel: None }
    }

    fn exec(&mut self, body: &Body, state: &State, action: &str, args: Map<String, Json>) -> (Class, Option<String>) {
        let inv = self.invocation(action, args);
        let mut host = GenHost { body, kinds: self.app.kinds, fixtures: &self.opts.fixtures, rng: Prng::new(self.rng.next()), ids: ids_of(state), unanswered: None };
        let out = run_action(&self.app.package, body, self.app.kinds, state, &BTreeMap::new(), &inv, &mut host);
        (classify(out), host.unanswered)
    }

    /// Grow a store: `per_kind` records each, through the seeding actions.
    fn seed_state(&mut self, seeding: &Body, per_kind: u64, small_values: bool) -> State {
        let mut st = State::default();
        for kind in kind_order(&self.app.body) {
            let Some(act) = seeding.actions.get(&format!("{SEED_PREFIX}{kind}")) else { continue };
            let params: Vec<(String, Ty)> = act.params.iter().filter_map(|p| Some((p.name.clone(), p.ty.clone()?))).collect();
            for i in 0..per_kind {
                for _attempt in 0..8 {
                    let ids = ids_of(&st);
                    let args = if small_values { self.small_args(&params, &ids, i as usize) } else { self.random_args(&params, &ids) };
                    let Some(args) = args else { break };
                    let (c, _) = self.exec(seeding, &st, &format!("{SEED_PREFIX}{kind}"), args);
                    *self.g5.stats.entry("seedRuns".into()).or_default() += 1;
                    if let Class::Committed(s) = c {
                        st = s;
                        break;
                    }
                }
            }
        }
        st
    }

    fn random_args(&mut self, params: &[(String, Ty)], ids: &Ids) -> Option<Map<String, Json>> {
        let mut out = Map::new();
        for (n, t) in params {
            let v = Gen { body: &self.app.body, kinds: self.app.kinds, rng: &mut self.rng }.value(t, ids, 0)?;
            out.insert(n.clone(), v);
        }
        Some(out)
    }

    fn small_args(&mut self, params: &[(String, Ty)], ids: &Ids, which: usize) -> Option<Map<String, Json>> {
        let mut out = Map::new();
        for (n, t) in params {
            let d = small(t, &self.app.body, self.app.kinds, ids, 0);
            if d.is_empty() {
                return None;
            }
            out.insert(n.clone(), d[(which * 7 + n.len()) % d.len()].clone());
        }
        Some(out)
    }

    fn judge(&mut self, action: &str, args: &Map<String, Json>, c: Class, unanswered: Option<String>, how: &str) -> Option<State> {
        let args_text = Json::Object(args.clone()).to_string();
        match c {
            Class::Committed(s) => {
                *self.g6.stats.entry("committed".into()).or_default() += 1;
                return Some(s);
            }
            Class::Guarded => *self.g6.stats.entry("guarded".into()).or_default() += 1,
            Class::Unique(f) => {
                *self.g5.stats.entry("uniqueRollbacks".into()).or_default() += 1;
                if self.seen.insert((50, action.into(), f.field.clone().unwrap_or_default())) {
                    self.g5.notes.push(Reason::with("unique", format!("/actions/{action}"), format!("{} with args {args_text} ({how})", f.field.unwrap_or_default())));
                }
            }
            Class::Invariant(f) => {
                let which = f.invariant.clone().or(f.field.clone()).unwrap_or_default();
                if self.seen.insert((5, action.into(), format!("{}:{which}", f.code))) {
                    self.g5.reasons.push(Reason::with(&f.code, format!("/actions/{action}"), format!("{which} broken with args {args_text} ({how})")));
                }
            }
            Class::Contract(f) => {
                if self.seen.insert((6, action.into(), f.code.clone())) {
                    let path = f.path.clone().map(|p| format!("/actions/{action}{p}")).unwrap_or(format!("/actions/{action}"));
                    let msg = f.message.clone().map(|m| format!(": {m}")).unwrap_or_default();
                    self.g6.reasons.push(Reason::with(&f.code, path, format!("args {args_text} ({how}){msg}")));
                }
            }
            Class::Inconclusive(code) => {
                *self.g6.stats.entry("inconclusive".into()).or_default() += 1;
                let key = unanswered.unwrap_or(code.clone());
                if self.seen.insert((60, action.into(), key.clone())) {
                    self.g6.notes.push(Reason::with("inconclusive", format!("/actions/{action}"), format!("{code} ({key})")));
                }
            }
        }
        None
    }

    fn params(&self, action: &str) -> Vec<(String, Ty)> {
        self.app.body.actions[action].params.iter().filter_map(|p| Some((p.name.clone(), p.ty.clone()?))).collect()
    }
}

pub fn run(app: &App, opts: &Options, seed: u64) -> (GateResult, GateResult) {
    let mut r = Runner { app, opts, rng: Prng::new(seed), n: 0, g5: GateResult::new(5), g6: GateResult::new(6), seen: BTreeSet::new() };
    let Some(seeding) = seeding_body(app) else {
        r.g5.reasons.push(Reason::new("seeding", ""));
        return (r.g5.settle(), GateResult::skipped(6, Reason::new("seeding", "")));
    };
    let actions: Vec<String> = app.body.actions.keys().cloned().collect();
    let body = &app.body;

    // property runs: fresh random states, random args
    let mut states = vec![State::default()];
    for i in 0..4u64 {
        states.push(r.seed_state(&seeding, 1 + i, false));
    }
    for a in &actions {
        let params = r.params(a);
        for i in 0..opts.runs {
            let st = states[(i as usize) % states.len()].clone();
            let Some(args) = r.random_args(&params, &ids_of(&st)) else {
                *r.g6.stats.entry("noArgs".into()).or_default() += 1;
                continue;
            };
            let (c, un) = r.exec(body, &st, a, args.clone());
            *r.g5.stats.entry("propertyRuns".into()).or_default() += 1;
            r.judge(a, &args, c, un, &format!("property run {i}"));
        }
    }

    // random walks over the app's own actions
    for w in 0..opts.walks {
        let mut st = states[(w as usize) % states.len()].clone();
        for s in 0..opts.walk_len {
            let Some(a) = r.rng.pick(&actions).cloned() else { break };
            let params = r.params(&a);
            let Some(args) = r.random_args(&params, &ids_of(&st)) else { continue };
            let (c, un) = r.exec(body, &st, &a, args.clone());
            *r.g5.stats.entry("walkRuns".into()).or_default() += 1;
            if let Some(next) = r.judge(&a, &args, c, un, &format!("walk {w} step {s}")) {
                st = next;
            }
        }
    }

    // bounded exhaustive: small states x the product of the params' small domains
    let mut small_states = vec![State::default()];
    small_states.push(r.seed_state(&seeding, 1, true));
    small_states.push(r.seed_state(&seeding, 2, true));
    for a in &actions {
        let params = r.params(a);
        let mut done = 0u64;
        let mut truncated = false;
        'states: for (si, st) in small_states.clone().iter().enumerate() {
            let ids = ids_of(st);
            let domains: Vec<Vec<Json>> = params.iter().map(|(_, t)| small(t, body, app.kinds, &ids, 0)).collect();
            if domains.iter().any(Vec::is_empty) {
                continue;
            }
            let total: u64 = domains.iter().map(|d| d.len() as u64).try_fold(1u64, |acc, n| acc.checked_mul(n)).unwrap_or(u64::MAX);
            for idx in 0..total {
                if done >= opts.exhaustive_cap as u64 {
                    truncated = true;
                    break 'states;
                }
                let mut rest = idx;
                let mut args = Map::new();
                for ((n, _), d) in params.iter().zip(&domains) {
                    args.insert(n.clone(), d[(rest % d.len() as u64) as usize].clone());
                    rest /= d.len() as u64;
                }
                let (c, un) = r.exec(body, st, a, args.clone());
                done += 1;
                r.judge(a, &args, c, un, &format!("exhaustive state {si} #{idx}"));
            }
        }
        *r.g5.stats.entry("exhaustiveRuns".into()).or_default() += done;
        if truncated {
            r.g5.notes.push(Reason::with("exhaustiveTruncated", format!("/actions/{a}"), format!("stopped at {} runs", opts.exhaustive_cap)));
        }
    }
    r.g5.stats.insert("states".into(), (states.len() + small_states.len()) as u64);

    // z3 on the linear fragment
    if opts.z3 {
        crate::smt::prove_all(&app.body, &mut r.g5);
    }
    (r.g5.settle(), r.g6.settle())
}
