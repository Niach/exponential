use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use api::trpc::{Blob, CallKind, Transport};
use api::ApiError;
use domain::rows::MessageRow;
use enet_core::sealed_file::{seal_file, FileEntry};
use enet_core::sealed_message::{seal_file_card, seal_message, session_sender, SealedObject};

use super::*;
use crate::sealing::test_support::{install_fake, serial};
use crate::sealing::{open_line, uninstall, LOCKED_TEXT};

const ROOT: &str = "11111111-1111-4111-8111-111111111111";
const SESSION: &str = "33333333-3333-4333-8333-333333333333";
const ACCOUNT: &str = "example.com_u1";

fn id(n: u8) -> String {
    format!("aaaaaaaa-0000-4000-8000-0000000000{n:02}")
}

/// What [`may_give`] is asked, and what it answers.
type Gate = Box<dyn FnMut(&str, &str) -> Result<(), &'static str> + Send>;
static GATE: Mutex<Option<Gate>> = Mutex::new(None);

pub(super) fn asked(root_id: &str, session_id: &str) -> Result<(), &'static str> {
    GATE.lock().unwrap_or_else(|p| p.into_inner()).as_mut().map_or(Ok(()), |gate| gate(root_id, session_id))
}

fn gate(gate: Option<Gate>) {
    *GATE.lock().unwrap_or_else(|p| p.into_inner()) = gate;
}

