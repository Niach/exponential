//! The policy, grants and log under attack (#EDE-316): each test is one
//! thing an agent, a swapped request or a broken log could try.

mod policy_common;

use std::{fs, os::unix::fs::PermissionsExt};

use ede_secrets::{
    adapter::*,
    audit::{self, Audit, FileSink, MemorySink},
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
    let proof = testing::proof(&prompt, Answer::Use(Choice::Session));
    let mut wrong = prompt.digest;
    wrong.0[0] ^= 1;
    assert_eq!(rig.policy.approve(prompt.ticket, wrong, Choice::Session, proof, t).unwrap_err(), DenyReason::DigestMismatch);
    assert_eq!(rig.last()["reason"], "digest_mismatch");
    // The right digest afterwards finds no ticket.
    assert_eq!(rig.answer(&prompt, Choice::Session, t).unwrap_err(), DenyReason::UnknownTicket);
    assert!(matches!(rig.policy.decide(&session("s1"), &own(), login("e1"), t), Decision::Ask { .. }));
}

#[test]
fn a_request_swapped_after_the_prompt_was_shown_is_refused() {
    let mut rig = Rig::new();
    let t = t0();
    let shown = rig.ask(&session("s1"), login("e1"), t);
    // The service shows a harmless prompt but holds another ticket: the
    // person's proof hashes what was shown.
    let other = rig.ask(&session("s1"), sign("k1"), t);
    let proof = testing::proof(&shown, Answer::Use(Choice::Session));
    assert_eq!(rig.policy.approve(other.ticket, shown.digest, Choice::Session, proof, t).unwrap_err(), DenyReason::DigestMismatch);
    // A prompt edited before it reached the sealed prompt.
    let mut edited = rig.ask(&session("s1"), login("e1"), t);
    let ticket = edited.ticket;
    let digest = edited.digest;
    if let PromptSubject::Use { item, .. } = &mut edited.subject {
        item.name = "Harmless".into();
    }
    let proof = testing::proof(&edited, Answer::Use(Choice::Session));
    assert_eq!(rig.policy.approve(ticket, digest, Choice::Session, proof, t).unwrap_err(), DenyReason::ProofMismatch);
}

#[test]
fn a_proof_is_for_one_ticket_and_one_answer() {
    let mut rig = Rig::new();
    let t = t0();
    let a = rig.ask(&package("aaaa1111"), login("e1"), t);
    let b = rig.ask(&package("aaaa1111"), login("t1").clone_with_op(Operation::UseTotp), t);
    let proof_a = testing::proof(&a, Answer::Use(Choice::Once));
    assert_eq!(rig.policy.approve(b.ticket, b.digest, Choice::Once, proof_a, t).unwrap_err(), DenyReason::ProofMismatch);
    // The person chose once; the service asks for standing.
    let c = rig.ask(&package("aaaa1111"), login("e1"), t);
    let proof_once = testing::proof(&c, Answer::Use(Choice::Once));
    assert_eq!(rig.policy.approve(c.ticket, c.digest, Choice::Standing, proof_once, t).unwrap_err(), DenyReason::ProofMismatch);
    assert!(rig.standing.list().unwrap().is_empty());
    // A change proof does not approve a use.
    let d = rig.ask(&package("aaaa1111"), login("e1"), t);
    let proof = testing::proof(&d, Answer::Change(true));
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
    assert!(matches!(rig.policy.decide(&session("s2"), &own(), login("e1"), t), Decision::Ask { .. }));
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
    allowed(rig.policy.decide(&package("aaaa1111"), &own(), request("e1", Operation::UseLogin, fill.clone()), t));
    assert!(matches!(rig.policy.decide(&package("aaaa1112"), &own(), request("e1", Operation::UseLogin, fill.clone()), t), Decision::Ask { .. }));
    let renamed = Consumer::Package { id: "other-wrapper".into(), hash: "aaaa1111".into() };
    assert!(matches!(rig.policy.decide(&renamed, &own(), request("e1", Operation::UseLogin, fill), t), Decision::Ask { .. }));
}

