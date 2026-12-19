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
//! a variable that loads code ([`loads_code`]: the loader's, and the
//! Vulkan, EGL, GL, GBM and GIO ones by prefix), one being traced (`TracerPid`), and
//! one inside an agent space ([`space_of`]). The peer is held by its pidfd
//! (the bus's `SO_PEERPIDFD`, else `pidfd_open`) while `/proc` is read, and
//! must still be that process at the end.
//!
//! The shell the compositor started refuses ptrace after its first
//! roundtrips (`process::refuse_ptrace`, #EDE-172 P4): its executable,
//! environment and namespaces are then no other process's to read, and its
//! `/proc` files are root's. Such a peer is [`SHELL`] only by its parents,
//! which can be read: its parent is the dumpable supervisor [`UI`], fully
//! checked, running `supervise -- <installed exponential-shell>`, and that
//! supervisor's parent is the compositor (this app's own parent: the
//! compositor starts both). Peer and supervisor are held by pidfds while
//! read; the peer must not be traced and neither may be in a space. The
//! shell's own environment cannot be read either: it rests on the
//! supervisor, which starts it on an allow list
//! ([`crate::process::shell_env`]). Not the
//! cgroup or the scope: the shell's scope is in `session.slice`, delegated
//! to the uid, so any process of it can move itself there.
//!
//! **What this is not (accident-grade, not a boundary).** It stops a FAKE
//! peer: another binary, a copy, another user namespace, an agent-space
//! process, a stale app. It does not stop a PUPPETED genuine one: any
//! process of the uid outside a space can start `/usr/bin/exponential-shell`
//! or `exponential-app` itself with a preload set and then cleared, trace
//! its own child before it is checked, or (for the shell) have the genuine
//! supervisor started as the compositor's child with a preload of its own,
//! and that peer passes. The agent-space refusal is robust by the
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

/// …and the prefixes of the graphics and GIO stacks' (Vulkan layers and
/// drivers, EGL vendors, GL and GBM drivers, GIO modules): the app draws
/// through wgpu/Vulkan, Mesa and EGL. The compositor's pins
/// ([`crate::process::PINNED`], at their values) and GIO's launch markers
/// are not code.
pub const LOADER_PREFIXES: [&str; 5] = ["VK_", "__EGL_", "LIBGL_", "GBM_", "GIO_"];
const NOT_CODE: [&str; 2] = ["GIO_LAUNCHED_DESKTOP_FILE", "GIO_LAUNCHED_DESKTOP_FILE_PID"];

/// Does the variable `name` = `value` put code into the process?
pub fn loads_code(name: &str, value: &str) -> bool {
    if crate::process::PINNED.contains(&(name, value)) || NOT_CODE.contains(&name) {
        return false;
    }
    LOADER_VARS.contains(&name) || LOADER_PREFIXES.iter().any(|p| name.starts_with(p))
}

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

/// eDE's shell supervisor: the compositor starts the shell as
/// `exponential-ui supervise -- <installed exponential-shell>`.
pub const UI: &str = "exponential-ui";

/// Who a non-dumpable shell must descend from: its supervisor (`ui`,
/// running `supervise -- <installed shell>`), started by the compositor.
#[derive(Clone, Copy, Debug)]
pub struct Chain<'a> {
    pub shell: &'a str,
    pub ui: &'a str,
    /// The compositor's pid: the app's own parent (the compositor starts
    /// the app as it starts the supervisor, `systemd-run --scope` execing
    /// in place).
    pub compositor: Option<u32>,
}

impl Chain<'static> {
    /// eDE's, the compositor being this process's parent.
    pub fn ede() -> Chain<'static> {
        Chain { shell: SHELL, ui: UI, compositor: Some(std::os::unix::process::parent_id()) }
    }
}

/// What a peer's `/proc` says, read through the system (a test's fake).
pub trait Procs {
    fn facts(&self, pid: u32) -> Facts;
    fn ppid(&self, pid: u32) -> Option<u32>;
    fn cmdline(&self, pid: u32) -> Option<Vec<String>>;
    fn space_of(&self, pid: u32) -> Option<SpaceId>;
    /// Holds `pid` (by `pidfd` when given) while it is read: `still` says
    /// it is that process and has not ended. `None`: it is gone.
    fn hold(&self, pid: u32, pidfd: Option<i32>) -> Option<Box<dyn Fn(u32) -> bool>>;
}

