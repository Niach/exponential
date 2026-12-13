//! The control channel's server calls over the account's tRPC client
//! (#EXP-2750: moved here from `steer::control_channel`, which keeps the
//! channel and its [`ControlApi`] seam).

use std::sync::Arc;

use api::error::ApiError;
use api::trpc::TrpcClient;
use steer::ControlApi;

/// Production [`ControlApi`] over the account's tRPC client.
pub struct TrpcControlApi(pub Arc<TrpcClient>);

impl ControlApi for TrpcControlApi {
    fn config_enabled(&self) -> Result<bool, ApiError> {
        Ok(api::steer::config(&self.0)?.enabled)
    }

    fn mint_control(&self) -> Result<Option<String>, ApiError> {
        Ok(api::steer::mint_control_ticket(&self.0)?
            .into_ticket()
            .map(|ticket| ticket.url))
    }

    fn claim_upstream_call(&self, call_id: &str, device_id: &str) -> Result<serde_json::Value, ApiError> {
        api::mcp_servers::claim_device_call(&self.0, call_id, device_id)
    }

    fn claim_hook_call(&self, call_id: &str, device_id: &str) -> Result<serde_json::Value, ApiError> {
        api::apps::claim_device_hook(&self.0, call_id, device_id)
    }

    fn device_event_subscriptions(&self, device_id: &str) -> Result<Vec<serde_json::Value>, ApiError> {
        api::mcp_servers::device_event_subscriptions(&self.0, device_id)
    }

    fn device_events(
        &self,
        device_id: &str,
        subscription_id: &str,
        items: &[serde_json::Value],
        cursor: Option<&str>,
    ) -> Result<(), ApiError> {
        api::mcp_servers::device_events(&self.0, device_id, subscription_id, items, cursor).map(|_| ())
    }
}

