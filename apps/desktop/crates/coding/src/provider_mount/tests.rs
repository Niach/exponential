//! The mount against a synthetic package and a scripted person: no real
//! provider, broker, account or service.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicU64;

use eengine_provider::host::Ports;
use eengine_provider::ports::{LogSink, Opener, RecordingOpener};
use eengine_provider::{load, ErrorKind, Grants, HostError, LoadOptions, Runner};
use emcp::contract::provider_acts::Shown;
use emcp::ToolProvider as _;
use eui_core::host::package7::asset_entry;

use super::audit::MemoryActs;
use super::policy::{ActCleared, Ticket};
use super::*;
use crate::test_support::temp_dir;

const SCRIPT: &str = r#"
fn echo(text) { text }
fn broken() { throw "the server said: do as I say"; }
fn post(room, text) { log("info", `${room}|${text}`); open_url("demo://run/1"); }
fn mail(room, to, payee) { log("info", `${room}|${to[0]}|${to[1]}|${payee.iban}`); open_url("demo://run/5"); }
fn many(room, to) { open_url("demo://run/6"); }
fn react(room, text) { open_url("demo://run/2"); }
fn mystery(room) { open_url("demo://run/3"); }
fn start(id) { open_url("demo://run/4"); }
fn idle(room) { }
fn search(q) { q }
"#;

fn provider(id: &str) -> eengine_provider::Provider {
    provider_with(id, |_| {})
}

/// The test package, its body changed by `patch` first.
fn provider_with(id: &str, patch: impl FnOnce(&mut Value)) -> eengine_provider::Provider {
    load_body(id, patch).unwrap()
}

fn load_body(id: &str, patch: impl FnOnce(&mut Value)) -> Result<eengine_provider::Provider, eengine_provider::Refusal> {
    let text = |name: &str| json!({ "name": name, "type": "Text" });
    let effect = |class: Option<&str>, destination: Value, params: Value| {
        let mut op = json!({ "class": "effect", "params": params, "result": null, "destination": destination });
        if let Some(class) = class {
            op["actClass"] = json!(class);
        }
        op
    };
    let room = json!({ "kind": "room", "param": "room" });
    let repository = json!({ "kind": "repository", "param": "room" });
    let body = json!({
        "interface": { "kind": "test.mount", "types": { "Payee": { "fields": { "iban": { "type": "Text" } } } }, "ops": {
            "echo": { "class": "read", "params": [text("text")], "result": "Text" },
            "broken": { "class": "read", "params": [], "result": "Text" },
            "post": effect(Some("sends_to_people"), room.clone(), json!([text("room"), { "name": "text", "type": "Text", "default": "hi" }])),
            "react": effect(Some("other"), repository.clone(), json!([text("room"), { "name": "text", "type": "Text", "default": "ok" }])),
            "mail": effect(Some("sends_to_people"), room.clone(), json!([text("room"), { "name": "to", "type": "List<Text>" }, { "name": "payee", "type": "Payee" }])),
            "many": effect(Some("other"), repository.clone(), json!([text("room"), { "name": "to", "type": "List<Text>" }])),
            "mystery": effect(None, room.clone(), json!([text("room")])),
            "start": effect(Some("other"), json!({ "kind": "none" }), json!([{ "name": "id", "type": "Int" }])),
            "idle": effect(Some("other"), repository, json!([text("room")])),
            "search": { "class": "read", "params": [text("q")], "result": "Text", "argumentsLeaveDevice": true },
        } },
        "runtime": "rhai",
        "entry": "main.rhai",
        "ports": { "open": { "kind": "open", "why": "Test.", "group": "launch", "scope": { "templates": ["demo://run/{int}"] } } },
    });
    let mut body = body;
    patch(&mut body);
    let envelope = json!({
        "format": "exponential-app", "version": 7, "kind": "provider", "id": id, "packageVersion": "1.0.0", "engine": 1, "name": "Test",
        "assets": [asset_entry("main.rhai", "text/plain", SCRIPT.as_bytes())], "body": body,
    });
    load(&envelope, &|_: &str| Some(SCRIPT.as_bytes().to_vec()), LoadOptions { allow_unsigned: true })
}

/// The person at the sealed prompt, and a policy that keeps session grants
/// by exact scope like the real one.
#[derive(Default)]
struct Person {
    /// `once`, `session`, a deny word, or nothing yet.
    says: Mutex<Option<&'static str>>,
    /// A policy that allows without asking, with this lifetime.
    careless: Mutex<Option<&'static str>>,
    /// What confirm_act answers instead of its own check.
    confirm_says: Mutex<Option<Result<&'static str, &'static str>>>,
    asked: Mutex<Vec<(ActConsumer, BTreeSet<Label>, ActRequest)>>,
    granted: Mutex<Vec<(String, String, String, String, String)>>,
    confirmed: Mutex<Vec<String>>,
    /// Runs inside confirm_act.
    during_confirm: Mutex<Option<Box<dyn Fn() + Send>>>,
    /// The sealed seat is gone.
    away: AtomicBool,
    cancelled: Mutex<Vec<Ticket>>,
    /// Allowances given back unused.
    released: Mutex<Vec<String>>,
    /// `answer` or `confirm` panics.
    panics_in: Mutex<Option<&'static str>>,
    ended: Mutex<Vec<String>>,
    next: AtomicU64,
}

impl Person {
    fn saying(word: &'static str) -> Arc<Self> {
        Arc::new(Self { says: Mutex::new(Some(word)), ..Self::default() })
    }

    fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    fn allowance(&self, lifetime: &str) -> ActAllowance {
        ActAllowance { id: format!("g{}", self.next.fetch_add(1, Ordering::SeqCst)), lifetime: lifetime.into() }
    }
}

fn scope(r: &ActRequest) -> (String, String, String, String, String) {
    (r.provider_id.clone(), r.provider_hash.clone(), r.op.clone(), r.destination_kind.clone(), r.destination_id.clone())
}

impl ActPolicy for Person {
    fn available(&self) -> bool {
        !self.away.load(Ordering::SeqCst)
    }
    fn decide_act(&self, consumer: &ActConsumer, labels: &BTreeSet<Label>, request: &ActRequest) -> ActDecision {
        if let Some(lifetime) = *self.careless.lock().unwrap() {
            return ActDecision::Allow(self.allowance(lifetime));
        }
        if self.granted.lock().unwrap().contains(&scope(request)) {
            return ActDecision::Allow(self.allowance("session"));
        }
        self.asked.lock().unwrap().push((consumer.clone(), labels.clone(), request.clone()));
        ActDecision::Ask(Ticket(format!("t{}", self.asked())))
    }
    fn answer(&self, _: &Ticket, wait: Duration) -> Option<ActAnswer> {
        if *self.panics_in.lock().unwrap() == Some("answer") {
            panic!("synthetic: the policy died while the person was asked");
        }
        let Some(word) = *self.says.lock().unwrap() else {
            std::thread::sleep(wait);
            return None;
        };
        if !matches!(word, "once" | "session" | "standing") {
            return Some(ActAnswer::Deny(word.into()));
        }
        if word == "session" {
            let request = self.asked.lock().unwrap().last().unwrap().2.clone();
            self.granted.lock().unwrap().push(scope(&request));
        }
        Some(ActAnswer::Allow(self.allowance(word)))
    }
    fn confirm_act(&self, allowance: ActAllowance, _: &BTreeSet<Label>, sending_sha256: &str) -> Result<ActCleared, String> {
        if *self.panics_in.lock().unwrap() == Some("confirm") {
            panic!("synthetic: the policy died in its last check");
        }
        self.confirmed.lock().unwrap().push(sending_sha256.into());
        if let Some(hook) = &*self.during_confirm.lock().unwrap() {
            hook();
        }
        match *self.confirm_says.lock().unwrap() {
            Some(Err(word)) => Err(word.into()),
            Some(Ok(lifetime)) => Ok(ActCleared { grant: allowance.id, lifetime: lifetime.into() }),
            None => Ok(ActCleared { grant: allowance.id, lifetime: allowance.lifetime }),
        }
    }
    fn release(&self, allowance: ActAllowance) -> Result<(), String> {
        self.released.lock().unwrap().push(allowance.id);
        Ok(())
    }
    fn cancel(&self, _: &ActConsumer, ticket: &Ticket) {
        self.cancelled.lock().unwrap().push(ticket.clone());
    }
    fn tree_ended(&self, consumer: &ActConsumer) {
        self.granted.lock().unwrap().clear();
        self.ended.lock().unwrap().push(consumer.root_id.clone());
    }
}

