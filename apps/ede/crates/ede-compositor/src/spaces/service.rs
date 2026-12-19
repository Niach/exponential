//! App-wrappers.md 17: service spaces. A space can belong to a service (a
//! wrapper instance, [`ede_protocol::ServiceOwner`]) instead of a session.
//! The compositor learns no wrapper concept: one second owner kind, bound
//! at the mint, and these rules.
//!
//! 1. **The minted grant.** Only a `[space]` grant the ROOT principal
//!    minted with a [`ServiceGrant`] (key, label, the pinned launch, the
//!    stop grace) makes a service's space, of that key alone; computer use
//!    mints none and deletes no profile. A grant without it reaches no
//!    service's space at all, not even one of its own session
//!    ([`Ede::service_space_refused`]). The pinned program is an absolute
//!    path (the pin binds a file, not a name on `PATH`). No plain grant is
//!    minted on a wrapper's session (the `wrapper-` namespace, or one that
//!    has or had a binding), and no binding on a session that holds a
//!    plain grant or that computer use made; computer use never lists,
//!    captures or destroys a service's space, and only bound grants keep
//!    one from lapsing. Who mints for a real wrapper is not built yet
//!    (#EDE-373: a SignedDaemon-examined connection's narrow role); here
//!    only Root does.
//! 2. **Quota.** `[spaces] wrappers` of them at once (default 0 = none), never
//!    counted against the agents' spaces, never on the give-way list
//!    ([`super::full`]) and never making an agent's space give way.
//! 3. **Profile.** Its `XDG_CONFIG/DATA/STATE/CACHE_HOME` and its `HOME` are
//!    in `$XDG_DATA_HOME/exponential-desktop/wrapper-homes/<sha256(key)>`
//!    (0700), kept across its spaces and the compositor's restarts:
//!    [`super::close`] never touches it; only
//!    [`ede_protocol::Request::DeleteServiceProfile`] deletes it, through
//!    the directory opened without following links ([`delete_profile`]).
//!    Every directory of it is opened without following a link and must be
//!    the user's with mode 0700 ([`open_profile`]); the data directory
//!    above the root the user's and closed to others. One live space per
//!    key; a closed space's app that has not ended still holds it
//!    ([`WRAPPER_BUSY`]).
//! 4. **Launch lock.** The grant pins the one launch (program, arguments,
//!    pinned settings, directory): any other is refused ([`WRAPPER_SPACE`]),
//!    and so is a second one while its app runs. The pin is the grant's,
//!    not the space's: a new space of the key runs nothing else.
//! 5. **Launch extras.** The pinned settings are the language and the
//!    theme, from an allowlist of names and value shapes
//!    ([`pinned_refused`]), checked at the mint and at the launch. The
//!    accessibility switches above all stay the compositor's. Its search
//!    paths are the system's ([`super::launch::SERVICE_SEARCH_PATHS`]),
//!    never the person's, and it gets no `XCURSOR_PATH`.
//! 6. **Stops.** The app is held by a pidfd from its spawn ([`AppProcess`]).
//!    Every stop, `stop_app` and every close (a lapse or revoke of the
//!    grant, `destroy_space`, the person's Stop), is SIGTERM through the
//!    pidfd and to what its scope holds, the grant's grace, then SIGKILL
//!    and `cgroup.kill`; the space closes once the app has ended. At the
//!    compositor's exit all wrapper apps together get [`EXIT_GRACE`].
//!    An app that cannot be held by a pidfd is killed and its launch fails.
//!    A scope that never empties is killed again every tick (also SIGKILL
//!    to each of its processes through a pidfd: no `cgroup.kill` before
//!    Linux 5.14); after [`STUCK_AFTER`] tries the app is stuck: its stop
//!    answers [`WRAPPER_STUCK`], its space closes, its key stays held.
//!    Nothing is written to a scope or signalled through it unless it is a
//!    `*.scope` of a space slice directly under this compositor's slice of
//!    all spaces, reached through no link ([`scope_aimed`]); a child cgroup
//!    its app made in it is killed with it.
//!    **Residual:** the app runs as the person's uid and can move its
//!    children out of the scope into any cgroup of their `user@.service`:
//!    those escape the forced stop and the key rule. Both are
//!    accident-grade, like the space itself.
//! 7. **Release.** The key and the lock go once the app's pid has ended AND
//!    its launch's scope is empty (`cgroup.events`): a launcher that forks
//!    and exits, or a helper that outlives the app, keeps them.
//!    **Limit:** without a systemd user manager launches have no scope, and
//!    the pid is the app: what it forked and left running does not hold
//!    the key (the close still ends its process group).
//!
//! **What this is NOT (a known hole, #EDE-145).** An agent's shell runs as
//! the same user and can READ a wrapper's profile (its cookies and tokens):
//! the 0700 mode keeps other users out, not the person's own processes, and
//! the space guard does not cover files. Wrapper profiles are out of
//! agents' reach only once agent sessions are sandboxed (#EDE-145); that is
//! a condition before any wrapper runs on a real login. Until then
//! `[spaces] wrappers` stays 0: with the consent gate off, any same-user
//! process holding the token file counts as Root.

use std::{
    ffi::{CStr, CString, OsString},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::{Path, PathBuf},
    time::Duration,
};

use ede_protocol::{AppStopped, ErrorCode, Failure, ServiceGrant, ServicePin, SessionId, SpaceInfo, StopOutcome, STOP_GRACE_MS, WRAPPER_BUSY, WRAPPER_RUNS, WRAPPER_SPACE, WRAPPER_STUCK};
use sha2::{Digest, Sha256};
use smithay::reexports::{
    calloop::{
        generic::Generic,
        timer::{TimeoutAction, Timer},
        Interest, Mode, PostAction, RegistrationToken,
    },
    rustix::{
        event::{poll, PollFd, PollFlags, Timespec},
        process::{pidfd_open, pidfd_send_signal, Pid, PidfdFlags, Signal},
    },
};

use super::scope::{Caller, Reply};
use crate::{desk::DeskId, state::Ede};

/// The profile's directories, by the variable that names each.
pub const PROFILE: [(&str, &str); 4] = [("XDG_CONFIG_HOME", "config"), ("XDG_CACHE_HOME", "cache"), ("XDG_DATA_HOME", "data"), ("XDG_STATE_HOME", "state")];

/// The profile's `HOME` (#494: a wrapped app's dotfiles, `~/.pki` and
/// what it reads by `HOME` are its own, never the person's).
pub const HOME: &str = "home";

/// The reader on #494: how deep [`delete_profile`] descends; a profile
/// nested deeper is refused and kept (a descriptor per level).
pub const MAX_DEPTH: usize = 128;

/// #494 re-review 1: how many times a stop's kill is tried again (once a
/// tick, after the grace) before the app is taken as stuck: its stop is
/// answered [`WRAPPER_STUCK`], its space closes, its key stays held.
pub const STUCK_AFTER: u32 = ede_protocol::STOP_STUCK_MS / 1_000;

/// Where wrapper profiles live, from the compositor's environment `var`:
/// `$XDG_DATA_HOME/exponential-desktop/wrapper-homes` (an absolute
/// `XDG_DATA_HOME`, else `$HOME/.local/share`). `None` = no home at all:
/// no service space can be made.
pub fn wrapper_homes_root(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let data = var("XDG_DATA_HOME").map(PathBuf::from).filter(|dir| dir.is_absolute()).or_else(|| var("HOME").map(PathBuf::from).filter(|home| home.is_absolute()).map(|home| home.join(".local/share")))?;
    Some(data.join("exponential-desktop").join("wrapper-homes"))
}

