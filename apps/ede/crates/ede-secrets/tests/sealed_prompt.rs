//! #EDE-316 (review S4): the sealed prompt reads the policy's own prompt,
//! hashes it with the policy's own function, and offers what the policy
//! takes; anything it would have to cut or strip is refused whole.

mod policy_common;

use ede_secrets::{
    adapter::{BackendId, ItemId, ItemKind},
    grants::Holder,
    policy::*,
    sealed::*,
};
use policy_common::*;

/// One prompt, every field fixed.
fn fixed() -> Prompt {
    let subject = PromptSubject::Use {
        consumer: Consumer::from_channel("session", Some("s-1"), None).unwrap(),
        item: ShownItem { backend: "vault".into(), backend_name: "Passwords.kdbx".into(), id: "e1".into(), name: "Forge".into(), folder: vec!["Work".into(), "Git".into()], marked: false },
        operation: Operation::UseLogin,
        destination: Destination::Fill { space: 2, field: "password".into() },
        readable: Readable::Value,
        payload_sha256: None,
        facts: Facts::default(),
    };
    let mut prompt = Prompt { ticket: TicketId([1; 32]), subject, nonce: Nonce([2; 32]), expires: UnixTime(1_700_000_000), digest: Digest([0; 32]) };
    prompt.digest = prompt.compute_digest();
    prompt
}

/// The digest's bytes are pinned: they moved once, deliberately, when the
/// shown item gained its folder (review W5); before that the refactor that
/// made the prompt's side share the function kept #237's bytes (713771c4:
/// b11204fb…4787 without the folder).
#[test]
fn a_prompts_digest_is_what_it_was() {
    assert_eq!(fixed().digest.to_string(), PINNED);
}

const PINNED: &str = "14d49f92b47c40060b8c6db84947fd466934fe0b73ab1ddb0038a442b52fd28b";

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
        let answer: PromptAnswer = serde_json::from_slice(&serde_json::to_vec(&PromptAnswer { ticket: read.ticket, digest: read.compute_digest(), choice: AnswerChoice::Once, window: None }).unwrap()).unwrap();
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
    assert!(matches!(with(&readable).unwrap_err(), Refusal::NotThePolicys(_)));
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

/// Review W4: one prompt changed into what the policy never asks, digest
/// recomputed: refused before anything shows.
#[test]
fn a_prompt_the_policy_never_makes_is_refused_even_with_its_digest() {
    let refused = |p: Prompt| {
        let mut p = p;
        p.digest = p.compute_digest();
        match ShownPrompt::from_frame(&approve_frame(&p, None)) {
            Err(Refusal::NotThePolicys(_)) => {}
            other => panic!("{:?}: {other:?}", p.subject),
        }
    };
    let item = || ShownItem { backend: "vault".into(), backend_name: "Passwords.kdbx".into(), id: "e1".into(), name: "Forge".into(), folder: vec![], marked: false };
    let use_ = |consumer: Consumer, operation: Operation, destination: Destination, payload: Option<String>| Prompt {
        subject: PromptSubject::Use { consumer, item: item(), operation, readable: operation.readable(), destination, payload_sha256: payload, facts: Facts::default() },
        ..fixed()
    };
    let hash = Some("ab".repeat(32));
    // use:login with readable no.
    let mut p = fixed();
    if let PromptSubject::Use { readable, .. } = &mut p.subject {
        *readable = Readable::No;
    }
    refused(p);
    refused(use_(session("s1"), Operation::UseLogin, Destination::Clipboard, None));
    refused(use_(session("s1"), Operation::Reveal, Destination::View, None));
    refused(use_(package("aaaa1111"), Operation::UseLogin, Destination::Pipe, None));
    refused(use_(session("s1"), Operation::Sign, Destination::Pipe, None));
    refused(use_(session("s1"), Operation::UseLogin, Destination::Pipe, hash.clone()));
    refused(use_(session("s1"), Operation::Sign, Destination::Pipe, Some("AB".repeat(32))));
    refused(use_(session("s1"), Operation::GrantCreate, Destination::Pipe, None));
    // Standing rules.
    let standing = |holder: Holder, operations: &[Operation], destination: DestinationKind, field: Option<&str>, shown: Option<ShownItem>| {
        let operations: std::collections::BTreeSet<Operation> = operations.iter().copied().collect();
        let readable = operations.iter().map(|o| o.readable()).max();
        let change = Change::CreateStanding { holder, item: item_ref("e1"), operations, destination, field: field.map(Into::into) };
        Prompt { subject: PromptSubject::Change { change, item: shown, readable }, ..fixed() }
    };
    let app = || Holder::Package { id: "forge-wrapper".into(), hash: "aaaa1111".into() };
    let other = ShownItem { id: "t1".into(), ..item() };
    refused(standing(Holder::AnySession, &[Operation::UseLogin], DestinationKind::Pipe, None, Some(other)));
    refused(standing(Holder::AnySession, &[Operation::UseLogin], DestinationKind::Pipe, None, None));
    refused(standing(Holder::Person, &[Operation::UseLogin], DestinationKind::Pipe, None, Some(item())));
    refused(standing(Holder::Session { id: SessionId("s1".into()) }, &[Operation::UseLogin], DestinationKind::Pipe, None, Some(item())));
    refused(standing(Holder::AnySession, &[Operation::Reveal], DestinationKind::View, None, Some(item())));
    refused(standing(Holder::AnySession, &[Operation::UseLogin], DestinationKind::Clipboard, None, Some(item())));
    refused(standing(app(), &[Operation::UseLogin], DestinationKind::Fill, None, Some(item())));
    refused(standing(app(), &[Operation::UseLogin], DestinationKind::Pipe, None, Some(item())));
    refused(standing(Holder::AnySession, &[Operation::UseLogin], DestinationKind::Pipe, Some("password"), Some(item())));
    refused(standing(Holder::AnySession, &[], DestinationKind::Pipe, None, Some(item())));
    let mut wrong_readable = standing(Holder::AnySession, &[Operation::UseLogin, Operation::UseTotp], DestinationKind::Pipe, None, Some(item()));
    if let PromptSubject::Change { readable, .. } = &mut wrong_readable.subject {
        *readable = Some(Readable::Code);
    }
    refused(wrong_readable);
    // A setting of one item showing another, of a folder showing one.
    let setting = |scope: Scope, shown: Option<ShownItem>| Prompt { subject: PromptSubject::Change { change: Change::SetSetting { scope, setting: Some(Setting::Ask) }, item: shown, readable: None }, ..fixed() };
    refused(setting(Scope::Item { backend: BackendId("vault".into()), id: ItemId("t1".into()) }, Some(item())));
    refused(setting(Scope::Folder { backend: BackendId("vault".into()), path: vec!["Work".into()] }, Some(item())));
    // And what the policy does make passes.
    let mut ok = standing(app(), &[Operation::UseLogin], DestinationKind::Fill, Some("password"), Some(item()));
    ok.digest = ok.compute_digest();
    assert!(ShownPrompt::from_frame(&approve_frame(&ok, None)).is_ok());
}

