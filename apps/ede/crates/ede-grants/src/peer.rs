//! Who is asking (M3, design v4.1 item 2): every request is checked
//! against the connecting process, by root, each time. It passes only when
//! all of these hold:
//!
//! - the kernel names it by a pidfd (`SO_PEERPIDFD`; refused where the
//!   kernel has none), still alive after everything was read;
//! - its executable is `/usr/bin/exponential-compositor` (a root file);
//! - it runs with `AT_SECURE` (its file capability makes the loader
//!   secure: no `LD_*` honoured) and is not dumpable (the entries of its
//!   `/proc/<pid>` are root's: no other process of the person's may read
//!   or trace it);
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

/// A `/proc/<pid>/status` field's value.
pub fn status_field<'a>(status: &'a str, field: &str) -> Option<&'a str> {
    status.lines().find_map(|l| l.strip_prefix(field)?.strip_prefix(':')).map(str::trim)
}

/// Process `pid` is in the host's user and pid namespaces (this service's)
/// and the host's mount namespace (init's: the service has a mount
/// namespace of its own, `ProtectSystem`).
fn same_namespaces(pid: u32) -> Result<(), String> {
    let ns = |of: &str, kind: &str| std::fs::read_link(format!("/proc/{of}/ns/{kind}")).map_err(|e| format!("its {kind} namespace: {e}"));
    for (kind, host) in [("user", "self"), ("pid", "self"), ("mnt", "1")] {
        if ns(&pid.to_string(), kind)? != ns(host, kind)? {
            return Err(format!("it runs in a {kind} namespace of its own"));
        }
    }
    Ok(())
}

/// Whether the process at `proc` (`/proc/<pid>`) is non-dumpable: the
/// kernel then gives the entries in it root as owner. Never the directory
/// itself: `/proc/<pid>` always shows the task's euid, dumpable or not
/// (`task_dump_owner` exempts the world-readable directory; #EDE-327's VM
/// run read that and called a non-dumpable compositor dumpable).
pub fn non_dumpable(proc: &Path) -> Result<bool, String> {
    use std::os::unix::fs::MetadataExt;
    let owner = |entry: &str| std::fs::metadata(proc.join(entry)).map(|m| m.uid()).map_err(|e| format!("its {entry}: {e}"));
    Ok(owner("environ")? == 0 && owner("mem")? == 0)
}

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
    /// Its logind session id (from its cgroup, cross-checked with logind).
    pub login: String,
}

