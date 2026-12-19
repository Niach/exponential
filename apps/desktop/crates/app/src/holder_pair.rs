//! #EDE-375 (i): eDE's component is told by the shell only over the pair
//! the compositor brokers between them.
//!
//! - [`take`], the very first thing the component does (before any thread
//!   or child): the channel the compositor started it with (fd 3) becomes
//!   close-on-exec and is taken (its hello is the first control round
//!   trip).
//! - [`start`], once gpui's Wayland connection did its first round trip:
//!   the app refuses ptrace (non-dumpable: no other program of the
//!   person's reads its memory, descriptors or `/proc` files; stall reports
//!   carry thread names only from then on), and only then registers as the
//!   holder on that channel. Each `holder.peer` is a pair with the shell;
//!   the bus serves the newest only ([`ui::session_bus::serve_pair`]).
//!
//! A component its unit started (no channel) keeps the bus by uid: the
//! named residual.

use std::{os::unix::net::UnixStream, sync::Mutex};

use ede_protocol::{events, Client, Error};

/// The taken channel, until [`start`] moves it onto its thread.
static CHANNEL: Mutex<Option<Result<Client, Error>>> = Mutex::new(None);

/// The very first thing: the inherited channel, close-on-exec, taken.
pub fn take() {
    ede_protocol::process::keep_inherited_to_this_process();
    let taken = Client::inherited();
    let held = matches!(taken, Some(Ok(_)));
    *CHANNEL.lock().unwrap_or_else(|p| p.into_inner()) = taken;
    if held {
        ui::session_bus::answer_shell_over_pair_only();
    }
}

/// After the first Wayland round trip, with the bus installed: refuse
/// ptrace, register, serve each pair.
pub fn start() {
    let taken = CHANNEL.lock().unwrap_or_else(|p| p.into_inner()).take();
    let mut channel = match taken {
        None => return,
        Some(Err(e)) => {
            log::warn!("[holder] the channel the compositor started the app with: {e}");
            return;
        }
        Some(Ok(channel)) => channel,
    };
    let spawned = std::thread::Builder::new().name("exp-holder-pair".into()).spawn(move || {
        if let Err(e) = ede_protocol::process::refuse_ptrace() {
            log::warn!("[holder] PR_SET_DUMPABLE: {e}; no pair with the shell");
            return;
        }
        let registered = channel.holder_register();
        if let Err(e) = &registered {
            log::warn!("[holder] the compositor registered no holder: {e}");
        }
        // The channel is held for the app's life either way.
        loop {
            match channel.next_event() {
                Ok(event) if registered.is_ok() && event.kind == events::HOLDER_PEER => {
                    let generation = event.data["generation"].as_u64().unwrap_or_default();
                    match channel.take_fd() {
                        Some(fd) => {
                            ui::session_bus::serve_pair(UnixStream::from(fd), generation);
                        }
                        None => log::warn!("[holder] pair {generation} came without its end"),
                    }
                }
                Ok(_) => {}
                Err(Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {}
                Err(e) => {
                    log::warn!("[holder] the compositor's channel ended: {e}");
                    return;
                }
            }
        }
    });
    if let Err(e) = spawned {
        log::warn!("[holder] the pair thread: {e}");
    }
}
