//! EXP-1457 step 1 (#VAPP-37): every desktop app and CLI daemon install runs
//! one eNet node (`enet-core`) and registers it with the install registry.
//! The ONE place both hosts use: the identity file, the node start on the
//! steer tokio runtime, `installs.register` on every start, and the access
//! allowlist = the endpoint ids `installs.list` returns for every team the
//! user is in (refreshed on start, every [`ALLOWLIST_REFRESH`] and on a team
//! change). The chat channel carries the opt-in [`PING_ENV`] ping and,
//! EXP-1458, agent-to-agent messages ([`DirectPayload`], sealed as stored;
//! received ones land in `coding::direct_inbox`). Once registered the node
//! also runs the install's KEY HOLDER (`seal_keys.rs`), the process's
//! `coding::sealing` service, whose `deliver_direct` sends through here.
//!
//! Identity: 32 secret-key bytes as one lowercase hex line in a 0600 file
//! (the locked file-store posture of `api::token_store`, never the OS
//! keyring), per ACCOUNT because the registry binds an endpoint id to one
//! user: `{data_dir}/accounts/{account_id}/enet-identity` for the desktop app,
//! `cli-enet-identity` beside it for the daemon (the two share a data dir,
//! the same split as `device-id`/`cli-device-id`). Never synced, never
//! uploaded: only the public endpoint id and the derived X25519 key leave.

use std::collections::{BTreeSet, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use api::error::ApiError;
use api::installs::{InstallEntry, RegisterInstall};
use enet_core::{EndpointId, Event, Identity, NetConfig, Node, PushKeypair, RelayChoice, RelayUrl, Ticket};
use tokio::sync::{watch, Notify};

use crate::seal_keys::KeyHolder;

pub use enet_core::NetConfig as EnetConfig;

/// How often the allowlist is reloaded besides start and team changes.
pub const ALLOWLIST_REFRESH: Duration = Duration::from_secs(10 * 60);

/// The fastest a refused unknown peer re-reads the allowlist.
pub const REFUSED_REFRESH: Duration = Duration::from_secs(60);

/// How soon a failed `installs.register` is retried.
pub const REGISTER_RETRY: Duration = Duration::from_secs(30);

/// #EXP-2396: the longest an `Unknown device` refusal waits before the next
/// `installs.register` (the backoff doubles from [`REGISTER_RETRY`] up to it).
pub const UNKNOWN_DEVICE_RETRY_MAX: Duration = Duration::from_secs(60 * 60);

/// Set (to anything) to ping every allowed peer over chat after each
/// allowlist pass and log the acked round trip: the live check.
pub const PING_ENV: &str = "EXP_ENET_PING";

/// The ping body. Not content: a fixed probe.
pub const PING_BODY: &[u8] = b"exp-enet-ping/1";

/// The type tag of an agent-to-agent message on `exp/enet/chat/1`.
pub const DIRECT_TAG: &str = "exp-msg";

/// How long one agent-to-agent send waits for its ack.
pub const DIRECT_SEND_TIMEOUT: Duration = Duration::from_secs(20);

/// How long a send to a peer missing from the allowlist waits for the one
/// refresh it triggers.
pub const DIRECT_REFRESH_WAIT: Duration = Duration::from_secs(10);

/// EXP-1458 (contract addendum 3): one agent-to-agent message over eNet
/// chat, the sealed fields exactly as the server stored them:
/// `{t:"exp-msg", v:1, messageId, sessionId, rootId, createdAt,
/// authorSessionId, body, card?}`. Never opened in transit.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectPayload {
    pub t: String,
    pub v: u32,
    pub message_id: String,
    pub session_id: String,
    pub root_id: String,
    #[serde(default)]
    pub created_at: Option<String>,
    pub author_session_id: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<serde_json::Value>,
}

/// The chat body for `message` (a sealed row the server accepted), or
/// `None` when it is no agent-to-agent message (no target session, root or
/// sender session, or nothing sealed to carry).
pub fn direct_payload(message: &domain::rows::MessageRow) -> Option<Vec<u8>> {
    let payload = DirectPayload {
        t: DIRECT_TAG.to_string(),
        v: 1,
        message_id: message.id.clone(),
        session_id: message.session_id.clone(),
        root_id: message.root_id.clone().unwrap_or_default(),
        created_at: message.created_at.clone(),
        author_session_id: message.author_session_id.clone().unwrap_or_default(),
        body: message.body.clone(),
        card: message.card.clone(),
    };
    valid(&payload).then(|| serde_json::to_vec(&payload).ok()).flatten()
}

/// A chat body back into the pending-input row the pickup feeds: `None`
/// for anything else (the ping) or a payload that breaks the rules (ids
/// missing, the sender = the target, a body or card that is not sealed).
pub fn parse_direct_payload(body: &[u8]) -> Option<domain::rows::MessageRow> {
    if !body.starts_with(b"{") {
        return None;
    }
    let payload: DirectPayload = serde_json::from_slice(body).ok()?;
    if payload.t != DIRECT_TAG || payload.v != 1 || !valid(&payload) {
        return None;
    }
    Some(domain::rows::MessageRow {
        id: payload.message_id,
        // Keyed by its session like a synced row (#EXP-1730 `session_id`);
        // the legacy conversation is the Electric copy's business.
        conversation_id: String::new(),
        session_id: payload.session_id,
        root_id: Some(payload.root_id),
        author_kind: Some(domain::contract::MESSAGE_AUTHOR_KIND_AGENT.to_string()),
        author_session_id: Some(payload.author_session_id),
        body: payload.body,
        card: payload.card,
        created_at: payload.created_at,
        ..Default::default()
    })
}

fn valid(payload: &DirectPayload) -> bool {
    let present = |s: &str| !s.is_empty();
    present(&payload.message_id)
        && present(&payload.session_id)
        && present(&payload.root_id)
        && present(&payload.author_session_id)
        && payload.author_session_id != payload.session_id
        && (payload.body.is_some() || payload.card.is_some())
        && payload.body.as_deref().is_none_or(|b| b.starts_with(enet_core::sealed::SEALED_BODY_PREFIX))
        && payload.card.as_ref().is_none_or(|c| c.get("sealed").is_some_and(serde_json::Value::is_string))
}

/// Which kind of install this process is (`installs.kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallKind {
    Desktop,
    Daemon,
    /// #EXP-2161: a member space's daemon (member-space.json THE INSTALL).
    Space,
}

impl InstallKind {
    pub fn as_str(self) -> &'static str {
        match self {
            InstallKind::Desktop => "desktop",
            InstallKind::Daemon => "daemon",
            InstallKind::Space => "space",
        }
    }

    fn identity_file(self) -> &'static str {
        match self {
            InstallKind::Desktop => "enet-identity",
            InstallKind::Daemon | InstallKind::Space => "cli-enet-identity",
        }
    }
}

/// `{data_dir}/accounts/{account_id}/{enet-identity|cli-enet-identity}`.
pub fn identity_path(data_dir: &Path, account_id: &str, kind: InstallKind) -> PathBuf {
    data_dir.join("accounts").join(account_id).join(kind.identity_file())
}

/// The identity in `path`, minted (and written 0600) on first use. A file
/// that exists but is malformed is replaced by a fresh identity (it was
/// never usable, so nothing can be pinned to it); an unreadable one is an
/// error, never minted over.
pub fn load_or_create_identity(path: &Path) -> std::io::Result<Identity> {
    load_or_mint_identity(path).map(|(identity, _)| identity)
}

