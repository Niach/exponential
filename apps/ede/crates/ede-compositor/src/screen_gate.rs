//! #EXP-2898 (#EDE-327): Exponential and the person's screen, in one place.
//!
//! - **Is this Exponential?** A program named as the app or the CLI
//!   ([`crate::consent::ASKING_NAMES`]) whose executable is a root-owned
//!   install ([`installed_by_root`]) or a signed release file
//!   ([`crate::signed::check`]: the AppImage's binaries list, the CLI's kept
//!   release checksums). It says hello as the computer-use principal with
//!   no question. Any other program of those names is asked at its hello,
//!   per login, as before ([`crate::consent`]): a foreign file at the CLI's
//!   path is asked about.
//! - **The person's one answer.** "Allow Exponential to use your screen?"
//!   is asked once for the app and the CLI together, at the first grant a
//!   chat mints for the person's screen ([`Ede::mint_for_run`]: a mint with
//!   a `run_id` and `input:person`). The answer is kept in a file the
//!   compositor owns ([`path`]), across restarts, logins and updates;
//!   Settings › Computer use shows it and switches it (off takes the screen
//!   back from every chat at once). Agent spaces need no answer.
//! - **The chats on the screen.** Every such grant is a chat's: the tray
//!   lists those chats ([`Ede::screen_runs`]) and its Stop ends one chat's
//!   grants and refuses it new ones until logout.
//!
//! The file is the person's own (any program of theirs could write it, as
//! it could already drive the app): we trust the person's programs.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use ede_protocol::{Capability, ErrorCode, Failure, Request, ScreenPermission, ScreenRunInfo, SessionId};

use crate::consent::Key;
use crate::state::Ede;

/// The one question.
pub const TITLE: &str = "Allow Exponential to use your screen?";
pub const BODY: &str = "The Exponential app and CLI want to see your screen and control it when an agent works on it. You are asked once; Settings › Computer use changes it.";

/// What a chat is told when the answer is no.
pub const NOT_ALLOWED: &str = "the person has not allowed Exponential to use their screen (Settings › Computer use on this desktop)";
/// What a chat is told after the tray's Stop (the app reads "stopped by user").
pub const STOPPED: &str = "stopped by user: the person took their screen back from this chat in the computer-use tray, until they log out";

/// The executable is a root-owned install (a package's `/usr/bin/..`):
/// nobody but root could have put it there.
pub fn installed_by_root(peer: &crate::peer::Peer) -> bool {
    peer.exe.as_ref().is_some_and(|exe| crate::peer::root_owned(&exe.path) == Some((exe.dev, exe.ino)))
}

#[derive(Debug, Default)]
pub struct ScreenGate {
    /// The answer's file; `None` = kept in memory only (tests).
    pub path: Option<PathBuf>,
    /// The person's answer; `None` = never asked.
    pub allowed: Option<bool>,
    /// The chats the tray's Stop took the screen from, until logout.
    pub stopped: HashSet<SessionId>,
    /// Each chat's name, from its mints.
    labels: HashMap<SessionId, String>,
    /// The mints waiting for the answer: connection, call, request.
    waiting: Vec<(u64, u64, Request)>,
    /// What the shell was last told.
    told: (Vec<ScreenRunInfo>, Option<bool>),
}

impl ScreenGate {
    /// The answer kept at `path` (none, or unreadable: never asked).
    pub fn load(path: Option<PathBuf>) -> ScreenGate {
        let allowed = path.as_deref().and_then(|p| ScreenPermission::read(p).allowed);
        ScreenGate { path, allowed, ..Default::default() }
    }

    fn store(&mut self, allowed: bool) {
        self.allowed = Some(allowed);
        let Some(path) = self.path.clone() else { return };
        if let Err(e) = write(&path, allowed) {
            tracing::warn!("{}: the screen answer was not kept: {e}", path.display());
        }
    }

    /// Chat `session` may hold a grant on the person's screen now.
    pub fn holds(&self, session: &SessionId) -> bool {
        self.allowed == Some(true) && !self.stopped.contains(session)
    }
}

fn write(path: &Path, allowed: bool) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let tmp = path.with_extension("json.tmp");
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    std::io::Write::write_all(&mut file, &serde_json::to_vec(&ScreenPermission { allowed: Some(allowed) }).unwrap_or_default())?;
    file.sync_all()?;
    std::fs::rename(tmp, path)
}

/// What [`Ede::mint_for_run`] decided.
pub enum Gate {
    /// Mint it.
    Go,
    /// The reply comes with the person's answer.
    Later,
}

impl Ede {
    /// `mint_grant` with a `run_id` and `input:person` (connection `conn`,
    /// call `call`): a chat's grant on the person's screen. Refused after
    /// the tray's Stop or a no; registered under a yes; else the person is
    /// asked once and the mint waits for it.
    pub(crate) fn mint_for_run(&mut self, conn: u64, call: u64, request: &Request) -> Result<Gate, Failure> {
        let Request::MintGrant { session_id, label, .. } = request else { return Ok(Gate::Go) };
        if self.screen_gate.stopped.contains(session_id) {
            return Err(Failure::new(ErrorCode::Forbidden, STOPPED));
        }
        // The root token's gate off (a test's compositor, root's policy
        // file): nothing is asked, as at a hello.
        if !self.ipc.consent.on {
            return Ok(Gate::Go);
        }
        match self.screen_gate.allowed {
            Some(true) => {
                if let Some(label) = label.as_ref().filter(|l| !l.is_empty()) {
                    self.screen_gate.labels.insert(session_id.clone(), label.clone());
                }
                Ok(Gate::Go)
            }
            Some(false) => Err(Failure::new(ErrorCode::Forbidden, NOT_ALLOWED)),
            None => {
                self.screen_gate.waiting.push((conn, call, request.clone()));
                self.consent_ask_screen(conn, call);
                Ok(Gate::Later)
            }
        }
    }

