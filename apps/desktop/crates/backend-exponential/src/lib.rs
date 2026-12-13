//! #EXP-2750 (phase 2 of the generic runner, #EXP-2748): the Exponential
//! backend. Everything a host asks of an Exponential server, behind the
//! runner core's [`Backend`] facets:
//!
//! - [`ExponentialBackend`]: the account's backend (identity, presence,
//!   the synced work, device commands, the MCP endpoint, `exp://` git
//!   credentials, the eNet allowlist); its tRPC client is the
//!   [`WorkSink`] / [`RunSink`] every pickup and run writes through.
//! - [`presence`]: `devices.register` / `devices.heartbeat`.
//! - [`rows`]: the synced shapes as the runner core's work.
//! - [`control`], [`installs`]: the control channel's and the eNet
//!   install registry's server calls.
//! - [`members`], [`voice_host`]: members' Assistants on a shared server,
//!   and the calls of the agents that run here.

pub mod control;
pub mod installs;
pub mod members;
pub mod presence;
pub mod rows;
pub mod voice_host;

use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};

use api::accounts::{Account, AuthStore};
use api::trpc::TrpcClient;
use runner_core::backend::{
    Backend, Beat, BeatAnswer, Commands, DeviceAdvert, GitCredential, GitCredentials, Identity, KeyScope, McpEndpoint, Peers,
    Presence, Registered, Tools, WorkSnapshot, WorkSource,
};
use runner_core::run::RunSink;
use runner_core::work::{WorkError, WorkItem, WorkSink};

pub use control::TrpcControlApi;
pub use installs::TrpcInstalls;

/// One signed-in Exponential account as a backend of this host.
pub struct ExponentialBackend {
    account: Account,
    auth: Arc<AuthStore>,
    trpc: Arc<TrpcClient>,
    /// The account's tools on its server (its keys in its token store).
    tools: api::tools::TrpcTools,
    device_id: RwLock<Option<String>>,
    /// The work source: the host's synced store, once its shapes run.
    store: RwLock<Option<Arc<sync::store::ShapeStore>>>,
    /// The install's eNet node, once it runs (its allowlist = [`Peers`]).
    enet: RwLock<Option<steer::enet::InstallNode>>,
    /// #EXP-2750: what was process-wide is this backend's: its sealing
    /// state, its device-to-device transfers, its CI runner (and drain).
    seal: &'static coding::sealing::SealContext,
    transfers: RwLock<Option<steer::file_transfer::FileTransfers>>,
    ci: OnceLock<Arc<ci_runner::Runner>>,
}

impl ExponentialBackend {
    pub fn new(
        account: Account,
        auth: Arc<AuthStore>,
        trpc: Arc<TrpcClient>,
        token_store: Arc<api::token_store::TokenStore>,
    ) -> Arc<Self> {
        let tools = api::tools::TrpcTools::new(Arc::clone(&trpc), token_store, account.id.clone());
        Arc::new(Self {
            account,
            auth,
            tools,
            trpc,
            device_id: RwLock::new(None),
            store: RwLock::new(None),
            enet: RwLock::new(None),
            // The first backend of a process takes the process's sealing
            // state (what a boot preloaded before the account was known).
            seal: coding::sealing::context(),
            transfers: RwLock::new(None),
            ci: OnceLock::new(),
        })
    }

    pub fn account(&self) -> &Account {
        &self.account
    }

    /// The account's tRPC client.
    pub fn trpc(&self) -> &Arc<TrpcClient> {
        &self.trpc
    }

    /// The pickup's and a launch's sink (the tRPC client).
    pub fn work(&self) -> Arc<dyn WorkSink> {
        Arc::clone(&self.trpc) as Arc<dyn WorkSink>
    }

    /// This host's device id at the server.
    pub fn set_device_id(&self, device_id: &str) {
        *write(&self.device_id) = Some(device_id.to_string());
    }

    /// The host's synced store (`None` = its sync stopped).
    pub fn set_store(&self, store: Option<Arc<sync::store::ShapeStore>>) {
        *write(&self.store) = store;
    }

    /// The install's eNet node (`None` = stopped).
    pub fn set_enet(&self, node: Option<steer::enet::InstallNode>) {
        *write(&self.enet) = node;
    }

