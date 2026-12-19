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

/// #EDE-322 (PR C): the reserved chord that arms a sealed prompt: Ctrl
/// (either) + Alt (either) + Delete (the Delete key or the keypad's,
/// whatever Num Lock says), no Shift or Super. The compositor always keeps
/// it (press and release reach no client, on any path); from a real device
/// it arms the sealed prompt that has the keyboard, else it shows that no
/// prompt is open. The lock is exempt.
pub mod arm_chord {
    /// evdev `KEY_DELETE` and `KEY_KPDOT` (the keypad's Delete).
    pub const KEYS: [u32; 2] = [111, 83];
    /// What the prompts say before it.
    pub const INSTRUCTION: &str = "Press Ctrl+Alt+Delete to continue";
    /// What they say in a virtual machine or a remote desktop's window.
    pub const IN_A_VM: &str = "In a virtual machine or a remote desktop, use its own Send Ctrl+Alt+Delete";
    /// What they say once armed.
    pub const ARMED: &str = "Ready: this is Exponential Desktop's own prompt";
    /// Review N2: the compositor's line when the chord armed nothing: no
    /// sealed prompt has the keyboard (a look-alike, or nothing at all).
    pub const NOT_A_PROMPT: &str = "This is not an Exponential Desktop prompt. Do not type a password here.";
    /// Review N1: the compositor's line when the chord armed a prompt,
    /// followed by [`ArmedKind::words`].
    pub const ARMED_PREFIX: &str = "Exponential Desktop prompt armed: ";
    /// Review C1: the line when a virtual keyboard's chord met a prompt
    /// answered by a press alone (it arms only from the computer's own
    /// keyboard, or a device root's policy names).
    pub const NOT_ARMED_VIRTUAL: &str = "Exponential Desktop prompt not armed: this Ctrl+Alt+Delete came from a virtual keyboard";
    /// Review L1: the positive line's prompt closed or lost the keyboard
    /// while the line showed: this line instead.
    pub const CLOSED: &str = "The Exponential Desktop prompt closed. Do not type a password here.";
    /// Review L1: what a virtual keyboard's chord armed (never the plain
    /// positive line), followed by [`ArmedKind::words`].
    pub const ARMED_VIRTUAL_PREFIX: &str = "Exponential Desktop prompt armed by a virtual keyboard: ";
    /// Review (lock): the line over the session's own lock.
    pub const LOCKED: &str = "Locked by Exponential Desktop";

    /// What a chord armed, in fixed words.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ArmedKind {
        /// The portal's screen-share chooser.
        Share,
        /// A consent question (an agent or app asking).
        Consent,
        /// A secret prompt's approval.
        SecretApprove,
        /// A secret prompt's KeePass password.
        SecretPassword,
        /// The polkit agent's prompt.
        Polkit,
    }

    impl ArmedKind {
        /// The words after [`ARMED_PREFIX`].
        pub fn words(self) -> &'static str {
            match self {
                ArmedKind::Share => "screen sharing request",
                ArmedKind::Consent => "agent request",
                ArmedKind::SecretApprove => "use of a saved secret",
                ArmedKind::SecretPassword => "password for a password file",
                ArmedKind::Polkit => "administrator password",
            }
        }

        /// Answered by typing a secret the person knows (not by a press
        /// alone): any keyboard that may type into it arms it.
        pub fn typed(self) -> bool {
            matches!(self, ArmedKind::SecretPassword | ArmedKind::Polkit)
        }

        /// The whole line.
        pub fn line(self) -> String {
            format!("{ARMED_PREFIX}{}", self.words())
        }

        /// The whole line for a virtual keyboard's chord (review L1).
        pub fn virtual_line(self) -> String {
            format!("{ARMED_VIRTUAL_PREFIX}{}", self.words())
        }
    }

    /// Is `key` (evdev) with these modifiers the chord?
    pub fn is(key: u32, ctrl: bool, alt: bool, shift: bool, logo: bool) -> bool {
        is_near(key, ctrl, alt) && !shift && !logo
    }

    /// Review N3: Ctrl+Alt+Delete with or without Shift and Super: kept
    /// from every client; only [`is`] arms.
    pub fn is_near(key: u32, ctrl: bool, alt: bool) -> bool {
        KEYS.contains(&key) && ctrl && alt
    }
}

/// Which prompt: a kind and nothing else (#EDE-327, the reader). The
/// compositor logs it; the question itself (title, body, facts) goes to the
/// prompt over its socket and never into this type, so a log line can
/// never carry it (`a_sealed_prompt_is_a_kind_only` breaks the build if a
/// variant gains a field).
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

