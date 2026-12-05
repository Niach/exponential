//! #EXP-2369 (`fixtures/cloud-device.json`): the typed `cloud.*` tRPC
//! helpers. `cloud.status` = the caller's plan (server-only: the create
//! card's `enabled` and its tier); the actions answer the written row, which
//! also syncs (the `cloud_devices` shape), so only success is modeled. A
//! refusal is a tRPC error whose message is the fixture's copy.

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::trpc::TrpcClient;

/// The caller's active entitlement (`null` = none).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudEntitlement {
    /// `s` | `m`.
    pub tier: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub ends_at: Option<String>,
}

/// `cloud.status`'s answer (the `device` wire row is not modeled: the
/// synced row is the truth).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudStatus {
    #[serde(default)]
    pub entitlement: Option<CloudEntitlement>,
    #[serde(default)]
    pub period_end: Option<String>,
    #[serde(default)]
    pub active_seconds: Option<i64>,
    #[serde(default)]
    pub hours_used_up: bool,
}

/// `cloud.status` — query, no input.
pub fn cloud_status(trpc: &TrpcClient) -> Result<CloudStatus, ApiError> {
    trpc.query("cloud.status")
}

/// `cloud.create {teamId}` (the tier = the entitlement's). #EXP-2372:
/// `team_id` = the team the create card was shown in; its owner gets the
/// starter repository cloned on the device (none = no Repository step).
pub fn cloud_create(trpc: &TrpcClient, team_id: Option<&str>) -> Result<(), ApiError> {
    trpc.mutation::<_, serde_json::Value>("cloud.create", &CreateInput { team_id }).map(|_| ())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateInput<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    team_id: Option<&'a str>,
}

/// `cloud.<action> {id}` — `suspend` | `restart` | `reset` | `delete` on the
/// `cloud_devices` row `id`.
pub fn cloud_act(trpc: &TrpcClient, action: &str, id: &str) -> Result<(), ApiError> {
    #[derive(Serialize)]
    struct Input<'a> {
        id: &'a str,
    }
    trpc.mutation::<_, serde_json::Value>(&format!("cloud.{action}"), &Input { id }).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_names_the_team_when_there_is_one() {
        assert_eq!(serde_json::to_value(CreateInput { team_id: Some("t1") }).unwrap(), serde_json::json!({ "teamId": "t1" }));
        assert_eq!(serde_json::to_value(CreateInput { team_id: None }).unwrap(), serde_json::json!({}));
    }

    #[test]
    fn status_decodes_with_and_without_an_entitlement() {
        let some: CloudStatus = serde_json::from_value(serde_json::json!({
            "entitlement": { "tier": "m", "source": "comp", "endsAt": null },
            "device": null,
            "periodEnd": "2026-12-04T00:00:00.000Z",
            "activeSeconds": 120,
            "hoursUsedUp": false
        }))
        .unwrap();
        assert_eq!(some.entitlement.map(|e| e.tier), Some("m".to_string()));
        let none: CloudStatus =
            serde_json::from_value(serde_json::json!({ "entitlement": null, "device": null })).unwrap();
        assert!(none.entitlement.is_none());
    }
}
