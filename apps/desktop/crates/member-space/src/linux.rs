//! The launcher and what it builds (see the crate doc). Plain syscalls: the
//! launcher is single-threaded until its space's process tree stands.

use std::ffi::{CStr, CString};
use std::io::{self, BufRead as _, Read as _, Write as _};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::{net, Spec, HOST_DIR, INIT_ARG, PROBE_ARG, PROGRAM, SESSION_INIT_ARG, SESSION_PROBE_ARG, SPACE_HOME, SPEC_ENV, TOOLS_DIR};

/// The launcher's exit code when the space could not be built.
const SETUP_FAILED: i32 = 125;
const TUN: &str = "exp0";

/// The system a space sees, read-only (a link of the host's root is kept a
/// link: `/bin -> usr/bin`).
const SYSTEM: [&str; 9] = ["usr", "bin", "sbin", "lib", "lib32", "lib64", "libx32", "libo32", "nix"];
/// Of `/etc` only what programs need to run: not the whole directory, where
/// a machine keeps its own secrets (npmrc, gitconfig, mounted credentials).
const ETC: [&str; 26] = [
    "alternatives", "ssl", "pki", "ca-certificates", "ca-certificates.conf", "crypto-policies", "ld.so.cache",
    "ld.so.conf", "ld.so.conf.d", "localtime", "timezone", "os-release", "lsb-release", "debian_version",
    "redhat-release", "mime.types", "magic", "protocols", "services", "fonts", "terminfo", "bash.bashrc", "shells",
    "gai.conf", "static", "openssl",
];

type Step<T> = Result<T, String>;

fn os(step: &str) -> String {
    format!("{step}: {}", io::Error::last_os_error())
}

fn check(result: libc::c_int, step: &str) -> Step<()> {
    if result < 0 { Err(os(step)) } else { Ok(()) }
}

fn cstr(path: &Path) -> Step<CString> {
    use std::os::unix::ffi::OsStrExt as _;
    CString::new(path.as_os_str().as_bytes()).map_err(|_| "a path with a NUL byte".to_string())
}

fn c(text: &str) -> CString {
    CString::new(text).unwrap_or_default()
}

pub fn unsupported() -> Option<&'static str> {
    let (real, effective) = unsafe { (libc::getuid(), libc::geteuid()) };
    if real == 0 || effective == 0 {
        // A namespace whose only user IS the host's root is no boundary.
        return Some("The daemon runs as root");
    }
    if real != effective {
        return Some("The daemon runs with changed privileges");
    }
    if !cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
        return Some("Not on this processor");
    }
    if !Path::new("/dev/net/tun").exists() {
        return Some("No /dev/net/tun");
    }
    None
}

// ── the launcher ──────────────────────────────────────────────────────────

pub fn launcher_main() -> ! {
    launcher_exit(launch(false))
}

/// #EXP-2231: a session space's launcher ([`crate::SESSION_ARG`]).
pub fn session_launcher_main() -> ! {
    launcher_exit(launch(true))
}

fn launcher_exit(launched: Step<i32>) -> ! {
    match launched {
        Ok(code) => std::process::exit(code),
        Err(err) => {
            eprintln!("member-space: {err}");
            std::process::exit(SETUP_FAILED);
        }
    }
}

fn read_spec() -> Step<Spec> {
    // Byte-wise: what follows the line on stdin is read later.
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    let mut stdin = unsafe { std::fs::File::from_raw_fd(libc::dup(0)) };
    loop {
        match stdin.read(&mut byte) {
            Ok(1) if byte[0] == b'\n' => break,
            Ok(1) if line.len() < 1 << 20 => line.push(byte[0]),
            _ => return Err("no spec".into()),
        }
    }
    serde_json::from_slice(&line).map_err(|err| format!("the spec: {err}"))
}

/// A session's spec, out of the launcher's environment (gone from it once
/// read: nothing the launcher starts inherits it).
fn read_env_spec() -> Step<Spec> {
    let text = std::env::var(SPEC_ENV).map_err(|_| "no spec".to_string())?;
    // Single-threaded still.
    unsafe { std::env::remove_var(SPEC_ENV) };
    serde_json::from_str(&text).map_err(|err| format!("the spec: {err}"))
}

/// Never a bind's path: the system, the space's own places, the kernel's.
const NOT_BOUND: [&str; 9] = ["/proc", "/dev", "/sys", "/exp", "/space", "/run", "/oldroot", "/newroot", "/boot"];

/// #EXP-2231: a session's binds, program and cwd, as the host resolved them.
fn validate_session(spec: &Spec, session: &crate::Session) -> Step<()> {
    let home = home_dir().map(|home| home.canonicalize().unwrap_or(home));
    for bind in &session.binds {
        let path = &bind.path;
        let real = path.canonicalize().map_err(|err| format!("{}: {err}", path.display()))?;
        if real != *path || !path.is_absolute() || path == Path::new("/") {
            return Err(format!("{} is not a real path", path.display()));
        }
        let system = SYSTEM.iter().chain(["etc"].iter()).any(|root| path.starts_with(Path::new("/").join(root)));
        if system || NOT_BOUND.iter().any(|root| path.starts_with(root)) {
            return Err(format!("{} lies in the system", path.display()));
        }
        // Never a whole HOME (or what holds it): its parts, by name.
        if home.as_deref().is_some_and(|home| home.starts_with(path)) {
            return Err(format!("{} holds the home directory", path.display()));
        }
        for dir in [&spec.data, &spec.host] {
            if dir.starts_with(path) || path.starts_with(dir) {
                return Err(format!("{} overlaps the space", path.display()));
            }
        }
    }
    if !session.program.is_absolute() || !session.cwd.is_absolute() {
        return Err("the program and its directory are absolute paths".into());
    }
    if !session.binds.iter().any(|bind| bind.write && session.cwd.starts_with(&bind.path)) {
        return Err(format!("{} is not the session's", session.cwd.display()));
    }
    if spec.args.is_empty() {
        return Err("the program has no argv".into());
    }
    for (_, addr) in &session.hosts {
        if !net::lan_allowed(addr.ip()) {
            return Err(format!("{addr} is never reachable"));
        }
    }
    Ok(())
}

/// The space's dirs and tools, as the host resolved them: no link may stand
/// for another place, and nothing of the host may lie in what a space sees.
fn validate(spec: &Spec) -> Step<()> {
    if let Some(reason) = unsupported() {
        return Err(reason.to_string());
    }
    for path in [&spec.data, &spec.host].into_iter().chain(spec.tools.iter().map(|(_, path)| path)) {
        let real = path.canonicalize().map_err(|err| format!("{}: {err}", path.display()))?;
        if real != *path {
            return Err(format!("{} is not a real path", path.display()));
        }
    }
    for dir in [&spec.data, &spec.host] {
        if SYSTEM.iter().any(|root| dir.starts_with(Path::new("/").join(root))) {
            return Err(format!("{} lies in the system", dir.display()));
        }
    }
    if let Some(home) = home_dir() {
        let home = home.canonicalize().unwrap_or(home);
        if SYSTEM.iter().any(|root| home.starts_with(Path::new("/").join(root))) {
            return Err(format!("the home directory {} lies in the system", home.display()));
        }
    }
    for (name, path) in &spec.tools {
        let plain = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !plain || !crate::bindable(path) {
            return Err(format!("{} is no tool", path.display()));
        }
    }
    if !spec.tools.iter().any(|(name, _)| Path::new(TOOLS_DIR).join(name) == Path::new(PROGRAM)) {
        return Err("the program is missing".into());
    }
    match &spec.session {
        Some(session) => validate_session(spec, session),
        None => Ok(()),
    }
}

/// The home directory the machine says this user has.
fn home_dir() -> Option<PathBuf> {
    unsafe {
        let entry = libc::getpwuid(libc::getuid());
        if entry.is_null() || (*entry).pw_dir.is_null() {
            return None;
        }
        let dir = CStr::from_ptr((*entry).pw_dir).to_string_lossy().into_owned();
        (dir.len() > 1).then(|| PathBuf::from(dir))
    }
}

