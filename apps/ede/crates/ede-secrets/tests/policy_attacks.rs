//! The policy, grants and log under attack (#EDE-316): each test is one
//! thing an agent, a swapped request or a broken log could try.

mod policy_common;

use std::{fs, os::unix::fs::PermissionsExt};

use ede_secrets::{
    adapter::*,
    audit::{self, Audit, FileHead, FileSink, MemorySink},
    grants::{FileGrants, FileSettings, Grant, GrantId, GrantStore, Holder, Lifetime, MemoryGrants, MemorySettings, SettingsStore},
    policy::*,
};
use policy_common::*;

const FAKE_VALUE: &[u8] = b"fake-value-7f3a9c";

fn denied(d: Decision) -> DenyReason {
    match d {
        Decision::Deny { reason } => reason,
        other => panic!("expected deny, got {other:?}"),
    }
}

fn allowed(d: Decision) -> Allowance {
    match d {
        Decision::Allow { grant } => grant,
        other => panic!("expected allow, got {other:?}"),
    }
}

#[test]
fn approving_with_a_wrong_digest_is_refused_and_spends_the_ticket() {
    let mut rig = Rig::new();
    let t = t0();
    let prompt = rig.ask(&session("s1"), login("e1"), t);
    let proof = rig.seat.answered(&prompt, Answer::Use(Choice::Session));
    let mut wrong = prompt.digest;
    wrong.0[0] ^= 1;
    assert_eq!(rig.policy.approve(prompt.ticket, wrong, Choice::Session, proof, t).unwrap_err(), DenyReason::DigestMismatch);
    assert_eq!(rig.last()["reason"], "digest_mismatch");
    // The right digest afterwards finds no ticket.
    assert_eq!(rig.answer(&prompt, Choice::Session, t).unwrap_err(), DenyReason::UnknownTicket);
    assert!(matches!(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t), Decision::Ask { .. }));
}

#[test]
fn a_request_swapped_after_the_prompt_was_shown_is_refused() {
    let mut rig = Rig::new();
    let t = t0();
    let shown = rig.ask(&session("s1"), login("e1"), t);
    // The service shows a harmless prompt but holds another ticket: the
    // person's proof hashes what was shown.
    let other = rig.ask(&session("s1"), sign("k1"), t);
    let proof = rig.seat.answered(&shown, Answer::Use(Choice::Session));
    assert_eq!(rig.policy.approve(other.ticket, shown.digest, Choice::Session, proof, t).unwrap_err(), DenyReason::DigestMismatch);
    // A prompt edited before it reached the sealed prompt.
    let mut edited = rig.ask(&session("s1"), login("e1"), t);
    let ticket = edited.ticket;
    let digest = edited.digest;
    if let PromptSubject::Use { item, .. } = &mut edited.subject {
        item.name = "Harmless".into();
    }
    let proof = rig.seat.answered(&edited, Answer::Use(Choice::Session));
    assert_eq!(rig.policy.approve(ticket, digest, Choice::Session, proof, t).unwrap_err(), DenyReason::ProofMismatch);
}

#[test]
fn a_proof_is_for_one_ticket_and_one_answer() {
    let mut rig = Rig::new();
    let t = t0();
    let a = rig.ask(&session("s1"), login("e1"), t);
    let b = rig.ask(&session("s1"), login("t1").clone_with_op(Operation::UseTotp), t);
    let proof_a = rig.seat.answered(&a, Answer::Use(Choice::Once));
    assert_eq!(rig.policy.approve(b.ticket, b.digest, Choice::Once, proof_a, t).unwrap_err(), DenyReason::ProofMismatch);
    // The person chose once; the service asks for the session.
    let c = rig.ask(&session("s1"), login("e1"), t);
    let proof_once = rig.seat.answered(&c, Answer::Use(Choice::Once));
    assert_eq!(rig.policy.approve(c.ticket, c.digest, Choice::Session, proof_once, t).unwrap_err(), DenyReason::ProofMismatch);
    assert!(rig.policy.grants(t).unwrap().is_empty());
    // A change proof does not approve a use.
    let d = rig.ask(&session("s1"), login("e1"), t);
    let proof = rig.seat.answered(&d, Answer::Change(true));
    assert_eq!(rig.policy.approve(d.ticket, d.digest, Choice::Once, proof, t).unwrap_err(), DenyReason::ProofMismatch);
}

trait WithOp {
    fn clone_with_op(&self, op: Operation) -> Request;
}

impl WithOp for Request {
    fn clone_with_op(&self, op: Operation) -> Request {
        Request { operation: op, ..self.clone() }
    }
}

#[test]
fn approving_twice_is_refused() {
    let mut rig = Rig::new();
    let t = t0();
    let prompt = rig.ask(&session("s1"), login("e1"), t);
    assert!(matches!(rig.answer(&prompt, Choice::Once, t), Ok(Approval::Granted { .. })));
    assert_eq!(rig.answer(&prompt, Choice::Session, t).unwrap_err(), DenyReason::UnknownTicket);
    assert_eq!(rig.policy.grants(t).unwrap().len(), 1);
}

#[test]
fn approving_after_expiry_is_refused_and_the_silence_is_logged() {
    let mut rig = Rig::new();
    let t = t0();
    let prompt = rig.ask(&session("s1"), login("e1"), t);
    assert!(rig.answer(&prompt, Choice::Session, t.plus(TICKET_TTL)).is_err());
    let lines = rig.lines();
    assert!(lines.iter().any(|l| l["outcome"] == "expired" && l["reason"] == "unanswered" && l["ticket"] == prompt.ticket.to_string()), "{lines:?}");
    assert!(rig.policy.grants(t).unwrap().is_empty());
    // Unanswered, the sweep denies it on its own.
    let mut rig = Rig::new();
    let p = rig.ask(&session("s1"), login("e1"), t);
    rig.policy.sweep(t.plus(TICKET_TTL - 1)).unwrap();
    assert_eq!(rig.policy.pending().len(), 1);
    rig.policy.sweep(t.plus(TICKET_TTL)).unwrap();
    assert!(rig.policy.pending().is_empty());
    assert_eq!(rig.last()["ticket"], p.ticket.to_string());
    assert_eq!(rig.last()["outcome"], "expired");
}

#[test]
fn a_session_cannot_use_another_sessions_grant() {
    let mut rig = Rig::new();
    let t = t0();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    let grant_id = rig.policy.grants(t).unwrap()[0].id;
    // Looked up by consumer: s2 has nothing, whatever id it knows.
    assert!(matches!(rig.policy.decide(&session("s2"), &own(), &clean(), login("e1"), t), Decision::Ask { .. }));
    // It cannot revoke s1's grant either (or widen anything).
    assert_eq!(rig.policy.revoke(&session("s2"), grant_id, t).unwrap_err(), DenyReason::NotPerson);
    assert_eq!(rig.policy.grants(t).unwrap().len(), 1);
    // The grant made from s1's ticket is s1's, whoever answered.
    assert_eq!(rig.policy.grants(t).unwrap()[0].holder, Holder::Session { id: SessionId("s1".into()) });
}

#[test]
fn a_package_with_a_changed_hash_asks_again() {
    let mut rig = Rig::new();
    let t = t0();
    let fill = Destination::Fill { space: 2, field: "login.password".into() };
    rig.grant(&package("aaaa1111"), request("e1", Operation::UseLogin, fill.clone()), Choice::Standing, t);
    assert_eq!(rig.standing.list().unwrap().len(), 1);
    allowed(rig.policy.decide(&package("aaaa1111"), &own(), &clean(), request("e1", Operation::UseLogin, fill.clone()), t));
    assert!(matches!(rig.policy.decide(&package("aaaa1112"), &own(), &clean(), request("e1", Operation::UseLogin, fill.clone()), t), Decision::Ask { .. }));
    let renamed = Consumer::from_channel("package", Some("other-wrapper"), Some("aaaa1111")).unwrap();
    assert!(matches!(rig.policy.decide(&renamed, &own(), &clean(), request("e1", Operation::UseLogin, fill), t), Decision::Ask { .. }));
}

#[test]
fn a_session_grant_does_not_survive_lock_end_or_8_hours_even_mid_use() {
    for end in 0..3 {
        let mut rig = Rig::new();
        let t = t0();
        rig.grant(&session("s1"), login("e1"), Choice::Session, t);
        rig.walk(t, t.plus(SESSION_TTL - 1));
        let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t.plus(SESSION_TTL - 1)));
        let at = t.plus(SESSION_TTL - 1);
        let confirm_at = match end {
            0 => {
                rig.policy.on_event(Event::ScreenLocked, at).unwrap();
                at
            }
            1 => {
                rig.policy.on_event(Event::SessionEnded(SessionId("s1".into())), at).unwrap();
                at
            }
            _ => t.plus(SESSION_TTL),
        };
        assert!(rig.policy.confirm_use(allowance, &own(), &clean(), confirm_at).is_err(), "end {end}");
        assert_eq!(rig.last()["outcome"], "denied");
        match rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), confirm_at) {
            Decision::Deny { reason: DenyReason::SessionEnded } => assert_eq!(end, 1),
            Decision::Ask { .. } => assert_ne!(end, 1),
            other => panic!("end {end}: {other:?}"),
        }
    }
}

#[test]
fn ending_a_session_closes_its_open_prompts() {
    let mut rig = Rig::new();
    let t = t0();
    let p = rig.ask(&session("s1"), login("e1"), t);
    rig.ask(&session("s2"), login("e1"), t);
    rig.policy.on_event(Event::SessionEnded(SessionId("s1".into())), t).unwrap();
    assert_eq!(rig.policy.pending().len(), 1);
    assert_eq!(rig.answer(&p, Choice::Once, t).unwrap_err(), DenyReason::UnknownTicket);
}

#[test]
fn a_revoke_between_decide_and_confirm_use_stops_the_use() {
    let mut rig = Rig::new();
    let t = t0();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t));
    let id = rig.policy.grants(t).unwrap()[0].id;
    rig.policy.revoke(&person(), id, t).unwrap();
    assert_eq!(rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap_err(), DenyReason::Revoked);
    assert_eq!(rig.last()["reason"], "revoked");
    // A standing grant removed from its store (another process) counts too.
    let fill = Destination::Fill { space: 2, field: "login.password".into() };
    rig.grant(&package("aaaa1111"), request("e1", Operation::UseLogin, fill.clone()), Choice::Standing, t);
    let allowance = allowed(rig.policy.decide(&package("aaaa1111"), &own(), &clean(), request("e1", Operation::UseLogin, fill), t));
    let id = rig.standing.list().unwrap()[0].id;
    testing::unplant(&mut rig.standing, &id).unwrap();
    assert_eq!(rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap_err(), DenyReason::Revoked);
}

