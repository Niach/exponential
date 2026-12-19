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
        /// #EXP-2804: a per-run screen-use question.
        ScreenRun,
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
                ArmedKind::ScreenRun => "screen use",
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

/// Which prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SealedPrompt {
    /// A question to the person: Allow or Don't allow.
    Consent,
    /// The portal's screen-share chooser.
    Share,
    /// #EXP-2804: one agent run's use of the person's screen
    /// ([`crate::Request::ConfirmScreenRun`]); only the compositor asks it.
    ScreenRun,
}

impl SealedPrompt {
    /// `exponential-sealed`'s mode for it.
    pub fn mode(self) -> &'static str {
        match self {
            SealedPrompt::Consent => "consent",
            SealedPrompt::Share => "share",
            SealedPrompt::ScreenRun => "screen_run",
        }
    }
}

/// #EXP-2804: the per-run screen question the compositor puts to the
/// person: the words are fixed here; only the run's label (`summary`, as
/// the app names it, shown through the secret prompt's display rule) and
/// the session's short id are the asker's.
pub mod screen_run {
    use serde::{Deserialize, Serialize};

    pub const TITLE: &str = "Exponential wants to see and control your screen";
    pub const ALLOW: &str = "Allow for this run";
    pub const DENY: &str = "Don't allow";
    /// How long the question waits for an answer.
    pub const TIMEOUT_SECS: u64 = 120;
    /// The label's longest shown form, in characters.
    pub const SUMMARY_MAX: usize = 200;