/// `name:port`s as the host resolves them now, those a space may reach.
fn resolve(names: &[(String, u16)]) -> Vec<(String, std::net::SocketAddr)> {
    use std::net::ToSocketAddrs as _;
    names
        .iter()
        .flat_map(|(name, port)| {
            let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
            let found = if plain { (name.as_str(), *port).to_socket_addrs().ok() } else { None };
            found.into_iter().flatten().filter(|addr| addr.is_ipv4()).map(|addr| (name.clone(), addr)).collect::<Vec<_>>()
        })
        .collect()
}

pub(crate) fn exclusive(host: &Path) -> Step<OwnedFd> {
    let path = cstr(&host.join(".running"))?;
    let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC | libc::O_NOFOLLOW, 0o600) };
    check(fd, "the space's lock")?;
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    if unsafe { libc::flock(fd.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("already running".into());
    }
    Ok(fd)
}

fn pair(kind: libc::c_int) -> Step<(OwnedFd, OwnedFd)> {
    let mut fds = [0 as RawFd; 2];
    check(unsafe { libc::socketpair(libc::AF_UNIX, kind | libc::SOCK_CLOEXEC, 0, fds.as_mut_ptr()) }, "socketpair")?;
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

fn ending_signals() -> libc::sigset_t {
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&mut set, signal);
        }
        set
    }
}

/// `session` = a session space: the spec from the environment, the
/// program's stdin the launcher's own, ended by a signal to the launcher.
fn launch(session: bool) -> Step<i32> {
    let spec = if session { read_env_spec()? } else { read_spec()? };
    if session != spec.session.is_some() {
        return Err("the spec is not this launcher's".into());
    }
    validate(&spec)?;
    // One run of a space at a time: a host killed and started again must not
    // meet the one that still saves. Held by the launcher and its child.
    let _lock = exclusive(&spec.host)?;
    if session {
        // The engine ends a run by signalling its process group: the
        // launcher takes the signal (below) and ends the space gracefully;
        // its child (the same group) never dies of it first.
        let set = ending_signals();
        check(unsafe { libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()) }, "signals")?;
    } else {
        // A service manager signals the whole group: the space's program gets
        // its own SIGTERM, the launcher only ends with it.
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            unsafe { libc::signal(signal, libc::SIG_IGN) };
        }
    }
    let mut pinned = resolve(spec.only.as_deref().unwrap_or_default());
    if let Some(session) = &spec.session {
        pinned.extend(session.hosts.iter().cloned());
    }
    let (tun_out, tun_in) = pair(libc::SOCK_SEQPACKET)?;
    let (stop_out, stop_in) = pair(libc::SOCK_STREAM)?;
    let me = unsafe { libc::getpid() };
    let child = unsafe { libc::fork() };
    if child < 0 {
        return Err(os("fork"));
    }
    if child == 0 {
        drop((tun_out, stop_out));
        let code = enter(&spec, &pinned, me, tun_in, stop_in).unwrap_or_else(|err| {
            eprintln!("member-space: {err}");
            SETUP_FAILED
        });
        unsafe { libc::_exit(code) };
    }
    drop((tun_in, stop_in));
    if session {
        // The program's stdin is the child's; the launcher keeps no end.
        let null = unsafe { libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
        check(null, "/dev/null")?;
        check(unsafe { libc::dup2(null, 0) }, "stdin")?;
        unsafe { libc::close(null) };
    }
    let tun = match receive_fd(&tun_out) {
        Ok(tun) => tun,
        // The child says why on stderr.
        Err(_) => return Ok(wait_code(child)),
    };
    drop(tun_out);
    // The host asks for the end (a `stop` line) or is gone: end of file, or
    // (whoever else may hold its pipe open) another parent.
    let host = unsafe { libc::getppid() };
    let stop = std::sync::Arc::new(std::sync::Mutex::new(Some(stop_out)));
    let end = move || drop(stop.lock().unwrap_or_else(|p| p.into_inner()).take());
    {
        let end = end.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            if unsafe { libc::getppid() } != host {
                end();
                return;
            }
        });
    }
    if session {
        std::thread::spawn(move || {
            let set = ending_signals();
            let mut got = 0;
            unsafe { libc::sigwait(&set, &mut got) };
            end();
        });
    } else {
        std::thread::spawn(move || {
            let mut line = String::new();
            let mut stdin = io::stdin().lock();
            while matches!(stdin.read_line(&mut line), Ok(n) if n > 0) {
                if line.trim() == "stop" {
                    break;
                }
                line.clear();
            }
            end();
        });
    }
    std::thread::spawn(move || {
        let code = wait_code(child);
        std::process::exit(code);
    });
    // The network, driven from this thread (the child's parent-death signal
    // is this thread's: it lives as long as `block_on`): without it the space
    // ends. Its process tree stands, so threads are no harm here any more:
    // ONE worker runs the flows, because ipstack's TCP streams end in
    // `block_in_place`, which a current-thread runtime refuses (a panic per
    // closed connection, which then never closed).
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|err| format!("the network: {err}"))?;
    let ended = runtime.block_on(net::stack::serve(
        tun,
        spec.instance.clone(),
        spec.only.clone().map(|only| (only, pinned.iter().map(|(_, addr)| *addr).collect())),
        spec.session.as_ref().map(|session| (session.hosts.iter().map(|(_, addr)| *addr).collect(), session.loopback.clone())),
    ));
    unsafe { libc::kill(child, libc::SIGKILL) };
    Err(format!("the network ended: {ended:?}"))
}

fn wait_code(pid: libc::pid_t) -> i32 {
    let mut status = 0;
    loop {
        let got = unsafe { libc::waitpid(pid, &mut status, 0) };
        if got == pid {
            break;
        }
        if got < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return SETUP_FAILED;
        }
    }
    if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { 128 + libc::WTERMSIG(status) }
}

fn send_fd(socket: &OwnedFd, fd: RawFd) -> Step<()> {
    unsafe {
        let mut byte = 1u8;
        let mut iov = libc::iovec { iov_base: (&mut byte as *mut u8).cast(), iov_len: 1 };
        let mut control = [0u64; 8];
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = libc::CMSG_SPACE(4) as _;
        let header = libc::CMSG_FIRSTHDR(&msg);
        (*header).cmsg_level = libc::SOL_SOCKET;
        (*header).cmsg_type = libc::SCM_RIGHTS;
        (*header).cmsg_len = libc::CMSG_LEN(4) as _;
        std::ptr::write_unaligned(libc::CMSG_DATA(header).cast::<RawFd>(), fd);
        if libc::sendmsg(socket.as_raw_fd(), &msg, libc::MSG_NOSIGNAL) != 1 {
            return Err(os("the network device"));
        }
    }
    Ok(())
}

fn receive_fd(socket: &OwnedFd) -> Step<OwnedFd> {
    unsafe {
        let mut byte = 0u8;
        let mut iov = libc::iovec { iov_base: (&mut byte as *mut u8).cast(), iov_len: 1 };
        let mut control = [0u64; 8];
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = libc::CMSG_SPACE(4) as _;
        if libc::recvmsg(socket.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC) != 1 {
            return Err(os("no network device"));
        }
        let header = libc::CMSG_FIRSTHDR(&msg);
        if header.is_null() || (*header).cmsg_type != libc::SCM_RIGHTS {
            return Err("no network device".into());
        }
        Ok(OwnedFd::from_raw_fd(std::ptr::read_unaligned(libc::CMSG_DATA(header).cast::<RawFd>())))
    }
}

// ── the namespaces ────────────────────────────────────────────────────────

