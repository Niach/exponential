//! #EXP-2805: which run a local process belongs to, by its ANCESTRY.
//!
//! The device's screen servers (computer use, screen memory, code mode) no
//! longer admit a run by a bearer in the agent's environment: any process of
//! the person's can read `/proc/<pid>/environ`. They grant LOCALLY instead
//! (`emcp::local`): a connection is the run whose agent process is an
//! ANCESTOR of the process holding it (Linux: the client end of a loopback
//! connection, [`holder_of_socket`]; macOS: the peer of the `__mcp-bridge`
//! relay's socket). The agent CLI itself, its tool commands and subagents
//! all descend from it, and a process the person started elsewhere does not.
//!
//! [`register`] records every agent [`crate::engine::transport::spawn_lines`]
//! starts for a session (its pid and start time), [`forget`] drops it once
//! reaped; [`session_of`] walks a pid's parents up to a registered root.
//!
//! The walk is race-proof at every hop: each process on the way is held by
//! a pidfd while its `(start, ppid)` is read and must still be alive after
//! (Linux), and a parent that started AFTER its child is a reused pid: the
//! walk is refused. A root matches by pid AND start time.
//!
//! What this cannot tell apart (documented in `emcp`'s README): code the
//! run itself was made to execute (a planted hook, a swapped CLI binary in
//! `~/.local/bin`, a worktree script) runs inside the tree and IS the run.
//! A tool process that daemonizes (double fork) loses its ancestry and is
//! refused. A same-user debugger (Yama `ptrace_scope` 0, macOS developer
//! mode) can make any run's process do anything.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// How far a walk climbs before it gives up (a run's tree is never this deep).
const MAX_DEPTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Root {
    pid: u32,
    start: u64,
}

fn roots() -> &'static Mutex<HashMap<String, Vec<Root>>> {
    static ROOTS: OnceLock<Mutex<HashMap<String, Vec<Root>>>> = OnceLock::new();
    ROOTS.get_or_init(Default::default)
}

/// `pid` (just spawned, not yet reaped) is an agent process of `session`.
/// A pid whose start cannot be read is not recorded (its tree is refused).
pub fn register(session: &str, pid: u32) {
    let Some(start) = process::start(pid) else {
        log::warn!("run peers: the start of {pid} ({session}) cannot be read; its tree reaches no local server");
        return;
    };
    let mut roots = roots().lock().unwrap_or_else(|e| e.into_inner());
    let list = roots.entry(session.to_string()).or_default();
    list.retain(|root| root.pid != pid);
    list.push(Root { pid, start });
}

/// The agent `pid` of `session` was reaped: its tree is nobody's any more.
pub fn forget(session: &str, pid: u32) {
    let mut roots = roots().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(list) = roots.get_mut(session) {
        list.retain(|root| root.pid != pid);
        if list.is_empty() {
            roots.remove(session);
        }
    }
}

/// The session whose registered agent is `pid` or an ancestor of it.
pub fn session_of(pid: u32) -> Option<String> {
    let roots: Vec<(String, Root)> = {
        let roots = roots().lock().unwrap_or_else(|e| e.into_inner());
        roots.iter().flat_map(|(session, list)| list.iter().map(move |root| (session.clone(), *root))).collect()
    };
    if roots.is_empty() {
        return None;
    }
    let mut current = pid;
    let mut child_start: Option<u64> = None;
    for _ in 0..MAX_DEPTH {
        let hop = process::Hop::read(current)?;
        if child_start.is_some_and(|child| hop.start > child) {
            // A parent younger than its child: the pid was reused.
            return None;
        }
        if let Some((session, _)) = roots.iter().find(|(_, root)| root.pid == current && root.start == hop.start) {
            return Some(session.clone());
        }
        if hop.ppid <= 1 {
            return None;
        }
        child_start = Some(hop.start);
        current = hop.ppid;
    }
    None
}

