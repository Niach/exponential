//! Every gate on a passing app (tests/apps/konto.express) and on one
//! mutation per rejection, plus determinism and the CLI-facing report.

use eengine_gates::{check_app, smt, AppSpec, HostProfile, Options, Reason, Recorded, Report, ScreenGates, Source, Status};
use serde_json::{json, Value as Json};

const KONTO: &str = include_str!("apps/konto.express");
const SPEC: &str = include_str!("apps/spec.json");
const CHECK_FIXTURE: &str = include_str!("../../../../../packages/eengine/fixtures/express-check.json");

fn profile() -> HostProfile {
    let f: Json = serde_json::from_str(CHECK_FIXTURE).unwrap();
    HostProfile::from_json(&json!({"portKinds": f["portKinds"]})).unwrap()
}

fn opts() -> Options {
    let mut o = Options::new(profile());
    o.spec = Some(AppSpec::from_json(&serde_json::from_str(SPEC).unwrap()).unwrap());
    o.seed = Some(7);
    o
}

fn gates(src: &str, o: &Options) -> Report {
    check_app(&Source::Express(src.to_string()), o, None)
}

fn codes(r: &Report, gate: u8) -> Vec<String> {
    r.gate(gate).reasons.iter().map(|x| x.code.clone()).collect()
}

/// `konto` with `from` replaced (the mutation must apply).
fn mutate(from: &str, to: &str) -> String {
    assert!(KONTO.contains(from), "mutation anchor {from:?}");
    KONTO.replacen(from, to, 1)
}

struct Renderer(Vec<String>);
impl ScreenGates for Renderer {
    fn check(&mut self, template: &str, messages: &[Json]) -> Vec<Reason> {
        self.0.push(template.to_string());
        assert_eq!(messages[0]["version"], "1.0");
        assert!(messages[0]["createSurface"]["components"].as_array().is_some_and(|c| !c.is_empty()));
        Vec::new()
    }
}

#[test]
fn konto_passes_every_gate() {
    let o = opts();
    let r = gates(KONTO, &o);
    for n in 1..=8 {
        assert_eq!(r.gate(n).status, Status::Pass, "gate {n}: {:?}", r.gate(n));
    }
    // without a renderer, gate 9 ran tokens only: skipped, never a pass
    assert_eq!(r.gate(9).status, Status::Skipped);
    assert!(!r.rejected() && !r.passed());
    let mut renderer = Renderer(Vec::new());
    let r = check_app(&Source::Express(KONTO.into()), &o, Some(&mut renderer));
    assert!(r.passed(), "{}", r.to_json());
    assert_eq!(renderer.0, vec!["main".to_string()]);
    assert_eq!(r.checked().len(), 9);
    assert!(r.gate(5).stats["propertyRuns"] > 100 && r.gate(5).stats["exhaustiveRuns"] > 0 && r.gate(5).stats["walkRuns"] > 0);
    assert_eq!(r.gate(7).stats["passed"], 2);
}

#[test]
fn deterministic_and_seed_from_the_hash() {
    let mut o = opts();
    o.seed = None;
    o.emit_screens = true;
    let a = gates(KONTO, &o).to_json();
    let b = gates(KONTO, &o).to_json();
    assert_eq!(a, b);
    assert!(a["seed"].as_u64().unwrap() > 0);
    assert_eq!(a["screens"]["main"][0]["createSurface"]["surfaceId"], "main");
    assert_eq!(a["gates"][0]["gate"], "app:1");
}

#[test]
fn the_package_json_gates_like_its_source() {
    let o = opts();
    let r = gates(KONTO, &o);
    let pkg = r.envelope.clone().unwrap();
    let again = check_app(&Source::Package(pkg), &o, None);
    assert_eq!(r.to_json(), again.to_json());
}

#[test]
fn gate_1_compiles() {
    let o = opts();
    let r = gates(&mutate("record Account {", "record Account"), &o);
    assert_eq!(r.gate(1).status, Status::Fail);
    assert!(r.rejected());
    for n in 2..=9 {
        assert_eq!(r.gate(n).status, Status::Skipped, "gate {n}");
        assert_eq!(r.gate(n).reasons[0].code, "blocked");
    }
    // an envelope refusal is gate 1 too
    let r = check_app(&Source::Package(json!({"format": "exponential-app", "version": 6})), &o, None);
    assert_eq!(codes(&r, 1), vec!["version"]);
}

