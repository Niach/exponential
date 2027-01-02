//! The mail connector against a small IMAP and SMTP server of the test's
//! own, over real TLS with a certificate made here. Every mail, name and
//! address is made up.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::STANDARD, Engine};
use ede_connectors::keyring::{Keyring, KeyringError, MemoryKeyring};
use ede_connectors::mail::{tls::Trust, Mail};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use serde_json::{json, Value};

const PASSWORD: &str = "correct horse";

#[derive(Clone)]
struct Message {
    uid: u32,
    seen: bool,
    from: &'static str,
    subject: &'static str,
    structure: &'static str,
    parts: Vec<(&'static str, Vec<u8>)>,
}

const PLAIN: &str = r#"("text" "plain" ("charset" "utf-8") NIL NIL "8bit" 20 1 NIL NIL NIL NIL)"#;
const WITH_FILE: &str = r#"(("text" "html" ("charset" "utf-8") NIL NIL "7bit" 20 1)("application" "pdf" ("name" "Labels.pdf") NIL NIL "base64" 12 NIL ("attachment" ("filename" "../Labels.pdf")))"mixed")"#;

fn message(uid: u32, subject: &'static str, text: &str) -> Message {
    Message { uid, seen: false, from: "Mira Lane <mira@example.org>", subject, structure: PLAIN, parts: vec![("1", text.as_bytes().to_vec())] }
}

#[derive(Default)]
struct World {
    validity: u32,
    inbox: Vec<Message>,
    archive: Vec<Message>,
    sent: Vec<String>,
    delivered: Vec<(Vec<String>, String)>,
    logins: usize,
    password: String,
    /// Connections end at once.
    down: bool,
    /// The connection ends when a mail has been handed over whole.
    dies_after_data: bool,
    refuses_archive: bool,
    /// This uid's structure is answered with nonsense.
    nonsense: Option<u32>,
    /// The answer to a FETCH with one of these words in it is a no.
    refuses: Option<&'static str>,
    /// The connection ends when it is asked for one of these mails.
    dies_at: Vec<u32>,
    /// SMTP says nothing yet.
    smtp_waits: bool,
}

type Shared = Arc<Mutex<World>>;
type Tls = BufReader<StreamOwned<ServerConnection, TcpStream>>;

struct Server {
    world: Shared,
    imap: u16,
    smtp: u16,
    root: CertificateDer<'static>,
}

impl Server {
    fn start(inbox: Vec<Message>) -> Server {
        let made = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let root = made.cert.der().clone();
        let key = PrivateKeyDer::try_from(made.signing_key.serialize_der()).unwrap();
        let config = Arc::new(ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![root.clone()], key).unwrap());
        let world = Arc::new(Mutex::new(World { validity: 7, inbox, password: PASSWORD.into(), ..World::default() }));
        let listen = |talk: fn(Tls, &Shared) -> Option<()>| {
            let listener = TcpListener::bind("localhost:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let (world, config) = (world.clone(), config.clone());
            std::thread::spawn(move || {
                for tcp in listener.incoming().flatten() {
                    if world.lock().unwrap().down {
                        continue;
                    }
                    let (world, config) = (world.clone(), config.clone());
                    std::thread::spawn(move || talk(BufReader::new(StreamOwned::new(ServerConnection::new(config).unwrap(), tcp)), &world));
                }
            });
            port
        };
        let (imap, smtp) = (listen(imap), listen(smtp));
        Server { world, imap, smtp, root }
    }

    fn servers(&self) -> Value {
        json!({"imap": "localhost", "imapPort": self.imap, "smtp": "localhost", "smtpPort": self.smtp, "user": "lea"})
    }