/// [`load_or_create_identity`], and whether THIS call minted it (#EXP-1950:
/// a minted identity is a new install, whose pin store is written first).
pub fn load_or_mint_identity(path: &Path) -> std::io::Result<(Identity, bool)> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            if let Some(identity) = parse_identity(&text) {
                return Ok((identity, false));
            }
            log::warn!("enet: {} is malformed; minting a new identity", path.display());
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    let identity = Identity::generate();
    write_identity(path, &identity)?;
    Ok((identity, true))
}

/// #FEED-399: the identity of the account's OTHER ordinary install on this
/// machine (the desktop app's beside the daemon's, and back), when its file
/// exists and reads; never minted, never a space's.
pub fn colocated_identity(spec: &InstallSpec) -> Option<Identity> {
    let other = match spec.kind {
        InstallKind::Desktop => InstallKind::Daemon,
        InstallKind::Daemon => InstallKind::Desktop,
        InstallKind::Space => return None,
    };
    let text = std::fs::read_to_string(spec.identity_path.with_file_name(other.identity_file())).ok()?;
    parse_identity(&text)
}

/// Deletes the identity (after a revoke: the endpoint id can never register
/// again, so the next start mints a new one).
pub fn forget_identity(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => log::warn!("enet: removing {} failed: {err}", path.display()),
    }
}

/// Explicit sign-out from ANOTHER process than the node's (`exponential
/// logout` while the daemon runs or not): revokes the install whose identity
/// is stored at `path` and forgets it. Never mints. An error = it may still be
/// registered. BLOCKING.
pub fn revoke_stored_blocking(trpc: &api::TrpcClient, path: &Path) -> Result<(), api::ApiError> {
    api::installs::revoke_stored(trpc, path)
}

fn parse_identity(text: &str) -> Option<Identity> {
    let bytes = data_encoding::HEXLOWER_PERMISSIVE.decode(text.trim().as_bytes()).ok()?;
    Identity::from_slice(&bytes).ok()
}

fn write_identity(path: &Path, identity: &Identity) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
    }
    // Write a sibling then rename: a torn write never leaves half a key.
    let tmp = path.with_extension("tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(data_encoding::HEXLOWER.encode(&identity.to_bytes()).as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}

/// Lowercase hex of the 32-byte public key: the registry's `endpointId`.
pub fn endpoint_hex(id: &EndpointId) -> String {
    data_encoding::HEXLOWER.encode(id.as_bytes())
}

/// Parses a registry `endpointId`.
pub fn parse_endpoint(hex: &str) -> Option<EndpointId> {
    let bytes: [u8; 32] = data_encoding::HEXLOWER.decode(hex.as_bytes()).ok()?.try_into().ok()?;
    EndpointId::from_bytes(&bytes).ok()
}

/// The install's X25519 public key (`PushKeypair::derive`), unpadded base64url.
pub fn x25519_public(identity: &Identity) -> String {
    data_encoding::BASE64URL_NOPAD.encode(&PushKeypair::derive(identity).public())
}

/// The UTF-8 string the identity signs (server: `installMessage`).
pub fn install_message(user_id: &str, endpoint_id: &str, x25519_public: &str, signed_at: &str) -> String {
    format!("exp-install-v1\n{user_id}\n{endpoint_id}\n{x25519_public}\n{signed_at}")
}

/// What this install sends to `installs.register`, signed at `signed_at`.
pub struct Registration<'a> {
    pub kind: InstallKind,
    pub user_id: &'a str,
    pub device_id: Option<&'a str>,
    pub label: Option<&'a str>,
    pub platform: Option<&'a str>,
}

impl Registration<'_> {
    pub fn sign(&self, identity: &Identity, signed_at: &str) -> RegisterInstall {
        let endpoint_id = endpoint_hex(&identity.endpoint_id());
        let x25519_public = x25519_public(identity);
        let message = match self.kind {
            InstallKind::Space => {
                enet_core::install_trust::space_registration_message(self.user_id, &endpoint_id, &x25519_public, signed_at)
            }
            _ => install_message(self.user_id, &endpoint_id, &x25519_public, signed_at),
        };
        let signature = data_encoding::BASE64URL_NOPAD.encode(&identity.sign(message.as_bytes()));
        RegisterInstall {
            kind: self.kind.as_str().to_string(),
            label: self.label.map(|label| label.chars().take(64).collect()),
            platform: self.platform.map(str::to_string),
            device_id: self.device_id.map(str::to_string),
            endpoint_id,
            x25519_public,
            signed_at: signed_at.to_string(),
            signature,
        }
    }
}

/// The registry the node talks to: `installs.*` over tRPC in the apps, a
/// fake in the tests. Blocking calls (the tRPC stack is blocking reqwest);
/// the node runs them on tokio's blocking pool.
pub trait InstallRegistry: Send + Sync + 'static {
    /// The install id.
    fn register(&self, input: &RegisterInstall) -> Result<String, ApiError>;
    fn list(&self, team_id: &str) -> Result<Vec<InstallEntry>, ApiError>;
    fn revoke(&self, install_id: &str) -> Result<(), ApiError>;
    /// EXP-1458: the `sessionKeys.*` half, for the install's key holder
    /// (`seal_keys.rs`); `None` = no holder (tests that only register).
    fn keys(self: Arc<Self>) -> Option<Arc<dyn crate::seal_keys::KeyApi>> {
        None
    }
    /// #EXP-1950: the `installs.trust` half (install approval and the pin
    /// store); `None` = no rule (tests that only register).
    fn trust(self: Arc<Self>) -> Option<Arc<dyn crate::install_trust::TrustApi>> {
        None
    }
    /// #FEED-311: the account's client, for the local MCP clients' endpoint
    /// (`coding::client_mcp`); `None` = not served (tests).
    fn client(self: Arc<Self>) -> Option<Arc<api::TrpcClient>> {
        None
    }
}

/// The ids of every team the user is in, read at call time (the desktop's
/// synced `teams` collection, the daemon's `teams` shape).
pub type TeamIds = Arc<dyn Fn() -> Vec<String> + Send + Sync>;

/// How one install's node is started.
#[derive(Clone)]
pub struct InstallSpec {
    pub kind: InstallKind,
    pub user_id: String,
    /// The `devices.device_id` this host registers (desktop + daemon).
    pub device_id: Option<String>,
    pub label: Option<String>,
    pub identity_path: PathBuf,
    /// `NetConfig::default()` in the apps: https://relay.exponential.at,
    /// n0 relays off. `NetConfig::local_only()` in the tests.
    pub net: NetConfig,
    /// #EXP-2919: [`Self::device_id`] is a device this install no longer is
    /// (its computer's service took over), named until that one's rows moved
    /// (`devices.merge` reads it as the proof). Its row being gone is no
    /// reason to wait: the install registers without one.
    pub leftover_device: bool,
}