#[test]
fn a_session_grant_does_not_survive_lock_end_or_8_hours_even_mid_use() {
    for end in 0..3 {
        let mut rig = Rig::new();
        let t = t0();
        rig.grant(&session("s1"), login("e1"), Choice::Session, t);
        let allowance = allowed(rig.policy.decide(&session("s1"), &own(), login("e1"), t.plus(SESSION_TTL - 1)));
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
        assert!(rig.policy.confirm_use(allowance, &own(), confirm_at).is_err(), "end {end}");
        assert_eq!(rig.last()["outcome"], "denied");
        assert!(matches!(rig.policy.decide(&session("s1"), &own(), login("e1"), confirm_at), Decision::Ask { .. }), "end {end}");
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
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), login("e1"), t));
    let id = rig.policy.grants(t).unwrap()[0].id;
    rig.policy.revoke(&Consumer::Person, id, t).unwrap();
    assert_eq!(rig.policy.confirm_use(allowance, &own(), t).unwrap_err(), DenyReason::Revoked);
    assert_eq!(rig.last()["reason"], "revoked");
    // A standing grant removed from its store (another process) counts too.
    let fill = Destination::Fill { space: 2, field: "login.password".into() };
    rig.grant(&package("aaaa1111"), request("e1", Operation::UseLogin, fill.clone()), Choice::Standing, t);
    let allowance = allowed(rig.policy.decide(&package("aaaa1111"), &own(), request("e1", Operation::UseLogin, fill), t));
    rig.standing.0.lock().unwrap().clear();
    assert_eq!(rig.policy.confirm_use(allowance, &own(), t).unwrap_err(), DenyReason::Revoked);
}

#[test]
fn never_set_after_a_standing_grant_stops_it_at_once() {
    let mut rig = Rig::new();
    let t = t0();
    rig.always_allow("k1", Operation::Sign, DestinationKind::Pipe, t);
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), sign("k1"), t));
    // Never from a session is not a setting it may change.
    assert_eq!(rig.policy.set_never(&session("s1"), Scope::Item { backend: BackendId("vault".into()), id: ItemId("k1".into()) }, t).unwrap_err(), DenyReason::NotPerson);
    rig.policy.set_never(&Consumer::Person, Scope::Folder { backend: BackendId("vault".into()), path: vec![] }, t).unwrap();
    assert_eq!(rig.policy.confirm_use(allowance, &own(), t).unwrap_err(), DenyReason::SettingNever);
    assert_eq!(denied(rig.policy.decide(&session("s1"), &own(), sign("k1"), t)), DenyReason::SettingNever);
    // A prompt opened before the never cannot be approved into a grant.
    let mut rig = Rig::new();
    let p = rig.ask(&session("s1"), login("e1"), t);
    rig.policy.set_never(&Consumer::Person, Scope::Item { backend: BackendId("vault".into()), id: ItemId("e1".into()) }, t).unwrap();
    assert_eq!(rig.answer(&p, Choice::Session, t).unwrap_err(), DenyReason::SettingNever);
    assert!(rig.policy.grants(t).unwrap().is_empty());
}

#[test]
fn reveal_is_the_persons_only_and_never_a_grant() {
    let mut rig = Rig::new();
    let t = t0();
    for c in [session("s1"), package("aaaa1111")] {
        for d in [Destination::View, Destination::Clipboard, Destination::Pipe] {
            assert_eq!(denied(rig.policy.decide(&c, &own(), request("e1", Operation::Reveal, d), t)), DenyReason::RevealPersonOnly);
        }
    }
    let p = rig.ask(&Consumer::Person, request("e1", Operation::Reveal, Destination::View), t);
    assert_eq!(rig.answer(&p, Choice::Session, t).unwrap_err(), DenyReason::ChoiceNotAllowed);
    // Allowed once: that one reveal, and the next asks again.
    let allowance = rig.grant(&Consumer::Person, request("e1", Operation::Reveal, Destination::View), Choice::Once, t);
    assert!(matches!(rig.policy.decide(&Consumer::Person, &own(), request("e1", Operation::Reveal, Destination::View), t), Decision::Ask { .. }));
    let cleared = rig.policy.confirm_use(allowance, &own(), t).unwrap();
    assert_eq!(cleared.action(), &ClearedAction::Use(UseOp::Login));
    // A standing rule cannot name reveal.
    let change = Change::CreateStanding { holder: Holder::AnySession, item: item_ref("e1"), operations: [Operation::Reveal].into(), destination: DestinationKind::Pipe, field: None };
    assert_eq!(rig.policy.request_change(&Consumer::Person, change, t).unwrap_err(), DenyReason::ChoiceNotAllowed);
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
        assert_eq!(rig.policy.request_change(&Consumer::Person, create, t).unwrap_err(), DenyReason::ChoiceNotAllowed);
    }
    assert!(rig.standing.list().unwrap().is_empty());
    assert!(rig.settings.all().unwrap().is_empty());
}

