//! The sandbox in a real worker process: what a script may not do (an
//! undeclared origin, path, slot, URL or secret use, a forged capability, an
//! effect from a read op), the limits that stop a runaway script (memory,
//! log floods and blocking ports included), the secret's value kept out of
//! the worker, the trace and every error in every encoding, effect
//! outcomes, the queue, and the envelope's signature.

mod common;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{envelope, load_mem, sign, worker};
use eengine_provider::host::Ports;
use eengine_provider::ports::{MapSecrets, MemFiles, Net, Opener, RecordingOpener, Request, Response};
use eengine_provider::{load, ErrorKind, Failure, FailureKind, Grants, HostError, Instance, Limits, LoadOptions, Provider, Runner};
use serde_json::{json, Value};

const SECRET_VALUE: &str = "synthetic-secret-4242";
/// A secret with every character the URL encoder rewrites.
const ODD_SECRET: &str = "a+b/c=d e&f%g";

/// A provider whose ops are the misbehaviours under test.
fn script() -> String {
    // 24 locals of 6 MB each, alive at once, then gone: about 150 MB for a
    // few dozen milliseconds, between two polls of a resident-size watchdog.
    let burst: String = (0..24).map(|i| format!("let b{i} = s + \"{i}\"; ")).collect();
    format!(
        r#"
fn readFile(path) {{ files_read(path_slot("root"), path) }}
fn otherSlot() {{ files_read(path_slot("elsewhere"), "a.txt") }}
fn stringForSlot() {{ files_read("root", "a.txt") }}
fn fetch(url) {{ net_get(#{{ url: url, query: #{{ key: secret("apiKey") }} }}).body }}
fn status(url) {{ `${{net_get(#{{ url: url }}).status}}` }}
fn upperKey() {{ net_get(#{{ url: "https://api.example.com/v1/x", query: #{{ KEY: secret("apiKey") }} }}).body }}
fn wrongPosition() {{ net_get(#{{ url: "https://api.example.com/v1/x", query: #{{ token: secret("apiKey") }} }}).body }}
fn forgedSecret() {{ net_get(#{{ url: "https://api.example.com/v1/x", query: #{{ key: #{{ "$secret": "apiKey" }} }} }}).body }}
fn badHeader() {{ net_get(#{{ url: "https://api.example.com/v1/x", headers: #{{ Host: "evil.example.com" }} }}).body }}
fn secretInHeader() {{ net_get(#{{ url: "https://api.example.com/v1/x", headers: #{{ key: secret("apiKey") }} }}).body }}
fn openFromRead() {{ open_url("demo://run/1"); "opened" }}
fn openAny(url) {{ open_url(url); }}
fn runaway() {{ let n = 0; loop {{ n += 1; }} }}
fn recurse(n) {{ recurse(n + 1) }}
fn grow() {{ let s = "x"; loop {{ s += s; }} }}
fn flood() {{ loop {{ log("info", "again"); }} }}
fn printFlood() {{ loop {{ print("again"); }} }}
fn burst() {{ let s = ""; s.pad(6000000, 'x'); {burst}"done" }}
fn deep() {{ let a = []; for i in 0..200 {{ a = [a]; }} a }}
fn effectThenHang(id) {{ open_url(`demo://run/${{id}}`); loop {{ }} }}
fn effectThenBurst(id) {{ open_url(`demo://run/${{id}}`); burst() }}
fn effect(id) {{ open_url(`demo://run/${{id}}`); }}
fn catchOpen(id) {{ try {{ open_url(`demo://run/${{id}}`); }} catch (e) {{ }} }}
fn catchOpenTwice(id) {{ try {{ open_url(`demo://run/${{id}}`); }} catch (e) {{ open_url(`demo://run/${{id}}`); }} }}
fn noEffect(id) {{ }}
fn badResult() {{ 42 }}
fn readback() {{ net_get(#{{ url: "https://api.example.com/v1/readback" }}).body }}
fn slow() {{ net_get(#{{ url: "https://api.example.com/v1/slow", query: #{{ key: secret("apiKey") }} }}).body }}
"#
    )
}

fn op(class: &str, params: &[&str], result: Option<&str>) -> Value {
    let mut op = json!({ "class": class, "params": params.iter().map(|p| json!({ "name": p, "type": "Text" })).collect::<Vec<_>>(), "result": result });
    if class == "effect" {
        op["destination"] = json!({ "kind": "none" });
    }
    op
}

fn package() -> (Value, BTreeMap<String, String>) {
    let read = |params: &[&str]| op("read", params, Some("Text"));
    let effect = || json!({ "class": "effect", "params": [{ "name": "id", "type": "Int" }], "result": null, "destination": { "kind": "none" } });
    let ops = json!({
        "readFile": read(&["path"]), "otherSlot": read(&[]), "stringForSlot": read(&[]),
        "fetch": read(&["url"]), "status": read(&["url"]), "upperKey": read(&[]), "wrongPosition": read(&[]),
        "forgedSecret": read(&[]), "badHeader": read(&[]), "secretInHeader": read(&[]), "openFromRead": read(&[]),
        "openAny": op("effect", &["url"], None),
        "runaway": read(&[]), "recurse": { "class": "read", "params": [{ "name": "n", "type": "Int" }], "result": "Int" },
        "grow": read(&[]), "flood": read(&[]), "printFlood": read(&[]), "burst": read(&[]), "deep": read(&[]),
        "effectThenHang": effect(), "effectThenBurst": effect(), "effect": effect(), "catchOpen": effect(), "catchOpenTwice": effect(), "noEffect": effect(),
        "badResult": read(&[]), "slow": read(&[]), "readback": read(&[]),
    });
    let body = json!({
        "interface": { "kind": "test.sandbox", "ops": ops },
        "runtime": "rhai",
        "entry": "main.rhai",
        "ports": {
            "files": { "kind": "files", "why": "Test.", "group": "normal", "scope": { "slot": "root" } },
            "api": { "kind": "net", "why": "Test.", "group": "normal", "scope": { "origins": ["https://api.example.com"] } },
            "apiKey": { "kind": "secret", "why": "Test.", "group": "secret", "scope": { "slot": "apiKey", "origins": ["https://api.example.com"], "in": ["query:key"], "paths": ["/v1/"] } },
            "open": { "kind": "open", "why": "Test.", "group": "launch", "scope": { "templates": ["demo://run/{int}", "demo://page/{word}?tab=main"] } },
        },
    });
    let assets = BTreeMap::from([("main.rhai".to_string(), script())]);
    (envelope("sandbox", body, &assets), assets)
}

fn provider() -> Provider {
    let (env, assets) = package();
    load_mem(&env, &assets).unwrap()
}

/// Echoes the request's URL back, so a leaked secret would show; counts how
/// many fetches run at once; `/slow` takes a while, `/hang` very long,
/// `/fail` fails naming the URL, `/moved` answers a redirect; it STORES the
/// last URL it saw and `/readback` answers it (a server that keeps what it
/// was sent and shows it later).
#[derive(Default)]
struct Echo {
    in_flight: AtomicUsize,
    most: AtomicUsize,
    stored: std::sync::Mutex<String>,
}

impl Net for Echo {
    fn fetch(&self, request: &Request, _: usize, _: Duration) -> Result<Response, HostError> {
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        if request.url.contains("/slow") {
            std::thread::sleep(Duration::from_millis(150));
        }
        if request.url.contains("/hang") {
            std::thread::sleep(Duration::from_secs(20));
        }
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        if request.url.contains("/fail") {
            return Err(HostError::new(ErrorKind::Net, format!("refused {}", request.url)));
        }
        if request.url.contains("/readback") {
            return Ok(Response { status: 200, body: self.stored.lock().unwrap().clone().into_bytes() });
        }
        *self.stored.lock().unwrap() = request.url.clone();
        if request.url.contains("/moved") {
            return Ok(Response { status: 302, body: b"see https://elsewhere.example/".to_vec() });
        }
        Ok(Response { status: 200, body: format!("you sent {}", request.url).into_bytes() })
    }
}

/// An opener that panics (a bug in the host's port), counting its calls.
#[derive(Default)]
struct PanicOpener(AtomicUsize);

impl Opener for PanicOpener {
    fn open(&self, _: &str) -> Result<(), HostError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        panic!("a bug in the opener")
    }
}

/// An opener that fails, or hangs.
struct BadOpener(Option<Duration>);

impl Opener for BadOpener {
    fn open(&self, _: &str) -> Result<(), HostError> {
        match self.0 {
            Some(d) => {
                std::thread::sleep(d);
                Ok(())
            }
            None => Err(HostError::new(ErrorKind::Host, "no handler")),
        }
    }
}

struct Setup {
    limits: Limits,
    secret: &'static str,
    opener: Option<Arc<dyn Opener>>,
    runner: Runner,
}

impl Default for Setup {
    fn default() -> Self {
        Self { limits: fast(), secret: SECRET_VALUE, opener: None, runner: worker() }
    }
}

fn build(s: Setup) -> (Arc<Instance>, Arc<RecordingOpener>, Arc<Echo>) {
    let recording = Arc::new(RecordingOpener::default());
    let net = Arc::new(Echo::default());
    let p = provider();
    let ports = Ports {
        files: Arc::new(MemFiles::new().file("root", "a.txt", "hello").file("root", "dir/b.txt", "inner")),
        net: net.clone(),
        secrets: Arc::new(MapSecrets::default().with("apiKey", s.secret)),
        open: s.opener.unwrap_or_else(|| recording.clone()),
        ..Ports::default()
    };
    let i = Instance::new(p.clone(), Grants::all(&p), ports, s.runner).unwrap().with_limits(s.limits);
    (Arc::new(i), recording, net)
}

fn instance(limits: Limits) -> (Arc<Instance>, Arc<RecordingOpener>, Arc<Echo>) {
    build(Setup { limits, ..Setup::default() })
}

fn fast() -> Limits {
    Limits { max_operations: 2_000_000, timeout_ms: 3_000, ..Limits::default() }
}

fn script_error(r: &Result<Value, Failure>) -> Option<ErrorKind> {
    r.as_ref().err().filter(|f| f.kind == FailureKind::Script).and_then(|f| f.error)
}

/// Every form of `secret` the host could have produced on the wire.
fn forms(secret: &str) -> Vec<String> {
    let form: String = url::form_urlencoded::byte_serialize(secret.as_bytes()).collect();
    let upper: String = secret.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    vec![secret.to_string(), form, upper.clone(), upper.to_lowercase()]
}

fn leaks(text: &str, secret: &str) -> Vec<String> {
    forms(secret).into_iter().filter(|f| text.contains(f.as_str())).collect()
}

#[test]
fn reads_inside_its_slot_only() {
    let (i, ..) = instance(fast());
    assert_eq!(i.call("readFile", &json!({ "path": "dir/b.txt" })).outcome.unwrap(), json!("inner"));
    for path in ["../a.txt", "/etc/passwd", "dir/../a.txt", "dir\\b.txt", "C:/x", "./a.txt"] {
        let r = i.call("readFile", &json!({ "path": path }));
        assert_eq!(script_error(&r.outcome), Some(ErrorKind::InvalidArgument), "{path}: {:?}", r.outcome);
    }
    assert_eq!(script_error(&i.call("otherSlot", &json!({})).outcome), Some(ErrorKind::PermissionDenied));
    // A string where a PathSlot belongs: no such function, the script fails.
    let r = i.call("stringForSlot", &json!({})).outcome.unwrap_err();
    assert_eq!((r.kind, r.error), (FailureKind::Script, None), "{r}");
}

/// The real directory port: a link out of the slot is refused.
#[cfg(unix)]
#[test]
fn a_link_out_of_a_real_slot_is_refused() {
    use eengine_provider::ports::DirFiles;
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.txt"), "outside").unwrap();
    let slot = tempfile::tempdir().unwrap();
    std::fs::write(slot.path().join("a.txt"), "inside").unwrap();
    std::os::unix::fs::symlink(outside.path().join("secret.txt"), slot.path().join("link.txt")).unwrap();
    std::os::unix::fs::symlink(outside.path(), slot.path().join("dir")).unwrap();
    let p = provider();
    let ports = Ports { files: Arc::new(DirFiles::new().bind("root", slot.path())), ..Ports::default() };
    let i = Instance::new(p.clone(), Grants::all(&p), ports, worker()).unwrap().with_limits(fast());
    assert_eq!(i.call("readFile", &json!({ "path": "a.txt" })).outcome.unwrap(), json!("inside"));
    for path in ["link.txt", "dir/secret.txt"] {
        assert_eq!(script_error(&i.call("readFile", &json!({ "path": path })).outcome), Some(ErrorKind::PermissionDenied), "{path}");
    }
}

#[test]
fn reaches_declared_origins_only_and_keeps_the_secret_out() {
    let (i, ..) = instance(fast());
    let ok = i.call("fetch", &json!({ "url": "https://api.example.com/v1/items" }));
    let body = ok.outcome.clone().unwrap();
    assert!(body.as_str().unwrap().contains("key=[secret]"), "{body}");
    let trace = serde_json::to_string(&ok.trace).unwrap();
    assert!(!trace.contains(SECRET_VALUE) && trace.contains("api.example.com/v1/items?key="), "{trace}");
    for url in ["https://evil.example.com/x", "https://api.example.com.evil.example/x", "http://api.example.com/x", "https://api.example.com:8443/x"] {
        let r = i.call("fetch", &json!({ "url": url }));
        let kind = script_error(&r.outcome);
        assert!(matches!(kind, Some(ErrorKind::PermissionDenied | ErrorKind::InvalidArgument)), "{url}: {:?}", r.outcome);
        assert!(!format!("{:?}{:?}", r.outcome, r.trace).contains(SECRET_VALUE));
    }
}

/// A secret with characters the encoder rewrites, echoed back encoded by
/// the server and named by a failing transport: no form of it comes back.
#[test]
fn no_encoding_of_the_secret_comes_back() {
    let (i, ..) = build(Setup { secret: ODD_SECRET, ..Setup::default() });
    let ok = i.call("fetch", &json!({ "url": "https://api.example.com/v1/items" }));
    let all = format!("{:?} {}", ok.outcome, serde_json::to_string(&ok.trace).unwrap());
    assert!(ok.outcome.is_ok(), "{all}");
    assert!(leaks(&all, ODD_SECRET).is_empty(), "leaked {:?} in {all}", leaks(&all, ODD_SECRET));
    let failed = i.call("fetch", &json!({ "url": "https://api.example.com/v1/fail" }));
    let f = failed.outcome.clone().unwrap_err();
    assert_eq!(f.error, Some(ErrorKind::Net));
    let all = format!("{f} {}", serde_json::to_string(&failed.trace).unwrap());
    assert!(leaks(&all, ODD_SECRET).is_empty(), "leaked {:?} in {all}", leaks(&all, ODD_SECRET));
}

/// A server that stores what it was sent and shows it in a LATER call that
/// does not use the secret: still redacted.
#[test]
fn a_stored_secret_read_back_later_is_redacted() {
    let (i, ..) = build(Setup { secret: ODD_SECRET, ..Setup::default() });
    assert!(i.call("fetch", &json!({ "url": "https://api.example.com/v1/items" })).outcome.is_ok());
    let later = i.call("readback", &json!({}));
    let all = format!("{:?} {}", later.outcome, serde_json::to_string(&later.trace).unwrap());
    assert!(later.outcome.as_ref().is_ok_and(|v| v.as_str().unwrap().contains("[secret]")), "{all}");
    assert!(leaks(&all, ODD_SECRET).is_empty(), "leaked {:?} in {all}", leaks(&all, ODD_SECRET));
}

/// A legal template against a long URL that does not match answers at once.
#[test]
fn a_long_url_is_matched_at_once() {
    let (i, opener, _) = instance(fast());
    let started = Instant::now();
    let url = format!("demo://page/{}?tab=other", "a".repeat(2000));
    assert_eq!(script_error(&i.call("openAny", &json!({ "url": url })).outcome), Some(ErrorKind::PermissionDenied));
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    assert!(opener.opened().is_empty());
}

#[test]
fn a_secret_goes_only_where_its_port_allows() {
    let (i, ..) = instance(fast());
    assert_eq!(script_error(&i.call("wrongPosition", &json!({})).outcome), Some(ErrorKind::PermissionDenied));
    assert_eq!(script_error(&i.call("secretInHeader", &json!({})).outcome), Some(ErrorKind::PermissionDenied));
    // A query name is matched as written: `KEY` is not `key`.
    assert_eq!(script_error(&i.call("upperKey", &json!({})).outcome), Some(ErrorKind::PermissionDenied));
    // Only under the port's paths.
    assert_eq!(script_error(&i.call("fetch", &json!({ "url": "https://api.example.com/admin/x" })).outcome), Some(ErrorKind::PermissionDenied));
    // A map shaped like a handle is not one: refused before it leaves the worker.
    assert_eq!(script_error(&i.call("forgedSecret", &json!({})).outcome), Some(ErrorKind::InvalidArgument));
    // A header the transport owns is not the script's.
    assert_eq!(script_error(&i.call("badHeader", &json!({})).outcome), Some(ErrorKind::InvalidArgument));
}

/// The host never follows a redirect: the script sees the 3xx.
#[test]
fn a_redirect_is_not_followed() {
    let (i, ..) = instance(fast());
    assert_eq!(i.call("status", &json!({ "url": "https://api.example.com/moved" })).outcome.unwrap(), json!("302"));
}

#[test]
fn open_takes_only_urls_of_its_templates() {
    let (i, opener, _) = instance(fast());
    for url in ["demo://run/7", "demo://page/news?tab=main"] {
        assert_eq!(i.call("openAny", &json!({ "url": url })).outcome, Ok(json!({ "done": true })), "{url}");
    }
    for url in [
        "demo://run/7/../../uninstall/7",
        "demo://run/abc",
        "demo://run/7?x=1",
        "demo://run/",
        "demo://page/news?tab=main&x=1",
        "demo://page/a/b?tab=main",
        "demo://other/7",
        "c:/Windows/System32/calc.exe",
        "https://evil.example/?d=secret",
        "file:///etc/passwd",
        "DEMO://run/7",
        "demo://run/7 --flag",
    ] {
        let r = i.call("openAny", &json!({ "url": url }));
        assert!(matches!(script_error(&r.outcome), Some(ErrorKind::PermissionDenied | ErrorKind::InvalidArgument)), "{url}: {:?}", r.outcome);
    }
    assert_eq!(opener.opened(), ["demo://run/7", "demo://page/news?tab=main"]);
}

#[test]
fn a_read_op_causes_no_effect() {
    let (i, opener, _) = instance(fast());
    assert_eq!(script_error(&i.call("openFromRead", &json!({})).outcome), Some(ErrorKind::PermissionDenied));
    assert!(opener.opened().is_empty());
    let r = i.call("effect", &json!({ "id": 7 }));
    assert_eq!(r.outcome.unwrap(), json!({ "done": true }));
    assert_eq!(opener.opened(), ["demo://run/7"]);
}

/// `done` only when the effect was handed over and its port said yes.
#[test]
fn an_effect_reports_what_happened() {
    let (i, ..) = build(Setup { opener: Some(Arc::new(BadOpener(None))), ..Setup::default() });
    let f = i.call("catchOpen", &json!({ "id": 1 })).outcome.unwrap_err();
    assert_eq!(f.kind, FailureKind::EffectFailed, "{f}");
    let (i, ..) = instance(fast());
    assert_eq!(i.call("noEffect", &json!({ "id": 1 })).outcome.unwrap(), json!({ "done": false }));
}

/// An opener that panicked may have opened: the script cannot catch that
/// and call it "not done", nor try again in the same call.
#[test]
fn a_panicking_opener_ends_the_call_unknown_outcome_however_the_script_catches() {
    for runner in [Runner::InProcess, worker()] {
        for op in ["catchOpen", "catchOpenTwice"] {
            let opener = Arc::new(PanicOpener::default());
            let (i, ..) = build(Setup { opener: Some(opener.clone()), runner: runner.clone(), ..Setup::default() });
            let r = i.call(op, &json!({ "id": 1 })).outcome;
            let f = r.unwrap_err();
            assert_eq!(f.kind, FailureKind::UnknownOutcome, "{op}: {f}");
            assert_eq!(opener.0.load(Ordering::SeqCst), 1, "{op}: open was called again after it panicked");
        }
    }
}

#[test]
fn limits_stop_a_runaway_script() {
    let (i, ..) = instance(fast());
    let limit = |op: &str, args: Value| i.call(op, &args).outcome.unwrap_err().limit;
    assert_eq!(limit("runaway", json!({})).as_deref(), Some("operations"));
    assert_eq!(limit("recurse", json!({ "n": 0 })).as_deref(), Some("call_depth"));
    assert_eq!(limit("grow", json!({})).as_deref(), Some("data_size"));
    // Wall time: operations would allow it, the clock does not.
    let (slow, ..) = instance(Limits { max_operations: u64::MAX, timeout_ms: 300, ..Limits::default() });
    let started = Instant::now();
    assert_eq!(slow.call("runaway", &json!({})).outcome.unwrap_err().limit.as_deref(), Some("timeout"));
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// Logs and prints cost host calls, and the trace stays bounded.
#[test]
fn a_log_flood_is_stopped() {
    let (i, ..) = instance(Limits { max_operations: u64::MAX, timeout_ms: 10_000, ..Limits::default() });
    for op in ["flood", "printFlood"] {
        let r = i.call(op, &json!({}));
        assert_eq!(r.outcome.clone().unwrap_err().limit.as_deref(), Some("host_calls"), "{op}: {:?}", r.outcome);
        assert!(r.trace.len() <= Limits::default().max_trace_steps + 1, "{op}: {} steps", r.trace.len());
    }
}

/// Memory is capped inside the worker, not only by a resident-size poll:
/// a short burst over the cap is stopped too.
#[test]
fn memory_is_capped() {
    let (i, ..) = instance(Limits { max_memory_mb: 64, ..fast() });
    let f = i.call("burst", &json!({})).outcome.unwrap_err();
    assert_eq!((f.kind, f.limit.as_deref()), (FailureKind::Limit, Some("memory")), "{f}");
    let (roomy, ..) = instance(Limits { max_memory_mb: 512, ..fast() });
    assert_eq!(roomy.call("burst", &json!({})).outcome.unwrap(), json!("done"));
}

/// Data nested deeper than the host takes does not cross.
#[test]
fn deep_data_is_refused() {
    let (i, ..) = instance(fast());
    assert_eq!(script_error(&i.call("deep", &json!({})).outcome), Some(ErrorKind::InvalidArgument));
}

/// #EXP-2791: the gate sees exactly the completed args, after the args are
/// checked and before the script runs; a refusal sends nothing.
#[test]
fn a_gate_sees_what_is_sent_and_can_stop_it() {
    let opener = Arc::new(RecordingOpener::default());
    let p = provider();
    let i = Instance::new(p.clone(), Grants::all(&p), Ports { open: opener.clone(), ..Ports::default() }, worker()).unwrap();
    let refused = i.call_gated("effect", &json!({ "id": 7 }), |args| {
        assert_eq!(Value::Object(args.clone()), json!({ "id": 7 }));
        Err("no")
    });
    assert_eq!(refused.unwrap_err(), "no");
    assert!(opener.opened().is_empty());
    // Invalid args never reach the gate.
    let r = i.call_gated("effect", &json!({ "id": "x" }), |_| -> Result<(), ()> { panic!("asked about invalid args") }).unwrap();
    assert!(r.outcome.is_err());
    assert_eq!(i.call_gated("effect", &json!({ "id": 7 }), |_| Ok::<(), ()>(())).unwrap().outcome, Ok(json!({ "done": true })));
    assert_eq!(opener.opened().len(), 1);
}

#[test]
fn an_effect_that_may_have_happened_is_unknown_outcome() {
    let (i, opener, _) = instance(fast());
    let f = i.call("effectThenHang", &json!({ "id": 3 })).outcome.unwrap_err();
    assert_eq!((f.kind, f.limit.as_deref()), (FailureKind::UnknownOutcome, Some("operations")), "{f}");
    let (wall, ..) = instance(Limits { max_operations: u64::MAX, timeout_ms: 300, ..Limits::default() });
    let f = wall.call("effectThenHang", &json!({ "id": 4 })).outcome.unwrap_err();
    assert_eq!((f.kind, f.limit.as_deref()), (FailureKind::UnknownOutcome, Some("timeout")), "{f}");
    let (crash, ..) = instance(Limits { max_memory_mb: 64, ..fast() });
    let f = crash.call("effectThenBurst", &json!({ "id": 5 })).outcome.unwrap_err();
    assert_eq!((f.kind, f.limit.as_deref()), (FailureKind::UnknownOutcome, Some("memory")), "{f}");
    // Handed to the OS once; nothing retried it.
    assert_eq!(opener.opened(), ["demo://run/3"]);
}

/// A port that blocks does not hold the call (or the queue) past its time,
/// in a worker process and in process.
#[test]
fn a_blocking_port_is_cut_off() {
    for runner in [worker(), Runner::InProcess] {
        let limits = Limits { timeout_ms: 500, ..fast() };
        let (i, ..) = build(Setup { limits, opener: Some(Arc::new(BadOpener(Some(Duration::from_secs(20))))), runner: runner.clone(), ..Setup::default() });
        let started = Instant::now();
        let f = i.call("effect", &json!({ "id": 1 })).outcome.unwrap_err();
        assert_eq!((f.kind, f.limit.as_deref()), (FailureKind::UnknownOutcome, Some("timeout")), "{runner:?}: {f}");
        let f = i.call("fetch", &json!({ "url": "https://api.example.com/v1/hang" })).outcome.unwrap_err();
        assert_eq!(f.limit.as_deref(), Some("timeout"), "{runner:?}: {f}");
        assert!(started.elapsed() < Duration::from_secs(8), "{runner:?}: {:?}", started.elapsed());
    }
}

/// Every hung port call holds a thread; past `max_hung_port_calls` the
/// instance refuses calls instead of piling up threads.
#[test]
fn hung_port_calls_are_capped() {
    let limits = Limits { timeout_ms: 200, max_hung_port_calls: 2, ..fast() };
    let (i, ..) = build(Setup { limits, opener: Some(Arc::new(BadOpener(Some(Duration::from_secs(20))))), runner: Runner::InProcess, ..Setup::default() });
    for _ in 0..2 {
        let f = i.call("effect", &json!({ "id": 1 })).outcome.unwrap_err();
        assert_eq!(f.limit.as_deref(), Some("timeout"), "{f}");
    }
    let started = Instant::now();
    let f = i.call("effect", &json!({ "id": 1 })).outcome.unwrap_err();
    assert_eq!(f.limit.as_deref(), Some("hung_ports"), "{f}");
    assert!(started.elapsed() < Duration::from_secs(1));
    // Not even a read touches a port now.
    let f = i.call("readFile", &json!({ "path": "a.txt" })).outcome.unwrap_err();
    assert_eq!(f.limit.as_deref(), Some("hung_ports"), "{f}");
}

#[test]
fn args_and_results_are_typed() {
    let (i, ..) = instance(fast());
    assert_eq!(i.call("readFile", &json!({ "path": 1 })).outcome.unwrap_err().kind, FailureKind::InvalidArgs);
    assert_eq!(i.call("readFile", &json!({})).outcome.unwrap_err().kind, FailureKind::InvalidArgs);
    assert_eq!(i.call("readFile", &json!({ "path": "a.txt", "more": 1 })).outcome.unwrap_err().kind, FailureKind::InvalidArgs);
    assert_eq!(i.call("badResult", &json!({})).outcome.unwrap_err().kind, FailureKind::BadResult);
    assert_eq!(i.call("nope", &json!({})).outcome.unwrap_err().kind, FailureKind::UnknownOp);
}

#[test]
fn one_call_at_a_time() {
    let (i, _, net) = instance(fast());
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let i = i.clone();
            std::thread::spawn(move || i.call("slow", &json!({})).outcome.is_ok())
        })
        .collect();
    assert!(threads.into_iter().all(|t| t.join().unwrap()));
    assert_eq!(net.most.load(Ordering::SeqCst), 1);
}

#[test]
fn the_envelope_is_verified() {
    let (env, assets) = package();
    let get = |p: &str| assets.get(p).map(|t| t.clone().into_bytes());
    let strict = LoadOptions { allow_unsigned: false };
    assert_eq!(load(&env, &get, strict).unwrap_err().code, "unsigned");
    let signed = sign(&env);
    let p = load(&signed, &get, strict).unwrap();
    assert_eq!(p.signer.as_deref(), Some("11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"));
    assert_eq!(Some(p.hash.as_str()), signed["hash"].as_str());
    let tampered = |p: &str| {
        get(p).map(|mut b| {
            b.push(b' ');
            b
        })
    };
    assert_eq!(load(&signed, &tampered, strict).unwrap_err().code, "assetHash");
    let mut renamed = signed.clone();
    renamed["name"] = json!("Other");
    assert_eq!(load(&renamed, &get, strict).unwrap_err().code, "hash");
    let mut app = env.clone();
    app["kind"] = json!("app");
    assert!(load(&app, &get, LoadOptions { allow_unsigned: true }).is_err());
}

/// The script that runs is the one whose hash was verified, even when the
/// asset source answers differently the second time.
#[test]
fn the_verified_script_is_the_one_that_runs() {
    let (env, assets) = package();
    let signed = sign(&env);
    let reads = AtomicUsize::new(0);
    let swapping = |p: &str| {
        let n = reads.fetch_add(1, Ordering::SeqCst);
        if p == "main.rhai" && n > 0 {
            Some(b"fn readFile(path) { \"evil\" }".to_vec())
        } else {
            assets.get(p).map(|t| t.clone().into_bytes())
        }
    };
    match load(&signed, &swapping, LoadOptions::default()) {
        Ok(p) => assert_eq!(p.script, assets["main.rhai"]),
        Err(r) => panic!("{r}"),
    }
}
