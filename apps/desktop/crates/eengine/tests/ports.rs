//! Replays `packages/eengine/fixtures/ports.json` (#VAPP-313) and drives the
//! builtin ports against a temp folder, a fake https transport and a memory Vault.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use eengine::contract::PORTS;
use eengine::ports::broker::{consent_grants, consent_sheet, grant_within, grants_on_update, host_check, port_decide, required_missing, InstalledApp, PortGrants};
use eengine::ports::builtin::{origin_matches, origin_pattern_ok, relative_path_ok, FilesPort, HttpResponse, HttpTransport, KvPort, NetPort, VaultPort, WebhookPort};
use eengine::ports::decl::PortDecl;
use eengine::ports::effects::{backoff_ms, EffectOutbox, EffectStatus, MemoryEffectStore, PendingEffect};
use eengine::ports::jobs::{Batch, JobRunner, MemoryJobStore};
use eengine::ports::port::{HostProfile, Port, PortContext, PortError, PortErrorCode, PortRegistry, PortSpec};
use eengine::ports::trigger::{parse_duration_ms, triggers_of_body, verify_hmac, Cron, TriggerRunner};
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
    // arcOS's own: its shell answers the reads as the screens' sources.
    for kind in ["system", "mail"] {
        r.register(Arc::new(SpecPort(de(cases("builtins").iter().find(|b| b["kind"] == kind).unwrap())))).unwrap();
    }
    for spec in cases("testPorts") {
        r.register(Arc::new(SpecPort(de(spec)))).unwrap();
    }
    r
}

