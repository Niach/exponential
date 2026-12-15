//! #EDE-316 (review S4): the sealed prompt reads the policy's own prompt,
//! hashes it with the policy's own function, and offers what the policy
//! takes; anything it would have to cut or strip is refused whole.

mod policy_common;

use ede_secrets::{
    adapter::{BackendId, ItemId},
    grants::Holder,
    policy::*,
    sealed::*,
};
use policy_common::*;

/// One prompt, every field fixed.
fn fixed() -> Prompt {
    let subject = PromptSubject::Use {
        consumer: Consumer::from_channel("session", Some("s-1"), None).unwrap(),
        item: ShownItem { backend: "vault".into(), backend_name: "Passwords.kdbx".into(), id: "e1".into(), name: "Forge".into(), marked: false },
        operation: Operation::UseLogin,
        destination: Destination::Fill { space: 2, field: "password".into() },
        readable: Readable::Value,
        payload_sha256: None,
    };
    let mut prompt = Prompt { ticket: TicketId([1; 32]), subject, nonce: Nonce([2; 32]), expires: UnixTime(1_700_000_000), digest: Digest([0; 32]) };
    prompt.digest = prompt.compute_digest();
    prompt
}

/// The digest's bytes did not move with the refactor that made the
/// prompt's side share the function (pinned on #237's head, 713771c4).
#[test]
fn a_prompts_digest_is_what_it_was() {
    assert_eq!(fixed().digest.to_string(), PINNED);
}

const PINNED: &str = "b11204fb59a66ad2c66d79ebd9e83c81df18bb32d2a53c08eb402066cc804787";

fn shown(prompt: &Prompt) -> ShownPrompt {
    ShownPrompt::from_frame(&approve_frame(prompt, Some(Position { index: 1, of: 3 }))).expect("the prompt shows").0
}

#[test]
fn the_prompt_reads_the_policys_prompt_and_its_answer_is_taken() {
    let mut rig = Rig::new();
    let t = t0();
    for (consumer, request, offered) in [
        (session("s1"), login("e1"), vec![AnswerChoice::Deny, AnswerChoice::Once, AnswerChoice::Session]),
        (package("aaaa1112"), request("e1", Operation::UseLogin, Destination::Fill { space: *own().iter().next().unwrap(), field: "password".into() }), vec![AnswerChoice::Deny, AnswerChoice::Once, AnswerChoice::Standing]),
        (session("s2"), sign("k1"), vec![AnswerChoice::Deny, AnswerChoice::Once, AnswerChoice::Session]),
        (person(), request("e1", Operation::Reveal, Destination::View), vec![AnswerChoice::Deny, AnswerChoice::Once]),
    ] {
        let prompt = rig.ask(&consumer, request, t);
        let read = shown(&prompt);
        assert_eq!(read.compute_digest(), prompt.digest);
        assert_eq!(read.offered(), offered);
        // The answer as the prompt writes it is what the policy takes.
        let answer: PromptAnswer = serde_json::from_slice(&serde_json::to_vec(&PromptAnswer { ticket: read.ticket, digest: read.compute_digest(), choice: AnswerChoice::Once }).unwrap()).unwrap();
        let proof = rig.seat.answered(&prompt, answer.choice.answer());
        let Answer::Use(choice) = answer.choice.answer() else { unreachable!() };
        assert!(matches!(rig.policy.approve(answer.ticket, answer.digest, choice, proof, t), Ok(Approval::Granted { .. })));
    }
    let change = Change::CreateStanding { holder: Holder::AnySession, item: item_ref("e1"), operations: [Operation::UseLogin].into(), destination: DestinationKind::Pipe, field: None };
    let prompt = rig.policy.request_change(&person(), change, t).unwrap();
    let read = shown(&prompt);
    assert_eq!(read.compute_digest(), prompt.digest);
    assert_eq!(read.offered(), [AnswerChoice::Refuse, AnswerChoice::Accept]);
}

