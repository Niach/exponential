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
//! is their standing no for computer use, refused here as well as in the
//! app (the two screen reads go through [`Ede::screen_use_verdict`] in
//! their own PRs).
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
//! - The ROOT: each registration names its session's root session (the
//!   app's chat or agent conversation the session belongs to). It is
//!   pinned at the session's first registration; a registration without a
//!   root, or naming another, is refused `bad_root` and logged. Only the
//!   root grant's holders register, never a run's own grant.
//! - After the person took the screen back (Escape, Stop on any row), the
//!   session's whole tree (every session pinned to its root, and the
//!   session itself) is refused `taken_back`: no timer and no op here
//!   undoes it. The way back ("Allow again", a sealed tray element, the
//!   person's own input only) and surviving a restart come with the tray
//!   row and the grants service; until then a take-back lasts for the
//!   compositor's life.
//! - Agent space only is never assumed off: a connection that has not
//!   said it ([`ede_protocol::Request::SetSpaceOnly`]) is refused
//!   `unstated`, so a restart never reads as "off".
//! - Every registration (allowed or refused, and why), every end and every
//!   take-back is logged with the session, the run and the registering app
//!   (its process and executable), so which session used the screen can be
//!   told afterwards.
//! - #EDE-340: every registration is a row of the computer-use tray, one
//!   per (pinned root, permission): `list_screen_runs` tells them to the
//!   shell the compositor started and to nobody else
//!   ([`Ede::screen_run_infos`]), `screen_runs.changed` tells it when they
//!   changed, `take_back_screen {session}` (the root the row names) is the
//!   row's Stop: [`Ede::screen_run_taken_back`] on that tree.

use std::collections::{HashMap, HashSet};

use ede_protocol::{prompt::screen_run, RunId, ScreenRunInfo, SessionId};

use crate::{consent::Permission, state::Ede};

/// A run registered for the person's screen.
#[derive(Debug)]
pub struct Registration {
    pub session: SessionId,
    pub run: RunId,
    /// The connection that registered it: the registration ends with it.
    pub conn: u64,
    /// Who registered it, for the log.
    pub app: String,
    /// What it registered under, fixed until it ends:
    /// [`Permission::ComputerUse`] (sees and controls) or
    /// [`Permission::VoiceScreenRead`] (only sees).
    pub permission: Permission,
    /// #459 (Voice listening): made for a spoken or ARC turn (the host
    /// says so): a closing event ends it, whatever its permission.
    pub spoken: bool,
}

#[derive(Debug, Default)]
pub struct ScreenRuns {
    pub registered: Vec<Registration>,
    /// Each session's root, pinned at its first registration.
    pub roots: HashMap<SessionId, SessionId>,
    /// The roots (trees) and sessions the person took the screen back
    /// from: refused for the compositor's life.
    pub taken_back: HashSet<SessionId>,
    /// The app's Work screen is Agent space only (`set_space_only`).
    pub space_only: bool,
    /// The connections that said whether it is (`set_space_only`).
    pub stated: HashSet<u64>,
    /// #459 (Voice listening): each connected hearing app's say, by its
    /// connection: (the app's identity, listening). Only the signed app
    /// declares; per login, in memory (the app says it again after every
    /// reconnect).
    pub hearing: HashMap<u64, (String, bool)>,
    /// Hearing apps whose connection ended: not listening until that app
    /// says so again (never cleared toward listening by a disconnect).
    pub hearing_gone: HashSet<String>,
    /// The login's listening generation, bumped at every closing event:
    /// `voice_listening false`, a hearing app's disconnect, the lock.
    pub listening_generation: u64,
    /// When a non-app `false` was last logged, and how many since were not.
    pub closing_log: (Option<std::time::Instant>, u64),
    /// Tests only (the in-process harness is no examined app): processes
    /// whose computer use the verdict takes as held. Not in a release
    /// build (feature `testing`, on for `cargo test` only).
    #[cfg(feature = "testing")]
    #[doc(hidden)]
    pub held_for_tests: HashSet<(u32, u64)>,
    /// #EDE-340: the rows the shell was last told of (`screen_runs.changed`).
    told: ede_protocol::ScreenRows,
    /// #EDE-340: the chats that read without a run ([`crate::allow_again`]).
    pub reads: Vec<crate::allow_again::Read>,
    /// #EDE-340: the tray's "Allow again", drawn here.
    pub allow_again: crate::allow_again::AllowAgain,
}

