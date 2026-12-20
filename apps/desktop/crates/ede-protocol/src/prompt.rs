//! #EDE-322: consent and the share chooser, the sealed prompts an allowed
//! asker raises through the compositor, on the secret prompts' mechanism
//! ([`crate::secret`], #EDE-316): the compositor alone starts
//! `exponential-sealed consent` / `share`, with a channel and a Wayland
//! connection it made (only that connection's surfaces are sealed), and
//! hands the two ends of one socket pair out: the asker's with the
//! `open_sealed_prompt` reply ([`crate::Request::OpenSealedPrompt`]), the
//! prompt's with the `take_sealed_request` reply on the prompt's own
//! channel. A copy of the binary started any other way gets `forbidden`
//! there and shows nothing.
//!
//! The frames ([`write_frame`]): the asker writes one
//! request, the prompt answers with one frame, then ends.
//!
//! - **Consent** ([`SealedPrompt::Consent`]): a [`Consent`] (JSON); the
//!   answer is `allow` or `deny`.
//! - **Share** ([`SealedPrompt::Share`]): the chooser's ask (JSON, as the
//!   portal wrote it to the chooser's stdin); the answer is the picks, one
//!   per line (`output:NAME`, `window:ID`, and `allow` for remote
//!   control), empty for a cancel.
//!
//! Either side closing its end ends the prompt. One the compositor ended for
//! a reason of its own, not the person's, says so ([`ended`]): [`ask`]
//! returns it as an error, never as an answer.

use std::io::{Read, Write};
// The asker's socket pair is a Unix one; the desktop builds this crate
// for Windows too (its frames and words only).
#[cfg(unix)]
use std::os::{fd::OwnedFd, unix::net::UnixStream};

use serde::{Deserialize, Serialize};

/// The largest frame either side reads or writes.
pub const MAX_FRAME: usize = 1 << 20;

/// One frame: its length (u32, little-endian), then its bytes. The copy
/// made for it is zeroed after the write.
pub fn write_frame(w: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    if bytes.len() > MAX_FRAME {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "frame too large"));
    }
    let mut frame = Vec::with_capacity(4 + bytes.len());
    frame.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    frame.extend_from_slice(bytes);
    let written = w.write_all(&frame);
    frame.fill(0);
    written
}

/// The next frame; `Ok(None)` = the other side closed between frames.
pub fn read_frame(r: &mut impl Read) -> std::io::Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        match r.read(&mut len[got..])? {
            0 if got == 0 => return Ok(None),
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            n => got += n,
        }
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut buf = vec![0; len];
    r.read_exact(&mut buf)?;
    Ok(Some(buf))
}

pub fn write_json(w: &mut impl Write, value: &impl Serialize) -> std::io::Result<()> {
    write_frame(w, &serde_json::to_vec(value).map_err(std::io::Error::other)?)
}

/// The session name of the channel the compositor starts a prompt with.
pub const PROMPT_SESSION: &str = "exponential-sealed-prompt";

/// #EDE-322 (review K3): what `helper_hello` names the lock client the
/// compositor started ([`crate::Request::HelperHello`]).
pub const LOCK_HELPER: &str = "exponential-sealed-lock";

/// What `helper_hello` names the polkit agent the compositor started (its
/// helper's name).
pub const POLKIT_HELPER: &str = "exponential-polkit-agent";

/// #EDE-322 (review K4): a kind of input device in use whose device file
/// the person's user can write: other programs of theirs can control it.
/// A press prompt says so in one plain line ([`warning_line`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Controllable {
    Keyboard,
    Mouse,
}

/// The press prompts' warning for `kinds` (empty = none).
pub fn warning_line(kinds: &[Controllable]) -> String {
    let keyboard = kinds.contains(&Controllable::Keyboard);
    let mouse = kinds.contains(&Controllable::Mouse);
    // Re-check K4: any such device present, not the one in use.
    let what = match (keyboard, mouse) {
        (true, true) => "a keyboard and a mouse",
        (true, false) => "a keyboard",
        (false, true) => "a mouse",
        (false, false) => return String::new(),
    };
    format!("Other programs can control {what} on this computer")
}

/// Which prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SealedPrompt {
    /// A question to the person: Allow or Don't allow.
    Consent,
    /// The portal's screen-share chooser.
    Share,
}

impl SealedPrompt {
    /// `exponential-sealed`'s mode for it.
    pub fn mode(self) -> &'static str {
        match self {
            SealedPrompt::Consent => "consent",
            SealedPrompt::Share => "share",
        }
    }
}

/// A consent question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consent {
    pub title: String,
    pub body: String,
    /// The allowing button's label.
    #[serde(default = "allow")]
    pub allow: String,
    /// The refusing one's.
    #[serde(default = "deny")]
    pub deny: String,
}

fn allow() -> String {
    "Allow".into()
}

fn deny() -> String {
    "Don't allow".into()
}

impl Consent {
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Consent { title: title.into(), body: body.into(), allow: allow(), deny: deny() }
    }
}

/// The sealed prompt's exit status when the person said no (refused,
/// shared nothing, declined; Escape is theirs too). 0 is their yes; every
/// other code (1 = it failed or its asker went, 3 = it refused to start,
/// 4 = an unreadable request) and a signal are no answer of theirs.
pub const EXIT_DECLINED: i32 = 10;

