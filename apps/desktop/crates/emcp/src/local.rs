//! #EXP-2805: a server's LOCAL grants, for tools no bearer may open.
//!
//! A loopback bearer is no gate on a desktop: the token rides the agent's
//! environment, and every program of the same user reads
//! `/proc/<pid>/environ`. A [`crate::Server`] grant that is LOCAL
//! ([`crate::Server::grant_local`]) is reached by WHO connects instead:
//!
//! - **Linux:** the run's config names the plain loopback URL, no header
//!   ([`run_endpoint`]). A connection is the session whose run HOLDS its
//!   client end: the host's [`set_socket_resolver`] finds the socket's
//!   inode (`/proc/net/tcp`, this user's row) among the fds of a
//!   registered run's process tree (`eagent::run_peers`), and every request
//!   re-checks that the same process still holds it and still descends
//!   from the run. Nothing copyable is handed out: a socket another
//!   process holds cannot be opened through `/proc/<pid>/fd` (ENXIO).
//! - **macOS:** the run's config names [`bridge`], this
//!   executable re-run as `<exe> __mcp-bridge <socket>`, a stdio relay to a
//!   unix socket (0600, in a 0700 directory of this user's, both checked)
//!   where the kernel names the peer (`LOCAL_PEERPID`, its start time
//!   pinned at accept and re-checked per request) and the host's
//!   [`set_resolver`] maps it to the run whose agent is its ancestor.
//!   There is no procfs to reach into another process's pipes.
//! - the host process itself acts as the grant its bearer names, on the
//!   unix socket (a host's in-process upstream: code mode's
//!   `tools.computer.*`);
//! - anything else is a 401, a local grant's token on loopback included.
//!
//! Windows and the other unixes have no local grants ([`supported`] is
//! false; nothing there pins a peer beyond its pid): its hosts keep
//! the loopback bearer. There any program of the person's can already send
//! input and read the screen (and any other process's memory) itself.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use ecore::SessionId;

/// The URL scheme of a local endpoint: `unix:<socket path>`.
pub const URL_PREFIX: &str = "unix:";

/// Maps a connecting process (its pid) to the session it acts for.
pub type Resolver = dyn Fn(u32) -> Option<SessionId> + Send + Sync;

fn resolver_slot() -> &'static RwLock<Option<Arc<Resolver>>> {
    static SLOT: RwLock<Option<Arc<Resolver>>> = RwLock::new(None);
    &SLOT
}

/// The host's rule for who a connecting process is (the device's: the run
/// whose agent is its ancestor). Without one every peer but the host
/// itself is refused.
pub fn set_resolver(resolver: impl Fn(u32) -> Option<SessionId> + Send + Sync + 'static) {
    *resolver_slot().write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(resolver));
}

/// Maps the inode of a loopback connection's client end to the process
/// holding it and the session it acts for (Linux).
pub type SocketResolver = dyn Fn(u64) -> Option<(u32, SessionId)> + Send + Sync;

fn socket_resolver_slot() -> &'static RwLock<Option<Arc<SocketResolver>>> {
    static SLOT: RwLock<Option<Arc<SocketResolver>>> = RwLock::new(None);
    &SLOT
}

/// The host's rule for whose run holds a loopback connection (the device's:
/// a process of a registered run's tree). Without one a local grant is
/// reached by no loopback connection.
pub fn set_socket_resolver(resolver: impl Fn(u64) -> Option<(u32, SessionId)> + Send + Sync + 'static) {
    *socket_resolver_slot().write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(resolver));
}

/// How a run's config reaches a local grant whose host URL is `url`
/// (`unix:<socket>`, [`crate::Server::local_url`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunEndpoint {
    /// Linux: the server's loopback URL plus the run's own path segment
    /// ([`run_path`]), no header; the connection's holder is the credential.
    Http(String),
    /// Elsewhere: the [`bridge`] relay, `command args…`.
    Stdio { command: String, args: Vec<String> },
}

/// [`RunEndpoint`] of a local grant's `url` and `token`; `None` for any
/// other URL.
pub fn run_endpoint(url: &str, token: &str) -> Option<RunEndpoint> {
    let socket = socket_of(url)?;
    if cfg!(target_os = "linux") {
        let loopback = loopbacks().lock().unwrap_or_else(|e| e.into_inner()).get(socket).cloned()?;
        return Some(RunEndpoint::Http(format!("{loopback}/{}", run_path(token))));
    }
    let (command, args) = bridge::command(url)?;
    Some(RunEndpoint::Stdio { command, args })
}

