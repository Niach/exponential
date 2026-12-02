//! #VAPP-313 part 3: the host driver around eengine-core. A small format 7
//! app with a `reserve` port (kv), an `effect` port (test.mail), the
//! engine's `seq` and a record trigger runs through load, consent grants,
//! calls, commit/rollback, the outbox and the trigger runner.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use eengine::contract::PORTS;
use eengine::express::{record_changes, ExpressApp, RunContext, RunResult};
use eengine::ports::broker::{consent_grants, InstalledApp, PortGrants};
use eengine::ports::builtin::KvPort;
use eengine::ports::effects::{EffectOutbox, EffectStatus, MemoryEffectStore};
use eengine::ports::port::{Port, PortContext, PortError, PortRegistry, PortSpec};
use eengine::ports::trigger::TriggerRunner;
use eengine::providers::Vault;
use eengine::stores::MemoryVault;
use eengine_core::eval::State;
use eengine_core::run::{Invocation, Origin};
use serde_json::{json, Value};

/// test.mail (ports.json `testPorts`) recording every call.
struct Mail {
    spec: PortSpec,
    calls: Mutex<Vec<(String, Option<String>, Value)>>,
    inbox: Mutex<VecDeque<Value>>,
}

impl Port for Mail {
    fn spec(&self) -> PortSpec {
        self.spec.clone()
    }
    fn call(&self, cx: &PortContext, op: &str, args: &Value) -> Result<Value, PortError> {
        self.calls.lock().unwrap().push((op.into(), cx.idempotency_key.map(str::to_string), args.clone()));
        match op {
            "fetch" => Ok(self.inbox.lock().unwrap().pop_front().unwrap_or(json!([]))),
            _ => Ok(Value::Null),
        }
    }
}

fn body(mail_optional: bool) -> Value {
    json!({
        "records": {"Note": {"fields": {"text": {"type": "Text"}}}, "Tally": {"fields": {"n": {"type": "Int", "default": 0}}}},
        "ports": {
            "kv": {"kind": "kv", "ops": ["set"], "scope": {}, "why": "Remembers the last note"},
            "mail": {"kind": "test.mail", "ops": ["send"], "scope": {"account": "Versand"}, "optional": mail_optional, "why": "Mails each note"}
        },
        "actions": {
            "save": {
                "params": [{"name": "text", "type": "Text"}],
                "uses": ["kv", "mail"],
                "steps": [
                    {"op": "insert", "kind": "Note", "fields": {"text": "text"}},
                    {"op": "port", "port": "kv", "call": "set", "args": {"key": "\"last\"", "value": "text"}},
                    {"op": "port", "port": "mail", "call": "send", "args": {"to": "\"ada@example.org\"", "subject": "text"}}
                ]
            },
            "fail": {
                "params": [{"name": "text", "type": "Text"}],
                "uses": ["kv"],
                "steps": [
                    {"op": "port", "port": "kv", "call": "set", "args": {"key": "\"last\"", "value": "text"}},
                    {"op": "require", "expr": "false", "else": "\"refused on purpose\""}
                ]
            },
            "count": {
                "params": [],
                "uses": [],
                "on": [{"record": {"kind": "Note", "change": "insert"}}],
                "steps": [{"op": "insert", "kind": "Tally", "fields": {"n": "1"}}]
            }
        }
    })
}

struct Rig {
    registry: PortRegistry,
    vault: Arc<MemoryVault>,
    mail: Arc<Mail>,
}

fn rig() -> Rig {
    let vault = Arc::new(MemoryVault::default());
    let spec = PORTS["testPorts"].as_array().unwrap().iter().find(|p| p["kind"] == "test.mail").unwrap();
    let mail = Arc::new(Mail { spec: serde_json::from_value(spec.clone()).unwrap(), calls: Mutex::new(vec![]), inbox: Mutex::new(VecDeque::new()) });
    let mut registry = PortRegistry::new();
    registry.register(Arc::new(KvPort::new(vault.clone()))).unwrap();
    registry.register(mail.clone()).unwrap();
    Rig { registry, vault, mail }
}

fn inv(action: &str, args: Value, now: i64, n: u8) -> Invocation {
    Invocation { action: action.into(), args: args.as_object().cloned().unwrap_or_default(), origin: Origin::Gesture, now, rand: [n; 32], device: "dev-a".into(), fuel: None }
}

fn all_granted(body: &Value) -> PortGrants {
    let decls = eengine::ports::decl::PortDecl::of_body(body);
    consent_grants(&decls, &json!({"kv": true, "mail": true}))
}

