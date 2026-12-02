//! Gate 8: function preserved. Every spec field exists on its kind and is
//! shown on a screen (a binding path, a column, a field name or a label
//! naming it) or bound (written by a reachable action); every spec action
//! exists and is reachable from a screen event (`Event("name")`) or a
//! trigger (`on`), directly or through `call` steps. Names match
//! case-insensitively with `_`/`-` ignored (`sendInvoice` = `send_invoice`).

use std::collections::BTreeSet;

use serde_json::Value as Json;

use eengine_core::ir::StepKind;

use crate::walk::each_step;
use crate::{App, AppSpec, GateResult, Reason};

pub fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Every event name and every word the screens show or bind.
fn screen_words(j: &Json, events: &mut BTreeSet<String>, words: &mut BTreeSet<String>) {
    match j {
        Json::Object(o) => {
            if let Some(n) = o.get("event").and_then(|e| e.get("name")).and_then(Json::as_str) {
                events.insert(n.to_string());
            }
            for (k, v) in o {
                if k == "name" || k == "key" || k == "field" {
                    if let Some(s) = v.as_str() {
                        words.insert(norm(s));
                    }
                }
                screen_words(v, events, words);
            }
        }
        Json::Array(a) => a.iter().for_each(|x| screen_words(x, events, words)),
        Json::String(s) => {
            for part in s.split(|c: char| !c.is_alphanumeric() && c != '_') {
                if !part.is_empty() {
                    words.insert(norm(part));
                }
            }
        }
        _ => {}
    }
}

pub fn run(app: &App, spec: &AppSpec) -> GateResult {
    let mut g = GateResult::new(8);
    let mut events = BTreeSet::new();
    let mut words = BTreeSet::new();
    for key in ["templates", "screens"] {
        if let Some(t) = app.body_json.get(key) {
            screen_words(t, &mut events, &mut words);
        }
    }
    // reachability: screen events + triggers, closed over `call`
    let mut reach: BTreeSet<String> = BTreeSet::new();
    let mut todo: Vec<String> = Vec::new();
    for (name, a) in &app.body.actions {
        if events.contains(name) || a.has_on {
            todo.push(name.clone());
        }
    }
    while let Some(n) = todo.pop() {
        if !reach.insert(n.clone()) {
            continue;
        }
        if let Some(a) = app.body.actions.get(&n) {
            each_step(&a.steps, 0, &mut |s, _| {
                if let StepKind::Call { action, port: None, .. } = &s.kind {
                    todo.push(action.clone());
                }
            });
        }
    }
    // fields written by reachable actions
    let mut bound: BTreeSet<(String, String)> = BTreeSet::new();
    for n in &reach {
        let a = &app.body.actions[n];
        let mut lets: Vec<(String, String)> = a.params.iter().filter_map(|p| match p.ty.as_ref().map(|t| t.strip_opt().clone()) {
            Some(eengine_core::value::Ty::Ref(k)) => Some((p.name.clone(), k)),
            _ => None,
        }).collect();
        each_step(&a.steps, 0, &mut |s, _| match &s.kind {
            StepKind::Insert { kind, fields, let_, .. } => {
                for (f, _) in fields {
                    bound.insert((kind.clone(), f.clone()));
                }
                if let Some(l) = let_ {
                    lets.push((l.clone(), kind.clone()));
                }
            }
            StepKind::Set { target, field, .. } => {
                if let Some((_, k)) = lets.iter().find(|(n, _)| n == target) {
                    bound.insert((k.clone(), field.clone()));
                } else {
                    bound.insert((String::new(), field.clone()));
                }
            }
            StepKind::Update { target, fields } => {
                let k = lets.iter().find(|(n, _)| n == target).map(|(_, k)| k.clone()).unwrap_or_default();
                for (f, _) in fields {
                    bound.insert((k.clone(), f.clone()));
                }
            }
            _ => {}
        });
    }
    for (i, f) in spec.fields.iter().enumerate() {
        let (kind, field) = match f.split_once('.') {
            Some((k, f)) => (Some(k), f),
            None => (None, f.as_str()),
        };
        let kinds: Vec<&String> = app.body.records.keys().filter(|k| kind.is_none_or(|w| norm(w) == norm(k))).collect();
        let hit: Vec<(&String, &String)> = kinds
            .iter()
            .flat_map(|k| app.body.records[*k].fields.keys().filter(|x| norm(x) == norm(field)).map(move |x| (*k, x)))
            .collect();
        let Some((k, real)) = hit.first() else {
            g.reasons.push(Reason::with("fieldMissing", format!("/spec/fields/{i}"), format!("no record field `{f}`")));
            continue;
        };
        let shown = words.contains(&norm(real));
        let is_bound = bound.contains(&((*k).clone(), (*real).clone())) || bound.contains(&(String::new(), (*real).clone()));
        if !shown && !is_bound {
            g.reasons.push(Reason::with("fieldNotShown", format!("/records/{k}/fields/{real}"), format!("`{k}.{real}` is neither on a screen nor written by a reachable action")));
        }
    }
    for (i, a) in spec.actions.iter().enumerate() {
        match app.body.actions.keys().find(|x| norm(x) == norm(a)) {
            None => g.reasons.push(Reason::with("actionMissing", format!("/spec/actions/{i}"), format!("no action `{a}`"))),
            Some(real) if !reach.contains(real) => {
                g.reasons.push(Reason::with("actionUnreachable", format!("/actions/{real}"), format!("`{real}` has no screen event, trigger or caller")))
            }
            Some(_) => {}
        }
    }
    g.stats.insert("screenEvents".into(), events.len() as u64);
    g.stats.insert("reachableActions".into(), reach.len() as u64);
    g.stats.insert("specFields".into(), spec.fields.len() as u64);
    g.stats.insert("specActions".into(), spec.actions.len() as u64);
    g.settle()
}
