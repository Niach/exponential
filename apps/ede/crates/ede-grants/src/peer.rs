//! Who is asking (M3, design v4.1 item 2): every request is checked
//! against the connecting process, by root, each time. It passes only when
//! all of these hold:
//!
//! - the kernel names it by a pidfd (`SO_PEERPIDFD`; refused where the
//!   kernel has none), still alive after everything was read;
//! - its executable is `/usr/bin/exponential-compositor` (a root file);
//! - it runs with `AT_SECURE` (its file capability makes the loader
//!   secure: no `LD_*` honoured) and its `/proc/<pid>` is root's (not
//!   dumpable: no other process of the person's may read or trace it);
//! - none of its environment starts with `LD_`;
//! - every file it maps executable is root's, in a directory only root
//!   may write, and still on disk;
//! - its parent is `/usr/bin/exponential-session`, below the logind
//!   session's leader (the display manager's session process: lightdm's
//!   `--session-child`, gdm's session worker) within [`MAX_HOPS`]: the
//!   leader runs as root from a root file, every process between them as
//!   the person from a root file (gdm's `gdm-wayland-session`);
//! - its logind session (from its cgroup) is the person's, active, local,
//!   on `seat0`, of type wayland;
//! - DECISIVE: it holds the seat's DRM master (a `/dev/dri/card*` it has
//!   open answers `DRM_IOCTL_AUTH_MAGIC` with anything but `EACCES`). Only
//!   the compositor the session's seat runs holds it.
//!
//! The service reads another user's non-dumpable `/proc/<pid>` and takes a
//! copy of its descriptor (`pidfd_getfd`) with `CAP_SYS_PTRACE`, its one
//! capability besides root's files.

use std::{
    os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd},
    path::Path,
};

/// Why every grant is refused while the session starts with a preload.
pub const PRELOADED: &str = "your session starts with LD_PRELOAD or LD_AUDIT (set in ~/.profile or a similar login file), so screen permissions cannot be kept safe: remove it and log in again";

/// The most processes between `exponential-session` and the session's
/// leader (gdm: `gdm-wayland-session`; lightdm: none).
pub const MAX_HOPS: usize = 2;
/// What starts the compositor in the session.
pub const SESSION: &str = "/usr/bin/exponential-session";
/// `SO_PEERPIDFD` (Linux 6.5); not in the libc crate everywhere.
const SO_PEERPIDFD: libc::c_int = 77;
/// `AT_SECURE` in the auxiliary vector.
const AT_SECURE: u64 = 23;
/// `DRM_IOCTL_AUTH_MAGIC`: `_IOW('d', 0x11, drm_auth_t)`.
const DRM_IOCTL_AUTH_MAGIC: libc::c_ulong = 0x4004_6411;

/// A checked asker: its process, its person and its login.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub pid: u32,
    pub uid: u32,
    /// Its logind session id.
    pub login: String,
}

