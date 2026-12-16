//! `secrets` (#EDE-316): the person's secret manager, the data source the
//! shell's Keys window binds. Thin: every snapshot and action is asked of
//! `exponential-secrets` (crate `ede-secrets-service`), which holds the
//! policy, the log, the stores and the sync keeper; nothing here opens a
//! KeePass file, a store or the log.
//!
//! **Who reaches it** ([`Service::person_only`]): only the person, through
//! the connections the compositor hands this daemon for the shell's root
//! grant. The domain exists only in the daemon the compositor runs
//! ([`super::served`]); it is never an MCP tool, never on `services.sock`,
//! never in the command line's own registry.
//!
//! **Its one channel** (#EDE-316): the compositor starts
//! `exponential-secrets` as a helper of its own (`[secrets] enabled =
//! true` in `compositor.toml`; then the sealed prompt can know it by its
//! control channel) and links it to this daemon: whenever either starts,
//! a new socket pair, one end over each side's link intake (fd
//! [`LINK_FD_ENV`]). There is no socket path, so no other process can
//! connect to it; the secrets helper refuses an end its parent (the
//! compositor) did not make. This daemon trusts every link its intake
//! delivers: only the compositor holds the intake's other end.
//!
//! **Off by default**: without `[secrets] enabled` the compositor starts no
//! secrets helper and gives this daemon no link intake; the snapshot says
//! `enabled: false`.

use std::{
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::net::UnixStream,
    },
    sync::{Arc, Mutex},
    time::Duration,
};

use ede_protocol::{read_frame, write_frame, Capability};
use serde_json::{json, Value};

use crate::{ActionSpec, Service};

/// The variable naming the link intake the compositor hands this daemon
/// (`ede_compositor::services::LINK_FD_ENV`).
pub const LINK_FD_ENV: &str = "EDE_SECRETS_LINK_FD";
/// How long one answer of the process may take (a merge runs on its own
/// thread there; this only bounds a hung process).
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);

/// A request that never left (the link's other end is gone): safe to ask again.
const UNSENT: &str = "exponential-secrets: not sent: ";

/// One channel to the process.
pub struct Link {
    stream: UnixStream,
    next: u64,
}

impl Link {
    pub fn over(stream: UnixStream) -> Self {
        let _ = stream.set_read_timeout(Some(ANSWER_TIMEOUT));
        let _ = stream.set_write_timeout(Some(ANSWER_TIMEOUT));
        Self { stream, next: 1 }
    }

    fn ask(&mut self, mut request: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        request["id"] = json!(id);
        let bytes = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
        write_frame(&mut self.stream, &bytes).map_err(|e| format!("{UNSENT}{e}"))?;
        let frame = read_frame(&mut self.stream).map_err(|e| format!("exponential-secrets: {e}"))?;
        let reply: Value = serde_json::from_slice(&frame).map_err(|e| format!("exponential-secrets: {e}"))?;
        if reply["id"] != json!(id) {
            return Err("exponential-secrets: an answer out of order".into());
        }
        match reply.get("error") {
            Some(e) => Err(e.as_str().unwrap_or("error").to_string()),
            None => Ok(reply["result"].clone()),
        }
    }
}

/// The link intake [`LINK_FD_ENV`] names, taken once; `None` = none (the
/// secret manager is off, or this daemon is not the compositor's).
pub fn take_link_intake() -> Option<OwnedFd> {
    let named = std::env::var(LINK_FD_ENV).ok()?;
    std::env::remove_var(LINK_FD_ENV);
    let raw = named.trim().parse::<i32>().ok().filter(|fd| *fd > 2)?;
    // Safety: fstat on a number only; one that is not open fails.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(raw, &mut stat) } != 0 || stat.st_mode & libc::S_IFMT != libc::S_IFSOCK {
        tracing::warn!("{LINK_FD_ENV}: descriptor {raw} is no socket");
        return None;
    }
    // Safety: inherited, named for this process by the compositor, taken once.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    // Safety: fcntl on a descriptor this process owns.
    unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
    Some(fd)
}

/// The newest link the compositor handed over, not yet taken.
type Slot = Arc<Mutex<Option<UnixStream>>>;

type Connect = Box<dyn Fn() -> io::Result<Link> + Send + Sync>;

pub struct Secrets {
    enabled: bool,
    connect: Connect,
    link: Mutex<Option<Link>>,
}

impl Secrets {
    /// As the daemon runs it: on when the compositor gave it a link intake.
    pub fn from_env() -> Self {
        match take_link_intake() {
            Some(intake) => Self::over_intake(intake),
            None => Self::with(false, Box::new(|| Err(io::Error::other("off")))),
        }
    }

    /// Takes the links the compositor sends over `intake` (the newest
    /// replaces one not yet used).
    pub fn over_intake(intake: OwnedFd) -> Self {
        let slot: Slot = Arc::default();
        let filled = slot.clone();
        let _ = std::thread::Builder::new().name("secrets-link".into()).spawn(move || loop {
            match ede_protocol::intake::receive(&intake) {
                Ok(Some((_, fd))) => *filled.lock().unwrap_or_else(|p| p.into_inner()) = Some(UnixStream::from(fd)),
                Ok(None) => return,
                Err(e) => {
                    tracing::warn!("the secrets link intake: {e}");
                    return;
                }
            }
        });
        Self::with(true, Box::new(move || slot.lock().unwrap_or_else(|p| p.into_inner()).take().map(Link::over).ok_or_else(|| io::Error::other("exponential-secrets is not running"))))
    }