/// In the launcher's child: every namespace, the network device, then the
/// space's first process.
fn enter(spec: &Spec, pinned: &[(String, std::net::SocketAddr)], parent: libc::pid_t, tun_in: OwnedFd, stop: OwnedFd) -> Step<i32> {
    unsafe {
        check(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL), "the parent-death signal")?;
        // The host's control pipe stays with the launcher: nothing that can
        // be seen from inside the space has it open. A session's stdin is
        // its program's (the ACP pipe), no control pipe.
        if spec.session.is_none() {
            let null = libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
            check(null, "/dev/null")?;
            check(libc::dup2(null, 0), "stdin")?;
        }
        if libc::getppid() != parent {
            return Err("the launcher is gone".into());
        }
        let (uid, gid) = (libc::getuid(), libc::getgid());
        let namespaces = libc::CLONE_NEWUSER
            | libc::CLONE_NEWNS
            | libc::CLONE_NEWPID
            | libc::CLONE_NEWNET
            | libc::CLONE_NEWIPC
            | libc::CLONE_NEWUTS
            | libc::CLONE_NEWCGROUP;
        check(libc::unshare(namespaces), "namespaces")?;
        // One user, no groups: nothing to change to.
        for (file, text) in [
            ("/proc/self/setgroups", "deny".to_string()),
            ("/proc/self/uid_map", format!("{uid} {uid} 1\n")),
            ("/proc/self/gid_map", format!("{gid} {gid} 1\n")),
        ] {
            std::fs::write(file, text).map_err(|err| format!("{file}: {err}"))?;
        }
        let tun = network()?;
        send_fd(&tun_in, tun.as_raw_fd())?;
        drop((tun, tun_in));
        // The parent-death signal is cleared by a change of credentials.
        check(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL), "the parent-death signal")?;
        // Not traceable and its /proc entries not its user's, from here on
        // (the maps above are written by then) and in what it forks.
        check(libc::prctl(libc::PR_SET_DUMPABLE, 0), "dumpable")?;
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGCHLD);
        check(libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()), "signals")?;
        let first = libc::fork();
        check(first, "fork")?;
        if first == 0 {
            drop(stop);
            let err = first_process(spec, pinned).err().unwrap_or_default();
            eprintln!("member-space: {err}");
            libc::_exit(SETUP_FAILED);
        }
        // Outside the space's PID namespace: ends it when the host says so.
        // SIGTERM to its first process (which passes it on), then SIGKILL,
        // which takes every process of the namespace with it.
        let signals = libc::signalfd(-1, &set, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK);
        check(signals, "signals")?;
        let grace = Duration::from_secs(spec.grace_secs);
        let mut stopping: Option<Instant> = None;
        loop {
            let mut fds = [
                libc::pollfd { fd: signals, events: libc::POLLIN, revents: 0 },
                // Once seen, the closed socket is not asked again.
                libc::pollfd { fd: if stopping.is_some() { -1 } else { stop.as_raw_fd() }, events: libc::POLLIN, revents: 0 },
            ];
            libc::poll(fds.as_mut_ptr(), 2, if stopping.is_some() { 200 } else { -1 });
            let mut info: libc::signalfd_siginfo = std::mem::zeroed();
            libc::read(signals, (&mut info as *mut libc::signalfd_siginfo).cast(), std::mem::size_of_val(&info));
            let mut status = 0;
            let got = libc::waitpid(first, &mut status, libc::WNOHANG);
            if got == first {
                return Ok(if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { 128 + libc::WTERMSIG(status) });
            }
            if fds[1].revents != 0 && stopping.is_none() {
                libc::kill(first, libc::SIGTERM);
                stopping = Some(Instant::now());
            }
            if stopping.is_some_and(|since| since.elapsed() >= grace) {
                libc::kill(first, libc::SIGKILL);
            }
        }
    }
}

fn ifreq(name: &str) -> libc::ifreq {
    let mut request: libc::ifreq = unsafe { std::mem::zeroed() };
    for (slot, byte) in request.ifr_name.iter_mut().zip(name.bytes()) {
        *slot = byte as libc::c_char;
    }
    request
}

fn sockaddr(ip: std::net::Ipv4Addr) -> libc::sockaddr {
    let mut v4: libc::sockaddr_in = unsafe { std::mem::zeroed() };
    v4.sin_family = libc::AF_INET as _;
    v4.sin_addr.s_addr = u32::from(ip).to_be();
    unsafe { std::mem::transmute(v4) }
}

