//! First-party screen consent: the Exponential app needs no "Allow
//! Exponential to use your screen?" when the compositor can tell it is the
//! genuine one.
//!
//! The app is the person's own AppImage (`exp-desktop` in a FUSE mount at a
//! new path each start), not a root-owned file: no path, unit, cgroup or
//! name tells it apart from a copy. What does is a signature. The desktop
//! build (`apps/desktop/scripts/sign-binaries.sh`) puts a list of every ELF
//! file the AppImage ships (`<sha256>  usr/bin/exp-desktop`, its bundled
//! libraries) at [`LIST`], signed with the self-updater's minisign key
//! (EXP-1430). The compositor pins that key ([`pinned_key`]). A process
//! passes ([`check`]) when all of these hold:
//!
//! - its executable's content is the list's `usr/bin/<its name>`;
//! - the list's signature verifies under the pinned key, and its trusted
//!   comment says it is a binaries list (the release feed's
//!   `SHA256SUMS.txt` carries the same key, never that comment);
//! - nothing traces it (`TracerPid` 0), and it was not started with
//!   `LD_PRELOAD` or `LD_AUDIT`;
//! - every file it maps executable is its executable, a root-owned file
//!   (the system's libraries), or a file whose content the list holds (the
//!   AppImage's own libraries). A genuine `exp-desktop` beside a library of
//!   someone else's fails here.
//!
//! Anything that fails is asked as before (#EDE-172's D2a), and so is an
//! older app without a list. What this does not stop, as for
//! [`crate::peer`]: code put into the genuine process later by its parent
//! (ptrace from the process that started it, which Yama's default allows).

use std::{
    collections::HashMap,
    io::Read,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
};

use crate::peer::Exe;

/// The signed list, relative to the AppImage's root (`usr/bin/..`).
pub const LIST: &str = "usr/share/exponential/binaries.sha256";
/// Its minisign signature, beside it.
pub const SIGNATURE: &str = "usr/share/exponential/binaries.sha256.minisig";
/// What the signed trusted comment starts with.
pub const COMMENT: &str = "exponential-binaries ";
/// A list larger than this is not read (the real one is a few KB).
const MAX_LIST: u64 = 1 << 20;

/// The updater's minisign public key this build pins (`EXP_UPDATE_PUBKEY`
/// at build time, as the desktop app's updater): none = every app is asked.
pub fn pinned_key() -> Option<String> {
    option_env!("EXP_UPDATE_PUBKEY").map(str::trim).filter(|k| !k.is_empty()).map(str::to_string)
}

/// A verified binaries list: each file's path and content hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct List {
    entries: Vec<(String, [u8; 32])>,
}

impl List {
    /// `text` signed by `signature` under `key`, with a binaries list's
    /// trusted comment; then parsed (`<hex>  <path>` lines).
    pub fn verified(text: &[u8], signature: &str, key: &str) -> Result<List, String> {
        let key = minisign_verify::PublicKey::from_base64(key.trim()).map_err(|e| format!("the pinned key is invalid ({e})"))?;
        let signature = minisign_verify::Signature::decode(signature).map_err(|e| format!("the list's signature is malformed ({e})"))?;
        // Prehashed signatures only, as the updater.
        key.verify(text, &signature, false).map_err(|e| format!("the list's signature does not verify ({e})"))?;
        if !signature.trusted_comment().starts_with(COMMENT) {
            return Err("the signed file is not a binaries list".into());
        }
        let text = std::str::from_utf8(text).map_err(|_| "the list is not text".to_string())?;
        let mut entries = Vec::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let (hex, path) = line.split_once("  ").ok_or_else(|| format!("a list line is malformed: {line:?}"))?;
            let hash = crate::consent::hex32(hex).ok_or_else(|| format!("a list line is malformed: {line:?}"))?;
            entries.push((path.trim_start_matches('*').to_string(), hash));
        }
        Ok(List { entries })
    }

    /// The list says `path` has the content `hash`.
    pub fn names(&self, path: &str, hash: &[u8; 32]) -> bool {
        self.entries.iter().any(|(p, h)| p == path && h == hash)
    }

    /// Some file of the list has the content `hash`.
    pub fn holds(&self, hash: &[u8; 32]) -> bool {
        self.entries.iter().any(|(_, h)| h == hash)
    }
}

/// Process `pid` (started at `start`, running `exe` whose content hashes
/// to `exe_hash`) is a genuine, untampered Exponential binary under `key`.
/// `Err` = why not (logged; the person is asked).
pub fn check(pid: u32, start: u64, exe: &Exe, exe_hash: &[u8; 32], key: &str) -> Result<(), String> {
    let path = exe.path.to_string_lossy();
    if path.ends_with(" (deleted)") {
        return Err("its executable was replaced while it ran".into());
    }
    let name = exe.path.file_name().and_then(|n| n.to_str()).ok_or("its executable has no name")?;
    // `<root>/usr/bin/<name>`.
    let root = exe.path.parent().filter(|d| d.ends_with("usr/bin")).and_then(Path::parent).and_then(Path::parent).ok_or("its executable is not in a usr/bin")?;
    let list = read_list(root, key)?;
    if !list.names(&format!("usr/bin/{name}"), exe_hash) {
        return Err(format!("its executable is not the signed usr/bin/{name}"));
    }
    untampered(pid, exe, &list)?;
    // Still the process the proc files were read of.
    if crate::peer::stat_of(pid).is_none_or(|(now, _)| now != start) {
        return Err("the process ended".into());
    }
    Ok(())
}

/// #EDE-327: the CLI's daemon. Its binary is the person's own file
/// (`~/.local/bin/exponential`, which any of their programs can replace),
/// so no path, name or stored grant tells it apart. What does is the
/// release's own signed checksums: every `cli-v*` release carries
/// `SHA256SUMS.txt` and its minisign signature under the updater's key
/// (EXP-1430), the trusted comment naming the repository and the tag. The
/// CLI keeps the two files of the version it runs under
/// `<data dir>/cli-release/<version>/` ([`CLI_RELEASES`]); they are signed,
/// so where they lie and who could write there does not matter: a file put
/// there blesses only a binary the key signed. A process passes
/// ([`check_cli`]) when all of these hold:
///
/// - it runs in the user manager's `exponential-daemon.service`, its unit
///   ([`CLI_UNIT`]): a copy started by hand, by another program or a second
///   time elsewhere is asked as before;
/// - its executable's content (read through the process, never the path)
///   is the line of this machine's asset ([`cli_asset`]) in a kept
///   `SHA256SUMS.txt` whose signature verifies under the pinned key, whose
///   trusted comment names a repository of [`CLI_REPOS`] and a `cli-v` tag,
///   at or above eDE's floor ([`CLI_FLOOR`]);
/// - nothing traces it, it was started without `LD_PRELOAD`/`LD_AUDIT`,
///   and it maps no code but its executable and root's files
///   ([`untampered_system`]).
///
/// What this does not stop (README, "the CLI's daemon"): the person's own
/// programs own the user manager's cgroup tree and its units, so one can
/// move a genuine release it started into the unit's cgroup, or edit the
/// unit (a drop-in with other arguments, another data directory). Either
/// buys a genuine, uninjected daemon doing what its configuration says,
/// which any of their programs can already ask of the real one (#EXP-2805).
pub const CLI_UNIT: &str = "exponential-daemon.service";
/// The kept releases' directory under the CLI's data directory.
pub const CLI_RELEASES: &str = "cli-release";
/// The kept checksums and their signature in each version's directory.
pub const CLI_SUMS: &str = "SHA256SUMS.txt";
pub const CLI_SUMS_SIGNATURE: &str = "SHA256SUMS.txt.minisig";
/// The repositories whose CLI releases count (the trusted comment's `repo:`).
pub const CLI_REPOS: &[&str] = &["Niach/exponential"];
/// The oldest CLI release that counts: raised when a release closes a hole
/// an older one has (an old release stays signed for good). #EDE-327: at
/// least the first release that keeps its signed list
/// (`runner::release_manifest`); an older daemon keeps none and is refused
/// as [`Refusal::NeedsUpdate`].
///
/// PLACEHOLDER: 0.14.211 stands in for the first CLI release carrying
/// #287; the release shepherd sets the real one before this lands.
pub const CLI_FLOOR: Version = Version(0, 14, 211);