/// The check every request passes first.
pub trait Checker: Send + Sync {
    fn check(&self, socket: BorrowedFd<'_>) -> Result<Peer, String>;
}

/// The real one.
pub struct System;

impl Checker for System {
    fn check(&self, socket: BorrowedFd<'_>) -> Result<Peer, String> {
        compositor(socket)
    }
}

/// The whole check of the process at the other end of `socket`.
pub fn compositor(socket: BorrowedFd<'_>) -> Result<Peer, String> {
    let pidfd = peer_pidfd(socket)?;
    let uid = peer_uid(socket)?;
    checked(&pidfd, uid)
}

/// The check of the process `pidfd` names, running as `uid`.
fn checked(pidfd: &OwnedFd, uid: u32) -> Result<Peer, String> {
    let pid = pidfd_pid(pidfd)?;
    let proc = format!("/proc/{pid}");
    let exe = std::fs::read_link(format!("{proc}/exe")).map_err(|e| format!("its executable: {e}"))?;
    if exe != Path::new(crate::COMPOSITOR) {
        return Err(format!("{} is not the compositor", exe.display()));
    }
    let status = std::fs::read_to_string(format!("{proc}/status")).map_err(|e| e.to_string())?;
    if !all_ids(&status, "Uid:", uid) || !all_ids(&status, "Gid:", gid_of(&status).unwrap_or(u32::MAX)) {
        return Err("it changed its ids".into());
    }
    use std::os::unix::fs::MetadataExt;
    if std::fs::metadata(&proc).map_err(|e| e.to_string())?.uid() != 0 {
        return Err("it is dumpable".into());
    }
    if !at_secure(&std::fs::read(format!("{proc}/auxv")).map_err(|e| format!("its auxv: {e}"))?) {
        return Err("it does not run with AT_SECURE".into());
    }
    if !clean_environ(&std::fs::read(format!("{proc}/environ")).map_err(|e| format!("its environment: {e}"))?) {
        return Err("it was started with LD_ variables".into());
    }
    maps_roots(&std::fs::read_to_string(format!("{proc}/maps")).map_err(|e| format!("its maps: {e}"))?, root_file)?;
    let parent = ppid(pid)?;
    if std::fs::read_link(format!("/proc/{parent}/exe")).ok().as_deref() != Some(Path::new(SESSION)) {
        return Err("it was not started by exponential-session".into());
    }
    // The reader's SHOULD: exponential-session is not AT_SECURE, and it
    // chooses the compositor's argv, descriptors and environment. A
    // preload (`~/.profile`) or code from a place others may write in it
    // refuses every grant; the person is told why in plain words.
    if !no_preload(&std::fs::read(format!("/proc/{parent}/environ")).map_err(|e| format!("its session's environment: {e}"))?) {
        return Err(PRELOADED.into());
    }
    maps_roots(&std::fs::read_to_string(format!("/proc/{parent}/maps")).map_err(|e| format!("its session's maps: {e}"))?, root_file)
        .map_err(|why| format!("your session loads code from a place your programs can change ({}), so screen permissions cannot be kept safe: remove that from your login files and log in again", why.trim_start_matches("it maps ")))?;
    let login = login_of(&std::fs::read_to_string(format!("{proc}/cgroup")).unwrap_or_default()).ok_or("it is in no login session")?;
    let session = std::fs::read_to_string(format!("/run/systemd/sessions/{login}")).map_err(|e| format!("its login: {e}"))?;
    let leader = leader_of(&session).ok_or("its login names no leader")?;
    session_ok(&session, uid, leader)?;
    led_by(parent, leader, uid)?;
    drm_master(pidfd, pid)?;
    // Everything above was the process the pidfd names, still running.
    // Safety: our pidfd; signal 0 only checks.
    if unsafe { libc::syscall(libc::SYS_pidfd_send_signal, pidfd.as_raw_fd(), 0, std::ptr::null::<libc::siginfo_t>(), 0) } != 0 {
        return Err("it ended while it was checked".into());
    }
    if ppid(pid)? != parent {
        return Err("its parent changed while it was checked".into());
    }
    Ok(Peer { pid, uid, login })
}

fn peer_pidfd(socket: BorrowedFd<'_>) -> Result<OwnedFd, String> {
    let mut fd: libc::c_int = -1;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // Safety: SO_PEERPIDFD writes one int of the size passed.
    let got = unsafe { libc::getsockopt(socket.as_raw_fd(), libc::SOL_SOCKET, SO_PEERPIDFD, (&mut fd as *mut libc::c_int).cast(), &mut len) };
    if got != 0 || fd < 0 {
        return Err(format!("no pidfd for the peer (Linux 6.5 or later): {}", std::io::Error::last_os_error()));
    }
    // Safety: a new descriptor, ours.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn peer_uid(socket: BorrowedFd<'_>) -> Result<u32, String> {
    // Safety: SO_PEERCRED fills a `struct ucred` of the size passed.
    unsafe {
        let mut cred: libc::ucred = std::mem::zeroed();
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        if libc::getsockopt(socket.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) < 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(cred.uid)
    }
}

/// The pid a pidfd names (its `fdinfo`'s `Pid:`).
fn pidfd_pid(pidfd: &OwnedFd) -> Result<u32, String> {
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", pidfd.as_raw_fd())).map_err(|e| e.to_string())?;
    let pid = info.lines().find_map(|l| l.strip_prefix("Pid:")).and_then(|p| p.trim().parse::<i64>().ok()).ok_or("the pidfd names no pid")?;
    u32::try_from(pid).ok().filter(|p| *p > 1).ok_or_else(|| "the peer is gone".into())
}

fn ppid(pid: u32) -> Result<u32, String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).map_err(|e| e.to_string())?;
    // After the last ')': state, ppid.
    let rest = stat.rsplit_once(')').map(|(_, r)| r).ok_or("no stat")?;
    rest.split_whitespace().nth(1).and_then(|p| p.parse().ok()).ok_or_else(|| "no parent".into())
}

