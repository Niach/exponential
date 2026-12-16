//! #EDE-327: a minimal D-Bus client for the user manager's private socket
//! (`/run/user/<uid>/systemd/private`). zbus's peer-to-peer client cannot
//! talk to a real systemd manager there: it rebuilds the reply's header
//! fields with name checks systemd's replies do not pass, and its executor
//! panics (systemd 259, zbus 5.19, found in the eDE VM). This client does
//! only what the consent gate needs: `EXTERNAL` authentication, method
//! calls one at a time and their replies, with zvariant marshalling the
//! values. Signals and anything else the manager sends are skipped.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

use zbus::zvariant::serialized::{Context, Data};
use zbus::zvariant::{DynamicType, ObjectPath, Value, LE};

/// A connection to a D-Bus peer over a Unix stream, authenticated.
pub struct Bus {
    stream: UnixStream,
    serial: u32,
    /// `BEGIN` still to go out with the first call (the VM probe's `pipe`).
    begin: bool,
    /// The first call is sent again until answered ([`Bus::open`]).
    first: bool,
}

/// How long the first call waits before it is sent again.
const RESEND: std::time::Duration = std::time::Duration::from_millis(400);

const METHOD_CALL: u8 = 1;
const METHOD_RETURN: u8 = 2;
const ERROR: u8 = 3;
/// The largest message the manager may send (the D-Bus limit).
const MAX: usize = 128 * 1024 * 1024;

impl Bus {
    /// Authenticates as this process's user (`EXTERNAL`) on `stream`.
    pub fn open(mut stream: UnixStream) -> Result<Self, String> {
        let uid = unsafe { libc::geteuid() }.to_string();
        let hex: String = uid.bytes().map(|b| format!("{b:02x}")).collect();
        stream.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes()).map_err(|e| format!("authentication: {e}"))?;
        let line = read_line(&mut stream)?;
        if !line.starts_with("OK ") {
            return Err(format!("authentication refused: {line}"));
        }
        // systemd's manager (sd-bus, systemd 259) drops a call that reaches
        // it together with `BEGIN` or right after it, unanswered (the eDE
        // VM: BEGIN in the call's write 8 of 8 times, in a write of its own
        // 2 of 8, with a pause before the call 0 of 8). So `BEGIN` goes on
        // its own and the first call is sent again (a new serial, any
        // answer taken) until one is answered: these calls only read.
        // The VM probe compares: `pipe` = BEGIN in the call's write,
        // `separate` = no resend, `gap` = a pause instead.
        #[cfg(test)]
        if let Ok(mode) = std::env::var("EDE327_BEGIN") {
            match mode.as_str() {
                "pipe" => return Ok(Self { stream, serial: 0, begin: true, first: false }),
                "separate" | "gap" => {
                    stream.write_all(b"BEGIN\r\n").map_err(|e| format!("authentication: {e}"))?;
                    if mode == "gap" {
                        std::thread::sleep(std::time::Duration::from_millis(200));
                    }
                    return Ok(Self { stream, serial: 0, begin: false, first: false });
                }
                _ => {}
            }
        }
        stream.write_all(b"BEGIN\r\n").map_err(|e| format!("authentication: {e}"))?;
        Ok(Self { stream, serial: 0, begin: false, first: true })
    }

    /// Calls `iface.member` on `path` with `body` and returns the reply.
    pub fn call<B, R>(&mut self, path: &str, iface: &str, member: &str, body: &B) -> Result<R, String>
    where
        B: serde::Serialize + DynamicType,
        R: for<'d> serde::Deserialize<'d>,
    {
        let (bytes, signature) = self.call_raw(path, iface, member, body)?;
        let data = Data::new(bytes, Context::new_dbus(LE, 0));
        let (value, _) = data.deserialize_for_signature::<_, R>(signature.as_str()).map_err(|e| format!("{member}: {e}"))?;
        Ok(value)
    }

    /// The reply's body bytes (little-endian) and signature.
    pub fn call_raw<B>(&mut self, path: &str, iface: &str, member: &str, body: &B) -> Result<(Vec<u8>, String), String>
    where
        B: serde::Serialize + DynamicType,
    {
        let ctxt = Context::new_dbus(LE, 0);
        let body_bytes = zbus::zvariant::to_bytes(ctxt, body).map_err(|e| format!("{member}: {e}"))?.to_vec();
        let body_signature = body.signature().to_string_no_parens();
        ObjectPath::try_from(path).map_err(|e| format!("{member}: {e}"))?;
        // The header by hand: zvariant writes a signature of several types
        // in parentheses, which the D-Bus header field must not have.
        let mut fields = Vec::new();
        field(&mut fields, 1, b'o', path);
        field(&mut fields, 2, b's', iface);
        field(&mut fields, 3, b's', member);
        field(&mut fields, 6, b's', "org.freedesktop.systemd1");
        if !body_signature.is_empty() {
            field(&mut fields, 8, b'g', &body_signature);
        }
        let message_for = |serial: u32| -> Vec<u8> {
            let mut message = vec![b'l', METHOD_CALL, 0, 1];
            message.extend_from_slice(&(body_bytes.len() as u32).to_le_bytes());
            message.extend_from_slice(&serial.to_le_bytes());
            message.extend_from_slice(&(fields.len() as u32).to_le_bytes());
            message.extend_from_slice(&fields);
            message.resize(message.len().next_multiple_of(8), 0);
            message.extend_from_slice(&body_bytes);
            message
        };
        let mut sent = Vec::new();
        self.send(&message_for, &mut sent, member)?;
        let resend = std::mem::take(&mut self.first);
        let started = std::time::Instant::now();
        let deadline = self.stream.read_timeout().ok().flatten().unwrap_or(std::time::Duration::from_secs(10));
        loop {
            // The first call: sent again while nothing comes (polled, so a
            // message is never cut by a read's timeout).
            if resend && !readable(&self.stream, RESEND) {
                if started.elapsed() >= deadline {
                    return Err(format!("{member}: no answer within {deadline:?}"));
                }
                self.send(&message_for, &mut sent, member)?;
                continue;
            }
            let reply = self.read_message().map_err(|e| format!("{member}: {e}"))?;
            if !reply.reply_serial.is_some_and(|r| sent.contains(&r)) || !matches!(reply.kind, METHOD_RETURN | ERROR) {
                continue;
            }
            if reply.kind == ERROR {
                let text = if reply.signature.starts_with('s') {
                    Data::new(&reply.body[..], ctxt).deserialize_for_signature::<_, String>("s").map(|(s, _)| s).unwrap_or_default()
                } else {
                    String::new()
                };
                return Err(format!("{member}: {}: {text}", reply.error.unwrap_or_default()));
            }
            return Ok((reply.body, reply.signature));
        }
    }

    fn send(&mut self, message_for: &dyn Fn(u32) -> Vec<u8>, sent: &mut Vec<u32>, member: &str) -> Result<(), String> {
        self.serial += 1;
        let mut message = message_for(self.serial);
        if std::mem::take(&mut self.begin) {
            message.splice(0..0, b"BEGIN\r\n".iter().copied());
        }
        self.stream.write_all(&message).map_err(|e| format!("{member}: {e}"))?;
        sent.push(self.serial);
        Ok(())
    }

    fn read_message(&mut self) -> Result<Message, String> {
        let mut fixed = [0u8; 16];
        self.stream.read_exact(&mut fixed).map_err(|e| e.to_string())?;
        if fixed[0] != b'l' {
            return Err("a big-endian message, which this client does not read".into());
        }
        let word = |at: usize| u32::from_le_bytes(fixed[at..at + 4].try_into().unwrap()) as usize;
        let (body_len, fields_len) = (word(4), word(12));
        let header_len = (16 + fields_len).next_multiple_of(8);
        if header_len + body_len > MAX {
            return Err("a message larger than D-Bus allows".into());
        }
        let mut header = vec![0u8; header_len];
        header[..16].copy_from_slice(&fixed);
        self.stream.read_exact(&mut header[16..]).map_err(|e| e.to_string())?;
        let mut body = vec![0u8; body_len];
        self.stream.read_exact(&mut body).map_err(|e| e.to_string())?;
        let data = Data::new(&header[..16 + fields_len], Context::new_dbus(LE, 0));
        type Header<'a> = (u8, u8, u8, u8, u32, u32, Vec<(u8, Value<'a>)>);
        let ((_, kind, _, _, _, _, fields), _) = data.deserialize_for_signature::<_, Header<'_>>("(yyyyuua(yv))").map_err(|e| format!("a reply's header: {e}"))?;
        let mut message = Message { kind, reply_serial: None, error: None, signature: String::new(), body };
        for (code, value) in fields {
            match (code, value) {
                (4, Value::Str(s)) => message.error = Some(s.to_string()),
                (5, Value::U32(n)) => message.reply_serial = Some(n),
                (8, Value::Signature(s)) => message.signature = s.to_string(),
                _ => {}
            }
        }
        Ok(message)
    }
}