#[test]
fn gate_2_type_checks() {
    let r = gates(&mutate("set acc.balance = acc.balance + amount", "set acc.balance = name"), &opts());
    assert_eq!(r.gate(2).status, Status::Fail, "{:?}", r.gate(2));
    assert_eq!(r.gate(5).status, Status::Skipped);
    assert_eq!(r.gate(5).reasons[0].detail.as_deref(), Some("gate app:2 failed"));
}

#[test]
fn gate_3_ports_minimal_and_allowed() {
    // declared, never used
    let r = gates(&mutate("record Account", "port seq: seq(next)\nrecord Account"), &opts());
    assert_eq!(codes(&r, 3), vec!["unusedPort"]);
    // a `uses` entry no step calls
    let r = gates(&mutate("action open(name: Text) uses []", "port seq: seq(next)\naction open(name: Text) uses [seq]"), &opts());
    assert!(codes(&r, 3).contains(&"unusedUse".to_string()), "{:?}", r.gate(3));
    // a port kind outside the dataset's allow-list, and an op never called
    let src = mutate(
        "action open(name: Text) uses [] {\n  insert Account { name: name }",
        "port out: test.mail(send, move, account: \"x\")\naction open(name: Text) uses [out] {\n  insert Account { name: name }\n  out.send(to: name, subject: \"hi\")",
    );
    let mut o = opts();
    let r = gates(&src, &o);
    assert_eq!(codes(&r, 3), vec!["unusedOp"], "{:?}", r.gate(3));
    let f: Json = serde_json::from_str(CHECK_FIXTURE).unwrap();
    o.profile = HostProfile::from_json(&json!({"portKinds": f["portKinds"], "allow": {"test.files": "*"}})).unwrap();
    let r = gates(&src, &o);
    assert!(codes(&r, 3).contains(&"kindNotAllowed".to_string()));
}

#[test]
fn gate_4_total() {
    let r = gates(&mutate("set acc.status = closed", "set acc.status = closed\n  call close(acc)"), &opts());
    assert!(codes(&r, 4).contains(&"recursion".to_string()), "{:?} {:?}", r.gate(2), r.gate(4));
    assert_eq!(r.gate(6).status, Status::Skipped);
}

#[test]
fn gate_5_invariants_preserved() {
    // withdraw without the balance guard breaks Account.nonNegative
    let r = gates(&mutate("  require acc.balance >= amount else \"insufficient\"\n", ""), &opts());
    assert_eq!(r.gate(5).status, Status::Fail);
    let reason = &r.gate(5).reasons[0];
    assert_eq!((reason.code.as_str(), reason.path.as_str()), ("invariant", "/actions/withdraw"));
    assert!(reason.detail.as_deref().unwrap().contains("Account.nonNegative"));
    // a transition the lifecycle does not allow
    let src = mutate("action close(", "action reopen(acc: Ref<Account>) uses [] {\n  set acc.status = open\n}\n\naction close(")
        .replace("closeB = Button(", "reopenB = Button(label=\"Reopen\", on={press: Event(\"reopen\")})\ncloseB = Button(");
    let r = gates(&src, &opts());
    assert!(codes(&r, 5).contains(&"transition".to_string()), "{:?}", r.gate(5));
}

#[test]
fn gate_6_requires_and_ensures_hold() {
    let r = gates(&mutate("ensures acc.balance > 0", "ensures acc.balance > 100"), &opts());
    assert_eq!(codes(&r, 6), vec!["ensures"]);
    // a fault `requires` lets through
    let r = gates(&mutate("action close(acc: Ref<Account>)", "action split(acc: Ref<Account>, parts: Int) uses [] {\n  let share = acc.balance / parts\n  require share >= 0\n}\n\naction close(acc: Ref<Account>)"), &opts());
    assert!(codes(&r, 6).contains(&"divisionByZero".to_string()), "{:?}", r.gate(6));
}