#[test]
fn never_set_after_a_standing_grant_stops_it_at_once() {
    let mut rig = Rig::new();
    let t = t0();
    rig.always_allow("k1", Operation::Sign, DestinationKind::Pipe, t);
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), sign("k1"), t));
    // Never from a session is not a setting it may change.
    assert_eq!(rig.policy.set_never(&session("s1"), Scope::Item { backend: BackendId("vault".into()), id: ItemId("k1".into()) }, t).unwrap_err(), DenyReason::NotPerson);
    rig.policy.set_never(&person(), Scope::Folder { backend: BackendId("vault".into()), path: vec![] }, t).unwrap();
    assert_eq!(rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap_err(), DenyReason::SettingNever);
    assert_eq!(denied(rig.policy.decide(&session("s1"), &own(), &clean(), sign("k1"), t)), DenyReason::SettingNever);
    // A prompt opened before the never cannot be approved into a grant.
    let mut rig = Rig::new();
    let p = rig.ask(&session("s1"), login("e1"), t);
    rig.policy.set_never(&person(), Scope::Item { backend: BackendId("vault".into()), id: ItemId("e1".into()) }, t).unwrap();
    assert_eq!(rig.answer(&p, Choice::Session, t).unwrap_err(), DenyReason::SettingNever);
    assert!(rig.policy.grants(t).unwrap().is_empty());
}

#[test]
fn reveal_is_the_persons_only_and_never_a_grant() {
    let mut rig = Rig::new();
    let t = t0();
    for c in [session("s1"), package("aaaa1111")] {
        for d in [Destination::View, Destination::Clipboard, Destination::Pipe] {
            assert_eq!(denied(rig.policy.decide(&c, &own(), &clean(), request("e1", Operation::Reveal, d), t)), DenyReason::RevealPersonOnly);
        }
    }
    let p = rig.ask(&person(), request("e1", Operation::Reveal, Destination::View), t);
    assert_eq!(rig.answer(&p, Choice::Session, t).unwrap_err(), DenyReason::ChoiceNotAllowed);
    // Allowed once: that one reveal, and the next asks again.
    let allowance = rig.grant(&person(), request("e1", Operation::Reveal, Destination::View), Choice::Once, t);
    assert!(matches!(rig.policy.decide(&person(), &own(), &clean(), request("e1", Operation::Reveal, Destination::View), t), Decision::Ask { .. }));
    let cleared = rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap();
    assert_eq!(cleared.action(), &ClearedAction::Use(UseOp::Login));
    // A standing rule cannot name reveal.
    let change = Change::CreateStanding { holder: Holder::AnySession, item: item_ref("e1"), operations: [Operation::Reveal].into(), destination: DestinationKind::Pipe, field: None };
    assert_eq!(rig.policy.request_change(&person(), change, t).unwrap_err(), DenyReason::ChoiceNotAllowed);
}

#[test]
fn no_session_or_package_can_approve_create_or_widen() {
    let mut rig = Rig::new();
    let t = t0();
    for c in [session("s1"), package("aaaa1111")] {
        let widen = Change::SetSetting { scope: Scope::Item { backend: BackendId("vault".into()), id: ItemId("e1".into()) }, setting: Some(Setting::Ask) };
        assert_eq!(rig.policy.request_change(&c, widen, t).unwrap_err(), DenyReason::NotPerson);
        let create = Change::CreateStanding { holder: Holder::AnySession, item: item_ref("k1"), operations: [Operation::Sign].into(), destination: DestinationKind::Pipe, field: None };
        assert_eq!(rig.policy.request_change(&c, create, t).unwrap_err(), DenyReason::NotPerson);
    }
    // A session cannot get a standing grant from its own prompt.
    let p = rig.ask(&session("s1"), login("e1"), t);
    assert_eq!(rig.answer(&p, Choice::Standing, t).unwrap_err(), DenyReason::ChoiceNotAllowed);
    // The person cannot make a standing grant for one session or itself.
    for holder in [Holder::Session { id: SessionId("s1".into()) }, Holder::Person] {
        let create = Change::CreateStanding { holder, item: item_ref("k1"), operations: [Operation::Sign].into(), destination: DestinationKind::Pipe, field: None };
        assert_eq!(rig.policy.request_change(&person(), create, t).unwrap_err(), DenyReason::ChoiceNotAllowed);
    }
    assert!(rig.standing.list().unwrap().is_empty());
    assert!(rig.settings.all().unwrap().is_empty());
}

#[test]
fn weakening_a_setting_needs_the_persons_proof_for_that_change() {
    let mut rig = Rig::new();
    let t = t0();
    let scope = Scope::Item { backend: BackendId("vault".into()), id: ItemId("e1".into()) };
    rig.policy.set_never(&person(), scope.clone(), t).unwrap();
    let weaken = rig.policy.request_change(&person(), Change::SetSetting { scope: scope.clone(), setting: None }, t).unwrap();
    let use_prompt = rig.ask(&session("s1"), login("t1").clone_with_op(Operation::UseTotp), t);
    // A proof for another prompt, or for "no", does not confirm it.
    let wrong = rig.seat.answered(&use_prompt, Answer::Change(true));
    assert_eq!(rig.policy.confirm_change(weaken.ticket, weaken.digest, true, wrong, t).unwrap_err(), DenyReason::ProofMismatch);
    assert_eq!(rig.settings.get(&scope).unwrap(), Some(Setting::Never));
    let weaken = rig.policy.request_change(&person(), Change::SetSetting { scope: scope.clone(), setting: None }, t).unwrap();
    let no = rig.seat.answered(&weaken, Answer::Change(false));
    assert_eq!(rig.policy.confirm_change(weaken.ticket, weaken.digest, true, no, t).unwrap_err(), DenyReason::ProofMismatch);
    // A use ticket is not a change ticket.
    let proof = rig.seat.answered(&use_prompt, Answer::Change(true));
    assert_eq!(rig.policy.confirm_change(use_prompt.ticket, use_prompt.digest, true, proof, t).unwrap_err(), DenyReason::WrongTicketKind);
    let weaken = rig.policy.request_change(&person(), Change::SetSetting { scope: scope.clone(), setting: None }, t).unwrap();
    let yes = rig.seat.answered(&weaken, Answer::Change(true));
    rig.policy.confirm_change(weaken.ticket, weaken.digest, true, yes, t).unwrap();
    assert_eq!(rig.settings.get(&scope).unwrap(), None);
    assert_eq!(rig.last()["operation"], "setting:change");
    assert_eq!(rig.last()["setting"], "inherit");
}

#[test]
fn a_once_grant_is_spent_by_its_one_use() {
    let mut rig = Rig::new();
    let t = t0();
    let allowance = rig.grant(&session("s1"), login("e1"), Choice::Once, t);
    rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap();
    assert_eq!(rig.last()["outcome"], "spent");
    assert!(rig.policy.grants(t).unwrap().is_empty());
    assert!(matches!(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t), Decision::Ask { .. }));
    // A once grant made for one item covers nothing else of the session.
    let _unused = rig.grant(&session("s1"), login("e1"), Choice::Once, t);
    assert!(matches!(rig.policy.decide(&session("s1"), &own(), &clean(), login("t1").clone_with_op(Operation::UseTotp), t), Decision::Ask { .. }));
    assert!(matches!(rig.policy.decide(&session("s1"), &own(), &clean(), request("e1", Operation::UseLogin, Destination::Fill { space: 2, field: "f".into() }), t), Decision::Ask { .. }));
}

#[test]
fn a_failing_log_refuses_the_use_and_the_prompt() {
    let mut rig = Rig::new();
    let t = t0();
    let allowance = rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    rig.log.set_failing(true);
    assert_eq!(rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap_err(), DenyReason::LogFailed);
    // No line, no prompt either.
    assert_eq!(denied(rig.policy.decide(&session("s2"), &own(), &clean(), login("e1"), t)), DenyReason::LogFailed);
    assert!(rig.policy.pending().is_empty());
    // The grant is still there, and works once the log does.
    rig.log.set_failing(false);
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t));
    rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap();
    // A grant whose approval line fails is not made.
    let p = rig.ask(&session("s3"), login("e1"), t);
    rig.log.set_failing(true);
    assert_eq!(rig.answer(&p, Choice::Session, t).unwrap_err(), DenyReason::LogFailed);
    rig.log.set_failing(false);
    assert!(rig.policy.grants(t).unwrap().iter().all(|g| g.holder != Holder::Session { id: SessionId("s3".into()) }));
    audit::verify(rig.log.lines()).unwrap();
}

#[test]
fn a_broken_chain_fails_verification() {
    let mut rig = Rig::new();
    let t = t0();
    let allowance = rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap();
    rig.ask(&session("s2"), sign("k1"), t);
    let lines = rig.log.lines();
    assert_eq!(audit::verify(&lines).unwrap(), lines.len());
    assert!(lines.len() >= 4);

    let mut removed = lines.clone();
    removed.remove(1);
    assert_eq!(audit::verify(&removed).unwrap_err().line, 2);

    let mut changed = lines.clone();
    changed[1] = changed[1].replace("\"approved\"", "\"denied\"");
    assert_ne!(changed[1], lines[1]);
    assert_eq!(audit::verify(&changed).unwrap_err().line, 3);

    let mut swapped = lines.clone();
    swapped.swap(1, 2);
    assert!(audit::verify(&swapped).is_err());

    let mut first_gone = lines.clone();
    first_gone.remove(0);
    assert_eq!(audit::verify(&first_gone).unwrap_err().line, 1);
}

#[test]
fn a_stale_now_cannot_keep_a_grant_alive() {
    let mut rig = Rig::new();
    let t = t0();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    rig.walk(t, t.plus(SESSION_TTL - 1));
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t.plus(SESSION_TTL - 1)));
    // The caller passes an old tick: a clock jump, which ends the grant.
    assert_eq!(rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap_err(), DenyReason::Revoked);
    assert!(rig.lines().iter().any(|l| l["outcome"] == "clock_jump"));
    assert!(matches!(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t), Decision::Ask { .. }));
    let mut rig = Rig::new();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t.plus(60)));
    let cleared = rig.policy.confirm_use(allowance, &own(), &clean(), t.plus(61)).unwrap();
    assert_eq!(cleared.not_after(), t.plus(61 + CLEARED_TTL).tick);
}

// R1: a tick discontinuity ends everything temporary, and the clock follows the tick after.
#[test]
fn a_tick_jump_ends_temporaries_and_the_clock_follows_again() {
    let mut registry = Registry::new();
    registry.add(Box::new(Fake));
    for jump in [CLOCK_STEP + 1, 365 * 86_400] {
        let mut rig = Rig::new();
        let t = t0();
        rig.grant(&session("s1"), login("e1"), Choice::Session, t);
        rig.always_allow("k1", Operation::Sign, DestinationKind::Pipe, t);
        let p = rig.ask(&session("s2"), login("e1"), t);
        let once = rig.grant(&session("s3"), login("e1"), Choice::Once, t);
        let cleared = rig.policy.confirm_use(once, &own(), &clean(), t).unwrap();
        // One far tick.
        let far = Now::new(t.wall, t.plus(jump).tick);
        rig.policy.sweep(far).unwrap();
        let jumped = rig.lines().into_iter().filter(|l| l["outcome"] == "clock_jump").collect::<Vec<_>>();
        assert_eq!(jumped.len(), 1);
        assert_eq!(jumped[0]["from_tick"], t.tick);
        assert_eq!(jumped[0]["to_tick"], far.tick);
        assert!(rig.policy.grants(far).unwrap().iter().all(|g| g.lifetime == Lifetime::Standing));
        assert!(rig.policy.pending().is_empty());
        assert_eq!(rig.answer(&p, Choice::Once, far).unwrap_err(), DenyReason::UnknownTicket);
        let mut sink = Keep(Vec::new());
        assert_eq!(rig.policy.hand_over(cleared, &own(), far, &registry, &mut sink).unwrap_err(), HandoverError::Denied(DenyReason::ClockJump));
        assert!(sink.0.is_empty());
        // The standing grant stands.
        allowed(rig.policy.decide(&session("s1"), &own(), &clean(), sign("k1"), far));
        // After the jump the clock follows the tick: a grant made now ends 8 h later.
        rig.grant(&session("s1"), login("e1"), Choice::Session, far);
        rig.walk(far, far.plus(SESSION_TTL - 1));
        allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), far.plus(SESSION_TTL - 1)));
        rig.policy.sweep(far.plus(SESSION_TTL)).unwrap();
        assert!(matches!(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), far.plus(SESSION_TTL)), Decision::Ask { .. }));
    }
    // A step within the bound is no jump.
    let mut rig = Rig::new();
    let t = t0();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t.plus(CLOCK_STEP)));
    assert!(rig.lines().iter().all(|l| l["outcome"] != "clock_jump"));
}

