//! The worker's Rhai engine: the limits, the capabilities, the host
//! functions (each a call over a [`HostLink`]) and the helpers.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rhai::packages::{
    ArithmeticPackage, BasicArrayPackage, BasicBlobPackage, BasicFnPackage, BasicIteratorPackage, BasicMapPackage, BasicMathPackage, BasicStringPackage, BitFieldPackage, LogicPackage,
    MoreStringPackage, Package,
};
use rhai::{CallFnOptions, Dynamic, Engine, EvalAltResult, FnAccess, Map, ParseErrorType, Position, Scope};
use serde_json::{json, Value};

use crate::convert::{from_json, to_json};
use crate::error::{ErrorKind, Failure, FailureKind, HostError};
use crate::rpc::{Done, Job};
use crate::{helpers, Limits};

/// The capability for a path slot (`path_slot()`). A script holds it but
/// cannot make one from a string: files_* take only this type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathSlot(pub String);

/// The opaque handle of a secret slot (`secret()`); the value never enters
/// the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretHandle(pub String);

/// The functions that cross to the host (`kind: host` in `host-api.json`).
pub const HOST_FUNCTIONS: &[&str] = &["files_list", "files_read", "files_read_many", "net_get", "open_url", "log"];

/// The levels `log` takes.
pub const LOG_LEVELS: &[&str] = &["debug", "info", "warn", "error"];

/// Why a host call did not return a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// A host error, thrown into the script (catchable).
    Host(HostError),
    /// The host is gone or ended the call: the script stops (not catchable).
    Abort(String),
}

/// The worker's side of the host: stdio JSON-RPC in a worker process, a
/// channel in process.
pub trait HostLink {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, CallError>;
    fn notify(&mut self, method: &str, params: Value);
}

/// A shared link.
pub type Link = Rc<RefCell<dyn HostLink>>;

/// A host error as the script sees it: `#{kind, message}`.
pub(crate) fn throw(e: HostError) -> Box<EvalAltResult> {
    let mut m = Map::new();
    m.insert("kind".into(), Dynamic::from(e.kind.name().to_string()));
    m.insert("message".into(), Dynamic::from(e.message));
    Box::new(EvalAltResult::ErrorRuntime(Dynamic::from_map(m), Position::NONE))
}

fn terminate(token: &str) -> Box<EvalAltResult> {
    Box::new(EvalAltResult::ErrorTerminated(Dynamic::from(token.to_string()), Position::NONE))
}

/// What the host functions share: the link and the host-call budget.
#[derive(Clone)]
struct Host {
    link: Link,
    calls: Rc<Cell<u64>>,
    max_calls: u64,
}

impl Host {
    /// Counts a host call or a log line; false = the budget is spent.
    fn spend(&self) -> bool {
        self.calls.set(self.calls.get() + 1);
        self.calls.get() <= self.max_calls
    }

    fn call(&self, method: &str, params: Value) -> Result<Dynamic, Box<EvalAltResult>> {
        if !self.spend() {
            return Err(terminate("host_calls"));
        }
        match self.link.borrow_mut().call(method, params) {
            Ok(v) => Ok(from_json(&v)),
            Err(CallError::Host(e)) => Err(throw(e)),
            Err(CallError::Abort(why)) => Err(terminate(&format!("abort: {why}"))),
        }
    }
}

fn json_of(d: &Dynamic) -> Result<Value, Box<EvalAltResult>> {
    to_json(d).map_err(throw)
}

