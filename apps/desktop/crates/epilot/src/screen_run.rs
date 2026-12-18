//! #EXP-2804: the person's yes for ONE run on their own screen.
//!
//! A run works in its agent space by default. When the task is about the
//! person's own screen, a space run calls `use_screen` (`screen: "person"`)
//! and a run placed on the person's screen (a picked display) makes its
//! first call there: on Exponential Desktop either asks the person first,
//! on a sealed prompt the compositor raises and answers itself
//! (`confirm_screen_run`, #EXP-2805 route B): nothing local can press or
//! fake it, and how the run was started implies nothing. The yes holds for
//! that run only: its end, the person's Esc on their screen and the tray's
//! Stop drop it ([`crate::host::Hosts`]). A no holds for the run too: it is
//! not asked again.
//!
//! "Agent space only" refuses before anything is asked; a missing or broken
//! space never moves a run to the person's screen.
//!
//! Elsewhere (X11, macOS, Windows) no desktop can raise such a prompt and
//! no space exists: a run there works on the person's screen as before
//! ([`Confirm::needed`] is false).

/// The person's answer, as the compositor says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Allowed,
    /// The person said no: the run is not asked again.
    Declined,
    /// Another sealed prompt is open, or one was just answered.
    Busy,
    /// The person's session is locked.
    Locked,
    /// Nobody answered in time.
    Timeout,
    /// The run ended, or its turn was stopped, while the prompt waited.
    Cancelled,
    /// No prompt could be raised (an older eDE, no connection): why.
    Unavailable(String),
    /// Not asked: the person was asked too recently (seconds to wait).
    Later(u64),
    /// Not asked: this turn's access ended (Esc, Stop, no answer).
    Closed,
    /// Not asked: the desktop ended the yes itself (the screen locked, it
    /// sat idle, another turn of the session asked): ended, never retried.
    Withdrawn,
    /// #EDE-322: the prompt's display changed under it and the desktop
    /// ended it unanswered: nobody's no, it may be asked again (once: a
    /// second in a row counts as [`Answer::Timeout`]).
    DisplayChanged,
}

/// #EXP-2818: what the person allows the app once, for its lifetime, and
/// withdraws in Settings (the desktop's grant store, #EDE-327). The names
/// are the wire's (`computerUse`, `screenMemoryRead`, `voiceScreenRead`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Permission {
    /// Seeing and controlling the live screen.
    ComputerUse,
    /// Sessions may read what was on the screen in the last 10 minutes.
    ScreenMemoryRead,
    /// What a spoken turn or a call starts may read the screen.
    VoiceScreenRead,
}

/// #EXP-2818: who the app's own capture for Screen memory asks as (session
/// and root; `ede_protocol::CAPTURER`): the desktop answers it `taken_back`
/// while ANY tree of this app is taken back for the permission.
pub(crate) const CAPTURER: &str = "capturer";

/// #EXP-2818: the desktop's answer to one check ([`Confirm::permits`]; the
/// wire's `allowed`, `not_allowed`, `withdrawn`, `locked`, `space_only`,
/// `taken_back`). Everything but [`Verdict::Allowed`] is a no.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allowed,
    /// The person never allowed it.
    NotAllowed,
    /// They allowed it and withdrew it in Settings.
    Withdrawn,
    /// Their session is locked.
    Locked,
    /// The device's Work screen is Agent space only.
    SpaceOnly,
    /// They stopped it in the tray, for this session's tree.
    TakenBack,
}