    /// What the compositor hands the prompt.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Question {
        /// The run's label, as the app names it (raw: the prompt shows it
        /// through the display rule).
        pub summary: String,
        /// The session's short id.
        pub session: String,
        /// #EXP-2818: the yes also covers the app's screen memory (the
        /// screen's last ten minutes): the body says so in [`MEMORY`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub memory: bool,
        /// #EXP-2818: the yes is asked for the voice conversation, for up
        /// to [`VOICE_MINUTES`]: the body is [`voice_body`] and the allowing
        /// button says [`ALLOW_VOICE`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub voice: bool,
        /// The compositor's own fact: the session has an agent space, so a
        /// row (with Stop) in the computer-use tray. A run without one (the
        /// Assistant, a run placed on a display) has no Stop to name.
        #[serde(default)]
        pub space: bool,
    }

    /// The ways the person takes their screen back, as the prompt names
    /// them ([`take_back`]); a prompt names only those that work for its
    /// run. Esc acts only while the run holds the keyboard and pointer (it
    /// types or clicks), never on a run that only looks.
    pub const BACK_TRAY_STOP: &str = "Stop in the computer-use tray";
    pub const BACK_LOCK: &str = "locking your screen";
    pub const BACK_OFF: &str = "switching Computer use off";
    pub const BACK_ESC: &str = "Esc while it types or clicks";

    /// One sentence of `ways` (at least one): "A, B or C takes your
    /// screen back.", the first capitalized.
    pub fn take_back(ways: &[&str]) -> String {
        let mut said = match ways {
            [] => String::new(),
            [one] => one.to_string(),
            [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
        };
        if let Some(first) = said.get(..1) {
            said.replace_range(..1, &first.to_uppercase());
        }
        format!("{said} takes your screen back.")
    }

    /// The take-back sentence for a run with an agent space (`space`) or
    /// without one.
    pub fn take_back_for(space: bool) -> String {
        match space {
            true => take_back(&[BACK_TRAY_STOP, BACK_LOCK, BACK_OFF, BACK_ESC]),
            false => take_back(&[BACK_LOCK, BACK_OFF, BACK_ESC]),
        }
    }

    /// The body, around the label as shown: only a run with an agent
    /// space "otherwise works" there.
    pub fn body(shown_summary: &str, session: &str, space: bool) -> String {
        let space_line = if space { " It otherwise works in its own agent space: a separate desktop, not a security barrier." } else { "" };
        format!("For one run only: \u{201c}{shown_summary}\u{201d} (as the app names it; session {session}).{space_line} {}", take_back_for(space))
    }

    /// #EXP-2818: what the body adds when the yes also covers screen
    /// memory. Fixed words of the desktop's, never the asker's.
    pub const MEMORY: &str = "This includes what was on your screen in the last 10 minutes (Screen memory).";

    /// [`body`], with [`MEMORY`] when the question is `memory`.
    pub fn body_for(shown_summary: &str, session: &str, space: bool, memory: bool) -> String {
        let body = body(shown_summary, session, space);
        if memory { format!("{body} {MEMORY}") } else { body }
    }

    /// #EXP-2818: how long a voice conversation's yes lasts at most, from
    /// the yes (never from its last use).
    pub const VOICE_MINUTES: u64 = 30;
    /// The allowing button of a voice conversation's question.
    pub const ALLOW_VOICE: &str = "Allow for this conversation";

    /// #EXP-2818: what takes the screen back from a voice conversation: only
    /// what works for it. It has no row in the computer-use tray (no agent
    /// space), so no Stop there; Esc acts only while it holds the keyboard
    /// and pointer. #EXP-2804's take-back sentence ([`take_back`]) with
    /// Mute first; Stop comes back only with a tray row for it (#EDE-340).
    pub fn voice_back() -> String {
        take_back(&[BACK_MUTE, BACK_LOCK, BACK_OFF, BACK_ESC])
    }
    pub const BACK_MUTE: &str = "Mute (ends the conversation)";

    /// #EXP-2818: the body of a voice conversation's question: one yes
    /// for the conversation, [`VOICE_MINUTES`] at most, the stored ten
    /// minutes included ([`MEMORY`]: only a question that is `memory` is
    /// ever asked this way). Fixed words of the desktop's.
    pub fn voice_body(shown_summary: &str, session: &str) -> String {
        format!("For this voice conversation, for up to {VOICE_MINUTES} minutes: \u{201c}{shown_summary}\u{201d} (as the app names it; session {session}). {} {MEMORY}", voice_back())
    }

    /// The body a question shows: [`voice_body`] for a voice
    /// conversation's, else [`body_for`].
    pub fn body_of(shown_summary: &str, question: &Question) -> String {
        if question.voice && question.memory { voice_body(shown_summary, &question.session) } else { body_for(shown_summary, &question.session, question.space, question.memory) }
    }

    /// The allowing button's label for a question.
    pub fn allow_of(question: &Question) -> &'static str {
        if question.voice && question.memory { ALLOW_VOICE } else { ALLOW }
    }

    /// The [`Answer::reason`] of `screen_run_holds` for a run the person took
    /// their screen back from (Esc, the tray's Stop).
    pub const TAKEN_BACK: &str = "taken_back";
    /// What such a run's calls are refused with: the app tells it by "took
    /// their screen back".
    pub const TAKEN_BACK_REFUSAL: &str = "the person took their screen back from this run (confirm_screen_run)";

    /// A session id's short form (its first 8 characters).
    pub fn short(session: &str) -> String {
        session.chars().take(8).collect()
    }

    /// [`crate::Request::ConfirmScreenRun`]'s reply.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Answer {
        pub allowed: bool,
        /// Why not: `declined` (the person's no, or they took the screen
        /// back from this run, or from this session within 30 s), `busy`
        /// (the seat's pause after a no, or this asker's backoff after
        /// questions that ended unanswered), `locked`, `unavailable`,
        /// `timeout`, `display_changed` (its output changed under it:
        /// nobody answered; ask again).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub reason: Option<String>,
        /// #EXP-2818: the yes was given to a question that said
        /// [`MEMORY`]. Absent from a desktop older than the field, and
        /// from a yes asked without it: such a yes is for the live screen
        /// only.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub memory: bool,
        /// #EXP-2818: the yes is the voice conversation's ([`voice_body`]):
        /// it holds for that conversation's turns until its
        /// [`VOICE_MINUTES`] are over. Absent = one turn's yes.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub voice: bool,
    }

    impl Answer {
        pub fn yes() -> Self {
            Answer { allowed: true, reason: None, memory: false, voice: false }
        }

        /// A yes to a question that said [`MEMORY`] (`memory`).
        pub fn yes_with(memory: bool) -> Self {
            Answer { allowed: true, reason: None, memory, voice: false }
        }

        /// [`Answer::yes_with`], for a voice conversation (`voice`).
        pub fn yes_for(memory: bool, voice: bool) -> Self {
            Answer { allowed: true, reason: None, memory, voice: voice && memory }
        }

        pub fn no(reason: &str) -> Self {
            Answer { allowed: false, reason: Some(reason.into()), memory: false, voice: false }
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn the_words_are_fixed_and_the_answer_round_trips() {
            assert_eq!(super::body("Book a table", "ab12cd34", true), "For one run only: \u{201c}Book a table\u{201d} (as the app names it; session ab12cd34). It otherwise works in its own agent space: a separate desktop, not a security barrier. Stop in the computer-use tray, locking your screen, switching Computer use off or Esc while it types or clicks takes your screen back.");
            assert_eq!(super::body("Look at my screen", "ab12cd34", false), "For one run only: \u{201c}Look at my screen\u{201d} (as the app names it; session ab12cd34). Locking your screen, switching Computer use off or Esc while it types or clicks takes your screen back.");
            assert_eq!(super::take_back(&["Mute (ends the conversation)", super::BACK_LOCK]), "Mute (ends the conversation) or locking your screen takes your screen back.");
            assert_eq!(super::take_back(&[super::BACK_LOCK]), "Locking your screen takes your screen back.");
            // An older compositor's question (no `space`) reads as a run without one: no Stop promised.
            let old: super::Question = serde_json::from_value(serde_json::json!({"summary": "x", "session": "ab12cd34"})).unwrap();
            assert!(!old.space);
            assert_eq!(super::short("ab12cd34-5678"), "ab12cd34");
            // #EXP-2818: the memory sentence is the desktop's own, after the
            // unchanged body; a yes says whether it was asked with it, and
            // an older desktop's yes (no field) reads as without.
            assert_eq!(super::body_for("Book a table", "ab12cd34", true, false), super::body("Book a table", "ab12cd34", true));
            assert_eq!(super::body_for("Book a table", "ab12cd34", false, true), format!("{} This includes what was on your screen in the last 10 minutes (Screen memory).", super::body("Book a table", "ab12cd34", false)));
            assert_eq!(serde_json::to_value(super::Answer::yes_with(true)).unwrap(), serde_json::json!({"allowed": true, "memory": true}));
            assert!(!serde_json::from_value::<super::Answer>(serde_json::json!({"allowed": true})).unwrap().memory);
            // The voice conversation's question: its own fixed body and
            // button, only with the screen-memory words; a yes says so.
            let voice = super::Question { summary: "Your Assistant".into(), session: "ab12cd34".into(), memory: true, voice: true, space: false };
            assert_eq!(super::body_of("Your Assistant", &voice), "For this voice conversation, for up to 30 minutes: \u{201c}Your Assistant\u{201d} (as the app names it; session ab12cd34). Mute (ends the conversation), locking your screen, switching Computer use off or Esc while it types or clicks takes your screen back. This includes what was on your screen in the last 10 minutes (Screen memory).");
            assert_eq!(super::allow_of(&voice), "Allow for this conversation");
            let not_a_reader = super::Question { memory: false, ..voice.clone() };
            assert_eq!(super::body_of("Your Assistant", &not_a_reader), super::body("Your Assistant", "ab12cd34", false), "never without the screen-memory words");
            assert_eq!(super::allow_of(&not_a_reader), "Allow for this run");
            assert_eq!(serde_json::to_value(super::Answer::yes_for(true, true)).unwrap(), serde_json::json!({"allowed": true, "memory": true, "voice": true}));
            assert!(!super::Answer::yes_for(false, true).voice);
            assert!(!serde_json::from_value::<super::Answer>(serde_json::json!({"allowed": true, "memory": true})).unwrap().voice, "an older desktop's yes is one turn's");
            let plain = super::Question { summary: "s".into(), session: "ab12cd34".into(), memory: false, voice: false, space: false };
            assert_eq!(serde_json::to_value(&plain).unwrap(), serde_json::json!({"summary": "s", "session": "ab12cd34", "space": false}));
            assert!(!serde_json::from_value::<super::Question>(serde_json::json!({"summary": "s", "session": "ab12cd34"})).unwrap().memory);
            // A compositor that has the question but not `memory` (one built
            // between #EXP-2804 and #EXP-2818) IGNORES the field, as this
            // parser ignores one it does not know: it asks in the old words
            // and its yes says no `memory`, so the app keeps the live screen
            // and opens no stored frame. (Released Exponential Desktops up to
            // 0.2.54 have no `confirm_screen_run` at all: the op itself is
            // unsupported there, with or without the field.)
            let later: crate::Call = serde_json::from_value(serde_json::json!({"id": 1, "op": "confirm_screen_run", "session": "run-1", "run": "turn-9", "summary": "s", "memory": true, "a_later_field": 1})).unwrap();
            assert!(matches!(later.request, crate::Request::ConfirmScreenRun { memory: true, .. }));
            assert!(serde_json::from_value::<super::Answer>(serde_json::json!({"allowed": true, "a_later_field": 1})).unwrap().allowed);
            assert_eq!(serde_json::to_value(super::Answer::yes()).unwrap(), serde_json::json!({"allowed": true}));
            assert_eq!(serde_json::to_value(super::Answer::no("timeout")).unwrap(), serde_json::json!({"allowed": false, "reason": "timeout"}));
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
        assert!(!ArmedKind::Consent.typed() && !ArmedKind::Share.typed() && !ArmedKind::SecretApprove.typed() && !ArmedKind::ScreenRun.typed());
        assert_eq!(NOT_A_PROMPT, "This is not an Exponential Desktop prompt. Do not type a password here.");
        assert_eq!(ArmedKind::Polkit.virtual_line(), "Exponential Desktop prompt armed by a virtual keyboard: administrator password");
        assert_eq!(super::arm_chord::CLOSED, "The Exponential Desktop prompt closed. Do not type a password here.");
    }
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
