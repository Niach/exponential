//! #EDE-172 (P5', design v3 3.3' and 3.4'): who may present the root token.
//!
//! eDE keeps writing the root token file: the released Exponential app and
//! CLI read it and say `hello` with it, and they must keep working with no
//! change. With the gate on (always in a real session since eDE's flip,
//! unless this module's root-owned policy file says `[control] consent =
//! false`; the person's `compositor.toml` may turn it on, never off),
//! the token is honoured by who presents it, read from the connection's
//! peer ([`crate::peer`]):
//!
//! - The compositor itself, the children it started (its helpers, the
//!   lock) and the tests' stand-ins: root, no prompt. eDE's own root-owned
//!   binaries (the shell, the portal; #EDE-322: never sealed) by file
//!   too, but only while their units start them (`[session] helpers =
//!   "units"`): with the compositor starting them (eDE's flip, P14) they
//!   hold their channel, and a genuine binary that anything else started
//!   gets nothing by its file ([`Own`]).
//! - What the root-owned policy file names: its principal, no prompt.
//! - The root-owned `exponential-ctl`: refused, never asked (#EDE-327,
//!   "once per app, lifetime": it is no app and holds no grant), unless
//!   the policy file names it.
//! - The genuine Exponential app, told by its signed binaries list
//!   ([`crate::signed`]): the `computer-use` principal, no prompt.
//! - #EDE-327: the CLI's genuine daemon, told by its release's signed
//!   checksums, run by its unit, uninjected ([`crate::signed::check_cli`]):
//!   the `computer-use` principal, no prompt, across restarts, logins and
//!   updates, until the person withdraws it (Settings, root's record:
//!   [`Withdrawal`]); then refused, and the person is not asked. While
//!   [`crate::unit_watch::LASTING`] is off (this release) it is asked once
//!   at every start, an Allow being that process's alone.
//! - Any other executable named `exp-desktop` or `exponential` (the app's, inside
//!   its AppImage mount, and the CLI's; both the person's own files): the
//!   sealed consent (the path is shown, never the key: an AppImage mounts
//!   at a new path every start). On Allow, the `computer-use` principal
//!   ([`Principal`]) for what was asked about ([`Key`]): that content run
//!   by that service of the user manager, this login, when the process is
//!   uninjected and maps no code but its own and root's; else that process
//!   alone (one started by hand, by another program, or injected: #EDE-327,
//!   an Allow by content alone let any process of the file in, `LD_PRELOAD`
//!   and all).
//! - Anything else: refused, no prompt.
//!
//! Each process of those names is examined once, at its first `hello`, off
//! the loop ([`examine`]); the result is that process's (pid and start),
//! never its file's. The asking `hello` gets its reply when the person
//! answers; later ones for the same key wait for the same answer, one
//! prompt is open at a time. A no refuses the process that asked for good
//! and the content for [`BACKOFF`]. Nothing of an Allow is written to disk:
//! a new login asks again. Only the person's withdraw is kept, by root
//! ([`ede_protocol::screen`]).

use std::{
    collections::{HashMap, HashSet, VecDeque},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use ede_protocol::Capability;
/// #EDE-327: the screen permissions, defined once in the protocol.
pub use ede_protocol::Permission;

/// #EDE-327: whether [`Gate::holds`] answers from the root grants store
/// (piece B: it does, through [`crate::grants::Cache`]).
pub const STORE_CLIENT: bool = true;
use serde::Deserialize;

use crate::peer::{Installed, Peer};

/// The policy file: root-owned, writable by root only, or it is ignored.
pub const POLICY_PATH: &str = "/etc/exponential-desktop/control.toml";

/// After a "Don't allow", the same binary is not asked again sooner.
pub const BACKOFF: Duration = Duration::from_secs(60);

/// #EDE-327 (design v4, M7): with developer builds on, at most one prompt
/// for a program not signed by Exponential this often.
pub const UNSIGNED_EVERY: Duration = Duration::from_secs(10 * 60);

/// #EDE-327: where the person's withdraw of the CLI daemon's permission
/// is read from: root's record ([`ede_protocol::screen`]), the one
/// interface to it. The compositor only reads it; the helper pkexec runs
/// writes it (`exponential-screen-permission`).
#[derive(Clone, Debug, Default)]
pub struct Withdrawal {
    /// The store and the person's uid; `None` = none (a headless or nested
    /// compositor without a test's store: never withdrawn, and never the
    /// person's home instead).
    store: Option<(PathBuf, u32)>,
}

impl Withdrawal {
    /// A real session's: `/var/lib/exponential-desktop/screen/<uid>`.
    pub fn system(uid: u32) -> Withdrawal {
        Withdrawal { store: Some((PathBuf::from(ede_protocol::screen::DIR), uid)) }
    }

    /// A test's own store (a directory its runner owns).
    pub fn at(dir: PathBuf, uid: u32) -> Withdrawal {
        Withdrawal { store: Some((dir, uid)) }
    }

    /// The directory to watch, if any.
    pub fn dir(&self) -> Option<&std::path::Path> {
        self.store.as_ref().map(|(dir, _)| dir.as_path())
    }

    /// The person withdrew it. A store that cannot be trusted counts as a
    /// withdraw (it fails closed).
    pub fn withdrawn(&self) -> bool {
        let Some((dir, uid)) = &self.store else { return false };
        ede_protocol::screen::withdrawn_in(dir, *uid).unwrap_or_else(|e| {
            tracing::warn!("the screen permission's store is not trusted, taken as withdrawn: {e}");
            true
        })
    }
}

/// The executables that may ask (the app's inside its AppImage, the CLI's).
pub const ASKING_NAMES: [&str; 2] = ["exp-desktop", "exponential"];

/// What a connection that said `hello` with the root token acts as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Principal {
    /// Everything (the shell, a test, eDE's helpers; every root connection
    /// while the gate is off).
    #[default]
    Root,
    /// The person allowed the app or the CLI (design v3 3.4'): it reads as
    /// root (today's app mints because its hello says `system`), and the
    /// compositor holds it to what the app does: input, capture, windows,
    /// grants no wider than `{capture, input:person, ui}` or `[space]`, and
    /// the spaces and grants of its own lineage. Never lock, logout,
    /// unlock, outputs, the config, launch tokens, bindings or events.
    ComputerUse,
}

impl Principal {
    /// The capabilities a `computer-use` grant may mint one of: either a
    /// subset of the person's run capabilities, or `[space]` alone.
    pub fn may_mint(self, capabilities: &[Capability]) -> bool {
        match self {
            Principal::Root => true,
            Principal::ComputerUse => {
                capabilities == [Capability::Space] || capabilities.iter().all(|c| matches!(c, Capability::Capture | Capability::InputPerson | Capability::Ui))
            }
        }
    }
}

/// Row 1 of design v3's 3.3' (#EDE-172): who gets root with no prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Own {
    /// The compositor itself and a test's stand-ins.
    pub pids: Vec<u32>,
    /// The children the compositor started (its helpers, the lock client),
    /// each as `(pid, start)` read at its spawn and dropped in the step
    /// that reaps it (#EDE-375 (i): [`crate::helpers::Spawned`]): theirs
    /// only while the process with that pid has that start time and the
    /// compositor is its parent (a pid used again is someone else's, even
    /// another child of the compositor's).
    pub children: Vec<(u32, u64)>,
    /// eDE's installed binaries by file ([`Installed`]) too: only while the
    /// session's units start them. With `[session] helpers = "compositor"`
    /// (P14) they are the compositor's children and hold their channel.
    pub by_file: bool,
}

impl Own {
    /// `peer` is the compositor's own (no prompt, root).
    pub fn holds(&self, peer: &Peer, installed: &Installed) -> bool {
        let parent = peer.parent.as_ref().map(|(pid, _)| *pid);
        self.pids.contains(&peer.pid) || (self.children.contains(&(peer.pid, peer.start)) && parent == Some(std::process::id())) || (self.by_file && edes_own(peer, installed))
    }
}

/// #EDE-327: who started `peer`, for the prompt: the user manager's service
/// it runs as, else its parent's executable, else its parent's name (the
/// user manager itself is not dumpable: its executable cannot be read).
fn starter(peer: &Peer, unit: Option<&str>) -> String {
    if let Some(unit) = unit {
        return format!("your {} service", shown(unit.trim_end_matches(".service")));
    }
    let Some((ppid, path)) = peer.parent.as_ref() else { return "an unknown program".into() };
    if let Some(path) = path {
        return shown(&path.display().to_string());
    }
    match std::fs::read_to_string(format!("/proc/{ppid}/comm")) {
        Ok(name) if !name.trim().is_empty() => format!("{} (process {ppid})", shown(name.trim())),
        _ => "an unknown program".into(),
    }
}

/// `peer`'s executable is named as the app's or the CLI's ([`ASKING_NAMES`]).
fn asking_named(peer: &Peer) -> bool {
    peer.exe_path().and_then(|p| p.file_name().and_then(|n| n.to_str()).map(|n| ASKING_NAMES.contains(&n))).unwrap_or(false)
}

/// `peer` runs eDE's installed shell or portal ([`Installed::is`]).
/// #EDE-322: never `exponential-sealed`: its prompts hold the channel the
/// compositor started them with, and its file gives nothing.
fn edes_own(peer: &Peer, installed: &Installed) -> bool {
    [crate::peer::SHELL, crate::peer::PORTAL].iter().any(|name| installed.is(peer, name))
}

/// What the compositor does with a root `hello` from a peer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Grant(Principal),
    Refuse(String),
    /// The person is asked (or the answer is waited for).
    Ask(Asking),
}

/// One question to the person, and what it is keyed by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asking {
    pub key: Key,
    pub title: String,
    pub body: String,
    /// What an Allow gives.
    pub grants: Principal,
    /// The asking executable's `(st_dev, st_ino)`: a "Don't allow" backs it
    /// off ([`BACKOFF`]), also for `exponential-ctl`.
    pub file: Option<(u64, u64)>,
    /// Its content: a "Don't allow" backs that off too.
    pub hash: Option<[u8; 32]>,
    /// #EDE-327 (M7): a program not signed by Exponential (developer builds
    /// on): its prompt counts toward [`UNSIGNED_EVERY`].
    pub unsigned: bool,
    /// #EDE-327 (piece B): the app identity the answer is kept for, for the
    /// app's lifetime ([`crate::grants`]): only the question Settings raises
    /// when the person switches the app on; none = this process (or its
    /// service) only, this login. With the host it names (M5).
    pub app: Option<crate::grants::On>,
}

/// #EDE-327 (piece B): whether `other` waits on the open question `open`:
/// the same key, or (the daemon's lifetime question) the same app
/// identity, whatever file asked (another release's daemon included).
/// Settings' switch-on is its own question.
pub fn same_question(open: &Asking, other: &Asking) -> bool {
    if open.key == other.key {
        return true;
    }
    let switch = |a: &Asking| matches!(a.key, Key::Switch(..));
    match (&open.app, &other.app) {
        (Some(a), Some(b)) => !switch(open) && !switch(other) && a.app == b.app,
        _ => false,
    }
}

/// #EDE-327 (piece B): at most this many "Not answered" rows, the newest.
pub const DISMISSED_ROWS: usize = 8;