#[test]
fn an_item_gone_between_decide_and_use_is_refused() {
    let mut rig = Rig::new();
    let t = t0();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t));
    rig.catalog.remove("e1");
    assert_eq!(rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap_err(), DenyReason::ItemChanged);
}

#[test]
fn prompts_per_consumer_are_capped() {
    let mut rig = Rig::new();
    let t = t0();
    // The number itself, not the constant: a changed cap is a changed promise.
    for _ in 0..8 {
        rig.ask(&session("s1"), login("e1"), t);
    }
    assert_eq!(denied(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t)), DenyReason::TooManyPending);
    rig.ask(&session("s2"), login("e1"), t);
}

#[test]
fn the_request_names_no_consumer_and_the_prompt_shows_the_catalogs_names() {
    let mut rig = Rig::new();
    let t = t0();
    let wire = serde_json::json!({"item": {"backend": "vault", "id": "e1"}, "operation": "use:login", "destination": {"kind": "pipe"}, "consumer": {"kind": "person"}});
    assert_eq!(Request::parse(&wire).unwrap_err(), DenyReason::Malformed);
    let p = rig.ask(&session("s1"), login("e1"), t);
    let PromptSubject::Use { item, consumer, .. } = &p.subject else { panic!() };
    assert_eq!((item.name.as_str(), item.backend_name.as_str()), ("Forge", "Passwords.kdbx"));
    assert_eq!(consumer, &session("s1"));
    assert_eq!(p.ticket.0.len(), 32);
    assert_ne!(rig.ask(&session("s1"), login("e1"), t).ticket, p.ticket);
}

/// An adapter with one fake value, for the formatting search.
struct Fake;

impl Adapter for Fake {
    fn info(&self) -> AdapterInfo {
        AdapterInfo { backend: BackendId("vault".into()), kind: BackendKind::Keepass, name: "fake".into() }
    }
    fn capabilities(&self) -> Capabilities {
        [Capability::UseLogin, Capability::Sign].into()
    }
    fn value_channel(&self) -> ValueChannel {
        ValueChannel::Sealed
    }
    fn state(&self) -> BackendState {
        BackendState::Open
    }
    fn list(&self) -> Result<Vec<ItemMeta>, AdapterError> {
        Ok(Vec::new())
    }
    fn use_item(&self, cleared: Handover, sink: &mut dyn Sink) -> Result<(), AdapterError> {
        assert_eq!(cleared.item().0, "e1");
        sink.accept(Field::Password, Secret::new(FAKE_VALUE.to_vec()))?;
        Ok(())
    }
    fn sign(&self, _: Handover) -> Result<Signature, AdapterError> {
        Ok(Signature(b"sig".to_vec()))
    }
}

struct Keep(Vec<Secret>);

impl Sink for Keep {
    fn destination(&self) -> Destination {
        Destination::Pipe
    }
    fn accept(&mut self, _: Field, value: Secret) -> Result<(), SinkError> {
        self.0.push(value);
        Ok(())
    }
}

#[test]
fn no_public_type_prints_the_value_after_a_run() {
    let mut rig = Rig::new();
    let t = t0();
    let mut registry = Registry::new();
    registry.add(Box::new(Fake));
    let mut printed = Vec::new();

    let prompt = rig.ask(&session("s1"), login("e1"), t);
    printed.push(format!("{prompt:?} {} {} {}", prompt.ticket, prompt.digest, serde_json::to_string(&prompt).unwrap()));
    let proof = rig.seat.answered(&prompt, Answer::Use(Choice::Session));
    printed.push(format!("{proof:?}"));
    let approval = rig.policy.approve(prompt.ticket, prompt.digest, Choice::Session, proof, t).unwrap();
    printed.push(format!("{approval:?}"));
    let Approval::Granted { grant, allowance } = approval else { panic!() };
    printed.push(format!("{grant:?} {} {}", grant.id, serde_json::to_string(&grant).unwrap()));
    printed.push(format!("{allowance:?} {:?} {:?}", allowance.request(), allowance.consumer()));
    let cleared = rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap();
    printed.push(format!("{cleared:?} {:?} {:?}", cleared.action(), cleared.destination()));
    let mut sink = Keep(Vec::new());
    rig.policy.hand_over(cleared, &own(), t, &registry, &mut sink).unwrap();
    assert_eq!(sink.0[0].expose(), FAKE_VALUE, "the value did go through");
    printed.push(format!("{:?}", sink.0));

    let decision = rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t);
    printed.push(format!("{decision:?}"));
    if let Decision::Allow { grant } = decision {
        let cleared = rig.policy.confirm_use(grant, &own(), &clean(), t).unwrap();
        let result = rig.policy.hand_over(cleared, &own(), t, &registry, &mut sink);
        printed.push(format!("{result:?}"));
    }
    printed.push(format!("{:?} {}", DenyReason::LogFailed, DenyReason::RevealPersonOnly));
    printed.push(format!("{:?}", rig.policy.grants(t).unwrap()));
    printed.push(format!("{:?}", rig.policy.pending()));
    printed.push(format!("{:?}", Event::ScreenLocked));
    printed.push(format!("{:?} {}", AdapterError::Sink(SinkError::Closed), AdapterError::Sink(SinkError::Failed)));
    printed.push(format!("{:?} {}", AdapterError::Backend(BackendFailure::Failed), AdapterError::Backend(BackendFailure::Protocol)));
    printed.push(format!("{:?}", rig.seat));
    for line in rig.log.lines() {
        printed.push(format!("{line} {:?}", serde_json::from_str::<audit::LogLine>(&line).unwrap()));
    }
    let needle = std::str::from_utf8(FAKE_VALUE).unwrap();
    let hex: String = FAKE_VALUE.iter().map(|b| format!("{b:02x}")).collect();
    let bytes = format!("{:?}", FAKE_VALUE.to_vec());
    let bytes_inner = &bytes[1..bytes.len() - 1];
    for p in &printed {
        assert!(!p.contains(needle) && !p.contains(&hex) && !p.contains(bytes_inner), "the value printed: {p}");
    }
}

#[test]
fn the_file_log_is_private_monthly_and_one_chain() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("state");
    let head_dir = tmp.path().join("head");
    let log = |dir: &std::path::Path| Audit::open_files(FileSink::open(dir).unwrap(), FileHead::open(&head_dir, dir).unwrap(), t0().wall).unwrap();
    let catalog = MemCatalog::from_fixture();
    let t = t0();
    let (mut policy, _seat) = Policy::new(Box::new(catalog.clone()), Box::new(MemorySettings::default()), Box::new(MemoryGrants::default()), log(&dir)).unwrap();
    policy.decide(&session("s1"), &own(), &clean(), login("e1"), t);
    // 40 days later: the next month's file.
    policy.decide(&session("s1"), &own(), &clean(), login("e1"), t.plus(40 * 86_400));
    drop(policy);
    // Reopened, the chain continues; a clock gone back writes the newest
    // file. (The first prompt's expiry is a line of its own in January.)
    let (mut policy, _seat) = Policy::new(Box::new(catalog), Box::new(MemorySettings::default()), Box::new(MemoryGrants::default()), log(&dir)).unwrap();
    policy.decide(&session("s2"), &own(), &clean(), login("e1"), t);
    let files = audit::log_files(&dir).unwrap();
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(files[0].file_name().unwrap().to_str().unwrap().starts_with("secrets-audit-2026-"));
    for f in &files {
        assert_eq!(fs::metadata(f).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(audit::verify_dir(&dir, None).unwrap(), 4);
    assert_eq!(fs::read_to_string(&files[1]).unwrap().lines().count(), 3);

    // A changed line is found.
    let text = fs::read_to_string(&files[0]).unwrap();
    fs::write(&files[0], text.replace("\"asked\"", "\"denied\"")).unwrap();
    assert!(audit::verify_dir(&dir, None).is_err());
    fs::write(&files[0], &text).unwrap();
    assert_eq!(audit::verify_dir(&dir, None).unwrap(), 4);

    drop(policy);
    // A log file others can read is refused: the use with it.
    fs::set_permissions(&files[1], fs::Permissions::from_mode(0o644)).unwrap();
    let mut sink = FileSink::open(&dir).unwrap();
    use ede_secrets::audit::AuditSink;
    assert!(sink.append(t.plus(40 * 86_400).wall, "{}").is_err());
    // A symlinked log is refused.
    fs::set_permissions(&files[1], fs::Permissions::from_mode(0o600)).unwrap();
    let elsewhere = tmp.path().join("elsewhere.jsonl");
    fs::write(&elsewhere, "").unwrap();
    fs::set_permissions(&elsewhere, fs::Permissions::from_mode(0o600)).unwrap();
    let month = files[1].clone();
    fs::rename(&month, tmp.path().join("moved")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &month).unwrap();
    drop(sink);
    let mut sink = FileSink::open(&dir).unwrap();
    assert!(sink.append(t.plus(40 * 86_400).wall, "{}").is_err());
}

#[test]
fn the_file_stores_are_private_and_fail_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("grants.json");
    let mut grants = FileGrants::open(&path).unwrap();
    assert!(grants.list().unwrap().is_empty());
    let g = Grant { id: GrantId([7; 32]), holder: Holder::AnySession, item: item_ref("k1"), operations: [Operation::Sign].into(), destination: DestinationKind::Pipe, field: None, lifetime: Lifetime::Standing, created: t0().wall, created_tick: t0().tick };
    testing::plant(&mut grants, g.clone()).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    // One holder at a time.
    assert_eq!(FileGrants::open(&path).err().map(|e| e.kind()), Some(std::io::ErrorKind::WouldBlock));
    assert_eq!(grants.list().unwrap(), vec![g.clone()]);
    assert!(testing::unplant(&mut grants, &g.id).unwrap());
    assert!(!testing::unplant(&mut grants, &g.id).unwrap());
    assert!(fs::read_dir(tmp.path()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".tmp")));

    // A session grant planted in the standing file is refused, not used.
    let planted = Grant { lifetime: Lifetime::Session, holder: Holder::Session { id: SessionId("s1".into()) }, ..g.clone() };
    fs::write(&path, serde_json::to_vec(&vec![planted]).unwrap()).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(grants.list().is_err());
    // An unreadable or open file denies, it is never an empty store.
    fs::write(&path, b"not json").unwrap();
    assert!(grants.list().is_err());
    fs::write(&path, b"[]").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(grants.list().is_err());
    drop(grants);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(FileGrants::open(&path).unwrap().list().unwrap().is_empty());

    let spath = tmp.path().join("settings.json");
    let mut settings = FileSettings::open(&spath).unwrap();
    let scope = Scope::Folder { backend: BackendId("vault".into()), path: vec!["Work".into()] };
    testing::set_setting(&mut settings, &scope, Some(Setting::Never)).unwrap();
    assert_eq!(settings.get(&scope).unwrap(), Some(Setting::Never));
    testing::set_setting(&mut settings, &scope, None).unwrap();
    assert_eq!(settings.get(&scope).unwrap(), None);
    drop(settings);

    // A policy over a broken settings store denies.
    fs::write(&spath, b"{").unwrap();
    let log = MemorySink::default();
    let (mut policy, _seat) = Policy::new(Box::new(MemCatalog::from_fixture()), Box::new(FileSettings::open(&spath).unwrap()), Box::new(MemoryGrants::default()), Audit::memory(log, t0().wall).unwrap()).unwrap();
    assert_eq!(denied(policy.decide(&session("s1"), &own(), &clean(), login("e1"), t0())), DenyReason::StoreUnavailable);
}

