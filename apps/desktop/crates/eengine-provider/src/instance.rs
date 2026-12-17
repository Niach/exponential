//! A provider instance: a loaded package, the person's grants and the
//! host's ports. One call at a time (a FIFO queue), the args and the result
//! checked against the interface, typed failures, never an automatic retry,
//! and a step trace per call.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use eengine_core::value::{from_json, to_json, Shapes, Ty};
use serde_json::{Map, Value};

use crate::body::{Op, OpClass, Refusal};
use crate::convert::holds_capability;
use crate::error::{Failure, FailureKind};
use crate::host::{HostSide, Ports};
use crate::package::Provider;
use crate::rpc::Job;
use crate::{Limits, Runner};

pub use crate::host::Step;

/// What the person granted: the package's ports by name (at install or
/// first load, remembered per package hash; app-wrappers.md 13.1). The
/// slots' bindings are the [`Ports`]' (a directory, a secret).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grants {
    pub ports: BTreeSet<String>,
}

impl Grants {
    /// Every port the package declares (the consent sheet answered yes).
    pub fn all(provider: &Provider) -> Self {
        Self { ports: provider.spec.ports.keys().cloned().collect() }
    }
}

/// The answer of one call.
#[derive(Debug, Clone, PartialEq)]
pub struct CallResult {
    pub op: String,
    /// A read op's value (in format 7's JSON form), `{"done": true}` for an
    /// effect, or the failure.
    pub outcome: Result<Value, Failure>,
    /// The labels of the value (the op's `source`).
    pub labels: Vec<String>,
    pub trace: Vec<Step>,
    pub operations: u64,
}

/// FIFO turns: a call waits until every call that came before it ended.
#[derive(Default)]
struct Queue {
    state: Mutex<(u64, u64)>,
    turn: Condvar,
}

struct Turn<'a>(&'a Queue);

impl Queue {
    fn enter(&self) -> Turn<'_> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mine = s.0;
        s.0 += 1;
        while s.1 != mine {
            s = self.turn.wait(s).unwrap_or_else(|e| e.into_inner());
        }
        Turn(self)
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut s = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        s.1 += 1;
        self.0.turn.notify_all();
    }
}

/// A running provider.
pub struct Instance {
    provider: Provider,
    grants: Grants,
    ports: Ports,
    runner: Runner,
    limits: Limits,
    queue: Queue,
    /// Port calls still running, hung ones included (see `host::bounded`).
    in_flight: Arc<AtomicUsize>,
}

struct TypeShapes<'a>(&'a BTreeMap<String, Vec<(String, Ty)>>);

impl Shapes for TypeShapes<'_> {
    fn fields(&self, name: &str) -> Option<Vec<(String, Ty)>> {
        self.0.get(name).cloned()
    }
}

impl Instance {
    /// An instance; every declared port must be granted (`portNotGranted`,
    /// detail = the port), as format 7's required ports are.
    pub fn new(provider: Provider, grants: Grants, ports: Ports, runner: Runner) -> Result<Self, Refusal> {
        if let Some(missing) = provider.spec.ports.keys().find(|p| !grants.ports.contains(*p)) {
            return Err(Refusal::new("portNotGranted", missing.clone()));
        }
        Ok(Self { provider, grants, ports, runner, limits: Limits::default(), queue: Queue::default(), in_flight: Arc::default() })
    }

    /// Other limits than the defaults.
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    pub fn provider(&self) -> &Provider {
        &self.provider
    }

    /// #EXP-2791: the args of `op` as a call would hand them to the script:
    /// checked, defaults filled, values in format 7's JSON form, by param
    /// name. Completing them again changes nothing.
    pub fn complete_args(&self, op: &str, args: &Value) -> Result<Map<String, Value>, Failure> {
        let op = self.provider.spec.ops.get(op).ok_or_else(|| Failure::new(FailureKind::UnknownOp, format!("no op {op}")))?;
        Ok(named(op, &self.args(op, args)?))
    }

    /// The op's args, checked and completed: an object by param name,
    /// defaults filled, values in format 7's JSON form, in param order.
    fn args(&self, op: &Op, args: &Value) -> Result<Vec<Value>, Failure> {
        let invalid = |m: String| Failure::new(FailureKind::InvalidArgs, m);
        let empty = Map::new();
        let given = match args {
            Value::Null => &empty,
            Value::Object(o) => o,
            _ => return Err(invalid("the arguments are an object by param name".into())),
        };
        if let Some(extra) = given.keys().find(|k| !op.params.iter().any(|p| &p.name == *k)) {
            return Err(invalid(format!("{} takes no {extra}", op.name)));
        }
        let shapes = TypeShapes(&self.provider.spec.port_kind.types);
        op.params
            .iter()
            .map(|p| {
                let v = given.get(&p.name).or(p.default.as_ref()).ok_or_else(|| invalid(format!("{} needs {}", op.name, p.name)))?;
                from_json(v, &p.ty, &shapes).map(|v| to_json(&v)).map_err(|e| invalid(format!("{}: {}", p.name, e.0)))
            })
            .collect()
    }