/// A profile's directory name: the key's sha256, hex. A key is never a path.
pub fn profile_name(key: &str) -> String {
    Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn refused(message: String) -> Failure {
    Failure::new(ErrorCode::Forbidden, &message)
}

fn cstr(name: &str) -> CString {
    CString::new(name).expect("no NUL in a profile's names")
}

/// `name` under the directory `at`, opened as a directory without
/// following a link.
fn open_dir_at(at: &OwnedFd, name: &CStr) -> std::io::Result<OwnedFd> {
    // SAFETY: a plain syscall on a descriptor we own and a NUL-terminated name.
    let fd = unsafe { libc::openat(at.as_raw_fd(), name.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a new descriptor, ours alone.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn open_dir(path: &Path) -> std::io::Result<OwnedFd> {
    let path = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    // SAFETY: as above.
    let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: as above.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn mkdir_at(at: &OwnedFd, name: &CStr) -> std::io::Result<()> {
    // SAFETY: as above. mkdirat never follows a link in its last component.
    if unsafe { libc::mkdirat(at.as_raw_fd(), name.as_ptr(), 0o700) } < 0 {
        let e = std::io::Error::last_os_error();
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(e);
        }
    }
    Ok(())
}

/// The opened directory is the user's own, with mode 0700.
fn owned_0700(fd: &OwnedFd, shown: &Path) -> Result<(), Failure> {
    // SAFETY: fstat fills a zeroed stat for a descriptor we own.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } < 0 {
        return Err(refused(format!("{}: {}", shown.display(), std::io::Error::last_os_error())));
    }
    // SAFETY: geteuid cannot fail.
    let me = unsafe { libc::geteuid() };
    if st.st_uid != me {
        return Err(refused(format!("{} is not the user's own (owner {}): a wrapper profile is refused", shown.display(), st.st_uid)));
    }
    if st.st_mode & 0o7777 != 0o700 {
        return Err(refused(format!("{} has mode {:o}, not 0700: a wrapper profile open to others is refused", shown.display(), st.st_mode & 0o7777)));
    }
    Ok(())
}

/// The opened directory is the user's own and nobody else may write in it
/// (the data directory above the profiles' root, #494 review 13: whoever
/// may rename entries there could swap the root).
fn owned_closed(fd: &OwnedFd, shown: &Path) -> Result<(), Failure> {
    // SAFETY: as in [`owned_0700`].
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } < 0 {
        return Err(refused(format!("{}: {}", shown.display(), std::io::Error::last_os_error())));
    }
    // SAFETY: geteuid cannot fail.
    let me = unsafe { libc::geteuid() };
    if st.st_uid != me {
        return Err(refused(format!("{} is not the user's own (owner {}): no wrapper profile under it", shown.display(), st.st_uid)));
    }
    // Group-writable passes for the user's own group alone (a umask of 002
    // with a group per user, as Debian and Ubuntu make them).
    // SAFETY: getegid cannot fail.
    let group = unsafe { libc::getegid() };
    if st.st_mode & 0o002 != 0 || (st.st_mode & 0o020 != 0 && st.st_gid != group) {
        return Err(refused(format!("{} has mode {:o}: others may write in it, no wrapper profile under it", shown.display(), st.st_mode & 0o7777)));
    }
    Ok(())
}

fn opened(result: std::io::Result<OwnedFd>, shown: &Path) -> Result<OwnedFd, Failure> {
    result.map_err(|e| match e.raw_os_error() {
        Some(libc::ELOOP) | Some(libc::ENOTDIR) => refused(format!("{} is a symbolic link or no directory: a wrapper profile is refused", shown.display())),
        _ => Failure::new(ErrorCode::Unavailable, &format!("{}: {e}", shown.display())),
    })
}

/// The wrapper homes' root, made if missing (0700) and checked: opened
/// without following a link, the user's, 0700.
fn open_root(root: &Path) -> Result<OwnedFd, Failure> {
    if let Some(parent) = root.parent() {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(parent).map_err(|e| Failure::new(ErrorCode::Unavailable, &format!("{}: {e}", parent.display())))?;
        let shown = parent;
        let parent = opened(open_dir(parent), parent)?;
        owned_closed(&parent, shown)?;
        let name = cstr(&root.file_name().expect("the root has a name").to_string_lossy());
        mkdir_at(&parent, &name).map_err(|e| Failure::new(ErrorCode::Unavailable, &format!("{}: {e}", root.display())))?;
        let fd = opened(open_dir_at(&parent, &name), root)?;
        owned_0700(&fd, root)?;
        return Ok(fd);
    }
    Err(Failure::new(ErrorCode::Unavailable, "no directory for wrapper profiles"))
}

/// Service `key`'s profile under `root`, made if missing: its directory
/// and the five below it (the four XDG ones and [`HOME`]), each opened without following a link, the
/// user's, 0700. Its path back; refused (`forbidden`) when any of it is a
/// link, someone else's or open to others. Accident-grade like the rest of
/// a space (see the module's doc): the path is used after the check.
pub fn open_profile(root: &Path, key: &str) -> Result<PathBuf, Failure> {
    let root_fd = open_root(root)?;
    let name = profile_name(key);
    let path = root.join(&name);
    mkdir_at(&root_fd, &cstr(&name)).map_err(|e| Failure::new(ErrorCode::Unavailable, &format!("{}: {e}", path.display())))?;
    let profile = opened(open_dir_at(&root_fd, &cstr(&name)), &path)?;
    owned_0700(&profile, &path)?;
    for sub in PROFILE.iter().map(|(_, sub)| *sub).chain([HOME]) {
        let shown = path.join(sub);
        mkdir_at(&profile, &cstr(sub)).map_err(|e| Failure::new(ErrorCode::Unavailable, &format!("{}: {e}", shown.display())))?;
        let fd = opened(open_dir_at(&profile, &cstr(sub)), &shown)?;
        owned_0700(&fd, &shown)?;
    }
    Ok(path)
}

/// Makes the directory `name` under `dir` its owner's to enter: its very
/// inode, opened `O_PATH` without following a link, then changed through
/// that descriptor's `/proc` entry (a path never resolved again).
fn open_up_at(dir: &OwnedFd, name: &CStr) {
    // SAFETY: as above; O_PATH needs no permission on the directory itself.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 {
        return;
    }
    // SAFETY: a new descriptor, ours alone.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(format!("/proc/self/fd/{}", fd.as_raw_fd()), std::fs::Permissions::from_mode(0o700));
}

/// Removes everything inside the directory `dir` (at `depth` below the
/// profile, at most [`MAX_DEPTH`]), through descriptors
/// alone: a link is unlinked, never followed; a directory is entered only
/// by `openat` with `O_NOFOLLOW`. A directory its owner may not enter is
/// opened up first (a space's user manager leaves `inaccessible/` 000).
fn empty_dir(dir: &OwnedFd, depth: usize) -> std::io::Result<()> {
    if depth > MAX_DEPTH {
        return Err(std::io::Error::other(format!("nested deeper than {MAX_DEPTH} directories: not deleted")));
    }
    // fdopendir takes the descriptor: a duplicate of it.
    // SAFETY: dup of a descriptor we own.
    let dup = unsafe { libc::fcntl(dir.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
    if dup < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: fdopendir owns `dup` from here on; closedir closes it.
    let stream = unsafe { libc::fdopendir(dup) };
    if stream.is_null() {
        let e = std::io::Error::last_os_error();
        // SAFETY: fdopendir failed, so `dup` is still ours to close.
        unsafe { libc::close(dup) };
        return Err(e);
    }
    let mut names = Vec::new();
    loop {
        // SAFETY: readdir on a live stream; the entry is copied out at once.
        let entry = unsafe { libc::readdir(stream) };
        if entry.is_null() {
            break;
        }
        // SAFETY: d_name is NUL-terminated.
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }.to_owned();
        if name.as_bytes() != b"." && name.as_bytes() != b".." {
            names.push(name);
        }
    }
    // SAFETY: the stream we opened.
    unsafe { libc::closedir(stream) };
    for name in names {
        // SAFETY: fstatat into a zeroed stat, never following a link.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstatat(dir.as_raw_fd(), name.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) } < 0 {
            continue;
        }
        if st.st_mode & libc::S_IFMT == libc::S_IFDIR {
            let child = match open_dir_at(dir, &name) {
                Err(e) if e.raw_os_error() == Some(libc::EACCES) => {
                    open_up_at(dir, &name);
                    open_dir_at(dir, &name)
                }
                other => other,
            };
            match child {
                Ok(child) => empty_dir(&child, depth + 1)?,
                // Swapped for a link meanwhile: unlinked as one.
                Err(e) if matches!(e.raw_os_error(), Some(libc::ELOOP) | Some(libc::ENOTDIR)) => {
                    // SAFETY: as above.
                    if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) } < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    continue;
                }
                Err(e) => return Err(e),
            }
            // SAFETY: as above.
            if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) } < 0 {
                return Err(std::io::Error::last_os_error());
            }
        } else {
            // SAFETY: as above; a link goes, never what it names.
            if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) } < 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
    }
    Ok(())
}

