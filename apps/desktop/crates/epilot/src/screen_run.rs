//! #EXP-2804: one run on the person's own screen.
//!
//! Danny's rule (#EDE-327): Computer use is asked ONCE PER APP, for its
//! lifetime; nothing is asked per run, turn, login or start. A run's
//! preference ([`crate::host::Hosts`]) decides where its turns start: in
//! its agent space, or on the person's screen (a picked display); the run
//! moves with `use_screen`. On Exponential Desktop each turn on the
//! person's screen registers with the compositor (`confirm_screen_run`,
//! answered at once, never a prompt): the compositor checks that this app
//! holds the Computer use permission, that the screen is not locked, that
//! the Work screen is not "Agent space only" and that the person did not
//! take the screen back from the run (Esc, the tray's Stop), and it logs
//! the use. Its per-run grants are what drive the screen, so the take-back
//! stays the compositor's. What stays exposed: once Exponential is allowed,
//! every session of it can see and control the screen without a further
//! question; the banner, the tray row with Stop and Esc are the person's
//! signals and ways back.
//!
//! Elsewhere (X11, macOS, Windows) no desktop registers runs and no space
//! exists: a run there works on the person's screen as before
//! ([`Confirm::needed`] is false; the OS asks for its permission once).

/// The compositor's answer to a run's registration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Allowed,
    /// This app does not hold the Computer use permission (never asked, or
    /// denied).
    NotAllowed,
    /// The person withdrew this app's Computer use permission in Settings.
    Revoked,
    /// The person's session is locked.
    Locked,
    /// The Work screen is "Agent space only".
    SpaceOnly,
    /// The person took the screen back from the session's tree (Esc,
    /// Stop): until they allow it again.
    TakenBack,
    /// No registration could be made (an older eDE, no connection): why.
    Unavailable(String),
    /// #EXP-2818: a spoken turn, and the app does not hold "Voice may read
    /// the screen" for it now: what the desktop said.
    Voice(Verdict),
    /// #EXP-2818: a spoken turn, and listening ended while it ran.
    VoiceOver,
    /// Not registered: this turn's access ended (Esc, Stop).
    Closed,
    /// Not registered: the desktop ended the run's registration itself
    /// (the screen locked, Agent space only): ended, never retried in the
    /// turn.
    Withdrawn,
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

/// #EXP-2818 (Voice listening): the desktop's answer to "Voice may read
/// the screen" for a spoken or ARC turn ([`Confirm::hears`]). The desktop
/// keeps, per login, whether every app that hears the person here still
/// listens, and ONE generation that every closing event bumps (Mute, voice
/// off or moved, sign-out, a call's end, a call taking the microphone, the
/// hearing app gone, the lock), so a turn hosted by ANOTHER process than
/// the hearer learns of them at its next check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// The permission does not hold: why (never [`Verdict::Allowed`]), and
    /// the listening generation the desktop named all the same (`None` =
    /// it named none, or nobody listens).
    Refused(Verdict, Option<u64>),
    /// It holds, and a hearing app said it listens no more.
    NotListening,
    /// It holds and nobody stopped listening: the generation now.
    Listening(u64),
    /// It holds, and the desktop names no generation (one from before it
    /// kept any): nobody can tell whether listening ended. A no.
    Unsaid,
}