/// Who asks the person ([`Desktop`]; a stand-in in tests).
pub(crate) trait Confirm: Send + Sync {
    /// Whether a run needs the person's yes before it reaches their screen
    /// here (Exponential Desktop).
    fn needed(&self) -> bool;
    /// Ask the person whether `session`'s run `run` (a fresh, unguessable
    /// id per turn; `summary` = what the banner calls it and who started
    /// it) may see and control their screen; blocks until they answer or
    /// `cancelled` says so.
    /// `continues` = the previous turn's id whose yes the desktop parked
    /// ([`carries_over`]): it may answer yes without a prompt.
    ///
    /// #EXP-2818: `voice` = the turn is a spoken one of this voice
    /// conversation ([`voice_of`]): the desktop asks for the conversation,
    /// in its own words, and continues that yes for the conversation's next
    /// turns until its 30 minutes are over. The time and the binding are
    /// the desktop's; this side only names the conversation and ends the
    /// yes when the conversation ends.
    fn ask(&self, session: &str, run: &str, summary: &str, continues: Option<&str>, voice: Option<&str>, cancelled: &dyn Fn() -> bool) -> Answer;
    /// #EXP-2818: does the app hold `permission` for `session` right now?
    /// Never a prompt, never cached: the desktop decides at this very call
    /// (the permission the person gave the app once, the lock, "Agent space
    /// only", a take-back of the session's tree). `root` = the root session
    /// of the tree `session` belongs to, as its launch row says it; the
    /// desktop pins it at the session's first check, and a take-back is kept
    /// per tree. Only [`Verdict::Allowed`] allows; `Err` = the desktop
    /// cannot say (no connection, one older than the check): why.
    fn permits(&self, session: &str, root: &str, permission: Permission) -> Result<Verdict, String>;
    /// The run's yes ends (its turn's or its own end, Esc, Stop, the
    /// switch going off): the desktop drops it too. `keep` = only the
    /// turn ended and the chat may go on: the desktop ends the turn's
    /// grants and parks the yes for a while ([`carries_over`]).
    fn end(&self, session: &str, run: &str, keep: bool);
}

/// This machine's desktop.
pub(crate) struct Desktop;

impl Confirm for Desktop {
    fn needed(&self) -> bool {
        crate::backend::confirms_screen_runs()
    }

    fn ask(&self, session: &str, run: &str, summary: &str, continues: Option<&str>, voice: Option<&str>, cancelled: &dyn Fn() -> bool) -> Answer {
        // The prompt's screen-memory words are no longer asked for.
        crate::backend::confirm_screen_run(session, run, summary, continues, false, voice, cancelled)
    }

    fn permits(&self, session: &str, root: &str, permission: Permission) -> Result<Verdict, String> {
        crate::backend::screen_run_permits(session, root, permission)
    }

    fn end(&self, session: &str, run: &str, keep: bool) {
        crate::backend::end_screen_run(session, run, keep);
    }
}

/// Who started each session's run, as the launcher knows it from the
/// session's own row (never from its text): the prompt says it, so a run
/// someone else queued never reads as the person's own.
/// The flag: the person's own account started it (no app, agent, other
/// session or trigger).
static ORIGINS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, (String, bool)>>> = std::sync::LazyLock::new(Default::default);

/// [`crate::set_run_origin`].
pub(crate) fn set_origin(session: &str, origin: &str, persons_own: bool) {
    ORIGINS.lock().unwrap_or_else(|p| p.into_inner()).insert(session.to_string(), (origin.to_string(), persons_own));
}

/// #EXP-2804: who wrote what a turn reads: this device's signed-in
/// member, another member (a teammate in a shared session), or nobody
/// (a child's report, a CI wake, a trigger, another session, the agent or
/// the host itself).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opener {
    Own,
    Member,
    Other,
}

impl Opener {
    /// A turn that read prompts of several: the one furthest from the
    /// person's own counts.
    pub(crate) fn and(self, other: Opener) -> Opener {
        let rank = |opener: Opener| match opener {
            Opener::Own => 0,
            Opener::Member => 1,
            Opener::Other => 2,
        };
        if rank(other) > rank(self) { other } else { self }
    }
}