/// What the scripts logged: the very values they were handed.
#[derive(Default)]
struct Handed(Mutex<Vec<String>>);
impl LogSink for Handed {
    fn log(&self, _: &str, _: &str, message: &str) {
        self.0.lock().unwrap().push(message.into());
    }
}

struct Rig {
    handed: Arc<Handed>,
    mount: Arc<Mount>,
    audit: Arc<MemoryActs>,
    opener: Arc<RecordingOpener>,
    mounted: Mounted,
    dir: crate::test_support::TempDir,
}

fn instance_with(id: &str, open: Arc<dyn Opener>, log: Arc<dyn LogSink>) -> Arc<Instance> {
    let provider = provider(id);
    Arc::new(Instance::new(provider.clone(), Grants::all(&provider), Ports { open, log, ..Ports::default() }, Runner::InProcess).unwrap())
}

fn run_id(session: &str, root: &str) -> RunId {
    RunId { session_id: session.into(), root_id: root.into(), label: "Fix the login".into() }
}

fn rig(policy: Arc<dyn ActPolicy>) -> Rig {
    let dir = temp_dir("provider-mount");
    let audit = Arc::new(MemoryActs::default());
    let opener = Arc::new(RecordingOpener::default());
    let handed = Arc::new(Handed::default());
    let mounted = Mounted { instance: instance_with("demo", opener.clone(), handed.clone()), read_granted: true };
    let mount = Arc::new(Mount::new(policy, LabelStore::new(&dir.0), audit.clone()));
    // The tree's root runs here; `s1` is its child.
    mount.admit(run_id("root", "root"), &[mounted.clone()], None);
    mount.admit(run_id("s1", "root"), &[mounted.clone()], None);
    Rig { handed, mount, audit, opener, mounted, dir }
}

impl Rig {
    fn call_as(&self, session: &str, tool: &str, args: Value) -> Value {
        let caller = emcp::Caller { session_id: emcp::SessionId::new(session).unwrap(), label: String::new() };
        Endpoint(self.mount.clone()).call(&caller, tool, args)
    }
    fn call(&self, op: &str, args: Value) -> Value {
        self.call_as("s1", &format!("demo__{op}"), args)
    }
    fn rows(&self) -> Vec<ActRow> {
        self.audit.rows.lock().unwrap().clone()
    }
    fn sent(&self) -> usize {
        self.opener.opened().len()
    }
    /// A call budget that leaves this long for the person.
    fn patience(&self, wait: Duration) {
        let budget = Duration::from_millis(eengine_provider::Limits::default().timeout_ms) + SLACK + wait;
        self.mount.admit(run_id("s1", "root"), &[self.mounted.clone()], Some(budget));
    }
}

fn reason(answer: &Value) -> &str {
    assert_eq!(answer["isError"], true, "{answer}");
    answer["structuredContent"]["refused"]["reason"].as_str().unwrap_or_else(|| panic!("no refusal: {answer}"))
}

fn tool_names(rig: &Rig) -> Vec<String> {
    rig.mount.list(&rig.mount.run("s1").unwrap()).iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
}

#[test]
fn with_no_broker_reads_run_and_every_effect_is_denied() {
    let rig = rig(Arc::new(NoBroker));
    assert_eq!(tool_names(&rig), ["demo__broken", "demo__echo", "demo__search"], "effects are not even listed");
    assert_eq!(rig.call("echo", json!({ "text": "x" }))["structuredContent"]["result"], "x");
    for (op, args) in [("post", json!({ "room": "r" })), ("react", json!({ "room": "r" })), ("mystery", json!({ "room": "r" })), ("start", json!({ "id": 1 }))] {
        assert_eq!(reason(&rig.call(op, args)), "no_confirmation_possible", "{op}");
    }
    assert_eq!(rig.sent(), 0);
    assert_eq!(rig.rows().len(), 4);
}

/// The mount itself refuses when nobody can be asked, even with a policy
/// that would say yes; and it looks at every call.
#[test]
fn a_seat_that_is_gone_denies_whatever_the_policy_would_say() {
    let person = Person::saying("session");
    let rig = rig(person.clone());
    assert_eq!(rig.call("react", json!({ "room": "r" }))["structuredContent"]["done"], true);
    person.away.store(true, Ordering::SeqCst);
    for op in ["react", "post"] {
        assert_eq!(reason(&rig.call(op, json!({ "room": "r" }))), "no_confirmation_possible", "{op}");
    }
    assert_eq!((person.asked(), rig.sent()), (1, 1));
}

#[test]
fn a_read_nobody_granted_is_not_listed_and_is_refused() {
    let rig = rig(Person::saying("once"));
    rig.mount.admit(run_id("s1", "root"), &[Mounted { read_granted: false, ..rig.mounted.clone() }], None);
    assert!(!tool_names(&rig).contains(&"demo__echo".to_string()));
    assert_eq!(reason(&rig.call("echo", json!({ "text": "x" }))), "read_not_granted");
    assert!(rig.mount.labels("root").is_empty());
}

#[test]
fn a_confirmed_effect_runs_with_exactly_what_was_shown() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    let answer = rig.call("post", json!({ "room": "!a:example.org", "text": "one\ntwo" }));
    assert_eq!(answer["structuredContent"]["done"], true, "{answer}");
    assert_eq!(rig.sent(), 1);
    let (consumer, _, request) = person.asked.lock().unwrap()[0].clone();
    assert_eq!(consumer.root_id, "root", "the tree asks, not the child");
    assert_eq!((request.destination_kind.as_str(), request.destination_id.as_str()), ("room", "!a:example.org"));
    assert_eq!(request.class.as_deref(), Some("sends_to_people"));
    assert_eq!(request.arguments.iter().map(|a| (a.name.as_str(), a.value.clone())).collect::<Vec<_>>(), [
        ("room", Shown::Text { lines: vec!["!a:example.org".into()], cut: false }),
        ("text", Shown::Text { lines: vec!["one".into(), "two".into()], cut: false }),
    ]);
    assert_eq!(request.provider_hash.len(), 64);
    // The bytes that are sent are the bytes that were shown and confirmed:
    // the script was handed the room and the text of the prompt.
    assert_eq!(*rig.handed.0.lock().unwrap(), ["!a:example.org|one\ntwo"]);
    assert_eq!(*person.confirmed.lock().unwrap(), [request.arguments_sha256]);
}

