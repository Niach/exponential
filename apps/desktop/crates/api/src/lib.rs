//! `api` — tRPC-over-HTTP mutations + Better Auth session lifecycle
//! (masterplan-v3 §3.1, §5.7, §7.2).
//!
//! Phase 2 surface (this crate is **gpui-free** — plain types + blocking
//! `reqwest` HTTP via the one shared client in [`http`]; the UI awaits results
//! via its own executors):
//!
//! - [`login`] — email/password sign-in against Better Auth
//!   (`/api/auth/sign-in/email`), session validation (`/api/auth/get-session`),
//!   sign-out, `/api/auth-config` gating, and the OAuth-via-system-browser
//!   plumbing hooks: start-URL builders for `/api/mobile-oauth-start`, the
//!   `exponential://oauth-return#token=…` deep-link parser, and the `127.0.0.1`
//!   loopback fallback listener (§5.7).
//! - [`token_store`] — the file-based secret store (0600/0700; never the OS
//!   Service / Windows Credential Manager) with the §5.7-specified
//!   `0600`-permission file fallback, per-account named entries.
//! - [`accounts`] — the signed-in account set + in-memory tokens, the
//!   call-time [`TokenProvider`] impls the sync engine consumes, and the
//!   401→reauth signal surface ([`accounts::AuthEvent::Unauthorized`],
//!   a dead token routes to login, never an empty board).
//! - [`opener`] — browser-open with the Linux fallback chain (a broken
//!   `xdg-open` degrades to a copyable URL, never a dead end).
//! - [`trpc`] — the tRPC-over-HTTP client. The server runs
//!   `initTRPC.context().create()` with **no transformer** (verified against
//!   `apps/web/src/lib/trpc.ts`), so the wire format is plain JSON: queries
//!   are `GET /api/trpc/<proc>?input=<raw-JSON percent-encoded>` (non-batched),
//!   mutations are `POST /api/trpc/<proc>` with a raw JSON body, and every
//!   success decodes the `{"result":{"data":…}}` envelope (the proven iOS
//!   `TrpcClient.swift` mirror).
//! - [`users`] — typed helpers for `users.mintPersonalApiKey` /
//!   `listPersonalApiKeys` / `revokePersonalApiKey`, plus the hidden
//!   auto-minted `expu_` personal key (mint silently on first need, file store
//!   storage, mint-new-then-revoke-old regenerate — never a UI text field).
//! - [`repositories`] / [`session_device`] / [`prompts`] / [`agents`] — the launcher's
//!   typed procs (§7.1): `repositories.forIssue` + `installationToken` (JIT
//!   GitHub-App token, Debug-redacted, never persisted/logged), the EXP-1292
//!   device half of `sessions.*` (brief/claim/report/reply/consume — the
//!   database is the bus, no relay start, no heartbeat), NEW-2's saved
//!   prompts (`prompts.*`, actions are gone) and agent definitions
//!   (`agents.*`).
//!
//! Phase-3 surface (§4.1/§4.2): typed per-router mutation mirrors of
//! `apps/web/src/lib/trpc/*` — [`issues`] (also carries the §7.8 changed-files
//! shape), [`pull_requests`] (EXP-1291: merge/close/files by PR id), [`boards`], [`teams`] (+ members + invites), [`labels`]
//! (+ issueLabels), [`relations`] (EXP-736),
//! [`comments`], [`notifications`],
//! [`attachments`]
//! (EXP-297 `attachments.delete`) — plus [`patch`], the
//! tri-state omit/null/set field for zod `.nullable().optional()` updates.
//! Mutation outputs decode the server `txId` for the §4.1 `awaitTxId` gate.
//!
//! Phase-6 surface (§8): [`steer`] — the ticket-CONSUMER mirrors
//! (`steer.config`, `steer.mintTicket` control/publisher/viewer). The desktop
//! never signs tickets and dials the server-returned `url` as-is.
//!
//! **Two distinct credentials — never confuse them (§5.7):** the Better Auth
//! *session token* is the `Authorization: Bearer` on every shape + tRPC
//! request; the `expu_` *personal API key* exists only for the coding
//! launcher's `.exp-mcp.json` and is never a sync/tRPC credential. They live in
//! separate token-store entries.