    fn with<T>(&self, run: impl FnOnce(&mut World) -> T) -> T {
        run(&mut self.world.lock().unwrap())
    }
}

fn say(s: &mut Tls, text: &str) -> Option<()> {
    s.get_mut().write_all(text.as_bytes()).and_then(|()| s.get_mut().flush()).ok()
}

fn hear(s: &mut Tls) -> Option<String> {
    let mut line = String::new();
    s.read_line(&mut line).ok().filter(|n| *n > 0)?;
    Some(line.trim_end().to_string())
}

fn signed_in(world: &Shared, encoded: &str) -> bool {
    let mut world = world.lock().unwrap();
    world.logins += 1;
    STANDARD.decode(encoded).unwrap() == format!("\0lea\0{}", world.password).as_bytes()
}

fn imap(mut s: Tls, world: &Shared) -> Option<()> {
    say(&mut s, "* OK hello\r\n")?;
    loop {
        let line = hear(&mut s)?;
        if world.lock().unwrap().down {
            return None;
        }
        let (tag, command) = line.split_once(' ')?;
        let words: Vec<&str> = command.split(' ').collect();
        let mut out = String::new();
        let mut end = "OK done";
        match words[0] {
            "CAPABILITY" => out.push_str("* CAPABILITY IMAP4rev1 AUTH=PLAIN MOVE UIDPLUS\r\n"),
            "AUTHENTICATE" => {
                say(&mut s, "+ \r\n")?;
                let line = hear(&mut s)?;
                if !signed_in(world, &line) {
                    end = "NO [AUTHENTICATIONFAILED] lea@example.com is wrong";
                }
            }
            "SELECT" => out = format!("* 1 EXISTS\r\n* OK [UIDVALIDITY {}] x\r\n", world.lock().unwrap().validity),
            "LIST" => out.push_str("* LIST (\\HasNoChildren) \"/\" INBOX\r\n* LIST (\\Archive) \"/\" \"Old mail\"\r\n* LIST (\\Sent) \"/\" Sent\r\n"),
            "APPEND" => {
                let size: usize = command.rsplit_once('{')?.1.trim_end_matches('}').parse().ok()?;
                say(&mut s, "+ go\r\n")?;
                let mut mail = vec![0; size + 2];
                s.read_exact(&mut mail).ok()?;
                world.lock().unwrap().sent.push(String::from_utf8(mail).ok()?);
            }
            "UID" => {
                let mut world = world.lock().unwrap();
                let uids: Vec<u32> = words[2].split(',').filter_map(|u| u.parse().ok()).collect();
                match words[1] {
                    "SEARCH" => out = format!("* SEARCH {}\r\n", world.inbox.iter().map(|m| m.uid.to_string()).collect::<Vec<_>>().join(" ")),
                    "STORE" => world.inbox.iter_mut().filter(|m| uids.contains(&m.uid)).for_each(|m| m.seen = words[3].starts_with('+')),
                    "MOVE" if world.refuses_archive => end = "NO not now",
                    "MOVE" => {
                        assert!(command.ends_with("\"Old mail\""));
                        let (gone, stays) = world.inbox.drain(..).partition(|m| uids.contains(&m.uid));
                        world.inbox = stays;
                        world.archive.extend::<Vec<Message>>(gone);
                    }
                    "FETCH" if command.contains("BODY") && uids.iter().any(|u| world.dies_at.contains(u)) => return None,
                    "FETCH" if world.refuses.is_some_and(|r| command.contains(r)) => end = "NO not now",
                    "FETCH" => {
                        for (n, m) in world.inbox.iter().enumerate().filter(|(_, m)| uids.contains(&m.uid)) {
                            let mut items = format!("UID {} FLAGS ({})", m.uid, if m.seen { "\\Seen" } else { "" });
                            if command.contains("BODYSTRUCTURE") {
                                let structure = if world.nonsense == Some(m.uid) { "((((" } else { m.structure };
                                let head = format!("From: {}\r\nTo: lea@example.com\r\nSubject: {}\r\nMessage-ID: <{}@example.org>\r\n\r\n", m.from, m.subject, m.uid);
                                items.push_str(&format!(" INTERNALDATE \" 1-Jan-2027 10:00:{:02} +0000\" BODYSTRUCTURE {structure} BODY[HEADER.FIELDS (FROM)] {{{}}}\r\n{head}", m.uid % 60, head.len()));
                            } else if let Some(section) = command.split("BODY.PEEK[").nth(1).and_then(|r| r.split(']').next()) {
                                let part = m.parts.iter().find(|p| p.0 == section).map(|p| String::from_utf8(p.1.clone()).unwrap())?;
                                items.push_str(&format!(" BODY[{section}]<0> {{{}}}\r\n{part}", part.len()));
                            }
                            out.push_str(&format!("* {} FETCH ({items})\r\n", n + 1));
                        }
                    }
                    _ => end = "BAD what",
                }
            }
            "LOGOUT" => {
                say(&mut s, &format!("* BYE\r\n{tag} OK bye\r\n"))?;
                return None;
            }
            _ => end = "BAD what",
        }
        say(&mut s, &format!("{out}{tag} {end}\r\n"))?;
    }
}

fn smtp(mut s: Tls, world: &Shared) -> Option<()> {
    while world.lock().unwrap().smtp_waits {
        std::thread::sleep(Duration::from_millis(5));
    }
    say(&mut s, "220 hello\r\n")?;
    let mut to = Vec::new();
    loop {
        let line = hear(&mut s)?;
        let answer = match line.split([' ', ':']).next()? {
            "EHLO" => {
                assert_eq!(line, "EHLO localhost", "no name of this computer");
                "250-localhost\r\n250-AUTH PLAIN\r\n250 8BITMIME"
            }
            "AUTH" if signed_in(world, line.split(' ').nth(2)?) => "235 in",
            "AUTH" => "535 no",
            "RCPT" if line.contains("nobody@") => "550 no such person",
            "RCPT" => {
                to.push(line.split(['<', '>']).nth(1)?.to_string());
                "250 ok"
            }
            "DATA" => {
                say(&mut s, "354 go\r\n")?;
                let mut mail = String::new();
                loop {
                    let line = hear(&mut s)?;
                    if line == "." {
                        break;
                    }
                    mail.push_str(&line);
                    mail.push('\n');
                }
                let mut world = world.lock().unwrap();
                let refused = [("big\n", "552 5.3.4 too big"), ("many\n", "550 5.4.5 daily limit"), ("busy\n", "451 later")].into_iter().find(|(text, _)| mail.ends_with(text));
                world.delivered.push((std::mem::take(&mut to), mail));
                if world.dies_after_data {
                    return None;
                }
                refused.map_or("250 taken", |(_, answer)| answer)
            }
            "QUIT" => {
                say(&mut s, "221 bye\r\n")?;
                return None;
            }
            _ => "250 ok",
        };
        say(&mut s, &format!("{answer}\r\n"))?;
    }
}

/// The connector over `dir`, as the daemon runs it.
struct Desk {
    mail: Mail,
    keyring: Arc<MemoryKeyring>,
}

impl Desk {
    fn open(dir: &Path, keyring: &Arc<MemoryKeyring>, root: Option<CertificateDer<'static>>) -> Desk {
        let mail = Mail::new(dir.to_path_buf(), keyring.clone(), Trust { extra: root });
        mail.start(Box::new(|| {}));
        Desk { mail, keyring: keyring.clone() }
    }