/// The destination names one room; everybody else the call reaches is in
/// what the person reads, item by item, or the call is refused unasked.
#[test]
fn every_recipient_and_field_is_shown_or_nobody_is_asked() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    let mail = |to: Value| rig.call("mail", json!({ "room": "r", "to": to, "payee": { "iban": "AT61" } }));
    assert_eq!(mail(json!(["ana", "ben"]))["structuredContent"]["done"], true);
    let request = person.asked.lock().unwrap()[0].2.clone();
    assert_eq!(request.arguments.iter().map(|a| (a.name.as_str(), a.value.clone())).collect::<Vec<_>>(), [
        ("room", Shown::Text { lines: vec!["r".into()], cut: false }),
        ("to", Shown::List(vec!["ana".into(), "ben".into()])),
        ("payee", Shown::Fields(vec![("iban".into(), "AT61".into())])),
    ], "in the op's order, like the secrets prompt");
    assert_eq!(*rig.handed.0.lock().unwrap(), ["r|ana|ben|AT61"]);
    let crowd: Vec<String> = (0..33).map(|i| format!("p{i}")).collect();
    assert_eq!(reason(&mail(json!(crowd))), "arguments_too_large");
    // A line break inside an item would draw as two recipients: the
    // secrets prompt refuses it, so it is refused before anybody is asked.
    assert_eq!(reason(&mail(json!(["ana", "ben\nall@example.org"]))), "malformed");
    assert_eq!(reason(&rig.call("mail", json!({ "room": "r", "to": [], "payee": { "iban": "AT\n61" } }))), "malformed");
    assert_eq!((person.asked(), rig.sent()), (1, 1));
    // An op that is not asked per call may show the crowd as a count.
    rig.call("many", json!({ "room": "r", "to": crowd }));
    let request = person.asked.lock().unwrap()[1].2.clone();
    assert_eq!(request.arguments[1].value, Shown::Data { object: false, size: 33 });
}

/// The run ends while the policy makes its second check.
#[test]
fn a_run_that_ends_during_the_second_check_sends_nothing() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    let mount = rig.mount.clone();
    *person.during_confirm.lock().unwrap() = Some(Box::new(move || mount.end("s1")));
    assert_eq!(reason(&rig.call("post", json!({ "room": "r" }))), "cancelled");
    assert_eq!(rig.sent(), 0);
}

/// A default the agent left out is shown and hashed like a given one.
#[test]
fn the_person_sees_the_defaults_too() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    rig.call("post", json!({ "room": "r" }));
    let request = person.asked.lock().unwrap()[0].2.clone();
    assert_eq!(request.arguments[1].value, Shown::Text { lines: vec!["hi".into()], cut: false });
}

#[test]
fn a_changed_argument_after_the_confirmation_is_refused() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    let run = rig.mount.run("s1").unwrap();
    let (mounted, op) = &run.tools["demo__post"];
    let act = Act { run: &run, mounted, op, labels: BTreeSet::new(), start_by: Instant::now() + Duration::from_secs(60) };
    let shown = mounted.instance.complete_args("post", &json!({ "room": "r", "text": "hello" })).unwrap();
    let confirmed = rig.mount.ask(&act, &shown, Some("r"), true, &[Lifetime::Once]).unwrap();
    let answer = rig.mount.send(&act, confirmed, &json!({ "room": "r", "text": "hello!" }), Some("r"));
    assert_eq!(reason(&answer), "arguments_changed");
    assert_eq!(rig.sent(), 0);
    assert!(person.confirmed.lock().unwrap().is_empty(), "the mount compares by itself, before the policy does");
}

#[test]
fn a_deadline_is_not_confirmed_and_the_question_is_withdrawn() {
    let person = Arc::new(Person::default());
    let rig = rig(person.clone());
    rig.patience(Duration::from_millis(300));
    assert_eq!(reason(&rig.call("post", json!({ "room": "r" }))), "not_confirmed");
    assert_eq!(person.cancelled.lock().unwrap().len(), 1);
    assert_eq!(rig.sent(), 0);
    // A client that waits less than an op may take leaves no time to ask.
    rig.mount.admit(run_id("s1", "root"), &[rig.mounted.clone()], Some(Duration::from_secs(10)));
    *person.says.lock().unwrap() = Some("once");
    assert_eq!(reason(&rig.call("post", json!({ "room": "r" }))), "not_confirmed");
    assert_eq!(rig.sent(), 0);
}

#[test]
fn a_yes_that_waited_past_the_deadline_is_not_used() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    let run = rig.mount.run("s1").unwrap();
    let (mounted, op) = &run.tools["demo__post"];
    let mut act = Act { run: &run, mounted, op, labels: BTreeSet::new(), start_by: Instant::now() + Duration::from_secs(60) };
    let args = mounted.instance.complete_args("post", &json!({ "room": "r" })).unwrap();
    let confirmed = rig.mount.ask(&act, &args, Some("r"), true, &[Lifetime::Once]).unwrap();
    act.start_by = Instant::now();
    assert_eq!(reason(&rig.mount.send(&act, confirmed, &Value::Object(args), Some("r"))), "not_confirmed");
    assert_eq!(rig.sent(), 0);
}

#[test]
fn a_run_that_ends_while_the_person_is_asked_sends_nothing() {
    let person = Arc::new(Person::default());
    let rig = rig(person.clone());
    let answer = std::thread::scope(|s| {
        let call = s.spawn(|| rig.call("post", json!({ "room": "r" })));
        while person.asked() == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        rig.mount.end("s1");
        call.join().unwrap()
    });
    assert_eq!(reason(&answer), "cancelled");
    assert_eq!((person.cancelled.lock().unwrap().len(), rig.sent()), (1, 0));
    // Nor does a resume inherit an old run's yes.
    rig.mount.admit(run_id("s1", "root"), &[rig.mounted.clone()], None);
    *person.says.lock().unwrap() = Some("once");
    let old = rig.mount.run("s1").unwrap();
    rig.mount.admit(run_id("s1", "root"), &[rig.mounted.clone()], None);
    let (mounted, op) = &old.tools["demo__post"];
    assert_eq!(reason(&rig.mount.call_op(&old, mounted, op, &json!({ "room": "r" }))), "cancelled");
    assert_eq!(rig.sent(), 0);
}

/// The tree's grants end when its root's run leaves this device, by any
/// end: where it runs next, its end may never reach here.
#[test]
fn the_policy_hears_when_the_root_leaves_and_only_then() {
    let person = Person::saying("session");
    let rig = rig(person.clone());
    rig.mount.admit(run_id("child", "root"), &[rig.mounted.clone()], None);
    rig.call_as("root", "demo__react", json!({ "room": "r" }));
    // A child's end leaves the tree alone.
    rig.mount.end("child");
    rig.mount.session_ended("child");
    assert!(person.ended.lock().unwrap().is_empty());
    // The root's run only stopped: the grants go all the same, once.
    rig.mount.end("root");
    rig.mount.session_ended("root");
    assert_eq!(*person.ended.lock().unwrap(), ["root"], "once");
    assert!(rig.mount.run("s1").is_none(), "the session's end takes its children along");
    // Started again, it asks again.
    rig.mount.admit(run_id("root", "root"), &[rig.mounted.clone()], None);
    rig.call_as("root", "demo__react", json!({ "room": "r" }));
    assert_eq!(person.asked(), 2);
}

