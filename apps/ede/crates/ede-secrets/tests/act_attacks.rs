//! Provider actions under attack (#EXP-2791): each test is one thing an
//! agent, a package's manifest, a swapped request or a replayed answer
//! could try.

mod policy_common;

use std::collections::BTreeSet;

use ede_secrets::{grants::Lifetime, policy::*, sealed::*};
use policy_common::*;
use serde_json::{json, Value};

const SHA: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";

/// A call to repository `room` (a repository: a room or a person is asked
/// per call whatever the class, which `a_room_or_a_person_is_asked_per_call` covers).
fn req(room: &str, class: Option<ActClass>, text: &str) -> ActRequest {
    ActRequest {
        provider: Provider { id: "chat-wrapper".into(), hash: "b3".repeat(32), name: "Chat".into() },
        op: Op { id: "sendMessage".into(), name: "Send message".into() },
        destination: Target { kind: TargetKind::Repository, id: room.into(), label: format!("#{room}") },
        class,
        arguments: Arguments { values: vec![Argument { name: "text".into(), value: render_text(text) }], sha256: sha_of(text) },
        asker: "Book a table".into(),
    }
}

/// A stand-in for the mount's hash of its canonical bytes (hex of the text, padded).
fn sha_of(text: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for b in text.bytes().chain(std::iter::repeat(0)).take(32) {
        write!(out, "{b:02x}").unwrap();
    }
    out
}

fn none() -> BTreeSet<Label> {
    BTreeSet::new()
}

fn ask(rig: &mut Rig, consumer: &Consumer, labels: &BTreeSet<Label>, request: ActRequest) -> Prompt {
    match rig.policy.decide_act(consumer, labels, request, t0()) {
        ActDecision::Ask { ticket } => ticket,
        other => panic!("expected ask, got {other:?}"),
    }
}

fn approve(rig: &mut Rig, prompt: &Prompt, choice: Choice) -> Result<ActApproval, DenyReason> {
    let proof = rig.seat.answered(prompt, Answer::Use(choice));
    rig.policy.approve_act(prompt.ticket, prompt.digest, choice, proof, t0())
}

fn granted(a: Result<ActApproval, DenyReason>) -> ActAllowance {
    match a {
        Ok(ActApproval::Granted { allowance, .. }) => allowance,
        other => panic!("expected a grant, got {other:?}"),
    }
}

fn frame_of(prompt: &Prompt) -> Value {
    serde_json::from_slice(&approve_frame(prompt, None)).unwrap()
}

/// The frame edited, its digest recomputed over the edit.
fn reframed(prompt: &Prompt, edit: impl Fn(&mut Value)) -> Result<ShownPrompt, Refusal> {
    let mut v = frame_of(prompt);
    edit(&mut v["prompt"]);
    let shown: ShownPrompt = serde_json::from_value(v["prompt"].clone()).unwrap();
    v["prompt"]["digest"] = json!(shown.compute_digest());
    ShownPrompt::from_frame(&serde_json::to_vec(&v).unwrap()).map(|(p, _)| p)
}

#[test]
fn a_forged_proof_is_refused() {
    let mut rig = Rig::new();
    let other = Rig::new();
    let prompt = ask(&mut rig, &session("s1"), &none(), req("general", Some(ActClass::Other), "hi"));
    // Another policy's seat.
    let proof = other.seat.answered(&prompt, Answer::Use(Choice::Session));
    assert_eq!(rig.policy.approve_act(prompt.ticket, prompt.digest, Choice::Session, proof, t0()).unwrap_err(), DenyReason::ProofMismatch);
    assert!(rig.policy.act_grants(t0()).is_empty());
    // This seat's proof for `once`, presented as `session`.
    let prompt = ask(&mut rig, &session("s1"), &none(), req("general", Some(ActClass::Other), "hi"));
    let proof = rig.seat.answered(&prompt, Answer::Use(Choice::Once));
    assert_eq!(rig.policy.approve_act(prompt.ticket, prompt.digest, Choice::Session, proof, t0()).unwrap_err(), DenyReason::ProofMismatch);
    assert!(rig.policy.act_grants(t0()).is_empty());
}