impl ScreenRuns {
    /// Run `run` of `session` is registered (`None` = no run named:
    /// never).
    /// Under computer use: every gate of the person's desk but capture
    /// asks this, so what a voice run may do is an allow list (capture,
    /// [`ScreenRuns::sees`]) and a new op is closed to it by default.
    pub fn allows(&self, session: &SessionId, run: Option<&RunId>) -> bool {
        self.permission_of(session, run) == Some(Permission::ComputerUse)
    }

    /// Run `run` of `session` is registered under any permission: it may
    /// capture the person's desk.
    pub fn sees(&self, session: &SessionId, run: Option<&RunId>) -> bool {
        self.permission_of(session, run).is_some()
    }

    /// What run `run` of `session` is registered under.
    pub fn permission_of(&self, session: &SessionId, run: Option<&RunId>) -> Option<Permission> {
        let run = run?;
        self.registered.iter().find(|y| &y.session == session && &y.run == run).map(|y| y.permission)
    }

    /// #459: `Some(generation)` while every declared hearing app listens
    /// (none declared = listening), `None` while one does not.
    pub fn listening(&self) -> Option<u64> {
        (self.hearing_gone.is_empty() && self.hearing.values().all(|(_, on)| *on)).then_some(self.listening_generation)
    }

    /// The person's earlier Escape or Stop covers `session` (its tree,
    /// `root`).
    fn taken_back(&self, session: &SessionId, root: &SessionId) -> bool {
        self.taken_back.contains(root) || self.taken_back.contains(session)
    }

    /// The root `session` is pinned to, else `named` (a first
    /// registration); `None` = none named, or another than the pin.
    fn root_of(&self, session: &SessionId, named: Option<&SessionId>) -> Option<SessionId> {
        match (self.roots.get(session), named) {
            (Some(pinned), Some(named)) if pinned != named => None,
            (Some(pinned), _) => Some(pinned.clone()),
            (None, named) => named.cloned(),
        }
    }
}