pub mod accounts;
pub mod agents;
pub mod app_access;
pub mod apps;
pub use eagent::atomic_file;
pub mod attachment_upload;
pub mod attachments;
pub mod billing;
pub mod chat_files;
pub mod comments;
pub mod composer_drafts;
pub mod design_systems;
pub mod error;
pub mod fd_limit;
pub mod holder;
pub mod http;
pub mod installs;
pub mod issue_drafts;
pub mod issues;
pub mod labels;
pub mod login;
pub mod mcp_clients;
pub mod member_spaces;
pub mod mcp_servers;
pub mod mcp_tools;
pub mod model_jobs;
pub mod notifications;
pub mod onboarding;
pub mod opener;
pub mod patch;
pub mod prompts;
pub mod pull_requests;
pub mod relations;
pub mod boards;
/// #EDE-227: the session bus between eDE's shell and the login's holder;
/// #EXP-2939: the computer's tray and the app on every system.
pub mod bus;
pub mod ci;
pub mod cloud;
pub mod device_identity;
pub mod device_store;
pub mod devices;
pub mod repositories;
pub mod session_device;
// #EXP-2750: the runner core's sinks over tRPC.
mod work_sink;
pub mod session_keys;
pub mod sessions;
pub mod settings_lock;
/// #EXP-1832: the sidebar folders + order (`sidebarLayout.save` / `.rename`).
pub mod sidebar_layout;
pub mod skills;
pub mod statuses;
pub mod steer;
pub mod token_store;
// #EXP-2751: the server's tools as the runner core's `Tools` facet.
pub mod tools;
pub mod trpc;
pub mod users;
/// NEW-67: the member's voice settings (Settings → Voice).
pub mod voice;
pub mod teams;
pub mod widgets;

pub mod app_deep_link;
mod encode;

pub use accounts::{Account, AuthEvent, AuthStore};
pub use error::{ApiError, OFFLINE_MESSAGE};
pub use login::{AuthClient, AuthConfig, AuthUser, OidcProvider, SignInSuccess};
pub use patch::Patch;
pub use token_store::{SecretKind, TokenStore};
pub use trpc::{Blob, CallKind, HttpTransport, Transport, TrpcClient};
pub use device_identity::device_id;

use std::path::PathBuf;

/// Call-time token access (§5.7): the sync `client.rs` and the tRPC client
/// read the bearer through this **at request time** (never captured once) so
/// a re-login updates every in-flight loop's next request.
///
/// The sync crate must not depend on `api` (dependency direction, §3.1), so
/// it consumes the plain-closure form instead —
/// `Arc<dyn Fn() -> Option<String> + Send + Sync>`, produced by
/// [`AuthStore::token_provider_fn`]. Any such closure also implements this
/// trait via the blanket impl below.
pub trait TokenProvider: Send + Sync {
    /// The current session token for the bound account, or `None` when signed
    /// out (callers must then skip/park the request, never degrade to an
    /// anonymous credential).
    fn token(&self) -> Option<String>;
}

impl<F> TokenProvider for F
where
    F: Fn() -> Option<String> + Send + Sync,
{
    fn token(&self) -> Option<String> {
        self()
    }
}

/// A fixed-token provider — handy for one-shot flows (e.g. validating a
/// freshly returned sign-in token before it is persisted) and for tests.
pub struct StaticToken(pub String);

impl TokenProvider for StaticToken {
    fn token(&self) -> Option<String> {
        Some(self.0.clone())
    }
}

/// The `EXP_DATA_DIR` override, when one is set. Empty = unset (so
/// `EXP_DATA_DIR=` is how a wrapper says "use the real dir"). Callers that
/// touch something per-USER rather than per-data-dir (the CLI's launchd/
/// systemd service) check it so an override never reaches the default dir's
/// daemon.
pub fn data_dir_override() -> Option<PathBuf> {
    data_dir_override_from(std::env::var_os("EXP_DATA_DIR"))
}