/// The system's `/proc`, with a space lookup of the caller's.
pub struct System<'a> {
    pub space_of: &'a dyn Fn(u32) -> Option<SpaceId>,
}

impl Procs for System<'_> {
    fn facts(&self, pid: u32) -> Facts {
        facts(pid)
    }

    fn ppid(&self, pid: u32) -> Option<u32> {
        crate::process::stat(pid).map(|s| s.ppid)
    }

    fn cmdline(&self, pid: u32) -> Option<Vec<String>> {
        let bytes = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        Some(bytes.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect())
    }

    fn space_of(&self, pid: u32) -> Option<SpaceId> {
        (self.space_of)(pid)
    }

    fn hold(&self, pid: u32, pidfd: Option<i32>) -> Option<Box<dyn Fn(u32) -> bool>> {
        let held = Held::of(pid, pidfd)?;
        Some(Box::new(move |pid| held.still(pid)))
    }
}

/// Why `pid` (with the bus's `pidfd` of it) is not eDE's `name` here, or
/// `Ok` when it is.
pub fn check(pid: u32, pidfd: Option<i32>, name: &str) -> Result<(), String> {
    check_with(pid, pidfd, name, &dirs(), &Chain::ede(), &System { space_of: &space_of })
}

/// [`check`] over `dirs`, `chain` and `procs` of the caller's (a test's).
pub fn check_with(pid: u32, pidfd: Option<i32>, name: &str, dirs: &[PathBuf], chain: &Chain, procs: &dyn Procs) -> Result<(), String> {
    if pid == 0 {
        return Err("no process id for the peer".into());
    }
    let still = procs.hold(pid, pidfd).ok_or_else(|| format!("pid {pid} is gone"))?;
    let verdict = judge(&procs.facts(pid), name, dirs, name == chain.shell).map_err(|why| format!("pid {pid} {why}"))?;
    if verdict == Verdict::NonDumpable {
        supervised(pid, dirs, chain, procs).map_err(|why| format!("pid {pid} (non-dumpable) {why}"))?;
    }
    if let Some(space) = procs.space_of(pid) {
        return Err(format!("pid {pid} runs in agent space {}", space.as_str()));
    }
    if !still(pid) {
        return Err(format!("pid {pid} ended while it was checked"));
    }
    Ok(())
}

/// A non-dumpable peer is the shell only as the child of its genuine
/// supervisor ([`UI`], fully checked, its command line `supervise --
/// <installed shell>`), itself the compositor's child; both held while
/// read. The cgroup and the scope are no identity here: the shell's scope
/// sits in `session.slice`, delegated to the uid.
fn supervised(pid: u32, dirs: &[PathBuf], chain: &Chain, procs: &dyn Procs) -> Result<(), String> {
    let supervisor = procs.ppid(pid).filter(|p| *p > 1).ok_or("has no parent")?;
    let still = procs.hold(supervisor, None).ok_or("has a parent that is gone")?;
    match judge(&procs.facts(supervisor), chain.ui, dirs, false) {
        Ok(Verdict::Installed) => {}
        Ok(Verdict::NonDumpable) | Err(_) => return Err(format!("has parent {supervisor}, not the installed {}", chain.ui)),
    }
    let cmdline = procs.cmdline(supervisor).unwrap_or_default();
    let runs_shell = matches!(cmdline.as_slice(), [_, verb, dashes, shell] if verb == "supervise" && dashes == "--" && is_installed_path(Path::new(shell), chain.shell, dirs));
    if !runs_shell {
        return Err(format!("has a supervisor that does not run the installed {}", chain.shell));
    }
    let compositor = chain.compositor.filter(|c| *c > 1).ok_or("no compositor to descend from")?;
    if procs.ppid(supervisor) != Some(compositor) {
        return Err(format!("has a supervisor the compositor (pid {compositor}) did not start"));
    }
    if let Some(space) = procs.space_of(supervisor) {
        return Err(format!("has a supervisor in agent space {}", space.as_str()));
    }
    if !still(supervisor) || procs.ppid(pid) != Some(supervisor) {
        return Err("lost its supervisor while it was checked".into());
    }
    Ok(())
}

