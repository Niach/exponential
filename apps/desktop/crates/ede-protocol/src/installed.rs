//! #EDE-375: whether the process on the other end of the holder bus is
//! eDE's own: the installed binary the compositor starts (the shell, the
//! app), not inside an agent space.
//!
//! The holder bus checks only the peer's uid, and every process of the
//! person's has it, agents and agent-space apps included. Both ends ask
//! this as well. The holder (the app) serves pages, their events, Stop,
//! Answer, the voice acts and the account's holder commands only to
//! [`SHELL`]. The shell draws a page, and sends it input, only from [`APP`].
//!
//! A process is an installed binary as the compositor's `peer::Installed`
//! decides it: its executable IS the root-owned file at that name, in
//! `/usr/bin`, `/usr/libexec` or beside this process, where no part of the
//! way is writable by the group or others, and it runs in this user
//! namespace. A copy, a rename, a symlink to another file, or a build of
//! the person's own is not. Refused as well: a peer whose environment sets
//! a loader variable ([`LOADER_VARS`]), one being traced (`TracerPid`), and
//! one inside an agent space ([`space_of`]). The peer is held by its pidfd
//! (the bus's `SO_PEERPIDFD`, else `pidfd_open`) while `/proc` is read, and
//! must still be that process at the end.
//!
//! The shell the compositor started refuses ptrace after its first
//! roundtrips (`process::refuse_ptrace`, #EDE-172 P4): its executable,
//! environment and namespaces are then no other process's to read, and its
//! `/proc` files are root's. [`SHELL`] is therefore also taken when the
//! peer is such a non-dumpable process of this uid, not traced and outside
//! a space; its executable cannot be read to tell.
//!
//! **What this is not (accident-grade, not a boundary).** It stops a FAKE
//! peer: another binary, a copy, another user namespace, an agent-space
//! process, a stale app. It does not stop a PUPPETED genuine one: any
//! process of the uid outside a space can start `/usr/bin/exponential-shell`
//! or `exponential-app` itself with a preload set and then cleared, trace
//! its own child before it is checked, or (for the shell) be non-dumpable
//! itself, and that peer passes. The agent-space refusal is robust by the
//! space's cgroup slice; the environment fallback reads the PEER's own
//! environment and catches only accidents. The real fix is a channel the
//! compositor brokers (it starts both the shell and the app, so it can hand
//! them a socket pair end or a per-login secret instead of a path anyone of
//! the uid can bind or connect): #EDE-375's open line.

use std::path::{Path, PathBuf};

use crate::SpaceId;

/// eDE's shell, the bus's only client for pages and holder commands.
pub const SHELL: &str = "exponential-shell";
/// eDE's component, the only holder whose pages the shell draws.
pub const APP: &str = "exponential-app";

/// The dynamic loader's variables that put other code into a process.
pub const LOADER_VARS: [&str; 3] = ["LD_PRELOAD", "LD_LIBRARY_PATH", "LD_AUDIT"];

/// Where a package puts eDE's binaries: beside this process, `/usr/bin`
/// and `/usr/libexec`.
pub fn dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf())).into_iter().collect();
    for dir in ["/usr/bin", "/usr/libexec"] {
        if !dirs.iter().any(|d| d == Path::new(dir)) {
            dirs.push(PathBuf::from(dir));
        }
    }
    dirs
}

/// What `/proc` says of a peer, read while it is held.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// Its executable: `(dev, ino, path, owner, mode)`; `None` when it
    /// cannot be read.
    pub exe: Option<(u64, u64, PathBuf, u32, u32)>,
    /// Its `/proc` files are root's while it is of this uid: it refused
    /// ptrace (`PR_SET_DUMPABLE 0`).
    pub non_dumpable: bool,
    pub same_userns: bool,
    /// `TracerPid` of its status.
    pub tracer: u32,
    /// The loader variables its environment sets.
    pub loader_vars: Vec<String>,
}

/// Why `pid` (with the bus's `pidfd` of it) is not eDE's `name` here, or
/// `Ok` when it is.
pub fn check(pid: u32, pidfd: Option<i32>, name: &str) -> Result<(), String> {
    check_with(pid, pidfd, name, &dirs(), &space_of)
}

