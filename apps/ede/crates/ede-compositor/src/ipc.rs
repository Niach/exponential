//! The compositor's end of `ede-protocol` (#NEW-104): the socket, the
//! grants, and every op. Calls are served on the event loop, one frame at a
//! time. Nothing written to a client blocks the loop (#EDE-74): what its
//! socket does not take waits in the connection's own queue, its next call
//! is served once that queue is empty, and a client that lets [`OUT_MAX`]
//! writes pile up (it stopped reading its events) is dropped.
//!
//! #EDE-172, channels: a connection can hold its grant from the start (one
//! the compositor made: [`Ede::ipc_insert_channel`], `--control-fd`, an
//! `open_channel` reply's descriptor) and says hello without a token. A
//! child opened on a channel is bound: its token is never taken at hello
//! (the reply carries it as the grant's id), and its connections end when
//! it is revoked, or when its parent is (or loses its last connection).
//! Until eDE's flip the root grant stays a bearer in its file.
//!
//! #EDE-172 (P2): a hello without a token on a socket connection is
//! anonymous: it holds no grant and asks only what
//! [`Request::anonymous`] lets it. Every socket connection's peer is taken
//! as it comes in ([`crate::peer::Peer`]).
//!
//! #EDE-172 (P5', design v3): with the gate on, the root token is honoured
//! by who presents it ([`crate::consent`]); a connection the person allowed
//! acts as the `computer-use` principal.