/// #EXP-2804: a run's registration for the person's screen
/// ([`crate::Request::ConfirmScreenRun`]). #EDE-327 (Danny: Computer use is
/// asked once per app, for its lifetime): nothing is asked per run; the
/// compositor answers at once from what it knows itself.
pub mod screen_run {
    use serde::{Deserialize, Serialize};

    /// The app holds no Computer use permission ([`crate::Request::ConfirmScreenRun`]).
    pub const NOT_ALLOWED: &str = "not_allowed";
    /// The person took the app's Computer use permission back in Settings
    /// (#EDE-327; until the permission's store exists, said as [`NOT_ALLOWED`]).
    pub const WITHDRAWN: &str = "withdrawn";
    /// The person's screen is locked.
    pub const LOCKED: &str = "locked";
    /// The app's Work screen is Agent space only ([`crate::Request::SetSpaceOnly`]).
    pub const SPACE_ONLY: &str = "space_only";
    /// The person took the screen back from the session's tree (Escape
    /// during a hold, the tray's Stop): until they allow it again.
    pub const TAKEN_BACK: &str = "taken_back";
    /// This connection has not said whether the Work screen is Agent space
    /// only ([`crate::Request::SetSpaceOnly`]).
    pub const UNSTATED: &str = "unstated";
    /// No root session named, or another than the one pinned at the
    /// session's first registration.
    pub const BAD_ROOT: &str = "bad_root";
    /// A permission no run registers under (screen memory's reads the
    /// store, never the live screen).
    pub const NOT_REGISTRABLE: &str = "not_registrable";
    /// The session's live registration is under another permission: a
    /// run's permission is fixed until its registration ends.
    pub const OTHER_PERMISSION: &str = "other_permission";
    /// #459: a spoken or voice registration while a declared hearing app
    /// is not listening (Mute, voice off, a call's end).
    pub const NOT_LISTENING: &str = "not_listening";