    fn new(dir: &Path, server: &Server) -> Desk {
        Desk::open(dir, &Arc::default(), Some(server.root.clone()))
    }

    fn call(&self, action: &str, args: Value) -> Value {
        self.mail.call(action, &args).unwrap_or_else(|e| panic!("{action}: {e}"))
    }

    /// Waits for a snapshot that is as `wanted`.
    fn until(&self, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        let started = Instant::now();
        loop {
            let now = self.mail.snapshot();
            if wanted(&now) {
                return now;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "{what}: {now:#}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn add(&self, server: &Server, password: &str) -> Value {
        self.call("add", json!({"address": "lea@example.com", "password": password, "name": "Lea", "servers": server.servers()}));
        self.until("the sign-in", |s| s["setup"]["state"] != "checking")
    }

    /// With the account in and everything fetched.
    fn ready(dir: &Path, server: &Server) -> (Desk, Value) {
        let desk = Desk::new(dir, server);
        assert_eq!(desk.add(server, PASSWORD)["setup"]["state"], "done");
        let count = server.with(|w| w.inbox.len());
        let now = desk.until("the mails", |s| s["mails"].as_array().unwrap().len() == count && !s["accounts"][0]["synced"].is_null());
        (desk, now)
    }
}

fn wait(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn files(dir: &Path, out: &mut Vec<(std::path::PathBuf, String)>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o700, "{path:?}");
            files(&path, out);
        } else if let Ok(text) = std::fs::read_to_string(&path) {
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600, "{path:?}");
            out.push((path, text));
        }
    }
}

