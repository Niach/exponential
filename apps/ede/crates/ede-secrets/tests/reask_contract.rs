//! packages/ede/fixtures/secrets-reask.json replayed (#EXP-2791, #EDE-316):
//! after an agent's tree has read outside text, its secret uses are asked
//! again; labels only ever make the policy ask more.

mod policy_common;

use std::collections::BTreeSet;

use ede_secrets::{grants::Lifetime, policy::*, sealed::*};
use policy_common::*;
use serde_json::{json, Value};

const REASK: &str = include_str!("../../../../../packages/ede/fixtures/secrets-reask.json");

fn fx() -> Value {
    serde_json::from_str(REASK).unwrap()
}

fn consumer_of(v: &Value) -> Consumer {
    Consumer::from_channel(v["kind"].as_str().unwrap(), v["id"].as_str(), v["hash"].as_str()).unwrap()
}

fn labels_of(v: &Value) -> BTreeSet<Label> {
    v.as_array().into_iter().flatten().map(|s| Label::untrusted(s.as_str().unwrap())).collect()
}

fn request_of(v: &Value) -> Request {
    Request::parse(v).unwrap()
}

/// Asked under `labels` and approved with `choice`.
fn granted(rig: &mut Rig, consumer: &Consumer, labels: &BTreeSet<Label>, request: Request, choice: Choice, now: Now) -> Allowance {
    let ticket = match rig.policy.decide(consumer, &own(), labels, request, now) { Decision::Ask { ticket } => ticket, other => panic!("an ask: {other:?}") };
    match rig.answer(&ticket, choice, now) {
        Ok(Approval::Granted { allowance, .. }) => allowance,
        other => panic!("a grant: {other:?}"),
    }
}

#[test]
fn the_words_are_the_actions() {
    let w = &fx()["words"];
    assert_eq!(w["fact"].as_str().unwrap(), act_words::FACT);
    assert_eq!(w["readFrom"].as_str().unwrap(), act_words::READ_FROM);
}

#[test]
fn decision_table() {
    let t = t0();
    let cases = fx()["cases"].as_array().unwrap().clone();
    assert_eq!(cases.len(), 14, "the case count is pinned");
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let mut rig = Rig::new();
        let before = Now::new(UnixTime(t.wall.0 - 60), t.tick - 60_000);
        for g in case["grants"].as_array().unwrap() {
            let request = request_of(&g["request"]);
            if g["holder"] == "any_session" {
                rig.always_allow(&request.item.id.0, request.operation, request.destination.kind(), before);
                continue;
            }
            let choice = match g["lifetime"].as_str().unwrap() {
                "session" => Choice::Session,
                "standing" => Choice::Standing,
                other => panic!("{other}"),
            };
            granted(&mut rig, &consumer_of(&g["holder"]), &labels_of(&g["labels"]), request, choice, before);
        }
        rig.walk(before, t);
        let consumer = consumer_of(&case["consumer"]);
        let labels = labels_of(&case["labels"]);
        let e = &case["expected"];
        match (e["decision"].as_str().unwrap(), rig.policy.decide(&consumer, &own(), &labels, request_of(&case["request"]), t)) {
            ("allow", Decision::Allow { grant }) => {
                let lifetime: Lifetime = serde_json::from_value(e["lifetime"].clone()).unwrap();
                assert_eq!(grant.lifetime(), lifetime, "{name}");
                rig.policy.confirm_use(grant, &own(), &labels, t).unwrap_or_else(|r| panic!("{name}: {r}"));
            }
            ("ask", Decision::Ask { ticket }) => {
                let PromptSubject::Use { facts, .. } = &ticket.subject else { panic!() };
                let want: Vec<String> = e["facts"].as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_owned()).collect();
                assert_eq!(facts.sources, want, "{name}");
                assert_eq!(facts.more as u64, e["more"].as_u64().unwrap_or(0), "{name}");
                // The sealed prompt takes it and offers what it did before.
                let shown = ShownPrompt::from_frame(&approve_frame(&ticket, None)).unwrap_or_else(|r| panic!("{name}: {r}")).0;
                assert!(shown.offered().contains(&AnswerChoice::Once), "{name}");
            }
            (want, got) => panic!("{name}: expected {want}, got {got:?}"),
        }
        let line = rig.last();
        for (key, want) in e["log"].as_object().unwrap() {
            assert_eq!(&line[key], want, "{name}: log {key} in {line}");
        }
        ede_secrets::audit::verify(rig.log.lines()).unwrap();
    }
}

