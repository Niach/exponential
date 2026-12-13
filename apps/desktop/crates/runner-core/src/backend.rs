//! The adapter a backend implements: everything a host asks of the server
//! (or the peer network, or the MCP client) that hands it work.
//!
//! A host holds one [`Backend`] per signed-in source of work (phase 2: the
//! Exponential account; phase 3 runs several at once). Each facet is a
//! trait of its own so a backend may answer a part of it with a no-op (an
//! ARC backend has no git server, an MCP backend no presence):
//!
//! - [`Identity`]: who this device is to the backend.
//! - [`Presence`]: register the device, beat (the beat is the work pull for
//!   commands).
//! - [`WorkSource`]: the work for this device ([`WorkSnapshot`]) and the
//!   [`WorkSink`] its pickup writes back through.
//! - [`RunSink`] (via [`Backend::run_sink`]): what a run writes back.
//! - [`Commands`]: a device command's completion.
//! - [`Tools`]: the MCP endpoint a run's agent reaches the backend's tools
//!   through.
//! - [`GitCredentials`]: credentials for the backend's git remotes.
//! - [`Peers`]: which peers may reach this device directly.
//!
//! The state a backend used to keep process-wide (its seal keys, its
//! transfers, its git server, its member space, its CI runner's drain)
//! lives in the backend's own value: two backends never share it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::run::RunSink;
use crate::work::{WorkError, WorkItem, WorkMessage, WorkSink};

/// Who this device is to a backend.
pub trait Identity: Send + Sync {
    /// The backend's kind (`exponential`, `arc`, `mcp`).
    fn kind(&self) -> &'static str;
    /// Where it lives (a server URL; a network id).
    fn instance(&self) -> String;
    /// The signed-in account (the backend's id for it).
    fn account_id(&self) -> String;
    /// This device's id at the backend; `None` before it has one.
    fn device_id(&self) -> Option<String>;
}

/// What a device advertises when it registers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceAdvert {
    pub device_id: String,
    pub label: String,
    /// `server` | `desktop` | `cloud` | ….
    pub kind: String,
    pub platform: Option<String>,
    /// The agents it runs (signed in), the installed but signed-out ones,
    /// and the ACP-ready subset.
    pub agents: Vec<String>,
    pub unauthed_agents: Vec<String>,
    pub acp_agents: Option<Vec<String>>,
    pub caps: Vec<String>,
    pub version: Option<String>,
    /// This process's launch: the only register that brings back a device
    /// its owner removed.
    pub launch: bool,
    /// The backend's own blocks (readiness, logins, models, launch
    /// defaults, the device key's proof), by wire name.
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// A register's answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Registered {
    /// The owner removed this device: no register until the next launch.
    pub removed: bool,
    /// The device key's proof was taken (another account holds it when not).
    pub key_accepted: bool,
    /// The backend's copy of the launch defaults and its stamp.
    pub launch_defaults: Option<serde_json::Value>,
    pub launch_defaults_stamp: Option<String>,
}

/// One session's last activity, for the beat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    pub session_id: String,
    pub at: String,
}

/// One beat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Beat {
    pub device_id: String,
    pub active_sessions: u32,
    pub defaults_synced_at: Option<String>,
    /// The sessions live here (`None` = too many to list).
    pub live_session_ids: Option<Vec<String>>,
    pub session_activity: Vec<Activity>,
    pub draining_for_update: bool,
    /// The backend's own blocks (logins, usage, readiness, models), by
    /// wire name.
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// A command the backend queued for this device.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceCommand {
    pub id: String,
    pub kind: String,
    pub payload: serde_json::Value,
}

/// A beat's answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BeatAnswer {
    /// The backend still has this device's row (`false` = register again).
    pub ok: bool,
    /// A person asked this device to update.
    pub update_requested: bool,
    pub commands: Vec<DeviceCommand>,
    pub launch_defaults: Option<serde_json::Value>,
    pub launch_defaults_stamp: Option<String>,
    /// The backend's own settings blocks (voice, …), by wire name.
    pub extra: serde_json::Map<String, serde_json::Value>,
    /// The owner removed this device.
    pub removed: bool,
}

/// Register the device and keep it present.
pub trait Presence: Send + Sync {
    fn register(&self, advert: &DeviceAdvert) -> Result<Registered, WorkError>;
    /// The beat; its answer carries the queued [`DeviceCommand`]s.
    fn beat(&self, beat: &Beat) -> Result<BeatAnswer, WorkError>;
    /// A person renamed the device here.
    fn rename(&self, device_id: &str, label: &str) -> Result<(), WorkError>;
}