/// A path for the sealed prompt, as it is but for what could write its own
/// lines into it: control characters and bidi overrides come out escaped
/// (`\n`, `\u{202e}`).
pub fn shown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() || matches!(c, '\u{200e}' | '\u{200f}' | '\u{061c}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') => {
                out.push_str(&format!("\\u{{{:x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// What an executable's hash is cached by (#EDE-206). A rewrite in place
/// keeps the file's `(st_dev, st_ino)` and its size, its owner can put its
/// mtime back, and where timestamps are coarse (1 s: ext4 with 128-byte
/// inodes, some FUSE and network filesystems) its ctime reads as before
/// within the same second. So only a file the person cannot rewrite is
/// cached by the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HashKey {
    /// A file nobody but root can write, or on a read-only filesystem (the
    /// AppImage's mount): for every process that runs it, by `(st_dev,
    /// st_ino, size, mtime, ctime sec, ctime nsec)`.
    File(u64, u64, u64, i64, i64, i64),
    /// A file the person can write (the CLI's `~/.local/bin/exponential`):
    /// by the process too (pid and start). A running executable cannot be
    /// written (`ETXTBSY`), so each new process is hashed once.
    Process { pid: u32, start: u64, dev: u64, ino: u64 },
}

impl HashKey {
    /// A process's entry outlives it for nothing: the next process of the
    /// file is hashed again anyway.
    fn gone(&self) -> bool {
        match *self {
            HashKey::File(..) => false,
            HashKey::Process { pid, start, .. } => crate::peer::stat_of(pid).is_none_or(|(now, _)| now != start),
        }
    }
}

/// What an answer is remembered by (this login).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// The app or the CLI run by a service of the person's user manager
    /// (`exponential-daemon.service`), uninjected and mapping no code but
    /// its own and root's: by the executable's content (SHA-256) and the
    /// service, so the service's restarts are not asked again.
    Unit([u8; 32], String),
    /// One process (pid and start), for its life: `exponential-ctl`, and
    /// the app or the CLI started any other way or injected.
    Process(u32, u64),
    /// #EDE-327 (piece B): Settings switching app `.0`'s permission on
    /// ([`Gate::switch_asking`]): the answer is the grants service's, for
    /// the app's lifetime; no process is let in by it.
    Switch(String, Permission),
}

/// #EDE-327: what a process of the app's or the CLI's name is, examined
/// once at its first `hello` ([`examine`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Examined {
    /// The genuine app, by its signed binaries list.
    SignedApp,
    /// The CLI's genuine daemon of this release ([`crate::signed::check_cli`]).
    SignedDaemon(crate::signed::Version),
    /// Nothing injected; `unit` = the user manager's service it runs as,
    /// when it also maps no code but its own and root's and its user
    /// manager started it as a trusted service is started
    /// ([`crate::user_manager::judge`]).
    Clean { unit: Option<String> },
    /// Traced, started with `LD_PRELOAD`/`LD_AUDIT`, or running code that
    /// is no file's: why.
    Injected(String),
    /// #EDE-327 (piece B): a genuine signed release whose instance is not
    /// proven (Yama open, a start not proven to be its manager's from its
    /// unit, an older CLI's unit): refused with its class, never asked, also
    /// with developer builds on. Why, for the log.
    Unproven(String),
}

/// What [`examine`] looks at, taken on the loop.
#[derive(Clone, Debug)]
pub struct Examine {
    pub pid: u32,
    pub start: u64,
    pub uid: u32,
    pub exe: crate::peer::Exe,
    pub hash: [u8; 32],
    /// Its `/proc/<pid>/cgroup` (a test's stand-in).
    pub cgroup: String,
    /// The app's signed list's key; none = no app is signed.
    pub app_key: Option<String>,
    /// The CLI's rule; none = no CLI release is trusted.
    pub cli: Option<crate::signed::CliRule>,
    /// A test's own binary, a mapping that counts ([`crate::prompts::UnitStandIn`]).
    pub mapped: Option<std::path::PathBuf>,
    /// #EDE-327 (review): the person's user manager, which says how the
    /// service was started; none = not asked (a headless or nested
    /// compositor): nothing is trusted for a unit.
    pub manager: Option<crate::user_manager::Access>,
    /// The session's own values a service's environment must hold.
    pub session: crate::user_manager::Session,
    /// `kernel.yama.ptrace_scope` ([`crate::signed::ptrace_scope`]).
    pub ptrace_scope: u32,
    /// #EDE-327 (N1): what the CLI daemon's unit watch has seen; none = no
    /// watch (trusted only with no reload since the daemon started).
    pub watch: Option<crate::unit_watch::Watch>,
    /// [`crate::unit_watch::LASTING`] (a test's own).
    pub lasting: bool,
    /// Tests: names the daemon may also start with
    /// ([`crate::signed::DAEMON_ENV`]).
    pub env_extra: Vec<String>,
}

/// Off the loop: what process `input` is, and why it is not more (for
/// the log).
///
/// #EDE-327 (review T1-T3): the facts about its start come from its user
/// manager, not from the process ([`crate::user_manager`]); its own memory
/// counts only against it (a tracer, preloads in its environment, code
/// that is no file's or code it wrote over). With `ptrace_scope` 0 any
/// program of the person's may attach after the check: no signature makes
/// it trusted then.
pub fn examine(input: &Examine) -> (Examined, Vec<String>) {
    let (examined, why, _, _) = examine_why(input);
    (examined, why)
}

/// [`examine`], why the CLI's signed daemon is asked when it is for a
/// reason the prompt says ([`crate::unit_watch::Reason`]), and, for a
/// program that claims to be Exponential's app or CLI and is not
/// recognised as it, the class the person is told when it is refused
/// ([`crate::signed::Refusal`], #EDE-327 condition 2).
pub fn examine_why(input: &Examine) -> (Examined, Vec<String>, Option<crate::unit_watch::Reason>, Option<crate::signed::Refusal>) {
    use crate::signed::Refusal;
    let mut why = Vec::new();
    let mut reason = None;
    let mut refusal = None;
    let yama = (input.ptrace_scope < 1).then(|| format!("kernel.yama.ptrace_scope is {}: any program of the person's may attach to it after this check", input.ptrace_scope));
    if let Some(key) = &input.app_key {
        match crate::signed::check(input.pid, input.start, &input.exe, &input.hash, key) {
            Ok(()) => match (&yama, crate::signed::code_written(input.pid)) {
                (_, Some(written)) => return (Examined::Injected(written), why, None, Some(Refusal::Injected)),
                (None, None) => return (Examined::SignedApp, why, None, None),
                (Some(yama), None) => return (Examined::Unproven(format!("the signed app, yet not trusted: {yama}")), why, None, Some(Refusal::PtraceOpen)),
            },
            // The reader on #489: the signed app with another program's
            // code inside (a foreign library, a tracer, a preload) is
            // Exponential's all the same: `injected` by its cause, never
            // "not signed".
            Err(e) if matches!(crate::signed::Injection::of(&e), crate::signed::Injection::Foreign | crate::signed::Injection::Traced | crate::signed::Injection::Preload(_)) => {
                return (Examined::Injected(e), why, None, Some(Refusal::Injected));
            }
            Err(e) => {
                why.push(format!("not the signed app: {e}"));
                refusal = Some(Refusal::NotSigned);
            }
        }
    }
    // #EDE-327 (piece B): a program that claims to be Exponential with
    // another program's code inside is refused as `injected`, never asked.
    let claims = (input.app_key.is_some() || input.cli.is_some()).then_some(Refusal::Injected);
    if let Some(injected) = crate::signed::injected(input.pid) {
        return (Examined::Injected(injected), why, None, claims);
    }
    if let Some(written) = crate::signed::code_written(input.pid) {
        return (Examined::Injected(written), why, None, claims);
    }
    let unit_name = crate::signed::service_unit(crate::signed::cgroup_path(&input.cgroup), input.uid);
    let mut unit = match (&unit_name, &input.manager) {
        (Some(name), Some(access)) => crate::user_manager::unit(access, name).map_err(|e| format!("its user manager: {e}")),
        (Some(_), None) => Err("its user manager is not asked here".to_string()),
        (None, _) => Err("it is no service of the user manager".to_string()),
    };
    // What the watch has seen, once it has read the load the unit was just
    // read at: a watch behind its manager vouches for nothing. The manager
    // is asked for its load again after that: one that moved on meanwhile
    // has the unit read anew, and one that keeps reloading leaves no record
    // to go by (asked).
    let mut seen = None;
    if let (Some(crate::signed::CLI_UNIT), Some(access), Some(watch)) = (unit_name.as_deref(), &input.manager, &input.watch) {
        for _ in 0..3 {
            let Ok(u) = &unit else { break };
            let caught = watch.caught_up(u.started, u.units_loaded);
            match crate::user_manager::units_loaded(access) {
                Ok(now) if now == u.units_loaded => {
                    seen = Some(caught);
                    break;
                }
                Ok(_) => unit = crate::user_manager::unit(access, crate::signed::CLI_UNIT).map_err(|e| format!("its user manager: {e}")),
                Err(_) => break,
            }
        }
    }
    let elf = std::fs::read(format!("/proc/{}/exe", input.pid)).map_err(|e| e.to_string()).and_then(|b| crate::elf::parse(&b));
    let judged = |cli: bool| -> Result<(), String> {
        let unit = unit.as_ref().map_err(Clone::clone)?;
        let elf = elf.as_ref().map_err(|e| format!("its binary: {e}"))?;
        // #EDE-327 (review V5): the daemon is PIE with full RELRO, so its
        // GOT is read-only once loaded ([`crate::signed::code_written`]).
        if cli {
            elf.hardened()?;
        }
        crate::user_manager::judge(unit, input.pid, (input.exe.dev, input.exe.ino), &elf.needed, &input.session, cli)?;
        // #EDE-327 (N1): the unit judged is the one it started from.
        if cli {
            if !input.lasting {
                return Err("every start of the CLI's daemon is asked (the lasting permission is off)".into());
            }
            crate::unit_watch::verdict(seen.as_ref(), unit.started, unit.units_loaded, Some(unit)).map_err(|r| format!("its unit may not be the one it started from ({})", r.code()))?;
        }
        Ok(())
    };
    // Why the prompt says it asks (the CLI's unit only).
    if unit_name.as_deref() == Some(crate::signed::CLI_UNIT) {
        if let Ok(u) = &unit {
            reason = if !input.lasting {
                Some(crate::unit_watch::Reason::EachStart)
            } else if !crate::user_manager::not_unset(u).is_empty() {
                // An older CLI's unit: no `UnsetEnvironment=` at all and no
                // drop-in (a drop-in that resets it is no older CLI's, and
                // no restart heals it: no sentence then).
                (u.unset_environment.is_empty() && u.drop_ins.is_empty()).then_some(crate::unit_watch::Reason::OldUnit)
            } else {
                crate::unit_watch::verdict(seen.as_ref(), u.started, u.units_loaded, Some(u)).err()
            };
        }
    }
    if let Some(rule) = &input.cli {
        match crate::signed::check_cli(input.pid, input.start, input.uid, &input.exe, &input.hash, &input.cgroup, rule) {
            Ok(version) => {
                // #EDE-327 (piece B): why the genuine release is refused,
                // as the class the person is told: Yama open; an older
                // CLI's unit (an update rewrites it); else a start not
                // proven to be its manager's from its unit (the daemon
                // restarts itself through its manager for that).
                refusal = Some(if yama.is_some() {
                    Refusal::PtraceOpen
                } else if reason == Some(crate::unit_watch::Reason::OldUnit) {
                    Refusal::NeedsUpdate
                } else {
                    Refusal::NotDaemonService
                });
                // The reader's A2: its start environment on the list
                // ([`crate::signed::DAEMON_ENV`]), else `not_defaults`.
                // The reader on #489: by name and by value (this session's).
                let environ = std::fs::read(format!("/proc/{}/environ", input.pid)).map_err(|e| format!("its environment: {e}")).and_then(|environ| crate::signed::daemon_environment(&environ, &input.env_extra, &input.session));
                match (&yama, judged(true)) {
                    (None, Ok(())) if environ.is_err() => {
                        let e = environ.unwrap_err();
                        return (Examined::Unproven(format!("the CLI's signed release {version}, yet not on its defaults: {e}")), why, None, Some(Refusal::NotDefaults));
                    }
                    (None, Ok(())) => return (Examined::SignedDaemon(version), why, None, None),
                    (Some(yama), _) => return (Examined::Unproven(format!("the CLI's signed release {version}, yet not trusted: {yama}")), why, reason, refusal),
                    // The retake (the architect): what its service's
                    // environment holds is a setting, told as `not_defaults`
                    // (named from its own start environment), not as a start
                    // outside the service.
                    (None, Err(e)) if refusal == Some(Refusal::NotDaemonService) && crate::user_manager::environment_refusal(&e) => {
                        return (Examined::Unproven(format!("the CLI's signed release {version}, not on its defaults: its service's environment: {e}")), why, None, Some(Refusal::NotDefaults));
                    }
                    (None, Err(e)) => return (Examined::Unproven(format!("the CLI's signed release {version}, not as its unit starts it: {e}")), why, reason, refusal),
                }
            }
            // The reader on #489: a foreign library is `injected`, its
            // reason kept for the row's cause.
            Err(e) if e.class == Refusal::Injected => {
                return (Examined::Injected(e.detail.clone()), why, None, Some(Refusal::Injected));
            }
            Err(e) => {
                why.push(format!("not the CLI's signed daemon: {e}"));
                refusal = Some(e.class);
            }
        }
    }
    // The CLI's unit holds a dev build to the CLI's arguments too: an Allow
    // for it must not carry another data directory or server along.
    let cli_unit = unit_name.as_deref() == Some(crate::signed::CLI_UNIT);
    let unit = match crate::signed::untampered_system(input.pid, &input.exe, input.mapped.as_deref()) {
        Ok(()) => match judged(cli_unit) {
            Ok(()) => unit_name,
            Err(e) => {
                why.push(e);
                None
            }
        },
        Err(e) => {
            why.push(e);
            None
        }
    };
    (Examined::Clean { unit }, why, reason, refusal)
}

