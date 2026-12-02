//! A local IMAP + SMTP TEST server on 127.0.0.1 (ephemeral ports), the
//! smallest subset of RFC 9051 / RFC 5321 the mail port speaks:
//! IMAP `LOGIN`, `SELECT`, `UID SEARCH ALL|UNSEEN`, `UID FETCH <uid>
//! (FLAGS BODY.PEEK[])`, `UID MOVE <uid> <folder>`, `LOGOUT`; SMTP `EHLO`,
//! `AUTH`-less `MAIL FROM`, `RCPT TO`, `DATA`, `QUIT`. Accepted SMTP mail
//! lands in [`TestMailServer::sent`]; mailboxes are seeded with
//! [`TestMailServer::deliver`]. One thread per connection; the server runs
//! until the value drops.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Clone, Debug)]
pub struct Stored {
    pub uid: u32,
    pub seen: bool,
    pub raw: String,
}

#[derive(Default)]
struct Boxes {
    folders: BTreeMap<String, Vec<Stored>>,
    next_uid: u32,
    sent: Vec<String>,
}

pub struct TestMailServer {
    pub imap: SocketAddr,
    pub smtp: SocketAddr,
    pub user: String,
    pub password: String,
    boxes: Arc<Mutex<Boxes>>,
    stop: Arc<AtomicBool>,
}

impl TestMailServer {
    pub fn start(user: &str, password: &str) -> std::io::Result<TestMailServer> {
        let boxes = Arc::new(Mutex::new(Boxes { next_uid: 1, ..Default::default() }));
        boxes.lock().unwrap().folders.insert("INBOX".into(), Vec::new());
        let stop = Arc::new(AtomicBool::new(false));
        let imap = TcpListener::bind("127.0.0.1:0")?;
        let smtp = TcpListener::bind("127.0.0.1:0")?;
        let (ia, sa) = (imap.local_addr()?, smtp.local_addr()?);
        for (listener, is_imap) in [(imap, true), (smtp, false)] {
            let (boxes, stop, user, password) = (boxes.clone(), stop.clone(), user.to_string(), password.to_string());
            thread::spawn(move || {
                for conn in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(conn) = conn else { continue };
                    let (boxes, user, password) = (boxes.clone(), user.clone(), password.clone());
                    thread::spawn(move || {
                        let _ = if is_imap { imap_session(conn, &boxes, &user, &password) } else { smtp_session(conn, &boxes) };
                    });
                }
            });
        }
        Ok(TestMailServer { imap: ia, smtp: sa, user: user.into(), password: password.into(), boxes, stop })
    }

    /// Put a raw message into `folder` (unseen); answers its UID.
    pub fn deliver(&self, folder: &str, raw: &str) -> u32 {
        let mut b = self.boxes.lock().unwrap();
        let uid = b.next_uid;
        b.next_uid += 1;
        b.folders.entry(folder.into()).or_default().push(Stored { uid, seen: false, raw: raw.into() });
        uid
    }

    pub fn folder(&self, folder: &str) -> Vec<Stored> {
        self.boxes.lock().unwrap().folders.get(folder).cloned().unwrap_or_default()
    }

    /// Every mail accepted over SMTP, in order.
    pub fn sent(&self) -> Vec<String> {
        self.boxes.lock().unwrap().sent.clone()
    }
}

impl Drop for TestMailServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // wake both accept loops
        let _ = TcpStream::connect(self.imap);
        let _ = TcpStream::connect(self.smtp);
    }
}