/// [`check`] over `dirs` and a space lookup of the caller's (a test's).
pub fn check_with(pid: u32, pidfd: Option<i32>, name: &str, dirs: &[PathBuf], space_of: &dyn Fn(u32) -> Option<SpaceId>) -> Result<(), String> {
    if pid == 0 {
        return Err("no process id for the peer".into());
    }
    let held = Held::of(pid, pidfd).ok_or_else(|| format!("pid {pid} is gone"))?;
    judge(&facts(pid), name, dirs).map_err(|why| format!("pid {pid} {why}"))?;
    if let Some(space) = space_of(pid) {
        return Err(format!("pid {pid} runs in agent space {}", space.as_str()));
    }
    if !held.still(pid) {
        return Err(format!("pid {pid} ended while it was checked"));
    }
    Ok(())
}

/// The verdict on `facts` for eDE's `name` installed in `dirs`.
pub fn judge(facts: &Facts, name: &str, dirs: &[PathBuf]) -> Result<(), String> {
    if facts.tracer != 0 {
        return Err(format!("is traced by pid {}", facts.tracer));
    }
    match &facts.exe {
        Some(exe) => {
            if !facts.same_userns {
                return Err("runs in another user namespace".into());
            }
            if !is_file_of(exe, name, dirs) {
                return Err(format!("is not the installed {name}"));
            }
            if let Some(var) = facts.loader_vars.first() {
                return Err(format!("started with {var} set"));
            }
            Ok(())
        }
        // The compositor-started shell after its first roundtrips.
        None if name == SHELL && facts.non_dumpable => Ok(()),
        None => Err(format!("is not the installed {name} (its executable cannot be read)")),
    }
}

fn is_file_of(exe: &(u64, u64, PathBuf, u32, u32), name: &str, dirs: &[PathBuf]) -> bool {
    let (dev, ino, path, uid, mode) = exe;
    dirs.iter().map(|dir| dir.join(name)).any(|file| {
        let real = std::fs::canonicalize(&file).unwrap_or(file);
        root_owned(&real) == Some((*dev, *ino)) || (*uid == 0 && mode & 0o022 == 0 && *path == PathBuf::from(format!("{} (deleted)", real.display())))
    })
}