/// What the prompt names the run: its label, what opened its turn (when
/// not the person's own message; an unknown one is not theirs) and who
/// started the session.
pub(crate) fn summary(session: &str, label: &str, opener: Option<Opener>) -> String {
    let origin = ORIGINS.lock().unwrap_or_else(|p| p.into_inner()).get(session).map(|(origin, _)| origin.clone());
    let origin = match origin {
        Some(origin) if !origin.trim().is_empty() => origin,
        _ => UNKNOWN_ORIGIN.to_string(),
    };
    match opener {
        Some(Opener::Own) => format!("{label} · {origin}"),
        Some(Opener::Member) => format!("{label} · {MEMBER_OPENED} · {origin}"),
        Some(Opener::Other) | None => format!("{label} · {WOKEN} · {origin}"),
    }
}

/// A turn a teammate's message opened.
pub(crate) const MEMBER_OPENED: &str = "a message from another member of your team";

/// A turn no person's message opened.
pub(crate) const WOKEN: &str = "woken by another session or an event";

/// A run whose start this host does not know.
pub(crate) const UNKNOWN_ORIGIN: &str = "started by someone this computer cannot name";

/// #EXP-2804: whether the yes carries over to the chat's next turn: the
/// desktop parks it and answers the next turn's question without a prompt
/// only while the parked yes is young and it saw the person's own keyboard
/// or pointer just now (both windows are eDE's, `confirm_screen_run`'s
/// `continues`); otherwise it asks. Decided for Danny's chats.
pub(crate) const CARRY_OVER: bool = true;

/// #EXP-2804: the scope of a yes, the one policy: a turn's yes may be
/// parked only for a run the person's own account started; an app's, a
/// team agent's, another session's or a trigger's turn always asks. A
/// parked yes is continued only by a turn the person's own message opened
/// ([`Opener::Own`], `Hosts::ask`).
pub(crate) fn carries_over(session: &str) -> bool {
    CARRY_OVER && ORIGINS.lock().unwrap_or_else(|p| p.into_inner()).get(session).is_some_and(|(_, own)| *own)
}

/// #EXP-2818: the voice conversations of this device's microphone, per
/// session: the id the desktop binds the conversation's yes to, and the
/// `messages` rows its utterances were stored as (the newest
/// [`UTTERANCES_KEPT`]). A turn is a spoken one only when the row that
/// opened it is one of them: a typed message, a steer, an answered card or
/// a message a program sent with the person's key right after an utterance
/// is another row, and an utterance nothing was sent for leaves nothing.
///
/// A voice conversation begins with the first utterance this device's
/// microphone sends to the session (push to talk, the wake word) and ENDS,
/// whichever comes first, when: listening ends or changes here (voice
/// switched off or moved to another device, another agent or language,
/// sign-out, Mute, the speech worker gone), a call takes the microphone,
/// the session's run ends (its screen memory is handed back), Computer use
/// is switched off, the app quits. The next utterance begins another one,
/// with another id: its turn is asked. The END OF AN UTTERANCE (the push to
/// talk key let go, the wake turn heard) and a pause in speaking, however
/// long, end nothing: only the desktop's 30 minutes do then.
static VOICES: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, (String, std::collections::VecDeque<String>)>>> = std::sync::LazyLock::new(Default::default);

/// How many of a conversation's utterances are remembered.
const UTTERANCES_KEPT: usize = 32;

/// #EXP-2818: the call sessions whose call THIS process's own microphone
/// holds now ([`crate::voice_call_began`]): only such a call's session
/// reads the stored screen. A call streamed in from a phone, the web or
/// another desktop, and one dialled to another desktop, are never here.
static CALLS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::LazyLock::new(Default::default);

/// [`crate::voice_call_began`] (`true`) and [`crate::voice_call_ended`].
pub(crate) fn call_here(session: &str, on: bool) {
    let mut calls = CALLS.lock().unwrap_or_else(|p| p.into_inner());
    if on {
        calls.insert(session.to_string());
    } else {
        calls.remove(session);
    }
}

