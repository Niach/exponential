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
//! - The root-owned `exponential-ctl`: the sealed consent for every ctl
//!   process (D3 a); on Allow, root for that process.
//! - The genuine Exponential app, told by its signed binaries list
//!   ([`crate::signed`]): the `computer-use` principal, no prompt.
//! - Any other executable named `exp-desktop` or `exponential` (the app's, inside
//!   its AppImage mount, and the CLI's; both the person's own files): the
//!   sealed consent at its first `hello` per login and content hash (the
//!   path is shown, never the key: an AppImage mounts at a new path every
//!   start). On Allow, the `computer-use` principal ([`Principal`]).
//! - Anything else: refused, no prompt.
//!
//! The asking `hello` gets its reply when the person answers; later ones of
//! the same binary wait for the same answer, one prompt is open at a time.
//! A no refuses the process that asked for good and the binary for
//! [`BACKOFF`]. Nothing is written to disk: a new login asks again.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use ede_protocol::Capability;
use serde::Deserialize;

use crate::peer::{Installed, Peer};

/// The policy file: root-owned, writable by root only, or it is ignored.
pub const POLICY_PATH: &str = "/etc/exponential-desktop/control.toml";

/// After a "Don't allow", the same binary is not asked again sooner.
pub const BACKOFF: Duration = Duration::from_secs(60);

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

/// #EDE-327 (Danny: asked once per app, for its lifetime): what an app may
/// hold. Wire names `computerUse`, `screenMemoryRead`, `voiceScreenRead`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Permission {
    /// See and control the person's screen for its runs.
    ComputerUse,
    /// Its screen memory reads the person's screen.
    ScreenMemoryRead,
    /// Voice may read the person's screen.
    VoiceScreenRead,
}

impl Permission {
    /// The wire name.
    pub fn name(self) -> &'static str {
        match self {
            Permission::ComputerUse => "computerUse",
            Permission::ScreenMemoryRead => "screenMemoryRead",
            Permission::VoiceScreenRead => "voiceScreenRead",
        }
    }
}

/// Row 1 of design v3's 3.3' (#EDE-172): who gets root with no prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Own {
    /// The compositor itself and a test's stand-ins.
    pub pids: Vec<u32>,
    /// The children the compositor started (its helpers, the lock client):
    /// theirs only while the compositor is the
    /// process's parent (a pid used again is someone else's).
    pub children: Vec<u32>,
    /// eDE's installed binaries by file ([`Installed`]) too: only while the
    /// session's units start them. With `[session] helpers = "compositor"`
    /// (P14) they are the compositor's children and hold their channel.
    pub by_file: bool,
}

impl Own {
    /// `peer` is the compositor's own (no prompt, root).
    pub fn holds(&self, peer: &Peer, installed: &Installed) -> bool {
        let parent = peer.parent.as_ref().map(|(pid, _)| *pid);
        self.pids.contains(&peer.pid) || (self.children.contains(&peer.pid) && parent == Some(std::process::id())) || (self.by_file && edes_own(peer, installed))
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
}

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

/// What an answer is remembered by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// The app or the CLI: by the executable's content (SHA-256), per login.
    Binary([u8; 32]),
    /// `exponential-ctl`: by the process (pid and start), for its life.
    Process(u32, u64),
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
    /// from here.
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
    /// Answers given this login.
    allowed: HashSet<Key>,
    /// Processes the person refused: refused for their life.
    refused: HashSet<(u32, u64)>,
    /// A binary refused lately is not asked again before this: by its
    /// content (the app's, the CLI's) and by its file (`exponential-ctl`).
    backoff: HashMap<[u8; 32], Instant>,
    file_backoff: HashMap<(u64, u64), Instant>,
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
    /// Tests: questions go here instead of to a prompt.
    pub stand_in: Option<std::sync::mpsc::Sender<StandIn>>,
    /// `--consent-answer` (a headless or nested test compositor): the
    /// person's answer to every question, without a prompt.
    pub answer_with: Option<bool>,
    /// The key the app's signed binaries list verifies under
    /// ([`crate::signed`]; the build's pinned one, a test's own): none =
    /// the app is asked.
    pub signing_key: Option<String>,
    /// Processes checked against their signed list ([`crate::signed::check`]):
    /// passed or not, for their life.
    signed: HashMap<(u32, u64), bool>,
    /// The checks being run, per process, and the hellos waiting for each.
    pub checking: HashMap<(u32, u64), Vec<(u64, u64)>>,
    /// #EDE-327 (stand-in for the permission's store): the processes that
    /// said `hello` with the root token and were bound, and as what.
    bound: HashMap<(u32, u64), Principal>,
    /// How many checks were started (tests).
    pub checks_started: u32,
}

impl std::fmt::Debug for Gate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gate").field("on", &self.on).field("allowed", &self.allowed.len()).field("waiting", &self.waiting.len()).field("open", &self.open).finish()
    }
}

impl Gate {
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