/// Who registers a run with the desktop ([`Desktop`]; a stand-in in tests).
pub(crate) trait Confirm: Send + Sync {
    /// Whether a run registers before it reaches the person's screen here
    /// (Exponential Desktop).
    fn needed(&self) -> bool;
    /// Register `session`'s run `run` (a fresh, unguessable id per turn) on
    /// the person's screen under `permission` (computer use: it sees and
    /// controls; voice: it only sees); answered at once, never a prompt.
    /// `spoken` = the registration is made FOR a spoken or ARC turn (under
    /// either permission): the desktop ends it the moment listening ends.
    fn register(&self, session: &str, run: &str, permission: Permission, spoken: bool) -> Answer;
    /// #EXP-2818: [`Confirm::permits`] of [`Permission::VoiceScreenRead`],
    /// with whether the hearing app still listens ([`Heard`]).
    fn hears(&self, session: &str, root: &str) -> Result<Heard, String>;
    /// #EXP-2818: does the app hold `permission` for `session` right now?
    /// Never a prompt, never cached: the desktop decides at this very call
    /// (the permission the person gave the app once, the lock, "Agent space
    /// only", a take-back of the session's tree). `root` = the root session
    /// of the tree `session` belongs to, as its launch row says it; the
    /// desktop pins it at the session's first check, and a take-back is kept
    /// per tree. Only [`Verdict::Allowed`] allows; `Err` = the desktop
    /// cannot say (no connection, one older than the check): why.
    fn permits(&self, session: &str, root: &str, permission: Permission) -> Result<Verdict, String>;
    /// The registration ends (the turn's or the run's end, Esc, Stop, the
    /// switch going off): the desktop ends its grants too.
    fn end(&self, session: &str, run: &str);
}

/// This machine's desktop.
pub(crate) struct Desktop;

impl Confirm for Desktop {
    fn needed(&self) -> bool {
        crate::backend::confirms_screen_runs()
    }

    fn register(&self, session: &str, run: &str, permission: Permission, spoken: bool) -> Answer {
        crate::backend::confirm_screen_run(session, run, root_of(session).as_deref(), permission, spoken)
    }

    fn hears(&self, session: &str, root: &str) -> Result<Heard, String> {
        crate::backend::screen_run_hears(session, root)
    }

    fn permits(&self, session: &str, root: &str, permission: Permission) -> Result<Verdict, String> {
        crate::backend::screen_run_permits(session, root, permission)
    }

    fn end(&self, session: &str, run: &str) {
        crate::backend::end_screen_run(session, run);
    }
}

/// Each session's root session (its chat or agent conversation), as the
/// launcher knows it from the session's row: the desktop pins it at the
/// session's first registration, and the person's Stop covers that tree.
static ROOTS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);

/// [`crate::set_run_root`].
pub(crate) fn set_root(session: &str, root: &str) {
    ROOTS.lock().unwrap_or_else(|p| p.into_inner()).insert(session.to_string(), root.to_string());
}

/// #EXP-2818: the sessions whose turns can be SPOKEN ones, from their
/// launch brief: the member's private voice conversation with their
/// Assistant (`false`) and a call's own session of it (`true`). Not tied to
/// Screen memory: the voice switch binds a spoken turn also where Screen
/// memory is off and in the background service.
static TALKERS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, bool>>> = std::sync::LazyLock::new(Default::default);

/// [`crate::set_voice_session`].
pub(crate) fn set_talker(session: &str, call: Option<bool>) {
    let mut talkers = TALKERS.lock().unwrap_or_else(|p| p.into_inner());
    match call {
        Some(call) => talkers.insert(session.to_string(), call),
        None => talkers.remove(session),
    };
}

/// `session` is one whose turns can be spoken ones: `Some(call)`.
pub(crate) fn talker(session: &str) -> Option<bool> {
    TALKERS.lock().unwrap_or_else(|p| p.into_inner()).get(session).copied()
}

/// The session's root; `None` = never told (the desktop refuses it).
pub(crate) fn root_of(session: &str) -> Option<String> {
    ROOTS.lock().unwrap_or_else(|p| p.into_inner()).get(session).cloned()
}

/// #EXP-2804: who wrote what a turn reads: this device's signed-in
/// member, another member (a teammate in a shared session), or nobody
/// (a child's report, a CI wake, a trigger, another session, the agent or
/// the host itself). Recorded per turn; no permission depends on it.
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