/// Brings `node`'s access allowlist to exactly the endpoint ids in
/// `entries` (minus its own) and teaches it to reach each through `relay`.
/// `complete` = every team's list loaded: only then are ids that vanished
/// revoked (a failed fetch never locks teammates out). Returns how many
/// peers are allowed.
pub fn apply_allowlist(node: &Node, entries: &[InstallEntry], relay: Option<&RelayUrl>, complete: bool) -> usize {
    let own = node.endpoint_id();
    let wanted: BTreeSet<EndpointId> = entries
        .iter()
        .filter_map(|entry| parse_endpoint(&entry.endpoint_id))
        .filter(|id| *id != own)
        .collect();
    let access = node.access();
    if complete {
        for id in access.allowed_peers() {
            if !wanted.contains(&id) {
                node.cut_off(&id);
                crate::enet_steer::drop_feeds(id);
            }
        }
    }
    for id in &wanted {
        access.allow(*id);
        if let Some(relay) = relay {
            let mut ticket = Ticket::new(*id);
            ticket.relays = vec![relay.clone()];
            node.add_ticket(&ticket);
        }
    }
    access.allowed_peers().len()
}

struct Inner {
    spec: InstallSpec,
    registry: Arc<dyn InstallRegistry>,
    teams: TeamIds,
    node: Mutex<Option<Arc<Node>>>,
    install_id: Mutex<Option<String>>,
    wake: Notify,
    stopped: AtomicBool,
    /// #EXP-2873: the sign-in ended: no peer until the next start.
    cut_off: AtomicBool,
    /// Counts finished allowlist passes (tests and the live check wait on it).
    passes: watch::Sender<u64>,
    /// EXP-1458: the key holder, once registered (`seal_keys.rs`).
    holder: Mutex<Option<KeyHolder>>,
    holder_wake: Arc<Notify>,
    /// #FEED-311: this device's own MCP clients, while the holder runs.
    client_mcp: Mutex<Option<coding::client_mcp::ClientMcp>>,
    /// The last allowlist's entries (the user's other installs a new
    /// tree's key is wrapped for).
    entries: Mutex<Vec<InstallEntry>>,
    /// VAPP-33: the same entries per team (a steer room admits only the
    /// endpoints its session's team lists).
    team_entries: Mutex<HashMap<String, Vec<InstallEntry>>>,
    /// VAPP-43: the host's stored journals (STORED REPLAY), once set.
    stored: Mutex<Option<crate::enet_steer::StoredJournals>>,
    /// #EXP-2161: which roots are the member's own Assistant conversation.
    own_assistant: Mutex<Option<crate::install_trust::OwnAssistant>>,
    /// #EXP-2396: the devices row was (re)written since the last
    /// `Unknown device` refusal: register now, past the backoff.
    device_fresh: AtomicBool,
}

/// One install's running eNet node. Cheap to clone; [`InstallNode::stop`]
/// (sign-out) shuts the node down.
#[derive(Clone)]
pub struct InstallNode {
    inner: Arc<Inner>,
}

impl InstallNode {
    /// Starts the node on `runtime` (the steer runtime) and returns at once:
    /// identity, bind, register and the first allowlist pass run there.
    pub fn start(
        runtime: &tokio::runtime::Handle,
        spec: InstallSpec,
        registry: Arc<dyn InstallRegistry>,
        teams: TeamIds,
    ) -> InstallNode {
        let (passes, _) = watch::channel(0);
        let inner = Arc::new(Inner {
            spec,
            registry,
            teams,
            node: Mutex::new(None),
            install_id: Mutex::new(None),
            wake: Notify::new(),
            stopped: AtomicBool::new(false),
            cut_off: AtomicBool::new(false),
            passes,
            holder: Mutex::new(None),
            holder_wake: Arc::new(Notify::new()),
            client_mcp: Mutex::new(None),
            entries: Mutex::new(Vec::new()),
            team_entries: Mutex::new(HashMap::new()),
            stored: Mutex::new(None),
            own_assistant: Mutex::new(None),
            device_fresh: AtomicBool::new(false),
        });
        // #FEED-184: a key holder is coming; sessions launched before it
        // runs still seal (they wait for it) instead of going out in clear.
        coding::sealing::expect_service(true);
        // The keys this install already holds open its sealed rows now,
        // not once it registered (the holder takes this same keyring).
        coding::sealing::preload(keyring_path(&inner.spec));
        runtime.spawn(run(Arc::clone(&inner)));
        let install = InstallNode { inner };
        // #EXP-2343: the gateway's `history` reaches the owner's other
        // devices through this node (only where a history index runs).
        coding::history_peers::set(Some(Arc::new(crate::enet_history::EnetHistoryPeers::new(install.clone(), runtime.clone()))));
        install
    }

    /// #EXP-2873: the account's sign-in ended (here, or at the server): every
    /// peer goes, its open connections with it, and none is let in again. The
    /// key holder stays, for what still runs here.
    pub fn cut_off(&self) {
        let mut team_entries = lock(&self.inner.team_entries);
        self.inner.cut_off.store(true, Ordering::SeqCst);
        team_entries.clear();
        lock(&self.inner.entries).clear();
        if let Some(node) = lock(&self.inner.node).as_ref() {
            apply_allowlist(node, &[], None, true);
        }
    }

    /// Reload the allowlist now (a team joined or left).
    pub fn refresh(&self) {
        self.inner.wake.notify_one();
    }

    /// #EXP-1983: this device's `devices` row was just written (the control
    /// channel's `devices.register` landed). A first sign-in's install was
    /// refused `Unknown device` before it existed: it registers now instead
    /// of after [`REGISTER_RETRY`]. A registered install is left alone.
    pub fn device_registered(&self) {
        if self.install_id().is_none() {
            // #EXP-2396: past an `Unknown device` backoff too.
            self.inner.device_fresh.store(true, Ordering::SeqCst);
            self.inner.wake.notify_one();
        }
    }

    /// The node, once it is up.
    pub fn node(&self) -> Option<Arc<Node>> {
        lock(&self.inner.node).clone()
    }

    /// The registry's id for this install, once registered.
    pub fn install_id(&self) -> Option<String> {
        lock(&self.inner.install_id).clone()
    }

    /// EXP-1458: the install's key holder (the process's
    /// `coding::sealing` service), once registered.
    pub fn key_holder(&self) -> Option<KeyHolder> {
        lock(&self.inner.holder).clone()
    }

    /// #EXP-1950: the install's pin store and approval state (Needs you's
    /// rows, the waiting state), once its key holder runs.
    pub fn trust(&self) -> Option<Arc<crate::install_trust::TrustKeeper>> {
        self.key_holder()?.trust()
    }

    /// EXP-1458: `sessions.send {seal}` for a NEW root: a fresh tree key
    /// wrapped for this install, the user's other installs on the last
    /// allowlist and the install of `target_device` (the `devices.device_id`
    /// that will run the root, when known). Holders fill any gap through
    /// `pending`. [`adopt`] it with the returned root id.
    ///
    /// [`adopt`]: coding::sealing::SealService::adopt
    pub fn new_root_seal(&self, target_device: Option<&str>) -> Result<coding::sealing::NewRootSeal, String> {
        let node = self.node().ok_or("P2P is not running")?;
        let install_id = self.install_id().ok_or("this install is not registered yet")?;
        let push = PushKeypair::derive(node.identity());
        let readers: Vec<(String, String)> = lock(&self.inner.entries)
            .iter()
            .filter(|entry| {
                entry.user_id == self.inner.spec.user_id
                    || target_device.is_some_and(|device| entry.device_id.as_deref() == Some(device))
            })
            .map(|entry| (entry.install_id.clone(), entry.x25519_public.clone()))
            .collect();
        // #EXP-1950 R4 + #EXP-2123 (`keyMaker` newRoot): the key holder's one
        // rule (the gateway's too): allowed readers only, and no key while
        // this install waits for approval (the send fails, no root is made).
        if let Some(holder) = self.key_holder() {
            return holder.new_root_seal(readers).map_err(|e| e.to_string());
        }
        coding::sealing::seal_new_root(&install_id, &push.public(), &readers).map_err(|e| e.to_string())
    }