fn none<'a>() -> std::collections::BTreeMap<String, (&'a ExpressApp, &'a State)> {
    std::collections::BTreeMap::new()
}

const NOW: i64 = 1_796_205_600_000; // 2026-12-02T10:00:00Z

#[test]
fn commit_releases_effects_commits_reservations_and_fires_record_triggers() {
    let rig = rig();
    let body = body(false);
    let installed: Vec<InstalledApp> = vec![];
    let app = ExpressApp::load("notes", &body, &rig.registry, &installed, all_granted(&body)).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(app.disabled.is_empty());
    let outbox = EffectOutbox::new(Arc::new(MemoryEffectStore::default()));
    let triggers = Mutex::new(TriggerRunner::new(0));
    app.arm(&mut triggers.lock().unwrap(), NOW).unwrap();
    let cx = RunContext { registry: &rig.registry, blobs: None, outbox: Some(&outbox), triggers: Some(&triggers), ui: None };

    let RunResult::Committed { state, outbox: keys, fires, pre_root, post_root, .. } = app.run(&cx, &State::default(), &none(), &inv("save", json!({"text": "hallo"}), NOW, 1)) else {
        panic!("save commits")
    };
    assert_ne!(pre_root, post_root);
    // The reserve op committed with the transaction.
    assert_eq!(rig.vault.read("kv/notes/kv/last").as_deref(), Some("hallo"));
    // The effect did NOT run inside the action: it waits in the outbox under the core's key.
    assert!(rig.mail.calls.lock().unwrap().is_empty());
    assert_eq!(keys.len(), 1);
    assert_eq!(outbox.entries("notes")[0].status, EffectStatus::Pending);
    // The insert fired the record trigger (one fire, the new id).
    assert_eq!(fires.len(), 1);
    assert_eq!((fires[0].action.as_str(), fires[0].kind.as_str()), ("count", "record"));
    assert_eq!(record_changes(&State::default(), &state).len(), 1);

    // The outbox runs it through the broker again, with the key.
    let resolve = |e: &eengine::ports::effects::EffectEntry| app.resolve(&rig.registry, e);
    assert_eq!(outbox.run_due(NOW, &resolve, None).len(), 1);
    let calls = rig.mail.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "send");
    assert_eq!(calls[0].1.as_deref(), Some(keys[0].as_str()));
    assert_eq!(calls[0].2["subject"], "hallo");
    assert_eq!(outbox.entries("notes")[0].status, EffectStatus::Done);

    // The fire runs the triggered action with origin trigger.
    let fired = app.invocation_for(&fires[0], [2; 32], "dev-a").unwrap();
    assert_eq!(fired.origin, Origin::Trigger);
    assert!(matches!(app.run(&cx, &state, &none(), &fired), RunResult::Committed { .. }));
}

#[test]
fn rollback_aborts_reservations_and_releases_nothing() {
    let rig = rig();
    let body = body(false);
    let app = ExpressApp::load("notes", &body, &rig.registry, &Vec::<InstalledApp>::new(), all_granted(&body)).unwrap();
    let outbox = EffectOutbox::new(Arc::new(MemoryEffectStore::default()));
    let cx = RunContext { registry: &rig.registry, blobs: None, outbox: Some(&outbox), triggers: None, ui: None };
    let got = app.run(&cx, &State::default(), &none(), &inv("fail", json!({"text": "nope"}), NOW, 3));
    let RunResult::RolledBack { code, message, .. } = got else { panic!("fail rolls back: {got:?}") };
    assert_eq!((code.as_str(), message.as_deref()), ("require", Some("refused on purpose")));
    assert_eq!(rig.vault.read("kv/notes/kv/last"), None);
    assert!(outbox.entries("notes").is_empty());
}

#[test]
fn grants_decide_what_loads_and_runs() {
    let rig = rig();
    // A required port without a grant refuses the load.
    let body = body(false);
    let decls = eengine::ports::decl::PortDecl::of_body(&body);
    let only_kv = consent_grants(&decls, &json!({"kv": true}));
    let err = ExpressApp::load("notes", &body, &rig.registry, &Vec::<InstalledApp>::new(), only_kv.clone()).err().expect("refused");
    assert!(err.iter().any(|i| i.code == "portNotGranted"), "{err:?}");
    // Optional: the actions using it are disabled; they never run.
    let body = self::body(true);
    let app = ExpressApp::load("notes", &body, &rig.registry, &Vec::<InstalledApp>::new(), only_kv).unwrap();
    assert_eq!(app.disabled, ["save"]);
    let cx = RunContext { registry: &rig.registry, blobs: None, outbox: None, triggers: None, ui: None };
    assert!(matches!(app.run(&cx, &State::default(), &none(), &inv("save", json!({"text": "x"}), NOW, 4)), RunResult::Refused { ref code, .. } if code == "disabled"));
    // A kind this host lacks never loads.
    let empty = PortRegistry::new();
    let err = ExpressApp::load("notes", &body, &empty, &Vec::<InstalledApp>::new(), PortGrants::new()).err().unwrap();
    assert!(err.iter().any(|i| i.code == "portKindUnknown"), "{err:?}");
}