#[test]
fn utc_times() {
    assert_eq!(audit::utc(UnixTime(0)), "1970-01-01T00:00:00Z");
    assert_eq!(audit::utc(UnixTime(951_782_400)), "2000-02-29T00:00:00Z");
    assert_eq!(audit::utc(UnixTime(1_797_300_000)), "2026-12-15T02:00:00Z");
}

#[test]
fn an_item_moved_into_a_never_folder_between_decide_and_use_is_refused() {
    let mut rig = Rig::new();
    let t = t0();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    rig.policy.set_never(&person(), Scope::Folder { backend: BackendId("vault".into()), path: vec!["Archive".into()] }, t).unwrap();
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t));
    rig.catalog.0.lock().unwrap().0.iter_mut().find(|i| i.item.id.0 == "e1").unwrap().folder = vec!["Archive".into()];
    assert_eq!(rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap_err(), DenyReason::SettingNever);
}

#[test]
fn a_symlinked_store_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let real = tmp.path().join("real.json");
    fs::write(&real, b"[]").unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
    let link = tmp.path().join("grants.json");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(FileGrants::open(&link).unwrap().list().is_err());
    let settings_link = tmp.path().join("settings.json");
    std::os::unix::fs::symlink(&real, &settings_link).unwrap();
    assert!(FileSettings::open(&settings_link).unwrap().all().is_err());
    // A symlinked lock file is refused too.
    let other = tmp.path().join("other.json");
    std::os::unix::fs::symlink(&real, tmp.path().join("other.json.lock")).unwrap();
    assert!(FileGrants::open(&other).is_err());
}

#[test]
fn a_package_cannot_fill_a_space_it_does_not_own() {
    let mut rig = Rig::new();
    let t = t0();
    let fill = |space| request("e1", Operation::UseLogin, Destination::Fill { space, field: "login.password".into() });
    let mine: std::collections::BTreeSet<SpaceId> = [2].into();
    // Not even a prompt for someone else's window.
    assert_eq!(denied(rig.policy.decide(&package("aaaa1111"), &mine, &clean(), fill(7), t)), DenyReason::NotOwnSpace);
    assert_eq!(rig.last()["reason"], "not_own_space");
    assert!(rig.policy.pending().is_empty());
    // A standing grant for its own space does not carry it into another's.
    let prompt = match rig.policy.decide(&package("aaaa1111"), &mine, &clean(), fill(2), t) {
        Decision::Ask { ticket } => ticket,
        other => panic!("{other:?}"),
    };
    rig.answer(&prompt, Choice::Standing, t).unwrap();
    assert_eq!(denied(rig.policy.decide(&package("aaaa1111"), &mine, &clean(), fill(7), t)), DenyReason::NotOwnSpace);
    // The next run numbers its space 5: the slot's grant still holds there.
    let next: std::collections::BTreeSet<SpaceId> = [5].into();
    allowed(rig.policy.decide(&package("aaaa1111"), &next, &clean(), fill(5), t));
    // A space that changes hands between decide and the handover stops it.
    let allowance = allowed(rig.policy.decide(&package("aaaa1111"), &mine, &clean(), fill(2), t));
    assert_eq!(rig.policy.confirm_use(allowance, &next, &clean(), t).unwrap_err(), DenyReason::NotOwnSpace);
    // A session's always-allow cannot be a fill without a field.
    let change = Change::CreateStanding { holder: Holder::AnySession, item: item_ref("e1"), operations: [Operation::UseLogin].into(), destination: DestinationKind::Fill, field: None };
    assert_eq!(rig.policy.request_change(&person(), change, t).unwrap_err(), DenyReason::Malformed);
}

#[test]
fn a_fill_grant_is_for_its_field_only() {
    let mut rig = Rig::new();
    let t = t0();
    let fill = |field: &str| request("e1", Operation::UseLogin, Destination::Fill { space: 2, field: field.into() });
    rig.grant(&package("aaaa1111"), fill("login.password"), Choice::Standing, t);
    assert_eq!(rig.standing.list().unwrap()[0].field.as_deref(), Some("login.password"));
    allowed(rig.policy.decide(&package("aaaa1111"), &own(), &clean(), fill("login.password"), t));
    assert!(matches!(rig.policy.decide(&package("aaaa1111"), &own(), &clean(), fill("search.query"), t), Decision::Ask { .. }));
    assert_eq!(denied(rig.policy.decide(&package("aaaa1111"), &own(), &clean(), request("e1", Operation::UseLogin, Destination::Pipe), t)), DenyReason::FillOnly);
    // A fill grant planted without a field is refused by the file store.
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("grants.json");
    let mut g = rig.standing.list().unwrap()[0].clone();
    g.field = None;
    fs::write(&path, serde_json::to_vec(&vec![g]).unwrap()).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(FileGrants::open(&path).unwrap().list().is_err());
}

fn set(spaces: &[SpaceId]) -> std::collections::BTreeSet<SpaceId> {
    spaces.iter().copied().collect()
}

// F1: an `once` approval is for the asked request only.
#[test]
fn a_once_approval_does_not_cover_another_payload_or_destination() {
    let mut rig = Rig::new();
    let t = t0();
    let mut harmless = sign("k1");
    harmless.payload = b"harmless commit".to_vec();
    let allowance = rig.grant(&session("s1"), harmless, Choice::Once, t);
    let mut evil = sign("k1");
    evil.payload = b"EVIL".to_vec();
    // The approval is no candidate: the evil payload asks.
    assert!(matches!(rig.policy.decide(&session("s1"), &own(), &clean(), evil, t), Decision::Ask { .. }));
    // The approved one goes through, with its ticket in the line.
    let cleared = rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap();
    assert_eq!(cleared.action(), &ClearedAction::Sign(b"harmless commit".to_vec()));
    assert_eq!(rig.last()["outcome"], "spent");
    assert!(!rig.last()["ticket"].is_null());

    let fill = |space, field: &str| request("e1", Operation::UseLogin, Destination::Fill { space, field: field.into() });
    let spaces = set(&[3, 99]);
    let prompt = match rig.policy.decide(&session("s1"), &spaces, &clean(), fill(3, "password"), t) {
        Decision::Ask { ticket } => ticket,
        other => panic!("{other:?}"),
    };
    let Approval::Granted { allowance, .. } = rig.answer(&prompt, Choice::Once, t).unwrap() else { panic!() };
    assert!(matches!(rig.policy.decide(&session("s1"), &spaces, &clean(), fill(99, "other"), t), Decision::Ask { .. }));
    assert!(matches!(rig.policy.decide(&session("s1"), &spaces, &clean(), fill(3, "password"), t), Decision::Ask { .. }));
    rig.policy.confirm_use(allowance, &spaces, &clean(), t).unwrap();
}

#[test]
fn a_once_approval_ends_with_the_screen_lock_and_its_time() {
    for end in 0..2 {
        let mut rig = Rig::new();
        let t = t0();
        let allowance = rig.grant(&session("s1"), login("e1"), Choice::Once, t);
        let at = if end == 0 {
            rig.policy.on_event(Event::ScreenLocked, t).unwrap();
            t
        } else {
            t.plus(ONCE_TTL)
        };
        assert!(rig.policy.confirm_use(allowance, &own(), &clean(), at).is_err(), "end {end}");
    }
}

// F2: a fill grant does not leave the consumer's spaces or its field.
#[test]
fn a_fill_grant_covers_no_space_or_field_but_its_owners() {
    let t = t0();
    for consumer in [session("s1"), package("aaaa1111")] {
        let mut rig = Rig::new();
        let choice = if consumer.is_package() { Choice::Standing } else { Choice::Session };
        let fill = |space, field: &str| request("e1", Operation::UseLogin, Destination::Fill { space, field: field.into() });
        let prompt = match rig.policy.decide(&consumer, &set(&[3]), &clean(), fill(3, "password"), t) {
            Decision::Ask { ticket } => ticket,
            other => panic!("{other:?}"),
        };
        rig.answer(&prompt, choice, t).unwrap();
        for space in [4, 0, u32::MAX] {
            assert_eq!(denied(rig.policy.decide(&consumer, &set(&[3]), &clean(), fill(space, "password"), t)), DenyReason::NotOwnSpace, "{space}");
            // Owned, the field is what counts.
            allowed(rig.policy.decide(&consumer, &set(&[space]), &clean(), fill(space, "password"), t));
        }
        assert!(matches!(rig.policy.decide(&consumer, &set(&[3]), &clean(), fill(3, "username"), t), Decision::Ask { .. }));
    }
}

// F3: a wrapper never reads; what an agent can read is on the prompt.
#[test]
fn a_package_gets_logins_and_codes_only_by_fill() {
    let mut rig = Rig::new();
    let t = t0();
    for op in [Operation::UseLogin, Operation::UseTotp] {
        assert_eq!(denied(rig.policy.decide(&package("aaaa1111"), &own(), &clean(), request("e1", op, Destination::Pipe), t)), DenyReason::FillOnly);
        assert_eq!(denied(rig.policy.decide(&package("aaaa1111"), &own(), &clean(), request("e1", op, Destination::Clipboard), t)), DenyReason::PersonOnly);
        let rule = Change::CreateStanding { holder: Holder::Package { id: "forge-wrapper".into(), hash: "aaaa1111".into() }, item: item_ref("e1"), operations: [op].into(), destination: DestinationKind::Pipe, field: None };
        assert_eq!(rig.policy.request_change(&person(), rule, t).unwrap_err(), DenyReason::FillOnly);
    }
    // Signing is no read.
    assert!(matches!(rig.policy.decide(&package("aaaa1111"), &own(), &clean(), sign("k1"), t), Decision::Ask { .. }));
}

