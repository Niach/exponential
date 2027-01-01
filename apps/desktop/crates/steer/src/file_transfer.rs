//! #FEED-295: device-to-device file transfers between ONE person's own
//! machines, the machine half. The server queues `file_send` on the source
//! and `file_receive` on the destination (apps/web `lib/device-transfers.ts`);
//! both run here, on this install's eNet node (enet-core `xfer`): the
//! destination pulls, streamed, resumable, BLAKE3-checked per file, end to
//! end encrypted between the two endpoint ids.
//!
//! The machine's own rules (no prompt: the owner decided a transfer between
//! one person's machines just runs):
//! - every peer endpoint (`peers`: the other machine's live installs,
//!   newest first) must be an install of THIS install's own user, as the
//!   registry lists it (never a teammate's, whatever the command says); the
//!   source serves only those, the destination tries them in order;
//! - paths are absolute or `~/`, never with `..`; a protected path (keys,
//!   keyrings, credentials, the Exponential data dir, system dirs) is
//!   refused as a root and skipped inside a directory, compared
//!   without case where the file system does so; without a home directory
//!   every path is refused; symlinks are never followed inside a tree
//!   (enet-core skips them); the destination is resolved through its
//!   existing parent and must not exist yet;
//! - every transfer is logged (here and in the server's `device_transfers`).
//!
//! #EXP-2302 MODEL MODE (device-models.json STORAGE): a payload with
//! `modelId` moves one of the owner's private `ui` models. No path comes
//! from the server: the source serves ONLY the GGUF of a model it holds an
//! installed manifest for (`genui_local::store`), the destination pulls it
//! into a fresh staging dir under its models dir and installs it only when
//! its sha256 equals the one the SERVER recorded from the source's report
//! (in the command, never a hash the source sends); a mismatch discards the
//! staging dir and the transfer fails with the checksum sentence. The peer
//! rules above are the same (the queued same-owner installs only).
//!
//! Reports (`devices.reportTransfer`): the destination's counters about
//! every 5 s, the source's check about every 30 s; `ok: false` = the
//! transfer already ended (the person cancelled it) and the machine stops.
//! Only the destination's `done` makes it done.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use api::devices::{PendingCommand, TransferReport};
use api::installs::InstallEntry;
use enet_core::{EndpointId, NetError, PathFilter, XferEnd, XferOffer, XferProgress};

use crate::enet::{endpoint_hex, parse_endpoint, InstallNode};

/// The cap a build with transfers advertises (the server refuses a machine
/// without it).
pub const CAP: &str = "file-transfer";
pub const SEND_KIND: &str = "file_send";
pub const RECEIVE_KIND: &str = "file_receive";

/// How often the destination reports its counters (and learns a cancel).
const PROGRESS_EVERY: Duration = Duration::from_secs(5);
/// How often the source checks the transfer is still on.
const SOURCE_CHECK_EVERY: Duration = Duration::from_secs(30);
/// A destination gives up after this long without a byte of progress (the
/// source offline, the link gone).
const STALL_LIMIT: Duration = Duration::from_secs(2 * 60 * 60);
const BACKOFF_MIN: Duration = Duration::from_secs(2);
const BACKOFF_MAX: Duration = Duration::from_secs(60);

/// Home-relative paths never read nor written.
const PROTECTED_HOME: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".pki",
    ".password-store",
    ".local/share/keyrings",
    ".local/share/kwalletd",
    ".local/share/exponential",
    ".config/exponential",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".config/gcloud",
    ".config/gh",
    ".netrc",
    ".git-credentials",
    ".claude",
    ".claude.json",
    ".codex",
    ".mozilla",
    "Library/Application Support/Firefox",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Chromium",
    "Library/Application Support/BraveSoftware",
    "Library/Safari",
    "Library/Cookies",
    "Library/Containers/com.apple.Safari",
    ".config/google-chrome",
    ".config/chromium",
    ".config/BraveSoftware",
    "Library/Keychains",
    "Library/Application Support/Exponential",
];
/// Home-relative paths never read nor written on Windows, beside the above.
const PROTECTED_HOME_WINDOWS: &[&str] = &["AppData"];
/// Home-relative paths never written: what starts at sign-in.
const PROTECTED_HOME_WRITE: &[&str] = &["Library/LaunchAgents", ".config/autostart", ".config/systemd/user"];
/// Never read (kernel and device files, macOS' second name for its folders).
const PROTECTED_READ: &[&str] = &["/proc", "/sys", "/dev", "/System/Volumes"];
/// Never written (the system). macOS resolves `/etc` and `/var` into
/// `/private`; its `/private/tmp` stays writable like Linux's `/tmp`.
const PROTECTED_WRITE: &[&str] = &[
    "/proc", "/sys", "/dev", "/etc", "/boot", "/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/var", "/System", "/Library",
    "/private/etc", "/private/var",
];

/// Where protected paths are anchored.
#[derive(Clone, Debug)]
pub struct Policy {
    /// `None` = every path is refused: what to protect isn't known.
    pub home: Option<PathBuf>,
    /// The Exponential data dir(s) of this install.
    pub data_dirs: Vec<PathBuf>,
    /// More folders never read nor written.
    pub never: Vec<PathBuf>,
    /// More folders never written.
    pub never_written: Vec<PathBuf>,
    /// The file system takes upper and lower case for the same name.
    pub any_case: bool,
    /// Windows' names and its home folders.
    pub windows: bool,
}

const NO_HOME: &str = "this machine has no home directory";
const NETWORK_PATH: &str = "network drives and paths are not supported";

/// `path` by its parts, however it is written (`C:\` and `\\?\C:\` are one).
fn parts(path: &Path, any_case: bool) -> Vec<String> {
    path.components()
        .map(|part| match part {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(disk) | Prefix::VerbatimDisk(disk) => format!("{}:", (disk as char).to_ascii_lowercase()),
                _ => prefix.as_os_str().to_string_lossy().to_lowercase(),
            },
            part if any_case => same_name(&part.as_os_str().to_string_lossy()),
            part => part.as_os_str().to_string_lossy().into_owned(),
        })
        .collect()
}

