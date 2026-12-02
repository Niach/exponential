//! Replays `packages/eengine/fixtures/ports.json` (#VAPP-313) and drives the
//! builtin ports against a temp folder, a fake https transport and a memory Vault.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use eengine::broker::GrantValue;
use eengine::contract::PORTS;
use eengine::ports::broker::{consent_grants, consent_sheet, grants_on_update, load_check, port_decide, InstalledApp, PortGrants};
use eengine::ports::builtin::{origin_matches, origin_pattern_ok, relative_path_ok, FilesPort, HttpResponse, HttpTransport, KvPort, NetPort, VaultPort, WebhookPort};
use eengine::ports::decl::{AppImport, PortDecl, PortUse};
use eengine::ports::effects::{backoff_ms, effect_key, EffectOutbox, EffectStatus, MemoryEffectStore, PendingEffect};
use eengine::ports::jobs::{Batch, JobRunner, MemoryJobStore};
use eengine::ports::port::{HostProfile, Port, PortContext, PortError, PortErrorCode, PortRegistry, PortSpec};
use eengine::ports::trigger::{parse_duration_ms, verify_hmac, Cron, TriggerDecl, TriggerRunner};
use eengine::stores::MemoryVault;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

fn de<T: DeserializeOwned>(v: &Value) -> T {
    serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}"))
}

fn cases(key: &str) -> &'static Vec<Value> {
    PORTS[key].as_array().unwrap_or_else(|| panic!("{key} is a list"))
}

/// A port that is only its spec (the fixtures' test ports).
struct SpecPort(PortSpec);

impl Port for SpecPort {
    fn spec(&self) -> PortSpec {
        self.0.clone()
    }
    fn call(&self, _cx: &PortContext, _op: &str, _args: &Value) -> Result<Value, PortError> {
        Ok(Value::Null)
    }
}

struct NoNet;

impl HttpTransport for NoNet {
    fn request(&self, _: &str, _: &str, _: &[(String, String)], _: Option<&[u8]>) -> Result<HttpResponse, PortError> {
        Err(PortError::new(PortErrorCode::Unavailable, "offline"))
    }
}

/// The fixtures' host: the builtins + the test ports.
fn registry() -> PortRegistry {
    let vault = Arc::new(MemoryVault::default());
    let mut r = PortRegistry::new();
    r.register(Arc::new(FilesPort::new())).unwrap();
    r.register(Arc::new(NetPort::new(Arc::new(NoNet)))).unwrap();
    r.register(Arc::new(WebhookPort)).unwrap();
    r.register(Arc::new(KvPort::new(vault.clone()))).unwrap();
    r.register(Arc::new(VaultPort::new(vault))).unwrap();
    for spec in cases("testPorts") {
        r.register(Arc::new(SpecPort(de(spec)))).unwrap();
    }
    r
}

fn ms(iso: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(iso).unwrap_or_else(|e| panic!("{iso}: {e}")).timestamp_millis()
}

#[test]
fn builtins_are_the_fixture_specs() {
    let r = registry();
    for b in cases("builtins") {
        let spec: PortSpec = de(b);
        assert_eq!(r.spec(&spec.kind).as_ref(), Some(&spec));
    }
    assert_eq!(r.profile("desktop").kinds, HostProfile::baseline("desktop").unwrap().kinds.iter().cloned().chain(["mail".into(), "seq".into()]).collect::<std::collections::BTreeSet<String>>().into_iter().collect::<Vec<_>>());
}

#[test]
fn register_cases() {
    let mut r = registry();
    for c in cases("registerCases") {
        let got = r.register(Arc::new(SpecPort(de(&c["spec"])))).err().map(|e| e.code().to_string());
        assert_eq!(got.as_deref(), c["expect"].as_str(), "{c}");
    }
}

#[test]
fn profile_cases() {
    for c in cases("profileCases") {
        let profile = HostProfile::baseline(c["profile"].as_str().unwrap()).unwrap();
        let missing = profile.missing(&de::<Vec<String>>(&c["requires"]));
        assert_eq!(missing, de::<Vec<String>>(&c["missing"]), "{c}");
        assert_eq!(profile.installable(&de::<Vec<String>>(&c["requires"])), missing.is_empty());
    }
}