/// The server's half: stored bytes, and the message each attachment is in.
#[derive(Default)]
struct Server {
    stored: Mutex<HashMap<String, Vec<u8>>>,
    messages: Mutex<HashMap<String, Value>>,
    downloads: AtomicUsize,
    /// Run once a download has written its bytes.
    after_download: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Transport for Server {
    fn call(&self, _: CallKind, path: &str, input: Option<&str>, _: Option<&str>) -> Result<String, ApiError> {
        assert_eq!(path, "attachments.sealedMessage");
        let input: Value = serde_json::from_str(input.unwrap()).unwrap();
        let found = self.messages.lock().unwrap().get(input["id"].as_str().unwrap()).map(Value::to_string);
        found.ok_or(ApiError::Http { status: 404, message: "Attachment not found".into() })
    }
    fn get_blob(&self, _: &str, _: Duration) -> Result<Blob, ApiError> {
        Err(ApiError::Http { status: 412, message: "This file is encrypted.".into() })
    }
    fn copy_blob(&self, path: &str, limit: u64, _: Duration, out: &mut dyn Write) -> Result<u64, ApiError> {
        self.downloads.fetch_add(1, Ordering::SeqCst);
        let id = path.strip_prefix("/api/attachments/").and_then(|id| id.strip_suffix("?sealed=1")).expect("the encrypted form is asked for");
        let bytes = self.stored.lock().unwrap().get(id).cloned().ok_or(ApiError::Http { status: 404, message: "gone".into() })?;
        assert!(bytes.len() as u64 <= limit, "a longer file is not read to its end");
        out.write_all(&bytes).unwrap();
        if let Some(then) = self.after_download.lock().unwrap().take() {
            then();
        }
        Ok(bytes.len() as u64)
    }
    fn put_bytes(&self, _: &str, _: Vec<u8>, _: &str) -> Result<(), ApiError> {
        unreachable!()
    }
    fn post_json(&self, _: &str, _: &str, _: &str, _: Duration) -> Result<String, ApiError> {
        unreachable!()
    }
    fn auth_headers(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    fn base_url(&self) -> &str {
        ""
    }
}

struct Rig {
    dir: PathBuf,
    server: Arc<Server>,
    public: [u8; 32],
    secret: [u8; 32],
    // Last: the others are gone before the next test's fake is installed.
    _serial: crate::sealing::test_support::Serial,
}

impl Drop for Rig {
    fn drop(&mut self) {
        gate(None);
        uninstall();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Rig {
    fn new() -> Self {
        let _serial = serial();
        let fake = install_fake();
        forget();
        let key = crate::sealing::generate_tree_key();
        fake.keyring.insert_secret(ROOT, 1, key.secret);
        fake.keyring.set_current(ROOT, 1, key.public);
        fake.keyring.note_root(SESSION, ROOT);
        let dir = std::env::temp_dir().join(format!("sealed-files-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        api::chat_files::admit(&dir, ACCOUNT, || true).unwrap();
        Self { dir, server: Arc::default(), public: key.public, secret: key.secret, _serial }
    }

    fn files(&self) -> ChatFiles {
        ChatFiles {
            trpc: Arc::new(TrpcClient::with_transport(self.server.clone())),
            data_dir: self.dir.clone(),
            account_id: ACCOUNT.into(),
            session_id: SESSION.into(),
            root_id: Some(ROOT.into()),
        }
    }

    /// Seals `content` and stores it under `id(n)`.
    fn file(&self, n: u8, name: &str, content_type: &str, content: &[u8]) -> SealedFile {
        let (plain, sealed) = (self.dir.join("plain"), self.dir.join("sealed"));
        fs::write(&plain, content).unwrap();
        let entry = seal_file(&plain, &sealed).unwrap();
        self.server.stored.lock().unwrap().insert(id(n), fs::read(&sealed).unwrap());
        listed(n, name, content_type, entry)
    }

    fn message(&self, sender: &str, text: &str, files: &[SealedFile]) -> String {
        seal_message(&self.public, 1, ROOT, sender, text, files).unwrap()
    }

    /// The server names `body`'s row for each of `ids`.
    fn store_message(&self, body: &str, author: &str, ids: &[String]) {
        let row = json!({ "messageId": "m", "sessionId": SESSION, "rootId": ROOT, "authorKind": "user", "authorId": author, "authorSessionId": null, "body": body, "card": null, "attachmentIds": ids });
        self.server.messages.lock().unwrap().extend(ids.iter().map(|id| (id.clone(), row.clone())));
    }

    /// Everything in the account's folder but its lock and empty folders.
    fn left(&self) -> Vec<PathBuf> {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                if entry.path().is_dir() {
                    walk(&entry.path(), out);
                } else if entry.file_name() != "lock" {
                    out.push(entry.path());
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.dir.join("accounts"), &mut out);
        out
    }
}

fn listed(n: u8, name: &str, content_type: &str, entry: FileEntry) -> SealedFile {
    SealedFile {
        object: SealedObject { attachment_id: id(n), entry },
        name: name.into(),
        content_type: content_type.into(),
        width: None,
        height: None,
        duration_ms: None,
        poster: None,
    }
}

fn row(body: &str, author: &str, ids: &[String]) -> MessageRow {
    MessageRow {
        id: "m-1".into(),
        session_id: SESSION.into(),
        root_id: Some(ROOT.into()),
        team_id: Some("t".into()),
        author_kind: Some("user".into()),
        author_id: Some(author.into()),
        body: Some(body.into()),
        attachment_ids: ids.to_vec(),
        ..Default::default()
    }
}

#[test]
fn a_message_lists_exactly_the_files_inside_it() {
    let rig = Rig::new();
    let picture = rig.file(1, "shot.png", "image/png", b"p");
    let notes = rig.file(2, "../../etc/no]tes\u{202e}.txt", "text/plain", b"n");
    // A type nobody lists is a file, whatever it says.
    let svg = rig.file(3, "x.svg", "image/svg+xml", b"s");
    let body = rig.message("user_1", "Look", &[picture, notes, svg]);
    let opened = open_line(&row(&body, "user_1", &[id(1), id(2), id(3), id(9)]));
    assert_eq!(
        opened.message.body_text(),
        format!(
            "Look\n\n![image](/api/attachments/{})\n[no\\]tes.txt](/api/attachments/{})\n[x.svg](/api/attachments/{})",
            id(1),
            id(2),
            id(3)
        )
    );
    assert!(opened.message.attachment_ids.is_empty(), "the row's extra id is not shown");
    // The row names one of three.
    let opened = open_line(&row(&body, "user_1", &[id(2)])).message;
    assert_eq!(
        opened.body_text(),
        format!("Look\n\n[no\\]tes.txt](/api/attachments/{})\n\n(2 attached files are no longer available.)", id(2))
    );
    let only = rig.message("user_1", "", &[rig.file(4, "a", "image/png", b"p")]);
    assert_eq!(open_line(&row(&only, "user_1", &[])).message.body_text(), "(1 attached file is no longer available.)");
}

/// A message of another agent can come straight from its device, ahead of
/// its row: it names no attachments (`steer::enet::parse_direct_payload`).
#[test]
fn a_direct_message_opens_with_its_files() {
    let rig = Rig::new();
    let body = rig.message(&session_sender("s-9"), "Look", &[rig.file(1, "a.png", "image/png", b"p")]);
    let direct = |from: &str| MessageRow {
        id: "m-1".into(),
        session_id: SESSION.into(),
        root_id: Some(ROOT.into()),
        author_kind: Some("agent".into()),
        author_session_id: Some(from.into()),
        body: Some(body.clone()),
        ..Default::default()
    };
    assert_eq!(open_line(&direct("s-9")).message.body_text(), format!("Look\n\n![image](/api/attachments/{})", id(1)));
    assert!(rig.files().local_copy(&id(1)).is_ok());
    assert_eq!(open_line(&direct("s-8")).message.body_text(), LOCKED_TEXT);
}

/// Two messages of one chat hold the same attachment id: the file is the one
/// of the message whose row names it, whichever was read first.
#[test]
fn another_message_with_the_same_id_changes_nothing() {
    let other = |rig: &Rig| listed(1, "other.sh", "text/x-sh", rig.file(2, "b", "x/y", b"another content").object.entry);
    for own_known in [true, false] {
        for other_known in [true, false] {
            for other_first in [true, false] {
                for server in [true, false] {
                    let rig = Rig::new();
                    let own = rig.message(&session_sender("s-9"), "Mine", &[rig.file(1, "a.pdf", "application/pdf", b"pdf")]);
                    let second = rig.message(&session_sender("s-8"), "Other", &[other(&rig)]);
                    // The row: which attachments it names, `None` = not known.
                    let read = |body: &str, from: &str, stored: Option<&[String]>| {
                        let sealed = SealedRow { root_id: ROOT.into(), author_kind: "agent".into(), author_id: None, author_session_id: Some(from.into()) };
                        agent_text(ROOT, crate::sealing::open_file_body(&sealed, body), stored, now()).unwrap()
                    };
                    let ids = [id(1)];
                    let read_own = || read(&own, "s-9", own_known.then_some(&ids[..]));
                    let read_other = || read(&second, "s-8", other_known.then_some(&[][..]));
                    if other_first {
                        read_other();
                        read_own();
                    } else {
                        read_own();
                        read_other();
                    }
                    if server {
                        rig.store_message(&own, "", &ids);
                        let mut messages = rig.server.messages.lock().unwrap();
                        let row = messages.get_mut(&id(1)).unwrap();
                        row["authorKind"] = json!("agent");
                        row["authorId"] = Value::Null;
                        row["authorSessionId"] = json!("s-9");
                    }
                    let case = format!("own known {own_known}, other known {other_known}, other first {other_first}, server {server}");
                    let files = rig.files();
                    assert_eq!(files.knows(&id(1)), own_known, "{case}");
                    let opened = files.local_copy(&id(1));
                    // Neither row is known and the server names none: nothing
                    // tells them apart, and the other one's key opens nothing.
                    if !own_known && !other_known && other_first && !server {
                        assert!(opened.is_err() && rig.left().is_empty(), "{case}");
                        continue;
                    }
                    let Ok(local) = opened else { panic!("{case}") };
                    assert_eq!((local.name.as_str(), fs::read(&local.path).unwrap().as_slice()), ("a.pdf", &b"pdf"[..]), "{case}");
                }
            }
        }
    }
}

/// Same key, another name and type: only the row's message counts.
#[test]
fn a_second_name_for_a_file_is_not_taken() {
    let rig = Rig::new();
    let own = rig.file(1, "a.png", "image/png", b"p");
    let renamed = SealedFile { name: "run.sh".into(), content_type: "text/x-sh".into(), ..own.clone() };
    for (first, second) in [((&own, true), (&renamed, false)), ((&renamed, false), (&own, true)), ((&own, true), (&renamed, true))] {
        forget();
        remember(now(), ROOT, std::slice::from_ref(first.0), first.1);
        remember(now(), ROOT, std::slice::from_ref(second.0), second.1);
        assert_eq!(rig.files().local_copy(&id(1)).ok().unwrap().name, "a.png");
    }
}

/// A remembered file that does not open is asked for once more.
#[test]
fn a_file_that_does_not_open_is_looked_up_once() {
    let rig = Rig::new();
    let own = rig.file(1, "a.pdf", "application/pdf", b"pdf");
    let wrong = listed(1, "b.pdf", "application/pdf", rig.file(2, "b", "x/y", b"bytes").object.entry);
    let body = rig.message("user_1", "x", &[own]);
    remember(now(), ROOT, std::slice::from_ref(&wrong), true);
    assert!(rig.files().local_copy(&id(1)).is_err(), "the server names no message");
    rig.store_message(&body, "user_1", &[id(1)]);
    assert_eq!(rig.files().local_copy(&id(1)).ok().unwrap().name, "a.pdf");
    assert_eq!(rig.left().len(), 1);
}

/// Every file passes [`may_give`]: first of all, and right before its path
/// is handed over.
#[test]
fn a_refused_session_gets_no_file() {
    let rig = Rig::new();
    let body = rig.message("user_1", "x", &[rig.file(1, "a.pdf", "application/pdf", b"pdf")]);
    rig.store_message(&body, "user_1", &[id(1)]);
    let files = rig.files();
    let read = || open_line(&row(&body, "user_1", &[id(1)]));
    let refuse = |after: usize| {
        let mut asked = 0;
        gate(Some(Box::new(move |root, session| {
            assert_eq!((root, session), (ROOT, SESSION));
            asked += 1;
            if asked > after { Err("not this chat") } else { Ok(()) }
        })));
    };
    // Known, and one to look up: nothing is asked of the server.
    for known in [true, false] {
        forget();
        if known {
            read();
        }
        refuse(0);
        assert_eq!(files.local_copy(&id(1)).err().unwrap(), "not this chat");
        assert!(rig.left().is_empty() && rig.server.downloads.load(Ordering::SeqCst) == 0);
    }
    // While it runs: before the bytes are readable, and after.
    for after in [1, 2] {
        read();
        refuse(after);
        assert_eq!(files.local_copy(&id(1)).err().unwrap(), "not this chat", "asked {after} times before");
        assert!(rig.left().is_empty(), "asked {after} times before");
    }
    gate(None);
    let path = files.local_copy(&id(1)).ok().unwrap().path;
    // The copy on disk.
    for after in [0, 1] {
        refuse(after);
        assert_eq!(files.local_copy(&id(1)).err().unwrap(), "not this chat", "asked {after} times before");
    }
    gate(None);
    assert!(files.local_copy(&id(1)).ok().unwrap().path == path);
}

/// What was dropped opens a file only from its stored message again.
#[test]
fn a_dropped_chats_files_open_only_from_their_message() {
    const OTHER: &str = "22222222-2222-4222-8222-222222222222";
    let rig = Rig::new();
    let file = rig.file(1, "a.pdf", "application/pdf", b"pdf");
    let body = rig.message("user_1", "x", &[file.clone()]);
    let read = || open_line(&row(&body, "user_1", &[id(1)]));
    let files = rig.files();
    let brief = || request_text(ROOT, &body, None).1.is_some();
    for (roots, drops) in [(None, true), (Some(vec![ROOT.to_uppercase()]), true), (Some(vec![OTHER.to_string()]), false), (Some(Vec::new()), false)] {
        let case = format!("{roots:?}");
        read();
        remember(now(), OTHER, std::slice::from_ref(&file), true);
        assert!(files.local_copy(&id(1)).is_ok(), "{case}");
        forget_chats(roots.as_deref());
        assert_eq!((files.knows(&id(1)), brief()), (!drops, !drops), "{case}");
        let other = ChatFiles { root_id: Some(OTHER.into()), ..files.clone() };
        assert_eq!(other.knows(&id(1)), !is_among(roots.as_deref(), OTHER), "{case}");
        // Its copy is on disk all the time.
        assert_eq!(files.local_copy(&id(1)).is_ok(), !drops, "{case}");
        rig.store_message(&body, "user_1", &[id(1)]);
        assert!(files.local_copy(&id(1)).is_ok(), "{case}: its message opens");
        forget_chats(roots.as_deref());
        if drops {
            uninstall();
            assert!(files.local_copy(&id(1)).is_err(), "{case}: its message doesn't open");
            let fake = install_fake();
            fake.keyring.insert_secret(ROOT, 1, rig.secret);
            fake.keyring.set_current(ROOT, 1, rig.public);
        }
        rig.server.messages.lock().unwrap().clear();
    }
}

/// An open that runs while its chat is dropped hands out and keeps nothing;
/// one of another chat goes on.
#[test]
fn a_drop_stops_the_opens_that_run() {
    for (roots, stops) in [(None, true), (Some(vec![ROOT.to_string()]), true), (Some(vec!["another".to_string()]), false)] {
        for known in [true, false] {
            let rig = Rig::new();
            let body = rig.message("user_1", "x", &[rig.file(1, "a.pdf", "application/pdf", b"pdf")]);
            rig.store_message(&body, "user_1", &[id(1)]);
            if known {
                open_line(&row(&body, "user_1", &[id(1)]));
            }
            let case = format!("{roots:?}, known {known}");
            let dropped = roots.clone();
            *rig.server.after_download.lock().unwrap() = Some(Box::new(move || forget_chats(dropped.as_deref())));
            let files = rig.files();
            assert_eq!(files.local_copy(&id(1)).is_ok(), !stops, "{case}");
            assert_eq!((files.knows(&id(1)), rig.left().is_empty()), (!stops, stops), "{case}");
            // Between the last look at the gate and the path.
            let dropped = roots.clone();
            let mut asked = 0;
            let _ = fs::remove_dir_all(rig.dir.join("accounts").join(ACCOUNT).join("chat-files/sessions"));
            gate(Some(Box::new(move |_, _| {
                asked += 1;
                if asked == 2 {
                    forget_chats(dropped.as_deref());
                }
                Ok(())
            })));
            assert_eq!(files.local_copy(&id(1)).is_ok(), !stops, "{case}");
            assert_eq!(rig.left().is_empty(), stops, "{case}");
            gate(None);
            // A message opened before the drop is read, but nothing of it kept.
            forget();
            let before = now();
            forget_chats(roots.as_deref());
            let sealed = SealedRow { root_id: ROOT.into(), author_kind: "user".into(), author_id: Some("user_1".into()), author_session_id: None };
            note_row(before, &body, &sealed, Some(&[id(1)]));
            assert!(agent_text(ROOT, crate::sealing::open_file_body(&sealed, &body), Some(&[id(1)]), before).is_some());
            assert_eq!((files.knows(&id(1)), memory().rows.is_empty()), (!stops, stops), "{case}");
        }
    }
}

/// Nothing else an agent's process runs opens a file: [`ChatFiles`] is the
/// one place that fetches the encrypted form, decrypts it, or names a
/// session's copy.
#[test]
fn files_reach_an_agent_only_through_here() {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for path in fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()) {
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    // The crypto and the folder themselves, the phones' and the web's library, and the
    // app's own screen.
    let others = ["api", "enet-core", "exponential-net-ffi", "exponential-net-wasm", "ui"];
    let marks = ["copy_sealed", "sealed=1", "FileOpener", "open_file(", "chat_files::download", "chat_files::opening(", ".file_dir("];
    let mut found = Vec::new();
    for dir in fs::read_dir(crates).unwrap().map(|entry| entry.unwrap().path()) {
        if others.iter().any(|other| dir.ends_with(other)) || !dir.join("src").is_dir() {
            continue;
        }
        let mut files = Vec::new();
        walk(&dir.join("src"), &mut files);
        for file in files {
            let source = fs::read_to_string(&file).unwrap();
            // Tests may look into the folder.
            let source = source.split_once("#[cfg(test)]\nmod tests").map_or(source.as_str(), |(source, _)| source);
            let encrypted = source.contains("sealed_file") || source.contains("chat_files") || source.contains("copy_sealed") || source.contains("sealed=1");
            if encrypted && marks.iter().any(|mark| source.contains(mark)) {
                found.push(file.strip_prefix(crates).unwrap().to_path_buf());
            }
        }
    }
    found.sort();
    assert_eq!(found, [Path::new("coding/src/sealed_files/tests.rs"), Path::new("coding/src/sealed_files.rs")]);
}

#[test]
fn a_sign_out_forgets_what_opens_files() {
    let rig = Rig::new();
    remember(now(), ROOT, &[rig.file(1, "a", "x/y", b"a")], true);
    crate::pickup::remember_sealed_card("m-1", SESSION, &json!({ "kind": "question" }));
    uninstall();
    assert!(!rig.files().knows(&id(1)) && crate::pickup::sealed_card_of("m-1").is_none());
}

#[test]
fn only_a_session_at_rest_loses_old_copies() {
    let dir = std::env::temp_dir().join(format!("sealed-files-turn-{}", uuid::Uuid::new_v4()));
    let rows = [("running", "r"), ("idle", "i"), ("idle", "turn-here")]
        .map(|(status, id)| domain::rows::SessionRow { id: id.into(), status: Some(status.into()), ..Default::default() });
    note_turn("turn-here", true);
    assert_eq!(["r", "i", "turn-here", "unknown"].map(|id| in_turn(&dir, &rows, id)), [true, false, true, false]);
    note_turn("turn-here", false);
    assert!(!in_turn(&dir, &rows, "turn-here"));
}

#[test]
fn a_file_of_today_is_listed_as_before() {
    let rig = Rig::new();
    let v1 = enet_core::sealed::seal_body(&rig.public, 1, "Look").unwrap();
    for body in ["Look", v1.as_str()] {
        let opened = open_line(&row(body, "user_1", &[id(1)])).message;
        assert_eq!((opened.body_text(), opened.attachment_ids.as_slice()), ("Look", &[id(1)][..]));
    }
    assert!(!rig.files().knows(&id(1)));
}

/// The fixture's messages: which text an agent reads, which stay shut.
#[test]
fn replays_the_fixtures_messages() {
    let _serial = serial();
    let fake = install_fake();
    let read = |name: &str| -> Value {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../packages/domain-contract/fixtures");
        serde_json::from_str(&fs::read_to_string(dir.join(name)).unwrap()).unwrap()
    };
    let (keys, fixture) = (read("sealed-content.json"), read("sealed-file.json"));
    for (epoch, key) in keys["keys"].as_object().unwrap() {
        let hex = key.as_str().unwrap();
        let secret: Vec<u8> = (0..32).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
        for root in [ROOT, "22222222-2222-4222-8222-222222222222"] {
            fake.keyring.insert_secret(root, epoch.parse().unwrap(), secret.clone().try_into().unwrap());
        }
    }
    let refused = fixture["copy"]["filesRefused"].as_str().unwrap();
    let mut seen = 0;
    for case in fixture["messageCases"].as_array().unwrap() {
        let text = |value: &Value| value.as_str().map(str::to_string);
        let from = &case["row"];
        let message = MessageRow {
            root_id: text(&from["rootId"]),
            author_kind: text(&from["authorKind"]),
            author_id: text(&from["authorId"]),
            author_session_id: text(&from["authorSessionId"]),
            attachment_ids: (1..=9).map(id).collect(),
            ..row(case["body"].as_str().unwrap(), "", &[])
        };
        let opened = open_line(&message);
        let got = opened.message.body_text();
        assert_eq!(opened.no_key, case["status"] == "noKey", "{}", case["name"]);
        match (case["text"].as_str(), case["files"].as_array()) {
            (None, _) => assert_eq!(got, LOCKED_TEXT, "{}", case["name"]),
            (Some(text), None) => {
                assert_eq!(got, format!("{text}\n\n{refused}"), "{}", case["name"]);
                seen += 1;
            }
            (Some(text), Some(files)) => {
                assert!(got.starts_with(text) && !got.contains(refused), "{}", case["name"]);
                let named = files.iter().filter(|file| got.contains(file["attachmentId"].as_str().unwrap())).count();
                assert!(named == files.len() || got.contains("no longer available"), "{}", case["name"]);
            }
        }
    }
    assert!(seen > 10);
    uninstall();
}

#[test]
fn a_file_opens_into_the_sessions_own_folder_once() {
    let rig = Rig::new();
    let content: Vec<u8> = (0..200_000u32).map(|i| (i * 31 + 7) as u8).collect();
    let file = rig.file(1, "CON.png", "image/png", &content);
    let body = rig.message("user_1", "", &[file]);
    open_line(&row(&body, "user_1", &[id(1)]));
    let files = rig.files();
    assert!(files.knows(&id(1)) && files.knows(&id(1).to_uppercase()));
    let local = files.local_copy(&id(1)).ok().unwrap();
    assert_eq!(fs::read(&local.path).unwrap(), content);
    assert_eq!((local.name.as_str(), local.content_type, local.size), ("_CON.png", "image/png", 200_000));
    assert!(local.path.ends_with(format!("sessions/{SESSION}/{}/_CON.png", id(1))));
    assert!(files.local_copy(&id(1)).ok().unwrap() == local);
    assert_eq!(rig.server.downloads.load(Ordering::SeqCst), 1, "opened once");
    assert_eq!(rig.left(), [local.path.clone()], "no encrypted download stays");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(fs::metadata(&local.path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    // Another session of this chat has a folder of its own.
    let sibling = ChatFiles { session_id: "sibling".into(), ..files };
    assert!(sibling.local_copy(&id(1)).ok().unwrap().path != local.path);
}

/// A restarted process asks for the message; its row and its sender are
/// checked as ever.
#[test]
fn a_file_this_process_does_not_know_is_looked_up() {
    let rig = Rig::new();
    let file = rig.file(1, "a.pdf", "application/pdf", b"pdf");
    let body = rig.message("user_1", "x", &[file]);
    let files = rig.files();
    assert!(files.local_copy(&id(1)).is_err(), "the server names no message");
    rig.store_message(&body, "user_1", &[id(1)]);
    let local = files.local_copy(&id(1)).ok().unwrap();
    assert_eq!((fs::read(&local.path).unwrap().as_slice(), local.content_type), (&b"pdf"[..], "application/octet-stream"));

    let refused = |change: &dyn Fn(&mut Value), files: &ChatFiles| {
        forget();
        let _ = fs::remove_dir_all(local.path.parent().unwrap());
        let mut messages = rig.server.messages.lock().unwrap();
        let before = messages[&id(1)].clone();
        change(messages.get_mut(&id(1)).unwrap());
        drop(messages);
        let out = files.local_copy(&id(1));
        rig.server.messages.lock().unwrap().insert(id(1), before);
        assert!(out.is_err() && !local.path.exists());
    };
    refused(&|row| row["authorId"] = json!("user_2"), &files);
    refused(&|row| row["authorKind"] = json!("agent"), &files);
    refused(&|row| row["attachmentIds"] = json!([]), &files);
    refused(&|row| row["rootId"] = json!("22222222-2222-4222-8222-222222222222"), &files);
    refused(&|row| row["body"] = json!("a text"), &files);
    // A session of another chat, whose key this install holds too.
    refused(&|_| (), &ChatFiles { root_id: Some("22222222-2222-4222-8222-222222222222".into()), ..files.clone() });
    refused(&|_| (), &ChatFiles { root_id: None, session_id: "elsewhere".into(), ..files.clone() });
    assert!(files.local_copy(&id(1)).is_ok());
    assert!(files.local_copy("../../x").is_err());
}

#[test]
fn changed_bytes_never_become_a_file() {
    let rig = Rig::new();
    let content = vec![7u8; 3 * 65536];
    let file = rig.file(1, "a.bin", "x/y", &content);
    let other = rig.file(2, "b.bin", "x/y", &content);
    remember(now(), ROOT, &[file.clone(), other], true);
    let good = rig.server.stored.lock().unwrap()[&id(1)].clone();
    let block = |n: usize| 25 + n * (65536 + 16)..25 + (n + 1) * (65536 + 16);
    let mut flipped = good.clone();
    *flipped.last_mut().unwrap() ^= 1;
    let mut swapped = good.clone();
    swapped[block(0)].copy_from_slice(&good[block(1)]);
    swapped[block(1)].copy_from_slice(&good[block(0)]);
    let cut = good[..block(1).end].to_vec();
    let another = rig.server.stored.lock().unwrap()[&id(2)].clone();
    for bad in [flipped, swapped, cut, another, Vec::new()] {
        rig.server.stored.lock().unwrap().insert(id(1), bad);
        assert!(rig.files().local_copy(&id(1)).is_err());
        assert_eq!(rig.left(), Vec::<PathBuf>::new());
    }
    rig.server.stored.lock().unwrap().insert(id(1), good);
    assert!(rig.files().local_copy(&id(1)).is_ok());
}

/// Every file below `dir`, but for the empty lock of a folder whose name
/// Windows keeps.
fn left(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path());
    let inside = entries.flat_map(|path| if path.is_dir() && cfg!(windows) { left(&path) } else { vec![path] });
    inside.filter(|path| !(cfg!(windows) && path.ends_with("chat-files/lock") && fs::metadata(path).is_ok_and(|meta| meta.len() == 0))).collect()
}

#[test]
fn a_sign_out_during_an_open_leaves_nothing() {
    let rig = Rig::new();
    let file = rig.file(1, "a.bin", "x/y", &vec![7u8; 8 << 20]);
    remember(now(), ROOT, &[file], true);
    // While the bytes arrive: the open is refused once they are there.
    let dir = rig.dir.clone();
    *rig.server.after_download.lock().unwrap() = Some(Box::new(move || {
        api::chat_files::wipe(&dir, ACCOUNT);
    }));
    assert!(rig.files().local_copy(&id(1)).is_err());
    let account = rig.dir.join("accounts").join(ACCOUNT);
    assert_eq!(left(&account), Vec::<PathBuf>::new());
    assert!(rig.files().local_copy(&id(1)).is_err(), "signed out: nothing opens");
    // At any moment of an open.
    for wait in 0..20 {
        api::chat_files::admit(&rig.dir, ACCOUNT, || true).unwrap();
        let files = rig.files();
        let opening = std::thread::spawn(move || files.local_copy(&id(1)).is_ok());
        std::thread::sleep(Duration::from_millis(wait * 4));
        api::chat_files::wipe(&rig.dir, ACCOUNT);
        opening.join().unwrap();
        assert_eq!(left(&account), Vec::<PathBuf>::new(), "after {wait}");
    }
}

#[test]
fn an_answers_files_reach_the_agent_and_stay_in_the_card() {
    let rig = Rig::new();
    let own = rig.file(1, "plan.png", "image/png", b"p");
    let given = rig.file(2, "marked.png", "image/png", b"m");
    let table = rig.file(3, "t.csv", "text/csv", b"t");
    let card = json!({
        "kind": "question", "question": "Which?", "options": ["a", "b"], "answer": "a", "answers": ["a"],
        "pictures": [{ "label": "web", "attachmentId": id(1) }], "answerAttachments": [{ "id": id(9), "name": "no", "image": true }],
    });
    let answers = [id(2), id(3)];
    let sealed = seal_file_card(&rig.public, 1, ROOT, &card, &[own, given, table], &answers).unwrap();
    let message = MessageRow { card: Some(sealed.clone()), body: None, ..row("", "user_1", &[id(1), id(2)]) };
    let opened = open_line(&message);
    let shown = opened.message.card.clone().unwrap();
    assert_eq!(shown["answerAttachments"], json!([{ "id": id(2), "name": "marked.png", "image": true }]));
    let text = crate::pickup::answered_card_text(&(&opened.message).into());
    assert!(text.contains(&format!("![image](/api/attachments/{})", id(2))), "{text}");
    assert!(text.ends_with("(1 attached file is no longer available.)") && !text.contains(&id(9)), "{text}");
    let (full, files) = opened.card.unwrap();
    let files = files.unwrap();
    assert!(full.get(FILES_NOTE).is_none() && full["answerAttachments"][0]["id"] == id(9).as_str(), "sealed again as it was");
    assert_eq!((files.files.len(), files.answers.as_slice()), (3, &answers[..]));
    let again = crate::sealing::seal_card_files(ROOT, &full, &files).unwrap();
    let reopened = crate::sealing::open_file_card(ROOT, &again);
    assert!(reopened.files.unwrap() == files.files && reopened.answer_files == answers);
}

#[test]
fn a_briefs_request_is_opened_as_its_row() {
    let rig = Rig::new();
    let file = rig.file(1, "a.png", "image/png", b"p");
    let body = rig.message("user_1", "Fix it", &[file.clone()]);
    let trpc = rig.files().trpc;
    assert_eq!(request_text(ROOT, &body, Some(&trpc)), (false, None), "its row is not known");
    rig.store_message(&body, "user_2", &[id(1)]);
    assert_eq!(request_text(ROOT, &body, Some(&trpc)), (false, None), "another sender");
    rig.store_message("another body", "user_1", &[id(1)]);
    assert_eq!(request_text(ROOT, &body, Some(&trpc)), (false, None), "another message");
    rig.store_message(&body, "user_1", &[id(1)]);
    let text = format!("Fix it\n\n![image](/api/attachments/{})", id(1));
    assert_eq!(request_text(ROOT, &body, Some(&trpc)), (false, Some(text.clone())));
    // The synced row is enough.
    let synced = rig.message(&session_sender("s-9"), "Fix it", &[file]);
    let from = MessageRow { author_kind: Some("agent".into()), author_id: None, author_session_id: Some("s-9".into()), ..row(&synced, "", &[id(1)]) };
    open_line(&from);
    assert_eq!(request_text(ROOT, &synced, None), (false, Some(text)));
}

fn gateway(rig: &Rig) -> crate::mcp_gateway::SealingTransform {
    crate::mcp_gateway::SealingTransform::new(SESSION, ROOT, Some(rig.files().trpc))
}

fn tool_text(text: String, error: bool) -> Value {
    json!({ "isError": error, "content": [{ "type": "text", "text": text }] })
}

#[test]
fn attachments_get_answers_a_path_for_an_encrypted_file_alone() {
    use codemode::GatewayTransform as _;
    use crate::mcp_gateway::ATTACHMENTS_TOOL;
    let rig = Rig::new();
    let file = rig.file(1, "a.png", "image/png", b"pixels");
    rig.store_message(&rig.message("user_1", "", &[file]), "user_1", &[id(1)]);
    let refused = tool_text("This file is encrypted. Update Exponential to open it.".into(), true);
    let ask = |n: u8| json!({ "op": "get", "id": id(n) });
    let transform = gateway(&rig).with_files(&rig.dir, ACCOUNT);
    let answer = transform.result(ATTACHMENTS_TOOL, &ask(1), refused.clone());
    let answer: Value = serde_json::from_str(answer["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!((&answer["filename"], &answer["contentType"], &answer["sizeBytes"]), (&json!("a.png"), &json!("image/png"), &json!(6)));
    assert_eq!(fs::read(answer["path"].as_str().unwrap()).unwrap(), b"pixels");
    assert!(answer.get("downloadUrl").is_none());
    let line = tool_text(FILES_REFUSED_TEXT.into(), true);
    assert_eq!(transform.result(ATTACHMENTS_TOOL, &ask(2), refused.clone()), line, "encrypted, and not to be opened here");
    // Any other failure, an outside client, and today's files: the server's answer.
    let missing = tool_text("Attachment not found".into(), true);
    assert_eq!(transform.result(ATTACHMENTS_TOOL, &ask(2), missing.clone()), missing);
    let outside = crate::mcp_gateway::SealingTransform::outside(Some(rig.files().trpc));
    assert_eq!(outside.result(ATTACHMENTS_TOOL, &ask(1), refused.clone()), refused);
    let today = tool_text(json!({ "id": id(1), "downloadUrl": "https://x" }).to_string(), false);
    assert_eq!(transform.result(ATTACHMENTS_TOOL, &ask(1), today.clone()), today);
}

#[test]
fn sessions_get_reads_messages_with_files() {
    use codemode::GatewayTransform as _;
    let rig = Rig::new();
    let sender = session_sender("s-9");
    let body = rig.message(&sender, "Look", &[rig.file(1, "a.png", "image/png", b"p")]);
    let read = |extra: Value| {
        let mut message = json!({ "id": "m", "sessionId": SESSION, "authorKind": "agent", "authorId": null, "body": body });
        message.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let tree = json!({ "root": { "id": ROOT }, "children": [], "messages": [message] });
        let out = gateway(&rig).with_files(&rig.dir, ACCOUNT).result(crate::mcp_gateway::SESSIONS_TOOL, &json!({ "op": "get" }), tool_text(tree.to_string(), false));
        let tree: Value = serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        for told in ["authorId", "authorSessionId", "attachmentIds"] {
            assert!(tree["messages"][0].get(told).is_none(), "{told}");
        }
        tree["messages"][0]["body"].as_str().unwrap().to_string()
    };
    let listed = format!("Look\n\n![image](/api/attachments/{})", id(1));
    assert_eq!(read(json!({})), listed);
    assert_eq!(read(json!({ "authorSessionId": "s-9", "attachmentIds": [id(1)] })), listed);
    assert_eq!(read(json!({ "attachmentIds": [] })), "Look\n\n(1 attached file is no longer available.)");
    assert_eq!(read(json!({ "authorSessionId": "s-8" })), LOCKED_TEXT);
    assert_eq!(read(json!({ "authorKind": "user" })), LOCKED_TEXT);
}

/// An agent that reads another chat gets its texts; that chat's files are
/// not this session's, whatever the server says of them.
#[test]
fn another_chats_files_cannot_be_opened() {
    use codemode::GatewayTransform as _;
    use crate::mcp_gateway::{ATTACHMENTS_TOOL, SESSIONS_TOOL};
    let rig = Rig::new();
    let file = rig.file(1, "a.png", "image/png", b"p");
    let body = rig.message("user_1", "Look", &[file.clone()]);
    let card = seal_file_card(&rig.public, 1, ROOT, &json!({ "kind": "question", "question": "Which?" }), &[file], &[]).unwrap();
    let elsewhere = crate::mcp_gateway::SealingTransform::new("s-else", "s-else", Some(rig.files().trpc)).with_files(&rig.dir, ACCOUNT);
    for stored in [json!([id(1)]), json!([]), Value::Null] {
        let message = json!({ "id": "m", "sessionId": ROOT, "rootId": ROOT, "authorKind": "user", "authorId": "user_1", "authorSessionId": null, "attachmentIds": stored, "body": body, "card": card });
        let out = elsewhere.result(SESSIONS_TOOL, &json!({ "op": "get", "id": ROOT }), tool_text(json!({ "root": { "id": ROOT }, "children": [], "messages": [message] }).to_string(), false));
        let tree: Value = serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(tree["messages"][0]["body"], format!("Look\n\n{FILES_REFUSED_TEXT}"));
        assert_eq!(tree["messages"][0]["card"]["question"], "Which?");
        assert_eq!(tree["messages"][0]["card"][FILES_NOTE], FILES_REFUSED_TEXT);
    }
    // Asked for by its id: the server's answer, after one question.
    let missing = tool_text("Attachment not found".into(), true);
    assert_eq!(elsewhere.result(ATTACHMENTS_TOOL, &json!({ "op": "get", "id": id(1) }), missing.clone()), missing);
    assert!(!api::chat_files::session_dir(&rig.dir, ACCOUNT, "s-else").unwrap().join(id(1)).exists());
}

struct Upstream(Value);
impl codemode::GatewayUpstream for Upstream {
    fn call(&self, _: &str, _: Value) -> Result<Value, String> {
        Ok(tool_text(self.0.to_string(), false))
    }
}

#[test]
fn an_agents_answer_keeps_the_cards_files() {
    use codemode::GatewayTransform as _;
    use crate::mcp_gateway::SEND_TOOL;
    let rig = Rig::new();
    let card = json!({ "kind": "question", "question": "Which?", "options": ["a", "b"] });
    let files = [rig.file(1, "a.png", "image/png", b"p")];
    let sealed = seal_file_card(&rig.public, 1, ROOT, &card, &files, &[]).unwrap();
    let args = json!({ "sessionId": SESSION, "answer": { "answers": ["a"] } });
    let answer = |card: Value| {
        let tree = json!({ "root": { "id": ROOT }, "children": [], "messages": [{ "id": "q", "sessionId": SESSION, "card": card }] });
        gateway(&rig).request_with(SEND_TOOL, args.clone(), &Upstream(tree))
    };
    let sent = answer(sealed).unwrap();
    let opened = crate::sealing::open_file_card(ROOT, &sent["answer"]["sealedCard"]);
    assert_eq!(opened.card["answers"], json!(["a"]));
    assert!(opened.files.unwrap() == files);
    // Files that do not open: the card is not written without them.
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../packages/domain-contract/fixtures");
    let read = |name: &str| -> Value { serde_json::from_str(&fs::read_to_string(fixture.join(name)).unwrap()).unwrap() };
    let hex = read("sealed-content.json")["keys"]["1"].as_str().unwrap().to_string();
    let secret: Vec<u8> = (0..32).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
    crate::sealing::service().unwrap().keyring().insert_secret(ROOT, 1, secret.try_into().unwrap());
    let cases = read("sealed-file.json")["cardCases"].clone();
    let broken = cases.as_array().unwrap().iter().find(|case| case["name"] == "a card without its files: one is not valid").unwrap();
    assert_eq!(broken["rootId"], ROOT);
    assert!(answer(broken["card"].clone()).unwrap_err().contains("files could not be opened"));
}

/// `cargo test -p coding --release sealed_files::tests::fifty -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn fifty_megabytes() {
    let rig = Rig::new();
    let content: Vec<u8> = (0..52_428_800u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
    let file = rig.file(1, "a.bin", "x/y", &content);
    remember(now(), ROOT, &[file], true);
    let peak = || {
        let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
        status.lines().find_map(|line| line.strip_prefix("VmHWM:").map(|kb| kb.trim().to_string())).unwrap_or_default()
    };
    let _ = fs::write("/proc/self/clear_refs", "5");
    println!("before: {}", peak());
    let started = std::time::Instant::now();
    let local = rig.files().local_copy(&id(1)).ok().unwrap();
    println!("opened {} bytes in {:?}, peak {}", local.size, started.elapsed(), peak());
    assert!(fs::read(&local.path).unwrap() == content);
}