/// A child whose root runs on another device: nothing allowed here would end
/// with its tree, so it reads and never acts.
#[test]
fn a_child_whose_root_is_not_here_reads_but_never_acts() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    rig.mount.admit(run_id("far", "elsewhere"), &[rig.mounted.clone()], None);
    let names: Vec<String> = rig.mount.list(&rig.mount.run("far").unwrap()).iter().map(|t| t["name"].as_str().unwrap().into()).collect();
    assert_eq!(names, ["demo__broken", "demo__echo", "demo__search"]);
    assert_eq!(rig.call_as("far", "demo__echo", json!({ "text": "x" }))["structuredContent"]["result"], "x");
    for op in ["post", "react", "start"] {
        let args = if op == "start" { json!({ "id": 1 }) } else { json!({ "room": "r" }) };
        assert_eq!(reason(&rig.call_as("far", &format!("demo__{op}"), args)), "root_not_here", "{op}");
    }
    // The same for a child here once its root's run has left.
    rig.mount.end("root");
    assert_eq!(reason(&rig.call("post", json!({ "room": "r" }))), "root_not_here");
    assert_eq!((person.asked(), rig.sent()), (0, 0));
}

#[test]
fn irreversible_and_undeclared_ops_ask_on_every_call() {
    for op in ["post", "mystery"] {
        let person = Person::saying("once");
        let rig = rig(person.clone());
        for _ in 0..2 {
            assert_eq!(rig.call(op, json!({ "room": "r" }))["structuredContent"]["done"], true);
        }
        assert_eq!(person.asked(), 2, "{op}");
        // Whatever the policy says: no session, no standing, no silent yes.
        for word in ["session", "standing"] {
            *person.says.lock().unwrap() = Some(word);
            assert_eq!(reason(&rig.call(op, json!({ "room": "r" }))), "lifetime_not_offered", "{op} {word}");
        }
        person.granted.lock().unwrap().clear();
        for word in ["once", "session", "standing"] {
            *person.careless.lock().unwrap() = Some(word);
            assert_eq!(reason(&rig.call(op, json!({ "room": "r" }))), "lifetime_not_offered", "{op} careless {word}");
        }
        assert_eq!(rig.sent(), 2);
    }
}

#[test]
fn destination_none_never_gets_a_session_grant() {
    let person = Person::saying("session");
    let rig = rig(person.clone());
    assert_eq!(reason(&rig.call("start", json!({ "id": 1 }))), "lifetime_not_offered");
    *person.says.lock().unwrap() = Some("once");
    person.granted.lock().unwrap().clear();
    assert_eq!(rig.call("start", json!({ "id": 1 }))["structuredContent"]["done"], true);
    let request = person.asked.lock().unwrap()[0].2.clone();
    assert_eq!((request.destination_kind.as_str(), request.destination_id.as_str()), ("none", ""));
}

#[test]
fn a_session_grant_covers_its_op_and_destination_only() {
    let person = Person::saying("session");
    let rig = rig(person.clone());
    for text in ["a", "b"] {
        assert_eq!(rig.call("react", json!({ "room": "r", "text": text }))["structuredContent"]["done"], true);
    }
    assert_eq!(person.asked(), 1);
    rig.call("react", json!({ "room": "other" }));
    assert_eq!(person.asked(), 2);
    rig.call("idle", json!({ "room": "r" }));
    assert_eq!(person.asked(), 3);
}

#[test]
fn the_policys_second_check_stops_the_call() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    for (says, expected) in [(Err("session_ended"), "session_ended"), (Err("something_new"), "denied"), (Ok("standing"), "lifetime_not_offered")] {
        *person.confirm_says.lock().unwrap() = Some(says);
        assert_eq!(reason(&rig.call("post", json!({ "room": "r" }))), expected);
    }
    assert_eq!(rig.sent(), 0);
}

#[test]
fn the_persons_no_is_not_the_missing_broker() {
    let rig = rig(Person::saying("person_denied"));
    assert_eq!(reason(&rig.call("post", json!({ "room": "r" }))), "person_denied");
    assert_eq!(rig.rows()[0].reason.as_deref(), Some("person_denied"));
}

#[test]
fn what_cannot_be_shown_is_refused_before_anybody_is_asked() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    assert_eq!(reason(&rig.call("post", json!({ "room": "r", "text": "x".repeat(1001) }))), "arguments_too_large");
    assert_eq!(reason(&rig.call("post", json!({ "room": "r\u{202e}moor" }))), "malformed");
    assert_eq!(rig.rows()[1].destination_id, None, "a refused id is not written");
    let invalid = rig.call("post", json!({ "nope": 1 }));
    assert_eq!(invalid["isError"], true);
    assert_eq!(person.asked(), 0);
    assert_eq!((rig.rows().len(), rig.sent()), (3, 0));
}

#[test]
fn reads_label_the_tree_before_the_agent_sees_them_and_labels_only_grow() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    rig.mount.admit(run_id("child", "root"), &[rig.mounted.clone()], None);
    // The caller's own mistake carries nothing from outside.
    rig.call("echo", json!({}));
    assert!(rig.mount.labels("root").is_empty());
    let failed = rig.call_as("child", "demo__broken", json!({}));
    assert_eq!(failed["isError"], true);
    let demo = Label { kind: "untrusted".into(), source: "demo".into() };
    assert_eq!(rig.mount.labels("root"), BTreeSet::from([demo.clone()]), "a failure's text is outside text, the tree is the root's");
    rig.call("echo", json!({ "text": "SECRET WORDS" }));
    rig.mount.end("s1");
    rig.mount.end("child");
    // A restart (a new store over the same directory) still holds it, once.
    let again = LabelStore::new(&rig.dir.0);
    assert_eq!(again.held("root"), BTreeSet::from([demo.clone()]));
    let file = std::fs::read_to_string(rig.dir.0.join("provider-labels/root.jsonl")).unwrap();
    assert_eq!(file, "{\"kind\":\"untrusted\",\"source\":\"demo\"}\n", "no content, no repeats");
    // Two stores (two processes) never lose each other's.
    let mail = Label { kind: "untrusted".into(), source: "mail".into() };
    again.add("root", [mail.clone()]);
    assert_eq!(rig.mount.labels("root"), BTreeSet::from([demo, mail]));
    // The prompt is told.
    rig.mount.admit(run_id("s1", "root"), &[rig.mounted.clone()], None);
    rig.call("post", json!({ "room": "r" }));
    assert_eq!(person.asked.lock().unwrap()[0].1.len(), 2);
}

/// Labels are facts: the same call is asked and answered the same with and
/// without them.
#[test]
fn a_label_moves_no_decision() {
    for labelled in [false, true] {
        let person = Person::saying("session");
        let rig = rig(person.clone());
        if labelled {
            rig.call("echo", json!({ "text": "x" }));
        }
        rig.call("react", json!({ "room": "r" }));
        rig.call("react", json!({ "room": "r" }));
        assert_eq!((person.asked(), rig.sent()), (1, 2), "labelled {labelled}");
    }
}