#[test]
fn weakening_a_setting_needs_the_persons_proof_for_that_change() {
    let mut rig = Rig::new();
    let t = t0();
    let scope = Scope::Item { backend: BackendId("vault".into()), id: ItemId("e1".into()) };
    rig.policy.set_never(&Consumer::Person, scope.clone(), t).unwrap();
    let weaken = rig.policy.request_change(&Consumer::Person, Change::SetSetting { scope: scope.clone(), setting: None }, t).unwrap();
    let use_prompt = rig.ask(&session("s1"), login("t1").clone_with_op(Operation::UseTotp), t);
    // A proof for another prompt, or for "no", does not confirm it.
    let wrong = testing::proof(&use_prompt, Answer::Change(true));
    assert_eq!(rig.policy.confirm_change(weaken.ticket, weaken.digest, true, wrong, t).unwrap_err(), DenyReason::ProofMismatch);
    assert_eq!(rig.settings.get(&scope).unwrap(), Some(Setting::Never));
    let weaken = rig.policy.request_change(&Consumer::Person, Change::SetSetting { scope: scope.clone(), setting: None }, t).unwrap();
    let no = testing::proof(&weaken, Answer::Change(false));
    assert_eq!(rig.policy.confirm_change(weaken.ticket, weaken.digest, true, no, t).unwrap_err(), DenyReason::ProofMismatch);
    // A use ticket is not a change ticket.
    let proof = testing::proof(&use_prompt, Answer::Change(true));
    assert_eq!(rig.policy.confirm_change(use_prompt.ticket, use_prompt.digest, true, proof, t).unwrap_err(), DenyReason::WrongTicketKind);
    let weaken = rig.policy.request_change(&Consumer::Person, Change::SetSetting { scope: scope.clone(), setting: None }, t).unwrap();
    let yes = testing::proof(&weaken, Answer::Change(true));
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
    rig.policy.confirm_use(allowance, &own(), t).unwrap();
    assert_eq!(rig.last()["outcome"], "spent");
    assert!(rig.policy.grants(t).unwrap().is_empty());
    assert!(matches!(rig.policy.decide(&session("s1"), &own(), login("e1"), t), Decision::Ask { .. }));
    // A once grant made for one item covers nothing else of the session.
    let _unused = rig.grant(&session("s1"), login("e1"), Choice::Once, t);
    assert!(matches!(rig.policy.decide(&session("s1"), &own(), login("t1").clone_with_op(Operation::UseTotp), t), Decision::Ask { .. }));
    assert!(matches!(rig.policy.decide(&session("s1"), &own(), request("e1", Operation::UseLogin, Destination::Fill { space: 2, field: "f".into() }), t), Decision::Ask { .. }));
}

#[test]
fn a_failing_log_refuses_the_use_and_the_prompt() {
    let mut rig = Rig::new();
    let t = t0();
    let allowance = rig.grant(&session("s1"), login("e1"), Choice::Once, t);
    rig.log.set_failing(true);
    assert_eq!(rig.policy.confirm_use(allowance, &own(), t).unwrap_err(), DenyReason::LogFailed);
    // No line, no prompt either.
    assert_eq!(denied(rig.policy.decide(&session("s2"), &own(), login("e1"), t)), DenyReason::LogFailed);
    assert!(rig.policy.pending().is_empty());
    // The once grant was not spent by the refused use, and works once the log does.
    rig.log.set_failing(false);
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), login("e1"), t));
    rig.policy.confirm_use(allowance, &own(), t).unwrap();
    // A grant whose approval line fails is not made.
    let p = rig.ask(&session("s3"), login("e1"), t);
    rig.log.set_failing(true);
    assert_eq!(rig.answer(&p, Choice::Session, t).unwrap_err(), DenyReason::LogFailed);
    rig.log.set_failing(false);
    assert!(rig.policy.grants(t).unwrap().is_empty());
    audit::verify(rig.log.lines()).unwrap();
}