/// Loopback up, the TUN device with the space's address and the default route.
fn network() -> Step<OwnedFd> {
    const TUNSETIFF: libc::c_ulong = 0x4004_54ca;
    unsafe {
        let tun = libc::open(c"/dev/net/tun".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
        check(tun, "/dev/net/tun")?;
        let tun = OwnedFd::from_raw_fd(tun);
        let mut request = ifreq(TUN);
        request.ifr_ifru.ifru_flags = (libc::IFF_TUN | libc::IFF_NO_PI) as _;
        check(libc::ioctl(tun.as_raw_fd(), TUNSETIFF as _, &mut request), "the network device")?;
        let socket = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        check(socket, "socket")?;
        let socket = OwnedFd::from_raw_fd(socket);
        let at = socket.as_raw_fd();
        for name in ["lo", TUN] {
            let mut request = ifreq(name);
            if name == TUN {
                request.ifr_ifru.ifru_addr = sockaddr(net::SPACE_ADDR);
                check(libc::ioctl(at, libc::SIOCSIFADDR as _, &mut request), "the network address")?;
                request.ifr_ifru.ifru_netmask = sockaddr(std::net::Ipv4Addr::new(255, 255, 255, 0));
                check(libc::ioctl(at, libc::SIOCSIFNETMASK as _, &mut request), "the network mask")?;
                request.ifr_ifru.ifru_mtu = i32::from(net::stack::MTU);
                check(libc::ioctl(at, libc::SIOCSIFMTU as _, &mut request), "the network MTU")?;
            }
            request.ifr_ifru.ifru_flags = (libc::IFF_UP | libc::IFF_RUNNING) as _;
            check(libc::ioctl(at, libc::SIOCSIFFLAGS as _, &mut request), "the network")?;
        }
        let name = c(TUN);
        let any = sockaddr(std::net::Ipv4Addr::UNSPECIFIED);
        let mut route: libc::rtentry = std::mem::zeroed();
        route.rt_dst = any;
        route.rt_gateway = any;
        route.rt_genmask = any;
        route.rt_flags = libc::RTF_UP as _;
        route.rt_dev = name.as_ptr().cast_mut();
        check(libc::ioctl(at, libc::SIOCADDRT as _, &mut route), "the network route")?;
        Ok(tun)
    }
}

// ── the private root ──────────────────────────────────────────────────────

fn mount(source: &Path, target: &Path, kind: &str, flags: libc::c_ulong, data: &str) -> Step<()> {
    let (from, to, fs, options) = (cstr(source)?, cstr(target)?, c(kind), c(data));
    let result = unsafe { libc::mount(from.as_ptr(), to.as_ptr(), fs.as_ptr(), flags, options.as_ptr().cast()) };
    check(result, &format!("mount {}", target.display()))
}

#[repr(C)]
struct MountAttr {
    attr_set: u64,
    attr_clr: u64,
    propagation: u64,
    userns_fd: u64,
}

/// Sets mount attributes on `target` and everything below it.
fn restrict(target: &Path, read_only: bool, recursive: bool) -> Step<()> {
    const RDONLY: u64 = 1;
    const NOSUID: u64 = 2;
    const NODEV: u64 = 4;
    const AT_RECURSIVE: libc::c_uint = 0x8000;
    let path = cstr(target)?;
    let attr = MountAttr { attr_set: NOSUID | NODEV | if read_only { RDONLY } else { 0 }, attr_clr: 0, propagation: 0, userns_fd: 0 };
    let result = unsafe {
        libc::syscall(
            libc::SYS_mount_setattr,
            libc::AT_FDCWD,
            path.as_ptr(),
            if recursive { AT_RECURSIVE } else { 0 },
            &attr,
            std::mem::size_of::<MountAttr>(),
        )
    };
    check(result as libc::c_int, &format!("restrict {}", target.display()))
}

fn mkdir(path: &Path, mode: u32) -> Step<()> {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
    std::fs::DirBuilder::new().recursive(true).mode(mode).create(path).map_err(|err| format!("{}: {err}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|err| format!("{}: {err}", path.display()))
}

fn write(path: &Path, text: &str) -> Step<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    }
    std::fs::write(path, text).map_err(|err| format!("{}: {err}", path.display()))
}

fn bind(source: &Path, target: &Path, read_only: bool) -> Step<()> {
    let meta = std::fs::metadata(source).map_err(|err| format!("{}: {err}", source.display()))?;
    if meta.is_dir() {
        std::fs::create_dir_all(target).map_err(|err| format!("{}: {err}", target.display()))?;
    } else {
        write(target, "")?;
    }
    mount(source, target, "", libc::MS_BIND | libc::MS_REC, "")?;
    // Private like the rest: nothing mounted on the host later shows up here.
    mount(Path::new(""), target, "", libc::MS_REC | libc::MS_PRIVATE, "")?;
    restrict(target, read_only, true)
}

/// `name` of the old root in the new one: a link stays a link, the rest is
/// bound read-only, what is missing stays missing.
fn system_entry(old: &Path, new: &Path) -> Step<()> {
    let Ok(meta) = std::fs::symlink_metadata(old) else { return Ok(()) };
    if meta.is_symlink() {
        let link = std::fs::read_link(old).map_err(|err| format!("{}: {err}", old.display()))?;
        return std::os::unix::fs::symlink(link, new).map_err(|err| format!("{}: {err}", new.display()));
    }
    bind(old, new, true)
}

fn pivot(new_root: &CStr, put_old: &CStr) -> Step<()> {
    let result = unsafe { libc::syscall(libc::SYS_pivot_root, new_root.as_ptr(), put_old.as_ptr()) };
    check(result as libc::c_int, "pivot_root")
}

fn private_root(spec: &Spec, pinned: &[(String, std::net::SocketAddr)]) -> Step<()> {
    let root = Path::new("/");
    mount(Path::new("none"), root, "", libc::MS_REC | libc::MS_PRIVATE, "")?;
    // A staging tmpfs becomes the root; the machine's lies under /oldroot
    // until the space's is complete.
    mount(Path::new("tmpfs"), Path::new("/tmp"), "tmpfs", libc::MS_NOSUID | libc::MS_NODEV, "mode=755")?;
    mkdir(Path::new("/tmp/newroot"), 0o755)?;
    mkdir(Path::new("/tmp/oldroot"), 0o755)?;
    mount(Path::new("tmpfs"), Path::new("/tmp/newroot"), "tmpfs", libc::MS_NOSUID | libc::MS_NODEV, "mode=755,size=16m")?;
    check(unsafe { libc::chdir(c"/tmp".as_ptr()) }, "chdir")?;
    pivot(c"/tmp", c"/tmp/oldroot")?;
    check(unsafe { libc::chdir(c"/".as_ptr()) }, "chdir")?;
    let (old, new) = (Path::new("/oldroot"), Path::new("/newroot"));
    let of = |path: &Path| old.join(path.strip_prefix("/").unwrap_or(path));

    for name in SYSTEM {
        system_entry(&old.join(name), &new.join(name))?;
    }
    mkdir(&new.join("etc"), 0o755)?;
    for name in ETC {
        system_entry(&old.join("etc").join(name), &new.join("etc").join(name))?;
    }
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    for (name, text) in [
        ("passwd", format!("space:x:{uid}:{gid}::{SPACE_HOME}:/bin/sh\nnobody:x:65534:65534::/nonexistent:/bin/false\n")),
        ("group", format!("space:x:{gid}:\nnogroup:x:65534:\n")),
        ("hosts", {
            let mut hosts = "127.0.0.1 localhost space\n::1 localhost\n".to_string();
            for (name, addr) in pinned {
                hosts.push_str(&format!("{} {name}\n", addr.ip()));
            }
            hosts
        }),
        ("hostname", "space\n".to_string()),
        ("nsswitch.conf", "passwd: files\ngroup: files\nhosts: files dns\n".to_string()),
        ("resolv.conf", format!("nameserver {}\n", net::DNS_ADDR)),
    ] {
        write(&new.join("etc").join(name), &text)?;
    }

    for (name, source) in &spec.tools {
        bind(&of(source), &new.join("exp/bin").join(name), true)?;
    }
    bind(&of(&spec.host), &new.join(HOST_DIR.trim_start_matches('/')), true)?;
    bind(&of(&spec.data), &new.join(SPACE_HOME.trim_start_matches('/')), false)?;

    let tmpfs = |path: &str, options: &str| -> Step<()> {
        let target = new.join(path);
        mkdir(&target, 0o755)?;
        mount(Path::new("tmpfs"), &target, "tmpfs", libc::MS_NOSUID | libc::MS_NODEV, options)
    };
    tmpfs("tmp", "mode=1777,size=512m")?;
    tmpfs("var/tmp", "mode=1777,size=128m")?;
    tmpfs("run", "mode=755,size=4m")?;
    mkdir(&new.join("proc"), 0o755)?;
    mount(Path::new("proc"), &new.join("proc"), "proc", libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC, "")?;
    devices(&old.join("dev"), &new.join("dev"))?;
    // #EXP-2231: a session's host paths, at the same path, outer ones first.
    if let Some(session) = &spec.session {
        let mut binds = session.binds.clone();
        binds.sort_by_key(|bind| bind.path.components().count());
        for bind in binds {
            let inside = new.join(bind.path.strip_prefix("/").unwrap_or(&bind.path));
            self::bind(&of(&bind.path), &inside, !bind.write)?;
        }
    }

    // The machine's root goes; the space's becomes read-only but for its own
    // mounts.
    check(unsafe { libc::chdir(c"/newroot".as_ptr()) }, "chdir")?;
    pivot(c".", c".")?;
    check(unsafe { libc::umount2(c".".as_ptr(), libc::MNT_DETACH) }, "leaving the machine's root")?;
    check(unsafe { libc::chdir(c"/".as_ptr()) }, "chdir")?;
    restrict(root, true, false)
}

fn devices(old: &Path, new: &Path) -> Step<()> {
    mkdir(new, 0o755)?;
    mount(Path::new("tmpfs"), new, "tmpfs", libc::MS_NOSUID, "mode=755,size=1m")?;
    for name in ["null", "zero", "full", "random", "urandom", "tty"] {
        write(&new.join(name), "")?;
        // A device file: bound as it is (nodev would make it useless).
        mount(&old.join(name), &new.join(name), "", libc::MS_BIND, "")?;
    }
    mkdir(&new.join("pts"), 0o755)?;
    mount(Path::new("devpts"), &new.join("pts"), "devpts", libc::MS_NOSUID | libc::MS_NOEXEC, "newinstance,ptmxmode=0666,mode=620")?;
    mkdir(&new.join("shm"), 0o1777)?;
    mount(Path::new("tmpfs"), &new.join("shm"), "tmpfs", libc::MS_NOSUID | libc::MS_NODEV, "mode=1777,size=256m")?;
    for (link, target) in [
        ("ptmx", "pts/ptmx"),
        ("fd", "/proc/self/fd"),
        ("stdin", "/proc/self/fd/0"),
        ("stdout", "/proc/self/fd/1"),
        ("stderr", "/proc/self/fd/2"),
    ] {
        std::os::unix::fs::symlink(target, new.join(link)).map_err(|err| format!("/dev/{link}: {err}"))?;
    }
    Ok(())
}

// ── the space's processes ─────────────────────────────────────────────────

/// PID 1 of the space: builds the root, gives up every privilege and EXECS
/// the space's own read-only copy of the binary as its init. (A fork of the
/// launcher that stayed would carry the host's binary as its `exe`, through
/// the host's writable mount.)
fn first_process(spec: &Spec, pinned: &[(String, std::net::SocketAddr)]) -> Step<()> {
    unsafe {
        check(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL), "the parent-death signal")?;
        check(libc::setsid(), "setsid")?;
        check(libc::sethostname(c"space".as_ptr().cast(), 5), "the host name")?;
        private_root(spec, pinned)?;
        // Process ids must differ from an earlier run's: files in the space
        // (registries, pid files) name them. Best effort.
        let _ = std::fs::write("/proc/sys/kernel/ns_last_pid", (300 + nonce() / 1000 % 25_000).to_string());
        check(libc::syscall(libc::SYS_close_range, 3, u32::MAX, 0) as libc::c_int, "descriptors")?;
        give_up_privileges()?;
        let cwd = spec.session.as_ref().map_or_else(|| PathBuf::from(SPACE_HOME), |session| session.cwd.clone());
        check(libc::chdir(cstr(&cwd)?.as_ptr()), "chdir")?;
        libc::umask(0o077);
        let init: Vec<String> = match &spec.session {
            // init, the loopback ports it forwards, then the program and
            // its whole argv.
            Some(session) => vec![
                PROGRAM.into(),
                SESSION_INIT_ARG.into(),
                session.loopback.iter().map(u16::to_string).collect::<Vec<_>>().join(","),
                session.program.display().to_string(),
            ],
            None => vec![PROGRAM.into(), INIT_ARG.into()],
        };
        let args = init.into_iter().chain(spec.args.iter().cloned());
        let argv: Vec<CString> = args.map(|arg| c(&arg)).collect();
        let envp: Vec<CString> = spec.env.iter().map(|(key, value)| c(&format!("{key}={value}"))).collect();
        let (argv, envp) = (pointers(&argv), pointers(&envp));
        libc::execve(argv[0], argv.as_ptr(), envp.as_ptr());
        Err(os("the program"))
    }
}