/// One spelling for the names such a file system takes for the same.
fn same_name(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let visible = |c: &char| !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    name.nfd().filter(visible).flat_map(char::to_uppercase).flat_map(char::to_lowercase).nfd().collect()
}

fn on_network(path: &Path) -> bool {
    matches!(path.components().next(), Some(Component::Prefix(prefix)) if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
}

/// Windows' names: a path on a drive, each part spelled as it is stored.
fn windows_error(raw: &str) -> Option<&'static str> {
    let path = raw.replace('/', "\\");
    let (path, long) = match path.strip_prefix("\\\\?\\") {
        Some(rest) => (rest, true),
        None => (path.as_str(), false),
    };
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if path.starts_with("\\\\") || (long && !drive) {
        return Some(NETWORK_PATH);
    }
    let names = if drive { &path[2..] } else { path };
    names.split('\\').any(|name| name.contains(':') || name.ends_with(['.', ' '])).then_some("not a plain file name")
}

/// The folders a policy refuses, for one direction.
struct Protected {
    folders: Vec<(PathBuf, Vec<String>)>,
    any_case: bool,
    write: bool,
}

impl Protected {
    fn refusal(&self, path: &Path) -> Option<String> {
        let at = parts(path, self.any_case);
        self.folders
            .iter()
            // A new folder must not hold a protected one either.
            .find(|(_, folder)| at.starts_with(folder) || (self.write && folder.starts_with(&at)))
            .map(|(folder, _)| format!("{} is protected ({})", path.display(), folder.display()))
    }
}

impl Policy {
    pub fn from_env(data_dir: &Path) -> Policy {
        let mut policy = Policy {
            home: dirs::home_dir().filter(|home| home.is_absolute()),
            data_dirs: vec![data_dir.to_path_buf()],
            never: Vec::new(),
            never_written: Vec::new(),
            any_case: cfg!(any(windows, target_os = "macos")),
            windows: cfg!(windows),
        };
        if policy.windows {
            let folders = |vars: &[&str], usual: &[&str]| -> Vec<PathBuf> {
                let set = vars.iter().filter_map(std::env::var_os).map(PathBuf::from);
                set.chain(usual.iter().map(PathBuf::from)).filter(|dir| dir.is_absolute()).collect()
            };
            policy.never = folders(&["APPDATA", "LOCALAPPDATA", "SystemRoot"], &["C:\\Windows"]);
            policy.never_written = folders(
                &["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData"],
                &["C:\\Program Files", "C:\\Program Files (x86)", "C:\\ProgramData"],
            );
        }
        policy
    }

    /// `None` without a home directory.
    fn protected(&self, write: bool) -> Option<Protected> {
        let home = self.home.as_ref()?;
        let mut folders = self.data_dirs.clone();
        folders.extend(self.never.iter().cloned());
        let mut in_home = PROTECTED_HOME.to_vec();
        if self.windows {
            in_home.extend(PROTECTED_HOME_WINDOWS);
        }
        if write {
            in_home.extend(PROTECTED_HOME_WRITE);
            folders.extend(self.never_written.iter().cloned());
        }
        let homes = [Some(home.clone()), home.canonicalize().ok()];
        for home in homes.iter().flatten() {
            // Part by part: `\\?\` paths know no `/`.
            folders.extend(in_home.iter().map(|rel| rel.split('/').fold(home.clone(), |dir, part| dir.join(part))));
        }
        let system = if write { PROTECTED_WRITE } else { PROTECTED_READ };
        folders.extend(system.iter().map(PathBuf::from));
        // Where a folder of the list is a link: its target too.
        let targets: Vec<PathBuf> = folders.iter().filter_map(|dir| dir.canonicalize().ok()).collect();
        folders.extend(targets);
        let folders = folders.into_iter().map(|dir| (parts(&dir, self.any_case), dir)).map(|(key, dir)| (dir, key)).collect();
        Some(Protected { folders, any_case: self.any_case, write })
    }

    /// `Some(reason)` when `path` (absolute, resolved) is protected for a
    /// read (`write` false) or a write.
    pub fn refusal(&self, path: &Path, write: bool) -> Option<String> {
        let Some(protected) = self.protected(write) else { return Some(NO_HOME.into()) };
        if on_network(path) {
            return Some(NETWORK_PATH.into());
        }
        if write && path.parent().is_none() {
            return Some("the file system root".into());
        }
        protected.refusal(path)
    }

    /// The source-side filter for entries inside a tree.
    pub fn read_filter(&self) -> PathFilter {
        let protected = self.protected(false);
        Arc::new(move |path: &Path| protected.as_ref().is_none_or(|protected| protected.refusal(path).is_some()))
    }

    /// `~` expanded, absolute, no `..`/`.` parts.
    pub fn expand(&self, raw: &str) -> Result<PathBuf, String> {
        let home = self.home.as_ref().ok_or(NO_HOME)?;
        // Before anything opens the path.
        if let Some(error) = self.windows.then(|| windows_error(raw)).flatten() {
            return Err(format!("{raw}: {error}"));
        }
        let path = if raw == "~" || raw.starts_with("~/") {
            let rest = raw.trim_start_matches('~').trim_start_matches('/');
            if rest.is_empty() {
                home.clone()
            } else {
                home.join(rest)
            }
        } else {
            PathBuf::from(raw)
        };
        if !path.is_absolute() {
            return Err(format!("{raw} is not an absolute path"));
        }
        // `Path::components` drops an inner `.`: read the raw parts too.
        if raw.split(['/', '\\']).any(|part| part == "." || part == "..")
            || path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        {
            return Err(format!("{raw} contains . or .."));
        }
        Ok(path)
    }