#[test]
fn a_revoked_grant_stops_a_queued_effect() {
    let rig = rig();
    let body = body(false);
    let app = ExpressApp::load("notes", &body, &rig.registry, &Vec::<InstalledApp>::new(), all_granted(&body)).unwrap();
    let outbox = EffectOutbox::new(Arc::new(MemoryEffectStore::default()));
    let cx = RunContext { registry: &rig.registry, blobs: None, outbox: Some(&outbox), triggers: None, ui: None };
    assert!(matches!(app.run(&cx, &State::default(), &none(), &inv("save", json!({"text": "x"}), NOW, 5)), RunResult::Committed { .. }));
    // The person revokes the mail grant before the outbox runs.
    let mut revoked = app.grants.clone();
    revoked.remove("mail");
    let later = ExpressApp { grants: revoked, ..app };
    let resolve = |e: &eengine::ports::effects::EffectEntry| later.resolve(&rig.registry, e);
    outbox.run_due(NOW, &resolve, None);
    let entry = &outbox.entries("notes")[0];
    assert_eq!(entry.status, EffectStatus::Dead);
    assert_eq!(entry.last_error.as_ref().unwrap().message, "portNotGranted");
    assert!(rig.mail.calls.lock().unwrap().is_empty());
}

const HASH: &str = "blake3:1111111111111111111111111111111111111111111111111111111111111111";

/// A shop app whose `app` port imports the notes app's `save`.
fn shop_body() -> Value {
    json!({
        "records": {"Order": {"fields": {"ref": {"type": "Text"}}}},
        "ports": {
            "notes": {"kind": "app", "ops": [], "scope": {}, "target": {"id": "notes", "major": 1, "hash": HASH}, "imports": {"records": ["Note"], "actions": ["save"]}, "why": "Notes each order"}
        },
        "actions": {
            "order": {
                "params": [{"name": "ref", "type": "Text"}],
                "uses": ["notes"],
                "steps": [
                    {"op": "insert", "kind": "Order", "fields": {"ref": "ref"}},
                    {"op": "call", "port": "notes", "action": "save", "args": {"text": "ref"}}
                ]
            },
            "orderThenFail": {
                "params": [{"name": "ref", "type": "Text"}],
                "uses": ["notes"],
                "steps": [
                    {"op": "call", "port": "notes", "action": "save", "args": {"text": "ref"}},
                    {"op": "require", "expr": "false", "else": "\"no\""}
                ]
            }
        }
    })
}