/// #EDE-327 (review): what is checked again at every `hello` and every
/// mint of a process [`examine`] trusted: still that process, untraced,
/// no code but files' as they are, still in `unit`'s cgroup (`cgroup` =
/// a test's stand-in). Its user manager is not asked again: with
/// `NotifyAccess=none` and no `PIDFile` its main process stays it.
pub fn recheck(pid: u32, start: u64, unit: Option<&str>, uid: u32, cgroup: Option<&str>) -> Result<(), String> {
    if crate::peer::stat_of(pid).is_none_or(|(now, _)| now != start) {
        return Err("the process ended".into());
    }
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).map_err(|e| format!("its status: {e}"))?;
    let tracer = status.lines().find_map(|l| l.strip_prefix("TracerPid:")).map(str::trim).ok_or("its status has no TracerPid")?;
    if tracer != "0" {
        return Err(format!("it is traced (by process {tracer})"));
    }
    if let Some(written) = crate::signed::code_written(pid) {
        return Err(written);
    }
    if let Some(unit) = unit {
        let now = match cgroup {
            Some(c) => c.to_string(),
            None => ede_protocol::process::cgroup(pid).unwrap_or_default(),
        };
        if crate::signed::service_unit(crate::signed::cgroup_path(&now), uid).as_deref() != Some(unit) {
            return Err(format!("it left {unit}"));
        }
    }
    Ok(())
}

/// What a recheck compares of a process's executable (the reader).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExeMeta {
    pub ctime: (i64, i64),
    pub mtime: (i64, i64),
    pub size: u64,
    pub nlink: u64,
}

impl ExeMeta {
    /// Its content may have changed: another change time (the check; the
    /// owner can set the modification time back, so it and the size only
    /// add to it), unless the file has no name left (an update renamed a
    /// new file over it: that unlinks this one, moving its change time but
    /// not its content; the owner cannot give an unlinked file a name back).
    pub fn written_since(&self, now: &ExeMeta) -> bool {
        self.size != now.size || self.mtime != now.mtime || (self.ctime != now.ctime && now.nlink != 0)
    }
}

/// Process `pid`'s executable as [`ExeMeta`], through `/proc/<pid>/exe`.
fn exe_meta(pid: u32) -> Option<ExeMeta> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(format!("/proc/{pid}/exe")).ok()?;
    Some(ExeMeta { ctime: (meta.ctime(), meta.ctime_nsec()), mtime: (meta.mtime(), meta.mtime_nsec()), size: meta.size(), nlink: meta.nlink() })
}

/// #EDE-327 (review V8): the CLI's daemon is trusted without a question
/// only on the defaults: its data directory the person's
/// (`~/.local/share/exponential`, as the unit's environment holds the XDG
/// directories at their defaults) and no `EXP_*` variable at its start.
/// A CLI that says nothing (before this check) is asked.
/// #EDE-327 (M5): the variables that choose the CLI's server and account:
/// what they chose is reported and is part of its identity.
pub const SERVER_AND_ACCOUNT: &[&str] = &["EXP_ACCOUNT", "EXP_INSTANCE"];

pub fn runs_on_defaults(said: Option<&ede_protocol::RunsOn>, home: Option<&str>) -> Result<(), String> {
    let said = said.ok_or("it did not say what it runs on")?;
    // M5: the server and account it reports are its identity, granted
    // once each; any other `EXP_*` is refused, by name.
    let others: Vec<&str> = said.exp_env.iter().map(String::as_str).filter(|name| !SERVER_AND_ACCOUNT.contains(name)).collect();
    if !others.is_empty() {
        return Err(format!("it started with {}", others.join(", ")));
    }
    let home = home.ok_or("the person's home is unknown")?;
    let default = format!("{}/.local/share/exponential", home.trim_end_matches('/'));
    if said.data_dir != default {
        return Err(format!("it runs on {}, not {default}", said.data_dir));
    }
    // Its home and base directories as the login's defaults: one moved
    // (set in the manager and taken out again) moves its config and state.
    let home = home.trim_end_matches('/');
    for entry in &said.dirs {
        let (name, value) = entry.split_once('=').unwrap_or((entry, ""));
        let expected = match name {
            "HOME" => home.to_string(),
            "XDG_CACHE_HOME" => format!("{home}/.cache"),
            "XDG_CONFIG_HOME" => format!("{home}/.config"),
            "XDG_DATA_HOME" => format!("{home}/.local/share"),
            "XDG_STATE_HOME" => format!("{home}/.local/state"),
            _ => return Err(format!("it started with {name}")),
        };
        if value.trim_end_matches('/') != expected {
            return Err(format!("it started with {name}={value}"));
        }
    }
    Ok(())
}

/// #EDE-327 (piece B): what [`runs_on_defaults`] refused, as the row
/// names it. The reader on #489: only a plain variable name is named; a
/// data directory (the program's own statement) never is, nor a name that
/// could carry words of its own (spaces, new lines, bidi controls).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotDefault {
    /// `values.variable`, the fixture's `sentence`.
    Variable(String),
    /// `values.cause = directory`.
    Directory,
    /// `values.cause = unnamed`.
    Unnamed,
}

pub fn not_default_variable(why: &str) -> NotDefault {
    if let Some(rest) = why.strip_prefix("it started with ") {
        // The name up to the examination's own phrasings only: nothing,
        // "=<value>", ", <next name>", " names <path>…", " is …". Any other
        // remainder (a name holding a space, "FOO BAR") is the program's
        // own text: not named, nor a plain-looking part of it.
        let end = rest.find([',', '=', ' ']).unwrap_or(rest.len());
        let (name, tail) = rest.split_at(end);
        let ours = tail.is_empty() || tail.starts_with('=') || tail.starts_with(", ") || tail.starts_with(" names ") || tail.starts_with(" is ");
        return if ours && plain_name(name) { NotDefault::Variable(name.to_string()) } else { NotDefault::Unnamed };
    }
    if why.starts_with("it runs on ") {
        return NotDefault::Directory;
    }
    NotDefault::Unnamed
}

/// `^[A-Za-z_][A-Za-z0-9_]{0,63}$`: a variable's name as the row may show it.
pub fn plain_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty() && b.len() <= 64 && (b[0].is_ascii_alphabetic() || b[0] == b'_') && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

/// The reader on #489: a program's own text in a row or notification
/// ([`shown`]: escaped), at most [`SHOWN_CAP`] characters.
pub fn shown_capped(text: &str) -> String {
    let text = shown(text);
    if text.chars().count() <= SHOWN_CAP {
        return text;
    }
    let mut out: String = text.chars().take(SHOWN_CAP - 1).collect();
    out.push('…');
    out
}

/// At most this many characters of a program's own text in a row.
pub const SHOWN_CAP: usize = 256;

/// #EDE-327 (piece B; the architect, the picture turn): the library the
/// preload variable `var` (`LD_PRELOAD`, `LD_AUDIT`) of process `pid`
/// names first. Only ever for a refusal whose cause is that variable
/// ([`crate::signed::Injection::Preload`]).
pub fn preload_of(pid: u32, var: &str) -> Option<String> {
    let environ = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    let value = environ.split(|b| *b == 0).find_map(|v| v.strip_prefix(var.as_bytes())?.strip_prefix(b"="))?;
    let value = String::from_utf8_lossy(value);
    let first = value.split([' ', ':']).find(|s| !s.is_empty())?;
    Some(shown_capped(first))
}

/// The policy file's entries ([`POLICY_PATH`]).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    pub allow: Vec<Entry>,
    /// P14: `[control] consent = false`, the root token's gate off in a
    /// real session (a VM or CI machine that wants the old bearer token).
    /// Only this root-owned file turns it off: the person's own
    /// `compositor.toml` may turn it on, never off
    /// ([`crate::Config::for_a_real_session`]).
    pub control: crate::config::Control,
    /// P14: `[session] helpers = "units"`, the session's units start the
    /// helpers again (and `services.sock` comes back). As `[control]`: only
    /// from here. #EDE-375 (i): the named residual: units start no app on a
    /// channel and no shell on a marked one, so no holder pair is made;
    /// eDE's shell and portal pass by file (`exponential-device.service`)
    /// and the session bus serves the shell by uid.
    pub session: crate::config::Session,
    /// #EDE-323: `[input] virtual_devices`, input devices made through
    /// `/dev/uinput` (by name) that reach a sealed prompt as hardware does:
    /// a remapper root runs. Honoured only where the person cannot write
    /// `/dev/uinput` ([`crate::virtual_input`]).
    pub input: InputPolicy,
}

/// `[input]` of the policy file.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct InputPolicy {
    pub virtual_devices: Vec<String>,
    /// Review K4: devices on a bus whose device file the person's user can
    /// write (a udev `uaccess` rule) get no input through a press prompt,
    /// as virtual ones (off by default: they only warn). Never the lock's
    /// or polkit's.
    pub writable_devices_as_virtual: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// The executable as `/proc/<pid>/exe` names it.
    pub path: PathBuf,
    /// Its SHA-256 (hex); none = whatever is at `path`.
    #[serde(default)]
    pub sha256: Option<String>,
    /// `root` or `computer-use`.
    pub principal: String,
}

