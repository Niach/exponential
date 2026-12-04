//! Typed `billing.teamPlan` tRPC helper: the team's usage query (the Storage
//! pane's meter, the app page's records quota). Cloud = `free`, self-hosted =
//! `unlimited`. Plain JSON (no superjson), so an `Infinity` limit serializes
//! as `null` — modeled as `Option<f64>` (`None` = unlimited). The rest of the
//! answer (seats, widgets, subscription) is not modeled.

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::trpc::TrpcClient;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanLimits {
    /// `None` = unlimited (`Infinity` → JSON `null`).
    #[serde(default)]
    pub storage_mb: Option<f64>,
    /// VAPP-122: the team's app records quota (`None` = unlimited).
    #[serde(default)]
    pub app_records: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanUsage {
    /// Fractional — the server rounds to 0.1 MB.
    #[serde(default)]
    pub storage_mb: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamPlanOut {
    /// `free` (cloud) / `unlimited` (self-hosted: no storage meter).
    pub plan: String,
    pub limits: PlanLimits,
    pub usage: PlanUsage,
}

/// `billing.teamPlan` — query (member-readable; the server checks access).
pub fn billing_team_plan(trpc: &TrpcClient, team_id: &str) -> Result<TeamPlanOut, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        team_id: &'a str,
    }
    trpc.query_with_input("billing.teamPlan", &Input { team_id })
}

/// #EXP-2370: `billing.weeklyUsage {sessionId}` — query: THE weekly-limit
/// feed of the session's account (`None` = nothing to draw; the server answers
/// null until the gateway meters, or a stub via `USAGE_WEEKLY_STUB`).
pub fn billing_weekly_usage(
    trpc: &TrpcClient,
    session_id: &str,
) -> Result<Option<domain::weekly_usage::WeeklyUsageFeed>, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        session_id: &'a str,
    }
    trpc.query_with_input("billing.weeklyUsage", &Input { session_id })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trpc::tests::one_shot_server;
    use crate::StaticToken;
    use std::sync::Arc;
    use std::time::Duration;

    fn client(base: &str) -> TrpcClient {
        TrpcClient::new(base, Arc::new(StaticToken("tok".to_string())))
    }

    #[test]
    fn team_plan_gets_input_and_decodes_null_limits() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"plan":"free","limits":{"seats":null,"storageMb":500,"widgetConfigs":null,"appRecords":25000},"usage":{"members":3,"storageMb":120.4,"widgetConfigs":1},"subscription":null}}}"#,
        );
        let out = billing_team_plan(&client(&base), "w-1").unwrap();
        assert_eq!(out.plan, "free");
        assert_eq!(out.limits.storage_mb, Some(500.));
        assert_eq!(out.limits.app_records, Some(25_000.));
        assert_eq!(out.usage.storage_mb, 120.4);
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            request.contains("GET /api/trpc/billing.teamPlan?input="),
            "query, not mutation: {request}"
        );
        assert!(request.contains("%22teamId%22"), "encoded input: {request}");
    }

    #[test]
    fn team_plan_decodes_self_hosted_unlimited() {
        let (base, _captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"plan":"unlimited","limits":{"seats":null,"storageMb":null,"widgetConfigs":null},"usage":{"members":0,"storageMb":0,"widgetConfigs":0},"subscription":null}}}"#,
        );
        let out = billing_team_plan(&client(&base), "w-1").unwrap();
        assert_eq!(out.plan, "unlimited");
        assert_eq!(out.limits.storage_mb, None, "Infinity → null → None");
    }
}