struct Message {
    kind: u8,
    reply_serial: Option<u32>,
    error: Option<String>,
    signature: String,
    body: Vec<u8>,
}

/// One header field, `(yv)`, of a string-like value; `fields` starts
/// 8-aligned in the message (offset 16), so its own offsets align alike.
fn field(fields: &mut Vec<u8>, code: u8, kind: u8, value: &str) {
    fields.resize(fields.len().next_multiple_of(8), 0);
    fields.extend_from_slice(&[code, 1, kind, 0]);
    if kind == b'g' {
        fields.push(value.len() as u8);
    } else {
        fields.extend_from_slice(&(value.len() as u32).to_le_bytes());
    }
    fields.extend_from_slice(value.as_bytes());
    fields.push(0);
}

fn read_line(stream: &mut UnixStream) -> Result<String, String> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while !line.ends_with(b"\r\n") {
        if line.len() > 512 {
            return Err("authentication: an overlong reply".into());
        }
        stream.read_exact(&mut byte).map_err(|e| format!("authentication: {e}"))?;
        line.push(byte[0]);
    }
    line.truncate(line.len() - 2);
    Ok(String::from_utf8_lossy(&line).into_owned())
}

/// Whether `stream` has something to read within `wait`.
fn readable(stream: &UnixStream, wait: std::time::Duration) -> bool {
    use std::os::fd::AsRawFd;
    let mut fd = libc::pollfd { fd: stream.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // Safety: one valid pollfd.
    unsafe { libc::poll(&mut fd, 1, wait.as_millis() as libc::c_int) > 0 }
}