fn pointers(list: &[CString]) -> Vec<*const libc::c_char> {
    list.iter().map(|text| text.as_ptr()).chain(std::iter::once(std::ptr::null())).collect()
}

/// The init of a space (PID 1, inside, unprivileged): starts the program,
/// passes SIGTERM on, reaps, ends with it. Its descriptors are the standard
/// streams; it can neither be traced nor looked into (`/proc/1`).
pub fn init_main() -> ! {
    init_exit(init(false))
}

/// #EXP-2231: a session space's init: argv[2] the loopback ports it
/// forwards ([`forward_loopback`]), argv[3] the program, the rest its whole
/// argv.
pub fn session_init_main() -> ! {
    init_exit(init(true))
}

fn init_exit(ran: Step<i32>) -> ! {
    let code = ran.unwrap_or_else(|err| {
        eprintln!("member-space: {err}");
        SETUP_FAILED
    });
    std::process::exit(code)
}

fn init(session: bool) -> Step<i32> {
    unsafe {
        check(libc::prctl(libc::PR_SET_DUMPABLE, 0), "dumpable")?;
        check(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL), "the parent-death signal")?;
        if libc::getpid() != 1 {
            return Err("not a space".into());
        }
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGCHLD);
        libc::sigaddset(&mut set, libc::SIGTERM);
        check(libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()), "signals")?;
        let mut listeners = Vec::new();
        let (program, argv): (CString, Vec<CString>) = if session {
            let mut args = std::env::args().skip(2);
            let ports = args.next().ok_or("no ports")?;
            // Bound before the program runs: it finds them listening, and
            // can never take one of them first.
            listeners = loopback_listeners(&ports)?;
            let program = args.next().ok_or("no program")?;
            (c(&program), args.map(|arg| c(&arg)).collect())
        } else {
            (c(PROGRAM), std::iter::once(PROGRAM.to_string()).chain(std::env::args().skip(2)).map(|arg| c(&arg)).collect())
        };
        if argv.is_empty() {
            return Err("no argv".into());
        }
        let envp: Vec<CString> = std::env::vars().map(|(key, value)| c(&format!("{key}={value}"))).collect();
        let (argv, envp) = (pointers(&argv), pointers(&envp));
        let path = program;
        let program = libc::fork();
        check(program, "fork")?;
        if program == 0 {
            // Nothing blocked: a session's launcher blocked its ending signals.
            let empty: libc::sigset_t = std::mem::zeroed();
            libc::sigprocmask(libc::SIG_SETMASK, &empty, std::ptr::null_mut());
            for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                libc::signal(signal, libc::SIG_DFL);
            }
            libc::setpgid(0, 0);
            libc::execve(path.as_ptr(), argv.as_ptr(), envp.as_ptr());
            eprintln!("member-space: the program: {}", io::Error::last_os_error());
            libc::_exit(SETUP_FAILED);
        }
        // The tree stands: threads from here on.
        forward_loopback(listeners);
        let signals = libc::signalfd(-1, &set, libc::SFD_CLOEXEC);
        check(signals, "signals")?;
        loop {
            let mut info: libc::signalfd_siginfo = std::mem::zeroed();
            libc::read(signals, (&mut info as *mut libc::signalfd_siginfo).cast(), std::mem::size_of_val(&info));
            if info.ssi_signo == libc::SIGTERM as u32 {
                libc::kill(program, libc::SIGTERM);
            }
            loop {
                let mut status = 0;
                let got = libc::waitpid(-1, &mut status, libc::WNOHANG);
                if got <= 0 {
                    break;
                }
                if got == program {
                    // PID 1's exit kills whatever is left.
                    return Ok(if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { 128 + libc::WTERMSIG(status) });
                }
            }
        }
    }
}

/// #EXP-2231: the space's own loopback at each named port (`"4455,5000"`;
/// `::1` too where the space has it), so a loopback server's URL works
/// unchanged inside, with the `Host` it checks. Every other loopback port
/// stays closed.
fn loopback_listeners(ports: &str) -> Step<Vec<(std::net::TcpListener, u16)>> {
    let mut out = Vec::new();
    for port in ports.split(',').filter(|port| !port.is_empty()) {
        let port: u16 = port.parse().map_err(|_| format!("a loopback port: {port}"))?;
        let v4 = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).map_err(|err| format!("the loopback port {port}: {err}"))?;
        out.push((v4, port));
        if let Ok(v6) = std::net::TcpListener::bind((std::net::Ipv6Addr::LOCALHOST, port)) {
            out.push((v6, port));
        }
    }
    Ok(out)
}

/// Each connection to a listener goes on to the same port of the host's
/// loopback, through its stand-in ([`net::LOOPBACK_ADDR`]): the launcher
/// opens those ports alone.
fn forward_loopback(listeners: Vec<(std::net::TcpListener, u16)>) {
    use std::net::{Shutdown, TcpStream};
    fn pipe(mut from: TcpStream, mut to: TcpStream) {
        let _ = io::copy(&mut from, &mut to);
        let _ = to.shutdown(Shutdown::Write);
        let _ = from.shutdown(Shutdown::Read);
    }
    for (listener, port) in listeners {
        std::thread::spawn(move || {
            for inside in listener.incoming() {
                let Ok(inside) = inside else { continue };
                std::thread::spawn(move || {
                    let host = std::net::SocketAddr::from((net::LOOPBACK_ADDR, port));
                    // Refused at once by the launcher when nothing listens.
                    let Ok(out) = TcpStream::connect_timeout(&host, Duration::from_secs(20)) else { return };
                    let _ = (inside.set_nodelay(true), out.set_nodelay(true));
                    let (Ok(inside_back), Ok(out_back)) = (inside.try_clone(), out.try_clone()) else { return };
                    std::thread::spawn(move || pipe(out_back, inside_back));
                    pipe(inside, out);
                });
            }
        });
    }
}

/// The processes and threads of one space (counted in its own user
/// namespace, from Linux 5.14 on; before that the limit would count the
/// host's own too and is not set).
const MAX_PROCESSES: u64 = 4096;
const MAX_FILES: u64 = 65_536;