/// Deletes service `key`'s profile under `root` through descriptors
/// alone ([`empty_dir`]); `false` = there was none. A profile that is a
/// link is unlinked, never followed.
pub fn delete_profile(root: &Path, key: &str) -> Result<bool, Failure> {
    let unavailable = |what: &Path, e: std::io::Error| Failure::new(ErrorCode::Unavailable, &format!("{}: {e}", what.display()));
    let root_fd = match open_dir(root) {
        Ok(fd) => fd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(unavailable(root, e)),
    };
    let name = cstr(&profile_name(key));
    let path = root.join(profile_name(key));
    match open_dir_at(&root_fd, &name) {
        Ok(profile) => {
            empty_dir(&profile, 0).map_err(|e| unavailable(&path, e))?;
            // SAFETY: as above.
            if unsafe { libc::unlinkat(root_fd.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) } < 0 {
                return Err(unavailable(&path, std::io::Error::last_os_error()));
            }
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) if matches!(e.raw_os_error(), Some(libc::ELOOP) | Some(libc::ENOTDIR)) => {
            // SAFETY: as above.
            if unsafe { libc::unlinkat(root_fd.as_raw_fd(), name.as_ptr(), 0) } < 0 {
                return Err(unavailable(&path, std::io::Error::last_os_error()));
            }
            Ok(true)
        }
        Err(e) => Err(unavailable(&path, e)),
    }
}

/// Why the caller's variable `name` = `value` is refused for a launch into
/// a service space; `None` = it is a pinned setting of the allowlist: the
/// language (`LANG`, `LC_ALL` = `C.UTF-8` or `ll[_CC].UTF-8`; `LANGUAGE`
/// = `ll[_CC]`) and the theme (`GTK_THEME` = `Adwaita[:dark]`,
/// `QT_STYLE_OVERRIDE` = `Fusion`). The output size is the space's own.
pub fn pinned_refused(name: &str, value: &str) -> Option<String> {
    let language = |v: &str| {
        let (lang, country) = v.split_once('_').map_or((v, None), |(l, c)| (l, Some(c)));
        (2..=3).contains(&lang.len()) && lang.bytes().all(|b| b.is_ascii_lowercase()) && country.is_none_or(|c| c.len() == 2 && c.bytes().all(|b| b.is_ascii_uppercase()))
    };
    let locale = |v: &str| v == "C.UTF-8" || v.strip_suffix(".UTF-8").is_some_and(language);
    let ok = match name {
        "LANG" | "LC_ALL" => locale(value),
        "LANGUAGE" => language(value),
        "GTK_THEME" => value == "Adwaita" || value == "Adwaita:dark",
        "QT_STYLE_OVERRIDE" => value == "Fusion",
        _ => return Some(format!("{WRAPPER_SPACE}: {name} is not a setting a wrapper's app may pin (LANG, LANGUAGE, LC_ALL, GTK_THEME, QT_STYLE_OVERRIDE)")),
    };
    (!ok).then(|| format!("{WRAPPER_SPACE}: {name}={value:?} is not a value it may pin"))
}

/// Why a mint of a grant bound to `service` is refused (`invalid`): a
/// service grant is `[space]` alone; its owner valid; its pin a program
/// (an absolute directory, if any) with pinned settings of the allowlist
/// ([`pinned_refused`]).
pub fn service_grant_refused(service: &ServiceGrant, capabilities: &[ede_protocol::Capability]) -> Option<String> {
    if capabilities != [ede_protocol::Capability::Space] {
        return Some("a grant bound to a service holds space and nothing else".into());
    }
    if let Some(why) = service.owner().refused() {
        return Some(why.into());
    }
    if service.pin.argv.first().is_none_or(String::is_empty) {
        return Some(format!("{WRAPPER_SPACE}: the pinned launch names no program"));
    }
    // #494 re-review 3: the pin binds a file; a bare name would be looked
    // up on the compositor's PATH at the launch (a shadow there wins).
    if !Path::new(&service.pin.argv[0]).is_absolute() {
        return Some(format!("{WRAPPER_SPACE}: the pinned program is not an absolute path ({})", service.pin.argv[0]));
    }
    if service.pin.cwd.as_deref().is_some_and(|cwd| !Path::new(cwd).is_absolute()) {
        return Some(format!("{WRAPPER_SPACE}: the pinned directory is not an absolute path"));
    }
    service.pin.env.iter().find_map(|(name, value)| pinned_refused(name, value))
}

/// The bytes a slice's cgroup `dir` holds now (`memory.current`).
pub fn memory_current(dir: &Path) -> Option<u64> {
    std::fs::read_to_string(dir.join("memory.current")).ok()?.trim().parse().ok()
}

/// A wrapper's app, held by the pidfd opened right after its spawn (its
/// parent, the compositor, has not reaped it then: the pid cannot be
/// another's yet). Every signal goes through the pidfd.
pub struct AppProcess {
    pidfd: OwnedFd,
    pub pid: u32,
    /// Its start time as read right after the spawn (diagnostics).
    pub started: Option<u64>,
}

impl AppProcess {
    /// Process `pid`, just spawned by this process and not reaped yet.
    pub fn spawned(pid: u32) -> std::io::Result<Self> {
        let started = crate::peer::stat_of(pid).map(|(start, _)| start);
        let pidfd = pidfd_open(Pid::from_raw(pid as i32).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?, PidfdFlags::empty())?;
        Ok(Self { pidfd, pid, started })
    }

    /// A test's: a pidfd and the number a process had (maybe another's now).
    #[cfg(test)]
    pub fn from_parts(pidfd: OwnedFd, pid: u32) -> Self {
        Self { pidfd, pid, started: None }
    }

    /// Sends `signal` to the app through its pidfd; `false` = it has ended
    /// (never another process, whatever has its pid now).
    pub fn signal(&self, signal: Signal) -> bool {
        pidfd_send_signal(&self.pidfd, signal).is_ok()
    }

    /// It has ended (its pidfd reads as soon as it exits).
    pub fn exited(&self) -> bool {
        let mut fds = [PollFd::new(&self.pidfd, PollFlags::IN)];
        poll(&mut fds, Some(&Timespec { tv_sec: 0, tv_nsec: 0 })).map_or(true, |ready| ready > 0)
    }

    fn watch_fd(&self) -> std::io::Result<OwnedFd> {
        self.pidfd.try_clone()
    }
}

/// Whether the cgroup `dir` still holds a process (`cgroup.events`
/// `populated 1`). A cgroup that is gone holds none.
pub fn cgroup_populated(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("cgroup.events")).is_ok_and(|events| events.lines().any(|line| line.trim() == "populated 1"))
}

/// Sends `signal` to every process of the cgroup `dir` and of its child
/// cgroups, each through a pidfd opened for it and only while it is still
/// in that cgroup (a pid read from `cgroup.procs` that ended and went to
/// another process before the pidfd was opened is skipped).
pub fn signal_cgroup(dir: &Path, signal: Signal) {
    let relative = dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let procs: String = cgroup_tree(dir).iter().filter_map(|cgroup| std::fs::read_to_string(cgroup.join("cgroup.procs")).ok()).collect::<Vec<_>>().join("\n");
    for pid in procs.lines().filter_map(|line| line.trim().parse::<i32>().ok()) {
        let Some(raw) = Pid::from_raw(pid) else { continue };
        let Ok(pidfd) = pidfd_open(raw, PidfdFlags::empty()) else { continue };
        // The pidfd pins the process: is it the one in this cgroup?
        let inside = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).is_ok_and(|cgroup| cgroup.lines().any(|line| line.trim_end().ends_with(&format!("/{relative}")) || line.contains(&format!("/{relative}/"))));
        if inside {
            let _ = pidfd_send_signal(&pidfd, signal);
        }
    }
}