/// #EDE-327: why a program that claims to be Exponential was refused, as
/// the person is told (Settings' row, one notification per program per
/// login); the sentences are `packages/ede/fixtures/screen-permissions.json`'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Refusal {
    NotSigned,
    NotDaemonService,
    ReleaseListMissing,
    NeedsUpdate,
    /// `kernel.yama.ptrace_scope` is 0: any program of the person's may
    /// attach to it after the check.
    PtraceOpen,
    /// Another program's code runs inside it (a tracer, code written over,
    /// a preload).
    Injected,
    /// The CLI's daemon started with an `EXP_*` variable (or moved
    /// directories) beyond the server and account it is granted with.
    NotDefaults,
}

const PERMISSIONS_FIXTURE: &str = include_str!("../../../../../packages/ede/fixtures/screen-permissions.json");

impl Refusal {
    pub const ALL: [Refusal; 7] = [Refusal::NotSigned, Refusal::NotDaemonService, Refusal::ReleaseListMissing, Refusal::NeedsUpdate, Refusal::PtraceOpen, Refusal::Injected, Refusal::NotDefaults];

    pub fn code(self) -> &'static str {
        match self {
            Refusal::NotSigned => "not_signed",
            Refusal::NotDaemonService => "not_daemon_service",
            Refusal::ReleaseListMissing => "release_list_missing",
            Refusal::NeedsUpdate => "needs_update",
            Refusal::PtraceOpen => "ptrace_open",
            Refusal::Injected => "injected",
            Refusal::NotDefaults => "not_defaults",
        }
    }

    /// The row's and the notification's one sentence.
    pub fn sentence(self) -> &'static str {
        static TABLE: std::sync::OnceLock<std::collections::HashMap<String, String>> = std::sync::OnceLock::new();
        let table = TABLE.get_or_init(|| {
            let v: serde_json::Value = serde_json::from_str(PERMISSIONS_FIXTURE).expect("screen-permissions.json");
            v["refusals"].as_array().into_iter().flatten().filter_map(|r| Some((r["code"].as_str()?.to_string(), r["sentence"].as_str()?.to_string()))).collect()
        });
        table.get(self.code()).map(String::as_str).unwrap_or("")
    }
}

/// A CLI check that failed: the class the person is told, and the detail
/// for the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliRefused {
    pub class: Refusal,
    pub detail: String,
}

impl CliRefused {
    pub fn new(class: Refusal, detail: impl Into<String>) -> CliRefused {
        CliRefused { class, detail: detail.into() }
    }
}

impl std::fmt::Display for CliRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.detail, self.class.code())
    }
}
/// At most this many kept releases are looked at, each file this large.
const MAX_RELEASES: usize = 32;
const MAX_SUMS: u64 = 64 * 1024;

/// A release's `major.minor.patch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u64, pub u64, pub u64);

impl Version {
    /// `0.14.210` (digits only, three parts).
    pub fn parse(text: &str) -> Option<Version> {
        let mut parts = text.split('.').map(|p| (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())).then(|| p.parse::<u64>().ok()).flatten());
        let v = Version(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(v)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// This machine's CLI release asset (`updater::cli_asset_name`).
pub fn cli_asset() -> String {
    format!("exponential-{}-unknown-linux-gnu", std::env::consts::ARCH)
}

/// What a CLI check is held to (the build's; a test's own).
#[derive(Clone, Debug)]
pub struct CliRule {
    pub key: String,
    pub floor: Version,
    pub asset: String,
    /// Where kept releases are looked for; `None` = [`cli_release_dirs`].
    pub dirs: Option<Vec<PathBuf>>,
    /// A test's own binary, which the process may map besides root's files.
    pub mapped: Option<PathBuf>,
}

/// How [`cli_release`] says a verified list does not name the binary.
const NOT_NAMED: &str = "its executable is not release";

/// `text` signed by `signature` under `key` is a CLI release's checksums
/// naming `asset` with the content `hash`, at or above `floor`: its version.
pub fn cli_release(text: &[u8], signature: &str, key: &str, asset: &str, hash: &[u8; 32], floor: Version) -> Result<Version, String> {
    let key = minisign_verify::PublicKey::from_base64(key.trim()).map_err(|e| format!("the pinned key is invalid ({e})"))?;
    let signature = minisign_verify::Signature::decode(signature).map_err(|e| format!("the checksums' signature is malformed ({e})"))?;
    key.verify(text, &signature, false).map_err(|e| format!("the checksums' signature does not verify ({e})"))?;
    let comment = signature.trusted_comment();
    let field = |name: &str| comment.split_whitespace().find_map(|w| w.strip_prefix(name));
    let repo = field("repo:").ok_or("the signed checksums name no repository")?;
    if !CLI_REPOS.contains(&repo) {
        return Err(format!("the signed checksums are {repo}'s"));
    }
    let tag = field("ref:").ok_or("the signed checksums name no release")?;
    let version = tag.strip_prefix("cli-v").and_then(Version::parse).ok_or_else(|| format!("the signed checksums are {tag}'s, no CLI release"))?;
    if version < floor {
        return Err(format!("release {version} is older than {floor}, the oldest this eDE trusts"));
    }
    let text = std::str::from_utf8(text).map_err(|_| "the checksums are not text".to_string())?;
    let named = text.lines().any(|line| {
        line.split_once("  ").is_some_and(|(hex, name)| name.trim_start_matches('*') == asset && crate::consent::hex32(hex).as_ref() == Some(hash))
    });
    if !named {
        return Err(format!("{NOT_NAMED} {version}'s {asset}"));
    }
    Ok(version)
}

/// Where the CLI keeps its releases' checksums: the data directory the
/// process was started with (`EXP_DATA_DIR` in `environ`), else the
/// person's (`$XDG_DATA_HOME/exponential`, the staging build's beside it).
pub fn cli_release_dirs(environ: &[u8]) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = environ.split(|b| *b == 0).find_map(|v| v.strip_prefix(b"EXP_DATA_DIR=")).filter(|d| !d.is_empty()) {
        dirs.push(PathBuf::from(std::ffi::OsStr::from_bytes(dir)).join(CLI_RELEASES));
    }
    let data = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()).map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    if let Some(data) = data {
        for name in ["exponential", "exponential-staging"] {
            dirs.push(data.join(name).join(CLI_RELEASES));
        }
    }
    dirs
}