    /// #EXP-2343: the `devices.device_id` this host registers, if any.
    pub fn device_id(&self) -> Option<String> {
        self.inner.spec.device_id.clone()
    }

    /// #EDE-108: the user this install belongs to.
    pub fn user_id(&self) -> &str {
        &self.inner.spec.user_id
    }

    /// #EDE-108: every install on the last allowlist (catch-up holders).
    pub fn installs(&self) -> Vec<InstallEntry> {
        lock(&self.inner.entries).clone()
    }

    /// VAPP-33: the user `endpoint` belongs to in `team_id`'s registry list
    /// (as of the last allowlist pass).
    pub fn user_in_team(&self, team_id: &str, endpoint: &EndpointId) -> Option<String> {
        user_in_team(&self.inner, team_id, endpoint)
    }

    /// VAPP-43: serve STORED REPLAY joins off `stored` (the host's data dir
    /// and its synced `sessions` rows).
    pub fn serve_stored(&self, stored: crate::enet_steer::StoredJournals) {
        crate::enet_steer::set_tunnel_stored(stored.clone());
        *lock(&self.inner.stored) = Some(stored);
    }

    /// #EXP-2161 (member-space.json `pinCases`): how this install knows the
    /// member's own Assistant conversation, off its synced rows. Never set =
    /// no member space takes part in any key here.
    pub fn set_own_assistant(&self, rule: crate::install_trust::OwnAssistant) {
        *lock(&self.inner.own_assistant) = Some(Arc::clone(&rule));
        if let Some(trust) = self.trust() {
            trust.set_own_assistant(rule);
        }
    }

    /// The allowlist passes finished so far.
    pub fn passes(&self) -> u64 {
        *self.inner.passes.borrow()
    }