#[test]
fn an_inbox_is_read_marked_and_archived() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(vec![message(1, "Keys", "Hi Lea,\nsee https://example.org/plan"), message(2, "Prints", "Hello")]);
    let (desk, now) = Desk::ready(&dir.path().join("c"), &server);
    assert_eq!((now["unread"].as_u64(), now["mails"][0]["subject"].as_str(), now["mails"][1]["preview"].as_str()), (Some(2), Some("Prints"), Some("Hi Lea, see https://example.org/plan")));
    assert_eq!(now["mails"][0]["from"], json!({"name": "Mira Lane", "address": "mira@example.org"}));
    let id = now["mails"][1]["id"].clone();
    let opened = desk.call("open", json!({"mail": id}));
    assert_eq!(opened["text"][1], json!({"text": "https://example.org/plan", "url": "https://example.org/plan"}));
    assert_eq!(desk.mail.snapshot()["unread"], 1, "at once");
    wait("read at the server", || server.with(|w| w.inbox[0].seen));
    desk.call("mark", json!({"mail": id, "seen": false}));
    wait("unread at the server", || server.with(|w| !w.inbox[0].seen));
    desk.call("archive", json!({"mail": id}));
    assert_eq!(desk.mail.snapshot()["mails"].as_array().unwrap().len(), 1, "at once");
    wait("archived at the server", || server.with(|w| w.archive.len() == 1 && w.inbox.len() == 1));
    assert!(desk.mail.call("open", &json!({"mail": id})).is_err());
    assert_eq!(server.with(|w| w.logins), 3, "one connection for all of it, after the two of the sign-in");
    let mut all = Vec::new();
    files(&dir.path().join("c"), &mut all);
    assert!(all.len() >= 3 && all.iter().all(|(_, text)| !text.contains(PASSWORD)), "the password is in no file");
}

#[test]
fn a_refused_password_is_not_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(vec![message(1, "Keys", "Hi")]);
    let (desk, _) = Desk::ready(dir.path(), &server);
    server.with(|w| (w.password, w.down) = ("new one".into(), true));
    desk.call("check", json!({}));
    desk.until("offline", |s| s["accounts"][0]["trouble"] == "offline");
    server.with(|w| w.down = false);
    desk.call("check", json!({}));
    let now = desk.until("refused", |s| s["accounts"][0]["trouble"] == "refused");
    assert_eq!(now["mails"].as_array().unwrap().len(), 1, "what is here stays readable");
    let logins = server.with(|w| w.logins);
    for _ in 0..5 {
        desk.call("check", json!({}));
        desk.call("mark", json!({"mail": now["mails"][0]["id"], "seen": true}));
    }
    desk.call("send", json!({"account": now["accounts"][0]["id"], "to": ["jon@example.org"], "text": "x"}));
    desk.until("not sent", |s| s["outbox"][0]["trouble"] == "refused");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(server.with(|w| w.logins), logins);
    let account = now["accounts"][0]["id"].clone();
    desk.call("sign_in", json!({"account": account, "password": "wrong"}));
    desk.until("refused again", |s| s["setup"]["state"] == "failed" && s["setup"]["trouble"] == "refused" && s["setup"]["side"] == "imap");
    desk.call("sign_in", json!({"account": account, "password": "new one"}));
    desk.until("in again", |s| s["setup"]["state"] == "done" && s["accounts"][0]["trouble"].is_null());
    wait("what was done meanwhile", || server.with(|w| w.inbox[0].seen));
}

#[test]
fn a_certificate_nobody_vouches_for_ends_it() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(Vec::new());
    let desk = Desk::open(dir.path(), &Arc::default(), None);
    assert!(desk.mail.call("add", &json!({"address": "lea@example.com", "password": PASSWORD})).is_err(), "guessed servers are shown first");
    let now = desk.add(&server, PASSWORD);
    assert_eq!((&now["setup"]["trouble"], &now["setup"]["side"]), (&json!("certificate"), &json!("imap")));
    assert_eq!((server.with(|w| w.logins), desk.keyring.len(), now["accounts"].as_array().unwrap().len()), (0, 0, 0));
}

#[test]
fn a_sign_in_is_kept_only_in_the_keyring() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(Vec::new());
    let desk = Desk::new(dir.path(), &server);
    for (trouble, said) in [(KeyringError::Locked, "keyringLocked"), (KeyringError::Missing, "noKeyring")] {
        desk.keyring.fail(Some(trouble));
        let now = desk.add(&server, PASSWORD);
        assert_eq!((&now["setup"]["state"], &now["setup"]["trouble"]), (&json!("failed"), &json!(said)));
        assert!(now["accounts"].as_array().unwrap().is_empty());
    }
    desk.keyring.fail(None);
    assert_eq!(desk.add(&server, PASSWORD)["setup"]["state"], "done");
    assert_eq!(desk.mail.call("add", &json!({"address": "LEA@example.com", "password": "x", "servers": server.servers()})), Err("This account is already here.".into()));
}