fn register_host(engine: &mut Engine, host: &Host, files: &[String], secrets: &[String]) {
    engine.register_type_with_name::<PathSlot>("PathSlot");
    engine.register_type_with_name::<SecretHandle>("SecretHandle");
    let files: Rc<Vec<String>> = Rc::new(files.to_vec());
    engine.register_fn("path_slot", move |slot: &str| -> Result<PathSlot, Box<EvalAltResult>> {
        if files.iter().any(|s| s == slot) {
            Ok(PathSlot(slot.to_string()))
        } else {
            Err(throw(HostError::denied(format!("no granted files port binds the slot {slot}"))))
        }
    });
    let secrets: Rc<Vec<String>> = Rc::new(secrets.to_vec());
    engine.register_fn("secret", move |slot: &str| -> Result<SecretHandle, Box<EvalAltResult>> {
        if secrets.iter().any(|s| s == slot) {
            Ok(SecretHandle(slot.to_string()))
        } else {
            Err(throw(HostError::denied(format!("no granted secret port declares the slot {slot}"))))
        }
    });
    let h = host.clone();
    engine.register_fn("files_list", move |slot: PathSlot, dir: &str| h.call("files_list", json!({ "slot": { "$slot": slot.0 }, "dir": dir })));
    let h = host.clone();
    engine.register_fn("files_read", move |slot: PathSlot, path: &str| h.call("files_read", json!({ "slot": { "$slot": slot.0 }, "path": path })));
    let h = host.clone();
    engine.register_fn("files_read_many", move |slot: PathSlot, paths: rhai::Array| {
        let paths = json_of(&Dynamic::from_array(paths))?;
        h.call("files_read_many", json!({ "slot": { "$slot": slot.0 }, "paths": paths }))
    });
    let h = host.clone();
    engine.register_fn("net_get", move |request: Map| {
        let r = json_of(&Dynamic::from_map(request))?;
        h.call("net_get", r)
    });
    let h = host.clone();
    engine.register_fn("open_url", move |url: &str| h.call("open_url", json!({ "url": url })).map(|_| ()));
    let h = host.clone();
    engine.register_fn("log", move |level: &str, message: &str| -> Result<(), Box<EvalAltResult>> {
        if !LOG_LEVELS.contains(&level) {
            return Err(throw(HostError::invalid(format!("log level {level} is not one of {LOG_LEVELS:?}"))));
        }
        if !h.spend() {
            return Err(terminate("host_calls"));
        }
        h.link.borrow_mut().notify("log", json!({ "level": level, "message": message }));
        Ok(())
    });
    // print and debug cannot fail: past the budget they send nothing and
    // the next operation check ends the call (see `build`).
    let h = host.clone();
    engine.on_print(move |s| {
        if h.spend() {
            h.link.borrow_mut().notify("log", json!({ "level": "info", "message": s }));
        }
    });
    let h = host.clone();
    engine.on_debug(move |s, _, _| {
        if h.spend() {
            h.link.borrow_mut().notify("log", json!({ "level": "debug", "message": s }));
        }
    });
}

/// The engine of one call: the standard package, the limits, the
/// capabilities for `files`/`secrets`, the host functions over `link`, the
/// helpers. `operations` follows the count.
pub fn build(limits: &Limits, link: &Link, operations: Rc<Cell<u64>>, files: &[String], secrets: &[String]) -> Engine {
    let mut engine = Engine::new_raw();
    // Rhai's standard packages WITHOUT LanguageCorePackage (`sleep`, `exit`,
    // `parse_json`, fn metadata, tags): the whole callable surface is pinned
    // in rhai-surface.txt.
    for package in [
        ArithmeticPackage::new().as_shared_module(),
        BasicStringPackage::new().as_shared_module(),
        BasicIteratorPackage::new().as_shared_module(),
        BasicFnPackage::new().as_shared_module(),
        BitFieldPackage::new().as_shared_module(),
        LogicPackage::new().as_shared_module(),
        BasicMathPackage::new().as_shared_module(),
        BasicArrayPackage::new().as_shared_module(),
        BasicBlobPackage::new().as_shared_module(),
        BasicMapPackage::new().as_shared_module(),
        MoreStringPackage::new().as_shared_module(),
    ] {
        engine.register_global_module(package);
    }
    engine
        .set_max_operations(limits.max_operations)
        .set_max_call_levels(limits.max_call_depth)
        .set_max_expr_depths(limits.max_expr_depth, limits.max_expr_depth)
        .set_max_string_size(limits.max_string_bytes)
        .set_max_array_size(limits.max_array_len)
        .set_max_map_size(limits.max_map_len);
    engine.disable_symbol("eval");
    let start = Instant::now();
    let timeout = Duration::from_millis(limits.timeout_ms);
    let host = Host { link: link.clone(), calls: Rc::default(), max_calls: limits.max_host_calls };
    let (calls, max_calls) = (host.calls.clone(), limits.max_host_calls);
    engine.on_progress(move |n| {
        operations.set(n);
        if calls.get() > max_calls {
            return Some(Dynamic::from("host_calls".to_string()));
        }
        (n % 1024 == 0 && start.elapsed() > timeout).then(|| Dynamic::from("timeout".to_string()))
    });
    register_host(&mut engine, &host, files, secrets);
    helpers::register(&mut engine);
    engine
}

struct NoHost;

impl HostLink for NoHost {
    fn call(&mut self, _: &str, _: Value) -> Result<Value, CallError> {
        Err(CallError::Abort("no host".into()))
    }
    fn notify(&mut self, _: &str, _: Value) {}
}

fn offline() -> Engine {
    let link: Link = Rc::new(RefCell::new(NoHost));
    build(&Limits::default(), &link, Rc::default(), &[], &[])
}

