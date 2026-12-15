//! #EXP-2804: one agent run's use of the person's screen, asked per run.
//!
//! `confirm_screen_run {session, summary}` ([`ede_protocol::Request::ConfirmScreenRun`])
//! from a holder of the root grant (the app the person allowed: the
//! computer-use principal, or the shell): the compositor starts a sealed
//! prompt of its own ([`SealedPrompt::ScreenRun`], `exponential-sealed
//! screen_run`) with fixed words (`ede_protocol::prompt::screen_run`; only
//! the run's label and the session's short id are the app's), is its asker
//! and reads the answer itself. The reply waits: `{allowed}` or
//! `{allowed: false, reason}` (`declined`, `busy`, `locked`,
//! `unavailable`, `timeout`).
//!
//! - One open at a time, seat-wide (`conflict` while one is), none while
//!   locked; after a no every press prompt on the seat waits
//!   [`crate::prompts::BUSY_AFTER_NO`]; armed like every press prompt
//!   (Ctrl+Alt+Delete, [`crate::arm`]); unanswered after
//!   [`TIMEOUT`]: `timeout`. The asking connection's close closes it.
//! - Without a yes for its session, the compositor refuses a computer-use
//!   mint holding `input:person`, and a computer-use grant's capture of the
//!   person's outputs and windows. ePilot's screen memory runs as the
//!   session [`SCREEN_MEMORY`], which keeps `capture` (and `ui`) without a
//!   per-run yes and holds no `input:person`.
//! - The yes ends on `end_screen_run`, the person's Escape during a hold
//!   (every session that held it), the tray's Stop (`park_session`), the
//!   asking connection's end and a restart (it is never stored); its
//!   session's computer-use `input:person` grants end with it.

use std::time::{Duration, Instant};

use ede_protocol::{
    prompt::{screen_run, SealedPrompt},
    ErrorCode, Failure, SessionId,
};

use crate::state::Ede;

/// How long the question waits for the person.
pub const TIMEOUT: Duration = Duration::from_secs(screen_run::TIMEOUT_SECS);

/// The session ePilot's screen memory runs as: its `capture` needs no
/// per-run yes.
pub const SCREEN_MEMORY: &str = "epilot";

/// The question that is open.
#[derive(Debug)]
pub struct Pending {
    /// The asking connection and its call.
    pub conn: u64,
    pub call: u64,
    pub session: SessionId,
    pub since: Instant,
    /// Why it ended, when the compositor ended it (`timeout`, a close).
    pub ended: Option<&'static str>,
}

#[derive(Debug, Default)]
pub struct ScreenRuns {
    pub open: Option<Pending>,
    /// The sessions with a yes, and the connection that asked.
    pub allowed: Vec<(SessionId, u64)>,
    /// A test's prompt answer instead of the prompt (`Some(yes)`); only
    /// code inside this process sets it.
    pub answer_with: Option<bool>,
}

impl ScreenRuns {
    pub fn allows(&self, session: &SessionId) -> bool {
        self.allowed.iter().any(|(s, _)| s == session)
    }
}

