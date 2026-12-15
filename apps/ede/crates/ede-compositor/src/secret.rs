//! #EDE-316: the secret manager's sealed prompts, the compositor's half.
//!
//! Who can make one appear, and who reads its answer:
//!
//! - **Only the asker the compositor started.** `open_secret_prompt` is
//!   answered on one connection: the channel the compositor handed the
//!   helper named [`ede_protocol::secret::ASKER`] at its start (a running
//!   helper's `conn`, [`crate::helpers`]). Not by a grant's session name
//!   (any grant opens a child channel named anything), not by an
//!   executable: by the connection the compositor made. A channel opened
//!   on that channel is another connection, and refused.
//! - **The prompt is the compositor's child.** It starts `exponential-sealed
//!   secret` itself, from an absolute path only (next to the compositor or
//!   `/usr/bin`, never `PATH`: [`crate::sealed::sealed_binary`]), in an
//!   allow-listed environment ([`crate::helpers::sealed_env`]), with a channel of
//!   its own at fd 3 (a bound grant holding nothing) and a Wayland
//!   connection it made at fd 4 ([`Kind::Sealed`]): its layer surfaces are
//!   sealed by construction ([`crate::sealed::origin_of`]), so protected
//!   ([`crate::protected`]).
//! - **The request and the answer never pass the compositor.** It makes a
//!   socket pair: the asker's end goes back with the `open_secret_prompt`
//!   reply, the prompt's end is handed out once, to `take_secret_request`
//!   on the prompt's own channel. `exponential-sealed secret` shows nothing
//!   without it: a copy started by anything else (with no channel, or a
//!   channel of its starter's) gets `forbidden` there and exits.
//! - What a fill types into is named by the compositor, not the asker:
//!   the open prompt alone asks `secret_fill_target` for the space and the
//!   window holding its keyboard ([`Ede::secret_fill_target`]).
//! - One prompt at a time, none while the session is locked.
//! - While one is up, only the person's hands reach the desk: the
//!   bindings path of `input` (the person's own input over ede-protocol,
//!   a root grant's) is refused, and so is every event of a virtual
//!   (uinput) input device ([`virtual_device`], the udev backend).

use std::{
    collections::HashSet,
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::Child,
};

use ede_protocol::{
    secret::{PromptKind, ASKER, PROMPT_SESSION},
    ErrorCode, Failure, Token,
};
use smithay::reexports::wayland_server::Client;

use crate::{
    helpers::{Channel, Kind},
    state::{ClientState, Ede},
};

/// The prompt the compositor runs.
#[derive(Debug)]
pub struct SecretPrompt {
    pub kind: PromptKind,
    pub child: Option<Child>,
    /// Its channel's connection.
    pub conn: u64,
    grant: Option<Token>,
    /// The prompt's end of the socket pair, until it takes it.
    request: Option<OwnedFd>,
    client: Option<Client>,
}

impl Drop for SecretPrompt {
    /// The prompt never outlives the compositor's record of it.
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[derive(Debug, Default)]
pub struct SecretPrompts {
    pub open: Option<SecretPrompt>,
    /// A test's prompt command instead of `exponential-sealed secret`;
    /// only code inside this process sets it.
    pub argv: Option<Vec<String>>,
    /// The libinput devices that are virtual (uinput), by sysname.
    pub virtual_devices: HashSet<String>,
}

/// Whether the input device whose sysfs node is `sys_path` (as
/// `/sys/class/input/<sysname>` links it) is virtual: made through
/// `/dev/uinput` by a process, not a device on a bus.
pub fn virtual_device(sys_path: &std::path::Path) -> bool {
    sys_path.starts_with("/sys/devices/virtual")
}

/// [`virtual_device`] for libinput's `sysname` (`event5`).
pub fn virtual_sysname(sysname: &str) -> bool {
    std::fs::canonicalize(format!("/sys/class/input/{sysname}")).is_ok_and(|p| virtual_device(&p))
}

fn fail(code: ErrorCode, message: &str) -> Failure {
    Failure::new(code, message)
}

impl Ede {
    /// Connection `conn` is the channel of the running asker helper.
    pub fn is_secret_asker(&self, conn: u64) -> bool {
        self.helpers.running.iter().any(|r| r.spec.name == ASKER && r.conn == Some(conn) && r.child.is_some())
    }

