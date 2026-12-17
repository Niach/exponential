//! eMCP for Exponential's devices and spezl (#EXP-1492, epic VAPP-175), on
//! rmcp, the official Rust MCP SDK:
//!
//! - [`server`]: a loopback Streamable HTTP server (`127.0.0.1:<port>/mcp`,
//!   stateless, JSON answers) behind the [`server::ToolProvider`] trait, each
//!   run admitted by its own bearer token. codemode, `epilot` and
//!   `epilot-screen` serve their tools through it.
//! - [`client`]: a blocking client (headers resolved by the host) for the
//!   hosts' upstream calls: codemode's scripts, the CLI's and the IDE's
//!   calls into the instance's own `/api/mcp`.
//! - [`oauth`]: the same client authorized with OAuth, its credentials in a
//!   [`oauth::Vault`] the host implements (keychain or server-backed).
//! - [`hub`]: the LOCAL HUB (#EXP-1507): several MCP servers (upstreams
//!   and in-process providers) behind ONE loopback endpoint, each run
//!   granted a level per server and every call written as an `mcp_calls`
//!   audit row (`packages/emcp/fixtures/hub.json`).
//!   #NEW-148: the hub is also the MCP 2026-07-28 CLIENT of the team
//!   servers mounted on it for ONE run (MRTR elicitation through its
//!   [`hub::HubHost`], tasks polled and persisted, 401 refresh, skills
//!   fetched and verified; `packages/emcp/fixtures/hub-client.json`).
//!   #EXP-2680: the hub drops a server's cached tools on its
//!   `notifications/tools/list_changed` (`subscriptions/listen` on
//!   2026-07-28), and [`device_events`] holds the `events/stream`s of the
//!   servers routed to this device (`hub.json` `events`).
//! - [`local`] (#EXP-2805): LOCAL grants, where who connects is the
//!   credential (a run's own process tree: on Linux the holder of a
//!   loopback connection, elsewhere through the `__mcp-bridge` relay its
//!   agent CLI starts), for the tools no bearer in an agent's environment
//!   may open.
//! - `codemode` (feature `codemode`): code mode, `exec` + `describe` over
//!   a run's other MCP servers (moved in from `crates/codemode`).
//! - [`contract`]: the eMCP contract of `packages/emcp` (exposes, access,
//!   audit, vault, upstream), replayed case by case from its fixtures: the
//!   app tool broker's rules, the same as the server broker's.
//!
//! Everything here is blocking from the host's side: the SDK runs on emcp's
//! own runtime threads, never under a host's executor.

pub mod client;
#[cfg(feature = "codemode")]
pub mod codemode;
pub mod contract;
pub mod device_call;
pub mod device_events;
pub mod hub;
pub mod local;
pub mod oauth;
mod runtime;
pub mod server;
pub mod spawn_policy;

/// eCore, the types emcp's API speaks (#EXP-1517): a host names them
/// through emcp and needs no second pin.
pub use ecore;
pub use ecore::{DeliveryVerdict, ErrorCode, Failure, SessionId, Token};
pub use client::{CallOutcome, Client, ClientError, EventStream, StdioUpstream, StreamOutcome, Upstream};
/// #EXP-2843: the screen/remote-control variables a stdio MCP server is
/// spawned without; kept equal to `coding::session_env::SCREEN_VARS` (a drift
/// test in `coding` guards it until the two become one constant).
pub use client::SCREEN_VARS as STDIO_SCREEN_VARS;
pub use server::{Caller, RawRequest, RawResponse, RawRoute, Refusal, Server, ServerInfo, ToolProvider};