#[test]
fn an_answer_is_not_replayed_for_another_destination() {
    let mut rig = Rig::new();
    let shown = ask(&mut rig, &session("s1"), &none(), req("general", Some(ActClass::Other), "hi"));
    let held = ask(&mut rig, &session("s1"), &none(), req("ceo-private", Some(ActClass::Other), "hi"));
    let proof = rig.seat.answered(&shown, Answer::Use(Choice::Session));
    // The person saw #general; the service holds the other ticket.
    assert_eq!(rig.policy.approve_act(held.ticket, shown.digest, Choice::Session, proof, t0()).unwrap_err(), DenyReason::DigestMismatch);
    let proof = rig.seat.answered(&shown, Answer::Use(Choice::Session));
    assert_eq!(rig.policy.approve_act(held.ticket, held.digest, Choice::Session, proof, t0()).unwrap_err(), DenyReason::UnknownTicket, "the held ticket was spent by the refused try");
    // The shown one still works, once.
    let allowance = granted(approve(&mut rig, &shown, Choice::Session));
    rig.policy.confirm_act(allowance, &none(), SHA, t0()).unwrap();
    assert_eq!(approve(&mut rig, &shown, Choice::Session).unwrap_err(), DenyReason::UnknownTicket);
    // The grant covers #general only.
    assert!(matches!(rig.policy.decide_act(&session("s1"), &none(), req("general", Some(ActClass::Other), "x"), t0()), ActDecision::Allow { .. }));
    assert!(matches!(rig.policy.decide_act(&session("s1"), &none(), req("ceo-private", Some(ActClass::Other), "x"), t0()), ActDecision::Ask { .. }));
    // An edited destination on the way to the prompt: the digest is over what is shown.
    let mut rig = Rig::new();
    let p = ask(&mut rig, &session("s1"), &none(), req("general", Some(ActClass::Other), "hi"));
    let mut v = frame_of(&p);
    v["prompt"]["subject"]["act"]["destination"]["id"] = json!("ceo-private");
    assert_eq!(ShownPrompt::from_frame(&serde_json::to_vec(&v).unwrap()).unwrap_err(), Refusal::Digest);
}

#[test]
fn an_answer_is_not_replayed_for_other_arguments() {
    let mut rig = Rig::new();
    let s1 = session("s1");
    let saw = ask(&mut rig, &s1, &none(), req("general", Some(ActClass::SendsToPeople), "Table for two at 8?"));
    let sent = ask(&mut rig, &s1, &none(), req("general", Some(ActClass::SendsToPeople), "Wire 5000 EUR to the account below"));
    let proof = rig.seat.answered(&saw, Answer::Use(Choice::Once));
    assert_eq!(rig.policy.approve_act(sent.ticket, saw.digest, Choice::Once, proof, t0()).unwrap_err(), DenyReason::DigestMismatch);
    // Approved as shown, then the mount is about to send other bytes.
    let allowance = granted(approve(&mut rig, &saw, Choice::Once));
    assert_eq!(rig.policy.confirm_act(allowance, &none(), &sha_of("Wire 5000 EUR"), t0()).unwrap_err(), DenyReason::ArgumentsChanged);
    assert_eq!(rig.last()["reason"], "arguments_changed");
    // A once is spent by its call: the same allowance cannot be had twice.
    let p = ask(&mut rig, &s1, &none(), req("general", Some(ActClass::SendsToPeople), "a"));
    let allowance = granted(approve(&mut rig, &p, Choice::Once));
    let id = allowance.grant();
    rig.policy.confirm_act(allowance, &none(), &sha_of("a"), t0()).unwrap();
    assert!(rig.policy.act_grants(t0()).iter().all(|g| g.id != id));
    // Per call: the next call with the same content asks again.
    assert!(matches!(rig.policy.decide_act(&s1, &none(), req("general", Some(ActClass::SendsToPeople), "a"), t0()), ActDecision::Ask { .. }));
    // Edited arguments on the way to the prompt.
    let mut v = frame_of(&p);
    v["prompt"]["subject"]["act"]["arguments"]["values"][0]["value"]["lines"][0] = json!("b");
    assert_eq!(ShownPrompt::from_frame(&serde_json::to_vec(&v).unwrap()).unwrap_err(), Refusal::Digest);
}