use std::{
    io::{Read, Write},
    os::{
        fd::OwnedFd,
        unix::{
            fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use ede_protocol::{
    events, take_frames, Call, Capability, CaptureInfo, CaptureTarget, Envelope, ErrorCode, Failure, Grant, Hello, InputEvent, Message,
    OutputInfo, PointerInfo, Request, SessionId, Token, WindowId, WindowInfo, EVENT_SOURCE, MAX_FRAME, PROTOCOL_VERSION,
};
use smithay::{
    backend::input::{ButtonState, KeyState},
    desktop::Window,
    reexports::calloop::{generic::Generic, Interest, Mode, PostAction},
};

use crate::{
    consent::{Key, Principal, Verdict, Waiter},
    desk::DeskId,
    spaces::scope::{Scope, Scoped},
    state::Ede,
};

/// The writes (a frame's length, its bytes) one connection may have
/// waiting. Replies never pile up (a call waits for an empty queue, however
/// large the capture in it), so only unread events reach this.
const OUT_MAX: usize = 1024;

/// The root grant's session: the shell.
pub const ROOT_SESSION: &str = "exponential-shell";

/// #EDE-172: what an anonymous connection's hello names as its session.
pub const ANONYMOUS_SESSION: &str = "anonymous";

/// #494 re-review 2 (the lead's (a)): the session namespace of app
/// wrappers (`epilot_wrap::ede` names a service's session
/// `wrapper-<sha256(key)[..16]>`): no plain grant is minted there.
pub const WRAPPER_SESSIONS: &str = "wrapper-";

#[derive(Debug, Default)]
pub struct Ipc {
    pub grants: Vec<Grant>,
    /// #EDE-172: the bound grants (by their token, which is their id) and
    /// the grant each was opened on.
    bound: std::collections::HashMap<Token, Bound>,
    /// #EDE-172 (P5'): who may present the root token, and what the person
    /// answered this login.
    pub consent: crate::consent::Gate,
    /// The grants the `computer-use` principal minted or opened, and the
    /// sessions of its space grants: its lineage (one per person).
    cu_grants: std::collections::HashSet<Token>,
    /// #EDE-327: which process (pid and start) made each of them, so a
    /// withdraw ends what the app did not make.
    cu_makers: std::collections::HashMap<Token, (u32, u64)>,
    /// #EDE-327: the watch on the screen permission's store.
    screen_watch: Option<smithay::reexports::calloop::RegistrationToken>,
    cu_sessions: std::collections::HashSet<SessionId>,
    /// App-wrappers.md 17.1: the service each `[space]` grant minted with
    /// one is bound to, by the grant's token; pruned whenever a grant ends.
    services: std::collections::HashMap<Token, ede_protocol::ServiceGrant>,
    /// #494 re-review 2: every session that ever had a service binding
    /// this login (no plain grant for it, ever).
    service_sessions: std::collections::HashSet<SessionId>,
    /// #EDE-316: the connections the shell opened on its own channel's
    /// grant ([`Ede::ipc_is_shell`]).
    shell_conns: std::collections::HashSet<u64>,
    /// #EDE-375 (i): the brokered holder pair ([`Ede::holder_register`],
    /// [`Ede::holder_pair`]).
    holder: HolderPairs,
    /// The gate's channel on the loop, made on first use.
    consent_tx: Option<smithay::reexports::calloop::channel::Sender<ConsentEvent>>,
    clients: Vec<Conn>,
    next_client: u64,
    next_event: u64,
    /// The socket and token file, removed on exit.
    pub paths: Vec<PathBuf>,
    /// The portal's global shortcuts (#EDE-15).
    pub shortcuts: crate::shortcuts::Shortcuts,
    /// #EDE-327 (piece B): the grants worker, made on first use (a real
    /// seat's compositor only: `consent.grants.service`).
    grants_client: Option<crate::grants::Client>,
    grants_loader: crate::grants::Loader,
    /// The last DRM master and activity the loader saw (a retry asks with
    /// them).
    grants_seat: (bool, bool),
    /// Failed reads in a row (the next retry waits longer).
    grants_read_failures: u32,
    /// #EDE-327 (the retake): when the loader first asked this login
    /// ([`Ede::grants_unavailable`]).
    grants_asked_at: Option<std::time::Instant>,
    /// Settings' switch-offs waiting for the service to keep them: the
    /// shell's reply goes once it did (or failed to).
    grants_off_waiting: Vec<(ede_grants::App, ede_grants::Permission, bool, u64, u64)>,
}

/// #EDE-327 (the retake): a first read of the person's answers that has
/// not come in this long counts as unavailable ([`Ede::grants_unavailable`]).
pub const GRANTS_SLOW: std::time::Duration = std::time::Duration::from_secs(5);

/// #EDE-172 (P5'): what the gate hears on the loop.
#[derive(Debug)]
pub(crate) enum ConsentEvent {
    /// An executable's hash, read off the loop: every hello waiting for
    /// that key ([`crate::consent::Gate::hashing`]) goes on with it.
    Hashed { key: crate::consent::HashKey, hash: Result<[u8; 32], String> },
    /// The person's answer to the question `key`; none = dismissed
    /// (Escape, or the prompt died or was killed): never kept (#EDE-327).
    Answered { key: Key, answer: Option<bool> },
    /// The compositor ended the prompt for `key`, the person said nothing
    /// ([`ede_protocol::prompt::ended`]): refused, nothing remembered.
    Ended { key: Key, why: String },
    /// Process `(pid, start)` checked against its signed binaries list
    /// ([`crate::signed::check`]) off the loop: the hellos waiting for it go
    /// on with its executable's `hash`.
    Checked { pid: u32, start: u64, hash: [u8; 32], examined: crate::consent::Examined, why: Vec<String>, reason: Option<crate::unit_watch::Reason>, refusal: Option<crate::signed::Refusal> },
    /// #EDE-327 (piece B): the grants service answered `request`.
    Grants { request: ede_grants::wire::Request, answer: Result<ede_grants::wire::Reply, String> },
}

/// #EDE-375 (i): who may be paired, and the pairs' generations.
#[derive(Debug, Default)]
struct HolderPairs {
    /// The registered app's connection: one registration at a time; it
    /// ends with that connection.
    registered: Option<u64>,
    /// The channel the shell's supervisor opened for this start, and the
    /// supervisor's own channel it was opened on (the SHELL helper's).
    shell: Option<(u64, u64)>,
    /// Monotonic for the compositor's life (the login's), bumped on every pair.
    generation: u64,
    /// When the last pair was made (pairs are rate-limited).
    paired_at: Option<std::time::Instant>,
    /// Tests: `kernel.yama.ptrace_scope` as given, not read.
    #[cfg(feature = "testing")]
    ptrace_scope: Option<u32>,
}

/// Pairs no faster than this: a shell that keeps asking gets [`ErrorCode::Conflict`].
const PAIR_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

/// A bound grant (#EDE-172): never taken by its token, it lives on its
/// connections.
#[derive(Debug, Clone)]
struct Bound {
    /// The grant it was opened on; it ends with that one.
    parent: Token,
}

/// One write a connection has waiting: bytes, and a descriptor that goes
/// with their first byte (an `open_channel` reply's).
#[derive(Debug)]
struct Out {
    bytes: Vec<u8>,
    fd: Option<OwnedFd>,
}

#[derive(Debug)]
struct Conn {
    id: u64,
    writer: UnixStream,
    /// #EDE-172: it holds its grant (`token`) from the start: its hello
    /// names none, and may not name another.
    channel: bool,
    /// The descriptor the reply being made goes out with.
    pending_fd: Option<OwnedFd>,
    /// #EDE-172: it said hello without a token and holds no grant.
    anonymous: bool,
    /// Who connected it (a socket's peer; `None` for a channel the
    /// compositor made), taken before its first call.
    peer: Option<crate::peer::Peer>,
    /// #EDE-172 (P5'): what a root hello on it acts as.
    principal: Principal,
    inbuf: Vec<u8>,
    /// Whole frames not served yet: they wait while a call's reply is
    /// deferred (a clipboard read), so replies keep the calls' order.
    queued: std::collections::VecDeque<Vec<u8>>,
    /// The call whose reply is deferred.
    busy: Option<u64>,
    token: Option<Token>,
    /// Whose desk it acts on: its first hello's, never changed (#EDE-126).
    scope: Option<Scope>,
    subscribed: bool,
    dead: bool,
    /// What the socket did not take yet; the first one is sent up to `out_at`.
    out: std::collections::VecDeque<Out>,
    out_at: usize,
    /// A writable source drains `out`.
    flushing: bool,
}

impl Conn {
    fn kill(&mut self) {
        self.dead = true;
        self.out.clear();
        let _ = self.writer.shutdown(std::net::Shutdown::Both);
    }

    /// Writes what the socket takes now. `Ok(true)` = nothing is left.
    fn write_out(&mut self) -> std::io::Result<bool> {
        while let Some(front) = self.out.front_mut() {
            let wrote = match front.fd.take() {
                // Its first byte carries the descriptor; once a byte went,
                // so did the descriptor (ours closes here).
                Some(fd) => send_with_fd(&self.writer, &front.bytes[self.out_at..], &fd).inspect_err(|_| front.fd = Some(fd)),
                None => (&self.writer).write(&front.bytes[self.out_at..]),
            };
            let len = front.bytes.len();
            match wrote {
                Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
                Ok(n) if self.out_at + n == len => {
                    self.out.pop_front();
                    self.out_at = 0;
                }
                Ok(n) => self.out_at += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(false),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(true)
    }
}

/// `bytes` with `fd` (`SCM_RIGHTS`) on their first byte.
fn send_with_fd(stream: &UnixStream, bytes: &[u8], fd: &OwnedFd) -> std::io::Result<usize> {
    use smithay::reexports::rustix::net::{sendmsg, SendAncillaryBuffer, SendAncillaryMessage, SendFlags};
    use std::os::fd::AsFd;
    let mut space = [std::mem::MaybeUninit::uninit(); smithay::reexports::rustix::cmsg_space!(ScmRights(1))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    let fds = [fd.as_fd()];
    if !control.push(SendAncillaryMessage::ScmRights(&fds)) {
        return Err(std::io::Error::other("no room for the descriptor"));
    }
    Ok(sendmsg(stream, &[std::io::IoSlice::new(bytes)], &mut control, SendFlags::NOSIGNAL | SendFlags::DONTWAIT)?)
}

impl Drop for Ipc {
    fn drop(&mut self) {
        for p in &self.paths {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// #EDE-172 (3.6), `--control-fd N`: the connection a test's parent handed
/// over; it holds the root grant once the socket listens.
static CONTROL_FD: std::sync::Mutex<Option<OwnedFd>> = std::sync::Mutex::new(None);
/// `--test-token-file PATH` (headless and nested only): the root token is
/// written there too (0600), for scripts that drive a test compositor.
static TEST_TOKEN_FILE: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// `--consent-answer allow|deny` (headless and nested only): the gate is on
/// and this is the person's answer to every question, without a prompt.
static CONSENT_ANSWER: std::sync::Mutex<Option<bool>> = std::sync::Mutex::new(None);

/// `--consent-answer`: see [`CONSENT_ANSWER`].
pub fn answer_consent_with(allow: bool) {
    *CONSENT_ANSWER.lock().unwrap_or_else(|p| p.into_inner()) = Some(allow);
}

/// `--control-fd N`: `fd` becomes a root channel when the socket listens.
pub fn hand_control_fd(fd: OwnedFd) {
    *CONTROL_FD.lock().unwrap_or_else(|p| p.into_inner()) = Some(fd);
}

/// `--test-token-file PATH`: the root token goes to `path` too.
pub fn write_test_token_to(path: PathBuf) {
    *TEST_TOKEN_FILE.lock().unwrap_or_else(|p| p.into_inner()) = Some(path);
}

/// A root token file at `path`, 0600, written anew.
fn write_token_file(path: &Path, token: &Token) -> std::io::Result<()> {
    let _ = std::fs::remove_file(path);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    f.write_all(token.as_str().as_bytes())
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// 32 random bytes as eCore's 64-hex token.
pub fn new_token() -> Token {
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).expect("/dev/urandom");
    Token::new(bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()).expect("64 hex")
}

fn fail(code: ErrorCode, message: &str) -> Failure {
    Failure::new(code, message)
}

impl Ipc {
    /// The grant with every capability, for the shell.
    pub fn root_grant(&mut self) -> Grant {
        if let Some(g) = self.grants.iter().find(|g| g.session_id.as_str() == ROOT_SESSION) {
            return g.clone();
        }
        let grant = Grant {
            token: new_token(),
            session_id: SessionId::new(ROOT_SESSION).unwrap(),
            run_id: None,
            capabilities: Capability::ALL.to_vec(),
            expires_at: None,
        };
        self.grants.push(grant.clone());
        grant
    }

    fn grant(&self, token: &Token) -> Option<&Grant> {
        self.grants.iter().find(|g| &g.token == token)
    }

    /// App-wrappers.md 17.1: the service grant `token` is bound to, while
    /// that grant lives (not ended, not expired at `now`).
    pub(crate) fn service_of(&self, token: &Token, now: i64) -> Option<&ede_protocol::ServiceGrant> {
        self.grant(token).filter(|g| g.expires_at.is_none_or(|e| now < e))?;
        self.services.get(token)
    }

    /// Whether `token` still has a service binding (a test's view).
    #[doc(hidden)]
    pub fn service_bound(&self, token: &Token) -> bool {
        self.services.contains_key(token)
    }

    /// Whether `token` is bound to service `key`.
    pub(crate) fn bound_to(&self, token: &Token, key: &str) -> bool {
        self.services.get(token).is_some_and(|s| s.key == key)
    }

    /// #494 re-review 2: why a mint for `session` is refused because of a
    /// wrapper: a plain grant on a wrapper's session (the `wrapper-`
    /// namespace, or a session that has or had a binding), or a binding of
    /// `key` on a session that computer use made or that holds a plain
    /// grant.
    pub(crate) fn wrapper_mint_refused(&self, session: &SessionId, key: Option<&str>, now: i64) -> Option<String> {
        use ede_protocol::WRAPPER_SPACE;
        let Some(key) = key else {
            if session.as_str().starts_with(WRAPPER_SESSIONS) {
                return Some(format!("{WRAPPER_SPACE}: {WRAPPER_SESSIONS}* sessions are app wrappers'; a grant there is bound to its service"));
            }
            if self.service_sessions.contains(session) {
                return Some(format!("{WRAPPER_SPACE}: this session is (or was) an app wrapper's; a grant there is bound to its service"));
            }
            return None;
        };
        if self.cu_sessions.contains(session) {
            return Some(format!("{WRAPPER_SPACE}: computer use made this session; a wrapper needs a session of its own"));
        }
        let plain = self.grants.iter().any(|g| &g.session_id == session && g.expires_at.is_none_or(|e| now < e) && !self.bound_to(&g.token, key));
        plain.then(|| format!("{WRAPPER_SPACE}: this session holds a grant not bound to this service; a wrapper needs a session of its own"))
    }

    /// The service bindings of grants that are gone go too.
    pub(crate) fn prune_services(&mut self) {
        if self.services.is_empty() {
            return;
        }
        let live: std::collections::HashSet<&Token> = self.grants.iter().map(|g| &g.token).collect();
        self.services.retain(|t, _| live.contains(t));
    }

    /// #EDE-172: a bound grant's token is its id, never a way in.
    pub fn is_bound(&self, token: &Token) -> bool {
        self.bound.contains_key(token)
    }

    /// `root` and every grant opened on it, at any depth (`root` first).
    fn lineage(&self, root: &Token) -> Vec<Token> {
        let mut out = vec![root.clone()];
        let mut i = 0;
        while i < out.len() {
            let parent = out[i].clone();
            out.extend(self.bound.iter().filter(|(_, b)| b.parent == parent).map(|(t, _)| t.clone()));
            i += 1;
        }
        out
    }

    /// Ends `tokens`' grants and kills the connections holding them (the
    /// connections' own drop releases what they held). Bound entries of
    /// grants that are gone otherwise (expired) go too.
    fn end_grants(&mut self, tokens: &[Token]) {
        self.grants.retain(|g| !tokens.contains(&g.token));
        self.bound.retain(|t, _| !tokens.contains(t));
        let live: std::collections::HashSet<Token> = self.grants.iter().map(|g| g.token.clone()).collect();
        self.bound.retain(|t, _| live.contains(t));
        self.prune_services();
        for c in self.clients.iter_mut().filter(|c| c.channel && c.token.as_ref().is_some_and(|t| tokens.contains(t))) {
            c.kill();
        }
    }

    /// Ends the bound grants opened on `parent` and theirs, with their
    /// connections; `parent` itself stays.
    fn end_children(&mut self, parent: &Token) {
        let children: Vec<Token> = self.lineage(parent).into_iter().skip(1).collect();
        if !children.is_empty() {
            self.end_grants(&children);
        }
    }

    /// #EXP-2804: `token` was minted or opened by the computer-use
    /// principal (itself, or a grant opened on one).
    pub(crate) fn cu_minted(&self, token: &Token) -> bool {
        let mut at = token.clone();
        loop {
            if self.cu_grants.contains(&at) {
                return true;
            }
            match self.bound.get(&at) {
                Some(b) => at = b.parent.clone(),
                None => return false,
            }
        }
    }

    /// #EXP-2804: session `session`'s per-run grants the computer-use
    /// principal made (every one but its space grant): how many, and them
    /// with what was opened on them.
    fn run_lineage_of(&self, session: &SessionId) -> (usize, Vec<Token>) {
        let roots: Vec<Token> = self.grants.iter().filter(|g| &g.session_id == session && !g.capabilities.contains(&Capability::Space) && self.cu_minted(&g.token)).map(|g| g.token.clone()).collect();
        let tokens = roots.iter().flat_map(|root| self.lineage(root)).collect();
        (roots.len(), tokens)
    }

    /// The process at the other end of connection `id`, when it has one.
    pub(crate) fn conn_pid(&self, id: u64) -> Option<u32> {
        let conn = self.clients.iter().find(|c| c.id == id)?;
        smithay::reexports::rustix::net::sockopt::socket_peercred(&conn.writer).ok().map(|c| c.pid.as_raw_nonzero().get() as u32)
    }

    /// #EDE-327: the process at the other end of connection `id`, as the
    /// compositor read it when it connected (`None` for a channel it made).
    pub(crate) fn conn_peer(&self, id: u64) -> Option<&crate::peer::Peer> {
        self.clients.iter().find(|c| c.id == id && !c.dead).and_then(|c| c.peer.as_ref())
    }

    /// What connection `id` acts as.
    pub(crate) fn conn_principal(&self, id: u64) -> Option<Principal> {
        self.clients.iter().find(|c| c.id == id).map(|c| c.principal)
    }

    /// The session of the grant connection `id` holds.
    pub(crate) fn conn_session(&self, id: u64) -> Option<SessionId> {
        let token = self.clients.iter().find(|c| c.id == id)?.token.clone()?;
        self.grant(&token).map(|g| g.session_id.clone())
    }

    pub(crate) fn next_event_id(&mut self) -> u64 {
        self.next_event += 1;
        self.next_event
    }

    /// A grant the compositor hands a process it starts (the sealed lock).
    pub fn mint_for(&mut self, session: &str, capabilities: Vec<Capability>) -> Grant {
        let grant = Grant { token: new_token(), session_id: SessionId::new(session).unwrap(), run_id: None, capabilities, expires_at: None };
        self.grants.push(grant.clone());
        grant
    }

    /// Is the shell (the root grant) subscribed to events? Hotkeys go to it
    /// then; otherwise the compositor falls back ([`crate::hotkeys`]).
    pub fn shell_subscribed(&self) -> bool {
        self.clients.iter().any(|c| c.subscribed && !c.dead && c.token.as_ref().and_then(|t| self.grant(t)).is_some_and(|g| g.session_id.as_str() == ROOT_SESSION))
    }
}

impl Ede {
    pub fn shell_listening(&self) -> bool {
        self.ipc.shell_subscribed()
    }

    /// Opens `$XDG_RUNTIME_DIR/exponential-desktop/<wayland-N>.sock` (directory 0700) and
    /// writes the root token next to it (0600).
    pub fn ipc_listen(&mut self, runtime_dir: &Path, wayland_display: &str) -> std::io::Result<PathBuf> {
        let dir = runtime_dir.join("exponential-desktop");
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        let socket = ede_protocol::socket_path(runtime_dir, wayland_display);
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket)?;
        let token_file = ede_protocol::token_path(runtime_dir, wayland_display);
        let root = self.ipc.root_grant().token;
        write_token_file(&token_file, &root)?;
        self.ipc.paths = vec![socket.clone(), token_file];
        if let Some(path) = TEST_TOKEN_FILE.lock().unwrap_or_else(|p| p.into_inner()).take() {
            write_token_file(&path, &root)?;
            self.ipc.paths.push(path);
        }
        // #EDE-172 (P5'): the gate, from the config read at the start (a
        // later edit of the person's file does not turn it off).
        let answer = *CONSENT_ANSWER.lock().unwrap_or_else(|p| p.into_inner());
        self.ipc.consent.on = self.config.control.consent() || answer.is_some();
        self.ipc.consent.answer_with = answer;
        self.ipc.consent.signing_key = crate::signed::pinned_key();
        // #EDE-327: the person's withdraw of the CLI daemon's permission
        // (a real session's: a headless or nested one keeps none of it).
        if self.config.control.consent() {
            // Root's record (never the person's home), watched.
            // Safety: getuid has no preconditions.
            self.keep_screen_withdrawal(crate::consent::Withdrawal::system(unsafe { libc::getuid() }));
            // #EDE-327 (review): how a service was started, from the
            // person's user manager (a headless or nested one asks none).
            // Safety: getuid has no preconditions.
            let uid = unsafe { libc::getuid() };
            let access = crate::user_manager::Access::System { uid };
            self.ipc.consent.manager = Some(access.clone());
            // #EDE-327 (N1): follows the CLI daemon's unit files from now on.
            if let Some(home) = crate::user_manager::home_of(uid).map(PathBuf::from) {
                let runtime_dir = runtime_dir.to_path_buf();
                let facts_access = access.clone();
                let feed_access = access.clone();
                let loaded_access = access;
                self.ipc.consent.unit_watch = Some(crate::unit_watch::Watch::start(crate::unit_watch::Config {
                    home,
                    hint: Some(runtime_dir.join(crate::unit_watch::HINT)),
                    runtime_dir,
                    facts: std::sync::Arc::new(move || crate::user_manager::facts(&facts_access, crate::signed::CLI_UNIT)),
                    loaded: std::sync::Arc::new(move || crate::user_manager::units_loaded(&loaded_access)),
                    any_dirs: None,
                    feed: Some(std::sync::Arc::new(move || crate::user_manager::Feed::open(&feed_access, crate::signed::CLI_UNIT))),
                }));
            }
        }
        if let Some(fd) = CONTROL_FD.lock().unwrap_or_else(|p| p.into_inner()).take() {
            if !self.ipc_insert_root_channel(UnixStream::from(fd)) {
                tracing::warn!("--control-fd: the connection could not be served");
            }
        }

        listener.set_nonblocking(true)?;
        self.loop_handle
            .insert_source(Generic::new(listener, Interest::READ, Mode::Level), |_, listener, state| {
                while let Ok((stream, _)) = listener.accept() {
                    state.ipc_insert(stream);
                }
                Ok(PostAction::Continue)
            })
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        Ok(socket)
    }

    /// Serves one connection (the socket's, or a test's socketpair); its
    /// peer is taken now (#EDE-172).
    pub fn ipc_insert(&mut self, stream: UnixStream) {
        let peer = crate::peer::Peer::of_socket(std::os::fd::AsFd::as_fd(&stream));
        if let Some(id) = self.ipc_insert_holding(stream, None) {
            // A headless test's connection from its `shell_stand_in`
            // process while it is set: the shell's ([`Ede::ipc_is_shell`]).
            if self.shell_stand_in.is_some() && peer.as_ref().map(|p| p.pid) == self.shell_stand_in {
                self.ipc.shell_conns.insert(id);
            }
            if let Some(c) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
                c.peer = peer;
            }
        }
    }

    /// The peers of the live socket connections: pid and executable.
    pub fn ipc_peers(&self) -> Vec<(u32, Option<PathBuf>)> {
        self.ipc.clients.iter().filter(|c| !c.dead).filter_map(|c| c.peer.as_ref()).map(|p| (p.pid, p.exe_path())).collect()
    }

    /// #EDE-172: serves a connection that holds the grant `token` from the
    /// start (a channel): its hello names no token. `false` = no such grant,
    /// or the connection could not be served.
    pub fn ipc_insert_channel(&mut self, stream: UnixStream, token: &Token) -> bool {
        self.ipc_insert_channel_id(stream, token).is_some()
    }

    /// [`Ede::ipc_insert_channel`], with the new connection's id.
    fn ipc_insert_channel_id(&mut self, stream: UnixStream, token: &Token) -> Option<u64> {
        self.ipc.grant(token)?;
        self.ipc_insert_holding(stream, Some(token.clone()))
    }

    /// #EDE-316: connection `id` is the shell the compositor started
    /// itself: the channel of its `exponential-shell` helper (the
    /// supervisor), or one opened on that channel's own grant (the shell
    /// the supervisor runs). Known by connection, never by a session name:
    /// a consented `exponential-ctl` or a `control.toml` binary holds the
    /// root grant too, and is not the person's shell. (A headless test's
    /// connection made while its `shell_stand_in` is set counts too.)
    pub(crate) fn ipc_is_shell(&self, id: u64) -> bool {
        self.ipc.shell_conns.contains(&id) || self.helpers.running.iter().any(|r| r.spec.name == crate::peer::SHELL && r.spec.channel == Some(crate::helpers::Channel::Root) && r.child.is_some() && r.conn == Some(id))
    }

    /// #EDE-375 (i): `id` is the SHELL helper's own channel (its
    /// supervisor's, root's) while that helper runs.
    fn ipc_is_shell_supervisor(&self, id: u64) -> bool {
        self.helpers.running.iter().any(|r| r.spec.name == crate::helpers::SHELL && r.spec.channel == Some(crate::helpers::Channel::Root) && r.child.is_some() && r.conn == Some(id))
    }

    /// #EDE-375 (i): `id` is the channel the compositor started the
    /// Exponential app with, while its spawn record lives
    /// ([`crate::helpers::Helpers::app_process`]): the mark dies in the step
    /// that reaps the child. Only that connection: not one opened from it,
    /// not a grant minted on it.
    fn ipc_is_app_channel(&self, id: u64) -> bool {
        self.helpers.app_process().is_some() && self.helpers.running.iter().any(|r| r.spec.name == crate::helpers::APP && r.child.is_some() && r.conn == Some(id))
    }

    /// Tests: the pairs made so far ([`Ede::holder_pair`]).
    #[doc(hidden)]
    pub fn holder_generation(&self) -> u64 {
        self.ipc.holder.generation
    }

    /// Tests: the newest connection registered as the holder, as the app's
    /// marked channel's `holder_register` does.
    #[cfg(feature = "testing")]
    #[doc(hidden)]
    pub fn register_newest_as_holder(&mut self) {
        self.ipc.holder.registered = self.ipc.clients.iter().map(|c| c.id).max();
    }

    /// Tests: `kernel.yama.ptrace_scope` as `scope`, not read.
    #[cfg(feature = "testing")]
    #[doc(hidden)]
    pub fn set_ptrace_scope(&mut self, scope: u32) {
        self.ipc.holder.ptrace_scope = Some(scope);
    }

    /// `kernel.yama.ptrace_scope` (a test's value, else read now where the
    /// Mute check reads it, [`crate::consent::Gate::ptrace_scope_file`];
    /// none = 0).
    #[cfg(feature = "testing")]
    fn holder_ptrace_scope(&self) -> u32 {
        self.ipc.holder.ptrace_scope.unwrap_or_else(|| crate::signed::ptrace_scope(self.ipc.consent.ptrace_scope_file()))
    }

    /// `kernel.yama.ptrace_scope`, read now (none = 0).
    #[cfg(not(feature = "testing"))]
    fn holder_ptrace_scope(&self) -> u32 {
        crate::signed::ptrace_scope(self.ipc.consent.ptrace_scope_file())
    }

    /// #EDE-375 (i) ([`Request::HolderRegister`]): the app channel `id`
    /// becomes the login's holder, once while it lives; the shell's marked
    /// channel hears [`events::HOLDER_READY`].
    fn holder_register(&mut self, id: u64) -> Result<(), Failure> {
        if !self.ipc_is_app_channel(id) {
            return Err(fail(ErrorCode::Forbidden, "only the channel the compositor started the Exponential app with registers the holder"));
        }
        let scope = self.holder_ptrace_scope();
        if scope < 1 {
            return Err(fail(ErrorCode::Forbidden, &format!("kernel.yama.ptrace_scope is {scope}: any program of the person's may attach to the app, so it gets no pair")));
        }
        if self.ipc.holder.registered.is_some() {
            return Err(fail(ErrorCode::Conflict, "a holder is registered already"));
        }
        self.ipc.holder.registered = Some(id);
        tracing::info!(conn = id, "the Exponential app registered as the holder");
        if let Some((shell, _)) = self.ipc.holder.shell {
            self.holder_event(shell, events::HOLDER_READY, serde_json::Value::Null, None);
        }
        Ok(())
    }

    /// #EDE-375 (i) ([`Request::HolderPair`]): a new pair between the
    /// shell's marked channel `id` and the registered app: the app's end
    /// goes to it as [`events::HOLDER_PEER`], the shell's is answered.
    /// Both made close-on-exec; the compositor keeps no copy.
    fn holder_pair(&mut self, id: u64) -> Result<(u64, OwnedFd), Failure> {
        let marked = self.ipc.holder.shell.is_some_and(|(shell, supervisor)| shell == id && self.ipc_is_shell_supervisor(supervisor));
        if !marked {
            return Err(fail(ErrorCode::Forbidden, "only the channel the shell's supervisor opened for this start pairs with the holder"));
        }
        // Asked on every pair, not only at the registration: Yama lowered
        // since, or the app reaped before its connection dropped, ends the
        // registration (the shell names the cause).
        let scope = self.holder_ptrace_scope();
        if scope < 1 {
            self.ipc.holder.registered = None;
            return Err(fail(ErrorCode::Unavailable, &format!("kernel.yama.ptrace_scope is {scope}: the Exponential app gets no pair")));
        }
        if self.ipc.holder.registered.is_some_and(|app| !self.ipc_is_app_channel(app)) {
            tracing::info!("the registered holder is no longer the app the compositor started");
            self.ipc.holder.registered = None;
        }
        let Some(app) = self.ipc.holder.registered else {
            return Err(fail(ErrorCode::NotFound, "no holder is registered (holder.ready says when)"));
        };
        if self.ipc.holder.paired_at.is_some_and(|at| at.elapsed() < PAIR_EVERY) {
            return Err(fail(ErrorCode::Conflict, "paired a moment ago: ask again"));
        }
        // std's pair is SOCK_CLOEXEC on both ends.
        let (shell_end, app_end) = UnixStream::pair().map_err(|e| fail(ErrorCode::Internal, &e.to_string()))?;
        self.ipc.holder.generation += 1;
        let generation = self.ipc.holder.generation;
        self.ipc.holder.paired_at = Some(std::time::Instant::now());
        if !self.holder_event(app, events::HOLDER_PEER, serde_json::json!({ "generation": generation }), Some(OwnedFd::from(app_end))) {
            self.ipc.holder.registered = None;
            return Err(fail(ErrorCode::NotFound, "the holder went"));
        }
        tracing::info!(generation, "the shell and the holder were paired");
        Ok((generation, OwnedFd::from(shell_end)))
    }

    /// `kind` (with `fd`) to connection `id` alone, subscribed or not.
    fn holder_event(&mut self, id: u64, kind: &str, data: serde_json::Value, fd: Option<OwnedFd>) -> bool {
        let envelope = Envelope::new(&format!("ev-{}", self.ipc.next_event_id()), kind, now_ms(), EVENT_SOURCE, None, data);
        self.ipc_send_with(id, &Message::Event { event: envelope }, None, fd)
    }

    /// Tests: the newest connection speaks as the computer-use principal
    /// (the app the person allowed), as the consent gate's yes makes it.
    #[cfg(feature = "testing")]
    #[doc(hidden)]
    pub fn newest_conn_as_computer_use(&mut self) {
        if let Some(c) = self.ipc.clients.iter_mut().max_by_key(|c| c.id) {
            c.principal = Principal::ComputerUse;
            // Its process holds computer use (the harness is no examined app).
            if let Some((pid, start)) = c.peer.as_ref().map(|p| (p.pid, p.start)) {
                self.screen_run.held_for_tests.insert((pid, start));
            }
        }
    }

    /// Tests: the newest connection's id.
    #[doc(hidden)]
    pub fn newest_conn_id(&self) -> u64 {
        self.ipc.clients.iter().map(|c| c.id).max().unwrap_or_default()
    }

    /// #EDE-322 (PR C, review): `kind` with `data` to the shell's own
    /// subscribed connections alone ([`Ede::ipc_is_shell`]).
    pub fn emit_to_shell(&mut self, kind: &str, data: serde_json::Value) {
        let ids: Vec<u64> = self.ipc.clients.iter().filter(|c| c.subscribed && !c.dead).map(|c| c.id).filter(|id| self.ipc_is_shell(*id)).collect();
        if ids.is_empty() {
            return;
        }
        let envelope = Envelope::new(&format!("ev-{}", self.ipc.next_event_id()), kind, now_ms(), EVENT_SOURCE, None, data);
        let message = Message::Event { event: envelope };
        for id in ids {
            self.ipc_send(id, &message, None);
        }
    }

    /// #EDE-172 (`--control-fd`, a test's channel): a connection holding
    /// the root grant from the start.
    pub fn ipc_insert_root_channel(&mut self, stream: UnixStream) -> bool {
        let root = self.ipc.root_grant().token;
        self.ipc_insert_channel(stream, &root)
    }

    fn ipc_insert_holding(&mut self, stream: UnixStream, held: Option<Token>) -> Option<u64> {
        if stream.set_nonblocking(true).is_err() {
            return None;
        }
        let Ok(reader) = stream.try_clone() else { return None };
        let id = self.ipc.next_client;
        self.ipc.next_client += 1;
        let scope = held.as_ref().and_then(|t| self.ipc.grant(t)).map(Scope::of);
        self.ipc.clients.push(Conn { id, writer: stream, channel: held.is_some(), pending_fd: None, anonymous: false, peer: None, principal: Principal::Root, inbuf: Vec::new(), queued: Default::default(), busy: None, token: held, scope, subscribed: false, dead: false, out: Default::default(), out_at: 0, flushing: false });
        let inserted = self.loop_handle.insert_source(Generic::new(reader, Interest::READ, Mode::Level), move |_, reader, state| {
            let mut buf = [0u8; 65536];
            let mut r: &UnixStream = reader;
            let n = match r.read(&mut buf) {
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => return Ok(PostAction::Continue),
                Ok(0) | Err(_) => 0,
                Ok(n) => n,
            };
            if n == 0 || !state.ipc_received(id, &buf[..n]) {
                state.ipc_dropped(id);
                return Ok(PostAction::Remove);
            }
            Ok(PostAction::Continue)
        });
        if inserted.is_err() {
            self.ipc.clients.retain(|c| c.id != id);
            return None;
        }
        Some(id)
    }

    /// #EXP-2804 (reader): ends session `session`'s per-run grants, and
    /// in this call, before any other event, every live connection holding
    /// one of them (a channel or a connection that said hello with one)
    /// lets go: what it pressed is up, its hold is over, then it is killed.
    /// A Stop must not leave a key down until the next dispatch. How many
    /// run grants ended.
    pub(crate) fn end_run_grants_now(&mut self, session: &SessionId) -> usize {
        let (roots, tokens) = self.ipc.run_lineage_of(session);
        if tokens.is_empty() {
            return 0;
        }
        let conns: Vec<(u64, Scope)> = self.ipc.clients.iter().filter(|c| !c.dead && c.token.as_ref().is_some_and(|t| tokens.contains(t))).map(|c| (c.id, c.scope.clone().unwrap_or(Scope::Person))).collect();
        for (id, scope) in &conns {
            if let Some(desk) = self.desk_of_scope(scope) {
                self.release_driven(desk, *id);
                self.release_input(desk, *id);
            }
        }
        self.ipc.end_grants(&tokens);
        for c in self.ipc.clients.iter_mut().filter(|c| conns.iter().any(|(id, _)| *id == c.id)) {
            c.kill();
        }
        roots
    }

    /// A connection went; its hold and what it pressed go with it, the
    /// shell's last one starts the recovery clock.
    fn ipc_dropped(&mut self, id: u64) {
        let was_shell = self.ipc.shell_subscribed();
        // #EDE-126: the scope its hello gave it, read before it goes and
        // never from its grant: a foreground run revokes its grant before
        // its hold connection drops, and the hold must still end here.
        let scope = self.ipc.clients.iter().find(|c| c.id == id).and_then(|c| c.scope.clone()).unwrap_or(Scope::Person);
        let held = self.ipc.clients.iter().find(|c| c.id == id && c.channel).and_then(|c| c.token.clone());
        self.ipc.clients.retain(|c| c.id != id);
        self.ipc.shell_conns.remove(&id);
        // #EDE-375 (i): a registration and a marked shell channel end with
        // their connection (the pair's ends are the processes' own).
        if self.ipc.holder.registered == Some(id) {
            self.ipc.holder.registered = None;
        }
        if self.ipc.holder.shell.is_some_and(|(shell, supervisor)| shell == id || supervisor == id) {
            self.ipc.holder.shell = None;
        }
        self.screen_run_conn_dropped(id);
        // #EDE-172: a bound grant lives on its connections; with the last
        // one it ends, and what was opened on it with it.
        if let Some(token) = held.filter(|t| self.ipc.is_bound(t)) {
            if !self.ipc.clients.iter().any(|c| !c.dead && c.token.as_ref() == Some(&token)) {
                let lineage = self.ipc.lineage(&token);
                self.ipc.end_grants(&lineage);
            }
        }
        self.ipc.shortcuts.drop_client(id);
        self.consent_asker_gone(id);
        // Its pick has no one to answer: the person's screen is theirs again.
        if self.screen_pick.as_ref().is_some_and(|p| p.conn == id) {
            self.pick_cancel();
        }
        if let Some(desk) = self.desk_of_scope(&scope) {
            self.release_driven(desk, id);
            self.release_input(desk, id);
            self.clipboard_end_transient(desk, id);
        }
        if was_shell && !self.ipc.shell_subscribed() {
            self.shell_left();
        }
    }

    /// `false` = drop the connection.
    fn ipc_received(&mut self, id: u64, bytes: &[u8]) -> bool {
        {
            let Some(conn) = self.ipc.clients.iter_mut().find(|c| c.id == id) else { return false };
            conn.inbuf.extend_from_slice(bytes);
            match take_frames(&mut conn.inbuf) {
                Ok(f) => conn.queued.extend(f),
                Err(()) => return false,
            }
        }
        self.ipc_serve(id)
    }

    /// Serves the queued frames until one defers its reply or the socket
    /// is behind on the last one. `false` = drop the connection.
    fn ipc_serve(&mut self, id: u64) -> bool {
        loop {
            let frame = {
                let Some(conn) = self.ipc.clients.iter_mut().find(|c| c.id == id) else { return false };
                if conn.busy.is_some() || !conn.out.is_empty() {
                    break;
                }
                match conn.queued.pop_front() {
                    Some(frame) => frame,
                    None => break,
                }
            };
            let (call_id, outcome) = match serde_json::from_slice::<Call>(&frame) {
                // #EXP-1514: a compositor that makes no spaces reads the op as
                // an older one does (it cannot parse it): its hello does
                // not say `space-readiness`.
                Ok(Call { request: Request::SpaceReadiness, .. }) if !self.says_space_readiness() => (0, Err(fail(ErrorCode::Invalid, "unknown variant `space_readiness`"))),
                Ok(call) => {
                    // Busy before the call runs (#EDE-74): a deferred read
                    // that finishes inside it (the selection's owner is
                    // gone) answers through `ipc_reply_later` all the same.
                    if let Some(conn) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
                        conn.busy = Some(call.id);
                    }
                    (call.id, self.ipc_call(id, call.id, call.request))
                }
                Err(e) => (0, Err(fail(ErrorCode::Invalid, &e.to_string()))),
            };
            let (message, extra) = match outcome {
                Ok(None) => continue,
                Ok(Some((result, extra))) => (Message::Reply { id: call_id, result }, extra),
                Err(error) => (Message::Error { id: call_id, error }, None),
            };
            // #EDE-172: an `open_channel` reply's descriptor goes with it.
            let mut fd = None;
            if let Some(conn) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
                conn.busy = None;
                fd = conn.pending_fd.take().filter(|_| matches!(message, Message::Reply { .. }));
            }
            if !self.ipc_send_with(id, &message, extra, fd) {
                return false;
            }
        }
        self.ipc.clients.iter().any(|c| c.id == id && !c.dead)
    }

    /// The reply to a call [`Ede::ipc_call`] deferred; the connection's
    /// next calls are served after it.
    pub(crate) fn ipc_reply_later(&mut self, id: u64, call_id: u64, outcome: Result<serde_json::Value, Failure>) {
        self.ipc_reply_later_with(id, call_id, outcome.map(|result| (result, None)));
    }

    /// [`Self::ipc_reply_later`] with a capture's pixels (#EDE-162: a
    /// space's capture that waited its turn).
    pub(crate) fn ipc_reply_later_with(&mut self, id: u64, call_id: u64, outcome: Result<(serde_json::Value, Option<Vec<u8>>), Failure>) {
        let Some(conn) = self.ipc.clients.iter_mut().find(|c| c.id == id) else { return };
        if conn.busy != Some(call_id) {
            return;
        }
        conn.busy = None;
        let (message, extra) = match outcome {
            Ok((result, extra)) => (Message::Reply { id: call_id, result }, extra),
            Err(error) => (Message::Error { id: call_id, error }, None),
        };
        if !self.ipc_send(id, &message, extra) || !self.ipc_serve(id) {
            if let Some(conn) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
                conn.kill();
            }
        }
    }

    /// Queues `message` (and a capture's pixels) and writes what the socket
    /// takes now; the rest goes out as it drains. `false` = the connection
    /// is gone (or was dropped: [`OUT_MAX`]).
    pub(crate) fn ipc_send(&mut self, id: u64, message: &Message, extra: Option<Vec<u8>>) -> bool {
        self.ipc_send_with(id, message, extra, None)
    }

    /// [`Self::ipc_send`] with `fd` on the message's first byte (#EDE-172).
    fn ipc_send_with(&mut self, id: u64, message: &Message, extra: Option<Vec<u8>>, mut fd: Option<OwnedFd>) -> bool {
        let Some(conn) = self.ipc.clients.iter_mut().find(|c| c.id == id && !c.dead) else { return false };
        let json = serde_json::to_vec(message).expect("messages serialize");
        if conn.out.len() >= OUT_MAX || json.len() > MAX_FRAME || extra.as_ref().is_some_and(|b| b.len() > MAX_FRAME) {
            conn.kill();
            return false;
        }
        for bytes in std::iter::once(json).chain(extra) {
            conn.out.push_back(Out { bytes: (bytes.len() as u32).to_le_bytes().to_vec(), fd: fd.take() });
            if !bytes.is_empty() {
                conn.out.push_back(Out { bytes, fd: None });
            }
        }
        match conn.write_out() {
            Ok(true) => return true,
            Ok(false) if conn.flushing => return true,
            Ok(false) => {}
            Err(_) => {
                conn.kill();
                return false;
            }
        }
        let writable = conn.writer.try_clone().map_err(|_| ()).and_then(|writer| {
            self.loop_handle.insert_source(Generic::new(writer, Interest::WRITE, Mode::Level), move |_, _, state| Ok(state.ipc_writable(id))).map_err(|_| ())
        });
        match writable {
            Ok(_) => conn.flushing = true,
            Err(()) => conn.kill(),
        }
        writable.is_ok()
    }

    /// The socket takes more: the queue goes on, and once it is empty the
    /// calls that waited behind it are served.
    fn ipc_writable(&mut self, id: u64) -> PostAction {
        let Some(conn) = self.ipc.clients.iter_mut().find(|c| c.id == id && !c.dead) else { return PostAction::Remove };
        match conn.write_out() {
            Ok(false) => return PostAction::Continue,
            Ok(true) => conn.flushing = false,
            Err(_) => {
                conn.kill();
                return PostAction::Remove;
            }
        }
        if !self.ipc_serve(id) {
            if let Some(conn) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
                conn.kill();
            }
        }
        PostAction::Remove
    }

    /// Sends an event to every subscribed connection whose grant is still
    /// valid.
    /// #EXP-2804: a computer-use grant without its run's yes hears only
    /// events of its own session's spaces.
    fn screen_run_hears(&self, grant: &Grant, data: &serde_json::Value) -> bool {
        if !self.ipc.cu_minted(&grant.token) || self.screen_run_allows(&grant.session_id, grant.run_id.as_ref()) {
            return true;
        }
        data.get("space").and_then(serde_json::Value::as_str).is_some_and(|space| self.spaces.iter().any(|s| s.id.as_str() == space && s.owner == grant.session_id))
    }

    pub fn emit(&mut self, kind: &str, data: serde_json::Value) {
        if !self.ipc.clients.iter().any(|c| c.subscribed) {
            return;
        }
        let now = now_ms();
        let ids: Vec<u64> = self
            .ipc
            .clients
            .iter()
            .filter(|c| c.subscribed && !c.dead)
            .filter(|c| c.token.as_ref().and_then(|t| self.ipc.grant(t)).is_some_and(|g| g.expires_at.is_none_or(|e| now < e) && self.screen_run_hears(g, &data)))
            .map(|c| c.id)
            .collect();
        let envelope = Envelope::new(&format!("ev-{}", self.ipc.next_event_id()), kind, now_ms(), EVENT_SOURCE, None, data);
        let message = Message::Event { event: envelope };
        for id in ids {
            self.ipc_send(id, &message, None);
        }
    }

    /// #EDE-315: [`Ede::emit`] to the subscribers that hold `system` as
    /// root (the shell): never computer use, a space's connection or a
    /// narrower grant. The clipboard manager's `clipboard.changed`.
    pub fn emit_system(&mut self, kind: &str, data: serde_json::Value) {
        let now = now_ms();
        let ids: Vec<u64> = self
            .ipc
            .clients
            .iter()
            .filter(|c| c.subscribed && !c.dead && c.principal == Principal::Root && !matches!(c.scope, Some(Scope::Space(_))))
            .filter(|c| c.token.as_ref().and_then(|t| self.ipc.grant(t)).is_some_and(|g| g.admits(Capability::System, now)))
            .map(|c| c.id)
            .collect();
        if ids.is_empty() {
            return;
        }
        let envelope = Envelope::new(&format!("ev-{}", self.ipc.next_event_id()), kind, now, EVENT_SOURCE, None, data);
        let message = Message::Event { event: envelope };
        for id in ids {
            self.ipc_send(id, &message, None);
        }
    }

    /// `Ok(None)` = the reply comes later ([`Ede::ipc_reply_later`]).
    fn ipc_call(&mut self, id: u64, call_id: u64, request: Request) -> Result<Option<(serde_json::Value, Option<Vec<u8>>)>, Failure> {
        let now = now_ms();
        let token = self.ipc.clients.iter().find(|c| c.id == id).and_then(|c| c.token.clone());
        let channel = self.ipc.clients.iter().any(|c| c.id == id && c.channel);
        let anonymous = self.ipc.clients.iter().any(|c| c.id == id && c.anonymous);
        if let Request::Hello { version, token: named, runs_on } = &request {
            if *version != PROTOCOL_VERSION {
                return Err(fail(ErrorCode::Invalid, &format!("this compositor speaks ede-protocol v{PROTOCOL_VERSION}")));
            }
            // #EDE-172: a channel holds its grant already and names no
            // other; a bound grant is never taken by its token.
            let held = match (named, channel) {
                (None, true) => token.clone(),
                (Some(_), true) => return Err(fail(ErrorCode::Forbidden, "this connection holds its grant: say hello without a token")),
                // A hello without a token on the socket: anonymous (P2).
                (None, false) if token.is_some() => return Err(fail(ErrorCode::Forbidden, "this connection said hello with a token")),
                (None, false) => return Ok(Some((self.ipc_anonymous_hello(id), None))),
                (Some(_), false) if anonymous => return Err(fail(ErrorCode::Forbidden, "an anonymous connection stays anonymous: connect again with a token")),
                (Some(named), false) if self.ipc.is_bound(named) => return Err(fail(ErrorCode::Unauthorized, "a bound grant is held by its connections, never by its token")),
                (Some(named), false) => Some(named.clone()),
            };
            let grant = held.and_then(|t| self.ipc.grant(&t).cloned()).filter(|g| g.expires_at.is_none_or(|e| now < e));
            let Some(grant) = grant else { return Err(fail(ErrorCode::Unauthorized, "unknown or expired token")) };
            // #EDE-172 (P5'): the root token, presented on a socket
            // connection, goes through the gate: by who presents it.
            let principal = if named.is_some() && !channel && grant.session_id.as_str() == ROOT_SESSION && self.ipc.consent.on {
                if let Some((pid, start, uid)) = self.ipc.clients.iter().find(|c| c.id == id).and_then(|c| c.peer.as_ref()).map(|p| (p.pid, p.start, p.uid)) {
                    // #EDE-327 (M5): on its defaults, then bound to the server
                    // and account it reports.
                    // A hello that says nothing (the daemon's first, from
                    // before it knows its account) is refused without a
                    // class: no Settings row, no notification; its next
                    // hello says it.
                    match runs_on.as_ref() {
                        None => self.ipc.consent.unstated(pid, start),
                        Some(said) => {
                            let said = crate::consent::runs_on_defaults(Some(said), crate::user_manager::home_of(uid).as_deref())
                                .map_err(|why| crate::signed::CliRefused::new(crate::signed::Refusal::NotDefaults, why))
                                .and_then(|()| crate::grants::bound(said));
                            self.ipc.consent.stated(pid, start, said);
                        }
                    }
                }
                match self.ipc_gate(id, call_id, None)? {
                    Some(principal) => principal,
                    None => return Ok(None),
                }
            } else {
                Principal::Root
            };
            return self.ipc_bind_hello(id, grant, principal, named.is_some()).map(|hello| Some((hello, None)));
        }
        // #EDE-172: an anonymous connection holds nothing: the allowlist.
        if anonymous {
            return match request {
                Request::ListOutputs => Ok(Some((serde_json::to_value(self.output_infos()).unwrap(), None))),
                Request::SpaceReadiness => Ok(Some((serde_json::to_value(self.space_readiness_reply()).unwrap(), None))),
                // #459: the hearing app holds no grant (M6): by its peer.
                Request::VoiceListening { listening } => self.ipc_voice_listening(id, listening).map(|v| Some((v, None))),
                other => {
                    debug_assert!(!other.anonymous(), "{other:?} is on the allowlist and has no arm here");
                    Err(fail(ErrorCode::Forbidden, "an anonymous connection asks only list_outputs, space_readiness and voice_listening"))
                }
            };
        }
        let Some(grant) = token.and_then(|t| self.ipc.grant(&t).cloned()) else {
            return Err(fail(ErrorCode::Unauthorized, "say hello with a valid token first"));
        };
        if grant.expires_at.is_some_and(|e| now >= e) {
            return Err(fail(ErrorCode::Unauthorized, "the grant expired"));
        }
        // #459 (reader): Mute only restricts, so it comes before any
        // recheck: a refused Mute is the one failure not wanted. A space's
        // connection never says it.
        if let Request::VoiceListening { listening: false } = request {
            if matches!(self.ipc.clients.iter().find(|c| c.id == id).and_then(|c| c.scope.clone()), Some(Scope::Space(_))) {
                return Err(fail(ErrorCode::Forbidden, "not an op of an agent space"));
            }
            return self.ipc_voice_listening(id, false).map(|v| Some((v, None)));
        }
        // #EDE-172 (P5'): the person's yes to the app is computer use, not
        // the shell's power.
        let principal = self.ipc.clients.iter().find(|c| c.id == id).map_or(Principal::Root, |c| c.principal);
        if principal == Principal::ComputerUse {
            self.ipc_computer_use(&request)?;
            // #EDE-327 (review V5): a process trusted without a question is
            // checked again at every call it makes (one `smaps` read).
            self.computer_use_recheck(id)?;
        } else if let Some(maker) = self.ipc.cu_makers.get(&grant.token).copied() {
            // And at every use of a grant it made, by whoever presents it.
            self.computer_use_recheck_process(maker)?;
        }
        // #EDE-126: a space connection never reaches the arms below.
        let (desk, request) = if let Some(Scope::Space(session)) = self.ipc.clients.iter().find(|c| c.id == id).and_then(|c| c.scope.clone()) {
            match self.space_scope_call(&session, &grant, now, request, crate::spaces::scope::Caller { conn: id, call: call_id })? {
                Scoped::Reply(reply) => return Ok(reply),
                // #EDE-125: the few ops whose arm below takes any desk.
                Scoped::Through(desk, request) => {
                    debug_assert!(matches!(request, Request::Input { bindings: false, .. } | Request::PointerPosition | Request::ClipboardSerial | Request::ClipboardSet { .. } | Request::ClipboardTaken { .. } | Request::ClipboardSnapshot | Request::ClipboardText));
                    (desk, request)
                }
            }
        } else {
            if let Some(cap) = request.capability() {
                if !grant.admits(cap, now) {
                    return Err(fail(ErrorCode::Forbidden, &format!("needs the {} capability", cap.as_str())));
                }
            }
            (self.desk_of_conn(id), request)
        };
        // #EXP-2804 (review 3a): on the person's desk, computer use's
        // control (input, the hold, the clipboard, focus and the window
        // ops) exists only through a per-run grant of a session the person
        // allowed; its own root connection controls nothing there.
        if desk == crate::desk::DeskId::PERSON && controls_the_desk(&request) {
            if principal == Principal::ComputerUse {
                return Err(fail(ErrorCode::Forbidden, "computer use controls the person's desk only through a registered run (confirm_screen_run)"));
            }
            if self.ipc.cu_minted(&grant.token) {
                if !self.screen_run_allows(&grant.session_id, grant.run_id.as_ref()) {
                    return Err(fail(ErrorCode::Forbidden, "this run is not registered for the person's screen (confirm_screen_run)"));
                }
            }
        }
        let json = |v: serde_json::Value| Ok(Some((v, None)));
        match request {
            Request::Hello { .. } => unreachable!(),
            Request::ListWindows => {
                let mut windows = self.window_infos();
                // #EXP-2804: a title is content (the document, the mail's
                // subject): computer use reads the person's only for a run
                // they allowed (a space's own list keeps its titles).
                // The principal's own root connection keeps them: screen
                // memory's excluded apps are told by their app ids.
                if self.ipc.cu_minted(&grant.token) && !self.screen_run_allows(&grant.session_id, grant.run_id.as_ref()) {
                    for w in windows.iter_mut() {
                        w.title = None;
                        w.app_id = None;
                    }
                }
                json(serde_json::to_value(windows).unwrap())
            }
            Request::ListOutputs => json(serde_json::to_value(self.output_infos()).unwrap()),
            Request::Subscribe => {
                if let Some(c) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
                    c.subscribed = true;
                }
                if grant.session_id.as_str() == ROOT_SESSION {
                    self.shell_arrived();
                }
                json(serde_json::Value::Null)
            }
            Request::FocusWindow { window } => {
                let w = self.any_window_by_id(&window)?;
                if self.is_locked() {
                    return Err(fail(ErrorCode::Forbidden, "the session is locked"));
                }
                // A minimized window comes back first; a parked one brings
                // its workspace along (the taskbar).
                self.restore_window(&w);
                let ws = crate::state::window_state(&w).workspace;
                if ws != self.active_workspace() {
                    self.switch_workspace(ws);
                }
                self.focus(desk, Some(w));
                json(serde_json::Value::Null)
            }
            Request::CloseWindow { window } => {
                // Parked and minimized windows close from the taskbar too.
                let w = self.any_window_by_id(&window)?;
                self.close_window(&w);
                json(serde_json::Value::Null)
            }
            Request::MinimizeWindow { window } => {
                let w = self.any_window_by_id(&window)?;
                if self.is_locked() {
                    return Err(fail(ErrorCode::Forbidden, "the session is locked"));
                }
                self.minimize_window(&w);
                json(serde_json::Value::Null)
            }
            Request::ToggleDesktop => {
                if self.is_locked() {
                    return Err(fail(ErrorCode::Forbidden, "the session is locked"));
                }
                self.toggle_desktop();
                json(serde_json::Value::Null)
            }
            Request::WindowAction { window, action } => {
                let w = self.any_window_by_id(&window)?;
                if self.is_locked() {
                    return Err(fail(ErrorCode::Forbidden, "the session is locked"));
                }
                self.window_action(&w, action);
                json(serde_json::Value::Null)
            }
            Request::ListKeyboardLayouts => json(serde_json::to_value(self.keyboard_layouts()).unwrap()),
            Request::SetKeyboardLayout { index } => {
                if self.is_locked() {
                    return Err(fail(ErrorCode::Forbidden, "the session is locked"));
                }
                match self.set_keyboard_layout(index) {
                    Some(now) => json(serde_json::to_value(now).unwrap()),
                    None => return Err(fail(ErrorCode::NotFound, "no such keyboard layout")),
                }
            }
            Request::RestoreWindow { window } => {
                let w = self.any_window_by_id(&window)?;
                if self.is_locked() {
                    return Err(fail(ErrorCode::Forbidden, "the session is locked"));
                }
                if self.restore_window(&w) {
                    let ws = crate::state::window_state(&w).workspace;
                    if ws != self.active_workspace() {
                        self.switch_workspace(ws);
                    }
                    self.focus(desk, Some(w));
                }
                json(serde_json::Value::Null)
            }
            Request::MoveWindow { window, x, y } => {
                let w = self.window_by_id(&window)?;
                if crate::state::window_state(&w).tile.is_some() {
                    self.untile(&w, Some((x, y).into()));
                } else {
                    self.move_window(&w, (x, y).into(), false);
                }
                json(serde_json::Value::Null)
            }
            // #EXP-2804: a computer-use grant sees the person's screen only
            // for a run they allowed; the principal's own root connection
            // (the app's screen memory) is not one.
            Request::Capture { ref target, .. }
                if matches!(target, CaptureTarget::Output { .. } | CaptureTarget::Window { .. })
                    && self.ipc.cu_minted(&grant.token)
                    && !self.screen_run_sees(&grant.session_id, grant.run_id.as_ref()) =>
            {
                Err(fail(ErrorCode::Forbidden, "this run is not registered to see the person's screen (confirm_screen_run)"))
            }
            Request::Capture { target, since } => {
                // An output's pixels change only with a presented frame; a
                // window capture is always drawn (a parked window's commits
                // are never presented, #EDE-100).
                if since == Some(self.frame_serial) && matches!(target, CaptureTarget::Output { .. }) {
                    let info = CaptureInfo { width: 0, height: 0, stride: 0, format: "argb8888".into(), serial: self.frame_serial, unchanged: true, notice: None };
                    return Ok(Some((serde_json::to_value(info).unwrap(), None)));
                }
                use crate::backend::readback::{Key, Later};
                let key = match target {
                    CaptureTarget::Output { name } => {
                        if !self.desk.space.outputs().any(|o| o.name() == name) {
                            return Err(fail(ErrorCode::NotFound, "no such output"));
                        }
                        Key::Output(name)
                    }
                    // #EDE-125: any space, for `system` alone.
                    CaptureTarget::Space { .. } if !grant.admits(Capability::System, now) => return Err(fail(ErrorCode::Forbidden, "another's space needs the system capability")),
                    CaptureTarget::Space { space } => {
                        let desk = self.spaces.iter().find(|s| s.id == space && (principal == Principal::Root || (s.service.is_none() && self.ipc.cu_sessions.contains(&s.owner)))).map(|s| s.desk.id).ok_or_else(|| fail(ErrorCode::NotFound, "no such space"))?;
                        return self.space_capture(desk, since, crate::spaces::scope::Caller { conn: id, call: call_id }, false);
                    }
                    CaptureTarget::Window { window } => {
                        // A parked or minimized window still has its last
                        // frame (the taskbar's hover preview).
                        let w = self.any_window_by_id(&window)?;
                        if !self.may_capture(&w) {
                            return Err(fail(ErrorCode::Forbidden, "a protected window is never captured"));
                        }
                        Key::Window(window)
                    }
                };
                // #PERF-24: on the backend's GLES renderer the loop never
                // waits for the GPU: answered when the readback is done.
                if self.capture_gles.is_some() {
                    if let Later::Waiting = self.capture_later(key.clone(), crate::spaces::scope::Caller { conn: id, call: call_id })? {
                        return Ok(None);
                    }
                }
                Ok(Some(self.capture_now(&key)?))
            }
            Request::PickRegion { mode } => {
                // The person's own hand: never an agent's grant (a run's),
                // computer use ([`Ede::ipc_computer_use`]) or a space.
                if grant.run_id.is_some() || self.ipc.cu_minted(&grant.token) || desk != DeskId::PERSON {
                    return Err(fail(ErrorCode::Forbidden, "only the person picks a part of their screen"));
                }
                self.pick_region_start(id, call_id, mode)?;
                Ok(None)
            }
            Request::Input { event, bindings, person } => {
                // #EXP-2567: as the person's own input (process_input_event).
                self.render_hint = true;
                self.ipc_input(id, desk, &grant, event, bindings, person, now)?;
                json(serde_json::Value::Null)
            }
            Request::PointerPosition => {
                let at = self.desk(desk).seat.get_pointer().unwrap().current_location();
                json(serde_json::to_value(PointerInfo { x: at.x, y: at.y }).unwrap())
            }
            Request::HoldInput => {
                self.hold_input(desk, id);
                json(serde_json::Value::Null)
            }
            Request::ReleaseInput => {
                self.release_input(desk, id);
                json(serde_json::Value::Null)
            }
            Request::ReloadConfig => {
                // #EDE-322 (read): nor through the config file (the output
                // settings it holds). Read 3: the refused reload is kept and
                // runs once no press prompt is open
                // ([`Ede::reload_when_answered`]).
                if self.sealed_prompt_kind() == Some(crate::virtual_input::Prompt::Press) {
                    self.prompts.reload_pending = true;
                    return Err(fail(ErrorCode::Conflict, "a sealed prompt is open: the config is reloaded once it ends"));
                }
                self.reload_config().map_err(|e| fail(ErrorCode::Invalid, &e))?;
                json(serde_json::Value::Null)
            }
            Request::ListWorkspaces => json(serde_json::to_value(self.workspace_infos()).unwrap()),
            Request::SwitchWorkspace { index } => {
                if index >= crate::workspaces::MAX {
                    return Err(fail(ErrorCode::Invalid, &format!("workspaces go up to {}", crate::workspaces::MAX)));
                }
                self.switch_workspace(index);
                json(serde_json::Value::Null)
            }
            Request::MoveToWorkspace { window, index } => {
                if index >= crate::workspaces::MAX {
                    return Err(fail(ErrorCode::Invalid, &format!("workspaces go up to {}", crate::workspaces::MAX)));
                }
                let w = self.any_window_by_id(&window)?;
                self.move_to_workspace(&w, index, false);
                json(serde_json::Value::Null)
            }
            Request::SetOutput { name, mode, scale, position, transform, primary } => {
                let mode = match mode {
                    Some(m) => Some(crate::config::parse_mode(&m).ok_or_else(|| fail(ErrorCode::Invalid, "mode must be WxH or WxH@R"))?),
                    None => None,
                };
                let transform = match transform {
                    Some(t) => Some(crate::config::parse_transform(&t).ok_or_else(|| fail(ErrorCode::Invalid, &format!("transform is one of {}", crate::config::TRANSFORM_NAMES.join(", "))))?),
                    None => None,
                };
                // #EDE-322 (read): no program moves the outputs under a press
                // prompt (the person's config and a hotplug still do).
                if self.sealed_prompt_kind() == Some(crate::virtual_input::Prompt::Press) {
                    return Err(fail(ErrorCode::Conflict, "a sealed prompt is open: the outputs change once it is answered"));
                }
                self.set_output(&name, &crate::outputs::OutputChange { mode, scale, position, transform, primary }).map_err(|e| fail(ErrorCode::Invalid, &e))?;
                json(serde_json::Value::Null)
            }
            Request::BindShortcuts { owner, shortcuts } => {
                let taken = |t: &crate::shortcuts::Trigger| t.syms().iter().any(|&sym| crate::input::binding(&t.mods(), sym).is_some());
                let bound = self.ipc.shortcuts.bind(id, &owner, shortcuts, taken);
                json(serde_json::to_value(bound).unwrap())
            }
            Request::UnbindShortcuts { owner } => {
                self.ipc.shortcuts.unbind(&owner);
                json(serde_json::Value::Null)
            }
            Request::ClipboardSerial => json(serde_json::to_value(ede_protocol::ClipboardSerial { serial: self.desk(desk).clipboard.serial }).unwrap()),
            Request::ClipboardSet { items, sensitive, transient } => {
                let serial = self.clipboard_set_for(desk, items, sensitive, transient.then_some(id))?;
                json(serde_json::to_value(ede_protocol::ClipboardSerial { serial }).unwrap())
            }
            Request::ClipboardTaken { serial } => json(serde_json::to_value(self.clipboard_taken(desk, serial)).unwrap()),
            Request::ClipboardSnapshot | Request::ClipboardText if self.desk_locked(desk) => Err(fail(ErrorCode::Forbidden, "the session is locked")),
            Request::ClipboardText if self.clipboard_secret(desk) => Err(fail(ErrorCode::Forbidden, "the clipboard holds a secret the person copied")),
            Request::ClipboardSnapshot => Ok(self.clipboard_read(desk, id, call_id, crate::clipboard::Want::Snapshot).map(|v| (v, None))),
            Request::ClipboardText => Ok(self.clipboard_read(desk, id, call_id, crate::clipboard::Want::Text).map(|v| (v, None))),
            // #EDE-315: the shell's clipboard manager, on any desk.
            Request::ClipboardHistory { space } => {
                let desk = self.clipboard_desk(space.as_ref())?;
                if self.desk_locked(desk) {
                    return Err(fail(ErrorCode::Forbidden, "the session is locked"));
                }
                Ok(self.clipboard_read(desk, id, call_id, crate::clipboard::Want::History).map(|v| (v, None)))
            }
            Request::ClipboardClear { space } => {
                let desk = self.clipboard_desk(space.as_ref())?;
                let serial = self.clipboard_set(desk, Vec::new(), false)?;
                json(serde_json::to_value(ede_protocol::ClipboardSerial { serial }).unwrap())
            }
            Request::Unlock => {
                let conn = self.ipc.clients.iter().find(|c| c.id == id);
                let token = conn.and_then(|c| c.token.clone()).ok_or_else(|| fail(ErrorCode::Unauthorized, "no token"))?;
                let peer = conn.and_then(|c| smithay::reexports::rustix::net::sockopt::socket_peercred(&c.writer).ok()).map(|c| c.pid.as_raw_nonzero().get() as u32);
                // #EDE-172 (P4): a lock client on its channel unlocks on that connection alone.
                self.sealed_unlock(&token, peer, Some(id)).map_err(|e| fail(ErrorCode::Forbidden, e))?;
                json(serde_json::Value::Null)
            }
            Request::Logout => {
                tracing::info!("logout requested over ede-protocol");
                self.screen_run_end_all("logout");
                self.loop_signal.stop();
                json(serde_json::Value::Null)
            }
            Request::Lock => {
                self.request_lock();
                json(serde_json::Value::Null)
            }
            Request::MintGrant { session_id, run_id, capabilities, expires_at, service } => {
                if let Some(why) = crate::spaces::scope::mint_refused(&session_id, &capabilities) {
                    return Err(fail(ErrorCode::Invalid, why));
                }
                // App-wrappers.md 17.1 (#494 B1): only the root principal
                // binds a space grant to a service; computer use never.
                if let Some(why) = self.ipc.wrapper_mint_refused(&session_id, service.as_ref().map(|s| s.key.as_str()), now) {
                    return Err(fail(ErrorCode::Forbidden, &why));
                }
                if let Some(service) = &service {
                    if principal != Principal::Root {
                        return Err(fail(ErrorCode::Forbidden, "only the root principal mints a grant bound to a service; computer use mints none"));
                    }
                    if let Some(why) = crate::spaces::service::service_grant_refused(service, &capabilities) {
                        return Err(fail(ErrorCode::Invalid, &why));
                    }
                    // One service per session: its space is that service's.
                    let other = self.ipc.services.iter().any(|(t, s)| s.key != service.key && self.ipc.grant(t).is_some_and(|g| g.session_id == session_id));
                    if other {
                        return Err(fail(ErrorCode::Forbidden, &format!("{}: this session is bound to another service", ede_protocol::WRAPPER_SPACE)));
                    }
                }
                if let Some(extra) = capabilities.iter().find(|c| !grant.capabilities.contains(c)) {
                    return Err(fail(ErrorCode::Forbidden, &format!("cannot grant {}: not held", extra.as_str())));
                }
                if let Some(limit) = grant.expires_at {
                    if expires_at.is_none_or(|e| e > limit) {
                        return Err(fail(ErrorCode::Forbidden, "cannot outlive the minting grant"));
                    }
                }
                if !principal.may_mint(&capabilities) {
                    return Err(fail(ErrorCode::Forbidden, "computer use mints {capture, input:person, ui} or [space], nothing wider"));
                }
                // #EXP-2804: the person's hands only for a run they allowed.
                if principal == Principal::ComputerUse && capabilities.contains(&Capability::InputPerson) && !self.screen_run_allows(&session_id, run_id.as_ref()) {
                    return Err(fail(ErrorCode::Forbidden, "this run is not registered for the person's screen (confirm_screen_run)"));
                }
                // #459 (voice): a run that only sees holds capture, nothing else.
                if principal == Principal::ComputerUse && self.screen_run_only_sees(&session_id, run_id.as_ref()) && capabilities != [Capability::Capture] {
                    return Err(fail(ErrorCode::Forbidden, "this run only sees the person's screen: capture, nothing else"));
                }
                let minted = Grant { token: new_token(), session_id, run_id, capabilities, expires_at };
                if principal == Principal::ComputerUse {
                    self.ipc.cu_grants.insert(minted.token.clone());
                    let maker = self.ipc.clients.iter().find(|c| c.id == id).and_then(|c| c.peer.as_ref()).map_or((0, 0), |p| (p.pid, p.start));
                    self.ipc.cu_makers.insert(minted.token.clone(), maker);
                    if minted.capabilities == [Capability::Space] {
                        self.ipc.cu_sessions.insert(minted.session_id.clone());
                    }
                }
                self.ipc.grants.push(minted.clone());
                if let Some(service) = service {
                    self.ipc.prune_services();
                    self.ipc.service_sessions.insert(minted.session_id.clone());
                    self.ipc.services.insert(minted.token.clone(), service);
                }
                json(serde_json::to_value(minted).unwrap())
            }
            Request::RevokeGrant { token } => {
                // #EDE-172: `system` ends any grant; a holder ends its own
                // and what was opened on it (asked before the lookup: no
                // other grant's existence shows).
                if principal == Principal::ComputerUse && !self.ipc.cu_grants.contains(&token) {
                    return Err(fail(ErrorCode::Forbidden, "computer use ends only the grants it made"));
                }
                if !grant.admits(Capability::System, now) && !self.ipc.lineage(&grant.token).contains(&token) {
                    return Err(fail(ErrorCode::Forbidden, "needs the system capability, or a grant opened on the caller's"));
                }
                let g = self.ipc.grant(&token).ok_or_else(|| fail(ErrorCode::NotFound, "no such grant"))?;
                if g.session_id.as_str() == ROOT_SESSION {
                    return Err(fail(ErrorCode::Forbidden, "the root grant lives as long as the compositor"));
                }
                let scope = Scope::of(g);
                // #EDE-172: what was opened on it ends with it, connections
                // and all; a bound grant's own connections too (a bearer
                // grant's keep what they hold until they drop).
                if self.ipc.is_bound(&token) {
                    let lineage = self.ipc.lineage(&token);
                    self.ipc.end_grants(&lineage);
                } else {
                    self.ipc.end_children(&token);
                }
                self.ipc.grants.retain(|g| g.token != token);
                self.ipc.prune_services();
                // #EDE-125: a space ends with its session's last space grant.
                if let Scope::Space(session) = scope {
                    self.space_grant_revoked(&session);
                }
                json(serde_json::Value::Null)
            }
            Request::LaunchToken => {
                // #EDE-76: only the shell says what the person launched.
                if grant.session_id.as_str() != ROOT_SESSION {
                    return Err(fail(ErrorCode::Forbidden, "only the shell's grant marks a launch as the person's"));
                }
                json(serde_json::to_value(ede_protocol::LaunchToken { token: self.mint_launch_token() }).unwrap())
            }
            // #EDE-125: the person's side, `system` only: every space;
            // #EDE-172 (P5'): computer use, its own lineage's.
            Request::ListSpaces => {
                let mut spaces = self.space_infos(None);
                if principal == Principal::ComputerUse {
                    // #494 re-review 2: never a wrapper's space.
                    spaces.retain(|s| s.service.is_none() && self.ipc.cu_sessions.contains(&s.session_id));
                }
                json(serde_json::to_value(spaces).unwrap())
            }
            Request::DestroySpace { space } => {
                if principal == Principal::ComputerUse && !self.spaces.iter().any(|s| s.id == space && s.service.is_none() && self.ipc.cu_sessions.contains(&s.owner)) {
                    return Err(fail(ErrorCode::NotFound, "no such space"));
                }
                self.space_destroy(None, &space)?;
                json(serde_json::Value::Null)
            }
            // #EDE-266: the computer-use tray's Pause, Take over and Hand back.
            Request::ControlSpace { space, control, view } => {
                self.space_control(&space, control, view)?;
                json(serde_json::Value::Null)
            }
            // #EDE-272: the tray's Stop and Allow computer use again; computer
            // use reads its own lineage's only.
            Request::ParkSession { session, parked } => {
                // #EXP-2804: the tray's Stop ends the run's use of the screen.
                if let (Some(s), Some(true)) = (session.as_ref(), parked) {
                    self.screen_run_taken_back(s, "the tray's Stop");
                }
                let mut list = self.space_park(session, parked);
                if principal == Principal::ComputerUse {
                    list.retain(|s| self.ipc.cu_sessions.contains(s));
                }
                json(serde_json::to_value(list).unwrap())
            }
            // #EDE-327: System Settings' Privacy page: the shell's root grant
            // alone (computer use is refused before, `ipc_computer_use`).
            // Only read: the withdraw is root's record, set through
            // `exponential-screen-permission` under pkexec (`ede_protocol::screen`).
            Request::ScreenPermission {} => {
                if principal != Principal::Root || grant.session_id.as_str() != ROOT_SESSION || !self.ipc_is_shell(id) {
                    return Err(fail(ErrorCode::Forbidden, "the screen permission is the person's, in the shell's Settings"));
                }
                self.screen_permission_reread();
                json(serde_json::to_value(self.screen_permission()).unwrap())
            }
            // #EDE-327 (piece B): the app's own question about its run,
            // answered from the grants service's answer and this login's
            // holds ([`Ede::screen_run_holds`]).
            Request::ScreenRunHolds { session, root, permission } => {
                if !matches!(principal, Principal::Root | Principal::ComputerUse) {
                    return Err(fail(ErrorCode::Forbidden, "an app's own root connection only"));
                }
                // As `ConfirmScreenRun`: a channel opened under another
                // session (with no capability) reads no holds.
                if grant.session_id.as_str() != ROOT_SESSION {
                    return Err(fail(ErrorCode::Forbidden, "only the root grant's holders read a run's holds"));
                }
                let holds = self.screen_run_holds(id, &session, &root, permission);
                // #EDE-340: a chat's Screen memory read (never the app's own
                // capturer): its row in the tray, with Stop. A voice check is
                // no read: a spoken turn checks when it is classified, and
                // its read is its accepted registration (`register_screen_run`).
                if holds.allowed && permission == ede_protocol::Permission::ScreenMemoryRead && session.as_str() != ede_protocol::CAPTURER {
                    self.screen_read_seen(&root, permission);
                }
                json(serde_json::to_value(holds).unwrap())
            }
            // #EDE-327 (piece B): Settings' switch for an app's permission.
            Request::ScreenPermissionSwitch { app, permission, on } => {
                if principal != Principal::Root || grant.session_id.as_str() != ROOT_SESSION || !self.ipc_is_shell(id) {
                    return Err(fail(ErrorCode::Forbidden, "the screen permission is the person's, in the shell's Settings"));
                }
                let app = ede_grants::App::new(&app).map_err(|_| fail(ErrorCode::Invalid, "not an app id"))?;
                let grants = &self.ipc.consent.grants;
                if !grants.service || !grants.loaded {
                    return Err(fail(ErrorCode::Unavailable, "the person's answers are not kept on this desktop (no grants service, or not read yet)"));
                }
                // The reader's 5: the switch is only for an app the person
                // was asked about, named as it was then.
                // #EDE-327 (piece B): or one whose prompt was dismissed this
                // login (only an identity the compositor asked about).
                let dismissed = self.ipc.consent.dismissed_for(&app, permission).is_some();
                if grants.state(&app, permission).is_none() && !dismissed {
                    return Err(fail(ErrorCode::Invalid, "the person was never asked about this app"));
                }
                if !on && dismissed {
                    // Off already: nothing is kept for it.
                    return json(serde_json::to_value(ede_protocol::SwitchAnswer { allowed: false }).unwrap());
                }
                if !on {
                    self.screen_permission_off(&app, permission);
                    // Replied once the service kept it (the reader's 4).
                    self.ipc.grants_off_waiting.push((app, crate::grants::to_grants(permission), false, id, call_id));
                    return Ok(None);
                }
                let Some(asking) = self.ipc.consent.switch_asking(&app, permission) else {
                    return Err(fail(ErrorCode::Invalid, "the person was never asked about this app"));
                };
                self.ipc.consent.waiting.push_back(Waiter { conn: id, call: call_id, pid: 0, start: 0, asking });
                self.consent_ask_next();
                Ok(None)
            }
            // Only a space grant has a space to make or to launch into.
            Request::CreateSpace { .. } | Request::Launch { .. } | Request::SpaceBusy | Request::SpaceAccessibility | Request::StopApp { .. } => Err(fail(ErrorCode::Forbidden, "a space grant only")),
            // App-wrappers.md 17.2: a wrapper's uninstall, by key.
            Request::DeleteServiceProfile { key } => {
                // Only the root principal, which alone binds grants to
                // services: computer use never wipes a wrapper's sign-ins
                // (its lineage reaches only its own spaces, and a service is
                // nobody's lineage).
                if principal != Principal::Root {
                    return Err(fail(ErrorCode::Forbidden, "computer use owns no service: a wrapper's profile is not its to delete"));
                }
                let deleted = self.service_delete_profile(&key)?;
                json(serde_json::json!({ "deleted": deleted }))
            }
            // #EDE-127: the polkit agent asks before it shows the person a prompt.
            Request::SpaceOfProcess { pid } => json(serde_json::to_value(self.process_answer(pid)).unwrap()),
            // #EXP-1514 (#EXP-2011, the flip): from what holds now (`spaces::readiness`).
            Request::SpaceReadiness => json(serde_json::to_value(self.space_readiness_reply()).unwrap()),
            Request::OpenChannel { session_id, capabilities, expires_at } => {
                if principal == Principal::ComputerUse && (session_id.is_none() || capabilities.contains(&Capability::Space) || !principal.may_mint(&capabilities)) {
                    return Err(fail(ErrorCode::Forbidden, "computer use opens children of {capture, input:person, ui}, never root's own"));
                }
                // #EXP-2804: a computer-use lineage's channel holds the
                // person's hands only for a run they allowed.
                if let Some(s) = session_id.as_ref().filter(|_| capabilities.contains(&Capability::InputPerson) && (principal == Principal::ComputerUse || self.ipc.cu_minted(&grant.token))) {
                    if !self.screen_run_allows(s, grant.run_id.as_ref()) {
                        return Err(fail(ErrorCode::Forbidden, "this run is not registered for the person's screen (confirm_screen_run)"));
                    }
                }
                // #459 (voice): a channel of a run that only sees holds capture, nothing else.
                if self.ipc.cu_minted(&grant.token) && self.screen_run_only_sees(&grant.session_id, grant.run_id.as_ref()) && !capabilities.iter().all(|c| *c == Capability::Capture) {
                    return Err(fail(ErrorCode::Forbidden, "this run only sees the person's screen: capture, nothing else"));
                }
                let opened = self.ipc_open_channel(&grant, session_id, capabilities, expires_at, now)?;
                if principal == Principal::ComputerUse {
                    self.ipc.cu_grants.insert(opened.token.clone());
                    let maker = self.ipc.clients.iter().find(|c| c.id == id).and_then(|c| c.peer.as_ref()).map_or((0, 0), |p| (p.pid, p.start));
                    self.ipc.cu_makers.insert(opened.token.clone(), maker);
                }
                let (ours, theirs) = UnixStream::pair().map_err(|e| fail(ErrorCode::Internal, &e.to_string()))?;
                let Some(opened_conn) = self.ipc_insert_channel_id(ours, &opened.token) else {
                    if opened.token != grant.token {
                        self.ipc.end_grants(std::slice::from_ref(&opened.token));
                    }
                    return Err(fail(ErrorCode::Internal, "the channel could not be served"));
                };
                // #EDE-316: the shell's channel on its own (root) grant is the shell's too.
                if opened.token == grant.token && self.ipc_is_shell(id) {
                    self.ipc.shell_conns.insert(opened_conn);
                }
                // #EDE-375 (i): opened on the SHELL helper's own channel (its
                // supervisor's, for the shell it starts): this start's shell
                // channel, the only one that pairs. Not one opened from it.
                if self.ipc_is_shell_supervisor(id) {
                    self.ipc.holder.shell = Some((opened_conn, id));
                }
                if let Some(c) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
                    c.pending_fd = Some(OwnedFd::from(theirs));
                }
                json(serde_json::to_value(opened).unwrap())
            }
            // #EDE-172 (P13): a connection to the services daemon the
            // compositor runs, holding no more than this grant.
            Request::OpenServices { capabilities } => {
                if let Some(missing) = capabilities.iter().find(|c| !grant.admits(**c, now)) {
                    return Err(fail(ErrorCode::Forbidden, &format!("the grant does not hold {}", missing.as_str())));
                }
                // #EXP-2804: media and sound act on the person's machine
                // with `ui` alone: a computer-use run's with the yes only.
                if self.ipc.cu_minted(&grant.token) && !self.screen_run_allows(&grant.session_id, grant.run_id.as_ref()) {
                    return Err(fail(ErrorCode::Forbidden, "this run is not registered for the person's screen (confirm_screen_run)"));
                }
                let person = self.ipc_is_shell(id);
                let fd = self.services_open(&grant.session_id, capabilities, person)?;
                if let Some(c) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
                    c.pending_fd = Some(fd);
                }
                json(serde_json::Value::Null)
            }
            // #EDE-316: the secrets service raises a sealed prompt; the
            // prompt takes its request. Both by the connection alone.
            Request::OpenSecretPrompt { kind } => {
                let fd = self.open_secret_prompt(id, kind)?;
                if let Some(c) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
                    c.pending_fd = Some(fd);
                }
                json(serde_json::Value::Null)
            }
            Request::TakeSecretRequest => {
                let (kind, fd) = self.take_secret_request(id)?;
                if let Some(c) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
                    c.pending_fd = Some(fd);
                }
                // Review K4: an approval (a press) warns about a keyboard or
                // mouse other programs can control; a password prompt never.
                let controllable = if kind == ede_protocol::secret::PromptKind::Approve { self.virtual_input.controllable() } else { Vec::new() };
                json(serde_json::json!({ "kind": kind, "controllable": controllable }))
            }
            // #EDE-322: consent and the share chooser, raised by an allowed
            // asker; the prompt takes its request by its connection alone.
            Request::OpenSealedPrompt { prompt } => {
                let peer = self.ipc.clients.iter().find(|c| c.id == id).and_then(|c| c.peer.as_ref());
                if !self.may_raise(prompt, principal, &grant, peer) {
                    // The kind alone (the reader): never the request's Debug, which a
                    // future field could fill with the prompt's subject.
                    tracing::warn!(conn = id, prompt = prompt.mode(), "open_sealed_prompt from a connection not allowed to raise it");
                    return Err(fail(ErrorCode::Forbidden, "only the shell raises a sealed consent, only the portal the share chooser"));
                }
                let fd = self.open_sealed_prompt(prompt, &grant.token)?;
                if let Some(c) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
                    c.pending_fd = Some(fd);
                }
                json(serde_json::Value::Null)
            }
            Request::TakeSealedRequest => {
                let (prompt, fd) = self.take_sealed_request(id)?;
                if let Some(c) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
                    c.pending_fd = Some(fd);
                }
                // Review K4: consent and the chooser are press prompts.
                json(serde_json::json!({ "prompt": prompt, "controllable": self.virtual_input.controllable() }))
            }
            Request::SecretFillTarget { space } => json(self.secret_fill_target(id, space)?),
            // #EDE-322 (PR C): a sealed prompt asks, on its own channel,
            // whether the person's Ctrl+Alt+Delete armed it.
            Request::SealedArmed => json(serde_json::json!({ "armed": self.sealed_armed(id)? })),
            // #EXP-2804, #EDE-327: the root grant's holders register a run
            // of theirs; nothing is asked.
            Request::ConfirmScreenRun { session, run, root, permission, spoken, .. } => {
                if grant.session_id.as_str() != ROOT_SESSION {
                    return Err(fail(ErrorCode::Forbidden, "only the root grant's holders register a run for the person's screen"));
                }
                json(serde_json::to_value(self.register_screen_run(id, session, run, root, permission, spoken)).unwrap())
            }
            // #459 (Voice listening): by the connection's process, never a grant.
            Request::VoiceListening { listening } => self.ipc_voice_listening(id, listening).map(|v| Some((v, None))),
            // #EDE-340: the computer-use tray's rows and their Stop: the
            // shell the compositor started, by connection. No other holder
            // of the root grant learns which trees are registered.
            Request::ListScreenRuns | Request::TakeBackScreen { .. } | Request::ListScreenRows | Request::PlaceAllowAgain { .. } if principal != Principal::Root || !self.ipc_is_shell(id) => Err(fail(ErrorCode::Forbidden, "only the shell the compositor started reads the screen permissions in force or takes one back")),
            Request::ListScreenRuns => json(serde_json::to_value(self.screen_run_infos()).unwrap()),
            Request::ListScreenRows => json(serde_json::to_value(self.screen_rows()).unwrap()),
            // #EDE-340: where "Allow again" goes; nothing here allows.
            Request::PlaceAllowAgain { places } => {
                self.place_allow_again(places);
                json(serde_json::Value::Null)
            }
            Request::TakeBackScreen { session } => {
                // A row's Stop: the row names the pinned root; the whole
                // tree is taken back (as Escape). An id the compositor
                // never pinned or registered takes nothing back.
                if self.screen_run_known(&session) {
                    self.screen_run_taken_back(&session, "the tray's Stop");
                    self.screen_runs_changed();
                }
                json(serde_json::to_value(self.screen_run_infos()).unwrap())
            }
            Request::EndScreenRun { session, .. } => {
                if grant.session_id.as_str() != ROOT_SESSION {
                    return Err(fail(ErrorCode::Forbidden, "only the root grant's holders end a run's use of the screen"));
                }
                self.end_screen_run(&session, "end_screen_run");
                json(serde_json::Value::Null)
            }
            Request::SetSpaceOnly { on } => {
                if grant.session_id.as_str() != ROOT_SESSION {
                    return Err(fail(ErrorCode::Forbidden, "only the root grant's holders set Agent space only"));
                }
                self.set_space_only(id, on);
                json(serde_json::Value::Null)
            }
            // #EDE-322 (PR C): the shell's menu starts a root-owned desktop
            // entry on a connection the compositor makes.
            Request::LaunchEntry { entry, token } => {
                // Review C3: the shell the compositor started, by connection.
                if principal != Principal::Root || !self.ipc_is_shell(id) {
                    return Err(fail(ErrorCode::Forbidden, "only the shell the compositor started starts a desktop entry"));
                }
                json(serde_json::json!({ "pid": self.launch_entry(&entry, token.as_deref())? }))
            }
            // #EDE-172 (P4): the shell's supervisor, for each shell it starts.
            // #EDE-316: a helper proves the compositor started it. #EDE-322
            // (review K3): the lock client too, on its channel or (its grant
            // on stdin) on a connection holding the lock's grant from the
            // lock client's own process; nothing else is answered.
            Request::HelperHello => {
                let helper = self.helpers.running.iter().find(|r| r.conn == Some(id)).and_then(|r| Some((r.spec.name.clone(), r.child.as_ref()?.id())));
                let lock = match &self.lock {
                    crate::lock::LockState::Sealed(s) if s.child.is_some() => {
                        let peer_pid = self.ipc.clients.iter().find(|c| c.id == id).and_then(|c| c.peer.as_ref()).map(|p| p.pid);
                        let on_stdin = s.conn.is_none() && grant.token == s.token && peer_pid == Some(s.pid);
                        (s.conn == Some(id) || on_stdin).then(|| (ede_protocol::prompt::LOCK_HELPER.to_string(), s.pid))
                    }
                    _ => None,
                };
                let (name, pid) = helper.or(lock).ok_or_else(|| fail(ErrorCode::Forbidden, "only the channel the compositor started a helper with"))?;
                json(serde_json::json!({"helper": name, "pid": pid}))
            }
            Request::HolderRegister => {
                self.holder_register(id)?;
                json(serde_json::Value::Null)
            }
            Request::HolderPair => {
                let (generation, fd) = self.holder_pair(id)?;
                if let Some(c) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
                    c.pending_fd = Some(fd);
                }
                json(serde_json::json!({ "generation": generation }))
            }
            Request::OpenWayland => {
                let fd = self.helper_wayland_for(id).ok_or_else(|| fail(ErrorCode::Forbidden, "only the channel the compositor started a helper with asks for a Wayland connection"))?;
                if let Some(c) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
                    c.pending_fd = Some(fd);
                }
                json(serde_json::Value::Null)
            }
        }
    }

    /// #EDE-172 (P4): a channel for a helper the compositor starts
    /// ([`crate::helpers`]): the connection's id, the helper's end, and the
    /// bound child grant it holds (`None` = root's own). `None` = it could
    /// not be made.
    pub(crate) fn ipc_helper_channel(&mut self, channel: &crate::helpers::Channel) -> Option<(u64, OwnedFd, Option<Token>)> {
        let root = self.ipc.root_grant();
        let grant = match channel {
            crate::helpers::Channel::Root => root.clone(),
            crate::helpers::Channel::Child { session, capabilities } => {
                let session = SessionId::new(session.as_str()).ok()?;
                self.ipc_open_channel(&root, Some(session), capabilities.clone(), None, now_ms()).map_err(|e| tracing::warn!("a helper's channel: {}", e.message)).ok()?
            }
            // An intake is no control connection ([`crate::services`]).
            crate::helpers::Channel::Intake => return None,
        };
        let child = (grant.token != root.token).then(|| grant.token.clone());
        let made = UnixStream::pair().ok().and_then(|(ours, theirs)| Some((self.ipc_insert_holding(ours, Some(grant.token.clone()))?, OwnedFd::from(theirs))));
        match made {
            Some((id, theirs)) => Some((id, theirs, child)),
            None => {
                if let Some(child) = &child {
                    self.ipc.end_grants(std::slice::from_ref(child));
                }
                None
            }
        }
    }

    /// #EDE-172 (P4): helper channel `conn` is over (its helper ended): the
    /// connection goes (what it held with it), and so does the bound grant
    /// `grant` with everything opened on it.
    pub(crate) fn ipc_end_channel(&mut self, conn: u64, grant: Option<&Token>) {
        if let Some(c) = self.ipc.clients.iter_mut().find(|c| c.id == conn) {
            c.kill();
        }
        if let Some(grant) = grant {
            let lineage = self.ipc.lineage(grant);
            self.ipc.end_grants(&lineage);
        }
    }

    /// The hello's end: connection `id` holds `grant` as `principal` from
    /// now on (its desk is its first hello's), and the reply. `named` =
    /// it said the token (else a channel learns which grant it holds).
    fn ipc_bind_hello(&mut self, id: u64, grant: Grant, principal: Principal, named: bool) -> Result<serde_json::Value, Failure> {
        let scope = Scope::of(&grant);
        if let Some(c) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
            if c.scope.as_ref().is_some_and(|kept| *kept != scope) {
                return Err(fail(ErrorCode::Forbidden, "a connection keeps the desk of its first hello"));
            }
            c.token = Some(grant.token.clone());
            c.scope = Some(scope);
            c.principal = principal;
        }
        let mut features: Vec<String> = self.spaces.dir.iter().map(|_| ede_protocol::FEATURE_SPACES.to_string()).collect();
        // #EXP-1514 (#EXP-2011, the flip): what offers a space to people.
        if self.says_space_readiness() {
            features.push(ede_protocol::FEATURE_SPACE_READINESS.to_string());
        }
        let id_of = grant.token.clone();
        let hello = Hello { version: PROTOCOL_VERSION, capabilities: grant.capabilities, session_id: grant.session_id, features, unknown_capabilities: vec![] };
        let mut hello = serde_json::to_value(hello).unwrap();
        // #EDE-172: a channel learns which grant it holds (a bound one's id).
        if !named {
            hello["grant"] = serde_json::Value::String(id_of.as_str().to_string());
        }
        Ok(hello)
    }

    /// #EDE-327: what holds the screen now, for Settings.
    /// #EDE-327 (piece B): Settings switched `app`'s `permission` off:
    /// withdrawn at once (the service keeps it), what the app holds of it
    /// ends, and its connections and the shell are told.
    pub fn screen_permission_off(&mut self, app: &ede_grants::App, permission: ede_protocol::Permission) {
        self.ipc.consent.switch_off(app, permission);
        self.grants_flush();
        self.screen_reads_forget(permission);
        let ids: Vec<u64> = self.ipc.clients.iter().filter(|c| !c.dead && c.subscribed).filter(|c| c.peer.as_ref().is_some_and(|p| self.ipc.consent.app_of(p.pid, p.start).as_ref() == Some(app))).map(|c| c.id).collect();
        let changed = serde_json::to_value(ede_protocol::PermissionsChanged { permission, state: ede_protocol::PermissionState::Withdrawn }).unwrap_or_default();
        let envelope = Envelope::new(&format!("ev-{}", self.ipc.next_event_id()), "permissions_changed", now_ms(), EVENT_SOURCE, None, changed);
        let message = Message::Event { event: envelope };
        for id in ids {
            self.ipc_send(id, &message, None);
        }
        if permission == ede_protocol::Permission::ComputerUse {
            let app = app.clone();
            self.end_computer_use(move |gate, maker| gate.app_of(maker.0, maker.1).as_ref() == Some(&app), "the person switched the app's screen permission off in Settings");
        }
        self.emit_to_shell("permissions_changed", serde_json::json!({}));
    }

    /// #EDE-327 (piece B): the person allowed the chat with root `root`
    /// again after a Stop: its holds released, its tree no longer taken
    /// back. The one way back is the tray's sealed "Allow again" element
    /// (e17b299a, #EDE-340), whose press on the real seat calls this; no op
    /// reaches it. Until that lands, a logout clears the login's holds.
    pub fn screen_allow_again(&mut self, root: &str) {
        let Ok(held) = ede_grants::Root::new(root) else { return };
        self.ipc.consent.allow_again(&held);
        self.grants_flush();
        let Ok(root) = SessionId::new(root) else { return };
        let tree: Vec<SessionId> = self.screen_run.roots.iter().filter(|(_, r)| **r == root).map(|(s, _)| s.clone()).collect();
        self.screen_run.taken_back.remove(&root);
        // #EDE-340: a space's Stop parked its session (#EDE-272): the same
        // Allow again lets it make and drive spaces again.
        self.spaces.parked.retain(|s| *s != root && !tree.contains(s));
        for s in tree {
            self.screen_run.taken_back.remove(&s);
        }
        self.screen_runs_changed();
    }

    pub fn screen_permission(&self) -> ede_protocol::ScreenPermission {
        let mut holders: Vec<ede_protocol::ScreenHolder> = Vec::new();
        for c in self.ipc.clients.iter().filter(|c| !c.dead && c.principal == Principal::ComputerUse && c.token.is_some()) {
            let Some(peer) = c.peer.as_ref().filter(|p| p.alive()) else { continue };
            if holders.iter().any(|h| h.pid == peer.pid) {
                continue;
            }
            let (how, version) = self.ipc.consent.how(peer.pid, peer.start);
            holders.push(ede_protocol::ScreenHolder { path: peer.exe_path().unwrap_or_default().display().to_string(), pid: peer.pid, how, version });
        }
        ede_protocol::ScreenPermission { trusted: self.ipc.consent.cli_trusted(), holders, refused: self.ipc.consent.told().to_vec(), grants: self.ipc.consent.rows(), grants_read: self.grants_read_state() }
    }

    /// #EDE-327 (the retake; the architect, the reader): how far this
    /// desktop got reading the person's answers, for Settings. Unavailable:
    /// the grants service refused a read, or the first read asked has not
    /// come in within [`GRANTS_SLOW`]. Loading: asked for less than that,
    /// or not asked yet (the loader waits for the seat and an active
    /// login). Read once this login, it stays read (the answers kept here
    /// stand); no service = nothing to read.
    pub fn grants_read_state(&self) -> ede_protocol::GrantsRead {
        use ede_protocol::GrantsRead;
        let grants = &self.ipc.consent.grants;
        if !grants.service || grants.loaded {
            GrantsRead::Read
        } else if self.grants_unavailable() {
            GrantsRead::Unavailable
        } else {
            GrantsRead::Loading
        }
    }

    /// The service refused a read, or the first read is [`GRANTS_SLOW`]
    /// late, and nothing was read since.
    pub fn grants_unavailable(&self) -> bool {
        let grants = &self.ipc.consent.grants;
        grants.service && !grants.loaded && (self.ipc.grants_read_failures > 0 || self.ipc.grants_asked_at.is_some_and(|at| at.elapsed() >= GRANTS_SLOW))
    }

    /// #EDE-327: the person withdrew it: every connection holding the
    /// `computer-use` principal ends, and every grant one made, with what
    /// was opened on them; the signed app's alone stay (it is not the CLI,
    /// and it needs no Allow). What reconnects is examined and asked anew.
    /// #EDE-327: reads root's record again; a withdraw since the last read
    /// (from Settings, a terminal, anywhere) ends the daemon's grants now.
    pub fn screen_permission_reread(&mut self) {
        if self.ipc.consent.reread() {
            self.screen_withdrawn();
        }
        // The reader's 3: a change in the directory (the helper marks every
        // change it makes, `<uid>.changed`) and every examination read the
        // person's answers again.
        self.grants_refresh();
    }

    /// #EDE-327: the withdraw is read from `withdrawal` from now on, and its
    /// directory is watched (inotify): any change is read at once.
    pub fn keep_screen_withdrawal(&mut self, withdrawal: crate::consent::Withdrawal) {
        if let Some(token) = self.ipc.screen_watch.take() {
            self.loop_handle.remove(token);
        }
        if self.ipc.consent.keep_withdrawal(withdrawal) {
            self.screen_withdrawn();
        }
        let Some(dir) = self.ipc.consent.withdrawal_dir() else { return };
        let Ok(path) = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(dir.as_os_str())) else { return };
        // Safety: plain syscalls; the descriptor is owned below.
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            tracing::warn!("the screen permission's store is not watched: {}", std::io::Error::last_os_error());
            return;
        }
        // Safety: fd is ours from here.
        let file = unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fd) };
        let mask = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_TO | libc::IN_MOVED_FROM | libc::IN_CLOSE_WRITE | libc::IN_ATTRIB | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_DONT_FOLLOW;
        // Safety: a valid inotify descriptor and a C string.
        if unsafe { libc::inotify_add_watch(fd, path.as_ptr(), mask) } < 0 {
            // Not installed (no directory): nothing can withdraw it then.
            tracing::info!("{}: not watched: {}", dir.display(), std::io::Error::last_os_error());
            return;
        }
        let inserted = self.loop_handle.insert_source(Generic::new(file, Interest::READ, Mode::Level), |_, file, state| {
            let mut buf = [0u8; 4096];
            // Safety: reading into our buffer from our descriptor.
            while unsafe { libc::read(std::os::fd::AsRawFd::as_raw_fd(&**file), buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
            state.screen_permission_reread();
            Ok(PostAction::Continue)
        });
        match inserted {
            Ok(token) => self.ipc.screen_watch = Some(token),
            Err(e) => tracing::warn!("the screen permission's store is not watched: {e}"),
        }
    }

    /// #459: [`Request::VoiceListening`] on connection `id`.
    fn ipc_voice_listening(&mut self, id: u64, listening: bool) -> Result<serde_json::Value, Failure> {
        let generation = self.set_voice_listening(id, listening).map_err(|why| fail(ErrorCode::Forbidden, why))?;
        Ok(serde_json::to_value(ede_protocol::VoiceListeningReply { generation }).unwrap())
    }

    fn screen_withdrawn(&mut self) {
        let app = |gate: &crate::consent::Gate, process: (u32, u64)| matches!(gate.examined(process.0, process.1), Some(crate::consent::Examined::SignedApp));
        self.end_computer_use(|gate, maker| !app(gate, maker), "the screen permission was withdrawn");
    }

    /// #EDE-327 (review): connection `id`'s process, holding `computer-use`,
    /// is checked again before it mints or opens anything; what changed
    /// ends what it holds.
    fn computer_use_recheck(&mut self, id: u64) -> Result<(), Failure> {
        let Some(process) = self.ipc.clients.iter().find(|c| c.id == id).and_then(|c| c.peer.as_ref()).map(|p| (p.pid, p.start)) else { return Ok(()) };
        self.computer_use_recheck_process(process)
    }

    /// [`Ede::computer_use_recheck`] of process `(pid, start)`.
    fn computer_use_recheck_process(&mut self, (pid, start): (u32, u64)) -> Result<(), Failure> {
        // Safety: getuid has no preconditions; the person's processes are the compositor's user's.
        let uid = unsafe { libc::getuid() };
        // A maker that is gone (a daemon's update) left its grants as they
        // were made: there is no process left to have changed.
        if crate::peer::stat_of(pid).is_none_or(|(now, _)| now != start) {
            return Ok(());
        }
        if let Err(why) = self.ipc.consent.recheck(pid, start, uid) {
            let process = (pid, start);
            self.end_computer_use(|_, maker| maker == process, "a process trusted for the screen changed");
            return Err(fail(ErrorCode::Unauthorized, &format!("no longer trusted for the screen: {why}")));
        }
        Ok(())
    }

    /// Every connection holding `computer-use` whose process `ends`, and
    /// every grant such a process made, with what was opened on them.
    fn end_computer_use(&mut self, ends: impl Fn(&crate::consent::Gate, (u32, u64)) -> bool, what: &str) {
        let makers: Vec<(Token, (u32, u64))> = self.ipc.cu_makers.iter().map(|(t, m)| (t.clone(), *m)).collect();
        let mut ended: Vec<Token> = Vec::new();
        for (token, maker) in makers {
            if ends(&self.ipc.consent, maker) {
                for t in self.ipc.lineage(&token) {
                    if !ended.contains(&t) {
                        ended.push(t);
                    }
                }
            }
        }
        let spaces: Vec<SessionId> = self.ipc.grants.iter().filter(|g| ended.contains(&g.token)).filter_map(|g| match Scope::of(g) {
            Scope::Space(session) => Some(session),
            _ => None,
        }).collect();
        self.ipc.grants.retain(|g| !ended.contains(&g.token));
        self.ipc.bound.retain(|t, _| !ended.contains(t));
        for t in &ended {
            self.ipc.cu_grants.remove(t);
            self.ipc.cu_makers.remove(t);
        }
        let mut killed = 0;
        for c in self.ipc.clients.iter_mut() {
            let holder = c.principal == Principal::ComputerUse && c.peer.as_ref().is_some_and(|p| ends(&self.ipc.consent, (p.pid, p.start)));
            if !c.dead && (holder || c.token.as_ref().is_some_and(|t| ended.contains(t))) {
                c.kill();
                killed += 1;
            }
        }
        tracing::info!(grants = ended.len(), connections = killed, "{what}: computer use ended");
        for session in spaces {
            self.space_grant_revoked(&session);
        }
    }

    /// #EDE-172 (P5'): what the `computer-use` principal never does (the
    /// app does none of it): `forbidden` before anything else is looked at.
    /// #EDE-315: the desk a clipboard manager's op names: the person's, or
    /// a live space's.
    fn clipboard_desk(&self, space: Option<&ede_protocol::SpaceId>) -> Result<DeskId, Failure> {
        match space {
            None => Ok(DeskId::PERSON),
            Some(space) => self.spaces.iter().find(|s| &s.id == space).map(|s| s.desk.id).ok_or_else(|| fail(ErrorCode::NotFound, "no such space")),
        }
    }

    fn ipc_computer_use(&self, request: &Request) -> Result<(), Failure> {
        let refused = match request {
            // #EDE-315: every desk's clipboard is the person's manager's.
            Request::ClipboardHistory { .. } | Request::ClipboardClear { .. } => true,
            Request::Lock | Request::Logout | Request::Unlock | Request::SetOutput { .. } | Request::ReloadConfig | Request::LaunchToken => true,
            Request::Subscribe | Request::BindShortcuts { .. } | Request::UnbindShortcuts { .. } => true,
            // The person picks with their own hand, not the app.
            Request::PickRegion { .. } => true,
            // #EDE-172 (P13): the services are the shell's buttons.
            Request::OpenServices { .. } => true,
            // #EDE-316: the secrets service's and its prompt's alone.
            Request::OpenSecretPrompt { .. } | Request::TakeSecretRequest | Request::SecretFillTarget { .. } => true,
            // #EDE-322: the shell's and the portal's.
            Request::OpenSealedPrompt { .. } | Request::TakeSealedRequest | Request::SealedArmed | Request::LaunchEntry { .. } => true,
            // #EDE-266: who drives a space is the person's say, in the shell's tray.
            Request::ControlSpace { .. } => true,
            // #EDE-272: the park is the person's say too; reading it is not.
            Request::ParkSession { session, parked } => session.is_some() || parked.is_some(),
            // #EDE-327: its own permission is the person's say.
            Request::ScreenPermission { .. } | Request::ScreenPermissionSwitch { .. } => true,
            // #EDE-340: the shell's tray alone.
            Request::ListScreenRuns | Request::TakeBackScreen { .. } | Request::ListScreenRows | Request::PlaceAllowAgain { .. } => true,
            Request::Input { bindings, person, .. } => *bindings || *person,
            _ => false,
        };
        if refused {
            return Err(fail(ErrorCode::Forbidden, "computer use does not do that: it is the shell's"));
        }
        Ok(())
    }

    /// #EDE-172 (P5'): the gate for a root hello on connection `id`:
    /// `Some(principal)` now, `None` = the reply comes later (a hash being
    /// read, a question to the person), or the refusal. `hash` = the
    /// executable's, read off the loop.
    fn ipc_gate(&mut self, id: u64, call_id: u64, hash: Option<[u8; 32]>) -> Result<Option<Principal>, Failure> {
        let own = self.consent_own();
        let policy = self.ipc.consent.policy();
        let Some(conn) = self.ipc.clients.iter().find(|c| c.id == id) else { return Err(fail(ErrorCode::Unauthorized, "gone")) };
        let peer = conn.peer.as_ref();
        let hash = hash.or_else(|| peer.and_then(|p| self.ipc.consent.cached_hash(p)));
        if hash.is_none() && peer.is_some_and(|p| self.ipc.consent.needs_hash(p, &self.installed, &policy)) {
            let peer = peer.unwrap();
            let (pid, exe) = (peer.pid, peer.exe.clone());
            let (Some(key), Some(exe)) = (crate::consent::hash_key(peer), exe) else { return Err(fail(ErrorCode::Unauthorized, "its executable could not be read")) };
            // One hash per key (#EDE-206: per file, or per process of a file
            // the person can write): a hello for one being read waits for it.
            if let Some(waiting) = self.ipc.consent.hashing.get_mut(&key) {
                waiting.push((id, call_id));
                return Ok(None);
            }
            self.ipc.consent.hashing.insert(key, vec![(id, call_id)]);
            self.ipc.consent.hash_started();
            let tx = self.consent_events();
            let spawned = std::thread::Builder::new().name("ede-consent-hash".into()).spawn(move || {
                let _ = tx.send(ConsentEvent::Hashed { key, hash: crate::consent::hash_exe(pid, exe.dev, exe.ino) });
            });
            if let Err(e) = spawned {
                self.ipc.consent.hashing.remove(&key);
                return Err(fail(ErrorCode::Internal, &e.to_string()));
            }
            return Ok(None);
        }
        // #EDE-327: each process of the app's or the CLI's name is examined
        // off the loop, once (its proc files, libraries and, for the CLI,
        // its kept release checksums are read): the signed app, the CLI's
        // signed daemon, or what an Allow for it would be keyed by.
        if let (Some(peer), Some(hash)) = (peer, hash) {
            if !own.holds(peer, &self.installed) && policy.principal_for(peer, Some(&hash)).is_none() && self.ipc.consent.needs_examining(peer, &self.installed, Some(&hash)) {
                let process = (peer.pid, peer.start);
                if let Some(waiting) = self.ipc.consent.checking.get_mut(&process) {
                    waiting.push((id, call_id));
                    return Ok(None);
                }
                let session = self.consent_session(peer.uid);
                let Some(input) = self.ipc.consent.examine_input(peer, hash, session) else { return Err(fail(ErrorCode::Unauthorized, "its executable could not be read")) };
                self.ipc.consent.examining(peer);
                self.ipc.consent.checking.insert(process, vec![(id, call_id)]);
                self.ipc.consent.checks_started += 1;
                let tx = self.consent_events();
                // #EDE-327 (piece B): with developer builds on, an unsigned
                // program would be asked (M7); one with another program's
                // code inside is refused as `injected` and gets its row.
                let dev = policy.control.developer_builds || self.ipc.consent.developer_builds_stand_in == Some(true);
                let spawned = std::thread::Builder::new().name("ede-consent-examine".into()).spawn(move || {
                    let (examined, why, reason, refusal) = crate::consent::examine_why(&input);
                    let refusal = refusal.or((dev && matches!(examined, crate::consent::Examined::Injected(_))).then_some(crate::signed::Refusal::Injected));
                    let _ = tx.send(ConsentEvent::Checked { pid: process.0, start: process.1, hash, examined, why, reason, refusal });
                });
                if let Err(e) = spawned {
                    self.ipc.consent.checking.remove(&process);
                    return Err(fail(ErrorCode::Internal, &e.to_string()));
                }
                return Ok(None);
            }
        }
        // #EDE-327 (review): a trusted process is checked again at each hello.
        if let Some(p) = peer {
            if self.ipc.consent.recheck(p.pid, p.start, p.uid).is_err() {
                let process = (p.pid, p.start);
                self.end_computer_use(|_, maker| maker == process, "a process trusted for the screen changed");
            }
        }
        let peer = self.ipc.clients.iter().find(|c| c.id == id).and_then(|c| c.peer.as_ref());
        let verdict = self.ipc.consent.verdict(peer, &self.installed, &own, &policy, hash.as_ref());
        let (pid, start) = peer.map_or((0, 0), |p| (p.pid, p.start));
        match verdict {
            Verdict::Grant(principal) => {
                self.ipc.consent.granted(pid, start, principal);
                Ok(Some(principal))
            }
            Verdict::Refuse(why) => {
                // #EDE-327: a refused program that retries is logged once
                // per program and refusal, then with the count when it
                // changes (no line per retry).
                let who = peer.map(|p| p.exe_path().unwrap_or_default().display().to_string()).unwrap_or_default();
                match self.ipc.consent.refusal_logged(&who, &why) {
                    Some(0) => tracing::warn!(pid, "the root token was refused: {why}"),
                    Some(repeated) => tracing::warn!(pid, repeated, "the root token was refused: {why} (the refusal before was repeated {repeated} times)"),
                    None => tracing::debug!(pid, "the root token was refused again: {why}"),
                }
                // #EDE-327 (condition 2): a program that claims to be
                // Exponential and is not recognised as it is never refused
                // in silence: its Settings row, and once per program per
                // login the shell's notification (the copy is
                // `screen-permissions.json`'s).
                let peer = self.ipc.clients.iter().find(|c| c.id == id).and_then(|c| c.peer.as_ref());
                let told = peer.and_then(|peer| self.ipc.consent.refused_unrecognised(peer, &policy));
                if let Some(told) = told {
                    self.emit_to_shell("screen_refused", serde_json::to_value(&told).unwrap_or_default());
                    self.emit_to_shell("permissions_changed", serde_json::json!({}));
                }
                Err(fail(ErrorCode::Unauthorized, &why))
            }
            Verdict::Ask(asking) => {
                self.ipc.consent.waiting.push_back(Waiter { conn: id, call: call_id, pid, start, asking });
                self.consent_ask_next();
                Ok(None)
            }
        }
    }

    /// #EDE-172: who gets root with no prompt ([`crate::consent::Own`]): the
    /// compositor, its children (the helpers, the lock client), a test's
    /// stand-ins; eDE's installed binaries by file only
    /// while the compositor does not start them itself (P14).
    /// #EDE-327 (review): what this session's own variables hold, for a
    /// service trusted with the screen (`uid` = the person's).
    fn consent_session(&self, uid: u32) -> crate::user_manager::Session {
        let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        #[cfg(feature = "xwayland")]
        let display = self.xdisplay.or(self.person_x11.starting).map(|n| format!(":{n}"));
        #[cfg(not(feature = "xwayland"))]
        let display = None;
        crate::user_manager::Session {
            runtime_dir: env("XDG_RUNTIME_DIR"),
            wayland_display: self.socket_name.as_ref().map(|s| s.to_string_lossy().into_owned()),
            display,
            bus: env("DBUS_SESSION_BUS_ADDRESS"),
            desktop: env("XDG_CURRENT_DESKTOP"),
            home: crate::user_manager::home_of(uid),
        }
    }

    fn consent_own(&self) -> crate::consent::Own {
        // #EDE-375 (i): by (pid, start) as read at the spawn; a child whose
        // start could not be read then is not ours (fail closed).
        let lock = match &self.lock {
            crate::lock::LockState::Sealed(s) => s.child.as_ref().and(s.spawned).map(|sp| (sp.pid, sp.start)),
            _ => None,
        };
        let helpers = self.helpers.running.iter().filter(|r| r.child.is_some()).filter_map(|r| r.spawned).map(|sp| (sp.pid, sp.start));
        crate::consent::Own {
            pids: [Some(std::process::id()), self.sealed_stand_in, self.shell_stand_in].into_iter().flatten().collect(),
            children: helpers.chain(lock).collect(),
            by_file: !self.helpers.on,
        }
    }

    /// The gate's own events, on the loop: one channel for the compositor's life.
    fn consent_events(&mut self) -> smithay::reexports::calloop::channel::Sender<ConsentEvent> {
        if let Some(tx) = &self.ipc.consent_tx {
            return tx.clone();
        }
        let (tx, rx) = smithay::reexports::calloop::channel::channel::<ConsentEvent>();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let smithay::reexports::calloop::channel::Event::Msg(event) = event {
                state.consent_event(event);
            }
        });
        if let Err(e) = inserted {
            tracing::error!("the consent gate's channel: {e}");
        }
        self.ipc.consent_tx = Some(tx.clone());
        tx
    }

    fn consent_event(&mut self, event: ConsentEvent) {
        match event {
            ConsentEvent::Hashed { key, hash } => {
                let waiting = self.ipc.consent.hashing.remove(&key).unwrap_or_default();
                if let Ok(hash) = hash {
                    self.ipc.consent.remember_hash(key, hash);
                }
                for (conn, call) in waiting {
                    let outcome = match &hash {
                        Ok(hash) => self.ipc_gate(conn, call, Some(*hash)),
                        Err(why) => Err(fail(ErrorCode::Unauthorized, &format!("its executable could not be read: {why}"))),
                    };
                    match outcome {
                        Ok(Some(principal)) => self.consent_finish(conn, call, principal),
                        Ok(None) => {}
                        Err(failure) => self.ipc_reply_later(conn, call, Err(failure)),
                    }
                }
            }
            ConsentEvent::Answered { key, answer } => self.consent_answered(key, answer),
            ConsentEvent::Grants { request, answer } => self.grants_answered(request, answer),
            ConsentEvent::Ended { key, why } => {
                if self.ipc.consent.open.as_ref().is_some_and(|open| *open == key) {
                    self.ipc.consent.open = None;
                    self.ipc.consent.open_asking = None;
                }
                self.consent_failed(&key, &why);
            }
            ConsentEvent::Checked { pid, start, hash, examined, why, reason, refusal } => {
                match &examined {
                    crate::consent::Examined::SignedApp => tracing::info!(pid, "the signed Exponential app: computer use without asking"),
                    crate::consent::Examined::SignedDaemon(version) if self.ipc.consent.cli_trusted() => tracing::info!(pid, %version, "the CLI's signed daemon: computer use without asking"),
                    crate::consent::Examined::SignedDaemon(version) => tracing::info!(pid, %version, "the CLI's signed daemon, withdrawn by the person: refused, not asked"),
                    crate::consent::Examined::Injected(injected) => tracing::warn!(pid, "an Exponential binary with code of another program's: {injected}"),
                    crate::consent::Examined::Unproven(unproven) => tracing::info!(pid, "a genuine Exponential release not proven here (refused, never asked): {unproven}"),
                    crate::consent::Examined::Clean { unit } => tracing::info!(pid, ?unit, "not a signed Exponential binary (refused unless root's policy allows developer builds): {}", why.join("; ")),
                }
                if let Some(reason) = reason {
                    tracing::info!(pid, reason = reason.code(), "the CLI's daemon is asked: {}", reason.sentence());
                }
                self.ipc.consent.checked(pid, start, examined, reason, refusal);
                // The record is read at each examination too.
                self.screen_permission_reread();
                let waiting = self.ipc.consent.checking.remove(&(pid, start)).unwrap_or_default();
                for (conn, call) in waiting {
                    match self.ipc_gate(conn, call, Some(hash)) {
                        Ok(Some(principal)) => self.consent_finish(conn, call, principal),
                        Ok(None) => {}
                        Err(failure) => self.ipc_reply_later(conn, call, Err(failure)),
                    }
                }
            }
        }
    }

    /// A waiting hello's end: bound as `principal`, answered.
    fn consent_finish(&mut self, conn: u64, call: u64, principal: Principal) {
        let root = self.ipc.root_grant();
        let reply = self.ipc_bind_hello(conn, root, principal, true);
        self.ipc_reply_later(conn, call, reply);
    }

    /// Opens the next question when none is open: the prompt (the sealed
    /// consent the compositor spawns), a test's stand-in, or
    /// `--consent-answer`.
    fn consent_ask_next(&mut self) {
        if self.ipc.consent.open.is_some() {
            return;
        }
        // The reader's 6 (M2): each process waiting for the question is
        // checked again right before it is shown (what it runs, what it
        // maps, Yama); one that changed is refused, never asked about.
        // Safety: getuid has no preconditions.
        let uid = unsafe { libc::getuid() };
        let waiting = std::mem::take(&mut self.ipc.consent.waiting);
        let mut kept = std::collections::VecDeque::new();
        for w in waiting {
            if w.pid != 0 {
                let gone = crate::peer::stat_of(w.pid).is_none_or(|(now, _)| now != w.start);
                if let Err(why) = if gone { Err("the process ended".to_string()) } else { self.ipc.consent.recheck(w.pid, w.start, uid) } {
                    tracing::warn!(pid = w.pid, "not asked about: {why}");
                    self.ipc_reply_later(w.conn, w.call, Err(fail(ErrorCode::Unauthorized, &format!("not asked about: {why}"))));
                    continue;
                }
            }
            kept.push_back(w);
        }
        self.ipc.consent.waiting = kept;
        let Some(asking) = self.ipc.consent.waiting.front().map(|w| w.asking.clone()) else { return };
        let key = asking.key.clone();
        // #EDE-327 (piece B): what the question is and who asked it when
        // it was raised: its answer is kept for the app even when they
        // went ([`Ede::consent_answered`]).
        let askers: Vec<(u32, u64)> = self.ipc.consent.waiting.iter().filter(|w| w.pid != 0 && crate::consent::same_question(&asking, &w.asking)).map(|w| (w.pid, w.start)).collect();
        let (tx, rx) = smithay::reexports::calloop::channel::channel::<Option<bool>>();
        let events = self.consent_events();
        let answered = key.clone();
        let inserted = self.loop_handle.insert_source(rx, move |event, _, _| {
            if let smithay::reexports::calloop::channel::Event::Msg(answer) = event {
                let _ = events.send(ConsentEvent::Answered { key: answered.clone(), answer });
            }
        });
        if inserted.is_err() {
            self.consent_failed(&key, "the consent prompt could not be watched");
            return;
        }
        if let Some(allowed) = self.ipc.consent.answer_with {
            self.ipc.consent.open = Some(key);
            self.ipc.consent.open_asking = Some((asking, askers));
            let _ = tx.send(Some(allowed));
            return;
        }
        if let Some(stand_in) = self.ipc.consent.stand_in.clone() {
            self.ipc.consent.open = Some(key.clone());
            self.ipc.consent.open_asking = Some((asking.clone(), askers));
            // A test's stand-in answers yes or no; one that drops its
            // sender without a word dismissed the question.
            let (said_tx, said_rx) = smithay::reexports::calloop::channel::channel::<bool>();
            let mut said = false;
            let watched = self.loop_handle.insert_source(said_rx, move |event, _, _| match event {
                smithay::reexports::calloop::channel::Event::Msg(allowed) => {
                    said = true;
                    let _ = tx.send(Some(allowed));
                }
                smithay::reexports::calloop::channel::Event::Closed if !said => {
                    said = true;
                    let _ = tx.send(None);
                }
                smithay::reexports::calloop::channel::Event::Closed => {}
            });
            if watched.is_err() || stand_in.send(crate::consent::StandIn { asking, answer: said_tx }).is_err() {
                self.ipc.consent.open = None;
                self.ipc.consent.open_asking = None;
                self.consent_failed(&key, "nobody answers for the person");
            }
            return;
        }
        // #EDE-322: the sealed consent on the one mechanism of sealed
        // prompts ([`crate::prompts`]): the compositor's child, its question
        // and its answer over the socket pair, the compositor the asker.
        let fd = match self.start_sealed_prompt(ede_protocol::prompt::SealedPrompt::Consent, crate::prompts::Asker::Consent(key.clone())) {
            Ok(fd) => fd,
            Err(e) => {
                self.consent_failed(&key, &format!("the consent prompt could not start: {}", e.message));
                return;
            }
        };
        tracing::info!("the consent prompt asks the person: {}", asking.body);
        self.ipc.consent.open = Some(key.clone());
        let question = ede_protocol::prompt::Consent::new(asking.title.clone(), asking.body.clone());
        self.ipc.consent.open_asking = Some((asking, askers));
        let events = self.consent_events();
        let spawned = std::thread::Builder::new().name("ede-consent-prompt".into()).spawn(move || {
            use ede_protocol::prompt::ConsentAnswer;
            match ede_protocol::prompt::ask_consent_answer(fd, &question) {
                Err(e) if e.kind() == std::io::ErrorKind::ConnectionAborted => {
                    let _ = events.send(ConsentEvent::Ended { key, why: e.to_string() });
                }
                // #EDE-327 (piece B): only the person's gated Allow and
                // Don't allow are answers; Escape, a prompt that died or
                // was killed, a read that failed: dismissed.
                Ok(ConsentAnswer::Allow) => {
                    let _ = tx.send(Some(true));
                }
                Ok(ConsentAnswer::Deny) => {
                    let _ = tx.send(Some(false));
                }
                Ok(ConsentAnswer::Dismissed) | Err(_) => {
                    let _ = tx.send(None);
                }
            }
        });
        if spawned.is_err() {
            tracing::error!("the consent prompt's watcher did not start");
        }
    }

    /// #EDE-327 (piece B): hands the gate's requests to the grants worker
    /// (never waits on them).
    pub fn grants_flush(&mut self) {
        let requests = std::mem::take(&mut self.ipc.consent.outbox);
        if requests.is_empty() || !self.ipc.consent.grants.service {
            return;
        }
        if self.ipc.grants_client.is_none() {
            let tx = self.consent_events();
            let stand_in = self.ipc.consent.service_stand_in.clone();
            let spawned = crate::grants::Client::spawn(
                move |request| match &stand_in {
                    Some(stand_in) => stand_in(request),
                    None => crate::grants::ask_service(ede_grants::SOCKET, request),
                },
                move |request, answer| {
                    let _ = tx.send(ConsentEvent::Grants { request, answer });
                },
            );
            match spawned {
                Ok(client) => self.ipc.grants_client = Some(client),
                Err(e) => {
                    tracing::error!("the grants worker did not start: {e}");
                    return;
                }
            }
        }
        if let Some(client) = &self.ipc.grants_client {
            for request in requests {
                client.send(request);
            }
        }
    }

    /// #EDE-327 (piece B): at the start and at every activation: the eager
    /// `entries` (and this login's holds) once the compositor holds DRM
    /// master and logind calls the login active, until one answer came.
    pub fn grants_activated(&mut self, master: bool, active: bool) {
        self.ipc.grants_seat = (master, active);
        if !self.ipc.consent.grants.service || !self.ipc.grants_loader.activated(master, active, self.ipc.consent.grants.loaded) {
            return;
        }
        self.ipc.consent.outbox.push(ede_grants::wire::Request::Entries {});
        self.ipc.consent.outbox.push(ede_grants::wire::Request::Holds {});
        self.grants_flush();
        if self.ipc.grants_asked_at.is_none() {
            self.ipc.grants_asked_at = Some(std::time::Instant::now());
            // Settings is told when the first read is slow (it then says the
            // service is unavailable instead of an empty list).
            use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
            let inserted = self.loop_handle.insert_source(Timer::from_duration(GRANTS_SLOW), |_, _, state| {
                if state.grants_unavailable() {
                    state.emit_to_shell("permissions_changed", serde_json::json!({}));
                }
                TimeoutAction::Drop
            });
            if let Err(e) = inserted {
                tracing::error!("the grants service's slow-read timer could not be set: {e}");
            }
        }
    }

    /// #EDE-327 (the reader's 3): the person's answers read again once they
    /// were read this login (a change from the helper, another login of
    /// the same person, each examination of the CLI's daemon). Before the
    /// first read only the loader asks (it waits for DRM master and an
    /// active login).
    pub fn grants_refresh(&mut self) {
        if !self.ipc.consent.grants.service || !self.ipc.consent.grants.loaded {
            return;
        }
        self.ipc.consent.outbox.push(ede_grants::wire::Request::Entries {});
        self.ipc.consent.outbox.push(ede_grants::wire::Request::Holds {});
        self.grants_flush();
    }

    /// `request` again after a pause (a failed read or a taking-away write
    /// the service did not keep).
    fn grants_retry(&mut self, request: Option<ede_grants::wire::Request>, after: std::time::Duration) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let inserted = self.loop_handle.insert_source(Timer::from_duration(after), move |_, _, state| {
            match &request {
                // Only while it is still what is in force here (the
                // reader): a later switch-on or release makes it stale.
                Some(request) if !state.ipc.consent.grants.still_pending(request) => {}
                Some(request) => {
                    state.ipc.consent.outbox.push(request.clone());
                    state.grants_flush();
                }
                None => {
                    let (master, active) = state.ipc.grants_seat;
                    state.grants_activated(master, active);
                }
            }
            TimeoutAction::Drop
        });
        if let Err(e) = inserted {
            tracing::error!("the grants service's retry could not be set: {e}");
        }
    }

    /// The grants service answered `request` (tests: a service's answer
    /// without the service).
    pub fn grants_answered(&mut self, request: ede_grants::wire::Request, answer: Result<ede_grants::wire::Reply, String>) {
        let was_loaded = self.ipc.consent.grants.loaded;
        self.grants_read(request, answer);
        // The first full read this login (after an unavailable spell too):
        // Settings reads the rows again.
        if !was_loaded && self.ipc.consent.grants.loaded {
            self.emit_to_shell("permissions_changed", serde_json::json!({}));
        }
    }

    fn grants_read(&mut self, request: ede_grants::wire::Request, answer: Result<ede_grants::wire::Reply, String>) {
        use ede_grants::wire::Request;
        let read_failed = |state: &mut Self, what: &str, why: &str| {
            // The reader's 2: nothing counts as read until both reads came;
            // asked again, sooner than the next activation.
            state.ipc.grants_loader.failed();
            state.ipc.grants_read_failures += 1;
            // The retake: Settings says the service is unavailable from
            // the first failed read on (not "no app has asked").
            if state.ipc.grants_read_failures == 1 && !state.ipc.consent.grants.loaded {
                state.emit_to_shell("permissions_changed", serde_json::json!({}));
            }
            let after = std::time::Duration::from_secs(1u64 << state.ipc.grants_read_failures.min(6));
            tracing::warn!("the grants service's {what}: {why}; asked again in {}s", after.as_secs());
            if !state.ipc.consent.grants.loaded {
                state.grants_retry(None, after);
            }
        };
        match (request, answer) {
            (Request::Entries {}, Ok(reply)) => {
                let entries = reply.entries.unwrap_or_default();
                tracing::info!(entries = entries.len(), "the grants service's entries");
                self.ipc.consent.grants.entries(entries);
                self.ipc.grants_read_failures = 0;
            }
            (Request::Entries {}, Err(why)) => read_failed(self, "entries", &why),
            (Request::Holds {}, Ok(reply)) => {
                self.ipc.consent.grants.holds(reply.holds.unwrap_or_default());
                // #EDE-340 (the VM rows): the stopped chats are the
                // service's holds, read after a restart or a login, often
                // after the shell first asked: it hears they changed.
                self.screen_runs_changed();
            }
            (Request::Holds {}, Err(why)) => read_failed(self, "holds", &why),
            (request, Ok(_)) => {
                self.ipc.consent.grants.kept(&request);
                self.screen_runs_changed();
                match &request {
                    Request::Withdraw { app, permission } => self.grants_off_answered(app, *permission, false, Ok(())),
                    Request::Grant { app, permission, .. } => self.grants_off_answered(app, *permission, true, Ok(())),
                    _ => {}
                }
            }
            (request, Err(why)) => {
                tracing::warn!(op = request.op(), "the grants service did not keep it: {why}");
                match &request {
                    // The reader's 4: a withdraw or a Stop the service did
                    // not keep stays in force here, the shell says so, and
                    // it is sent again until kept (else it would come back
                    // at the next login).
                    Request::Withdraw { app, permission } => {
                        let (app, permission) = (app.clone(), *permission);
                        self.grants_off_answered(&app, permission, false, Err(why));
                        self.grants_retry(Some(request), std::time::Duration::from_secs(5));
                    }
                    Request::Hold { .. } => self.grants_retry(Some(request), std::time::Duration::from_secs(5)),
                    // The architect: a grant the service did not keep is
                    // not in force here either: the answer goes back to
                    // what it was, what the app holds by it ends, and the
                    // switch (if it asked) is told.
                    Request::Grant { app, permission, .. } => {
                        let (app, permission) = (app.clone(), *permission);
                        // None: it was granted before as well, nothing to end.
                        let ended = self.ipc.consent.grants.dropped(&request);
                        if let (Some(ends), ede_grants::Permission::ComputerUse) = (ended, permission) {
                            self.end_computer_use(move |gate, maker| gate.app_of(maker.0, maker.1).as_ref() == Some(&ends), "the grants service did not keep the person's Allow");
                        }
                        self.grants_off_answered(&app, permission, true, Err(why));
                        self.emit_to_shell("permissions_changed", serde_json::json!({}));
                        self.grants_refresh();
                    }
                    _ => {
                        self.ipc.consent.grants.dropped(&request);
                        self.grants_refresh();
                    }
                }
            }
        }
    }

    /// The service kept (or did not keep) Settings' switch of `app`'s
    /// `permission` (`on`: the person's Allow; else a switch-off): the
    /// shell's waiting reply.
    fn grants_off_answered(&mut self, app: &ede_grants::App, permission: ede_grants::Permission, on: bool, kept: Result<(), String>) {
        let waiting = std::mem::take(&mut self.ipc.grants_off_waiting);
        let (mine, rest): (Vec<_>, Vec<_>) = waiting.into_iter().partition(|(a, p, o, _, _)| a == app && *p == permission && *o == on);
        self.ipc.grants_off_waiting = rest;
        // The shell's toast, once per switch-off (not at each retry).
        if !on && kept.is_err() && !mine.is_empty() {
            self.emit_to_shell("screen_permission_not_kept", serde_json::json!({ "app": app.as_str(), "permission": permission }));
        }
        for (_, _, _, conn, call) in mine {
            let reply = match (&kept, on) {
                (Ok(()), _) => Ok(serde_json::to_value(ede_protocol::SwitchAnswer { allowed: on }).unwrap()),
                (Err(why), false) => Err(fail(ErrorCode::Unavailable, &format!("switched off on this desktop now, but not kept yet ({why}); sent again until it is"))),
                (Err(why), true) => Err(fail(ErrorCode::Unavailable, &format!("the person allowed it, but it could not be kept ({why}): it stays off"))),
            };
            self.ipc_reply_later(conn, call, reply);
        }
    }

    /// The person answered the open question: every hello waiting for the
    /// same key gets it; then the next question.
    fn consent_answered(&mut self, key: Key, answer: Option<bool>) {
        let allowed = answer == Some(true);
        let mut open = None;
        if self.ipc.consent.open.as_ref().is_some_and(|open| *open == key) {
            self.ipc.consent.open = None;
            open = self.ipc.consent.open_asking.take();
        }
        let waiting = std::mem::take(&mut self.ipc.consent.waiting);
        let (mine, rest): (Vec<Waiter>, Vec<Waiter>) = waiting.into_iter().partition(|w| w.asking.key == key || open.as_ref().is_some_and(|(asking, _)| crate::consent::same_question(asking, &w.asking)));
        self.ipc.consent.waiting = rest.into();
        // #EDE-327 (piece B): Settings' switch lets no process in: the
        // answer is the service's, the reply the switch's.
        if let Key::Switch(_, permission) = &key {
            // Kept also when Settings went meanwhile (the question as it
            // was raised); dismissed = no, nothing kept.
            // (Escape keeps nothing: a dismissed app's row stays "Not
            // answered", any other as it was.)
            if let (Some(asking), Some(allowed)) = (open.as_ref().map(|(asking, _)| asking).or(mine.first().map(|w| &w.asking)), answer) {
                self.ipc.consent.switch_answered(asking, *permission, allowed);
            }
            self.grants_flush();
            tracing::info!(allowed, dismissed = answer.is_none(), "the person answered Settings' screen permission prompt");
            // Allow and Don't allow both change the row (Escape: as it was).
            if answer.is_some() {
                self.emit_to_shell("permissions_changed", serde_json::json!({}));
            }
            for w in mine {
                // An Allow is answered once the service kept it (the
                // architect: never in force on a grant it refused).
                match (&w.asking.app, allowed) {
                    (Some(on), true) => self.ipc.grants_off_waiting.push((on.app.clone(), crate::grants::to_grants(*permission), true, w.conn, w.call)),
                    _ => self.ipc_reply_later(w.conn, w.call, Ok(serde_json::to_value(ede_protocol::SwitchAnswer { allowed }).unwrap())),
                }
            }
            self.consent_ask_next();
            return;
        }
        // #EDE-327 (piece B): the question as it was raised, also when
        // every asker went (an app's question stays up for the person).
        let (asking, raised_by) = match open {
            Some((asking, raised_by)) => (Some(asking), raised_by),
            None => (mine.first().map(|w| w.asking.clone()), Vec::new()),
        };
        let Some(asking) = asking else {
            self.consent_ask_next();
            return;
        };
        let alive = |&(pid, start): &(u32, u64)| crate::peer::stat_of(pid).is_some_and(|(now, _)| now == start);
        let Some(allowed) = answer else {
            // Dismissed: nothing kept, nobody refused for good. The app is
            // not asked again this login (Settings answers any time); a
            // question with no app identity (a developer build) is backed
            // off as an asker that left.
            tracing::info!("the person closed the consent prompt without an answer: nothing kept");
            match &asking.app {
                Some(on) => {
                    self.ipc.consent.dismiss(on.clone());
                    // The architect (the picture turn): an open Settings
                    // page shows its "Not answered" row at once.
                    self.emit_to_shell("permissions_changed", serde_json::json!({}));
                }
                None => self.ipc.consent.asker_left(&asking),
            }
            for w in mine {
                self.ipc_reply_later(w.conn, w.call, Err(fail(ErrorCode::Unauthorized, "the person closed the prompt without an answer; Settings can switch it on")));
            }
            self.consent_ask_next();
            return;
        };
        let mut askers: Vec<(u32, u64)> = mine.iter().map(|w| (w.pid, w.start)).collect();
        for p in raised_by {
            if !askers.contains(&p) && alive(&p) {
                askers.push(p);
            }
        }
        if allowed {
            // The reader's 6 (M2) at the answer: every asker still running
            // is checked again; one that changed since it was asked keeps
            // nothing for anyone. One that went: its examination at the
            // question stands for the app.
            // Safety: getuid has no preconditions.
            let uid = unsafe { libc::getuid() };
            let changed = askers.iter().filter(|p| p.0 != 0 && alive(p)).find_map(|&(pid, start)| self.ipc.consent.recheck(pid, start, uid).err().map(|why| (pid, why)));
            if let Some((pid, why)) = changed {
                tracing::warn!(pid, "the person allowed it, but its asker changed since it was asked: nothing kept: {why}");
                for w in mine {
                    self.ipc_reply_later(w.conn, w.call, Err(fail(ErrorCode::Unauthorized, &format!("the person allowed it, but it changed since it was asked ({why}): nothing kept"))));
                }
                self.consent_ask_next();
                return;
            }
            askers.retain(|p| p.0 == 0 || alive(p));
        }
        let files: Vec<(u64, u64)> = mine.iter().filter_map(|w| w.asking.file).collect();
        self.ipc.consent.answered(&asking, allowed, &askers, &files);
        self.grants_flush();
        self.emit_to_shell("permissions_changed", serde_json::json!({}));
        tracing::info!(allowed, "the person answered the consent prompt");
        for w in mine {
            if allowed {
                self.consent_finish(w.conn, w.call, w.asking.grants);
            } else {
                self.ipc_reply_later(w.conn, w.call, Err(fail(ErrorCode::Unauthorized, "the person did not allow it")));
            }
        }
        self.consent_ask_next();
    }

    /// #EDE-327 (the 0.2.53 user pass): connection `id` went: its waiting
    /// hellos go; a question nobody waits for any more is closed (its prompt
    /// ends, read as no answer: nothing is remembered, nobody refused).
    fn consent_asker_gone(&mut self, id: u64) {
        let gone: Vec<crate::consent::Asking> = self.ipc.consent.waiting.iter().filter(|w| w.conn == id).map(|w| w.asking.clone()).collect();
        if gone.is_empty() {
            return;
        }
        self.ipc.consent.waiting.retain(|w| w.conn != id);
        let Some(open) = self.ipc.consent.open.clone() else { return };
        if self.ipc.consent.waiting.iter().any(|w| w.asking.key == open) {
            return;
        }
        // #EDE-327 (piece B): a question for an app identity stays up for
        // the person whatever its askers do (the daemon's next connection
        // waits on it); only a developer build's closes.
        if self.ipc.consent.open_asking.as_ref().is_some_and(|(asking, _)| asking.app.is_some()) {
            return;
        }
        // Its prompt is killed below: the dismissal that follows counts the
        // asker as gone ([`crate::consent::Gate::asker_left`], once).
        let asker = crate::prompts::Asker::Consent(open);
        for prompt in self.prompts.open.iter_mut().filter(|o| o.asker == asker) {
            if let Some(child) = prompt.child.as_mut() {
                tracing::info!(pid = child.id(), "the consent prompt's asker went: it closes");
                let _ = child.kill();
            }
        }
    }

    /// No answer could be had (no prompt): the hellos of `key` are refused,
    /// nothing is remembered (the person said nothing).
    fn consent_failed(&mut self, key: &Key, why: &str) {
        tracing::warn!("{why}");
        let waiting = std::mem::take(&mut self.ipc.consent.waiting);
        let (mine, rest): (Vec<Waiter>, Vec<Waiter>) = waiting.into_iter().partition(|w| w.asking.key == *key);
        self.ipc.consent.waiting = rest.into();
        for w in mine {
            self.ipc_reply_later(w.conn, w.call, Err(fail(ErrorCode::Unavailable, why)));
        }
        self.consent_ask_next();
    }

    /// #EDE-172: connection `id` is anonymous from now on: its hello's reply
    /// holds no capability and names no grant.
    fn ipc_anonymous_hello(&mut self, id: u64) -> serde_json::Value {
        if let Some(c) = self.ipc.clients.iter_mut().find(|c| c.id == id) {
            c.anonymous = true;
            c.scope = Some(Scope::Person);
        }
        let mut features: Vec<String> = self.spaces.dir.iter().map(|_| ede_protocol::FEATURE_SPACES.to_string()).collect();
        if self.says_space_readiness() {
            features.push(ede_protocol::FEATURE_SPACE_READINESS.to_string());
        }
        let hello = Hello { version: PROTOCOL_VERSION, capabilities: vec![], session_id: SessionId::new(ANONYMOUS_SESSION).unwrap(), features, unknown_capabilities: vec![] };
        serde_json::to_value(hello).unwrap()
    }

    /// #EDE-172: the grant an `open_channel` call's connection holds: the
    /// caller's own (`session_id` none, exactly what it holds), or a bound
    /// child of it holding no more and expiring no later.
    fn ipc_open_channel(&mut self, grant: &Grant, session_id: Option<SessionId>, capabilities: Vec<Capability>, expires_at: Option<i64>, now: i64) -> Result<Grant, Failure> {
        let mut wanted = capabilities.clone();
        wanted.sort();
        wanted.dedup();
        let Some(session_id) = session_id else {
            let mut held = grant.capabilities.clone();
            held.sort();
            held.dedup();
            if wanted != held || expires_at.is_some() {
                return Err(fail(ErrorCode::Invalid, "a channel on the caller's grant holds it as it is; a narrower one names its session"));
            }
            return Ok(grant.clone());
        };
        if let Some(why) = crate::spaces::scope::mint_refused(&session_id, &wanted) {
            return Err(fail(ErrorCode::Invalid, why));
        }
        if wanted.contains(&Capability::Space) {
            return Err(fail(ErrorCode::Invalid, "a space grant is minted (mint_grant), never opened"));
        }
        if let Some(extra) = wanted.iter().find(|c| !grant.capabilities.contains(c)) {
            return Err(fail(ErrorCode::Forbidden, &format!("cannot open a channel holding {}: not held", extra.as_str())));
        }
        if let Some(limit) = grant.expires_at {
            if expires_at.is_none_or(|e| e > limit) {
                return Err(fail(ErrorCode::Forbidden, "cannot outlive the grant it is opened on"));
            }
        }
        if expires_at.is_some_and(|e| e <= now) {
            return Err(fail(ErrorCode::Invalid, "expired already"));
        }
        // #EXP-2804: a channel is of its grant's run.
        let child = Grant { token: new_token(), session_id, run_id: grant.run_id.clone(), capabilities: wanted, expires_at };
        self.ipc.grants.push(child.clone());
        self.ipc.bound.insert(child.token.clone(), Bound { parent: grant.token.clone() });
        Ok(child)
    }

    /// `Request::Input` on `desk`, the desk the call resolved to, for the
    /// connection `conn` holding `grant`. `bindings` = the person's own
    /// input (the harness): only the shell's grant, only the person's desk.
    pub fn ipc_input(&mut self, conn: u64, desk: DeskId, grant: &Grant, event: InputEvent, bindings: bool, person: bool, now: i64) -> Result<(), Failure> {
        if person && desk == DeskId::PERSON && self.held_from_person(&event) {
            return Ok(());
        }
        if bindings && grant.session_id.as_str() != ROOT_SESSION {
            return Err(fail(ErrorCode::Forbidden, "only the shell's grant drives the bindings"));
        }
        // #EDE-136: the bindings arms below call the person's own paths
        // (their keyboard, their pointer), so they never take another desk:
        // a space's desk mixed with them would type into the person's focus.
        if bindings && desk != DeskId::PERSON {
            return Err(fail(ErrorCode::Forbidden, "the bindings drive the person's desk alone"));
        }
        // #EDE-316, #EDE-322: while any sealed prompt is up (the lock, the
        // polkit prompt, consent, the share chooser, a secret prompt) only
        // the person's own hands reach the desk; the bindings path reaches
        // protected surfaces.
        if bindings && self.sealed_prompt_up() {
            return Err(fail(ErrorCode::Forbidden, "a sealed prompt is up: only the person's own input"));
        }
        // `bindings` = the person's own input (the harness): it
        // reaches the lock screen and protected surfaces like a
        // real keyboard; the agent path refuses those.
        let before = (!bindings).then(|| self.desk(desk).seat.get_keyboard().unwrap().pressed_keys());
        let refused = match (event, bindings) {
            (InputEvent::Key { key, pressed }, true) => {
                self.arm.driven = true;
                self.keyboard_key((key + 8).into(), if pressed { KeyState::Pressed } else { KeyState::Released }, now as u32);
                self.arm.driven = false;
                Ok(())
            }
            (InputEvent::PointerMotion { x, y }, true) => {
                self.person_pointer_motion_to((x, y).into(), now as u32);
                Ok(())
            }
            (InputEvent::PointerButton { button, pressed }, true) => {
                self.person_pointer_button(button, if pressed { ButtonState::Pressed } else { ButtonState::Released }, now as u32);
                Ok(())
            }
            (InputEvent::Key { key, pressed }, false) => {
                self.drive_key(desk, (key + 8).into(), if pressed { KeyState::Pressed } else { KeyState::Released }, now as u32, false)
            }
            (InputEvent::PointerMotionRelative { dx, dy }, bindings) => {
                let pos = self.desk(desk).seat.get_pointer().unwrap().current_location() + smithay::utils::Point::<f64, smithay::utils::Logical>::from((dx, dy));
                if bindings {
                    self.person_pointer_motion_to(pos, now as u32);
                    Ok(())
                } else {
                    self.drive_pointer_motion(desk, pos, now as u32)
                }
            }
            (InputEvent::Keysym { keysym, pressed }, bindings) => match self.drive_keysym(desk, keysym, pressed, bindings, now as u32) {
                Ok(false) => return Err(fail(ErrorCode::NotFound, &format!("no key makes keysym {keysym:#x} on this layout"))),
                other => other.map(|_| ()),
            },
            (InputEvent::PointerAxis { dx, dy }, _) => self.drive_pointer_axis(desk, (dx, dy), None, now as u32),
            (InputEvent::PointerAxisDiscrete { dx, dy }, _) => self.drive_pointer_axis(desk, (dx as f64 * 15.0, dy as f64 * 15.0), Some((dx * 120, dy * 120)), now as u32),
            (InputEvent::PointerMotion { x, y }, false) => self.drive_pointer_motion(desk, (x, y).into(), now as u32),
            (InputEvent::PointerButton { button, pressed }, false) => {
                let driven = self.drive_pointer_button(desk, button, if pressed { ButtonState::Pressed } else { ButtonState::Released }, now as u32);
                if driven.is_ok() {
                    self.desk_mut(desk).driven.buttons.retain(|(_, b)| *b != button);
                    if pressed {
                        self.desk_mut(desk).driven.buttons.push((conn, button));
                    }
                }
                driven
            }
        };
        if let Some(before) = before {
            self.note_driven(desk, conn, &before);
        }
        refused.map_err(|r| fail(ErrorCode::Forbidden, if r == crate::protected::Refused::Locked { "the session is locked" } else { "a protected surface is never driven: the person has to answer it" }))
    }

    fn window_by_id(&self, id: &WindowId) -> Result<Window, Failure> {
        self.desk.space.elements().find(|w| &window_id(w) == id).cloned().ok_or_else(|| fail(ErrorCode::NotFound, "no such window"))
    }

    /// On screen or parked on another workspace.
    pub(crate) fn any_window_by_id(&self, id: &WindowId) -> Result<Window, Failure> {
        self.all_windows().into_iter().find(|w| &window_id(w) == id).ok_or_else(|| fail(ErrorCode::NotFound, "no such window"))
    }

    pub fn window_infos(&self) -> Vec<WindowInfo> {
        let focused = self.focused_window(DeskId::PERSON);
        self.all_windows()
            .iter()
            .filter(|w| !x11_override_redirect(w))
            .filter_map(|w| {
                let st = crate::state::window_state(w);
                let g = self.desk.space.element_geometry(w).or_else(|| st.parked_at.map(|at| smithay::utils::Rectangle::new(at, w.geometry().size)))?;
                let protected = self.is_protected_window(w);
                let (title, app_id) = window_title(w);
                Some(WindowInfo {
                    id: window_id(w),
                    title: title.filter(|_| !protected),
                    app_id,
                    x: g.loc.x,
                    y: g.loc.y,
                    width: g.size.w,
                    height: g.size.h,
                    focused: focused.as_ref() == Some(w),
                    fullscreen: st.fullscreen.is_some(),
                    protected,
                    x11: is_x11(w),
                    workspace: st.workspace,
                    minimized: st.minimized,
                    maximized: st.tile == Some(crate::layout::Tile::Maximized),
                    sticky: st.sticky,
                    urgent: st.urgent,
                    // #EDE-91: every window is on the person's desk until spaces land.
                    space: None,
                })
            })
            .collect()
    }

    pub fn output_infos(&self) -> Vec<OutputInfo> {
        let primary = self.primary_output();
        self.desk.space
            .outputs()
            .filter_map(|o| {
                let g = self.desk.space.output_geometry(o)?;
                let current = o.current_mode();
                let preferred = o.preferred_mode();
                let modes = o
                    .modes()
                    .into_iter()
                    .map(|m| ede_protocol::ModeInfo { width: m.size.w, height: m.size.h, refresh: m.refresh, preferred: Some(m) == preferred, current: Some(m) == current })
                    .collect();
                let p = o.physical_properties();
                Some(OutputInfo { name: o.name(), x: g.loc.x, y: g.loc.y, width: g.size.w, height: g.size.h, scale: o.current_scale().fractional_scale(), modes, make: p.make, model: p.model, physical_mm: [p.size.w, p.size.h], space: None, transform: crate::outputs::transform_of(o).map(String::from), primary: primary.as_ref() == Some(o) })
            })
            .collect()
    }

    pub fn window_event(&mut self, kind: &str, window: &Window) {
        if self.ipc.clients.iter().any(|c| c.subscribed) {
            let (_, app_id) = window_title(window);
            let data = ede_protocol::WindowEvent { window: window_id(window), app_id, space: None };
            self.emit(kind, serde_json::to_value(data).unwrap());
        }
    }

    /// [`ede_protocol::events::OUTPUT_CHANGED`] for the output `name`.
    pub fn output_changed(&mut self, name: String) {
        self.emit(ede_protocol::events::OUTPUT_CHANGED, serde_json::to_value(ede_protocol::OutputEvent { output: name, space: None }).unwrap());
    }

    /// Re-reads the config file and applies what can change live (all but
    /// `xwayland`).
    pub fn reload_config(&mut self) -> Result<(), String> {
        // Any reload is the one a press prompt held back.
        self.prompts.reload_pending = false;
        let Some(path) = self.config_path.clone() else { return Err("started without a config file (safe mode)".into()) };
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let mut config = crate::Config::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?.with_system_keyboard();
        config.xwayland = self.config.xwayland;
        // #EDE-172 (P4, P14): who starts the helpers and whether the root
        // token is gated are decided at the start.
        config.session.helpers = self.config.session.helpers;
        config.control.consent = self.config.control.consent;
        // #EDE-316: whether the secrets helper runs is decided at the start.
        config.secrets = self.config.secrets.clone();
        let kb = config.keyboard.clone();
        self.config = config;
        let keyboard = self.desk.seat.get_keyboard().unwrap();
        let xkb = smithay::input::keyboard::XkbConfig { layout: &kb.layout, variant: &kb.variant, options: Some(kb.options.clone()).filter(|o| !o.is_empty()), ..Default::default() };
        self.desk.virtual_keymap = None;
        if let Err(e) = keyboard.set_xkb_config(self, xkb) {
            tracing::warn!("keyboard layout {:?} rejected on reload: {e:?}", kb.layout);
        }
        keyboard.change_repeat_info(kb.repeat_rate, kb.repeat_delay);
        self.apply_output_settings();
        self.update_x11_scale();
        self.emit(events::CONFIG_RELOADED, serde_json::Value::Null);
        Ok(())
    }
}