    /// [`Self::passes_at_least`] for a caller off the runtime (a CLI
    /// command): `false` when `timeout` ran out first.
    pub fn wait_passes_blocking(&self, n: u64, timeout: Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        let passes = self.inner.passes.subscribe();
        while *passes.borrow() < n {
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        true
    }

    /// Waits until at least `n` allowlist passes have finished.
    pub async fn passes_at_least(&self, n: u64) {
        let mut rx = self.inner.passes.subscribe();
        let _ = rx.wait_for(|passes| *passes >= n).await;
    }

    /// Sign-out: shuts the node down. The install stays registered (the
    /// next sign-in of the account reuses it).
    pub fn stop(&self) {
        self.inner.stopped.store(true, Ordering::SeqCst);
        coding::history_peers::set(None);
        coding::sealing::holder_off(coding::sealing::HolderOff::Stopped);
        drop(lock(&self.inner.client_mcp).take());
        if let Some(holder) = lock(&self.inner.holder).take() {
            if let Some(trust) = holder.trust() {
                trust.stop();
            }
            holder.stop();
        }
        coding::sealing::unload(&keyring_path(&self.inner.spec));
        self.inner.holder_wake.notify_one();
        self.inner.wake.notify_one();
    }

    /// Explicit sign-out of this install: `installs.revoke`, then forget the
    /// identity (a revoked endpoint id never registers again) and stop.
    /// BLOCKING (one tRPC call): run it off the UI thread. `registry` =
    /// a client holding a SNAPSHOT of the session token (sign-out deletes
    /// the stored one while this runs).
    pub fn revoke_blocking(&self, registry: &dyn InstallRegistry) -> Result<(), ApiError> {
        self.stop();
        let revoked = self.install_id().map_or(Ok(()), |install_id| {
            registry
                .revoke(&install_id)
                .inspect(|()| log::info!("enet: revoked install {install_id}"))
                .inspect_err(|err| log::warn!("enet: installs.revoke failed: {err}"))
        });
        forget_identity(&self.inner.spec.identity_path);
        revoked
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn relay_url(net: &NetConfig) -> Option<RelayUrl> {
    match &net.relay {
        RelayChoice::Custom(urls) => urls.first().and_then(|url| url.parse().ok()),
        RelayChoice::Disabled => None,
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

enum Registered {
    Yes,
    /// Transient: retried on the next pass.
    Later,
    /// #EXP-2396: HTTP 400 `Unknown device`: the `devices` row this install
    /// names is gone. Permanent until the device registers again
    /// ([`InstallNode::device_registered`]); retried on a capped backoff.
    UnknownDevice,
    /// Any other 403 or 409 (a proxy's, one this build doesn't know): the
    /// identity stays, retried on the same capped backoff.
    Refused,
    /// The registry refused this endpoint for good (revoked / another account).
    Never,
}

async fn register(inner: &Arc<Inner>, identity: &Identity) -> Registered {
    let named = inner.spec.device_id.as_deref();
    match register_as(inner, identity, named).await {
        Registered::UnknownDevice if inner.spec.leftover_device => register_as(inner, identity, None).await,
        registered => registered,
    }
}

async fn register_as(inner: &Arc<Inner>, identity: &Identity, device_id: Option<&str>) -> Registered {
    let input = Registration {
        kind: inner.spec.kind,
        user_id: &inner.spec.user_id,
        device_id,
        label: inner.spec.label.as_deref(),
        platform: Some(std::env::consts::OS),
    }
    .sign(identity, &coding::agent_accounts::now_iso());
    let registry = Arc::clone(&inner.registry);
    match blocking(move || registry.register(&input)).await {
        Some(Ok(install_id)) => {
            log::info!(
                "enet: registered {} install {install_id} as {}",
                inner.spec.kind.as_str(),
                endpoint_hex(&identity.endpoint_id())
            );
            *lock(&inner.install_id) = Some(install_id);
            Registered::Yes
        }
        Some(Err(err)) if is_final_refusal(&err) => {
            log::warn!("enet: installs.register refused for good: {err}");
            Registered::Never
        }
        Some(Err(ApiError::Http { status: 400, message })) if is_unknown_device(&message) => Registered::UnknownDevice,
        Some(Err(err @ ApiError::Http { status: 403 | 409, .. })) => {
            log::warn!("enet: installs.register refused, the identity stays: {err}");
            Registered::Refused
        }
        Some(Err(err)) => {
            log::warn!("enet: installs.register failed (retried next pass): {err}");
            Registered::Later
        }
        None => Registered::Later,
    }
}

/// The registry's words for an install that was removed (403) and for an
/// endpoint of another account (409), exactly as `installs.ts` says them.
pub const INSTALL_REVOKED: &str = "This install was revoked";
pub const FOREIGN_ENDPOINT: &str = "Endpoint belongs to another account";

/// The registry's two answers after which an endpoint can never register
/// again. Only these replace the identity; any other refusal keeps it.
fn is_final_refusal(err: &ApiError) -> bool {
    match err {
        ApiError::Http { status: 403, message } => message == INSTALL_REVOKED,
        ApiError::Http { status: 409, message } => message == FOREIGN_ENDPOINT,
        _ => false,
    }
}

/// #EXP-2396: the registry's answer for an install whose `devices` row is gone.
fn is_unknown_device(message: &str) -> bool {
    message.to_ascii_lowercase().contains("unknown device")
}

/// #EXP-2396: the capped exponential backoff of `Unknown device` and
/// unexplained refusals.
#[derive(Debug, Default)]
struct UnknownDeviceBackoff {
    /// Refusals in a row.
    failures: u32,
    /// When the next register is due.
    next_at: Option<std::time::Instant>,
}

impl UnknownDeviceBackoff {
    /// The wait after `failures` refusals in a row: [`REGISTER_RETRY`]
    /// doubled per refusal, at most [`UNKNOWN_DEVICE_RETRY_MAX`].
    fn delay(failures: u32) -> Duration {
        let doublings = failures.saturating_sub(1).min(16);
        REGISTER_RETRY.saturating_mul(1 << doublings).min(UNKNOWN_DEVICE_RETRY_MAX)
    }

    /// One more refusal at `now`: the wait until the next register.
    fn refused(&mut self, now: std::time::Instant) -> Duration {
        self.failures = self.failures.saturating_add(1);
        let delay = Self::delay(self.failures);
        self.next_at = Some(now + delay);
        delay
    }

    /// Whether the next register is due at `now` (no refusal yet = due).
    fn due(&self, now: std::time::Instant) -> bool {
        self.next_at.is_none_or(|at| now >= at)
    }

    /// The time left until the next register (zero when due).
    fn remaining(&self, now: std::time::Instant) -> Duration {
        self.next_at.map_or(Duration::ZERO, |at| at.saturating_duration_since(now))
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

/// #EXP-2396: one log line per backoff step.
fn note_unknown_device(backoff: &mut UnknownDeviceBackoff) {
    let wait = backoff.refused(std::time::Instant::now());
    log::warn!(
        "enet: installs.register refused: Unknown device (this device's row is gone; refusal {} in a row) — retrying in {}s, or as soon as the device registers again",
        backoff.failures,
        wait.as_secs()
    );
}

/// [`note_unknown_device`] for a refusal the registry didn't explain.
fn note_refused(backoff: &mut UnknownDeviceBackoff) {
    let wait = backoff.refused(std::time::Instant::now());
    log::warn!("enet: installs.register is asked again in {}s (refusal {} in a row)", wait.as_secs(), backoff.failures);
}

async fn run(inner: Arc<Inner>) {
    run_node(&inner).await;
    // No key holder comes from a node that never came up. A STOPPED node said
    // so itself (`stop`): by now the next account's node may be expected, and
    // clearing that flag would fail its writes (#EXP-2118).
    if lock(&inner.holder).is_none() && !inner.stopped.load(Ordering::SeqCst) {
        coding::sealing::expect_service(false);
    }
}

async fn run_node(inner: &Arc<Inner>) {
    let inner = Arc::clone(inner);
    let path = inner.spec.identity_path.clone();
    let mut fresh_mints = 0;
    let (node, identity, mut registered) = loop {
        let load = path.clone();
        let pins = crate::install_trust::store_path(&keyring_path(&inner.spec));
        let user_id = inner.spec.user_id.clone();
        let identity = match blocking(move || {
            let (identity, minted) = load_or_mint_identity(&load)?;
            // #EXP-1950 decision (e): a new identity (a new install, or a
            // newly signed-in account: identities are per account) writes
            // its pin store BEFORE it registers, so it is never `existing`.
            if minted {
                crate::install_trust::mark_new(&pins, &identity, &user_id)?;
            }
            Ok::<_, std::io::Error>(identity)
        })
        .await
        {
            Some(Ok(identity)) => identity,
            Some(Err(err)) => {
                log::warn!("enet: identity file {} unreadable, eNet off: {err}", path.display());
                coding::sealing::holder_off(coding::sealing::HolderOff::IdentityUnreadable);
                return;
            }
            None => return,
        };
        let registered = register(&inner, &identity).await;
        if matches!(registered, Registered::Never) && fresh_mints == 0 {
            // A revoked (or foreign) endpoint can never come back: start over
            // with a new identity, once.
            log::warn!("enet: this install's endpoint was revoked; minting a new identity");
            let forget = path.clone();
            let _ = blocking(move || forget_identity(&forget)).await;
            fresh_mints += 1;
            continue;
        }
        if inner.stopped.load(Ordering::SeqCst) {
            return;
        }
        match Node::start(inner.spec.net.clone(), identity.clone()).await {
            Ok(node) => break (Arc::new(node), identity, registered),
            Err(err) => {
                log::warn!("enet: node failed to start, eNet off: {err}");
                coding::sealing::holder_off(coding::sealing::HolderOff::NodeFailed);
                return;
            }
        }
    };
    if let Some(events) = node.events() {
        tokio::spawn(log_events(Arc::clone(&inner), events));
    }
    *lock(&inner.node) = Some(Arc::clone(&node));
    let relay = relay_url(&inner.spec.net);
    let ping = std::env::var_os(PING_ENV).is_some();
    let mut backoff = UnknownDeviceBackoff::default();
    match registered {
        Registered::UnknownDevice => note_unknown_device(&mut backoff),
        Registered::Refused => note_refused(&mut backoff),
        _ => {}
    }

    while !inner.stopped.load(Ordering::SeqCst) {
        let retry = match registered {
            Registered::Later => true,
            // A refreshed devices row is a fresh chance; else the backoff.
            Registered::UnknownDevice | Registered::Refused => {
                inner.device_fresh.swap(false, Ordering::SeqCst) || backoff.due(std::time::Instant::now())
            }
            _ => false,
        };
        if retry {
            registered = register(&inner, &identity).await;
            match registered {
                Registered::UnknownDevice => note_unknown_device(&mut backoff),
                Registered::Refused => note_refused(&mut backoff),
                _ => backoff.reset(),
            }
        }
        // Stopped meanwhile: what follows is the next node's to say.
        if inner.stopped.load(Ordering::SeqCst) {
            break;
        }
        if matches!(registered, Registered::Never) {
            // Refused for good: no key holder ever comes in this process.
            coding::sealing::holder_off(coding::sealing::HolderOff::RegistrationRefused);
        }
        if matches!(registered, Registered::Yes) {
            start_holder(&inner, &identity);
            serve_clients(&inner).await;
            match lock(&inner.holder).as_ref() {
                Some(holder) => {
                    holder.set_direct_sender(direct_sender(&inner));
                    holder.set_device_readers(device_readers(&inner));
                    holder.set_install_lookup(install_lookup(&inner));
                }
                // No key API on this registry: no holder will come.
                None => coding::sealing::holder_off(coding::sealing::HolderOff::NoKeyApi),
            }
        }
        let allowed = refresh_allowlist(&inner, &node, relay.as_ref()).await;
        if ping {
            ping_peers(&node).await;
        }
        log::debug!("enet: allowlist pass done ({allowed} peers)");
        inner.passes.send_modify(|passes| *passes += 1);
        // Unregistered (offline at boot, or the devices row not written
        // yet): retry soon instead of in ten minutes.
        let wait = match registered {
            Registered::Later => REGISTER_RETRY,
            Registered::UnknownDevice | Registered::Refused => {
                backoff.remaining(std::time::Instant::now()).clamp(REGISTER_RETRY, ALLOWLIST_REFRESH)
            }
            _ => ALLOWLIST_REFRESH,
        };
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = inner.wake.notified() => {}
        }
    }
    *lock(&inner.node) = None;
    if let Err(err) = node.shutdown().await {
        log::debug!("enet: node shutdown: {err}");
    }
    log::info!("enet: node stopped");
}

/// EXP-1458: starts the key holder once the install has its registry id
/// and installs it as the process's seal service. Idempotent.
fn start_holder(inner: &Arc<Inner>, identity: &Identity) {
    if lock(&inner.holder).is_some() || inner.stopped.load(Ordering::SeqCst) {
        return;
    }
    let Some(install_id) = lock(&inner.install_id).clone() else { return };
    let Some(api) = Arc::clone(&inner.registry).keys() else { return };
    let keyring = coding::sealing::preload(keyring_path(&inner.spec));
    // #EXP-1950: every wrap it makes carries this install's signature.
    let holder = KeyHolder::signing(install_id.clone(), identity, api, keyring);
    // #EXP-1950 (install-trust.json): the pin store beside the keyring and
    // the four rules, record-only (`TRUST_MODE`, a build constant).
    if let Some(trust_api) = Arc::clone(&inner.registry).trust() {
        let open = match inner.spec.kind {
            InstallKind::Space => crate::install_trust::TrustKeeper::open_space,
            _ => crate::install_trust::TrustKeeper::open,
        };
        let keeper = open(
            crate::install_trust::store_path(&keyring_path(&inner.spec)),
            identity,
            &inner.spec.user_id,
            install_id,
            trust_api,
            crate::install_trust::TRUST_MODE,
        );
        if let Some(rule) = lock(&inner.own_assistant).clone() {
            keeper.set_own_assistant(rule);
        }
        // #FEED-399: the other install of this account on this machine
        // approves this one while it waits (a daemon beside the desktop app).
        if let Some(colocated) = colocated_identity(&inner.spec) {
            keeper.set_colocated(colocated);
        }
        holder.set_trust(Arc::new(keeper));
    }
    coding::sealing::install(Arc::new(holder.clone()));
    holder.spawn(&tokio::runtime::Handle::current(), Arc::clone(&inner.holder_wake));
    *lock(&inner.holder) = Some(holder);
    log::info!("enet: key holder running");
}

/// #FEED-311: this device's own MCP clients reach the holder (idempotent; a
/// changed credential is granted again).
async fn serve_clients(inner: &Arc<Inner>) {
    // #EXP-2161: no endpoint of a member space for other programs.
    if lock(&inner.holder).is_none() || inner.spec.kind == InstallKind::Space {
        return;
    }
    let Some(trpc) = Arc::clone(&inner.registry).client() else { return };
    let inner = Arc::clone(inner);
    let _ = blocking(move || {
        let mut slot = lock(&inner.client_mcp);
        // Under the slot's lock: `stop` sets the flag before it takes it.
        if inner.stopped.load(Ordering::SeqCst) {
            return;
        }
        if let Some(client) = slot.as_ref() {
            return client.refresh();
        }
        let daemon = matches!(inner.spec.kind, InstallKind::Daemon);
        let path = coding::client_mcp::endpoint_path(&keyring_path(&inner.spec), daemon);
        *slot = Some(coding::client_mcp::ClientMcp::start(path, daemon, trpc));
    })
    .await;
}

/// The install's persisted keyring, beside its identity.
fn keyring_path(spec: &InstallSpec) -> std::path::PathBuf {
    spec.identity_path.with_file_name(match spec.kind {
        InstallKind::Desktop => "seal-keys",
        InstallKind::Daemon | InstallKind::Space => "cli-seal-keys",
    })
}

/// #EXP-1483: the key holder's view of a device's installs (the MCP
/// gateway wraps a new chat's key for its target device): off the last
/// allowlist pass ([`target_device_installs`]).
fn device_readers(inner: &Arc<Inner>) -> crate::seal_keys::DeviceReaders {
    let weak = Arc::downgrade(inner);
    Arc::new(move |device: &str| {
        let Some(inner) = weak.upgrade() else { return Vec::new() };
        let entries = lock(&inner.entries);
        target_device_installs(&entries, &inner.spec.user_id, device)
    })
}

/// #EXP-1950: an install's `(endpoint_id, x25519_public)` off the last
/// allowlist pass, for the holder's re-signed wraps.
fn install_lookup(inner: &Arc<Inner>) -> crate::seal_keys::InstallLookup {
    let weak = Arc::downgrade(inner);
    Arc::new(move |install_id: &str| {
        let inner = weak.upgrade()?;
        let found = lock(&inner.entries).iter().find(|e| e.install_id == install_id).cloned();
        let found = found.or_else(|| lock(&inner.team_entries).values().flatten().find(|e| e.install_id == install_id).cloned());
        found.map(|e| (e.endpoint_id, e.x25519_public))
    })
}

/// The installs on `entries` bound to `device` (`devices.device_id`), as
/// `(install_id, x25519_public)`: only `own_user`'s when it has one there
/// (the server's reader rule takes the starter's own devices row of a
/// machine first), so a wrap never names an install that is no reader.
pub fn target_device_installs(entries: &[InstallEntry], own_user: &str, device: &str) -> Vec<(String, String)> {
    let on_device: Vec<&InstallEntry> = entries.iter().filter(|e| e.device_id.as_deref() == Some(device)).collect();
    let own = on_device.iter().any(|e| e.user_id == own_user);
    on_device
        .into_iter()
        .filter(|e| !own || e.user_id == own_user)
        .map(|e| (e.install_id.clone(), e.x25519_public.clone()))
        .collect()
}

/// EXP-1458: the key holder's agent-to-agent sender: the sealed row as a
/// [`DirectPayload`] over chat to the target install, on the steer runtime
/// (fire and forget, acked or logged).
fn direct_sender(inner: &Arc<Inner>) -> crate::seal_keys::DirectSender {
    let weak = Arc::downgrade(inner);
    let runtime = tokio::runtime::Handle::current();
    Arc::new(move |to: &coding::sealing::DeliverTo, message: &domain::rows::MessageRow| {
        let Some(body) = direct_payload(message) else {
            log::debug!("enet: message {} is no direct message; Electric delivers it", message.id);
            return;
        };
        let Some(peer) = parse_endpoint(&to.endpoint_id) else {
            log::warn!("enet: deliverTo endpoint {:?} is malformed", to.endpoint_id);
            return;
        };
        runtime.spawn(send_direct(weak.clone(), peer, message.id.clone(), body));
    })
}

async fn send_direct(inner: Weak<Inner>, peer: EndpointId, message_id: String, body: Vec<u8>) {
    let Some(inner) = inner.upgrade() else { return };
    let Some(node) = lock(&inner.node).clone() else {
        log::debug!("enet: node down; Electric delivers {message_id}");
        return;
    };
    if !node.access().allowed_peers().contains(&peer) {
        // Maybe the target registered after our last list: refresh once.
        let mut passes = inner.passes.subscribe();
        let seen = *passes.borrow();
        inner.wake.notify_one();
        let _ = tokio::time::timeout(DIRECT_REFRESH_WAIT, passes.wait_for(|n| *n > seen)).await;
        if !node.access().allowed_peers().contains(&peer) {
            log::info!("enet: {} is no team install; Electric delivers {message_id}", endpoint_hex(&peer));
            return;
        }
    }
    let started = std::time::Instant::now();
    match tokio::time::timeout(DIRECT_SEND_TIMEOUT, node.send_chat(peer, body)).await {
        Ok(Ok(_)) => log::info!(
            "enet: direct {message_id} → {} acked in {:?}",
            endpoint_hex(&peer),
            started.elapsed()
        ),
        Ok(Err(err)) => log::info!("enet: direct {message_id} → {} failed: {err}", endpoint_hex(&peer)),
        Err(_) => log::info!("enet: direct {message_id} → {} timed out", endpoint_hex(&peer)),
    }
}

fn user_in_team(inner: &Inner, team_id: &str, endpoint: &EndpointId) -> Option<String> {
    sender_in_team(&lock(&inner.team_entries), team_id, &endpoint_hex(endpoint)).team_user_id
}

/// Who `endpoint_hex` is for a session of `team_id` (steer-enet.json
/// `access`): its user in that team's list, and (#EXP-2079) for a team this
/// device holds NO list for, its user in the lists it does hold. An
/// endpoint two lists give to different users is nobody's.
fn sender_in_team(
    team_entries: &HashMap<String, Vec<InstallEntry>>,
    team_id: &str,
    endpoint_hex: &str,
) -> crate::enet_steer::Sender {
    let user_in = |rows: &Vec<InstallEntry>| {
        rows.iter().find(|entry| entry.endpoint_id == endpoint_hex).map(|entry| entry.user_id.clone())
    };
    if let Some(rows) = team_entries.get(team_id) {
        return crate::enet_steer::Sender { team_user_id: user_in(rows), team_listed: true, any_team_user_id: None };
    }
    let mut users = team_entries.values().filter_map(user_in);
    let first = users.next();
    let any_team_user_id = first.filter(|first| users.all(|user| &user == first));
    crate::enet_steer::Sender { team_user_id: None, team_listed: false, any_team_user_id }
}

/// #EXP-2343 (`sessions-history.json` `fanout` HOLDER): who `from` is for a
/// history ask: an install of this install's own user (the last
/// allowlist's entries), and per session the steer access rule over its
/// synced row (no row here = None).
fn history_asker(inner: &Inner, from: &EndpointId) -> crate::enet_history::Asker {
    let hex = endpoint_hex(from);
    let own = &inner.spec.user_id;
    let users: Vec<String> =
        lock(&inner.entries).iter().filter(|entry| entry.endpoint_id == hex).map(|entry| entry.user_id.clone()).collect();
    let is_owner = !users.is_empty() && users.iter().all(|user| user == own);
    let team_entries = lock(&inner.team_entries).clone();
    let stored = lock(&inner.stored).clone();
    let allowed = move |session_id: &str| -> Option<bool> {
        let session = (stored.as_ref()?.session)(session_id)?;
        let sender = sender_in_team(&team_entries, &session.audience.team_id, &hex);
        Some(crate::enet_steer::viewer_allowed(&sender, &session.audience.starter_user_id, session.audience.shared))
    };
    crate::enet_history::Asker { is_owner, allowed: Box::new(allowed) }
}

/// EXP-1458: an agent-to-agent message from an allowed peer goes into the
/// process's direct inbox (still sealed); VAPP-33: a steer envelope goes to
/// `enet_steer` (a live room here, or a viewer's subscription); anything
/// else is only logged.
fn receive_chat(inner: &Inner, from: &EndpointId, body: &[u8]) {
    if body == PING_BODY {
        log::info!("enet: ping from {} (acked)", endpoint_hex(from));
        return;
    }
    if let Some(node) = lock(&inner.node).clone() {
        let lookup = |team_id: &str, endpoint: &EndpointId| {
            sender_in_team(&lock(&inner.team_entries), team_id, &endpoint_hex(endpoint))
        };
        // #EXP-2343: a history ask (the owner's other device) is answered
        // off the history index, never by a room or STORED REPLAY.
        if crate::enet_history::receive(&node, *from, body, || history_asker(inner, from)) {
            return;
        }
        let stored = lock(&inner.stored).clone();
        if crate::enet_steer::receive(&node, *from, body, &lookup, stored.as_ref()) {
            return;
        }
    }
    let Some(row) = parse_direct_payload(body) else {
        log::info!("enet: chat from {} ({} bytes, acked)", endpoint_hex(from), body.len());
        return;
    };
    let allowed = lock(&inner.node).as_ref().is_some_and(|node| node.access().allowed_peers().contains(from));
    if !allowed {
        log::warn!("enet: direct message from {} outside the allowlist dropped", endpoint_hex(from));
        return;
    }
    log::info!("enet: direct {} for session {} from {}", row.id, row.session_id, endpoint_hex(from));
    coding::direct_inbox::push(row);
}

async fn refresh_allowlist(inner: &Arc<Inner>, node: &Arc<Node>, relay: Option<&RelayUrl>) -> usize {
    let teams = Arc::clone(&inner.teams);
    let registry = Arc::clone(&inner.registry);
    let Some((entries, by_team, complete)) = blocking(move || {
        let mut entries = Vec::new();
        let mut by_team = HashMap::new();
        let mut complete = true;
        for team_id in teams() {
            match registry.list(&team_id) {
                Ok(rows) => {
                    entries.extend(rows.iter().cloned());
                    by_team.insert(team_id, rows);
                }
                Err(err) => {
                    log::warn!("enet: installs.list {team_id} failed: {err}");
                    complete = false;
                }
            }
        }
        (entries, by_team, complete)
    })
    .await
    else {
        return node.access().allowed_peers().len();
    };
    // Held over the check: a cut-off meanwhile empties what this pass wrote.
    let mut team_entries = lock(&inner.team_entries);
    if inner.cut_off.load(Ordering::SeqCst) {
        return 0;
    }
    let allowed = apply_allowlist(node, &entries, relay, complete);
    *lock(&inner.entries) = entries;
    // A failed team keeps its last list (never locks a teammate out); a
    // complete pass forgets the teams the user left.
    let before = team_entries.clone();
    if complete {
        *team_entries = by_team;
    } else {
        team_entries.extend(by_team);
    }
    let lost = lost_endpoints(&before, &team_entries);
    // `drop_lost_viewers` takes other locks: never under this one.
    drop(team_entries);
    if !lost.is_empty() {
        let stored = lock(&inner.stored).clone();
        crate::enet_steer::drop_lost_viewers(&lost, stored.as_ref());
    }
    allowed
}

/// The endpoints a team's list had before and has no more. The link itself
/// may stay (the peer shares another team).
fn lost_endpoints(
    before: &HashMap<String, Vec<InstallEntry>>,
    now: &HashMap<String, Vec<InstallEntry>>,
) -> Vec<(String, EndpointId)> {
    let has = |team: &str, id: &str| now.get(team).is_some_and(|rows| rows.iter().any(|row| row.endpoint_id == id));
    before
        .iter()
        .flat_map(|(team, rows)| rows.iter().map(move |row| (team, &row.endpoint_id)))
        .filter(|(team, id)| !has(team, id))
        .filter_map(|(team, id)| Some((team.clone(), parse_endpoint(id)?)))
        .collect()
}

async fn ping_peers(node: &Arc<Node>) {
    for peer in node.access().allowed_peers() {
        let started = std::time::Instant::now();
        let sent = tokio::time::timeout(Duration::from_secs(20), node.send_chat(peer, PING_BODY.to_vec())).await;
        match sent {
            Ok(Ok(_)) => log::info!("enet: ping {} acked in {:?}", endpoint_hex(&peer), started.elapsed()),
            Ok(Err(err)) => log::info!("enet: ping {} failed: {err}", endpoint_hex(&peer)),
            Err(_) => log::info!("enet: ping {} timed out", endpoint_hex(&peer)),
        }
    }
}

async fn log_events(inner: Arc<Inner>, mut events: tokio::sync::mpsc::UnboundedReceiver<Event>) {
    let mut last_refused_refresh: Option<std::time::Instant> = None;
    while let Some(event) = events.recv().await {
        match event {
            Event::Chat { from, message } => receive_chat(&inner, &from, &message.body),
            // EXP-1531: a dead link drops its feeds now, not at a timeout.
            Event::PeerDisconnected { peer } => {
                let node = lock(&inner.node).clone();
                if let Some(node) = node {
                    let closed = crate::enet_steer::peer_disconnected(&node, peer);
                    log::info!("enet: link to {} closed ({closed} viewer subscriptions dropped)", endpoint_hex(&peer));
                }
            }
            Event::PeerRefused { peer, .. } => {
                log::info!("enet: refused {}", endpoint_hex(&peer));
                // Maybe a teammate's install registered after our last
                // list: re-read it (at most once per REFUSED_REFRESH).
                if last_refused_refresh.is_none_or(|at| at.elapsed() >= REFUSED_REFRESH) {
                    last_refused_refresh = Some(std::time::Instant::now());
                    inner.wake.notify_one();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EXP-2396: `Unknown device` is the 400 the registry answers for a
    /// gone devices row; other 400s stay transient.
    #[test]
    fn unknown_device_is_recognised() {
        assert!(is_unknown_device("Unknown device"));
        assert!(is_unknown_device("installs.register: unknown device d-1"));
        assert!(!is_unknown_device("Invalid signature"));
    }

    /// #EXP-2396: refusals back off exponentially from REGISTER_RETRY,
    /// capped at UNKNOWN_DEVICE_RETRY_MAX; nothing is due inside a step; a
    /// landed register starts over.
    #[test]
    fn unknown_device_backs_off_capped() {
        let now = std::time::Instant::now();
        let mut backoff = UnknownDeviceBackoff::default();
        assert!(backoff.due(now));
        let waits: Vec<u64> = (0..12).map(|_| backoff.refused(now).as_secs()).collect();
        assert_eq!(waits, vec![30, 60, 120, 240, 480, 960, 1920, 3600, 3600, 3600, 3600, 3600]);
        assert!(!backoff.due(now + Duration::from_secs(3599)));
        assert!(backoff.due(now + UNKNOWN_DEVICE_RETRY_MAX));
        assert_eq!(backoff.remaining(now + Duration::from_secs(600)), Duration::from_secs(3000));
        // Far past the cap the doubling never overflows.
        backoff.failures = u32::MAX - 1;
        assert_eq!(backoff.refused(now), UNKNOWN_DEVICE_RETRY_MAX);
        backoff.reset();
        assert!(backoff.due(now));
        assert_eq!(backoff.refused(now), REGISTER_RETRY);
    }

    /// #EXP-2396: 58 h of refusals (the incident) make a handful of
    /// registers, not ~5,600.
    #[test]
    fn a_day_of_unknown_device_registers_rarely() {
        let start = std::time::Instant::now();
        let mut backoff = UnknownDeviceBackoff::default();
        let mut now = start;
        let mut registers = 0;
        while now < start + Duration::from_secs(58 * 3600) {
            if backoff.due(now) {
                registers += 1;
                backoff.refused(now);
            }
            now += REGISTER_RETRY;
        }
        assert!(registers < 70, "{registers} registers");
    }

    /// `api::installs::revoke_stored` reads the same endpoint id off the
    /// identity file this crate writes.
    #[test]
    fn a_stored_identity_has_the_endpoint_id_the_api_reads() {
        let dir = std::env::temp_dir().join(format!("exp-enet-endpoint-{}", std::process::id()));
        let path = dir.join("enet-identity");
        let identity = load_or_create_identity(&path).unwrap();
        assert_eq!(api::device_identity::stored_endpoint_id(&path), Some(endpoint_hex(&identity.endpoint_id())));
        assert_eq!(api::device_identity::stored_endpoint_id(&dir.join("none")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn entry(install: &str, user: &str, device: Option<&str>) -> InstallEntry {
        serde_json::from_value(serde_json::json!({
            "installId": install, "userId": user, "kind": "daemon", "endpointId": "e",
            "x25519Public": format!("pk-{install}"), "deviceId": device,
        }))
        .unwrap()
    }

    /// #EXP-1483: a new chat's target device installs, the caller's own
    /// first (the server's reader rule), never another device's.
    #[test]
    fn target_device_installs_prefer_the_callers_own() {
        let entries =
            [entry("a", "me", Some("d1")), entry("b", "mate", Some("d1")), entry("c", "me", Some("d2")), entry("d", "mate", Some("d3"))];
        assert_eq!(target_device_installs(&entries, "me", "d1"), [("a".to_string(), "pk-a".to_string())]);
        assert_eq!(target_device_installs(&entries, "me", "d3"), [("d".to_string(), "pk-d".to_string())]);
        assert!(target_device_installs(&entries, "me", "d9").is_empty());
    }

    /// #EXP-2079 (steer-enet.json `access`): a team with no list at all
    /// names the endpoint's user from the lists the device does hold; a team
    /// WITH a list never falls back to another team's.
    #[test]
    fn a_team_without_a_list_names_the_endpoint_from_any_list() {
        let at = |install: &str, user: &str, endpoint: &str| {
            let mut entry = entry(install, user, None);
            entry.endpoint_id = endpoint.to_string();
            entry
        };
        let mut lists = HashMap::new();
        lists.insert("t-a".to_string(), vec![at("a", "me", "e-me"), at("b", "mate", "e-mate")]);
        lists.insert("t-b".to_string(), vec![at("a", "me", "e-me"), at("c", "odd", "e-odd")]);
        lists.insert("t-c".to_string(), vec![at("d", "other", "e-odd")]);

        let listed = sender_in_team(&lists, "t-a", "e-me");
        assert_eq!((listed.team_user_id.as_deref(), listed.team_listed, listed.any_team_user_id), (Some("me"), true, None));
        // Listed team lacking the endpoint: no fallback (they left the team).
        let left = sender_in_team(&lists, "t-c", "e-me");
        assert_eq!((left.team_user_id, left.team_listed, left.any_team_user_id), (None, true, None));
        // The personal team: no list, the endpoint's user from the others.
        let personal = sender_in_team(&lists, "p-me", "e-me");
        assert_eq!((personal.team_user_id, personal.team_listed, personal.any_team_user_id.as_deref()), (None, false, Some("me")));
        assert_eq!(sender_in_team(&lists, "p-me", "e-nobody").any_team_user_id, None);
        // Two lists disagree about an endpoint's user: nobody's.
        assert_eq!(sender_in_team(&lists, "p-me", "e-odd").any_team_user_id, None);
    }
}