/// The newest kept release under `dirs` that names `hash` ([`cli_release`]).
/// Refused as [`Refusal::NeedsUpdate`] when no list is kept at all (a CLI
/// before [`CLI_FLOOR`] keeps none) or a release naming it is below
/// `floor`; [`Refusal::ReleaseListMissing`] when valid lists are kept but
/// none names it; [`Refusal::NotSigned`] when no kept list verifies.
pub fn find_cli_release(dirs: &[PathBuf], key: &str, asset: &str, hash: &[u8; 32], floor: Version) -> Result<Version, CliRefused> {
    let mut why = String::from("no signed CLI release is kept");
    let mut found: Option<Version> = None;
    let (mut kept, mut valid, mut below) = (false, false, false);
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        for entry in entries.flatten().take(MAX_RELEASES) {
            kept = true;
            let read = |name: &str| -> Result<Vec<u8>, String> {
                let mut out = Vec::new();
                std::fs::File::open(entry.path().join(name)).and_then(|f| f.take(MAX_SUMS).read_to_end(&mut out)).map_err(|e| format!("{}: {e}", entry.path().join(name).display()))?;
                Ok(out)
            };
            let checked = read(CLI_SUMS).and_then(|text| {
                let signature = String::from_utf8(read(CLI_SUMS_SIGNATURE)?).map_err(|_| "the signature is not text".to_string())?;
                // Held to no floor here: a release naming it below the floor
                // is told apart from no release naming it.
                match cli_release(&text, &signature, key, asset, hash, Version(0, 0, 0)) {
                    Ok(v) if v < floor => {
                        below = true;
                        Err(format!("release {v} is older than {floor}, the oldest this eDE trusts"))
                    }
                    Err(e) if e.starts_with(NOT_NAMED) => {
                        valid = true;
                        Err(e)
                    }
                    other => other,
                }
            });
            match checked {
                Ok(v) => found = found.max(Some(v)),
                Err(e) => why = e,
            }
        }
    }
    let class = if !kept || below {
        Refusal::NeedsUpdate
    } else if valid {
        Refusal::ReleaseListMissing
    } else {
        Refusal::NotSigned
    };
    found.ok_or(CliRefused::new(class, why))
}

/// Process `pid` (started at `start`, running `exe` whose content is
/// `exe_hash`, in cgroup `cgroup`, of `uid`) is the CLI's genuine daemon
/// under `rule`: its release.
pub fn check_cli(pid: u32, start: u64, uid: u32, exe: &Exe, exe_hash: &[u8; 32], cgroup: &str, rule: &CliRule) -> Result<Version, CliRefused> {
    let path = cgroup_path(cgroup);
    if !crate::prompts::in_unit(path, uid, CLI_UNIT) {
        return Err(CliRefused::new(Refusal::NotDaemonService, format!("it runs in {path}, not the user manager's {CLI_UNIT}")));
    }
    // The reader on #489: a library that is neither root's nor signed is
    // code of another program's inside it (`injected`, `foreign`), not a
    // start by another program.
    untampered_system(pid, exe, rule.mapped.as_deref()).map_err(|e| CliRefused::new(if Injection::of(&e) == Injection::Foreign { Refusal::Injected } else { Refusal::NotDaemonService }, e))?;
    let dirs = match &rule.dirs {
        Some(dirs) => dirs.clone(),
        None => cli_release_dirs(&std::fs::read(format!("/proc/{pid}/environ")).unwrap_or_default()),
    };
    let version = find_cli_release(&dirs, &rule.key, &rule.asset, exe_hash, rule.floor)?;
    if crate::peer::stat_of(pid).is_none_or(|(now, _)| now != start) {
        return Err(CliRefused::new(Refusal::NotDaemonService, "the process ended"));
    }
    Ok(version)
}

/// The cgroup v2 path of a `/proc/<pid>/cgroup` text (its `0::` line), or
/// the text itself when it is a path already.
pub fn cgroup_path(cgroup: &str) -> &str {
    cgroup.lines().find_map(|l| l.strip_prefix("0::")).unwrap_or(cgroup).trim()
}

/// The user manager's service (`*.service` under `user@<uid>.service`)
/// a cgroup v2 `path` is, if any: never a scope (a terminal's, a launched
/// app's) and never the manager itself.
pub fn service_unit(path: &str, uid: u32) -> Option<String> {
    let manager = format!("user@{uid}.service");
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let last = *parts.last()?;
    (parts.contains(&manager.as_str()) && last != manager && last.ends_with(".service")).then(|| last.to_string())
}

/// #EDE-327: what was injected into process `pid` from its start: a
/// tracer, or `LD_PRELOAD`/`LD_AUDIT` (the mappings aside).
/// What cannot be read counts as injected (it fails closed).
pub fn injected(pid: u32) -> Option<String> {
    let Ok(status) = std::fs::read_to_string(format!("/proc/{pid}/status")) else { return Some("its status cannot be read".into()) };
    let Some(tracer) = status.lines().find_map(|l| l.strip_prefix("TracerPid:")).map(str::trim) else { return Some("its status has no TracerPid".into()) };
    if tracer != "0" {
        return Some(format!("{TRACED} (by process {tracer})"));
    }
    let Ok(environ) = std::fs::read(format!("/proc/{pid}/environ")) else { return Some("its environment cannot be read".into()) };
    preloads(&environ).map(|var| format!("{STARTED_WITH}{var}"))
}

const TRACED: &str = "it is traced";
const MAPS: &str = "it maps ";

impl Injection {
    /// A `foreign` reason's library: the path the examination named
    /// itself (nothing else is read).
    pub fn library(why: &str) -> Option<String> {
        let rest = why.strip_prefix(MAPS)?;
        // The last: a path holding one of these is named whole.
        let end = [", which is ", " (deleted)"].iter().filter_map(|cut| rest.rfind(cut)).max().unwrap_or(rest.len());
        Some(rest[..end].to_string()).filter(|l| !l.is_empty())
    }
}
const STARTED_WITH: &str = "it was started with ";

/// #EDE-327 (the architect, the picture turn): what an `injected` refusal
/// names as its cause (`screen-permissions.json`'s `values.cause`), from
/// the examination's own words: never a cause that is not this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Injection {
    /// A tracer is attached (`traced`).
    Traced,
    /// Started with this preload variable (`preload`, its `sources` key).
    Preload(&'static str),
    /// Code written over, a library or an executable region loaded since
    /// it was checked, its executable rewritten (`written`).
    Written,
    /// It maps a file that is neither root's nor signed (a library loaded
    /// at its start through `/etc/ld.so.preload` or `LD_LIBRARY_PATH`), or
    /// no file's (`foreign`, the library: [`Injection::library`]).
    Foreign,
    /// What could not be read: no cause is named (the plain sentence).
    Unknown,
}

impl Injection {
    /// `why`: an [`injected`], [`code_written`] or a recheck's reason.
    pub fn of(why: &str) -> Self {
        if why.starts_with(TRACED) {
            return Injection::Traced;
        }
        if why.starts_with(MAPS) {
            return Injection::Foreign;
        }
        if let Some(var) = why.strip_prefix(STARTED_WITH) {
            if let Some(var) = ["LD_PRELOAD", "LD_AUDIT"].into_iter().find(|v| *v == var) {
                return Injection::Preload(var);
            }
        }
        if why.contains("cannot be read") || why.contains("has no TracerPid") {
            return Injection::Unknown;
        }
        Injection::Written
    }

    /// The wire's `values.cause`, if one is named.
    pub fn cause(self) -> Option<&'static str> {
        match self {
            Injection::Traced => Some("traced"),
            Injection::Preload(_) => Some("preload"),
            Injection::Written => Some("written"),
            Injection::Foreign => Some("foreign"),
            Injection::Unknown => None,
        }
    }
}