/// #EXP-2818: the `messages` rows this device's microphone stored
/// utterances as, per session (the newest [`UTTERANCES_KEPT`]), each with
/// whether the person is still talking since (`true`). A turn is a spoken
/// one when the row that opened it is one of them: a typed message, a
/// steer, an answered card or a message a program sent with the person's
/// key right after an utterance is another row, and an utterance nothing
/// was sent for leaves nothing. When listening ends or changes here (Mute,
/// voice off or moved, sign-out, a call taking the microphone, the call's
/// end, Computer use off) the marks are CLOSED, not forgotten
/// ([`voice_ended`]): a turn an utterance opened stays a spoken turn, and
/// one whose mark is closed gets the person's screen no more. The session's
/// run's end forgets them ([`voice_forget`]).
static VOICES: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, std::collections::VecDeque<(String, bool)>>>> = std::sync::LazyLock::new(Default::default);

/// #EXP-2818: how often listening ended, for every session and per
/// session ([`voice_ended`], [`voice_ends`]).
static VOICE_ENDS: std::sync::LazyLock<std::sync::Mutex<(u64, std::collections::HashMap<String, u64>)>> = std::sync::LazyLock::new(Default::default);

/// How often listening ended for `session` so far: a spoken turn that saw
/// another count than now ran while it ended.
pub(crate) fn voice_ends(session: &str) -> u64 {
    let ends = VOICE_ENDS.lock().unwrap_or_else(|p| p.into_inner());
    ends.0 + ends.1.get(session).copied().unwrap_or(0)
}

/// How many of a session's utterances are remembered.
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

/// #EXP-2818: an utterance this process's voice pipeline is sending, or
/// sent, that no turn has taken yet. The pipeline knows that a prompt is a
/// spoken one when it sends it, before any row exists; a prompt of the
/// person's own that reaches the host WITHOUT a row (the message that
/// starts a run, a steer) is a spoken one if and only if one of these waits
/// for its session, and a turn whose row this device has not learned yet is
/// one while its send is in flight.
struct Sending {
    /// The session it goes to (`None` = the server makes the conversation).
    session: Option<String>,
    /// The row it was stored as, once the send answered.
    row: Option<String>,
    at: std::time::Instant,
    /// How often listening had ended when it was sent ([`voice_ends`]).
    ends: u64,
}

impl Sending {
    fn of(&self, session: &str) -> bool {
        self.session.as_deref().is_none_or(|of| of == session)
    }

    /// Listening has not ended since it was sent.
    fn talking(&self, session: &str) -> bool {
        if self.session.is_some() { self.ends == voice_ends(session) } else { self.ends == VOICE_ENDS.lock().unwrap_or_else(|p| p.into_inner()).0 }
    }
}

static SENDING: std::sync::LazyLock<std::sync::Mutex<Vec<Sending>>> = std::sync::LazyLock::new(Default::default);

/// How long a sent utterance waits for the turn it opens (a run that has to
/// start first takes its time); after that a prompt without a row is a
/// typed one again.
pub(crate) const SENDING_WAITS: std::time::Duration = std::time::Duration::from_secs(120);

fn sending() -> std::sync::MutexGuard<'static, Vec<Sending>> {
    let mut sending = SENDING.lock().unwrap_or_else(|p| p.into_inner());
    sending.retain(|sent| sent.at.elapsed() < SENDING_WAITS);
    sending
}

/// [`crate::voice_sending`].
pub(crate) fn voice_sending(session: Option<&str>) {
    let ends = session.map_or_else(|| VOICE_ENDS.lock().unwrap_or_else(|p| p.into_inner()).0, voice_ends);
    sending().push(Sending { session: session.map(str::to_string), row: None, at: std::time::Instant::now(), ends });
}

/// [`crate::voice_unsent`]: the oldest send in flight for `session` failed.
pub(crate) fn voice_unsent(session: Option<&str>) {
    let mut sending = sending();
    if let Some(at) = sending.iter().position(|sent| sent.row.is_none() && sent.session.as_deref() == session) {
        sending.remove(at);
    }
}

/// A send of this process's voice pipeline is in flight for `session` (its
/// row is not known yet).
pub(crate) fn voice_in_flight(session: &str) -> bool {
    sending().iter().any(|sent| sent.row.is_none() && sent.of(session))
}