fn per_namespace_limits() -> bool {
    let release = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let mut parts = release.split(['.', '-']).map(|part| part.parse::<u32>().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= (5, 14)
}

fn give_up_privileges() -> Step<()> {
    unsafe {
        let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        check(libc::setrlimit(libc::RLIMIT_CORE, &none), "limits")?;
        let limit = |kind, value: u64| -> Step<()> {
            let mut now: libc::rlimit = std::mem::zeroed();
            check(libc::getrlimit(kind, &mut now), "limits")?;
            let value = value.min(now.rlim_max);
            check(libc::setrlimit(kind, &libc::rlimit { rlim_cur: value, rlim_max: value }), "limits")
        };
        limit(libc::RLIMIT_NOFILE, MAX_FILES)?;
        if per_namespace_limits() {
            limit(libc::RLIMIT_NPROC, MAX_PROCESSES)?;
        }
        for capability in 0..64 {
            // Unknown ones answer EINVAL.
            libc::prctl(libc::PR_CAPBSET_DROP, capability, 0, 0, 0);
        }
        libc::prctl(libc::PR_CAP_AMBIENT, libc::PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0);
        check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0), "no_new_privs")?;
        #[repr(C)]
        struct Header {
            version: u32,
            pid: i32,
        }
        let mut header = Header { version: 0x2008_0522, pid: 0 };
        let empty = [0u32; 6];
        check(libc::syscall(libc::SYS_capset, &mut header, empty.as_ptr()) as libc::c_int, "capabilities")?;
        let program = filter();
        let prog = libc::sock_fprog { len: program.len() as u16, filter: program.as_ptr().cast_mut() };
        check(libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &prog, 0, 0), "seccomp")
    }
}

/// Denied: new namespaces and mounts, keyrings, BPF, io_uring, userfaultfd,
/// perf, kernel modules, and every socket family but unix, IP and netlink
/// (vsock reaches the host whatever the network namespace).
fn filter() -> Vec<libc::sock_filter> {
    const ALLOW: u32 = 0x7fff_0000;
    const KILL: u32 = 0x8000_0000;
    let errno = |code: libc::c_int| 0x0005_0000 | code as u32;
    const LOAD: u16 = 0x20; // BPF_LD | BPF_W | BPF_ABS
    const JEQ: u16 = 0x15;
    const JGE: u16 = 0x35;
    const JSET: u16 = 0x45;
    const RET: u16 = 0x06;
    let op = |code: u16, jt: u8, jf: u8, k: u32| libc::sock_filter { code, jt, jf, k };
    #[cfg(target_arch = "x86_64")]
    const ARCH: u32 = 0xc000_003e;
    #[cfg(target_arch = "aarch64")]
    const ARCH: u32 = 0xc000_00b7;
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    const ARCH: u32 = 0;
    let mut out = vec![op(LOAD, 0, 0, 4), op(JEQ, 1, 0, ARCH), op(RET, 0, 0, KILL), op(LOAD, 0, 0, 0)];
    // x32 calls carry other numbers.
    if cfg!(target_arch = "x86_64") {
        out.push(op(JGE, 0, 1, 0x4000_0000));
        out.push(op(RET, 0, 0, errno(libc::ENOSYS)));
    }
    let denied: &[libc::c_long] = &[
        libc::SYS_unshare,
        libc::SYS_setns,
        libc::SYS_mount,
        libc::SYS_umount2,
        libc::SYS_pivot_root,
        libc::SYS_chroot,
        libc::SYS_open_tree,
        libc::SYS_move_mount,
        libc::SYS_fsopen,
        libc::SYS_fsconfig,
        libc::SYS_fsmount,
        libc::SYS_fspick,
        libc::SYS_mount_setattr,
        libc::SYS_keyctl,
        libc::SYS_add_key,
        libc::SYS_request_key,
        libc::SYS_bpf,
        libc::SYS_perf_event_open,
        libc::SYS_userfaultfd,
        libc::SYS_io_uring_setup,
        libc::SYS_io_uring_enter,
        libc::SYS_io_uring_register,
        libc::SYS_open_by_handle_at,
        libc::SYS_name_to_handle_at,
        libc::SYS_init_module,
        libc::SYS_finit_module,
        libc::SYS_delete_module,
        libc::SYS_kexec_load,
        libc::SYS_reboot,
        libc::SYS_swapon,
        libc::SYS_swapoff,
        libc::SYS_acct,
        libc::SYS_quotactl,
        libc::SYS_syslog,
        libc::SYS_settimeofday,
        libc::SYS_clock_settime,
        libc::SYS_nfsservctl,
        libc::SYS_vhangup,
        libc::SYS_lookup_dcookie,
        libc::SYS_mbind,
        libc::SYS_migrate_pages,
        libc::SYS_move_pages,
    ];
    for call in denied {
        out.push(op(JEQ, 0, 1, *call as u32));
        out.push(op(RET, 0, 0, errno(libc::EPERM)));
    }
    // glibc falls back to clone, whose flags can be read.
    out.push(op(JEQ, 0, 1, libc::SYS_clone3 as u32));
    out.push(op(RET, 0, 0, errno(libc::ENOSYS)));
    let namespaces = (libc::CLONE_NEWUSER
        | libc::CLONE_NEWNS
        | libc::CLONE_NEWPID
        | libc::CLONE_NEWNET
        | libc::CLONE_NEWIPC
        | libc::CLONE_NEWUTS
        | libc::CLONE_NEWCGROUP) as u32;
    // clone(flags, …): args[0] at offset 16 (little endian).
    out.push(op(JEQ, 0, 4, libc::SYS_clone as u32));
    out.push(op(LOAD, 0, 0, 16));
    out.push(op(JSET, 0, 1, namespaces));
    out.push(op(RET, 0, 0, errno(libc::EPERM)));
    out.push(op(RET, 0, 0, ALLOW));
    // ioctl(fd, TIOCSTI | TIOCLINUX): no keystrokes into a terminal.
    out.push(op(JEQ, 0, 5, libc::SYS_ioctl as u32));
    out.push(op(LOAD, 0, 0, 24));
    out.push(op(JEQ, 1, 0, libc::TIOCSTI as u32));
    out.push(op(JEQ, 0, 1, libc::TIOCLINUX as u32));
    out.push(op(RET, 0, 0, errno(libc::EPERM)));
    out.push(op(RET, 0, 0, ALLOW));
    // socket(family, …).
    out.push(op(JEQ, 0, 6, libc::SYS_socket as u32));
    out.push(op(LOAD, 0, 0, 16));
    out.push(op(JEQ, 4, 0, libc::AF_UNIX as u32));
    out.push(op(JEQ, 3, 0, libc::AF_INET as u32));
    out.push(op(JEQ, 2, 0, libc::AF_INET6 as u32));
    out.push(op(JEQ, 1, 0, libc::AF_NETLINK as u32));
    out.push(op(RET, 0, 0, errno(libc::EAFNOSUPPORT)));
    out.push(op(RET, 0, 0, ALLOW));
    out
}

// ── the probe ─────────────────────────────────────────────────────────────

pub fn probe(exe: &Path) -> Result<(), String> {
    let exe = exe.canonicalize().map_err(|err| format!("{}: {err}", exe.display()))?;
    let dir = std::env::temp_dir().join(format!("exp-space-probe-{}-{}", std::process::id(), nonce()));
    let result = (|| {
        for sub in ["", "data", "host"] {
            mkdir(&dir.join(sub), 0o700)?;
        }
        write(&dir.join("host/secret"), "host")?;
        let dir = dir.canonicalize().map_err(|err| err.to_string())?;
        // What a space must not reach: a service on this machine's loopback.
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|err| err.to_string())?;
        let port = listener.local_addr().map_err(|err| err.to_string())?.port();
        let spec = Spec {
            data: dir.join("data"),
            host: dir.join("host"),
            tools: vec![("exponential".into(), exe.clone())],
            args: vec![PROBE_ARG.into(), port.to_string(), std::process::id().to_string()],
            env: crate::environment(std::iter::empty()),
            instance: None,
            only: None,
            grace_secs: 1,
            session: None,
        };
        let mut child = crate::command(&exe).spawn().map_err(|err| format!("the launcher: {err}"))?;
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        stdin.write_all(crate::spec_line(&spec).as_bytes()).map_err(|err| err.to_string())?;
        let (mut out, mut err) = (String::new(), String::new());
        let deadline = Instant::now() + Duration::from_secs(20);
        let done = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(NO_ANSWER.to_string());
                }
            }
        };
        drop(stdin);
        // Bounded: both lines are short.
        child.stdout.take().map(|pipe| pipe.take(4096).read_to_string(&mut out));
        child.stderr.take().map(|pipe| pipe.take(4096).read_to_string(&mut err));
        if done && out.trim() == "ok" {
            return Ok(());
        }
        let line = err.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("it said nothing");
        Err(explain(line.trim_start_matches("member-space: ")))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn nonce() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos())
}