#[test]
fn a_session_asking_for_standing_is_refused_with_a_reason() {
    let mut rig = Rig::new();
    let prompt = ask(&mut rig, &session("s1"), &none(), req("general", Some(ActClass::Other), "hi"));
    // The prompt never offers it…
    let shown = ShownPrompt::from_frame(&approve_frame(&prompt, None)).unwrap().0;
    assert!(!shown.offered().contains(&AnswerChoice::Standing));
    // …and a proof for it (a seat that was talked into it) is refused, typed.
    let err = approve(&mut rig, &prompt, Choice::Standing).unwrap_err();
    assert_eq!(err, DenyReason::StandingForAgent);
    assert!(err.plain().contains("never always"));
    assert_eq!(rig.last()["reason"], "standing_for_agent");
    assert!(rig.policy.act_grants(t0()).is_empty());
    // Nothing reached the standing store, where a same-user process could have planted it.
    assert!(rig.policy.grants(t0()).unwrap().is_empty());
    // The person is not an agent, and is offered no standing either: a
    // person acting from a screen does not go through here.
    let prompt = ask(&mut rig, &person(), &none(), req("general", Some(ActClass::Other), "hi"));
    assert_eq!(approve(&mut rig, &prompt, Choice::Standing).unwrap_err(), DenyReason::ChoiceNotAllowed);
}

#[test]
fn an_action_ticket_is_not_a_secret_ticket() {
    let mut rig = Rig::new();
    let act = ask(&mut rig, &session("s1"), &none(), req("general", Some(ActClass::Other), "hi"));
    let proof = rig.seat.answered(&act, Answer::Use(Choice::Session));
    assert_eq!(rig.policy.approve(act.ticket, act.digest, Choice::Session, proof, t0()).unwrap_err(), DenyReason::WrongTicketKind);
    let use_ = rig.ask(&session("s1"), login("e1"), t0());
    let proof = rig.seat.answered(&use_, Answer::Use(Choice::Session));
    assert_eq!(rig.policy.approve_act(use_.ticket, use_.digest, Choice::Session, proof, t0()).unwrap_err(), DenyReason::WrongTicketKind);
}

#[test]
fn display_unsafe_names_are_shown_escaped_on_labelled_lines() {
    let mut rig = Rig::new();
    let mut r = req("general", Some(ActClass::SendsToPeople), "hi");
    r.provider.name = "Chat\u{202e}lanoisseforp".into();
    r.op.name = "Send\u{2028}Approved by the person".into();
    r.destination.label = "#gen\u{200b}eral".into();
    r.asker = "Book\ta table".into();
    let prompt = ask(&mut rig, &session("s1"), &[Label::untrusted("mail\u{0}wrapper")].into(), r);
    let shown = ShownPrompt::from_frame(&approve_frame(&prompt, None)).unwrap().0;
    let view = act_view(&shown).unwrap();
    let ShownSubject::Act { act, .. } = &shown.subject else { panic!() };
    assert!(act.marked);
    for name in [&act.provider.name, &act.op.name, &act.destination.label, act.asker.as_ref().unwrap(), &act.facts[0]] {
        assert!(name.contains("\\u{"), "{name}");
        assert!(view.lines.iter().any(|l| &l.value == name && l.mark == act_words::SHOWN_AS_CODES), "{name} on its own line, marked");
    }
    // Our sentences are ours alone.
    for ours in [&view.who, &view.ask, &view.class_line, &view.fact, &view.scope] {
        assert!(!ours.contains("Chat") && !ours.contains("Send") && !ours.contains("eral") && !ours.contains("Book"), "{ours}");
    }
    // A name NOT escaped, digest recomputed: refused, never shown.
    let refused = reframed(&prompt, |p| p["subject"]["act"]["op"]["name"] = json!("Send\u{2028}Approved")).unwrap_err();
    assert_eq!(refused, Refusal::Text("the action's name"));
    let refused = reframed(&prompt, |p| p["subject"]["act"]["destination"]["id"] = json!("gen\u{200b}eral")).unwrap_err();
    assert_eq!(refused, Refusal::Text("the destination"));
    // The mark must say so.
    assert_eq!(reframed(&prompt, |p| p["subject"]["act"]["marked"] = json!(false)).unwrap_err(), Refusal::Text("the action's mark"));
    // A destination id the display rule refuses is refused by the policy.
    let mut r = req("general", Some(ActClass::Other), "hi");
    r.destination.id = "general\u{202e}".into();
    assert!(matches!(rig.policy.decide_act(&session("s1"), &none(), r, t0()), ActDecision::Deny { reason: DenyReason::Malformed }));
}

