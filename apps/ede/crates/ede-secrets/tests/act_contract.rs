//! packages/ede/fixtures/secrets-act.json replayed (#EXP-2791): the
//! classes, the choices, the decision table for provider actions, the
//! approvals, the second check, the renderer and the composed prompt.

mod policy_common;

use std::collections::BTreeSet;

use ede_secrets::{grants::Lifetime, policy::*, sealed::*};
use policy_common::*;
use serde_json::{json, Value};

pub const ACT_FIXTURE: &str = include_str!("../../../../../packages/ede/fixtures/secrets-act.json");

fn fx() -> Value {
    serde_json::from_str(ACT_FIXTURE).unwrap()
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_owned()).collect()
}

fn consumer_of(v: &Value) -> Result<Consumer, DenyReason> {
    Consumer::from_channel(v["kind"].as_str().unwrap(), v["id"].as_str(), v["hash"].as_str())
}

/// The fixture's request with the case's keys replaced whole.
fn request_json(over: Option<&Value>) -> Value {
    let mut base = fx()["request"].clone();
    if let Some(Value::Object(over)) = over {
        for (k, v) in over {
            base[k] = v.clone();
        }
    }
    base
}

fn act_request(over: Option<&Value>) -> ActRequest {
    ActRequest::parse(&request_json(over)).unwrap()
}

fn labels_of(v: &Value) -> BTreeSet<Label> {
    v.as_array().into_iter().flatten().map(|s| Label::untrusted(s.as_str().unwrap())).collect()
}

fn choice_of(v: &Value) -> Choice {
    serde_json::from_value(v.clone()).unwrap()
}

fn at(t: Now, seconds: i64) -> Now {
    Now::new(UnixTime((t.wall.0 as i64 + seconds) as u64), (t.tick as i64 + seconds * 1000) as u64)
}

fn go(rig: &mut Rig, last: &mut Option<Now>, to: Now) {
    if let Some(from) = *last {
        assert!(to.tick >= from.tick, "the fixture's times go forward");
        rig.walk(from, to);
    }
    *last = Some(to);
}

/// Asks; the decision must be Ask.
fn ask(rig: &mut Rig, consumer: &Consumer, labels: &BTreeSet<Label>, request: ActRequest, now: Now) -> Prompt {
    match rig.policy.decide_act(consumer, labels, request, now) {
        ActDecision::Ask { ticket } => ticket,
        other => panic!("expected ask, got {other:?}"),
    }
}

fn answer(rig: &mut Rig, prompt: &Prompt, choice: Choice, now: Now) -> Result<ActApproval, DenyReason> {
    let proof = rig.seat.answered(prompt, Answer::Use(choice));
    rig.policy.approve_act(prompt.ticket, prompt.digest, choice, proof, now)
}

fn offered(prompt: &Prompt) -> Vec<String> {
    let shown = ShownPrompt::from_frame(&approve_frame(prompt, None)).unwrap_or_else(|r| panic!("the prompt refuses the policy's prompt: {r}")).0;
    shown.offered().into_iter().map(|c| serde_json::to_value(c).unwrap().as_str().unwrap().to_owned()).collect()
}

