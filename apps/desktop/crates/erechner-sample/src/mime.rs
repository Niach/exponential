//! Just enough MIME for the test mail: one text part plus base64
//! attachments in `multipart/mixed`, written and read back.

use base64::Engine;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mail {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub message_id: String,
    pub body: String,
    pub attachments: Vec<Attachment>,
}

const BOUNDARY: &str = "erechner-test-boundary";

pub fn write(m: &Mail) -> String {
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut out = format!(
        "From: {}\r\nTo: {}\r\nSubject: {}\r\nMessage-ID: {}\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"{BOUNDARY}\"\r\n\r\n",
        m.from, m.to, m.subject, m.message_id
    );
    out.push_str(&format!("--{BOUNDARY}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n", b64.encode(m.body.as_bytes())));
    for a in &m.attachments {
        out.push_str(&format!(
            "--{BOUNDARY}\r\nContent-Type: {}\r\nContent-Disposition: attachment; filename=\"{}\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n",
            a.mime,
            a.name,
            b64.encode(&a.bytes)
        ));
    }
    out.push_str(&format!("--{BOUNDARY}--\r\n"));
    out
}

fn header<'a>(head: &'a str, name: &str) -> &'a str {
    head.split("\r\n")
        .find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim()))
        .unwrap_or("")
}

/// Read a mail [`write`] made (or one shaped like it).
pub fn read(raw: &str) -> Mail {
    let b64 = base64::engine::general_purpose::STANDARD;
    let (head, rest) = raw.split_once("\r\n\r\n").unwrap_or((raw, ""));
    let mut mail = Mail {
        from: header(head, "From").into(),
        to: header(head, "To").into(),
        subject: header(head, "Subject").into(),
        message_id: header(head, "Message-ID").into(),
        body: String::new(),
        attachments: Vec::new(),
    };
    let ct = header(head, "Content-Type");
    let Some(boundary) = ct.split("boundary=").nth(1).map(|b| b.trim_matches('"').to_string()) else {
        mail.body = rest.to_string();
        return mail;
    };
    for part in rest.split(&format!("--{boundary}")).skip(1) {
        if part.starts_with("--") {
            break;
        }
        let part = part.trim_start_matches("\r\n");
        let (ph, pb) = part.split_once("\r\n\r\n").unwrap_or((part, ""));
        let data: String = pb.chars().filter(|c| !c.is_whitespace()).collect();
        let bytes = b64.decode(data).unwrap_or_default();
        let disp = header(ph, "Content-Disposition");
        let mime = header(ph, "Content-Type").split(';').next().unwrap_or("").trim().to_string();
        match disp.split("filename=").nth(1) {
            Some(name) => mail.attachments.push(Attachment { name: name.trim_matches('"').into(), mime, bytes }),
            None => mail.body = String::from_utf8_lossy(&bytes).into_owned(),
        }
    }
    mail
}
