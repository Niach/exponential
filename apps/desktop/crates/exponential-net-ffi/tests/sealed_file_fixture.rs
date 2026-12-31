//! The WHOLE sealed-file fixture (packages/domain-contract/fixtures/sealed-file.json)
//! through the facade's free functions, as Swift/Kotlin call them: runs in
//! the push-only build too. A section, a case or a field of a case this file
//! does not read fails the test.
//!
//! The stored files are sealed here by a second, whole-file implementation
//! (`sealed_with`): the facade never takes a key. That the crate itself seals
//! these very bytes is checked in enet-core's `sealed_file_tests.rs`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use chacha20poly1305::{aead::Aead, aead::Payload, ChaCha20Poly1305, KeyInit};
use enet_core::{sealed_file as file, sealed_message as message};
use exponential_net_ffi::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// The fixture, and what of it was read.
struct Fixture {
    json: Value,
    read: RefCell<BTreeMap<String, usize>>,
}

/// One case and the fields of it that were read.
struct Case<'a> {
    json: &'a Value,
    read: RefCell<BTreeSet<&'a str>>,
}

impl Fixture {
    fn load() -> Self {
        let json = serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/sealed-file.json")).unwrap();
        Self { json, read: Default::default() }
    }

    fn section(&self, name: &str) -> &Value {
        self.read.borrow_mut().insert(name.into(), 0);
        &self.json[name]
    }

    /// Every case of a list; a field `check` leaves unread fails.
    fn each(&self, list: &str, mut check: impl FnMut(&Case, &str)) {
        self.read.borrow_mut().insert(list.into(), 0);
        for (i, json) in self.json[list].as_array().unwrap().iter().enumerate() {
            let case = Case { json, read: Default::default() };
            let name = json.get("name").or(json.get("type")).and_then(Value::as_str).map_or(format!("{i}"), str::to_string);
            let name = format!("{list}: {name}");
            check(&case, &name);
            let mut fields: BTreeSet<&str> = json.as_object().unwrap().keys().map(String::as_str).collect();
            fields.remove("name");
            assert_eq!(&fields - &case.read.borrow(), BTreeSet::new(), "unread fields of {name}");
            *self.read.borrow_mut().get_mut(list).unwrap() += 1;
        }
    }

    /// Nothing of the fixture is left, and no list was empty.
    fn all_read(&self) {
        let read = self.read.borrow();
        for (name, value) in self.json.as_object().unwrap() {
            if name == "$comment" {
                continue;
            }
            let count = read.get(name).unwrap_or_else(|| panic!("`{name}` is not replayed"));
            if name.ends_with("Cases") {
                assert_eq!(*count, value.as_array().unwrap().len(), "{name}");
                assert!(*count > 0, "{name}");
            }
        }
    }
}

