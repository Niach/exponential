//! Gate 3 beyond the checker: declared ⊆ the host allow-list, and
//! minimality (no declared op, `uses` entry or `requires` kind unused).
//! The checker already answers used ⊆ declared (`portNotDeclared`,
//! `portNotInUses`, `opNotDeclared`), unknown kinds/ops (`portKindUnknown`,
//! `opUnknown`) and `unusedPort`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value as Json;

use eengine_core::ir::{Body, StepKind};

use crate::walk::each_step;
use crate::{GateResult, HostProfile, Reason};

/// Kinds every engine 1 host offers; the allow-list cannot take them away.
const ALWAYS: [&str; 2] = ["seq", "ui"];

pub fn extra(envelope: &Json, body: &Body, profile: &HostProfile, g: &mut GateResult) {
    // what each action's steps really call: port -> ops
    let mut called: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (name, a) in &body.actions {
        let mut mine: BTreeSet<&str> = BTreeSet::new();
        each_step(&a.steps, 0, &mut |s, _| match &s.kind {
            StepKind::Port { port, call, .. } => {
                mine.insert(port);
                called.entry(port).or_default().insert(call);
            }
            StepKind::Call { port: Some(port), action, .. } => {
                mine.insert(port);
                called.entry(port).or_default().insert(action);
            }
            _ => {}
        });
        for (i, u) in a.uses.iter().enumerate() {
            if !mine.contains(u.as_str()) {
                g.reasons.push(Reason::with("unusedUse", format!("/actions/{name}/uses/{i}"), format!("`{name}` never calls port `{u}`")));
            }
        }
    }
    for (pname, port) in &body.ports {
        let used = called.get(pname.as_str());
        if port.kind != "app" && used.is_some() {
            for (i, op) in port.ops.iter().enumerate() {
                if !used.is_some_and(|u| u.contains(op.as_str())) {
                    g.reasons.push(Reason::with("unusedOp", format!("/ports/{pname}/ops/{i}"), format!("`{pname}.{op}` is declared, never called")));
                }
            }
        }
        if let Some(allow) = &profile.allow {
            if ALWAYS.contains(&port.kind.as_str()) {
                continue;
            }
            match allow.get(&port.kind) {
                None => g.reasons.push(Reason::with("kindNotAllowed", format!("/ports/{pname}/kind"), format!("port kind `{}` is outside the allow-list", port.kind))),
                Some(Some(ops)) => {
                    for (i, op) in port.ops.iter().enumerate() {
                        if !ops.contains(op) {
                            g.reasons.push(Reason::with("opNotAllowed", format!("/ports/{pname}/ops/{i}"), format!("`{}.{op}` is outside the allow-list", port.kind)));
                        }
                    }
                }
                Some(None) => {}
            }
        }
    }
    // `requires` (envelope): exactly the kinds the ports need
    let kinds: BTreeSet<&str> = body.ports.values().map(|p| p.kind.as_str()).collect();
    if let Some(req) = envelope.get("requires").and_then(Json::as_array) {
        for (i, r) in req.iter().enumerate() {
            let r = r.as_str().unwrap_or("");
            if !kinds.contains(r) {
                g.reasons.push(Reason::with("unusedRequire", format!("/requires/{i}"), format!("no port of kind `{r}`")));
            }
        }
    }
    g.stats.insert("ports".into(), body.ports.len() as u64);
    g.stats.insert("opsCalled".into(), called.values().map(|s| s.len() as u64).sum());
}
