//! erechner's `mail` port, TEST edition: plain IMAP and SMTP over TCP to a
//! configured server (here the local [`crate::mailserver::TestMailServer`];
//! erechner's real port adds TLS and the Vault's credentials). The scope's
//! `account` names one of the accounts the person set up for the install.
//!
//! - `imap.fetch` (read): the folder's messages (`unseen` only if asked),
//!   attachments stored as files; the result is a logged input.
//! - `imap.move` (effect): released by the outbox after commit; moving a
//!   message that is already gone succeeds (idempotent).
//! - `smtp.send` (effect): released after commit; the outbox's idempotency
//!   key is the Message-ID, so a retry is recognisable downstream.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Mutex;
use std::time::Duration;

use eengine::ports::{OpClass, OpSpec, Port, PortContext, PortError, PortErrorCode, PortSpec};
use serde_json::{json, Map, Value};

use crate::blobs::put_file;
use crate::mime::{self, Attachment, Mail};

#[derive(Clone, Debug)]
pub struct Account {
    pub user: String,
    pub password: String,
    pub address: String,
}

pub struct MailPort {
    imap: SocketAddr,
    smtp: SocketAddr,
    accounts: Mutex<BTreeMap<String, Account>>,
}

pub fn mail_spec() -> PortSpec {
    let mut types = Map::new();
    types.insert("Attachment".into(), json!({"fields": {"name": {"type": "Text"}, "mime": {"type": "Text"}, "file": {"type": "File"}}}));
    types.insert(
        "Message".into(),
        json!({"fields": {"id": {"type": "Text"}, "from": {"type": "Text"}, "subject": {"type": "Text"}, "unseen": {"type": "Bool"}, "attachments": {"type": "List<Attachment>", "max": 20}}}),
    );
    let mut fetch = OpSpec::new("imap.fetch", OpClass::Read, "read mail")
        .param("folder", "Text")
        .returns("List<Message>");
    fetch.params.push(json!({"name": "unseen", "type": "Bool", "default": false}));
    fetch.params.push(json!({"name": "limit", "type": "Int"}));
    fetch.more.insert("maxItems".into(), json!(500));
    fetch.more.insert("maxItemsArg".into(), json!("limit"));
    fetch.more.insert("source".into(), json!(["pii"]));
    let mut send = OpSpec::new("smtp.send", OpClass::Effect, "send mail").param("to", "Text").param("subject", "Text");
    send.params.push(json!({"name": "body", "type": "Text", "default": ""}));
    send.params.push(json!({"name": "attachments", "type": "List<File>", "default": [], "max": 10}));
    send.more.insert("clearance".into(), json!(["pii", "finance"]));
    PortSpec {
        kind: "mail".into(),
        label: "E-Mail".into(),
        ops: vec![fetch, OpSpec::new("imap.move", OpClass::Effect, "file mail").param("id", "Text").param("to", "Text"), send],
        types,
        scope: serde_json::from_value(json!({"account": {"type": "Text", "required": true}})).unwrap(),
    }
}

fn io(e: std::io::Error) -> PortError {
    PortError::new(PortErrorCode::Transient, e.to_string())
}

struct Imap {
    r: BufReader<TcpStream>,
    w: TcpStream,
    n: u32,
}

impl Imap {
    fn open(addr: SocketAddr, a: &Account) -> Result<Imap, PortError> {
        let conn = TcpStream::connect_timeout(&addr, Duration::from_secs(5)).map_err(|e| PortError::new(PortErrorCode::Unavailable, e.to_string()))?;
        conn.set_read_timeout(Some(Duration::from_secs(10))).map_err(io)?;
        let w = conn.try_clone().map_err(io)?;
        let mut imap = Imap { r: BufReader::new(conn), w, n: 0 };
        let mut greeting = String::new();
        imap.r.read_line(&mut greeting).map_err(io)?;
        imap.cmd(&format!("LOGIN \"{}\" \"{}\"", a.user, a.password)).map_err(|e| PortError::new(PortErrorCode::Failed, e.message))?;
        Ok(imap)
    }

