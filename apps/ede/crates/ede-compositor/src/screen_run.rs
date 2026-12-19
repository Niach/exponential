//! #EXP-2804: one agent run's use of the person's screen, asked per run.
//!
//! `confirm_screen_run {session, run, summary}`
//! ([`ede_protocol::Request::ConfirmScreenRun`]) from a holder of the root
//! grant (the app the person allowed: the computer-use principal, or the
//! shell): the compositor starts a sealed prompt of its own
//! ([`SealedPrompt::ScreenRun`], `exponential-sealed screen_run`) with fixed
//! words (`ede_protocol::prompt::screen_run`; only the run's label and the
//! session's short id are the app's), is its asker and reads the answer
//! itself. The reply waits: `{allowed}` or `{allowed: false, reason}`
//! (`declined`, `busy`, `locked`, `unavailable`, `timeout`,
//! `display_changed`: the prompt's output changed under it, #EDE-322).
//!
//! - One open at a time, seat-wide (`conflict` while one is), none while
//!   locked; armed like every press prompt (Ctrl+Alt+Delete,
//!   [`crate::arm`]); unanswered after [`TIMEOUT`]: `timeout`. The asking
//!   connection's close closes it.
//! - Only the person's own "no" starts the seat's pause
//!   ([`crate::prompts::BUSY_AFTER_NO`]). A question that ended unanswered
//!   (the asker gone, a timeout, a prompt that showed nothing) backs its
//!   asker (its process) off instead: [`BACKOFF`], reset by an answer.
//! - The yes is for (session, run). Without it, on the person's desk, a
//!   computer-use grant (minted, or a channel on one) neither captures nor
//!   controls (input, the hold, the clipboard, focus, the window ops), and
//!   computer use mints no `input:person`; only grants minted with that
//!   run's `run_id` (and channels on them) hold it. The principal's own
//!   root connection captures (the app's screen memory, not per run) and
//!   controls nothing there.
//! - The yes ends on `end_screen_run`, the person's Escape during a hold
//!   (every session that held it), the tray's Stop (`park_session`), the
//!   asking connection's end, [`IDLE`] without input, hold or capture, a
//!   question for another run of the session, and a restart (it is never
//!   stored); the session's per-run grants (all but its space grant) end
//!   with it at once.
//! - A chat's next turn (`continues` = the previous run, parked by
//!   `end_screen_run {keep: true}`) gets the yes without a prompt only
//!   within [`PARK`] of that turn's end, on the same connection, with the
//!   person's real keyboard or pointer used within [`PRESENT`].
//! - #EXP-2818, a voice conversation's yes (`voice`, only with `memory`:
//!   the app's screen-memory reader, the member's private voice
//!   conversation): the prompt asks for the conversation
//!   (`screen_run::voice_body`). Such a yes is continued by the next turn
//!   that names the same conversation, on the same connection, without
//!   [`PARK`] and [`PRESENT`], until [`VOICE`] after the yes (this clock,
//!   never the app's; not from its last use); then it ends, in a turn or
//!   parked. A turn naming another conversation is asked. Everything that
//!   ends a turn's yes ends it too, at once.
//! - Every time above is read from ONE clock, [`At`]: `CLOCK_BOOTTIME`,
//!   which counts the time the machine sleeps. A yes never keeps its
//!   remaining time across a suspend, locked or not (the lock ends every
//!   yes anyway; without `[lock] on_suspend` nothing here hears of the
//!   sleep, so the clock is the rule).
//! - After the person took the screen back (Escape, Stop), that run is
//!   `declined` for good, and the session's other runs for
//!   [`TAKEN_BACK_SESSION`].
//! - #EDE-340: every yes in force, parked or not, is a row of the
//!   computer-use tray. `list_screen_runs` tells them to the shell the
//!   compositor started and to nobody else ([`Ede::screen_run_infos`]),
//!   `screen_runs.changed` tells it when they changed, `take_back_screen`
//!   is the row's Stop. The label is what the question showed, kept here.