    /// A secret prompt is up (started and not ended).
    pub fn secret_prompt_up(&self) -> bool {
        self.secret.open.is_some()
    }

    /// `open_secret_prompt` on connection `conn`: the asker's end.
    pub fn open_secret_prompt(&mut self, conn: u64, kind: PromptKind) -> Result<OwnedFd, Failure> {
        if !self.is_secret_asker(conn) {
            tracing::warn!(conn, "open_secret_prompt from a connection that is not the secrets service's");
            return Err(fail(ErrorCode::Forbidden, "only the secrets service the compositor started raises a secret prompt"));
        }
        self.secret_prompt_tick();
        if self.secret.open.is_some() {
            return Err(fail(ErrorCode::Conflict, "a secret prompt is open"));
        }
        if self.is_locked() {
            return Err(fail(ErrorCode::Unavailable, "the session is locked"));
        }
        let (asker, prompt) = UnixStream::pair().map_err(|e| fail(ErrorCode::Internal, &e.to_string()))?;
        let channel = Channel::Child { session: PROMPT_SESSION.into(), capabilities: vec![] };
        let (channel_conn, channel_fd, grant) = self.ipc_helper_channel(&channel).ok_or_else(|| fail(ErrorCode::Internal, "no channel for the prompt"))?;
        let Some((client, wayland_fd)) = self.helper_wayland_client(Kind::Sealed) else {
            self.ipc_end_channel(channel_conn, grant.as_ref());
            return Err(fail(ErrorCode::Internal, "no Wayland connection for the prompt"));
        };
        // Review S7: an absolute path only, never `PATH`.
        let argv = match self.secret.argv.clone() {
            Some(argv) => argv,
            None => match crate::sealed::sealed_binary() {
                Some(binary) => vec![binary, "secret".into()],
                None => Vec::new(),
            },
        };
        let started = match self.helper_command(PROMPT_SESSION, &argv, &[], None) {
            Some(mut command) => {
                // Review S8: an allow list, not the helpers' deny list.
                let base = self.helpers.base_env.clone().unwrap_or_else(|| std::env::vars_os().collect());
                command.env_clear().envs(crate::helpers::sealed_env(base, self.socket_name.as_deref()));
                ede_protocol::process::hand_over(&mut command, Some(channel_fd), Some(wayland_fd)).and_then(|()| command.spawn())
            }
            None => Err(std::io::Error::other("no sealed prompt is installed next to the compositor or in /usr/bin")),
        };
        match started {
            Ok(child) => {
                if let Some(state) = client.get_data::<ClientState>() {
                    state.helper_pid.store(child.id(), std::sync::atomic::Ordering::Relaxed);
                }
                tracing::info!(pid = child.id(), ?kind, "a secret prompt asks the person");
                self.secret.open = Some(SecretPrompt { kind, child: Some(child), conn: channel_conn, grant, request: Some(prompt.into()), client: Some(client) });
                Ok(asker.into())
            }
            Err(e) => {
                self.display_handle.backend_handle().kill_client(client.id(), smithay::reexports::wayland_server::backend::DisconnectReason::ConnectionClosed);
                self.ipc_end_channel(channel_conn, grant.as_ref());
                tracing::error!("the secret prompt could not start: {}: {e}", argv.first().map(String::as_str).unwrap_or("exponential-sealed"));
                Err(fail(ErrorCode::Unavailable, "the secret prompt could not start"))
            }
        }
    }

    /// `take_secret_request` on connection `conn`: the prompt's end, once,
    /// to the prompt's own channel.
    pub fn take_secret_request(&mut self, conn: u64) -> Result<(PromptKind, OwnedFd), Failure> {
        let Some(open) = self.secret.open.as_mut().filter(|o| o.conn == conn) else {
            tracing::warn!(conn, "take_secret_request from a connection that is no secret prompt's");
            return Err(fail(ErrorCode::Forbidden, "only a secret prompt the compositor started takes its request"));
        };
        let fd = open.request.take().ok_or_else(|| fail(ErrorCode::Forbidden, "the request was taken already"))?;
        Ok((open.kind, fd))
    }