/// Every id on a `status` line (`Uid:`/`Gid:`: real, effective, saved, fs) is `id`.
pub fn all_ids(status: &str, field: &str, id: u32) -> bool {
    status.lines().find_map(|l| l.strip_prefix(field)).is_some_and(|ids| {
        let ids: Vec<&str> = ids.split_whitespace().collect();
        ids.len() == 4 && ids.iter().all(|i| i.parse::<u32>().ok() == Some(id))
    })
}

fn gid_of(status: &str) -> Option<u32> {
    status.lines().find_map(|l| l.strip_prefix("Gid:"))?.split_whitespace().next()?.parse().ok()
}

/// `AT_SECURE` is 1 in an auxiliary vector (native word pairs).
pub fn at_secure(auxv: &[u8]) -> bool {
    let word = std::mem::size_of::<usize>();
    auxv.chunks_exact(2 * word).any(|pair| {
        let read = |b: &[u8]| b.iter().rev().fold(0u64, |acc, x| (acc << 8) | u64::from(*x));
        let (key, value) = pair.split_at(word);
        let (key, value) = if cfg!(target_endian = "little") { (read(key), read(value)) } else { (read_be(key), read_be(value)) };
        key == AT_SECURE && value == 1
    })
}

fn read_be(b: &[u8]) -> u64 {
    b.iter().fold(0u64, |acc, x| (acc << 8) | u64::from(*x))
}

/// No `LD_` variable in a NUL-separated environment.
pub fn clean_environ(environ: &[u8]) -> bool {
    environ.split(|b| *b == 0).all(|v| !v.starts_with(b"LD_"))
}

/// No `LD_PRELOAD` or `LD_AUDIT` in `environ` (the session's starter: a
/// person's `LD_LIBRARY_PATH=/opt/x/lib` passes; what it loads is checked
/// by its maps).
pub fn no_preload(environ: &[u8]) -> bool {
    let set = |v: &[u8], name: &[u8]| v.strip_prefix(name).is_some_and(|value| !value.is_empty());
    environ.split(|b| *b == 0).all(|v| !set(v, b"LD_PRELOAD=") && !set(v, b"LD_AUDIT="))
}

/// Every executable file mapping in `maps` passes `root_file`; anonymous
/// executable memory, the vdso and a deleted file do not.
pub fn maps_roots(maps: &str, root_file: impl Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    for line in maps.lines() {
        let fields: Vec<&str> = line.splitn(6, char::is_whitespace).collect();
        let (Some(perms), path) = (fields.get(1), fields.get(5).map(|p| p.trim())) else { continue };
        if !perms.contains('x') {
            continue;
        }
        match path {
            Some("[vdso]") | Some("[vsyscall]") => continue,
            Some(p) if p.starts_with('/') && !p.ends_with(" (deleted)") => root_file(Path::new(p))?,
            _ => return Err(format!("it runs code that is no root file's ({})", path.unwrap_or("anonymous"))),
        }
    }
    Ok(())
}

/// `path` and every directory above it are root's, and none of them may
/// be written by anyone else.
pub fn root_file(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let mut at = Some(path);
    while let Some(p) = at {
        let meta = std::fs::symlink_metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
        if meta.uid() != 0 || meta.mode() & 0o022 != 0 {
            return Err(format!("it maps {} from a place others may write", path.display()));
        }
        at = p.parent();
    }
    Ok(())
}

/// The `LEADER=` of logind's `/run/systemd/sessions/<id>`.
pub fn leader_of(session: &str) -> Option<u32> {
    session.lines().find_map(|l| l.strip_prefix("LEADER=")).and_then(|p| p.parse().ok()).filter(|p| *p > 1)
}

/// `session` (exponential-session) runs below `leader` within
/// [`MAX_HOPS`]: the leader as root, from a root file; each process between
/// them as `uid`, from a root file.
fn led_by(session: u32, leader: u32, uid: u32) -> Result<(), String> {
    let mut at = ppid(session)?;
    for _ in 0..=MAX_HOPS {
        let status = std::fs::read_to_string(format!("/proc/{at}/status")).map_err(|e| e.to_string())?;
        let exe = std::fs::read_link(format!("/proc/{at}/exe")).map_err(|_| "its session's starter cannot be read".to_string())?;
        if at == leader {
            if !all_ids(&status, "Uid:", 0) {
                return Err("its session's leader does not run as root".into());
            }
            return root_file(&exe).map_err(|_| "its session's leader runs from a file others may write".into());
        }
        if !all_ids(&status, "Uid:", uid) {
            return Err("its session was started through another user's process".into());
        }
        root_file(&exe).map_err(|_| "its session was started through a file others may write".to_string())?;
        at = ppid(at)?;
    }
    Err("its session was not started by the display manager".into())
}