/// What [`judge`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Its executable is the installed file.
    Installed,
    /// Its executable cannot be read: it refused ptrace (the shell the
    /// compositor started, after its first roundtrips). Only its parents
    /// can tell ([`supervised`]).
    NonDumpable,
}

/// The verdict on `facts` for eDE's `name` installed in `dirs`; a
/// non-dumpable peer is [`Verdict::NonDumpable`] when `unreadable_ok`.
pub fn judge(facts: &Facts, name: &str, dirs: &[PathBuf], unreadable_ok: bool) -> Result<Verdict, String> {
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
            Ok(Verdict::Installed)
        }
        None if unreadable_ok && facts.non_dumpable => Ok(Verdict::NonDumpable),
        None => Err(format!("is not the installed {name} (its executable cannot be read)")),
    }
}

/// #EDE-375: what an installed `exponential-ui supervise -- CMD` may run:
/// only the installed [`SHELL`] (the one component the compositor starts
/// under it), by path or by name. A build of the person's own (this
/// process not the root-owned file) supervises anything, for development.
pub fn supervisable(cmd: &str) -> Result<(), String> {
    supervisable_with(is_installed_self(), cmd, &dirs())
}

/// This process runs from a root-owned file (an installed eDE, not a build
/// of the person's own).
pub fn is_installed_self() -> bool {
    std::env::current_exe().ok().and_then(|p| std::fs::canonicalize(p).ok()).is_some_and(|p| root_owned(&p).is_some())
}

/// [`supervisable`] for an installed (`true`) or own build, over `dirs`.
pub fn supervisable_with(installed: bool, cmd: &str, dirs: &[PathBuf]) -> Result<(), String> {
    if !installed {
        return Ok(());
    }
    let path = if cmd.contains('/') { Some(PathBuf::from(cmd)) } else { dirs.iter().map(|d| d.join(cmd)).find(|p| p.is_file()) };
    match path {
        Some(path) if is_installed_path(&path, SHELL, dirs) => Ok(()),
        _ => Err(format!("the installed supervisor runs only the installed {SHELL}, not {cmd}")),
    }
}