/// #494 re-review 4, by its name alone (at the spawn, before systemd has
/// made it): `scope` is a `*.scope` of a `*.slice` directly under
/// `within` (this compositor's slice of all spaces), both absolute with
/// no `.` or `..`.
pub fn scope_named(scope: &Path, within: &Path) -> bool {
    use std::path::Component;
    let plain = |p: &Path| p.is_absolute() && p.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
    let named = |p: Option<&Path>, end: &str| p.and_then(Path::file_name).and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(end) && n.len() > end.len());
    let slice = scope.parent();
    plain(scope) && plain(within) && named(Some(scope), ".scope") && named(slice, ".slice") && slice.and_then(Path::parent) == Some(within)
}

/// #494 re-review 4: whether anything may be written to the cgroup
/// `scope` (`cgroup.kill`) or signalled through it: [`scope_named`], and
/// on disk a directory reached through no link. A live desktop's other
/// cgroups are never aimed at. Child cgroups do not matter (the reader on
/// 4c86b52c0c): the scope is delegated to the person's uid, so its app may
/// make one and move into it, and `cgroup.kill` takes the whole subtree.
pub fn scope_aimed(scope: &Path, within: &Path) -> bool {
    scope_named(scope, within) && std::fs::canonicalize(scope).is_ok_and(|real| real == scope) && std::fs::symlink_metadata(scope).is_ok_and(|m| m.file_type().is_dir())
}

/// How deep [`signal_cgroup`] looks into a scope's child cgroups.
const CGROUP_DEPTH: usize = 16;

/// The cgroup `dir` and its child cgroups (directories, never through a
/// link), down to [`CGROUP_DEPTH`].
fn cgroup_tree(dir: &Path) -> Vec<PathBuf> {
    let mut found = vec![dir.to_path_buf()];
    let mut at = 0;
    let mut depth = vec![0usize];
    while at < found.len() {
        if depth[at] < CGROUP_DEPTH {
            if let Ok(entries) = std::fs::read_dir(&found[at]) {
                for entry in entries.flatten() {
                    if entry.file_type().is_ok_and(|t| t.is_dir()) {
                        found.push(entry.path());
                        depth.push(depth[at] + 1);
                    }
                }
            }
        }
        at += 1;
    }
    found
}

/// A stop under way ([`ede_protocol::Request::StopApp`], or a close).
struct Stopping {
    /// Who waits for the answer: the first caller and every joined one
    /// (none for a close's stop).
    waiters: Vec<Caller>,
    /// SIGKILL went (once).
    killed: bool,
    timer: Option<RegistrationToken>,
}

/// A service space's running app: in a live space (`desk`) or of one that
/// closed and has not ended yet (it still holds the key).
pub struct ServiceApp {
    pub key: String,
    pub desk: Option<DeskId>,
    pub process: AppProcess,
    /// Its launch's systemd scope (cgroup directory); `None` = launches run
    /// without scopes: the pid is the app.
    pub scope: Option<PathBuf>,
    /// This compositor's slice of all spaces, where `scope` must lie
    /// ([`scope_aimed`]).
    within: Option<PathBuf>,
    /// The kills tried again after the grace ([`STUCK_AFTER`]).
    kills: u32,
    /// It did not end after [`STUCK_AFTER`] kills: its space is closed, its
    /// key held until its scope empties ([`WRAPPER_STUCK`]).
    pub stuck: bool,
    /// Its pidfd reported the exit (helpers may still run in its scope).
    pid_ended: bool,
    watch: Option<RegistrationToken>,
    stopping: Option<Stopping>,
    /// Its space closes once it has ended (a close asked during its run).
    close_after: bool,
    /// Told apart from a later app of the same key in the callbacks.
    serial: u64,
}

impl ServiceApp {
    /// Its key may go: its pid has ended, and its scope holds nothing.
    fn released(&self) -> bool {
        self.pid_ended && self.scope.as_deref().is_none_or(|scope| !cgroup_populated(scope))
    }

    /// Its scope, when it passes [`scope_aimed`] now (else a warning:
    /// nothing is written to it or signalled through it).
    fn aimed(&self) -> Option<&Path> {
        let scope = self.scope.as_deref()?;
        if self.within.as_deref().is_some_and(|within| scope_aimed(scope, within)) {
            return Some(scope);
        }
        if scope.exists() {
            tracing::warn!("a wrapper's app {}: its scope {} is not a scope of this compositor's spaces: not touched", self.process.pid, scope.display());
        }
        None
    }

    /// SIGTERM to it and to what its scope holds; `false` = nothing ran.
    fn terminate(&mut self) -> bool {
        if !self.pid_ended && (self.process.exited() || !self.process.signal(Signal::TERM)) {
            self.pid_ended = true;
        }
        let scoped = self.scope.as_deref().is_some_and(cgroup_populated);
        if let Some(scope) = self.aimed().filter(|_| scoped) {
            signal_cgroup(scope, Signal::TERM);
        }
        !self.pid_ended || scoped
    }

    /// SIGKILL to it, and to its scope: `cgroup.kill` and SIGKILL to each
    /// of its processes through a pidfd (no `cgroup.kill` before Linux
    /// 5.14).
    fn kill(&mut self) {
        if !self.pid_ended {
            self.process.signal(Signal::KILL);
        }
        if let Some(scope) = self.aimed().map(Path::to_path_buf) {
            super::slice::kill_cgroup(&scope);
            signal_cgroup(&scope, Signal::KILL);
        }
    }
}

/// What [`super::Spaces`] holds for service spaces.
#[derive(Default)]
pub struct Services {
    /// `$XDG_DATA_HOME/exponential-desktop/wrapper-homes`; `None` = no
    /// service space can be made.
    pub homes: Option<PathBuf>,
    pub apps: Vec<ServiceApp>,
    serial: u64,
    /// A test's seam: the next pidfds cannot be opened (the launch must
    /// fail closed).
    #[doc(hidden)]
    pub no_pidfd: bool,
}

/// At the compositor's exit, how long all wrapper apps together get to
/// end after SIGTERM before SIGKILL: a logout is not held up longer.
pub const EXIT_GRACE: Duration = Duration::from_secs(5);

impl Services {
    /// The compositor ends: every app gets SIGTERM, all of them together
    /// `cap` to end (their scopes empty), then SIGKILL and `cgroup.kill`.
    /// Blocks: it runs after the event loop.
    pub(crate) fn exit(&mut self, cap: Duration) {
        if self.apps.is_empty() {
            return;
        }
        let deadline = std::time::Instant::now() + cap;
        for app in &mut self.apps {
            app.terminate();
        }
        loop {
            for app in &mut self.apps {
                if !app.pid_ended && app.process.exited() {
                    app.pid_ended = true;
                }
            }
            self.apps.retain(|app| !app.released());
            if self.apps.is_empty() || std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        for app in &mut self.apps {
            tracing::warn!("a wrapper's app {} did not end within {} s of the exit: SIGKILL", app.process.pid, cap.as_secs());
            app.kill();
        }
        self.apps.clear();
    }
}

/// The grace a service's closes give its app: the minted one, clamped.
fn grace_of(stop_grace_ms: u32) -> u32 {
    stop_grace_ms.clamp(STOP_GRACE_MS.0, STOP_GRACE_MS.1)
}

impl Ede {
    /// #494 re-review 1: service `key`'s app is stuck (it did not end after
    /// its kills): the `conflict` a new space of it and its uninstall get.
    pub(crate) fn service_stuck(&self, key: &str) -> Option<Failure> {
        let app = self.spaces.services.apps.iter().find(|app| app.key == key && app.stuck)?;
        Some(Failure::new(ErrorCode::Conflict, &format!("{WRAPPER_STUCK}: its app (process {}) did not end after SIGKILL; its profile stays held until the kernel lets it go", app.process.pid)))
    }