/// The check every request passes first ([`Checker::check`]), and the one
/// the granting verbs pass on top ([`Checker::strict`]).
pub trait Checker: Send + Sync {
    /// The full check once per login, then the re-check of that process.
    fn check(&self, socket: BorrowedFd<'_>) -> Result<Peer, String>;
    /// `grant`, `deny`, `release_hold`: still DRM master, the login active
    /// on seat0, and its release not below [`crate::MIN_FOR_GRANTS_FILE`].
    fn strict(&self, socket: BorrowedFd<'_>, peer: &Peer) -> Result<(), String>;
}

/// The real one.
pub struct System;

impl Checker for System {
    fn check(&self, socket: BorrowedFd<'_>) -> Result<Peer, String> {
        compositor(socket)
    }
    fn strict(&self, socket: BorrowedFd<'_>, peer: &Peer) -> Result<(), String> {
        let pidfd = peer_pidfd(socket)?;
        strict_at(&pidfd, peer, Path::new(crate::TRUSTED_DIR), 0, Path::new(crate::MIN_FOR_GRANTS_FILE))
    }
}

/// The plain reason when the compositor was replaced by an upgrade before
/// it was ever checked in this login.
pub const LOG_IN_AGAIN: &str = "Exponential Desktop was updated before this login's screen permissions could be checked: log out and in again";

/// The record of the compositor checked in full in one login: root's,
/// `TRUSTED_DIR/<uid>/<login>`, written only after a full check, gone with
/// the login. Never a grant by itself: it only says "this process is the
/// one we checked", so an upgrade (its files deleted, still mapped) keeps
/// it trusted and a crash's restart is checked against its parent.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub version: u32,
    pub uid: u32,
    pub login: String,
    pub boot_id: String,
    pub pid: u32,
    pub start: u64,
    /// The executable's (st_dev, st_ino).
    pub exe: (u64, u64),
    /// Every executable mapping's (maps device, inode).
    pub maps: Vec<(String, u64)>,
    pub parent_pid: u32,
    pub parent_start: u64,
    pub parent_exe: (u64, u64),
    pub parent_maps: Vec<(String, u64)>,
    /// The installed release at the full check ([`crate::RELEASE_FILE`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
}

/// The check of the process at the other end of `socket`.
pub fn compositor(socket: BorrowedFd<'_>) -> Result<Peer, String> {
    let pidfd = peer_pidfd(socket)?;
    let uid = peer_uid(socket)?;
    checked(&pidfd, uid, Path::new(crate::TRUSTED_DIR), 0)
}

/// The process `pidfd` names, running as `uid`: re-checked when `trusted`
/// holds its login's record of this very process, else checked in full
/// (and recorded).
fn checked(pidfd: &OwnedFd, uid: u32, trusted: &Path, owner: u32) -> Result<Peer, String> {
    let pid = pidfd_pid(pidfd)?;
    let start = start_time(pid)?;
    let proc = format!("/proc/{pid}");
    let status = std::fs::read_to_string(format!("{proc}/status")).map_err(|e| e.to_string())?;
    if !all_ids(&status, "Uid:", uid) || !all_ids(&status, "Gid:", gid_of(&status).unwrap_or(u32::MAX)) {
        return Err("it changed its ids".into());
    }
    // Non-dumpable keeps no tracer out that attached before (reader).
    if status_field(&status, "TracerPid") != Some("0") {
        return Err("it is being traced".into());
    }
    // Belts (reader): nothing filters its calls or stops it gaining what
    // its executable gives, and it shares the host's namespaces.
    if status_field(&status, "NoNewPrivs") != Some("0") || status_field(&status, "Seccomp") != Some("0") {
        return Err("it runs under a seccomp filter or no_new_privs".into());
    }
    same_namespaces(pid)?;
    if !non_dumpable(Path::new(&proc))? {
        return Err("it is dumpable".into());
    }
    if !at_secure(&std::fs::read(format!("{proc}/auxv")).map_err(|e| format!("its auxv: {e}"))?) {
        return Err("it does not run with AT_SECURE".into());
    }
    if !clean_environ(&std::fs::read(format!("{proc}/environ")).map_err(|e| format!("its environment: {e}"))?) {
        return Err("it was started with LD_ variables".into());
    }
    // The login, from its cgroup, every time; the record is named by it.
    let login = login_of(&std::fs::read_to_string(format!("{proc}/cgroup")).unwrap_or_default()).ok_or("it is in no login session")?;
    let session = std::fs::read_to_string(format!("/run/systemd/sessions/{login}")).map_err(|e| format!("its login: {e}"))?;
    let boot = boot_id()?;
    let record = read_record(trusted, owner, uid, &login, &boot);
    let parent = ppid(pid)?;
    let maps = std::fs::read_to_string(format!("{proc}/maps")).map_err(|e| format!("its maps: {e}"))?;
    // The reader: the session is non-dumpable (its /proc root's), a
    // property checked here, not assumed: one whose files are the person's
    // could be read and attached to by any program of theirs.
    let owner = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(format!("/proc/{parent}/environ")).map_err(|e| format!("its session's environment: {e}"))?);
    if owner != 0 {
        return Err("its session is dumpable (an exponential-session from before #EDE-327, or not eDE's): log out and in again after the update".into());
    }
    let parent_maps = std::fs::read_to_string(format!("/proc/{parent}/maps")).map_err(|e| format!("its session's maps: {e}"))?;
    if !no_preload(&std::fs::read(format!("/proc/{parent}/environ")).map_err(|e| format!("its session's environment: {e}"))?) {
        return Err(PRELOADED.into());
    }
    let foreign = |why: String| format!("your session loads code from a place your programs can change ({}), so screen permissions cannot be kept safe: remove that from your login files and log in again", why.trim_start_matches("it maps "));
    match record.as_ref().filter(|r| r.pid == pid && r.start == start) {
        Some(r) => {
            // The re-check: the process the full check recorded, by what
            // an upgrade cannot change (its inodes stay while mapped).
            session_base(&session, uid)?;
            if exe_id(pid)? != r.exe {
                return Err("its executable is not the one checked".into());
            }
            exec_maps(&maps, Some(&r.maps), root_file)?;
            if parent != r.parent_pid || start_time(parent)? != r.parent_start || exe_id(parent)? != r.parent_exe {
                return Err("its session is not the one checked".into());
            }
            exec_maps(&parent_maps, Some(&r.parent_maps), root_file).map_err(foreign)?;
        }
        None => {
            // The full check: once per login (and at each new compositor).
            let exe = std::fs::read_link(format!("{proc}/exe")).map_err(|e| format!("its executable: {e}"))?;
            if exe != Path::new(crate::COMPOSITOR) {
                if exe.to_str().is_some_and(|e| e == format!("{} (deleted)", crate::COMPOSITOR)) {
                    return Err(LOG_IN_AGAIN.into());
                }
                return Err(format!("{} is not the compositor", exe.display()));
            }
            let maps_set = exec_maps(&maps, None, root_file)?;
            let parent_exe = std::fs::read_link(format!("/proc/{parent}/exe")).map_err(|_| "its starter cannot be read".to_string())?;
            let parent_start = start_time(parent)?;
            let parent_set = if parent_exe == Path::new(SESSION) {
                exec_maps(&parent_maps, None, root_file).map_err(foreign)?
            } else if parent_exe.to_str().is_some_and(|e| e == format!("{SESSION} (deleted)")) {
                // A crash's restart after an upgrade: the old session starts
                // the new compositor; the session is the one this login
                // recorded (reader's item 2).
                match record.as_ref().filter(|r| r.parent_pid == parent && r.parent_start == parent_start) {
                    Some(r) if exe_id(parent)? == r.parent_exe => exec_maps(&parent_maps, Some(&r.parent_maps), root_file).map_err(foreign)?,
                    _ => return Err(LOG_IN_AGAIN.into()),
                }
            } else {
                return Err("it was not started by exponential-session".into());
            };
            let leader = leader_of(&session).ok_or("its login names no leader")?;
            session_ok(&session, uid, leader)?;
            let chain = led_by(parent, leader, uid)?;
            drm_master(pidfd, pid)?;
            let fresh = Record {
                version: 1,
                uid,
                login: login.clone(),
                boot_id: boot,
                pid,
                start,
                exe: exe_id(pid)?,
                maps: maps_set,
                parent_pid: parent,
                parent_start,
                parent_exe: exe_id(parent)?,
                parent_maps: parent_set,
                release: std::fs::read_to_string(crate::RELEASE_FILE).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()),
            };
            alive(pidfd)?;
            write_record(trusted, owner, &fresh)?;
            let ((jit, jit_bytes), (rwx, rwx_bytes)) = anonymous_code(&maps);
            eprintln!(
                "checked in full: compositor {pid} of login {login}, started by exponential-session {parent}, {}; anonymous code: {jit} read-only regions ({} KiB), {rwx} writable ({} KiB)",
                chain.join(" <- "),
                jit_bytes / 1024,
                rwx_bytes / 1024
            );
        }
    }
    // Everything above was the process the pidfd names, still running.
    alive(pidfd)?;
    if ppid(pid)? != parent {
        return Err("its parent changed while it was checked".into());
    }
    Ok(Peer { pid, uid, login })
}