    /// A source root: expanded, resolved (a symlinked root counts as its
    /// target), not protected.
    pub fn source(&self, raw: &str) -> Result<PathBuf, String> {
        let path = self.expand(raw)?;
        let resolved = path.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
        for candidate in [&path, &resolved] {
            if let Some(reason) = self.refusal(candidate, false) {
                return Err(reason);
            }
        }
        Ok(resolved)
    }

    /// A destination: expanded, its nearest existing ancestor resolved (so a
    /// symlinked parent counts as its target), not protected, not existing.
    pub fn destination(&self, raw: &str) -> Result<PathBuf, String> {
        let path = self.expand(raw)?;
        let mut existing = path.as_path();
        let mut rest = Vec::new();
        loop {
            match std::fs::symlink_metadata(existing) {
                Ok(_) => break,
                // Any other error says nothing about what is there.
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", existing.display())),
                Err(_) => {
                    rest.push(existing.file_name().ok_or("the destination has no existing parent")?.to_os_string());
                    existing = existing.parent().ok_or("the destination has no existing parent")?;
                }
            }
        }
        let mut resolved = existing.canonicalize().map_err(|e| format!("{}: {e}", existing.display()))?;
        for part in rest.iter().rev() {
            resolved.push(part);
        }
        for candidate in [&path, &resolved] {
            if let Some(reason) = self.refusal(candidate, true) {
                return Err(reason);
            }
        }
        Ok(resolved)
    }
}

/// The command's `peers`: the other machine's install endpoints (hex),
/// newest first. Takes the array, the same array JSON-encoded or
/// comma-separated in a string (a string-only payload column), and an
/// older build's single `peer`.
pub fn payload_peers(payload: &serde_json::Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |raw: &str| {
        let hex = raw.trim().to_ascii_lowercase();
        if !hex.is_empty() && !out.contains(&hex) {
            out.push(hex);
        }
    };
    match &payload["peers"] {
        serde_json::Value::Array(items) => items.iter().filter_map(|v| v.as_str()).for_each(&mut push),
        serde_json::Value::String(text) => match serde_json::from_str::<Vec<String>>(text) {
            Ok(items) => items.iter().for_each(|s| push(s)),
            Err(_) => text.split(',').for_each(&mut push),
        },
        _ => {}
    }
    if let Some(peer) = payload["peer"].as_str() {
        push(peer);
    }
    out
}

/// The `peers` that are installs of `own_user` per the registry `entries`
/// (in the given order, this install's own endpoint left out). A peer the
/// registry lists for anyone else, or not at all, is dropped.
pub fn own_peers(entries: &[InstallEntry], own_user: &str, peers: &[String], own_endpoint: Option<&str>) -> Vec<EndpointId> {
    peers
        .iter()
        .filter(|peer| own_endpoint.is_none_or(|own| !own.eq_ignore_ascii_case(peer)))
        .filter(|peer| entries.iter().any(|e| e.user_id == own_user && e.endpoint_id.eq_ignore_ascii_case(peer)))
        .filter_map(|peer| parse_endpoint(&peer.to_ascii_lowercase()))
        .collect()
}

/// Whether the registry list lacks one of `peers` entirely (a new install
/// the last allowlist pass has not seen: worth one refresh).
fn unknown_peer(entries: &[InstallEntry], peers: &[String]) -> bool {
    peers.iter().any(|peer| !entries.iter().any(|e| e.endpoint_id.eq_ignore_ascii_case(peer)))
}

pub const NOT_OWN: &str = "the other machine is not one of your own installs";

/// [`own_peers`] on the install's registry list, refreshed once when a peer
/// is not on it yet. `Err` = none of them is this user's.
async fn resolve_peers(install: &InstallNode, own_endpoint: &str, peers: &[String]) -> Result<Vec<EndpointId>, String> {
    if peers.is_empty() {
        return Err("Malformed command payload (no peers).".into());
    }
    if unknown_peer(&install.installs(), peers) {
        let passes = install.passes();
        install.refresh();
        let _ = tokio::time::timeout(Duration::from_secs(30), install.passes_at_least(passes + 1)).await;
    }
    let entries = install.installs();
    let own = own_peers(&entries, install.user_id(), peers, Some(own_endpoint));
    if own.len() < peers.len() {
        log::warn!("file transfer: {} of {} peers are not this user's installs (dropped)", peers.len() - own.len(), peers.len());
    }
    if own.is_empty() {
        return Err(NOT_OWN.into());
    }
    Ok(own)
}

/// Runs this install's transfer commands. Cheap to clone.
#[derive(Clone)]
pub struct FileTransfers {
    inner: Arc<Inner>,
}

struct Inner {
    runtime: tokio::runtime::Handle,
    install: InstallNode,
    trpc: Arc<api::TrpcClient>,
    data_dir: PathBuf,
    policy: Policy,
    /// Command ids running here: a redelivered command is a no-op.
    claimed: Mutex<HashSet<String>>,
}

/// A host's `file_send` / `file_receive` arm: `Some((false, why))` when this
/// process cannot run it (complete it so); `None` = started or already
/// running (the task completes it itself).
/// `transfers` = the running install's (#EXP-2750: its backend's, the
/// daemon's one node, the desktop app's active account; `None` = no node).
pub fn dispatch(transfers: Option<&FileTransfers>, command: &PendingCommand) -> Option<(bool, String)> {
    match transfers {
        Some(transfers) => {
            transfers.start(command);
            None
        }
        None => Some((false, "P2P is not running on this machine.".to_string())),
    }
}

fn field(command: &PendingCommand, key: &str) -> String {
    command.payload[key].as_str().unwrap_or_default().to_string()
}

impl FileTransfers {
    pub fn new(runtime: tokio::runtime::Handle, install: InstallNode, trpc: Arc<api::TrpcClient>, data_dir: PathBuf) -> FileTransfers {
        let policy = Policy::from_env(&data_dir);
        FileTransfers { inner: Arc::new(Inner { runtime, install, trpc, data_dir, policy, claimed: Mutex::new(HashSet::new()) }) }
    }