/// The logind session of a `/proc/<pid>/cgroup` (`…/session-<id>.scope`).
pub fn login_of(cgroup: &str) -> Option<String> {
    let path = cgroup.lines().find_map(|l| l.strip_prefix("0::"))?;
    let scope = path.rsplit('/').next()?;
    let id = scope.strip_prefix("session-")?.strip_suffix(".scope")?;
    crate::holds::valid_login(id).then(|| id.to_string())
}

/// logind's `/run/systemd/sessions/<id>`: the person's, active, local, on
/// seat0, wayland, led by `leader`.
pub fn session_ok(session: &str, uid: u32, leader: u32) -> Result<(), String> {
    let get = |key: &str| session.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
    let checks = [("UID", uid.to_string()), ("ACTIVE", "1".into()), ("REMOTE", "0".into()), ("SEAT", "seat0".into()), ("TYPE", "wayland".into()), ("LEADER", leader.to_string())];
    for (key, want) in checks {
        if get(key) != Some(want.as_str()) {
            return Err(format!("its login's {key} is not {want}"));
        }
    }
    Ok(())
}

/// The process holds DRM master on one of its `/dev/dri/card*`.
fn drm_master(pidfd: &OwnedFd, pid: u32) -> Result<(), String> {
    let fds = std::fs::read_dir(format!("/proc/{pid}/fd")).map_err(|e| format!("its descriptors: {e}"))?;
    for entry in fds.flatten() {
        let Ok(target) = std::fs::read_link(entry.path()) else { continue };
        let Some(name) = target.to_str() else { continue };
        if !name.starts_with("/dev/dri/card") {
            continue;
        }
        let Some(number) = entry.file_name().to_str().and_then(|n| n.parse::<libc::c_int>().ok()) else { continue };
        // Safety: our pidfd; the kernel checks we may (CAP_SYS_PTRACE).
        let raw = unsafe { libc::syscall(libc::SYS_pidfd_getfd, pidfd.as_raw_fd(), number, 0) };
        if raw < 0 {
            continue;
        }
        // Safety: a new descriptor, ours.
        let card = unsafe { OwnedFd::from_raw_fd(raw as libc::c_int) };
        if is_master(&card) {
            return Ok(());
        }
    }
    Err("it holds no DRM master".into())
}

