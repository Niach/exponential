//! #EDE-322: consent and the share chooser on the secret prompts'
//! mechanism ([`crate::secret`], #EDE-316). One rule for every sealed
//! surface: it is sealed only because the compositor made its Wayland
//! client for a process it started itself ([`crate::helpers::Kind::Sealed`],
//! [`crate::sealed::origin_of`]), never because of which executable runs.
//!
//! - **Who asks.** `open_sealed_prompt` ([`Ede::open_sealed_prompt`]):
//!   consent for a root principal holding the shell's grant (the shell's
//!   `shell_edit`); the share chooser for the portal the compositor started
//!   (its helper grant), the portal its unit started (`ede-portal`, while
//!   the compositor starts no helpers) and root. The compositor's own
//!   consent (the root token's gate, [`crate::consent`]) asks through
//!   [`Ede::start_sealed_prompt`] directly. A computer-use principal, a
//!   space, any other grant: `forbidden`.
//! - **The prompt is the compositor's child**, started as the secret prompt
//!   is: `exponential-sealed consent|share`, the helpers' pinned
//!   environment, a channel of its own at fd 3 (a bound grant holding
//!   nothing) and a Wayland connection it made at fd 4.
//! - **The request and the answer go over one socket pair**: the asker's
//!   end with the reply, the prompt's end once to `take_sealed_request` on
//!   the prompt's own channel ([`Ede::take_sealed_request`]). A copy of the
//!   binary started any other way gets `forbidden` there and shows nothing.
//! - A few at a time ([`MAX_OPEN`]), none opened by an asker while the
//!   session is locked.

use std::{
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::Child,
};

use ede_protocol::{
    prompt::{SealedPrompt, PROMPT_SESSION},
    ErrorCode, Failure, Token,
};
use smithay::reexports::wayland_server::Client;

use crate::{
    consent::Principal,
    helpers::{Channel, Kind},
    state::{ClientState, Ede},
};

/// The prompts open at once, at most (an asker's flood waits).
pub const MAX_OPEN: usize = 4;

/// The portal's helper name ([`crate::helpers::session_specs`]).
pub const PORTAL: &str = "xdg-desktop-portal-exponential";

/// A prompt process the compositor started with a channel and a sealed
/// Wayland client of its own: the secret prompt's and these.
#[derive(Debug)]
pub struct Started {
    pub child: Child,
    /// Its channel's connection.
    pub conn: u64,
    pub grant: Option<Token>,
    pub client: Client,
}

/// A consent or share prompt the compositor runs.
#[derive(Debug)]
pub struct OpenPrompt {
    pub prompt: SealedPrompt,
    pub child: Option<Child>,
    pub conn: u64,
    grant: Option<Token>,
    /// The prompt's end of the socket pair, until it takes it.
    request: Option<OwnedFd>,
    client: Option<Client>,
}

impl Drop for OpenPrompt {
    /// The prompt never outlives the compositor's record of it.
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[derive(Debug, Default)]
pub struct Prompts {
    pub open: Vec<OpenPrompt>,
    /// A test's `exponential-sealed` instead of the installed one (the
    /// mode is appended); only code inside this process sets it.
    pub binary: Option<String>,
}

fn fail(code: ErrorCode, message: &str) -> Failure {
    Failure::new(code, message)
}

impl Ede {
    /// Starts `argv` as a sealed prompt: a channel for `session` holding
    /// nothing, a Wayland client of [`Kind::Sealed`], the helpers' pinned
    /// environment. The secret prompt and these start here.
    pub(crate) fn spawn_sealed_prompt(&mut self, session: &str, argv: &[String]) -> Result<Started, Failure> {
        let channel = Channel::Child { session: session.into(), capabilities: vec![] };
        let (conn, channel_fd, grant) = self.ipc_helper_channel(&channel).ok_or_else(|| fail(ErrorCode::Internal, "no channel for the prompt"))?;
        let Some((client, wayland_fd)) = self.helper_wayland_client(Kind::Sealed) else {
            self.ipc_end_channel(conn, grant.as_ref());
            return Err(fail(ErrorCode::Internal, "no Wayland connection for the prompt"));
        };
        let started = match self.helper_command(session, argv, &[], None) {
            Some(mut command) => {
                // Review S8: an allow list, not the helpers' deny list; the
                // session bus for the read-only accessibility tree.
                command.env_clear().envs(self.sealed_env_for(&crate::helpers::SEALED_A11Y));
                ede_protocol::process::hand_over(&mut command, Some(channel_fd), Some(wayland_fd)).and_then(|()| command.spawn())
            }
            None => Err(std::io::Error::other("no prompt to start")),
        };
        match started {
            Ok(child) => {
                if let Some(state) = client.get_data::<ClientState>() {
                    state.helper_pid.store(child.id(), std::sync::atomic::Ordering::Relaxed);
                }
                Ok(Started { child, conn, grant, client })
            }
            Err(e) => {
                self.display_handle.backend_handle().kill_client(client.id(), smithay::reexports::wayland_server::backend::DisconnectReason::ConnectionClosed);
                self.ipc_end_channel(conn, grant.as_ref());
                tracing::error!("a sealed prompt could not start: {}: {e}", argv.first().map(String::as_str).unwrap_or("?"));
                Err(fail(ErrorCode::Unavailable, "the sealed prompt could not start"))
            }
        }
    }

    /// A prompt's channel, grant and Wayland client go (it ended).
    pub(crate) fn end_sealed_prompt(&mut self, conn: u64, grant: Option<&Token>, client: Option<Client>) {
        if let Some(client) = client {
            self.display_handle.backend_handle().kill_client(client.id(), smithay::reexports::wayland_server::backend::DisconnectReason::ConnectionClosed);
        }
        self.ipc_end_channel(conn, grant);
    }