/// A turn of `session` takes the utterance that waits for it: the one
/// stored as `row`, or for a prompt without a row (`None`) the oldest that
/// waits, in flight or sent. `None` = none waits: the prompt was typed;
/// `Some(talking)` = one did, and listening has (not) ended since it was
/// sent.
pub(crate) fn voice_take(session: &str, row: Option<&str>) -> Option<bool> {
    let mut sending = sending();
    let found = match row {
        Some(row) => sending.iter().position(|sent| sent.row.as_deref() == Some(row) && sent.of(session)),
        None => sending.iter().position(|sent| sent.of(session)),
    };
    found.map(|at| sending.remove(at).talking(session))
}

/// [`crate::voice_said`].
pub(crate) fn voice_said(session: &str, message: &str) {
    // The send it answers (the oldest in flight for the session): it now
    // waits under its row. Listening that ended since it was sent closes
    // its mark from the start.
    let open = {
        let mut sending = sending();
        let mine = sending.iter_mut().find(|sent| sent.row.is_none() && sent.of(session));
        match mine {
            Some(sent) => {
                let open = sent.talking(session);
                // From here on it is counted with its session.
                sent.ends = voice_ends(session);
                sent.session = Some(session.to_string());
                sent.row = Some(message.to_string());
                open
            }
            None => true,
        }
    };
    let mut voices = VOICES.lock().unwrap_or_else(|p| p.into_inner());
    let said = voices.entry(session.to_string()).or_default();
    said.push_back((message.to_string(), open));
    if said.len() > UTTERANCES_KEPT {
        said.pop_front();
    }
}

/// Whether the `messages` row `message` is an utterance this device's
/// microphone sent to `session`: `Some(true)` = and the person is still
/// talking since; `Some(false)` = listening ended since ([`voice_ended`]);
/// `None` = it is none (or its mark is too old to be kept).
pub(crate) fn voice_mark(session: &str, message: &str) -> Option<bool> {
    VOICES.lock().unwrap_or_else(|p| p.into_inner()).get(session).and_then(|said| said.iter().find(|(id, _)| id == message).map(|(_, open)| *open))
}

/// The `messages` row `message` is an utterance of `session`'s, and
/// listening has not ended since.
#[cfg(test)]
pub(crate) fn voice_spoke(session: &str, message: &str) -> bool {
    voice_mark(session, message) == Some(true)
}

/// Listening ended or changed for `session` (`None` = for every session):
/// its utterance marks are closed; the sessions that had open ones.
pub(crate) fn voice_ended(session: Option<&str>) -> Vec<String> {
    {
        let mut ends = VOICE_ENDS.lock().unwrap_or_else(|p| p.into_inner());
        match session {
            Some(session) => *ends.1.entry(session.to_string()).or_default() += 1,
            None => ends.0 += 1,
        }
    }
    let mut voices = VOICES.lock().unwrap_or_else(|p| p.into_inner());
    let mut closed = Vec::new();
    for (of, said) in voices.iter_mut().filter(|(of, _)| session.is_none_or(|session| session == of.as_str())) {
        if said.iter().any(|(_, open)| *open) {
            closed.push(of.clone());
        }
        said.iter_mut().for_each(|(_, open)| *open = false);
    }
    closed
}

/// `session`'s run ended: its utterance marks are forgotten, and what
/// waited for a turn of it.
pub(crate) fn voice_forget(session: &str) {
    VOICES.lock().unwrap_or_else(|p| p.into_inner()).remove(session);
    ROW_MARKS.lock().unwrap_or_else(|p| p.into_inner()).remove(session);
    sending().retain(|sent| sent.session.as_deref() != Some(session));
}