#[test]
fn the_class_list_is_one() {
    let f = fx();
    let all: Vec<String> = ActClass::ALL.iter().map(|c| c.as_str().to_owned()).collect();
    assert_eq!(all, strs(&f["classes"]["all"]));
    let per: Vec<String> = ActClass::CONFIRM_PER_CALL.iter().map(|c| c.as_str().to_owned()).collect();
    assert_eq!(per, strs(&f["classes"]["confirmPerCall"]));
    assert_eq!(f["setting"]["confirmIrreversiblePerCall"], json!(CONFIRM_IRREVERSIBLE_PER_CALL));
    for c in ActClass::ALL {
        assert_eq!(ActClass::parse(c.as_str()), Some(c));
        assert_eq!(serde_json::to_value(c).unwrap(), json!(c.as_str()));
        for k in TargetKind::ALL {
            assert_eq!(per_call(Some(c), k, true), ActClass::CONFIRM_PER_CALL.contains(&c) || TargetKind::CONFIRM_PER_CALL.contains(&k));
            assert!(!per_call(Some(c), k, false));
            assert!(per_call(None, k, true) && per_call(None, k, false));
        }
    }
    assert_eq!(f["classes"]["undeclared"], "per_call");
    let dests: Vec<String> = TargetKind::CONFIRM_PER_CALL.iter().map(|k| serde_json::to_value(k).unwrap().as_str().unwrap().to_owned()).collect();
    assert_eq!(dests, strs(&f["classes"]["confirmPerCallDestinations"]));
    let kinds: Vec<String> = TargetKind::ALL.iter().map(|k| serde_json::to_value(k).unwrap().as_str().unwrap().to_owned()).collect();
    assert_eq!(kinds, strs(&f["destinationKinds"]));
    let l = &f["limits"];
    assert_eq!((l["arguments"].as_u64().unwrap() as usize, l["argumentShown"].as_u64().unwrap() as usize, l["argumentsShown"].as_u64().unwrap() as usize, l["destinationId"].as_u64().unwrap() as usize, l["facts"].as_u64().unwrap() as usize, l["items"].as_u64().unwrap() as usize), (MAX_ARGS, MAX_ARG_SHOWN, MAX_ARGS_SHOWN, MAX_TARGET_ID, MAX_FACTS, MAX_ITEMS));
}

#[test]
fn the_choices() {
    let f = fx();
    let names = |v: Vec<Choice>| -> Vec<String> { v.into_iter().map(|c| serde_json::to_value(c).unwrap().as_str().unwrap().to_owned()).collect() };
    let all = [Choice::Deny, Choice::Once, Choice::Session, Choice::Standing];
    for (who, session) in [("session", true), ("person", false)] {
        for (which, per, kind) in [("other", false, TargetKind::Room), ("perCall", true, TargetKind::Room), ("none", false, TargetKind::None)] {
            let got = names(all.into_iter().filter(|&c| act_choice_offered(c, session, per, kind)).collect());
            assert_eq!(got, strs(&f["choices"][who][which]), "{who} {which}");
        }
    }
    for never in strs(&f["choices"]["never"]) {
        let c: Choice = serde_json::from_value(json!(never)).unwrap();
        assert!(!act_choice_offered(c, true, false, TargetKind::Room));
    }
}

#[test]
fn the_renderer() {
    for r in fx()["renders"].as_array().unwrap() {
        let got = serde_json::to_value(render_text(r["value"].as_str().unwrap())).unwrap();
        assert_eq!(got, r["expected"], "{}", r["value"]);
        let args = Arguments { values: vec![Argument { name: "text".into(), value: serde_json::from_value(got).unwrap() }], sha256: "a1".repeat(32) };
        let cut = matches!(args.values[0].value, ArgValue::Text { cut: true, .. });
        assert!(arguments_ok(&args, false).is_ok(), "the policy takes what the renderer makes");
        assert_eq!(arguments_ok(&args, true).is_ok(), !cut, "per call, nothing shortened");
    }
    let f = fx();
    for r in f["renderLists"].as_array().unwrap() {
        let items: Vec<&str> = r["items"].as_array().unwrap().iter().map(|i| i.as_str().unwrap()).collect();
        assert_eq!(serde_json::to_value(render_list(&items)).unwrap(), r["expected"]);
    }
    for r in f["renderFields"].as_array().unwrap() {
        let fields: Vec<(&str, &str)> = r["fields"].as_array().unwrap().iter().map(|p| (p[0].as_str().unwrap(), p[1].as_str().unwrap())).collect();
        assert_eq!(serde_json::to_value(render_fields(&fields)).unwrap(), r["expected"]);
    }
}

