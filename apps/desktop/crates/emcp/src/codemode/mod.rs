//! EXP-1236: code mode for coding runs (EXP-1507: part of eMCP, the
//! `codemode` feature; the `codemode` crate re-exports it for the launcher). The host process (the IDE or the
//! `exponential` daemon) serves ONE loopback MCP endpoint with two tools:
//! `exec` runs a script the agent wrote, in which every MCP tool of the run
//! is `await tools.<server>.<tool>(args)` and `Promise.all` runs calls at
//! once; `describe` hands out input schemas. The launcher admits a run with
//! a [`Grant`] carrying the run's bearer, and tells the host which upstream
//! servers that run's scripts may reach, with the run's OWN credentials
//! (the `expu_` key, the computer-use token, the team servers' resolved
//! headers) already substituted.
//!
//! Why a server of our own and not the agents' native code modes: Codex's
//! is experimental and needs a second binary the managed download does not
//! fetch, Claude Code has none, and ONE implementation gives both agents the
//! same tool, the same prompt section and the same limits. Stdio team
//! servers stay direct-call only (a second instance of a stdio server is
//! not the same server); every HTTP upstream is reachable.
//!
//! Limits: a script runs on boa with no module loader, no fs, no network;
//! its deadline is observed at every await, call and native (`runtime.rs`).
//! EXP-1287: each script runs in a WORKER PROCESS (`worker.rs`: this same
//! executable re-run as `__codemode-worker`, the host keeps the
//! credentials and runs the calls), killed at the deadline, at a revoke and
//! at a resident-memory ceiling — so a synchronous loop boa cannot
//! interrupt, or one that allocates without end, dies with its process
//! instead of keeping a core and growing until the host exits.

mod catalog;
mod gateway;
mod local;
mod reports;
mod runtime;
mod server;
pub mod worker;

use std::sync::{Arc, OnceLock};

pub use gateway::{GatewayTransform, GatewayUpstream, ROUTE as GATEWAY_ROUTE};
pub use local::{LocalScope, PlainShell, Shell, LOCAL_SERVER};
pub use reports::{publish as file_report, take_report, ScriptReport};
pub use runtime::{call_subject, display_tool_name, set_subject_table, CallRecord, FileChange, SubjectTable, CHANGE_CAP, LOG_CAP};
pub use server::{META_CALLS_KEY, META_COUNT_KEY, META_ELAPSED_KEY, SERVER_NAME};

/// The env var the run's token rides in; the MCP config only ever says
/// `Bearer ${EXP_CODEMODE_TOKEN}`.
pub const TOKEN_ENV: &str = "EXP_CODEMODE_TOKEN";

/// What a run needs to reach the endpoint.
#[derive(Clone, PartialEq, Eq)]
pub struct Grant {
    pub url: String,
    pub token: String,
}

impl std::fmt::Debug for Grant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Grant({}, <redacted>)", self.url)
    }
}

/// One HTTP MCP server a run's scripts may call, with its headers RESOLVED
/// (the values are the run's secrets: its `Debug` never prints them).
/// `name` is the config key the agent knows the server by (`exponential`,
/// `computer`, a team server's key); scripts spell `tools.<name>.<tool>`.
pub use crate::Upstream;

struct Host {
    hub: Arc<server::Hub>,
    server: crate::Server,
}

/// The process-wide host, started on the first grant. An `Err` (no free
/// port) is remembered: it will not change under a running process.
static HOST: OnceLock<Result<Host, String>> = OnceLock::new();