/// The `(name, arity)` of every function the worker registers, for the
/// spec test.
pub fn registered_functions() -> BTreeSet<(String, usize)> {
    offline()
        .gen_fn_signatures(false)
        .iter()
        .filter_map(|sig| {
            let (name, rest) = sig.split_once('(')?;
            let params = rest.split_once(')')?.0.trim();
            let arity = if params.is_empty() { 0 } else { params.split(',').count() };
            Some((name.to_string(), arity))
        })
        .collect()
}

/// Every function a script can call, standard packages included, as
/// `name(param types)` sorted (`rhai-surface.txt`).
pub fn callable_surface() -> Vec<String> {
    let mut v = offline().gen_fn_signatures(true);
    v.sort();
    v.dedup();
    v
}

/// A script fn as the host sees it, without running anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptFn {
    pub name: String,
    pub arity: usize,
    pub public: bool,
}

/// The fns of a script, compiled in the worker's engine (no host, no run);
/// `Err` = it does not compile.
pub fn script_functions(script: &str) -> Result<Vec<ScriptFn>, String> {
    let ast = offline().compile(script).map_err(|e| e.to_string())?;
    // A closure compiles to an `anon$…` fn: part of its fn, not an op.
    Ok(ast.iter_functions().filter(|f| !f.name.starts_with("anon$")).map(|f| ScriptFn { name: f.name.to_string(), arity: f.params.len(), public: f.access == FnAccess::Public }).collect())
}

/// Whether a script compiles in the worker's engine.
pub fn compile_check(script: &str) -> Result<(), String> {
    script_functions(script).map(|_| ())
}

/// Why `err` ended the call.
fn failure(err: &EvalAltResult) -> Failure {
    match err {
        EvalAltResult::ErrorTooManyOperations(_) => Failure::limit("operations", "too many operations"),
        EvalAltResult::ErrorStackOverflow(_) => Failure::limit("call_depth", "calls nested too deep"),
        EvalAltResult::ErrorDataTooLarge(what, _) => Failure::limit("data_size", format!("{what} too large")),
        EvalAltResult::ErrorTerminated(token, _) => match token.to_string().as_str() {
            "timeout" => Failure::limit("timeout", "wall-clock time is up"),
            "host_calls" => Failure::limit("host_calls", "too many host calls"),
            other => Failure::new(FailureKind::Crashed, other),
        },
        EvalAltResult::ErrorParsing(ParseErrorType::ExprTooDeep, _) => Failure::limit("expr_depth", "expression nested too deep"),
        EvalAltResult::ErrorInFunctionCall(name, _, inner, pos) => {
            let mut f = failure(inner);
            if f.kind == FailureKind::Script {
                f.message = format!("{} (in fn {name} at {pos})", f.message);
            }
            f
        }
        EvalAltResult::ErrorRuntime(v, pos) => {
            let field = |k: &str| v.read_lock::<Map>().and_then(|m| m.get(k).map(ToString::to_string));
            Failure {
                kind: FailureKind::Script,
                limit: None,
                error: field("kind").and_then(|k| ErrorKind::from_name(&k)),
                message: format!("{} (uncaught, at {pos})", field("message").unwrap_or_else(|| v.to_string())),
            }
        }
        e => Failure::new(FailureKind::Script, e.to_string()),
    }
}

/// Runs a job: compiles the script and calls the op's fn with its args.
pub fn execute(job: &Job, link: &Link) -> Result<Done, Failure> {
    let operations = Rc::new(Cell::new(0));
    let engine = build(&job.limits, link, operations.clone(), &job.files, &job.secrets);
    let ast = engine.compile(&job.script).map_err(|e| {
        if matches!(e.err_type(), ParseErrorType::ExprTooDeep) {
            Failure::limit("expr_depth", format!("{}: {e}", job.entry))
        } else {
            Failure::new(FailureKind::Compile, format!("{}: {e}", job.entry))
        }
    })?;
    if !ast.iter_functions().any(|f| f.name == job.function && f.params.len() == job.args.len() && f.access == FnAccess::Public) {
        return Err(Failure::new(FailureKind::Compile, format!("{} defines no fn {}/{}", job.entry, job.function, job.args.len())));
    }
    let args: Vec<Dynamic> = job.args.iter().map(from_json).collect();
    let mut scope = Scope::new();
    let value = engine.call_fn_with_options::<Dynamic>(CallFnOptions::new(), &mut scope, &ast, &job.function, args).map_err(|e| failure(&e))?;
    let value = to_json(&value).map_err(|e| Failure { kind: FailureKind::Script, limit: None, error: Some(e.kind), message: format!("the result: {}", e.message) })?;
    Ok(Done { value, operations: operations.get() })
}
