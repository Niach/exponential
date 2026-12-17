//! The channels (#EDE-316). The compositor starts this process as its
//! helper (`[secrets] enabled = true`) with:
//!
//! - its **control channel** at fd 3 ([`ede_protocol::CONTROL_FD_ENV`]), a
//!   bound child grant of its own holding no capability: kept, and used for
//!   nothing but the sealed prompt (the compositor answers
//!   `open_secret_prompt` on this channel only; the [`crate::prompter`]
//!   integration comes with #253);
//! - its **link intake** at the descriptor [`LINK_FD_ENV`] names: whenever
//!   it or the services daemon starts, the compositor sends this process
//!   one end of a new socket pair over it and the daemon the other. Each
//!   link carries the `secrets` domain's requests.
//!
//! [`take`] takes a descriptor once; [`check_peer`] refuses one unless its
//! other end was made by this process's parent (the compositor), as the
//! same user; [`serve`] answers ede-protocol frames (`{"id", "op": "get"}`,
//! `{"id", "op": "call", "action", "args"}` → `{"id", "result"}` or
//! `{"id", "error"}`) until the link closes. Nothing is bound, so no other
//! process can reach this one. A request body is never logged; only an
//! action's name.

use std::{
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::net::UnixStream,
    },
};

use ede_protocol::{read_frame, write_frame};
use serde_json::{json, Value};

use crate::service::Service;

/// The compositor's name for this helper (`ede_compositor::services::SECRETS`),
/// which its `helper_hello` must answer.
pub const HELPER: &str = "exponential-secrets";

/// The variable naming the link intake (`ede_compositor::services::LINK_FD_ENV`).
pub const LINK_FD_ENV: &str = "EDE_SECRETS_LINK_FD";

/// The socket at the descriptor `variable` names, taken once (the variable
/// goes) and closed on exec. `None` = none was handed over.
pub fn take(variable: &str) -> Option<Result<OwnedFd, String>> {
    let named = std::env::var(variable).ok()?;
    std::env::remove_var(variable);
    let Some(raw) = named.trim().parse::<i32>().ok().filter(|fd| *fd > 2) else {
        return Some(Err(format!("{variable}={named:?} names no descriptor")));
    };
    // Safety: fstat on a number only; one that is not open fails.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(raw, &mut stat) } != 0 || stat.st_mode & libc::S_IFMT != libc::S_IFSOCK {
        return Some(Err(format!("descriptor {raw} is no socket")));
    }
    // Safety: the descriptor is this process's by inheritance, named for it
    // by its parent, and taken once (the variable is gone).
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    // Nothing this process starts (keepassxc-cli) inherits it.
    // Safety: fcntl on a descriptor this process owns.
    unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
    Some(Ok(fd))
}

/// Takes each link from `intake` and serves it on a thread of its own
/// (an old link ends when the daemon that held it does), refusing one its
/// parent did not make. Returns when the compositor closes the intake.
pub fn serve_links(intake: &OwnedFd, service: &Service) -> io::Result<()> {
    std::thread::scope(|scope| loop {
        let Some((_, link)) = ede_protocol::intake::receive(intake)? else { return Ok(()) };
        let link = UnixStream::from(link);
        if let Err(e) = check_peer(&link) {
            tracing::error!("refused a link: {e}");
            continue;
        }
        tracing::info!("a link from the services daemon");
        scope.spawn(move || {
            if let Err(e) = serve(link, service) {
                tracing::warn!("a link ended: {e}");
            }
        });
    })
}

/// This process's parent, held by a pidfd from before its descriptors are
/// checked until after `helper_hello` answered: the pid every check names
/// is that one process throughout, never a later one given its number.
pub struct Parent {
    pub pid: u32,
    pidfd: OwnedFd,
}

impl Parent {
    /// The parent now, by a pidfd taken first and checked against
    /// `getppid` after.
    pub fn take() -> Result<Parent, String> {
        let pid = std::os::unix::process::parent_id();
        if pid <= 1 {
            return Err("no parent: the compositor starts it, never a person or a unit".into());
        }
        // Safety: pidfd_open on a pid; the result is a new descriptor or -1.
        let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
        if raw < 0 {
            return Err(format!("the parent cannot be held: {}", io::Error::last_os_error()));
        }
        // Safety: a descriptor the kernel just made.
        let parent = Parent { pid, pidfd: unsafe { OwnedFd::from_raw_fd(raw as i32) } };
        parent.still()?;
        Ok(parent)
    }

    /// It is still this process's parent and running: its pidfd has not
    /// signalled an exit and `getppid` still names it (a process whose
    /// parent ended is handed to another).
    pub fn still(&self) -> Result<(), String> {
        let mut poll = libc::pollfd { fd: self.pidfd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // Safety: poll on one descriptor this process owns, no wait.
        let ready = unsafe { libc::poll(&mut poll, 1, 0) };
        if ready != 0 || std::os::unix::process::parent_id() != self.pid {
            return Err(format!("the parent (pid {}) is gone", self.pid));
        }
        Ok(())
    }
}

/// The other end of `socket` was made by `parent` (a pid) as this user./// The other end of `socket` was made by `parent` (a pid) as this user.
pub fn check_peer_is(socket: &impl AsRawFd, parent: u32) -> Result<(), String> {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // Safety: getsockopt into a ucred of the size given.
    let r = unsafe { libc::getsockopt(socket.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) };
    if r != 0 {
        return Err(format!("the channel's peer cannot be read: {}", io::Error::last_os_error()));
    }
    // Safety: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    if cred.uid != uid {
        return Err(format!("the channel's peer runs as uid {}, not this user", cred.uid));
    }
    if cred.pid <= 0 || cred.pid as u32 != parent {
        return Err(format!("the channel's peer (pid {}) is not this process's parent (pid {parent})", cred.pid));
    }
    Ok(())
}

/// [`check_peer_is`] this process's parent.
pub fn check_peer(socket: &impl AsRawFd) -> Result<(), String> {
    check_peer_is(socket, std::os::unix::process::parent_id())
}

/// Answers one link until the daemon closes it.
pub fn serve(mut stream: UnixStream, service: &Service) -> io::Result<()> {
    loop {
        let frame = match read_frame(&mut stream) {
            Ok(frame) => frame,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        };
        let reply = match serde_json::from_slice::<Value>(&frame) {
            Err(_) => json!({"id": 0, "error": "malformed"}),
            Ok(request) => {
                let id = request["id"].clone();
                let answer = match request["op"].as_str() {
                    Some("get") => Ok(service.snapshot()),
                    Some("call") => match request["action"].as_str() {
                        Some(action) => {
                            tracing::info!(action, "call");
                            service.call(action, request.get("args").unwrap_or(&Value::Null))
                        }
                        None => Err("action".to_string()),
                    },
                    _ => Err("unknown op".to_string()),
                };
                match answer {
                    Ok(result) => json!({"id": id, "result": result}),
                    Err(error) => {
                        tracing::info!(op = request["op"].as_str().unwrap_or("?"), "refused: {error}");
                        json!({"id": id, "error": error})
                    }
                }
            }
        };
        write_frame(&mut stream, &serde_json::to_vec(&reply).map_err(io::Error::other)?)?;
    }
}