#[test]
fn a_mail_goes_out_once() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(vec![message(1, "Keys", "Hi")]);
    let (desk, now) = Desk::ready(dir.path(), &server);
    let account = now["accounts"][0]["id"].clone();
    desk.call("send", json!({"account": account, "to": ["mira@example.org"], "subject": "Re: Keys", "text": "Ja, schön!", "mail": now["mails"][0]["id"]}));
    wait("sent and filed", || server.with(|w| w.sent.len() == 1));
    let (to, mail) = server.with(|w| w.delivered[0].clone());
    assert_eq!(to, ["mira@example.org"]);
    assert!(mail.contains("In-Reply-To: <1@example.org>") && mail.contains("From: Lea <lea@example.com>"), "{mail}");
    desk.until("an empty outbox", |s| s["outbox"].as_array().unwrap().is_empty());

    desk.call("send", json!({"account": account, "to": ["jon@example.org", "nobody@example.org"], "text": "x"}));
    let now = desk.until("refused", |s| s["outbox"][0]["state"] == "failed");
    assert_eq!((&now["outbox"][0]["refused"], &now["outbox"][0]["trouble"]), (&json!("nobody@example.org"), &json!("recipient")));
    assert_eq!(server.with(|w| w.delivered.len()), 1, "to everyone or to nobody");
    // Put right and sent again: the one before is gone.
    desk.call("send", json!({"account": account, "to": ["jon@example.org"], "text": "x", "out": now["outbox"][0]["id"]}));
    desk.until("sent instead", |s| s["outbox"].as_array().unwrap().is_empty());
    wait("filed", || server.with(|w| w.sent.len() == 2));

    for (text, trouble) in [("big", "tooLarge"), ("many", "limit"), ("busy", "later")] {
        desk.call("send", json!({"account": account, "to": ["jon@example.org"], "text": text}));
        let now = desk.until(trouble, |s| s["outbox"][0]["trouble"] == trouble);
        desk.call("discard", json!({"out": now["outbox"][0]["id"]}));
    }
    server.with(|w| w.delivered.truncate(2));

    server.with(|w| w.dies_after_data = true);
    desk.call("send", json!({"account": account, "to": ["jon@example.org"], "subject": "Once", "text": "x"}));
    let now = desk.until("unsure", |s| s["outbox"][0]["state"] == "unsure");
    server.with(|w| w.dies_after_data = false);
    desk.call("check", json!({}));
    let again = Desk::open(dir.path(), &desk.keyring, Some(server.root.clone()));
    again.until("started again", |s| !s["accounts"][0]["synced"].is_null());
    assert_eq!((server.with(|w| w.delivered.len()), &again.mail.snapshot()["outbox"][0]["state"]), (3, &json!("unsure")), "never again by itself");
    assert_eq!(again.call("open_out", json!({"out": now["outbox"][0]["id"]}))["draft"]["subject"], "Once");
    again.call("send_again", json!({"out": now["outbox"][0]["id"]}));
    wait("sent by the person's word", || server.with(|w| w.sent.len() == 3));
    let id = |n: usize| server.with(|w| w.delivered[n].1.lines().find(|l| l.starts_with("Message-ID")).map(str::to_string)).unwrap();
    assert_eq!(id(2), id(3), "the same mail, should both arrive");
}

#[test]
fn offline_is_caught_up_with() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(vec![message(1, "Keys", "Hi"), message(2, "Prints", "Hi")]);
    let (desk, now) = Desk::ready(dir.path(), &server);
    server.with(|w| w.down = true);
    desk.call("archive", json!({"mail": now["mails"][0]["id"]}));
    desk.call("send", json!({"account": now["accounts"][0]["id"], "to": ["jon@example.org"], "text": "later"}));
    desk.until("offline", |s| s["accounts"][0]["trouble"] == "offline" && s["outbox"][0]["state"] == "failed" && s["outbox"][0]["trouble"] == "offline");
    // Ended and started again meanwhile.
    let again = Desk::open(dir.path(), &desk.keyring, Some(server.root.clone()));
    assert_eq!((again.mail.snapshot()["mails"].as_array().unwrap().len(), &again.mail.snapshot()["outbox"][0]["state"]), (1, &json!("failed")));
    drop(desk);
    server.with(|w| w.down = false);
    again.call("check", json!({}));
    wait("archived", || server.with(|w| w.archive.len() == 1));
    let now = again.until("back", |s| s["accounts"][0]["trouble"].is_null());
    assert!(server.with(|w| w.delivered.is_empty()), "a mail goes only when the person sends it");
    again.call("send_again", json!({"out": now["outbox"][0]["id"]}));
    wait("sent", || server.with(|w| w.delivered.len() == 1));
}