/// The granting verbs' check on top: the recorded process still holds the
/// seat's DRM master in an active login, and its release is not below the
/// package's minimum for grants (`min_file`, if any).
fn strict_at(pidfd: &OwnedFd, peer: &Peer, trusted: &Path, owner: u32, min_file: &Path) -> Result<(), String> {
    if pidfd_pid(pidfd)? != peer.pid {
        return Err("not the checked process".into());
    }
    let session = std::fs::read_to_string(format!("/run/systemd/sessions/{}", peer.login)).map_err(|e| format!("its login: {e}"))?;
    session_ok(&session, peer.uid, leader_of(&session).ok_or("its login names no leader")?)?;
    drm_master(pidfd, peer.pid)?;
    if let Ok(min) = std::fs::read_to_string(min_file) {
        let record = read_record(trusted, owner, peer.uid, &peer.login, &boot_id()?).ok_or("its login has no record")?;
        if !release_at_least(record.release.as_deref(), min.trim()) {
            return Err("Exponential Desktop was updated: log out and in again to finish the update before you allow anything new".into());
        }
    }
    alive(pidfd)
}

/// `release` (a.b.c) is at least `min`; an unknown one is not.
pub fn release_at_least(release: Option<&str>, min: &str) -> bool {
    let parse = |v: &str| v.split('.').map(|p| p.parse::<u64>().ok()).collect::<Option<Vec<u64>>>();
    match (release.and_then(parse), parse(min)) {
        (Some(have), Some(want)) => have >= want,
        _ => false,
    }
}