/// #EDE-327 (piece B, the reader's A2): the names the CLI's daemon may
/// start with. `systemctl --user set-environment`/`import-environment`
/// change every service's environment without touching a unit, so the
/// daemon's own start environment is checked against this list at its
/// examination and at every hello: a TLS or proxy variable
/// (`SSL_CERT_FILE`, `SSL_CERT_DIR`, `HTTPS_PROXY`, `ALL_PROXY`,
/// `http_proxy`, …) would let a program of the person's sit in the middle
/// of its connection and send screen work as its server; any name not
/// here is refused (`not_defaults`, by name). What the user manager sets
/// itself, the login's session values, the base directories (judged by
/// value in `runs_on_defaults`), the locale (and `LC_*`), and the server
/// and account (M5).
pub const DAEMON_ENV: &[&str] = &[
    // systemd's own for a service.
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "INVOCATION_ID", "JOURNAL_STREAM", "MANAGERPID", "MANAGERPIDFDID", "SYSTEMD_EXEC_PID", "MEMORY_PRESSURE_WATCH", "MEMORY_PRESSURE_WRITE",
    "LANG", "LANGUAGE",
    // The login's session values (held to this session's by value:
    // `user_manager::environment_values`).
    "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "WAYLAND_DISPLAY", "DISPLAY", "XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE",
    // The XDG session's names, no paths.
    "XDG_SESSION_DESKTOP", "XDG_SESSION_CLASS", "XDG_SESSION_ID", "XDG_SEAT", "XDG_VTNR", "XDG_MENU_PREFIX",
    // The base directories and the search lists (their values:
    // `environment_values`, `runs_on_defaults`).
    "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_DATA_DIRS", "XDG_CONFIG_DIRS",
    // Session plumbing a display manager or eDE's session puts in the user
    // manager: addresses and names, no code (the unit judge's own list).
    "XAUTHORITY", "DESKTOP_SESSION", "GDMSESSION", "GDM_LANG", "GNOME_DESKTOP_SESSION_ID", "SESSION_MANAGER", "SSH_AUTH_SOCK", "GPG_AGENT_INFO",
    "GSM_SKIP_SSH_AGENT_WORKAROUND", "XCURSOR_THEME", "XCURSOR_SIZE", "XMODIFIERS", "IM_CONFIG_PHASE",
    "EDE_ICON_THEME", "EDE_HELPERS_SPAWNED", "EDE_SAFE_MODE",
    "MOZ_ENABLE_WAYLAND", "QT_QPA_PLATFORM", "ELECTRON_OZONE_PLATFORM_HINT", "_JAVA_AWT_WM_NONREPARENTING",
    // A toolkit's modules: code for GTK, Qt or Clutter alone; the judge
    // refuses them for a daemon that links more than the C runtime, and
    // `mapped_since` refuses a later load.
    "GTK_MODULES", "GTK3_MODULES", "GTK_IM_MODULE", "QT_IM_MODULE", "QT_IM_MODULES", "QT_ACCESSIBILITY", "QT_QPA_PLATFORMTHEME", "QTWEBENGINE_DICTIONARIES_PATH", "CLUTTER_IM_MODULE",
    // M5: the server and account, part of its identity.
    "EXP_ACCOUNT", "EXP_INSTANCE",
];

/// The first name in `environ` (a `/proc/<pid>/environ`) that is neither
/// in [`DAEMON_ENV`], a locale's `LC_*`, nor in `extra` (a test's own).
/// The VM: a real eDE login puts `EDE_ICON_THEME`, the cursor and toolkit
/// hints and systemd's `MANAGERPIDFDID` there; the list names each (no
/// prefix but the locale's), and their values are held by
/// [`daemon_environment`].
pub fn environ_outside(environ: &[u8], extra: &[String]) -> Option<String> {
    let mut names: Vec<String> = environ.split(|b| *b == 0).filter(|v| !v.is_empty()).map(|v| String::from_utf8_lossy(v.split(|b| *b == b'=').next().unwrap_or(v)).into_owned()).collect();
    names.sort();
    names.into_iter().find(|name| !(DAEMON_ENV.contains(&name.as_str()) || name.strip_prefix("LC_").is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_uppercase())) || extra.iter().any(|e| e == name)))
}

/// Process `pid` started with no name outside [`DAEMON_ENV`] (and `extra`).
pub fn daemon_environ(pid: u32, extra: &[String]) -> Result<(), String> {
    let environ = std::fs::read(format!("/proc/{pid}/environ")).map_err(|e| format!("its environment: {e}"))?;
    match environ_outside(&environ, extra) {
        Some(name) => Err(format!("it started with {name}")),
        None => Ok(()),
    }
}

/// The reader on #489: [`environ_outside`] by name, then the values by the
/// unit judge's rules ([`crate::user_manager::environment_values`]: the
/// session's values this session's, the base directories the person's,
/// the search lists system directories), at the daemon's examination.
pub fn daemon_environment(environ: &[u8], extra: &[String], session: &crate::user_manager::Session) -> Result<(), String> {
    if let Some(name) = environ_outside(environ, extra) {
        return Err(format!("it started with {name}"));
    }
    let env: std::collections::BTreeMap<String, String> = environ
        .split(|b| *b == 0)
        .filter_map(|v| {
            let (name, value) = v.split_at(v.iter().position(|b| *b == b'=')?);
            Some((String::from_utf8_lossy(name).into_owned(), String::from_utf8_lossy(&value[1..]).into_owned()))
        })
        .collect();
    crate::user_manager::environment_values(&env, session).map_err(|e| format!("it started with {}", e.trim_start_matches("its ")))
}

/// The verified list under `root` ([`LIST`], [`SIGNATURE`]).
pub fn read_list(root: &Path, key: &str) -> Result<List, String> {
    let mut text = Vec::new();
    std::fs::File::open(root.join(LIST))
        .map_err(|e| format!("no signed binaries list ({e})"))?
        .take(MAX_LIST)
        .read_to_end(&mut text)
        .map_err(|e| format!("the binaries list: {e}"))?;
    let signature = std::fs::read_to_string(root.join(SIGNATURE)).map_err(|e| format!("the binaries list has no signature ({e})"))?;
    List::verified(&text, &signature, key)
}

/// Nothing traces process `pid`, its start asked for no preloaded or
/// auditing library, and every executable mapping is accounted for (its
/// executable, a root-owned file, or a file the list holds).
pub fn untampered(pid: u32, exe: &Exe, list: &List) -> Result<(), String> {
    let mut hashed: HashMap<(PathBuf, u64), bool> = HashMap::new();
    untampered_with(pid, exe, |path, inode| *hashed.entry((path.to_path_buf(), inode)).or_insert_with(|| hash_file(path, inode).is_ok_and(|h| list.holds(&h))))
}

/// Re-check K1: [`untampered`] for a system program (the portal its unit
/// runs): every executable mapping is its executable or a root-owned file
/// (`also`: a test's own binary, which only code in this process names).
pub fn untampered_system(pid: u32, exe: &Exe, also: Option<&Path>) -> Result<(), String> {
    // A test binary is mapped by whichever of its hard links it was run as.
    let also = also.and_then(|a| std::fs::metadata(a).ok().map(|m| (a.to_path_buf(), m.ino())));
    untampered_with(pid, exe, |path, inode| also.as_ref().is_some_and(|(a, ino)| a == path || *ino == inode))
}