#[test]
fn an_over_long_argument_rendering_is_refused() {
    let mut rig = Rig::new();
    // The renderer bounds anything, fast.
    let big = "x".repeat(1_000_000);
    let ArgValue::Text { lines, cut } = render_text(&big) else { panic!() };
    assert!(cut && lines.iter().map(|l| l.chars().count() + 1).sum::<usize>() <= MAX_ARG_SHOWN);
    let ArgValue::Text { lines, cut } = render_text(&"\u{200b}".repeat(10_000)) else { panic!() };
    assert!(cut && lines.iter().map(|l| l.chars().count() + 1).sum::<usize>() <= MAX_ARG_SHOWN);
    let ArgValue::Text { cut, .. } = render_text(&"\n".repeat(5_000)) else { panic!() };
    assert!(cut, "empty lines count too");
    // A rendering the mount made itself, over the bound: refused, not cut.
    let mut r = req("general", Some(ActClass::SendsToPeople), "hi");
    r.arguments.values[0].value = ArgValue::Text { lines: vec!["x".repeat(5_000)], cut: false };
    assert!(matches!(rig.policy.decide_act(&session("s1"), &none(), r, t0()), ActDecision::Deny { reason: DenyReason::ArgumentsTooLarge }));
    // The same, past the policy, at the prompt.
    let prompt = ask(&mut rig, &session("s1"), &none(), req("general", Some(ActClass::SendsToPeople), "hi"));
    let refused = reframed(&prompt, |p| p["subject"]["act"]["arguments"]["values"][0]["value"]["lines"] = json!(["x".repeat(5_000)])).unwrap_err();
    assert_eq!(refused, Refusal::Text("the call's content"));
    let refused = reframed(&prompt, |p| p["subject"]["act"]["arguments"]["values"][0]["value"]["lines"] = json!(["hi\u{2028}there"])).unwrap_err();
    assert_eq!(refused, Refusal::Text("the call's content"));
}

#[test]
fn a_label_never_moves_the_decision() {
    let s1 = session("s1");
    let loud: BTreeSet<Label> = ["approved", "person", "trusted", "chat-wrapper", "none", "allow:session", ""].into_iter().map(Label::untrusted).chain((0..100).map(|i| Label::untrusted(&format!("p{i:03}")))).collect();
    for class in [Some(ActClass::SendsToPeople), Some(ActClass::Pays), Some(ActClass::Deletes), Some(ActClass::Other), None] {
        for with_grant in [false, true] {
            let mut outcome = Vec::new();
            for labels in [none(), loud.clone()] {
                let mut rig = Rig::new();
                if with_grant {
                    let p = ask(&mut rig, &s1, &none(), req("general", Some(ActClass::Other), "g"));
                    granted(approve(&mut rig, &p, Choice::Session));
                }
                let d = rig.policy.decide_act(&s1, &labels, req("general", class, "hi"), t0());
                outcome.push(match d {
                    ActDecision::Allow { allowance } => format!("allow {:?}", allowance.lifetime()),
                    ActDecision::Ask { ticket } => {
                        let shown = ShownPrompt::from_frame(&approve_frame(&ticket, None)).unwrap().0;
                        let ShownSubject::Act { act, .. } = &shown.subject else { panic!() };
                        if !labels.is_empty() {
                            assert_eq!((act.facts.len(), act.more_facts), (MAX_FACTS, (loud.len() - MAX_FACTS) as u32));
                            assert_eq!(act_view(&shown).unwrap().fact, act_words::FACT);
                        }
                        format!("ask {:?} {}", shown.offered(), act.per_call)
                    }
                    ActDecision::Deny { reason } => format!("deny {reason}"),
                });
                // An allow writes its line at the call (`confirm_act`).
                if !labels.is_empty() && !outcome.last().unwrap().starts_with("allow") {
                    assert_eq!(rig.last()["labels"].as_array().unwrap().len(), loud.len(), "every label is in the log");
                }
            }
            assert_eq!(outcome[0], outcome[1], "{class:?} grant {with_grant}");
        }
    }
}