impl Policy {
    /// The file at `path`, when root owns it and the directories above it
    /// and nobody else can write any of them; else none (and why, for the
    /// log).
    pub fn load(path: &Path) -> Result<Option<Policy>, String> {
        if !path.exists() {
            return Ok(None);
        }
        if crate::peer::root_owned(path).is_none() {
            return Err(format!("{} is ignored: it must belong to root and be writable by root only", path.display()));
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Policy::parse(&text).map(Some).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Policy, String> {
        let policy: Policy = toml::from_str(text).map_err(|e| e.to_string())?;
        for entry in &policy.allow {
            if !matches!(entry.principal.as_str(), "root" | "computer-use") {
                return Err(format!("{}: principal must be root or computer-use", entry.path.display()));
            }
            if entry.sha256.as_ref().is_some_and(|h| hex32(h).is_none()) {
                return Err(format!("{}: sha256 must be 64 hex", entry.path.display()));
            }
        }
        Ok(policy)
    }

    /// The principal for `peer` (whose executable hashes to `hash`, when
    /// known), if an entry names it. An entry with a hash needs the hash.
    pub fn principal_for(&self, peer: &Peer, hash: Option<&[u8; 32]>) -> Option<Principal> {
        let exe = peer.exe_path().filter(|_| peer.same_userns)?;
        self.allow.iter().find(|e| e.path == exe && e.sha256.as_deref().is_none_or(|h| hex32(h).as_ref() == hash)).map(|e| match e.principal.as_str() {
            "root" => Principal::Root,
            _ => Principal::ComputerUse,
        })
    }

    /// Does an entry for `peer`'s path need its hash to be decided?
    pub fn wants_hash(&self, peer: &Peer) -> bool {
        let Some(exe) = peer.exe_path() else { return false };
        self.allow.iter().any(|e| e.path == exe && e.sha256.is_some())
    }
}

pub(crate) fn hex32(text: &str) -> Option<[u8; 32]> {
    let text = text.trim();
    if text.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// The SHA-256 of what process `pid` runs, read through `/proc/<pid>/exe`
/// and only if that is still the file `(dev, ino)` it connected with. Off
/// the event loop: an AppImage's binary is read through its FUSE mount.
pub fn hash_exe(pid: u32, dev: u64, ino: u64) -> Result<[u8; 32], String> {
    use sha2::Digest;
    let mut file = std::fs::File::open(format!("/proc/{pid}/exe")).map_err(|e| e.to_string())?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if (meta.dev(), meta.ino()) != (dev, ino) {
        return Err("the process runs another executable than it connected with".into());
    }
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().into())
}

/// What `peer`'s executable is for the hash cache ([`HashKey`]), if it is
/// still the file it connected with.
pub fn hash_key(peer: &Peer) -> Option<HashKey> {
    let meta = std::fs::metadata(format!("/proc/{}/exe", peer.pid)).ok()?;
    let exe = peer.exe.as_ref()?;
    if (meta.dev(), meta.ino()) != (exe.dev, exe.ino) {
        return None;
    }
    // An ACL that lets anyone else write shows in the group bits (its mask).
    let roots = meta.uid() == 0 && meta.mode() & 0o022 == 0;
    Some(if roots || read_only_fs(peer.pid, meta.dev()) {
        HashKey::File(meta.dev(), meta.ino(), meta.size(), meta.mtime(), meta.ctime(), meta.ctime_nsec())
    } else {
        HashKey::Process { pid: peer.pid, start: peer.start, dev: meta.dev(), ino: meta.ino() }
    })
}

/// The filesystem of device `dev` is read-only as process `pid`'s mount
/// table says ([`read_only_in`]).
fn read_only_fs(pid: u32, dev: u64) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/mountinfo")).is_ok_and(|table| read_only_in(&table, dev))
}

/// A `mountinfo` line of device `dev` whose superblock options say `ro`.
/// Every mount of a device shares its superblock; a read-only bind mount of
/// a writable filesystem has `ro` only in its mount options, and does not
/// count. A device not in the table is not read-only.
pub fn read_only_in(mountinfo: &str, dev: u64) -> bool {
    let wanted = format!("{}:{}", libc::major(dev), libc::minor(dev));
    mountinfo.lines().any(|line| {
        // `id parent major:minor root point options [optional...] - type source super`
        let (Some(device), Some((_, after))) = (line.split(' ').nth(2), line.split_once(" - ")) else { return false };
        device == wanted && after.split(' ').nth(2).is_some_and(|options| options.split(',').any(|o| o == "ro"))
    })
}

/// A `hello` waiting for the person (or for its executable's hash).
#[derive(Debug)]
pub struct Waiter {
    pub conn: u64,
    pub call: u64,
    pub pid: u32,
    pub start: u64,
    pub asking: Asking,
}

/// What the tests answer for the person: each question goes to `asks`;
/// `answer` there is what the person said.
pub struct StandIn {
    pub asking: Asking,
    pub answer: smithay::reexports::calloop::channel::Sender<bool>,
}

/// The gate's state, for the compositor's lifetime (one login).
#[derive(Default)]
pub struct Gate {
    /// `[control] consent`, or a test's switch.
    pub on: bool,
    /// Where the policy file is ([`POLICY_PATH`]; a test's own).
    pub policy_path: Option<PathBuf>,
    /// Allows given this login, and what each gave.
    allowed: HashMap<Key, Principal>,
    /// #EDE-327 (placeholder, [`Gate::holds`]): processes granted computer
    /// use this login (the person's Allow, root's policy).
    granted_use: HashSet<(u32, u64)>,
    /// Processes the person refused: refused for their life.
    refused: HashSet<(u32, u64)>,
    /// A binary refused lately is not asked again before this: by its
    /// content (the app's, the CLI's) and by its file (`exponential-ctl`).
    backoff: HashMap<[u8; 32], Instant>,
    file_backoff: HashMap<(u64, u64), Instant>,
    /// #EDE-327 (M7): the last prompt for a program not signed by
    /// Exponential (developer builds on): at most one per [`UNSIGNED_EVERY`].
    unsigned_asked: Option<Instant>,
    /// Executables hashed already ([`HashKey`]).
    hashes: HashMap<HashKey, [u8; 32]>,
    /// The hashes being read, one per [`HashKey`], and the hellos waiting
    /// for each.
    pub hashing: HashMap<HashKey, Vec<(u64, u64)>>,
    /// How many hashes were started (tests).
    pub hashes_started: u32,
    /// The hellos waiting for an answer; the first one's question is open.
    pub waiting: VecDeque<Waiter>,
    /// The open question's key.
    pub open: Option<Key>,
    /// #EDE-327 (piece B): the open question's asking, and the processes
    /// that waited for it when it was raised: a question for an app
    /// identity stays up whatever its askers do, and its answer is kept
    /// for the identity ([`same_question`]).
    pub open_asking: Option<(Asking, Vec<(u32, u64)>)>,
    /// #EDE-327 (piece B): apps whose prompt the person dismissed (Escape)
    /// or that ended without an answer this login: not asked again until
    /// the next login (a compositor crash-restart forgets it); Settings'
    /// switch answers at any time: its row ([`Gate::rows`], `dismissed`),
    /// named as the question named it.
    pub dismissed: HashMap<ede_grants::App, crate::grants::On>,
    /// The dismissed apps that have a Settings row, oldest first, at most
    /// [`DISMISSED_ROWS`] (the reader: a program of the person's cannot
    /// fill Settings with lures by starting the daemon under many servers
    /// and killing each prompt; one pushed out is still not asked again
    /// this login, it just has no row).
    dismissed_rows: VecDeque<ede_grants::App>,
    /// #EDE-327: the last refusal logged per program (its path), and how
    /// often it repeated since ([`Gate::refusal_logged`]).
    refusals_logged: HashMap<String, (String, u32)>,
    /// Tests: questions go here instead of to a prompt.
    pub stand_in: Option<std::sync::mpsc::Sender<StandIn>>,
    /// `--consent-answer` (a headless or nested test compositor): the
    /// person's answer to every question, without a prompt.
    pub answer_with: Option<bool>,
    /// The key the app's signed binaries list and the CLI's release
    /// checksums verify under ([`crate::signed`]; the build's pinned one,
    /// a test's own): none = the app and the CLI are asked.
    pub signing_key: Option<String>,
    /// Processes examined ([`examine`]), for their life.
    examined: HashMap<(u32, u64), Examined>,
    /// #EDE-327 (piece B): the file each examination was of. A process
    /// that executes another file keeps its pid and start time (the CLI
    /// daemon's `exec_self` after an update or a new sign-in): another
    /// file is examined anew, never taken for the one examined.
    examined_exe: HashMap<(u32, u64), (u64, u64)>,
    /// #EDE-327 (the reader's 6): the executable mappings each examined
    /// process had when its examination ended ([`Gate::recheck`]).
    mapped_at_exam: HashMap<(u32, u64), std::collections::HashSet<(PathBuf, u64)>>,
    /// The reader: its executable's change time and size when it was
    /// examined; a recheck that finds others refuses it (not resting on
    /// ETXTBSY alone).
    exe_meta: HashMap<(u32, u64), ExeMeta>,
    /// #EDE-327 (condition 2): why each examined process that claims to be
    /// Exponential is not recognised as it, for its life.
    refusals: HashMap<(u32, u64), crate::signed::Refusal>,
    /// The programs refused as not recognised this login, each told once:
    /// Settings' rows (gone at the next login) and one notification each.
    told: Vec<ede_protocol::ScreenRefused>,
    /// The examinations being run, per process, and the hellos waiting for each.
    pub checking: HashMap<(u32, u64), Vec<(u64, u64)>>,
    /// How many examinations were started (tests).
    pub checks_started: u32,
    /// #EDE-327: the person withdrew the CLI daemon's permission, as last
    /// read from [`Gate::withdrawal`] ([`Gate::reread`]).
    cli_withdrawn: bool,
    /// Where the withdraw is read from.
    withdrawal: Withdrawal,
    /// Tests: the oldest CLI release trusted (else [`crate::signed::CLI_FLOOR`]),
    /// where kept releases lie, the cgroup every asking process is taken
    /// to run in and the test's own binary it maps.
    pub cli_floor: Option<crate::signed::Version>,
    pub cli_dirs: Option<Vec<PathBuf>>,
    pub unit_stand_in: Option<crate::prompts::UnitStandIn>,
    /// Tests: in place of [`crate::unit_watch::LASTING`], so the judge of
    /// the lasting permission stays tested while it is off.
    pub lasting_stand_in: Option<bool>,
    /// Tests: in place of root's `[control] developer_builds` (M7), which
    /// only a root-owned policy file can say.
    pub developer_builds_stand_in: Option<bool>,
    /// Tests: in place of [`UNSIGNED_EVERY`].
    pub unsigned_every_stand_in: Option<Duration>,
    /// #EDE-327 (review): the person's user manager ([`crate::user_manager`]):
    /// a real session's; none = nothing is trusted for a unit.
    pub manager: Option<crate::user_manager::Access>,
    /// Tests: where `ptrace_scope` is read (else [`crate::signed::PTRACE_SCOPE`]).
    #[cfg(feature = "testing")]
    pub ptrace_scope_path: Option<PathBuf>,
    /// Tests: names the daemon may also start with (the test's own
    /// environment; [`crate::signed::DAEMON_ENV`]).
    pub env_extra_stand_in: Vec<String>,
    /// #EDE-327 (review): askers that left while asked, per content: from
    /// the second, a no ([`BACKOFF`]).
    pub left: HashMap<[u8; 32], u32>,
    /// #EDE-327 (review V8): what each process's hello said it runs on,
    /// judged by [`runs_on_defaults`], and the server and account it is
    /// bound to ([`crate::grants::bound`], M5).
    runs_on: HashMap<(u32, u64), Result<crate::grants::On, crate::signed::CliRefused>>,
    /// #EDE-327 (N1): the watch on the CLI daemon's unit files (a real
    /// session's; none = a daemon is trusted only with no reload since it
    /// started).
    pub unit_watch: Option<crate::unit_watch::Watch>,
    /// Why each examined process is asked, when the prompt says so.
    reasons: HashMap<(u32, u64), crate::unit_watch::Reason>,
    /// #EDE-327 (piece B): the grants service's answers, per app identity
    /// for its lifetime, and this login's holds.
    pub grants: crate::grants::Cache,
    /// Requests for the grants service, in order; the loop hands them to
    /// [`crate::grants::Client`] (never waits on them).
    pub outbox: Vec<ede_grants::wire::Request>,
    /// Tests: what answers for the grants service (else its socket).
    pub service_stand_in: Option<std::sync::Arc<dyn Fn(&ede_grants::wire::Request) -> Result<ede_grants::wire::Reply, String> + Send + Sync>>,
}

impl std::fmt::Debug for Gate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gate").field("on", &self.on).field("allowed", &self.allowed.len()).field("waiting", &self.waiting.len()).field("open", &self.open).finish()
    }
}

impl Gate {
    /// Where `kernel.yama.ptrace_scope` is read: a test's file
    /// ([`Gate::ptrace_scope_path`]), else [`crate::signed::PTRACE_SCOPE`].
    #[cfg(feature = "testing")]
    pub fn ptrace_scope_file(&self) -> &Path {
        self.ptrace_scope_path.as_deref().unwrap_or(Path::new(crate::signed::PTRACE_SCOPE))
    }

    /// Where `kernel.yama.ptrace_scope` is read: the kernel's file, always
    /// (no build but a test's can point it elsewhere).
    #[cfg(not(feature = "testing"))]
    pub fn ptrace_scope_file(&self) -> &Path {
        Path::new(crate::signed::PTRACE_SCOPE)
    }

    /// The policy in force now (read at every root `hello`: an entry added
    /// with sudo counts at once); a file that does not qualify is logged
    /// and ignored.
    pub fn policy(&self) -> Policy {
        let path = self.policy_path.clone().unwrap_or_else(|| PathBuf::from(POLICY_PATH));
        match Policy::load(&path) {
            Ok(policy) => policy.unwrap_or_default(),
            Err(why) => {
                tracing::warn!("{why}");
                Policy::default()
            }
        }
    }