fn host() -> Result<&'static Host, String> {
    HOST.get_or_init(|| {
        let hub = Arc::new(server::Hub::new());
        let server = server::serve(hub.clone())?;
        log::info!("[codemode] serving code mode on {}", server.url());
        Ok(Host { hub, server })
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// Admit the run `session_id`; a grant it held before stops working.
/// `label` names the run in logs; `upstreams` = the servers its scripts
/// reach; `direct_only` = the stdio servers named as unreachable.
pub fn grant(session_id: &str, label: &str, upstreams: Vec<Upstream>, direct_only: Vec<String>) -> Result<Grant, String> {
    let id = crate::SessionId::new(session_id).map_err(|err| err.to_string())?;
    let host = host()?;
    host.hub.admit(session_id, label, upstreams, direct_only);
    Ok(Grant { url: host.server.url().to_string(), token: host.server.grant(&id, label).into() })
}

/// #EXP-2805: [`grant`] made LOCAL ([`crate::local`]): `url` is the host's
/// `unix:<socket>`; the run's config names [`crate::local::run_endpoint`],
/// which only its own process tree reaches; the token is the host's alone and the
/// loopback listener refuses it. For a run whose scripts may reach the
/// screen (an unsandboxed one): its code-mode token no longer rides the
/// agent's environment.
pub fn grant_local(session_id: &str, label: &str, upstreams: Vec<Upstream>, direct_only: Vec<String>) -> Result<Grant, String> {
    let id = crate::SessionId::new(session_id).map_err(|err| err.to_string())?;
    let host = host()?;
    let url = host.server.local_url()?;
    host.hub.admit(session_id, label, upstreams, direct_only);
    Ok(Grant { url, token: host.server.grant_local(&id, label).into() })
}

/// #EXP-2285: give the admitted run `session_id` the built-ins
/// (`tools.local.*`) over `scope`, its worktree and shell. Before the
/// agent starts: a catalog the run already loaded is reloaded with them.
/// `false` = no such run (never granted, or revoked).
pub fn set_local(session_id: &str, scope: LocalScope) -> bool {
    match HOST.get() {
        Some(Ok(host)) => host.hub.set_local(session_id, scope),
        _ => false,
    }
}

/// #EXP-2596: the admitted run's agent CLI ends a tool call after
/// `timeout` (Claude Code's `MCP_TOOL_TIMEOUT`, Codex's `tool_timeout_sec`):
/// an exec's timeout_ms is capped under it, so a long script ends with its
/// own timeout error instead of the client dropping the call mid-script.
/// `false` = no such run.
pub fn set_client_timeout(session_id: &str, timeout: std::time::Duration) -> bool {
    match HOST.get() {
        Some(Ok(host)) => host.hub.set_client_timeout(session_id, timeout),
        _ => false,
    }
}

/// The longest an exec's `timeout_ms` may ask for: what the launcher's
/// client tool-call timeout must cover (#EXP-2596).
pub const EXEC_MAX_TIMEOUT: std::time::Duration = runtime::MAX_TIMEOUT;

/// EXP-1458: admit the run `session_id` to the MCP GATEWAY: the agent
/// reaches `upstream` (Exponential's `/api/mcp` with the run's real
/// headers) through `format!("{}/api/mcp", grant.url)` with `grant.token`
/// as its bearer, every `tools/call` passing through `transform`. A gateway
/// grant the run held before stops working; [`revoke`] drops it too.
pub fn gateway_grant(
    session_id: &str,
    label: &str,
    upstream: Upstream,
    transform: Arc<dyn GatewayTransform>,
) -> Result<Grant, String> {
    // The same id rule as `grant`: `revoke` reaches the gateway through
    // the server, which only knows eCore session ids.
    crate::SessionId::new(session_id).map_err(|err| err.to_string())?;
    let host = host()?;
    Ok(Grant {
        url: format!("{}{}", host.server.base(), gateway::ROUTE),
        token: host.hub.gateways.grant(session_id, label, upstream, transform),
    })
}

/// The run ended: its token is dead, a script still running is cancelled
/// and the call logs its feed never claimed are dropped.
pub fn revoke(session_id: &str) {
    if let Some(Ok(host)) = HOST.get() {
        // The server's revoke reaches the hub (`ToolProvider::ended`): the
        // run is cancelled and its gateway token dropped.
        // An id that breaks the id rule was never granted.
        if let Ok(id) = crate::SessionId::new(session_id) {
            host.server.revoke(&id);
        }
    }
    reports::forget(session_id);
}