/// #EXP-2805 (Linux): the process (and its session) of a registered agent's
/// TREE that holds the socket `inode` (`socket:[inode]` among a process's
/// fds): the client end of a loopback connection, found where it lives.
/// Every process of every registered tree is looked at while a pidfd holds
/// it, and each holder's session is then read by its ancestry
/// ([`session_of`]), so a pid that was reused on the way names nobody. A
/// same-user program cannot reach into a socket another process holds
/// (`/proc/<pid>/fd/N` on a socket is ENXIO, `pidfd_getfd` needs ptrace),
/// so the holder IS who speaks on it.
///
/// Fails closed: no holder, holders of two sessions (a socket passed
/// between runs), a holder whose ancestry no longer reads, or a tree too
/// big to scan → `None`. A process exiting mid-scan can only hide its
/// children from the scan (a miss, which the caller retries), never add a
/// holder.
#[cfg(target_os = "linux")]
pub fn holder_of_socket(inode: u64) -> Option<(u32, String)> {
    let roots: Vec<u32> = {
        let roots = roots().lock().unwrap_or_else(|e| e.into_inner());
        roots.values().flatten().map(|root| root.pid).collect()
    };
    let wanted = format!("socket:[{inode}]");
    let mut seen = std::collections::HashSet::new();
    let mut queue: Vec<u32> = roots;
    let mut found: Option<(u32, String)> = None;
    while let Some(pid) = queue.pop() {
        if !seen.insert(pid) {
            continue;
        }
        if seen.len() > MAX_TREE {
            return None;
        }
        let held = process::Held::open(pid);
        if process::holds(pid, &wanted) && held.as_ref().is_none_or(process::Held::alive) {
            let session = session_of(pid)?;
            match &found {
                Some((_, first)) if *first != session => return None,
                Some(_) => {}
                None => found = Some((pid, session)),
            }
        }
        queue.extend(process::children(pid));
    }
    found
}

/// How many processes a socket search looks at, at most.
#[cfg(target_os = "linux")]
const MAX_TREE: usize = 4096;

#[cfg(target_os = "linux")]
mod process {
    use std::os::fd::{FromRawFd, OwnedFd};

    /// One process on the way up, read while held.
    pub(super) struct Hop {
        pub(super) start: u64,
        pub(super) ppid: u32,
    }

    impl Hop {
        /// `pid`'s start and parent, read while a pidfd holds it: the read
        /// belongs to that process when it is still alive after. A kernel
        /// without pidfds reads the stat twice and wants the same start.
        pub(super) fn read(pid: u32) -> Option<Hop> {
            let pidfd = pidfd_open(pid);
            let (start, ppid) = stat_of(pid)?;
            match &pidfd {
                Some(fd) if exited(fd) => return None,
                Some(_) => {}
                None => {
                    if stat_of(pid)?.0 != start {
                        return None;
                    }
                }
            }
            Some(Hop { start, ppid })
        }
    }

    pub(super) fn start(pid: u32) -> Option<u64> {
        stat_of(pid).map(|(start, _)| start)
    }

    /// `(start, ppid)` from `/proc/<pid>/stat` (after the command, which
    /// may hold spaces and parentheses itself).
    fn stat_of(pid: u32) -> Option<(u64, u32)> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let rest = &stat[stat.rfind(')')? + 2..];
        let fields: Vec<&str> = rest.split(' ').collect();
        // `rest` starts at field 3 (state): ppid is field 4, starttime 22.
        Some((fields.get(19)?.parse().ok()?, fields.get(1)?.parse().ok()?))
    }

    fn pidfd_open(pid: u32) -> Option<OwnedFd> {
        // Safety: pidfd_open(2) takes a pid and flags and returns a new fd.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
        // Safety: a descriptor the kernel just made for us.
        (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd as i32) })
    }

    /// A process held while it is looked at.
    pub(super) struct Held(OwnedFd);

    impl Held {
        pub(super) fn open(pid: u32) -> Option<Held> {
            pidfd_open(pid).map(Held)
        }

        pub(super) fn alive(&self) -> bool {
            !exited(&self.0)
        }
    }

    /// `pid` has an fd that reads back as `wanted` (`socket:[inode]`).
    pub(super) fn holds(pid: u32, wanted: &str) -> bool {
        let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else { return false };
        fds.flatten().any(|fd| std::fs::read_link(fd.path()).is_ok_and(|target| target.as_os_str() == wanted))
    }

    /// `pid`'s children, of every thread.
    pub(super) fn children(pid: u32) -> Vec<u32> {
        let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else { return Vec::new() };
        let mut children = Vec::new();
        for task in tasks.flatten() {
            if let Ok(list) = std::fs::read_to_string(task.path().join("children")) {
                children.extend(list.split_whitespace().filter_map(|child| child.parse::<u32>().ok()));
            }
        }
        children
    }

    /// A pidfd is readable once its process exited.
    pub(crate) fn exited(fd: &OwnedFd) -> bool {
        use std::os::fd::AsRawFd;
        let mut poll = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // Safety: one pollfd, no wait.
        let ready = unsafe { libc::poll(&mut poll, 1, 0) };
        ready > 0
    }
}

#[cfg(target_os = "macos")]
mod process {
    /// One process on the way up.
    pub(super) struct Hop {
        pub(super) start: u64,
        pub(super) ppid: u32,
    }

