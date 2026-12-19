//! #EDE-375: whether the process on the other end of the holder bus is
//! eDE's own: the installed binary the compositor starts (the shell, the
//! app), and not inside an agent space.
//!
//! The holder bus checks only the peer's uid, and every process of the
//! person's has it, agents and agent-space apps included. Both ends ask
//! this as well. The holder (the app) serves pages, their events, Stop,
//! Answer and the voice acts only to [`SHELL`]. The shell draws a page,
//! and sends it input, only from [`APP`].
//!
//! A process is an installed binary as the compositor's `peer::Installed`
//! decides it: its executable IS the root-owned file at that name, in
//! `/usr/bin`, `/usr/libexec` or beside this process, where no part of the
//! way is writable by the group or others, and it runs in this user
//! namespace. A copy, a rename, a symlink to another file, or a build of
//! the person's own is not. The genuine binary run inside an agent space is
//! refused too ([`space_of`]: the space's slice in its or an ancestor's
//! cgroup, or its environment pointing into a space's directory). As with
//! the compositor, code injected into the genuine binary (a preload, a
//! tracer) is not caught here (the compositor's design 2).

use std::path::{Path, PathBuf};

use crate::SpaceId;

/// eDE's shell, the bus's only client for pages.
pub const SHELL: &str = "exponential-shell";
/// eDE's component, the only holder whose pages the shell draws.
pub const APP: &str = "exponential-app";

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

/// Why `pid` is not eDE's `name` here, or `Ok` when it is.
pub fn check(pid: u32, name: &str) -> Result<(), String> {
    check_with(pid, name, &dirs(), &space_of)
}

/// [`check`] over `dirs` and a space lookup of the caller's (a test's).
pub fn check_with(pid: u32, name: &str, dirs: &[PathBuf], space_of: &dyn Fn(u32) -> Option<SpaceId>) -> Result<(), String> {
    if pid == 0 {
        return Err("no process id for the peer".into());
    }
    if !is_installed(pid, name, dirs) {
        return Err(format!("pid {pid} is not the installed {name}"));
    }
    if let Some(space) = space_of(pid) {
        return Err(format!("pid {pid} runs in agent space {}", space.as_str()));
    }
    Ok(())
}

/// The agent space `pid` (or a process it descends from) runs in, by its
/// cgroup or its environment, as a client can tell without the compositor.
pub fn space_of(pid: u32) -> Option<SpaceId> {
    if let Some((_, space, _)) = crate::process::space_by_cgroup(pid) {
        return Some(space);
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let display = std::env::var("WAYLAND_DISPLAY").ok()?;
    let spaces = crate::spaces_path(Path::new(&runtime), &display);
    crate::process::space_by_environment(pid, &spaces).map(|(space, _)| space)
}

/// Is `pid`'s executable the root-owned file `name` in one of `dirs` (or
/// one an upgrade replaced while it ran), in this user namespace?
#[cfg(target_os = "linux")]
pub fn is_installed(pid: u32, name: &str, dirs: &[PathBuf]) -> bool {
    use std::os::unix::fs::MetadataExt;
    let link = format!("/proc/{pid}/exe");
    let (Ok(meta), Ok(path)) = (std::fs::metadata(&link), std::fs::read_link(&link)) else { return false };
    if !same_userns(pid) {
        return false;
    }
    let exe = (meta.dev(), meta.ino());
    dirs.iter().map(|dir| dir.join(name)).any(|file| {
        let real = std::fs::canonicalize(&file).unwrap_or(file);
        root_owned(&real) == Some(exe) || (meta.uid() == 0 && meta.mode() & 0o022 == 0 && path == PathBuf::from(format!("{} (deleted)", real.display())))
    })
}

/// No `/proc` elsewhere: nothing is eDE's.
#[cfg(not(target_os = "linux"))]
pub fn is_installed(_pid: u32, _name: &str, _dirs: &[PathBuf]) -> bool {
    false
}

#[cfg(target_os = "linux")]
fn same_userns(pid: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    let ours = std::fs::metadata("/proc/self/ns/user");
    let theirs = std::fs::metadata(format!("/proc/{pid}/ns/user"));
    matches!((ours, theirs), (Ok(a), Ok(b)) if (a.dev(), a.ino()) == (b.dev(), b.ino()))
}

/// `(st_dev, st_ino)` of `path` when it is a regular file root owns, under
/// directories root owns, with nothing on the way writable by the group or
/// others.
#[cfg(unix)]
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
    fn system_sleep() -> Option<PathBuf> {
        ["/usr/bin/sleep", "/bin/sleep"].iter().map(PathBuf::from).find(|p| root_owned(&std::fs::canonicalize(p).unwrap_or(p.clone())).is_some())
    }

    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// A file just copied can be busy for a moment (another test's fork
    /// still holds it open for writing): retried.
    fn run(path: &Path) -> Child {
        for _ in 0..50 {
            match std::process::Command::new(path).arg("30").spawn() {
                Ok(child) => return Child(child),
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
        let Some(sleep) = system_sleep() else { return };
        let dir = std::fs::canonicalize(&sleep).unwrap().parent().unwrap().to_path_buf();
        let child = run(&sleep);
        assert_eq!(check_with(child.0.id(), "sleep", &[dir], NO_SPACE), Ok(()));
    }

    /// Any other process of the person's (this test, an agent) is refused.
    #[test]
    fn another_process_is_refused() {
        let Some(sleep) = system_sleep() else { return };
        let dir = std::fs::canonicalize(&sleep).unwrap().parent().unwrap().to_path_buf();
        assert!(check_with(std::process::id(), "sleep", &[dir.clone()], NO_SPACE).is_err(), "not that file");
        assert!(check_with(0, "sleep", &[dir], NO_SPACE).is_err(), "no pid");
    }

    /// A copy of the genuine binary the person owns is not it.
    #[test]
    fn a_copy_is_refused() {
        let Some(sleep) = system_sleep() else { return };
        let dir = std::env::temp_dir().join(format!("ede-installed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("sleep");
        std::fs::copy(&sleep, &copy).unwrap();
        let child = run(&copy);
        let refused = check_with(child.0.id(), "sleep", &[dir.clone()], NO_SPACE);
        drop(child);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(refused.is_err(), "a file the person owns");
    }

    /// The genuine binary inside an agent space is refused.
    #[test]
    fn the_installed_binary_in_an_agent_space_is_refused() {
        let Some(sleep) = system_sleep() else { return };
        let dir = std::fs::canonicalize(&sleep).unwrap().parent().unwrap().to_path_buf();
        let child = run(&sleep);
        let in_space: &dyn Fn(u32) -> Option<SpaceId> = &|_| SpaceId::new("space-2").ok();
        let refused = check_with(child.0.id(), "sleep", &[dir], in_space).unwrap_err();
        assert!(refused.contains("agent space"), "{refused}");
    }
}
