//! How the bytes reach KeePassXC: a [`Transport`] moves whole messages, one
//! JSON object each, and knows nothing of keys or sealing. On KeePassXC's
//! own socket a message is bare JSON, one object after another, without the
//! 4-byte length prefix the browser's native messaging puts in front (that
//! prefix only exists between a browser and `keepassxc-proxy`).
//!
//! The outer messages are not secret: a value only ever travels inside the
//! sealed `message` field, so the framing buffer here holds ciphertext.

use std::{io, time::Duration};

#[cfg(unix)]
use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
};

/// One connection to KeePassXC, message by message. The protocol logic runs
/// against this trait, so tests script KeePassXC's side.
pub trait Transport: Send {
    /// Sends one message (one JSON object). Connects first if needed; a
    /// KeePassXC that is not running answers [`io::ErrorKind::NotFound`] or
    /// [`io::ErrorKind::ConnectionRefused`].
    fn send(&mut self, message: &[u8]) -> io::Result<()>;
    /// The next message, waiting at most `wait` for its bytes.
    fn receive(&mut self, wait: Duration) -> io::Result<Vec<u8>>;
    /// Drops the connection and anything buffered; the next `send` connects
    /// anew.
    fn reset(&mut self);
}

/// The largest message accepted (a list of a big database is the largest
/// KeePassXC sends).
pub const MAX_MESSAGE: usize = 16 << 20;

/// The length of the first complete JSON value at the start of `buf`
/// (leading whitespace included), `None` while it is still incomplete.
pub fn first_message(buf: &[u8]) -> io::Result<Option<usize>> {
    let mut values = serde_json::Deserializer::from_slice(buf).into_iter::<serde::de::IgnoredAny>();
    match values.next() {
        None => Ok(None),
        Some(Ok(_)) => Ok(Some(values.byte_offset())),
        Some(Err(e)) if e.is_eof() => Ok(None),
        Some(Err(_)) => Err(io::Error::new(io::ErrorKind::InvalidData, "KeePassXC sent something that is not JSON")),
    }
}

/// KeePassXC's browser socket, at the path the caller names (on Linux
/// `$XDG_RUNTIME_DIR/app/org.keepassxc.KeePassXC/org.keepassxc.KeePassXC.BrowserServer`;
/// this crate reads no environment).
#[cfg(unix)]
pub struct UnixSocket {
    path: PathBuf,
    stream: Option<UnixStream>,
    buf: Vec<u8>,
}

#[cfg(unix)]
impl UnixSocket {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), stream: None, buf: Vec::new() }
    }
}

#[cfg(unix)]
impl std::fmt::Debug for UnixSocket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnixSocket").field("path", &self.path).field("connected", &self.stream.is_some()).finish()
    }
}

#[cfg(unix)]
impl Transport for UnixSocket {
    fn send(&mut self, message: &[u8]) -> io::Result<()> {
        if self.stream.is_none() {
            self.stream = Some(UnixStream::connect(&self.path)?);
        }
        let stream = self.stream.as_mut().expect("connected above");
        stream.write_all(message)?;
        stream.flush()
    }

    fn receive(&mut self, wait: Duration) -> io::Result<Vec<u8>> {
        loop {
            if let Some(n) = first_message(&self.buf)? {
                let message = self.buf[..n].to_vec();
                self.buf.drain(..n);
                return Ok(message);
            }
            let stream = self.stream.as_mut().ok_or_else(|| io::Error::from(io::ErrorKind::NotConnected))?;
            // macOS refuses the option once the peer has closed (EINVAL);
            // the read below then reports the end.
            match stream.set_read_timeout(Some(wait.max(Duration::from_millis(1)))) {
                Err(e) if e.kind() != io::ErrorKind::InvalidInput => return Err(e),
                _ => {}
            }
            let mut chunk = [0u8; 8192];
            let n = stream.read(&mut chunk)?;
            if n == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
            }
            if self.buf.len() + n > MAX_MESSAGE {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "KeePassXC's message is too large"));
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }

    fn reset(&mut self) {
        self.stream = None;
        self.buf.clear();
    }
}