    /// Whether service `key` is held: by a live space, or by the app of a
    /// closed one that has not ended (its pidfd and its scope).
    pub(crate) fn service_key_held(&self, key: &str) -> bool {
        self.spaces.iter().any(|s| s.service.as_ref().is_some_and(|o| o.key == key)) || self.spaces.services.apps.iter().any(|app| app.key == key)
    }

    /// The service binding of the caller's grant, while that grant lives.
    pub(crate) fn service_of_grant(&self, token: &ede_protocol::Token) -> Option<&ServiceGrant> {
        self.ipc.service_of(token, crate::ipc::now_ms())
    }

    /// Whether a connection holding `grant` may act on space `desk` at all:
    /// a service's space only with a grant bound to that service (#494 B1:
    /// a plain `[space]` grant minted for the service's session reaches
    /// nothing of it).
    pub(crate) fn service_space_refused(&self, desk: DeskId, grant: &ede_protocol::Token) -> Option<Failure> {
        let owner = self.spaces.get(desk)?.service.as_ref()?;
        match self.service_of_grant(grant) {
            Some(bound) if bound.key == owner.key => None,
            _ => Some(refused(format!("{WRAPPER_SPACE}: a service's space answers only a grant bound to that service"))),
        }
    }

    /// `create_space` of a grant bound to service `bound`: refused while
    /// wrappers are off or that many are there, while the key is held, and
    /// for a session that has a space already (of the other kind, or of
    /// another key); the same space again for the same session and key.
    /// Its profile is opened and checked before the space is made.
    pub(crate) fn service_create(&mut self, session: &SessionId, width: i32, height: i32, bound: &ServiceGrant) -> Result<SpaceInfo, Failure> {
        let owner = bound.owner();
        if let Some(why) = owner.refused() {
            return Err(Failure::new(ErrorCode::Invalid, why));
        }
        if let Some(space) = self.spaces.iter().find(|s| &s.owner == session) {
            return match &space.service {
                // A space whose close waits for its app: the key is busy until then.
                Some(o) if o.key == owner.key && self.service_closing(space.desk.id) => Err(Failure::new(ErrorCode::Conflict, &format!("{WRAPPER_BUSY}: its space closes once its app has ended"))),
                Some(o) if o.key == owner.key => Ok(self.space_info_own(space)),
                Some(_) => Err(refused(format!("{WRAPPER_SPACE}: this session's space is another service's"))),
                None => Err(refused(format!("{WRAPPER_SPACE}: this session has an agent space; a service space needs a session of its own"))),
            };
        }
        let quota = self.config.spaces.wrappers as usize;
        if quota == 0 {
            return Err(Failure::new(ErrorCode::Limit, "wrapper spaces are off ([spaces] wrappers = 0)"));
        }
        if let Some(why) = self.service_stuck(&owner.key) {
            return Err(why);
        }
        if self.service_key_held(&owner.key) {
            return Err(Failure::new(ErrorCode::Conflict, &format!("{WRAPPER_BUSY}: a space or an app that has not ended yet holds this service's profile")));
        }
        let mut keys: Vec<&str> = self.spaces.iter().filter_map(|s| s.service.as_ref().map(|o| o.key.as_str())).collect();
        keys.extend(self.spaces.services.apps.iter().map(|app| app.key.as_str()));
        keys.sort_unstable();
        keys.dedup();
        if keys.len() >= quota {
            return Err(Failure::new(ErrorCode::Limit, &format!("{quota} wrapper spaces at most ([spaces] wrappers)")));
        }
        let Some(root) = self.spaces.services.homes.clone() else { return Err(Failure::new(ErrorCode::Unavailable, "no directory for wrapper profiles (no XDG_DATA_HOME or HOME)")) };
        let profile = open_profile(&root, &owner.key)?;
        let desk = self.create_space(session.clone(), width, height)?;
        let space = self.spaces.get_mut(desk).expect("just made");
        tracing::info!("{}: a service space for {:?}", space.id.as_str(), owner.label);
        space.service = Some(owner);
        space.profile = Some(profile);
        space.stop_grace_ms = grace_of(bound.stop_grace_ms);
        Ok(self.space_info_own(self.spaces.get(desk).expect("just made")))
    }

    /// A launch into service space `desk` by a grant bound to `bound`:
    /// refused while its app runs, and unless it is exactly the launch the
    /// grant pins. The profile is checked again. `Ok(None)` = not a
    /// service space.
    pub(crate) fn service_launch_check(&self, desk: DeskId, launch: &ServicePin, bound: Option<&ServiceGrant>) -> Result<Option<PathBuf>, Failure> {
        let Some(space) = self.spaces.get(desk) else { return Ok(None) };
        let Some(owner) = &space.service else { return Ok(None) };
        let Some(bound) = bound.filter(|b| b.key == owner.key) else { return Err(refused(format!("{WRAPPER_SPACE}: a service's space answers only a grant bound to that service"))) };
        if let Some(app) = self.spaces.services.apps.iter().find(|app| app.desk == Some(desk)) {
            return Err(Failure::new(ErrorCode::Conflict, &format!("{WRAPPER_RUNS}: its app (process {}) runs; one app per wrapper space", app.process.pid)));
        }
        if &bound.pin != launch {
            return Err(refused(format!("{WRAPPER_SPACE}: only the launch its grant pins starts here ({})", bound.pin.argv.first().map_or("", String::as_str))));
        }
        for (name, value) in &launch.env {
            if let Some(why) = pinned_refused(name, value) {
                return Err(Failure::new(ErrorCode::Invalid, &why));
            }
        }
        let root = self.spaces.services.homes.clone().ok_or_else(|| Failure::new(ErrorCode::Unavailable, "no directory for wrapper profiles"))?;
        open_profile(&root, &owner.key).map(Some)
    }

    /// Right after the spawn of `pid` into service space `desk` (not
    /// reaped yet), in the scope `scope` when launches run in scopes: the
    /// app held by its pidfd and watched for its exit. Its start time
    /// back. `Err` = it cannot be held: the caller kills it and the launch
    /// fails (fail closed: an app nothing holds would leave the lock and
    /// the key free).
    pub(crate) fn service_spawned(&mut self, desk: DeskId, pid: u32, scope: Option<(PathBuf, PathBuf)>) -> Result<Option<u64>, String> {
        let key = self.spaces.get(desk).and_then(|s| s.service.as_ref()).map(|o| o.key.clone()).ok_or("not a service space")?;
        // #494 re-review 4: a scope this compositor may aim at, or no start.
        if let Some((scope, within)) = scope.as_ref().filter(|(scope, within)| !scope_named(scope, within)) {
            return Err(format!("a wrapper's app {pid}: its scope {} is not one of this compositor's spaces ({}): not started", scope.display(), within.display()));
        }
        let (scope, within) = scope.unzip();
        let process = if self.spaces.services.no_pidfd { Err(std::io::Error::other("no pidfd (a test's seam)")) } else { AppProcess::spawned(pid) };
        let process = process.map_err(|e| format!("a wrapper's app {pid} cannot be held by a pidfd ({e}): not started"))?;
        let started = process.started;
        self.spaces.services.serial += 1;
        let serial = self.spaces.services.serial;
        let watch = process.watch_fd().ok().and_then(|fd| {
            self.loop_handle
                .insert_source(Generic::new(fd, Interest::READ, Mode::OneShot), move |_, _, state| {
                    state.service_pid_ended(serial);
                    Ok(PostAction::Remove)
                })
                .ok()
        });
        self.spaces.services.apps.push(ServiceApp { key, desk: Some(desk), process, scope, within, kills: 0, stuck: false, pid_ended: false, watch, stopping: None, close_after: false, serial });
        Ok(started)
    }

    /// Whether service space `desk`'s close waits for its app.
    pub(crate) fn service_closing(&self, desk: DeskId) -> bool {
        self.spaces.services.apps.iter().any(|app| app.desk == Some(desk) && app.close_after)
    }