const REQUIRED: &[&str] = &[
    "a session grant allows its session, to its destination",
    "a session grant does not cover another repository",
    "a room is confirmed per call whatever the class",
    "a person is confirmed per call whatever the class",
    "a session grant does not cover the provider at another hash",
    "a session grant never covers a call confirmed per call",
    "sends_to_people: confirmed per call",
    "pays: confirmed per call",
    "deletes: confirmed per call",
    "no class declared: confirmed per call",
    "no destination: once only",
    "setting off: sends_to_people rides a session grant",
    "labels do not change an allow",
    "labels do not change an ask",
    "an app is refused",
    "an ended session is denied, its grant gone",
    "one argument longer than the prompt shows",
    "a display-unsafe name is shown escaped, never refused",
    "per call: a text that would be shortened is refused, never shown cut",
    "per call: a list of recipients is shown in full",
    "per call: an object shown as kind and size is refused",
    "per call: an attachment stays kind and size",
    "an object with one key twice is malformed",
];

#[test]
fn the_table_is_whole() {
    let f = fx();
    let names: Vec<&str> = f["cases"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), 56, "the case count is pinned");
    for name in REQUIRED {
        assert!(names.contains(name), "missing case: {name}");
    }
    let unique: BTreeSet<&&str> = names.iter().collect();
    assert_eq!(unique.len(), names.len());
}