/// The checks of [`untampered`]; `known` accepts a mapping that is neither
/// the executable nor a root-owned file.
fn untampered_with(pid: u32, exe: &Exe, mut known: impl FnMut(&Path, u64) -> bool) -> Result<(), String> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).map_err(|e| format!("its status: {e}"))?;
    let tracer = status.lines().find_map(|l| l.strip_prefix("TracerPid:")).map(str::trim).ok_or("its status has no TracerPid")?;
    if tracer != "0" {
        return Err(format!("it is traced (by process {tracer})"));
    }
    let environ = std::fs::read(format!("/proc/{pid}/environ")).map_err(|e| format!("its environment: {e}"))?;
    if let Some(var) = preloads(&environ) {
        return Err(format!("it was started with {var}"));
    }
    let maps = std::fs::read_to_string(format!("/proc/{pid}/maps")).map_err(|e| format!("its mappings: {e}"))?;
    for mapping in executable_mappings(&maps) {
        let Mapping { inode, path } = mapping;
        if inode == exe.ino && path == exe.path {
            continue;
        }
        if path.to_str().is_none_or(|p| p.starts_with("/memfd:") || p.starts_with("/SYSV")) {
            return Err(format!("it maps {}, which is nobody's file", path.display()));
        }
        if let Some(gone) = path.to_str().and_then(|p| p.strip_suffix(" (deleted)")) {
            // A system library an upgrade replaced: only where nobody but
            // root can put a file.
            if Path::new(gone).parent().is_some_and(root_owned_dir) {
                continue;
            }
            return Err(format!("it maps {} (deleted)", Path::new(gone).display()));
        }
        if crate::peer::root_owned(&path).is_some_and(|(_, ino)| ino == inode) {
            continue;
        }
        if !known(&path, inode) {
            return Err(format!("it maps {}, which is neither the system's nor signed", path.display()));
        }
    }
    Ok(())
}

/// `LD_PRELOAD` or `LD_AUDIT` in a `/proc/<pid>/environ` (NUL-separated).
pub fn preloads(environ: &[u8]) -> Option<&'static str> {
    environ.split(|b| *b == 0).find_map(|var| {
        ["LD_PRELOAD", "LD_AUDIT"].into_iter().find(|name| var.strip_prefix(name.as_bytes()).is_some_and(|rest| rest.first() == Some(&b'=') && rest.len() > 1))
    })
}

/// #EDE-327 (review T1): what a process's own memory shows of code that is
/// not a file's: an anonymous executable mapping (code written at run
/// time; the vDSO and vsyscall pages aside), or file-backed code it wrote
/// over (`Anonymous` pages in an executable file mapping of
/// `/proc/<pid>/smaps`: a page written is the process's own copy from
/// then on; a genuine library's text is never written, and a debugger's
/// breakpoint or a uprobe is refused alike). Not `Private_Dirty`: a file
/// written a moment ago (an update) counts as dirty until it is on disk.
/// #EDE-327 (review V5): and no object's read-only-after-relocation
/// range (`PT_GNU_RELRO`: its GOT, with full RELRO all of it) is writable
/// again, where a preload would redirect a call to code it parked as data.
/// That range's pages are all the process's own copies once relocated, so
/// what is in them cannot be told from here: only that they stayed
/// read-only (an attacker who writes them and protects them again is not
/// seen). Why, if so.
pub fn code_written(pid: u32) -> Option<String> {
    let Ok(smaps) = std::fs::read_to_string(format!("/proc/{pid}/smaps")) else { return Some("its mappings cannot be read".into()) };
    written_code(&smaps).or_else(|| relro_writable(&smaps, cached_relro))
}

/// One mapping of an `smaps` header line.
#[derive(Debug)]
struct Region<'a> {
    start: u64,
    end: u64,
    writable: bool,
    exec: bool,
    offset: u64,
    dev: &'a str,
    inode: u64,
    path: &'a str,
}

fn regions(smaps: &str) -> Vec<Region<'_>> {
    smaps
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(6, ' ');
            let range = fields.next()?;
            let (start, end) = range.split_once('-')?;
            let (start, end) = (u64::from_str_radix(start, 16).ok()?, u64::from_str_radix(end, 16).ok()?);
            let perms = fields.next()?;
            let offset = u64::from_str_radix(fields.next()?, 16).ok()?;
            let dev = fields.next()?;
            let inode = fields.next()?.parse().ok()?;
            let path = fields.next().unwrap_or("").trim_start();
            Some(Region { start, end, writable: perms.as_bytes().get(1) == Some(&b'w'), exec: perms.as_bytes().get(2) == Some(&b'x'), offset, dev, inode, path })
        })
        .collect()
}

/// What an object's file says of its RELRO range: `None` = not to be
/// checked (the file at its path is no longer the one mapped and root
/// keeps it: a system update; nobody but root can arrange that).
type RelroOf = fn(dev: &str, inode: u64, path: &str) -> Option<Result<(Option<(u64, u64)>, u64), String>>;

/// [`code_written`]'s RELRO half over an `smaps` text, `relro` reading an
/// object's file.
fn relro_writable(smaps: &str, relro: RelroOf) -> Option<String> {
    let regions = regions(smaps);
    // The objects that run code: a GOT matters only to them.
    let code: std::collections::HashSet<(&str, u64)> = regions.iter().filter(|r| r.exec && r.inode != 0).map(|r| (r.dev, r.inode)).collect();
    let mut seen = std::collections::HashSet::new();
    for object in regions.iter().filter(|r| r.offset == 0 && code.contains(&(r.dev, r.inode))) {
        if !seen.insert((object.dev, object.inode)) {
            continue;
        }
        let (range, first_load) = match relro(object.dev, object.inode, object.path) {
            None => continue,
            Some(Err(e)) if e.contains("ELF") => continue,
            Some(Err(e)) => return Some(format!("its mapping of {} cannot be checked: {e}", object.path)),
            Some(Ok(read)) => read,
        };
        let Some((vaddr, size)) = range else { continue };
        // As the loader protects it: whole pages, the last partial one not.
        let bias = object.start.wrapping_sub(first_load);
        let (lo, hi) = (bias.wrapping_add(vaddr) & !0xfff, bias.wrapping_add(vaddr).wrapping_add(size) & !0xfff);
        if lo >= hi {
            continue;
        }
        if let Some(open) = regions.iter().find(|r| r.writable && r.start < hi && r.end > lo) {
            return Some(format!("the relocated read-only data of {} is writable again ({:x}-{:x})", object.path, open.start, open.end));
        }
    }
    None
}

/// The RELRO range of the object `(dev, inode)` at `path`, read once.
fn cached_relro(dev: &str, inode: u64, path: &str) -> Option<Result<(Option<(u64, u64)>, u64), String>> {
    use std::os::unix::fs::MetadataExt;
    type Cache = std::sync::Mutex<std::collections::HashMap<(String, u64), Result<(Option<(u64, u64)>, u64), String>>>;
    static CACHE: std::sync::OnceLock<Cache> = std::sync::OnceLock::new();
    let key = (dev.to_string(), inode);
    if let Some(known) = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner()).get(&key) {
        return Some(known.clone());
    }
    // The kernel writes a newline in a path as `\012`; a file that is gone
    // reads ` (deleted)` and cannot be checked.
    let path = &path.replace("\\012", "\n");
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) => return Some(Err(format!("{path}: {e}"))),
    };
    let (major, minor) = dev.split_once(':').and_then(|(a, b)| Some((u32::from_str_radix(a, 16).ok()?, u32::from_str_radix(b, 16).ok()?)))?;
    if meta.ino() != inode || meta.dev() != libc::makedev(major, minor) {
        return if meta.uid() == 0 { None } else { Some(Err(format!("{path} is no longer the file it mapped"))) };
    }
    let read = crate::elf::relro_of(std::path::Path::new(path));
    CACHE.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner()).insert(key, read.clone());
    Some(read)
}