#[test]
fn load_cases() {
    let r = registry();
    let installed: Vec<InstalledApp> = de(&PORTS["installed"]);
    for c in cases("loadCases") {
        let decls: Vec<PortDecl> = c.get("ports").map(de).unwrap_or_default();
        let imports: Vec<AppImport> = c.get("imports").map(de).unwrap_or_default();
        let uses: Vec<PortUse> = de(&c["uses"]);
        let app = c["app"].as_str().unwrap_or("app-under-test");
        let report = load_check(app, &decls, &imports, &r, &installed, &uses);
        assert_eq!(serde_json::to_value(&report.issues).unwrap(), c["issues"], "{}", c["name"]);
        assert_eq!(serde_json::to_value(&report.unused).unwrap(), c["unused"], "{}", c["name"]);
        assert_eq!(report.ok(), c["issues"].as_array().unwrap().is_empty());
    }
}

#[test]
fn decide_cases() {
    let r = registry();
    let decls: Vec<PortDecl> = de(&PORTS["decideBindings"]["ports"]);
    let imports: Vec<AppImport> = de(&PORTS["decideBindings"]["imports"]);
    for c in cases("decideCases") {
        let grants: PortGrants = de(&c["grants"]);
        let got = port_decide(&decls, &imports, &grants, &r, c["foreground"].as_bool().unwrap(), c["port"].as_str().unwrap(), c["op"].as_str().unwrap(), &c["args"]);
        assert_eq!(serde_json::to_value(&got).unwrap(), c["expect"], "{c}");
    }
}

#[test]
fn scope_cases() {
    for c in cases("filesPathCases") {
        assert_eq!(relative_path_ok(c["path"].as_str().unwrap()), c["ok"].as_bool().unwrap(), "{c}");
    }
    for c in cases("netOriginCases") {
        assert_eq!(origin_matches(c["pattern"].as_str().unwrap(), c["origin"].as_str().unwrap()), c["ok"].as_bool().unwrap(), "{c}");
    }
    for c in cases("originPatternCases") {
        assert_eq!(origin_pattern_ok(c["pattern"].as_str().unwrap()), c["ok"].as_bool().unwrap(), "{c}");
    }
}

#[test]
fn consent_cases() {
    let r = registry();
    for c in cases("consentCases") {
        let decls: Vec<PortDecl> = de(&c["ports"]);
        let imports: Vec<AppImport> = de(&c["imports"]);
        let (components, data) = consent_sheet(c["app"].as_str().unwrap(), &decls, &imports, &r);
        assert_eq!(Value::Array(components), c["components"]);
        assert_eq!(data, c["data"]);
        let grants = consent_grants(&decls, &imports, &PortGrants::new(), &c["answer"]);
        assert_eq!(serde_json::to_value(&grants).unwrap(), c["grants"]);
    }
}

#[test]
fn update_cases() {
    for c in cases("updateCases") {
        let (op, oi): (Vec<PortDecl>, Vec<AppImport>) = (de(&c["old"]["ports"]), de(&c["old"]["imports"]));
        let (np, ni): (Vec<PortDecl>, Vec<AppImport>) = (de(&c["new"]["ports"]), de(&c["new"]["imports"]));
        let got = grants_on_update((&op, &oi), (&np, &ni), &de(&c["grants"]));
        assert_eq!(serde_json::to_value(&got).unwrap(), c["expect"], "{}", c["name"]);
    }
}

#[test]
fn key_and_backoff_cases() {
    for c in cases("keyCases") {
        assert_eq!(effect_key(c["app"].as_str().unwrap(), c["commit"].as_str().unwrap(), c["index"].as_u64().unwrap() as u32), c["key"].as_str().unwrap());
    }
    for c in cases("backoffCases") {
        assert_eq!(backoff_ms(c["failures"].as_u64().unwrap() as u32), c["ms"].as_u64().unwrap(), "{c}");
    }
}

/// Answers each binding's scripted outcomes in call order, recording the keys it saw.
struct Scripted {
    answers: Mutex<BTreeMap<String, VecDeque<String>>>,
    keys: Mutex<Vec<String>>,
}

impl Port for Scripted {
    fn spec(&self) -> PortSpec {
        PortSpec { kind: "scripted".into(), label: "Scripted".into(), ops: vec![] }
    }
    fn call(&self, cx: &PortContext, _op: &str, _args: &Value) -> Result<Value, PortError> {
        self.keys.lock().unwrap().push(cx.idempotency_key.unwrap().to_string());
        let answer = self.answers.lock().unwrap().get_mut(cx.binding).and_then(VecDeque::pop_front).expect("a scripted answer");
        match answer.as_str() {
            "ok" => Ok(json!({"ok": true})),
            code => Err(PortError::new(de(&json!(code)), code)),
        }
    }
}