#[test]
fn decision_table() {
    let f = fx();
    let t = t0();
    for case in f["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let mut rig = Rig::new();
        if case["confirmIrreversiblePerCall"] == json!(false) {
            testing::confirm_irreversible(&mut rig.policy, false);
        }
        let mut last = None;
        for g in case["grants"].as_array().into_iter().flatten() {
            let when = at(t, g["at"].as_i64().unwrap());
            go(&mut rig, &mut last, when);
            let holder = consumer_of(&g["holder"]).unwrap();
            let prompt = ask(&mut rig, &holder, &BTreeSet::new(), act_request(g.get("request")), when);
            let Ok(ActApproval::Granted { allowance, .. }) = answer(&mut rig, &prompt, choice_of(&g["choice"]), when) else { panic!("{name}: a grant") };
            if g["spent"] == true {
                let sha = allowance.request().arguments.sha256.clone();
                rig.policy.confirm_act(allowance, &BTreeSet::new(), &sha, when).unwrap();
            }
        }
        for e in case["events"].as_array().into_iter().flatten() {
            let when = at(t, e["at"].as_i64().unwrap());
            go(&mut rig, &mut last, when);
            let event = match e["event"].as_str().unwrap() {
                "screen_locked" => Event::ScreenLocked,
                "session_ended" => Event::SessionEnded(SessionId(e["session"].as_str().unwrap().into())),
                other => panic!("event {other}"),
            };
            rig.policy.on_event(event, when).unwrap();
        }
        go(&mut rig, &mut last, t);
        let labels = labels_of(&case["labels"]);
        let consumer = consumer_of(&case["consumer"]);
        let request = ActRequest::parse(&request_json(case.get("request")));
        let decision = match (&consumer, request) {
            (Err(reason), _) => {
                rig.policy.deny_unparsed(None, *reason, t);
                ActDecision::Deny { reason: *reason }
            }
            (Ok(c), Err(reason)) => {
                rig.policy.deny_unparsed(Some(c), reason, t);
                ActDecision::Deny { reason }
            }
            (Ok(c), Ok(r)) => rig.policy.decide_act(c, &labels, r, t),
        };
        let expected = &case["expected"];
        match (expected["decision"].as_str().unwrap(), decision) {
            ("allow", ActDecision::Allow { allowance }) => {
                let lifetime: Lifetime = serde_json::from_value(expected["lifetime"].clone()).unwrap();
                assert_eq!(allowance.lifetime(), lifetime, "{name}");
                let sha = allowance.request().arguments.sha256.clone();
                let line_before = rig.last();
                rig.policy.confirm_act(allowance, &labels, &sha, t).unwrap_or_else(|e| panic!("{name}: confirm_act {e}"));
                // Deciding an allow writes no line; the confirm writes it.
                assert_ne!(rig.last(), line_before, "{name}");
            }
            ("ask", ActDecision::Ask { ticket }) => {
                assert_eq!(ticket.compute_digest(), ticket.digest, "{name}");
                let PromptSubject::Act { act, consumer } = &ticket.subject else { panic!("{name}: an action prompt") };
                let got = if case["confirmIrreversiblePerCall"] == json!(false) {
                    // The sealed prompt is built with the shipped setting
                    // and refuses this prompt; the choices are the same rule.
                    [Choice::Deny, Choice::Once, Choice::Session, Choice::Standing].into_iter().filter(|&c| act_choice_offered(c, consumer.session().is_some(), act.per_call, act.destination.kind)).map(|c| serde_json::to_value(c).unwrap().as_str().unwrap().to_owned()).collect()
                } else {
                    offered(&ticket)
                };
                assert_eq!(got, strs(&expected["offered"]), "{name}");
                assert_eq!(json!(act.per_call), expected["perCall"], "{name}");
            }
            ("deny", ActDecision::Deny { reason }) => assert_eq!(json!(reason), expected["reason"], "{name}"),
            (want, got) => panic!("{name}: expected {want}, got {got:?}"),
        }
        let line = rig.last();
        for (key, want) in expected["log"].as_object().unwrap() {
            let got = &line[key];
            match (key.as_str(), want) {
                ("ticket" | "grant", Value::Bool(present)) => assert_eq!(!got.is_null(), *present, "{name}: log {key} in {line}"),
                _ => assert_eq!(got, want, "{name}: log {key} in {line}"),
            }
        }
        ede_secrets::audit::verify(rig.log.lines()).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

#[test]
fn approvals() {
    let t = t0();
    for a in fx()["approvals"].as_array().unwrap() {
        let name = a["name"].as_str().unwrap();
        let mut rig = Rig::new();
        let consumer = consumer_of(&a["consumer"]).unwrap();
        let prompt = ask(&mut rig, &consumer, &BTreeSet::new(), act_request(a.get("request")), t);
        let got = answer(&mut rig, &prompt, choice_of(&a["choice"]), t);
        let e = &a["expected"];
        match got {
            Ok(ActApproval::Granted { grant, allowance }) => {
                let want: Lifetime = serde_json::from_value(e["granted"].clone()).unwrap_or_else(|_| panic!("{name}: got a grant"));
                assert_eq!((grant.lifetime, allowance.lifetime()), (want, want), "{name}");
                assert_eq!(rig.last()["outcome"], "approved", "{name}");
            }
            Ok(ActApproval::Denied) => {
                assert_eq!(e["declined"], true, "{name}");
                assert_eq!(rig.last()["reason"], "person_denied", "{name}");
            }
            Err(reason) => {
                assert_eq!(json!(reason), e["reason"], "{name}");
                assert_eq!(rig.last()["reason"], e["reason"], "{name}");
                assert!(rig.policy.act_grants(t).is_empty(), "{name}: no grant made");
            }
        }
    }
}

#[test]
fn confirms() {
    let t = t0();
    for c in fx()["confirms"].as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        let mut rig = Rig::new();
        let s1 = session("s1");
        let prompt = ask(&mut rig, &s1, &BTreeSet::new(), act_request(c.get("request")), t);
        let Ok(ActApproval::Granted { allowance, .. }) = answer(&mut rig, &prompt, choice_of(&c["choice"]), t) else { panic!("{name}") };
        let got = rig.policy.confirm_act(allowance, &BTreeSet::new(), c["sending"].as_str().unwrap(), t);
        match &c["expected"]["reason"] {
            Value::Null => {
                got.unwrap_or_else(|e| panic!("{name}: {e}"));
                assert_eq!(rig.last()["outcome"], c["expected"]["outcome"], "{name}");
            }
            reason => {
                assert_eq!(json!(got.unwrap_err()), *reason, "{name}");
                assert_eq!(rig.last()["reason"], *reason, "{name}");
            }
        }
    }
}

#[test]
fn the_prompt_says_it_in_our_words() {
    let f = fx();
    let w = &f["words"];
    use act_words as a;
    for (want, got) in [
        (&w["who"]["session"], a::WHO_SESSION),
        (&w["who"]["person"], a::WHO_PERSON),
        (&w["ask"]["session"], a::ASK_SESSION),
        (&w["ask"]["person"], a::ASK_PERSON),
        (&w["labels"]["sessionTitle"], a::SESSION_TITLE),
        (&w["labels"]["app"], a::APP),
        (&w["labels"]["package"], a::PACKAGE),
        (&w["labels"]["hash"], a::HASH),
        (&w["labels"]["action"], a::ACTION),
        (&w["labels"]["actionId"], a::ACTION_ID),
        (&w["labels"]["where"], a::WHERE),
        (&w["labels"]["nowhere"], a::NOWHERE),
        (&w["labels"]["nameSuffix"], a::NAME_SUFFIX),
        (&w["labels"]["idSuffix"], a::ID_SUFFIX),
        (&w["labels"]["readFrom"], a::READ_FROM),
        (&w["labels"]["moreRead"], a::MORE_READ),
        (&w["labels"]["content"], a::CONTENT),
        (&w["labels"]["secret"], a::SECRET),
        (&w["labels"]["list"], a::LIST),
        (&w["marks"]["item"], a::ITEM),
        (&w["labels"]["field"], a::FIELD),
        (&w["labels"]["fieldValue"], a::FIELD_VALUE),
        (&w["marks"]["attachment"], a::ATTACHMENT),
        (&w["classLines"]["other"], a::OTHER),
        (&w["fact"], a::FACT),
        (&w["classLines"]["sends_to_people"], a::SENDS_TO_PEOPLE),
        (&w["classLines"]["pays"], a::PAYS),
        (&w["classLines"]["deletes"], a::DELETES),
        (&w["classLines"]["undeclared"], a::UNDECLARED),
        (&w["scope"]["label"], a::SCOPE_LABEL),
        (&w["unarmed"], a::UNARMED),
        (&w["tooSmall"], a::TOO_SMALL),
        (&w["scope"]["perCall"], a::PER_CALL),
        (&w["scope"]["session"], a::FOR_SESSION),
        (&w["scope"]["noDestination"], a::NO_DESTINATION),
        (&w["marks"]["escaped"], a::SHOWN_AS_CODES),
        (&w["marks"]["cut"], a::SHORTENED),
        (&w["marks"]["noName"], a::NO_NAME),
    ] {
        assert_eq!(want.as_str().unwrap(), got);
    }
    // The session line names the bound it is under.
    assert_eq!(SESSION_TTL, 8 * 60 * 60);
    assert!(a::FOR_SESSION.ends_with("at most 8 hours"));
    for c in ActClass::ALL {
        assert_eq!(class_line(Some(c)), w["classLines"][c.as_str()].as_str().unwrap());
    }

    let p = &f["prompt"];
    let mut rig = Rig::new();
    let consumer = consumer_of(&p["consumer"]).unwrap();
    let prompt = ask(&mut rig, &consumer, &labels_of(&p["labels"]), act_request(Some(&p["request"])), t0());
    let shown = ShownPrompt::from_frame(&approve_frame(&prompt, None)).unwrap().0;
    let view = act_view(&shown).unwrap();
    let e = &p["expected"];
    assert_eq!((view.who.as_str(), view.who_detail.as_str(), view.ask.as_str()), (e["who"].as_str().unwrap(), e["who_detail"].as_str().unwrap(), e["ask"].as_str().unwrap()));
    let lines: Vec<Value> = view.lines.iter().map(|l| json!([l.label, l.value, l.mark])).collect();
    assert_eq!(Value::Array(lines), e["lines"]);
    assert_eq!(view.class_line, e["class_line"].as_str().unwrap());
    assert_eq!(view.fact, e["fact"].as_str().unwrap());
    assert_eq!(view.scope, e["scope"].as_str().unwrap());
    assert_eq!(offered(&prompt), strs(&e["offered"]));
}
