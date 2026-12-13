//! The eNet install registry over the account's tRPC client: `installs.*`,
//! the key holder's `sessionKeys.*` and the trust store's `installs.trust`
//! (#EXP-2750: moved here from `steer::enet`, which keeps the node and its
//! [`InstallRegistry`] seam). Its allowlist is the backend's
//! [`runner_core::backend::Peers`].

use std::sync::Arc;

use api::error::ApiError;
use api::installs::{InstallEntry, RegisterInstall};
use api::trpc::TrpcClient;
use steer::enet::InstallRegistry;

/// Production [`InstallRegistry`] over the account's tRPC client.
pub struct TrpcInstalls(pub Arc<TrpcClient>);

impl TrpcInstalls {
    pub fn new(trpc: Arc<TrpcClient>) -> Arc<Self> {
        Arc::new(Self(trpc))
    }
}

impl InstallRegistry for TrpcInstalls {
    fn client(self: Arc<Self>) -> Option<Arc<TrpcClient>> {
        Some(Arc::clone(&self.0))
    }
    fn register(&self, input: &RegisterInstall) -> Result<String, ApiError> {
        api::installs::register(&self.0, input).map(|r| r.install_id)
    }
    fn list(&self, team_id: &str) -> Result<Vec<InstallEntry>, ApiError> {
        api::installs::list(&self.0, team_id)
    }
    fn revoke(&self, install_id: &str) -> Result<(), ApiError> {
        api::installs::revoke(&self.0, install_id)
    }
    fn keys(self: Arc<Self>) -> Option<Arc<dyn steer::seal_keys::KeyApi>> {
        Some(Arc::clone(&self.0) as Arc<dyn steer::seal_keys::KeyApi>)
    }
    fn trust(self: Arc<Self>) -> Option<Arc<dyn steer::install_trust::TrustApi>> {
        Some(Arc::clone(&self.0) as Arc<dyn steer::install_trust::TrustApi>)
    }
}