/// The process the pidfd holds has not ended (the reader on the VM's
/// EPERM: no signal, which needs CAP_KILL across users and whose errors
/// would read as an answer; a pidfd is readable once its process exited,
/// a zombie included). A failed poll is an error, never "alive".
fn alive(pidfd: &OwnedFd) -> Result<(), String> {
    let mut fds = [libc::pollfd { fd: pidfd.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
    // Safety: one pollfd of ours, no wait.
    match unsafe { libc::poll(fds.as_mut_ptr(), 1, 0) } {
        0 => Ok(()),
        n if n > 0 => Err("it ended while it was checked".into()),
        _ => Err(format!("its liveness: {}", std::io::Error::last_os_error())),
    }
}

/// The login's record of `uid`'s compositor under `trusted` (`owner`'s,
/// root's in the service): none when missing, foreign (another uid, login
/// or boot) or unparsable.
pub fn read_record(trusted: &Path, owner: u32, uid: u32, login: &str, boot: &str) -> Option<Record> {
    if !crate::holds::valid_login(login) {
        return None;
    }
    let dir = crate::store::open_store(&trusted.join(uid.to_string()), owner).ok()?;
    let record: Record = crate::store::read_named(&dir, owner, login).ok()??;
    (record.version == 1 && record.uid == uid && record.login == login && record.boot_id == boot).then_some(record)
}

/// Written only after a full check: `trusted/<uid>/` made 0700 and
/// checked, the file 0600 through a new file renamed over.
fn write_record(trusted: &Path, owner: u32, record: &Record) -> Result<(), String> {
    let dir = crate::holds::user_dir(trusted, owner, record.uid)?;
    crate::store::write_named(&dir, &record.login, record)
}

fn boot_id() -> Result<String, String> {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id").map(|b| b.trim().to_string()).map_err(|e| format!("the boot id: {e}"))
}

/// `(st_dev, st_ino)` of the process's executable (deleted or not).
fn exe_id(pid: u32) -> Result<(u64, u64), String> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(format!("/proc/{pid}/exe")).map(|m| (m.dev(), m.ino())).map_err(|e| format!("its executable: {e}"))
}

/// The process's start time (`stat` field 22).
fn start_time(pid: u32) -> Result<u64, String> {
    stat_start(&std::fs::read_to_string(format!("/proc/{pid}/stat")).map_err(|e| e.to_string())?)
}

/// Field 22 of a `stat` line.
pub fn stat_start(stat: &str) -> Result<u64, String> {
    let rest = stat.rsplit_once(')').map(|(_, r)| r).ok_or("no stat")?;
    rest.split_whitespace().nth(19).and_then(|s| s.parse().ok()).ok_or_else(|| "no start time".into())
}

/// logind's session, for every request: the person's, local, on seat0,
/// wayland (active or not: a withdraw works while locked or away).
pub fn session_base(session: &str, uid: u32) -> Result<(), String> {
    let get = |key: &str| session.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
    for (key, want) in [("UID", uid.to_string()), ("REMOTE", "0".into()), ("SEAT", "seat0".into()), ("TYPE", "wayland".into())] {
        if get(key) != Some(want.as_str()) {
            return Err(format!("its login's {key} is not {want}"));
        }
    }
    Ok(())
}

/// The most writable and executable anonymous memory let through: glapi's
/// one exec heap (10 MiB in today's Mesa).
pub const MAX_RWX: u64 = 16 << 20;

/// Whether a root file named so `named` is mapped executable (the check
/// of every executable mapping decides whether it is root's).
fn mapped(maps: &str, named: impl Fn(&str) -> bool) -> bool {
    maps.lines().any(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        fields.get(1).is_some_and(|p| p.contains('x')) && fields.get(5).is_some_and(|p| p.starts_with('/')) && fields.get(5).and_then(|p| Path::new(p).file_name()).and_then(|n| n.to_str()).is_some_and(&named)
    })
}

/// The bytes `a-b` (hex) spans.
fn range_size(range: &str) -> u64 {
    range.split_once('-').and_then(|(a, b)| Some(u64::from_str_radix(b, 16).ok()?.saturating_sub(u64::from_str_radix(a, 16).ok()?))).unwrap_or(u64::MAX)
}

