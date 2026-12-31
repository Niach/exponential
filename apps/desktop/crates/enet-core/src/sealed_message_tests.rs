//! What the writer puts into the envelope. The fixture's reading cases are
//! replayed through the facade: `exponential-net-ffi/tests/sealed_file_fixture.rs`.

use serde_json::json;

use super::*;
use crate::sealed::{generate_tree_key, TreeKey};

const ROOT: &str = "11111111-1111-4111-8111-111111111111";

fn file(n: u8) -> SealedFile {
    SealedFile {
        object: object(n),
        name: format!("{n}.png"),
        content_type: "image/png".into(),
        width: Some(640),
        height: None,
        duration_ms: None,
        poster: None,
    }
}

fn object(n: u8) -> SealedObject {
    SealedObject {
        attachment_id: format!("aaaaaaaa-0000-4000-8000-0000000000{n:02x}"),
        entry: FileEntry { file_id: b64url_encode(&[n; 16]), key: b64url_encode(&[n; 32]), size: n as u64 },
    }
}

fn person() -> SealedRow {
    SealedRow { root_id: ROOT.into(), author_kind: "user".into(), author_id: Some("u".into()), author_session_id: None }
}

fn plaintext(tree: &TreeKey, value: &str, info: &str) -> Value {
    let sealed = b64url_decode(value.rsplit(':').next().unwrap()).unwrap();
    serde_json::from_slice(&open_info(&tree.secret, &sealed, info.as_bytes()).unwrap()).unwrap()
}

#[test]
fn the_envelope_holds_exactly_the_contracts_fields() {
    let tree = generate_tree_key();
    let with_poster = SealedFile { width: Some(0), duration_ms: Some(1500), poster: Some(object(2)), ..file(1) };
    let body = seal_message(&tree.public, 7, ROOT, "u", "", &[with_poster]).unwrap();
    assert!(body.starts_with("exp-sealed:v2:7:"));
    let one = object(1).entry;
    let two = object(2).entry;
    let files = json!([{
        "attachmentId": object(1).attachment_id, "fileId": one.file_id, "key": one.key, "size": 1,
        "name": "1.png", "type": "image/png", "durationMs": 1500,
        "poster": {"attachmentId": object(2).attachment_id, "fileId": two.file_id, "key": two.key, "size": 2},
    }]);
    assert_eq!(plaintext(&tree, &body, MESSAGE_INFO), json!({"rootId": ROOT, "sender": "u", "text": "", "files": files}));

    let card = json!({"kind": "question", "text": "?", "sealed": "stale"});
    let sealed = seal_file_card(&tree.public, 7, ROOT, &card, &[file(3)], &[]).unwrap();
    let inside = plaintext(&tree, sealed["sealed"].as_str().unwrap(), CARD_INFO);
    assert_eq!(inside, json!({"rootId": ROOT, "card": {"kind": "question", "text": "?"}, "files": sealed_files_json(&[file(3)])}));
    let answered = seal_file_card(&tree.public, 7, ROOT, &card, &[file(3)], &[object(3).attachment_id]).unwrap();
    assert_eq!(plaintext(&tree, answered["sealed"].as_str().unwrap(), CARD_INFO)["answerFiles"], json!([object(3).attachment_id]));

    // Every sealing draws its own ephemeral key.
    let seal = || seal_message(&tree.public, 7, ROOT, "u", "", &[file(1)]).unwrap();
    assert_ne!(seal(), seal());
}

#[test]
fn the_writer_refuses_what_a_reader_would() {
    let tree = generate_tree_key();
    let message = |epoch, files: &[SealedFile]| seal_message(&tree.public, epoch, ROOT, "u", "hi", files);
    let same_key = {
        let mut other = file(2);
        other.object.entry.key = object(1).entry.key;
        other
    };
    let changed = |change: fn(&mut SealedFile)| {
        let mut one = file(1);
        change(&mut one);
        one
    };
    for bad in [
        vec![],
        (0..=MAX_FILES as u8).map(file).collect(),
        vec![file(1), file(1)],
        vec![file(1), same_key],
        vec![changed(|f| f.name = "x".repeat(MAX_NAME_LENGTH + 1))],
        vec![changed(|f| f.object.attachment_id = f.object.attachment_id.to_uppercase())],
        vec![changed(|f| f.object.entry.size = MAX_FILE_BYTES + 1)],
        vec![changed(|f| f.object.entry.key.push('='))],
        vec![changed(|f| f.poster = Some(f.object.clone()))],
    ] {
        assert_eq!(message(1, &bad), Err(SealError::Files));
    }
    assert!(message(1, &(0..MAX_FILES as u8).map(file).collect::<Vec<_>>()).is_ok());
    assert_eq!(message(0, &[file(1)]), Err(SealError::Epoch));
    assert_eq!(message(SEAL_EPOCH_MAX + 1, &[file(1)]), Err(SealError::Epoch));
    assert_eq!(seal_message(&[0; 32], 1, ROOT, "u", "hi", &[file(1)]), Err(SealError::TreeKey));

    let card = |card: Value, answers: &[String]| seal_file_card(&tree.public, 1, ROOT, &card, &[file(1)], answers).map(|_| ());
    assert_eq!(card(json!([]), &[]), Err(SealError::Card));
    assert_eq!(card(json!({"text": "no kind"}), &[]), Err(SealError::Card));
    for bad in [json!(null), json!({"label": "web-a"}), json!({"attachmentId": object(2).attachment_id})] {
        assert_eq!(card(json!({"kind": "question", "pictures": [bad]}), &[]), Err(SealError::Picture));
    }
    assert_eq!(card(json!({"kind": "question"}), &[object(2).attachment_id]), Err(SealError::AnswerFile));
}