/// libdrm's `drmIsMaster`: AUTH_MAGIC with 0 fails with EACCES only when
/// the file is not the master.
pub fn is_master(card: &OwnedFd) -> bool {
    let mut magic: u32 = 0;
    // Safety: the ioctl reads one u32 from the pointer.
    let r = unsafe { libc::ioctl(card.as_raw_fd(), DRM_IOCTL_AUTH_MAGIC as _, &mut magic as *mut u32) };
    r == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::EACCES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auxv_at_secure() {
        let pair = |k: u64, v: u64| -> Vec<u8> {
            let w = std::mem::size_of::<usize>();
            let mut out = k.to_ne_bytes()[..w].to_vec();
            out.extend_from_slice(&v.to_ne_bytes()[..w]);
            out
        };
        let mut secure = pair(6, 4096);
        secure.extend(pair(23, 1));
        secure.extend(pair(0, 0));
        assert!(at_secure(&secure));
        let mut plain = pair(23, 0);
        plain.extend(pair(0, 0));
        assert!(!at_secure(&plain));
        assert!(!at_secure(&std::fs::read("/proc/self/auxv").unwrap()), "a test runs without it");
    }

    #[test]
    fn environment_and_command_line() {
        assert!(clean_environ(b"HOME=/root\0PATH=/usr/bin\0"));
        assert!(!clean_environ(b"HOME=/root\0LD_PRELOAD=/tmp/x.so\0"));
        assert!(!clean_environ(b"LD_AUDIT=x"));
        assert!(no_preload(b"HOME=/h\0LD_LIBRARY_PATH=/opt/x/lib\0"), "a library path passes");
        assert!(!no_preload(b"HOME=/h\0LD_PRELOAD=/home/p/x.so\0") && !no_preload(b"LD_AUDIT=/home/p/a.so\0"));
        assert!(no_preload(b"LD_PRELOAD=\0"), "set empty: nothing loads");
        assert_eq!(leader_of("UID=1000\nLEADER=1234\nSEAT=seat0\n"), Some(1234));
        assert_eq!(leader_of("UID=1000\nLEADER=1\n"), None, "never init");
        assert_eq!(leader_of("UID=1000\n"), None);
    }

    #[test]
    fn ids_and_logins() {
        let status = "Name:\tx\nUid:\t1000\t1000\t1000\t1000\nGid:\t1000\t1000\t1000\t1000\n";
        assert!(all_ids(status, "Uid:", 1000) && !all_ids(status, "Uid:", 0));
        assert!(!all_ids("Uid:\t1000\t0\t1000\t1000\n", "Uid:", 1000));
        assert_eq!(login_of("0::/user.slice/user-1000.slice/session-c2.scope\n").as_deref(), Some("c2"));
        assert_eq!(login_of("0::/user.slice/user-1000.slice/user@1000.service/app.slice/x.service\n"), None);
        let session = "UID=1000\nUSER=n\nACTIVE=1\nIS_DISPLAY=1\nSTATE=active\nREMOTE=0\nTYPE=wayland\nSEAT=seat0\nLEADER=2400\n";
        assert!(session_ok(session, 1000, 2400).is_ok());
        assert!(session_ok(session, 1001, 2400).is_err());
        assert!(session_ok(session, 1000, 2401).is_err());
        assert!(session_ok(&session.replace("ACTIVE=1", "ACTIVE=0"), 1000, 2400).is_err());
        assert!(session_ok(&session.replace("REMOTE=0", "REMOTE=1"), 1000, 2400).is_err());
        assert!(session_ok(&session.replace("TYPE=wayland", "TYPE=x11"), 1000, 2400).is_err());
    }

    #[test]
    fn executable_maps_are_root_files_only() {
        let root_ok = |p: &Path| if p.starts_with("/usr") { Ok(()) } else { Err(format!("{} not root's", p.display())) };
        let good = "55d0-55d1 r-xp 0 08:01 1 /usr/bin/exponential-compositor\n7f00-7f01 r-xp 0 08:01 2 /usr/lib/x86_64-linux-gnu/libc.so.6\n7ffd-7ffe r-xp 0 00:00 0 [vdso]\n7f02-7f03 rw-p 0 00:00 0 \n";
        assert!(maps_roots(good, root_ok).is_ok());
        assert!(maps_roots("7f00-7f01 r-xp 0 08:01 2 /home/n/evil.so\n", root_ok).is_err());
        assert!(maps_roots("7f00-7f01 rwxp 0 00:00 0 \n", root_ok).is_err(), "anonymous code");
        assert!(maps_roots("7f00-7f01 r-xp 0 08:01 2 /usr/lib/x.so (deleted)\n", root_ok).is_err());
        assert!(root_file(Path::new("/usr/bin")).is_ok());
        assert!(root_file(&std::env::temp_dir()).is_err(), "a sticky directory others write");
    }

    /// The eDE VM, as root: `EDE_GRANTS_PID` (the session's compositor)
    /// passes the whole check; each of `EDE_GRANTS_OTHERS` (pids) fails it.
    #[test]
    #[ignore = "as root in the eDE VM"]
    fn the_session_compositor_passes() {
        let open = |pid: u32| {
            // Safety: pidfd_open with no flags; a new descriptor, ours.
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::c_int, 0) };
            assert!(fd >= 0, "pidfd_open {pid}: {}", std::io::Error::last_os_error());
            unsafe { OwnedFd::from_raw_fd(fd as libc::c_int) }
        };
        let uid = |pid: u32| std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap().lines().find_map(|l| l.strip_prefix("Uid:")).and_then(|i| i.split_whitespace().next()?.parse::<u32>().ok()).unwrap();
        let pid: u32 = std::env::var("EDE_GRANTS_PID").unwrap().parse().unwrap();
        let ours = checked(&open(pid), uid(pid));
        println!("@@ compositor {pid}: {ours:?}");
        for other in std::env::var("EDE_GRANTS_OTHERS").unwrap_or_default().split_whitespace().filter_map(|p| p.parse::<u32>().ok()) {
            let theirs = checked(&open(other), uid(other));
            println!("@@ other {other}: {theirs:?}");
            assert!(theirs.is_err(), "{other} passed");
        }
        assert!(ours.is_ok());
    }
}