/// This process's own microphone holds `session`'s call now.
pub(crate) fn call_is_here(session: &str) -> bool {
    CALLS.lock().unwrap_or_else(|p| p.into_inner()).contains(session)
}

/// [`crate::voice_said`].
pub(crate) fn voice_said(session: &str, message: &str) {
    let mut voices = VOICES.lock().unwrap_or_else(|p| p.into_inner());
    let (_, said) = voices.entry(session.to_string()).or_insert_with(|| (run_id(), Default::default()));
    said.push_back(message.to_string());
    if said.len() > UTTERANCES_KEPT {
        said.pop_front();
    }
}

/// The `messages` row `message` is an utterance of `session`'s voice
/// conversation.
pub(crate) fn voice_spoke(session: &str, message: &str) -> bool {
    VOICES.lock().unwrap_or_else(|p| p.into_inner()).get(session).is_some_and(|(_, said)| said.iter().any(|id| id == message))
}

/// The sessions that have a voice conversation now.
pub(crate) fn voice_sessions() -> Vec<String> {
    VOICES.lock().unwrap_or_else(|p| p.into_inner()).keys().cloned().collect()
}

/// `session`'s voice conversation, as the desktop is told it.
pub(crate) fn voice_of(session: &str) -> Option<String> {
    VOICES.lock().unwrap_or_else(|p| p.into_inner()).get(session).map(|(id, _)| id.clone())
}

/// `session`'s voice conversation ended (`None` = every session's): the
/// sessions that had one.
pub(crate) fn voice_ended(session: Option<&str>) -> Vec<String> {
    let mut voices = VOICES.lock().unwrap_or_else(|p| p.into_inner());
    match session {
        Some(session) => voices.remove(session).map(|_| session.to_string()).into_iter().collect(),
        None => voices.drain().map(|(session, _)| session).collect(),
    }
}

/// A fresh, unguessable id for one turn's question.
pub(crate) fn run_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// What a person-screen call or `use_screen` answers for `answer` (not
/// [`Answer::Allowed`]). Never "try another way": the person decides.
pub(crate) fn refusal(answer: &Answer) -> String {
    match answer {
        Answer::Allowed => String::new(),
        Answer::Declined => DECLINED.to_string(),
        Answer::Busy => "The person's screen could not be asked for now (another Exponential Desktop prompt is open). Nothing was done; try again in a moment.".to_string(),
        Answer::Locked => "The person's screen is locked, so they could not be asked. Nothing was done; tell them.".to_string(),
        Answer::Timeout => "The person did not answer the prompt for their screen. Nothing was done; tell them in the chat to look for it, then try again.".to_string(),
        Answer::Cancelled => crate::host::CANCELLED.to_string(),
        Answer::Unavailable(why) => format!("The person could not be asked for their screen: {why}. Nothing was done."),
        Answer::Closed => ENDED_THIS_TURN.to_string(),
        Answer::Withdrawn => WITHDRAWN.to_string(),
        Answer::DisplayChanged => "The person's screen could not be asked just now: their display changed while the prompt was open, so nobody answered. Nothing was done; you may ask once more.".to_string(),
        Answer::Later(seconds) => format!("The person was asked for their screen too recently. Nothing was done; ask them in the chat, or try again in {seconds} s."),
    }
}

/// A no, now or earlier in this run.
pub(crate) const DECLINED: &str = "The person did not allow this run on their screen. Nothing was done, and they will not be asked again in this turn: keep to your agent space, or tell them what you need.";

/// After the person's Esc or the tray's Stop, or a prompt nobody answered.
pub(crate) const WITHDRAWN: &str = "The person's screen is closed to this run for the rest of this turn: their desktop ended the yes (it locked, sat idle, or another turn of this chat asked). Nothing was done; tell them what you need.";
pub(crate) const ENDED_THIS_TURN: &str = "The person's screen is closed to this run for the rest of this turn (they pressed Esc or Stop, or did not answer). Nothing was done; tell them what you need.";