    /// Over a link `connect` makes (tests).
    pub fn with(enabled: bool, connect: Connect) -> Self {
        Self { enabled, connect, link: Mutex::new(None) }
    }

    fn ask(&self, request: Value) -> Result<Value, String> {
        let mut link = self.link.lock().unwrap_or_else(|p| p.into_inner());
        // A link that failed (the helper started again: a broken pipe) is
        // dropped and the request asked once more on the newest link the
        // compositor handed over, when it cannot have run already.
        for attempt in 0..2 {
            if link.is_none() {
                *link = Some((self.connect)().map_err(|e| format!("not connected: {e}"))?);
            }
            let answer = link.as_mut().expect("set above").ask(request.clone());
            if let Err(e) = &answer {
                if e.starts_with("exponential-secrets:") {
                    *link = None;
                    // Again only what cannot have run twice: a request that
                    // never left, or a read.
                    if attempt == 0 && (e.starts_with(UNSENT) || request["op"] == "get") {
                        continue;
                    }
                }
            }
            return answer;
        }
        unreachable!("the second attempt returns")
    }
}

impl Service for Secrets {
    fn name(&self) -> &'static str {
        "secrets"
    }

    fn description(&self) -> &'static str {
        "The person's secret manager (KeePass files, the sync keeper, grants and their log)."
    }

    fn person_only(&self) -> bool {
        true
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(5)
    }

    fn snapshot(&self) -> Value {
        if !self.enabled {
            return json!({"available": false, "enabled": false, "reason": "off: [secrets] enabled = true in compositor.toml turns it on (at the next login)"});
        }
        match self.ask(json!({"op": "get"})) {
            Ok(v) => v,
            Err(e) => json!({"available": false, "enabled": true, "reason": e}),
        }
    }

    fn actions(&self) -> Vec<ActionSpec> {
        let path = json!({"path": {"type": "string"}});
        let sys = Some(Capability::System);
        vec![
            ActionSpec::new("add_file", "Adds a KeePass file the keeper looks after (an absolute path to a .kdbx file).", path.clone(), &["path"], sys),
            ActionSpec::new("remove_file", "Forgets a KeePass file (the file itself is not touched).", path.clone(), &["path"], sys),
            ActionSpec::new("set_backup_dir", "Chooses the backup folder (null = the default under the state folder).", json!({"path": {"type": ["string", "null"]}}), &["path"], sys),
            ActionSpec::new("set_keeper", "Turns the sync keeper on or off.", json!({"enabled": {"type": "boolean"}}), &["enabled"], sys),
            ActionSpec::new("merge", "Merges a file's conflict copies after the person gives its password on the sealed prompt.", path, &["path"], sys),
            ActionSpec::new("screen_locked", "The screen locked: once and session grants and open prompts end.", json!({}), &[], sys),
            ActionSpec::new("revoke", "Removes a grant.", json!({"grant": {"type": "string"}}), &["grant"], sys),
            ActionSpec::new("set_never", "Sets an item or folder to never.", json!({"scope": {"type": "object"}}), &["scope"], sys),
            ActionSpec::new("request_change", "Asks for a weaker setting or a standing grant; answers the ticket the sealed prompt shows.", json!({"change": {"type": "object"}}), &["change"], sys),
            ActionSpec::new("confirm_change", "Shows a requested change on the sealed prompt and applies the person's answer.", json!({"ticket": {"type": "string"}}), &["ticket"], sys),
        ]
    }

    fn call(&self, action: &str, args: &Value) -> Result<Value, String> {
        if !self.enabled {
            return Err("the secret manager is off".into());
        }
        self.ask(json!({"op": "call", "action": action, "args": args}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_without_a_link_intake() {
        let off = Secrets::with(false, Box::new(|| panic!("an off domain connects nothing")));
        assert_eq!(off.snapshot()["enabled"], false);
        assert!(off.call("set_keeper", &json!({"enabled": true})).is_err());
        assert!(off.person_only());
    }

    /// Links come over the intake; a dead one is replaced by the newest.
    #[test]
    fn the_newest_link_is_used() {
        let (compositor, daemon) = ede_protocol::intake::pair().unwrap();
        let domain = Secrets::over_intake(daemon);
        let handed = ede_protocol::intake::Handed { session_id: ede_protocol::SessionId::new("exponential-secrets").unwrap(), capabilities: vec![], person: false };
        let answer = |n: u64| {
            let (ours, theirs) = UnixStream::pair().unwrap();
            ede_protocol::intake::send(&compositor, &handed, &theirs).unwrap();
            std::thread::spawn(move || {
                let mut ours = ours;
                while let Ok(frame) = read_frame(&mut ours) {
                    let request: Value = serde_json::from_slice(&frame).unwrap();
                    let reply = json!({"id": request["id"], "result": {"enabled": true, "from": n}});
                    write_frame(&mut ours, &serde_json::to_vec(&reply).unwrap()).unwrap();
                    if n == 1 {
                        return;
                    }
                }
            });
        };
        answer(1);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while domain.snapshot()["from"] != 1 {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        answer(2);
        std::thread::sleep(Duration::from_millis(50));
        // The first channel is gone (the helper started again): the ask is
        // retried once on the newest link, and the shell sees no failure.
        assert_eq!(domain.snapshot()["from"], 2);
    }
}