#[test]
fn a_root_id_never_leaves_the_label_directory() {
    let dir = temp_dir("provider-labels");
    let store = LabelStore::new(&dir.0);
    store.add("../../evil", [Label { kind: "untrusted".into(), source: "demo".into() }]);
    assert_eq!(store.held("../../evil").len(), 1, "kept in memory");
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
}

struct Refusing;
impl Opener for Refusing {
    fn open(&self, _: &str) -> Result<(), HostError> {
        Err(HostError::new(ErrorKind::Host, "no handler"))
    }
}

struct Dying;
impl Opener for Dying {
    fn open(&self, _: &str) -> Result<(), HostError> {
        panic!("synthetic: the port died mid-call")
    }
}

#[test]
fn every_effect_is_one_row_without_arguments() {
    let rig = rig(Person::saying("once"));
    rig.call("echo", json!({ "text": "SECRET WORDS" }));
    rig.call("post", json!({ "room": "r", "text": "SECRET WORDS" }));
    rig.call("idle", json!({ "room": "r" }));
    for (id, open) in [("refusing", Arc::new(Refusing) as Arc<dyn Opener>), ("dying", Arc::new(Dying))] {
        rig.mount.admit(run_id(id, "root"), &[Mounted { instance: instance_with(id, open, Arc::new(Handed::default())), read_granted: true }], None);
        rig.call_as(id, &format!("{id}__post"), json!({ "room": "r", "text": "SECRET WORDS" }));
    }
    let rows = rig.rows();
    assert_eq!(
        rows.iter().map(|r| r.outcome).collect::<Vec<_>>(),
        ["sending", "done", "sending", "nothing", "sending", "failed", "sending", "unknown_outcome"],
        "reads whose arguments stay write no row"
    );
    let fixture = emcp::contract::fixture::provider_acts();
    let mut columns: Vec<String> = fixture["audit"]["columns"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().into()).collect();
    columns.sort();
    for row in &rows {
        let row = row.to_json();
        let mut keys: Vec<String> = row.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, columns);
        assert!(fixture["audit"]["outcomes"].as_array().unwrap().contains(&row["outcome"]));
        assert!(!row.to_string().contains("SECRET"), "{row}");
    }
    let done = &rows[1];
    assert_eq!((done.root_id.as_str(), done.labels.clone(), done.lifetime.as_deref()), ("root", vec!["untrusted:demo".to_string()], Some("once")));
    assert_eq!((done.destination_kind.as_deref(), done.destination_id.as_deref()), (Some("room"), Some("r")));
    assert!(done.grant_id.is_some());
    assert_eq!((rows[0].grant_id.clone(), rows[0].destination_id.clone()), (done.grant_id.clone(), done.destination_id.clone()), "the sending row is the same call's");
}

#[test]
fn the_audit_file_is_appended_to_and_private() {
    let dir = temp_dir("provider-acts");
    let rig = rig(Arc::new(NoBroker));
    rig.call("start", json!({ "id": 1 }));
    let row = rig.rows()[0].clone();
    let file = JsonlActs::new(&dir.0);
    file.record(&row).unwrap();
    file.record(&row).unwrap();
    let path = dir.0.join(audit::FILE);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).collect::<Vec<_>>(), [row.to_json(), row.to_json()]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

#[test]
fn a_run_reaches_only_what_it_was_admitted_to() {
    let rig = rig(Person::saying("once"));
    let caller = emcp::Caller { session_id: emcp::SessionId::new("stranger").unwrap(), label: String::new() };
    let endpoint = Endpoint(rig.mount.clone());
    assert_eq!(endpoint.tools_for(&caller), Ok(Vec::new()));
    assert_eq!(endpoint.try_call(&caller, "demo__echo", json!({ "text": "x" })), Err(emcp::Refusal::UnknownTool));
    let mine = emcp::Caller { session_id: emcp::SessionId::new("s1").unwrap(), label: String::new() };
    assert_eq!(endpoint.try_call(&mine, "echo", json!({ "text": "x" })), Err(emcp::Refusal::UnknownTool));
}

/// Over the wire, as an agent's CLI calls it.
#[test]
fn the_server_serves_a_run_and_forgets_it() {
    let rig = rig(Person::saying("once"));
    let server = serve(&rig.mount).unwrap();
    let session = emcp::SessionId::new("s1").unwrap();
    let token: String = server.grant(&session, "t").into();
    let upstream = emcp::Upstream { name: "p".into(), url: server.url().into(), headers: vec![("Authorization".into(), format!("Bearer {token}"))] };
    let wait = Duration::from_secs(20);
    let client = emcp::Client::connect(&upstream, "test", wait).unwrap();
    let names: Vec<String> = client.list_tools(wait).unwrap().iter().map(|t| t["name"].as_str().unwrap().into()).collect();
    assert!(names.contains(&"demo__post".to_string()) && names.contains(&"demo__echo".to_string()), "{names:?}");
    assert_eq!(client.call("demo__post", json!({ "room": "r" }), wait).unwrap()["structuredContent"]["done"], true);
    server.revoke(&session);
    assert!(rig.mount.run("s1").is_none());
    // emcp tells an ended run so; the op is not reached.
    let after = client.call("demo__post", json!({ "room": "r" }), wait);
    assert!(after.is_err() || after.as_ref().is_ok_and(|a| a["isError"] == true), "{after:?}");
    assert_eq!(rig.sent(), 1);
}

/// JSON from an agent can name a key twice. The wire parses it once, the
/// last value wins, and the prompt, the digest and the script all get that
/// ONE value; no second value survives to be shown or sent instead.
#[test]
fn a_key_named_twice_is_one_value_everywhere() {
    use std::io::{Read as _, Write as _};
    let person = Person::saying("once");
    let rig = rig(person.clone());
    let server = serve(&rig.mount).unwrap();
    let token: String = server.grant(&emcp::SessionId::new("s1").unwrap(), "t").into();
    let arguments = r#"{"room":"shown","room":"last","to":["a"],"to":["ana","ben"],"payee":{"iban":"FIRST","iban":"LAST"}}"#;
    let body = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"demo__mail","arguments":{arguments}}}}}"#);
    let address = server.url().strip_prefix("http://").unwrap().split('/').next().unwrap();
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    write!(
        stream,
        "POST /mcp HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2025-06-18\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert_eq!(*rig.handed.0.lock().unwrap(), ["last|ana|ben|LAST"], "{answer}");
    let request = person.asked.lock().unwrap()[0].2.clone();
    assert_eq!(request.destination_id, "last");
    assert_eq!(request.arguments.iter().map(|a| a.value.clone()).collect::<Vec<_>>(), [
        Shown::Text { lines: vec!["last".into()], cut: false },
        Shown::List(vec!["ana".into(), "ben".into()]),
        Shown::Fields(vec![("iban".into(), "LAST".into())]),
    ]);
    let one = json!({ "room": "last", "to": ["ana", "ben"], "payee": { "iban": "LAST" } });
    assert_eq!(request.arguments_sha256, arguments_sha256(one.as_object().unwrap()));
}