/// A window's stable id for the protocol (`w<n>`, never reused).
pub fn window_id(window: &Window) -> WindowId {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    window.user_data().get_or_insert(|| WindowId::new(format!("w{}", NEXT.fetch_add(1, Ordering::Relaxed))).unwrap()).clone()
}

/// An Xwayland window (none without the `xwayland` feature, #EDE-140).
pub(crate) fn is_x11(window: &Window) -> bool {
    #[cfg(feature = "xwayland")]
    return window.x11_surface().is_some();
    #[cfg(not(feature = "xwayland"))]
    {
        let _ = window;
        false
    }
}

/// An X11 override-redirect window (a menu, a tooltip): no window of the
/// list.
pub(crate) fn x11_override_redirect(window: &Window) -> bool {
    #[cfg(feature = "xwayland")]
    return window.x11_surface().is_some_and(|x| x.is_override_redirect());
    #[cfg(not(feature = "xwayland"))]
    {
        let _ = window;
        false
    }
}

/// The title (else the app id, else nothing) for a frame.
pub fn window_title_of(window: &Window) -> String {
    let (title, app_id) = window_title(window);
    title.filter(|t| !t.is_empty()).or(app_id).unwrap_or_default()
}

pub(crate) fn window_title(window: &Window) -> (Option<String>, Option<String>) {
    if let Some(t) = window.toplevel() {
        return smithay::wayland::compositor::with_states(t.wl_surface(), |s| {
            s.data_map
                .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                .map(|d| {
                    let d = d.lock().unwrap();
                    (d.title.clone(), d.app_id.clone())
                })
                .unwrap_or_default()
        });
    }
    #[cfg(feature = "xwayland")]
    if let Some(x) = window.x11_surface() {
        return (Some(x.title()), Some(x.class()).filter(|c| !c.is_empty()));
    }
    (None, None)
}