/// #EXP-2818: screen memory under "Agent space only": refused, nothing asked.
pub(crate) const MEMORY_SPACE_ONLY: &str = "This device's Work screen is set to Agent space only: no run sees the person's screen here, its last ten minutes included, and nothing was asked. Only the person can change that setting.";

/// #EXP-2818: a call's session whose call this desk's microphone does not
/// hold (streamed in from a phone, the web or another desktop, or over).
pub(crate) const MEMORY_CALL_ELSEWHERE: &str = "This call's microphone is not this computer's (or the call is over): the person is not at this screen, so its last ten minutes are closed to this call and nothing was asked. No stored screenshot was read.";

/// #EXP-2818: a session screen memory was never handed to.
pub(crate) const MEMORY_NOT_READER: &str = "This session was not handed the person's screen memory. No stored screenshot was read, and nothing was asked.";

/// #EXP-2818: a reader whose tree this host cannot name (its launch gave no
/// root, or it now names another one than at its launch).
pub(crate) const MEMORY_NO_ROOT: &str = "This computer cannot say which conversation this session belongs to, so the last ten minutes of the person's screen stay closed to it. No stored screenshot was read, and nothing was asked.";

/// #EXP-2818: what `get_screenshots` answers for `verdict` (never
/// [`Verdict::Allowed`]). Nothing was asked: only the person changes it.
pub(crate) fn memory_refusal(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Allowed => "",
        Verdict::NotAllowed => "The person has not allowed sessions to read what was on their screen earlier (Screen memory's reading is off on this computer). No stored screenshot was read, and nothing was asked: only the person can allow it, in Settings. Tell them if you need it.",
        Verdict::Withdrawn => "The person withdrew the permission to read what was on their screen earlier. No stored screenshot was read, and nothing was asked: only the person can allow it again, in Settings.",
        Verdict::Locked => "The person's screen is locked, so what was on it is closed. No stored screenshot was read; try again once they are back.",
        Verdict::SpaceOnly => MEMORY_SPACE_ONLY,
        Verdict::TakenBack => "The person stopped this conversation's reading of their screen in the tray. No stored screenshot was read, and nothing was asked: only the person can let it read again.",
    }
}

/// #EXP-2818: the desktop could not say whether the permission holds.
pub(crate) fn memory_unknown(why: &str) -> String {
    format!("This computer's desktop could not say whether the person allows reading what was on their screen ({why}). No stored screenshot was read.")
}

/// "Agent space only": refused before anything is asked.
pub(crate) const SPACE_ONLY: &str = "This device's Work screen is set to Agent space only: no run works on the person's screen here, and nothing was asked. Keep working in your agent space; only the person can change that setting.";

/// What a space run reads once allowed.
pub(crate) const ON_PERSON: &str = "You now work on the person's own screen, for this turn only. Every coordinate is in your next screenshot's pixels, so take one first. Their keyboard and pointer are held only while you act; Esc gives them back and ends your access to their screen. Call use_screen with screen \"space\" to go back to your agent space; launch_app works only there.";

/// What a space run reads back in its space.
pub(crate) const IN_SPACE: &str = "You work in your agent space again. Take a screenshot before you act.";

