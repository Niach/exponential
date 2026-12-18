//! A request, from its checked peer to its reply.

use std::{os::fd::BorrowedFd, path::PathBuf};

use crate::{
    holds,
    peer::{Checker, Peer},
    store::{self, Entry},
    wire::{Answer, Request},
    App, Permission, State,
};

/// Where the service keeps its files, whose they are, and how it checks.
pub struct Service {
    pub store: PathBuf,
    pub holds: PathBuf,
    /// Root (a test's runner).
    pub owner: u32,
    pub checker: Box<dyn Checker>,
}

impl Service {
    /// The installed service.
    pub fn system() -> Service {
        Service { store: crate::STORE_DIR.into(), holds: crate::HOLDS_DIR.into(), owner: 0, checker: Box::new(crate::peer::System) }
    }

    /// Checks the peer on `socket`, and only then reads its request with
    /// `read` and answers it.
    pub fn answer(&self, socket: BorrowedFd<'_>, read: impl FnOnce() -> Result<String, String>) -> Result<Option<Answer>, String> {
        let peer = self.checker.check(socket)?;
        let request = Request::parse(&read()?)?;
        // The granting direction (the reader's strict tier): grant, deny and
        // release_hold also need DRM master and an active seat0 login.
        // withdraw, hold and the reads never do: they work while locked,
        // switched away or mid-upgrade.
        if request.grants() {
            self.checker.strict(socket, &peer)?;
        }
        self.handle(&peer, request)
    }

    /// `request` from the checked `peer`: about its own person and login only.
    pub fn handle(&self, peer: &Peer, request: Request) -> Result<Option<Answer>, String> {
        let set = |app: App, permission: Permission, state: State, key: Option<String>, floor: Option<String>, host: Option<String>, email: Option<String>| {
            // #EDE-327 (M5): only the CLI's entries name a server and an
            // account, a host's and an address.
            if host.as_deref().is_some_and(|h| !app.signed() || !crate::valid_host(h)) || email.as_deref().is_some_and(|e| !app.signed() || !crate::valid_email(e)) {
                return Err("a host and an address are a server's, the CLI's alone".into());
            }
            store::update(&self.store, self.owner, peer.uid, |doc| doc.set(Entry { app, permission, state, key, floor, host, email, at: store::now() })).map(|()| None)
        };
        match request {
            Request::Grant { app, permission, key, floor, host, email } => {
                // A signed app's grant names the key and floor it was examined
                // under; an unsigned one's names neither (its id is its hash).
                match (app.signed(), &key, &floor) {
                    (true, Some(k), Some(f)) if store::valid_key(k) && store::valid_floor(f) => {}
                    (false, None, None) => {}
                    _ => return Err("a signed app's grant names its key and floor, an unsigned one's neither".into()),
                }
                set(app, permission, State::Granted, key, floor, host, email)
            }
            Request::Deny { app, permission, host, email } => set(app, permission, State::Denied, None, None, host, email),
            Request::Withdraw { app, permission } => set(app, permission, State::Withdrawn, None, None, None, None),
            Request::Hold { scope, permission } => holds::set(&self.holds, self.owner, peer.uid, &peer.login, &scope, permission, true).map(|()| None),
            Request::ReleaseHold { scope, permission } => holds::set(&self.holds, self.owner, peer.uid, &peer.login, &scope, permission, false).map(|()| None),
            Request::Holds {} => {
                holds::sweep(&self.holds, self.owner, holds::login_alive);
                holds::list(&self.holds, self.owner, peer.uid, &peer.login).map(|h| Some(Answer::Holds(h)))
            }
            Request::Entries {} => store::read(&self.store, self.owner, peer.uid).map(|doc| Some(Answer::Entries(doc.entries))),
        }
    }
}

/// Tests: a checker that takes every peer as the given one, or refuses all.
#[cfg(test)]
pub(crate) struct StandIn(pub Option<Peer>);