#[test]
fn the_deepest_card_the_writer_takes_opens_again() {
    let tree = generate_tree_key();
    let keys = |epoch| (epoch == 1).then_some(tree.secret);
    // `depth` levels, the card itself included.
    let arrays = |depth: usize| {
        let inside = "[".repeat(depth - 1) + &"]".repeat(depth - 1);
        parse_host_json(&format!(r#"{{"kind":"question","deep":{inside}}}"#))
    };
    let objects = |depth: usize| {
        let inside = r#"{"a":"#.repeat(depth - 1) + "1" + &"}".repeat(depth - 1);
        parse_host_json(&format!(r#"{{"kind":"question","deep":{inside}}}"#))
    };
    for answers in [vec![], vec![object(1).attachment_id]] {
        let seal = |card: &Value| seal_file_card(&tree.public, 1, ROOT, card, &[file(1)], &answers);
        for card in [arrays(MAX_CARD_DEPTH).unwrap(), objects(MAX_CARD_DEPTH).unwrap()] {
            let opened = open_file_card(&seal(&card).unwrap(), ROOT, &keys);
            assert_eq!((opened.status, &opened.card), (MessageStatus::Opened, &card));
            // The app gets it as JSON, and seals it again with an answer.
            assert_eq!(parse_host_json(&opened.card.to_string()).as_ref(), Some(&card));
        }
        // One level more still reads as a card alone, but not in its envelope.
        for card in [arrays(MAX_CARD_DEPTH + 1).unwrap(), objects(MAX_CARD_DEPTH + 1).unwrap()] {
            assert_eq!(seal(&card), Err(SealError::Card));
        }
    }
    assert_eq!(arrays(MAX_CARD_DEPTH + 2), None);
}

#[test]
fn a_host_json_never_carries_half_a_pair() {
    let read = |json: &str| parse_host_json(json).unwrap();
    assert_eq!(read(r#"{"a\ud83d":["\ude00!","\uD83D\uDE00","\ud83d\ud83d\ude00","\\ud83d","\\\ud83d"]}"#), json!({
        "a\u{fffd}": ["\u{fffd}!", "\u{1f600}", "\u{fffd}\u{1f600}", "\\ud83d", "\\\u{fffd}"]
    }));
    assert_eq!(read(r#""\ud83d\n\ud83dé""#), json!("\u{fffd}\n\u{fffd}é"));
    for bad in ["", "{", r#""\ud83"#, r#""\"#, r#""\ud8é""#, "\"\\é\""] {
        assert_eq!(parse_host_json(bad), None);
    }
}

#[test]
fn no_text_shows_a_key() {
    let tree = generate_tree_key();
    let keys = |epoch| (epoch == 1).then_some(tree.secret);
    let with_poster = SealedFile { poster: Some(object(2)), ..file(1) };
    let body = seal_message(&tree.public, 1, ROOT, "u", "hi", std::slice::from_ref(&with_poster)).unwrap();
    let card = seal_file_card(&tree.public, 1, ROOT, &json!({"kind": "question"}), std::slice::from_ref(&with_poster), &[]).unwrap();
    let message = open_message(&body, &person(), &keys);
    assert_eq!(message.files.as_deref(), Some(&[with_poster][..]));
    let shown = format!("{message:?} {:?} {:?}", open_file_card(&card, ROOT, &keys), shown_files(message.files.as_deref().unwrap(), None));
    for n in [1, 2] {
        assert!(!shown.contains(&object(n).entry.key));
    }
}