use std::time::Duration;

use ede_protocol::{
    prompt::{screen_run, SealedPrompt},
    ErrorCode, Failure, RunId, ScreenRunInfo, SessionId,
};

use crate::state::Ede;

/// A moment on the screen-run clock: `CLOCK_BOOTTIME`, which goes on while
/// the machine is suspended (`Instant` is `CLOCK_MONOTONIC`: it stops
/// then, and a yes would keep its remaining time across the sleep).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct At(Duration);

impl At {
    /// Now. A day is added so that a test can move a moment back on a
    /// machine that only just booted.
    pub fn now() -> At {
        let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: `time` is a valid timespec to write to.
        if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut time) } != 0 {
            // No such clock (never on Linux >= 2.6.39): the one that at
            // least never goes back.
            // SAFETY: as above.
            unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };
        }
        At(Duration::from_secs(86_400) + Duration::new(time.tv_sec.max(0) as u64, time.tv_nsec.clamp(0, 999_999_999) as u32))
    }

    /// The time from `earlier` to this moment (zero when it is later).
    pub fn duration_since(self, earlier: At) -> Duration {
        self.0.saturating_sub(earlier.0)
    }
}

impl std::ops::Add<Duration> for At {
    type Output = At;
    fn add(self, more: Duration) -> At {
        At(self.0 + more)
    }
}

impl std::ops::SubAssign<Duration> for At {
    fn sub_assign(&mut self, less: Duration) {
        *self = *self - less;
    }
}

impl std::ops::Sub<Duration> for At {
    type Output = At;
    fn sub(self, less: Duration) -> At {
        At(self.0.saturating_sub(less))
    }
}

/// A turn's yes carries over to the chat's next turn (`continues`) only
/// while parked for less than this (the agent went idle at the turn's
/// end, `end_screen_run {keep: true}`)...
pub const PARK: Duration = Duration::from_secs(120);
/// ...and only if the person's own keyboard or pointer (a real device,
/// as for arming) was used at most this long before the next turn asks.
pub const PRESENT: Duration = Duration::from_secs(60);

/// #EXP-2818: a voice conversation's yes ends this long after the yes.
pub const VOICE: Duration = Duration::from_secs(screen_run::VOICE_MINUTES * 60);

/// How long the question waits for the person.
pub const TIMEOUT: Duration = Duration::from_secs(screen_run::TIMEOUT_SECS);

/// A yes nobody used (input, the hold, a capture) for this long ends.
pub const IDLE: Duration = Duration::from_secs(600);

/// After the person took the screen back from a session, its other runs
/// wait this long.
pub const TAKEN_BACK_SESSION: Duration = Duration::from_secs(30);

/// #EDE-322: the reason when the prompt's output changed under it.
pub const DISPLAY_CHANGED: &str = "display_changed";

/// An asker's waits after questions that ended unanswered, one step per
/// such question, the last repeating.
pub const BACKOFF: [Duration; 5] = [Duration::from_secs(3), Duration::from_secs(10), Duration::from_secs(30), Duration::from_secs(120), Duration::from_secs(600)];

/// How many taken-back runs are remembered (the oldest go first).
const TAKEN_BACK_KEPT: usize = 1024;

/// Who asked: its process, else (no credentials) its connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskerKey {
    Pid(u32),
    Conn(u64),
}

/// The question that is open.
#[derive(Debug)]
pub struct Pending {
    /// The asking connection and its call.
    pub conn: u64,
    pub call: u64,
    pub asker: AskerKey,
    pub session: SessionId,
    pub run: RunId,
    /// The run's label, as the question shows it.
    pub label: String,
    /// #EXP-2818: the question says the yes also covers screen memory.
    pub memory: bool,
    /// #EXP-2818: the voice conversation the question asks for.
    pub voice: Option<String>,
    pub since: At,
    /// Why it ended, when the compositor ended it (`timeout`).
    pub ended: Option<&'static str>,
}