    /// Connection `conn`, holding `grant` as `principal`, may raise `prompt`.
    pub fn may_raise(&self, prompt: SealedPrompt, principal: Principal, grant: &ede_protocol::Grant) -> bool {
        let root = principal == Principal::Root && grant.session_id.as_str() == crate::ipc::ROOT_SESSION;
        match prompt {
            SealedPrompt::Consent => root,
            SealedPrompt::Share => {
                let portal = self.helpers.running.iter().any(|r| r.spec.name == PORTAL && r.child.is_some() && r.grant.as_ref() == Some(&grant.token));
                // The portal its unit started mints `ede-portal` from the
                // root token (only while the compositor starts no helpers).
                root || portal || (!self.helpers.on && grant.session_id.as_str() == "ede-portal")
            }
        }
    }

    /// `open_sealed_prompt` from an asker allowed to ([`Ede::may_raise`],
    /// checked by the caller): the asker's end.
    pub fn open_sealed_prompt(&mut self, prompt: SealedPrompt) -> Result<OwnedFd, Failure> {
        if self.is_locked() {
            return Err(fail(ErrorCode::Unavailable, "the session is locked"));
        }
        self.start_sealed_prompt(prompt)
    }

    /// Starts `exponential-sealed <prompt>` for an asker: the asker's end
    /// of its socket pair. The compositor's own consent asks here too.
    pub(crate) fn start_sealed_prompt(&mut self, prompt: SealedPrompt) -> Result<OwnedFd, Failure> {
        self.sealed_prompts_tick();
        if self.prompts.open.len() >= MAX_OPEN {
            return Err(fail(ErrorCode::Conflict, "too many sealed prompts are open"));
        }
        let (asker, theirs) = UnixStream::pair().map_err(|e| fail(ErrorCode::Internal, &e.to_string()))?;
        // Review S7: an absolute path only, never `PATH`.
        let Some(binary) = self.prompts.binary.clone().or_else(crate::sealed::sealed_binary) else {
            return Err(fail(ErrorCode::Unavailable, "no sealed prompt is installed next to the compositor or in /usr/bin"));
        };
        let started = self.spawn_sealed_prompt(PROMPT_SESSION, &[binary, prompt.mode().into()])?;
        tracing::info!(pid = started.child.id(), ?prompt, "a sealed prompt asks the person");
        self.prompts.open.push(OpenPrompt { prompt, child: Some(started.child), conn: started.conn, grant: started.grant, request: Some(theirs.into()), client: Some(started.client) });
        Ok(asker.into())
    }

    /// `take_sealed_request` on connection `conn`: the prompt's end, once,
    /// to the prompt's own channel.
    pub fn take_sealed_request(&mut self, conn: u64) -> Result<(SealedPrompt, OwnedFd), Failure> {
        let Some(open) = self.prompts.open.iter_mut().find(|o| o.conn == conn) else {
            tracing::warn!(conn, "take_sealed_request from a connection that is no sealed prompt's");
            return Err(fail(ErrorCode::Forbidden, "only a sealed prompt the compositor started takes its request"));
        };
        let fd = open.request.take().ok_or_else(|| fail(ErrorCode::Forbidden, "the request was taken already"))?;
        Ok((open.prompt, fd))
    }

    /// Once a second, and before a new one opens: a prompt that ended goes,
    /// with its channel, its grant and its Wayland client.
    pub fn sealed_prompts_tick(&mut self) {
        let mut i = 0;
        while i < self.prompts.open.len() {
            let ended = self.prompts.open[i].child.as_mut().is_none_or(|c| !matches!(c.try_wait(), Ok(None)));
            if !ended {
                i += 1;
                continue;
            }
            let mut open = self.prompts.open.remove(i);
            if let Some(status) = open.child.as_mut().and_then(|c| c.try_wait().ok().flatten()) {
                tracing::info!(%status, prompt = ?open.prompt, "a sealed prompt ended");
            }
            open.child = None;
            let (client, grant) = (open.client.take(), open.grant.take());
            self.end_sealed_prompt(open.conn, grant.as_ref(), client);
        }
    }

    /// #EDE-323: the sealed prompt that is up, by what answers it: a press
    /// alone (consent, the share chooser, the secret approval) wins over a
    /// typed secret (the lock, polkit, the secret password prompt).
    pub fn sealed_prompt_kind(&self) -> Option<crate::virtual_input::Prompt> {
        use crate::virtual_input::Prompt;
        let secret = self.secret.open.as_ref().map(|o| o.kind);
        if !self.prompts.open.is_empty() || secret == Some(ede_protocol::secret::PromptKind::Approve) {
            return Some(Prompt::Press);
        }
        self.sealed_prompt_up().then_some(Prompt::Typed)
    }

    /// #EDE-322: a sealed prompt is up, any of them: the lock screen (ours,
    /// sealed), a secret prompt, consent or the share chooser, or a sealed
    /// surface on an output (the polkit prompt). Only the person's own
    /// hands reach the desk then: the bindings path is refused.
    pub fn sealed_prompt_up(&self) -> bool {
        matches!(self.lock, crate::lock::LockState::Sealed(_))
            || self.secret_prompt_up()
            || !self.prompts.open.is_empty()
            || self.desk.space.outputs().any(|o| {
                let map = smithay::desktop::layer_map_for_output(o);
                let sealed = map.layers().any(|l| crate::sealed::layer_origin(l).sealed);
                sealed
            })
    }
}