impl<'a> Case<'a> {
    /// A field that may be missing.
    fn get(&self, field: &'static str) -> Option<&'a Value> {
        let value = self.json.get(field);
        if value.is_some() {
            self.read.borrow_mut().insert(field);
        }
        value
    }
    fn at(&self, field: &'static str) -> &'a Value {
        self.get(field).unwrap_or_else(|| panic!("no `{field}` in {}", self.json))
    }
    fn text(&self, field: &'static str) -> &'a str {
        self.at(field).as_str().unwrap()
    }
    fn number(&self, field: &'static str) -> Option<u64> {
        self.get(field).map(|v| v.as_u64().unwrap())
    }
    fn strings(&self, field: &'static str) -> Option<Vec<String>> {
        strings(self.at(field))
    }
    fn row(&self) -> EnetSealedRow {
        let row = self.at("row");
        let id = |field: &str| row[field].as_str().map(str::to_string);
        assert_eq!(row.as_object().unwrap().len(), 4);
        EnetSealedRow {
            root_id: id("rootId").unwrap(),
            author_kind: id("authorKind").unwrap(),
            author_id: id("authorId"),
            author_session_id: id("authorSessionId"),
        }
    }
}

fn strings(value: &Value) -> Option<Vec<String>> {
    value.as_array().map(|list| list.iter().map(|v| v.as_str().unwrap().to_string()).collect())
}

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let id = &generate_tree_key().public_key;
        let path = std::env::temp_dir().join(format!("exp-sealed-fixture-{id}"));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn at(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().into()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn unhex(text: &str) -> Vec<u8> {
    data_encoding::HEXLOWER.decode(text.as_bytes()).unwrap()
}

fn unb64(text: &str) -> Vec<u8> {
    data_encoding::BASE64URL_NOPAD.decode(text.as_bytes()).unwrap()
}

fn content(size: u64) -> Vec<u8> {
    (0..size).map(|i| (i * 31 + (i >> 8) + 7) as u8).collect()
}

/// The format once more, from the fixture's words alone.
fn sealed_with(key: &[u8], file_id: &[u8], plain: &[u8]) -> Vec<u8> {
    let cipher = ChaCha20Poly1305::new_from_slice(key).unwrap();
    let header = [b"EXPF\x01\x00\x01\x00\x00", file_id].concat();
    let blocks: Vec<&[u8]> = if plain.is_empty() { vec![b""] } else { plain.chunks(65536).collect() };
    let mut out = header.clone();
    for (i, block) in blocks.iter().enumerate() {
        let nonce = [&(i as u64).to_be_bytes()[..], &[0, 0, 0, (i + 1 == blocks.len()) as u8]].concat();
        out.extend(cipher.encrypt(nonce.as_slice().into(), Payload { msg: block, aad: &header }).unwrap());
    }
    out
}

fn status(s: EnetMessageStatus) -> &'static str {
    message::MessageStatus::from(s).as_str()
}

fn file_status(e: &EnetFileError) -> &'static str {
    match e {
        EnetFileError::Malformed => "malformed",
        EnetFileError::Unsupported => "unsupported",
        EnetFileError::WrongFile => "wrongFile",
        EnetFileError::Length => "length",
        EnetFileError::Refused => "refused",
        EnetFileError::TooLarge => "tooLarge",
        EnetFileError::Io { .. } => "io",
    }
}

fn object_json(o: &EnetSealedObject) -> Value {
    json!({"attachmentId": o.attachment_id, "fileId": o.entry.file_id, "key": o.entry.key, "size": o.entry.size})
}

fn file_json(f: &EnetSealedFile) -> Value {
    let mut out = object_json(&f.object);
    out["name"] = json!(f.name);
    out["type"] = json!(f.content_type);
    for (field, value) in [("width", f.width), ("height", f.height), ("durationMs", f.duration_ms)] {
        if let Some(value) = value {
            out[field] = json!(value);
        }
    }
    if let Some(poster) = &f.poster {
        out["poster"] = object_json(poster);
    }
    out
}

fn files_json(files: &Option<Vec<EnetSealedFile>>) -> Value {
    json!(files.as_ref().map(|files| files.iter().map(file_json).collect::<Vec<_>>()))
}

fn a_file(attachment_id: &str, name: &str, content_type: &str, entry: EnetFileEntry) -> EnetSealedFile {
    EnetSealedFile {
        object: EnetSealedObject { attachment_id: attachment_id.into(), entry },
        name: name.into(),
        content_type: content_type.into(),
        width: None,
        height: None,
        duration_ms: None,
        poster: None,
    }
}

const ROOT: &str = "11111111-1111-4111-8111-111111111111";
const ATTACHMENT: &str = "aaaaaaaa-0000-4000-8000-000000000001";

fn person() -> EnetSealedRow {
    EnetSealedRow { root_id: ROOT.into(), author_kind: "user".into(), author_id: Some("u".into()), author_session_id: None }
}

#[test]
fn replays_the_whole_sealed_file_fixture() {
    let fx = Fixture::load();
    let folder = Folder::new();
    let tree_keys: Value =
        serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/sealed-content.json")).unwrap();
    let keys = || -> Vec<EnetEpochKey> {
        let keys = tree_keys["keys"].as_object().unwrap();
        keys.iter().map(|(e, s)| EnetEpochKey { epoch: e.parse().unwrap(), secret: unhex(s.as_str().unwrap()) }).collect()
    };

    // The constants.
    assert_eq!(fx.section("format"), &json!({
        "magic": std::str::from_utf8(&file::FILE_MAGIC).unwrap(), "version": file::FILE_VERSION,
        "headerBytes": file::FILE_HEADER_BYTES, "blockBytes": file::FILE_BLOCK_BYTES, "tagBytes": file::FILE_TAG_BYTES,
    }));
    assert_eq!(fx.section("maxFileBytes"), &json!(file::MAX_FILE_BYTES));
    assert_eq!(fx.section("message"), &json!({
        "version": message::FILES_VERSION, "info": message::MESSAGE_INFO, "cardInfo": message::CARD_INFO,
        "maxFiles": message::MAX_FILES, "maxNameLength": message::MAX_NAME_LENGTH, "maxMeasure": message::MAX_MEASURE,
        "sessionSender": message::SESSION_SENDER, "cardOverlay": message::CARD_OVERLAY_FIELDS, "cardClosings": message::CARD_CLOSINGS,
    }));
    assert_eq!(fx.section("fileName"), &json!({
        "maxBytes": file::FILE_NAME_MAX_BYTES, "maxExtensionBytes": file::FILE_NAME_MAX_EXTENSION_BYTES, "fallback": file::FILE_NAME_FALLBACK,
    }));
    assert_eq!(fx.section("copy"), &json!({"filesRefused": message::FILES_REFUSED_TEXT}));
    assert_eq!(fx.section("displayTypes"), &json!({"picture": file::PICTURE_TYPES, "video": file::VIDEO_TYPES, "audio": file::AUDIO_TYPES}));
    assert_eq!(fx.section("downloadType"), &json!(file::DOWNLOAD_TYPE));

    // The file format.
    fx.each("lengthCases", |c, name| {
        assert_eq!(sealed_file_bytes(c.number("size").unwrap()), c.number("sealed").unwrap(), "{name}");
    });
    let mut entries = BTreeMap::new();
    let mut stored = BTreeMap::new();
    let (at_rest, target) = (folder.at("stored"), folder.at("target"));
    fx.each("fileCases", |c, name| {
        let entry = EnetFileEntry { file_id: c.text("fileId").into(), key: c.text("key").into(), size: c.number("size").unwrap() };
        let sealed = sealed_with(&unb64(&entry.key), &unb64(&entry.file_id), &content(entry.size));
        assert_eq!(sealed.len() as u64, c.number("sealedBytes").unwrap(), "{name}");
        assert_eq!(data_encoding::HEXLOWER.encode(&Sha256::digest(&sealed)), c.text("sealedSha256"), "{name}");
        if let Some(short) = c.get("sealed") {
            assert_eq!(sealed, unhex(short.as_str().unwrap()), "{name}");
        }
        fs::write(&at_rest, &sealed).unwrap();
        open_sealed_file(entry.clone(), at_rest.clone(), target.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(fs::read(&target).unwrap(), content(entry.size), "{name}");
        fs::remove_file(&target).unwrap();
        entries.insert(c.json["name"].as_str().unwrap().to_string(), entry);
        stored.insert(c.json["name"].as_str().unwrap().to_string(), sealed);
    });
    fx.each("refusedCases", |c, name| {
        let listed = c.text("file");
        let original = c.get("stored").map_or(&stored[listed], |other| &stored[other.as_str().unwrap()]).clone();
        let mut bytes = c.get("replace").map_or(original.clone(), |hex| unhex(hex.as_str().unwrap()));
        let block = |n: &Value| {
            let from = 25 + n.as_u64().unwrap() as usize * (65536 + 16);
            from..original.len().min(from + 65536 + 16)
        };
        if let Some(swap) = c.get("swap") {
            bytes[block(&swap[0])].copy_from_slice(&original[block(&swap[1])]);
            bytes[block(&swap[1])].copy_from_slice(&original[block(&swap[0])]);
        }
        if let Some(repeat) = c.get("repeat") {
            bytes[block(&repeat[1])].copy_from_slice(&original[block(&repeat[0])]);
        }
        if let Some(keep) = c.number("truncate") {
            bytes.truncate(keep as usize);
        }
        if let Some(more) = c.get("append") {
            bytes.extend(unhex(more.as_str().unwrap()));
        }
        if let Some(at) = c.number("flip") {
            bytes[at as usize] ^= 3;
        }
        let mut entry = entries[listed].clone();
        if let Some(key) = c.get("key") {
            entry.key = key.as_str().unwrap().into();
        }
        if let Some(size) = c.number("size") {
            entry.size = size;
        }
        fs::write(&at_rest, &bytes).unwrap();
        let refused = open_sealed_file(entry.clone(), at_rest.clone(), target.clone()).expect_err(name);
        assert_eq!(file_status(&refused), c.text("status"), "{name}");
        assert!(!format!("{refused} {refused:?}").contains(&entry.key), "{name}");
        // Neither the target nor a temporary file.
        let left: Vec<_> = fs::read_dir(&folder.0).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["stored"], "{name}");
    });

    // Messages.
    let mut sent = None;
    fx.each("messageCases", |c, name| {
        let body = c.text("body");
        let got = open_message(body.into(), c.row(), keys()).unwrap();
        assert_eq!(status(got.status), c.text("status"), "{name}");
        assert_eq!(json!(got.text), *c.at("text"), "{name}");
        assert_eq!(files_json(&got.files), *c.at("files"), "{name}");
        // An app from before v2 never shows it as text.
        if body.starts_with("exp-sealed:v2") {
            let old = open_body(body.into(), keys()).unwrap();
            assert_eq!((old.status, old.epoch, old.text), (EnetSealStatus::Unsupported, None, None), "{name}");
        }
        for f in got.files.iter().flatten() {
            assert!(!format!("{f:?}").contains(&f.object.entry.key), "{name}");
        }
        sent.get_or_insert(got.files);
    });
    let sent = sent.flatten().unwrap();
    fx.each("forgetCases", |c, name| {
        let back = open_message(c.text("returned").into(), c.row(), keys()).unwrap();
        let forget = sender_may_forget(sent.clone(), back.status, back.files, c.strings("attachmentIds"));
        assert_eq!(json!(forget), *c.at("forget"), "{name}");
    });

    // Cards.
    fx.each("cardCases", |c, name| {
        let got = open_file_card(c.at("card").to_string(), c.text("rootId").into(), keys()).unwrap();
        assert_eq!(status(got.status), c.text("status"), "{name}");
        assert_eq!(serde_json::from_str::<Value>(&got.card_json).unwrap(), *c.at("opened"), "{name}");
        assert_eq!(files_json(&got.files), *c.at("files"), "{name}");
        assert_eq!(json!(got.answer_files), *c.at("answerFiles"), "{name}");
    });
    fx.each("clearCases", |c, name| {
        let clear = clear_file_card(c.at("card").to_string()).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&clear).unwrap(), *c.at("clear"), "{name}");
    });
    fx.each("cardForgetCases", |c, name| {
        let back = open_file_card(c.at("returned").to_string(), c.text("rootId").into(), keys()).unwrap();
        let forget = sender_may_forget(sent.clone(), back.status, back.files, c.strings("attachmentIds"));
        assert_eq!(json!(forget), *c.at("forget"), "{name}");
    });