/// The run's own path segment under the loopback URL (Linux): derived
/// one-way from the host's token for the grant, so the run's config carries
/// it and never the token. It is not the gate (a program of the person's
/// can read the config); a web page cannot know it, which keeps a blind
/// cross-origin POST out even if a header check were missed.
pub fn run_path(token: &str) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(format!("emcp-run-path:{token}").as_bytes());
    digest.iter().take(16).map(|byte| format!("{byte:02x}")).collect()
}

/// Socket path → the same server's loopback URL.
fn loopbacks() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, String>> {
    static LOOPBACKS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, String>>> =
        std::sync::OnceLock::new();
    LOOPBACKS.get_or_init(Default::default)
}

/// `socket` is the local endpoint of the server at `loopback` (each
/// [`crate::Server::local_url`] records its own; public for hosts' tests).
#[doc(hidden)]
pub fn remember_loopback(socket: &Path, loopback: &str) {
    loopbacks().lock().unwrap_or_else(|e| e.into_inner()).insert(socket.to_path_buf(), loopback.to_string());
}

/// Whether a run's own process may connect to the unix socket (the
/// [`bridge`]'s way); on Linux only the host itself does.
pub(crate) const PEERS_ON_SOCKET: bool = !cfg!(target_os = "linux");

/// Whether this platform has local endpoints.
pub const fn supported() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos"))
}

/// The socket path of a `unix:` URL.
pub fn socket_of(url: &str) -> Option<&Path> {
    url.strip_prefix(URL_PREFIX).map(Path::new)
}

/// How long a peer the resolver does not know yet is given (its agent was
/// spawned a moment ago and is being registered).
const RESOLVE_GRACE: Duration = Duration::from_millis(1500);

#[cfg(unix)]
pub(crate) use imp::*;