    /// Send one command; answer its untagged lines and literals.
    fn cmd(&mut self, c: &str) -> Result<Vec<(String, Option<Vec<u8>>)>, PortError> {
        self.n += 1;
        let tag = format!("a{}", self.n);
        self.w.write_all(format!("{tag} {c}\r\n").as_bytes()).map_err(io)?;
        let mut out = Vec::new();
        loop {
            let mut line = String::new();
            if self.r.read_line(&mut line).map_err(io)? == 0 {
                return Err(PortError::transient("IMAP connection closed"));
            }
            let l = line.trim_end().to_string();
            if let Some(rest) = l.strip_prefix(&format!("{tag} ")) {
                return if rest.starts_with("OK") { Ok(out) } else { Err(PortError::failed(format!("IMAP: {rest}"))) };
            }
            let literal = l.strip_suffix('}').and_then(|s| s.rsplit_once('{')).and_then(|(_, n)| n.parse::<usize>().ok());
            match literal {
                Some(n) => {
                    let bytes = crate::mailserver::read_literal(&mut self.r, n).map_err(io)?;
                    let mut tail = String::new();
                    self.r.read_line(&mut tail).map_err(io)?;
                    out.push((l, Some(bytes)));
                }
                None => out.push((l, None)),
            }
        }
    }
}

impl MailPort {
    pub fn new(imap: SocketAddr, smtp: SocketAddr) -> Self {
        MailPort { imap, smtp, accounts: Mutex::new(BTreeMap::new()) }
    }

    /// The person set up `name` (the scope's `account`) for this device.
    pub fn set_account(&self, name: &str, account: Account) {
        self.accounts.lock().unwrap().insert(name.into(), account);
    }

    fn account(&self, scope: &Value) -> Result<Account, PortError> {
        let name = scope.get("account").and_then(Value::as_str).ok_or_else(|| PortError::invalid("account is required"))?;
        // No account yet = the effect waits until the person sets one up.
        self.accounts.lock().unwrap().get(name).cloned().ok_or_else(|| PortError::new(PortErrorCode::Unavailable, format!("noAccount {name}")))
    }

    fn fetch(&self, cx: &PortContext, args: &Value) -> Result<Value, PortError> {
        let a = self.account(cx.scope)?;
        let folder = args["folder"].as_str().unwrap_or("INBOX");
        let limit = args["limit"].as_u64().unwrap_or(50).min(500) as usize;
        let unseen = args["unseen"].as_bool().unwrap_or(false);
        let mut imap = Imap::open(self.imap, &a)?;
        imap.cmd(&format!("SELECT \"{folder}\""))?;
        let search = imap.cmd(if unseen { "UID SEARCH UNSEEN" } else { "UID SEARCH ALL" })?;
        let uids: Vec<String> = search.iter().filter_map(|(l, _)| l.strip_prefix("* SEARCH")).flat_map(|s| s.split_whitespace().map(str::to_string).collect::<Vec<_>>()).take(limit).collect();
        let blobs = cx.blobs.ok_or_else(|| PortError::new(PortErrorCode::Unavailable, "no blob store"))?;
        let mut out = Vec::new();
        for uid in uids {
            let lines = imap.cmd(&format!("UID FETCH {uid} (FLAGS BODY.PEEK[])"))?;
            let Some((head, Some(raw))) = lines.into_iter().find(|(_, lit)| lit.is_some()) else { continue };
            let m = mime::read(&String::from_utf8_lossy(&raw));
            let mut attachments = Vec::new();
            for att in m.attachments.iter().take(20) {
                let file = put_file(blobs, cx.app, &att.name, &att.mime, &att.bytes).map_err(|f| PortError::transient(f.message))?;
                attachments.push(json!({"name": att.name, "mime": att.mime, "file": file}));
            }
            out.push(json!({"id": uid, "from": m.from, "subject": m.subject, "unseen": !head.contains("\\Seen"), "attachments": attachments}));
        }
        let _ = imap.cmd("LOGOUT");
        Ok(Value::Array(out))
    }

    fn move_(&self, cx: &PortContext, args: &Value) -> Result<Value, PortError> {
        let a = self.account(cx.scope)?;
        let id = args["id"].as_str().filter(|s| s.bytes().all(|c| c.is_ascii_digit()) && !s.is_empty()).ok_or_else(|| PortError::invalid("id is a UID"))?;
        let to = args["to"].as_str().filter(|s| !s.contains(['"', '\r', '\n'])).ok_or_else(|| PortError::invalid("to"))?;
        let mut imap = Imap::open(self.imap, &a)?;
        imap.cmd("SELECT \"INBOX\"")?;
        imap.cmd(&format!("UID MOVE {id} \"{to}\""))?;
        let _ = imap.cmd("LOGOUT");
        Ok(Value::Null)
    }