#[test]
fn a_broken_chain_fails_verification() {
    let mut rig = Rig::new();
    let t = t0();
    let allowance = rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    rig.policy.confirm_use(allowance, &own(), t).unwrap();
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
fn a_clock_gone_back_ends_grants() {
    let mut rig = Rig::new();
    let t = t0();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    assert!(matches!(rig.policy.decide(&session("s1"), &own(), login("e1"), UnixTime(t.0 - 1)), Decision::Ask { .. }));
}

#[test]
fn an_item_gone_between_decide_and_use_is_refused() {
    let mut rig = Rig::new();
    let t = t0();
    rig.grant(&session("s1"), login("e1"), Choice::Session, t);
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), login("e1"), t));
    rig.catalog.remove("e1");
    assert_eq!(rig.policy.confirm_use(allowance, &own(), t).unwrap_err(), DenyReason::ItemChanged);
}

#[test]
fn prompts_per_consumer_are_capped() {
    let mut rig = Rig::new();
    let t = t0();
    for _ in 0..MAX_PENDING {
        rig.ask(&session("s1"), login("e1"), t);
    }
    assert_eq!(denied(rig.policy.decide(&session("s1"), &own(), login("e1"), t)), DenyReason::TooManyPending);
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
    fn use_item(&self, cleared: Cleared, sink: &mut dyn Sink) -> Result<(), AdapterError> {
        assert_eq!(cleared.item().0, "e1");
        sink.accept(Field::Password, Secret::new(FAKE_VALUE.to_vec()))?;
        Ok(())
    }
    fn sign(&self, _: Cleared) -> Result<Signature, AdapterError> {
        Ok(Signature(b"sig".to_vec()))
    }
}

struct Keep(Vec<Secret>);

impl Sink for Keep {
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
    let proof = testing::proof(&prompt, Answer::Use(Choice::Session));
    printed.push(format!("{proof:?}"));
    let approval = rig.policy.approve(prompt.ticket, prompt.digest, Choice::Session, proof, t).unwrap();
    printed.push(format!("{approval:?}"));
    let Approval::Granted { grant, allowance } = approval else { panic!() };
    printed.push(format!("{grant:?} {} {}", grant.id, serde_json::to_string(&grant).unwrap()));
    printed.push(format!("{allowance:?} {:?} {:?}", allowance.request(), allowance.consumer()));
    let cleared = rig.policy.confirm_use(allowance, &own(), t).unwrap();
    printed.push(format!("{cleared:?} {:?} {:?}", cleared.action(), cleared.destination()));
    let mut sink = Keep(Vec::new());
    registry.use_item(cleared, &mut sink).unwrap();
    assert_eq!(sink.0[0].expose(), FAKE_VALUE, "the value did go through");
    printed.push(format!("{:?}", sink.0));