impl Ede {
    /// #EDE-327: may connection `conn`'s app use the person's screen with
    /// `permission` for `session` (its tree: `root`, or the root pinned
    /// for it) now? One chain, in this order: the connection's peer (its
    /// process, never a value the app sends; none = `not_allowed`), the
    /// lock, the root (none known, or another than the pin = `bad_root`:
    /// fail closed, never keyed by the session's own id), Agent space only
    /// (unsaid on this connection = `unstated`), the person's take-back of
    /// the tree, then [`crate::consent::Gate::holds`]. Never asks.
    pub fn screen_use_verdict(&self, conn: u64, session: &SessionId, root: Option<&SessionId>, permission: Permission) -> Result<(), &'static str> {
        let Some((pid, start)) = self.ipc.conn_peer(conn).map(|p| (p.pid, p.start)) else {
            return Err(screen_run::NOT_ALLOWED);
        };
        if self.is_locked() {
            return Err(screen_run::LOCKED);
        }
        let Some(root) = self.screen_run.root_of(session, root) else {
            return Err(screen_run::BAD_ROOT);
        };
        if !self.screen_run.stated.contains(&conn) {
            return Err(screen_run::UNSTATED);
        }
        if self.screen_run.space_only {
            return Err(screen_run::SPACE_ONLY);
        }
        // #EDE-327 (piece B): a Stop is kept by the grants service per root
        // for the login, so it outlives a compositor restart.
        let held = ede_grants::Root::new(root.as_str()).is_ok_and(|r| self.ipc.consent.grants.held(&r, permission));
        if held || self.screen_run.taken_back(session, &root) {
            return Err(screen_run::TAKEN_BACK);
        }
        if !self.ipc.consent.holds(pid, start, permission) && !self.held_for_tests(pid, start, permission) {
            // #EDE-327 (piece B): taken back in Settings, said so.
            let withdrawn = self.ipc.consent.app_of(pid, start).is_some_and(|app| self.ipc.consent.grants.state(&app, permission) == Some(ede_grants::State::Withdrawn));
            return Err(if withdrawn { screen_run::WITHDRAWN } else { screen_run::NOT_ALLOWED });
        }
        Ok(())
    }

    /// #EDE-327 (piece B): [`ede_protocol::Request::ScreenRunHolds`] on
    /// connection `conn`: [`Ede::screen_use_verdict`] for run `session` of
    /// tree `root` (computer use only for a registered run); the app's own
    /// capturer ([`ede_protocol::CAPTURER`] as both) is no chat: held while
    /// any chat of this login is. Never asks.
    pub fn screen_run_holds(&self, conn: u64, session: &SessionId, root: &SessionId, permission: Permission) -> ede_protocol::RunHolds {
        use ede_protocol::HoldReason;
        // A registration counts for the process that made it, on any of its
        // connections (the app checks on a fresh one).
        let peer = |c: u64| self.ipc.conn_peer(c).map(|p| (p.pid, p.start));
        let same_process = |a: u64, b: u64| a == b || matches!((peer(a), peer(b)), (Some(x), Some(y)) if x == y);
        // The app's own capturer: the two reads only (the reader).
        let capturer = session.as_str() == ede_protocol::CAPTURER && root.as_str() == ede_protocol::CAPTURER && permission != Permission::ComputerUse;
        let verdict = if capturer {
            match self.ipc.conn_peer(conn).map(|p| (p.pid, p.start)) {
                None => Err(screen_run::NOT_ALLOWED),
                Some(_) if self.is_locked() => Err(screen_run::LOCKED),
                // Agent space only: nothing kept, nothing read.
                Some(_) if self.screen_run.space_only => Err(screen_run::SPACE_ONLY),
                Some(_) if self.ipc.consent.grants.any_held(permission) => Err(screen_run::TAKEN_BACK),
                Some((pid, start)) if self.ipc.consent.holds(pid, start, permission) || self.held_for_tests(pid, start, permission) => Ok(()),
                Some(_) => Err(screen_run::NOT_ALLOWED),
            }
        } else if permission == Permission::ComputerUse && !self.screen_run.registered.iter().any(|y| &y.session == session && same_process(y.conn, conn)) {
            Err(screen_run::NOT_ALLOWED)
        } else {
            self.screen_use_verdict(conn, session, Some(root), permission)
        };
        // #459: a voice check carries the listening generation.
        let listening = match permission {
            Permission::VoiceScreenRead => self.screen_run.listening(),
            _ => None,
        };
        let verdict = verdict.and_then(|()| match permission == Permission::VoiceScreenRead && listening.is_none() {
            true => Err(screen_run::NOT_LISTENING),
            false => Ok(()),
        });
        let reason = match verdict {
            Ok(()) => HoldReason::Allowed,
            Err(screen_run::WITHDRAWN) => HoldReason::Withdrawn,
            Err(screen_run::LOCKED) => HoldReason::Locked,
            Err(screen_run::SPACE_ONLY) => HoldReason::SpaceOnly,
            Err(screen_run::TAKEN_BACK) => HoldReason::TakenBack,
            Err(screen_run::BAD_ROOT) => HoldReason::BadRoot,
            Err(screen_run::UNSTATED) => HoldReason::Unstated,
            Err(screen_run::NOT_LISTENING) => HoldReason::NotListening,
            Err(_) => HoldReason::NotAllowed,
        };
        ede_protocol::RunHolds { allowed: reason == HoldReason::Allowed, reason, listening }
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
    pub(crate) fn register_screen_run(&mut self, conn: u64, session: SessionId, run: RunId, root: Option<SessionId>, permission: Option<Permission>, spoken: bool) -> screen_run::Answer {
        let app = self.screen_run_app(conn);
        let root_said = root.as_ref().map(|r| r.as_str().to_string()).unwrap_or_else(|| "none".into());
        let permission = permission.unwrap_or(Permission::ComputerUse);
        let verdict = if permission == Permission::ScreenMemoryRead {
            // Screen memory reads its store, never the live screen.
            Err(screen_run::NOT_REGISTRABLE)
        } else if session.as_str() == ede_protocol::CAPTURER || root.as_ref().is_some_and(|r| r.as_str() == ede_protocol::CAPTURER) {
            // The reader: the app's own capturer is no chat and no run.
            Err(screen_run::BAD_ROOT)
        } else if self.screen_run.registered.iter().any(|y| y.session == session && y.permission != permission) {
            // A run's permission is fixed: a seeing run never becomes a
            // controlling one (nor back) without ending first.
            Err(screen_run::OTHER_PERMISSION)
        } else {
            // A registration names its root: never keyed by the session's own id.
            match root.as_ref() {
                None => Err(screen_run::BAD_ROOT),
                Some(root) => self.screen_use_verdict(conn, &session, Some(root), permission),
            }
        }
        // #459 (Voice listening): a turn the person spoke, or a voice run,
        // only while every declared hearing app listens.
        .and_then(|()| match (permission == Permission::VoiceScreenRead || spoken) && self.screen_run.listening().is_none() {
            true => Err(screen_run::NOT_LISTENING),
            false => Ok(()),
        });
        if let Err(reason) = verdict {
            tracing::info!(session = %session, run = %run.as_str(), root = %root_said, app = %app, permission = ?permission, reason, "a run's registration for the person's screen was refused");
            return screen_run::Answer::no(reason);
        }
        // #EDE-340: a voice run's accepted registration is its chat's read
        // for the tray (its run row while registered, "Read your screen at"
        // after); a bare `voiceScreenRead` check never is.
        let voice_read = root.clone().filter(|_| permission == Permission::VoiceScreenRead);
        if let Some(root) = root {
            if self.screen_run.roots.insert(session.clone(), root.clone()).is_none() {
                tracing::info!(session = %session, root = %root, app = %app, "a session's root is pinned");
            }
        }
        if let Some(same) = self.screen_run.registered.iter_mut().find(|y| y.session == session && y.run == run && y.permission == Permission::ComputerUse) {
            // Registered already; a spoken turn's registration stays marked.
            same.spoken |= spoken;
            self.screen_runs_changed();
            return screen_run::Answer::yes();
        }
        // Another run of the session: its registration and grants end here.
        if self.screen_run.registered.iter().any(|y| y.session == session) {
            self.end_screen_run(&session, "another run of the session registered");
        }
        tracing::info!(session = %session, run = %run.as_str(), app = %app, permission = ?permission, spoken, "a run registered for the person's screen");
        self.screen_run.registered.push(Registration { session, run, conn, app, permission, spoken });
        match voice_read {
            Some(root) => self.screen_read_seen(&root, Permission::VoiceScreenRead),
            None => self.screen_runs_changed(),
        }
        screen_run::Answer::yes()
    }

    /// Tests only (feature `testing`): the harness's process holds the
    /// three permissions (two registrable, and Screen memory's checked
    /// read). Without the feature: never.
    #[cfg(feature = "testing")]
    fn held_for_tests(&self, pid: u32, start: u64, permission: Permission) -> bool {
        matches!(permission, Permission::ComputerUse | Permission::VoiceScreenRead | Permission::ScreenMemoryRead) && self.screen_run.held_for_tests.contains(&(pid, start))
    }

    #[cfg(not(feature = "testing"))]
    fn held_for_tests(&self, _pid: u32, _start: u64, _permission: Permission) -> bool {
        false
    }

    /// `end_screen_run`, the registering connection's end, another run, the
    /// lock: session `session`'s registration ends, and at once its per-run
    /// grants with it.
    pub fn end_screen_run(&mut self, session: &SessionId, why: &str) {
        let ended_runs: Vec<(String, String)> = self.screen_run.registered.iter().filter(|y| &y.session == session).map(|y| (y.run.as_str().to_string(), y.app.clone())).collect();
        self.screen_run.registered.retain(|y| &y.session != session);
        let ended = self.end_run_grants_now(session);
        for (run, app) in &ended_runs {
            tracing::info!(session = %session, run = %run, app = %app, ended, "a run's use of the person's screen ended: {why}");
        }
        if ended_runs.is_empty() && ended > 0 {
            tracing::info!(session = %session, ended, "a session's per-run grants ended: {why}");
        }
        self.screen_runs_changed();
    }

    /// The lock, logout, Agent space only: every registration ends at once.
    pub fn screen_run_end_all(&mut self, why: &str) {
        let sessions: Vec<SessionId> = self.screen_run.registered.iter().map(|y| y.session.clone()).collect();
        for session in sessions {
            self.end_screen_run(&session, why);
        }
    }

    /// `set_space_only {on}` from connection `conn`: on = every
    /// registration ends, and none is made until it is off. The connection
    /// has said it from now on. One writer: the app's daemon (with M6 only
    /// it states it); the value is the compositor's one copy, never merged
    /// from several connections.
    pub(crate) fn set_space_only(&mut self, conn: u64, on: bool) {
        self.screen_run.stated.insert(conn);
        let was = std::mem::replace(&mut self.screen_run.space_only, on);
        if was != on {
            tracing::info!(app = %self.screen_run_app(conn), on, "Agent space only");
        }
        if on {
            self.screen_run_end_all("Agent space only");
        }
    }

    /// The person took the screen back from `session` (Escape, Stop on
    /// any row): its whole tree (its pinned root, every session pinned to
    /// it, and the session itself) is refused from now on, and every
    /// registration in it ends. Nothing here undoes it.
    pub fn screen_run_taken_back(&mut self, session: &SessionId, why: &str) {
        let root = self.screen_run.roots.get(session).cloned().unwrap_or_else(|| session.clone());
        let tree: Vec<SessionId> = self.screen_run.roots.iter().filter(|(_, r)| **r == root).map(|(s, _)| s.clone()).chain([session.clone(), root.clone()]).collect();
        for s in &tree {
            let (run, app) = match self.screen_run.registered.iter().find(|y| &y.session == s) {
                Some(y) => (y.run.as_str().to_string(), y.app.clone()),
                None => ("none".to_string(), "none registered".to_string()),
            };
            tracing::info!(session = %s, root = %root, stopped = %session, run = %run, app = %app, "the person took their screen back: {why}");
        }
        // #EDE-327 (piece B, Danny's Stop decision b): the Stop is a hold
        // on this chat's root, kept by the grants service for the login, so
        // it outlives the app's connection and a compositor restart.
        // Another chat, of this app or another, keeps the screen.
        if let Ok(held) = ede_grants::Root::new(root.as_str()) {
            for permission in [Permission::ComputerUse, Permission::ScreenMemoryRead, Permission::VoiceScreenRead] {
                self.ipc.consent.grants.hold(&held, permission, true);
                if self.ipc.consent.grants.service {
                    self.ipc.consent.outbox.push(ede_grants::wire::Request::Hold { scope: ede_grants::holds::Scope::Root(held.clone()), permission: crate::grants::to_grants(permission) });
                }
            }
            self.grants_flush();
        }
        self.screen_run.taken_back.insert(root);
        self.screen_run.taken_back.insert(session.clone());
        for s in tree {
            self.end_screen_run(&s, why);
        }
    }

    /// #459 (Voice listening): connection `conn` says whether its hearing
    /// app listens. `true` only from the signed app (examined, checked
    /// again now; a peer never examined is refused); `false` from any
    /// process outside an agent space (Mute never fails). The login's
    /// generation after it, or why not.
    pub(crate) fn set_voice_listening(&mut self, conn: u64, listening: bool) -> Result<u64, &'static str> {
        let Some((pid, start, exe)) = self.ipc.conn_peer(conn).map(|p| (p.pid, p.start, p.exe_path())) else {
            return Err("a connection with no process the compositor read");
        };
        if self.space_of_process(pid).is_some() {
            return Err("an agent space never says whether the person's app listens");
        }
        let app = self.hearing_app(pid, start, exe);
        if listening && app.is_none() {
            return Err("only the signed Exponential app says it listens");
        }
        // The app says its state again every few seconds (that is how it
        // notices a restart): the same state on the same connection is no
        // event. Only a change, the connection's end and the lock are.
        let mut changed = true;
        let app_said = app.is_some();
        if let Some(identity) = app {
            // Any signed app's say clears every gone one: an upgraded app's
            // old executable reads "… (deleted)" and never matches again.
            let gone = !self.screen_run.hearing_gone.is_empty();
            self.screen_run.hearing_gone.clear();
            let was = self.screen_run.hearing.insert(conn, (identity.clone(), listening)).map(|(_, on)| on);
            changed = was != Some(listening) || gone;
            if changed {
                tracing::info!(app = %identity, listening, "Voice listening");
            }
        }
        if !listening && changed {
            let why = format!("Voice listening off ({})", self.screen_run_app(conn));
            self.voice_closing_from(&why, app_said);
        }
        Ok(self.screen_run.listening_generation)
    }

    /// The signed app's identity (its executable) if `(pid, start)` is it,
    /// after [`crate::consent::Gate::recheck`] (`screen_withdrawn`'s
    /// predicate); a peer the compositor never examined is not.
    fn hearing_app(&mut self, pid: u32, start: u64, exe: Option<std::path::PathBuf>) -> Option<String> {
        // Safety: getuid has no preconditions; the person's processes are the compositor's user's.
        let uid = unsafe { libc::getuid() };
        let signed = self.ipc.consent.recheck(pid, start, uid).is_ok() && matches!(self.ipc.consent.examined(pid, start), Some(crate::consent::Examined::SignedApp));
        (signed || self.app_for_tests(pid, start)).then(|| exe.map(|p| p.display().to_string()).unwrap_or_else(|| format!("pid {pid}")))
    }

    #[cfg(feature = "testing")]
    fn app_for_tests(&self, pid: u32, start: u64) -> bool {
        self.screen_run.held_for_tests.contains(&(pid, start))
    }

    #[cfg(not(feature = "testing"))]
    fn app_for_tests(&self, _pid: u32, _start: u64) -> bool {
        false
    }

    /// #459: a closing event: the generation moves on (a running spoken
    /// turn is over for good, whatever is said later), and every voice
    /// registration and every spoken one ends at once, take-back style
    /// (held input released in the same call).
    pub(crate) fn voice_closing(&mut self, why: &str) {
        self.voice_closing_from(why, true);
    }

    /// [`Ede::voice_closing`]; `logged` = false for a process that is no
    /// hearing app: its line at most once a second (a loop cannot flood
    /// the journal), with how many it stood for. The effect is never bounded.
    fn voice_closing_from(&mut self, why: &str, logged: bool) {
        self.screen_run.listening_generation += 1;
        let sessions: Vec<SessionId> = self.screen_run.registered.iter().filter(|y| y.spoken || y.permission == Permission::VoiceScreenRead).map(|y| y.session.clone()).collect();
        let now = std::time::Instant::now();
        let (last, quiet) = &mut self.screen_run.closing_log;
        if logged || last.is_none_or(|at| now.duration_since(at) >= std::time::Duration::from_secs(1)) {
            tracing::info!(generation = self.screen_run.listening_generation, ended = sessions.len(), unlogged = *quiet, "a spoken turn's closing event: {why}");
            if !logged {
                (*last, *quiet) = (Some(now), 0);
            }
        } else {
            *quiet += 1;
        }
        for session in sessions {
            self.end_screen_run(&session, why);
        }
    }

    /// #459: the lock: every declared hearing app counts as not listening
    /// until it says so again, and the generation moves on.
    pub(crate) fn voice_listening_lock(&mut self) {
        for (_, on) in self.screen_run.hearing.values_mut() {
            *on = false;
        }
        self.voice_closing("the lock");
    }

    /// Connection `id` dropped: its registrations end.
    pub(crate) fn screen_run_conn_dropped(&mut self, id: u64) {
        self.screen_run.stated.remove(&id);
        // #459: a hearing app gone is not listening (never toward listening).
        if let Some((identity, _)) = self.screen_run.hearing.remove(&id) {
            self.screen_run.hearing_gone.insert(identity);
            self.voice_closing("the hearing app's connection ended");
        }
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

    /// May run `run` of `session` see the person's desk (any registration)?
    pub(crate) fn screen_run_sees(&self, session: &SessionId, run: Option<&RunId>) -> bool {
        self.screen_run.sees(session, run)
    }

    /// #459 (voice): run `run` of `session` only sees: its grants hold
    /// capture and nothing else.
    pub(crate) fn screen_run_only_sees(&self, session: &SessionId, run: Option<&RunId>) -> bool {
        self.screen_run.permission_of(session, run) == Some(Permission::VoiceScreenRead)
    }

    /// #EDE-340: the screen permissions in force, for the computer-use
    /// tray: one row per (pinned root, permission) of the registrations, in
    /// the order they were made. No end time: a registration has none.
    pub fn screen_run_infos(&self) -> Vec<ScreenRunInfo> {
        let mut rows: Vec<ScreenRunInfo> = Vec::new();
        for y in &self.screen_run.registered {
            let root = self.screen_run.roots.get(&y.session).cloned().unwrap_or_else(|| y.session.clone());
            match rows.iter_mut().find(|r| r.session == root && r.permission == y.permission) {
                Some(row) => row.spoken |= y.spoken,
                None => rows.push(ScreenRunInfo { session: root, permission: y.permission, spoken: y.spoken }),
            }
        }
        // A root's rows stay together in first-seen order, computerUse
        // first: the tray shows a root's first row ("Screen allowed").
        let order: Vec<SessionId> = rows.iter().fold(Vec::new(), |mut o, r| { if !o.contains(&r.session) { o.push(r.session.clone()) } o });
        rows.sort_by_key(|r| (order.iter().position(|s| s == &r.session), r.permission != Permission::ComputerUse));
        rows
    }

    /// #EDE-340: the compositor knows `session` as a pinned root or a
    /// registered or pinned session (a row's Stop names one).
    pub(crate) fn screen_run_known(&self, session: &SessionId) -> bool {
        self.screen_run.roots.iter().any(|(s, r)| s == session || r == session) || self.screen_run.registered.iter().any(|y| &y.session == session) || self.screen_read_known(session)
    }

    /// #EDE-340: tells the shell when the rows changed (no data: it reads
    /// them, `list_screen_runs`).
    pub(crate) fn screen_runs_changed(&mut self) {
        let now = self.screen_rows();
        if now != self.screen_run.told {
            self.screen_run.told = now;
            // A stopped chat's Allow again (drawn here) comes or goes with
            // it, and one that comes stands anew from now.
            self.render_hint = true;
            self.allow_again_steady(std::time::Instant::now());
            self.emit_to_shell(ede_protocol::events::SCREEN_RUNS, serde_json::Value::Null);
        }
    }
}