    impl Hop {
        /// `pid`'s start (microseconds) and parent. macOS has no pidfd: a
        /// pid reused between the reads is caught by the start ordering.
        pub(super) fn read(pid: u32) -> Option<Hop> {
            let info = bsd_info(pid)?;
            Some(Hop { start: start_of(&info), ppid: info.pbi_ppid })
        }
    }

    pub(super) fn start(pid: u32) -> Option<u64> {
        bsd_info(pid).map(|info| start_of(&info))
    }

    fn start_of(info: &libc::proc_bsdinfo) -> u64 {
        info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec
    }

    fn bsd_info(pid: u32) -> Option<libc::proc_bsdinfo> {
        // Safety: a zeroed plain-data struct the call fills up to `size`.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        // Safety: `info` is `size` bytes.
        let got = unsafe { libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size) };
        (got == size).then_some(info)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod process {
    /// Windows: no local servers (they keep their loopback bearer).
    pub(super) struct Hop {
        pub(super) start: u64,
        pub(super) ppid: u32,
    }

    impl Hop {
        pub(super) fn read(_pid: u32) -> Option<Hop> {
            None
        }
    }

    pub(super) fn start(_pid: u32) -> Option<u64> {
        None
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ok() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A root `sh` that starts a grandchild (`sh -c 'sleep …'` under it)
    /// and prints the grandchild's pid.
    fn tree() -> (std::process::Child, u32) {
        let mut root = Command::new("sh")
            .args(["-c", "sh -c 'sleep 30' & echo $!; wait"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(root.stdout.as_mut().unwrap()), &mut line).unwrap();
        (root, line.trim().parse().unwrap())
    }

    #[test]
    fn a_descendant_is_its_roots_run_and_nobody_elses() {
        let (mut root, grandchild) = tree();
        let (mut other, other_child) = tree();
        register("run-peers-a", root.id());
        register("run-peers-b", other.id());
        wait_for("the grandchild", || session_of(grandchild).is_some());
        assert_eq!(session_of(grandchild).as_deref(), Some("run-peers-a"));
        assert_eq!(session_of(root.id()).as_deref(), Some("run-peers-a"));
        assert_eq!(session_of(other_child).as_deref(), Some("run-peers-b"));
        // This test process is neither tree's.
        assert_eq!(session_of(std::process::id()), None);
        forget("run-peers-a", root.id());
        assert_eq!(session_of(grandchild), None, "a forgotten root admits nobody");
        forget("run-peers-b", other.id());
        for child in [&mut root, &mut other] {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// #EXP-2805: the client end of a loopback connection is found in the
    /// tree that holds it, and nowhere else.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_socket_belongs_to_the_tree_that_holds_it() {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::MetadataExt;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // A grandchild that connects, prints its pid and its end's inode,
        // and holds the connection.
        let script = format!(
            "import os,socket,time; c=socket.create_connection(('127.0.0.1',{port})); print(os.getpid(), os.fstat(c.fileno()).st_ino, flush=True); time.sleep(30)"
        );
        let mut root = Command::new("sh")
            .args(["-c", &format!("python3 -I -c \"{script}\" & wait")])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (accepted, _) = listener.accept().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(root.stdout.as_mut().unwrap()), &mut line).unwrap();
        let mut fields = line.split_whitespace().map(|field| field.parse::<u64>().unwrap());
        let (holder, inode) = (fields.next().unwrap() as u32, fields.next().unwrap());
        register("run-peers-socket", root.id());
        assert_eq!(holder_of_socket(inode), Some((holder, "run-peers-socket".to_string())));
        // The server end (this test's, no run's) is nobody's.
        let server_end = std::fs::metadata(format!("/proc/self/fd/{}", accepted.as_raw_fd())).unwrap().ino();
        assert_eq!(holder_of_socket(server_end), None);
        forget("run-peers-socket", root.id());
        assert_eq!(holder_of_socket(inode), None, "a forgotten root's sockets are nobody's");
        // The holder is a pid this test read from its own child.
        let _ = Command::new("kill").arg(holder.to_string()).status();
        let _ = root.kill();
        let _ = root.wait();
    }

    #[test]
    fn a_root_matches_by_its_start_not_its_pid_alone() {
        let (mut root, grandchild) = tree();
        // A registration with the right pid but another start is a reused pid.
        {
            let mut roots = roots().lock().unwrap();
            roots.insert("run-peers-stale".into(), vec![Root { pid: root.id(), start: 1 }]);
        }
        assert_eq!(session_of(grandchild), None);
        roots().lock().unwrap().remove("run-peers-stale");
        let _ = root.kill();
        let _ = root.wait();
    }
}