    /// The person answered the one question (`None` = no answer could be
    /// had: nothing is kept): the waiting mints go on or are refused.
    pub(crate) fn screen_answered(&mut self, allowed: Option<bool>) {
        if let Some(allowed) = allowed {
            tracing::info!(allowed, "the person answered Exponential's screen question");
            self.screen_gate.store(allowed);
        }
        for (conn, call, request) in std::mem::take(&mut self.screen_gate.waiting) {
            let reply = match allowed {
                Some(true) => match self.ipc_call(conn, call, request) {
                    Ok(Some(reply)) => Ok(reply),
                    Ok(None) => continue,
                    Err(f) => Err(f),
                },
                Some(false) => Err(Failure::new(ErrorCode::Forbidden, NOT_ALLOWED)),
                None => Err(Failure::new(ErrorCode::Unavailable, "the person could not be asked for their screen")),
            };
            self.ipc_reply_later_with(conn, call, reply);
        }
        self.screen_runs_changed();
    }

    /// Settings › Computer use: the answer read, or switched. Off takes the
    /// screen back from every chat at once.
    pub fn screen_permission(&mut self, allowed: Option<bool>) -> ScreenPermission {
        if let Some(allowed) = allowed {
            self.screen_gate.store(allowed);
            if !allowed {
                for info in self.screen_runs() {
                    self.ipc.end_run_grants_of(&info.session);
                }
            }
            self.screen_runs_changed();
        }
        ScreenPermission { allowed: self.screen_gate.allowed }
    }

    /// The tray's Stop: chat `session` gets none of the person's screen
    /// until logout.
    pub fn stop_screen_run(&mut self, session: &SessionId) {
        self.screen_gate.stopped.insert(session.clone());
        let ended = self.ipc.end_run_grants_of(session);
        tracing::info!(session = %session, ended, "the person took their screen back from a chat");
        self.screen_runs_changed();
    }

    /// Chat `session`'s grant (minted for run `run`) may use the person's
    /// screen now.
    pub(crate) fn screen_gate_allows(&self, session: &SessionId, run: Option<&ede_protocol::RunId>) -> bool {
        run.is_some() && self.screen_gate.holds(session)
    }

    /// What a grant that may not use the person's screen is told.
    pub(crate) fn screen_gate_refused(&self, session: &SessionId) -> &'static str {
        if self.screen_gate.stopped.contains(session) {
            STOPPED
        } else if self.screen_gate.allowed == Some(false) {
            NOT_ALLOWED
        } else {
            "only a run's grant uses the person's screen"
        }
    }

    /// The chats holding a live grant on the person's screen, oldest first.
    pub fn screen_runs(&self) -> Vec<ScreenRunInfo> {
        let now = crate::ipc::now_ms();
        let mut out: Vec<ScreenRunInfo> = Vec::new();
        for g in self.ipc.run_grants(now) {
            if !out.iter().any(|i| i.session == g.session_id) {
                let label = self.screen_gate.labels.get(&g.session_id).cloned().unwrap_or_else(|| g.session_id.to_string());
                out.push(ScreenRunInfo { session: g.session_id.clone(), label });
            }
        }
        out
    }

    /// The shell hears when the chats or the answer changed (it reads them
    /// itself); once per change. Also once a second (grants expire).
    pub fn screen_runs_changed(&mut self) {
        let now = (self.screen_runs(), self.screen_gate.allowed);
        if now != self.screen_gate.told {
            let live: HashSet<SessionId> = now.0.iter().map(|i| i.session.clone()).collect();
            self.screen_gate.labels.retain(|s, _| live.contains(s));
            self.screen_gate.told = now;
            self.emit_to_shell(ede_protocol::events::SCREEN_RUNS, serde_json::Value::Null);
        }
    }
}

/// A run's grant on the person's screen: minted with a `run_id` and
/// `input:person`.
pub fn is_run_grant(run_id: Option<&ede_protocol::RunId>, capabilities: &[Capability]) -> bool {
    run_id.is_some() && capabilities.contains(&Capability::InputPerson)
}

/// The question as the consent prompt asks it.
pub fn asking() -> crate::consent::Asking {
    crate::consent::Asking { key: Key::Screen, title: TITLE.into(), body: BODY.into(), grants: crate::consent::Principal::ComputerUse, file: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_is_kept_across_restarts() {
        let dir = std::env::temp_dir().join(format!("ede-screen-gate-{}", std::process::id()));
        let path = dir.join("state/exponential-desktop/screen.json");
        assert_eq!(ScreenGate::load(Some(path.clone())).allowed, None, "never asked");
        ScreenGate::load(Some(path.clone())).store(true);
        assert_eq!(ScreenGate::load(Some(path.clone())).allowed, Some(true));
        ScreenGate::load(Some(path.clone())).store(false);
        assert_eq!(ScreenGate::load(Some(path.clone())).allowed, Some(false));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::write(&path, b"garbage").unwrap();
        assert_eq!(ScreenGate::load(Some(path)).allowed, None, "unreadable = never asked");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stop_holds_per_chat() {
        let mut gate = ScreenGate { allowed: Some(true), ..Default::default() };
        let (a, b) = (SessionId::new("a").unwrap(), SessionId::new("b").unwrap());
        gate.stopped.insert(a.clone());
        assert!(!gate.holds(&a) && gate.holds(&b));
        gate.allowed = Some(false);
        assert!(!gate.holds(&b));
    }
}
