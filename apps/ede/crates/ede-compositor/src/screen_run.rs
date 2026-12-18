//! #EXP-2804, #EDE-327: one agent run's use of the person's screen, as a
//! silent registration.
//!
//! Computer use is asked once per app, for its lifetime (Danny: never once
//! per run, login or turn). So nothing here asks: `confirm_screen_run
//! {session, run}` ([`ede_protocol::Request::ConfirmScreenRun`]) from a
//! holder of the root grant registers that run and is answered at once
//! ([`Ede::register_screen_run`]): `{allowed}` or `{allowed: false, reason}`
//! from what the compositor knows itself ([`Ede::screen_use_verdict`]),
//! never from the app's word.
//!
//! What stays exposed: once the person allowed the app Computer use, every
//! session of it (also one misled by something it read) can see and control
//! their screen without a further question. Their signals and ways back are
//! the banner, the computer-use tray's row with Stop, Escape during a hold
//! and the lock; Agent space only ([`ede_protocol::Request::SetSpaceOnly`])
//! is their standing no, refused here as well as in the app.
//!
//! - The registration is for (session, run). Without it, on the person's
//!   desk, a computer-use grant (minted, or a channel on one) neither
//!   captures nor controls (input, the hold, the clipboard, focus, the
//!   window ops), and computer use mints no `input:person`; only grants
//!   minted with that run's `run_id` (and channels on them) hold it. The
//!   principal's own root connection captures (the app's screen memory,
//!   not per run) and controls nothing there. A registration of another
//!   run of the session replaces it.
//! - It ends on `end_screen_run`, the person's Escape during a hold (every
//!   session that held it), the tray's Stop (`park_session`), the lock,
//!   logout, Agent space only, the registering connection's end, and a
//!   restart (it is never stored); the session's per-run grants (all but
//!   its space grant) end with it at once.
//! - After the person took the screen back (Escape, Stop), that run is
//!   refused `taken_back` for good, and the session's other runs for
//!   [`TAKEN_BACK_SESSION`].
//! - Every registration (allowed or refused, and why), every end and every
//!   take-back is logged with the session, the run and the registering app
//!   (its process and executable), so which session used the screen can be
//!   told afterwards.

use std::time::{Duration, Instant};

use ede_protocol::{prompt::screen_run, RunId, SessionId};

use crate::{consent::Permission, state::Ede};

/// After the person took the screen back from a session, its other runs
/// are refused this long.
pub const TAKEN_BACK_SESSION: Duration = Duration::from_secs(30);

/// How many taken-back runs are remembered (the oldest go first).
const TAKEN_BACK_KEPT: usize = 1024;

/// A run registered for the person's screen.
#[derive(Debug)]
pub struct Registration {
    pub session: SessionId,
    pub run: RunId,
    /// The connection that registered it: the registration ends with it.
    pub conn: u64,
    /// Who registered it, for the log.
    pub app: String,
}

#[derive(Debug, Default)]
pub struct ScreenRuns {
    pub registered: Vec<Registration>,
    /// Runs the person took the screen back from (`None` = the session
    /// had no registration then), and when.
    pub taken_back: Vec<(SessionId, Option<RunId>, Instant)>,
    /// The app's Work screen is Agent space only (`set_space_only`).
    pub space_only: bool,
}

impl ScreenRuns {
    /// Run `run` of `session` is registered (`None` = no run named:
    /// never).
    pub fn allows(&self, session: &SessionId, run: Option<&RunId>) -> bool {
        run.is_some_and(|run| self.registered.iter().any(|y| &y.session == session && &y.run == run))
    }

    /// The person's earlier Escape or Stop refuses `run` of `session` now:
    /// that run for good, the session within [`TAKEN_BACK_SESSION`]
    /// (`None` = the session only).
    fn taken_back(&self, session: &SessionId, run: Option<&RunId>, now: Instant) -> bool {
        self.taken_back.iter().any(|(s, r, at)| s == session && ((run.is_some() && r.as_ref() == run) || now.duration_since(*at) < TAKEN_BACK_SESSION))
    }
}