/// The agent space `pid` (or a process it descends from) runs in, by its
/// cgroup (robust: the space's slice) or its environment (only accidents:
/// the peer's own), as a client can tell without the compositor.
pub fn space_of(pid: u32) -> Option<SpaceId> {
    if let Some((_, space, _)) = crate::process::space_by_cgroup(pid) {
        return Some(space);
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let display = std::env::var("WAYLAND_DISPLAY").ok()?;
    let spaces = crate::spaces_path(Path::new(&runtime), &display);
    crate::process::space_by_environment(pid, &spaces).map(|(space, _)| space)
}

/// `TracerPid` of a `/proc/<pid>/status`.
pub fn tracer_in(status: &str) -> u32 {
    status.lines().find_map(|line| line.strip_prefix("TracerPid:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0)
}

/// The loader variables an environment (`/proc/<pid>/environ`) sets.
pub fn loader_vars_in(environ: &[u8]) -> Vec<String> {
    environ
        .split(|b| *b == 0)
        .filter_map(|entry| std::str::from_utf8(entry).ok()?.split_once('='))
        .filter(|(name, _)| LOADER_VARS.contains(name))
        .map(|(name, _)| name.to_string())
        .collect()
}

#[cfg(target_os = "linux")]
pub fn facts(pid: u32) -> Facts {
    use std::os::unix::fs::MetadataExt;
    let link = format!("/proc/{pid}/exe");
    let exe = match (std::fs::metadata(&link), std::fs::read_link(&link)) {
        (Ok(meta), Ok(path)) => Some((meta.dev(), meta.ino(), path, meta.uid(), meta.mode())),
        _ => None,
    };
    // Safety: no arguments, cannot fail.
    let own = unsafe { libc::geteuid() };
    let non_dumpable = own != 0 && std::fs::metadata(format!("/proc/{pid}")).is_ok_and(|m| m.uid() == 0);
    let same_userns = matches!((std::fs::metadata("/proc/self/ns/user"), std::fs::metadata(format!("/proc/{pid}/ns/user"))), (Ok(a), Ok(b)) if (a.dev(), a.ino()) == (b.dev(), b.ino()));
    let tracer = std::fs::read_to_string(format!("/proc/{pid}/status")).map(|s| tracer_in(&s)).unwrap_or(u32::MAX);
    let loader_vars = std::fs::read(format!("/proc/{pid}/environ")).map(|e| loader_vars_in(&e)).unwrap_or_default();
    Facts { exe, non_dumpable, same_userns, tracer, loader_vars }
}

/// No `/proc` elsewhere: nothing is eDE's.
#[cfg(not(target_os = "linux"))]
pub fn facts(_pid: u32) -> Facts {
    Facts { tracer: u32::MAX, ..Facts::default() }
}

/// The peer held while `/proc` is read: the bus's pidfd, else one opened
/// by pid.
#[cfg(target_os = "linux")]
struct Held {
    fd: i32,
    _owned: Option<std::os::fd::OwnedFd>,
}

#[cfg(target_os = "linux")]
impl Held {
    fn of(pid: u32, pidfd: Option<i32>) -> Option<Held> {
        use std::os::fd::{AsRawFd as _, FromRawFd as _};
        let held = match pidfd {
            Some(fd) => Held { fd, _owned: None },
            None => {
                // Safety: a plain syscall; the descriptor is ours if made.
                let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) } as i32;
                if fd < 0 {
                    return None;
                }
                // Safety: the descriptor pidfd_open just made.
                let owned = unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) };
                Held { fd: owned.as_raw_fd(), _owned: Some(owned) }
            }
        };
        held.still(pid).then_some(held)
    }

    /// The held process is `pid` and has not ended.
    fn still(&self, pid: u32) -> bool {
        let fdinfo = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", self.fd)).unwrap_or_default();
        let named = fdinfo.lines().find_map(|l| l.strip_prefix("Pid:")).and_then(|v| v.trim().parse::<i64>().ok());
        let mut poll = libc::pollfd { fd: self.fd, events: libc::POLLIN, revents: 0 };
        // Safety: one pollfd, no wait.
        let ended = unsafe { libc::poll(&mut poll, 1, 0) } != 0;
        named == Some(pid as i64) && !ended
    }
}

#[cfg(not(target_os = "linux"))]
struct Held;

#[cfg(not(target_os = "linux"))]
impl Held {
    fn of(_pid: u32, _pidfd: Option<i32>) -> Option<Held> {
        None
    }

    fn still(&self, _pid: u32) -> bool {
        false
    }
}