#[test]
fn gate_7_package_tests() {
    let r = gates(&mutate("expect acc.balance == 15", "expect acc.balance == 16"), &opts());
    assert_eq!(codes(&r, 7), vec!["testFailed"]);
    assert!(r.gate(7).reasons[0].detail.as_deref().unwrap().contains("acc.balance == 16"));
    let r = gates(&mutate("expect rollback \"require\"", "expect acc.balance == 10"), &opts());
    assert_eq!(codes(&r, 7), vec!["testFailed"]);
    // no tests: a fail unless allowed
    let cut = KONTO.find("test \"deposit adds\"").unwrap();
    let end = KONTO.find("root = ").unwrap();
    let none = format!("{}{}", &KONTO[..cut], &KONTO[end..]);
    assert_eq!(codes(&gates(&none, &opts()), 7), vec!["noTests"]);
    let mut o = opts();
    o.allow_no_tests = true;
    assert_eq!(gates(&none, &o).gate(7).status, Status::Pass);
}

const MAIL: &str = r#"app "mailbox" { name: "Mailbox", version: "1.0.0", requires: ["test.mail"] }
record Mail { subject: Text, sender: Text }
port inbox: test.mail(fetch, account: "Posteingang")
action poll() on schedule("*/10 * * * *") uses [inbox] {
  for m in inbox.fetch(folder: "INBOX", limit: 50) where m.unseen {
    insert Mail { subject: m.subject, sender: m.from }
  }
}
test "stores the unseen" {
  run poll()
  PORT
  expect true
}
"#;

#[test]
fn gate_7_recorded_port_fixtures() {
    let msg = json!([{"id": "1", "from": "a@example.org", "subject": "Rechnung", "unseen": true, "attachments": []}]);
    let mut o = opts();
    o.spec = Some(AppSpec { fields: vec!["Mail.subject".into()], actions: vec!["poll".into()] });
    let with = MAIL.replace("PORT", &format!("port inbox.fetch -> {msg}"));
    let r = gates(&with, &o);
    for n in 1..=9 {
        assert_eq!(r.gate(n).status, Status::Pass, "gate {n}: {:?}", r.gate(n));
    }
    let without = MAIL.replace("PORT", "");
    let r = gates(&without, &o);
    assert_eq!(codes(&r, 7), vec!["noFixture"]);
    o.fixtures = vec![Recorded::from_json(&json!({"port": "test.mail", "op": "fetch", "result": msg})).unwrap()];
    let r = gates(&without, &o);
    assert_eq!(r.gate(7).status, Status::Pass, "{:?}", r.gate(7));
}

#[test]
fn gate_8_function_preserved() {
    let mut o = opts();
    o.spec = Some(AppSpec { fields: vec!["Account.iban".into(), "balance".into()], actions: vec!["transfer".into(), "close".into()] });
    let r = gates(&KONTO.replace("closeB = Button(label=\"Close\", variant=\"ghost\", on={press: Event(\"close\")})", "closeB = Button(label=\"Close\", variant=\"ghost\")"), &o);
    let got: Vec<(String, String)> = r.gate(8).reasons.iter().map(|x| (x.code.clone(), x.path.clone())).collect();
    assert_eq!(
        got,
        vec![
            ("actionMissing".into(), "/spec/actions/0".into()),
            ("actionUnreachable".into(), "/actions/close".into()),
            ("fieldMissing".into(), "/spec/fields/0".into()),
        ]
    );
    o.spec = None;
    assert_eq!(gates(KONTO, &o).gate(8).status, Status::Skipped);
}

#[test]
fn gate_9_tokens() {
    let r = gates(&mutate("balance = Text(text=$/account/balance)", "balance = Text(text=$/account/balance, style={color: \"#ff0000\", padding: 13})"), &opts());
    assert_eq!(r.gate(9).status, Status::Fail);
    assert_eq!(codes(&r, 9), vec!["tokens", "tokens"]);
}