/// `path` is the installed root-owned `name` in one of `dirs`.
pub fn is_installed_path(path: &Path, name: &str, dirs: &[PathBuf]) -> bool {
    let Ok(real) = std::fs::canonicalize(path) else { return false };
    root_owned(&real).is_some() && dirs.iter().any(|dir| std::fs::canonicalize(dir.join(name)).is_ok_and(|file| file == real))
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
        .filter(|(name, value)| loads_code(name, value))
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
    const CHAIN: Chain<'static> = Chain { shell: SHELL, ui: UI, compositor: None };

    /// The genuine root-owned file, outside a space: eDE's.
    #[test]
    fn the_installed_binary_outside_a_space_is_edes() {
        let Some((sleep, dir)) = system_sleep() else { return };
        let child = run(&sleep, &[]);
        assert_eq!(check_with(child.0.id(), None, "sleep", &[dir], &CHAIN, &System { space_of: NO_SPACE }), Ok(()));
    }

    /// Any other process of the person's (this test, an agent) is refused.
    #[test]
    fn another_process_is_refused() {
        let Some((_, dir)) = system_sleep() else { return };
        assert!(check_with(std::process::id(), None, "sleep", &[dir.clone()], &CHAIN, &System { space_of: NO_SPACE }).is_err(), "not that file");
        assert!(check_with(0, None, "sleep", &[dir], &CHAIN, &System { space_of: NO_SPACE }).is_err(), "no pid");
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
        let refused = check_with(child.0.id(), None, "sleep", &[dir.clone()], &CHAIN, &System { space_of: NO_SPACE });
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
        let refused = check_with(child.0.id(), None, "sleep", &[dir], &CHAIN, &System { space_of: in_space }).unwrap_err();
        assert!(refused.contains("agent space"), "{refused}");
    }

    /// The genuine binary started with a loader variable is refused.
    #[test]
    fn the_installed_binary_with_a_loader_variable_is_refused() {
        let Some((sleep, dir)) = system_sleep() else { return };
        let child = run(&sleep, &[("LD_LIBRARY_PATH", "/nonexistent")]);
        let refused = check_with(child.0.id(), None, "sleep", &[dir], &CHAIN, &System { space_of: NO_SPACE }).unwrap_err();
        assert!(refused.contains("LD_LIBRARY_PATH"), "{refused}");
        assert_eq!(loader_vars_in(b"HOME=/h\0LD_PRELOAD=/x.so\0LD_AUDIT=a\0"), ["LD_PRELOAD", "LD_AUDIT"]);
        let graphics = b"VK_INSTANCE_LAYERS=x\0__EGL_VENDOR_LIBRARY_DIRS=/tmp\0LIBGL_DRIVERS_PATH=/tmp\0GBM_BACKENDS_PATH=/tmp\0GIO_EXTRA_MODULES=/tmp\0GIO_LAUNCHED_DESKTOP_FILE=/a.desktop\0VK_LOADER_LAYERS_ALLOW=VK_LAYER_MESA_device_select\0VK_LOADER_LAYERS_DISABLE=nothing\0";
        assert_eq!(loader_vars_in(graphics), ["VK_INSTANCE_LAYERS", "__EGL_VENDOR_LIBRARY_DIRS", "LIBGL_DRIVERS_PATH", "GBM_BACKENDS_PATH", "GIO_EXTRA_MODULES", "VK_LOADER_LAYERS_DISABLE"], "the pins pass at their values only");
    }

    /// A process that ended is not checked as whoever has its pid next.
    #[test]
    fn an_ended_process_is_refused() {
        let Some((sleep, dir)) = system_sleep() else { return };
        let child = run(&sleep, &[]);
        let pid = child.0.id();
        drop(child);
        assert!(check_with(pid, None, "sleep", &[dir], &CHAIN, &System { space_of: NO_SPACE }).is_err());
    }

    /// A traced peer is refused; a non-dumpable one is left to its parents
    /// only where a shell is asked for.
    #[test]
    fn traced_and_unreadable_peers() {
        let dirs = [PathBuf::from("/usr/bin")];
        assert_eq!(tracer_in("Name:\tx\nTracerPid:\t4242\nUid:\t1000\n"), 4242);
        assert_eq!(tracer_in("TracerPid:\t0\n"), 0);
        let sealed = Facts { non_dumpable: true, ..Facts::default() };
        assert_eq!(judge(&sealed, SHELL, &dirs, true), Ok(Verdict::NonDumpable), "its parents decide");
        assert!(judge(&sealed, APP, &dirs, false).is_err(), "the app never refuses ptrace");
        assert!(judge(&Facts { tracer: 7, ..sealed.clone() }, SHELL, &dirs, true).unwrap_err().contains("traced"));
        assert!(judge(&Facts::default(), SHELL, &dirs, true).is_err(), "unreadable and not root's: refused");
        let own = facts(std::process::id());
        assert_eq!((own.tracer, own.non_dumpable), (0, false), "this test: readable, untraced");
    }

    /// The installed supervisor runs the installed shell only; a build of
    /// the person's own runs anything.
    #[test]
    fn the_installed_supervisor_runs_only_the_installed_shell() {
        let usr = [PathBuf::from("/usr/bin")];
        assert!(supervisable_with(true, "/tmp/evil", &usr).unwrap_err().contains("only the installed exponential-shell"));
        assert!(supervisable_with(true, "/usr/bin/sleep", &usr).is_err(), "another installed binary");
        assert!(supervisable_with(true, "exponential-shell-nowhere", &usr).is_err());
        assert_eq!(supervisable_with(false, "/tmp/evil", &usr), Ok(()), "a development build");
        let Some((sleep, dir)) = system_sleep() else { return };
        // `sleep` stands in for the shell under its own name only through
        // is_installed_path: the name check is the shell's.
        assert!(is_installed_path(&sleep, "sleep", &[dir.clone()]));
        assert!(!is_installed_path(Path::new("/tmp/evil"), "sleep", &[dir]));
    }

    /// A process table of the test's: pid -> (facts, ppid, cmdline, space).
    struct Fake(std::collections::HashMap<u32, (Facts, u32, Vec<String>, bool)>);

    impl Procs for Fake {
        fn facts(&self, pid: u32) -> Facts {
            self.0.get(&pid).map(|p| p.0.clone()).unwrap_or_default()
        }
        fn ppid(&self, pid: u32) -> Option<u32> {
            self.0.get(&pid).map(|p| p.1)
        }
        fn cmdline(&self, pid: u32) -> Option<Vec<String>> {
            self.0.get(&pid).map(|p| p.2.clone())
        }
        fn space_of(&self, pid: u32) -> Option<SpaceId> {
            self.0.get(&pid).filter(|p| p.3).and_then(|_| SpaceId::new("space-1").ok())
        }
        fn hold(&self, pid: u32, _pidfd: Option<i32>) -> Option<Box<dyn Fn(u32) -> bool>> {
            self.0.contains_key(&pid).then(|| Box::new(|_| true) as Box<dyn Fn(u32) -> bool>)
        }
    }

    /// The compositor (10) started the supervisor (20, the installed `ui`
    /// stand-in `sleep`, running `supervise -- <installed shell stand-in>`),
    /// which started the non-dumpable shell (30).
    fn chain_table() -> Option<(Fake, PathBuf, Chain<'static>)> {
        use std::os::unix::fs::MetadataExt;
        let (sleep, dir) = system_sleep()?;
        let shell = std::fs::canonicalize(dir.join("true")).ok().filter(|p| root_owned(p).is_some())?;
        let meta = std::fs::metadata(&sleep).ok()?;
        let supervisor = Facts { exe: Some((meta.dev(), meta.ino(), sleep.clone(), meta.uid(), meta.mode())), same_userns: true, ..Facts::default() };
        let sealed = Facts { non_dumpable: true, ..Facts::default() };
        let argv = vec![sleep.display().to_string(), "supervise".into(), "--".into(), shell.display().to_string()];
        let table = [(10, (Facts { non_dumpable: true, ..Facts::default() }, 1, vec![], false)), (20, (supervisor, 10, argv, false)), (30, (sealed, 20, vec![], false))];
        Some((Fake(table.into_iter().collect()), dir, Chain { shell: "true", ui: "sleep", compositor: Some(10) }))
    }

    /// #EDE-375: the real chain passes; a non-dumpable peer with another
    /// parent, under a genuine supervisor the compositor did not start, or
    /// under one that runs something else is refused.
    #[test]
    fn a_non_dumpable_shell_is_known_by_its_supervisor_and_the_compositor() {
        let Some((mut fake, dir, chain)) = chain_table() else { return };
        let dirs = [dir];
        assert_eq!(check_with(30, None, "true", &dirs, &chain, &fake), Ok(()), "compositor -> supervisor -> shell");
        assert!(check_with(30, None, APP, &dirs, &chain, &fake).is_err(), "a non-dumpable peer is never the app");

        let mut other_parent = fake.0.clone();
        other_parent.get_mut(&30).unwrap().1 = 10;
        let refused = check_with(30, None, "true", &dirs, &chain, &Fake(other_parent)).unwrap_err();
        assert!(refused.contains("not the installed sleep"), "{refused}");

        let mut by_hand = fake.0.clone();
        by_hand.get_mut(&20).unwrap().1 = 99;
        let refused = check_with(30, None, "true", &dirs, &chain, &Fake(by_hand)).unwrap_err();
        assert!(refused.contains("did not start"), "{refused}");

        let mut evil = fake.0.clone();
        evil.get_mut(&20).unwrap().2[3] = "/tmp/evil".into();
        let refused = check_with(30, None, "true", &dirs, &chain, &Fake(evil)).unwrap_err();
        assert!(refused.contains("does not run the installed"), "{refused}");

        let mut preloaded = fake.0.clone();
        preloaded.get_mut(&20).unwrap().0.loader_vars = vec!["LD_PRELOAD".into()];
        assert!(check_with(30, None, "true", &dirs, &chain, &Fake(preloaded)).is_err(), "a preloaded supervisor");

        let mut in_space = fake.0.clone();
        in_space.get_mut(&20).unwrap().3 = true;
        assert!(check_with(30, None, "true", &dirs, &chain, &Fake(in_space)).is_err(), "a supervisor in a space");

        assert!(check_with(30, None, "true", &dirs, &Chain { compositor: None, ..chain }, &fake).is_err(), "no compositor known");
        fake.0.get_mut(&30).unwrap().0.tracer = 5;
        assert!(check_with(30, None, "true", &dirs, &chain, &fake).is_err(), "a traced shell");
    }
}