/// `(st_dev, st_ino)` of `path` when it is a regular file root owns, under
/// directories root owns, with nothing on the way writable by the group or
/// others.
pub fn root_owned(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
        return None;
    }
    let mut dir = path.parent();
    while let Some(d) = dir {
        let m = std::fs::metadata(d).ok()?;
        if m.uid() != 0 || m.mode() & 0o022 != 0 {
            return None;
        }
        dir = d.parent();
    }
    Some((meta.dev(), meta.ino()))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// A root-owned binary to stand in for eDE's: `sleep`, wherever the
    /// system keeps it.
    fn system_sleep() -> Option<(PathBuf, PathBuf)> {
        let real = ["/usr/bin/sleep", "/bin/sleep"].iter().filter_map(|p| std::fs::canonicalize(p).ok()).find(|p| root_owned(p).is_some())?;
        let dir = real.parent()?.to_path_buf();
        Some((real, dir))
    }

    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// A file just copied can be busy for a moment (another test's fork
    /// still holds it open for writing): retried. Cargo's own loader
    /// variables are not passed on; the child is waited for until it runs
    /// `path` (a fork is this test until its exec).
    fn run(path: &Path, env: &[(&str, &str)]) -> Child {
        for _ in 0..50 {
            let mut command = std::process::Command::new(path);
            for var in LOADER_VARS {
                command.env_remove(var);
            }
            match command.arg("30").envs(env.iter().copied()).spawn() {
                Ok(child) => {
                    let own = std::fs::read_link("/proc/self/exe").ok();
                    for _ in 0..100 {
                        if std::fs::read_link(format!("/proc/{}/exe", child.id())).ok() != own {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    return Child(child);
                }
                Err(e) if e.raw_os_error() == Some(libc::ETXTBSY) => std::thread::sleep(std::time::Duration::from_millis(20)),
                Err(e) => panic!("{}: {e}", path.display()),
            }
        }
        panic!("{} stayed busy", path.display())
    }

    const NO_SPACE: &dyn Fn(u32) -> Option<SpaceId> = &|_| None;

    /// The genuine root-owned file, outside a space: eDE's.
    #[test]
    fn the_installed_binary_outside_a_space_is_edes() {
        let Some((sleep, dir)) = system_sleep() else { return };
        let child = run(&sleep, &[]);
        assert_eq!(check_with(child.0.id(), None, "sleep", &[dir], NO_SPACE), Ok(()));
    }

    /// Any other process of the person's (this test, an agent) is refused.
    #[test]
    fn another_process_is_refused() {
        let Some((_, dir)) = system_sleep() else { return };
        assert!(check_with(std::process::id(), None, "sleep", &[dir.clone()], NO_SPACE).is_err(), "not that file");
        assert!(check_with(0, None, "sleep", &[dir], NO_SPACE).is_err(), "no pid");
    }

    /// A copy of the genuine binary the person owns is not it.
    #[test]
    fn a_copy_is_refused() {
        let Some((sleep, _)) = system_sleep() else { return };
        let dir = std::env::temp_dir().join(format!("ede-installed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("sleep");
        std::fs::copy(&sleep, &copy).unwrap();
        let child = run(&copy, &[]);
        let refused = check_with(child.0.id(), None, "sleep", &[dir.clone()], NO_SPACE);
        drop(child);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(refused.is_err(), "a file the person owns");
    }

    /// The genuine binary inside an agent space is refused.
    #[test]
    fn the_installed_binary_in_an_agent_space_is_refused() {
        let Some((sleep, dir)) = system_sleep() else { return };
        let child = run(&sleep, &[]);
        let in_space: &dyn Fn(u32) -> Option<SpaceId> = &|_| SpaceId::new("space-2").ok();
        let refused = check_with(child.0.id(), None, "sleep", &[dir], in_space).unwrap_err();
        assert!(refused.contains("agent space"), "{refused}");
    }

    /// The genuine binary started with a loader variable is refused.
    #[test]
    fn the_installed_binary_with_a_loader_variable_is_refused() {
        let Some((sleep, dir)) = system_sleep() else { return };
        let child = run(&sleep, &[("LD_LIBRARY_PATH", "/nonexistent")]);
        let refused = check_with(child.0.id(), None, "sleep", &[dir], NO_SPACE).unwrap_err();
        assert!(refused.contains("LD_LIBRARY_PATH"), "{refused}");
        assert_eq!(loader_vars_in(b"HOME=/h\0LD_PRELOAD=/x.so\0LD_AUDIT=a\0"), ["LD_PRELOAD", "LD_AUDIT"]);
    }

    /// A process that ended is not checked as whoever has its pid next.
    #[test]
    fn an_ended_process_is_refused() {
        let Some((sleep, dir)) = system_sleep() else { return };
        let child = run(&sleep, &[]);
        let pid = child.0.id();
        drop(child);
        assert!(check_with(pid, None, "sleep", &[dir], NO_SPACE).is_err());
    }

    /// A traced peer is refused; a non-dumpable one is taken as the shell
    /// only, and only when not traced.
    #[test]
    fn traced_and_unreadable_peers() {
        let dirs = [PathBuf::from("/usr/bin")];
        assert_eq!(tracer_in("Name:\tx\nTracerPid:\t4242\nUid:\t1000\n"), 4242);
        assert_eq!(tracer_in("TracerPid:\t0\n"), 0);
        let sealed = Facts { non_dumpable: true, ..Facts::default() };
        assert_eq!(judge(&sealed, SHELL, &dirs), Ok(()), "the compositor-started shell refused ptrace");
        assert!(judge(&sealed, APP, &dirs).is_err(), "the app never refuses ptrace");
        assert!(judge(&Facts { tracer: 7, ..sealed.clone() }, SHELL, &dirs).unwrap_err().contains("traced"));
        assert!(judge(&Facts::default(), SHELL, &dirs).is_err(), "unreadable and not root's: refused");
        let own = facts(std::process::id());
        assert_eq!((own.tracer, own.non_dumpable), (0, false), "this test: readable, untraced");
    }
}