#[test]
fn a_prompt_changed_after_its_digest_shows_nothing() {
    let prompt = fixed();
    let mut frame: serde_json::Value = serde_json::from_slice(&approve_frame(&prompt, None)).unwrap();
    frame["prompt"]["subject"]["item"]["name"] = "Forge (work)".into();
    assert_eq!(ShownPrompt::from_frame(&serde_json::to_vec(&frame).unwrap()).unwrap_err(), Refusal::Digest);
    let mut frame: serde_json::Value = serde_json::from_slice(&approve_frame(&prompt, None)).unwrap();
    frame["prompt"]["operation_text"] = "Read it".into();
    assert_eq!(ShownPrompt::from_frame(&serde_json::to_vec(&frame).unwrap()).unwrap_err(), Refusal::Unreadable);
    let frame = approve_frame(&prompt, Some(Position { index: 4, of: 3 }));
    assert_eq!(ShownPrompt::from_frame(&frame).unwrap_err(), Refusal::Position);
}

/// Review S2: what would have to be cut, stripped or could write its own
/// lines is refused, even with a digest over it.
#[test]
fn a_text_that_fails_the_display_rule_is_refused_not_cut() {
    let with = |f: &dyn Fn(&mut Prompt)| {
        let mut p = fixed();
        f(&mut p);
        p.digest = p.compute_digest();
        ShownPrompt::from_frame(&approve_frame(&p, None))
    };
    let name = |n: &str| {
        let n = n.to_string();
        move |p: &mut Prompt| {
            if let PromptSubject::Use { item, .. } = &mut p.subject {
                item.name = n.clone();
            }
        }
    };
    for raw in ["Fix\u{2028}the\u{2029}flow", "Hetz\u{ad}ner", "a\u{e0041}", "\u{202e}nigol"] {
        assert_eq!(with(&name(raw)).unwrap_err(), Refusal::Text("the item's name"), "{raw:?}");
    }
    assert_eq!(with(&name(&"a".repeat(10_000))).unwrap_err(), Refusal::Text("the item's name"));
    assert_eq!(with(&name(&"a".repeat(MAX_TEXT + 1))).unwrap_err(), Refusal::Text("the item's name"));
    // As the policy escapes it, and marked: shown escaped.
    let escape = |raw: &str| {
        let (n, marked) = shown_text(raw);
        move |p: &mut Prompt| {
            if let PromptSubject::Use { item, .. } = &mut p.subject {
                item.name = n.clone();
                item.marked = marked;
            }
        }
    };
    assert!(with(&escape("Fix\u{2028}the flow")).is_ok());
    // Escaped but not marked, or marked when nothing was escaped.
    let unmarked = |p: &mut Prompt| {
        escape("Fix\u{2028}the flow")(p);
        if let PromptSubject::Use { item, .. } = &mut p.subject {
            item.marked = false;
        }
    };
    assert_eq!(with(&unmarked).unwrap_err(), Refusal::Text("the item's mark"));
    let field = |p: &mut Prompt| {
        if let PromptSubject::Use { destination, .. } = &mut p.subject {
            *destination = Destination::Fill { space: 2, field: "pass\u{2028}word".into() };
        }
    };
    assert_eq!(with(&field).unwrap_err(), Refusal::Text("the field"));
    let readable = |p: &mut Prompt| {
        if let PromptSubject::Use { readable, .. } = &mut p.subject {
            *readable = Readable::No;
        }
    };
    assert_eq!(with(&readable).unwrap_err(), Refusal::Inconsistent);
    let folder = Change::SetSetting { scope: Scope::Folder { backend: BackendId("vault".into()), path: vec!["Wo\u{200b}rk".into()] }, setting: Some(Setting::Ask) };
    let mut p = Prompt { subject: PromptSubject::Change { change: folder, item: None, readable: None }, ..fixed() };
    p.digest = p.compute_digest();
    assert_eq!(ShownPrompt::from_frame(&approve_frame(&p, None)).unwrap_err(), Refusal::Text("a folder"));
    let _ = ItemId("unused".into());
}

#[test]
fn a_password_frame_names_its_file_and_its_copies() {
    let frame = |file: &str, copies: u32| serde_json::to_vec(&serde_json::json!({"ticket": TicketId([3; 32]), "file": file, "copies": copies})).unwrap();
    assert_eq!(PasswordFrame::from_frame(&frame("Passwords.kdbx", 2)).unwrap().0.copies, 2);
    assert_eq!(PasswordFrame::from_frame(&frame("Pass\u{2028}words.kdbx", 2)).unwrap_err(), Refusal::Text("the file's name"));
    assert_eq!(PasswordFrame::from_frame(&frame("Passwords.kdbx", 0)).unwrap_err(), Refusal::Inconsistent);
}