/// device-doctor.json `copy.sandbox*` (#EDE-340): why this machine builds no
/// sandbox, and what the person can do.
const APPARMOR: &str = "AppArmor blocks user namespaces · set kernel.apparmor_restrict_unprivileged_userns to 0";
const USERNS_OFF: &str = "User namespaces are off · set {setting} to {value}";
const USERNS_DENIED: &str = "User namespaces are not allowed here · in a container, allow them on its host";
const NO_ANSWER: &str = "The test did not answer · it runs again by itself";
const FAILED: &str = "The test failed: {reason} · it runs again by itself";

/// What a failed step most likely means on this machine.
fn explain(line: &str) -> String {
    let proc_sys = |name: &str| std::fs::read_to_string(format!("/proc/sys/{}", name.replace('.', "/"))).unwrap_or_default().trim().to_string();
    explain_with(line, proc_sys)
}

fn explain_with(line: &str, sysctl: impl Fn(&str) -> String) -> String {
    if sysctl("kernel.apparmor_restrict_unprivileged_userns") == "1" {
        return APPARMOR.into();
    }
    for (setting, value) in [("kernel.unprivileged_userns_clone", "1"), ("user.max_user_namespaces", "10000")] {
        if sysctl(setting) == "0" {
            return USERNS_OFF.replace("{setting}", setting).replace("{value}", value);
        }
    }
    if line.starts_with("namespaces:") {
        return USERNS_DENIED.into();
    }
    FAILED.replace("{reason}", &line.chars().take(160).collect::<String>())
}

#[cfg(test)]
mod explain_tests {
    use super::*;

    /// #EDE-340: the doctor's sandbox reasons are the fixture's, and each
    /// says what the person can do.
    #[test]
    fn the_reasons_are_the_fixtures() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/device-doctor.json")).unwrap();
        let copy = |key: &str| fixture["copy"][key].as_str().unwrap().to_string();
        assert_eq!(NO_ANSWER, copy("sandboxNoAnswer"));
        let with = |name: &'static str, value: &'static str| move |asked: &str| if asked == name { value.to_string() } else { String::new() };
        assert_eq!(explain_with("namespaces: EPERM", with("kernel.apparmor_restrict_unprivileged_userns", "1")), copy("sandboxAppArmor"));
        let off = |setting: &str, value: &str| copy("sandboxUsernsOff").replace("{setting}", setting).replace("{value}", value);
        assert_eq!(explain_with("x", with("kernel.unprivileged_userns_clone", "0")), off("kernel.unprivileged_userns_clone", "1"));
        assert_eq!(explain_with("x", with("user.max_user_namespaces", "0")), off("user.max_user_namespaces", "10000"));
        let none = |_: &str| String::new();
        assert_eq!(explain_with("namespaces: EPERM", none), copy("sandboxUsernsDenied"));
        assert_eq!(explain_with("/home is visible", none), copy("sandboxFailed").replace("{reason}", "/home is visible"));
    }
}

/// Inside the test space: everything the space must be, checked from where
/// a member's code would stand.
pub fn probe_main() -> ! {
    match probe_inside() {
        Ok(()) => {
            println!("ok");
            std::process::exit(0);
        }
        Err(err) => {
            eprintln!("member-space: {err}");
            std::process::exit(1);
        }
    }
}

fn probe_inside() -> Step<()> {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let port: u16 = args.first().and_then(|text| text.parse().ok()).ok_or("no port")?;
    for gone in ["/home", "/root", "/run/user", "/var/run", "/opt", "/srv", "/mnt", "/media", "/sys", "/boot", "/oldroot", "/etc/shadow"] {
        if Path::new(gone).exists() {
            return Err(format!("{gone} is visible"));
        }
    }
    let status = std::fs::read_to_string("/proc/self/status").map_err(|err| format!("/proc: {err}"))?;
    for want in ["CapEff:\t0000000000000000", "CapPrm:\t0000000000000000", "CapBnd:\t0000000000000000", "NoNewPrivs:\t1", "Seccomp:\t2"] {
        if !status.lines().any(|line| line == want) {
            return Err(format!("{want} does not hold"));
        }
    }
    let processes = std::fs::read_dir("/proc")
        .map_err(|err| format!("/proc: {err}"))?
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
        .count();
    if processes > 2 {
        return Err("other processes are visible".into());
    }
    write(&Path::new(SPACE_HOME).join("probe"), "x")?;
    write(Path::new("/tmp/probe"), "x")?;
    for read_only in ["/usr/probe", "/exp/host/secret", "/exp/bin/exponential", "/etc/probe", "/probe"] {
        if std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(read_only).is_ok() {
            return Err(format!("{read_only} is writable"));
        }
    }
    // No process may name a program this code could change (a setuid bit on
    // the host's binary), nor show its descriptors.
    for entry in std::fs::read_dir("/proc").map_err(|err| format!("/proc: {err}"))?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let exe = c(&format!("/proc/{name}/exe"));
        unsafe {
            if libc::open(exe.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC) >= 0 {
                return Err(format!("the program of process {name} is writable"));
            }
            // The mode it has: changes nothing where it is wrongly allowed.
            let mut now: libc::stat = std::mem::zeroed();
            if libc::stat(exe.as_ptr(), &mut now) == 0 && libc::chmod(exe.as_ptr(), now.st_mode & 0o7777) == 0 {
                return Err(format!("the program of process {name} can be changed"));
            }
        }
        if name != std::process::id().to_string() && std::fs::read_dir(format!("/proc/{name}/fd")).is_ok() {
            return Err(format!("the descriptors of process {name} are visible"));
        }
    }
    if unsafe { libc::unshare(libc::CLONE_NEWUSER) } == 0 {
        return Err("a new namespace is allowed".into());
    }
    if unsafe { libc::socket(libc::AF_VSOCK, libc::SOCK_STREAM, 0) } >= 0 {
        return Err("a vsock is allowed".into());
    }
    let local = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|err| format!("the space's loopback: {err}"))?;
    let own = local.local_addr().map_err(|err| err.to_string())?;
    std::net::TcpStream::connect_timeout(&own, Duration::from_secs(2)).map_err(|err| format!("the space's loopback: {err}"))?;
    let host = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    if own.port() != port && std::net::TcpStream::connect_timeout(&host, Duration::from_secs(2)).is_ok() {
        return Err("the machine's loopback is reachable".into());
    }
    let routes = std::fs::read_to_string("/proc/net/route").map_err(|err| format!("the network: {err}"))?;
    if !routes.lines().any(|line| line.starts_with(TUN)) {
        return Err("the network has no route".into());
    }
    Ok(())
}

// ── the session probe (#EXP-2231) ─────────────────────────────────────────