/// #EXP-2888 (etalk voice.json SPOKEN MARK): the mark a prompt's `messages`
/// row carries in its synced `via`, so the device that runs the turn knows
/// in ANY process how the prompt came. Ordered: the strictest of a turn's
/// own prompts decides ([`Mark::max`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Mark {
    /// `voice`: the member's own app heard it. Counted only on a person's
    /// row (the server stores it for the member's sign-in alone).
    Voice,
    /// `arc`: said on an ARC. It comes over MCP, so an agent can forge it:
    /// it only ever takes the screen away (both permissions, never the
    /// see-only registration).
    Arc,
}

/// The row's `via` values (`MESSAGE_VIA`).
pub(crate) const VIA_VOICE: &str = "voice";
pub(crate) const VIA_ARC: &str = "arc";

impl Mark {
    /// The mark of a row: `person` = its `author_kind` is `user` and it
    /// names no author session. `None` = a typed one.
    pub(crate) fn of(via: Option<&str>, person: bool) -> Option<Mark> {
        match via {
            Some(VIA_ARC) => Some(Mark::Arc),
            Some(VIA_VOICE) if person => Some(Mark::Voice),
            _ => None,
        }
    }
}

/// Per session, the marked rows handed to its run that no turn took yet:
/// (row, mark, when).
static ROW_MARKS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, std::collections::VecDeque<(String, Mark, std::time::Instant)>>>> =
    std::sync::LazyLock::new(Default::default);

/// [`crate::prompt_row`]: `row` of `session` is handed to its run.
pub(crate) fn row_marked(session: &str, row: &str, mark: Mark) {
    let mut marks = ROW_MARKS.lock().unwrap_or_else(|p| p.into_inner());
    let rows = marks.entry(session.to_string()).or_default();
    if rows.iter().any(|(known, ..)| known == row) {
        return;
    }
    if rows.len() >= UTTERANCES_KEPT {
        rows.pop_front();
    }
    rows.push_back((row.to_string(), mark, std::time::Instant::now()));
}

/// A prompt of the person's own went into `session`'s turn: the mark it
/// brings. Its `row`'s, taken. A prompt WITHOUT a row (a run's first
/// message, a steer) counts the strictest of the marked rows handed within
/// [`SENDING_WAITS`] (it may be one of them, and nobody can tell which) and
/// takes NONE: each stays for the turn its own row opens, which may be the
/// next one. A mark counted twice only closes; one eaten here would leave
/// its own turn a typed one. They go with their row's take, the run's end
/// ([`voice_forget`]) or the oldest first past [`UTTERANCES_KEPT`]. `None` =
/// typed.
pub(crate) fn row_mark_take(session: &str, row: Option<&str>) -> Option<Mark> {
    let mut marks = ROW_MARKS.lock().unwrap_or_else(|p| p.into_inner());
    let rows = marks.get_mut(session)?;
    match row {
        Some(row) => {
            let at = rows.iter().position(|(known, ..)| known == row)?;
            rows.remove(at).map(|(_, mark, _)| mark)
        }
        None => rows.iter().filter(|(_, _, at)| at.elapsed() < SENDING_WAITS).map(|(_, mark, _)| *mark).max(),
    }
}

/// #EXP-2818: what a run registered under [`Permission::VoiceScreenRead`]
/// may call on the person's screen: it SEES and nothing else. An allow
/// list, as the desktop's own (such a run's grants hold capture only): a
/// tool that is not here needs Computer use, so one added later is closed
/// to a voice run until it is put here on purpose.
pub(crate) const VOICE_TOOLS: &[&str] = &["screenshot", "wait"];

/// #EXP-2818: what a spoken turn reads when "Voice may read the screen"
/// does not hold for it (never [`Verdict::Allowed`]). Nothing was asked:
/// only the person changes it.
pub(crate) fn voice_refusal(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Allowed => "",
        Verdict::NotAllowed => "The person has not allowed their Assistant to read their screen while they talk to it (that permission is off on this computer). Nothing was done, and nothing was asked: only the person can allow it, in Settings. Tell them.",
        Verdict::Withdrawn => "The person withdrew the permission to read their screen while they talk to their Assistant. Nothing was done, and nothing was asked: only the person can allow it again, in Settings.",
        Verdict::Locked => "The person's screen is locked. Nothing was done; tell them.",
        Verdict::SpaceOnly => SPACE_ONLY,
        Verdict::TakenBack => TAKEN_BACK,
    }
}