    // The writer. A Rust string cannot hold half a pair; a host's JSON can,
    // as an escape.
    fx.each("writtenCases", |c, name| {
        let units: Vec<u16> = c.at("units").as_array().unwrap().iter().map(|u| u.as_u64().unwrap() as u16).collect();
        let written = c.text("written");
        assert_eq!(String::from_utf16_lossy(&units), written, "{name}");
        let escaped: String = units.iter().map(|u| format!("\\u{u:04x}")).collect();
        let tree = generate_tree_key();
        let own = || vec![EnetEpochKey { epoch: 1, secret: tree.secret.clone() }];
        let entry = entries["one byte"].clone();
        let files = vec![a_file(ATTACHMENT, written, written, entry)];
        let body = seal_message(tree.public_key.clone(), 1, ROOT.into(), "u".into(), written.into(), files.clone()).unwrap();
        let opened = open_message(body, person(), own()).unwrap();
        assert_eq!((opened.text.as_deref(), opened.files.as_ref()), (Some(written), Some(&files)), "{name}");
        let card = format!(r#"{{"kind":"question","text":"{escaped}","options":[{{"{escaped}":"{escaped}"}}]}}"#);
        let sealed = seal_file_card(tree.public_key.clone(), 1, ROOT.into(), card, files.clone(), vec![]).unwrap();
        let opened = open_file_card(sealed, ROOT.into(), own()).unwrap();
        let want = json!({"kind": "question", "text": written, "options": [{written: written}]});
        assert_eq!(serde_json::from_str::<Value>(&opened.card_json).unwrap(), want, "{name}");
        assert_eq!(opened.files, Some(files), "{name}");
    });

    // Showing.
    fx.each("shownCases", |c, name| {
        let entry = entries["one byte"].clone();
        let files = c.strings("files").unwrap().iter().map(|id| a_file(id, "a", "b", entry.clone())).collect();
        let shown = shown_files(files, c.strings("attachmentIds"));
        let shown: Vec<Value> = shown.iter().map(|s| json!({"attachmentId": s.file.object.attachment_id, "gone": s.gone})).collect();
        assert_eq!(json!(shown), *c.at("shown"), "{name}");
    });
    fx.each("typeCases", |c, name| {
        let shown = file_display(c.text("type").into());
        let display = match shown.display {
            EnetFileDisplay::Picture => "picture",
            EnetFileDisplay::Video => "video",
            EnetFileDisplay::Audio => "audio",
            EnetFileDisplay::Download => "download",
        };
        assert_eq!((display, shown.content_type.as_str()), (c.text("display"), c.text("shownAs")), "{name}");
    });
    fx.each("nameCases", |c, name| {
        let clean = c.text("clean");
        assert_eq!(clean_file_name(c.json["name"].as_str().unwrap().into()), clean, "{name}");
        assert_eq!(clean_file_name(clean.into()), clean, "{name}");
    });

    fx.all_read();
}

#[test]
fn seals_and_opens_files_messages_and_cards() {
    let folder = Folder::new();
    let (source, stored, target) = (folder.at("source"), folder.at("stored"), folder.at("target"));
    let tree = generate_tree_key();
    let own = || vec![EnetEpochKey { epoch: 3, secret: tree.secret.clone() }];
    let mut files = Vec::new();
    for (i, size) in [0, 1, 65536, 65537].into_iter().enumerate() {
        fs::write(&source, content(size)).unwrap();
        let entry = seal_file(source.clone(), stored.clone()).unwrap();
        assert_eq!(entry.size, size);
        let sealed = fs::read(&stored).unwrap();
        assert_eq!(sealed.len() as u64, sealed_file_bytes(size));
        // The second implementation seals the same bytes under that key.
        assert_eq!(sealed, sealed_with(&unb64(&entry.key), &unb64(&entry.file_id), &content(size)));
        open_sealed_file(entry.clone(), stored.clone(), target.clone()).unwrap();
        assert_eq!(fs::read(&target).unwrap(), content(size));
        assert!(!format!("{entry} {entry:?}").contains(&entry.key));
        files.push(a_file(&format!("aaaaaaaa-0000-4000-8000-00000000000{i}"), "a.txt", "text/plain", entry));
    }
    assert!(matches!(seal_file(folder.at("missing"), target.clone()), Err(EnetFileError::Io { .. })));

    let session = "bbbbbbbb-0000-4000-8000-000000000001";
    let seal = |sender: String| seal_message(tree.public_key.clone(), 3, ROOT.into(), sender, "".into(), files.clone()).unwrap();
    let opened = open_message(seal("u".into()), person(), own()).unwrap();
    assert_eq!((opened.status, opened.epoch, opened.text.as_deref()), (EnetMessageStatus::Opened, Some(3), Some("")));
    assert_eq!(opened.files.as_ref(), Some(&files));
    let agents = EnetSealedRow { author_kind: "agent".into(), author_id: None, author_session_id: Some(session.into()), ..person() };
    assert_eq!(open_message(seal(session_sender(session.into())), agents, own()).unwrap().status, EnetMessageStatus::Opened);

    let id = files[1].object.attachment_id.clone();
    let card = json!({"kind": "question", "text": "![a](upload:web-a)", "pictures": [{"label": "web-a", "attachmentId": id}]});
    let seal = |card: &Value, answers| seal_file_card(tree.public_key.clone(), 3, ROOT.into(), card.to_string(), files.clone(), answers);
    let sealed = seal(&card, vec![id.clone()]).unwrap();
    let fields: Vec<String> = serde_json::from_str::<Value>(&sealed).unwrap().as_object().unwrap().keys().cloned().collect();
    assert_eq!(BTreeSet::from_iter(fields), BTreeSet::from(["kind".to_string(), "sealed".to_string()]));
    let opened = open_file_card(sealed, ROOT.into(), own()).unwrap();
    let mut want = card.clone();
    want["text"] = json!(format!("![a](/api/attachments/{id})"));
    assert_eq!(serde_json::from_str::<Value>(&opened.card_json).unwrap(), want);
    assert_eq!((opened.files.as_ref(), opened.answer_files), (Some(&files), vec![id]));

    // Each refusal is its own error.
    assert_eq!(seal(&json!({"kind": "question", "pictures": [{"label": "web-a"}]}), vec![]), Err(EnetSealError::Picture));
    assert_eq!(seal(&card, vec![ROOT.into()]), Err(EnetSealError::AnswerFile));
    assert_eq!(seal(&json!([]), vec![]), Err(EnetSealError::Card));
    // The deepest card opens again; one level more is refused, answered or not.
    let nested = |levels| (1..levels).fold(json!(1), |inside, _| json!([inside]));
    let deep = |levels| json!({"kind": "question", "deep": nested(levels)});
    for answers in [vec![], vec![files[1].object.attachment_id.clone()]] {
        let sealed = seal(&deep(message::MAX_CARD_DEPTH), answers.clone()).unwrap();
        let opened = open_file_card(sealed, ROOT.into(), own()).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&opened.card_json).unwrap(), deep(message::MAX_CARD_DEPTH));
        assert_eq!(seal(&deep(message::MAX_CARD_DEPTH + 1), answers), Err(EnetSealError::Card));
    }
    let message = |key: &str, epoch, files| seal_message(key.into(), epoch, ROOT.into(), "u".into(), "".into(), files);
    assert_eq!(message(&tree.public_key, 1, vec![]), Err(EnetSealError::Files));
    assert_eq!(message(&tree.public_key, 0, files.clone()), Err(EnetSealError::Epoch));
    assert_eq!(message("AAAA", 1, files.clone()), Err(EnetSealError::TreeKey));
    let short = vec![EnetEpochKey { epoch: 1, secret: vec![1] }];
    assert!(matches!(open_message("x".into(), person(), short), Err(EnetError::Invalid { .. })));
}