    /// [`crate::Request::ConfirmScreenRun`]'s reply.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Answer {
        pub allowed: bool,
        /// Why not: [`NOT_ALLOWED`], [`WITHDRAWN`], [`LOCKED`],
        /// [`SPACE_ONLY`], [`UNSTATED`], [`TAKEN_BACK`], [`BAD_ROOT`],
        /// [`NOT_REGISTRABLE`], [`OTHER_PERMISSION`] or [`NOT_LISTENING`] (an older compositor
        /// may say others).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub reason: Option<String>,
    }

    impl Answer {
        pub fn yes() -> Self {
            Answer { allowed: true, reason: None }
        }

        pub fn no(reason: &str) -> Self {
            Answer { allowed: false, reason: Some(reason.into()) }
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn the_answer_round_trips() {
            assert_eq!(serde_json::to_value(super::Answer::yes()).unwrap(), serde_json::json!({"allowed": true}));
            assert_eq!(serde_json::to_value(super::Answer::no(super::TAKEN_BACK)).unwrap(), serde_json::json!({"allowed": false, "reason": "taken_back"}));
            let read: super::Answer = serde_json::from_value(serde_json::json!({"allowed": false, "reason": "space_only"})).unwrap();
            assert_eq!(read, super::Answer::no(super::SPACE_ONLY));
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

/// #EDE-327 (piece B): the consent prompt's exit status when the person
/// closed it with Escape: theirs, but no answer ([`ConsentAnswer::Dismissed`]).
pub const EXIT_DISMISSED: i32 = 11;

/// Whether a press prompt's exit `code` is the person's own doing, yes, no
/// or (consent) dismissed (#EDE-322: only that ends its asker's run of
/// display ends).
pub fn persons_answer(code: Option<i32>) -> bool {
    matches!(code, Some(0) | Some(EXIT_DECLINED) | Some(EXIT_DISMISSED))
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
    Ok(ask_consent_answer(fd, consent)? == ConsentAnswer::Allow)
}

/// #EDE-327 (piece B): a consent's three outcomes. Only the person's gated
/// Allow and Don't allow are answers; Escape, a prompt that could not show,
/// died or was killed: [`ConsentAnswer::Dismissed`], never a no and never
/// a yes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsentAnswer {
    Allow,
    Deny,
    Dismissed,
}

/// The prompt's word for [`ConsentAnswer::Dismissed`] (Escape).
pub const DISMISS: &[u8] = b"dismiss";

/// [`ask`] for a [`Consent`], with its three outcomes; an end by the
/// compositor is [`ask`]'s error.
#[cfg(unix)]
pub fn ask_consent_answer(fd: OwnedFd, consent: &Consent) -> std::io::Result<ConsentAnswer> {
    let request = serde_json::to_vec(consent).map_err(std::io::Error::other)?;
    Ok(match ask(fd, &request)?.as_deref() {
        Some(b"allow") => ConsentAnswer::Allow,
        Some(b"deny") => ConsentAnswer::Deny,
        _ => ConsentAnswer::Dismissed,
    })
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
mod arm_chord_tests {
    #[test]
    fn the_chord_is_ctrl_alt_and_either_delete_key_alone() {
        use super::arm_chord::is;
        assert!(is(111, true, true, false, false));
        assert!(is(83, true, true, false, false), "the keypad's Delete");
        assert!(!is(111, true, false, false, false));
        assert!(!is(111, false, true, false, false));
        assert!(!is(111, true, true, true, false), "no Shift");
        assert!(!is(111, true, true, false, true), "no Super");
        assert!(!is(14, true, true, false, false), "Backspace is not Delete");
        use super::arm_chord::is_near;
        assert!(is_near(111, true, true) && is_near(83, true, true));
        assert!(!is_near(111, true, false) && !is_near(14, true, true));
    }

    #[test]
    fn the_armed_lines_name_the_kind_in_fixed_words() {
        use super::arm_chord::{ArmedKind, NOT_A_PROMPT};
        assert_eq!(ArmedKind::Share.line(), "Exponential Desktop prompt armed: screen sharing request");
        assert_eq!(ArmedKind::Polkit.line(), "Exponential Desktop prompt armed: administrator password");
        assert!(ArmedKind::Polkit.typed() && ArmedKind::SecretPassword.typed());
        assert!(!ArmedKind::Consent.typed() && !ArmedKind::Share.typed() && !ArmedKind::SecretApprove.typed());
        assert_eq!(NOT_A_PROMPT, "This is not an Exponential Desktop prompt. Do not type a password here.");
        assert_eq!(ArmedKind::Polkit.virtual_line(), "Exponential Desktop prompt armed by a virtual keyboard: administrator password");
        assert_eq!(super::arm_chord::CLOSED, "The Exponential Desktop prompt closed. Do not type a password here.");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_sealed_prompt_is_a_kind_only() {
        // No `{ .. }` / `( .. )`: a variant that gains a field no longer
        // compiles here, and its Debug would reach the compositor's logs.
        for prompt in [SealedPrompt::Consent, SealedPrompt::Share] {
            let name = match prompt {
                SealedPrompt::Consent => "Consent",
                SealedPrompt::Share => "Share",
            };
            assert_eq!(format!("{prompt:?}"), name, "Debug is the kind alone");
        }
    }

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

    /// #EDE-327 (piece B): three outcomes; only `allow` and `deny` are the
    /// person's answers, everything else (Escape's word, garbage, a prompt
    /// that ended or died with none) is dismissed.
    #[cfg(unix)]
    #[test]
    fn a_consent_has_three_outcomes_and_no_answer_is_dismissed() {
        let consent = Consent::new("T", "B");
        for (said, outcome) in [(Some(&b"allow"[..]), ConsentAnswer::Allow), (Some(b"deny"), ConsentAnswer::Deny), (Some(DISMISS), ConsentAnswer::Dismissed), (Some(b"Deny"), ConsentAnswer::Dismissed), (Some(b""), ConsentAnswer::Dismissed), (None, ConsentAnswer::Dismissed)] {
            let (asker, mut prompt) = UnixStream::pair().unwrap();
            let said = said.map(<[u8]>::to_vec);
            let t = std::thread::spawn(move || {
                let _ = request(&mut prompt);
                if let Some(said) = said {
                    answer(&mut prompt, &said).unwrap();
                }
            });
            assert_eq!(ask_consent_answer(asker.into(), &consent).unwrap(), outcome);
            t.join().unwrap();
        }
        assert!(persons_answer(Some(EXIT_DISMISSED)) && !persons_answer(Some(1)) && !persons_answer(None));
    }

    #[test]
    fn each_prompt_names_its_mode() {
        assert_eq!(SealedPrompt::Consent.mode(), "consent");
        assert_eq!(SealedPrompt::Share.mode(), "share");
        assert_eq!(serde_json::to_string(&SealedPrompt::Share).unwrap(), "\"share\"");
    }
}