#[test]
fn the_second_check_counts_what_was_read_since() {
    let t = t0();
    let s1 = session("s1");
    for c in fx()["confirms"].as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        let mut rig = Rig::new();
        let allowance = if let Some(under) = c.get("approveLabels") {
            granted(&mut rig, &s1, &labels_of(under), login("e1"), Choice::Once, t)
        } else {
            granted(&mut rig, &s1, &labels_of(&c["grantLabels"]), login("e1"), Choice::Session, t);
            match rig.policy.decide(&s1, &own(), &labels_of(&c["decideLabels"]), login("e1"), t) {
                Decision::Allow { grant } => grant,
                other => panic!("{name}: {other:?}"),
            }
        };
        let got = rig.policy.confirm_use(allowance, &own(), &labels_of(&c["confirmLabels"]), t);
        match &c["expected"] {
            Value::Null => assert!(got.is_ok(), "{name}: {got:?}"),
            reason => {
                assert_eq!(json!(got.unwrap_err()), *reason, "{name}");
                assert_eq!(rig.last()["reason"], *reason, "{name}");
            }
        }
    }
}

/// A prompt without facts hashes as it did before this change; one with
/// facts names them, and one that hides or forges them is refused.
#[test]
fn the_fact_line_is_bound_and_checked() {
    let t = t0();
    let mut rig = Rig::new();
    let clean_prompt = rig.ask(&session("s1"), login("e1"), t);
    let frame: Value = serde_json::from_slice(&approve_frame(&clean_prompt, None)).unwrap();
    assert!(frame["prompt"]["subject"].get("facts").is_none(), "no facts, no field: the digest is the old one");
    let Decision::Ask { ticket } = rig.policy.decide(&session("s2"), &own(), &[Label::untrusted("mail\u{2028}wrapper")].into(), login("e1"), t) else { panic!() };
    let shown = ShownPrompt::from_frame(&approve_frame(&ticket, None)).unwrap().0;
    let ShownSubject::Use { facts, .. } = &shown.subject else { panic!() };
    assert!(facts.marked && facts.sources[0].contains("\\u{2028}"));
    let edit = |f: &dyn Fn(&mut Value)| {
        let mut v: Value = serde_json::from_slice(&approve_frame(&ticket, None)).unwrap();
        f(&mut v["prompt"]);
        ShownPrompt::from_frame(&serde_json::to_vec(&v).unwrap())
    };
    // Dropped on the way: the digest no longer matches.
    assert_eq!(edit(&|p| { p["subject"].as_object_mut().unwrap().remove("facts"); }).unwrap_err(), Refusal::Digest);
    // On an app's prompt: never the policy's.
    let reframe = |f: &dyn Fn(&mut Value)| {
        let mut v: Value = serde_json::from_slice(&approve_frame(&ticket, None)).unwrap();
        f(&mut v["prompt"]);
        let s: ShownPrompt = serde_json::from_value(v["prompt"].clone()).unwrap();
        v["prompt"]["digest"] = json!(s.compute_digest());
        ShownPrompt::from_frame(&serde_json::to_vec(&v).unwrap())
    };
    assert!(matches!(reframe(&|p| p["subject"]["consumer"] = json!({"kind": "person"})), Err(Refusal::NotThePolicys(_))));
    assert_eq!(reframe(&|p| p["subject"]["facts"]["sources"] = json!(["mail\u{2028}wrapper"])).unwrap_err(), Refusal::Text("an app it has read"));
    assert_eq!(reframe(&|p| p["subject"]["facts"]["marked"] = json!(false)).unwrap_err(), Refusal::Text("the mark of what it has read"));
}

/// Labels never make the policy ask less: a tree holding any set of them
/// is never allowed where the same tree holding none is asked or denied.
#[test]
fn a_label_never_opens_anything() {
    let t = t0();
    let s1 = session("s1");
    let many: BTreeSet<Label> = ["mail-wrapper", "approved", "person", "any_session", ""].into_iter().map(Label::untrusted).collect();
    for req in [login("e1"), sign("k1"), request("t1", Operation::UseTotp, Destination::Pipe), request("e1", Operation::Reveal, Destination::View)] {
        for granted_first in [false, true] {
            let mut outcomes = Vec::new();
            for labels in [clean(), many.clone()] {
                let mut rig = Rig::new();
                if granted_first && req.operation != Operation::Reveal {
                    granted(&mut rig, &s1, &clean(), req.clone(), Choice::Session, t);
                }
                outcomes.push(match rig.policy.decide(&s1, &own(), &labels, req.clone(), t) {
                    Decision::Allow { .. } => "allow".to_string(),
                    Decision::Ask { .. } => "ask".to_string(),
                    Decision::Deny { reason } => format!("deny {reason}"),
                });
            }
            assert!(!(outcomes[1] == "allow" && outcomes[0] != "allow"), "{:?} {granted_first}: {outcomes:?}", req.operation);
        }
    }
}