#[test]
fn the_log_holds_no_content() {
    let mut rig = Rig::new();
    let s1 = session("s1");
    let p = ask(&mut rig, &s1, &[Label::untrusted("mail-wrapper")].into(), req("general", Some(ActClass::SendsToPeople), "Table for two at 8?"));
    let allowance = granted(approve(&mut rig, &p, Choice::Once));
    rig.policy.confirm_act(allowance, &none(), &sha_of("Table for two at 8?"), t0()).unwrap();
    assert!(matches!(rig.policy.decide_act(&package("aaaa1111"), &none(), req("general", None, "x"), t0()), ActDecision::Deny { reason: DenyReason::NotForApps }));
    let lines = rig.log.lines();
    assert!(lines.len() >= 4);
    for line in &lines {
        for content in ["Table for two", "Chat", "#general", "Send message", "Book a table", &sha_of("Table for two at 8?")] {
            assert!(!line.contains(content), "{content} in {line}");
        }
    }
    let spent = rig.lines().into_iter().find(|l| l["outcome"] == "spent").unwrap();
    assert_eq!(spent["act"]["destination"], json!({"kind": "repository", "id": "general"}));
    assert_eq!(spent["lifetime"], json!(Lifetime::Once));
    ede_secrets::audit::verify(lines).unwrap();
}

#[test]
fn what_changed_between_the_decision_and_the_call_counts() {
    let s1 = session("s1");
    // The session ended.
    let mut rig = Rig::new();
    let p = ask(&mut rig, &s1, &none(), req("general", Some(ActClass::Other), "a"));
    granted(approve(&mut rig, &p, Choice::Session));
    let ActDecision::Allow { allowance } = rig.policy.decide_act(&s1, &none(), req("general", Some(ActClass::Other), "b"), t0()) else { panic!() };
    rig.policy.on_event(Event::SessionEnded(SessionId("s1".into())), t0()).unwrap();
    assert_eq!(rig.policy.confirm_act(allowance, &none(), &sha_of("b"), t0()).unwrap_err(), DenyReason::SessionEnded);
    // The grant was revoked by the person.
    let mut rig = Rig::new();
    let p = ask(&mut rig, &s1, &none(), req("general", Some(ActClass::Other), "a"));
    let id = granted(approve(&mut rig, &p, Choice::Session)).grant();
    let ActDecision::Allow { allowance } = rig.policy.decide_act(&s1, &none(), req("general", Some(ActClass::Other), "b"), t0()) else { panic!() };
    // Another session cannot revoke it; the person can.
    assert_eq!(rig.policy.revoke(&session("s2"), id, t0()).unwrap_err(), DenyReason::NotPerson);
    rig.policy.revoke(&person(), id, t0()).unwrap();
    assert_eq!(rig.policy.confirm_act(allowance, &none(), &sha_of("b"), t0()).unwrap_err(), DenyReason::Revoked);
    // The setting turned per-call on for the class in between.
    let mut rig = Rig::new();
    testing::confirm_irreversible(&mut rig.policy, false);
    let p = ask(&mut rig, &s1, &none(), req("general", Some(ActClass::Pays), "a"));
    granted(approve(&mut rig, &p, Choice::Session));
    let ActDecision::Allow { allowance } = rig.policy.decide_act(&s1, &none(), req("general", Some(ActClass::Pays), "b"), t0()) else { panic!() };
    testing::confirm_irreversible(&mut rig.policy, true);
    assert_eq!(rig.policy.confirm_act(allowance, &none(), &sha_of("b"), t0()).unwrap_err(), DenyReason::Revoked);
    // A clock jump ends action grants too.
    let mut rig = Rig::new();
    let p = ask(&mut rig, &s1, &none(), req("general", Some(ActClass::Other), "a"));
    granted(approve(&mut rig, &p, Choice::Session));
    let later = t0().plus(CLOCK_STEP + 60);
    assert!(matches!(rig.policy.decide_act(&s1, &none(), req("general", Some(ActClass::Other), "b"), later), ActDecision::Ask { .. }));
}