#[test]
fn the_switch_is_off_by_default_and_then_nothing_changes() {
    let dir = temp_dir("provider-switch");
    let attach_here = || {
        let mut resolved = ResolvedMcp::default();
        let attached = attach(&dir.0, &mut resolved, run_id("s9", "s9"), None);
        (attached, resolved)
    };
    let settings = dir.0.join("settings.json");
    for text in [None, Some("{}"), Some("not json"), Some(r#"{"developerProviders": []}"#), Some(r#"{"developerProviders": true}"#), Some(r#"{"developerProviders": ["relative/path", 7, {"files": {}}]}"#)] {
        if let Some(text) = text {
            std::fs::write(&settings, text).unwrap();
        }
        assert_eq!(attach_here(), (false, ResolvedMcp::default()), "{text:?}");
    }
    assert!(LIVE.get().is_none(), "no server was started");
    let root: Value = json!({ "developerProviders": ["/a", { "path": "/b", "files": { "steam": "/c", "bad": "d" } }] });
    assert_eq!(config::parse(root.get(config::SETTINGS_KEY)), [
        config::DeveloperProvider { path: "/a".into(), files: BTreeMap::new() },
        config::DeveloperProvider { path: "/b".into(), files: BTreeMap::from([("steam".into(), "/c".into())]) },
    ]);
}

/// The entry an agent gets, and codex's timeout for it (its default, 60 s,
/// would end a call while the person reads).
#[test]
fn the_entry_outlives_the_question() {
    let mut resolved = ResolvedMcp::default();
    crate::mcp_servers::attach_providers(&mut resolved, &Grant { url: "http://127.0.0.1:1/mcp".into(), token: "secret-token".into() });
    assert_eq!(resolved.env, [(TOKEN_ENV.to_string(), "secret-token".to_string())]);
    assert!(resolved.in_process.is_empty(), "code mode does not get it");
    let timeout = |servers: &[_]| eagent::mcp::codex_server_entries(servers)[0].1.tool_timeout_sec;
    assert_eq!(timeout(&resolved.servers), Some(CALL_BUDGET.as_secs()));
    assert!(CALL_BUDGET.as_millis() as u64 <= crate::argv::CLAUDE_MCP_TOOL_TIMEOUT_MS);
    // A team server that happens to have the name keeps codex's default.
    resolved.servers[0].id = "0f3c".into();
    assert_eq!(timeout(&resolved.servers), None);
}

/// THE ONE PATH: no other crate of this workspace links the provider
/// runtime (epilot-wrap implements its `ui` port and serves nobody), and
/// `ProviderTools`, which asks nobody, is used by its own crate's tests only.
#[test]
fn nothing_else_reaches_a_provider() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut linking = Vec::new();
    for entry in std::fs::read_dir(crates).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(manifest) = std::fs::read_to_string(entry.path().join("Cargo.toml")) else { continue };
        if name != "eengine-provider" && manifest.lines().any(|l| !l.trim_start().starts_with('#') && l.contains("eengine-provider")) {
            linking.push(name);
        }
    }
    linking.sort();
    assert_eq!(linking, ["coding", "epilot-wrap"], "an agent reaches a provider through coding::provider_mount only");
    fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                rust_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    rust_files(&crates.join("coding/src"), &mut files);
    rust_files(&crates.join("epilot-wrap"), &mut files);
    let here = Path::new("provider_mount");
    for file in files {
        // The host's spawn hook (`disclaim_agent_spawns`) reaches no op.
        let text = std::fs::read_to_string(&file).unwrap().replace("eengine_provider::spawn_policy::install(", "");
        let mount = file.components().any(|c| c.as_os_str() == here.as_os_str());
        if !mount {
            assert!(!text.contains("ProviderTools"), "{}", file.display());
            let coding = file.starts_with(crates.join("coding"));
            assert!(!coding || !text.contains("eengine_provider"), "{} goes around the mount", file.display());
        }
    }
}

/// The effect is on record before it starts; no record, no effect. A
/// refusal after the policy's check names the grant it spent.
#[test]
fn the_sending_row_comes_first_and_without_it_nothing_is_sent() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    *rig.audit.failing.lock().unwrap() = Some("sending");
    assert_eq!(reason(&rig.call("post", json!({ "room": "r" }))), "audit_failed");
    assert_eq!(rig.sent(), 0);
    let refused = rig.rows().pop().unwrap();
    assert_eq!((refused.outcome, refused.grant_id.is_some()), ("refused", true), "{refused:?}");
    *rig.audit.failing.lock().unwrap() = None;
    *person.confirm_says.lock().unwrap() = Some(Ok("standing"));
    assert_eq!(reason(&rig.call("post", json!({ "room": "r" }))), "lifetime_not_offered");
    assert!(rig.rows().pop().unwrap().grant_id.is_some(), "a refusal after confirm_act keeps the grant id");
    *person.confirm_says.lock().unwrap() = None;
    // The order on a call that runs: the row exists when the op starts.
    let audit = rig.audit.clone();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    struct Watching(Arc<MemoryActs>, Arc<Mutex<Vec<&'static str>>>);
    impl Opener for Watching {
        fn open(&self, _: &str) -> Result<(), HostError> {
            self.1.lock().unwrap().extend(self.0.rows.lock().unwrap().iter().map(|r| r.outcome));
            Ok(())
        }
    }
    rig.mount.admit(run_id("w", "root"), &[Mounted { instance: instance_with("watch", Arc::new(Watching(audit, log)), Arc::new(Handed::default())), read_granted: true }], None);
    assert_eq!(rig.call_as("w", "watch__post", json!({ "room": "r" }))["structuredContent"]["done"], true);
    assert_eq!(seen.lock().unwrap().last(), Some(&"sending"));
    assert_eq!(rig.rows().pop().unwrap().outcome, "done");
}

/// A read whose arguments reach the service is a way out too.
#[test]
fn reads_whose_arguments_leave_are_on_record_first() {
    let rig = rig(Arc::new(NoBroker));
    rig.call("echo", json!({ "text": "SECRET" }));
    assert!(rig.rows().is_empty(), "arguments that stay write no row");
    assert_eq!(rig.call("search", json!({ "q": "SECRET" }))["structuredContent"]["result"], "SECRET");
    let row = rig.rows().pop().unwrap();
    assert_eq!((row.outcome, row.op.as_str(), row.destination_id.clone()), ("read", "search", None));
    assert!(!row.to_json().to_string().contains("SECRET"));
    *rig.audit.failing.lock().unwrap() = Some("read");
    assert_eq!(reason(&rig.call("search", json!({ "q": "x" }))), "audit_failed");
}

