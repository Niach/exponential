//! #EXP-2751: the Exponential server's tools as the runner core's
//! [`Tools`] facet: the MCP endpoint (`{base}/api/mcp`) with the key of a
//! run's scope ([`crate::users`]), the team MCP servers
//! (`mcpServers.resolveForLaunch`) and the team skills
//! (`skills.resolveForLaunch`). The launcher asks the facet; the
//! Exponential backend hands this one to the hosts.

use std::sync::Arc;

use runner_core::backend::{KeyScope, McpEndpoint, Tools};
use runner_core::work::{WorkError, WorkItem};
use serde::Serialize;

use crate::token_store::TokenStore;
use crate::trpc::TrpcClient;
use crate::users;

/// One account's tools on its server.
#[derive(Clone)]
pub struct TrpcTools {
    pub trpc: Arc<TrpcClient>,
    /// The account's key store (its device, session and team keys); `None`
    /// = the team servers and skills only ([`Self::server_only`]).
    pub token_store: Option<Arc<TokenStore>>,
    pub account_id: String,
}

impl TrpcTools {
    pub fn new(trpc: Arc<TrpcClient>, token_store: Arc<TokenStore>, account_id: impl Into<String>) -> Self {
        Self { trpc, token_store: Some(token_store), account_id: account_id.into() }
    }

    /// The tools of `trpc` without a key store: no MCP endpoint, the team
    /// servers and skills only.
    pub fn server_only(trpc: Arc<TrpcClient>) -> Self {
        Self { trpc, token_store: None, account_id: String::new() }
    }

    /// The server's MCP endpoint (`{base}/api/mcp`).
    pub fn mcp_url(&self) -> String {
        format!("{}/api/mcp", self.trpc.base_url().trim_end_matches('/'))
    }
}

impl Tools for TrpcTools {
    fn mcp_endpoint(&self, _item: &WorkItem, scope: &KeyScope) -> Result<Option<McpEndpoint>, WorkError> {
        let Some(store) = &self.token_store else {
            return Ok(None);
        };
        let (trpc, account) = (&self.trpc, self.account_id.as_str());
        let bearer = match scope {
            KeyScope::Device => users::ensure_personal_key(trpc, store, account),
            KeyScope::Session(session_id) => users::session_key(trpc, store, account, session_id),
            KeyScope::AgentTeam(team_id) => users::ensure_agent_team_key(trpc, store, account, team_id),
        }?;
        Ok(Some(McpEndpoint { url: self.mcp_url(), bearer }))
    }

    fn team_servers(&self, session_id: &str, ids: Option<&[String]>) -> Result<serde_json::Value, WorkError> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Input<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            server_ids: Option<&'a [String]>,
        }
        Ok(self.trpc.mutation_in_session("mcpServers.resolveForLaunch", &Input { server_ids: ids }, session_id)?)
    }

    fn team_skills(&self, session_id: &str) -> Result<serde_json::Value, WorkError> {
        #[derive(Serialize)]
        struct Input {}
        Ok(self.trpc.mutation_in_session("skills.resolveForLaunch", &Input {}, session_id)?)
    }
}