/// #EXP-2804 (review 3a, P1, P3): what drives the person's desk, a
/// run's with the person's yes alone (computer use's grants and its own
/// connection): input, the hold and its release, the pointer's position
/// (polled, a movement trace), global shortcuts (they take the person's
/// chords and say when they are pressed), the clipboard (it reads
/// content), focus, close, move, minimise, restore, show the desktop, the
/// window menu's actions, the keyboard layout, workspace switches and
/// moves. Launching on the person's desk is no grant's (`launch` = a space
/// grant's, `launch_entry` = the shell's). Not here, open to every grant:
/// the lists (`list_windows`, without titles and app ids for a minted
/// grant without the yes, with them on the principal's own connection; `list_outputs`, `list_workspaces`,
/// `list_keyboard_layouts`), `space_readiness`, `space_of_process`.
/// Elsewhere: `subscribe`'s person-desk events, `pick_region` and
/// `open_services` (media and sound act with `ui` alone) are a run's with
/// the yes too. Capture is gated in its arm: a run's needs the
/// yes; the principal's own root connection (screen memory) captures.
/// Computer use's banner is the app's own window, no op here.
fn controls_the_desk(request: &Request) -> bool {
    matches!(
        request,
        Request::Input { .. }
            | Request::HoldInput
            | Request::ReleaseInput
            | Request::PointerPosition
            | Request::BindShortcuts { .. }
            | Request::UnbindShortcuts { .. }
            | Request::ClipboardSerial
            | Request::ClipboardSnapshot
            | Request::ClipboardSet { .. }
            | Request::ClipboardTaken { .. }
            | Request::ClipboardText
            | Request::FocusWindow { .. }
            | Request::CloseWindow { .. }
            | Request::MoveWindow { .. }
            | Request::MinimizeWindow { .. }
            | Request::RestoreWindow { .. }
            | Request::ToggleDesktop
            | Request::WindowAction { .. }
            | Request::SetKeyboardLayout { .. }
            | Request::SwitchWorkspace { .. }
            | Request::MoveToWorkspace { .. }
    )
}
