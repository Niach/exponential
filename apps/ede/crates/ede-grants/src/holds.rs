//! The holds: a Stop, per login, kept until the person allows again
//! (#EDE-340, v4.1 item 6). What a hold covers is its [`Scope`]: the root
//! id the compositor pinned, one chat's tree. Danny's decision (Stop
//! option b): "Stop takes the screen back from this chat. Another
//! Exponential chat, including one this chat wrote to, can still use the
//! screen until you stop it too." There is no app-wide hold: an
//! `{"app": …}` scope is refused. `<dir>/<uid>/<login>`: one JSON [`Holds`] per logind session,
//! root's, under `/run`, so a hold outlives the app's connection and a
//! compositor restart and goes with the login ([`sweep`]).

use std::{ffi::CString, os::fd::AsRawFd, path::Path};

use serde::{Deserialize, Serialize};

use crate::{store, Permission, Root};

pub const VERSION: u32 = 1;
/// At most this many holds per login.
pub const MAX_HOLDS: usize = 256;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Holds {
    pub version: u32,
    pub holds: Vec<Hold>,
}

/// What one hold covers: `{"root": "<root id>"}`, one chat's tree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Scope {
    /// What the compositor pinned as one root (never assumed to be a
    /// session tree's root).
    Root(Root),
}

/// One hold: `permission` is held for `scope`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hold {
    pub scope: Scope,
    pub permission: Permission,
    /// When (Unix seconds).
    pub at: u64,
}

/// A logind session id: what `/run/systemd/sessions/` names (letters and
/// digits, at most 32).
pub fn valid_login(login: &str) -> bool {
    !login.is_empty() && login.len() <= 32 && login.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// `uid`'s directory under `dir` (made, `owner`'s, 0700, when missing).
pub(crate) fn user_dir(dir: &Path, owner: u32, uid: u32) -> Result<std::os::fd::OwnedFd, String> {
    let base = store::open_store(dir, owner)?;
    let name = CString::new(uid.to_string()).expect("digits");
    // Safety: our open directory, a C string; EEXIST is fine.
    if unsafe { libc::mkdirat(base.as_raw_fd(), name.as_ptr(), 0o700) } != 0 {
        let e = std::io::Error::last_os_error();
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(format!("holds of {uid}: {e}"));
        }
    }
    store::open_store(&dir.join(uid.to_string()), owner)
}

/// The holds of `uid`'s login `login`.
pub fn list(dir: &Path, owner: u32, uid: u32, login: &str) -> Result<Vec<Hold>, String> {
    if !valid_login(login) {
        return Err("not a login".into());
    }
    let fd = user_dir(dir, owner, uid)?;
    let holds: Holds = store::read_named(&fd, owner, login)?.unwrap_or(Holds { version: VERSION, holds: Vec::new() });
    if holds.version != VERSION || holds.holds.len() > MAX_HOLDS {
        return Err("holds: not version 1".into());
    }
    Ok(holds.holds)
}

/// Holds (`held` true) or releases `permission` for `scope` in `uid`'s
/// login `login`.
pub fn set(dir: &Path, owner: u32, uid: u32, login: &str, scope: &Scope, permission: Permission, held: bool) -> Result<(), String> {
    let mut holds = list(dir, owner, uid, login)?;
    let fd = user_dir(dir, owner, uid)?;
    // Safety: our open directory; the per-user lock.
    if unsafe { libc::flock(fd.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(format!("locking the holds: {}", std::io::Error::last_os_error()));
    }
    // Read again under the lock (another request may have written).
    holds = store::read_named::<Holds>(&fd, owner, login)?.map_or(holds, |h| h.holds);
    holds.retain(|h| !(&h.scope == scope && h.permission == permission));
    if held {
        if holds.len() >= MAX_HOLDS {
            return Err("too many holds".into());
        }
        holds.push(Hold { scope: scope.clone(), permission, at: store::now() });
    }
    store::write_named(&fd, login, &Holds { version: VERSION, holds })
}

/// Removes the holds of every login of every user under `dir` that
/// `alive` says is gone.
pub fn sweep(dir: &Path, owner: u32, alive: impl Fn(&str) -> bool) {
    let Ok(users) = std::fs::read_dir(dir) else { return };
    for user in users.flatten() {
        let Ok(logins) = std::fs::read_dir(user.path()) else { continue };
        for login in logins.flatten() {
            let name = login.file_name();
            let Some(name) = name.to_str() else { continue };
            if valid_login(name) && !alive(name) {
                let _ = store::open_store(&user.path(), owner).map(|fd| {
                    let c = CString::new(name).expect("checked");
                    // Safety: our open directory, a C string.
                    unsafe { libc::unlinkat(fd.as_raw_fd(), c.as_ptr(), 0) };
                });
            }
        }
    }
}

/// Whether logind's session `login` still exists.
pub fn login_alive(login: &str) -> bool {
    valid_login(login) && Path::new("/run/systemd/sessions").join(login).exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::{me, Dir};

    fn root(id: &str) -> Scope {
        Scope::Root(Root::new(id).unwrap())
    }

    #[test]
    fn holds_are_per_login_root_and_permission() {
        let dir = Dir::new();
        assert!(list(dir.path(), me(), 1000, "c2").unwrap().is_empty());
        set(dir.path(), me(), 1000, "c2", &root("tree-a"), Permission::ScreenMemoryRead, true).unwrap();
        set(dir.path(), me(), 1000, "c2", &root("tree-a"), Permission::VoiceScreenRead, true).unwrap();
        set(dir.path(), me(), 1000, "c2", &root("tree-a"), Permission::ScreenMemoryRead, true).unwrap();
        let held = list(dir.path(), me(), 1000, "c2").unwrap();
        assert_eq!(held.len(), 2, "one hold per scope and permission: {held:?}");
        set(dir.path(), me(), 1000, "c2", &root("tree-b"), Permission::ScreenMemoryRead, true).unwrap();
        assert_eq!(list(dir.path(), me(), 1000, "c2").unwrap().len(), 3, "another chat's hold beside this one's");
        set(dir.path(), me(), 1000, "c2", &root("tree-b"), Permission::ScreenMemoryRead, false).unwrap();
        assert!(serde_json::from_str::<Scope>(r#"{"app":"exponential-cli"}"#).is_err(), "no app-wide Stop");
        assert!(list(dir.path(), me(), 1000, "c3").unwrap().is_empty(), "another login's");
        assert!(list(dir.path(), me(), 1001, "c2").unwrap().is_empty(), "another person's");
        set(dir.path(), me(), 1000, "c2", &root("tree-a"), Permission::ScreenMemoryRead, false).unwrap();
        assert_eq!(list(dir.path(), me(), 1000, "c2").unwrap().iter().map(|h| h.permission).collect::<Vec<_>>(), vec![Permission::VoiceScreenRead]);
        for bad in ["", "../x", "c 2", &"c".repeat(33)] {
            assert!(list(dir.path(), me(), 1000, bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_gone_login_takes_its_holds() {
        let dir = Dir::new();
        set(dir.path(), me(), 1000, "c2", &root("tree-a"), Permission::ComputerUse, true).unwrap();
        set(dir.path(), me(), 1000, "c3", &root("tree-b"), Permission::ComputerUse, true).unwrap();
        sweep(dir.path(), me(), |login| login == "c3");
        assert!(list(dir.path(), me(), 1000, "c2").unwrap().is_empty());
        assert_eq!(list(dir.path(), me(), 1000, "c3").unwrap().len(), 1);
    }
}