    /// Whether `peer`'s hello waits for its process to be examined first
    /// ([`examine`]): the executable is the app's or the CLI's name (hashed
    /// already), in this user namespace, and this process was not yet.
    pub fn needs_examining(&self, peer: &Peer, installed: &Installed, hash: Option<&[u8; 32]>) -> bool {
        hash.is_some()
            && asking_named(peer)
            && peer.same_userns
            && !edes_own(peer, installed)
            && !installed.is(peer, crate::peer::CTL)
            && (!self.examined.contains_key(&(peer.pid, peer.start)) || self.exe_changed(peer))
    }

    /// `peer` runs another file than the one its examination was of.
    pub fn exe_changed(&self, peer: &Peer) -> bool {
        let now = peer.exe.as_ref().map(|e| (e.dev, e.ino));
        self.examined_exe.get(&(peer.pid, peer.start)).is_some_and(|was| Some(*was) != now)
    }

    /// The examination of `peer` begins: of the file it runs now.
    pub fn examining(&mut self, peer: &Peer) {
        self.examined_exe.retain(|(p, s), _| crate::peer::stat_of(*p).is_some_and(|(now, _)| now == *s));
        if let Some(exe) = &peer.exe {
            self.examined_exe.insert((peer.pid, peer.start), (exe.dev, exe.ino));
        }
        self.exe_meta.retain(|(p, s), _| crate::peer::stat_of(*p).is_some_and(|(now, _)| now == *s));
        if let Some(meta) = exe_meta(peer.pid) {
            self.exe_meta.insert((peer.pid, peer.start), meta);
        }
    }

    /// What [`examine`] needs for `peer`, whose executable is `hash`.
    pub fn examine_input(&self, peer: &Peer, hash: [u8; 32], session: crate::user_manager::Session) -> Option<Examine> {
        let cgroup = match &self.unit_stand_in {
            Some(stand_in) => stand_in.cgroup.clone(),
            None => ede_protocol::process::cgroup(peer.pid).unwrap_or_default(),
        };
        let mapped = self.unit_stand_in.as_ref().and_then(|u| u.mapped.clone());
        let cli = self.signing_key.clone().map(|key| crate::signed::CliRule {
            key,
            floor: self.cli_floor.unwrap_or(crate::signed::CLI_FLOOR),
            asset: crate::signed::cli_asset(),
            dirs: self.cli_dirs.clone(),
            mapped: mapped.clone(),
        });
        let ptrace_scope = crate::signed::ptrace_scope(self.ptrace_scope_file());
        Some(Examine { pid: peer.pid, start: peer.start, uid: peer.uid, exe: peer.exe.clone()?, hash, cgroup, app_key: self.signing_key.clone(), cli, mapped, manager: self.manager.clone(), session, ptrace_scope, watch: self.unit_watch.clone(), lasting: self.lasting_stand_in.unwrap_or(crate::unit_watch::LASTING), env_extra: self.env_extra_stand_in.clone() })
    }

    /// #EDE-327 (review): the asker of `asking` left while the person was
    /// asked, and its prompt closed. Nothing is remembered the first time;
    /// from the second, the content counts as refused ([`BACKOFF`]), so a
    /// program cannot show the prompt again and again by leaving.
    pub fn asker_left(&mut self, asking: &Asking) {
        let Some(hash) = asking.hash else { return };
        let count = self.left.entry(hash).or_insert(0);
        *count += 1;
        if *count >= 2 {
            self.backoff.insert(hash, Instant::now() + BACKOFF);
        }
    }

    /// #EDE-327: whether `who`'s refusal `why` is logged now: the first,
    /// and each that differs from the one before (with how often that one
    /// repeated); a repeat is counted, not logged (`None`).
    pub fn refusal_logged(&mut self, who: &str, why: &str) -> Option<u32> {
        if self.refusals_logged.len() > 256 && !self.refusals_logged.contains_key(who) {
            self.refusals_logged.clear();
        }
        match self.refusals_logged.get_mut(who) {
            Some((last, count)) if last == why => {
                *count += 1;
                None
            }
            Some((last, count)) => {
                let repeated = *count;
                (*last, *count) = (why.to_string(), 0);
                Some(repeated)
            }
            None => {
                self.refusals_logged.insert(who.to_string(), (why.to_string(), 0));
                Some(0)
            }
        }
    }

    /// [`recheck`] for a process this gate trusted (the signed app, the
    /// CLI's signed daemon, a service an Allow is keyed by): what fails
    /// makes it examined as injected from now (its next `hello` is asked).
    pub fn recheck(&mut self, pid: u32, start: u64, uid: u32) -> Result<(), String> {
        let signed = matches!(self.examined.get(&(pid, start)), Some(Examined::SignedApp | Examined::SignedDaemon(_)));
        let unit = match self.examined.get(&(pid, start)) {
            Some(Examined::SignedApp) | Some(Examined::Clean { unit: None }) => None,
            Some(Examined::SignedDaemon(_)) => Some(crate::signed::CLI_UNIT.to_string()),
            Some(Examined::Clean { unit: Some(unit) }) => Some(unit.clone()),
            _ => return Ok(()),
        };
        let cgroup = self.unit_stand_in.as_ref().map(|s| s.cgroup.clone());
        // The reader's 6: at every hello and call also what it maps (a
        // library it loaded since, a writable and executable region), and
        // Yama as it is now.
        let none = std::collections::HashSet::new();
        let known = self.mapped_at_exam.get(&(pid, start)).unwrap_or(&none);
        let exe_inode = self.examined_exe.get(&(pid, start)).map(|(_, ino)| *ino);
        let was = self.exe_meta.get(&(pid, start)).copied();
        recheck(pid, start, unit.as_deref(), uid, cgroup.as_deref())
            .and_then(|()| match (was, exe_meta(pid)) {
                (Some(was), Some(now)) if was.written_since(&now) => Err("its executable was written since it was examined".to_string()),
                (Some(_), None) => Err("its executable cannot be read".to_string()),
                _ => Ok(()),
            })
            .and_then(|()| crate::signed::mapped_since(pid, exe_inode, known).map_or(Ok(()), Err))
            .inspect_err(|why| {
                tracing::warn!(pid, "a process trusted for the screen is no longer as it was examined: {why}");
                self.examined.insert((pid, start), Examined::Injected(why.clone()));
                // Piece B: refused as `injected` from now on, never asked.
                self.refusals.insert((pid, start), crate::signed::Refusal::Injected);
            })?;
        if signed {
            let scope = crate::signed::ptrace_scope(self.ptrace_scope_file());
            if scope < 1 {
                let why = format!("kernel.yama.ptrace_scope is {scope} now: any program of the person's may attach to it");
                tracing::warn!(pid, "a process trusted for the screen is no longer proven: {why}");
                self.examined.insert((pid, start), Examined::Unproven(why.clone()));
                self.refusals.insert((pid, start), crate::signed::Refusal::PtraceOpen);
                return Err(why);
            }
        }
        // The reader's A2, at every hello: the daemon's start environment
        // on the list. Names only here: its values were checked at the
        // examination ([`crate::signed::daemon_environment`]), and a
        // process's start environment (/proc/<pid>/environ) is fixed at
        // its exec, so only a name could tell another start apart.
        if matches!(self.examined.get(&(pid, start)), Some(Examined::SignedDaemon(_))) {
            crate::signed::daemon_environ(pid, &self.env_extra_stand_in).inspect_err(|why| {
                tracing::warn!(pid, "the CLI's daemon is not on its defaults: {why}");
                self.examined.insert((pid, start), Examined::Unproven(why.clone()));
                self.refusals.insert((pid, start), crate::signed::Refusal::NotDefaults);
            })?;
        }
        Ok(())
    }

    /// Process `(pid, start)` was examined; what processes that are gone
    /// left goes.
    pub fn checked(&mut self, pid: u32, start: u64, examined: Examined, reason: Option<crate::unit_watch::Reason>, refusal: Option<crate::signed::Refusal>) {
        self.examined.retain(|(p, s), _| crate::peer::stat_of(*p).is_some_and(|(now, _)| now == *s));
        self.mapped_at_exam.retain(|(p, s), _| crate::peer::stat_of(*p).is_some_and(|(now, _)| now == *s));
        if matches!(examined, Examined::SignedApp | Examined::SignedDaemon(_) | Examined::Clean { .. }) {
            self.mapped_at_exam.insert((pid, start), crate::signed::exec_mappings_of(pid));
        }
        self.examined.insert((pid, start), examined);
        self.refusals.retain(|(p, s), _| crate::peer::stat_of(*p).is_some_and(|(now, _)| now == *s));
        if let Some(refusal) = refusal {
            self.refusals.insert((pid, start), refusal);
        }
        self.reasons.retain(|(p, s), _| crate::peer::stat_of(*p).is_some_and(|(now, _)| now == *s));
        if let Some(reason) = reason {
            self.reasons.insert((pid, start), reason);
        }
    }

    /// #EDE-327 (review V8): what the hello of `(pid, start)` said it runs on.
    pub fn stated(&mut self, pid: u32, start: u64, said: Result<crate::grants::On, crate::signed::CliRefused>) {
        self.runs_on.retain(|(p, s), _| crate::peer::stat_of(*p).is_some_and(|(now, _)| now == *s));
        self.runs_on.insert((pid, start), said);
    }

    /// #EDE-327: whether process `(pid, start)` holds `permission` now,
    /// by the app identity the compositor examined (never what a
    /// connection says or which principal it holds). Never asks.
    ///
    /// The CLI's daemon by the grants store's answer for the CLI
    /// (piece B), a developer build the person allowed this login by its
    /// process; the desktop app never (M6).
    pub fn holds(&self, pid: u32, start: u64, permission: Permission) -> bool {
        match self.examined.get(&(pid, start)) {
            // The CLI's genuine daemon: the person's answer for the CLI,
            // per permission, for its lifetime (piece B). Without a grants
            // service (a nested or headless compositor) computer use by its
            // examination, the reads never.
            Some(examined @ Examined::SignedDaemon(_)) => {
                if self.cli_withdrawn && permission == Permission::ComputerUse {
                    return false;
                }
                if !self.grants.service {
                    return permission == Permission::ComputerUse;
                }
                crate::grants::app_of(examined, self.on(pid, start)).is_some_and(|cli| self.grants.state(&cli, permission) == Some(ede_grants::State::Granted))
            }
            // M6: the desktop app holds no grant on eDE.
            Some(Examined::SignedApp) | Some(Examined::Injected(_)) => false,
            Some(Examined::Clean { unit: Some(unit) }) if self.cli_withdrawn && unit == crate::signed::CLI_UNIT => false,
            // A developer build the person allowed this login (M7): computer
            // use for that process only, never the reads.
            _ => permission == Permission::ComputerUse && self.granted_use.contains(&(pid, start)),
        }
    }

    /// The gate granted process `(pid, start)` `principal` ([`Gate::holds`]).
    pub fn granted(&mut self, pid: u32, start: u64, principal: Principal) {
        if principal == Principal::ComputerUse && pid != 0 {
            self.granted_use.insert((pid, start));
        }
    }

    /// What process `(pid, start)` was examined as.
    pub fn examined(&self, pid: u32, start: u64) -> Option<&Examined> {
        self.examined.get(&(pid, start))
    }

