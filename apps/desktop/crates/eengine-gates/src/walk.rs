//! Walking an action's steps (every nested block) and gate 4's log.

use eengine_core::ir::{Body, LetSource, Step, StepKind};

use crate::GateResult;

/// Every step, depth first, with its `for` depth.
pub fn each_step<'a>(steps: &'a [Step], depth: u32, f: &mut dyn FnMut(&'a Step, u32)) {
    for s in steps {
        f(s, depth);
        match &s.kind {
            StepKind::For { steps, .. } => each_step(steps, depth + 1, f),
            StepKind::If { then, else_, .. } => {
                each_step(then, depth, f);
                each_step(else_, depth, f);
            }
            StepKind::Let { source: LetSource::If { then, else_, .. }, .. } => {
                each_step(&then.steps, depth, f);
                each_step(&else_.steps, depth, f);
            }
            _ => {}
        }
    }
}

/// Gate 4 logs what the checker guaranteed: the call DAG, loop depth, sizes.
pub fn totality_stats(body: &Body, g: &mut GateResult) {
    let mut steps = 0u64;
    let mut max_depth = 0u64;
    let mut loops = 0u64;
    let mut calls = 0u64;
    for a in body.actions.values() {
        each_step(&a.steps, 0, &mut |s, d| {
            steps += 1;
            max_depth = max_depth.max(d as u64 + u64::from(matches!(s.kind, StepKind::For { .. })));
            match s.kind {
                StepKind::For { .. } => loops += 1,
                StepKind::Call { .. } => calls += 1,
                _ => {}
            }
        });
    }
    g.stats.insert("actions".into(), body.actions.len() as u64);
    g.stats.insert("fns".into(), body.fns.len() as u64);
    g.stats.insert("steps".into(), steps);
    g.stats.insert("forLoops".into(), loops);
    g.stats.insert("forDepth".into(), max_depth);
    g.stats.insert("calls".into(), calls);
}