/// #EXP-2818: a spoken turn after listening ended (Mute, voice off or
/// moved, sign-out, the call's end): it stays a spoken turn, and gets the
/// person's screen no more, neither to see nor to act.
pub(crate) const VOICE_OVER: &str = "The person stopped talking to their Assistant (they muted the microphone, or listening or the call ended) while this spoken turn ran. Their screen is closed to it for the rest of this turn. Nothing was done; tell them what you need.";

/// #EXP-2818: a spoken turn of a session whose tree this host cannot name.
pub(crate) const VOICE_NO_ROOT: &str = "this computer cannot say which conversation this spoken turn belongs to";

/// A fresh, unguessable id for one turn on the person's screen.
pub(crate) fn run_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// What a person-screen call or `use_screen` answers for `answer` (not
/// [`Answer::Allowed`]). Never "try another way": the person decides.
pub(crate) fn refusal(answer: &Answer) -> String {
    match answer {
        Answer::Allowed => String::new(),
        Answer::NotAllowed => NOT_ALLOWED.to_string(),
        Answer::Revoked => REVOKED.to_string(),
        Answer::Locked => "The person's screen is locked. Nothing was done; tell them.".to_string(),
        Answer::SpaceOnly => SPACE_ONLY.to_string(),
        Answer::TakenBack | Answer::Closed => TAKEN_BACK.to_string(),
        Answer::Unavailable(why) => format!("The person's screen could not be used: {why}. Nothing was done."),
        Answer::Voice(verdict) => voice_refusal(*verdict).to_string(),
        Answer::VoiceOver => VOICE_OVER.to_string(),
        Answer::Withdrawn => WITHDRAWN.to_string(),
    }
}

/// The app was never allowed Computer use, or the person withdrew it.
pub(crate) const NOT_ALLOWED: &str = "Exponential is not allowed to use the person's screen on this computer (Settings, Computer use). Nothing was done; keep to your agent space, or tell them what you need.";

/// The person withdrew it in Settings.
pub(crate) const REVOKED: &str = "The person withdrew Exponential's permission to use their screen (Settings, Computer use). Nothing was done; keep to your agent space, or tell them what you need.";

/// The desktop ended the run's registration (the screen locked, Agent space only).
pub(crate) const WITHDRAWN: &str = "The person's screen is closed to this run for the rest of this turn: their desktop ended its use (the screen locked, or the Work screen became Agent space only). Nothing was done; tell them what you need.";
/// After the person's Esc or the tray's Stop: their desktop keeps the
/// screen closed to the whole session tree until they allow it again.
pub(crate) const TAKEN_BACK: &str = "The person took their screen back from this session (Esc or Stop): it stays closed to it until they allow it again in the computer-use tray. Nothing was done; tell them what you need.";

/// "Agent space only": the person's one standing no.
pub(crate) const SPACE_ONLY: &str = "This device's Work screen is set to Agent space only: no run works on the person's screen here. Nothing was done; keep working in your agent space; only the person can change that setting.";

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


/// What a space run reads once allowed.
pub(crate) const ON_PERSON: &str = "You now work on the person's own screen, for this turn only. Every coordinate is in your next screenshot's pixels, so take one first. Their keyboard and pointer are held only while you act; Esc gives them back and ends your access to their screen. Call use_screen with screen \"space\" to go back to your agent space; launch_app works only there.";

/// What a space run reads back in its space.
pub(crate) const IN_SPACE: &str = "You work in your agent space again. Take a screenshot before you act.";