#[test]
fn a_cross_app_call_commits_or_rolls_back_both_sides() {
    let rig = rig();
    let notes_body = body(false);
    let notes = ExpressApp::load("notes", &notes_body, &rig.registry, &Vec::<InstalledApp>::new(), all_granted(&notes_body)).unwrap();
    let installed = vec![InstalledApp { id: "notes".into(), hash: HASH.into(), records: vec!["Note".into(), "Tally".into()], actions: vec!["save".into(), "fail".into(), "count".into()], imports: vec![] }];
    let shop_body = shop_body();
    let decls = eengine::ports::decl::PortDecl::of_body(&shop_body);
    let shop = ExpressApp::load("shop", &shop_body, &rig.registry, &installed, consent_grants(&decls, &json!({"notes": true}))).unwrap_or_else(|e| panic!("{e:?}"));
    let outbox = EffectOutbox::new(Arc::new(MemoryEffectStore::default()));
    let cx = RunContext { registry: &rig.registry, blobs: None, outbox: Some(&outbox), triggers: None, ui: None };
    let notes_state = State::default();
    let mut imports = std::collections::BTreeMap::new();
    imports.insert("notes".to_string(), (&notes, &notes_state));

    let got = shop.run(&cx, &State::default(), &imports, &inv("order", json!({"ref": "#1001"}), NOW, 6));
    let RunResult::Committed { state, imported, outbox: keys, .. } = got else { panic!("order commits: {got:?}") };
    assert_eq!(state.kinds["Order"].len(), 1);
    assert!(keys.is_empty());
    let side = &imported["notes"];
    assert_eq!(side.state.kinds["Note"].len(), 1);
    // The callee's ports ran under ITS grants, its reservation committed, its effect waits under its id.
    assert_eq!(rig.vault.read("kv/notes/kv/last").as_deref(), Some("#1001"));
    assert_eq!(side.outbox.len(), 1);
    assert_eq!(outbox.entries("notes").len(), 1);
    assert!(outbox.entries("shop").is_empty());
    let resolve = |e: &eengine::ports::effects::EffectEntry| notes.resolve(&rig.registry, e);
    outbox.run_due(NOW, &resolve, None);
    assert_eq!(rig.mail.calls.lock().unwrap()[0].2["subject"], "#1001");

    // A failure after the call rolls back both sides and aborts the callee's reservation.
    let got = shop.run(&cx, &State::default(), &imports, &inv("orderThenFail", json!({"ref": "#1002"}), NOW, 7));
    assert!(matches!(got, RunResult::RolledBack { ref code, .. } if code == "require"), "{got:?}");
    assert_eq!(rig.vault.read("kv/notes/kv/last").as_deref(), Some("#1001"));
    assert_eq!(outbox.entries("notes").len(), 1);

    // Without the import the core still answers crossAppUnavailable.
    let got = shop.run(&cx, &State::default(), &none(), &inv("order", json!({"ref": "#1003"}), NOW, 8));
    assert!(matches!(got, RunResult::RolledBack { ref code, .. } if code == "crossAppUnavailable"), "{got:?}");
}

struct Surface(Mutex<Vec<(String, String, Value)>>);

impl eengine::express::UiHost for Surface {
    fn apply(&self, app: &str, effect: &eengine::express::UiEffect) {
        self.0.lock().unwrap().push((app.into(), effect.op.clone(), effect.args.clone()));
    }
}

#[test]
fn ui_effects_go_to_the_surface_after_commit_never_the_outbox() {
    let rig = rig();
    let body = json!({
        "records": {"Note": {"fields": {"text": {"type": "Text"}}}},
        "ports": {"ui": {"kind": "ui", "ops": ["setSurface", "toast"], "scope": {}}},
        "actions": {
            "refresh": {
                "params": [],
                "uses": ["ui"],
                "on": [{"event": "screen.open"}],
                "steps": [
                    {"op": "port", "port": "ui", "call": "setSurface", "args": {"path": "\"/count\"", "value": "1"}},
                    {"op": "port", "port": "ui", "call": "toast", "args": {"message": "\"Refreshed\""}}
                ]
            }
        }
    });
    let decls = eengine::ports::decl::PortDecl::of_body(&body);
    // `ui` is the engine's: granted without a consent line.
    let grants = consent_grants(&decls, &json!({}));
    assert!(grants.contains_key("ui"));
    let app = ExpressApp::load("notes", &body, &rig.registry, &Vec::<InstalledApp>::new(), grants).unwrap_or_else(|e| panic!("{e:?}"));
    let outbox = EffectOutbox::new(Arc::new(MemoryEffectStore::default()));
    let surface = Surface(Mutex::new(vec![]));
    let cx = RunContext { registry: &rig.registry, blobs: None, outbox: Some(&outbox), triggers: None, ui: Some(&surface) };
    // A gesture: both apply, in step order.
    let RunResult::Committed { outbox: keys, .. } = app.run(&cx, &State::default(), &none(), &inv("refresh", json!({}), NOW, 9)) else { panic!("commits") };
    assert!(keys.is_empty() && outbox.entries("notes").is_empty());
    let seen: Vec<String> = surface.0.lock().unwrap().iter().map(|(_, op, _)| op.clone()).collect();
    assert_eq!(seen, ["setSurface", "toast"]);
    assert_eq!(surface.0.lock().unwrap()[0].2, json!({"path": "/count", "value": 1}));
    // A trigger: the surface fills, no toast pops.
    surface.0.lock().unwrap().clear();
    let mut trig = inv("refresh", json!({}), NOW, 10);
    trig.origin = Origin::Trigger;
    let RunResult::Committed { ui, .. } = app.run(&cx, &State::default(), &none(), &trig) else { panic!("commits") };
    assert_eq!(ui.len(), 1);
    let seen: Vec<String> = surface.0.lock().unwrap().iter().map(|(_, op, _)| op.clone()).collect();
    assert_eq!(seen, ["setSurface"]);
}
