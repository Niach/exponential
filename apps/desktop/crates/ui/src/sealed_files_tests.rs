use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicUsize;
use std::sync::Mutex;
use std::time::Duration;

use api::trpc::{Blob, CallKind, Transport as Wire};
use api::ApiError;
use enet_core::sealed_file::{seal_file, FileEntry};
use enet_core::sealed_message::{open_file_card, open_message, seal_file_card, seal_message, SealedObject, SealedRow};

use super::*;

const ROOT: &str = "11111111-1111-4111-8111-111111111111";
const ACCOUNT: &str = "example.com_u1";

fn id(n: u8) -> String {
    format!("aaaaaaaa-0000-4000-8000-0000000000{n:02}")
}

/// The server's half: stored bytes, and the message each attachment is in.
#[derive(Default)]
struct Server {
    stored: Mutex<HashMap<String, Vec<u8>>>,
    messages: Mutex<HashMap<String, Value>>,
    downloads: AtomicUsize,
    /// Run after the first chunk of a download.
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Wire for Server {
    fn call(&self, _: CallKind, path: &str, input: Option<&str>, _: Option<&str>) -> Result<String, ApiError> {
        assert_eq!(path, "attachments.sealedMessage");
        let input: Value = serde_json::from_str(input.unwrap()).unwrap();
        let found = self.messages.lock().unwrap().get(input["id"].as_str().unwrap()).map(Value::to_string);
        found.ok_or(ApiError::Http { status: 404, message: "Attachment not found".into() })
    }
    fn get_blob(&self, _: &str, _: Duration) -> Result<Blob, ApiError> {
        unreachable!("the encrypted form is asked for")
    }
    fn copy_blob(&self, path: &str, limit: u64, _: Duration, out: &mut dyn Write) -> Result<u64, ApiError> {
        self.downloads.fetch_add(1, Ordering::SeqCst);
        let id = path.strip_prefix("/api/attachments/").and_then(|id| id.strip_suffix("?sealed=1")).expect("the encrypted form is asked for");
        let bytes = self.stored.lock().unwrap().get(id).cloned().ok_or(ApiError::Http { status: 404, message: "gone".into() })?;
        assert!(bytes.len() as u64 <= limit, "a longer file is not read to its end");
        for chunk in bytes.chunks(16 * 1024) {
            out.write_all(chunk).map_err(|err| ApiError::Io(err.to_string()))?;
            if let Some(then) = self.meanwhile.lock().unwrap().take() {
                then();
            }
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
        "https://app.example.com"
    }
}

/// The plain route: today's files, and the refusal of an encrypted one.
struct Plain;

impl AttachmentTransport for Plain {
    fn upload_session(&self, _: &str, _: &str, _: &str, _: &[u8]) -> anyhow::Result<UploadedImage> {
        unreachable!()
    }
    fn upload_team_session_file(&self, _: &str, _: &str, _: &str, _: &[u8]) -> anyhow::Result<UploadedImage> {
        unreachable!()
    }
    fn upload_draft(&self, _: &str, _: &str, _: &str, _: &[u8]) -> anyhow::Result<UploadedImage> {
        unreachable!()
    }
    fn upload(&self, _: &str, _: &str, _: &str, _: &[u8]) -> anyhow::Result<UploadedImage> {
        unreachable!()
    }
    fn fetch(&self, url: &str) -> anyhow::Result<Vec<u8>> {
        match url {
            "/api/attachments/today" | "https://other.example.com/x.png" => Ok(b"as before".to_vec()),
            _ if url.contains("?poster=1") => Ok(b"poster".to_vec()),
            _ => Err(AttachmentFetchStatus(ENCRYPTED_STATUS).into()),
        }
    }
}

struct Rig {
    dir: PathBuf,
    server: Arc<Server>,
    files: &'static Files,
    key: enet_core::sealed::TreeKey,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Rig {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("sealed-files-ui-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        api::chat_files::admit(&dir, ACCOUNT, || true).unwrap();
        let server = Arc::<Server>::default();
        let files: &'static Files = Box::leak(Box::default());
        files.start(Account { id: ACCOUNT.into(), data_dir: dir.clone(), trpc: Arc::new(TrpcClient::with_transport(server.clone())) });
        Self { dir, server, files, key: enet_core::sealed::generate_tree_key() }
    }

    fn transport(&self) -> Transport {
        Transport { files: self.files, inner: Arc::new(Plain), trpc: TrpcClient::with_transport(self.server.clone()) }
    }

    /// Seals `content` and stores it under `id(n)`.
    fn file(&self, n: u8, name: &str, content_type: &str, content: &[u8]) -> SealedFile {
        let (plain, sealed) = (self.dir.join(format!("plain-{n}")), self.dir.join(format!("sealed-{n}")));
        std::fs::write(&plain, content).unwrap();
        let entry = seal_file(&plain, &sealed).unwrap();
        self.server.stored.lock().unwrap().insert(id(n), std::fs::read(&sealed).unwrap());
        std::fs::remove_file(&plain).unwrap();
        listed(n, name, content_type, entry)
    }

    fn seal(&self, text: &str, files: &[SealedFile]) -> String {
        seal_message(&self.key.public, 1, ROOT, "user_1", text, files).unwrap()
    }

    /// The text a row shows; its attachments are `stored`.
    fn show(&self, body: &str, root: &str, author: &str, stored: &[String]) -> (Option<SealState>, Option<String>) {
        let row = SealedRow { root_id: root.into(), author_kind: "user".into(), author_id: Some(author.into()), author_session_id: None };
        let opened = open_message(body, &row, &|epoch| (epoch == 1).then_some(self.key.secret));
        self.files.open_body(self.files.era(), root, opened, Some(stored))
    }

    fn show_card(&self, card: &Value, root: &str, stored: &[String]) -> (Option<SealState>, Value) {
        let opened = open_file_card(card, root, &|epoch| (epoch == 1).then_some(self.key.secret));
        self.files.open_card(self.files.era(), root, opened, Some(stored))
    }

    /// Everything in the account's folder but its lock and empty folders.
    fn left(&self) -> Vec<PathBuf> {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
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
        width: Some(640),
        height: Some(480),
        duration_ms: None,
        poster: None,
    }
}

fn refused(result: anyhow::Result<Vec<u8>>) {
    assert_eq!(result.unwrap_err().to_string(), FILES_REFUSED_TEXT);
}

#[test]
fn a_message_shows_exactly_its_own_files() {
    let rig = Rig::new();
    let files = [
        rig.file(1, "shot.png", "image/png", b"picture"),
        rig.file(2, "../../etc/no]tes\u{202e}.txt", "text/plain", b"notes"),
        rig.file(3, "x.svg", "image/svg+xml", b"<svg/>"),
    ];
    let body = rig.seal("Look", &files);
    // The row names a fourth one: nothing of it shows.
    let (state, text) = rig.show(&body, ROOT, "user_1", &[id(1), id(2), id(3), id(9)]);
    assert_eq!(state, Some(SealState::Opened));
    let text = text.unwrap();
    let parsed = steer::parse_steer_message(&text);
    assert_eq!((parsed.text.as_str(), parsed.attachment_ids.as_slice()), ("Look", &[id(1)][..]));
    assert_eq!(parsed.files.iter().map(|file| (file.id.clone(), file.name.as_str())).collect::<Vec<_>>(), [(id(2), "no]tes.txt"), (id(3), "x.svg")]);
    assert!(!split_refused(&text).1);

    let transport = rig.transport();
    assert_eq!(transport.fetch(&src_of(&id(1))).unwrap(), b"picture");
    assert_eq!(transport.fetch(&format!("https://app.example.com{}?w=200", src_of(&id(2)))).unwrap(), b"notes");
    // What the types say: only the listed ones are shown in place.
    let info = |n| rig.files.info(&src_of(&id(n))).unwrap();
    assert_eq!((info(1).display, info(1).size), (FileDisplay::Picture, Some((640., 480.))));
    assert_eq!((info(2).display, info(2).name.as_str()), (FileDisplay::Download, "no]tes.txt"));
    assert_eq!(info(3).display, FileDisplay::Download);
    assert!(rig.left().is_empty(), "nothing on disk");
}

#[test]
fn files_of_today_load_as_before() {
    let rig = Rig::new();
    let transport = rig.transport();
    for url in ["/api/attachments/today", "https://other.example.com/x.png"] {
        assert_eq!(transport.fetch(url).unwrap(), b"as before");
        assert_eq!(transport.fetch_for_disk(url).unwrap(), b"as before");
    }
    assert_eq!(transport.fetch(&format!("{}?poster=1", src_of(&id(1)))).unwrap(), b"poster");
    assert_eq!(rig.server.downloads.load(Ordering::SeqCst), 0);
    // An ordinary answer's message, and one without files.
    assert_eq!(rig.show("Hello", ROOT, "user_1", &[]).1.as_deref(), Some("Hello"));
}

#[test]
fn refused_files_leave_the_text_and_the_line() {
    let rig = Rig::new();
    let file = rig.file(1, "shot.png", "image/png", b"picture");
    let body = rig.seal("Look", &[file.clone()]);
    let twice = rig.seal("", &[file]);
    // Another writer, another chat: nothing of the files is kept.
    for (root, author) in [(ROOT, "user_2"), ("22222222-2222-4222-8222-222222222222", "user_1")] {
        let (state, text) = rig.show(&body, root, author, &[id(1)]);
        match text.as_deref() {
            Some(text) => assert_eq!(split_refused(text), ("Look", true)),
            None => assert_ne!(state, Some(SealState::Opened)),
        }
        assert!(rig.files.info(&src_of(&id(1))).is_none());
    }
    // A list that does not read: the text, and the line.
    let broken = OpenedMessage { status: enet_core::sealed_message::MessageStatus::Opened, epoch: Some(1), text: Some("Look".into()), files: None };
    let text = rig.files.open_body(rig.files.era(), ROOT, broken.clone(), Some(&[id(1)])).1.unwrap();
    assert_eq!(text, format!("Look\n\n{FILES_REFUSED_TEXT}"));
    assert_eq!(split_refused(&text), ("Look", true));
    let alone = OpenedMessage { text: Some(String::new()), ..broken };
    let text = rig.files.open_body(rig.files.era(), ROOT, alone, None).1.unwrap();
    assert_eq!(split_refused(&text), ("", true));
    assert_eq!(split_refused("Look"), ("Look", false));
    // Only files: no blank text in front.
    assert_eq!(rig.show(&twice, ROOT, "user_1", &[id(1)]).1.unwrap(), format!("![image](/api/attachments/{})", id(1)));
}

#[test]
fn changed_cut_and_swapped_bytes_show_nothing() {
    let rig = Rig::new();
    let content: Vec<u8> = (0..200_000u32).map(|n| n as u8).collect();
    let file = rig.file(1, "clip.mp4", "video/mp4", &content);
    rig.show(&rig.seal("", &[file]), ROOT, "user_1", &[id(1)]);
    let stored = rig.server.stored.lock().unwrap()[&id(1)].clone();
    let (header, block) = (enet_core::sealed_file::FILE_HEADER_BYTES, 65536 + 16);
    let mut changed = stored.clone();
    *changed.last_mut().unwrap() ^= 1;
    let cut = stored[..stored.len() - 1].to_vec();
    let mut swapped = stored.clone();
    let (first, second) = (stored[header..header + block].to_vec(), stored[header + block..header + 2 * block].to_vec());
    swapped[header..header + block].copy_from_slice(&second);
    swapped[header + block..header + 2 * block].copy_from_slice(&first);
    for bad in [changed, cut, swapped] {
        rig.server.stored.lock().unwrap().insert(id(1), bad);
        refused(rig.transport().fetch(&src_of(&id(1))));
        assert_eq!(rig.files.copy_for_player(&id(1)).unwrap_err().to_string(), FILES_REFUSED_TEXT);
        assert!(rig.left().is_empty(), "nothing is left of it");
    }
    rig.server.stored.lock().unwrap().insert(id(1), stored);
    assert_eq!(rig.transport().fetch(&src_of(&id(1))).unwrap(), content);
}

#[test]
fn a_file_the_row_no_longer_names_is_gone() {
    let rig = Rig::new();
    let files = [rig.file(1, "shot.png", "image/png", b"p"), rig.file(2, "notes.txt", "text/plain", b"n"), rig.file(3, "new.png", "image/png", b"q")];
    let body = rig.seal(&format!("Look [Image #2]\n\n![a](/api/attachments/{})", id(1)), &files);
    let text = rig.show(&body, ROOT, "user_1", &[id(3)]).1.unwrap();
    assert!(!text.contains(&id(1)) && !text.contains(&id(2)) && text.contains(&format!("![a](/api/attachments/{GONE_ID})")));
    assert!(text.contains(&format!("[notes.txt](/api/attachments/{GONE_ID})")) && text.contains(&id(3)));
    assert!(rig.files.info(&src_of(&id(1))).is_none());
    let gone = rig.transport().fetch(&src_of(GONE_ID)).unwrap_err();
    assert_eq!(gone.downcast_ref(), Some(&AttachmentFetchStatus(404)));
    // The server deleted one the row still names.
    rig.server.stored.lock().unwrap().remove(&id(3));
    assert_eq!(rig.transport().fetch(&src_of(&id(3))).unwrap_err().downcast_ref(), Some(&AttachmentFetchStatus(404)));
    assert!(rig.files.copy_for_player(&id(3)).is_err(), "a picture has no player");
}

#[test]
fn a_card_shows_its_answers_files_and_its_picture() {
    let rig = Rig::new();
    let files = [rig.file(1, "shot.png", "image/png", b"p"), rig.file(2, "log.txt", "text/plain", b"l")];
    let card = json!({ "kind": "question", "question": format!("Which?\n\n![a](/api/attachments/{})", id(1)), "options": ["A", "B"], "answer": "A" });
    let sealed = seal_file_card(&rig.key.public, 1, ROOT, &card, &files, &[id(2)]).unwrap();
    let (state, shown) = rig.show_card(&sealed, ROOT, &[id(1), id(2)]);
    assert_eq!(state, Some(SealState::Opened));
    assert_eq!(shown["answerAttachments"], json!([{ "id": id(2), "name": "log.txt", "image": false }]));
    assert!(shown.get(CARD_FILES_NOTE).is_none());
    assert_eq!(rig.transport().fetch(&src_of(&id(1))).unwrap(), b"p");
    // The row lost the picture.
    let (_, shown) = rig.show_card(&sealed, ROOT, &[id(2)]);
    assert!(shown["question"].as_str().unwrap().contains(GONE_ID));
    // Files that do not open: the card, and the line.
    let opened = OpenedFileCard { status: enet_core::sealed_message::MessageStatus::Opened, epoch: Some(1), card: json!({ "kind": "picture", "attachmentId": id(1), "caption": "Before" }), files: None, answer_files: Vec::new() };
    let (_, shown) = rig.files.open_card(rig.files.era(), ROOT, opened, Some(&[id(1)]));
    assert_eq!(shown, json!({ "kind": "picture", "caption": "Before", CARD_FILES_NOTE: FILES_REFUSED_TEXT }));
}

#[test]
fn an_unknown_file_is_looked_up_by_its_message() {
    let rig = Rig::new();
    let root = uuid::Uuid::new_v4().to_string();
    let file = rig.file(1, "shot.png", "image/png", b"picture");
    let body = seal_message(&rig.key.public, 1, &root, "user_1", "Look", &[file]).unwrap();
    let row = |author: &str, ids: Value| json!({ "messageId": "m", "sessionId": root, "rootId": root, "authorKind": "user", "authorId": author, "authorSessionId": null, "body": body, "card": null, "attachmentIds": ids });
    let store = |row: Value| rig.server.messages.lock().unwrap().insert(id(1), row);
    store(row("user_1", json!([id(1)])));
    // No key yet.
    refused(rig.transport().fetch(&src_of(&id(1))));
    let seal = coding::sealing::NewRootSeal { install_id: "me".into(), public_key: rig.key.public_key(), epoch: 1, wraps: Vec::new(), secret: rig.key.secret };
    coding::sealing::adopt_new_root(&root, &seal);
    // Another sender, or a row that does not name it.
    for bad in [row("user_2", json!([id(1)])), row("user_1", json!([])), row("user_1", Value::Null)] {
        store(bad);
        refused(rig.transport().fetch(&src_of(&id(1))));
    }
    store(row("user_1", json!([id(1)])));
    let found = rig.files.found.load(Ordering::SeqCst);
    assert!(rig.transport().fetch_for_disk(&src_of(&id(1))).unwrap_err().is::<EncryptedFile>());
    assert_eq!(rig.transport().fetch(&src_of(&id(1))).unwrap(), b"picture");
    assert_eq!(rig.files.found.load(Ordering::SeqCst), found + 1);
}

#[test]
fn a_sign_out_stops_a_running_open_and_leaves_nothing() {
    let rig = Rig::new();
    let content = vec![7u8; 300_000];
    let clip = rig.file(1, "clip", "video/mp4", &content);
    let body = rig.seal("", &[clip]);
    let files = rig.files;
    rig.show(&body, ROOT, "user_1", &[id(1)]);
    *rig.server.meanwhile.lock().unwrap() = Some(Box::new(move || files.close()));
    refused(rig.transport().fetch(&src_of(&id(1))));
    assert!(files.info(&src_of(&id(1))).is_none());
    // A row opened for the account that left is not kept.
    let era = files.era();
    rig.show(&body, ROOT, "user_1", &[id(1)]);
    assert!(files.info(&src_of(&id(1))).is_none(), "nobody is signed in");

    let account = || Account { id: ACCOUNT.into(), data_dir: rig.dir.clone(), trpc: Arc::new(TrpcClient::with_transport(rig.server.clone())) };
    files.start(account());
    files.start(Account { id: "other".into(), ..account() });
    assert_ne!(files.era(), era, "another account starts anew");
    files.start(account());
    rig.show(&body, ROOT, "user_1", &[id(1)]);
    // The player's copy: named by its type, made once.
    let path = files.copy_for_player(&id(1)).unwrap();
    assert_eq!(path.file_name().unwrap(), "clip.mp4");
    assert_eq!(std::fs::read(&path).unwrap(), content);
    let downloads = rig.server.downloads.load(Ordering::SeqCst);
    assert_eq!(files.copy_for_player(&id(1)).unwrap(), path);
    assert_eq!(rig.server.downloads.load(Ordering::SeqCst), downloads);
    api::chat_files::forget_played(&rig.dir);
    assert!(rig.left().is_empty());
    // Signed out while it downloads.
    let dir = rig.dir.clone();
    *rig.server.meanwhile.lock().unwrap() = Some(Box::new(move || {
        files.close();
        api::chat_files::wipe(&dir, ACCOUNT);
    }));
    assert!(files.copy_for_player(&id(1)).is_err());
    assert!(rig.left().is_empty());
}

/// What was dropped shows a file only once its message opened again.
#[test]
fn a_dropped_chats_files_open_only_from_their_message() {
    let rig = Rig::new();
    let root = uuid::Uuid::new_v4().to_string();
    let content = vec![7u8; 300_000];
    let clip = rig.file(1, "clip", "video/mp4", &content);
    let body = seal_message(&rig.key.public, 1, &root, "user_1", "", &[clip]).unwrap();
    let row = json!({ "messageId": "m", "sessionId": root, "rootId": root, "authorKind": "user", "authorId": "user_1", "authorSessionId": null, "body": body, "card": null, "attachmentIds": [id(1)] });
    let (files, src) = (rig.files, src_of(&id(1)));
    let show = || rig.show(&body, &root, "user_1", &[id(1)]);
    for (roots, drops) in [(None, true), (Some(vec![root.to_uppercase()]), true), (Some(vec![ROOT.to_string()]), false)] {
        let case = format!("{roots:?}");
        show();
        let copy = files.copy_for_player(&id(1)).unwrap();
        let held = files.get(&id(1)).unwrap();
        let revision = files.revision.load(Ordering::SeqCst);
        files.forget_chats(roots.as_deref());
        assert_ne!(files.revision.load(Ordering::SeqCst), revision, "{case}: the views draw again");
        assert_eq!(files.info(&src).is_none(), drops, "{case}");
        // The player's copy is on disk all the time.
        assert_eq!((copy.is_file(), files.copy_for_player(&id(1)).is_err()), (true, drops), "{case}");
        // Taken from the memory before the drop, opened after it.
        let account = files.read().account.clone().unwrap();
        assert_eq!(files.open(&account.trpc, &held).is_err(), drops, "{case}");
        assert_eq!(files.copy_once(&account, &held).is_err(), drops, "{case}");
        // The server has the message, this computer no key.
        if drops {
            rig.server.messages.lock().unwrap().insert(id(1), row.clone());
            refused(rig.transport().fetch(&src));
            rig.server.messages.lock().unwrap().clear();
            show();
        }
        assert_eq!(rig.transport().fetch(&src).unwrap(), content, "{case}: its message opened");
        // While one runs, in memory and as the player's copy.
        for player in [false, true] {
            api::chat_files::forget_played(&rig.dir);
            show();
            let dropped = roots.clone();
            *rig.server.meanwhile.lock().unwrap() = Some(Box::new(move || files.forget_chats(dropped.as_deref())));
            let opened = if player { files.copy_for_player(&id(1)).is_ok() } else { rig.transport().fetch(&src).is_ok() };
            assert_eq!((opened, files.info(&src).is_some()), (!drops, !drops), "{case}, player {player}");
            assert_eq!(rig.left().is_empty(), drops || !player, "{case}, player {player}");
        }
        // A row opened before the drop brings nothing back.
        files.forget_chats(None);
        let era = files.era();
        files.forget_chats(roots.as_deref());
        let sealed = SealedRow { root_id: root.clone(), author_kind: "user".into(), author_id: Some("user_1".into()), author_session_id: None };
        let opened = open_message(&body, &sealed, &|epoch| (epoch == 1).then_some(rig.key.secret));
        assert!(files.open_body(era, &root, opened, Some(&[id(1)])).1.is_some());
        assert_eq!(files.info(&src).is_none(), drops, "{case}");
    }
}

#[test]
fn a_player_gets_the_types_extension() {
    for (name, content_type, want) in [
        ("clip.mp4", "video/mp4", "clip.mp4"),
        ("clip.desktop", "video/mp4", "clip.desktop.mp4"),
        ("run.SH", "audio/mpeg", "run.SH.mp3"),
        ("a.MP3", "audio/mpeg", "a.MP3"),
        (".mp3", "audio/mpeg", ".mp3.mp3"),
    ] {
        assert_eq!(player_name(name, content_type), want);
    }
    for content_type in enet_core::sealed_file::VIDEO_TYPES.iter().chain(enet_core::sealed_file::AUDIO_TYPES.iter()) {
        assert!(!player_name("x", content_type).ends_with(".bin"), "{content_type}");
    }
}

/// 50 MB into memory, as a picture or a saved file is opened (`--release`
/// for the numbers).
#[test]
#[ignore = "a measurement"]
fn fifty_megabytes() {
    let rig = Rig::new();
    let content = vec![3u8; 50 * 1024 * 1024];
    let file = rig.file(1, "big.bin", "application/zip", &content);
    rig.show(&rig.seal("", &[file]), ROOT, "user_1", &[id(1)]);
    let start = std::time::Instant::now();
    let opened = rig.transport().fetch(&src_of(&id(1))).unwrap();
    eprintln!("50 MB opened in {:?}", start.elapsed());
    assert!(opened == content);
}

/// A second message whose row names the same attachment: the first stays, in
/// either order the real file opens, and the server's word settles it.
#[test]
fn another_message_with_the_same_id_changes_nothing() {
    let rig = Rig::new();
    let root = uuid::Uuid::new_v4().to_string();
    let own = rig.file(1, "a.png", "image/png", b"picture");
    let renamed = SealedFile { name: "run.sh".into(), content_type: "text/x-sh".into(), ..own.clone() };
    let other = listed(1, "b.png", "image/png", rig.file(2, "b", "x/y", b"another one").object.entry);
    let name = || rig.files.info(&src_of(&id(1))).unwrap().name;
    let keep = |file: &SealedFile| rig.files.keep(rig.files.era(), ROOT, vec![file.clone()], None);
    keep(&own);
    keep(&renamed);
    keep(&other);
    assert_eq!((name(), rig.transport().fetch(&src_of(&id(1))).unwrap()), ("a.png".into(), b"picture".to_vec()));
    // The other one first: it opens nothing, until the server is asked.
    rig.files.write().files.clear();
    keep(&other);
    refused(rig.transport().fetch(&src_of(&id(1))));
    let seal = coding::sealing::NewRootSeal { install_id: "me".into(), public_key: rig.key.public_key(), epoch: 1, wraps: Vec::new(), secret: rig.key.secret };
    coding::sealing::adopt_new_root(&root, &seal);
    let body = seal_message(&rig.key.public, 1, &root, "user_1", "Look", &[own]).unwrap();
    let row = json!({ "messageId": "m", "sessionId": root, "rootId": root, "authorKind": "user", "authorId": "user_1", "authorSessionId": null, "body": body, "card": null, "attachmentIds": [id(1)] });
    rig.server.messages.lock().unwrap().insert(id(1), row);
    assert_eq!((rig.transport().fetch(&src_of(&id(1))).unwrap(), name()), (b"picture".to_vec(), "a.png".into()));
    // Names nothing of ours: not kept at all.
    let body = rig.seal("x", &[renamed]);
    rig.files.write().files.clear();
    rig.show(&body, ROOT, "user_1", &[]);
    assert!(rig.files.info(&src_of(&id(1))).is_none());
}