    /// Whether `peer`'s hello waits for the signed-list check first: a key
    /// is pinned, the executable is the app's or the CLI's name (hashed
    /// already) and this process was not checked yet.
    pub fn needs_signed_check(&self, peer: &Peer, installed: &Installed, hash: Option<&[u8; 32]>) -> bool {
        self.signing_key.is_some()
            && hash.is_some()
            && asking_named(peer)
            && !edes_own(peer, installed)
            && !installed.is(peer, crate::peer::CTL)
            && !self.signed.contains_key(&(peer.pid, peer.start))
    }

    /// Process `(pid, start)` was checked against its signed list; what
    /// processes that are gone left goes.
    pub fn checked(&mut self, pid: u32, start: u64, passed: bool) {
        self.signed.retain(|(p, s), _| crate::peer::stat_of(*p).is_some_and(|(now, _)| now == *s));
        self.signed.insert((pid, start), passed);
    }

    /// #EDE-327: process `(pid, start)` was bound to the root grant as
    /// `principal` (its hello); what processes that are gone left goes.
    pub fn bound(&mut self, pid: u32, start: u64, principal: Principal) {
        self.bound.retain(|(p, s), _| crate::peer::stat_of(*p).is_some_and(|(now, _)| now == *s));
        self.bound.insert((pid, start), principal);
    }

    /// Whether the process (pid + start) belongs to an app that holds
    /// `permission`. Never prompts. `(pid, start)` is the asking
    /// connection's peer, never a value an app sends.
    ///
    /// Stand-in until the permission's store (#EDE-327, 6d78e609): Computer
    /// use = the process was bound to the root grant (the first-party app,
    /// one the person allowed, the policy file's, eDE's own); the other two
    /// are held by nobody yet.
    pub fn holds(&self, pid: u32, start: u64, permission: Permission) -> bool {
        match permission {
            Permission::ComputerUse => self.bound.contains_key(&(pid, start)),
            Permission::ScreenMemoryRead | Permission::VoiceScreenRead => false,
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
        let parent = peer.parent.as_ref().and_then(|(_, p)| p.clone()).map(|p| shown(&p.display().to_string())).unwrap_or_else(|| "an unknown program".into());
        let file = peer.exe.as_ref().map(|e| (e.dev, e.ino));
        let backed_off = |until: Option<&Instant>| until.is_some_and(|until| Instant::now() < *until);
        if installed.is(peer, crate::peer::CTL) {
            let key = Key::Process(peer.pid, peer.start);
            if self.allowed.contains(&key) {
                return Verdict::Grant(Principal::Root);
            }
            if backed_off(file.and_then(|f| self.file_backoff.get(&f))) {
                return Verdict::Refuse("the person did not allow exponential-ctl a moment ago".into());
            }
            return Verdict::Ask(Asking {
                key,
                title: "Allow exponential-ctl to control your desktop?".into(),
                body: format!("exponential-ctl (process {}, started by {parent}) wants to see your screen and control your windows and your input.", peer.pid),
                grants: Principal::Root,
                file,
            });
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
        // First-party: the genuine app, by its signed binaries list.
        if self.signed.get(&(peer.pid, peer.start)) == Some(&true) {
            return Verdict::Grant(Principal::ComputerUse);
        }
        let key = Key::Binary(*hash);
        if self.allowed.contains(&key) {
            return Verdict::Grant(Principal::ComputerUse);
        }
        if backed_off(self.backoff.get(hash)) {
            return Verdict::Refuse("the person did not allow this program a moment ago".into());
        }
        Verdict::Ask(Asking {
            key,
            title: "Allow Exponential to use your screen?".into(),
            body: format!("{} (process {}, started by {parent}) wants to see your screen and control it when an agent works on your screen.", shown(&path.display().to_string()), peer.pid),
            grants: Principal::ComputerUse,
            file,
        })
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
    pub fn answered(&mut self, key: &Key, allowed: bool, askers: &[(u32, u64)], files: &[(u64, u64)]) {
        if allowed {
            self.allowed.insert(key.clone());
            return;
        }
        self.refused.extend(askers.iter().copied());
        if let Key::Binary(hash) = key {
            self.backoff.insert(*hash, Instant::now() + BACKOFF);
        }
        for file in files {
            self.file_backoff.insert(*file, Instant::now() + BACKOFF);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EDE-327: the stand-in holds Computer use for a bound process only,
    /// and the other permissions for nobody.
    #[test]
    fn holds_is_the_bound_process_and_computer_use_only() {
        let mut gate = Gate::default();
        let me = std::process::id();
        let start = crate::peer::stat_of(me).expect("this process").0;
        assert!(!gate.holds(me, start, Permission::ComputerUse), "never bound");
        gate.bound(me, start, Principal::ComputerUse);
        assert!(gate.holds(me, start, Permission::ComputerUse));
        assert!(!gate.holds(me, start + 1, Permission::ComputerUse), "another process with the pid");
        assert!(!gate.holds(me, start, Permission::ScreenMemoryRead) && !gate.holds(me, start, Permission::VoiceScreenRead));
        assert_eq!([Permission::ComputerUse.name(), Permission::ScreenMemoryRead.name(), Permission::VoiceScreenRead.name()], ["computerUse", "screenMemoryRead", "voiceScreenRead"]);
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
}