/// Items whose names the prompt once refused (#EDE-316 re-check): a cut
/// that ends on a space, an empty folder name, an escaped form longer than
/// the prompt's cap, a name that is the placeholder.
fn hard_items(rig: &Rig) {
    let item = |id: &str, name: String, folder: Vec<String>| ItemInfo { item: item_ref(id), name, kind: ItemKind::Login, folder };
    let mut catalog = rig.catalog.0.lock().unwrap();
    catalog.0.push(item("h1", "Hetzner Console ".repeat(20), vec!["Work".into()]));
    catalog.0.push(item("h2", "Forge".into(), vec![String::new(), "Git".into()]));
    catalog.0.push(item("h3", "\u{200b}".repeat(40), vec!["\u{1f600}".repeat(30)]));
    catalog.0.push(item("h4", NO_NAME.into(), vec![]));
    catalog.0.push(item("h5", String::new(), vec![" ".repeat(200)]));
}

const HARD: [&str; 5] = ["h1", "h2", "h3", "h4", "h5"];

/// Review W4: every prompt the policy makes over the fixture's items, for
/// every consumer, operation, destination and standing rule it takes, is
/// one the sealed prompt shows: the policy's rules and the prompt's
/// [`ShownPrompt::well_formed`] cannot drift apart.
#[test]
fn every_prompt_the_policy_makes_is_well_formed() {
    let t = t0();
    let items: Vec<String> = fixture()["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap().to_string()).chain(HARD.map(String::from)).collect();
    let space = *own().iter().next().unwrap();
    let destinations = [Destination::Pipe, Destination::Fill { space, field: "password".into() }, Destination::Clipboard, Destination::View];
    let operations = [Operation::UseLogin, Operation::UseTotp, Operation::UsePasskey, Operation::Sign, Operation::Reveal];
    let (mut uses, mut changes) = (0, 0);
    for consumer in [session("s1"), package("aaaa1111"), person()] {
        for id in &items {
            for operation in operations {
                for destination in &destinations {
                    let mut rig = Rig::new();
                    hard_items(&rig);
                    if let Decision::Ask { ticket } = rig.policy.decide(&consumer, &own(), &clean(), request(id, operation, destination.clone()), t) {
                        shown(&ticket);
                        uses += 1;
                    }
                }
            }
        }
    }
    let holders = [Holder::AnySession, Holder::Package { id: "forge-wrapper".into(), hash: "aaaa1111".into() }, Holder::Person, Holder::Session { id: SessionId("s1".into()) }];
    let sets: Vec<Vec<Operation>> = operations.iter().map(|o| vec![*o]).chain([vec![Operation::UseLogin, Operation::UseTotp]]).collect();
    let mut rig = Rig::new();
    hard_items(&rig);
    for holder in &holders {
        for id in &items {
            for ops in &sets {
                for destination in [DestinationKind::Pipe, DestinationKind::Fill, DestinationKind::Clipboard, DestinationKind::View] {
                    for field in [None, Some("password".to_string())] {
                        let change = Change::CreateStanding { holder: holder.clone(), item: item_ref(id), operations: ops.iter().copied().collect(), destination, field };
                        if let Ok(prompt) = rig.policy.request_change(&person(), change, t) {
                            shown(&prompt);
                            changes += 1;
                        }
                    }
                }
            }
        }
    }
    for id in &items {
        if let Ok(prompt) = rig.policy.request_change(&person(), Change::SetSetting { scope: Scope::Item { backend: BackendId("vault".into()), id: ItemId(id.clone()) }, setting: Some(Setting::Ask) }, t) {
            shown(&prompt);
            changes += 1;
        }
    }
    for path in [vec![], vec!["Work".to_string()], vec!["Work".into(), "Git".into()]] {
        shown(&rig.policy.request_change(&person(), Change::SetSetting { scope: Scope::Folder { backend: BackendId("vault".into()), path }, setting: None }, t).unwrap());
        changes += 1;
    }
    assert!(uses >= 15 && changes >= 15, "the sweep made {uses} use and {changes} change prompts");
}

/// Review W5 and W6: the folder is shown and in the digest; an empty name
/// is the policy's NO_NAME, marked, and shows.
#[test]
fn the_folder_is_shown_and_an_item_without_a_name_can_be_asked_about() {
    let mut rig = Rig::new();
    let prompt = rig.ask(&session("s1"), login("e1"), t0());
    let PromptSubject::Use { item, .. } = &prompt.subject else { unreachable!() };
    assert_eq!(item.folder, ["Work", "Git"]);
    let mut moved = prompt.clone();
    if let PromptSubject::Use { item, .. } = &mut moved.subject {
        item.folder = vec!["Private".into()];
    }
    assert_eq!(ShownPrompt::from_frame(&approve_frame(&moved, None)).unwrap_err(), Refusal::Digest, "the folder is in the digest");
    rig.catalog.0.lock().unwrap().0.push(ItemInfo { item: item_ref("x1"), name: String::new(), kind: ItemKind::Login, folder: vec![] });
    let prompt = rig.ask(&session("s1"), login("x1"), t0());
    let PromptSubject::Use { item, .. } = &prompt.subject else { unreachable!() };
    assert_eq!((item.name.as_str(), item.marked), (NO_NAME, true));
    assert_eq!(shown(&prompt).compute_digest(), prompt.digest);
}

/// #EDE-316 re-check: whatever a name is, what the policy makes of it is
/// a text the prompt shows, marked exactly when the policy changed it:
/// the named cases, then a sweep of generated names (long runs of spaces,
/// emoji, hidden and right-to-left characters, backslashes, `…`).
#[test]
fn every_text_the_policy_makes_is_one_the_prompt_takes() {
    let check = |raw: &str| {
        let (shown, marked) = shown_text(raw);
        assert_eq!(shown_valid(&shown), Some(marked), "{raw:?} → {shown:?}");
        assert!(shown.chars().count() <= MAX_SHOWN, "{raw:?}");
        assert_eq!(was_cut(&shown), raw.chars().count() > MAX_TEXT || escaped_text(raw).chars().count() > MAX_SHOWN, "{raw:?} cut");
        if marked {
            assert!(!display_safe(&shown) || shown == NO_NAME, "a changed text reads like a name: {shown:?}");
        }
    };
    let named = [
        "Hetzner Console ".repeat(20),
        format!("{} ", "a".repeat(127)),
        format!("{}  b", "a".repeat(126)),
        "\u{200b}".repeat(40),
        "\u{1f600}".repeat(30),
        "\u{1f600}".repeat(200),
        " ".repeat(300),
        String::new(),
        NO_NAME.to_string(),
        "(no name)\u{2028}".to_string(),
        "Bank\u{2028}…".to_string(),
        "ab…".to_string(),
        "x\\y".to_string(),
        "\u{5de}\u{5e4}\u{5ea}\u{5d7} work".to_string(),
    ];
    for raw in &named {
        check(raw);
    }
    // A name a real NO_NAME is shown escaped, never like an empty one.
    assert_ne!(shown_text(NO_NAME).0, NO_NAME);
    // Generated names, a fixed sequence.
    let alphabet = ['a', 'Z', ' ', ' ', '…', '\\', '(', '\u{2028}', '\u{200b}', '\u{202e}', '\u{1f600}', '\u{5d0}', '\u{301}', '\u{640}', '\u{ad}', '\u{fe0f}', '1', '}', 'u', '{'];
    let mut seed: u64 = 0x5eed_1234_abcd_ef01;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..4000 {
        let len = (next() % 300) as usize;
        let raw: String = (0..len).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect();
        check(&raw);
    }
}