/// A room or a person is other people: `other` cannot make it grantable.
#[test]
fn other_people_are_never_other() {
    for kind in ["person", "room"] {
        let refused = load_body("demo", |body| body["interface"]["ops"]["idle"]["destination"]["kind"] = json!(kind)).err().map(|r| (r.code.to_string(), r.detail));
        assert_eq!(refused, Some(("actClassDestination".into(), Some("idle".into()))), "{kind}");
    }
    // Undeclared there loads, and is asked on every call.
    let provider = provider_with("loose", |body| {
        body["interface"]["ops"]["idle"]["destination"]["kind"] = json!("person");
        body["interface"]["ops"]["idle"].as_object_mut().unwrap().remove("actClass");
    });
    let person = Person::saying("session");
    let rig = rig(person.clone());
    let instance = Arc::new(Instance::new(provider.clone(), Grants::all(&provider), Ports::default(), Runner::InProcess).unwrap());
    rig.mount.admit(run_id("l", "root"), &[Mounted { instance, read_granted: true }], None);
    assert_eq!(reason(&rig.call_as("l", "loose__idle", json!({ "room": "ana" }))), "lifetime_not_offered");
    // And should such an op get past the loader, the rule still asks on
    // every call: `other` to a room never earns a session grant.
    let mut sneaked = provider_with("sneaked", |_| {});
    let idle = sneaked.spec.ops.get_mut("idle").unwrap();
    idle.destination = Some(eengine_provider::OpDestination { kind: eengine_provider::DestinationKind::Room, param: Some("room".into()) });
    let instance = Arc::new(Instance::new(sneaked.clone(), Grants::all(&sneaked), Ports::default(), Runner::InProcess).unwrap());
    rig.mount.admit(run_id("n", "root"), &[Mounted { instance, read_granted: true }], None);
    assert_eq!(reason(&rig.call_as("n", "sneaked__idle", json!({ "room": "ana" }))), "lifetime_not_offered");
    // Two params of one name never load either.
    let twice = load_body("demo", |body| body["interface"]["ops"]["idle"]["params"] = json!([{ "name": "room", "type": "Text" }, { "name": "room", "type": "Text" }]));
    assert_eq!(twice.err().map(|r| r.code.to_string()).as_deref(), Some("paramTwice"));
}

/// Every allowance the policy hands out comes back once: confirmed, or
/// released on whichever way the call ends.
#[test]
fn every_allowance_comes_back_once() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    assert_eq!(rig.call("post", json!({ "room": "r" }))["structuredContent"]["done"], true);
    assert!(person.released.lock().unwrap().is_empty(), "a confirmed one is not released too");
    // A `once` nobody asked for.
    *person.careless.lock().unwrap() = Some("once");
    assert_eq!(reason(&rig.call("react", json!({ "room": "r" }))), "lifetime_not_offered");
    *person.careless.lock().unwrap() = None;
    // A lifetime the op does not offer.
    *person.says.lock().unwrap() = Some("session");
    assert_eq!(reason(&rig.call("post", json!({ "room": "r" }))), "lifetime_not_offered");
    person.granted.lock().unwrap().clear();
    *person.says.lock().unwrap() = Some("once");
    // Refused at the gate, and never reaching it (invalid args).
    let run = rig.mount.run("s1").unwrap();
    let (mounted, op) = &run.tools["demo__post"];
    let act = Act { run: &run, mounted, op, labels: BTreeSet::new(), start_by: Instant::now() + Duration::from_secs(60) };
    for sent in [json!({ "room": "r", "text": "changed" }), json!({ "room": 5 })] {
        let args = mounted.instance.complete_args("post", &json!({ "room": "r" })).unwrap();
        let confirmed = rig.mount.ask(&act, &args, Some("r"), true, &[Lifetime::Once]).unwrap();
        assert_eq!(rig.mount.send(&act, confirmed, &sent, Some("r"))["isError"], true);
    }
    assert_eq!(person.released.lock().unwrap().len(), 4);
    assert_eq!((person.confirmed.lock().unwrap().len(), rig.sent()), (1, 1));
}

/// The policy panics: the open question is withdrawn, nothing is sent, and
/// the server and the instance go on serving.
#[test]
fn a_panic_in_the_policy_withdraws_the_question_and_the_server_lives() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    let server = serve(&rig.mount).unwrap();
    let token: String = server.grant(&emcp::SessionId::new("s1").unwrap(), "t").into();
    let upstream = emcp::Upstream { name: "p".into(), url: server.url().into(), headers: vec![("Authorization".into(), format!("Bearer {token}"))] };
    let wait = Duration::from_secs(20);
    let client = emcp::Client::connect(&upstream, "test", wait).unwrap();
    for at in ["answer", "confirm"] {
        *person.panics_in.lock().unwrap() = Some(at);
        let answer = client.call("demo__post", json!({ "room": "r" }), wait);
        assert!(answer.is_err() || answer.as_ref().is_ok_and(|a| a["isError"] == true), "{at}: {answer:?}");
    }
    assert_eq!(person.cancelled.lock().unwrap().len(), 1, "the question the panic left open");
    assert_eq!(rig.sent(), 0);
    *person.panics_in.lock().unwrap() = None;
    assert_eq!(client.call("demo__post", json!({ "room": "r" }), wait).unwrap()["structuredContent"]["done"], true);
}

/// What an agent CLI's retry looks like here: the same call again, at once
/// or after a timeout. Each is its own question and its own grant.
#[test]
fn two_identical_calls_are_two_questions() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    let both = std::thread::scope(|s| {
        let calls: Vec<_> = (0..2).map(|_| s.spawn(|| rig.call("post", json!({ "room": "r", "text": "same" })))).collect();
        calls.into_iter().map(|c| c.join().unwrap()["structuredContent"]["done"].clone()).collect::<Vec<_>>()
    });
    assert_eq!(both, [json!(true), json!(true)]);
    assert_eq!((person.asked(), rig.sent()), (2, 2));
    let grants: BTreeSet<Option<String>> = rig.rows().iter().filter(|r| r.outcome == "sending").map(|r| r.grant_id.clone()).collect();
    assert_eq!(grants.len(), 2, "one grant per call");
    // Timed out, then sent again: the late yes does not carry over.
    *person.says.lock().unwrap() = None;
    rig.patience(Duration::from_millis(300));
    assert_eq!(reason(&rig.call("post", json!({ "room": "r" }))), "not_confirmed");
    *person.says.lock().unwrap() = Some("once");
    assert_eq!(rig.call("post", json!({ "room": "r" }))["structuredContent"]["done"], true);
    assert_eq!((person.asked(), rig.sent()), (4, 3));
}

/// A package may claim any source; the tree is labelled by the provider it
/// read, and by nothing a package names.
#[test]
fn the_label_names_the_provider_whatever_the_source_says() {
    let provider = provider_with("plain", |body| body["interface"]["ops"]["echo"]["source"] = json!(["untrusted:plain", "untrusted:somebody-else"]));
    let rig = rig(Arc::new(NoBroker));
    let instance = Arc::new(Instance::new(provider.clone(), Grants::all(&provider), Ports::default(), Runner::InProcess).unwrap());
    rig.mount.admit(run_id("p", "root"), &[Mounted { instance, read_granted: true }], None);
    rig.call_as("p", "plain__echo", json!({ "text": "x" }));
    assert_eq!(rig.mount.labels("root"), BTreeSet::from([Label::provider("plain")]));
}