/// A throwaway SESSION space: its program reads a line off the pipe it was
/// given, checks it is closed off, and answers on the other.
pub fn probe_session(exe: &Path) -> Result<(), String> {
    let exe = exe.canonicalize().map_err(|err| format!("{}: {err}", exe.display()))?;
    let dir = std::env::temp_dir().join(format!("exp-session-probe-{}-{}", std::process::id(), nonce()));
    let result = (|| {
        for sub in ["", "home", "host", "work", "outside"] {
            mkdir(&dir.join(sub), 0o700)?;
        }
        write(&dir.join("outside/secret"), "host")?;
        let dir = dir.canonicalize().map_err(|err| err.to_string())?;
        // What a session must not reach: a service on this machine's
        // loopback; what it must: the one loopback port its spec names.
        let closed = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|err| err.to_string())?;
        let open = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|err| err.to_string())?;
        let port = |listener: &std::net::TcpListener| listener.local_addr().map(|addr| addr.port()).map_err(|err| err.to_string());
        let (closed_port, open_port) = (port(&closed)?, port(&open)?);
        std::thread::spawn(move || {
            for stream in open.incoming().flatten().take(4) {
                let mut stream = stream;
                let _ = stream.write_all(b"hello");
            }
        });
        let spec = Spec {
            data: dir.join("home"),
            host: dir.join("host"),
            tools: vec![("exponential".into(), exe.clone())],
            args: vec![
                "exponential".into(),
                SESSION_PROBE_ARG.into(),
                closed_port.to_string(),
                open_port.to_string(),
                dir.join("outside/secret").display().to_string(),
            ],
            env: crate::session::normalize_env(&crate::environment(std::iter::empty())),
            instance: None,
            only: None,
            grace_secs: 1,
            session: Some(crate::Session {
                program: PROGRAM.into(),
                cwd: dir.join("work"),
                binds: vec![crate::Bind { path: dir.join("work"), write: true }],
                hosts: Vec::new(),
                loopback: vec![open_port],
            }),
        };
        let mut child = crate::session_command(&exe, &spec).spawn().map_err(|err| format!("the launcher: {err}"))?;
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        stdin.write_all(b"ping\n").map_err(|err| err.to_string())?;
        let (mut out, mut err) = (String::new(), String::new());
        let deadline = Instant::now() + Duration::from_secs(20);
        let done = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(NO_ANSWER.to_string());
                }
            }
        };
        drop((stdin, closed));
        child.stdout.take().map(|pipe| pipe.take(4096).read_to_string(&mut out));
        child.stderr.take().map(|pipe| pipe.take(4096).read_to_string(&mut err));
        if done && out.trim() == "ok" && std::fs::read_to_string(dir.join("work/written")).is_ok_and(|text| text == "x") {
            return Ok(());
        }
        let line = err.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("it said nothing");
        Err(explain(line.trim_start_matches("member-space: ")))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

pub fn session_probe_main() -> ! {
    match session_probe_inside() {
        Ok(()) => {
            println!("ok");
            std::process::exit(0);
        }
        Err(err) => {
            eprintln!("member-space: {err}");
            std::process::exit(1);
        }
    }
}

fn session_probe_inside() -> Step<()> {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let number = |at: usize| -> Step<u16> { args.get(at).and_then(|text| text.parse().ok()).ok_or_else(|| "no port".to_string()) };
    let (closed, open) = (number(0)?, number(1)?);
    let secret = args.get(2).ok_or("no secret")?;
    let mut line = String::new();
    io::stdin().read_line(&mut line).map_err(|err| format!("stdin: {err}"))?;
    if line.trim() != "ping" {
        return Err("the program's stdin is not its host's pipe".into());
    }
    for gone in ["/home", "/root", "/run/user", "/var/run", "/sys", "/oldroot", "/etc/shadow", "/dev/dri", "/tmp/.X11-unix", secret.as_str()] {
        if Path::new(gone).exists() {
            return Err(format!("{gone} is visible"));
        }
    }
    let status = std::fs::read_to_string("/proc/self/status").map_err(|err| format!("/proc: {err}"))?;
    for want in ["CapEff:\t0000000000000000", "CapBnd:\t0000000000000000", "NoNewPrivs:\t1", "Seccomp:\t2"] {
        if !status.lines().any(|line| line == want) {
            return Err(format!("{want} does not hold"));
        }
    }
    for key in ["SSH_AUTH_SOCK", "DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"] {
        if std::env::var_os(key).is_some() {
            return Err(format!("{key} is set"));
        }
    }
    write(Path::new("written"), "x")?;
    if std::fs::OpenOptions::new().write(true).create(true).truncate(false).open("/exp/host/probe").is_ok() {
        return Err("/exp/host is writable".into());
    }
    if unsafe { libc::unshare(libc::CLONE_NEWUSER) } == 0 {
        return Err("a new namespace is allowed".into());
    }
    let answers = |addr: std::net::SocketAddr| {
        std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(3)).is_ok_and(|mut stream| {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let mut hello = [0u8; 5];
            stream.read_exact(&mut hello).is_ok() && &hello == b"hello"
        })
    };
    if !answers((net::LOOPBACK_ADDR, open).into()) {
        return Err("the network does not work".into());
    }
    if !answers(([127, 0, 0, 1], open).into()) {
        return Err("the named loopback port is not forwarded".into());
    }
    for addr in [([127, 0, 0, 1], closed).into(), (net::LOOPBACK_ADDR, closed).into()] {
        if answers(addr) {
            return Err(format!("{addr} is reachable"));
        }
    }
    Ok(())
}


// ── the end of a directory ────────────────────────────────────────────────

/// Deletes `dir` and everything in it, whatever modes and depth its writer
/// chose. No link is followed, no path is longer than two names, no more than
/// a few descriptors are open: every directory found inside is first moved up
/// beside the others. Nobody may write it any more (its space is gone).
pub fn remove_tree(dir: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt as _;
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name()) else {
        return Err(io::Error::other("no directory"));
    };
    let fail = |result: libc::c_int| if result < 0 { Err(io::Error::last_os_error()) } else { Ok(result) };
    let directory = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    let open = |at: RawFd, name: &CStr| -> io::Result<OwnedFd> {
        // Its writer may have closed it: opened up by descriptor, never by a
        // path that could lead elsewhere.
        let handle = unsafe { OwnedFd::from_raw_fd(fail(libc::openat(at, name.as_ptr(), libc::O_PATH | libc::O_NOFOLLOW | libc::O_DIRECTORY | libc::O_CLOEXEC))?) };
        let link = c(&format!("/proc/self/fd/{}", handle.as_raw_fd()));
        unsafe {
            fail(libc::chmod(link.as_ptr(), 0o700))?;
            Ok(OwnedFd::from_raw_fd(fail(libc::openat(at, name.as_ptr(), directory))?))
        }
    };
    let parent = cstr(parent).map_err(io::Error::other)?;
    let parent = unsafe { OwnedFd::from_raw_fd(fail(libc::open(parent.as_ptr(), directory & !libc::O_NOFOLLOW))?) };
    let name = CString::new(name.as_bytes()).map_err(io::Error::other)?;
    let top = match open(parent.as_raw_fd(), &name) {
        Ok(top) => top,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    let entries = |at: &OwnedFd| -> io::Result<Vec<CString>> {
        std::fs::read_dir(format!("/proc/self/fd/{}", at.as_raw_fd()))?
            .take(4096)
            .map(|entry| CString::new(entry?.file_name().as_bytes()).map_err(io::Error::other))
            .collect()
    };
    // True = it was no directory and is gone.
    let unlink = |at: &OwnedFd, name: &CStr| -> io::Result<bool> {
        if unsafe { libc::unlinkat(at.as_raw_fd(), name.as_ptr(), 0) } == 0 {
            return Ok(true);
        }
        let err = io::Error::last_os_error();
        if matches!(err.raw_os_error(), Some(libc::EISDIR | libc::EPERM)) { Ok(false) } else { Err(err) }
    };
    let mut moved = 0u64;
    loop {
        let names = entries(&top)?;
        if names.is_empty() {
            break;
        }
        for name in names {
            if unlink(&top, &name)? {
                continue;
            }
            let at = open(top.as_raw_fd(), &name)?;
            loop {
                let inside = entries(&at)?;
                if inside.is_empty() {
                    break;
                }
                for inner in inside {
                    if unlink(&at, &inner)? {
                        continue;
                    }
                    drop(open(at.as_raw_fd(), &inner)?);
                    // Up beside the others, under a name nothing there has.
                    loop {
                        moved += 1;
                        let up = c(&format!(".gone-{moved}"));
                        let (from, to) = (at.as_raw_fd(), top.as_raw_fd());
                        let done = unsafe { libc::syscall(libc::SYS_renameat2, from, inner.as_ptr(), to, up.as_ptr(), libc::RENAME_NOREPLACE) };
                        if done == 0 {
                            break;
                        }
                        let err = io::Error::last_os_error();
                        if err.kind() != io::ErrorKind::AlreadyExists {
                            return Err(err);
                        }
                    }
                }
            }
            drop(at);
            fail(unsafe { libc::unlinkat(top.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) })?;
        }
    }
    fail(unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) })?;
    Ok(())
}