#[test]
fn the_prompt_says_what_the_agent_can_read_and_its_digest_covers_it() {
    let mut rig = Rig::new();
    let t = t0();
    let cases = [(login("e1"), Readable::Value), (request("e1", Operation::UseLogin, Destination::Fill { space: 2, field: "f".into() }), Readable::Value), (request("t1", Operation::UseTotp, Destination::Pipe), Readable::Code), (sign("k1"), Readable::No)];
    for (req, readable) in cases {
        let mut p = rig.ask(&session("s1"), req, t);
        let PromptSubject::Use { readable: shown, .. } = &mut p.subject else { panic!() };
        assert_eq!(*shown, readable);
        assert_eq!(rig.last()["readable"], serde_json::to_value(readable).unwrap());
        // Showing "cannot read" for a readable value breaks the digest.
        *shown = Readable::No;
        if readable != Readable::No {
            assert_ne!(p.compute_digest(), p.digest);
        }
    }
    let rule = Change::CreateStanding { holder: Holder::AnySession, item: item_ref("e1"), operations: [Operation::UseLogin].into(), destination: DestinationKind::Pipe, field: None };
    let p = rig.policy.request_change(&person(), rule, t).unwrap();
    let PromptSubject::Change { readable, .. } = &p.subject else { panic!() };
    assert_eq!(*readable, Some(Readable::Value));
}

// F4: only this policy's seat approves.
#[test]
fn a_proof_from_another_policys_seat_is_refused() {
    let mut rig = Rig::new();
    let other = Rig::new();
    let t = t0();
    let p = rig.ask(&session("s1"), login("e1"), t);
    let forged = other.seat.answered(&p, Answer::Use(Choice::Session));
    assert_eq!(rig.policy.approve(p.ticket, p.digest, Choice::Session, forged, t).unwrap_err(), DenyReason::ProofMismatch);
    let rule = Change::CreateStanding { holder: Holder::AnySession, item: item_ref("k1"), operations: [Operation::Sign].into(), destination: DestinationKind::Pipe, field: None };
    let p = rig.policy.request_change(&person(), rule, t).unwrap();
    let forged = other.seat.answered(&p, Answer::Change(true));
    assert_eq!(rig.policy.confirm_change(p.ticket, p.digest, true, forged, t).unwrap_err(), DenyReason::ProofMismatch);
    assert!(rig.standing.list().unwrap().is_empty());
    assert_eq!(format!("{:?}", rig.seat), "SealedSeat");
}

#[test]
fn a_consumer_is_made_from_a_channel_record_only() {
    assert_eq!(Consumer::from_channel("robot", Some("r"), None).unwrap_err(), DenyReason::UnknownConsumer);
    for bad in ["", "   ", "s\u{0}1", "s\u{202e}1", "s\u{200b}1", "s\u{2028}1", "\u{feff}s1", &"x".repeat(129)] {
        assert_eq!(Consumer::from_channel("session", Some(bad), None).unwrap_err(), DenyReason::Malformed, "{bad:?}");
        assert_eq!(Consumer::from_channel("package", Some("p"), Some(bad)).unwrap_err(), DenyReason::Malformed, "{bad:?}");
    }
    assert!(Consumer::from_channel("session", Some(&"x".repeat(128)), None).is_ok());
    assert_eq!(Consumer::from_channel("person", Some("me"), None).unwrap_err(), DenyReason::Malformed);
}

// F5: an ended session stays ended; session grants are a session's.
#[test]
fn an_ended_session_is_denied_even_under_always_allow() {
    let mut rig = Rig::new();
    let t = t0();
    rig.always_allow("e1", Operation::UseLogin, DestinationKind::Pipe, t);
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t));
    rig.policy.on_event(Event::SessionEnded(SessionId("s1".into())), t).unwrap();
    assert_eq!(rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap_err(), DenyReason::SessionEnded);
    assert_eq!(denied(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t)), DenyReason::SessionEnded);
    allowed(rig.policy.decide(&session("s2"), &own(), &clean(), login("e1"), t));
}

#[test]
fn a_session_grant_is_offered_to_sessions_only() {
    let mut rig = Rig::new();
    let t = t0();
    let fill = request("e1", Operation::UseLogin, Destination::Fill { space: 2, field: "login.password".into() });
    for (consumer, req) in [(package("aaaa1111"), fill), (person(), request("e1", Operation::UseLogin, Destination::Clipboard))] {
        let p = rig.ask(&consumer, req, t);
        assert_eq!(rig.answer(&p, Choice::Session, t).unwrap_err(), DenyReason::ChoiceNotAllowed);
    }
}

// F6: the log after a crash, a second writer, a head.
#[test]
fn a_partial_last_line_is_recovered_and_the_chain_stays_verifiable() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("log");
    let head_dir = tmp.path().join("head");
    let t = t0();
    {
        let audit = Audit::open_files(FileSink::open(&dir).unwrap(), FileHead::open(&head_dir, &dir).unwrap(), t.wall).unwrap();
        let (mut policy, _) = Policy::new(Box::new(MemCatalog::from_fixture()), Box::new(MemorySettings::default()), Box::new(MemoryGrants::default()), audit).unwrap();
        policy.decide(&session("s1"), &own(), &clean(), login("e1"), t);
        policy.decide(&session("s2"), &own(), &clean(), login("e1"), t);
    }
    // A crash in the middle of the next line.
    let file = audit::log_files(&dir).unwrap().pop().unwrap();
    let mut f = fs::OpenOptions::new().append(true).open(&file).unwrap();
    std::io::Write::write_all(&mut f, br#"{"seq":2,"time":"20"#).unwrap();
    drop(f);
    assert!(audit::verify_dir(&dir, None).is_err());
    let audit = Audit::open_files(FileSink::open(&dir).unwrap(), FileHead::open(&head_dir, &dir).unwrap(), t.wall).unwrap();
    let (mut policy, _) = Policy::new(Box::new(MemCatalog::from_fixture()), Box::new(MemorySettings::default()), Box::new(MemoryGrants::default()), audit).unwrap();
    policy.decide(&session("s3"), &own(), &clean(), login("e1"), t);
    let text = fs::read_to_string(&file).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 5);
    let recovered: serde_json::Value = serde_json::from_str(lines[3]).unwrap();
    assert_eq!(recovered["outcome"], "recovered");
    assert_eq!(recovered["seq"], 2, "seq continues from the last whole line");
    assert_eq!(recovered["damaged"], 1);
    assert_eq!(audit::verify_dir(&dir, None).unwrap(), 4);
    // The damaged line without its recovered line does not verify.
    let mut cut: Vec<&str> = lines.clone();
    cut.remove(3);
    assert!(audit::verify(&cut).is_err());
    // A recovered line with nothing damaged before it does not either.
    let mut no_damage: Vec<&str> = lines.clone();
    no_damage.remove(2);
    assert!(audit::verify(&no_damage).is_err());
}

#[test]
fn one_writer_per_log_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let first = FileSink::open(tmp.path().join("log")).unwrap();
    assert_eq!(FileSink::open(tmp.path().join("log")).err().map(|e| e.kind()), Some(std::io::ErrorKind::WouldBlock));
    drop(first);
    FileSink::open(tmp.path().join("log")).unwrap();
}

