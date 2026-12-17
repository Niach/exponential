//! #EDE-172 (P13): the services daemon (`exponential-services serve`) as a
//! helper of the compositor ([`crate::helpers`], `[session] helpers =
//! "compositor"`, a real session's default since eDE's flip, P14). It
//! binds no `services.sock`:
//! its fd 3 is its intake ([`ede_protocol::intake`]), and a connection to
//! it is something a principal asks the compositor for on its own channel
//! ([`ede_protocol::Request::OpenServices`]). The compositor makes the
//! pair, hands the daemon its end with the capabilities the asking grant
//! holds (the daemon's `call` holds exactly those), and the asker the
//! other. The shell's root channel asks with every capability (its buttons
//! and pages); no other principal asks today.
//!
//! With `helpers = "units"` (in a real session only from root's policy
//! file) the daemon's unit serves `services.sock` as before eDE's flip:
//! every capability to any process of the person.
//!
//! #EDE-316: with `[secrets] enabled = true` the compositor also starts
//! `exponential-secrets` as its helper ([`SECRETS`]: its control channel
//! at fd 3 is a bound child grant of its own, the one channel the sealed
//! prompt will answer). It and the services daemon each get a **link
//! intake** at fd [`LINK_FD`] ([`LINK_FD_ENV`]): whenever either starts,
//! the compositor makes a new socket pair and hands one end to each over
//! those intakes ([`ede_protocol::intake::send`]). That pair is the only
//! way between the two: the secrets helper binds nothing, and it checks
//! that each end it gets was made by its parent, the compositor.

use std::os::{fd::OwnedFd, unix::net::UnixStream};

use ede_protocol::{intake::Handed, Capability, ErrorCode, Failure, SessionId};

use crate::state::Ede;

/// The services daemon the compositor runs ([`Ede::services`]).
#[derive(Debug, Default)]
pub struct Services {
    /// The compositor's end of the running daemon's intake. A daemon
    /// started again gets a new one; the old one's connections end with it.
    intake: Option<OwnedFd>,
    /// #EDE-316: the compositor's ends of the link intakes of the services
    /// daemon and of the secrets helper, while each runs.
    links: Links,
}

#[derive(Debug, Default)]
struct Links {
    services: Option<OwnedFd>,
    secrets: Option<OwnedFd>,
}

/// #EDE-316: the secrets helper's name (its scope's, its log's, its
/// channel's session).
pub const SECRETS: &str = "exponential-secrets";
/// The services daemon's helper name.
pub const SERVICES: &str = "exponential-services";
/// Where a link intake is in the helper.
pub const LINK_FD: i32 = 5;
/// The variable that names it.
pub const LINK_FD_ENV: &str = "EDE_SECRETS_LINK_FD";

impl Services {
    /// A daemon's intake is open.
    pub fn running(&self) -> bool {
        self.intake.is_some()
    }
}

impl Ede {
    /// #EDE-316: a new link intake for helper `name` ([`SECRETS`] or
    /// [`SERVICES`]) that starts now: its end; the compositor keeps the
    /// other. When the other side runs too, both get a new link.
    pub(crate) fn secrets_link_intake(&mut self, name: &str) -> Option<OwnedFd> {
        let (ours, theirs) = ede_protocol::intake::pair().map_err(|e| tracing::warn!("a secrets link intake: {e}")).ok()?;
        match name {
            SECRETS => self.services.links.secrets = Some(ours),
            _ => self.services.links.services = Some(ours),
        }
        self.secrets_link();
        Some(theirs)
    }

    /// Hands the services daemon and the secrets helper the two ends of a
    /// new connection, when both have a link intake.
    fn secrets_link(&mut self) {
        let (Some(services), Some(secrets)) = (&self.services.links.services, &self.services.links.secrets) else { return };
        let Ok(session_id) = SessionId::new(SECRETS) else { return };
        let (a, b) = match UnixStream::pair() {
            Ok(pair) => pair,
            Err(e) => return tracing::warn!("a secrets link: {e}"),
        };
        let handed = Handed { session_id, capabilities: Vec::new(), person: false };
        match ede_protocol::intake::send(services, &handed, &a).and_then(|()| ede_protocol::intake::send(secrets, &handed, &b)) {
            Ok(()) => tracing::info!("a link between the services daemon and the secrets helper"),
            Err(e) => tracing::warn!("a secrets link was not taken: {e}"),
        }
    }

    /// A new intake for the services daemon the compositor starts now: the
    /// daemon's end (its fd 3); the compositor keeps the other.
    pub(crate) fn services_intake(&mut self) -> Option<OwnedFd> {
        let (ours, theirs) = ede_protocol::intake::pair().map_err(|e| tracing::warn!("the services' intake: {e}")).ok()?;
        self.services.intake = Some(ours);
        Some(theirs)
    }

    /// `open_services` for a grant of `session_id` that holds
    /// `capabilities` (the arm checked that): the asker's end of a new
    /// connection whose other end went to the daemon with them. `person`:
    /// the shell the compositor started asked ([`Ede::ipc_is_shell`]); the
    /// daemon serves the person-only domains on that connection alone.
    pub(crate) fn services_open(&mut self, session_id: &SessionId, capabilities: Vec<Capability>, person: bool) -> Result<OwnedFd, Failure> {
        let Some(intake) = &self.services.intake else {
            return Err(Failure::new(ErrorCode::Unavailable, "the compositor runs no services daemon here (its unit serves services.sock)"));
        };
        let (asker, daemon) = UnixStream::pair().map_err(|e| Failure::new(ErrorCode::Internal, &e.to_string()))?;
        let handed = Handed { session_id: session_id.clone(), capabilities, person };
        match ede_protocol::intake::send(intake, &handed, &daemon) {
            Ok(()) => {
                tracing::info!(session = session_id.as_str(), capabilities = ?handed.capabilities, person, "a services connection");
                Ok(asker.into())
            }
            // A daemon that does not read its intake, or one that ended
            // (started again on the next tick, with a new intake).
            Err(e) => {
                tracing::warn!("the services daemon took no connection: {e}");
                Err(Failure::new(ErrorCode::Unavailable, &format!("the services daemon is not answering: {e}")))
            }
        }
    }
}
