//! Typed `notifications.*` tRPC helpers (masterplan-v3 §4.2 Inbox +
//! Account → Notifications email prefs). Verified against
//! `apps/web/src/lib/trpc/notifications.ts`:
//!
//! - `notifications.markRead({id})` → `{txId}` (ownership-guarded; the
//!   `read_at` update re-streams over the per-user notifications shape)
//! - `notifications.markReadByIssue({issueId})` → `{txId}` (EXP-92
//!   read-on-open)
//! - `notifications.markAllRead()` → `{txId}`
//! - `notifications.emailPrefs()` → prefs (query; `user_notification_prefs`
//!   is server-only — read via tRPC, never synced)
//! - `notifications.updateEmailPrefs({...})` → prefs

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::labels::TxOutput;
use crate::trpc::TrpcClient;

/// `notifications.markRead` — mutation. The §4.2 inbox marks a whole issue
/// group read by calling this per notification row.
pub fn notifications_mark_read(trpc: &TrpcClient, id: &str) -> Result<TxOutput, ApiError> {
    #[derive(Serialize)]
    struct Input<'a> {
        id: &'a str,
    }
    trpc.mutation("notifications.markRead", &Input { id })
}

/// `notifications.runAction` — mutation (#VAPP-357): one action of an app's
/// own notification, run by the server as the caller; the row is read after.
pub fn notifications_run_action(trpc: &TrpcClient, id: &str, action: u32) -> Result<TxOutput, ApiError> {
    #[derive(Serialize)]
    struct Input<'a> {
        id: &'a str,
        action: u32,
    }
    trpc.mutation("notifications.runAction", &Input { id, action })
}

/// `notifications.markReadByIssue` — mutation (EXP-92): opening an issue
/// clears the viewer's unread notifications for it, covering paths that never
/// touch the inbox row click (deep links, list navigation). Callers
/// fire-and-forget; older self-hosted servers without the route just error.
pub fn notifications_mark_read_by_issue(
    trpc: &TrpcClient,
    issue_id: &str,
) -> Result<TxOutput, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        issue_id: &'a str,
    }
    trpc.mutation("notifications.markReadByIssue", &Input { issue_id })
}

/// `notifications.markAllRead` — input-less mutation (inbox header action).
pub fn notifications_mark_all_read(trpc: &TrpcClient) -> Result<TxOutput, ApiError> {
    trpc.mutation_no_input("notifications.markAllRead")
}

/// Email-notification prefs (Account → Notifications pane). `type_prefs`
/// keys are `notification_type` contract values; a missing key means ON.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailPrefs {
    #[serde(default)]
    pub email_enabled: bool,
    #[serde(default)]
    pub type_prefs: HashMap<String, bool>,
    #[serde(default)]
    pub digest: Option<String>,
    /// EXP-369: local hour (0–23) the DAILY digest goes out at, read in the
    /// account's timezone (`users.timezone`).
    pub digest_hour: i64,
    /// EXP-801: may OTHER members' agents message this user over MCP? A
    /// block, not a delivery mute.
    pub allow_agent_messages: bool,
    /// False on self-hosted instances without SES/SMTP — the pane
    /// hides/disables email affordances then (web parity).
    #[serde(default)]
    pub transport_configured: bool,
    /// #EXP-1815 (notification-delivery.json): the session-source switches,
    /// absent = on (`null` from an older server = all on).
    #[serde(default)]
    pub source_prefs: Option<domain::notification_delivery::SourcePrefs>,
}

/// `notifications.emailPrefs` — query.
pub fn notifications_email_prefs(trpc: &TrpcClient) -> Result<EmailPrefs, ApiError> {
    trpc.query("notifications.emailPrefs")
}

/// `notifications.updateEmailPrefs` input — every field optional (send only
/// what changed).
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateEmailPrefsInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_prefs: Option<HashMap<String, bool>>,
    /// A digest cadence (`off` = hourly digest / `daily` — the server
    /// `digestValues` in `lib/notification-email-policy.ts`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    /// EXP-369 send time for the `daily` cadence — FULL hours only (the
    /// server's zod bound is 0–23), so the sweep can resolve every user's
    /// send point.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub digest_hour: Option<i64>,
    /// EXP-801: the "messages from teammates' agents" block.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_agent_messages: Option<bool>,
    /// #EXP-1815: the session-source switches, the WHOLE object (after
    /// `toggle_source_pref`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_prefs: Option<domain::notification_delivery::SourcePrefs>,
}