#[cfg(unix)]
mod imp {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};

    /// A connected process, taken when the connection came in.
    pub(crate) struct Peer {
        pub(crate) pid: u32,
        /// That very process (Linux `SO_PEERPIDFD`), when the kernel gives it.
        #[cfg(target_os = "linux")]
        pidfd: Option<std::os::fd::OwnedFd>,
        /// macOS: its start time, read at accept; a pid that starts anew
        /// is another process.
        #[cfg(target_os = "macos")]
        start: Option<u64>,
    }

    impl Peer {
        /// The peer of `stream`, when it runs as this user.
        pub(crate) fn of(stream: &tokio::net::UnixStream) -> Option<Peer> {
            let cred = stream.peer_cred().ok()?;
            // Safety: geteuid cannot fail.
            if cred.uid() != unsafe { libc::geteuid() } {
                return None;
            }
            let pid = u32::try_from(cred.pid()?).ok().filter(|pid| *pid > 0)?;
            #[cfg(target_os = "linux")]
            let pidfd = {
                use std::os::fd::AsRawFd;
                peer_pidfd(stream.as_raw_fd())
            };
            // Linux before 6.5 has no SO_PEERPIDFD: a pid alone can be
            // reused while its connection is kept, so nobody but the host
            // itself is known there.
            #[cfg(target_os = "linux")]
            if pidfd.is_none() && pid != std::process::id() {
                return None;
            }
            Some(Peer {
                pid,
                #[cfg(target_os = "linux")]
                pidfd,
                #[cfg(target_os = "macos")]
                start: start_of(pid),
            })
        }

        /// The host process itself.
        pub(crate) fn is_self(&self) -> bool {
            self.pid == std::process::id()
        }

        /// The connecting process has not exited (so `pid` is still it).
        fn alive(&self) -> bool {
            #[cfg(target_os = "linux")]
            if let Some(fd) = &self.pidfd {
                return alive(fd);
            }
            #[cfg(target_os = "macos")]
            return self.start.is_some() && start_of(self.pid) == self.start;
            // Safety: signal 0 only checks that the pid exists.
            #[allow(unreachable_code)]
            unsafe {
                libc::kill(self.pid as libc::pid_t, 0) == 0
            }
        }

        /// The session this peer acts for: the resolver's answer, with a
        /// short grace for a run being registered, and only while the
        /// peer is still the process that connected.
        pub(crate) async fn session(&self) -> Option<SessionId> {
            let resolver = resolver_slot().read().unwrap_or_else(|e| e.into_inner()).clone()?;
            let deadline = tokio::time::Instant::now() + RESOLVE_GRACE;
            loop {
                if !self.alive() {
                    return None;
                }
                if let Some(session) = resolver(self.pid) {
                    return self.alive().then_some(session);
                }
                if tokio::time::Instant::now() >= deadline {
                    return None;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }

    /// A process's start (microseconds since the epoch), macOS.
    #[cfg(target_os = "macos")]
    fn start_of(pid: u32) -> Option<u64> {
        // Safety: a zeroed proc_bsdinfo is valid; proc_pidinfo fills at most its size.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        let got = unsafe {
            libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size)
        };
        (got == size).then(|| info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
    }

    /// A pidfd's process has not exited (a pidfd polls readable once it has).
    #[cfg(target_os = "linux")]
    pub(crate) fn alive(fd: &std::os::fd::OwnedFd) -> bool {
        use std::os::fd::AsRawFd;
        let mut poll = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // Safety: one pollfd, no wait.
        unsafe { libc::poll(&mut poll, 1, 0) == 0 }
    }

    /// `SO_PEERPIDFD` (Linux 6.5); not in the libc crate everywhere.
    #[cfg(target_os = "linux")]
    fn peer_pidfd(socket: std::os::fd::RawFd) -> Option<std::os::fd::OwnedFd> {
        use std::os::fd::FromRawFd;
        const SO_PEERPIDFD: libc::c_int = 77;
        let mut fd: libc::c_int = -1;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        // Safety: getsockopt writes at most `len` bytes into `fd`.
        let got = unsafe { libc::getsockopt(socket, libc::SOL_SOCKET, SO_PEERPIDFD, (&mut fd as *mut libc::c_int).cast(), &mut len) };
        // Safety: a descriptor the kernel just made for this process.
        (got == 0 && fd >= 0).then(|| unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })
    }

    /// The longest socket path every unix takes (macOS's `sun_path`).
    const SOCKET_PATH_MAX: usize = 103;

    /// This user's socket directory: `$XDG_RUNTIME_DIR/exponential-mcp`, else
    /// `<temp>/exponential-mcp-<uid>`, made 0700 and then checked: a real
    /// directory (no symlink), owned by this user, mode 0700. A path someone
    /// else made is refused, never used.
    pub(crate) fn socket_dir() -> Result<PathBuf, String> {
        // Safety: getuid cannot fail.
        let uid = unsafe { libc::getuid() };
        let dir = match std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|dir| dir.is_absolute() && dir.is_dir()) {
            Some(runtime) => runtime.join("exponential-mcp"),
            None => std::env::temp_dir().join(format!("exponential-mcp-{uid}")),
        };
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(format!("{}: {err}", dir.display())),
        }
        let meta = std::fs::symlink_metadata(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        if !meta.file_type().is_dir() || meta.uid() != uid || meta.mode() & 0o777 != 0o700 {
            return Err(format!("{} is not a private directory of this user's (owner, mode or type); refusing it", dir.display()));
        }
        Ok(dir)
    }

    /// Bind `<dir>/<name>-<pid>-<n>.sock`: a stale socket of this user's at
    /// the path (a dead process's) is removed first, anything else refuses;
    /// the bound socket is made 0600 and checked before it is used.
    pub(crate) fn bind(name: &str) -> Result<(tokio::net::UnixListener, PathBuf), String> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = socket_dir()?;
        sweep(&dir);
        let slug: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
        let path = dir.join(format!("{slug}-{}-{}.sock", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        if path.as_os_str().len() > SOCKET_PATH_MAX {
            return Err(format!("the socket path {} is too long", path.display()));
        }
        // Safety: getuid cannot fail.
        let uid = unsafe { libc::getuid() };
        if let Ok(meta) = std::fs::symlink_metadata(&path) {
            if !meta.file_type().is_socket() || meta.uid() != uid {
                return Err(format!("{} is in the way; refusing it", path.display()));
            }
            std::fs::remove_file(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        }
        let listener = crate::runtime::runtime()
            .block_on(async { tokio::net::UnixListener::bind(&path) })
            .map_err(|err| format!("{}: {err}", path.display()))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(|err| format!("{}: {err}", path.display()))?;
        let meta = std::fs::symlink_metadata(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        if !meta.file_type().is_socket() || meta.uid() != uid || meta.mode() & 0o777 != 0o600 {
            return Err(format!("{} is not this process's private socket; refusing it", path.display()));
        }
        Ok((listener, path))
    }

    /// Remove sockets of processes that are gone (`<name>-<pid>-<n>.sock`).
    fn sweep(dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(stem) = name.strip_suffix(".sock") else { continue };
            let mut parts = stem.rsplitn(3, '-');
            let (_, Some(pid)) = (parts.next(), parts.next().and_then(|pid| pid.parse::<libc::pid_t>().ok())) else { continue };
            // Safety: signal 0 only checks that the pid exists.
            let gone = unsafe { libc::kill(pid, 0) } != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
            if gone && entry.file_type().is_ok_and(|kind| kind.is_socket()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// Linux: who holds the client end of a loopback connection.
#[cfg(target_os = "linux")]
pub(crate) mod owner {
    use super::*;
    use std::net::SocketAddr;
    use std::sync::Mutex;

    /// One accepted loopback connection, and once known the run process
    /// that holds its client end.
    pub(crate) struct Connection {
        peer: SocketAddr,
        server: SocketAddr,
        held: Mutex<Option<Holder>>,
    }

    /// The run process holding the client end, pinned by a pidfd: a pid
    /// that is reused after it exits is never it.
    struct Holder {
        pid: u32,
        pidfd: std::os::fd::OwnedFd,
        inode: u64,
        session: SessionId,
    }

    impl Connection {
        pub(crate) fn new(peer: SocketAddr, server: SocketAddr) -> Connection {
            Connection { peer, server, held: Mutex::new(None) }
        }

        /// The session whose run holds this connection's client end. Found
        /// once (with the short grace a run being registered gets); every
        /// later request re-checks that the same process still holds it and
        /// still belongs to that run.
        pub(crate) async fn session(&self) -> Option<SessionId> {
            let resolve = socket_resolver_slot().read().unwrap_or_else(|e| e.into_inner()).clone()?;
            if let Some(holder) = self.held.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                return still(holder).then(|| holder.session.clone());
            }
            let inode = client_inode(self.peer, self.server)?;
            let deadline = tokio::time::Instant::now() + RESOLVE_GRACE;
            loop {
                if let Some((pid, session)) = resolve(inode) {
                    // Pinned, then checked again: the pidfd is that holder.
                    let pidfd = pidfd_open(pid)?;
                    let holder = Holder { pid, pidfd, inode, session };
                    if !still(&holder) {
                        return None;
                    }
                    let session = holder.session.clone();
                    *self.held.lock().unwrap_or_else(|e| e.into_inner()) = Some(holder);
                    return Some(session);
                }
                if tokio::time::Instant::now() >= deadline {
                    return None;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }

    /// The holder is alive (its pidfd), still holds the socket and still
    /// descends from its run, and was alive all along.
    fn still(holder: &Holder) -> bool {
        let Some(resolver) = resolver_slot().read().unwrap_or_else(|e| e.into_inner()).clone() else { return false };
        alive(&holder.pidfd)
            && holds(holder.pid, holder.inode)
            && resolver(holder.pid).as_ref() == Some(&holder.session)
            && alive(&holder.pidfd)
    }

    /// `pidfd_open(2)` (Linux 5.3). Without it nobody is admitted.
    fn pidfd_open(pid: u32) -> Option<std::os::fd::OwnedFd> {
        use std::os::fd::FromRawFd;
        // Safety: pidfd_open takes a pid and flags and returns a new fd.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
        // Safety: a descriptor the kernel just made for this process.
        (fd >= 0).then(|| unsafe { std::os::fd::OwnedFd::from_raw_fd(fd as libc::c_int) })
    }

    /// `pid` has `socket:[inode]` among its fds.
    pub(crate) fn holds(pid: u32, inode: u64) -> bool {
        let wanted = format!("socket:[{inode}]");
        let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else { return false };
        fds.flatten().any(|fd| std::fs::read_link(fd.path()).is_ok_and(|target| target.as_os_str() == wanted.as_str()))
    }

    /// The inode of the client end of the connection `peer` → `server`: its
    /// `/proc/net/tcp` row (this process's network namespace), which must be
    /// this user's and established.
    pub(crate) fn client_inode(peer: SocketAddr, server: SocketAddr) -> Option<u64> {
        let (SocketAddr::V4(peer), SocketAddr::V4(server)) = (peer, server) else { return None };
        let hex = |addr: std::net::SocketAddrV4| format!("{:08X}:{:04X}", u32::from_ne_bytes(addr.ip().octets()), addr.port());
        let (local, remote) = (hex(peer), hex(server));
        // Safety: geteuid cannot fail.
        let uid = unsafe { libc::geteuid() }.to_string();
        let table = std::fs::read_to_string("/proc/net/tcp").ok()?;
        table.lines().skip(1).find_map(|row| {
            let fields: Vec<&str> = row.split_whitespace().collect();
            let matches = fields.len() > 9 && fields[1] == local && fields[2] == remote && fields[3] == "01" && fields[7] == uid;
            matches.then(|| fields[9].parse::<u64>().ok()).flatten().filter(|inode| *inode != 0)
        })
    }
}

/// The relay a run's agent CLI starts as its stdio MCP server
/// (`<exe> __mcp-bridge <socket>`): every JSON-RPC line on stdin is POSTed to
/// the local endpoint, every answer written back as one line. It holds no
/// secret: the endpoint asks the kernel who connected.
pub mod bridge {
    use std::io::{BufRead, Read, Write};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use serde_json::{json, Value};

    /// `argv[1]` of a bridge process.
    pub const ARGV_MARKER: &str = "__mcp-bridge";

    /// This process was started as a bridge.
    pub fn requested() -> bool {
        std::env::args_os().nth(1).is_some_and(|arg| arg == ARGV_MARKER)
    }

    /// Relay stdin to the socket in `argv[2]` until stdin closes, then exit.
    /// Call it from `main` when [`requested`] answers; it never returns.
    pub fn run_and_exit() -> ! {
        let Some(socket) = std::env::args_os().nth(2).map(PathBuf::from) else {
            eprintln!("usage: {ARGV_MARKER} <socket>");
            std::process::exit(2);
        };
        let stdin = std::io::stdin();
        let code = match relay(&socket, stdin.lock(), std::io::stdout()) {
            Ok(()) => 0,
            Err(err) => {
                eprintln!("{ARGV_MARKER}: {err}");
                1
            }
        };
        std::process::exit(code)
    }

    /// The program and arguments a run's config names for the endpoint
    /// `url` (`unix:<socket>`): this executable, resolved once (a binary
    /// replaced by an update reads `… (deleted)`; the file at the plain
    /// path is the new build). `None` for any other URL.
    pub fn command(url: &str) -> Option<(String, Vec<String>)> {
        let socket = super::socket_of(url)?;
        let program = exe()?;
        Some((program, vec![ARGV_MARKER.to_string(), socket.to_string_lossy().into_owned()]))
    }

    fn exe() -> Option<String> {
        static EXE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        EXE.get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let text = exe.to_str()?;
            Some(text.strip_suffix(" (deleted)").unwrap_or(text).to_string())
        })
        .clone()
    }

    /// Relay `input`'s lines to `socket`, each request on a thread of its
    /// own (an agent calls tools in parallel), answers to `output` as they
    /// come. A request the endpoint refuses gets a JSON-RPC error with the
    /// endpoint's text, never silence.
    pub fn relay(socket: &Path, input: impl BufRead, output: impl Write + Send + 'static) -> std::io::Result<()> {
        let output = Arc::new(Mutex::new(output));
        let mut in_flight = Vec::new();
        for line in input.lines() {
            let line = line?;
            let line = line.trim().to_string();
            if line.is_empty() {
                continue;
            }
            let socket = socket.to_path_buf();
            let output = Arc::clone(&output);
            in_flight.retain(|call: &std::thread::JoinHandle<()>| !call.is_finished());
            in_flight.push(std::thread::spawn(move || {
                let answers = answer(&socket, &line);
                let mut output = output.lock().unwrap_or_else(|e| e.into_inner());
                for answer in answers {
                    let _ = writeln!(output, "{answer}");
                }
                let _ = output.flush();
            }));
        }
        // stdin closed: the answers still owed are written before the exit.
        for call in in_flight {
            let _ = call.join();
        }
        Ok(())
    }

    /// What one message gets back: the endpoint's messages, or an error
    /// for a request it refused.
    fn answer(socket: &Path, line: &str) -> Vec<String> {
        let message: Option<Value> = serde_json::from_str(line).ok();
        let request_id = message.as_ref().filter(|message| message.get("method").is_some()).and_then(|message| message.get("id").cloned());
        let refusal = |text: String| match &request_id {
            Some(id) => vec![json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": text } }).to_string()],
            None => Vec::new(),
        };
        match post(socket, line) {
            Ok((status, content_type, body)) if (200..300).contains(&status) => messages(&content_type, &body),
            Ok((status, _, body)) => {
                let text = String::from_utf8_lossy(&body).trim().to_string();
                refusal(if text.is_empty() { format!("The local MCP server refused this call (HTTP {status}).") } else { text })
            }
            Err(err) => refusal(format!("The local MCP server is not reachable: {err}")),
        }
    }

    /// The JSON-RPC messages of a response body (JSON, or an SSE stream's
    /// `data:` lines), each re-serialized onto one line.
    fn messages(content_type: &str, body: &[u8]) -> Vec<String> {
        let text = String::from_utf8_lossy(body);
        let parts: Vec<&str> = if content_type.starts_with("text/event-stream") {
            text.lines().filter_map(|line| line.strip_prefix("data:")).map(str::trim).collect()
        } else {
            vec![text.trim()]
        };
        parts
            .into_iter()
            .filter(|part| !part.is_empty())
            .filter_map(|part| serde_json::from_str::<Value>(part).ok())
            .map(|value| value.to_string())
            .collect()
    }

    /// One `POST /mcp` over the socket: `(status, content type, body)`.
    #[cfg(unix)]
    fn post(socket: &Path, body: &str) -> std::io::Result<(u16, String, Vec<u8>)> {
        let mut stream = std::os::unix::net::UnixStream::connect(socket)?;
        write!(
            stream,
            "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )?;
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw)?;
        parse_response(&raw).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "a malformed HTTP answer"))
    }

    #[cfg(not(unix))]
    fn post(_socket: &Path, _body: &str) -> std::io::Result<(u16, String, Vec<u8>)> {
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no local endpoints on this platform"))
    }

    /// An HTTP/1.1 response read to its end (`Connection: close`): its
    /// status, content type and body (de-chunked).
    pub(crate) fn parse_response(raw: &[u8]) -> Option<(u16, String, Vec<u8>)> {
        let split = raw.windows(4).position(|window| window == b"\r\n\r\n")?;
        let head = std::str::from_utf8(&raw[..split]).ok()?;
        let body = &raw[split + 4..];
        let mut lines = head.split("\r\n");
        let status = lines.next()?.split(' ').nth(1)?.parse().ok()?;
        let mut content_type = String::new();
        let mut chunked = false;
        for line in lines {
            let Some((name, value)) = line.split_once(':') else { continue };
            let value = value.trim();
            if name.eq_ignore_ascii_case("content-type") {
                content_type = value.to_ascii_lowercase();
            } else if name.eq_ignore_ascii_case("transfer-encoding") && value.eq_ignore_ascii_case("chunked") {
                chunked = true;
            }
        }
        let body = if chunked { dechunk(body)? } else { body.to_vec() };
        Some((status, content_type, body))
    }

    fn dechunk(mut body: &[u8]) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let end = body.windows(2).position(|window| window == b"\r\n")?;
            let size_text = std::str::from_utf8(&body[..end]).ok()?;
            let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
            body = &body[end + 2..];
            if size == 0 {
                return Some(out);
            }
            out.extend_from_slice(body.get(..size)?);
            body = body.get(size + 2..)?;
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_response_parses_plain_and_chunked() {
            let plain = b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\n\r\n{}";
            assert_eq!(parse_response(plain), Some((200, "application/json".into(), b"{}".to_vec())));
            let chunked = b"HTTP/1.1 401 Unauthorized\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
            assert_eq!(parse_response(chunked), Some((401, String::new(), b"abcde".to_vec())));
            assert_eq!(messages("text/event-stream", b"event: message\ndata: {\"a\":1}\n\n"), vec!["{\"a\":1}".to_string()]);
        }

        #[test]
        fn the_command_names_this_executable_and_the_socket_only() {
            let (program, args) = command("unix:/run/user/1/exponential-mcp/computer-1-0.sock").unwrap();
            assert_eq!(program, std::env::current_exe().unwrap().to_string_lossy());
            assert_eq!(args, [ARGV_MARKER, "/run/user/1/exponential-mcp/computer-1-0.sock"]);
            assert_eq!(command("http://127.0.0.1:1/mcp"), None);
        }
    }
}