/// The `use_screen` tool of a space run on Exponential Desktop.
pub(crate) fn tool() -> serde_json::Value {
    serde_json::json!({
        "name": "use_screen",
        "description": "Choose where your next calls work: \"space\" = your agent space (a desktop of your own, in the background; the person keeps theirs), \"person\" = the person's own screen (in the foreground: they see it and Esc takes it back). Each turn starts where this device's Work screen prefers. Use the person's screen only when the task is about what they see or needs their signed-in apps; else the space.",
        "inputSchema": { "type": "object", "properties": {
            "screen": { "type": "string", "enum": ["person", "space"], "description": "\"person\" = the person's own screen, \"space\" = your agent space" } },
            "required": ["screen"] }
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A desktop that answers registrations from a script and records what
    /// it was told.
    #[derive(Default)]
    pub(crate) struct FakeConfirm {
        pub needed: bool,
        pub answers: Mutex<Vec<Answer>>,
        pub registered: Mutex<Vec<(String, String)>>,
        pub ended: Mutex<Vec<(String, String)>>,
        /// The permission of each registration, in order.
        pub permissions: Mutex<Vec<Permission>>,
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
        /// Per registration, whether it was made for a spoken or ARC turn.
        pub spoken: Mutex<Vec<bool>>,
        /// The desktop's listening generation (`None` = a hearing app does
        /// not listen); nobody declared = listening, generation 0.
        pub listening: Mutex<Option<u64>>,
        /// A desktop that names no generation.
        pub unsaid: std::sync::atomic::AtomicBool,
        pub generation: Mutex<u64>,
    }

    impl FakeConfirm {
        pub(crate) fn answering(answers: Vec<Answer>) -> Self {
            FakeConfirm { needed: true, answers: Mutex::new(answers), listening: Mutex::new(Some(0)), ..Default::default() }
        }

        /// The desktop answers `verdict` for `permission` from here on (the
        /// person allowed or withdrew it, locked, chose Agent space only).
        /// A closing event at the desktop (`stays` = Mute: it stays so):
        /// the generation moves, and what was registered for a spoken or
        /// ARC turn is ended there.
        pub(crate) fn stop_listening(&self, stays: bool) {
            let mut generation = self.generation.lock().unwrap();
            *generation += 1;
            *self.listening.lock().unwrap() = if stays { None } else { Some(*generation) };
        }

        /// The hearing app listens again.
        pub(crate) fn listen(&self) {
            *self.listening.lock().unwrap() = Some(*self.generation.lock().unwrap());
        }

        pub(crate) fn permit(&self, permission: Permission, verdict: Verdict) {
            self.permitted.lock().unwrap().insert(permission, verdict);
        }
    }

    impl Confirm for FakeConfirm {
        fn needed(&self) -> bool {
            self.needed
        }

        fn register(&self, session: &str, run: &str, permission: Permission, spoken: bool) -> Answer {
            // A voice or spoken registration while nobody listens: refused.
            if (spoken || permission == Permission::VoiceScreenRead) && self.listening.lock().unwrap().is_none() {
                return Answer::VoiceOver;
            }
            self.registered.lock().unwrap().push((session.to_string(), run.to_string()));
            self.permissions.lock().unwrap().push(permission);
            self.spoken.lock().unwrap().push(spoken);
            let mut answers = self.answers.lock().unwrap();
            if !answers.is_empty() {
                return answers.remove(0);
            }
            // A permission the test set to anything but allowed is refused.
            match self.permitted.lock().unwrap().get(&permission) {
                Some(Verdict::Allowed) | None => Answer::Allowed,
                Some(_) => Answer::NotAllowed,
            }
        }

        fn hears(&self, session: &str, root: &str) -> Result<Heard, String> {
            Ok(match self.permits(session, root, Permission::VoiceScreenRead)? {
                Verdict::Allowed if self.unsaid.load(std::sync::atomic::Ordering::SeqCst) => Heard::Unsaid,
                Verdict::Allowed => self.listening.lock().unwrap().map_or(Heard::NotListening, Heard::Listening),
                refused => Heard::Refused(refused, if self.unsaid.load(std::sync::atomic::Ordering::SeqCst) { None } else { *self.listening.lock().unwrap() }),
            })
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

        fn end(&self, session: &str, run: &str) {
            self.ended.lock().unwrap().push((session.to_string(), run.to_string()));
        }
    }

    /// #EXP-2818: only the rows utterances were stored as are spoken; the
    /// oldest marks are forgotten; the end of listening closes a session's
    /// marks without forgetting them, and the run's end forgets them.
    #[test]
    fn only_the_utterances_rows_are_spoken() {
        voice_said("voices-a", "m1");
        assert!(voice_spoke("voices-a", "m1") && !voice_spoke("voices-a", "m2") && !voice_spoke("voices-b", "m1"), "only the row the utterance was stored as");
        for n in 0..UTTERANCES_KEPT {
            voice_said("voices-a", &format!("n{n}"));
        }
        assert!(voice_mark("voices-a", "m1").is_none() && voice_spoke("voices-a", "n0"), "the oldest are forgotten");
        voice_said("voices-c", "c1");
        assert_eq!(voice_ended(Some("voices-a")), ["voices-a"]);
        assert_eq!(voice_mark("voices-a", "n0"), Some(false), "closed, and still an utterance's row");
        assert!(voice_spoke("voices-c", "c1"), "another session's are untouched");
        assert!(voice_ended(Some("voices-a")).is_empty());
        // What is said afterwards is open again; what was closed stays so.
        voice_said("voices-a", "m3");
        assert!(voice_spoke("voices-a", "m3") && voice_mark("voices-a", "n1") == Some(false));
        voice_forget("voices-a");
        voice_forget("voices-c");
        assert!(voice_mark("voices-a", "m3").is_none());
    }

    #[test]
    fn every_refusal_says_nothing_was_done() {
        for answer in [Answer::NotAllowed, Answer::Revoked, Answer::Locked, Answer::SpaceOnly, Answer::TakenBack, Answer::Unavailable("update eDE".into()), Answer::Closed, Answer::Withdrawn, Answer::Voice(Verdict::NotAllowed), Answer::Voice(Verdict::Withdrawn), Answer::Voice(Verdict::Locked), Answer::Voice(Verdict::SpaceOnly), Answer::Voice(Verdict::TakenBack), Answer::VoiceOver] {
            assert!(refusal(&answer).contains("Nothing was done"), "{answer:?}");
        }
        let (a, b) = (run_id(), run_id());
        assert!(a != b && a.len() == 32, "{a}");
    }

    /// #EXP-2804: the tool says both ways and that the turn starts where
    /// the preference says; nothing in it promises a question.
    #[test]
    fn use_screen_tells_both_ways_and_asks_nothing() {
        let tool = tool();
        let text = tool["description"].as_str().unwrap();
        assert!(text.contains("\"space\"") && text.contains("\"person\"") && text.contains("Work screen prefers"));
        assert!(!text.contains("asked"), "{text}");
    }

    /// The Work screen choice is named to the person and to the agent by
    /// work-screen.json's `space.onlyShort`, never by the picker's long
    /// label (`space.only`, shown only where the choice is an option):
    /// screen memory's capture line and the refusals that name it.
    #[test]
    fn sentences_name_the_work_screen_choice_by_its_short_form() {
        let work: serde_json::Value = serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/work-screen.json")).unwrap();
        let memory: serde_json::Value = serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/screen-memory.json")).unwrap();
        let (short, long) = (work["space"]["onlyShort"].as_str().unwrap(), work["space"]["only"].as_str().unwrap());
        assert!(!short.is_empty() && short != long);
        let capture = memory["copy"]["captureState"]["spaceOnly"].as_str().unwrap();
        for line in [capture, MEMORY_SPACE_ONLY, SPACE_ONLY, WITHDRAWN] {
            assert!(line.contains(short) && !line.contains(long), "{line}");
        }
    }

    /// The capturer's id is the protocol's (this crate links it on Linux only).
    #[cfg(target_os = "linux")]
    #[test]
    fn the_capturers_id_is_the_protocols() {
        assert_eq!(CAPTURER, ede_protocol::CAPTURER);
    }
}