impl Ede {
    /// `confirm_screen_run` on connection `conn`, call `call`: `Ok(None)`
    /// = the reply comes with the answer.
    pub(crate) fn confirm_screen_run(&mut self, conn: u64, call: u64, session: SessionId, summary: String) -> Result<Option<serde_json::Value>, Failure> {
        let answer = |a: screen_run::Answer| Ok(Some(serde_json::to_value(a).unwrap()));
        if self.screen_run.open.is_some() {
            return Err(Failure::new(ErrorCode::Conflict, "another screen-use question is open"));
        }
        if self.is_locked() {
            return answer(screen_run::Answer::no("locked"));
        }
        let asker = crate::prompts::Asker::ScreenRun(conn);
        if let Some(yes) = self.screen_run.answer_with {
            self.screen_run.open = Some(Pending { conn, call, session, since: Instant::now(), ended: None });
            self.screen_run_answered(Some(yes));
            return Ok(None);
        }
        let fd = match self.start_sealed_prompt(SealedPrompt::ScreenRun, asker) {
            Ok(fd) => fd,
            Err(f) if f.code == ErrorCode::Conflict => return answer(screen_run::Answer::no("busy")),
            Err(f) => {
                tracing::warn!("the screen-use question could not start: {}", f.message);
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
        let question = screen_run::Question { summary, session: screen_run::short(session.as_str()) };
        tracing::info!(session = %session, "the screen-use question asks the person");
        self.screen_run.open = Some(Pending { conn, call, session, since: Instant::now(), ended: None });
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
        let reply = match (pending.ended, yes) {
            (Some(why), _) => screen_run::Answer::no(why),
            (None, Some(true)) => {
                self.screen_run.allowed.retain(|(s, _)| *s != pending.session);
                self.screen_run.allowed.push((pending.session.clone(), pending.conn));
                tracing::info!(session = %pending.session, "the person allowed one run to use the screen");
                screen_run::Answer::yes()
            }
            (None, Some(false)) => screen_run::Answer::no("declined"),
            (None, None) => screen_run::Answer::no("unavailable"),
        };
        self.ipc_reply_later(pending.conn, pending.call, Ok(serde_json::to_value(reply).unwrap()));
    }

    /// The open question's prompt process ends (its asker reads no
    /// answer: a no).
    fn screen_run_close_prompt(&mut self) {
        for open in self.prompts.open.iter_mut().filter(|o| matches!(o.asker, crate::prompts::Asker::ScreenRun(_))) {
            if let Some(child) = open.child.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        self.sealed_prompts_tick();
    }

    /// Once a second: an unanswered question times out.
    pub fn screen_run_tick(&mut self) {
        if self.screen_run.open.as_ref().is_some_and(|p| p.ended.is_none() && p.since.elapsed() >= TIMEOUT) {
            tracing::info!("the screen-use question was not answered: timeout");
            if let Some(p) = self.screen_run.open.as_mut() {
                p.ended = Some("timeout");
            }
            self.screen_run_close_prompt();
        }
    }

    /// `end_screen_run`, Escape, Stop, the asker's end: session
    /// `session`'s yes ends, and its `input:person` grants with it.
    pub fn end_screen_run(&mut self, session: &SessionId, why: &str) {
        let had = self.screen_run.allows(session);
        self.screen_run.allowed.retain(|(s, _)| s != session);
        let ended = self.ipc.end_input_person_of(session);
        if had || ended > 0 {
            tracing::info!(session = %session, ended, "a run's use of the screen ended: {why}");
        }
    }

    /// Connection `id` dropped: its open question closes, its yeses end.
    pub(crate) fn screen_run_conn_dropped(&mut self, id: u64) {
        if self.screen_run.open.as_ref().is_some_and(|p| p.conn == id) {
            if let Some(p) = self.screen_run.open.as_mut() {
                p.ended = Some("unavailable");
            }
            self.screen_run_close_prompt();
            self.screen_run.open = None;
        }
        let sessions: Vec<SessionId> = self.screen_run.allowed.iter().filter(|(_, c)| *c == id).map(|(s, _)| s.clone()).collect();
        for session in sessions {
            self.end_screen_run(&session, "the asking connection ended");
        }
    }

    /// The person's Escape during a hold: the sessions of the connections
    /// that held it lose their yes.
    pub(crate) fn screen_run_escape(&mut self, holders: &[u64]) {
        let sessions: Vec<SessionId> = holders.iter().filter_map(|c| self.ipc.conn_session(*c)).collect();
        for session in sessions {
            self.end_screen_run(&session, "the person's Escape");
        }
    }

    /// #EXP-2804: may the computer-use grant of `session` take the person's
    /// screen (capture their outputs and windows, mint `input:person`)?
    pub(crate) fn screen_run_allows(&self, session: &SessionId) -> bool {
        self.screen_run.allows(session)
    }
}