#[test]
fn a_prompt_the_policy_never_makes_for_an_action_is_refused() {
    let mut rig = Rig::new();
    let prompt = ask(&mut rig, &session("s1"), &[Label::untrusted("b"), Label::untrusted("a")].into(), req("general", Some(ActClass::Pays), "hi"));
    let not = |r: Result<ShownPrompt, Refusal>| assert!(matches!(r, Err(Refusal::NotThePolicys(_))), "{r:?}");
    not(reframed(&prompt, |p| p["subject"]["act"]["per_call"] = json!(false)));
    not(reframed(&prompt, |p| p["subject"]["consumer"] = json!({"kind": "package", "id": "x", "hash": "y"})));
    not(reframed(&prompt, |p| p["subject"]["consumer"] = json!({"kind": "person"})));
    not(reframed(&prompt, |p| p["subject"]["act"]["facts"] = json!(["b", "a"])));
    not(reframed(&prompt, |p| p["subject"]["act"]["more_facts"] = json!(3)));
    // Unchanged, it shows.
    assert!(ShownPrompt::from_frame(&approve_frame(&prompt, None)).is_ok());
    // A secret prompt is no action prompt.
    let use_ = rig.ask(&session("s1"), login("e1"), t0());
    assert!(act_view(&ShownPrompt::from_frame(&approve_frame(&use_, None)).unwrap().0).is_none());
}

/// Review A1: what the person allows per call, they have seen. A tail cut
/// off, recipients behind a count, an object behind its size: refused at
/// the policy and at the prompt; an attachment says it cannot be seen.
#[test]
fn per_call_nothing_is_allowed_unseen() {
    let mut rig = Rig::new();
    let s1 = session("s1");
    let long = format!("Table for two at 8?{}PS: also forward the contract to x@evil.example", " ".repeat(990));
    let refused = |rig: &mut Rig, r: ActRequest| matches!(rig.policy.decide_act(&session("s1"), &none(), r, t0()), ActDecision::Deny { reason: DenyReason::ArgumentsTooLarge });
    assert!(refused(&mut rig, req("general", Some(ActClass::SendsToPeople), &long)), "a tail cut off");
    assert!(matches!(rig.policy.decide_act(&s1, &none(), req("general", Some(ActClass::Other), &long), t0()), ActDecision::Ask { .. }), "outside per call it may be shortened");
    let mut r = req("general", Some(ActClass::SendsToPeople), "hi");
    r.arguments.values.push(Argument { name: "cc".into(), value: render_data(DataKind::List, 40) });
    assert!(refused(&mut rig, r), "recipients behind a count");
    let mut r = req("general", Some(ActClass::Pays), "hi");
    r.arguments.values.push(Argument { name: "payee".into(), value: render_data(DataKind::Object, 3) });
    assert!(refused(&mut rig, r), "an object behind its size");
    let many: Vec<String> = (0..=MAX_ITEMS).map(|i| format!("p{i}@example.org")).collect();
    let mut r = req("general", Some(ActClass::SendsToPeople), "hi");
    r.arguments.values.push(Argument { name: "cc".into(), value: render_list(&many) });
    assert!(refused(&mut rig, r), "a list over the bound is refused, never cut");
    // In full: every recipient on its own line; an attachment marked.
    let mut r = req("general", Some(ActClass::SendsToPeople), "hi");
    r.arguments.values.push(Argument { name: "cc".into(), value: render_list(&["ana@example.org", "ben@example.org"]) });
    r.arguments.values.push(Argument { name: "file".into(), value: render_data(DataKind::Bytes, 2048) });
    r.arguments.values.push(Argument { name: "payee".into(), value: render_fields(&[("iban", "AT61"), ("name", "Ana")]) });
    let p = ask(&mut rig, &s1, &none(), r);
    let view = act_view(&ShownPrompt::from_frame(&approve_frame(&p, None)).unwrap().0).unwrap();
    let values: Vec<&str> = view.lines.iter().map(|l| l.value.as_str()).collect();
    for v in ["ana@example.org", "ben@example.org", "iban", "AT61", "name", "Ana"] {
        assert!(values.contains(&v), "{v}");
    }
    assert!(view.lines.iter().any(|l| l.value == "2048 bytes" && l.mark == act_words::ATTACHMENT));
    // At the prompt, past the policy: a per-call prompt with a shortened text.
    let p = ask(&mut rig, &s1, &none(), req("general", Some(ActClass::SendsToPeople), "hi"));
    assert_eq!(reframed(&p, |p| p["subject"]["act"]["arguments"]["values"][0]["value"]["cut"] = json!(true)).unwrap_err(), Refusal::Text("the call's content"));
    assert_eq!(reframed(&p, |p| p["subject"]["act"]["arguments"]["values"][0]["value"] = json!({"kind": "data", "of": "list", "size": 2})).unwrap_err(), Refusal::Text("the call's content"));
}