#[test]
fn effect_cases() {
    for c in cases("effectCases") {
        let name = c["name"].as_str().unwrap();
        let app = c["app"].as_str().unwrap();
        let answers: BTreeMap<String, VecDeque<String>> = de(&c["answers"]);
        let port = Arc::new(Scripted { answers: Mutex::new(answers), keys: Mutex::new(vec![]) });
        let outbox = EffectOutbox::new(Arc::new(MemoryEffectStore::default()));
        let mut ids: Vec<String> = Vec::new();
        let resolve = {
            let port = port.clone();
            move |_: &eengine::ports::effects::EffectEntry| -> Result<(Arc<dyn Port>, Value), PortError> { Ok((port.clone() as Arc<dyn Port>, Value::Null)) }
        };
        for step in c["steps"].as_array().unwrap() {
            let at = step["at"].as_i64().unwrap_or(0);
            match step["do"].as_str().unwrap() {
                "release" => {
                    let effects: Vec<PendingEffect> = de(&step["effects"]);
                    for key in outbox.release(app, step["commit"].as_str().unwrap(), &effects, at) {
                        if !ids.contains(&key) {
                            ids.push(key);
                        }
                    }
                }
                "retry" => assert!(outbox.retry(&ids[step["entry"].as_u64().unwrap() as usize], at), "{name}"),
                "dismiss" => assert!(outbox.dismiss(&ids[step["entry"].as_u64().unwrap() as usize]), "{name}"),
                "run" => {
                    let ran = outbox.run_due(at, &resolve, None);
                    let ran: Vec<usize> = ran.iter().map(|id| ids.iter().position(|i| i == id).unwrap()).collect();
                    assert_eq!(json!(ran), step["ran"], "{name} {step}");
                    let entries = outbox.entries(app);
                    let status: Vec<EffectStatus> = entries.iter().map(|e| e.status).collect();
                    assert_eq!(serde_json::to_value(status).unwrap(), step["status"], "{name} {step}");
                    let attempts: Vec<u32> = entries.iter().map(|e| e.attempts).collect();
                    assert_eq!(json!(attempts), step["attempts"], "{name} {step}");
                    assert_eq!(json!(outbox.summary(app).label), step["label"], "{name} {step}");
                    assert_eq!(json!(outbox.next_wake_ms()), step["nextWake"], "{name} {step}");
                }
                other => panic!("{other}"),
            }
        }
        // Every call carried its entry's idempotency key.
        assert!(port.keys.lock().unwrap().iter().all(|k| ids.contains(k)), "{name}");
    }
}

#[test]
fn cron_cases() {
    for c in cases("cronCases") {
        let cron = Cron::parse(c["cron"].as_str().unwrap()).unwrap_or_else(|| panic!("{c}"));
        let after = chrono::NaiveDateTime::parse_from_str(c["after"].as_str().unwrap(), "%Y-%m-%dT%H:%M:%S").unwrap();
        let next = cron.next_after(after).map(|t| t.format("%Y-%m-%dT%H:%M:%S").to_string());
        assert_eq!(next.as_deref(), c["next"].as_str(), "{c}");
    }
    for text in cases("cronInvalid") {
        assert!(Cron::parse(text.as_str().unwrap()).is_none(), "{text}");
    }
    for c in cases("durationCases") {
        assert_eq!(parse_duration_ms(c["text"].as_str().unwrap()), c["ms"].as_i64(), "{c}");
    }
}

#[test]
fn trigger_cases() {
    let iso = |ms: i64| chrono::DateTime::from_timestamp_millis(ms).unwrap().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    for c in cases("triggerCases") {
        let name = c["name"].as_str().unwrap();
        let mut runner = TriggerRunner::new(c["offsetMinutes"].as_i64().unwrap() as i32);
        let decls: Vec<TriggerDecl> = de(&c["triggers"]);
        runner.install(c["app"].as_str().unwrap(), &decls, ms(c["installAt"].as_str().unwrap())).unwrap();
        for step in c["steps"].as_array().unwrap() {
            let at = step["at"].as_str().map(ms).unwrap_or(0);
            let fires = match step["do"].as_str().unwrap() {
                "wake" => {
                    assert_eq!(runner.next_wake_ms().map(iso).as_deref(), step["expect"].as_str(), "{name} {step}");
                    continue;
                }
                "tick" => runner.tick(at),
                "event" => runner.event(step["app"].as_str().unwrap(), step["name"].as_str().unwrap(), &step["payload"], at),
                "record" => runner.record(step["app"].as_str().unwrap(), step["record"].as_str().unwrap(), step["op"].as_str().unwrap(), &step["payload"], at),
                "webhook" => runner.webhook(step["app"].as_str().unwrap(), step["port"].as_str().unwrap(), &step["payload"], at),
                other => panic!("{other}"),
            };
            let got: Vec<Value> = fires.iter().map(|f| json!({"action": f.action, "kind": f.kind, "at": iso(f.at_ms), "payload": f.payload})).collect();
            assert_eq!(Value::Array(got), step["fires"], "{name} {step}");
        }
    }
    for c in cases("triggerInvalid") {
        let mut runner = TriggerRunner::new(0);
        assert_eq!(runner.install("a", &de::<Vec<TriggerDecl>>(&c["triggers"]), 0).err().as_deref(), c["error"].as_str());
        assert_eq!(runner.next_wake_ms(), None);
    }
}