/// The `use_screen` tool of a space run on Exponential Desktop.
pub(crate) fn tool() -> serde_json::Value {
    serde_json::json!({
        "name": "use_screen",
        "description": "Choose where your next calls work. You start in your agent space. Only when the task is about the person's own screen (they ask you to look at or act on what they see), switch to \"person\": they are asked on their screen and decide; a no holds for this run. \"space\" goes back.",
        "inputSchema": { "type": "object", "properties": {
            "screen": { "type": "string", "enum": ["person", "space"], "description": "\"person\" = the person's own screen, \"space\" = your agent space" } },
            "required": ["screen"] }
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A desktop that answers from a script and records what it was told.
    #[derive(Default)]
    pub(crate) struct FakeConfirm {
        pub needed: bool,
        pub answers: Mutex<Vec<Answer>>,
        pub asked: Mutex<Vec<(String, String, String)>>,
        pub ended: Mutex<Vec<(String, String)>>,
        pub continued: Mutex<Vec<Option<String>>>,
        pub kept: Mutex<Vec<bool>>,
        /// Ask waits until `cancelled` says so (a prompt nobody answers).
        pub hang: bool,
        /// The yes the desktop holds now: (session, turn). `end` drops it.
        pub held: Mutex<Vec<(String, String)>>,
        /// #EXP-2818: what the desktop answers a check for each
        /// permission now (none = [`Verdict::NotAllowed`]); a test changes
        /// it as the person would (Settings, the lock, the tray).
        pub permitted: Mutex<std::collections::HashMap<Permission, Verdict>>,
        /// #EXP-2818: the trees the person stopped in the tray.
        pub taken_back: Mutex<std::collections::HashSet<String>>,
        /// #EXP-2818: the root the desktop pinned for each session at its
        /// first check.
        pub pinned: Mutex<std::collections::HashMap<String, String>>,
        /// #EXP-2818: every check, in order: (session, root, permission).
        pub checked: Mutex<Vec<(String, String, Permission)>>,
        /// #EXP-2818: a desktop that cannot say (older than the check).
        pub mute: bool,
        /// #EXP-2818: per question, the voice conversation it named.
        pub voiced: Mutex<Vec<Option<String>>>,
    }

    impl FakeConfirm {
        pub(crate) fn answering(answers: Vec<Answer>) -> Self {
            FakeConfirm { needed: true, answers: Mutex::new(answers), ..Default::default() }
        }

        /// The desktop answers `verdict` for `permission` from here on (the
        /// person allowed or withdrew it, locked, chose Agent space only).
        pub(crate) fn permit(&self, permission: Permission, verdict: Verdict) {
            self.permitted.lock().unwrap().insert(permission, verdict);
        }
    }

    impl Confirm for FakeConfirm {
        fn needed(&self) -> bool {
            self.needed
        }

        fn ask(&self, session: &str, run: &str, summary: &str, continues: Option<&str>, voice: Option<&str>, cancelled: &dyn Fn() -> bool) -> Answer {
            self.voiced.lock().unwrap().push(voice.map(str::to_string));
            self.asked.lock().unwrap().push((session.to_string(), run.to_string(), summary.to_string()));
            self.continued.lock().unwrap().push(continues.map(str::to_string));
            if self.hang {
                while !cancelled() {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                return Answer::Cancelled;
            }
            let mut answers = self.answers.lock().unwrap();
            let answer = if answers.is_empty() { Answer::Declined } else { answers.remove(0) };
            if answer == Answer::Allowed {
                let mut held = self.held.lock().unwrap();
                held.retain(|(of, _)| of != session);
                held.push((session.to_string(), run.to_string()));
            }
            answer
        }

        /// The desktop's chain, in its order: the root pinned at the
        /// session's first check, the lock and Agent space only (both in
        /// `permitted`, as the test set them), the tree's take-back, the grant.
        fn permits(&self, session: &str, root: &str, permission: Permission) -> Result<Verdict, String> {
            self.checked.lock().unwrap().push((session.to_string(), root.to_string(), permission));
            if self.mute {
                return Err("update Exponential Desktop".to_string());
            }
            if root.is_empty() {
                return Err("no root".to_string());
            }
            let pinned = self.pinned.lock().unwrap().entry(session.to_string()).or_insert_with(|| root.to_string()).clone();
            if pinned != root {
                return Err("another root".to_string());
            }
            let granted = self.permitted.lock().unwrap().get(&permission).copied().unwrap_or(Verdict::NotAllowed);
            if matches!(granted, Verdict::Locked | Verdict::SpaceOnly) {
                return Ok(granted);
            }
            if self.taken_back.lock().unwrap().contains(root) {
                return Ok(Verdict::TakenBack);
            }
            Ok(granted)
        }

        fn end(&self, session: &str, run: &str, keep: bool) {
            if !keep {
                self.held.lock().unwrap().retain(|(of, turn)| !(of == session && turn == run));
            }
            self.ended.lock().unwrap().push((session.to_string(), run.to_string()));
            self.kept.lock().unwrap().push(keep);
        }
    }

    /// #EXP-2818: utterance after utterance is ONE conversation (the same
    /// id) until it ends; the next one is another.
    #[test]
    fn utterances_are_one_voice_conversation_until_it_ends() {
        voice_said("voices-a", "m1");
        let first = voice_of("voices-a").unwrap();
        assert!(voice_spoke("voices-a", "m1") && !voice_spoke("voices-a", "m2") && !voice_spoke("voices-b", "m1"), "only the row the utterance was stored as");
        voice_said("voices-a", "m2");
        assert_eq!(voice_of("voices-a"), Some(first.clone()));
        for n in 0..UTTERANCES_KEPT {
            voice_said("voices-a", &format!("n{n}"));
        }
        assert!(!voice_spoke("voices-a", "m1") && voice_spoke("voices-a", "n0"), "the oldest are forgotten");
        assert_eq!(voice_ended(Some("voices-a")), ["voices-a"]);
        assert_eq!(voice_of("voices-a"), None);
        assert!(!voice_spoke("voices-a", "n0"), "nothing of an ended conversation is a spoken turn");
        voice_said("voices-a", "m3");
        assert!(voice_of("voices-a").is_some_and(|second| second != first));
        voice_ended(Some("voices-a"));
    }

    /// The capturer's id is the protocol's (this crate links it on Linux only).
    #[cfg(target_os = "linux")]
    #[test]
    fn the_capturers_id_is_the_protocols() {
        assert_eq!(CAPTURER, ede_protocol::CAPTURER);
    }

    #[test]
    fn every_refusal_says_nothing_was_done() {
        for answer in [Answer::Declined, Answer::Busy, Answer::Locked, Answer::Timeout, Answer::Unavailable("update eDE".into()), Answer::Later(9), Answer::DisplayChanged] {
            assert!(refusal(&answer).contains("Nothing was done"), "{answer:?}");
        }
        assert!(SPACE_ONLY.contains("nothing was asked"));
    }

    /// #EXP-2804 (review 5): the prompt names who started the run, from
    /// the row's facts; an unknown start says so, never nothing.
    #[test]
    fn the_summary_says_who_started_the_run() {
        assert_eq!(summary("origin-unknown", "EXP-1", Some(Opener::Own)), format!("EXP-1 · {UNKNOWN_ORIGIN}"));
        assert_eq!(summary("origin-unknown", "EXP-1", None), format!("EXP-1 · {WOKEN} · {UNKNOWN_ORIGIN}"), "an unknown opener is not the person's");
        assert_eq!(summary("origin-unknown", "EXP-1", Some(Opener::Member)), format!("EXP-1 · {MEMBER_OPENED} · {UNKNOWN_ORIGIN}"));
        assert_eq!(Opener::Own.and(Opener::Member).and(Opener::Own), Opener::Member);
        assert_eq!(Opener::Member.and(Opener::Other), Opener::Other);
        set_origin("origin-agent", "queued by a team agent", false);
        assert!(!carries_over("origin-agent") && !carries_over("origin-unknown"), "never for a run the person did not start");
        set_origin("origin-own", "from your account", true);
        assert!(carries_over("origin-own"));
        assert_eq!(summary("origin-agent", "Book a table", Some(Opener::Own)), "Book a table · queued by a team agent");
        let (a, b) = (run_id(), run_id());
        assert!(a != b && a.len() == 32, "{a}");
    }
}