fn imap_session(conn: TcpStream, boxes: &Mutex<Boxes>, user: &str, password: &str) -> std::io::Result<()> {
    let mut w = conn.try_clone()?;
    let mut r = BufReader::new(conn);
    w.write_all(b"* OK erechner test IMAP ready\r\n")?;
    let (mut authed, mut selected): (bool, Option<String>) = (false, None);
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let l = line.trim_end();
        let mut parts = l.splitn(2, ' ');
        let tag = parts.next().unwrap_or("*").to_string();
        let rest = parts.next().unwrap_or("");
        let words: Vec<&str> = rest.split(' ').collect();
        let cmd = words.first().map(|c| c.to_ascii_uppercase()).unwrap_or_default();
        let ok = |w: &mut TcpStream, msg: &str| w.write_all(format!("{tag} OK {msg}\r\n").as_bytes());
        let no = |w: &mut TcpStream, msg: &str| w.write_all(format!("{tag} NO {msg}\r\n").as_bytes());
        match cmd.as_str() {
            "LOGIN" => {
                let unq = |s: &str| s.trim_matches('"').to_string();
                if words.len() == 3 && unq(words[1]) == user && unq(words[2]) == password {
                    authed = true;
                    ok(&mut w, "LOGIN completed")?;
                } else {
                    no(&mut w, "[AUTHENTICATIONFAILED] wrong user or password")?;
                }
            }
            "LOGOUT" => {
                w.write_all(b"* BYE\r\n")?;
                ok(&mut w, "LOGOUT completed")?;
                return Ok(());
            }
            _ if !authed => no(&mut w, "login first")?,
            "SELECT" => {
                let folder = words.get(1).map(|f| f.trim_matches('"').to_string()).unwrap_or_default();
                let n = boxes.lock().unwrap().folders.get(&folder).map(Vec::len);
                match n {
                    Some(n) => {
                        w.write_all(format!("* {n} EXISTS\r\n").as_bytes())?;
                        selected = Some(folder);
                        ok(&mut w, "[READ-WRITE] SELECT completed")?;
                    }
                    None => no(&mut w, "no such mailbox")?,
                }
            }
            "UID" => {
                let Some(folder) = selected.clone() else {
                    no(&mut w, "select first")?;
                    continue;
                };
                let sub = words.get(1).map(|c| c.to_ascii_uppercase()).unwrap_or_default();
                match sub.as_str() {
                    "SEARCH" => {
                        let unseen = words.get(2).is_some_and(|c| c.eq_ignore_ascii_case("UNSEEN"));
                        let uids: Vec<String> = boxes.lock().unwrap().folders[&folder].iter().filter(|m| !unseen || !m.seen).map(|m| m.uid.to_string()).collect();
                        w.write_all(format!("* SEARCH {}\r\n", uids.join(" ")).as_bytes())?;
                        ok(&mut w, "SEARCH completed")?;
                    }
                    "FETCH" => {
                        let uid: u32 = words.get(2).and_then(|u| u.parse().ok()).unwrap_or(0);
                        let msg = boxes.lock().unwrap().folders[&folder].iter().position(|m| m.uid == uid).map(|i| (i + 1, boxes_msg(boxes, &folder, i)));
                        if let Some((seq, m)) = msg {
                            let flags = if m.seen { "\\Seen" } else { "" };
                            w.write_all(format!("* {seq} FETCH (UID {} FLAGS ({flags}) BODY[] {{{}}}\r\n", m.uid, m.raw.len()).as_bytes())?;
                            w.write_all(m.raw.as_bytes())?;
                            w.write_all(b")\r\n")?;
                        }
                        ok(&mut w, "FETCH completed")?;
                    }
                    "MOVE" => {
                        let uid: u32 = words.get(2).and_then(|u| u.parse().ok()).unwrap_or(0);
                        let to = words.get(3).map(|f| f.trim_matches('"').to_string()).unwrap_or_default();
                        let mut b = boxes.lock().unwrap();
                        let pos = b.folders.get(&folder).and_then(|f| f.iter().position(|m| m.uid == uid));
                        match pos {
                            Some(i) => {
                                let mut m = b.folders.get_mut(&folder).unwrap().remove(i);
                                m.seen = true;
                                b.folders.entry(to).or_default().push(m);
                                drop(b);
                                w.write_all(format!("* {} EXPUNGE\r\n", i + 1).as_bytes())?;
                                ok(&mut w, "MOVE completed")?;
                            }
                            // RFC 9051: moving a UID that is gone is not an error.
                            None => {
                                drop(b);
                                ok(&mut w, "MOVE completed (nothing to move)")?
                            }
                        }
                    }
                    _ => w.write_all(format!("{tag} BAD unsupported UID command\r\n").as_bytes())?,
                }
            }
            _ => w.write_all(format!("{tag} BAD unsupported\r\n").as_bytes())?,
        }
    }
}

fn boxes_msg(boxes: &Mutex<Boxes>, folder: &str, i: usize) -> Stored {
    boxes.lock().unwrap().folders[folder][i].clone()
}

fn smtp_session(conn: TcpStream, boxes: &Mutex<Boxes>) -> std::io::Result<()> {
    let mut w = conn.try_clone()?;
    let mut r = BufReader::new(conn);
    w.write_all(b"220 erechner test SMTP ready\r\n")?;
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let cmd = line.trim_end().to_ascii_uppercase();
        if cmd.starts_with("EHLO") || cmd.starts_with("HELO") {
            w.write_all(b"250 erechner.test\r\n")?;
        } else if cmd.starts_with("MAIL FROM") || cmd.starts_with("RCPT TO") || cmd.starts_with("RSET") || cmd.starts_with("NOOP") {
            w.write_all(b"250 OK\r\n")?;
        } else if cmd == "DATA" {
            w.write_all(b"354 end with <CRLF>.<CRLF>\r\n")?;
            let mut data = Vec::new();
            loop {
                let mut l = Vec::new();
                if r.read_until(b'\n', &mut l)? == 0 {
                    return Ok(());
                }
                if l == b".\r\n" {
                    break;
                }
                // dot-unstuffing
                let l = if l.starts_with(b"..") { l[1..].to_vec() } else { l };
                data.extend(l);
            }
            boxes.lock().unwrap().sent.push(String::from_utf8_lossy(&data).into_owned());
            w.write_all(b"250 OK queued\r\n")?;
        } else if cmd == "QUIT" {
            w.write_all(b"221 bye\r\n")?;
            return Ok(());
        } else {
            w.write_all(b"502 unsupported\r\n")?;
        }
    }
}

/// Read one IMAP literal `{n}\r\n<n bytes>` after a line ending in `{n}`.
pub fn read_literal(r: &mut impl Read, n: usize) -> std::io::Result<Vec<u8>> {
    let mut buf = vec![0; n];
    r.read_exact(&mut buf)?;
    Ok(buf)
}