    /// `stop_app` of service space `desk`'s grant: SIGTERM through the
    /// pidfd (and to what its scope holds), the grace, then SIGKILL (and
    /// `cgroup.kill`); the answer once the app has ended and its scope is
    /// empty. A second call joins a stop under way.
    pub(crate) fn service_stop(&mut self, desk: DeskId, grace_ms: u32, caller: Caller) -> Reply {
        if self.spaces.get(desk).is_none_or(|s| s.service.is_none()) {
            return Err(Failure::new(ErrorCode::Forbidden, "stop_app is a service space's op"));
        }
        match self.service_begin_stop(desk, grace_ms, Some(caller)) {
            true => Ok(None),
            false => Ok(Some((serde_json::to_value(AppStopped { stopped: StopOutcome::AlreadyEnded }).unwrap(), None))),
        }
    }

    /// Starts (or joins) the stop of service space `desk`'s app; `false` =
    /// none runs (nothing to wait for).
    fn service_begin_stop(&mut self, desk: DeskId, grace_ms: u32, caller: Option<Caller>) -> bool {
        let Some(at) = self.spaces.services.apps.iter().position(|app| app.desk == Some(desk)) else { return false };
        let app = &mut self.spaces.services.apps[at];
        if let Some(stopping) = &mut app.stopping {
            stopping.waiters.extend(caller);
            return true;
        }
        if !app.terminate() {
            // Ended by itself before the watch said so: the slot goes now.
            let serial = app.serial;
            self.service_release(serial);
            return false;
        }
        let grace = Duration::from_millis(grace_of(grace_ms) as u64);
        let serial = app.serial;
        tracing::info!("a wrapper's app {}: SIGTERM, {} ms to end", app.process.pid, grace.as_millis());
        let timer = self
            .loop_handle
            .insert_source(Timer::from_duration(grace), move |_, _, state| {
                state.service_grace_over(serial);
                TimeoutAction::Drop
            })
            .ok();
        self.spaces.services.apps[at].stopping = Some(Stopping { waiters: caller.into_iter().collect(), killed: false, timer });
        true
    }

    /// #494 review 4: every close of a service space (a grant's lapse or
    /// revoke, `destroy_space`, the person's Stop) whose app runs is the
    /// app's graceful stop first, with the grace its grant set; the space
    /// closes once the app has ended. `true` = the close waits.
    pub(crate) fn service_close_deferred(&mut self, desk: DeskId) -> bool {
        let Some(grace) = self.spaces.get(desk).filter(|s| s.service.is_some()).map(|s| s.stop_grace_ms) else { return false };
        let Some(app) = self.spaces.services.apps.iter().find(|app| app.desk == Some(desk)) else { return false };
        // A stuck app's space closes now; its key stays held.
        if app.stuck {
            return false;
        }
        if app.close_after {
            return true;
        }
        // An app that has ended already is released here: the close goes on.
        if !self.service_begin_stop(desk, grace, None) {
            return false;
        }
        if let Some(app) = self.spaces.services.apps.iter_mut().find(|app| app.desk == Some(desk)) {
            app.close_after = true;
        }
        true
    }

    /// The grace of app `serial`'s stop is over: SIGKILL through its pidfd
    /// and `cgroup.kill` of its scope (once), unless it has ended.
    fn service_grace_over(&mut self, serial: u64) {
        let Some(app) = self.spaces.services.apps.iter_mut().find(|app| app.serial == serial) else { return };
        let released = app.released();
        let Some(stopping) = &mut app.stopping else { return };
        stopping.timer = None;
        if stopping.killed || released {
            return;
        }
        stopping.killed = true;
        tracing::warn!("a wrapper's app {}: did not end within its grace: SIGKILL", app.process.pid);
        app.kill();
    }

    /// App `serial`'s pidfd reported its exit: released at once when its
    /// scope is empty, else by the tick once it is.
    pub(crate) fn service_pid_ended(&mut self, serial: u64) {
        let Some(app) = self.spaces.services.apps.iter_mut().find(|app| app.serial == serial) else { return };
        app.pid_ended = true;
        if let Some(watch) = app.watch.take() {
            self.loop_handle.remove(watch);
        }
        if app.released() {
            self.service_release(serial);
        }
    }

    /// App `serial` has ended and its scope is empty: its key and its
    /// space's launch lock are free, the pidfd is closed, a stop is
    /// answered, and a close that waited for it goes on.
    fn service_release(&mut self, serial: u64) {
        let Some(at) = self.spaces.services.apps.iter().position(|app| app.serial == serial) else { return };
        let app = self.spaces.services.apps.remove(at);
        if let Some(watch) = app.watch {
            self.loop_handle.remove(watch);
        }
        tracing::info!("a wrapper's app {} ended", app.process.pid);
        if let Some(stopping) = app.stopping {
            if let Some(timer) = stopping.timer {
                self.loop_handle.remove(timer);
            }
            let stopped = if stopping.killed { StopOutcome::Forced } else { StopOutcome::Graceful };
            for caller in stopping.waiters {
                self.ipc_reply_later(caller.conn, caller.call, Ok(serde_json::to_value(AppStopped { stopped }).unwrap()));
            }
        }
        if let Some(desk) = app.desk.filter(|_| app.close_after) {
            self.close_space(desk);
        }
    }

    /// Once a second: an app whose exit the watch missed, or whose scope
    /// emptied since, lets go. #494 re-review 1: one killed after its grace
    /// that has not is killed again; after [`STUCK_AFTER`] tries it is
    /// stuck: its stop is answered [`WRAPPER_STUCK`] and its space closes,
    /// while its key stays held (and the kill goes on) until it ends.
    pub(crate) fn service_apps_tick(&mut self) {
        for app in &mut self.spaces.services.apps {
            if !app.pid_ended && app.process.exited() {
                app.pid_ended = true;
            }
        }
        let released: Vec<u64> = self.spaces.services.apps.iter().filter(|app| app.released()).map(|app| app.serial).collect();
        for serial in released {
            self.service_release(serial);
        }
        let mut stuck = Vec::new();
        for app in self.spaces.services.apps.iter_mut().filter(|app| app.stopping.as_ref().is_some_and(|s| s.killed)) {
            app.kill();
            app.kills = app.kills.saturating_add(1);
            if app.kills >= STUCK_AFTER && !app.stuck {
                app.stuck = true;
                tracing::warn!("a wrapper's app {}: did not end after {} kills: stuck; its space closes, its key stays held", app.process.pid, app.kills);
                let waiters = app.stopping.as_mut().map(|s| std::mem::take(&mut s.waiters)).unwrap_or_default();
                stuck.push((app.desk, app.process.pid, waiters));
            }
        }
        for (desk, pid, waiters) in stuck {
            let why = format!("{WRAPPER_STUCK}: its app (process {pid}) did not end after SIGKILL; its space is closed, its profile stays held until the kernel lets it go");
            for caller in waiters {
                self.ipc_reply_later(caller.conn, caller.call, Err(Failure::new(ErrorCode::Conflict, &why)));
            }
            if let Some(desk) = desk {
                self.close_space(desk);
            }
        }
    }

    /// Service space `desk` closed (its app had ended, or could not be
    /// stopped first): an app that still runs keeps the key until it ends.
    pub(crate) fn service_space_closed(&mut self, desk: DeskId) {
        for app in self.spaces.services.apps.iter_mut().filter(|app| app.desk == Some(desk)) {
            app.desk = None;
            app.close_after = false;
        }
    }

    /// A test's seam: service `key`'s running app is taken to run in the
    /// cgroup `scope` under this compositor's slice of all spaces `within`
    /// (the headless tests have no user manager). `Err` = refused as at a
    /// spawn.
    #[doc(hidden)]
    pub fn service_scope_for_test(&mut self, key: &str, scope: PathBuf, within: PathBuf) -> Result<(), String> {
        if !scope_aimed(&scope, &within) {
            return Err(format!("{} is not a scope of {}", scope.display(), within.display()));
        }
        let app = self.spaces.services.apps.iter_mut().find(|app| app.key == key).ok_or("no app of that key")?;
        app.scope = Some(scope);
        app.within = Some(within);
        Ok(())
    }