#[test]
fn hmac_cases() {
    for c in cases("hmacCases") {
        let ok = verify_hmac(c["secret"].as_str().unwrap().as_bytes(), c["body"].as_str().unwrap().as_bytes(), c["signature"].as_str().unwrap());
        assert_eq!(ok, c["ok"].as_bool().unwrap(), "{c}");
    }
}

#[test]
fn job_cases() {
    for c in cases("jobCases") {
        let name = c["name"].as_str().unwrap();
        let runner = JobRunner::new(Arc::new(MemoryJobStore::default()));
        runner.start("j1", "a", "backup", json!({}), 0);
        for (i, (batch, expect)) in c["batches"].as_array().unwrap().iter().zip(c["expect"].as_array().unwrap()).enumerate() {
            if batch["cancel"] == true {
                assert!(runner.cancel("j1"));
            }
            let mut run = |_: &eengine::ports::jobs::Job, fuel: u64| -> Result<Batch, PortError> {
                assert!(batch["cancel"] != true, "{name}: a cancelled job ran a batch");
                assert_eq!(fuel, PORTS["jobs"]["fuelPerBatch"].as_u64().unwrap());
                match batch["error"].as_str() {
                    Some(code) => Err(PortError::new(de(&json!(code)), code)),
                    None => Ok(de(batch)),
                }
            };
            let job = runner.step("j1", i as i64, &mut run).unwrap();
            let got = json!({
                "state": job.state, "cursor": job.cursor, "processed": job.processed, "permille": job.permille(),
                "error": job.error.as_ref().map(|e| e.message.clone()),
            });
            assert_eq!(&got, expect, "{name} batch {i}");
        }
    }
    let runner = JobRunner::new(Arc::new(MemoryJobStore::default()));
    runner.start("b", "a", "x", json!({}), 2);
    runner.start("a", "a", "x", json!({}), 2);
    runner.start("c", "a", "x", json!({}), 1);
    let ids: Vec<String> = runner.resumable().into_iter().map(|j| j.id).collect();
    assert_eq!(ids, ["c", "a", "b"]);
}

#[test]
fn files_port_stays_in_its_folder() {
    let dir = std::env::temp_dir().join(format!("eengine-ports-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let files = FilesPort::new();
    let scope = json!({"scope": "picked-folder"});
    let cx = PortContext::new("a", "out", &scope);
    // No folder picked yet: the effect waits (retryable).
    assert_eq!(files.call(&cx, "write", &json!({"path": "x.csv", "text": "1"})).unwrap_err().code, PortErrorCode::Unavailable);
    files.set_folder("a", "out", dir.clone());
    files.call(&cx, "write", &json!({"path": "2026/EXTF.csv", "text": "a;b"})).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("2026/EXTF.csv")).unwrap(), "a;b");
    assert_eq!(files.call(&cx, "read", &json!({"path": "2026/EXTF.csv"})).unwrap()["text"], "a;b");
    assert_eq!(files.call(&cx, "list", &json!({})).unwrap()["items"], json!([{"name": "2026", "size": std::fs::metadata(dir.join("2026")).unwrap().len(), "dir": true}]));
    assert_eq!(files.call(&cx, "write", &json!({"path": "../escape", "text": "x"})).unwrap_err().code, PortErrorCode::Denied);
    // Another install's binding has its own folder.
    assert_eq!(files.call(&PortContext::new("b", "out", &scope), "read", &json!({"path": "2026/EXTF.csv"})).unwrap_err().code, PortErrorCode::Unavailable);
    std::fs::remove_dir_all(&dir).unwrap();
}