    /// Starts `command` (a `file_send` or `file_receive`) unless it already
    /// runs here. Returns at once; the task completes the command.
    pub fn start(&self, command: &PendingCommand) {
        {
            let mut claimed = self.inner.claimed.lock().unwrap_or_else(|e| e.into_inner());
            if !claimed.insert(command.id.clone()) {
                return;
            }
        }
        let inner = Arc::clone(&self.inner);
        let command = command.clone();
        self.inner.runtime.spawn(async move {
            let transfer_id = field(&command, "transferId");
            let (ok, message) = if transfer_id.is_empty() || transfer_id.contains(['/', '\\', '.']) {
                (false, "Malformed command payload.".to_string())
            } else {
                match command.kind.as_str() {
                    SEND_KIND => send(&inner, &command, &transfer_id).await,
                    RECEIVE_KIND => receive(&inner, &command, &transfer_id).await,
                    _ => (false, "Unsupported command.".to_string()),
                }
            };
            log::info!("file transfer {transfer_id} ({}): {} ({message})", command.kind, if ok { "ok" } else { "failed" });
            let (trpc, id) = (Arc::clone(&inner.trpc), command.id.clone());
            let _ = tokio::task::spawn_blocking(move || {
                if let Err(err) = api::devices::complete_command(&trpc, &id, ok, Some(&message)) {
                    log::debug!("completeCommand failed (redelivery will retry): {err}");
                }
            })
            .await;
            inner.claimed.lock().unwrap_or_else(|e| e.into_inner()).remove(&command.id);
        });
    }
}

async fn report(inner: &Inner, report: TransferReport) -> Option<api::devices::TransferAnswer> {
    let trpc = Arc::clone(&inner.trpc);
    match tokio::task::spawn_blocking(move || api::devices::report_transfer(&trpc, &report)).await {
        Ok(Ok(answer)) => Some(answer),
        Ok(Err(err)) => {
            log::debug!("file transfer: reportTransfer failed: {err}");
            None
        }
        Err(_) => None,
    }
}

fn base(transfer_id: &str, role: &str, status: &str) -> TransferReport {
    TransferReport { transfer_id: transfer_id.to_string(), role: role.to_string(), status: status.to_string(), ..Default::default() }
}

async fn fail(inner: &Inner, transfer_id: &str, role: &str, error: String) -> (bool, String) {
    report(inner, TransferReport { error: Some(error.clone()), ..base(transfer_id, role, "failed") }).await;
    (false, error)
}