    /// `delete_service_profile` (`system`, the root principal): refused
    /// while the key is held.
    pub(crate) fn service_delete_profile(&mut self, key: &str) -> Result<bool, Failure> {
        if let Some(why) = self.service_stuck(key) {
            return Err(why);
        }
        if self.service_key_held(key) {
            return Err(Failure::new(ErrorCode::Conflict, &format!("{WRAPPER_BUSY}: a space or an app that has not ended yet holds this service's profile")));
        }
        let Some(root) = self.spaces.services.homes.clone() else { return Ok(false) };
        let deleted = delete_profile(&root, key)?;
        if deleted {
            tracing::info!("a wrapper's profile was deleted ({})", profile_name(key));
        }
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_profiles_root_derives_from_the_environment() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |name: &str| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| OsString::from(v));
        assert_eq!(wrapper_homes_root(env(&[("XDG_DATA_HOME", "/tmp/t-data"), ("HOME", "/home/x")])), Some(PathBuf::from("/tmp/t-data/exponential-desktop/wrapper-homes")));
        assert_eq!(wrapper_homes_root(env(&[("HOME", "/home/x")])), Some(PathBuf::from("/home/x/.local/share/exponential-desktop/wrapper-homes")));
        assert_eq!(wrapper_homes_root(env(&[("XDG_DATA_HOME", "relative"), ("HOME", "/home/x")])), Some(PathBuf::from("/home/x/.local/share/exponential-desktop/wrapper-homes")), "a relative XDG_DATA_HOME is ignored (the spec)");
        assert_eq!(wrapper_homes_root(env(&[])), None);
        assert_eq!(profile_name("wrapper:p@h/0").len(), 64);
        assert_ne!(profile_name("a"), profile_name("b"));
    }

    #[test]
    fn a_profile_is_made_0700_and_refused_as_a_link_or_open_to_others() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("share/exponential-desktop/wrapper-homes");
        let path = open_profile(&root, "k1").unwrap();
        assert_eq!(path, root.join(profile_name("k1")));
        for sub in ["", "config", "cache", "data", "state", "home"] {
            let mode = std::fs::metadata(path.join(sub)).unwrap().permissions().mode() & 0o7777;
            assert_eq!(mode, 0o700, "{sub}");
        }
        assert_eq!(std::fs::metadata(&root).unwrap().permissions().mode() & 0o7777, 0o700);
        assert_eq!(open_profile(&root, "k1").unwrap(), path, "the same one again");