    fn result(&self, op: &Op, value: &Value) -> Result<Value, Failure> {
        let bad = |m: String| Failure::new(FailureKind::BadResult, m);
        let ty = op.result.as_ref().expect("a read op has a result");
        if holds_capability(value) {
            return Err(bad("a capability in the result".into()));
        }
        let v = from_json(value, ty, &TypeShapes(&self.provider.spec.port_kind.types)).map_err(|e| bad(e.0))?;
        if let (Some(max), Some(items)) = (op.max_items, value.as_array()) {
            if items.len() as u64 > max {
                return Err(bad(format!("{} items, at most {max}", items.len())));
            }
        }
        Ok(to_json(&v))
    }

    /// Calls one op. Waits for the calls before it; never retries.
    pub fn call(&self, op: &str, args: &Value) -> CallResult {
        match self.call_gated(op, args, |_| Ok::<(), std::convert::Infallible>(())) {
            Ok(result) => result,
            Err(never) => match never {},
        }
    }

    /// #EXP-2791: [`Self::call`] with a last look: `gate` runs when this
    /// call's turn has come and its args are complete, right before the
    /// script starts, with exactly the args the script gets (by param
    /// name). An `Err` sends nothing and is returned as it is. A call that
    /// fails before (an unknown op, invalid args) never reaches the gate.
    pub fn call_gated<E>(&self, op: &str, args: &Value, gate: impl FnOnce(&Map<String, Value>) -> Result<(), E>) -> Result<CallResult, E> {
        let _turn = self.queue.enter();
        let Some(op) = self.provider.spec.ops.get(op) else {
            return Ok(CallResult { op: op.into(), outcome: Err(Failure::new(FailureKind::UnknownOp, format!("no op {op}"))), labels: Vec::new(), trace: Vec::new(), operations: 0 });
        };
        let fail = |f: Failure| CallResult { op: op.name.clone(), outcome: Err(f), labels: op.source.clone(), trace: Vec::new(), operations: 0 };
        // Between calls only hung port calls are still running.
        let hung = self.in_flight.load(Ordering::SeqCst);
        if hung >= self.limits.max_hung_port_calls {
            return Ok(fail(Failure::limit("hung_ports", format!("{hung} port calls of this instance never returned; restart it"))));
        }
        let args = match self.args(op, args) {
            Ok(a) => a,
            Err(f) => return Ok(fail(f)),
        };
        gate(&named(op, &args))?;
        let spec = &self.provider.spec;
        let granted_slots = |kind: &'static str| -> Vec<String> {
            spec.ports_of(kind)
                .filter(|p| self.grants.ports.contains(&p.name))
                .filter_map(|p| match &p.scope {
                    crate::PortScope::Files { slot } | crate::PortScope::Secret { slot, .. } => Some(slot.clone()),
                    _ => None,
                })
                .collect()
        };
        let job = Job {
            script: self.provider.script.clone(),
            entry: spec.entry.clone(),
            function: op.name.clone(),
            args,
            files: granted_slots("files"),
            secrets: granted_slots("secret"),
            // The declared locators, once the ui port is granted.
            locators: match &spec.ui {
                Some(ui) if self.grants.ports.contains(&ui.port) => ui.locators.keys().map(|name| crate::rpc::JobLocator { name: name.clone(), params: ui.params(name) }).collect(),
                _ => Vec::new(),
            },
            limits: self.limits,
        };
        let mut host = HostSide::new(&self.provider.id, spec, op.class, &self.ports, &self.grants.ports, self.limits, self.in_flight.clone());
        let outcome = self.runner.run(&job, &mut host);
        let operations = outcome.as_ref().map(|d| d.operations).unwrap_or(0);
        let (trace, fx) = host.finish();
        // An effect op reports what its port calls came to, never what the
        // script claims: done only when handed over and answered yes.
        let outcome = match (outcome, op.class) {
            (Ok(done), OpClass::Read) => self.result(op, &done.value),
            // A port call whose answer never came (it panicked, or the
            // script caught its failure): whatever the script returned.
            (Ok(_), OpClass::Effect) if fx.pending => Err(Failure::new(FailureKind::UnknownOutcome, "the effect may have happened: its port did not answer")),
            (Ok(_), OpClass::Effect) if fx.failed > 0 => Err(Failure::new(FailureKind::EffectFailed, format!("{} of {} effects failed", fx.failed, fx.failed + fx.done))),
            (Ok(_), OpClass::Effect) => Ok(serde_json::json!({ "done": fx.done > 0 })),
            (Err(f), OpClass::Effect) if fx.pending || fx.done > 0 => Err(Failure {
                kind: FailureKind::UnknownOutcome,
                limit: f.limit.clone(),
                error: f.error,
                message: format!("the effect may have happened: {f}"),
                ui: f.ui.clone(),
            }),
            (Err(f), OpClass::Effect) if fx.failed > 0 => Err(Failure { kind: FailureKind::EffectFailed, limit: None, error: f.error, message: format!("nothing happened: {f}"), ui: None }),
            (Err(f), _) => Err(f),
        };
        Ok(CallResult { op: op.name.clone(), outcome, labels: op.source.clone(), trace, operations })
    }
}

/// Positional args by param name.
fn named(op: &Op, args: &[Value]) -> Map<String, Value> {
    op.params.iter().map(|p| p.name.clone()).zip(args.iter().cloned()).collect()
}