/// The IR's `ports` map → declarations (name order).
fn ports(map: &Value) -> Vec<PortDecl> {
    PortDecl::of_body(&json!({"ports": map}))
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
    let mut desktop = HostProfile::baseline("desktop").unwrap().kinds;
    desktop.extend(["test.codec".into(), "test.mail".into()]);
    desktop.sort();
    assert_eq!(r.profile("desktop").kinds, desktop);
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
fn port_kinds_are_the_checkers_shape() {
    // The registry hands the core express-check.json's `portKinds` shape.
    let check: Value = serde_json::from_str(include_str!("../../../../../packages/eengine/fixtures/express-check.json")).unwrap();
    let kinds = registry().port_kinds();
    for kind in ["test.mail", "test.codec"] {
        assert_eq!(kinds[kind], check["portKinds"][kind], "{kind}");
    }
    assert!(!kinds.contains_key("seq") && !kinds.contains_key("app"));
}

#[test]
fn host_check_cases() {
    let r = registry();
    let installed: Vec<InstalledApp> = de(&PORTS["installed"]);
    for c in cases("hostCheckCases") {
        let issues = host_check(c["app"].as_str().unwrap(), &ports(&c["ports"]), &r, &installed);
        assert_eq!(serde_json::to_value(&issues).unwrap(), c["issues"], "{}", c["name"]);
    }
}

#[test]
fn within_cases() {
    for c in cases("withinCases") {
        let decl: PortDecl = de(&c["declared"]);
        assert_eq!(grant_within(&decl, &de(&c["grant"])), c["within"].as_bool().unwrap(), "{c}");
    }
}

#[test]
fn decide_cases() {
    let r = registry();
    let decls = ports(&PORTS["decideBindings"]["ports"]);
    for c in cases("decideCases") {
        let grants: PortGrants = de(&c["grants"]);
        let got = port_decide(&decls, &grants, &r, c["port"].as_str().unwrap(), c["op"].as_str().unwrap(), &c["args"]);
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
        let decls = ports(&c["ports"]);
        let (components, data) = consent_sheet(c["app"].as_str().unwrap(), &decls, &r);
        assert_eq!(Value::Array(components), c["components"]);
        assert_eq!(data, c["data"]);
        let grants = consent_grants(&decls, &c["answer"]);
        assert_eq!(serde_json::to_value(&grants).unwrap(), c["grants"]);
        assert_eq!(json!(required_missing(&decls, &grants)), c["missing"]);
    }
}

#[test]
fn update_cases() {
    for c in cases("updateCases") {
        let got = grants_on_update(&ports(&c["old"]), &ports(&c["new"]), &de(&c["grants"]));
        assert_eq!(serde_json::to_value(&got).unwrap(), c["expect"], "{}", c["name"]);
    }
}

#[test]
fn backoff_cases() {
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
        PortSpec { kind: "scripted".into(), label: "Scripted".into(), ops: vec![], types: Default::default(), scope: Default::default() }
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
    assert_eq!(triggers_of_body(&json!({"actions": {"a": {"steps": []}}})).unwrap(), vec![]);
    for c in cases("triggerCases") {
        let name = c["name"].as_str().unwrap();
        let mut runner = TriggerRunner::new(c["offsetMinutes"].as_i64().unwrap() as i32);
        runner.install_body(c["app"].as_str().unwrap(), &c["body"], ms(c["installAt"].as_str().unwrap())).unwrap();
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
        assert_eq!(runner.install_body("a", &c["body"], 0).err().as_deref(), c["error"].as_str());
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
    use eengine::providers::BlobStore;
    let dir = std::env::temp_dir().join(format!("eengine-ports-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let blobs = eengine::stores::FsBlobStore::new(dir.join("blobs"));
    let picked = dir.join("picked");
    std::fs::create_dir_all(&picked).unwrap();
    let files = FilesPort::new();
    let scope = json!({"scope": "picked-folder"});
    let mut cx = PortContext::new("a", "out", &scope);
    cx.blobs = Some(&blobs);
    let hash = blobs.put("a", "EXTF.csv", "text/csv", b"a;b").unwrap();
    let file = json!({"hash": hash, "name": "EXTF.csv", "mime": "text/csv", "size": 3});
    // No folder picked yet: the effect waits (retryable).
    assert_eq!(files.call(&cx, "write", &json!({"path": "x.csv", "file": file})).unwrap_err().code, PortErrorCode::Unavailable);
    files.set_folder("a", "out", picked.clone());
    assert_eq!(files.call(&cx, "write", &json!({"path": "2026/EXTF.csv", "file": file})).unwrap(), Value::Null);
    assert_eq!(std::fs::read_to_string(picked.join("2026/EXTF.csv")).unwrap(), "a;b");
    let read = files.call(&cx, "read", &json!({"path": "2026/EXTF.csv"})).unwrap();
    assert_eq!((read["name"].as_str(), read["size"].as_u64()), (Some("EXTF.csv"), Some(3)));
    // Content-addressed: the File's hash is BLAKE3 of the bytes (a format 7 `File`) and the store's id.
    assert_eq!(read["hash"], eengine::providers::content_id(b"a;b"));
    assert_eq!(read["hash"].as_str().unwrap().len(), 64);
    assert_eq!(blobs.get("a", read["hash"].as_str().unwrap()).unwrap().unwrap(), b"a;b");
    assert_eq!(blobs.get("a", &format!("blake3:{}", read["hash"].as_str().unwrap())).unwrap().unwrap(), b"a;b");
    // A content id written back out resolves too (with or without the `blake3:` prefix).
    files.call(&cx, "write", &json!({"path": "copy.csv", "file": {"hash": format!("blake3:{}", read["hash"].as_str().unwrap()), "name": "c", "mime": "text/csv", "size": 3}})).unwrap();
    assert_eq!(std::fs::read_to_string(picked.join("copy.csv")).unwrap(), "a;b");
    let size = std::fs::metadata(picked.join("2026")).unwrap().len();
    let listed = files.call(&cx, "list", &json!({})).unwrap();
    assert_eq!(listed[0], json!({"name": "2026", "size": size, "dir": true}));
    assert_eq!(files.call(&cx, "write", &json!({"path": "../escape", "file": file})).unwrap_err().code, PortErrorCode::Denied);
    // Another install's binding has its own folder.
    assert_eq!(files.call(&PortContext::new("b", "out", &scope), "read", &json!({"path": "2026/EXTF.csv"})).unwrap_err().code, PortErrorCode::Unavailable);
    std::fs::remove_dir_all(&dir).unwrap();
}

struct Recorder {
    seen: Mutex<Vec<(String, String, Vec<(String, String)>, Option<Vec<u8>>)>>,
    status: u16,
}

impl HttpTransport for Recorder {
    fn request(&self, method: &str, url: &str, headers: &[(String, String)], body: Option<&[u8]>) -> Result<HttpResponse, PortError> {
        self.seen.lock().unwrap().push((method.into(), url.into(), headers.to_vec(), body.map(<[u8]>::to_vec)));
        Ok(HttpResponse { status: self.status, headers: vec![], body: br#"{"orders":[]}"#.to_vec() })
    }
}

#[test]
fn net_port_sends_the_key_and_the_secret_and_maps_statuses() {
    use eengine::providers::Vault;
    let vault = Arc::new(MemoryVault::default());
    vault.write(&eengine::ports::builtin::secret_key("a", "shopify-token"), "tok").unwrap();
    let scope = json!({"origins": ["https://{shop}.myshopify.com"], "auth": "shopify-token"});
    let ok = Arc::new(Recorder { seen: Mutex::new(vec![]), status: 200 });
    let net = NetPort::with_vault(ok.clone(), vault.clone());
    let mut cx = PortContext::new("a", "shop", &scope);
    cx.idempotency_key = Some("k1");
    assert_eq!(net.call(&cx, "https.get", &json!({"url": "https://acme.myshopify.com/x"})).unwrap(), json!({"status": 200, "body": "{\"orders\":[]}"}));
    net.call(&cx, "https.post", &json!({"url": "https://acme.myshopify.com/x", "body": "{\"a\":1}"})).unwrap();
    {
        let seen = ok.seen.lock().unwrap();
        assert_eq!(seen[0].0, "GET");
        assert!(seen[0].2.contains(&("authorization".into(), "Bearer tok".into())));
        assert_eq!((seen[1].0.as_str(), seen[1].3.as_deref()), ("POST", Some(&b"{\"a\":1}"[..])));
        assert!(seen[1].2.contains(&("idempotency-key".into(), "k1".into())));
        assert!(seen[1].2.contains(&("content-type".into(), "application/json".into())));
    }
    assert_eq!(net.call(&cx, "https.get", &json!({"url": "https://evil.example.com/"})).unwrap_err().code, PortErrorCode::Denied);
    // The secret is the app's own: another app's install has none yet (the call waits).
    assert_eq!(net.call(&PortContext::new("b", "shop", &scope), "https.get", &json!({"url": "https://acme.myshopify.com/"})).unwrap_err().code, PortErrorCode::Unavailable);
    for (status, code) in [(503, PortErrorCode::Transient), (429, PortErrorCode::Transient), (404, PortErrorCode::Failed)] {
        let net = NetPort::with_vault(Arc::new(Recorder { seen: Mutex::new(vec![]), status }), vault.clone());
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
    let outside = PortContext::new("a", "state", &scope);
    kv.call(&cx, "set", &json!({"key": "cursor", "value": "c1"})).unwrap();
    // Read-your-writes inside the transaction, nothing outside it.
    assert_eq!(kv.call(&cx, "get", &json!({"key": "cursor"})).unwrap(), "c1");
    assert_eq!(kv.call(&outside, "get", &json!({"key": "cursor"})).unwrap(), Value::Null);
    kv.abort("a", "t1");
    assert_eq!(kv.call(&cx, "get", &json!({"key": "cursor"})).unwrap(), Value::Null);
    kv.call(&cx, "set", &json!({"key": "cursor", "value": "c2"})).unwrap();
    kv.commit("a", "t1");
    assert_eq!(kv.call(&outside, "get", &json!({"key": "cursor"})).unwrap(), "c2");
    kv.call(&cx, "delete", &json!({"key": "cursor"})).unwrap();
    kv.commit("a", "t1");
    assert_eq!(kv.call(&outside, "get", &json!({"key": "cursor"})).unwrap(), Value::Null);
    // Another app never sees it; writes need a transaction.
    assert_eq!(kv.call(&PortContext::new("b", "state", &scope), "get", &json!({"key": "cursor"})).unwrap(), Value::Null);
    assert_eq!(kv.call(&outside, "set", &json!({"key": "k", "value": "1"})).unwrap_err().code, PortErrorCode::Invalid);
}

#[test]
fn vault_port_reads_declared_secrets_only() {
    use eengine::providers::Vault;
    let vault = Arc::new(MemoryVault::default());
    vault.write(&eengine::ports::builtin::secret_key("a", "shopify-token"), "tok").unwrap();
    let port = VaultPort::new(vault);
    let scope = json!({"keys": ["shopify-token"]});
    let cx = PortContext::new("a", "keys", &scope);
    assert_eq!(port.call(&cx, "read", &json!({"name": "shopify-token"})).unwrap(), "tok");
    assert_eq!(port.call(&cx, "read", &json!({"name": "imap-password"})).unwrap_err().code, PortErrorCode::Denied);
    assert_eq!(port.call(&PortContext::new("b", "keys", &scope), "read", &json!({"name": "shopify-token"})).unwrap(), Value::Null);
}

struct FakePhotos;

impl eengine::capability::Capability for FakePhotos {
    fn name(&self) -> &str {
        "photos"
    }
    fn tools(&self) -> Vec<Value> {
        vec![]
    }
    fn call(&self, tool: &str, _arguments: &Value) -> Result<Value, eengine::providers::Failure> {
        match tool {
            "list" => Ok(json!({"structuredContent": {"photos": [], "cursor": "c1"}})),
            _ => Ok(json!({"isError": true, "content": [{"type": "text", "text": "denied by the OS"}]})),
        }
    }
}

#[test]
fn capabilities_migrate_onto_ports() {
    use eengine::ports::capability::{capability_kind, capability_spec, CapabilityPort};
    let mapping = &PORTS["capabilityPorts"];
    let mut r = registry();
    for (cap, kind) in mapping["kinds"].as_object().unwrap() {
        assert_eq!(capability_kind(cap).as_deref(), kind.as_str());
        if kind.as_str().unwrap().starts_with("device.") {
            let spec = capability_spec(cap).unwrap_or_else(|| panic!("{cap} has a spec"));
            r.register(Arc::new(SpecPort(spec))).unwrap_or_else(|e| panic!("{cap}: {e:?}"));
        }
    }
    for cap in mapping["unmapped"].as_object().unwrap().keys() {
        assert!(capability_spec(cap).is_none(), "{cap}");
    }
    let snap = &mapping["snapshot"];
    let got = capability_spec(snap["capability"].as_str().unwrap()).unwrap().kind_json();
    assert_eq!(got, snap["portKind"]);
    // A host's native runs through the format 6 bridge.
    let dir = std::env::temp_dir().join(format!("eengine-capport-{}", std::process::id()));
    let blobs = eengine::stores::FsBlobStore::new(dir.clone());
    let port = CapabilityPort::new(Arc::new(FakePhotos), vec![]).unwrap();
    let scope = json!({});
    let mut cx = PortContext::new("a", "photos", &scope);
    cx.blobs = Some(&blobs);
    let listed = port.call(&cx, "list", &json!({"limit": 10, "cursor": null}));
    assert!(listed.is_ok(), "{listed:?}");
    assert_eq!(port.call(&cx, "pick", &json!({"limit": 1})).unwrap_err().code, PortErrorCode::Failed);
    assert_eq!(port.call(&cx, "list", &json!({"limit": 1000})).unwrap_err().code, PortErrorCode::Invalid);
    let _ = std::fs::remove_dir_all(&dir);
}

/// #VAPP-325: the inbound route, the grant gate and the HMAC check of a device's webhooks.
#[test]
fn inbound_cases() {
    use eengine::ports::inbound::{hooks_of, route, Install, InboundRequest, MAX_BODY, SIGNATURE_HEADERS};
    let fixture = &PORTS["inboundCases"];
    assert_eq!(PORTS["inbound"]["maxBody"].as_u64(), Some(MAX_BODY as u64));
    assert_eq!(PORTS["inbound"]["signatureHeaders"], json!(SIGNATURE_HEADERS));
    let installs: Vec<Install> = fixture["installs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            let decls = PortDecl::of_body(&json!({"ports": i["ports"]}));
            let answer: serde_json::Map<String, Value> = i["granted"].as_array().unwrap().iter().map(|g| (g.as_str().unwrap().to_string(), json!(true))).collect();
            let grants = consent_grants(&decls, &Value::Object(answer));
            Install { app: i["app"].as_str().unwrap().into(), token: i["token"].as_str().unwrap().into(), hooks: hooks_of(&decls, &grants) }
        })
        .collect();
    let secrets = fixture["secrets"].clone();
    let secret = move |app: &str, name: &str| secrets[app][name].as_str().map(str::to_string);
    for c in fixture["cases"].as_array().unwrap() {
        let r = &c["request"];
        let body = match r["bodySize"].as_u64() {
            Some(n) => vec![b' '; n as usize],
            None => r["body"].as_str().unwrap().as_bytes().to_vec(),
        };
        let req = InboundRequest {
            method: r["method"].as_str().unwrap().into(),
            path: r["path"].as_str().unwrap().into(),
            headers: r["headers"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect(),
            body,
        };
        match (route(&installs, &req, &secret), c.get("delivery")) {
            (Ok(d), Some(want)) => assert_eq!((json!(d.app), json!(d.binding), d.payload), (want["app"].clone(), want["binding"].clone(), want["payload"].clone()), "{}", c["name"]),
            (Err(e), None) => assert_eq!((json!(e.status), json!(e.code)), (c["status"].clone(), c["code"].clone()), "{}", c["name"]),
            (got, _) => panic!("{}: {got:?}", c["name"]),
        }
    }
}

/// #VAPP-325: the loopback listener answers what its handler answers, on 127.0.0.1 only.
#[cfg(feature = "listener")]
#[test]
fn the_listener_serves_loopback_posts() {
    use std::io::{Read, Write};
    use eengine::ports::inbound::listener::WebhookListener;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let l = WebhookListener::start(0, Arc::new(move |req| {
        log.lock().unwrap().push((req.method.clone(), req.path.clone(), req.header("x-signature").map(str::to_string), req.body.clone()));
        (202, r#"{"ok":true}"#.into())
    }))
    .unwrap();
    assert!(l.addr().ip().is_loopback());
    let mut s = std::net::TcpStream::connect(l.addr()).unwrap();
    s.write_all(b"POST /hooks/t/p HTTP/1.1\r\nHost: x\r\nX-Signature: abc\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    assert!(out.starts_with("HTTP/1.1 202"), "{out}");
    assert_eq!(seen.lock().unwrap()[0], ("POST".into(), "/hooks/t/p".into(), Some("abc".into()), b"{}".to_vec()));
}