/// A run the person allowed.
#[derive(Debug)]
pub struct Yes {
    pub session: SessionId,
    pub run: RunId,
    /// The connection that asked: the yes ends with it.
    pub conn: u64,
    /// #EDE-340: the label of the question the person said yes to. Nothing
    /// changes it afterwards: not asking again, not a turn that continues it.
    pub label: String,
    /// #EXP-2818: the person was asked in the words that include screen
    /// memory (the screen's last ten minutes).
    pub memory: bool,
    /// #EXP-2818: the yes is voice conversation `.0`'s, given at `.1`: it
    /// ends [`VOICE`] after that.
    pub voice: Option<(String, At)>,
    /// The last input, hold or capture of the run.
    pub used: At,
    /// Its turn ended (`end_screen_run {keep: true}`) at: it allows
    /// nothing until a next turn continues it within [`PARK`].
    pub parked: Option<At>,
}

impl Yes {
    /// #EDE-340: the person's permission is in force: it allows its run the
    /// screen, or its next turn may still continue it.
    fn in_force(&self, now: At) -> bool {
        !self.voice_over(now) && (self.voice.is_some() || self.parked.is_none_or(|p| now.duration_since(p) < PARK))
    }

    /// #EXP-2818: a voice conversation's yes whose [`VOICE`] is over.
    fn voice_over(&self, now: At) -> bool {
        self.voice.as_ref().is_some_and(|(_, since)| now.duration_since(*since) >= VOICE)
    }

    /// The yes is voice conversation `voice`'s, and its time is not over.
    fn voice_is(&self, voice: Option<&str>, now: At) -> bool {
        !self.voice_over(now) && voice.is_some() && self.voice.as_ref().map(|(id, _)| id.as_str()) == voice
    }
}

#[derive(Debug, Default)]
pub struct ScreenRuns {
    pub open: Option<Pending>,
    pub allowed: Vec<Yes>,
    /// Runs the person took the screen back from (`None` = the session
    /// had no yes then), and when.
    pub taken_back: Vec<(SessionId, Option<RunId>, At)>,
    /// Askers backing off: the step reached and until when.
    pub backoff: Vec<(AskerKey, usize, At)>,
    /// #EDE-322 (read): when the display last ended each asker's question.
    pub display_ends: Vec<(AskerKey, At)>,
    /// A test's prompt answer instead of the prompt (`Some(yes)`); only
    /// code inside this process sets it.
    pub answer_with: Option<bool>,
    /// The last keyboard or pointer event from a real device on the
    /// person's seat ([`Ede::note_person_input`]).
    pub present: Option<At>,
    /// A test's sleep: time the machine "was suspended", which the clock
    /// counts ([`ScreenRuns::now`]). Only code inside this process sets it.
    pub slept: Duration,
    /// #EDE-340: the yeses the shell was last told of (`screen_runs.changed`).
    told: Vec<(SessionId, String, bool, Option<At>)>,
}

impl ScreenRuns {
    /// Now on the screen-run clock ([`At`]).
    pub fn now(&self) -> At {
        At::now() + self.slept
    }

    /// Run `run` of `session` has the person's yes (`None` = no run
    /// named: never).
    pub fn allows(&self, session: &SessionId, run: Option<&RunId>) -> bool {
        run.is_some_and(|run| self.allowed.iter().any(|y| &y.session == session && &y.run == run && y.parked.is_none() && !y.voice_over(self.now())))
    }

    /// The person's earlier Escape or Stop refuses this question now.
    fn taken_back_refuses(&self, session: &SessionId, run: &RunId, now: At) -> bool {
        self.taken_back.iter().any(|(s, r, at)| s == session && (r.as_ref() == Some(run) || now.duration_since(*at) < TAKEN_BACK_SESSION))
    }

    /// The person took the screen back from exactly this run.
    fn was_taken_back(&self, session: &SessionId, run: Option<&RunId>) -> bool {
        run.is_some() && self.taken_back.iter().any(|(s, r, _)| s == session && r.as_ref() == run)
    }