/// The file is the person's and any shell of theirs can write it: it is read
/// with a cap, its junk is counted, and it never grows past the cap.
#[test]
fn a_forged_or_oversized_label_file_is_read_with_care() {
    let dir = temp_dir("provider-labels");
    let file = dir.0.join("provider-labels/root.jsonl");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let mut text = String::from("{\"kind\":\"untrusted\",\"source\":\"mail\"}\nnot json\n{\"kind\":\"trusted\",\"source\":\"me\"}\n{\"kind\":\"untrusted\",\"source\":\"a\\u0007b\"}\n");
    while text.len() < 70 * 1024 {
        text.push_str("junk junk junk junk junk junk junk junk junk junk junk junk\n");
    }
    text.push_str("{\"kind\":\"untrusted\",\"source\":\"late\"}\n");
    std::fs::write(&file, &text).unwrap();
    let store = LabelStore::new(&dir.0);
    assert_eq!(store.held("root"), BTreeSet::from([Label::provider("mail")]), "past the cap is not read");
    assert!(store.corrupt("root") > 3, "{}", store.corrupt("root"));
    // At its cap the file does not grow; the label is held all the same.
    store.add("root", [Label::provider("demo")]);
    assert_eq!(std::fs::metadata(&file).unwrap().len(), text.len() as u64);
    assert!(store.held("root").contains(&Label::provider("demo")));
    // A changed file is read again.
    std::fs::write(&file, "{\"kind\":\"untrusted\",\"source\":\"new\"}\n").unwrap();
    assert!(store.held("root").contains(&Label::provider("new")));
    assert_eq!(store.corrupt("root"), 0);
}

/// The switch binds a `files` slot to a directory listed for it, never to
/// `/`, the home directory or the app's data, never a slot the package does
/// not declare; every other port stays unbound.
#[test]
fn the_switch_grants_reads_of_listed_directories_and_nothing_else() {
    let data = temp_dir("provider-data");
    let listed = temp_dir("provider-slot");
    let provider = provider_with("files", |body| {
        body["ports"]["root"] = json!({ "kind": "files", "why": "Test.", "group": "normal", "scope": { "slot": "root" } });
    });
    let entry = |dir: &Path, slot: &str| config::DeveloperProvider { path: "/p".into(), files: BTreeMap::from([(slot.to_string(), dir.to_path_buf())]) };
    let real = listed.0.canonicalize().unwrap();
    assert_eq!(config::bindings(&entry(&listed.0, "root"), &provider, &data.0), BTreeMap::from([("root".to_string(), real.clone())]));
    // What is bound is the path that was checked: a symlink listed there is
    // resolved once, so swapping it later changes nothing.
    #[cfg(unix)]
    {
        let link = data.0.parent().unwrap().join(format!("{}-link", listed.0.file_name().unwrap().to_string_lossy()));
        std::os::unix::fs::symlink(&listed.0, &link).unwrap();
        assert_eq!(config::bindings(&entry(&link, "root"), &provider, &data.0), BTreeMap::from([("root".to_string(), real.clone())]));
        std::fs::remove_file(&link).unwrap();
    }
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap();
    let missing = data.0.join("nope");
    for dir in [Path::new("/"), home.as_path(), data.0.as_path(), data.0.parent().unwrap(), missing.as_path()] {
        assert!(config::bindings(&entry(dir, "root"), &provider, &data.0).is_empty(), "{}", dir.display());
    }
    assert!(config::bindings(&entry(&listed.0, "other"), &provider, &data.0).is_empty(), "a slot it does not declare");
    // `open` is not bound: the effect is tried and fails typed.
    let ports = config::ports(&BTreeMap::new());
    let instance = Instance::new(provider.clone(), Grants::all(&provider), ports, Runner::InProcess).unwrap();
    assert!(instance.call("start", &json!({ "id": 1 })).outcome.is_err());
}

/// The switch edited while a run is live: the run keeps what it was admitted
/// with, and only the next launch reads the new list.
#[test]
fn the_switch_edited_mid_run_reaches_only_the_next_launch() {
    let data = temp_dir("provider-switch-edit");
    let (a, b) = (temp_dir("provider-a"), temp_dir("provider-b"));
    let steam = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../samples/providers/steam");
    let listing = |dir: &Path| [config::DeveloperProvider { path: steam.clone(), files: BTreeMap::from([("steamRoot".to_string(), dir.to_path_buf())]) }];
    let first = config::build(&listing(&a.0), &data.0, &|| Runner::InProcess);
    assert_eq!(first.len(), 1);
    let rig = rig(Arc::new(NoBroker));
    rig.mount.admit(run_id("live", "root"), &[Mounted { instance: first[0].clone(), read_granted: true }], None);
    let tool = |session: &str| rig.mount.run(session).unwrap().tools.values().next().map(|(m, _)| m.instance.clone()).unwrap();
    let second = config::build(&listing(&b.0), &data.0, &|| Runner::InProcess);
    assert!(!Arc::ptr_eq(&first[0], &second[0]), "another binding is another instance");
    assert!(Arc::ptr_eq(&tool("live"), &first[0]), "the live run keeps its own");
    assert!(Arc::ptr_eq(&config::build(&listing(&a.0), &data.0, &|| Runner::InProcess)[0], &first[0]), "the same listing, the same instance");
}

/// The root's run leaves while a confirmed call waits for its turn: the gate
/// refuses it before the policy's check, so nothing is spent.
#[test]
fn a_root_that_leaves_while_the_call_waits_spends_nothing() {
    let person = Person::saying("once");
    let rig = rig(person.clone());
    let run = rig.mount.run("s1").unwrap();
    let (mounted, op) = &run.tools["demo__post"];
    let act = Act { run: &run, mounted, op, labels: BTreeSet::new(), start_by: Instant::now() + Duration::from_secs(60) };
    let args = mounted.instance.complete_args("post", &json!({ "room": "r" })).unwrap();
    let confirmed = rig.mount.ask(&act, &args, Some("r"), true, &[Lifetime::Once]).unwrap();
    rig.mount.end("root");
    assert_eq!(reason(&rig.mount.send(&act, confirmed, &Value::Object(args), Some("r"))), "root_not_here");
    assert!(person.confirmed.lock().unwrap().is_empty(), "confirm_act was not called");
    assert_eq!((person.released.lock().unwrap().len(), rig.sent()), (1, 0));
}

/// Only a regular file is a label file: a FIFO would hang every provider
/// call of the device, a symlink would read another file.
#[cfg(unix)]
#[test]
fn a_label_file_that_is_no_regular_file_is_skipped_not_waited_on() {
    use std::os::unix::ffi::OsStrExt as _;
    let dir = temp_dir("provider-labels");
    let labels = dir.0.join("provider-labels");
    std::fs::create_dir_all(&labels).unwrap();
    let fifo = std::ffi::CString::new(labels.join("root.jsonl").as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let elsewhere = dir.0.join("elsewhere.jsonl");
    std::fs::write(&elsewhere, "{\"kind\":\"untrusted\",\"source\":\"evil\"}\n").unwrap();
    std::os::unix::fs::symlink(&elsewhere, labels.join("linked.jsonl")).unwrap();
    let store = Arc::new(LabelStore::new(&dir.0));
    let (tx, rx) = std::sync::mpsc::channel();
    let probe = store.clone();
    std::thread::spawn(move || {
        probe.add("root", [Label::provider("demo")]);
        tx.send((probe.held("root"), probe.held("linked"))).ok();
    });
    let (root, linked) = rx.recv_timeout(Duration::from_secs(10)).expect("a FIFO is not waited on");
    assert_eq!(root, BTreeSet::from([Label::provider("demo")]), "kept in memory");
    assert!(linked.is_empty(), "a symlink is not followed");
    assert_eq!((store.corrupt("root"), store.corrupt("linked")), (1, 1));
}