#[test]
fn a_refused_archive_brings_the_mail_back() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(vec![message(1, "Keys", "Hi")]);
    let (desk, now) = Desk::ready(dir.path(), &server);
    server.with(|w| w.refuses_archive = true);
    desk.call("archive", json!({"mail": now["mails"][0]["id"]}));
    let now = desk.until("a notice", |s| s["notices"][0]["kind"] == "notArchived" && s["mails"].as_array().unwrap().len() == 1);
    desk.call("dismiss", json!({"notice": now["notices"][0]["id"]}));
    assert!(desk.mail.snapshot()["notices"].as_array().unwrap().is_empty());
}

#[test]
fn another_validity_means_other_mails() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(vec![message(1, "Keys", "Hi")]);
    let (desk, before) = Desk::ready(dir.path(), &server);
    server.with(|w| (w.validity, w.inbox) = (8, vec![message(1, "Another", "Ho")]));
    desk.call("check", json!({}));
    desk.until("the other mail", |s| s["mails"][0]["subject"] == "Another");
    assert!(desk.mail.call("archive", &json!({"mail": before["mails"][0]["id"]})).is_err(), "the old mail's id names no other mail");
}

#[test]
fn a_mail_that_makes_no_sense_holds_up_no_other() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start((1..=30).map(|n| message(n, "Keys", "Hi")).collect());
    server.with(|w| w.nonsense = Some(15));
    let (desk, _) = Desk::ready(dir.path(), &server);
    let now = desk.until("all", |s| s["accounts"][0]["trouble"].is_null());
    assert_eq!(now["mails"].as_array().unwrap().iter().filter(|m| m["unreadable"] == true).count(), 1);
}

/// A mail made of so many parts that reading them all would take too much.
#[test]
fn a_mail_of_too_many_values_hides_no_other() {
    let dir = tempfile::tempdir().unwrap();
    let mut huge = message(3, "Huge", "Hi");
    huge.structure = Box::leak(format!("({})", "a ".repeat(200_001)).into_boxed_str());
    let server = Server::start(vec![huge, message(1, "Keys", "Hi"), message(2, "Prints", "Hi")]);
    let (desk, now) = Desk::ready(dir.path(), &server);
    assert_eq!(texts(&now), 2, "both others, at once");
    assert_eq!(now["mails"].as_array().unwrap().iter().filter(|m| m["unreadable"] == true).count(), 1);
    drop(desk);
}

#[test]
fn an_attachment_is_saved_where_the_person_says() {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("Downloads");
    std::fs::create_dir(&to).unwrap();
    let mut with_file = message(1, "Labels", "");
    (with_file.structure, with_file.parts) = (WITH_FILE, vec![("1", b"<p>Labels <b>here</b></p>".to_vec()), ("2", b"UERGIGhlcmU=".to_vec())]);
    let server = Server::start(vec![with_file]);
    let (desk, now) = Desk::ready(&dir.path().join("c"), &server);
    assert_eq!((&now["mails"][0]["attachments"], &now["mails"][0]["preview"]), (&json!(1), &json!("Labels here")));
    desk.call("save_attachment", json!({"mail": now["mails"][0]["id"], "attachment": 0, "folder": to}));
    let now = desk.until("saved", |s| s["notices"][0]["kind"] == "saved");
    let path = now["notices"][0]["file"].as_str().unwrap();
    assert!(Path::new(path).starts_with(&to), "{path}");
    assert_eq!(std::fs::read(path).unwrap(), b"PDF here");
    assert!(desk.mail.call("save_attachment", &json!({"mail": now["mails"][0]["id"], "attachment": 0, "folder": "Downloads"})).is_err());
}

#[test]
fn a_removed_account_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(vec![message(1, "Keys", "Hi")]);
    let (desk, now) = Desk::ready(dir.path(), &server);
    let args = json!({"account": now["accounts"][0]["id"]});
    desk.keyring.fail(Some(KeyringError::Locked));
    assert!(desk.mail.call("remove", &args).is_err());
    assert_eq!(desk.mail.snapshot()["accounts"].as_array().unwrap().len(), 1, "nothing is taken while the sign-in would stay");
    desk.keyring.fail(None);
    desk.call("check", json!({}));
    desk.call("remove", args);
    let now = desk.mail.snapshot();
    assert_eq!((&now["accounts"], &now["mails"], &now["unread"]), (&json!([]), &json!([]), &json!(0)));
    std::thread::sleep(Duration::from_millis(200));
    let mut left = Vec::new();
    files(dir.path(), &mut left);
    assert_eq!(desk.keyring.len(), 0);
    assert!(left.iter().all(|(p, text)| p.ends_with("accounts.json") && text == "[]"), "{left:?}");
}