    /// #EDE-316 (review S5, W2): `secret_fill_target` on connection `conn`,
    /// the open prompt's own: what the compositor knows of agent space
    /// `space` a fill would type into, [`ede_protocol::secret::FillTarget`]
    /// (the window that holds the space's keyboard: its id, the title its
    /// app set and its app id; `null` when none does). Raw: the prompt runs
    /// it through the display rule. Not from the asker: a request names a
    /// space by its number only.
    pub fn secret_fill_target(&mut self, conn: u64, space: u32) -> Result<serde_json::Value, Failure> {
        if !self.secret.open.as_ref().is_some_and(|o| o.conn == conn) {
            tracing::warn!(conn, "secret_fill_target from a connection that is no secret prompt's");
            return Err(fail(ErrorCode::Forbidden, "only an open secret prompt asks what a fill types into"));
        }
        let desk = crate::desk::DeskId::numbered(space);
        let Some(target) = self.spaces.get(desk).filter(|_| space != 0) else {
            return Err(fail(ErrorCode::NotFound, "no such space"));
        };
        let focus = target.desk.seat.get_keyboard().and_then(|k| k.current_focus());
        let window = focus.and_then(|focus| target.desk.space.elements().find(|w| smithay::wayland::seat::WaylandFocus::wl_surface(*w).is_some_and(|s| *s == focus)).cloned());
        let window = window.map(|w| {
            let (title, app_id) = crate::ipc::window_title(&w);
            ede_protocol::secret::FillWindow { id: crate::ipc::window_id(&w).to_string(), title, app_id }
        });
        let reply = ede_protocol::secret::FillTarget { space: target.id.to_string(), session: target.owner.to_string(), window };
        Ok(serde_json::to_value(reply).expect("a fill target serialises"))
    }

    /// Once a second, and before a new one opens: a prompt that ended goes,
    /// with its channel, its grant and its Wayland client.
    pub fn secret_prompt_tick(&mut self) {
        let ended = self.secret.open.as_mut().is_some_and(|o| o.child.as_mut().is_none_or(|c| !matches!(c.try_wait(), Ok(None))));
        if !ended {
            return;
        }
        let Some(mut open) = self.secret.open.take() else { return };
        if let Some(status) = open.child.as_mut().and_then(|c| c.try_wait().ok().flatten()) {
            tracing::info!(%status, "the secret prompt ended");
        }
        open.child = None;
        if let Some(client) = open.client.take() {
            self.display_handle.backend_handle().kill_client(client.id(), smithay::reexports::wayland_server::backend::DisconnectReason::ConnectionClosed);
        }
        self.ipc_end_channel(open.conn, open.grant.as_ref());
    }

    /// The udev backend's filter: an event of libinput device `sysname`
    /// is dropped while a secret prompt is up and the device is virtual.
    pub fn refuse_virtual_input(&self, sysname: &str) -> bool {
        self.secret_prompt_up() && self.secret.virtual_devices.contains(sysname)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn a_uinput_device_is_virtual_and_a_bus_device_is_not() {
        assert!(super::virtual_device(Path::new("/sys/devices/virtual/input/input42/event17")));
        assert!(!super::virtual_device(Path::new("/sys/devices/pci0000:00/0000:00:14.0/usb1/1-2/1-2:1.0/0003:046D:C52B.0001/input/input5/event5")));
        assert!(!super::virtual_device(Path::new("/sys/devices/platform/i8042/serio0/input/input3/event3")));
        assert!(!super::virtual_device(Path::new("/sys/devices/LNXSYSTM:00/LNXPWRBN:00/input/input2/event2")));
        assert!(!super::virtual_device(Path::new("/sys/devices/pci0000:00/virtual-name/input/input1/event1")), "a path that only names `virtual`");
    }
}