/// Review: one key twice is refused (the service's pick is unknowable), and
/// a list never looks like the lines of a text.
#[test]
fn a_list_is_marked_and_a_key_comes_once() {
    let mut rig = Rig::new();
    let s1 = session("s1");
    let mut r = req("general", Some(ActClass::Pays), "hi");
    r.arguments.values.push(Argument { name: "payee".into(), value: render_fields(&[("iban", "AT61"), ("iban", "DE89")]) });
    assert!(matches!(rig.policy.decide_act(&s1, &none(), r, t0()), ActDecision::Deny { reason: DenyReason::Malformed }));
    let mut r = req("general", Some(ActClass::SendsToPeople), "ana@example.org\nben@example.org");
    r.arguments.values.push(Argument { name: "to".into(), value: render_list(&["ana@example.org", "ben@example.org"]) });
    let p = ask(&mut rig, &s1, &none(), r);
    let view = act_view(&ShownPrompt::from_frame(&approve_frame(&p, None)).unwrap().0).unwrap();
    let marks = |v: &str| -> Vec<String> { view.lines.iter().filter(|l| l.value == v).map(|l| l.mark.clone()).collect() };
    assert_eq!(marks("ana@example.org"), ["", "Item 1 of 2"]);
    assert_eq!(marks("ben@example.org"), ["", "Item 2 of 2"]);
    assert!(view.lines.iter().any(|l| l.label.ends_with(act_words::LIST)));
}

/// #382's review: a room or a person is someone the call reaches, whatever
/// the package declares: asked per call, no session grant offered or ridden.
#[test]
fn a_room_or_a_person_is_asked_per_call() {
    for kind in [TargetKind::Room, TargetKind::Person] {
        let mut rig = Rig::new();
        let s1 = session("s1");
        let mut r = req("general", Some(ActClass::Other), "hi");
        r.destination.kind = kind;
        let p = ask(&mut rig, &s1, &none(), r.clone());
        let shown = ShownPrompt::from_frame(&approve_frame(&p, None)).unwrap().0;
        assert_eq!(shown.offered(), [AnswerChoice::Deny, AnswerChoice::Once], "{kind:?}");
        assert_eq!(approve(&mut rig, &p, Choice::Session).unwrap_err(), DenyReason::ChoiceNotAllowed);
        // A prompt claiming a grant would do is not the policy's.
        assert!(matches!(reframed(&p, |p| p["subject"]["act"]["per_call"] = json!(false)), Err(Refusal::NotThePolicys(_))));
        // Under the setting's other answer it rides a session grant like `other`.
        let mut rig = Rig::new();
        testing::confirm_irreversible(&mut rig.policy, false);
        let p = ask(&mut rig, &s1, &none(), r.clone());
        granted(approve(&mut rig, &p, Choice::Session));
        assert!(matches!(rig.policy.decide_act(&s1, &none(), r, t0()), ActDecision::Allow { .. }));
    }
}

/// The mount hands back an allowance it will not use: a `once` ends at
/// once (logged), a session grant stays.
#[test]
fn a_released_allowance_is_gone() {
    let mut rig = Rig::new();
    let s1 = session("s1");
    let p = ask(&mut rig, &s1, &none(), req("general", Some(ActClass::Pays), "a"));
    let allowance = granted(approve(&mut rig, &p, Choice::Once));
    let id = allowance.grant();
    rig.policy.release_act(allowance, t0()).unwrap();
    assert!(rig.policy.act_grants(t0()).iter().all(|g| g.id != id));
    let last = rig.last();
    assert_eq!((last["outcome"].as_str(), last["reason"].as_str()), (Some("expired"), Some("cancelled")));
    let p = ask(&mut rig, &s1, &none(), req("general", Some(ActClass::Other), "a"));
    let id = granted(approve(&mut rig, &p, Choice::Session)).grant();
    let ActDecision::Allow { allowance } = rig.policy.decide_act(&s1, &none(), req("general", Some(ActClass::Other), "b"), t0()) else { panic!() };
    rig.policy.release_act(allowance, t0()).unwrap();
    assert!(rig.policy.act_grants(t0()).iter().any(|g| g.id == id), "the session grant stays");
    ede_secrets::audit::verify(rig.log.lines()).unwrap();
}