    /// #EDE-327 (condition 2): `peer` was just refused. When it claims to
    /// be Exponential, is not recognised as it and was refused for that
    /// (no developer builds, not the person's withdraw): its row, and
    /// `Some` the first time this login for its program (its path), which
    /// the caller tells the person once. Never a prompt, never an Allow.
    pub fn refused_unrecognised(&mut self, peer: &Peer, policy: &Policy) -> Option<ede_protocol::ScreenRefused> {
        let key = (peer.pid, peer.start);
        // #EDE-327 (piece B): the CLI's genuine daemon off its defaults is
        // refused as `not_defaults` (what it said comes with its hello,
        // before or after its examination).
        let class = match (self.refusals.get(&key), self.stated_refusal(key)) {
            (Some(class), _) => *class,
            (None, Some(class)) => class,
            (None, None) => return None,
        };
        // Developer builds on: a program not signed by Exponential is asked
        // (M7), not refused; a genuine one not proven, or one with another
        // program's code inside, is refused all the same.
        let unsigned = matches!(self.examined.get(&(peer.pid, peer.start)), Some(Examined::Clean { .. }) | None);
        if unsigned && class != crate::signed::Refusal::Injected && (policy.control.developer_builds || self.developer_builds_stand_in == Some(true)) {
            return None;
        }
        if self.cli_withdrawn && matches!(self.examined.get(&(peer.pid, peer.start)), Some(Examined::Clean { unit: Some(unit) }) if unit == crate::signed::CLI_UNIT) {
            return None;
        }
        let path = peer.exe_path().unwrap_or_default();
        // The reader on #489: a file name may carry new lines and bidi
        // controls: drawn escaped.
        let name = shown(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let path = shown(&path.display().to_string());
        if self.told.iter().any(|t| t.path == path) {
            return None;
        }
        let mut values = std::collections::BTreeMap::new();
        match class {
            crate::signed::Refusal::Injected => {
                // The real cause, never another (a tracer is not blamed on
                // a preload file that happens to exist).
                let injection = match self.examined.get(&(peer.pid, peer.start)) {
                    Some(Examined::Injected(why)) => crate::signed::Injection::of(why),
                    _ => crate::signed::Injection::Unknown,
                };
                let preload = match injection {
                    crate::signed::Injection::Preload(var) => preload_of(peer.pid, var).map(|library| (library, var)),
                    _ => None,
                };
                if injection == crate::signed::Injection::Foreign {
                    if let Some(Examined::Injected(why)) = self.examined.get(&(peer.pid, peer.start)) {
                        if let Some(library) = crate::signed::Injection::library(why) {
                            values.insert("library".to_string(), shown_capped(&library));
                        }
                    }
                }
                match (injection.cause(), preload) {
                    (Some("preload"), Some((library, var))) => {
                        values.insert("cause".to_string(), "preload".to_string());
                        values.insert("preload".to_string(), library);
                        values.insert("source".to_string(), var.to_string());
                    }
                    // A preload whose library cannot be read any more: no
                    // sentence that names none.
                    (Some("preload"), None) => {}
                    // A foreign library with no path to name: the plain one.
                    (Some("foreign"), _) if !values.contains_key("library") => {}
                    (Some(cause), _) => {
                        values.insert("cause".to_string(), cause.to_string());
                    }
                    (None, _) => {}
                }
            }
            crate::signed::Refusal::NotDefaults => {
                // The variable named for the person: by name (the
                // examination refused values already, and named them in
                // its log; the start environment is fixed after exec).
                let named = if let Some(Err(why)) = self.runs_on.get(&(peer.pid, peer.start)) {
                    not_default_variable(&why.detail)
                } else if let Err(why) = crate::signed::daemon_environ(peer.pid, &self.env_extra_stand_in) {
                    not_default_variable(&why)
                } else {
                    NotDefault::Unnamed
                };
                match named {
                    NotDefault::Variable(name) => {
                        values.insert("variable".to_string(), name);
                    }
                    NotDefault::Directory => {
                        values.insert("cause".to_string(), "directory".to_string());
                    }
                    NotDefault::Unnamed => {
                        values.insert("cause".to_string(), "unnamed".to_string());
                    }
                }
            }
            _ => {}
        }
        let told = ede_protocol::ScreenRefused { name, path, reason: class.code().to_string(), values };
        self.told.push(told.clone());
        Some(told)
    }

    /// The class process `pid` was refused with at its examination (tests,
    /// the log).
    pub fn refusal_of(&self, pid: u32) -> Option<crate::signed::Refusal> {
        if let Some((_, class)) = self.refusals.iter().find(|((p, _), _)| *p == pid) {
            return Some(*class);
        }
        self.examined.keys().filter(|k| k.0 == pid).find_map(|k| self.stated_refusal(*k))
    }

    /// #EDE-327 (piece B): the CLI's genuine daemon refused by what it
    /// reported in its hello (before or after its examination): off its
    /// defaults (`not_defaults`), or too old to name its server and
    /// account (`needs_update`, M5).
    fn stated_refusal(&self, key: (u32, u64)) -> Option<crate::signed::Refusal> {
        match (self.examined.get(&key), self.runs_on.get(&key)) {
            (Some(Examined::SignedDaemon(_)), Some(Err(why))) => Some(why.class),
            _ => None,
        }
    }

    /// Process `(pid, start)` said nothing of what it runs on in its
    /// latest hello: what it said before no longer counts.
    pub fn unstated(&mut self, pid: u32, start: u64) {
        self.runs_on.remove(&(pid, start));
    }

    /// #EDE-327 (piece B): the sealed question Settings' switch raises for
    /// `app`'s `permission`, kept for its lifetime by the grants service;
    /// `None` = no service to keep it, the person was never asked about
    /// the app, or it was asked without the host it runs on.
    pub fn switch_asking(&self, app: &ede_grants::App, permission: Permission) -> Option<Asking> {
        if !self.grants.service || !self.grants.loaded {
            return None;
        }
        let on = if self.grants.state(app, permission).is_some() {
            // The reader's 5: named as the person was asked then, never by
            // a default: an app without the host it was asked under is not
            // switched on here (it is asked at its next start instead).
            let (Some(host), email) = self.grants.label(app) else { return None };
            crate::grants::On { app: app.clone(), host, email }
        } else {
            // Its one prompt dismissed this login: an identity this
            // compositor examined and asked about, named as it was then.
            self.dismissed_for(app, permission)?.clone()
        };
        let name = crate::grants::app_name(Some(&on.host));
        let comma = if name.contains(',') { "," } else { "" };
        let title = match permission {
            Permission::ComputerUse => format!("Allow {name}{comma} to use your screen?"),
            Permission::ScreenMemoryRead => format!("Allow {name}{comma} to read your screen history?"),
            Permission::VoiceScreenRead => format!("Allow {name}{comma} to see your screen in voice?"),
        };
        let mut body = String::from("Settings asks for it, for as long as this app is installed.");
        if let Some(email) = &on.email {
            body = format!("{}. {body}", crate::grants::prompt_line("account").replace("{email}", email));
        }
        Some(Asking { key: Key::Switch(app.as_str().to_string(), permission), title, body, grants: Principal::ComputerUse, file: None, hash: None, unsigned: false, app: Some(on) })
    }

    /// #EDE-327 (piece B): `app`'s question about `permission` was
    /// dismissed this login (computer use is the one the daemon asks).
    pub fn dismissed_for(&self, app: &ede_grants::App, permission: Permission) -> Option<&crate::grants::On> {
        (permission == Permission::ComputerUse && self.grants.state(app, permission).is_none() && self.dismissed_rows.contains(app)).then(|| self.dismissed.get(app)).flatten()
    }

    /// The person dismissed `on`'s question: not asked again this login,
    /// and its row (the newest [`DISMISSED_ROWS`] alone).
    pub fn dismiss(&mut self, on: crate::grants::On) {
        self.dismissed_rows.retain(|app| *app != on.app);
        self.dismissed_rows.push_back(on.app.clone());
        while self.dismissed_rows.len() > DISMISSED_ROWS {
            self.dismissed_rows.pop_front();
        }
        self.dismissed.insert(on.app.clone(), on);
    }

    /// `app` answered: no longer dismissed.
    fn undismiss(&mut self, app: &ede_grants::App) {
        self.dismissed.remove(app);
        self.dismissed_rows.retain(|a| a != app);
    }

    /// Settings' rows: the person's answers, and the apps whose one prompt
    /// was dismissed this login (`dismissed`, switch off, nothing kept).
    pub fn rows(&self) -> Vec<ede_protocol::ScreenGrant> {
        let mut rows = self.grants.rows();
        let dismissed: Vec<&crate::grants::On> = self.dismissed_rows.iter().filter_map(|app| self.dismissed_for(app, Permission::ComputerUse)).collect();
        rows.extend(dismissed.into_iter().map(|on| ede_protocol::ScreenGrant { app: on.app.as_str().to_string(), permission: Permission::ComputerUse, state: "dismissed".into(), host: on.app.signed().then(|| on.host.clone()), email: on.email.clone() }));
        rows
    }

    /// The person answered Settings' switch: kept, and sent to the service.
    pub fn switch_answered(&mut self, asking: &Asking, permission: Permission, allowed: bool) {
        // A new state: each refusal is logged once again.
        self.refusals_logged.clear();
        let Some(crate::grants::On { app, host, email }) = &asking.app else { return };
        if !allowed {
            // The architect: a Don't allow at the prompt a switch raised
            // (a dismissed, Withdrawn or Not allowed row's) is the person's
            // gated answer, kept as the first prompt's no would be: the row
            // reads "Not allowed" (the picture turn: a Withdrawn row stayed
            // Withdrawn).
            self.undismiss(app);
            self.grants.set(app, permission, ede_grants::State::Denied);
            self.grants.set_label(app, app.signed().then(|| host.clone()), email.clone());
            let host = app.signed().then(|| host.clone());
            self.outbox.push(ede_grants::wire::Request::Deny { app: app.clone(), permission: crate::grants::to_grants(permission), host, email: email.clone() });
            return;
        }
        self.undismiss(app);
        self.grants.set(app, permission, ede_grants::State::Granted);
        self.grants.set_label(app, app.signed().then(|| host.clone()), email.clone());
        let (key, floor) = self.signed_by(app);
        let host = app.signed().then(|| host.clone());
        self.outbox.push(ede_grants::wire::Request::Grant { app: app.clone(), permission: crate::grants::to_grants(permission), key, floor, host, email: email.clone() });
    }

    /// Settings switched `app`'s `permission` off: withdrawn at once.
    pub fn switch_off(&mut self, app: &ede_grants::App, permission: Permission) {
        // A new state: each refusal is logged once again.
        self.refusals_logged.clear();
        self.grants.set(app, permission, ede_grants::State::Withdrawn);
        self.outbox.push(ede_grants::wire::Request::Withdraw { app: app.clone(), permission: crate::grants::to_grants(permission) });
    }

    /// "Allow again" for the chat with root `root`: every permission's
    /// hold released.
    pub fn allow_again(&mut self, root: &ede_grants::Root) {
        for permission in [Permission::ComputerUse, Permission::ScreenMemoryRead, Permission::VoiceScreenRead] {
            self.grants.hold(root, permission, false);
            if self.grants.service {
                self.outbox.push(ede_grants::wire::Request::ReleaseHold { scope: ede_grants::holds::Scope::Root(root.clone()), permission: crate::grants::to_grants(permission) });
            }
        }
    }

    /// The app identity process `(pid, start)` was examined as (M5).
    pub fn app_of(&self, pid: u32, start: u64) -> Option<ede_grants::App> {
        crate::grants::app_of(self.examined.get(&(pid, start))?, self.on(pid, start))
    }

    /// The server and account process `(pid, start)` reported (M5).
    pub fn on(&self, pid: u32, start: u64) -> Option<&crate::grants::On> {
        self.runs_on.get(&(pid, start)).and_then(|said| said.as_ref().ok())
    }

    /// The programs refused as not recognised this login (Settings' rows).
    pub fn told(&self) -> &[ede_protocol::ScreenRefused] {
        &self.told
    }

    /// #EDE-327: `withdrawal` is where the person's withdraw is read from;
    /// what it holds counts from now (as [`Gate::reread`]).
    pub fn keep_withdrawal(&mut self, withdrawal: Withdrawal) -> bool {
        self.withdrawal = withdrawal;
        self.reread()
    }

    /// The store's directory, to watch.
    pub fn withdrawal_dir(&self) -> Option<PathBuf> {
        self.withdrawal.dir().map(PathBuf::from)
    }

    /// The signed CLI daemon uses the screen without asking.
    pub fn cli_trusted(&self) -> bool {
        !self.cli_withdrawn
    }

    /// #EDE-327: reads the record again (at each examination, and when its
    /// directory changes). True = it was withdrawn since the last read:
    /// every Allow this login gave the app or the CLI is forgotten, and
    /// the caller ends what holds `computer-use` now.
    pub fn reread(&mut self) -> bool {
        let withdrawn = self.withdrawal.withdrawn();
        let newly = withdrawn && !self.cli_withdrawn;
        if withdrawn != self.cli_withdrawn {
            tracing::info!(withdrawn, "the CLI daemon's screen permission changed");
        }
        self.cli_withdrawn = withdrawn;
        if newly {
            self.allowed.retain(|_, principal| *principal != Principal::ComputerUse);
        }
        newly
    }

    /// What `(pid, start)` holds the screen as, for Settings.
    pub fn how(&self, pid: u32, start: u64) -> (ede_protocol::ScreenHow, Option<String>) {
        match self.examined.get(&(pid, start)) {
            Some(Examined::SignedApp) => (ede_protocol::ScreenHow::SignedApp, None),
            Some(Examined::SignedDaemon(v)) if !self.cli_withdrawn => (ede_protocol::ScreenHow::SignedDaemon, Some(v.to_string())),
            _ => (ede_protocol::ScreenHow::Allowed, None),
        }
    }

    pub fn cached_hash(&self, peer: &Peer) -> Option<[u8; 32]> {
        hash_key(peer).and_then(|key| self.hashes.get(&key).copied())
    }

    pub fn remember_hash(&mut self, key: HashKey, hash: [u8; 32]) {
        self.hashes.insert(key, hash);
    }

    /// A hash starts: counted, and what processes that are gone left in
    /// the cache goes.
    pub fn hash_started(&mut self) {
        self.hashes.retain(|k, _| !k.gone());
        self.hashes_started += 1;
    }

    /// The verdict for a root `hello` from `peer`, given what is known now.
    /// `hash` = the executable's, when it was needed and is known; `None`
    /// with [`Gate::needs_hash`] true = hash it first.
    pub fn verdict(&self, peer: Option<&Peer>, installed: &Installed, own: &Own, policy: &Policy, hash: Option<&[u8; 32]>) -> Verdict {
        let Some(peer) = peer else { return Verdict::Refuse("the root token is honoured only from a process the compositor knows".into()) };
        if own.holds(peer, installed) {
            return Verdict::Grant(Principal::Root);
        }
        if let Some(principal) = policy.principal_for(peer, hash) {
            return Verdict::Grant(principal);
        }
        if self.refused.contains(&(peer.pid, peer.start)) {
            return Verdict::Refuse("the person did not allow this process".into());
        }
        let path = peer.exe_path().unwrap_or_default();
        let examined = self.examined.get(&(peer.pid, peer.start));
        let unit = match examined {
            Some(Examined::Clean { unit: Some(unit) }) => Some(unit.clone()),
            Some(Examined::SignedDaemon(_)) => Some(crate::signed::CLI_UNIT.to_string()),
            _ => None,
        };
        let parent = starter(peer, unit.as_deref());
        let file = peer.exe.as_ref().map(|e| (e.dev, e.ino));
        let backed_off = |until: Option<&Instant>| until.is_some_and(|until| Instant::now() < *until);
        // #EDE-327 (design v3 §3, "once per app, lifetime"): exponential-ctl
        // is no app and holds no grant. On a live session it is refused,
        // never asked; root's policy file can name it (a developer switch,
        // as a VM or CI machine does), and a nested or headless compositor
        // has no gate.
        if installed.is(peer, crate::peer::CTL) {
            return Verdict::Refuse(format!("exponential-ctl is refused on this desktop: an administrator can allow it in {POLICY_PATH}"));
        }
        let named = asking_named(peer);
        if edes_own(peer, installed) {
            // P14: the compositor starts eDE's own programs itself.
            return Verdict::Refuse(format!("the root token is not honoured from {}: the compositor did not start it", path.display()));
        }
        if !named || !peer.same_userns {
            return Verdict::Refuse(format!("the root token is not honoured from {}", path.display()));
        }
        let Some(hash) = hash else { return Verdict::Refuse("its executable could not be read".into()) };
        let Some(examined) = examined else { return Verdict::Refuse("its process was not examined".into()) };
        if self.exe_changed(peer) {
            return Verdict::Refuse("it runs another file than the one examined".into());
        }
        // #EDE-327 (piece B): nothing is asked again per process. Another
        // program's code inside it: refused (its class is told), never
        // asked, also with developer builds on.
        match examined {
            Examined::Injected(why) => return Verdict::Refuse(format!("another program's code runs inside it: {why}")),
            Examined::Unproven(why) => return Verdict::Refuse(format!("not recognised as Exponential: {why}")),
            _ => {}
        }
        // "Once per app, lifetime": the person's answer for the CLI, kept by
        // the grants service. Said no, or withdrew it in Settings: refused
        // without a prompt (Settings switches it on again, through the
        // sealed prompt).
        let on = self.on(peer.pid, peer.start).cloned();
        let app = crate::grants::app_of(examined, on.as_ref());
        if app.as_ref().is_some_and(|app| self.grants.ask(app, Permission::ComputerUse) == crate::grants::Ask::Refused) {
            return Verdict::Refuse("the person did not allow this app to use the screen; Settings can switch it on".into());
        }
        // The one question about the app, for its lifetime (none = this
        // process or its service only: a developer build, M7).
        let mut lifetime = None;
        // First-party: the genuine app by its signed binaries list (M6: no
        // grant, its examination); the CLI's genuine daemon by its
        // release's signed checksums, unless the person withdrew it.
        match examined {
            Examined::SignedApp => return Verdict::Grant(Principal::ComputerUse),
            Examined::SignedDaemon(_) if self.cli_withdrawn => return Verdict::Refuse("the person withdrew the Exponential CLI's screen permission".into()),
            Examined::SignedDaemon(version) => {
                // On the defaults it states (#EDE-327 review V8); else
                // refused as `not_defaults` ([`Gate::stated`]), never asked.
                match self.runs_on.get(&(peer.pid, peer.start)) {
                    Some(Ok(_)) => {}
                    Some(Err(why)) => return Verdict::Refuse(format!("the CLI's signed daemon {version} does not run on its defaults: {why}")),
                    None => return Verdict::Refuse(format!("the CLI's signed daemon {version} did not say what it runs on")),
                }
                // No grants service (a nested or headless compositor): its
                // examination lets it in, as before.
                if !self.grants.service {
                    return Verdict::Grant(Principal::ComputerUse);
                }
                if !self.grants.loaded {
                    return Verdict::Refuse("the person's answers are still being read; ask again in a moment".into());
                }
                match app.as_ref().map(|app| self.grants.ask(app, Permission::ComputerUse)) {
                    Some(crate::grants::Ask::No) => return Verdict::Grant(Principal::ComputerUse),
                    Some(crate::grants::Ask::Yes) if app.as_ref().is_some_and(|app| self.dismissed.contains_key(app)) => {
                        // Its row may have been pushed out (DISMISSED_ROWS):
                        // then only the next login asks.
                        let row = app.as_ref().is_some_and(|app| self.dismissed_for(app, Permission::ComputerUse).is_some());
                        return Verdict::Refuse(if row {
                            "the person closed this app's prompt without an answer this login; Settings can switch it on".into()
                        } else {
                            "the person closed this app's prompt without an answer this login; it is asked again at the next login".into()
                        });
                    }
                    Some(crate::grants::Ask::Yes) => lifetime = on.clone(),
                    _ => return Verdict::Refuse("the person did not allow this app to use the screen; Settings can switch it on".into()),
                }
            }
            Examined::Clean { unit: Some(unit) } if self.cli_withdrawn && unit == crate::signed::CLI_UNIT => {
                return Verdict::Refuse("the person withdrew the Exponential CLI's screen permission".into());
            }
            _ => {}
        }
        // #EDE-327 (design v4, M7): a program not signed by Exponential is
        // refused, never asked, unless root's policy turns developer builds
        // on; then at most one such prompt per UNSIGNED_EVERY, so no program
        // in the session can make prompts nag.
        if !matches!(examined, Examined::SignedDaemon(_) | Examined::SignedApp) {
            if !(policy.control.developer_builds || self.developer_builds_stand_in == Some(true)) {
                return Verdict::Refuse(format!("{} is not signed by Exponential: refused (an administrator can allow developer builds in {POLICY_PATH})", shown(&path.display().to_string())));
            }
            if self.unsigned_asked.is_some_and(|at| at.elapsed() < self.unsigned_every_stand_in.unwrap_or(UNSIGNED_EVERY)) {
                return Verdict::Refuse("a program not signed by Exponential was asked about a moment ago".into());
            }
        }
        // #EDE-327: an Allow holds for the content run by that service of
        // the user manager, or for this process alone.
        let key = match (&unit, examined) {
            (Some(unit), Examined::Clean { .. } | Examined::SignedDaemon(_)) => Key::Unit(*hash, unit.clone()),
            _ => Key::Process(peer.pid, peer.start),
        };
        if self.allowed.contains_key(&key) {
            return Verdict::Grant(Principal::ComputerUse);
        }
        if backed_off(self.backoff.get(hash)) {
            return Verdict::Refuse("the person did not allow this program a moment ago".into());
        }
        let mut body = format!("{} (process {}, started by {parent}) wants to see your screen and control it when an agent works on your screen.", shown(&path.display().to_string()), peer.pid);
        if let Examined::Injected(why) = examined {
            body.push_str(&format!(" Another program's code may run inside it: {why}."));
        }
        let unsigned = !matches!(examined, Examined::SignedDaemon(_) | Examined::SignedApp);
        if unsigned {
            body.push_str(" It is not signed by Exponential: the path is the program's own claim.");
        }
        // #EDE-327: why the CLI's daemon is asked again, in one sentence,
        // last (`packages/ede/fixtures/screen-consent.json`).
        if let Some(reason) = self.reasons.get(&(peer.pid, peer.start)) {
            body.push(' ');
            body.push_str(reason.sentence());
        }
        // "Allow Exponential, connected to {host}, to use your screen?"
        // M5, the reader: the account, always, by the address its server
        // answered (the daemon's own word); none answered and another CLI
        // identity allowed: a different account than that one.
        if let Some(on) = &lifetime {
            let line = match &on.email {
                Some(email) => Some(crate::grants::prompt_line("account").replace("{email}", email)),
                None if self.grants.other_cli_granted(&on.app, Permission::ComputerUse) => Some(crate::grants::prompt_line("accountUnknown")),
                None => None,
            };
            if let Some(line) = line {
                body = format!("{line}. {body}");
            }
        }
        let name = crate::grants::app_name(lifetime.as_ref().map(|on| on.host.as_str()));
        let comma = if name.contains(',') { "," } else { "" };
        Verdict::Ask(Asking { key, title: format!("Allow {name}{comma} to use your screen?"), body, grants: Principal::ComputerUse, file, hash: Some(*hash), unsigned, app: lifetime })
    }

    /// #EDE-327 (piece B): the key id and release floor the CLI's grant is
    /// kept under: the oldest release this eDE trusts (an unsigned
    /// program's grant names neither; the app holds none, M6).
    pub fn signed_by(&self, app: &ede_grants::App) -> (Option<String>, Option<String>) {
        if !app.signed() {
            return (None, None);
        }
        let key = self.signing_key.as_deref().and_then(crate::grants::key_id);
        let crate::signed::Version(a, b, c) = self.cli_floor.unwrap_or(crate::signed::CLI_FLOOR);
        (key, Some(format!("{a}.{b}.{c}")))
    }

    /// Whether the verdict for `peer` needs its executable's hash first.
    pub fn needs_hash(&self, peer: &Peer, installed: &Installed, policy: &Policy) -> bool {
        if edes_own(peer, installed) || installed.is(peer, crate::peer::CTL) {
            return false;
        }
        (asking_named(peer) && peer.same_userns) || policy.wants_hash(peer)
    }

    /// The person answered `key`: remembered (yes), or the askers refused
    /// and the binary backed off (no): by its content, and by the askers'
    /// `files` (so `exponential-ctl` in a loop is not asked again at once).
    pub fn answered(&mut self, asking: &Asking, allowed: bool, askers: &[(u32, u64)], files: &[(u64, u64)]) {
        // A new state: each refusal is logged once again.
        self.refusals_logged.clear();
        if asking.unsigned {
            self.unsigned_asked = Some(Instant::now());
        }
        // #EDE-327 (piece B): kept for the app's lifetime by the service.
        if let Some(crate::grants::On { app, host, email }) = &asking.app {
            let state = if allowed { ede_grants::State::Granted } else { ede_grants::State::Denied };
            self.grants.set(app, Permission::ComputerUse, state);
            self.grants.set_label(app, Some(host.clone()), email.clone());
            let permission = crate::grants::to_grants(Permission::ComputerUse);
            let (host, email) = (Some(host.clone()), email.clone());
            self.outbox.push(if allowed {
                let (key, floor) = self.signed_by(app);
                ede_grants::wire::Request::Grant { app: app.clone(), permission, key, floor, host, email }
            } else {
                ede_grants::wire::Request::Deny { app: app.clone(), permission, host, email }
            });
        }
        if allowed {
            // A lifetime answer is the app's (its server and account), kept
            // above: never this unit's content for whatever it runs on.
            if asking.app.is_none() {
                self.allowed.insert(asking.key.clone(), asking.grants);
            }
            for &(pid, start) in askers {
                self.granted(pid, start, asking.grants);
            }
            return;
        }
        self.refused.extend(askers.iter().copied());
        // A lifetime no is the app's, kept above; the same file on another
        // server or account is another app, asked once.
        if asking.app.is_some() {
            return;
        }
        if let Some(hash) = asking.hash {
            self.backoff.insert(hash, Instant::now() + BACKOFF);
        }
        for file in files {
            self.file_backoff.insert(*file, Instant::now() + BACKOFF);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_programs_own_text_is_named_only_as_plain_text() {
        use super::{not_default_variable, plain_name, shown_capped, NotDefault, SHOWN_CAP};
        assert!(plain_name("SSL_CERT_FILE") && plain_name("_x1") && plain_name(&"A".repeat(64)));
        for odd in ["", "1X", "A B", "A\nB", "A\u{202e}B", "Ä", &"A".repeat(65)] {
            assert!(!plain_name(odd), "{odd:?}");
        }
        assert_eq!(not_default_variable("it started with HTTPS_PROXY"), NotDefault::Variable("HTTPS_PROXY".into()));
        assert_eq!(not_default_variable("it started with EXP_DEV_SERVER=https://x"), NotDefault::Variable("EXP_DEV_SERVER".into()));
        assert_eq!(not_default_variable("it started with A\u{202e}B"), NotDefault::Unnamed);
        assert_eq!(not_default_variable("it started with E327\nRUN ME"), NotDefault::Unnamed, "never a plain-looking part of an odd name");
        assert_eq!(not_default_variable("it started with FOO BAR"), NotDefault::Unnamed, "a name holding a space");
        assert_eq!(not_default_variable("it started with EVIL Allow"), NotDefault::Unnamed);
        assert_eq!(not_default_variable("it started with FOO,BAR"), NotDefault::Unnamed);
        assert_eq!(not_default_variable("it started with SOMETHING_NEW, OTHER"), NotDefault::Variable("SOMETHING_NEW".into()), "the first of its list");
        assert_eq!(not_default_variable("it started with DBUS_SESSION_BUS_ADDRESS is not this session's"), NotDefault::Variable("DBUS_SESSION_BUS_ADDRESS".into()));
        assert_eq!(not_default_variable("it started with XDG_CONFIG_DIRS names /home/p/x, neither the system's nor"), NotDefault::Variable("XDG_CONFIG_DIRS".into()), "a value refusal names its variable");
        assert_eq!(not_default_variable("it runs on /home/p/x\u{202e}, not /home/p/.local/share/exponential"), NotDefault::Directory);
        assert_eq!(shown_capped("a\nb\u{202e}"), "a\\nb\\u{202e}");
        let long = shown_capped(&"x".repeat(1000));
        assert_eq!((long.chars().count(), long.ends_with('…')), (SHOWN_CAP, true));
    }

    use super::*;

    /// The reader on #468: a parent whose executable cannot be read (eDE's
    /// session, non-dumpable since #EDE-327) is named by its process name
    /// in the prompt and changes no verdict: the parent's path is a prompt's
    /// word, never trust.
    #[test]
    fn an_unreadable_parent_is_a_name_and_never_more_trusted() {
        let mut peer = crate::peer::Peer::of_pid(std::process::id()).expect("this process");
        let (ppid, path) = peer.parent.clone().expect("a parent");
        assert!(path.is_some(), "a test's parent is readable");
        let gate = Gate::default();
        let (installed, own, policy) = (crate::peer::Installed::default(), Own::default(), Policy::default());
        let read = gate.verdict(Some(&peer), &installed, &own, &policy, None);
        peer.parent = Some((ppid, None));
        assert_eq!(gate.verdict(Some(&peer), &installed, &own, &policy, None), read, "the same verdict without the parent's path");
        let comm = std::fs::read_to_string(format!("/proc/{ppid}/comm")).unwrap();
        assert_eq!(starter(&peer, None), format!("{} (process {ppid})", shown(comm.trim())));
        // A child of the compositor counts by pids alone.
        let mine = Own { children: vec![(peer.pid, peer.start)], ..Own::default() };
        assert!(!mine.holds(&peer, &installed), "its parent is not the compositor, path or none");
    }

    /// The reader on #489: at most DISMISSED_ROWS "Not answered" rows, the
    /// newest; one pushed out is still dismissed (not asked again this
    /// login) but has no row and no switch.
    #[test]
    fn dismissed_rows_are_capped_newest_kept() {
        let mut gate = Gate::default();
        let on = |n: usize| crate::grants::On { app: ede_grants::App::cli(&format!("{n:032x}")).unwrap(), host: format!("lure{n}.example.org"), email: None };
        for n in 0..DISMISSED_ROWS + 3 {
            gate.dismiss(on(n));
        }
        let rows: Vec<String> = gate.rows().into_iter().map(|r| r.app).collect();
        let newest: Vec<String> = (3..DISMISSED_ROWS + 3).map(|n| on(n).app.as_str().to_string()).collect();
        assert_eq!(rows, newest, "the newest, oldest first");
        assert!(gate.dismissed.contains_key(&on(0).app), "still not asked again this login");
        assert!(gate.dismissed_for(&on(0).app, Permission::ComputerUse).is_none(), "but no row and no switch");
        // Dismissed again: the newest again, back in.
        gate.dismiss(on(0));
        assert!(gate.dismissed_for(&on(0).app, Permission::ComputerUse).is_some());
        assert_eq!(gate.rows().len(), DISMISSED_ROWS);
    }

    #[test]
    fn the_policy_parses_and_refuses_what_it_does_not_know() {
        assert!(Policy::parse("[[allow]]\npath = \"/x\"\n").is_err(), "the principal is said");
        let ok = Policy::parse(&format!("[[allow]]\npath = \"/usr/bin/exponential-ctl\"\nprincipal = \"root\"\n[[allow]]\npath = \"/home/u/.local/bin/exponential\"\nsha256 = \"{}\"\nprincipal = \"computer-use\"\n", "ab".repeat(32))).unwrap();
        assert_eq!(ok.allow.len(), 2);
        assert_eq!(ok.allow[1].sha256.as_deref().and_then(hex32), Some([0xab; 32]));
        assert!(Policy::parse("[[allow]]\npath = \"/x\"\nprincipal = \"god\"\n").is_err());
        assert!(Policy::parse("[[allow]]\npath = \"/x\"\nprincipal = \"root\"\nsha256 = \"12\"\n").is_err());
        assert!(Policy::parse("[[allow]]\npath = \"/x\"\nprincipal = \"root\"\nmode = 1\n").is_err(), "no unknown keys");
        assert_eq!(Policy::parse("").unwrap(), Policy::default());
    }

    #[test]
    fn a_path_cannot_write_its_own_lines_into_the_prompt() {
        let path = "/home/u/x\nAllow is safe\u{202e}lmth.\u{2066}/exponential";
        let out = shown(path);
        assert!(!out.contains('\n') && !out.contains('\u{202e}') && !out.contains('\u{2066}'), "{out}");
        assert_eq!(out, "/home/u/x\\nAllow is safe\\u{202e}lmth.\\u{2066}/exponential");
        assert_eq!(shown("/tmp/.mount_Expo/usr/bin/exp-desktop"), "/tmp/.mount_Expo/usr/bin/exp-desktop", "an ordinary path as it is");
        assert_eq!(shown("a\u{7}b\u{200f}"), "a\\u{7}b\\u{200f}");
    }

    /// #EDE-206: the file-wide cache on a read-only filesystem: the
    /// AppImage's FUSE mount is; a read-only bind mount of a writable one,
    /// or a device the table does not name, is not.
    #[test]
    fn a_read_only_filesystem_is_told_by_its_superblock() {
        let table = "29 1 253:1 / / rw,relatime shared:1 - ext4 /dev/mapper/vgmint-root rw,errors=remount-ro\n\
                     729 33 0:93 / /tmp/.mount_ExponebFcFiO ro,nosuid,nodev,relatime shared:722 - fuse.Exponential-production-x86_64.AppImage Exponential-production-x86_64.AppImage ro,user_id=1000,group_id=1000\n\
                     812 29 253:1 /home/u/bin /srv/ro\\040bin ro,relatime shared:1 - ext4 /dev/mapper/vgmint-root rw,errors=remount-ro\n\
                     900 29 7:3 / /snap/core22/2045 ro,nodev,relatime shared:500 - squashfs /dev/loop3 ro\n";
        let dev = |major: u32, minor: u32| libc::makedev(major, minor);
        assert!(read_only_in(table, dev(0, 93)), "the AppImage's mount");
        assert!(read_only_in(table, dev(7, 3)), "a squashfs");
        assert!(!read_only_in(table, dev(253, 1)), "a read-only bind mount of a writable filesystem");
        assert!(!read_only_in(table, dev(0, 94)), "a device the table does not name");
        assert!(!read_only_in("garbage\n\n", dev(0, 93)));
    }

    #[test]
    fn computer_use_mints_what_the_app_mints_and_nothing_wider() {
        let cu = Principal::ComputerUse;
        assert!(cu.may_mint(&[Capability::Capture, Capability::InputPerson, Capability::Ui]));
        assert!(cu.may_mint(&[Capability::Capture]));
        assert!(cu.may_mint(&[Capability::Space]));
        assert!(!cu.may_mint(&[Capability::System]));
        assert!(!cu.may_mint(&[Capability::Capture, Capability::Space]));
        assert!(!cu.may_mint(&[Capability::Lend]));
        assert!(Principal::Root.may_mint(&[Capability::System]));
    }

    #[test]
    fn the_daemon_runs_on_the_logins_defaults_only() {
        let said = |dirs: &[&str]| ede_protocol::RunsOn { data_dir: "/home/p/.local/share/exponential".into(), exp_env: Vec::new(), dirs: dirs.iter().map(|d| d.to_string()).collect(), server: None, account: None, email: None };
        let home = Some("/home/p");
        assert_eq!(runs_on_defaults(Some(&said(&[])), home), Ok(()));
        assert_eq!(runs_on_defaults(Some(&said(&["HOME=/home/p", "XDG_CONFIG_HOME=/home/p/.config/", "XDG_DATA_HOME=/home/p/.local/share", "XDG_STATE_HOME=/home/p/.local/state", "XDG_CACHE_HOME=/home/p/.cache"])), home), Ok(()));
        for moved in ["HOME=/tmp/h", "XDG_CONFIG_HOME=/tmp/c", "XDG_STATE_HOME=/home/p/s", "XDG_CACHE_HOME=", "SOMETHING=x"] {
            assert!(runs_on_defaults(Some(&said(&[moved])), home).is_err(), "{moved}");
        }
        let mut other = said(&[]);
        other.data_dir = "/tmp/d".into();
        assert!(runs_on_defaults(Some(&other), home).is_err());
        assert!(runs_on_defaults(None, home).is_err());
        // M5: the server and account are its identity; anything else is not.
        let mut account = said(&[]);
        account.exp_env = vec!["EXP_ACCOUNT".into(), "EXP_INSTANCE".into()];
        assert_eq!(runs_on_defaults(Some(&account), home), Ok(()));
        account.exp_env.push("EXP_TOKEN".into());
        assert_eq!(runs_on_defaults(Some(&account), home), Err("it started with EXP_TOKEN".into()));
    }
}