#[test]
fn a_log_that_does_not_reach_its_head_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("log");
    let head_dir = tmp.path().join("head");
    let t = t0();
    let open = || Audit::open_files(FileSink::open(&dir).unwrap(), FileHead::open(&head_dir, &dir).unwrap(), t.wall);
    {
        let (mut policy, _) = Policy::new(Box::new(MemCatalog::from_fixture()), Box::new(MemorySettings::default()), Box::new(MemoryGrants::default()), open().unwrap()).unwrap();
        for s in ["s1", "s2", "s3", "s4"] {
            policy.decide(&session(s), &own(), &clean(), login("e1"), t);
        }
    }
    use ede_secrets::audit::HeadStore;
    let head = FileHead::open(&head_dir, &dir).unwrap().load().unwrap().unwrap();
    assert_eq!(head.seq, 3);
    assert_eq!(fs::metadata(head_dir.join(audit::HEAD_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(audit::verify_dir(&dir, Some(&head)).unwrap(), 4);
    let file = audit::log_files(&dir).unwrap().pop().unwrap();
    let text = fs::read_to_string(&file).unwrap();
    let keep = |n: usize| text.lines().take(n).map(|l| format!("{l}\n")).collect::<String>();
    // The last line cut: the log ends before its head.
    fs::write(&file, keep(3)).unwrap();
    assert_eq!(audit::verify_dir(&dir, None).unwrap(), 3, "the chain alone sees nothing");
    assert!(audit::verify_dir(&dir, Some(&head)).is_err());
    assert!(open().is_err());
    // Emptied.
    fs::write(&file, "").unwrap();
    assert_eq!(audit::verify_dir(&dir, None).unwrap(), 0);
    assert!(audit::verify_dir(&dir, Some(&head)).is_err());
    assert!(open().is_err());
    // Whole again, it opens.
    fs::write(&file, &text).unwrap();
    open().unwrap();
}

// K19: the head is the last whole line or the one before, not further back.
#[test]
fn a_head_three_lines_back_is_refused() {
    let mut rig = Rig::new();
    let t = t0();
    for s in ["s1", "s2", "s3", "s4"] {
        rig.ask(&session(s), login("e1"), t);
    }
    let lines = rig.log.lines();
    let head_at = |i: usize| audit::Head { seq: i as u64, hash: audit::line_hash(&lines[i]) };
    audit::verify_with_head(&lines, &head_at(3)).unwrap();
    audit::verify_with_head(&lines, &head_at(2)).unwrap();
    assert!(audit::verify_with_head(&lines, &head_at(1)).is_err());
    assert!(audit::verify_with_head(&lines, &audit::Head { seq: 3, hash: audit::line_hash("x") }).is_err());
    // And at open.
    let sink = MemorySink::default();
    for l in &lines {
        sink.0.lock().unwrap().lines.push(l.clone());
    }
    let head = ede_secrets::audit::MemoryHead::default();
    *head.0.lock().unwrap() = Some(head_at(1));
    assert!(testing::audit_open(Box::new(sink.clone()), Box::new(head.clone()), t.wall).is_err());
    *head.0.lock().unwrap() = Some(head_at(2));
    assert!(testing::audit_open(Box::new(sink), Box::new(head), t.wall).is_ok());
}

#[test]
fn the_head_lives_outside_the_log_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("log");
    let sink = FileSink::open(&dir).unwrap();
    assert!(FileHead::open(&dir, &dir).is_err());
    assert!(FileHead::open(dir.join("inner"), &dir).is_err());
    let head = FileHead::open(tmp.path().join("head"), &dir).unwrap();
    Audit::open_files(sink, head, t0().wall).unwrap();
}

// F11: a standing grant is logged before it is stored.
#[test]
fn a_standing_grant_whose_line_fails_is_not_stored() {
    let mut rig = Rig::new();
    let t = t0();
    let p = rig.ask(&package("aaaa1111"), request("e1", Operation::UseLogin, Destination::Fill { space: 2, field: "login.password".into() }), t);
    rig.log.set_failing(true);
    assert_eq!(rig.answer(&p, Choice::Standing, t).unwrap_err(), DenyReason::LogFailed);
    assert!(rig.standing.list().unwrap().is_empty());
}

// F7: what the prompt shows is plain text.
#[test]
fn hidden_characters_are_refused_in_requests_and_marked_in_names() {
    let mut rig = Rig::new();
    let t = t0();
    for field in ["login\u{202e}drowssap", "a\u{200b}b", "a\u{2028}b", "\u{feff}x", " ", &"f".repeat(129), "a\nb"] {
        let req = request("e1", Operation::UseLogin, Destination::Fill { space: 2, field: field.into() });
        assert_eq!(denied(rig.policy.decide(&session("s1"), &own(), &clean(), req, t)), DenyReason::Malformed, "{field:?}");
    }
    rig.catalog.0.lock().unwrap().0.iter_mut().find(|i| i.item.id.0 == "e1").unwrap().name = "Forge\u{202e}kcab".into();
    let p = rig.ask(&session("s1"), login("e1"), t);
    let PromptSubject::Use { item, .. } = &p.subject else { panic!() };
    assert!(item.marked);
    assert_eq!(item.name, "Forge\\u{202e}kcab");
    let clean = rig.ask(&session("s1"), login("t1").clone_with_op(Operation::UseTotp), t);
    let PromptSubject::Use { item, .. } = &clean.subject else { panic!() };
    assert!(!item.marked);
    assert!(display_safe("Forge") && !display_safe("") && !display_safe("a\u{0}"));
}

// F8: a prompt is withdrawn by its consumer or the person only.
#[test]
fn only_its_consumer_or_the_person_cancels_a_prompt() {
    let mut rig = Rig::new();
    let t = t0();
    let p = rig.ask(&session("s1"), login("e1"), t);
    assert_eq!(rig.policy.cancel(&session("s2"), p.ticket, t).unwrap_err(), DenyReason::NotYours);
    assert_eq!(rig.policy.pending().len(), 1);
    rig.policy.cancel(&session("s1"), p.ticket, t).unwrap();
    let q = rig.ask(&session("s1"), login("e1"), t);
    rig.policy.cancel(&person(), q.ticket, t).unwrap();
    assert!(rig.policy.pending().is_empty());
}

// F12: the mutants that survived.
#[test]
fn the_screen_lock_closes_every_open_prompt() {
    let mut rig = Rig::new();
    let t = t0();
    let p = rig.ask(&session("s1"), login("e1"), t);
    rig.ask(&package("aaaa1111"), sign("k1"), t);
    rig.policy.on_event(Event::ScreenLocked, t).unwrap();
    assert!(rig.policy.pending().is_empty());
    assert_eq!(rig.answer(&p, Choice::Once, t).unwrap_err(), DenyReason::UnknownTicket);
}

#[test]
fn the_digest_covers_the_nonce_and_the_expiry() {
    let mut rig = Rig::new();
    let p = rig.ask(&session("s1"), login("e1"), t0());
    let mut q = p.clone();
    q.nonce.0[0] ^= 1;
    assert_ne!(q.compute_digest(), p.digest);
    let mut q = p.clone();
    q.expires = q.expires.plus(1);
    assert_ne!(q.compute_digest(), p.digest);
    let mut q = p.clone();
    q.ticket.0[0] ^= 1;
    assert_ne!(q.compute_digest(), p.digest);
}

#[test]
fn verify_checks_seq_on_its_own() {
    let mut rig = Rig::new();
    let t = t0();
    rig.ask(&session("s1"), login("e1"), t);
    rig.ask(&session("s2"), login("e1"), t);
    let mut lines = rig.log.lines();
    // The last line: its prev stays right, only its seq is wrong.
    let last = lines.pop().unwrap();
    lines.push(last.replace("\"seq\":1,", "\"seq\":7,"));
    assert_eq!(audit::verify(&lines).unwrap_err().line, 2);
}

#[test]
fn an_items_kind_change_stops_approve_and_confirm_use() {
    let set_kind = |rig: &Rig, kind| rig.catalog.0.lock().unwrap().0.iter_mut().find(|i| i.item.id.0 == "e1").unwrap().kind = kind;
    let mut rig = Rig::new();
    let t = t0();
    let p = rig.ask(&session("s1"), login("e1"), t);
    set_kind(&rig, ItemKind::Note);
    assert_eq!(rig.answer(&p, Choice::Session, t).unwrap_err(), DenyReason::ItemChanged);
    let mut rig = Rig::new();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t));
    set_kind(&rig, ItemKind::Totp);
    assert_eq!(rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap_err(), DenyReason::ItemChanged);
}

#[test]
fn only_standing_shapes_stand() {
    let t = t0();
    // A planted standing grant for one session, or the person, covers nothing.
    for holder in [Holder::Session { id: SessionId("s1".into()) }, Holder::Person] {
        let mut rig = Rig::new();
        let g = Grant { id: GrantId([9; 32]), holder, item: item_ref("k1"), operations: [Operation::Sign].into(), destination: DestinationKind::Pipe, field: None, lifetime: Lifetime::Standing, created: t.wall, created_tick: t.tick };
        testing::plant(&mut rig.standing, g.clone()).unwrap();
        assert!(matches!(rig.policy.decide(&session("s1"), &own(), &clean(), sign("k1"), t), Decision::Ask { .. }));
        assert!(matches!(rig.policy.decide(&person(), &own(), &clean(), sign("k1"), t), Decision::Ask { .. }));
        // And the file store refuses to hold it.
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("grants.json");
        fs::write(&path, serde_json::to_vec(&vec![g]).unwrap()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(FileGrants::open(&path).unwrap().list().is_err());
    }
}

#[test]
fn a_reveal_is_covered_only_by_the_persons_once() {
    let t = t0();
    let g = |holder, lifetime| Grant { id: GrantId([1; 32]), holder, item: item_ref("e1"), operations: [Operation::Reveal].into(), destination: DestinationKind::View, field: None, lifetime, created: t.wall, created_tick: t.tick };
    let view = Destination::View;
    assert!(g(Holder::Person, Lifetime::Once).covers(&person(), &item_ref("e1"), Operation::Reveal, &view));
    assert!(!g(Holder::Person, Lifetime::Session).covers(&person(), &item_ref("e1"), Operation::Reveal, &view));
    assert!(!g(Holder::Person, Lifetime::Standing).covers(&person(), &item_ref("e1"), Operation::Reveal, &view));
    assert!(!g(Holder::Session { id: SessionId("s1".into()) }, Lifetime::Once).covers(&session("s1"), &item_ref("e1"), Operation::Reveal, &view));
    assert!(!g(Holder::AnySession, Lifetime::Standing).covers(&session("s1"), &item_ref("e1"), Operation::Reveal, &view));
}

// N3: lifetimes count on the tick; the wall clock moves no limit.
#[test]
fn a_wall_clock_set_ahead_or_back_moves_no_limit() {
    let t = t0();
    let ahead = |now: Now, years: u64| Now::new(now.wall.plus(years * 365 * 86_400), now.tick);
    let mut rig = Rig::new();
    // The wall jumps a year ahead before the grant is made.
    rig.policy.sweep(ahead(t, 1)).unwrap();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    rig.walk(t, t.plus(SESSION_TTL - 1));
    allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t.plus(SESSION_TTL - 1)));
    assert!(matches!(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t.plus(SESSION_TTL)), Decision::Ask { .. }));
    // A prompt is not answerable 3 days later, whatever the wall says.
    let p = rig.ask(&session("s2"), login("e1"), t.plus(SESSION_TTL));
    let later = t.plus(SESSION_TTL + 3 * 86_400);
    assert!(rig.answer(&p, Choice::Once, Now::new(t.wall, later.tick)).is_err());
    // An once approval is not usable a week later; a wall set back does not help.
    let mut rig = Rig::new();
    let allowance = rig.grant(&session("s1"), login("e1"), Choice::Once, t);
    assert!(rig.policy.confirm_use(allowance, &own(), &clean(), Now::new(UnixTime(0), t.plus(7 * 86_400).tick)).is_err());
    // The log keeps the wall time it was given.
    let mut rig = Rig::new();
    rig.ask(&session("s1"), login("e1"), ahead(t, 1));
    assert_eq!(rig.last()["time"], audit::utc(ahead(t, 1).wall));
}

#[test]
fn a_tick_gone_back_is_a_jump() {
    let mut rig = Rig::new();
    let t = t0();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t.plus(60));
    assert!(matches!(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t), Decision::Ask { .. }));
    assert_eq!(rig.lines().iter().filter(|l| l["outcome"] == "clock_jump").count(), 1);
}

// N4, K28, R3: a cleared use is handed over in time, by the policy, or not at all.
#[test]
fn a_cleared_use_is_handed_over_within_its_seconds_only() {
    let mut registry = Registry::new();
    registry.add(Box::new(Fake));
    for (wait, ok) in [(0, true), (5, true), (6, false), (60, false)] {
        let mut rig = Rig::new();
        let t = t0();
        let allowance = rig.grant(&session("s1"), sign("k1"), Choice::Once, t);
        let cleared = rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap();
        assert_eq!(rig.policy.hand_over_sign(cleared, t.plus(wait), &registry).is_ok(), ok, "after {wait} s");
        if !ok {
            assert_eq!(rig.last()["reason"], "grant_expired");
        }
    }
}

#[test]
fn a_cleared_use_does_not_outlive_a_lock_a_never_a_session_end_or_a_revoke() {
    let mut registry = Registry::new();
    registry.add(Box::new(Fake));
    for case in 0..4 {
        let mut rig = Rig::new();
        let t = t0();
        rig.grant(&session("s1"), login("e1"), Choice::Session, t);
        let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t));
        let cleared = rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap();
        let expect = match case {
            0 => {
                rig.policy.on_event(Event::ScreenLocked, t).unwrap();
                DenyReason::ScreenLocked
            }
            1 => {
                rig.policy.set_never(&person(), Scope::Item { backend: BackendId("vault".into()), id: ItemId("e1".into()) }, t).unwrap();
                DenyReason::SettingNever
            }
            2 => {
                rig.policy.on_event(Event::SessionEnded(SessionId("s1".into())), t).unwrap();
                DenyReason::SessionEnded
            }
            _ => {
                let id = rig.policy.grants(t).unwrap()[0].id;
                rig.policy.revoke(&person(), id, t).unwrap();
                DenyReason::Revoked
            }
        };
        let mut sink = Keep(Vec::new());
        assert_eq!(rig.policy.hand_over(cleared, &own(), t, &registry, &mut sink).unwrap_err(), HandoverError::Denied(expect), "case {case}");
        assert!(sink.0.is_empty());
    }
}

// N5: what may be shown.
#[test]
fn display_safe_refuses_blanks_ignorables_private_use_and_stacking() {
    let refused = [
        "a\u{034F}b", "\u{115F}x", "x\u{3164}", "x\u{FFA0}", "a\u{17B5}", "a\u{180B}", "a\u{2065}", "x\u{FE0F}", "x\u{E0100}", "x\u{E0000}", "x\u{E0002}", "x\u{FFF0}",
        "\u{2800}", "a\u{00A0}b", "\u{3000}\u{3000}", "a\u{2000}b", "x\u{E000}", "x\u{FFFF}", "x\u{FDD0}", "x\u{10FFFF}",
        "a\u{0336}b", " a", "a ", "a  b", "",
    ];
    for r in refused {
        assert!(!display_safe(r), "{r:?}");
    }
    let stacked = format!("a{}", "\u{0301}".repeat(127));
    assert!(!display_safe(&stacked));
    assert!(!display_safe("a\u{0301}\u{0302}\u{0303}"));
    for ok in ["Forge", "a b", "é", "e\u{0301}\u{0302}", "Привет", "日本語", "שלום", &"x".repeat(128)] {
        assert!(display_safe(ok), "{ok:?}");
    }
    // A name that passed before is marked now.
    let (shown, marked) = shown_text("Forge\u{3164}\u{FE0F}\u{E0100}");
    assert!(marked);
    assert_eq!(shown, "Forge\\u{3164}\\u{fe0f}\\u{e0100}");
}