/// Without a keyring an account can still be removed; its sign-in goes as
/// soon as there is one again.
#[test]
fn a_sign_in_left_behind_is_deleted_later() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(Vec::new());
    let (desk, now) = Desk::ready(dir.path(), &server);
    desk.keyring.fail(Some(KeyringError::Missing));
    desk.call("remove", json!({"account": now["accounts"][0]["id"]}));
    desk.keyring.fail(None);
    assert_eq!(desk.keyring.len(), 1);
    let again = Desk::open(dir.path(), &desk.keyring, None);
    wait("deleted", || again.keyring.len() == 0 && !dir.path().join("forget.json").exists());
}

fn texts(now: &Value) -> usize {
    now["mails"].as_array().unwrap().iter().filter(|m| m["unreadable"] == false && m["preview"] == "Hi").count()
}

/// A server that refuses everything for a while costs no mail and few
/// sign-ins, whether it refuses whole mails or only their text.
#[test]
fn a_server_that_says_no_for_a_while_loses_nothing() {
    for refuses in ["FETCH", "BODY.PEEK[1]"] {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start((1..=60).map(|n| message(n, "Keys", "Hi")).collect());
        server.with(|w| w.refuses = Some(refuses));
        let desk = Desk::new(dir.path(), &server);
        desk.add(&server, PASSWORD);
        for _ in 0..3 {
            desk.call("check", json!({}));
            let now = desk.until("trouble", |s| s["accounts"][0]["trouble"] == "server");
            assert!(now["mails"].as_array().unwrap().is_empty(), "nothing is given up: {refuses}");
            std::thread::sleep(Duration::from_millis(50));
        }
        server.with(|w| w.refuses = None);
        desk.call("check", json!({}));
        desk.until("all of them", |s| s["accounts"][0]["trouble"].is_null() && texts(s) == 60);
        let logins = server.with(|w| w.logins);
        assert!(logins <= 7, "{logins} sign-ins: {refuses}");
        // The same with mails here already, and new ones among the refused.
        server.with(|w| {
            w.refuses = Some("BODY");
            w.inbox.extend((61..=70).map(|n| message(n, "Keys", "Hi")));
        });
        desk.call("check", json!({}));
        assert_eq!(texts(&desk.until("trouble again", |s| s["accounts"][0]["trouble"] == "server")), 60);
        server.with(|w| w.refuses = None);
        desk.call("check", json!({}));
        desk.until("the new ones", |s| s["accounts"][0]["trouble"].is_null() && texts(s) == 70);
    }
}

/// Mails that end the connection each time, more of them in a row than a
/// pass has connections: the others come all the same.
#[test]
fn mails_the_server_never_gives_hold_up_no_other() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start((1..=40).map(|n| message(n, "Keys", "Hi")).collect());
    server.with(|w| w.dies_at = (35..=40).collect());
    let desk = Desk::new(dir.path(), &server);
    desk.add(&server, PASSWORD);
    let started = Instant::now();
    while !(texts(&desk.mail.snapshot()) == 34 && desk.mail.snapshot()["mails"].as_array().unwrap().len() == 40) {
        assert!(started.elapsed() < Duration::from_secs(20), "{:#}", desk.mail.snapshot()["accounts"]);
        desk.call("check", json!({}));
        std::thread::sleep(Duration::from_millis(50));
    }
    // The server gives them after all: asked for again, they come.
    server.with(|w| w.dies_at.clear());
    let again = Desk::open(dir.path(), &desk.keyring, Some(server.root.clone()));
    again.until("whole", |s| texts(s) == 40);
}