impl Ede {
    /// #EDE-327: may connection `conn`'s app use the person's screen with
    /// `permission` for `run` of `session` now? One chain, in this order:
    /// the connection's peer (its process, never a value the app sends; none
    /// = `not_allowed`), the lock, Agent space only, the person's take-back
    /// (`run` for good, the session within [`TAKEN_BACK_SESSION`]; `None` =
    /// the session only), then [`crate::consent::Gate::holds`]. Never asks.
    pub fn screen_use_verdict(&self, conn: u64, session: &SessionId, run: Option<&RunId>, permission: Permission) -> Result<(), &'static str> {
        let Some((pid, start)) = self.ipc.conn_peer(conn).map(|p| (p.pid, p.start)) else {
            return Err(screen_run::NOT_ALLOWED);
        };
        if self.is_locked() {
            return Err(screen_run::LOCKED);
        }
        if self.screen_run.space_only {
            return Err(screen_run::SPACE_ONLY);
        }
        if self.screen_run.taken_back(session, run, Instant::now()) {
            return Err(screen_run::TAKEN_BACK);
        }
        if !self.ipc.consent.holds(pid, start, permission) {
            return Err(screen_run::NOT_ALLOWED);
        }
        Ok(())
    }

    /// Who is at the other end of `conn`, for the log.
    fn screen_run_app(&self, conn: u64) -> String {
        let principal = self.ipc.conn_principal(conn).map(|p| format!("{p:?}")).unwrap_or_else(|| "gone".into());
        match self.ipc.conn_peer(conn) {
            Some(peer) => format!("pid {} {} ({principal})", peer.pid, peer.exe_path().map(|p| crate::consent::shown(&p.display().to_string())).unwrap_or_else(|| "an unknown executable".into())),
            None => format!("connection {conn}, no process ({principal})"),
        }
    }

    /// `confirm_screen_run` on connection `conn`: registered, or refused
    /// with why. Nothing is asked.
    pub(crate) fn register_screen_run(&mut self, conn: u64, session: SessionId, run: RunId) -> screen_run::Answer {
        let app = self.screen_run_app(conn);
        if let Err(reason) = self.screen_use_verdict(conn, &session, Some(&run), Permission::ComputerUse) {
            tracing::info!(session = %session, run = %run.as_str(), app = %app, reason, "a run's registration for the person's screen was refused");
            return screen_run::Answer::no(reason);
        }
        if self.screen_run.allows(&session, Some(&run)) {
            return screen_run::Answer::yes();
        }
        // Another run of the session: its registration and grants end here.
        if self.screen_run.registered.iter().any(|y| y.session == session) {
            self.end_screen_run(&session, "another run of the session registered");
        }
        tracing::info!(session = %session, run = %run.as_str(), app = %app, "a run registered for the person's screen");
        self.screen_run.registered.push(Registration { session, run, conn, app });
        screen_run::Answer::yes()
    }

    /// `end_screen_run`, the registering connection's end, another run, the
    /// lock: session `session`'s registration ends, and at once its per-run
    /// grants with it.
    pub fn end_screen_run(&mut self, session: &SessionId, why: &str) {
        let ended_runs: Vec<(String, String)> = self.screen_run.registered.iter().filter(|y| &y.session == session).map(|y| (y.run.as_str().to_string(), y.app.clone())).collect();
        self.screen_run.registered.retain(|y| &y.session != session);
        let ended = self.ipc.end_run_grants_of(session);
        for (run, app) in &ended_runs {
            tracing::info!(session = %session, run = %run, app = %app, ended, "a run's use of the person's screen ended: {why}");
        }
        if ended_runs.is_empty() && ended > 0 {
            tracing::info!(session = %session, ended, "a session's per-run grants ended: {why}");
        }
    }

    /// The lock, logout, Agent space only: every registration ends at once.
    pub fn screen_run_end_all(&mut self, why: &str) {
        let sessions: Vec<SessionId> = self.screen_run.registered.iter().map(|y| y.session.clone()).collect();
        for session in sessions {
            self.end_screen_run(&session, why);
        }
    }

    /// `set_space_only {on}` from connection `conn`: on = every
    /// registration ends, and none is made until it is off.
    pub(crate) fn set_space_only(&mut self, conn: u64, on: bool) {
        let was = std::mem::replace(&mut self.screen_run.space_only, on);
        if was != on {
            tracing::info!(app = %self.screen_run_app(conn), on, "Agent space only");
        }
        if on {
            self.screen_run_end_all("Agent space only");
        }
    }

    /// The person took the screen back from `session` (Escape, Stop): its
    /// run is refused for good, the session's others for a while.
    pub(crate) fn screen_run_taken_back(&mut self, session: &SessionId, why: &str) {
        let (run, app) = match self.screen_run.registered.iter().find(|y| &y.session == session) {
            Some(y) => (Some(y.run.clone()), y.app.clone()),
            None => (None, "none registered".to_string()),
        };
        tracing::info!(session = %session, run = %run.as_ref().map(|r| r.as_str()).unwrap_or("none"), app = %app, "the person took their screen back: {why}");
        let taken = &mut self.screen_run.taken_back;
        let now = Instant::now();
        // What no longer refuses anything (a session's wait passed and no
        // run named) goes.
        taken.retain(|(_, r, at)| r.is_some() || now.duration_since(*at) < TAKEN_BACK_SESSION);
        taken.push((session.clone(), run, now));
        if taken.len() > TAKEN_BACK_KEPT {
            taken.remove(0);
        }
        self.end_screen_run(session, why);
    }

    /// Connection `id` dropped: its registrations end.
    pub(crate) fn screen_run_conn_dropped(&mut self, id: u64) {
        let sessions: Vec<SessionId> = self.screen_run.registered.iter().filter(|y| y.conn == id).map(|y| y.session.clone()).collect();
        for session in sessions {
            self.end_screen_run(&session, "the registering connection ended");
        }
    }

    /// The person's Escape during a hold: the sessions of the connections
    /// that held it are taken back.
    pub(crate) fn screen_run_escape(&mut self, holders: &[u64]) {
        let sessions: Vec<SessionId> = holders.iter().filter_map(|c| self.ipc.conn_session(*c)).collect();
        for session in sessions {
            self.screen_run_taken_back(&session, "the person's Escape");
        }
    }

    /// May run `run` of `session` use the person's screen?
    pub(crate) fn screen_run_allows(&self, session: &SessionId, run: Option<&RunId>) -> bool {
        self.screen_run.allows(session, run)
    }
}
