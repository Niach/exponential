//! #PERF-24: what a thread of this process waits in, read from `/proc`
//! while it waits. The loop's watchdog ([`crate::stats::LoopWatch`]) reads
//! the main thread's when its heartbeat is late: a hang or a stuck loop
//! then says which call held it and on what (a socket and the process at
//! its other end, a file, a path being opened), not only for how long.
//!
//! Racy by nature (the thread moves on; a descriptor number may be reused
//! by the time it is named) and only ever a diagnosis.

use std::os::unix::fs::FileExt;
use std::sync::OnceLock;

/// #PERF-24: the thread's `syscall` file, opened by [`keep_syscall_file`]
/// while the process could still open it.
static KEPT: OnceLock<(u32, std::fs::File)> = OnceLock::new();

/// #PERF-24: opens the calling thread's `/proc/…/syscall` now and keeps it,
/// for [`Blocked::syscall_file`]. Call it on the loop's thread BEFORE the
/// process turns non-dumpable (`PR_SET_DUMPABLE 0`, a real session's
/// compositor, #EDE-172 P4): that makes its `/proc` files root's, a later
/// open is refused (EACCES), while a descriptor opened before still reads.
/// Without it the watchdog could not tell the loop's poll from anything
/// else, and an idle loop was reported "stuck for over 2 s" with
/// `blocked_call=unknown`, state S (EDE-3 on 0.2.50–0.2.54).
pub fn keep_syscall_file() {
    let Some(tid) = current_tid() else { return };
    if let Ok(file) = std::fs::File::open(format!("/proc/self/task/{tid}/syscall")) {
        let _ = KEPT.set((tid, file));
    }
}

/// A thread's state, its system call and what that call is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    /// The kernel's one-letter state (`R` running, `S` sleeping, `D`
    /// uninterruptible: disk, FUSE, a driver).
    pub state: char,
    /// The system call (`recvfrom`, `futex`, ...), `user code` when it
    /// runs outside the kernel, `kernel` when it waits there outside a call.
    pub call: String,
    /// What the call is on: `socket:[…] to Xwayland (pid 812)`, a file's
    /// path, `open /tmp/.mount_x/usr/bin/y`.
    pub on: Option<String>,
    /// The kernel function it sleeps in (`wchan`), when the kernel says.
    pub wchan: Option<String>,
}

impl Blocked {
    /// Thread `tid` of this process now; `None` when it is gone.
    pub fn of(tid: u32) -> Option<Self> {
        Self::read(tid, None)
    }

    /// [`Blocked::of`], the call read from `syscall` when given (the file
    /// [`Blocked::syscall_file`] opened while it still could).
    pub fn read(tid: u32, syscall: Option<&std::fs::File>) -> Option<Self> {
        let task = format!("/proc/self/task/{tid}");
        let stat = std::fs::read_to_string(format!("{task}/stat")).ok()?;
        // `tid (comm) S …`: the comm may hold spaces and parentheses.
        let state = stat.rsplit_once(')')?.1.trim_start().chars().next()?;
        let wchan = std::fs::read_to_string(format!("{task}/wchan")).ok().map(|w| w.trim().to_string()).filter(|w| !w.is_empty() && w != "0");
        let line = match syscall {
            Some(file) => read_line(file),
            None => std::fs::read_to_string(format!("{task}/syscall")).ok(),
        };
        let (call, on) = line.as_deref().map_or_else(|| ("unknown".into(), None), call);
        Some(Self { state, call, on, wchan })
    }

    /// #EXP-2555: whether the thread whose `/proc/self/task/<tid>/syscall`
    /// is `file` sits in its loop's `epoll_wait` now (`None` when it is
    /// gone). The watchdog's every-50 ms look keeps the file open and reads
    /// it again in place (no path walk per look); the whole [`Blocked::of`]
    /// only when the loop is out of its poll.
    pub fn polling(file: &std::fs::File) -> Option<bool> {
        Some(call(&read_line(file)?).0.starts_with("epoll"))
    }

    /// #PERF-24: whether it sits in its poll by what the kernel says it
    /// sleeps in, for when its call could not be read (`unknown`).
    pub fn in_poll(&self) -> bool {
        self.call.starts_with("epoll") || (self.call == "unknown" && self.wchan.as_deref().is_some_and(|w| w.contains("epoll") || w == "ep_poll"))
    }

    /// The file [`Blocked::polling`] reads for thread `tid`.
    /// The one [`keep_syscall_file`] kept for `tid`, else opened now.
    pub fn syscall_file(tid: u32) -> Option<std::fs::File> {
        if let Some((kept, file)) = KEPT.get() {
            if *kept == tid {
                return file.try_clone().ok();
            }
        }
        std::fs::File::open(format!("/proc/self/task/{tid}/syscall")).ok()
    }

    /// One line: `recvfrom on socket:[42] to Xwayland (pid 812), state S, in unix_stream_read_generic`.
    pub fn describe(&self) -> String {
        let mut line = self.call.clone();
        if let Some(on) = &self.on {
            line.push_str(&format!(" on {on}"));
        }
        line.push_str(&format!(", state {}", self.state));
        if let Some(wchan) = &self.wchan {
            line.push_str(&format!(", in {wchan}"));
        }
        line
    }
}