    /// This backend's sealing state.
    pub fn seal(&self) -> &'static coding::sealing::SealContext {
        self.seal
    }

    /// Makes this backend's state the one the process's free functions read
    /// (its sealing state).
    pub fn activate(&self) {
        coding::sealing::activate(self.seal);
    }

    /// #FEED-295: the device-to-device transfers on this backend's eNet
    /// node (`None` = none run: P2P is off).
    pub fn set_transfers(&self, transfers: Option<steer::file_transfer::FileTransfers>) {
        *write(&self.transfers) = transfers;
    }

    pub fn transfers(&self) -> Option<steer::file_transfer::FileTransfers> {
        read(&self.transfers).clone()
    }

    /// #EXP-1617: the CI runner of this backend's jobs (`ci_job`,
    /// `ecode_job`), made on first use under `data_dir`.
    pub fn ci_runner(&self, data_dir: &Path) -> Arc<ci_runner::Runner> {
        Arc::clone(self.ci.get_or_init(|| {
            let runner = ci_runner::Runner::new(data_dir.join("ci"), ci_runner::Containment::default(), false);
            Arc::new(runner.with_ecode_cache(data_dir.join("ecode").join("repos")))
        }))
    }
}

fn write<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn read<T>(lock: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Identity for ExponentialBackend {
    fn kind(&self) -> &'static str {
        "exponential"
    }

    fn instance(&self) -> String {
        self.account.instance_url.clone()
    }

    fn account_id(&self) -> String {
        self.account.id.clone()
    }

    fn device_id(&self) -> Option<String> {
        read(&self.device_id).clone()
    }
}

impl Presence for ExponentialBackend {
    fn register(&self, advert: &DeviceAdvert) -> Result<Registered, WorkError> {
        presence::register(&self.trpc, advert)
    }

    fn beat(&self, beat: &Beat) -> Result<BeatAnswer, WorkError> {
        presence::beat(&self.trpc, beat)
    }

    fn rename(&self, device_id: &str, label: &str) -> Result<(), WorkError> {
        Ok(api::devices::rename(&self.trpc, device_id, label)?)
    }
}

impl WorkSource for ExponentialBackend {
    fn snapshot(&self, device_id: &str) -> Option<WorkSnapshot> {
        let store = read(&self.store).clone()?;
        Some(rows::snapshot(&store, device_id, Vec::new(), true))
    }

    fn work_sink(&self) -> Arc<dyn WorkSink> {
        self.work()
    }
}

impl Commands for ExponentialBackend {
    fn complete(&self, command_id: &str, ok: bool, message: Option<&str>) -> Result<bool, WorkError> {
        Ok(api::devices::complete_command(&self.trpc, command_id, ok, message)?)
    }
}

/// #EXP-2751: the server's tools ([`api::tools::TrpcTools`]): the MCP
/// endpoint with the key of the run's scope (a launch routes its agent
/// through the device gateway on top of it), the team MCP servers the
/// device hub mounts, the team skills.
impl Tools for ExponentialBackend {
    fn mcp_endpoint(&self, item: &WorkItem, scope: &KeyScope) -> Result<Option<McpEndpoint>, WorkError> {
        self.tools.mcp_endpoint(item, scope)
    }

    fn team_servers(&self, session_id: &str, ids: Option<&[String]>) -> Result<serde_json::Value, WorkError> {
        self.tools.team_servers(session_id, ids)
    }

    fn team_skills(&self, session_id: &str) -> Result<serde_json::Value, WorkError> {
        self.tools.team_skills(session_id)
    }
}

impl GitCredentials for ExponentialBackend {
    /// An `exp://` remote's repo token, minted with the account's session.
    fn credential(&self, remote: &str) -> Option<GitCredential> {
        if !remote.starts_with("exp://") {
            return None;
        }
        let bearer = self.auth.token(&self.account.id)?;
        match git_remote_exp::auth_from_session(&self.account.instance_url, &bearer, remote) {
            Ok(auth) => Some(GitCredential { username: "exp".to_string(), password: auth.token }),
            Err(err) => {
                log::warn!("git: no credential for {remote}: {err}");
                None
            }
        }
    }
}

impl Peers for ExponentialBackend {
    fn allowed(&self, endpoint_id: &str) -> bool {
        let Some(node) = read(&self.enet).as_ref().and_then(steer::enet::InstallNode::node) else {
            return false;
        };
        node.access().allowed_peers().iter().any(|peer| peer.to_string().eq_ignore_ascii_case(endpoint_id))
    }
}

impl Backend for ExponentialBackend {
    fn run_sink(&self) -> Arc<dyn RunSink> {
        Arc::clone(&self.trpc) as Arc<dyn RunSink>
    }
}