/// [`code_written`]'s first half, of an `smaps` text.
pub fn written_code(smaps: &str) -> Option<String> {
    let mut current: Option<(bool, String)> = None;
    for line in smaps.lines() {
        let mut fields = line.splitn(6, ' ');
        let first = fields.next().unwrap_or_default();
        if first.contains('-') && !first.ends_with(':') {
            // A mapping's header: `address perms offset dev inode path`.
            let perms = fields.next().unwrap_or_default();
            let (_, _, inode) = (fields.next(), fields.next(), fields.next().unwrap_or("0"));
            let path = fields.next().unwrap_or("").trim_start().to_string();
            let exec = perms.as_bytes().get(2) == Some(&b'x');
            if exec && inode == "0" && !matches!(path.as_str(), "[vdso]" | "[vsyscall]") {
                return Some(format!("it runs code from anonymous memory ({first} {})", if path.is_empty() { "anonymous" } else { path.as_str() }));
            }
            current = Some((exec, path));
            continue;
        }
        if let (Some((true, path)), Some(kb)) = (&current, line.strip_prefix("Anonymous:")) {
            if kb.trim().trim_end_matches("kB").trim() != "0" {
                return Some(format!("it wrote over the code of {path}"));
            }
        }
    }
    None
}

/// The file-backed executable mappings of process `pid` now (none when
/// its mappings cannot be read).
pub fn exec_mappings_of(pid: u32) -> std::collections::HashSet<(PathBuf, u64)> {
    std::fs::read_to_string(format!("/proc/{pid}/maps")).map(|maps| executable_mappings(&maps).into_iter().map(|m| (m.path, m.inode)).collect()).unwrap_or_default()
}

/// #EDE-327 (the reader's 6): what process `pid` maps now that its
/// examination did not see: a writable and executable mapping, or an
/// executable file mapping that is neither its executable (`exe_inode`),
/// a root-owned file (or a deleted one in a root directory: an upgrade),
/// nor one it mapped when it was examined (`known`). Why, if so.
pub fn mapped_since(pid: u32, exe_inode: Option<u64>, known: &std::collections::HashSet<(PathBuf, u64)>) -> Option<String> {
    let Ok(maps) = std::fs::read_to_string(format!("/proc/{pid}/maps")) else { return Some("its mappings cannot be read".into()) };
    mapped_since_in(&maps, exe_inode, known, |path, inode| crate::peer::root_owned(path).is_some_and(|(_, ino)| ino == inode))
}

/// [`mapped_since`] over a `maps` text, `roots` telling a root-owned file.
pub fn mapped_since_in(maps: &str, exe_inode: Option<u64>, known: &std::collections::HashSet<(PathBuf, u64)>, roots: impl Fn(&Path, u64) -> bool) -> Option<String> {
    for line in maps.lines() {
        let perms = line.split(' ').nth(1).unwrap_or_default().as_bytes();
        if perms.get(1) == Some(&b'w') && perms.get(2) == Some(&b'x') {
            return Some(format!("it has a writable and executable mapping ({})", line.split(' ').next().unwrap_or_default()));
        }
    }
    for Mapping { inode, path } in executable_mappings(maps) {
        if Some(inode) == exe_inode || known.contains(&(path.clone(), inode)) {
            continue;
        }
        if path.to_str().is_none_or(|p| p.starts_with("/memfd:") || p.starts_with("/SYSV")) {
            return Some(format!("it maps {}, which is nobody's file", path.display()));
        }
        if let Some(gone) = path.to_str().and_then(|p| p.strip_suffix(" (deleted)")) {
            if Path::new(gone).parent().is_some_and(root_owned_dir) {
                continue;
            }
            return Some(format!("it maps {} (deleted)", Path::new(gone).display()));
        }
        if roots(&path, inode) {
            continue;
        }
        return Some(format!("it mapped {} after it was examined", path.display()));
    }
    None
}

