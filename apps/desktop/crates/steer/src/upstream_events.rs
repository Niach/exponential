//! #EXP-2680 (event core P5, `packages/emcp/fixtures/upstream.json`
//! `events.device`, hub.json `events`): the device's half of UPSTREAM MCP
//! EVENTS for the team servers routed to this device (stdio, LAN). Started
//! beside the control channel ([`crate::control_channel`]) and stopped with
//! it: [`emcp::device_events`] reads this device's subscriptions
//! (`mcpServers.deviceEventSubscriptions`, as the device owner) on start
//! and every `resyncMs`, holds one `events/stream` per subscription and
//! forwards each batch with `mcpServers.deviceEvents`. An older server
//! without the procedures answers 404 / NOT_FOUND: logged once, idle
//! until the next resync.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use api::ApiError;
use emcp::device_events::{DeviceEventsHandle, DeviceEventsHost, HostError};
use serde_json::Value;

use crate::control_channel::ControlApi;

/// [`DeviceEventsHost`] over the channel's [`ControlApi`].
struct ControlEventsHost {
    device_id: String,
    api: Arc<dyn ControlApi>,
}

/// 404 / NOT_FOUND (an older server, or no such device of the caller's) =
/// unsupported; anything else is a failure. Messages never carry a secret.
fn host_error(error: ApiError) -> HostError {
    match error {
        ApiError::Http { status: 404, .. } => HostError::Unsupported,
        other => HostError::Failed(other.to_string()),
    }
}

impl DeviceEventsHost for ControlEventsHost {
    fn subscriptions(&self) -> Result<Vec<Value>, HostError> {
        self.api.device_event_subscriptions(&self.device_id).map_err(host_error)
    }

    fn forward(&self, subscription_id: &str, items: &[Value], cursor: Option<&str>) -> Result<(), HostError> {
        self.api.device_events(&self.device_id, subscription_id, items, cursor).map_err(host_error)
    }
}

/// Start the device's event streams; they stop when `stopped` flips (the
/// control channel's stop).
pub fn start(device_id: String, api: Arc<dyn ControlApi>, stopped: Arc<AtomicBool>) -> DeviceEventsHandle {
    emcp::device_events::spawn_until(Arc::new(ControlEventsHost { device_id, api }), stopped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_found_is_an_older_server() {
        assert_eq!(host_error(ApiError::Http { status: 404, message: "No procedure".into() }), HostError::Unsupported);
        assert!(matches!(host_error(ApiError::Http { status: 500, message: "boom".into() }), HostError::Failed(_)));
    }
}