/// Whether a press prompt's exit `code` is the person's answer, yes or no
/// (#EDE-322: only that ends its asker's run of display ends).
pub fn persons_answer(code: Option<i32>) -> bool {
    matches!(code, Some(0) | Some(EXIT_DECLINED))
}

/// Why the compositor ended a press prompt whose output changed under it
/// (it moved, changed size or scale, turned or went away): nobody answered.
pub const DISPLAY_CHANGED: &str = "ended: the display changed";

/// What no answer starts with: the frame is an end's reason.
const ENDED: u8 = 0;

/// The compositor's side: in place of an answer, why it ended the prompt.
pub fn ended(socket: &mut impl Write, why: &str) -> std::io::Result<()> {
    let mut frame = vec![ENDED];
    frame.extend_from_slice(why.as_bytes());
    write_frame(socket, &frame)
}

/// The reason in `frame`, when it is an end's ([`ended`]).
pub fn ended_why(frame: &[u8]) -> Option<String> {
    frame.strip_prefix(&[ENDED]).map(|why| String::from_utf8_lossy(why).into_owned())
}

/// The asker's side: writes `request` on the asker's end `fd` and waits
/// for the prompt's one answer frame; `Ok(None)` = the prompt ended with
/// none (it could not show, or was closed); `ConnectionAborted` with the
/// reason = the compositor ended it ([`ended`]), not the person.
#[cfg(unix)]
pub fn ask(fd: OwnedFd, request: &[u8]) -> std::io::Result<Option<Vec<u8>>> {
    let mut socket = UnixStream::from(fd);
    write_frame(&mut socket, request)?;
    let answer = read_frame(&mut socket)?;
    if let Some(why) = answer.as_deref().and_then(ended_why) {
        return Err(std::io::Error::new(std::io::ErrorKind::ConnectionAborted, why));
    }
    Ok(answer)
}

/// [`ask`] for a [`Consent`]: whether the person allowed it. No answer
/// (the prompt could not show, or ended) is a no; an end by the compositor
/// is [`ask`]'s error, and no yes either.
#[cfg(unix)]
pub fn ask_consent(fd: OwnedFd, consent: &Consent) -> std::io::Result<bool> {
    let request = serde_json::to_vec(consent).map_err(std::io::Error::other)?;
    Ok(ask(fd, &request)?.is_some_and(|answer| answer == b"allow"))
}

/// The prompt's side: the one request on its end.
pub fn request(socket: &mut impl Read) -> std::io::Result<Option<Vec<u8>>> {
    read_frame(socket)
}

/// The prompt's side: its one answer.
pub fn answer(socket: &mut impl Write, answer: &[u8]) -> std::io::Result<()> {
    write_frame(socket, answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_consent_round_trips_and_only_allow_allows() {
        let consent = Consent::new("Change your desktop?", "The Assistant wants to write “panel”.");
        let parsed: Consent = serde_json::from_str(r#"{"title": "T", "body": "B"}"#).unwrap();
        assert_eq!((parsed.allow.as_str(), parsed.deny.as_str()), ("Allow", "Don't allow"));
        for (said, allowed) in [(&b"allow"[..], true), (b"deny", false), (b"allow\n", false), (b"", false)] {
            let (asker, mut prompt) = UnixStream::pair().unwrap();
            let said = said.to_vec();
            let wanted = consent.clone();
            let t = std::thread::spawn(move || {
                let got: Consent = serde_json::from_slice(&request(&mut prompt).unwrap().unwrap()).unwrap();
                assert_eq!(got, wanted);
                answer(&mut prompt, &said).unwrap();
            });
            assert_eq!(ask_consent(asker.into(), &consent).unwrap(), allowed);
            t.join().unwrap();
        }
        // A prompt that ends without answering: a no.
        let (asker, prompt) = UnixStream::pair().unwrap();
        let t = std::thread::spawn(move || {
            let mut prompt = prompt;
            let _ = request(&mut prompt);
        });
        assert!(!ask_consent(asker.into(), &consent).unwrap());
        t.join().unwrap();
        // One the compositor ended: its reason, told apart from the person's
        // no; an answer given before it stands.
        let (asker, mut prompt) = UnixStream::pair().unwrap();
        ended(&mut prompt, DISPLAY_CHANGED).unwrap();
        let e = ask_consent(asker.into(), &consent).unwrap_err();
        assert_eq!((e.kind(), e.to_string().as_str()), (std::io::ErrorKind::ConnectionAborted, DISPLAY_CHANGED));
        let (asker, mut prompt) = UnixStream::pair().unwrap();
        answer(&mut prompt, b"deny").unwrap();
        ended(&mut prompt, DISPLAY_CHANGED).unwrap();
        assert!(!ask_consent(asker.into(), &consent).unwrap());
    }

    #[test]
    fn each_prompt_names_its_mode() {
        assert_eq!(SealedPrompt::Consent.mode(), "consent");
        assert_eq!(SealedPrompt::Share.mode(), "share");
        assert_eq!(serde_json::to_string(&SealedPrompt::Share).unwrap(), "\"share\"");
    }
}