/// `notifications.updateEmailPrefs` — mutation; returns the updated prefs.
pub fn notifications_update_email_prefs(
    trpc: &TrpcClient,
    input: &UpdateEmailPrefsInput,
) -> Result<EmailPrefs, ApiError> {
    trpc.mutation("notifications.updateEmailPrefs", input)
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
    fn mark_read_posts_id() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"txId":31}}}"#);
        let out = notifications_mark_read(&client(&base), "n-1").unwrap();
        assert_eq!(out.tx_id, Some(31));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/notifications.markRead HTTP/1.1"));
        assert!(request.ends_with(r#"{"id":"n-1"}"#));
    }

    #[test]
    fn mark_read_by_issue_posts_camel_case_issue_id() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"txId":33}}}"#);
        let out = notifications_mark_read_by_issue(&client(&base), "i-1").unwrap();
        assert_eq!(out.tx_id, Some(33));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/notifications.markReadByIssue HTTP/1.1"));
        assert!(request.ends_with(r#"{"issueId":"i-1"}"#));
    }

    #[test]
    fn mark_all_read_posts_an_empty_object() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"txId":32}}}"#);
        let out = notifications_mark_all_read(&client(&base)).unwrap();
        assert_eq!(out.tx_id, Some(32));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/notifications.markAllRead HTTP/1.1"));
        // The route takes an optional `{teamId}`: an EMPTY body is a tRPC
        // parse error (400), so the input-less call must send `{}`.
        assert!(request.ends_with("\r\n\r\n{}"), "body must be `{{}}`: {request:?}");
    }

    #[test]
    fn email_prefs_query_decodes_type_map() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"emailEnabled":true,"typePrefs":{"pr_merged":false},"digest":"daily","digestHour":8,"allowAgentMessages":true,"transportConfigured":true}}}"#,
        );
        let prefs = notifications_email_prefs(&client(&base)).unwrap();
        assert!(prefs.email_enabled);
        assert_eq!(prefs.type_prefs.get("pr_merged"), Some(&false));
        assert_eq!(prefs.digest.as_deref(), Some("daily"));
        assert_eq!(prefs.digest_hour, 8);
        assert!(prefs.allow_agent_messages);
        assert!(prefs.transport_configured);
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        // Reads are GET (a POST to a .query 405s).
        assert!(request.starts_with("GET /api/trpc/notifications.emailPrefs HTTP/1.1"));
    }

    #[test]
    fn update_email_prefs_sends_only_changed_fields() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"emailEnabled":false,"typePrefs":{},"digest":null,"digestHour":8,"allowAgentMessages":true,"transportConfigured":true}}}"#,
        );
        let input = UpdateEmailPrefsInput {
            email_enabled: Some(false),
            ..Default::default()
        };
        let prefs = notifications_update_email_prefs(&client(&base), &input).unwrap();
        assert!(!prefs.email_enabled);
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(r#"{"emailEnabled":false}"#));
    }

    /// EXP-801: the block round-trips in camelCase.
    #[test]
    fn allow_agent_messages_round_trips() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"emailEnabled":true,"typePrefs":{},"digest":"daily","digestHour":8,"allowAgentMessages":false,"transportConfigured":true}}}"#,
        );
        let input = UpdateEmailPrefsInput {
            allow_agent_messages: Some(false),
            ..Default::default()
        };
        let prefs = notifications_update_email_prefs(&client(&base), &input).unwrap();
        assert!(!prefs.allow_agent_messages);
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(r#"{"allowAgentMessages":false}"#));
    }

    /// #EXP-1815: the source switches round-trip as the whole object.
    #[test]
    fn source_prefs_round_trip() {
        use domain::notification_delivery::SourcePrefs;
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"emailEnabled":true,"typePrefs":{},"digest":"off","digestHour":8,"allowAgentMessages":true,"transportConfigured":true,"sourcePrefs":{"assistant":false,"agents":{"a2":false}}}}}"#,
        );
        let next = SourcePrefs {
            assistant: Some(false),
            agents: Some([("a2".to_string(), false)].into_iter().collect()),
            ..Default::default()
        };
        let input = UpdateEmailPrefsInput {
            source_prefs: Some(next.clone()),
            ..Default::default()
        };
        let prefs = notifications_update_email_prefs(&client(&base), &input).unwrap();
        assert_eq!(prefs.source_prefs, Some(next));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(r#"{"sourcePrefs":{"assistant":false,"agents":{"a2":false}}}"#));
    }

    #[test]
    fn update_email_prefs_sends_camel_case_digest_hour() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"emailEnabled":true,"typePrefs":{},"digest":"daily","digestHour":17,"allowAgentMessages":true,"transportConfigured":true}}}"#,
        );
        let input = UpdateEmailPrefsInput {
            digest_hour: Some(17),
            ..Default::default()
        };
        let prefs = notifications_update_email_prefs(&client(&base), &input).unwrap();
        assert_eq!(prefs.digest_hour, 17);
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(r#"{"digestHour":17}"#));
    }
}