/// Pure half of [`data_dir_override`] (unit-tested without touching the
/// process environment).
pub fn data_dir_override_from(value: Option<std::ffi::OsString>) -> Option<PathBuf> {
    value.filter(|dir| !dir.is_empty()).map(PathBuf::from)
}

/// The per-user application data dir (§5.4): `~/Library/Application
/// Support/at.exponential/` on macOS, `$XDG_DATA_HOME/exponential/` (default
/// `~/.local/share/exponential/`) on Linux. Holds `accounts.json`, the
/// per-account `accounts/{id}/` dirs (sync SQLite + token-file fallback), etc.
/// The app shell computes this once and hands it to both `api` and `sync`.
///
/// Channel-isolated: the `staging` feature moves the whole dir aside so a
/// staging build never reads or writes production accounts/state (a shared
/// `accounts.json` was surfacing saved staging instance URLs in production
/// builds). Production keeps the historical path, so existing installs keep
/// their data.
///
/// Override ([`data_dir_override`]): `EXP_DATA_DIR` moves the whole dir to
/// another path (§11.4 headless verification, same family as
/// `EXP_DEV_SERVER`/`EXP_DEV_SCREEN`). Screenshot/capture runs bootstrap a
/// session with `EXP_DEV_SERVER`+`EXP_DEV_TOKEN`, which PERSISTS that account
/// into `accounts.json` — pointed at the real install's dir that silently
/// rewrites the developer's signed-in state. The CLI lists it in `--help`: a
/// second, fully separate CLI identity (accounts, tokens, settings, daemon
/// pidfile + socket) on one machine.
pub fn default_data_dir() -> PathBuf {
    if let Some(dir) = data_dir_override() {
        return dir;
    }
    let base = dirs::data_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    #[cfg(target_os = "macos")]
    {
        #[cfg(not(feature = "staging"))]
        {
            base.join("at.exponential")
        }
        #[cfg(feature = "staging")]
        {
            base.join("at.exponential.staging")
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        #[cfg(not(feature = "staging"))]
        {
            base.join("exponential")
        }
        #[cfg(feature = "staging")]
        {
            base.join("exponential-staging")
        }
    }
}

/// The per-account sync SQLite path (§5.4):
/// `{data_dir}/accounts/{account_id}/sync-v2.sqlite`. `account_id` is the
/// filesystem-safe id from [`accounts::account_id_for`].
///
/// `-v2` is the EXP-180 rename reset: the store's cached tables/shape names
/// changed (`workspaces`→`teams`, `projects`→`boards`, `team_id`/`board_id`
/// columns), so pre-rename files are unusable. The store is a pure cache — a
/// fresh file just means one cheap resync — so any stale pre-rename DB (plus
/// its WAL sidecars) is deleted on the way through.
/// EXP-1458: an account's sealed-content keyring (the tree secrets this
/// install holds, 0600) beside its eNet identity: `seal-keys` for the app,
/// `cli-seal-keys` for the CLI daemon. #EDE-65: Exponential Desktop's shell
/// reads the app's to open the same chats.
pub fn seal_keyring_path(data_dir: &std::path::Path, account_id: &str, daemon: bool) -> PathBuf {
    let file = if daemon { "cli-seal-keys" } else { "seal-keys" };
    data_dir.join("accounts").join(account_id).join(file)
}

pub fn account_db_path(data_dir: &std::path::Path, account_id: &str) -> PathBuf {
    let dir = data_dir.join("accounts").join(account_id);
    for stale in ["sync.sqlite", "sync.sqlite-wal", "sync.sqlite-shm"] {
        let _ = std::fs::remove_file(dir.join(stale));
    }
    dir.join("sync-v2.sqlite")
}

#[cfg(test)]
mod data_dir_tests {
    use super::*;

    #[test]
    fn exp_data_dir_overrides_and_empty_means_unset() {
        assert_eq!(
            data_dir_override_from(Some("/tmp/x".into())),
            Some(PathBuf::from("/tmp/x"))
        );
        assert_eq!(data_dir_override_from(Some("".into())), None);
        assert_eq!(data_dir_override_from(None), None);
    }
}