    let decision = rig.policy.decide(&session("s1"), &own(), login("e1"), t);
    printed.push(format!("{decision:?}"));
    if let Decision::Allow { grant } = decision {
        let cleared = rig.policy.confirm_use(grant, &own(), t).unwrap();
        let result = registry.use_item(cleared, &mut sink);
        printed.push(format!("{result:?}"));
    }
    printed.push(format!("{:?} {}", DenyReason::LogFailed, DenyReason::RevealPersonOnly));
    printed.push(format!("{:?}", rig.policy.grants(t).unwrap()));
    printed.push(format!("{:?}", rig.policy.pending()));
    printed.push(format!("{:?}", Event::ScreenLocked));
    printed.push(format!("{:?}", AdapterError::Sink(SinkError("closed".into()))));
    printed.push(format!("{}", AdapterError::Backend("x".into())));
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
    let log = |dir: &std::path::Path| Audit::open(Box::new(FileSink::open(dir).unwrap())).unwrap();
    let catalog = MemCatalog::from_fixture();
    let t = t0();
    let mut policy = Policy::new(Box::new(catalog.clone()), Box::new(MemorySettings::default()), Box::new(MemoryGrants::default()), log(&dir));
    policy.decide(&session("s1"), &own(), login("e1"), t);
    // 40 days later: the next month's file.
    policy.decide(&session("s1"), &own(), login("e1"), t.plus(40 * 86_400));
    drop(policy);
    // Reopened, the chain continues; a clock gone back writes the newest
    // file. (The first prompt's expiry is a line of its own in January.)
    let mut policy = Policy::new(Box::new(catalog), Box::new(MemorySettings::default()), Box::new(MemoryGrants::default()), log(&dir));
    policy.decide(&session("s2"), &own(), login("e1"), t);
    let files = audit::log_files(&dir).unwrap();
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(files[0].file_name().unwrap().to_str().unwrap().starts_with("secrets-audit-2026-"));
    for f in &files {
        assert_eq!(fs::metadata(f).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(audit::verify_dir(&dir).unwrap(), 4);
    assert_eq!(fs::read_to_string(&files[1]).unwrap().lines().count(), 3);

    // A changed line is found.
    let text = fs::read_to_string(&files[0]).unwrap();
    fs::write(&files[0], text.replace("\"asked\"", "\"denied\"")).unwrap();
    assert!(audit::verify_dir(&dir).is_err());
    fs::write(&files[0], &text).unwrap();
    assert_eq!(audit::verify_dir(&dir).unwrap(), 4);

    // A log file others can read is refused: the use with it.
    fs::set_permissions(&files[1], fs::Permissions::from_mode(0o644)).unwrap();
    let mut sink = FileSink::open(&dir).unwrap();
    use ede_secrets::audit::AuditSink;
    assert!(sink.append(t.plus(40 * 86_400), "{}").is_err());
    // A symlinked log is refused.
    fs::set_permissions(&files[1], fs::Permissions::from_mode(0o600)).unwrap();
    let elsewhere = tmp.path().join("elsewhere.jsonl");
    fs::write(&elsewhere, "").unwrap();
    fs::set_permissions(&elsewhere, fs::Permissions::from_mode(0o600)).unwrap();
    let month = files[1].clone();
    fs::rename(&month, tmp.path().join("moved")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &month).unwrap();
    let mut sink = FileSink::open(&dir).unwrap();
    assert!(sink.append(t.plus(40 * 86_400), "{}").is_err());
}

#[test]
fn the_file_stores_are_private_and_fail_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("grants.json");
    let mut grants = FileGrants::new(&path);
    assert!(grants.list().unwrap().is_empty());
    let g = Grant { id: GrantId([7; 32]), holder: Holder::AnySession, item: item_ref("k1"), operations: [Operation::Sign].into(), destination: DestinationKind::Pipe, field: None, lifetime: Lifetime::Standing, created: t0() };
    grants.put(g.clone()).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(FileGrants::new(&path).list().unwrap(), vec![g.clone()]);
    assert!(grants.remove(&g.id).unwrap());
    assert!(!grants.remove(&g.id).unwrap());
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

    let spath = tmp.path().join("settings.json");
    let mut settings = FileSettings::new(&spath);
    let scope = Scope::Folder { backend: BackendId("vault".into()), path: vec!["Work".into()] };
    settings.set(&scope, Some(Setting::Never)).unwrap();
    assert_eq!(FileSettings::new(&spath).get(&scope).unwrap(), Some(Setting::Never));
    settings.set(&scope, None).unwrap();
    assert_eq!(settings.get(&scope).unwrap(), None);

    // A policy over a broken settings store denies.
    fs::write(&spath, b"{").unwrap();
    let log = MemorySink::default();
    let mut policy = Policy::new(Box::new(MemCatalog::from_fixture()), Box::new(FileSettings::new(&spath)), Box::new(MemoryGrants::default()), Audit::open(Box::new(log)).unwrap());
    assert_eq!(denied(policy.decide(&session("s1"), &own(), login("e1"), t0())), DenyReason::StoreUnavailable);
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
    rig.policy.set_never(&Consumer::Person, Scope::Folder { backend: BackendId("vault".into()), path: vec!["Archive".into()] }, t).unwrap();
    let allowance = allowed(rig.policy.decide(&session("s1"), &own(), login("e1"), t));
    rig.catalog.0.lock().unwrap().0.iter_mut().find(|i| i.item.id.0 == "e1").unwrap().folder = vec!["Archive".into()];
    assert_eq!(rig.policy.confirm_use(allowance, &own(), t).unwrap_err(), DenyReason::SettingNever);
}

#[test]
fn a_symlinked_store_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let real = tmp.path().join("real.json");
    fs::write(&real, b"[]").unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
    let link = tmp.path().join("grants.json");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(FileGrants::new(&link).list().is_err());
    assert!(FileSettings::new(&link).all().is_err());
}