async fn node(install: &InstallNode) -> Option<Arc<enet_core::Node>> {
    for _ in 0..60 {
        if let Some(node) = install.node() {
            return Some(node);
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    None
}

async fn send(inner: &Arc<Inner>, command: &PendingCommand, transfer_id: &str) -> (bool, String) {
    let role = "send";
    let Some(node) = node(&inner.install).await else {
        return fail(inner, transfer_id, role, "P2P is not running on the source machine".into()).await;
    };
    let peers = match resolve_peers(&inner.install, &endpoint_hex(&node.endpoint_id()), &payload_peers(&command.payload)).await {
        Ok(p) => p,
        Err(e) => return fail(inner, transfer_id, role, e).await,
    };
    let model_id = field(command, "modelId");
    let (root, refuse) = if model_id.is_empty() {
        match inner.policy.source(&field(command, "srcPath")) {
            Ok(r) => (r, inner.policy.read_filter()),
            Err(e) => return fail(inner, transfer_id, role, format!("source: {e}")).await,
        }
    } else {
        // #EXP-2302: only the GGUF of an installed model, resolved by id.
        match genui_local::store::installed(&inner.data_dir, &model_id).map(|_| genui_local::store::model_file(&inner.data_dir, &model_id)) {
            Some(Ok(file)) => (file, Arc::new(|_: &Path| false) as PathFilter),
            _ => return fail(inner, transfer_id, role, format!("This device has no model {model_id}.")).await,
        }
    };
    log::info!("file transfer {transfer_id}: serving {} to {} install(s)", root.display(), peers.len());
    let mut end = node.xfer_offer(XferOffer { id: transfer_id.to_string(), peers, root, refuse });
    if let Some(answer) = report(inner, base(transfer_id, role, "running")).await.filter(|a| !a.ok) {
        node.xfer_withdraw(transfer_id);
        return (answer.status == "done", format!("Transfer {}.", answer.status));
    }
    let outcome = loop {
        tokio::select! {
            changed = end.changed() => {
                if changed.is_err() { break (false, "P2P stopped on the source machine.".to_string()); }
                match end.borrow().clone() {
                    Some(XferEnd::Done) => break (true, "Sent.".to_string()),
                    Some(XferEnd::Failed(e)) => break (false, format!("The destination gave up: {e}")),
                    None => {}
                }
            }
            _ = tokio::time::sleep(SOURCE_CHECK_EVERY) => {
                if let Some(answer) = report(inner, base(transfer_id, role, "running")).await {
                    if !answer.ok {
                        break (answer.status == "done", format!("Transfer {}.", answer.status));
                    }
                }
            }
        }
    };
    node.xfer_withdraw(transfer_id);
    outcome
}

pub fn journal_path(data_dir: &Path, transfer_id: &str) -> PathBuf {
    data_dir.join("transfers").join(format!("{transfer_id}.journal"))
}

/// Whether a retryable error names a peer that cannot serve it now (not
/// this install's offer, not reachable): the next listed peer may.
fn try_next_peer(err: &NetError) -> bool {
    matches!(err, NetError::NotFound(_) | NetError::Connect { .. })
}

async fn receive(inner: &Arc<Inner>, command: &PendingCommand, transfer_id: &str) -> (bool, String) {
    let role = "receive";
    let Some(node) = node(&inner.install).await else {
        return fail(inner, transfer_id, role, "P2P is not running on the destination machine".into()).await;
    };
    let peers = match resolve_peers(&inner.install, &endpoint_hex(&node.endpoint_id()), &payload_peers(&command.payload)).await {
        Ok(p) => p,
        Err(e) => return fail(inner, transfer_id, role, e).await,
    };
    let journal = journal_path(&inner.data_dir, transfer_id);
    let model = model_manifest(command);
    if !field(command, "modelId").is_empty() && model.is_none() {
        return fail(inner, transfer_id, role, "Malformed command payload (model).".into()).await;
    }
    // A resumed transfer's destination exists already: resolve it as is
    // (enet-core refuses an existing one only on a fresh transfer).
    let dest = match &model {
        Some(manifest) => match model_destination(&inner.data_dir, manifest, journal.exists()) {
            Ok(d) => d,
            Err(e) => return fail(inner, transfer_id, role, e).await,
        },
        None => match inner.policy.destination(&field(command, "destPath")) {
            Ok(d) => d,
            Err(e) => return fail(inner, transfer_id, role, format!("destination: {e}")).await,
        },
    };
    if let Some(manifest) = &model {
        genui_local::local::pull_started(manifest);
    }
    let outcome = receive_into(inner, &node, &peers, transfer_id, &dest, &journal, model.as_ref()).await;
    if let Some(manifest) = &model {
        let result = if outcome.0 {
            let staging = dest.parent().map(Path::to_path_buf).unwrap_or_default();
            let installed = genui_local::store::install_pulled(&inner.data_dir, &staging, manifest);
            match &installed {
                Ok(()) => {
                    report(
                        inner,
                        TransferReport {
                            files: Some(1),
                            files_done: Some(1),
                            bytes: Some(manifest.bytes),
                            bytes_done: Some(manifest.bytes),
                            ..base(transfer_id, role, "done")
                        },
                    )
                    .await;
                }
                Err(err) => {
                    report(inner, TransferReport { error: Some(err.clone()), ..base(transfer_id, role, "failed") }).await;
                }
            }
            installed
        } else {
            Err(outcome.1.clone())
        };
        genui_local::local::pull_ended(&inner.data_dir, &manifest.id, result.clone());
        return match result {
            Ok(()) => (true, format!("{} installed, its sha256 verified.", manifest.name)),
            Err(err) => (false, err),
        };
    }
    outcome
}

/// #EXP-2302: the manifest the server recorded (strings in the payload).
fn model_manifest(command: &PendingCommand) -> Option<genui_local::store::Manifest> {
    let id = field(command, "modelId");
    let sha256 = field(command, "sha256").to_ascii_lowercase();
    let bytes = command.payload["bytes"].as_str().and_then(|b| b.parse().ok()).or_else(|| command.payload["bytes"].as_u64())?;
    let valid = genui_local::store::valid_id(&id) && sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
    let some = |key: &str| Some(field(command, key)).filter(|v| !v.trim().is_empty());
    valid.then(|| genui_local::store::Manifest {
        name: some("name").unwrap_or_else(|| id.clone()),
        id,
        version: some("version"),
        quant: some("quant"),
        bytes,
        sha256,
    })
}

/// #EXP-2302: where a pulled model lands: `<staging>/model.gguf` (a fresh
/// staging dir, kept as is when the journal says the pull resumes).
fn model_destination(data_dir: &Path, manifest: &genui_local::store::Manifest, resume: bool) -> Result<PathBuf, String> {
    if genui_local::store::installed(data_dir, &manifest.id).is_some() {
        return Err(format!("{} is already on this device.", manifest.name));
    }
    let staging = genui_local::store::ui_dir(data_dir).join(format!("{}{}", genui_local::store::STAGING_PREFIX, manifest.id));
    let staging = if resume && staging.is_dir() { staging } else { genui_local::store::staging_dir(data_dir, &manifest.id)? };
    Ok(staging.join(genui_local::store::MODEL_FILE))
}

async fn receive_into(
    inner: &Arc<Inner>,
    node: &Arc<enet_core::Node>,
    peers: &[EndpointId],
    transfer_id: &str,
    dest: &Path,
    journal: &Path,
    model: Option<&genui_local::store::Manifest>,
) -> (bool, String) {
    let role = "receive";
    let (node, peers, dest, journal) = (Arc::clone(node), peers.to_vec(), dest.to_path_buf(), journal.to_path_buf());
    log::info!("file transfer {transfer_id}: receiving into {} ({} peer install(s))", dest.display(), peers.len());
    let progress = Arc::new(XferProgress::default());
    let mut backoff = BACKOFF_MIN;
    let mut last_progress = (Instant::now(), 0u64);
    // `at` = the peer tried next; `misses` = peers in a row that could not
    // serve it (a full round of them = wait before the next).
    let (mut at, mut misses) = (0usize, 0usize);
    loop {
        let peer = peers[at % peers.len()];
        let fetch = {
            let (node, dest, journal, progress, id) = (Arc::clone(&node), dest.clone(), journal.clone(), Arc::clone(&progress), transfer_id.to_string());
            tokio::spawn(async move { node.xfer_fetch(peer, &id, &dest, &journal, progress).await })
        };
        let abort = fetch.abort_handle();
        let mut fetch = fetch;
        let result = loop {
            tokio::select! {
                r = &mut fetch => break r.unwrap_or_else(|e| Err(NetError::Transport(e.to_string()))),
                _ = tokio::time::sleep(PROGRESS_EVERY) => {
                    let done = progress.bytes_done.load(Ordering::Relaxed);
                    if done > last_progress.1 { last_progress = (Instant::now(), done); }
                    if let Some(manifest) = model {
                        // Whole percent steps: the Models report moves at most 100 times.
                        let total = manifest.bytes.max(1);
                        genui_local::local::pull_progress(&manifest.id, done * 100 / total * total / 100);
                    }
                    let answer = report(inner, TransferReport {
                        files: Some(progress.files.load(Ordering::Relaxed)),
                        files_done: Some(progress.files_done.load(Ordering::Relaxed)),
                        bytes: Some(progress.bytes.load(Ordering::Relaxed)),
                        bytes_done: Some(done),
                        ..base(transfer_id, role, "running")
                    }).await;
                    if let Some(answer) = answer.filter(|a| !a.ok) {
                        // Wait for the abort to land: its file workers stop with it
                        // (no byte is written after the command completes).
                        abort.abort();
                        let _ = (&mut fetch).await;
                        let _ = node.xfer_fail(peer, transfer_id, answer.status.clone()).await;
                        // An ended transfer never resumes: its journal goes (what arrived stays).
                        let _ = tokio::fs::remove_file(&journal).await;
                        return (false, format!("Transfer {} on the server.", answer.status));
                    }
                }
            }
        };
        match result {
            Ok(summary) => {
                let _ = tokio::fs::remove_file(&journal).await;
                // A model is done only once its sha256 is checked (the caller).
                if model.is_none() { report(
                    inner,
                    TransferReport {
                        files: Some(summary.files),
                        files_done: Some(summary.files),
                        bytes: Some(summary.bytes),
                        bytes_done: Some(summary.bytes),
                        skipped: Some(summary.skipped.clone()),
                        ..base(transfer_id, role, "done")
                    },
                )
                .await; }
                let resumed = if summary.resumed_files > 0 { format!(" ({} already there from an earlier attempt)", summary.resumed_files) } else { String::new() };
                let skipped = if summary.skipped.is_empty() { String::new() } else { format!(", {} skipped", summary.skipped.len()) };
                return (true, format!("Received {} files, {} bytes{resumed}{skipped}, every checksum verified.", summary.files, summary.bytes));
            }
            Err(e) if enet_core::xfer_retryable(&e) && last_progress.0.elapsed() < STALL_LIMIT => {
                // Progress since the last try resets the wait.
                let done = progress.bytes_done.load(Ordering::Relaxed);
                if done > last_progress.1 {
                    last_progress = (Instant::now(), done);
                    backoff = BACKOFF_MIN;
                    misses = 0;
                }
                let next = try_next_peer(&e);
                if next {
                    at += 1;
                    misses += 1;
                }
                if next && misses < peers.len() {
                    continue;
                }
                misses = 0;
                log::info!("file transfer {transfer_id}: {e}; retrying in {}s", backoff.as_secs());
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(BACKOFF_MAX);
                if let Some(answer) = report(inner, base(transfer_id, role, "running")).await {
                    if !answer.ok {
                        let _ = tokio::fs::remove_file(&journal).await;
                        return (false, format!("Transfer {} on the server.", answer.status));
                    }
                }
            }
            Err(e) => {
                let error = if enet_core::xfer_retryable(&e) { format!("no progress for {} min: {e}", STALL_LIMIT.as_secs() / 60) } else { e.to_string() };
                let _ = node.xfer_fail(peer, transfer_id, error.clone()).await;
                let _ = tokio::fs::remove_file(&journal).await;
                return fail(inner, transfer_id, role, error).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(home: &Path, data: &Path) -> Policy {
        Policy {
            home: Some(home.to_path_buf()),
            data_dirs: vec![data.to_path_buf()],
            never: Vec::new(),
            never_written: Vec::new(),
            any_case: false,
            windows: false,
        }
    }

    #[test]
    fn without_a_home_every_path_is_refused() {
        let p = Policy { home: None, ..policy(Path::new("/"), Path::new("/d")) };
        assert_eq!(p.refusal(Path::new("/x"), false).as_deref(), Some(NO_HOME));
        assert_eq!(p.source("/tmp").unwrap_err(), NO_HOME);
        assert_eq!(p.destination("/tmp/new").unwrap_err(), NO_HOME);
        assert!(p.read_filter()(Path::new("/x")));
    }

    #[test]
    fn upper_and_lower_case_are_one_name_where_the_file_system_says_so() {
        let exact = policy(Path::new("/home/u"), Path::new("/d"));
        let any = Policy { any_case: true, ..exact.clone() };
        for path in ["/home/u/.SSH/id", "/HOME/U/.ssh", "/home/u/.s\u{17f}h", "/home/u/.ss\u{200d}h", "/home/u/library/COOKIES/x"] {
            assert!(any.refusal(Path::new(path), false).is_some(), "{path}");
            assert!(any.read_filter()(Path::new(path)), "{path}");
            assert!(exact.refusal(Path::new(path), false).is_none(), "{path}");
        }
        // One name, composed or not.
        let umlaut = Policy { any_case: true, ..policy(Path::new("/home/J\u{fc}rg"), Path::new("/d")) };
        assert!(umlaut.refusal(Path::new("/home/Ju\u{308}rg/.ssh"), false).is_some());
        assert!(any.refusal(Path::new("/home/u/Music"), true).is_none());
    }

    #[test]
    fn the_given_folders_and_windows_home_are_protected() {
        let p = Policy {
            never: vec!["/w/Windows".into()],
            never_written: vec!["/w/Programs".into()],
            any_case: true,
            windows: true,
            ..policy(Path::new("/w/u"), Path::new("/d"))
        };
        for write in [false, true] {
            assert!(p.refusal(Path::new("/w/windows/x"), write).is_some());
            assert!(p.refusal(Path::new("/w/u/appdata/Roaming/x"), write).is_some());
            assert_eq!(p.refusal(Path::new("/w/programs/x"), write).is_some(), write);
        }
        assert!(!policy(Path::new("/w/u"), Path::new("/d")).read_filter()(Path::new("/w/u/AppData")));
    }

    #[test]
    fn what_starts_at_sign_in_is_read_but_not_written() {
        let p = policy(Path::new("/home/u"), Path::new("/d"));
        for path in ["/home/u/.config/autostart/x", "/home/u/.config/systemd/user/x", "/home/u/Library/LaunchAgents/x"] {
            assert!(p.refusal(Path::new(path), true).is_some(), "{path}");
            assert!(p.refusal(Path::new(path), false).is_none(), "{path}");
        }
        // Nor a new folder around a protected one.
        assert!(p.refusal(Path::new("/home/u/.config"), true).is_some());
        assert!(p.refusal(Path::new("/home/u/.config"), false).is_none());
        assert!(p.refusal(Path::new("/home/u/.config/app"), true).is_none());
    }

    #[test]
    fn windows_paths_are_on_a_drive_with_plain_names() {
        for bad in [
            r"\\server\share\x",
            "//server/share/x",
            r"\/server\share",
            r"\\?\UNC\server\share",
            r"\\.\C:\x",
            r"C:\u\.ssh.",
            r"C:\u\.ssh \id",
            r"C:\u\.ssh::$INDEX_ALLOCATION\id",
            "~/a:b",
        ] {
            assert!(windows_error(bad).is_some(), "{bad}");
        }
        for good in [r"C:\u\Music", "C:/u/Music", r"\\?\C:\u\Music", "~/Music", "~", r"D:\"] {
            assert_eq!(windows_error(good), None, "{good}");
        }
    }

    /// The real folders of this Windows, and a link that needs no rights.
    #[cfg(windows)]
    #[test]
    fn windows_folders_are_protected() {
        let p = Policy::from_env(Path::new("C:\\exp-data"));
        let home = p.home.clone().expect("a home").display().to_string();
        let long = format!("\\\\?\\{home}");
        for write in [false, true] {
            for path in [
                format!("{home}\\.ssh\\id"),
                format!("{home}\\.SSH"),
                format!("{long}\\.Ssh\\id"),
                format!("{long}\\.config\\gh\\hosts.yml"),
                format!("{home}\\appdata\\Roaming\\x"),
                format!("{}\\x", std::env::var("LOCALAPPDATA").unwrap()),
                "c:\\WINDOWS\\win.ini".into(),
                "C:\\exp-data\\x".into(),
                "\\\\server\\share\\x".into(),
                "\\\\?\\UNC\\server\\share\\x".into(),
            ] {
                assert!(p.refusal(Path::new(&path), write).is_some(), "{path} ({write})");
            }
            for path in [format!("{home}\\Music\\x"), format!("{long}\\Music\\x"), "D:\\x".into()] {
                assert_eq!(p.refusal(Path::new(&path), write), None, "{path} ({write})");
            }
            for path in ["C:\\Program Files\\x", "c:\\program files (x86)\\x", "C:\\PROGRAMDATA\\x"] {
                assert_eq!(p.refusal(Path::new(path), write).is_some(), write, "{path}");
            }
        }
        assert!(p.source("//server/share/x").unwrap_err().contains(NETWORK_PATH));

        // Real files, in a home of the test's own beside the real one's.
        let dir = PathBuf::from(&home).join(format!("steer-ft-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".ssh")).unwrap();
        std::fs::create_dir_all(dir.join("music")).unwrap();
        std::fs::write(dir.join(".ssh/id"), b"k").unwrap();
        std::fs::write(dir.join("music/a"), b"a").unwrap();
        let link = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(dir.join("innocent")).arg(dir.join(".ssh")).status().unwrap();
        assert!(link.success());
        let q = Policy { home: Some(dir.clone()), ..p };
        let at = |rel: &str| format!("{}\\{rel}", dir.display());
        for path in [".ssh", ".SSH\\ID", "innocent", "innocent\\id"] {
            assert!(q.source(&at(path)).unwrap_err().contains("protected"), "{path}");
        }
        for path in [".SSH\\new", ".AWS\\new", "innocent\\new", "AppData\\new"] {
            assert!(q.destination(&at(path)).unwrap_err().contains("protected"), "{path}");
        }
        // The long form knows no `/`: not a new name, an error.
        let slash = format!("\\\\?\\{}/innocent/new", dir.display());
        assert!(q.destination(&slash).is_err(), "{slash}");
        let root = q.source(&at("music")).unwrap();
        assert!(root.is_dir());
        assert_eq!(q.source(&root.display().to_string()).unwrap(), root, "the long form works");
        assert_eq!(q.source("~/MUSIC/a").unwrap(), root.join("a"));
        assert_eq!(q.destination(&at("music\\new\\deeper")).unwrap(), root.join("new").join("deeper"));
        // Inside the whole home the protected folder and the link are left out.
        let skip = q.read_filter();
        let whole = q.source(&dir.display().to_string()).unwrap();
        assert!(skip(&whole.join(".ssh")) && !skip(&whole.join("music")));
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let list = runtime.block_on(enet_core::build_manifest(&whole, &skip)).unwrap();
        let names: Vec<String> = list.files.iter().map(|file| file.path.replace('\\', "/")).collect();
        assert_eq!(names, ["music/a"]);
        std::fs::remove_dir(dir.join("innocent")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn protected_paths_are_refused() {
        let p = policy(Path::new("/home/u"), Path::new("/home/u/.local/share/exp-data"));
        for (path, write) in [
            ("/home/u/.ssh", false),
            ("/home/u/.ssh/id_ed25519", false),
            ("/home/u/.local/share/keyrings/login.keyring", false),
            ("/home/u/.local/share/exp-data/accounts", true),
            ("/home/u/.claude/.credentials.json", false),
            ("/proc/self/environ", false),
            ("/System/Volumes/Data/Users/u/.ssh", false),
            ("/etc/x", true),
            ("/private/etc/hosts", true),
            ("/private/var/db/x", true),
            ("/home/u", true),
            ("/", true),
        ] {
            assert!(p.refusal(Path::new(path), write).is_some(), "{path} ({write}) must be refused");
        }
        for (path, write) in [("/home/u/Music", false), ("/home/u/Music/new", true), ("/home/u", false), ("/run/media/sd/wow", true), ("/etc/hostname", false), ("/private/tmp/x", true)] {
            assert!(p.refusal(Path::new(path), write).is_none(), "{path} ({write}) is allowed");
        }
        // Prefix by component, not by string.
        assert!(p.refusal(Path::new("/home/u/.sshkeys-backup"), false).is_none());
        // Inside a tree the same rule skips an entry.
        let skip = p.read_filter();
        assert!(skip(Path::new("/home/u/.ssh/id_ed25519")) && skip(Path::new("/home/u/.local/share/exp-data/x")));
        assert!(!skip(Path::new("/home/u/Music/a.ogg")));
    }

    // `/x` is no absolute path on Windows.
    #[cfg(unix)]
    #[test]
    fn expand_takes_absolute_or_home_paths_without_dots() {
        let p = policy(Path::new("/home/u"), Path::new("/d"));
        assert_eq!(p.expand("~/a/b").unwrap(), PathBuf::from("/home/u/a/b"));
        assert_eq!(p.expand("~").unwrap(), PathBuf::from("/home/u"));
        assert_eq!(p.expand("/x/y").unwrap(), PathBuf::from("/x/y"));
        for bad in ["a/b", "~/a/../.ssh", "/x/./y", "~user/x", "/x/.."] {
            assert!(p.expand(bad).is_err(), "{bad} must be refused");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_into_a_protected_dir_is_refused_on_both_sides() {
        // Under /tmp: macOS's per-user temp dir resolves into /private/var.
        let dir = PathBuf::from("/tmp").join(format!("steer-ft-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let home = dir.join("home");
        std::fs::create_dir_all(home.join(".ssh")).unwrap();
        std::fs::write(home.join(".ssh/id"), b"k").unwrap();
        std::fs::create_dir_all(home.join("music")).unwrap();
        std::os::unix::fs::symlink(home.join(".ssh"), home.join("innocent")).unwrap();
        let home = home.canonicalize().unwrap();
        let p = policy(&home, &dir.join("data"));
        assert!(p.source("~/innocent").unwrap_err().contains("protected"));
        assert!(p.destination("~/innocent/new").unwrap_err().contains("protected"));
        assert_eq!(p.source("~/music").unwrap(), home.join("music"));
        assert_eq!(p.destination("~/music/new/deeper").unwrap(), home.join("music/new/deeper"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn entry(user: &str, endpoint: &str) -> InstallEntry {
        InstallEntry {
            install_id: format!("inst-{}", &endpoint[..8]),
            user_id: user.to_string(),
            kind: "desktop".to_string(),
            label: None,
            platform: None,
            endpoint_id: endpoint.to_string(),
            x25519_public: String::new(),
            last_seen_at: None,
            device_id: Some("dev-1".to_string()),
        }
    }

    fn hex() -> String {
        endpoint_hex(&enet_core::Identity::generate().endpoint_id())
    }

    #[test]
    fn only_the_own_users_installs_pass_the_peer_check() {
        let me = "0b4e5a1c-7f2d-4c1e-9a3b-2f6d8e0c1a55";
        let teammate = "9c1d2e3f-4a5b-4c6d-8e7f-0a1b2c3d4e5f";
        let (mine, theirs, unknown, own) = (hex(), hex(), hex(), hex());
        let entries = vec![entry(me, &mine), entry(teammate, &theirs), entry(me, &own)];
        // Mine passes (any case); a teammate's and an unlisted one never do.
        assert_eq!(own_peers(&entries, me, &[mine.to_ascii_uppercase()], Some(own.as_str())), vec![parse_endpoint(&mine).unwrap()]);
        assert!(own_peers(&entries, me, std::slice::from_ref(&theirs), Some(own.as_str())).is_empty(), "another user's install is refused");
        assert!(own_peers(&entries, me, std::slice::from_ref(&unknown), Some(own.as_str())).is_empty());
        // The same endpoint listed for the teammate is refused even with my user id elsewhere.
        assert!(own_peers(&[entry(teammate, &mine)], me, std::slice::from_ref(&mine), None).is_empty());
        // A mixed list keeps only mine, in order; this install itself is never a peer.
        let list = vec![theirs.clone(), own.clone(), mine.clone(), "not-hex".to_string()];
        assert_eq!(own_peers(&entries, me, &list, Some(own.as_str())), vec![parse_endpoint(&mine).unwrap()]);
        assert!(unknown_peer(&entries, std::slice::from_ref(&unknown)));
        assert!(!unknown_peer(&entries, &[mine.clone(), theirs.clone()]));
    }

    #[test]
    fn payload_peers_reads_the_list_and_older_shapes() {
        let (a, b) = (hex(), hex());
        let list = serde_json::json!({ "peers": [a, b, a.to_ascii_uppercase()] });
        assert_eq!(payload_peers(&list), vec![a.clone(), b.clone()]);
        let encoded = serde_json::json!({ "peers": serde_json::to_string(&[&a, &b]).unwrap() });
        assert_eq!(payload_peers(&encoded), vec![a.clone(), b.clone()]);
        let comma = serde_json::json!({ "peers": format!("{a}, {b}") });
        assert_eq!(payload_peers(&comma), vec![a.clone(), b.clone()]);
        assert_eq!(payload_peers(&serde_json::json!({ "peer": a })), vec![a.clone()]);
        assert!(payload_peers(&serde_json::json!({})).is_empty());
    }

    #[test]
    fn a_peer_that_cannot_serve_moves_to_the_next() {
        assert!(try_next_peer(&NetError::NotFound("unknown transfer".into())));
        assert!(try_next_peer(&NetError::Connect { peer: "p".into(), reason: "no route".into() }));
        assert!(!try_next_peer(&NetError::Transport("reset".into())));
    }

    #[test]
    fn the_journal_lives_in_the_data_dir() {
        assert_eq!(journal_path(Path::new("/d"), "t1"), PathBuf::from("/d/transfers/t1.journal"));
    }
}