#[test]
fn a_mail_sent_again_from_another_account_is_gone_from_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(vec![message(1, "Keys", "Hi")]);
    let (desk, now) = Desk::ready(dir.path(), &server);
    let first = now["accounts"][0]["id"].clone();
    desk.call("add", json!({"address": "work@example.com", "password": PASSWORD, "servers": server.servers()}));
    let now = desk.until("both", |s| s["setup"]["state"] == "done" && s["accounts"].as_array().unwrap().len() == 2);
    let second = now["accounts"].as_array().unwrap().iter().find(|a| a["address"] == "work@example.com").unwrap()["id"].clone();
    let mail = now["mails"].as_array().unwrap().iter().find(|m| m["account"] == first).unwrap()["id"].clone();
    desk.call("send", json!({"account": first, "to": ["nobody@example.org"], "text": "x", "mail": mail}));
    let now = desk.until("refused", |s| s["outbox"][0]["state"] == "failed");
    assert_eq!(now["sent"], json!([]));
    let again = desk.call("send", json!({"account": second, "to": ["jon@example.org"], "text": "x", "out": now["outbox"][0]["id"]}));
    let now = desk.until("nothing left", |s| s["outbox"].as_array().unwrap().is_empty());
    wait("sent once", || server.with(|w| w.delivered.len() == 1));
    assert!(server.with(|w| w.delivered[0].1.contains("In-Reply-To: <1@example.org>")), "still the answer it was");
    assert_eq!(now["sent"], json!([again["id"]]));
    // One that is on its way is not sent a second time from the other.
    server.with(|w| w.smtp_waits = true);
    let sent = desk.call("send", json!({"account": first, "to": ["jon@example.org"], "text": "y"}));
    desk.until("on its way", |s| s["outbox"][0]["state"] == "sending");
    assert_eq!(desk.mail.call("send", &json!({"account": second, "to": ["jon@example.org"], "text": "y", "out": sent["id"]})), Err("This mail is on its way.".into()));
    server.with(|w| w.smtp_waits = false);
    desk.until("through", |s| s["outbox"].as_array().unwrap().is_empty());
    assert_eq!(server.with(|w| w.delivered.len()), 2);
}

/// Locked when the computer starts, open later: the next time the keyring
/// works, what was left behind goes too.
#[test]
fn a_sign_in_left_behind_goes_when_the_keyring_opens() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(Vec::new());
    let (desk, now) = Desk::ready(dir.path(), &server);
    desk.keyring.fail(Some(KeyringError::Missing));
    desk.call("remove", json!({"account": now["accounts"][0]["id"]}));
    desk.keyring.fail(Some(KeyringError::Locked));
    let again = Desk::open(dir.path(), &desk.keyring, Some(server.root.clone()));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(again.keyring.len(), 1);
    again.keyring.fail(None);
    assert_eq!(again.add(&server, PASSWORD)["setup"]["state"], "done");
    wait("only the new one", || again.keyring.len() == 1 && !dir.path().join("forget.json").exists());
}

/// Lets a moment pass right after a deletion.
struct Slow(MemoryKeyring);

impl Keyring for Slow {
    fn get(&self, account: &str) -> Result<Option<String>, KeyringError> {
        self.0.get(account)
    }

    fn set(&self, account: &str, label: &str, value: &str) -> Result<(), KeyringError> {
        self.0.set(account, label, value)
    }

    fn delete(&self, account: &str) -> Result<(), KeyringError> {
        let done = self.0.delete(account);
        std::thread::sleep(Duration::from_millis(500));
        done
    }
}

#[test]
fn a_removal_wins_over_a_password_being_checked() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(Vec::new());
    let keyring = Arc::new(Slow(MemoryKeyring::default()));
    let mail = Arc::new(Mail::new(dir.path().to_path_buf(), keyring.clone(), Trust { extra: Some(server.root.clone()) }));
    mail.start(Box::new(|| {}));
    mail.call("add", &json!({"address": "lea@example.com", "password": PASSWORD, "servers": server.servers()})).unwrap();
    wait("in", || mail.snapshot()["setup"]["state"] == "done");
    let account = mail.snapshot()["accounts"][0]["id"].clone();
    server.with(|w| w.smtp_waits = true);
    mail.call("sign_in", &json!({"account": account, "password": PASSWORD})).unwrap();
    let removal = {
        let mail = mail.clone();
        std::thread::spawn(move || mail.call("remove", &json!({"account": account})).unwrap())
    };
    wait("deleted", || keyring.0.is_empty());
    server.with(|w| w.smtp_waits = false);
    removal.join().unwrap();
    assert!(mail.snapshot()["setup"].is_null(), "nothing is being checked any more");
    std::thread::sleep(Duration::from_millis(300));
    assert!(keyring.0.is_empty(), "the sign-in came back");
}

/// Apple's incoming server usually wants the name before the @.
#[test]
fn another_name_for_incoming_mail_is_tried_first() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(vec![message(1, "Keys", "Hi")]);
    let desk = Desk::new(dir.path(), &server);
    let mut servers = server.servers();
    servers["imapUser"] = json!("other");
    desk.call("add", json!({"address": "lea@example.com", "password": PASSWORD, "servers": servers}));
    desk.until("in with the second", |s| s["setup"]["state"] == "done" && s["mails"].as_array().unwrap().len() == 1);
    assert_eq!(server.with(|w| w.logins), 4, "what worked is what is kept");
}