    fn send(&self, cx: &PortContext, args: &Value) -> Result<Value, PortError> {
        let a = self.account(cx.scope)?;
        let to = args["to"].as_str().filter(|t| t.contains('@') && !t.contains(['\r', '\n', '<', '>'])).ok_or_else(|| PortError::invalid("to is an address"))?;
        let blobs = cx.blobs.ok_or_else(|| PortError::new(PortErrorCode::Unavailable, "no blob store"))?;
        let mut attachments = Vec::new();
        for f in args["attachments"].as_array().into_iter().flatten() {
            let id = f["hash"].as_str().ok_or_else(|| PortError::invalid("attachment"))?;
            let bytes = blobs.get(cx.app, id).map_err(|e| PortError::transient(e.message))?.ok_or_else(|| PortError::failed("attachment not found"))?;
            attachments.push(Attachment { name: f["name"].as_str().unwrap_or("file").into(), mime: f["mime"].as_str().unwrap_or("application/octet-stream").into(), bytes });
        }
        let mail = Mail {
            from: a.address.clone(),
            to: to.into(),
            subject: args["subject"].as_str().unwrap_or("").replace(['\r', '\n'], " "),
            message_id: format!("<{}@erechner.test>", cx.idempotency_key.unwrap_or("no-key")),
            body: args["body"].as_str().unwrap_or("").into(),
            attachments,
        };
        let raw = mime::write(&mail);
        let conn = TcpStream::connect_timeout(&self.smtp, Duration::from_secs(5)).map_err(|e| PortError::new(PortErrorCode::Unavailable, e.to_string()))?;
        conn.set_read_timeout(Some(Duration::from_secs(10))).map_err(io)?;
        let mut w = conn.try_clone().map_err(io)?;
        let mut r = BufReader::new(conn);
        let mut expect = |r: &mut BufReader<TcpStream>, code: &str| -> Result<(), PortError> {
            let mut l = String::new();
            r.read_line(&mut l).map_err(io)?;
            if l.starts_with(code) {
                Ok(())
            } else if l.starts_with('4') {
                Err(PortError::transient(format!("SMTP: {}", l.trim_end())))
            } else {
                Err(PortError::failed(format!("SMTP: {}", l.trim_end())))
            }
        };
        expect(&mut r, "220")?;
        for (c, code) in [("EHLO erechner.test".to_string(), "250"), (format!("MAIL FROM:<{}>", a.address), "250"), (format!("RCPT TO:<{to}>"), "250"), ("DATA".into(), "354")] {
            w.write_all(format!("{c}\r\n").as_bytes()).map_err(io)?;
            expect(&mut r, code)?;
        }
        for line in raw.split_inclusive("\r\n") {
            if line.starts_with('.') {
                w.write_all(b".").map_err(io)?;
            }
            w.write_all(line.as_bytes()).map_err(io)?;
        }
        w.write_all(b".\r\n").map_err(io)?;
        expect(&mut r, "250")?;
        w.write_all(b"QUIT\r\n").map_err(io)?;
        Ok(Value::Null)
    }
}

impl Port for MailPort {
    fn spec(&self) -> PortSpec {
        mail_spec()
    }
    fn check_scope(&self, scope: &Value) -> Result<(), PortError> {
        match scope.get("account").and_then(Value::as_str) {
            Some(a) if !a.is_empty() => Ok(()),
            _ => Err(PortError::invalid("mail needs an account")),
        }
    }
    fn describe(&self, scope: &Value) -> String {
        scope.get("account").and_then(Value::as_str).map(|a| format!("Konto „{a}“")).unwrap_or_default()
    }
    fn call(&self, cx: &PortContext, op: &str, args: &Value) -> Result<Value, PortError> {
        match op {
            "imap.fetch" => self.fetch(cx, args),
            "imap.move" => self.move_(cx, args),
            "smtp.send" => self.send(cx, args),
            _ => Err(PortError::invalid(format!("unknown op {op}"))),
        }
    }
}