/// EXP-1542: one move of a session away from a device, as the backend
/// recorded it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MoveRecord {
    /// The record's id.
    pub id: String,
    /// The item that moved.
    pub session_id: String,
    pub from_device_id: String,
    /// Its source already carried the work on: nothing left to do.
    pub handed_off: bool,
}

/// The work for this device, one pass's worth.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkSnapshot {
    pub items: Vec<WorkItem>,
    /// The items' conversation lines the pass plans over.
    pub messages: Vec<WorkMessage>,
    pub moves: Vec<MoveRecord>,
    /// The source is caught up: an item missing now is gone.
    pub complete: bool,
}

/// Where the work comes from and where the pickup writes back.
pub trait WorkSource: Send + Sync {
    /// The work naming `device_id`; `None` while the source is not up.
    fn snapshot(&self, device_id: &str) -> Option<WorkSnapshot>;
    /// The pickup's writes.
    fn work_sink(&self) -> Arc<dyn WorkSink>;
}

/// A device command's completion.
pub trait Commands: Send + Sync {
    /// Whether the backend took it (`false` = already completed or gone).
    fn complete(&self, command_id: &str, ok: bool, message: Option<&str>) -> Result<bool, WorkError>;
}

/// An MCP server a run's agent reaches the backend's tools through.
#[derive(Clone, PartialEq, Eq)]
pub struct McpEndpoint {
    pub url: String,
    pub bearer: String,
}

impl std::fmt::Debug for McpEndpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpEndpoint").field("url", &self.url).finish_non_exhaustive()
    }
}

/// #EXP-1383 / #EXP-2751: which credential a session's agent reaches the
/// backend's tools with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyScope {
    /// The device's own (an agent shell's; a backend without session keys).
    Device,
    /// A key bound to this one session: it speaks for the session only.
    Session(String),
    /// A key confined to one team (an agent's conversation tree).
    AgentTeam(String),
}

/// The backend's tools, as a launch wires them into a run (#EXP-2751: the
/// launcher's MCP gateway upstream, its team hub and the team skills come
/// from here, never from a backend's wire):
///
/// - [`Self::mcp_endpoint`]: the backend's own MCP server and the key for
///   the run's [`KeyScope`]; the device gateway fronts it.
/// - [`Self::team_servers`]: the team MCP servers the session picked, the
///   device hub mounts them. The answer is eMCP's launch resolution
///   (`{servers, skipped, warnings, members}`; `@exp/emcp`'s
///   `mcpServers.resolveForLaunch` shape): every value in it is a secret.
/// - [`Self::team_skills`]: the skills the session picked
///   (`{skills: [{id, name, description, body}], skipped}`).
///
/// A backend without one of them keeps the default (none).
pub trait Tools: Send + Sync {
    /// The endpoint for `item`'s agent under `scope`; `None` = the backend
    /// has no tools.
    fn mcp_endpoint(&self, item: &WorkItem, scope: &KeyScope) -> Result<Option<McpEndpoint>, WorkError>;
    /// The team servers of `session_id`: `ids` = those of the pick (a
    /// credential refresh), `None` = the session's whole pick.
    fn team_servers(&self, _session_id: &str, _ids: Option<&[String]>) -> Result<serde_json::Value, WorkError> {
        Ok(serde_json::json!({}))
    }
    /// The team skills of `session_id`.
    fn team_skills(&self, _session_id: &str) -> Result<serde_json::Value, WorkError> {
        Ok(serde_json::json!({}))
    }
}

/// A credential for a git remote.
#[derive(Clone, PartialEq, Eq)]
pub struct GitCredential {
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for GitCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitCredential").field("username", &self.username).finish_non_exhaustive()
    }
}

/// Credentials for the backend's own git remotes.
pub trait GitCredentials: Send + Sync {
    /// The credential for `remote` (a URL); `None` = not this backend's.
    fn credential(&self, remote: &str) -> Option<GitCredential>;
}

/// Which peers may reach this device directly (eNet's allowlist).
pub trait Peers: Send + Sync {
    /// Whether the peer `endpoint_id` (lowercase hex) is one of this
    /// backend's (an install of the account, a member's).
    fn allowed(&self, endpoint_id: &str) -> bool;
}

/// One backend: every facet, and the sinks the host's pickup and runs
/// write through.
pub trait Backend: Identity + Presence + WorkSource + Commands + Tools + GitCredentials + Peers {
    /// What a run writes back.
    fn run_sink(&self) -> Arc<dyn RunSink>;
}

/// A host's stop request (a signal, a quit): one flag per host, read by its
/// loops (was the daemon's process-wide `SHUTDOWN`).
#[derive(Clone, Debug, Default)]
pub struct Shutdown(Arc<AtomicBool>);

impl Shutdown {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn request(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn requested(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}