/// This thread's id (`/proc/thread-self` names it).
pub fn current_tid() -> Option<u32> {
    std::fs::read_link("/proc/thread-self").ok()?.file_name()?.to_str()?.parse().ok()
}

/// The `/proc/…/syscall` line of an open file, read again from its start.
fn read_line(file: &std::fs::File) -> Option<String> {
    let mut buf = [0u8; 256];
    let n = file.read_at(&mut buf, 0).ok().filter(|n| *n > 0)?;
    std::str::from_utf8(&buf[..n]).ok().map(str::to_string)
}

/// What `/proc/…/syscall` says: the call and what it is on.
fn call(line: &str) -> (String, Option<String>) {
    let line = line.trim();
    if line == "running" {
        return ("user code".into(), None);
    }
    let mut words = line.split_whitespace();
    let Some(nr) = words.next().and_then(|n| n.parse::<i64>().ok()) else { return ("unknown".into(), None) };
    if nr < 0 {
        return ("kernel".into(), None);
    }
    let args: Vec<u64> = words.take(6).filter_map(|a| u64::from_str_radix(a.trim_start_matches("0x"), 16).ok()).collect();
    let Some(&(_, name, arg)) = SYSCALLS.iter().find(|(n, ..)| *n == nr) else { return (format!("syscall {nr}"), None) };
    let on = match arg {
        Arg::Fd => args.first().and_then(|&fd| i32::try_from(fd).ok()).map(fd_target),
        Arg::Path(i) => args.get(i).and_then(|&at| c_string_at(at)),
        Arg::None => None,
    };
    (name.to_string(), on)
}

/// Descriptor `fd` of this process: what it is, and for a socket the
/// process at its other end.
fn fd_target(fd: i32) -> String {
    let Ok(target) = std::fs::read_link(format!("/proc/self/fd/{fd}")) else { return format!("fd {fd} (closed since)") };
    let target = target.to_string_lossy().into_owned();
    if !target.starts_with("socket:") {
        return target;
    }
    match peer_of(fd) {
        Some(pid) if pid == std::process::id() => format!("{target} to this process"),
        Some(pid) => {
            let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).map(|c| c.trim().to_string()).unwrap_or_else(|_| "?".into());
            format!("{target} to {comm} (pid {pid})")
        }
        None => target,
    }
}

/// The process at the other end of Unix socket `fd` (`SO_PEERCRED`).
fn peer_of(fd: i32) -> Option<u32> {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // Safety: getsockopt writes at most `len` bytes into `cred`; a stale
    // or reused descriptor number fails or names something else (racy by
    // design, see the module).
    let ok = unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_PEERCRED, std::ptr::addr_of_mut!(cred).cast(), &mut len) } == 0;
    (ok && cred.pid > 0).then_some(cred.pid as u32)
}

/// The NUL-terminated string at `at` in this process (a path the waiting
/// call was given), read through `/proc/self/mem`: an address gone since
/// reads as nothing.
fn c_string_at(at: u64) -> Option<String> {
    let mem = std::fs::File::open("/proc/self/mem").ok()?;
    let mut buf = [0u8; 512];
    let n = mem.read_at(&mut buf, at).ok()?;
    let bytes = &buf[..n];
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(n);
    Some(String::from_utf8_lossy(&bytes[..end]).into_owned()).filter(|s| !s.is_empty())
}

#[derive(Clone, Copy)]
enum Arg {
    /// The first argument is a descriptor.
    Fd,
    /// Argument `n` points at a path.
    Path(usize),
    None,
}

/// The calls a loop waits in, by number on this architecture.
#[cfg(target_arch = "x86_64")]
const SYSCALLS: &[(i64, &str, Arg)] = &[
    (0, "read", Arg::Fd),
    (1, "write", Arg::Fd),
    (2, "open", Arg::Path(0)),
    (3, "close", Arg::Fd),
    (4, "stat", Arg::Path(0)),
    (5, "fstat", Arg::Fd),
    (6, "lstat", Arg::Path(0)),
    (7, "poll", Arg::None),
    (16, "ioctl", Arg::Fd),
    (17, "pread64", Arg::Fd),
    (18, "pwrite64", Arg::Fd),
    (19, "readv", Arg::Fd),
    (20, "writev", Arg::Fd),
    (21, "access", Arg::Path(0)),
    (35, "nanosleep", Arg::None),
    (42, "connect", Arg::Fd),
    (44, "sendto", Arg::Fd),
    (45, "recvfrom", Arg::Fd),
    (46, "sendmsg", Arg::Fd),
    (47, "recvmsg", Arg::Fd),
    (61, "wait4", Arg::None),
    (73, "flock", Arg::Fd),
    (74, "fsync", Arg::Fd),
    (75, "fdatasync", Arg::Fd),
    (89, "readlink", Arg::Path(0)),
    (202, "futex", Arg::None),
    (230, "clock_nanosleep", Arg::None),
    (232, "epoll_wait", Arg::None),
    (247, "waitid", Arg::None),
    (257, "openat", Arg::Path(1)),
    (262, "newfstatat", Arg::Path(1)),
    (267, "readlinkat", Arg::Path(1)),
    (269, "faccessat", Arg::Path(1)),
    (271, "ppoll", Arg::None),
    (281, "epoll_pwait", Arg::None),
    // #EXP-2555: what a loop idles in (the watchdog tells idle by `epoll`).
    (441, "epoll_pwait2", Arg::None),
    (332, "statx", Arg::Path(1)),
    (439, "faccessat2", Arg::Path(1)),
];