    fn backing_off(&self, asker: AskerKey, now: At) -> bool {
        self.backoff.iter().any(|(a, _, until)| *a == asker && *until > now)
    }

    /// A question of `asker` ended unanswered: the next step.
    fn unanswered(&mut self, asker: AskerKey, now: At) {
        let step = self.backoff.iter().find(|(a, _, _)| *a == asker).map_or(0, |(_, s, _)| (*s + 1).min(BACKOFF.len() - 1));
        self.backoff.retain(|(a, _, _)| *a != asker);
        self.backoff.push((asker, step, now + BACKOFF[step]));
    }

    fn answered(&mut self, asker: AskerKey) {
        self.backoff.retain(|(a, _, _)| *a != asker);
        // #EDE-322 (read): the person's answer ends a run of display ends.
        self.display_ends.retain(|(a, _)| *a != asker);
    }
}

impl Ede {
    /// `confirm_screen_run` on connection `conn`, call `call`: `Ok(None)`
    /// = the reply comes with the answer.
    ///
    /// #EXP-2818: `memory` = the yes shall also cover the app's screen
    /// memory. The prompt then says so, and the reply's `memory` is true
    /// only for a yes the person gave to those words: a run that already
    /// has a yes without them keeps that one (for the live screen), and a
    /// parked yes without them is not continued: the person is asked.
    ///
    /// `voice` = the turn's voice conversation (only with `memory`): see
    /// the module's words. A turn that names one is given that
    /// conversation's yes or the prompt, never another yes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn confirm_screen_run(&mut self, conn: u64, call: u64, session: SessionId, run: RunId, summary: String, continues: Option<RunId>, memory: bool, voice: Option<String>) -> Result<Option<serde_json::Value>, Failure> {
        let answer = |a: screen_run::Answer| Ok(Some(serde_json::to_value(a).unwrap()));
        let now = self.screen_run.now();
        // Only the screen-memory reader's question is a conversation's.
        let voice = voice.filter(|id| memory && !id.is_empty());
        if self.screen_run.open.is_some() {
            return Err(Failure::new(ErrorCode::Conflict, "another screen-use question is open"));
        }
        if self.is_locked() {
            return answer(screen_run::Answer::no("locked"));
        }
        if self.screen_run.taken_back_refuses(&session, &run, now) {
            return answer(screen_run::Answer::no("declined"));
        }
        let asker = self.ipc.conn_pid(conn).map_or(AskerKey::Conn(conn), AskerKey::Pid);
        if self.screen_run.backing_off(asker, now) {
            return answer(screen_run::Answer::no("busy"));
        }
        if self.screen_run.allows(&session, Some(&run)) {
            let held = self.screen_run.allowed.iter().find(|y| y.session == session && y.run == run);
            let (said, talks) = held.map_or((false, false), |y| (y.memory, y.voice_is(voice.as_deref(), now)));
            return answer(screen_run::Answer::yes_for(memory && said, talks));
        }
        // The chat's next turn: the parked yes of its previous run, the
        // same connection, the person at their keyboard or pointer.
        let present = self.screen_run.present.is_some_and(|at| now.duration_since(at) <= PRESENT);
        if let Some(previous) = continues {
            // #EXP-2818: a yes given without the screen-memory words never
            // grows into one with them.
            // #EXP-2818: a voice conversation's turn continues that
            // conversation's yes only: whoever speaks is not at the
            // keyboard, so neither [`PARK`] nor [`PRESENT`] counts, its
            // [`VOICE`] does. Any other turn: the turn rule, and the yes is
            // one turn's from then on.
            let talks = voice.as_deref();
            let parked = self.screen_run.allowed.iter_mut().find(|y| {
                let of_it = y.session == session && y.run == previous && y.conn == conn && y.parked.is_some() && (y.memory || !memory);
                of_it && if talks.is_some() { y.voice_is(talks, now) } else { !y.voice_over(now) && y.parked.is_some_and(|p| now.duration_since(p) < PARK) && present }
            });
            if let Some(yes) = parked {
                yes.run = run;
                yes.parked = None;
                yes.used = now;
                // The next turn has what it asked for, never more.
                yes.memory = memory;
                if talks.is_none() {
                    yes.voice = None;
                }
                tracing::info!(session = %session, voice = talks.is_some(), "a run's yes carried over to the chat's next turn");
                self.screen_runs_changed();
                return answer(screen_run::Answer::yes_for(memory, talks.is_some()));
            }
        }
        // A yes for another run of the session ends here, whatever the
        // person answers now.
        if self.screen_run.allowed.iter().any(|y| y.session == session) {
            self.end_screen_run(&session, "another run of the session asks");
        }
        if let Some(yes) = self.screen_run.answer_with {
            self.screen_run.open = Some(Pending { conn, call, asker, session, run, label: summary, memory, voice, since: now, ended: None });
            self.screen_run_answered(Some(yes));
            return Ok(None);
        }
        let fd = match self.start_sealed_prompt(SealedPrompt::ScreenRun, crate::prompts::Asker::ScreenRun(conn)) {
            Ok(fd) => fd,
            Err(f) if f.code == ErrorCode::Conflict => return answer(screen_run::Answer::no("busy")),
            Err(f) => {
                tracing::warn!("the screen-use question could not start: {}", f.message);
                self.screen_run.unanswered(asker, now);
                return answer(screen_run::Answer::no("unavailable"));
            }
        };
        let (tx, rx) = smithay::reexports::calloop::channel::channel::<Option<bool>>();
        let watched = self.loop_handle.insert_source(rx, |event, _, ede: &mut Ede| {
            if let smithay::reexports::calloop::channel::Event::Msg(answer) = event {
                ede.screen_run_answered(answer);
            }
        });
        if watched.is_err() {
            self.screen_run_close_prompt();
            return answer(screen_run::Answer::no("unavailable"));
        }
        let question = screen_run::Question { memory, voice: voice.is_some(), ..self.screen_run_question(&session, summary.clone()) };
        tracing::info!(session = %session, "the screen-use question asks the person");
        self.screen_run.open = Some(Pending { conn, call, asker, session, run, label: summary, memory, voice, since: now, ended: None });
        let request = serde_json::to_vec(&question).unwrap_or_default();
        let spawned = std::thread::Builder::new().name("ede-screen-run".into()).spawn(move || {
            // An answer frame is the person's (allow, else deny); none =
            // the prompt ended without one.
            let answer = ede_protocol::prompt::ask(fd, &request).ok().flatten().map(|a| a == b"allow");
            let _ = tx.send(answer);
        });
        if spawned.is_err() {
            self.screen_run_close_prompt();
            self.screen_run_answered(None);
        }
        Ok(None)
    }

    /// The question ended: `Some(yes)` = the prompt's answer, `None` = it
    /// ended without one. The asker hears it.
    pub(crate) fn screen_run_answered(&mut self, yes: Option<bool>) {
        let Some(pending) = self.screen_run.open.take() else { return };
        let now = self.screen_run.now();
        let prompt_asker = crate::prompts::Asker::ScreenRun(pending.conn);
        let reply = match (pending.ended, yes) {
            (None, Some(true)) => {
                self.screen_run.answered(pending.asker);
                self.prompts.ended(prompt_asker, true, std::time::Instant::now());
                self.screen_run.allowed.retain(|y| y.session != pending.session);
                let voice = pending.voice.is_some();
                self.screen_run.allowed.push(Yes { session: pending.session.clone(), run: pending.run.clone(), conn: pending.conn, label: pending.label.clone(), memory: pending.memory, voice: pending.voice.clone().map(|id| (id, now)), used: now, parked: None });
                tracing::info!(session = %pending.session, memory = pending.memory, voice, "the person allowed one run to use the screen");
                self.screen_runs_changed();
                screen_run::Answer::yes_for(pending.memory, voice)
            }
            // The person's own no: the seat's pause.
            (None, Some(false)) => {
                self.screen_run.answered(pending.asker);
                self.prompts.ended(prompt_asker, false, std::time::Instant::now());
                screen_run::Answer::no("declined")
            }
            // A display change closed it: nobody's no. From the second in a
            // row (each within a minute of the last) the asker backs off as
            // after its own silence: moving outputs never re-asks at once.
            (Some(DISPLAY_CHANGED), _) => {
                self.screen_run.display_ends.retain(|(_, at)| now.duration_since(*at) < crate::prompts::DISPLAY_WINDOW);
                // Ends within DISPLAY_SAME of the last are the same one.
                if self.screen_run.display_ends.iter().any(|(a, at)| *a == pending.asker && now.duration_since(*at) < crate::prompts::DISPLAY_SAME) {
                    return self.ipc_reply_later(pending.conn, pending.call, Ok(serde_json::to_value(screen_run::Answer::no(DISPLAY_CHANGED)).unwrap()));
                }
                let again = self.screen_run.display_ends.iter().any(|(a, _)| *a == pending.asker);
                self.screen_run.display_ends.retain(|(a, _)| *a != pending.asker);
                self.screen_run.display_ends.push((pending.asker, now));
                if again {
                    self.screen_run.unanswered(pending.asker, now);
                }
                screen_run::Answer::no(DISPLAY_CHANGED)
            }
            // The lock or logout closed it: not the asker's doing.
            (Some(why @ ("locked" | "logout")), _) => screen_run::Answer::no(if why == "logout" { "unavailable" } else { why }),
            // Unanswered: the asker backs off; the seat does not pause.
            (ended, _) => {
                self.screen_run.unanswered(pending.asker, now);
                screen_run::Answer::no(ended.unwrap_or("unavailable"))
            }
        };
        self.ipc_reply_later(pending.conn, pending.call, Ok(serde_json::to_value(reply).unwrap()));
    }

    /// The open question's prompt process ends (its asker reads no
    /// answer).
    fn screen_run_close_prompt(&mut self) {
        for open in self.prompts.open.iter_mut().filter(|o| matches!(o.asker, crate::prompts::Asker::ScreenRun(_))) {
            if let Some(child) = open.child.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        self.sealed_prompts_tick();
    }

    /// Once a second: an unanswered question times out; an unused yes ends.
    pub fn screen_run_tick(&mut self) {
        let now = self.screen_run.now();
        if self.screen_run.open.as_ref().is_some_and(|p| p.ended.is_none() && now.duration_since(p.since) >= TIMEOUT) {
            tracing::info!("the screen-use question was not answered: timeout");
            if let Some(p) = self.screen_run.open.as_mut() {
                p.ended = Some("timeout");
            }
            self.screen_run_close_prompt();
        }
        let idle: Vec<SessionId> = self.screen_run.allowed.iter().filter(|y| y.parked.is_none() && now.duration_since(y.used) >= IDLE).map(|y| y.session.clone()).collect();
        for session in idle {
            self.end_screen_run(&session, "ten minutes without input, hold or capture");
        }
        // #EXP-2818: a voice conversation's yes ends when its time is
        // over, in a turn or parked; until then it stays parked.
        let over: Vec<SessionId> = self.screen_run.allowed.iter().filter(|y| y.voice_over(now)).map(|y| y.session.clone()).collect();
        for session in over {
            self.end_screen_run(&session, "the voice conversation's time is over");
        }
        self.screen_run.allowed.retain(|y| y.in_force(now));
        self.screen_runs_changed();
        // A step is forgotten once its asker stayed quiet for the longest wait.
        self.screen_run.backoff.retain(|(_, _, until)| *until + BACKOFF[BACKOFF.len() - 1] > now);
    }

    /// `end_screen_run`, the asker's end, idle, another run: session
    /// `session`'s yes ends, and at once its per-run grants with it.
    pub fn end_screen_run(&mut self, session: &SessionId, why: &str) {
        let had = self.screen_run.allowed.iter().any(|y| &y.session == session);
        self.screen_run.allowed.retain(|y| &y.session != session);
        let ended = self.ipc.end_run_grants_of(session);
        if had || ended > 0 {
            tracing::info!(session = %session, ended, "a run's use of the screen ended: {why}");
        }
        self.screen_runs_changed();
    }

    /// `end_screen_run {session, run, keep: true}`: the turn of `run` is
    /// over; its grants end at once, its yes is parked for [`PARK`].
    pub fn park_screen_run(&mut self, session: &SessionId, run: &RunId) {
        let now = self.screen_run.now();
        let Some(yes) = self.screen_run.allowed.iter_mut().find(|y| &y.session == session && &y.run == run && y.parked.is_none()) else { return };
        yes.parked = Some(now);
        let ended = self.ipc.end_run_grants_of(session);
        tracing::info!(session = %session, ended, "a run's turn ended: its yes is parked");
        self.screen_runs_changed();
    }

    /// A keyboard or pointer event on the person's seat from the backend:
    /// a real device's (as [`crate::arm`] tells them) counts as the
    /// person's presence.
    pub fn note_person_input(&mut self) {
        if self.arm.source() == crate::arm::Source::Real {
            self.screen_run.present = Some(self.screen_run.now());
        }
    }

    /// The lock, logout: every yes ends at once, and an open question
    /// closes with `reason`.
    pub fn screen_run_end_all(&mut self, why: &str, reason: Option<&'static str>) {
        if let (Some(p), Some(reason)) = (self.screen_run.open.as_mut(), reason) {
            if p.ended.is_none() {
                p.ended = Some(if reason == "unavailable" { "logout" } else { reason });
            }
            self.screen_run_close_prompt();
        }
        let sessions: Vec<SessionId> = self.screen_run.allowed.iter().map(|y| y.session.clone()).collect();
        for session in sessions {
            self.end_screen_run(&session, why);
        }
    }

    /// The person took the screen back from `session` (Escape, Stop): its
    /// run is declined for good, the session's others for a while.
    pub(crate) fn screen_run_taken_back(&mut self, session: &SessionId, why: &str) {
        let run = self.screen_run.allowed.iter().find(|y| &y.session == session).map(|y| y.run.clone());
        let now = self.screen_run.now();
        let taken = &mut self.screen_run.taken_back;
        taken.push((session.clone(), run, now));
        if taken.len() > TAKEN_BACK_KEPT {
            taken.remove(0);
        }
        self.end_screen_run(session, why);
    }

    /// Connection `id` dropped: its open question closes, its yeses end.
    pub(crate) fn screen_run_conn_dropped(&mut self, id: u64) {
        if self.screen_run.open.as_ref().is_some_and(|p| p.conn == id) {
            if let Some(p) = self.screen_run.open.take() {
                let now = self.screen_run.now();
                self.screen_run.unanswered(p.asker, now);
            }
            self.screen_run_close_prompt();
        }
        let sessions: Vec<SessionId> = self.screen_run.allowed.iter().filter(|y| y.conn == id).map(|y| y.session.clone()).collect();
        for session in sessions {
            self.end_screen_run(&session, "the asking connection ended");
        }
    }

    /// What the sealed prompt is handed for `session`'s question: the
    /// label, the short id, and whether the session has an agent space
    /// (a computer-use tray row with Stop), so the prompt names only the
    /// ways back that work for this run. #EXP-2818: the caller adds
    /// `memory` and `voice`.
    pub fn screen_run_question(&self, session: &SessionId, summary: String) -> screen_run::Question {
        let space = self.spaces.iter().any(|s| &s.owner == session);
        screen_run::Question { summary, session: screen_run::short(session.as_str()), memory: false, voice: false, space }
    }

    /// The person's Escape during a hold: the sessions of the connections
    /// that held it are taken back.
    pub(crate) fn screen_run_escape(&mut self, holders: &[u64]) {
        let sessions: Vec<SessionId> = holders.iter().filter_map(|c| self.ipc.conn_session(*c)).collect();
        for session in sessions {
            self.screen_run_taken_back(&session, "the person's Escape");
        }
    }

    /// #EXP-2818 (`screen_run_holds`): run `run` of `session` holds the
    /// person's yes now (not parked, not ended, the screen not locked), and
    /// whether it was given in the words that include screen memory. Never
    /// a prompt. A yes that holds was just used. `voice` = it is a voice
    /// conversation's.
    pub(crate) fn screen_run_holds(&mut self, session: &SessionId, run: &RunId) -> screen_run::Answer {
        if self.is_locked() {
            return screen_run::Answer::no("locked");
        }
        if !self.screen_run.allows(session, Some(run)) {
            return screen_run::Answer::no(if self.screen_run.was_taken_back(session, Some(run)) { screen_run::TAKEN_BACK } else { "ended" });
        }
        let (memory, voice) = self.screen_run.allowed.iter().find(|y| &y.session == session && &y.run == run).map_or((false, false), |y| (y.memory, y.voice.is_some()));
        self.screen_run_used(session, Some(run));
        screen_run::Answer::yes_for(memory, voice)
    }

    /// May run `run` of `session` use the person's screen?
    pub(crate) fn screen_run_allows(&self, session: &SessionId, run: Option<&RunId>) -> bool {
        self.screen_run.allows(session, run)
    }

    /// What a run without the yes is told: that the person took it back,
    /// when they did.
    pub(crate) fn screen_run_refused(&self, session: &SessionId, run: Option<&RunId>) -> &'static str {
        if self.screen_run.was_taken_back(session, run) {
            return screen_run::TAKEN_BACK_REFUSAL;
        }
        "the person has not allowed this run to use their screen (confirm_screen_run)"
    }

    /// #EDE-340: `session` has a permission in force.
    pub(crate) fn screen_run_in_force(&self, session: &SessionId) -> bool {
        let now = self.screen_run.now();
        self.screen_run.allowed.iter().any(|y| &y.session == session && y.in_force(now))
    }

    /// #EDE-340 (`list_screen_runs`): the permissions in force, as given.
    /// An end time is this clock's: what is left of it, added to the wall
    /// clock now and cut to the second, so never later than the real end.
    pub fn screen_run_infos(&self) -> Vec<ScreenRunInfo> {
        let now = self.screen_run.now();
        let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let until = |since: At| (wall + VOICE.saturating_sub(now.duration_since(since)).as_millis() as i64) / 1000 * 1000;
        let in_force = self.screen_run.allowed.iter().filter(|y| y.in_force(now));
        in_force.map(|y| ScreenRunInfo { session: y.session.clone(), label: y.label.clone(), parked: y.parked.is_some(), voice: y.voice.is_some(), until: y.voice.as_ref().map(|(_, since)| until(*since)) }).collect()
    }

    /// #EDE-340: the shell hears when the permissions in force changed (and
    /// reads them itself); said once per change, nothing when none did.
    fn screen_runs_changed(&mut self) {
        let now: Vec<_> = self.screen_run.allowed.iter().map(|y| (y.session.clone(), y.label.clone(), y.parked.is_some(), y.voice.as_ref().map(|(_, since)| *since))).collect();
        if now != self.screen_run.told {
            self.screen_run.told = now;
            self.emit_to_shell(ede_protocol::events::SCREEN_RUNS, serde_json::Value::Null);
        }
    }

    /// Run `run` of `session` used the screen (input, the hold, a capture).
    pub(crate) fn screen_run_used(&mut self, session: &SessionId, run: Option<&RunId>) {
        let now = self.screen_run.now();
        if let Some(yes) = self.screen_run.allowed.iter_mut().find(|y| &y.session == session && Some(&y.run) == run) {
            yes.used = now;
        }
    }
}