        // A link in its place, to a directory that would pass.
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join(profile_name("k2"))).unwrap();
        let e = open_profile(&root, "k2").unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden, "{e:?}");
        assert!(e.message.contains("symbolic link"), "{e:?}");
        assert!(std::fs::read_dir(&elsewhere).unwrap().next().is_none(), "nothing was made through the link");

        // Open to others.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let e = open_profile(&root, "k1").unwrap_err();
        assert!(e.code == ErrorCode::Forbidden && e.message.contains("0700"), "{e:?}");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        // A link below it.
        std::fs::remove_dir(path.join("data")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, path.join("data")).unwrap();
        assert!(open_profile(&root, "k1").unwrap_err().message.contains("symbolic link"));
        // The root itself as a link.
        let root2 = dir.path().join("share2/wrapper-homes");
        std::fs::create_dir_all(root2.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &root2).unwrap();
        assert!(open_profile(&root2, "k3").unwrap_err().message.contains("symbolic link"));
    }

    #[test]
    fn deleting_a_profile_never_follows_a_link_out_of_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("homes");
        let path = open_profile(&root, "k").unwrap();
        // What is outside, and links to it from inside the profile.
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(outside.join("deep")).unwrap();
        std::fs::write(outside.join("keep.txt"), "keep").unwrap();
        std::fs::write(outside.join("deep/keep.txt"), "keep").unwrap();
        std::fs::write(path.join("config/cookies"), "secret").unwrap();
        std::os::unix::fs::symlink(&outside, path.join("data/to-outside")).unwrap();
        std::os::unix::fs::symlink(outside.join("keep.txt"), path.join("state/file-link")).unwrap();
        // A directory its owner may not enter (what a user manager leaves).
        std::fs::create_dir_all(path.join("cache/inaccessible/dir")).unwrap();
        std::fs::set_permissions(path.join("cache/inaccessible/dir"), std::fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(delete_profile(&root, "k"), Ok(true));
        assert!(!path.exists());
        assert_eq!(std::fs::read_to_string(outside.join("keep.txt")).unwrap(), "keep");
        assert_eq!(std::fs::read_to_string(outside.join("deep/keep.txt")).unwrap(), "keep");
        assert_eq!(delete_profile(&root, "k"), Ok(false), "none left");

        // A profile that is a link itself: the link goes, not what it names.
        std::os::unix::fs::symlink(&outside, root.join(profile_name("k2"))).unwrap();
        assert_eq!(delete_profile(&root, "k2"), Ok(true));
        assert!(outside.join("keep.txt").exists() && outside.join("deep/keep.txt").exists());
        assert!(std::fs::symlink_metadata(root.join(profile_name("k2"))).is_err());
    }

    /// The reader on #494: the deletion's descent is bounded. A profile
    /// nested deeper than [`MAX_DEPTH`] is refused (`unavailable`) and kept;
    /// one within it goes.
    #[test]
    fn deleting_a_profile_nested_too_deep_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("homes");
        let nest = |key: &str, depth: usize| {
            let path = open_profile(&root, key).unwrap();
            let mut at = path.join("data");
            for _ in 0..depth {
                at.push("d");
            }
            std::fs::create_dir_all(&at).unwrap();
            path
        };
        let shallow = nest("shallow", 60);
        assert_eq!(delete_profile(&root, "shallow"), Ok(true));
        assert!(!shallow.exists());
        let deep = nest("deep", 300);
        let refused = delete_profile(&root, "deep").unwrap_err();
        assert_eq!(refused.code, ErrorCode::Unavailable, "{refused:?}");
        assert!(refused.message.contains("deeper"), "{refused:?}");
        assert!(deep.exists());
    }

    #[test]
    fn only_pinned_settings_of_the_allowlist_pass() {
        for (name, value) in [("LANG", "de_AT.UTF-8"), ("LANG", "C.UTF-8"), ("LC_ALL", "en_US.UTF-8"), ("LANGUAGE", "de"), ("LANGUAGE", "pt_BR"), ("GTK_THEME", "Adwaita:dark"), ("GTK_THEME", "Adwaita"), ("QT_STYLE_OVERRIDE", "Fusion")] {
            assert_eq!(pinned_refused(name, value), None, "{name}={value}");
        }
        for (name, value) in [("LANG", "de_AT.ISO-8859-1"), ("LANG", "../x"), ("LANGUAGE", "de:en"), ("GTK_THEME", "Evil"), ("LD_PRELOAD", "/tmp/x.so"), ("QT_LINUX_ACCESSIBILITY_ALWAYS_ON", "0"), ("PATH", "/tmp"), ("GDK_BACKEND", "x11")] {
            let why = pinned_refused(name, value).unwrap_or_else(|| panic!("{name}={value} passed"));
            assert!(why.starts_with(WRAPPER_SPACE), "{why}");
        }
    }

    /// #494 review 3: the key goes once the pid has ended AND the launch's
    /// scope is empty; a forced stop is SIGKILL and `cgroup.kill`. A fake
    /// cgroup directory here (the headless tests have no user manager);
    /// a pid listed in it that is NOT in that cgroup is never signalled.
    #[test]
    fn the_key_waits_for_the_scope_to_empty_and_a_forced_stop_kills_the_scope() {
        let dir = tempfile::tempdir().unwrap();
        let scope = dir.path().join("sp-1.slice/exponential-p1-s1-1.scope");
        std::fs::create_dir_all(&scope).unwrap();
        std::fs::write(scope.join("cgroup.events"), "populated 1\nfrozen 0\n").unwrap();
        let mut ended = std::process::Command::new("/bin/true").spawn().unwrap();
        let process = AppProcess::spawned(ended.id()).unwrap();
        ended.wait().unwrap();
        let mut app = ServiceApp { key: "k".into(), desk: None, process, scope: Some(scope.clone()), within: Some(dir.path().to_path_buf()), kills: 0, stuck: false, pid_ended: true, watch: None, stopping: None, close_after: false, serial: 1 };
        assert!(!app.released(), "a helper still runs in its scope");
        // A process of another cgroup listed there (a pid read, then reused): untouched.
        let mut foreign = std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap();
        std::fs::write(scope.join("cgroup.procs"), format!("{}\n", foreign.id())).unwrap();
        assert!(app.terminate(), "the scope still holds something: the stop waits");
        app.kill();
        assert_eq!(std::fs::read_to_string(scope.join("cgroup.kill")).unwrap(), "1", "a forced stop kills the scope");
        std::thread::sleep(Duration::from_millis(100));
        assert!(foreign.try_wait().unwrap().is_none(), "a process outside the scope was signalled");
        foreign.kill().unwrap();
        foreign.wait().unwrap();
        std::fs::write(scope.join("cgroup.events"), "populated 0\nfrozen 0\n").unwrap();
        assert!(app.released());
        app.scope = Some(dir.path().join("gone"));
        assert!(app.released(), "a scope that is gone holds nothing");
        app.scope = None;
        assert!(app.released(), "without scopes the pid is the app");
        app.pid_ended = false;
        assert!(!app.released());
    }

    /// #494 re-review 4: nothing is written to a scope that is not a
    /// `*.scope` of a space slice directly under this compositor's slice
    /// of all spaces, reached through no link. The reader on 4c86b52c0c: a
    /// scope its app made a child cgroup in (to slip out of the forced
    /// stop) is killed all the same: `cgroup.kill` takes the subtree.
    #[test]
    fn a_kill_writes_only_to_a_scope_of_this_compositors_spaces_child_cgroups_and_all() {
        let dir = tempfile::tempdir().unwrap();
        let within = dir.path().join("all.slice");
        let good = within.join("sp-1.slice/exponential-p1-s1-1.scope");
        std::fs::create_dir_all(&good).unwrap();
        assert!(scope_named(&good, &within) && scope_aimed(&good, &within));
        let parent = within.join("sp-2.slice/exponential-p1-s2-1.scope");
        std::fs::create_dir_all(parent.join("child.scope")).unwrap();
        let linked = within.join("sp-3.slice/exponential-p1-s3-1.scope");
        std::fs::create_dir_all(linked.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&good, &linked).unwrap();
        assert!(scope_aimed(&parent, &within), "a scope with a child cgroup is still its app's");
        assert!(!scope_aimed(&linked, &within), "a link");
        assert!(!scope_named(&good, &dir.path().join("other.slice")), "another slice");
        assert!(!scope_named(&within.join("sp-1.slice/user@1000.service"), &within), "not a scope");
        assert!(!scope_named(&within.join("x.slice/sp-1.slice/a.scope"), &within), "not directly under");
        assert!(!scope_named(&within.join("sp-1.slice/../sp-1.slice/a.scope"), &within), "..");
        assert!(!scope_named(Path::new("sp-1.slice/a.scope"), Path::new("")), "relative");
        let mut ended = std::process::Command::new("/bin/true").spawn().unwrap();
        let process = AppProcess::spawned(ended.id()).unwrap();
        ended.wait().unwrap();
        let mut app = ServiceApp { key: "k".into(), desk: None, process, scope: Some(parent.clone()), within: Some(within.clone()), kills: 0, stuck: false, pid_ended: true, watch: None, stopping: None, close_after: false, serial: 1 };
        app.kill();
        assert!(parent.join("cgroup.kill").exists(), "an app that made a child cgroup in its scope escaped the forced stop");
        app.scope = Some(good.clone());
        app.kill();
        assert!(good.join("cgroup.kill").exists());
        app.within = Some(dir.path().join("other.slice"));
        std::fs::remove_file(good.join("cgroup.kill")).unwrap();
        app.kill();
        assert!(!good.join("cgroup.kill").exists(), "a scope of another slice was killed");
    }

    #[test]
    fn a_service_grant_pins_a_program_with_allowlisted_settings_and_holds_space_alone() {
        let ok = ServiceGrant { key: "wrapper:a@1/0".into(), label: "A".into(), pin: ServicePin { argv: vec!["/usr/bin/app".into()], env: [("LANG".to_string(), "de_AT.UTF-8".to_string())].into(), cwd: Some("/tmp".into()) }, stop_grace_ms: 5_000 };
        let space = [ede_protocol::Capability::Space];
        assert_eq!(service_grant_refused(&ok, &space), None);
        assert!(service_grant_refused(&ok, &[ede_protocol::Capability::Space, ede_protocol::Capability::Capture]).is_some());
        assert!(service_grant_refused(&ok, &[ede_protocol::Capability::Capture]).is_some());
        let with = |f: &dyn Fn(&mut ServiceGrant)| {
            let mut g = ok.clone();
            f(&mut g);
            service_grant_refused(&g, &space)
        };
        assert!(with(&|g| g.pin.argv.clear()).is_some());
        assert!(with(&|g| g.pin.cwd = Some("rel".into())).is_some());
        assert!(with(&|g| { g.pin.env.insert("LD_PRELOAD".into(), "/x.so".into()); }).unwrap().starts_with(WRAPPER_SPACE));
        assert!(with(&|g| g.label = "a\u{202E}b".into()).is_some());
        // #494 re-review 3: the pin binds a file, never a name on `PATH`.
        for bare in ["app", "./app", "bin/app"] {
            assert!(with(&|g| g.pin.argv[0] = bare.into()).is_some_and(|why| why.starts_with(WRAPPER_SPACE)), "{bare}");
        }
    }

    #[test]
    fn the_data_directory_above_the_profiles_must_be_the_users_and_closed_to_others() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("exponential-desktop");
        std::fs::create_dir(&data).unwrap();
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o757)).unwrap();
        let e = open_profile(&data.join("wrapper-homes"), "k").unwrap_err();
        assert!(e.code == ErrorCode::Forbidden && e.message.contains("others may write"), "{e:?}");
        assert!(!data.join("wrapper-homes").exists());
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o755)).unwrap();
        open_profile(&data.join("wrapper-homes"), "k").unwrap();
        // A link in its place.
        let linked = dir.path().join("linked");
        std::os::unix::fs::symlink(&data, &linked).unwrap();
        assert!(open_profile(&linked.join("wrapper-homes"), "k").unwrap_err().message.contains("symbolic link"));
    }

    #[test]
    fn memory_current_is_read_from_the_slice() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(memory_current(dir.path()), None, "no slice");
        std::fs::write(dir.path().join("memory.current"), "123456\n").unwrap();
        assert_eq!(memory_current(dir.path()), Some(123456));
    }

    /// The lead's case: the app's pid has ended and been given to another
    /// process. A test cannot make the kernel hand out a given pid, so the
    /// reuse is made the other way round: the held pidfd is the ended
    /// app's, the recorded NUMBER is a live foreign process's. The stop
    /// goes through the pidfd: it reports the end and the foreign process
    /// gets nothing.
    #[test]
    fn a_stop_never_hits_another_process_with_the_apps_pid() {
        let mut app = std::process::Command::new("/bin/true").spawn().unwrap();
        let pidfd = pidfd_open(Pid::from_raw(app.id() as i32).unwrap(), PidfdFlags::empty()).unwrap();
        app.wait().unwrap(); // reaped: its pid is free for anyone
        let mut foreign = std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let held = AppProcess::from_parts(pidfd, foreign.id());
        assert!(held.exited(), "the pidfd reports the end");
        assert!(!held.signal(Signal::TERM), "no signal reaches anything");
        assert!(!held.signal(Signal::KILL));
        std::thread::sleep(Duration::from_millis(100));
        assert!(foreign.try_wait().unwrap().is_none(), "the process with that number was not signalled");
        foreign.kill().unwrap();
        foreign.wait().unwrap();
    }
}