#[cfg(target_arch = "aarch64")]
const SYSCALLS: &[(i64, &str, Arg)] = &[
    (22, "epoll_pwait", Arg::None),
    (441, "epoll_pwait2", Arg::None),
    (29, "ioctl", Arg::Fd),
    (32, "flock", Arg::Fd),
    (48, "faccessat", Arg::Path(1)),
    (56, "openat", Arg::Path(1)),
    (57, "close", Arg::Fd),
    (63, "read", Arg::Fd),
    (64, "write", Arg::Fd),
    (65, "readv", Arg::Fd),
    (66, "writev", Arg::Fd),
    (67, "pread64", Arg::Fd),
    (68, "pwrite64", Arg::Fd),
    (73, "ppoll", Arg::None),
    (78, "readlinkat", Arg::Path(1)),
    (79, "newfstatat", Arg::Path(1)),
    (80, "fstat", Arg::Fd),
    (82, "fsync", Arg::Fd),
    (83, "fdatasync", Arg::Fd),
    (95, "waitid", Arg::None),
    (98, "futex", Arg::None),
    (101, "nanosleep", Arg::None),
    (115, "clock_nanosleep", Arg::None),
    (203, "connect", Arg::Fd),
    (206, "sendto", Arg::Fd),
    (207, "recvfrom", Arg::Fd),
    (211, "sendmsg", Arg::Fd),
    (212, "recvmsg", Arg::Fd),
    (260, "wait4", Arg::None),
    (291, "statx", Arg::Path(1)),
    (439, "faccessat2", Arg::Path(1)),
];

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const SYSCALLS: &[(i64, &str, Arg)] = &[];

#[cfg(all(test, any(target_arch = "x86_64", target_arch = "aarch64")))]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// A thread of this test, its id once it runs `blocked`.
    fn thread_in(blocked: impl FnOnce() + Send + 'static) -> u32 {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            tx.send(current_tid().expect("a tid")).unwrap();
            blocked();
        });
        rx.recv().unwrap()
    }

    /// `tid` once it sleeps in one of `calls`: a thread that has entered the
    /// call still runs (`R`) for a moment before it sleeps (`S`).
    fn waiting_in(tid: u32, calls: &[&str]) -> Blocked {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let now = Blocked::of(tid).expect("the thread is there");
            if now.state == 'S' && calls.contains(&now.call.as_str()) {
                return now;
            }
            assert!(Instant::now() < deadline, "never slept in {calls:?}: {now:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A loop waiting for a peer that does not answer: the call, the
    /// socket, and who is at its other end.
    #[test]
    fn a_read_from_a_silent_peer_names_the_socket_and_the_peer() {
        let (mine, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let tid = thread_in(move || {
            let mut buf = [0u8; 1];
            let _ = std::io::Read::read(&mut &theirs, &mut buf);
        });
        let blocked = waiting_in(tid, &["read", "recvfrom"]);
        assert_eq!(blocked.state, 'S');
        let on = blocked.on.clone().expect("on a descriptor");
        assert!(on.starts_with("socket:[") && on.ends_with(" to this process"), "{on}");
        assert!(blocked.describe().contains(" on socket:["), "{}", blocked.describe());
        std::io::Write::write_all(&mut &mine, b"x").unwrap();
    }

    /// An open that waits (here a FIFO without a writer; a dead FUSE
    /// mount alike): the path it opens.
    #[test]
    fn an_open_that_waits_names_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("no-writer");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        // Safety: a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let path = fifo.clone();
        let tid = thread_in(move || {
            let _ = std::fs::File::open(&path);
        });
        let blocked = waiting_in(tid, &["openat", "open"]);
        assert_eq!(blocked.on.as_deref(), Some(fifo.to_str().unwrap()));
        // A writer lets it go.
        let _writer = std::fs::OpenOptions::new().write(true).open(&fifo).unwrap();
    }

    /// The syscall file's other shapes.
    #[test]
    fn running_and_unknown_calls() {
        assert_eq!(call("running\n"), ("user code".into(), None));
        assert_eq!(call("-1 0x7ffd 0x7f00\n"), ("kernel".into(), None));
        assert_eq!(call("999999 0x0 0x0 0x0 0x0 0x0 0x0 0x7ffd 0x7f00").0, "syscall 999999");
        // This very thread reads its own file while it runs.
        assert_eq!(Blocked::of(current_tid().unwrap()).unwrap().state, 'R');
    }
}