#[test]
fn a_package_cannot_fill_a_space_it_does_not_own() {
    let mut rig = Rig::new();
    let t = t0();
    let fill = |space| request("e1", Operation::UseLogin, Destination::Fill { space, field: "login.password".into() });
    let mine: std::collections::BTreeSet<SpaceId> = [2].into();
    // Not even a prompt for someone else's window.
    assert_eq!(denied(rig.policy.decide(&package("aaaa1111"), &mine, fill(7), t)), DenyReason::NotOwnSpace);
    assert_eq!(rig.last()["reason"], "not_own_space");
    assert!(rig.policy.pending().is_empty());
    // A standing grant for its own space does not carry it into another's.
    let prompt = match rig.policy.decide(&package("aaaa1111"), &mine, fill(2), t) {
        Decision::Ask { ticket } => ticket,
        other => panic!("{other:?}"),
    };
    rig.answer(&prompt, Choice::Standing, t).unwrap();
    assert_eq!(denied(rig.policy.decide(&package("aaaa1111"), &mine, fill(7), t)), DenyReason::NotOwnSpace);
    // The next run numbers its space 5: the slot's grant still holds there.
    let next: std::collections::BTreeSet<SpaceId> = [5].into();
    allowed(rig.policy.decide(&package("aaaa1111"), &next, fill(5), t));
    // A space that changes hands between decide and the handover stops it.
    let allowance = allowed(rig.policy.decide(&package("aaaa1111"), &mine, fill(2), t));
    assert_eq!(rig.policy.confirm_use(allowance, &next, t).unwrap_err(), DenyReason::NotOwnSpace);
    // A session's always-allow cannot be a fill without a field.
    let change = Change::CreateStanding { holder: Holder::AnySession, item: item_ref("e1"), operations: [Operation::UseLogin].into(), destination: DestinationKind::Fill, field: None };
    assert_eq!(rig.policy.request_change(&Consumer::Person, change, t).unwrap_err(), DenyReason::Malformed);
}

#[test]
fn a_fill_grant_is_for_its_field_only() {
    let mut rig = Rig::new();
    let t = t0();
    let fill = |field: &str| request("e1", Operation::UseLogin, Destination::Fill { space: 2, field: field.into() });
    rig.grant(&package("aaaa1111"), fill("login.password"), Choice::Standing, t);
    assert_eq!(rig.standing.list().unwrap()[0].field.as_deref(), Some("login.password"));
    allowed(rig.policy.decide(&package("aaaa1111"), &own(), fill("login.password"), t));
    assert!(matches!(rig.policy.decide(&package("aaaa1111"), &own(), fill("search.query"), t), Decision::Ask { .. }));
    assert!(matches!(rig.policy.decide(&package("aaaa1111"), &own(), request("e1", Operation::UseLogin, Destination::Pipe), t), Decision::Ask { .. }));
    // A fill grant planted without a field is refused by the file store.
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("grants.json");
    let mut g = rig.standing.list().unwrap()[0].clone();
    g.field = None;
    fs::write(&path, serde_json::to_vec(&vec![g]).unwrap()).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(FileGrants::new(&path).list().is_err());
}