#[test]
fn z3_encoding_of_the_linear_fragment() {
    let r = gates(&mutate("  require acc.balance >= amount else \"insufficient\"\n", ""), &opts());
    let env = r.envelope.unwrap();
    let body = eengine_core::ir::parse_body(&env["body"]).unwrap();
    let inv = body.invariants.iter().find(|i| i.name == "Account.nonNegative").unwrap();
    let eengine_core::ir::InvariantRule::Expr(c) = &inv.rule else { panic!() };
    let ast = c.ast.as_ref().unwrap();
    let q = smt::encode(&body, &body.actions["withdraw"], ast, "Account").unwrap().unwrap();
    assert!(q.starts_with("(set-logic ALL)\n"));
    assert!(q.contains("(declare-const acc_balance_1 Real)"), "{q}");
    assert!(q.contains("(assert (>= acc_balance_1 (to_real 0)))"), "{q}");
    assert!(q.contains("(assert (> amount_"), "{q}");
    assert!(q.contains("(- acc_balance_1 amount_"), "{q}");
    assert!(q.trim_end().ends_with("(check-sat)\n(get-model)".trim_end()));
    // `open` inserts with the default 0: encodable, still a query
    assert!(smt::encode(&body, &body.actions["open"], ast, "Account").unwrap().is_some());
    // a product of two variables is outside the fragment
    let nonlin = eengine_core::cel::parse("balance * balance >= 0").unwrap();
    assert!(smt::encode(&body, &body.actions["deposit"], &nonlin, "Account").is_err());
    assert_eq!(smt::parse_answer("unsat\n"), smt::Answer::Unsat);
    assert!(matches!(smt::parse_answer("sat\n(model\n (define-fun x () Int 1))"), smt::Answer::Sat(m) if m.contains("define-fun x")));
    // without feature z3 the gate notes it and decides on the runs
    let mut o = opts();
    o.z3 = true;
    let r = gates(KONTO, &o);
    let available = !r.gate(5).notes.iter().any(|n| n.code == "z3Unavailable");
    if cfg!(feature = "z3") && available {
        // open, deposit, withdraw and close keep balance >= 0 for every input
        assert_eq!(r.gate(5).stats.get("z3Proven"), Some(&4), "{:?}", r.gate(5));
        assert_eq!(r.gate(5).status, Status::Pass);
        let mut o = opts();
        o.z3 = true;
        o.runs = 0;
        o.walks = 0;
        o.exhaustive_cap = 0;
        let r = gates(&mutate("  require acc.balance >= amount else \"insufficient\"\n", ""), &o);
        assert_eq!(codes(&r, 5), vec!["z3Counterexample"], "{:?}", r.gate(5));
        assert_eq!(r.gate(5).reasons[0].path, "/actions/withdraw");
    } else if cfg!(feature = "z3") {
        eprintln!("z3 not on PATH: the proof half of this test did not run");
    } else {
        assert!(r.gate(5).notes.iter().any(|n| n.code == "z3Unavailable"));
        assert_eq!(r.gate(5).status, Status::Pass);
    }
}

#[test]
fn gate_7_reads_the_converters_test_form() {
    // #VAPP-315's 6 -> 7 converter writes {given: {state}, run: {origin, now, rand, device}, expect: {records, effects}}
    let o = opts();
    let mut pkg = gates(KONTO, &o).envelope.unwrap();
    let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let row = json!({"id": id, "name": "Ada", "balance": "10", "status": "open"});
    let run = |amount: &str| json!({"action": "withdraw", "args": {"acc": id, "amount": amount}, "origin": "gesture", "now": "2026-01-01T00:00:00.000Z", "rand": "00".repeat(32), "device": "test"});
    pkg["body"]["tests"] = json!([
        {"name": "withdraw", "given": {"state": {"Account": [row]}}, "run": run("4"), "expect": {"outcome": "committed", "records": {"Account": [{"balance": "6"}]}}},
        {"name": "overdraft", "given": {"state": {"Account": [row]}}, "run": run("40"), "expect": {"outcome": "rolledBack", "code": "require", "message": "insufficient"}},
        {"name": "wrong", "given": {"state": {"Account": [row]}}, "run": run("4"), "expect": {"outcome": "committed", "records": {"Account": [{"balance": "7"}]}, "effects": [{"port": "ui", "op": "toast"}]}}
    ]);
    let r = check_app(&Source::Package(pkg), &o, None);
    assert_eq!(r.gate(7).stats["passed"], 2, "{:?}", r.gate(7));
    let reason = &r.gate(7).reasons[0];
    assert_eq!((reason.code.as_str(), reason.path.as_str()), ("testFailed", "/tests/2"));
    assert!(reason.detail.as_deref().unwrap().contains("records.Account differ"));
}