/// #EDE-327 (review T2): `kernel.yama.ptrace_scope`, 0 when there is no
/// Yama (any process of the person may attach to any other of theirs).
pub fn ptrace_scope(path: &Path) -> u32 {
    std::fs::read_to_string(path).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

/// Where the kernel says it.
pub const PTRACE_SCOPE: &str = "/proc/sys/kernel/yama/ptrace_scope";

/// One file-backed executable mapping of `/proc/<pid>/maps`.
#[derive(Debug, PartialEq, Eq)]
pub struct Mapping {
    pub inode: u64,
    pub path: PathBuf,
}

/// The executable mappings of a `maps` text that a file backs (the vDSO
/// and anonymous code have inode 0 and are skipped; a `memfd:` one is
/// kept, and fails the check as it is nobody's file).
pub fn executable_mappings(maps: &str) -> Vec<Mapping> {
    maps.lines()
        .filter_map(|line| {
            // `address perms offset dev inode path` (the path may hold spaces).
            let mut fields = line.splitn(6, ' ');
            let (_, perms, _, _, inode) = (fields.next()?, fields.next()?, fields.next()?, fields.next()?, fields.next()?);
            let path = fields.next().unwrap_or("").trim_start();
            let inode: u64 = inode.parse().ok()?;
            (perms.as_bytes().get(2) == Some(&b'x') && inode != 0).then(|| Mapping { inode, path: PathBuf::from(path) })
        })
        .collect()
}

/// `dir` and every directory above it belong to root, and only root can
/// write them.
fn root_owned_dir(dir: &Path) -> bool {
    let mut at = Some(dir);
    while let Some(d) = at {
        match std::fs::metadata(d) {
            Ok(m) if m.is_dir() && m.uid() == 0 && m.mode() & 0o022 == 0 => at = d.parent(),
            _ => return false,
        }
    }
    true
}

/// The SHA-256 of the file at `path`, if it is still inode `inode`.
fn hash_file(path: &Path, inode: u64) -> Result<[u8; 32], String> {
    use sha2::Digest;
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.ino() != inode {
        return Err("another file is there now".into());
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

#[cfg(test)]
mod tests {
    use super::*;

    /// #EDE-327 (the reader's A2): the daemon's start environment.
    #[test]
    fn the_daemons_environment_is_its_list_alone() {
        let env = |vars: &[&str]| vars.iter().flat_map(|v| v.bytes().chain([0])).collect::<Vec<u8>>();
        assert_eq!(environ_outside(&env(&["PATH=/usr/bin", "HOME=/home/p", "LC_ALL=C", "EXP_ACCOUNT=a", "WAYLAND_DISPLAY=wayland-1"]), &[]), None);
        for bad in ["SSL_CERT_FILE=/x", "SSL_CERT_DIR=/x", "HTTPS_PROXY=x", "https_proxy=x", "ALL_PROXY=x", "http_proxy=x", "NO_PROXY=x", "EXP_TOKEN=x", "RUST_LOG=x", "LD_PRELOAD=x", "GCONV_PATH=x", "LOCPATH=x", "EXP_DATA_DIR=x"] {
            let name = bad.split('=').next().unwrap();
            assert_eq!(environ_outside(&env(&["PATH=/usr/bin", bad]), &[]).as_deref(), Some(name), "{bad}");
        }
        assert_eq!(environ_outside(&env(&["E327_X=1"]), &["E327_X".into()]), None, "a test's own");
        // No open prefix but the locale's: an XDG name the list does not name is refused.
        assert_eq!(environ_outside(&env(&["XDG_EVIL=1"]), &[]).as_deref(), Some("XDG_EVIL"));
        assert_eq!(environ_outside(&env(&["PWD=/x", "TZ=:/x"]), &[]).as_deref(), Some("PWD"), "a service gets no shell's names");
        // The VM's eDE login (2026-12-18), names and values, as a daemon gets them.
        let vm = vm_login();
        let session = vm_session();
        assert_eq!(environ_outside(&env(&vm), &[]), None, "a real eDE login's daemon, by name");
        assert_eq!(daemon_environment(&env(&vm), &[], &session), Ok(()), "and by value");
        let with = |replace: &str| {
            let name = replace.split('=').next().unwrap();
            let mut changed: Vec<&str> = vm.iter().copied().filter(|v| v.split('=').next() != Some(name)).collect();
            changed.push(replace);
            daemon_environment(&env(&changed), &[], &session)
        };
        assert_eq!(with("XDG_CONFIG_DIRS=/home/p/x").unwrap_err(), "it started with XDG_CONFIG_DIRS names /home/p/x, neither a system directory nor the person's own");
        assert_eq!(with("DBUS_SESSION_BUS_ADDRESS=unix:path=/tmp/bus").unwrap_err(), "it started with DBUS_SESSION_BUS_ADDRESS is not this session's");
        assert!(with("XDG_DATA_DIRS=/usr/share:/tmp/x").is_err());
        assert!(with("XDG_DATA_DIRS=/usr/../tmp").is_err());
        assert!(with("WAYLAND_DISPLAY=wayland-9").is_err());
        assert!(with("XDG_RUNTIME_DIR=/tmp").is_err());
        assert!(with("XDG_CONFIG_HOME=/tmp").is_err());
        assert_eq!(with("XDG_DATA_DIRS=/home/niach/.local/share/flatpak/exports/share:/var/lib/flatpak/exports/share:/usr/local/share/:/usr/share/"), Ok(()), "Flatpak's generator");
    }

    /// The eDE VM's real login (Ubuntu 26.04, de_DE, captured in #489's
    /// second VM turn from `systemctl --user show-environment`); systemd's
    /// own per-start names keep stand-in values.
    fn vm_login() -> Vec<&'static str> {
        vec![
            "HOME=/home/niach", "LANG=de_DE.UTF-8", "LOGNAME=niach", "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/games:/usr/local/games:/snap/bin:/snap/bin", "SHELL=/bin/bash", "USER=niach",
            "XDG_RUNTIME_DIR=/run/user/1000", "XCURSOR_THEME=Adwaita", "XCURSOR_SIZE=24", "EDE_ICON_THEME=Yaru-dark", "QT_QPA_PLATFORMTHEME=gtk3", "GTK_MODULES=gail:atk-bridge", "QT_ACCESSIBILITY=1",
            "XDG_DATA_DIRS=/usr/local/share/:/usr/share/:/var/lib/snapd/desktop", "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus", "DISPLAY=:0", "EDE_HELPERS_SPAWNED=1",
            "GNOME_DESKTOP_SESSION_ID=this-is-deprecated", "GPG_AGENT_INFO=/run/user/1000/gnupg/S.gpg-agent:0:1", "SSH_AUTH_SOCK=/run/user/1000/gcr/ssh", "WAYLAND_DISPLAY=wayland-1",
            "XAUTHORITY=/run/user/1000/xauth_wayland-1", "XDG_CURRENT_DESKTOP=Exponential", "XDG_SESSION_DESKTOP=exponential", "XDG_SESSION_TYPE=wayland",
            "MANAGERPID=2807", "MANAGERPIDFDID=4097", "INVOCATION_ID=e1385aa8de7d42dca3aaead1b45df709", "SYSTEMD_EXEC_PID=10997", "MEMORY_PRESSURE_WATCH=/sys/fs/cgroup/x/memory.pressure", "MEMORY_PRESSURE_WRITE=c29tZQ==",
        ]
    }

    fn vm_session() -> crate::user_manager::Session {
        crate::user_manager::Session {
            runtime_dir: Some("/run/user/1000".into()),
            wayland_display: Some("wayland-1".into()),
            display: Some(":0".into()),
            bus: Some("unix:path=/run/user/1000/bus".into()),
            desktop: Some("Exponential".into()),
            home: Some("/home/niach".into()),
        }
    }

    /// The reader on #489 (drift gate): what the daemon's environment may
    /// name, as a literal; a change here or to [`DAEMON_ENV`] fails until
    /// read, and every name is one the unit's judge also lets through.
    #[test]
    fn the_daemons_names_are_this_list() {
        let mut names: Vec<&str> = DAEMON_ENV.to_vec();
        names.sort();
        assert_eq!(
            names,
            [
                "CLUTTER_IM_MODULE", "DBUS_SESSION_BUS_ADDRESS", "DESKTOP_SESSION", "DISPLAY", "EDE_HELPERS_SPAWNED", "EDE_ICON_THEME", "EDE_SAFE_MODE", "ELECTRON_OZONE_PLATFORM_HINT", "EXP_ACCOUNT", "EXP_INSTANCE",
                "GDMSESSION", "GDM_LANG", "GNOME_DESKTOP_SESSION_ID", "GPG_AGENT_INFO", "GSM_SKIP_SSH_AGENT_WORKAROUND", "GTK3_MODULES", "GTK_IM_MODULE", "GTK_MODULES", "HOME", "IM_CONFIG_PHASE", "INVOCATION_ID",
                "JOURNAL_STREAM", "LANG", "LANGUAGE", "LOGNAME", "MANAGERPID", "MANAGERPIDFDID", "MEMORY_PRESSURE_WATCH", "MEMORY_PRESSURE_WRITE", "MOZ_ENABLE_WAYLAND", "PATH", "QTWEBENGINE_DICTIONARIES_PATH",
                "QT_ACCESSIBILITY", "QT_IM_MODULE", "QT_IM_MODULES", "QT_QPA_PLATFORM", "QT_QPA_PLATFORMTHEME", "SESSION_MANAGER", "SHELL", "SSH_AUTH_SOCK", "SYSTEMD_EXEC_PID", "USER", "WAYLAND_DISPLAY",
                "XAUTHORITY", "XCURSOR_SIZE", "XCURSOR_THEME", "XDG_CACHE_HOME", "XDG_CONFIG_DIRS", "XDG_CONFIG_HOME", "XDG_CURRENT_DESKTOP", "XDG_DATA_DIRS", "XDG_DATA_HOME", "XDG_MENU_PREFIX", "XDG_RUNTIME_DIR",
                "XDG_SEAT", "XDG_SESSION_CLASS", "XDG_SESSION_DESKTOP", "XDG_SESSION_ID", "XDG_SESSION_TYPE", "XDG_STATE_HOME", "XDG_VTNR", "XMODIFIERS", "_JAVA_AWT_WM_NONREPARENTING",
            ],
            "the daemon's environment list changed: read it (the reader on #489)"
        );
        let beyond_judge: Vec<&str> = DAEMON_ENV.iter().copied().filter(|n| !crate::user_manager::allowed(n)).collect();
        assert_eq!(beyond_judge, ["INVOCATION_ID", "JOURNAL_STREAM", "MANAGERPID", "MANAGERPIDFDID", "SYSTEMD_EXEC_PID", "MEMORY_PRESSURE_WATCH", "MEMORY_PRESSURE_WRITE", "EXP_ACCOUNT", "EXP_INSTANCE"], "systemd's own and M5's alone");
    }

    /// #EDE-327 (review V5): this process (PIE, full RELRO, glibc) passes,
    /// and once per pid costs about one `smaps` read.
    #[test]
    fn a_clean_process_passes_and_a_writable_got_does_not() {
        assert_eq!(code_written(std::process::id()), None);
        let started = std::time::Instant::now();
        for _ in 0..200 {
            assert_eq!(crate::consent::recheck(std::process::id(), crate::peer::stat_of(std::process::id()).unwrap().0, None, 0, None), Ok(()));
        }
        eprintln!("recheck: {:?} each", started.elapsed() / 200);
        let smaps = "\
555555554000-555555556000 r--p 00000000 fd:01 42 /usr/bin/x
555555556000-555555558000 r-xp 00002000 fd:01 42 /usr/bin/x
555555558000-55555555a000 r--p 00004000 fd:01 42 /usr/bin/x
55555555a000-55555555b000 rw-p 00006000 fd:01 42 /usr/bin/x
7f0000000000-7f0000001000 rw-p 00000000 fd:01 43 /var/data.db
";
        // RELRO at 0x4000..0x6000 (two pages from the load at 0).
        let relro: RelroOf = |_, inode, _| (inode == 42).then_some(Ok((Some((0x4000, 0x2000)), 0)));
        assert_eq!(relro_writable(smaps, relro), None, "read-only, and a data file is no object");
        let opened = smaps.replace("555555558000-55555555a000 r--p", "555555558000-55555555a000 rw-p");
        assert!(relro_writable(&opened, relro).unwrap().contains("writable again"));
        let unreadable: RelroOf = |_, _, _| Some(Err("gone".into()));
        assert!(relro_writable(smaps, unreadable).unwrap().contains("cannot be checked"));
        let updated: RelroOf = |_, _, _| None;
        assert_eq!(relro_writable(&opened, updated), None, "a file root replaced is not read");
    }

    #[test]
    fn a_mapping_the_examination_did_not_see_is_refused() {
        let known: std::collections::HashSet<(PathBuf, u64)> = [(PathBuf::from("/home/p/.local/lib/libk.so"), 7)].into_iter().collect();
        let roots = |path: &Path, _| path.starts_with("/usr");
        let base = "55d0b000-55d0c000 r-xp 00001000 fd:01 1234 /home/p/.local/bin/exponential\n\
                    7f00-7f01 r-xp 00000000 fd:01 55 /usr/lib/libc.so.6\n\
                    7f02-7f03 r-xp 00000000 fd:01 7 /home/p/.local/lib/libk.so\n\
                    7f04-7f05 rw-p 00000000 00:00 0 \n";
        assert_eq!(mapped_since_in(base, Some(1234), &known, roots), None);
        let new_lib = format!("{base}7f06-7f07 r-xp 00000000 fd:01 9 /home/p/evil.so\n");
        assert!(mapped_since_in(&new_lib, Some(1234), &known, roots).unwrap().contains("after it was examined"));
        let rwx = format!("{base}7f08-7f09 rwxp 00000000 00:00 0 \n");
        assert!(mapped_since_in(&rwx, Some(1234), &known, roots).unwrap().contains("writable and executable"));
        let memfd = format!("{base}7f0a-7f0b r-xp 00000000 00:01 3 /memfd:x (deleted)\n");
        assert!(mapped_since_in(&memfd, Some(1234), &known, roots).unwrap().contains("nobody's"));
        let swapped = base.replace(" 7 /home/p/.local/lib/libk.so", " 8 /home/p/.local/lib/libk.so");
        assert!(mapped_since_in(&swapped, Some(1234), &known, roots).is_some(), "another file at a known path");
    }

    #[test]
    fn executable_file_mappings_only() {
        let maps = "55d0a000-55d0b000 r--p 00000000 fd:01 1234 /usr/bin/x\n\
                    55d0b000-55d0c000 r-xp 00001000 fd:01 1234 /usr/bin/x\n\
                    7f00-7f01 r-xp 00000000 00:5d 77 /tmp/.mount_Ab cd/usr/lib/libz.so.1\n\
                    7f02-7f03 r-xp 00000000 00:00 0 \n\
                    7f04-7f05 r-xp 00000000 00:01 99 /memfd:jit (deleted)\n\
                    7ffd-7ffe r-xp 00000000 00:00 0                          [vdso]\n";
        assert_eq!(
            executable_mappings(maps),
            vec![
                Mapping { inode: 1234, path: "/usr/bin/x".into() },
                Mapping { inode: 77, path: "/tmp/.mount_Ab cd/usr/lib/libz.so.1".into() },
                Mapping { inode: 99, path: "/memfd:jit (deleted)".into() },
            ]
        );
    }

    #[test]
    fn an_injection_is_named_by_its_own_cause() {
        assert_eq!(Injection::of(&format!("{TRACED} (by process 42)")), Injection::Traced);
        assert_eq!(Injection::of(&format!("{STARTED_WITH}LD_PRELOAD")), Injection::Preload("LD_PRELOAD"));
        assert_eq!(Injection::of(&format!("{STARTED_WITH}LD_AUDIT")), Injection::Preload("LD_AUDIT"));
        assert_eq!(Injection::of("it started with EXP_X"), Injection::Written, "not a preload's words");
        for written in ["it has a writable and executable mapping (7f00-7f01)", "it mapped /home/p/x.so after it was examined", "its executable was written since it was examined"] {
            assert_eq!(Injection::of(written), Injection::Written, "{written}");
        }
        // The reader on #489: one per prefix of a foreign mapping, named by
        // the examination's own path.
        for (foreign, library) in [
            ("it maps /home/p/lib/libz.so.1, which is neither the system's nor signed", "/home/p/lib/libz.so.1"),
            ("it maps /memfd:jit, which is nobody's file", "/memfd:jit"),
            ("it maps /home/p/lib/libz.so.1 (deleted)", "/home/p/lib/libz.so.1"),
        ] {
            assert_eq!(Injection::of(foreign), Injection::Foreign, "{foreign}");
            assert_eq!(Injection::of(foreign).cause(), Some("foreign"));
            assert_eq!(Injection::library(foreign).as_deref(), Some(library), "{foreign}");
        }
        assert_eq!(Injection::library("it is traced (by process 4)"), None);
        assert_eq!(Injection::library("it maps /home/p/a, which is b (deleted)/lib.so, which is neither the system's nor signed").as_deref(), Some("/home/p/a, which is b (deleted)/lib.so"), "cut at the last");
        for unknown in ["its status cannot be read", "its status has no TracerPid", "its environment cannot be read", "its mappings cannot be read"] {
            assert_eq!(Injection::of(unknown).cause(), None, "{unknown}");
        }
    }

    #[test]
    fn preloads_are_told_by_their_names() {
        assert_eq!(preloads(b"HOME=/h\0LD_PRELOAD=/x.so\0"), Some("LD_PRELOAD"));
        assert_eq!(preloads(b"LD_AUDIT=/a.so\0"), Some("LD_AUDIT"));
        assert_eq!(preloads(b"LD_PRELOAD=\0LD_PRELOADX=1\0LD_LIBRARY_PATH=/l\0"), None, "empty, another name, the library path (the mappings decide)");
    }
}