/// How much anonymous code `maps` holds, for the log at the pin:
/// ((read-only regions, bytes), (writable regions, bytes)).
pub fn anonymous_code(maps: &str) -> ((usize, u64), (usize, u64)) {
    let mut counts = ((0, 0), (0, 0));
    for line in maps.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() == 5 && fields[1].contains('x') && fields[3] == "00:00" && fields[4] == "0" {
            let slot = if fields[1].contains('w') { &mut counts.1 } else { &mut counts.0 };
            *slot = (slot.0 + 1, slot.1 + range_size(fields[0]));
        }
    }
    counts
}

/// Every executable mapping of `maps`: a root file on disk now, or (with
/// `recorded`) a deleted file whose (device, inode) the full check
/// recorded. Anonymous code (no file: device 00:00, inode 0, no name) is
/// the process's own making (Mesa: llvmpipe's JIT, glapi's dispatch
/// stubs): nothing else can write into or map into a non-dumpable
/// AT_SECURE process whose every file-backed code is root's, and the
/// compositor turns Mesa's disk cache (code the person could write) off.
/// It passes (outside the set) only private, and only while the library
/// that makes it is mapped executable from a root file, as this service
/// sees it (never what the compositor says): read-only code needs a
/// `libLLVM*`, `libgallium*`, `*_dri.so` or swrast; one writable and
/// executable region (glapi's exec heap, 10 MiB today) needs `libglapi`,
/// `libGLdispatch`, `libGL`, `libEGL` or `libGLX`, and at most
/// [`MAX_RWX`]: a second or a bigger one is refused by range and size, so
/// a new Mesa shows as a named refusal. A memfd, `[stack]`, `[heap]` or
/// any other named or file mapping never passes. Returns the set.
pub fn exec_maps(maps: &str, recorded: Option<&[(String, u64)]>, root_file: impl Fn(&Path) -> Result<(), String>) -> Result<Vec<(String, u64)>, String> {
    let mut set = Vec::new();
    let jit = mapped(maps, |n| n.starts_with("libLLVM") || n.starts_with("libgallium") || n.contains("_dri.so") || n.contains("swrast"));
    let dispatch = mapped(maps, |n| ["libglapi", "libGLdispatch", "libGL.", "libEGL", "libGLX"].iter().any(|l| n.starts_with(l)));
    let mut rwx = 0;
    for line in maps.lines() {
        let fields: Vec<&str> = line.splitn(6, char::is_whitespace).collect();
        let (Some(perms), path) = (fields.get(1), fields.get(5).map(|p| p.trim())) else { continue };
        if !perms.contains('x') {
            continue;
        }
        let id = (fields.get(3).unwrap_or(&"").to_string(), fields.get(4).and_then(|i| i.parse::<u64>().ok()).unwrap_or(0));
        match path {
            Some("[vdso]") | Some("[vsyscall]") => continue,
            None | Some("") if id == ("00:00".to_string(), 0) => {
                if !perms.ends_with('p') {
                    return Err("it runs code from shared anonymous memory".into());
                }
                if perms.contains('w') {
                    let range = fields[0];
                    let size = range_size(range);
                    rwx += 1;
                    if !dispatch {
                        return Err(format!("it has writable and executable memory ({range}) with no GL dispatch library loaded"));
                    }
                    if rwx > 1 || size > MAX_RWX {
                        return Err(format!("it has writable and executable memory beyond Mesa's one exec heap ({range}, {} KiB, region {rwx})", size / 1024));
                    }
                } else if !jit {
                    return Err("it runs code from anonymous memory with no Mesa or LLVM loaded".into());
                }
                continue;
            }
            Some(p) if p.starts_with('/') && p.ends_with(" (deleted)") => {
                if !recorded.is_some_and(|r| r.contains(&id)) {
                    return Err(format!("it runs code from a deleted file it was not checked with ({p})"));
                }
            }
            Some(p) if p.starts_with('/') => root_file(Path::new(p))?,
            _ => return Err(format!("it runs code that is no root file's ({})", path.unwrap_or("anonymous"))),
        }
        if !set.contains(&id) {
            set.push(id);
        }
    }
    Ok(set)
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
fn led_by(session: u32, leader: u32, uid: u32) -> Result<Vec<String>, String> {
    let mut chain = Vec::new();
    let mut at = ppid(session)?;
    for _ in 0..=MAX_HOPS {
        let status = std::fs::read_to_string(format!("/proc/{at}/status")).map_err(|e| e.to_string())?;
        let exe = std::fs::read_link(format!("/proc/{at}/exe")).map_err(|_| "its session's starter cannot be read".to_string())?;
        if at == leader {
            if !all_ids(&status, "Uid:", 0) {
                return Err("its session's leader does not run as root".into());
            }
            root_file(&exe).map_err(|_| "its session's leader runs from a file others may write".to_string())?;
            chain.push(format!("leader {}", exe.display()));
            return Ok(chain);
        }
        if !all_ids(&status, "Uid:", uid) {
            return Err("its session was started through another user's process".into());
        }
        root_file(&exe).map_err(|_| "its session was started through a file others may write".to_string())?;
        chain.push(exe.display().to_string());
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
    // A copy the kernel refused is said, never read as "no master".
    let mut refused: Option<std::io::Error> = None;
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
            refused = Some(std::io::Error::last_os_error());
            continue;
        }
        // Safety: a new descriptor, ours.
        let card = unsafe { OwnedFd::from_raw_fd(raw as libc::c_int) };
        if is_master(&card) {
            return Ok(());
        }
    }
    match refused {
        // Yama 3 refuses every attach, CAP_SYS_PTRACE or not.
        Some(e) if std::fs::read_to_string("/proc/sys/kernel/yama/ptrace_scope").is_ok_and(|v| v.trim() == "3") => {
            Err(format!("its display device could not be checked ({e}): kernel.yama.ptrace_scope is 3, which eDE's screen permissions do not support"))
        }
        Some(e) => Err(format!("its display device could not be checked: {e}")),
        None => Err("it holds no DRM master".into()),
    }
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
    /// The reader on the VM's EPERM: liveness is a poll of the pidfd, no
    /// signal: a running child is alive, an exited one (a zombie, not yet
    /// reaped) and a reaped one are not.
    #[test]
    fn liveness_is_a_poll_of_the_pidfd() {
        use std::os::fd::FromRawFd;
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        // Safety: pidfd_open with no flags; a new descriptor, ours.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, child.id() as libc::c_int, 0) };
        assert!(fd >= 0);
        let pidfd = unsafe { super::OwnedFd::from_raw_fd(fd as libc::c_int) };
        assert_eq!(super::alive(&pidfd), Ok(()));
        child.kill().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(super::alive(&pidfd).unwrap_err(), "it ended while it was checked", "a zombie");
        child.wait().unwrap();
        assert_eq!(super::alive(&pidfd).unwrap_err(), "it ended while it was checked", "reaped");
    }

    #[test]
    fn status_fields_are_read_by_name() {
        let status = "Name:\tx\nTracerPid:\t0\nNoNewPrivs:\t1\nSeccomp:\t2\n";
        assert_eq!(super::status_field(status, "TracerPid"), Some("0"));
        assert_eq!(super::status_field(status, "NoNewPrivs"), Some("1"));
        assert_eq!(super::status_field(status, "Seccomp"), Some("2"));
        assert_eq!(super::status_field(status, "Tracer"), None, "a field is named in full");
    }

    /// #EDE-327: the directory of a non-dumpable process stays the
    /// person's; [`super::non_dumpable`] looks at the entries inside.
    #[test]
    fn a_non_dumpable_process_is_told_by_its_entries_not_its_directory() {
        use std::os::unix::fs::MetadataExt;
        // Safety: geteuid has no preconditions.
        if unsafe { libc::geteuid() } == 0 {
            return; // root owns every entry anyway
        }
        // Safety: the child only calls async-signal-safe prctl and pause.
        let spawn = |refuse: bool| unsafe {
            let pid = libc::fork();
            assert!(pid >= 0);
            if pid == 0 {
                if refuse {
                    libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
                }
                loop {
                    libc::pause();
                }
            }
            pid
        };
        let (refused, plain) = (spawn(true), spawn(false));
        let proc = |pid: i32| std::path::PathBuf::from(format!("/proc/{pid}"));
        let mut told = false;
        for _ in 0..200 {
            if super::non_dumpable(&proc(refused)) == Ok(true) {
                told = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let directory = std::fs::metadata(proc(refused)).map(|m| m.uid());
        let plain_told = super::non_dumpable(&proc(plain));
        for pid in [refused, plain] {
            // Safety: our own children, recorded above.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
                libc::waitpid(pid, std::ptr::null_mut(), 0);
            }
        }
        assert!(told, "PR_SET_DUMPABLE 0 makes its entries root's");
        assert_ne!(directory.unwrap(), 0, "its directory keeps the person's uid");
        assert_eq!(plain_told, Ok(false));
    }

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
    fn start_times_releases_and_records() {
        let stat = "4242 (exponential-co) S 4200 4242 4242 0 -1 4194560 1 0 0 0 5 3 0 0 20 0 9 0 777123 1000 50";
        assert_eq!(stat_start(stat), Ok(777123));
        assert_eq!(stat_start("1 (a) b) S 0 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 42 1 1"), Ok(42), "a ')' in the name");
        assert!(release_at_least(Some("0.2.60"), "0.2.60") && release_at_least(Some("0.3.0"), "0.2.60"));
        assert!(!release_at_least(Some("0.2.59"), "0.2.60") && !release_at_least(None, "0.2.60"));
        let dir = crate::store::tests::Dir::new();
        let me = crate::store::tests::me();
        let record = Record { version: 1, uid: 1000, login: "c2".into(), boot_id: "b".into(), pid: 9, start: 7, exe: (1, 2), maps: vec![("08:01".into(), 2)], parent_pid: 8, parent_start: 6, parent_exe: (1, 3), parent_maps: vec![], release: Some("0.2.60".into()) };
        write_record(dir.path(), me, &record).unwrap();
        assert_eq!(read_record(dir.path(), me, 1000, "c2", "b"), Some(record.clone()));
        assert_eq!(read_record(dir.path(), me, 1000, "c2", "another boot"), None);
        assert_eq!(read_record(dir.path(), me, 1001, "c2", "b"), None, "another person's");
        assert_eq!(read_record(dir.path(), me, 1000, "../c2", "b"), None);
        use std::os::unix::fs::MetadataExt;
        assert_eq!(std::fs::metadata(dir.path().join("1000/c2")).unwrap().mode() & 0o7777, 0o600);
        assert_eq!(std::fs::metadata(dir.path().join("1000")).unwrap().mode() & 0o7777, 0o700);
        std::fs::write(dir.path().join("1000/c3"), "{not a record").unwrap();
        assert_eq!(read_record(dir.path(), me, 1000, "c3", "b"), None, "unparsable: no record");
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
        assert_eq!(exec_maps(good, None, root_ok).unwrap(), vec![("08:01".to_string(), 1), ("08:01".to_string(), 2)]);
        assert!(exec_maps("7f00-7f01 r-xp 0 08:01 2 /home/n/evil.so\n", None, root_ok).is_err());
        let llvm = "7e00-7e01 r-xp 0 08:01 5 /usr/lib/x86_64-linux-gnu/libLLVM.so.20.1\n";
        assert_eq!(exec_maps(&format!("{llvm}7f00-7f01 r-xp 0 00:00 0 \n7f02-7f03 r-xp 0 00:00 0\n"), None, root_ok).unwrap(), vec![("08:01".to_string(), 5)], "anonymous code: its own JIT's");
        assert!(exec_maps("7f00-7f01 r-xp 0 00:00 0 \n", None, root_ok).is_err(), "anonymous code with no JIT mapped");
        assert!(exec_maps(&format!("{llvm}7f02-7f03 rwxp 0 00:00 0\n"), None, root_ok).is_err(), "writable and executable with no GL dispatch library");
        let glapi = "7d00-7d01 r-xp 0 08:01 6 /usr/lib/x86_64-linux-gnu/libglapi.so.0.0.0\n";
        assert!(exec_maps(&format!("{llvm}{glapi}7dda1d400000-7dda1de00000 rwxp 0 00:00 0\n"), None, root_ok).is_ok(), "glapi's exec heap (10 MiB)");
        assert!(exec_maps(&format!("{glapi}7dda1d400000-7dda1de00000 rwxp 0 00:00 0\n"), None, root_ok).is_ok(), "the exec heap needs no LLVM");
        let two = exec_maps(&format!("{glapi}7dda1d400000-7dda1de00000 rwxp 0 00:00 0\n7e00000000-7e00001000 rwxp 0 00:00 0\n"), None, root_ok).unwrap_err();
        assert!(two.contains("7e00000000-7e00001000") && two.contains("region 2"), "{two}");
        let big = exec_maps(&format!("{glapi}7d0000000000-7d0001001000 rwxp 0 00:00 0\n"), None, root_ok).unwrap_err();
        assert!(big.contains("16388 KiB"), "{big}");
        assert!(exec_maps(&format!("{glapi}7f02-7f03 rwxs 0 00:00 0\n"), None, root_ok).is_err(), "shared");
        assert!(exec_maps(&format!("{glapi}7ffd-7ffe rwxp 0 00:00 0 [stack]\n"), None, root_ok).is_err(), "an executable stack");
        assert!(exec_maps(&format!("{llvm}7f02-7f03 r-xs 0 00:00 0\n"), None, root_ok).is_err(), "shared");
        assert!(exec_maps(&format!("{llvm}7ffd-7ffe r-xp 0 00:00 0 [stack]\n"), None, root_ok).is_err(), "an executable stack");
        assert!(exec_maps(&format!("{llvm}5600-5601 r-xp 0 00:00 0 [heap]\n"), None, root_ok).is_err(), "an executable heap");
        assert_eq!(anonymous_code(&format!("{llvm}7f00-7f10 r-xp 0 00:00 0 \n7f20-7f30 r-xp 0 00:00 0\n7f40-7f80 rwxp 0 00:00 0\n")), ((2, 0x20), (1, 0x40)));
        assert!(exec_maps(&format!("{llvm}7f00-7f01 r-xp 0 00:01 7 /memfd:x (deleted)\n"), None, root_ok).is_err(), "a memfd is no anonymous code");
        assert!(exec_maps(&format!("{llvm}7f00-7f01 r-xp 0 00:00 0 [anon:jit]\n"), None, root_ok).is_err(), "a named mapping is not let through");
        assert!(exec_maps(&format!("{llvm}7f00-7f01 r-xp 0 00:05 3 \n"), None, root_ok).is_err(), "a nameless mapping of a file is not anonymous");
        let deleted = "7f00-7f01 r-xp 0 08:01 2 /usr/lib/x.so (deleted)\n";
        assert!(exec_maps(deleted, None, root_ok).is_err(), "a full check takes no deleted file");
        assert!(exec_maps(deleted, Some(&[("08:01".to_string(), 2)]), root_ok).is_ok(), "the re-check: the file it was checked with, deleted by an upgrade");
        assert!(exec_maps(deleted, Some(&[("08:01".to_string(), 3)]), root_ok).is_err(), "another inode");
        assert!(exec_maps("7f00-7f01 r-xp 0 08:01 9 /home/n/new.so\n", Some(&[("08:01".to_string(), 9)]), root_ok).is_err(), "a new mapping is a root file on disk");
        assert!(root_file(Path::new("/usr/bin")).is_ok());
        assert!(root_file(&std::env::temp_dir()).is_err(), "a sticky directory others write");
    }

    /// The eDE VM, as root: `EDE_GRANTS_PID` (the session's compositor)
    /// passes the check (full, or the re-check when `EDE_GRANTS_TRUSTED`
    /// holds its record; `EDE_GRANTS_EXPECT=log_in_again`: refused so);
    /// each of `EDE_GRANTS_OTHERS` (pids) fails it.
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
        // The service's own directory is not touched: a test's, root's 0700.
        let trusted = std::path::PathBuf::from(std::env::var("EDE_GRANTS_TRUSTED").unwrap());
        let ours = checked(&open(pid), uid(pid), &trusted, 0);
        println!("@@ compositor {pid}: {ours:?}");
        for other in std::env::var("EDE_GRANTS_OTHERS").unwrap_or_default().split_whitespace().filter_map(|p| p.parse::<u32>().ok()) {
            let theirs = checked(&open(other), uid(other), &trusted, 0);
            println!("@@ other {other}: {theirs:?}");
            assert!(theirs.is_err(), "{other} passed");
        }
        match std::env::var("EDE_GRANTS_EXPECT").as_deref() {
            Ok("log_in_again") => assert_eq!(ours, Err(LOG_IN_AGAIN.to_string())),
            _ => assert!(ours.is_ok()),
        }
        println!("@@ records: {:?}", std::fs::read_dir(trusted.join(uid(pid).to_string())).map(|d| d.flatten().map(|e| e.file_name()).collect::<Vec<_>>()));
    }
}