struct Recorder {
    seen: Mutex<Vec<(String, String, Vec<(String, String)>)>>,
    status: u16,
}

impl HttpTransport for Recorder {
    fn request(&self, method: &str, url: &str, headers: &[(String, String)], _body: Option<&[u8]>) -> Result<HttpResponse, PortError> {
        self.seen.lock().unwrap().push((method.into(), url.into(), headers.to_vec()));
        Ok(HttpResponse { status: self.status, headers: vec![], body: br#"{"orders":[]}"#.to_vec() })
    }
}

#[test]
fn net_port_sends_the_key_and_maps_statuses() {
    let scope = json!({"origins": ["https://{shop}.myshopify.com"]});
    let ok = Arc::new(Recorder { seen: Mutex::new(vec![]), status: 200 });
    let net = NetPort::new(ok.clone());
    let mut cx = PortContext::new("a", "shop", &scope);
    cx.idempotency_key = Some("sha256:k");
    let got = net.call(&cx, "https.post", &json!({"url": "https://acme.myshopify.com/x", "json": {"a": 1}})).unwrap();
    assert_eq!(got["json"], json!({"orders": []}));
    let seen = ok.seen.lock().unwrap();
    assert_eq!(seen[0].0, "POST");
    assert!(seen[0].2.contains(&("idempotency-key".into(), "sha256:k".into())));
    assert_eq!(net.call(&cx, "https.get", &json!({"url": "https://evil.example.com/"})).unwrap_err().code, PortErrorCode::Denied);
    for (status, code) in [(503, PortErrorCode::Transient), (429, PortErrorCode::Transient), (404, PortErrorCode::Failed)] {
        let net = NetPort::new(Arc::new(Recorder { seen: Mutex::new(vec![]), status }));
        assert_eq!(net.call(&cx, "https.get", &json!({"url": "https://acme.myshopify.com/"})).unwrap_err().code, code);
    }
}

#[test]
fn kv_port_writes_on_commit_only() {
    let vault = Arc::new(MemoryVault::default());
    let kv = KvPort::new(vault.clone());
    let scope = Value::Null;
    let mut cx = PortContext::new("a", "state", &scope);
    cx.txn = Some("t1");
    kv.call(&cx, "set", &json!({"key": "cursor", "value": "c1"})).unwrap();
    // Read-your-writes inside the transaction, nothing outside it.
    assert_eq!(kv.call(&cx, "get", &json!({"key": "cursor"})).unwrap()["value"], "c1");
    assert_eq!(kv.call(&PortContext::new("a", "state", &scope), "get", &json!({"key": "cursor"})).unwrap()["value"], Value::Null);
    kv.rollback("a", "t1");
    assert_eq!(kv.call(&cx, "get", &json!({"key": "cursor"})).unwrap()["value"], Value::Null);
    kv.call(&cx, "set", &json!({"key": "cursor", "value": "c2"})).unwrap();
    kv.commit("a", "t1");
    assert_eq!(kv.call(&PortContext::new("a", "state", &scope), "get", &json!({"key": "cursor"})).unwrap()["value"], "c2");
    // Another app never sees it.
    assert_eq!(kv.call(&PortContext::new("b", "state", &scope), "get", &json!({"key": "cursor"})).unwrap()["value"], Value::Null);
    // Writes need a transaction.
    assert_eq!(kv.call(&PortContext::new("a", "state", &scope), "set", &json!({"key": "k", "value": 1})).unwrap_err().code, PortErrorCode::Invalid);
}

#[test]
fn vault_port_reads_declared_secrets_only() {
    use eengine::providers::Vault;
    let vault = Arc::new(MemoryVault::default());
    vault.write(&eengine::ports::builtin::secret_key("a", "shopify-token"), "tok").unwrap();
    let port = VaultPort::new(vault);
    let scope = json!({"keys": ["shopify-token"]});
    let cx = PortContext::new("a", "keys", &scope);
    assert_eq!(port.call(&cx, "read", &json!({"name": "shopify-token"})).unwrap()["value"], "tok");
    assert_eq!(port.call(&cx, "read", &json!({"name": "imap-password"})).unwrap_err().code, PortErrorCode::Denied);
    assert_eq!(port.call(&PortContext::new("b", "keys", &scope), "read", &json!({"name": "shopify-token"})).unwrap()["value"], Value::Null);
}

#[test]
fn grants_round_trip_as_fixture_strings() {
    let g: PortGrants = de(&json!({"a": "granted", "b": "denied"}));
    assert_eq!(g.get("a"), Some(&GrantValue::Granted));
}