#[cfg(test)]
impl Checker for StandIn {
    fn check(&self, _: BorrowedFd<'_>) -> Result<Peer, String> {
        self.0.clone().ok_or_else(|| "not the compositor".into())
    }
    fn strict(&self, _: BorrowedFd<'_>, _: &Peer) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::{me, Dir};
    use std::os::fd::AsFd;

    fn service(dir: &Dir, peer: Option<Peer>) -> Service {
        use std::os::unix::fs::PermissionsExt;
        // 0755 whatever the runner's umask (mint's 002 made them group-writable).
        for sub in ["store", "holds"] {
            std::fs::create_dir_all(dir.path().join(sub)).unwrap();
            std::fs::set_permissions(dir.path().join(sub), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Service { store: dir.path().join("store"), holds: dir.path().join("holds"), owner: me(), checker: Box::new(StandIn(peer)) }
    }

    fn compositor() -> Option<Peer> {
        Some(Peer { pid: 4242, uid: 1000, login: "c2".into() })
    }

    #[test]
    fn the_checked_compositor_grants_for_its_own_person() {
        let dir = Dir::new();
        let s = service(&dir, compositor());
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        let fd = a.as_fd();
        s.answer(fd, || Ok(r#"{"op":"grant","app":"exponential-cli:0123456789abcdef0123456789abcdef","permission":"computerUse","key":"0123456789abcdef","floor":"0.14.211"}"#.to_string())).unwrap();
        let doc = store::read(&s.store, me(), 1000).unwrap();
        let entry = doc.state(&App::cli("0123456789abcdef0123456789abcdef").unwrap(), Permission::ComputerUse).unwrap();
        assert_eq!((entry.state, entry.key.as_deref(), entry.floor.as_deref()), (State::Granted, Some("0123456789abcdef"), Some("0.14.211")));
        s.answer(fd, || Ok(r#"{"op":"withdraw","app":"exponential-cli:0123456789abcdef0123456789abcdef","permission":"computerUse"}"#.to_string())).unwrap();
        assert_eq!(store::read(&s.store, me(), 1000).unwrap().entries[0].state, State::Withdrawn);
        // A signed grant without its key, an unsigned one with one: refused.
        assert!(s.answer(fd, || Ok(r#"{"op":"grant","app":"exponential-cli:0123456789abcdef0123456789abcdef","permission":"computerUse"}"#.to_string())).is_err());
        let unsigned = format!("sha256:{}", "a".repeat(64));
        assert!(s.answer(fd, || Ok(format!(r#"{{"op":"grant","app":"{unsigned}","permission":"computerUse","key":"0123456789abcdef","floor":"0.1.0"}}"#))).is_err());
        s.answer(fd, || Ok(format!(r#"{{"op":"grant","app":"{unsigned}","permission":"computerUse"}}"#))).unwrap();
        s.answer(fd, || Ok(r#"{"op":"deny","app":"exponential-cli:0123456789abcdef0123456789abcdef","permission":"voiceScreenRead"}"#.to_string())).unwrap();
        assert_eq!(store::read(&s.store, me(), 1000).unwrap().entries.len(), 3);
        assert!(store::read(&s.store, me(), 1001).unwrap().entries.is_empty(), "never another person's");
    }

    #[test]
    fn anyone_else_is_refused_before_the_request_is_read() {
        let dir = Dir::new();
        let s = service(&dir, None);
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        for line in [r#"{"op":"grant","app":"exponential-cli:0123456789abcdef0123456789abcdef","permission":"computerUse","key":"0123456789abcdef","floor":"0.14.211"}"#, r#"{"op":"withdraw","app":"exponential-cli:0123456789abcdef0123456789abcdef","permission":"computerUse"}"#, r#"{"op":"holds"}"#, "garbage"] {
            assert_eq!(s.answer(a.as_fd(), || Ok(line.to_string())), Err("not the compositor".into()), "{line}");
        }
        assert_eq!(std::fs::read_dir(&s.store).unwrap().count(), 0, "nothing written");
    }

    /// The compositor is locked away or switched off the seat: no DRM
    /// master, no active login.
    struct Away;
    impl Checker for Away {
        fn check(&self, _: BorrowedFd<'_>) -> Result<Peer, String> {
            Ok(compositor().unwrap())
        }
        fn strict(&self, _: BorrowedFd<'_>, _: &Peer) -> Result<(), String> {
            Err("its login is not active".into())
        }
    }

    #[test]
    fn a_withdraw_and_a_stop_work_while_away_a_grant_does_not() {
        let dir = Dir::new();
        let s = Service { checker: Box::new(Away), ..service(&dir, None) };
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        let fd = a.as_fd();
        for line in [r#"{"op":"withdraw","app":"exponential-cli:0123456789abcdef0123456789abcdef","permission":"computerUse"}"#, r#"{"op":"hold","scope":{"root":"tree-a"},"permission":"computerUse"}"#, r#"{"op":"entries"}"#, r#"{"op":"holds"}"#] {
            assert!(s.answer(fd, || Ok(line.to_string())).is_ok(), "{line}");
        }
        for line in [r#"{"op":"grant","app":"sha256:0000000000000000000000000000000000000000000000000000000000000000","permission":"computerUse"}"#, r#"{"op":"deny","app":"exponential-cli:0123456789abcdef0123456789abcdef","permission":"computerUse"}"#, r#"{"op":"release_hold","scope":{"root":"tree-a"},"permission":"computerUse"}"#] {
            assert_eq!(s.answer(fd, || Ok(line.to_string())), Err("its login is not active".into()), "{line}");
        }
    }

    #[test]
    fn holds_are_the_peers_login() {
        let dir = Dir::new();
        let s = service(&dir, compositor());
        let peer = compositor().unwrap();
        let root = holds::Scope::Root(crate::Root::new("tree-a").unwrap());
        s.handle(&peer, Request::Hold { scope: root.clone(), permission: Permission::ScreenMemoryRead }).unwrap();
        let other = Peer { login: "c9".into(), ..peer.clone() };
        assert_eq!(s.handle(&other, Request::Holds {}).unwrap(), Some(Answer::Holds(vec![])), "another login sees none");
        // The test's login is no logind session: the sweep at `holds` takes it.
        let held = holds::list(&s.holds, me(), 1000, "c2").unwrap();
        assert_eq!(held.len(), 1);
        s.handle(&peer, Request::ReleaseHold { scope: root, permission: Permission::ScreenMemoryRead }).unwrap();
        assert!(holds::list(&s.holds, me(), 1000, "c2").unwrap().is_empty());
    }
}