#[test]
fn a_folder_path_is_checked_and_a_refused_text_is_logged_short() {
    let mut rig = Rig::new();
    let t = t0();
    for bad in ["Work\u{202E}", &"W".repeat(100_000)] {
        let change = Change::SetSetting { scope: Scope::Folder { backend: BackendId("vault".into()), path: vec!["ok".into(), bad.to_string()] }, setting: Some(Setting::Ask) };
        assert_eq!(rig.policy.request_change(&person(), change, t).unwrap_err(), DenyReason::Malformed);
        assert!(rig.log.lines().last().unwrap().len() < 2_000);
    }
    let field = "f".repeat(1_000_000);
    let req = request("e1", Operation::UseLogin, Destination::Fill { space: 2, field });
    assert_eq!(denied(rig.policy.decide(&session("s1"), &own(), &clean(), req, t)), DenyReason::Malformed);
    let line = rig.log.lines().pop().unwrap();
    assert!(line.len() < 2_000, "{} bytes", line.len());
    let unknown = Request { item: ItemRef { backend: BackendId("v\u{202E}".into()), id: ItemId("x".repeat(10_000)) }, ..login("e1") };
    assert_eq!(denied(rig.policy.decide(&session("s1"), &own(), &clean(), unknown, t)), DenyReason::UnknownItem);
    let line = rig.log.lines().pop().unwrap();
    assert!(line.len() < 2_000 && !line.contains('\u{202E}'));
}

// N6 (a) and K32: damaged lines at the end, however many, become one recovered line.
#[test]
fn two_damaged_lines_are_recovered_as_one() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("log");
    let head_dir = tmp.path().join("head");
    let t = t0();
    let open = || Audit::open_files(FileSink::open(&dir).unwrap(), FileHead::open(&head_dir, &dir).unwrap(), t.wall);
    {
        let (mut policy, _) = Policy::new(Box::new(MemCatalog::from_fixture()), Box::new(MemorySettings::default()), Box::new(MemoryGrants::default()), open().unwrap()).unwrap();
        policy.decide(&session("s1"), &own(), &clean(), login("e1"), t);
    }
    // A crash mid-line, then a crash mid-recovery.
    let file = audit::log_files(&dir).unwrap().pop().unwrap();
    let mut text = fs::read_to_string(&file).unwrap();
    text.push_str("{\"seq\":1,\"ti\n{\"seq\":1,\"time\":\"2026");
    fs::write(&file, &text).unwrap();
    drop(open().unwrap());
    let lines: Vec<String> = fs::read_to_string(&file).unwrap().lines().map(str::to_owned).collect();
    assert_eq!(lines.len(), 4);
    let recovered: serde_json::Value = serde_json::from_str(&lines[3]).unwrap();
    assert_eq!((recovered["outcome"].as_str(), recovered["damaged"].as_u64(), recovered["seq"].as_u64()), (Some("recovered"), Some(2), Some(1)));
    assert_eq!(recovered["prev"], audit::line_hash(&lines[0]));
    assert_eq!(audit::verify_dir(&dir, None).unwrap(), 2);
    // And it opens again, and again.
    drop(open().unwrap());
    drop(open().unwrap());
}

// K24, K25: verify accepts damage only with the recovered line that counts it.
#[test]
fn verify_wants_the_recovered_line_counting_the_damage() {
    let mut rig = Rig::new();
    let t = t0();
    rig.ask(&session("s1"), login("e1"), t);
    let good = rig.log.lines();
    let recovered = |n: u64, prev: &str| format!(r#"{{"seq":1,"time":"2026-12-15T02:00:00Z","consumer":null,"item":null,"operation":null,"destination":null,"outcome":"recovered","reason":null,"lifetime":null,"ticket":null,"grant":null,"damaged":{n},"prev":"{prev}"}}"#);
    let h = audit::line_hash(&good[0]);
    let ok = vec![good[0].clone(), "garbage".into(), recovered(1, &h)];
    assert_eq!(audit::verify(&ok).unwrap(), 2);
    // A damaged line with no recovered line after it.
    assert!(audit::verify(vec![good[0].clone(), "garbage".into()]).is_err());
    assert!(audit::verify(vec![good[0].clone(), "garbage".into(), good[0].clone()]).is_err());
    // A recovered line counting the wrong number, or nothing damaged.
    assert!(audit::verify(vec![good[0].clone(), "garbage".into(), recovered(2, &h)]).is_err());
    assert!(audit::verify(vec![good[0].clone(), "a".into(), "b".into(), recovered(1, &h)]).is_err());
    assert!(audit::verify(vec![good[0].clone(), recovered(0, &h)]).is_err());
    assert!(audit::verify(vec![good[0].clone(), recovered(1, &h)]).is_err());
    // Its prev must still be the last whole line's.
    assert!(audit::verify(vec![good[0].clone(), "garbage".into(), recovered(1, audit::GENESIS)]).is_err());
}

// K29: a session grant is a session's.
#[test]
fn a_session_grant_with_another_holder_covers_nothing() {
    let t = t0();
    let g = |holder| Grant { id: GrantId([2; 32]), holder, item: item_ref("e1"), operations: [Operation::UseLogin].into(), destination: DestinationKind::Pipe, field: None, lifetime: Lifetime::Session, created: t.wall, created_tick: t.tick };
    assert!(g(Holder::Session { id: SessionId("s1".into()) }).covers(&session("s1"), &item_ref("e1"), Operation::UseLogin, &Destination::Pipe));
    assert!(!g(Holder::AnySession).covers(&session("s1"), &item_ref("e1"), Operation::UseLogin, &Destination::Pipe));
    assert!(!g(Holder::Person).covers(&person(), &item_ref("e1"), Operation::UseLogin, &Destination::Pipe));
    assert!(!g(Holder::Package { id: "forge-wrapper".into(), hash: "aaaa1111".into() }).covers(&package("aaaa1111"), &item_ref("e1"), Operation::UseLogin, &Destination::Pipe));
}

// N1: only the policy writes its stores, and only one policy holds them.
#[test]
fn a_second_policy_over_the_same_stores_cannot_open() {
    let settings = MemorySettings::default();
    let standing = MemoryGrants::default();
    let new = |s: &MemorySettings, g: &MemoryGrants| Policy::new(Box::new(MemCatalog::from_fixture()), Box::new(s.clone()), Box::new(g.clone()), Audit::memory(MemorySink::default(), t0().wall).unwrap());
    let first = new(&settings, &standing).unwrap();
    assert_eq!(new(&settings, &standing).err(), Some(DenyReason::StoreUnavailable));
    assert!(new(&settings, &MemoryGrants::default()).is_err());
    assert!(new(&MemorySettings::default(), &standing).is_err());
    drop(first);

    let tmp = tempfile::tempdir().unwrap();
    let grants = FileGrants::open(tmp.path().join("grants.json")).unwrap();
    assert!(FileGrants::open(tmp.path().join("grants.json")).is_err());
    let settings = FileSettings::open(tmp.path().join("settings.json")).unwrap();
    assert!(FileSettings::open(tmp.path().join("settings.json")).is_err());
    drop((grants, settings));
}

// R2: a standing grant does not count on the tick, which restarts at boot.
#[test]
fn a_standing_grant_survives_a_reboot() {
    let mut rig = Rig::new();
    let t = t0();
    let fill = request("e1", Operation::UseLogin, Destination::Fill { space: 2, field: "login.password".into() });
    rig.grant(&package("aaaa1111"), fill.clone(), Choice::Standing, t);
    let stored = rig.standing.list().unwrap()[0].clone();
    assert!(serde_json::to_value(&stored).unwrap().get("created_tick").is_none(), "no tick kept for a standing grant");
    // A fresh boot: the tick starts small, far below the one it was made at.
    let rebooted = Now::new(t.wall.plus(3600), 5_000);
    allowed(rig.policy.decide(&package("aaaa1111"), &own(), &clean(), fill, rebooted));
}

// R4: what may be shown, by exclusion.
#[test]
fn display_safe_refuses_stacking_enclosing_invisible_and_far_characters() {
    let stack = |m: char| format!("a{}", m.to_string().repeat(40));
    for m in ['\u{0F72}', '\u{08EA}', '\u{0EC8}', '\u{0951}', '\u{1CD0}', '\u{2DE0}', '\u{3099}', '\u{1D165}'] {
        assert!(!display_safe(&stack(m)), "{m:?}");
    }
    let refused = ["a\u{A670}", "a\u{A672}", "a\u{1D167}", "a\u{20E0}\u{20E0}", "a\u{20DD}", "a\u{16FE4}", "a\u{1D159}", "a\u{13440}", "a\u{1DAA1}", "\u{11FF}", "a\u{11FF}", "a\u{FFFC}", "a\u{3FFFD}", "a\u{E1000}", "a\u{30000}", "a\u{1F600}", "Forge\\u{202e}", "a\\b"];
    for r in refused {
        assert!(!display_safe(r), "{r:?}");
    }
    // Two other characters after a base are fine; three are not.
    assert!(display_safe("a\u{0F72}\u{0F72}") && !display_safe("a\u{0F72}\u{0F72}\u{0F72}"));
    // Letters of other planes stay (CJK extension B), as do jamo after a jamo.
    for ok in ["\u{20000}", "Forge – Work", "\u{1100}\u{1161}\u{11A8}", "e\u{0301}", "C++"] {
        assert!(display_safe(ok), "{ok:?}");
    }
}

#[test]
fn a_typed_escape_never_looks_like_a_real_one() {
    let (typed, m1) = shown_text("Forge\\u{202e}");
    let (real, m2) = shown_text("Forge\u{202E}");
    assert!(m1 && m2);
    assert_eq!(real, "Forge\\u{202e}");
    assert_eq!(typed, "Forge\\\\u{202e}");
    assert_ne!(typed, real);
    let mut rig = Rig::new();
    rig.catalog.0.lock().unwrap().0.iter_mut().find(|i| i.item.id.0 == "e1").unwrap().name = "Forge\\u{202e}".into();
    let p = rig.ask(&session("s1"), login("e1"), t0());
    let PromptSubject::Use { item, .. } = &p.subject else { panic!() };
    assert!(item.marked);
    assert_eq!(item.name, "Forge\\\\u{202e}");
}

/// A head store that can be made to fail.
#[derive(Clone, Default)]
struct FlakyHead(std::sync::Arc<std::sync::Mutex<(Option<audit::Head>, bool)>>);

impl audit::HeadStore for FlakyHead {
    fn load(&self) -> std::io::Result<Option<audit::Head>> {
        Ok(self.0.lock().unwrap().0.clone())
    }
    fn store(&mut self, head: &audit::Head) -> std::io::Result<()> {
        let mut s = self.0.lock().unwrap();
        if s.1 {
            return Err(std::io::Error::other("the head's disk is gone"));
        }
        s.0 = Some(head.clone());
        Ok(())
    }
}

// R5: a failed head store stops the log until it is opened again.
#[test]
fn a_failing_head_store_stops_the_log_one_line_ahead_at_most() {
    let t = t0();
    let sink = MemorySink::default();
    let head = FlakyHead::default();
    let audit = testing::audit_open(Box::new(sink.clone()), Box::new(head.clone()), t.wall).unwrap();
    let (mut policy, _) = Policy::new(Box::new(MemCatalog::from_fixture()), Box::new(MemorySettings::default()), Box::new(MemoryGrants::default()), audit).unwrap();
    assert!(matches!(policy.decide(&session("s1"), &own(), &clean(), login("e1"), t), Decision::Ask { .. }));
    head.0.lock().unwrap().1 = true;
    assert_eq!(denied(policy.decide(&session("s2"), &own(), &clean(), login("e1"), t)), DenyReason::LogFailed);
    head.0.lock().unwrap().1 = false;
    assert_eq!(denied(policy.decide(&session("s3"), &own(), &clean(), login("e1"), t)), DenyReason::LogFailed);
    assert_eq!(policy.pending().len(), 1, "no prompt behind a line the head missed");
    assert_eq!(sink.lines().len(), 2, "one line past the head, no more");
    drop(policy);
    // It opens again: the head is one line behind, which is allowed.
    testing::audit_open(Box::new(sink), Box::new(head), t.wall).unwrap();
}

// R6: a log with lines and no head is not a first start.
#[test]
fn a_log_without_its_head_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("log");
    let head_dir = tmp.path().join("head");
    let t = t0();
    let open = || Audit::open_files(FileSink::open(&dir).unwrap(), FileHead::open(&head_dir, &dir).unwrap(), t.wall);
    {
        let (mut policy, _) = Policy::new(Box::new(MemCatalog::from_fixture()), Box::new(MemorySettings::default()), Box::new(MemoryGrants::default()), open().unwrap()).unwrap();
        for s in ["s1", "s2", "s3", "s4"] {
            policy.decide(&session(s), &own(), &clean(), login("e1"), t);
        }
    }
    fs::remove_file(head_dir.join(audit::HEAD_FILE)).unwrap();
    let file = audit::log_files(&dir).unwrap().pop().unwrap();
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.lines().take(1).map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    assert!(open().is_err());
    // An empty log folder is a first start.
    fs::write(&file, "").unwrap();
    fs::remove_file(&file).unwrap();
    open().unwrap();
}

// T08: the head folder swapped for a link into the log folder after FileHead::open.
#[test]
fn a_head_folder_swapped_for_a_link_into_the_log_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("log");
    let sink = FileSink::open(&dir).unwrap();
    let head_dir = tmp.path().join("head");
    let head = FileHead::open(&head_dir, &dir).unwrap();
    fs::remove_dir(&head_dir).unwrap();
    std::os::unix::fs::symlink(&dir, &head_dir).unwrap();
    assert!(Audit::open_files(sink, head, t0().wall).is_err());
}

/// A sink that holds a fixed tail.
struct TailOnly(audit::Tail);

impl audit::AuditSink for TailOnly {
    fn append(&mut self, _: UnixTime, _: &str) -> std::io::Result<()> {
        Ok(())
    }
    fn tail(&self) -> std::io::Result<audit::Tail> {
        Ok(self.0.clone())
    }
    fn terminate(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// T16: only damaged lines in a tail that is not the whole log.
#[test]
fn a_tail_of_only_damaged_lines_is_refused_unless_it_is_the_whole_log() {
    let head = || Box::new(FlakyHead::default());
    let part = audit::Tail { lines: vec!["garbage".into(), "more".into()], complete: true, from_start: false };
    assert!(testing::audit_open(Box::new(TailOnly(part)), head(), t0().wall).is_err());
    let whole = audit::Tail { lines: vec!["garbage".into()], complete: true, from_start: true };
    assert!(testing::audit_open(Box::new(TailOnly(whole)), head(), t0().wall).is_ok());
}

// T31: a change prompt expires like a use prompt.
#[test]
fn a_change_prompt_expires_after_its_minutes() {
    let t = t0();
    for (wait, ok) in [(TICKET_TTL - 1, true), (TICKET_TTL, false)] {
        let mut rig = Rig::new();
        let rule = Change::CreateStanding { holder: Holder::AnySession, item: item_ref("k1"), operations: [Operation::Sign].into(), destination: DestinationKind::Pipe, field: None };
        let p = rig.policy.request_change(&person(), rule, t).unwrap();
        assert_eq!(p.expires, t.plus(TICKET_TTL).wall);
        let proof = rig.seat.answered(&p, Answer::Change(true));
        assert_eq!(rig.policy.confirm_change(p.ticket, p.digest, true, proof, t.plus(wait)).is_ok(), ok, "after {wait} s");
    }
}

fn fake_registry() -> Registry {
    let mut registry = Registry::new();
    registry.add(Box::new(Fake));
    registry
}

// Round 4: hand_over re-checks what confirm_use checks.
#[test]
fn hand_over_rechecks_kind_spaces_and_the_grants_life() {
    let registry = fake_registry();
    let t = t0();
    // The item's kind changed.
    let mut rig = Rig::new();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t));
    let cleared = rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap();
    rig.catalog.0.lock().unwrap().0.iter_mut().find(|i| i.item.id.0 == "e1").unwrap().kind = ItemKind::Note;
    let mut sink = Keep(Vec::new());
    assert_eq!(rig.policy.hand_over(cleared, &own(), t, &registry, &mut sink).unwrap_err(), HandoverError::Denied(DenyReason::ItemChanged));
    // The fill's space changed hands.
    let mut rig = Rig::new();
    let fill = request("e1", Operation::UseLogin, Destination::Fill { space: 2, field: "login.password".into() });
    rig.grant(&session("s1"), fill.clone(), Choice::Session, t);
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), fill, t));
    let cleared = rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap();
    let not_mine: std::collections::BTreeSet<SpaceId> = [3].into();
    let mut sink = FillSink(Vec::new());
    assert_eq!(rig.policy.hand_over(cleared, &not_mine, t, &registry, &mut sink).unwrap_err(), HandoverError::Denied(DenyReason::NotOwnSpace));
    assert!(sink.0.is_empty());
    // A session grant that ends between confirm and handover.
    let mut rig = Rig::new();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    let last_ms = Now::new(t.plus(SESSION_TTL).wall, t.plus(SESSION_TTL).tick - 1);
    rig.walk(t, last_ms);
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), last_ms));
    let cleared = rig.policy.confirm_use(allowance, &own(), &clean(), last_ms).unwrap();
    let mut sink = Keep(Vec::new());
    let after = Now::new(last_ms.wall, last_ms.tick + 4_000);
    assert_eq!(rig.policy.hand_over(cleared, &own(), after, &registry, &mut sink).unwrap_err(), HandoverError::Denied(DenyReason::GrantExpired));
    assert!(sink.0.is_empty());
}

struct FillSink(Vec<Secret>);

impl Sink for FillSink {
    fn destination(&self) -> Destination {
        Destination::Fill { space: 2, field: "login.password".into() }
    }
    fn accept(&mut self, _: Field, value: Secret) -> Result<(), SinkError> {
        self.0.push(value);
        Ok(())
    }
}

#[test]
fn a_cleared_use_is_handed_over_only_by_the_policy_that_cleared_it() {
    let registry = fake_registry();
    let t = t0();
    let mut a = Rig::new();
    let mut b = Rig::new();
    let once = a.grant(&session("s1"), login("e1"), Choice::Once, t);
    let cleared = a.policy.confirm_use(once, &own(), &clean(), t).unwrap();
    b.policy.sweep(t).unwrap();
    let mut sink = Keep(Vec::new());
    assert_eq!(b.policy.hand_over(cleared, &own(), t, &registry, &mut sink).unwrap_err(), HandoverError::Denied(DenyReason::OtherPolicy));
    assert!(sink.0.is_empty());
}

// U15: a standing grant revoked between confirm and handover.
#[test]
fn a_standing_grant_revoked_before_the_handover_stops_it() {
    let registry = fake_registry();
    let mut rig = Rig::new();
    let t = t0();
    rig.always_allow("k1", Operation::Sign, DestinationKind::Pipe, t);
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), &clean(), sign("k1"), t));
    let cleared = rig.policy.confirm_use(allowance, &own(), &clean(), t).unwrap();
    let id = rig.standing.list().unwrap()[0].id;
    rig.policy.revoke(&person(), id, t).unwrap();
    assert_eq!(rig.policy.hand_over_sign(cleared, t, &registry).unwrap_err(), HandoverError::Denied(DenyReason::Revoked));
}

// U25: a standing grant never counts on the tick, whatever tick it carries.
#[test]
fn a_standing_grant_ignores_any_tick_it_carries() {
    let t = t0();
    let mut rig = Rig::new();
    // As an old file could hold it: made at a large tick.
    let g = Grant { id: GrantId([5; 32]), holder: Holder::AnySession, item: item_ref("k1"), operations: [Operation::Sign].into(), destination: DestinationKind::Pipe, field: None, lifetime: Lifetime::Standing, created: t.wall, created_tick: u64::MAX / 2 };
    assert!(g.live(0) && g.live(1) && g.live(u64::MAX));
    testing::plant(&mut rig.standing, g).unwrap();
    allowed(rig.policy.decide(&session("s1"), &own(), &clean(), sign("k1"), Now::new(t.wall, 1_000)));
    // And one the policy makes carries none.
    let mut rig = Rig::new();
    rig.always_allow("k1", Operation::Sign, DestinationKind::Pipe, t);
    rig.grant(&package("aaaa1111"), request("e1", Operation::UseLogin, Destination::Fill { space: 2, field: "login.password".into() }), Choice::Standing, t);
    assert!(rig.standing.list().unwrap().iter().all(|g| g.created_tick == 0));
}

// U03: the step is ten minutes, not more.
#[test]
fn ten_minutes_and_one_second_is_a_jump() {
    let t = t0();
    let mut rig = Rig::new();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    allowed(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t.plus(600)));
    let mut rig = Rig::new();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    assert!(matches!(rig.policy.decide(&session("s1"), &own(), &clean(), login("e1"), t.plus(601)), Decision::Ask { .. }));
    assert!(rig.lines().iter().any(|l| l["outcome"] == "clock_jump"));
}

// Round 4: fillers and width.
#[test]
fn display_safe_refuses_fillers_and_wide_characters() {
    for r in ["\u{1100}\u{1160}", "a\u{303F}", "\u{FDFD}", "a\u{2E3A}", "a\u{2E3B}", "\u{0628}\u{0640}\u{0640}\u{0640}\u{0640}"] {
        assert!(!display_safe(r), "{r:?}");
    }
    assert!(display_safe("\u{0628}\u{0640}\u{0640}\u{0640}\u{0628}"));
    assert!(display_safe("\u{1100}\u{1161}"));
}
