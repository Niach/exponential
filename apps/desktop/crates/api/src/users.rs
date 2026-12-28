//! Typed `users.*` tRPC helpers + the hidden personal key
//! (masterplan-v3 §7.2). Server procedures verified against
//! `apps/web/src/lib/trpc/users.ts`:
//!
//! - `users.mintPersonalApiKey({name?, purpose?, scope?})` → `{key, id, name,
//!   start, prefix, createdAt, scope}` — `key` is the RAW `expu_…` credential,
//!   returned **exactly once** (the server stores only a hash). FEED-76:
//!   `scope` = the consent screen's team/board selection
//!   (`{allTeams, teamIds, boardIds}`, [`ScopeSelection`]); absent or
//!   `allTeams` = an ordinary full key. The server clamps it to membership.
//! - #EXP-1383: `users.mintPersonalApiKey({name?, purpose: 'agent',
//!   teamId})` → the same output, a hidden agent key scoped to that ONE
//!   team (valid on `/api/mcp` only; `scope.teams` names it). The launcher
//!   mints one per (account, team) for an agent's conversation tree
//!   ([`ensure_agent_team_key`]).
//! - #EXP-2028: `users.mintPersonalApiKey({name?, purpose: 'agent',
//!   sessionId})` → the same output plus `sessionId`: a hidden agent key
//!   BOUND to that session (MCP only; every request on it speaks for the
//!   session, header or not, so a plain chat's agent cannot leave its tree's
//!   teams). The launcher mints one per launch of a plain chat's session
//!   ([`session_key`]); the server replaces the session's earlier key.
//! - `users.listPersonalApiKeys()` → `{keys: [{id, name, start, prefix,
//!   createdAt, lastRequest, scope}]}` — FEED-76: `scope` = `null` for an
//!   unscoped key, else `{teams: [{id, name}], boards: [{id, name, prefix}]}`
//!   (a scoped key is MCP-only; the IDE's Create-key dialog scopes one with
//!   the same picker the web shows, `ui::scope_picker`).
//! - `users.revokePersonalApiKey({id})` → `{ok: true}`.
//! - `users.timezone()` → `{timezone: string | null}` and
//!   `users.setTimezone({timezone, onlyIfUnset?})` → `{saved}` (EXP-369) — the
//!   IANA zone the daily digest's send hour is read in. SERVER-ONLY column
//!   (never synced), so both go through tRPC.
//!
//! (Account deletion is deliberately web/mobile-only — EXP-69 removed the
//! desktop flow, so there is no `users.deleteAccount` helper here.)
//!
//! **The rule is explicit: the desktop never asks the user to TYPE or PASTE
//! an API key.** The device's own key is minted silently on first need (the
//! coding launcher's `.exp-mcp.json`, §7.1 step 4), stored in the file store,
//! and only ever flows token-store → `.exp-mcp.json`. EXP-238 added a
//! Settings → API keys pane that lists/mints/revokes the account's keys —
//! a mint shows the raw key exactly once for the user to copy OUT (scripts,
//! other MCP clients); it is still never an input.

use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::error::ApiError;
use crate::token_store::{SecretKind, TokenStore};
use crate::trpc::TrpcClient;

/// §7.2: never block the launcher critical path — bound secret reads to ~2s
/// (a slow Secret Service prompt falls back to the file store, not a hang).
pub const PERSONAL_KEY_READ_TIMEOUT: Duration = Duration::from_secs(2);

/// `users.mintPersonalApiKey` output. `key` is the raw credential — handle
/// it like a password: never logged; shown to the user exactly once, and
/// only by the Settings → API keys pane's explicit mint (EXP-238).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MintedPersonalKey {
    pub key: String,
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    /// Non-secret display prefix (e.g. `expu_ab`) — safe for the settings row.
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    /// FEED-76: the minted key's scope by name, `None` = all teams.
    #[serde(default)]
    pub scope: Option<PersonalKeyScope>,
    /// #EXP-2028: the session the key is bound to (`None` = unbound, or a
    /// server older than the binding).
    #[serde(default)]
    pub session_id: Option<String>,
}

/// One row of `users.listPersonalApiKeys` — display metadata only, no secret.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalKeyMeta {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub last_request: Option<String>,
    /// FEED-76: the key's team/board scope by name; `None` = all teams (and
    /// every row from a server older than FEED-76).
    #[serde(default)]
    pub scope: Option<PersonalKeyScope>,
}

/// A scoped key's resolved selection (FEED-76).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PersonalKeyScope {
    #[serde(default)]
    pub teams: Vec<ScopedTeam>,
    #[serde(default)]
    pub boards: Vec<ScopedBoard>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScopedTeam {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScopedBoard {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub prefix: String,
}

/// The row caption a key wears: "All teams" or "Scoped to Acme, Web (WEB)".
/// Mirrors `@exp/ui` `scopeCaption` byte for byte.
pub fn scope_caption(scope: Option<&PersonalKeyScope>) -> String {
    let Some(scope) = scope else {
        return "All teams".to_string();
    };
    let parts: Vec<String> = scope
        .teams
        .iter()
        .map(|team| team.name.clone())
        .chain(
            scope
                .boards
                .iter()
                .map(|board| format!("{} ({})", board.name, board.prefix)),
        )
        .collect();
    if parts.is_empty() {
        "Scoped to nothing reachable".to_string()
    } else {
        format!("Scoped to {}", parts.join(", "))
    }
}

/// FEED-76: the team/board selection a key is minted with — the wire shape
/// of the web's `ScopeSelection` (`@exp/ui` scope-picker, tRPC
/// `scopeSelectionInput`): `allTeams` = everything (both lists empty),
/// else the whole teams + the single boards outside them.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScopeSelection {
    pub all_teams: bool,
    #[serde(default)]
    pub team_ids: Vec<String>,
    #[serde(default)]
    pub board_ids: Vec<String>,
}

impl ScopeSelection {
    /// The picker's starting value: everything (web `EMPTY_SCOPE_SELECTION`).
    pub fn everything() -> Self {
        Self {
            all_teams: true,
            team_ids: Vec::new(),
            board_ids: Vec::new(),
        }
    }

    /// Something is selected: everything, or at least one team/board (web
    /// `hasScopeSelection`).
    pub fn has_selection(&self) -> bool {
        self.all_teams || !self.team_ids.is_empty() || !self.board_ids.is_empty()
    }
}

#[derive(Deserialize)]
struct ListKeysResponse {
    keys: Vec<PersonalKeyMeta>,
}

#[derive(Serialize)]
struct MintInput<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    /// EXP-1140: `agent` tags the hidden key the launcher mints for the
    /// agent it spawns (the server stores it as the key's `kind`); absent =
    /// a person's own key.
    #[serde(skip_serializing_if = "Option::is_none")]
    purpose: Option<&'a str>,
    /// FEED-76: the key's team/board scope; absent = a full key (and the
    /// wire a pre-FEED-76 server accepts). Never sent for the agent's key.
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<&'a ScopeSelection>,
    /// #EXP-1383: the ONE team an agent key is confined to (with `purpose`
    /// [`AGENT_KEY_PURPOSE`]); absent = the device's full agent key.
    #[serde(rename = "teamId", skip_serializing_if = "Option::is_none")]
    team_id: Option<&'a str>,
    /// #EXP-2028: the ONE session an agent key is bound to (with `purpose`
    /// [`AGENT_KEY_PURPOSE`]).
    #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
    session_id: Option<&'a str>,
}

#[derive(Serialize)]
struct RevokeInput<'a> {
    id: &'a str,
}

/// EXP-1140: the `purpose` the launcher mints its hidden agent key with. The
/// server refuses such a key where a person's key passes
/// (`mcpServers.resolveForLaunch`): a prompt-injected agent holds it, so it
/// must never be able to read the member's MCP credentials back.
pub const AGENT_KEY_PURPOSE: &str = "agent";

/// `users.mintPersonalApiKey` — mutation. `purpose` = `None` for a key the
/// person mints for themselves, [`AGENT_KEY_PURPOSE`] for the launcher's.
/// `scope` (FEED-76) = `None` or an `all_teams` pick for a full key, else
/// the teams/boards the key is confined to (MCP-only from then on).
pub fn mint_personal_api_key(
    trpc: &TrpcClient,
    name: Option<&str>,
    purpose: Option<&str>,
    scope: Option<&ScopeSelection>,
) -> Result<MintedPersonalKey, ApiError> {
    trpc.mutation(
        "users.mintPersonalApiKey",
        &MintInput {
            name,
            purpose,
            scope,
            team_id: None,
            session_id: None,
        },
    )
}

/// #EXP-1383: `users.mintPersonalApiKey({name, purpose: 'agent', teamId})`
/// — mutation, the hidden agent key confined to `team_id` (MCP only). The
/// answer must SAY so (`scope.teams` names exactly that team): a server
/// that ignored `teamId` minted a full agent key, which is revoked again
/// at once and refused here, never handed to an agent tree.
pub fn mint_agent_team_key(
    trpc: &TrpcClient,
    name: Option<&str>,
    team_id: &str,
) -> Result<MintedPersonalKey, ApiError> {
    let minted: MintedPersonalKey = trpc.mutation(
        "users.mintPersonalApiKey",
        &MintInput {
            name,
            purpose: Some(AGENT_KEY_PURPOSE),
            scope: None,
            team_id: Some(team_id),
            session_id: None,
        },
    )?;
    if !scoped_to_team(minted.scope.as_ref(), team_id) {
        let _ = revoke_personal_api_key(trpc, &minted.id);
        return Err(ApiError::Decode(AGENT_TEAM_KEY_UNSCOPED.to_string()));
    }
    Ok(minted)
}

/// #EXP-2028: `users.mintPersonalApiKey({name, purpose: 'agent',
/// sessionId})` — mutation, the hidden agent key bound to `session_id`.
/// `Ok(None)` = the server did not bind it (older than #EXP-2028): the
/// unbound key it minted is revoked again at once.
pub fn mint_session_key(
    trpc: &TrpcClient,
    name: Option<&str>,
    session_id: &str,
) -> Result<Option<MintedPersonalKey>, ApiError> {
    let minted: MintedPersonalKey = trpc.mutation(
        "users.mintPersonalApiKey",
        &MintInput {
            name,
            purpose: Some(AGENT_KEY_PURPOSE),
            scope: None,
            team_id: None,
            session_id: Some(session_id),
        },
    )?;
    if !minted.session_id.as_deref().is_some_and(|bound| bound.eq_ignore_ascii_case(session_id)) {
        let _ = revoke_personal_api_key(trpc, &minted.id);
        return Ok(None);
    }
    Ok(Some(minted))
}

/// #EXP-2028: the MCP credential of one launch of a plain chat's session:
/// a fresh key bound to it ([`mint_session_key`]; never stored, the server
/// replaces it on the session's next launch and drops it once the session
/// ended). A server older than the binding answers the device's key
/// ([`ensure_personal_key`]), the credential such a server always had.
pub fn session_key(
    trpc: &TrpcClient,
    store: &TokenStore,
    account_id: &str,
    session_id: &str,
) -> Result<String, ApiError> {
    let name = format!("{} (session)", device_key_name());
    match mint_session_key(trpc, Some(&name), session_id)? {
        Some(minted) => Ok(minted.key),
        None => {
            log::warn!("[personal-key] the server does not bind session keys; using the device key");
            ensure_personal_key(trpc, store, account_id)
        }
    }
}

/// #EXP-1383: what a mint answering with a key NOT confined to the team
/// says (a server older than the team-scoped agent key).
pub const AGENT_TEAM_KEY_UNSCOPED: &str =
    "the server did not scope the agent key to the team (update the server)";

/// The minted scope is exactly `team_id` (one team, no single boards).
fn scoped_to_team(scope: Option<&PersonalKeyScope>, team_id: &str) -> bool {
    scope.is_some_and(|scope| {
        scope.boards.is_empty()
            && scope.teams.len() == 1
            && scope.teams[0].id == team_id
    })
}

/// `users.listPersonalApiKeys` — query (GET; POST would 405).
pub fn list_personal_api_keys(trpc: &TrpcClient) -> Result<Vec<PersonalKeyMeta>, ApiError> {
    let response: ListKeysResponse = trpc.query("users.listPersonalApiKeys")?;
    Ok(response.keys)
}

/// `users.revokePersonalApiKey` — mutation.
pub fn revoke_personal_api_key(trpc: &TrpcClient, id: &str) -> Result<(), ApiError> {
    #[derive(Deserialize)]
    struct RevokeAck {
        #[allow(dead_code)]
        #[serde(default)]
        ok: bool,
    }
    let _: RevokeAck = trpc.mutation("users.revokePersonalApiKey", &RevokeInput { id })?;
    Ok(())
}

/// What a sign-out left on the server, for the person: the title, and what
/// to do.
pub type Left = (&'static str, &'static str);

/// [`revoke_computer_keys`] failed.
pub const KEY_LEFT: Left = ("Couldn't revoke this computer's key", "Delete it under Settings → Security.");

/// The sign-out never reached the server. Removing the computer there ends
/// its sign-ins and keys too (#EXP-2934).
pub const SERVER_MISSED: Left = ("Couldn't reach Exponential to sign out there", "Remove this computer under Settings → Devices.");

/// Signed out everywhere. The entry in the list stays on purpose: it holds
/// the name, the teams it is shared with, the agents that run on it.
pub const SIGNED_OUT: Left = ("Signed out", "This computer stays in your list of devices until you remove it there.");

/// What stays after a sign-out: `keys` = [`revoke_computer_keys`]' answer,
/// `session` = the server-side sign-out's. A session the server refuses is
/// one that is over.
pub fn left(keys: &Result<bool, ApiError>, session: &Result<(), ApiError>) -> Option<Left> {
    match (keys, session) {
        (_, Err(err)) if !matches!(err, ApiError::Unauthorized) => Some(SERVER_MISSED),
        (Err(_), _) => Some(KEY_LEFT),
        // Only this says that the session still stood, and the computer with
        // it: the server says yes to the sign-out of a dead one too.
        (Ok(true), _) => Some(SIGNED_OUT),
        // Removed from the list already, or it never got into it.
        (Ok(false), _) => None,
    }
}

/// How long [`key_is_dead`] waits for the server.
const KEY_ASK_TIMEOUT: Duration = Duration::from_secs(10);

/// Whether the server refuses `key` itself: it was revoked. The MCP endpoint
/// is the one that takes every kind of key a computer holds; tRPC answers
/// 401 to a valid team key too. Anything but a plain 401 proves nothing.
fn key_is_dead(trpc: &TrpcClient, key: String) -> bool {
    let own = TrpcClient::new(trpc.base_url(), std::sync::Arc::new(crate::StaticToken(key)));
    let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
    matches!(own.post_json("/api/mcp", ping, "application/json, text/event-stream", KEY_ASK_TIMEOUT), Err(ApiError::Unauthorized))
}

/// THE end of this computer's `expu_` keys on an explicit sign-out: revokes
/// the personal key and every per-team agent key the account has under
/// `data_dir` and in its backends' own dirs (`backends/<id>`), and deletes
/// them there. Call it while the session `trpc` uses still lives; never for
/// a session that merely expired.
///
/// The desktop app and the daemon share the data dir, its one session and
/// its one key: whoever signs out ends the sign-in of both, so nothing that
/// is still signed in here loses a key.
///
/// The files go either way. An error = a key may still be valid on the
/// server. A refused session alone doesn't say so: whoever removed this
/// computer from the account ended its keys with it, but keys outlive a
/// session that expired. Then the keys themselves are tried. `true` = the
/// session revoked one: it was valid until now.
pub fn revoke_computer_keys(trpc: &TrpcClient, data_dir: &std::path::Path, account_id: &str) -> Result<bool, ApiError> {
    let backends = std::fs::read_dir(data_dir.join("backends"));
    let dirs = std::iter::once(data_dir.to_path_buf()).chain(backends.into_iter().flatten().flatten().map(|dir| dir.path()));
    let stores: Vec<TokenStore> = dirs.map(TokenStore::new).collect();
    let (mut failed, mut stood) = (None, false);
    // Again: a session that starts right now may have made a new one.
    for _ in 0..3 {
        let keys: Vec<(Option<String>, Option<String>)> = stores.iter().flat_map(|store| store.keys(account_id)).collect();
        for store in &stores {
            store.delete_keys(account_id);
        }
        if keys.is_empty() {
            break;
        }
        for (key, id) in keys {
            // Out of reach: the others would only wait as long again.
            if matches!(failed, Some(ApiError::Transport { .. })) {
                break;
            }
            let revoked = match id {
                Some(id) => revoke_personal_api_key(trpc, &id),
                None => Err(ApiError::TokenStore("a key without its id".into())),
            };
            match revoked {
                Err(ApiError::Unauthorized) if key.is_some_and(|key| key_is_dead(trpc, key)) => {}
                Err(err) => failed = Some(err),
                Ok(()) => stood = true,
            }
        }
    }
    failed.map_or(Ok(stood), Err)
}

/// `mcpGrants.hasAny` — query (GET): whether the user has authorized any MCP
/// OAuth client. One half of the getting-started "Connect your tools via
/// MCP" signal (EXP-548, web parity: a grant OR a personal API key).
pub fn mcp_grants_has_any(trpc: &TrpcClient) -> Result<bool, ApiError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct HasAny {
        #[serde(default)]
        has_any: bool,
    }
    let response: HasAny = trpc.query("mcpGrants.hasAny")?;
    Ok(response.has_any)
}

/// `users.timezone` — query (GET). `None` = never captured; the digest sweep
/// falls back to UTC for those accounts.
pub fn users_timezone(trpc: &TrpcClient) -> Result<Option<String>, ApiError> {
    #[derive(Deserialize)]
    struct TimezoneResponse {
        #[serde(default)]
        timezone: Option<String>,
    }
    let response: TimezoneResponse = trpc.query("users.timezone")?;
    Ok(response.timezone)
}

/// `users.setTimezone` — mutation. `only_if_unset` is the post-login claim
/// (the server keeps an existing value); an explicit pick in settings sends
/// `false`, which omits the flag entirely.
pub fn users_set_timezone(
    trpc: &TrpcClient,
    timezone: &str,
    only_if_unset: bool,
) -> Result<(), ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        timezone: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        only_if_unset: Option<bool>,
    }
    #[derive(Deserialize)]
    struct SetAck {
        #[allow(dead_code)]
        #[serde(default)]
        saved: bool,
    }
    let _: SetAck = trpc.mutation(
        "users.setTimezone",
        &Input {
            timezone,
            only_if_unset: only_if_unset.then_some(true),
        },
    )?;
    Ok(())
}

// ---- EXP-1126: account sign-in methods ----
//
// `users.signInMethods` is ONE payload for every client
// (apps/web/src/lib/auth/sign-in-methods.ts): the primary email + whether
// codes go out, the linkable providers in render order (Apple, Google, the
// OIDC providers, then a `credential` "Password" row only while one is set,
// plus linked-but-unconfigured rows with `available: false`), the passkeys,
// and `waysIn` — how many logins the account holds right now. Removals go
// through tRPC so the server's last-way-in rule answers
// (`PRECONDITION_FAILED`, [`LAST_SIGN_IN_METHOD_MESSAGE`]).

/// The server's refusal when a removal would leave no way in — byte-equal to
/// `LAST_SIGN_IN_METHOD_MESSAGE` (apps/web/src/lib/auth/sign-in-methods.ts).
pub const LAST_SIGN_IN_METHOD_MESSAGE: &str =
    "This is your only way to sign in. Add another method first, or delete your account.";

/// `users.signInMethods` output.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SignInMethods {
    pub email: String,
    #[serde(default)]
    pub email_verified: bool,
    #[serde(default)]
    pub email_otp_enabled: bool,
    #[serde(default)]
    pub password_enabled: bool,
    #[serde(default)]
    pub passkey_enabled: bool,
    #[serde(default)]
    pub providers: Vec<SignInProvider>,
    #[serde(default)]
    pub passkeys: Vec<SignInPasskey>,
    #[serde(default)]
    pub ways_in: u32,
}

/// One provider row. `id` is the Better Auth provider id (`google`, `apple`,
/// an OIDC id, or `credential` for the password); `kind` is
/// `apple|google|oidc|password` (kept a string so a newer kind never fails
/// the decode).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SignInProvider {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// The instance still offers this login (a linked-but-unconfigured
    /// provider stays listed so it can be unlinked, never re-linked).
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub linked: bool,
    #[serde(default)]
    pub linked_at: Option<String>,
}

/// One passkey row.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SignInPasskey {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub backed_up: bool,
}

/// `users.mintSignInLinkTicket` output — the short-lived ticket the browser
/// handoff's LINK mode redeems (`/api/mobile-oauth-start?link=…`).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignInLinkTicket {
    pub ticket: String,
    #[serde(default)]
    pub expires_in_seconds: u64,
}

#[derive(Deserialize)]
struct OkAck {
    #[allow(dead_code)]
    #[serde(default)]
    ok: bool,
}

/// `users.signInMethods` — query (GET).
pub fn sign_in_methods(trpc: &TrpcClient) -> Result<SignInMethods, ApiError> {
    trpc.query("users.signInMethods")
}

/// `users.unlinkSignInMethod({providerId})` — mutation. Refused with
/// `PRECONDITION_FAILED` ([`LAST_SIGN_IN_METHOD_MESSAGE`]) for the last way in.
pub fn unlink_sign_in_method(trpc: &TrpcClient, provider_id: &str) -> Result<(), ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        provider_id: &'a str,
    }
    let _: OkAck = trpc.mutation("users.unlinkSignInMethod", &Input { provider_id })?;
    Ok(())
}

/// `users.deletePasskey({id})` — mutation, same last-way-in refusal.
pub fn delete_passkey(trpc: &TrpcClient, id: &str) -> Result<(), ApiError> {
    let _: OkAck = trpc.mutation("users.deletePasskey", &RevokeInput { id })?;
    Ok(())
}

/// `users.mintSignInLinkTicket({provider})` — mutation. `provider` is
/// `google`, `apple` or an OIDC provider id.
pub fn mint_sign_in_link_ticket(
    trpc: &TrpcClient,
    provider: &str,
) -> Result<SignInLinkTicket, ApiError> {
    #[derive(Serialize)]
    struct Input<'a> {
        provider: &'a str,
    }
    trpc.mutation("users.mintSignInLinkTicket", &Input { provider })
}

/// Whether a provider row may be unlinked right now — the web section's rule
/// (a linked row goes while another way in remains, or when it is no way in
/// itself: a provider no longer offered, EXP-1209); the server re-checks.
pub fn can_unlink(methods: &SignInMethods, provider: &SignInProvider) -> bool {
    provider.linked && (!provider.available || methods.ways_in > 1)
}

/// The key's server-side display name for this device (§7.2:
/// `Device: <hostname>`).
pub fn device_key_name() -> String {
    format!("Device: {}", hostname())
}

/// The OS hostname — the human-readable steer `deviceLabel` in the phone's
/// device picker (§8.2) and the suffix of [`device_key_name`].
pub fn hostname() -> String {
    // No std hostname API; env vars first (cheap), then the ubiquitous
    // `hostname` binary (macOS/Linux/Windows all ship one).
    for var in ["HOSTNAME", "COMPUTERNAME", "HOST"] {
        if let Ok(value) = std::env::var(var) {
            let trimmed = value.trim().to_string();
            if !trimmed.is_empty() {
                return trimmed;
            }
        }
    }
    // #EXP-2653: the kernel's name, no `hostname` child: this runs on the
    // main thread (the device advertisement, the pickup's device label),
    // and a GUI app's environment rarely carries HOSTNAME.
    #[cfg(unix)]
    if let Some(name) = unix_hostname() {
        return name;
    }
    // EXP-419: CREATE_NO_WINDOW so a console-subsystem child never flashes a
    // conhost on Windows (inlined — `api` doesn't depend on the terminal
    // crate's shared `background_command`).
    #[allow(unused_mut)]
    let mut command = eagent::process::background_command(eagent::process::system_tool("hostname"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    if let Ok(output) = command.output() {
        let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !name.is_empty() {
            return name;
        }
    }
    "unknown-host".to_string()
}

#[cfg(unix)]
fn unix_hostname() -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: a live buffer and its length; gethostname NUL-terminates
    // within it, or truncates (still within it).
    if unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } != 0 {
        return None;
    }
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    let name = String::from_utf8_lossy(&buf[..end]).trim().to_string();
    (!name.is_empty()).then_some(name)
}

/// Hidden-key auto-mint (§7.2): return the device's personal `expu_` key, minting
/// it silently on first need. The secret read is bounded
/// ([`PERSONAL_KEY_READ_TIMEOUT`]) so this never stalls Start-coding; the
/// mint itself can race the git prep (only `.exp-mcp.json` needs the result).
/// The user never sees, types, or pastes the key.
pub fn ensure_personal_key(
    trpc: &TrpcClient,
    store: &TokenStore,
    account_id: &str,
) -> Result<String, ApiError> {
    if let Some(key) = store.get_bounded(
        account_id,
        SecretKind::PersonalApiKey,
        PERSONAL_KEY_READ_TIMEOUT,
    ) {
        let purpose = store.get_bounded(
            account_id,
            SecretKind::PersonalApiKeyPurpose,
            PERSONAL_KEY_READ_TIMEOUT,
        );
        if purpose.as_deref() == Some(AGENT_KEY_PURPOSE) {
            // #EXP-2934: removing this computer revoked its key; the next
            // sign-in here makes a new one.
            let stored_id = store.get_bounded(account_id, SecretKind::PersonalApiKeyId, PERSONAL_KEY_READ_TIMEOUT);
            if !stored_key_revoked(stored_id.as_deref(), || list_personal_api_keys(trpc)) {
                return Ok(key);
            }
            if let Some(key) = replaced_meanwhile(store, account_id, stored_id.as_deref(), SecretKind::PersonalApiKeyId, SecretKind::PersonalApiKey)? {
                return Ok(key);
            }
            log::warn!("[personal-key] the stored agent key was revoked on the server; minting a new one");
            return regenerate_personal_key(trpc, store, account_id, None).map(|minted| minted.key);
        }
        // EXP-1140: a key minted before the agent tag passes the server's
        // kind gate like a person's — retag it ONCE by regenerating
        // (mint-new-then-revoke-old, so a crash mid-way never strands the
        // device). Offline or refused, the old key keeps working and the
        // retag is retried on the next need.
        return match regenerate_personal_key(trpc, store, account_id, None) {
            Ok(minted) => Ok(minted.key),
            Err(err) => {
                log::warn!(
                    "[personal-key] could not retag the agent key ({}); keeping the untagged one for now",
                    err.user_message()
                );
                Ok(key)
            }
        };
    }
    let minted =
        mint_personal_api_key(trpc, Some(&device_key_name()), Some(AGENT_KEY_PURPOSE), None)?;
    store.set(account_id, SecretKind::PersonalApiKey, &minted.key)?;
    // Best-effort: remember the row id so Regenerate can revoke precisely,
    // and the purpose so the retag above never repeats.
    let _ = store.set(account_id, SecretKind::PersonalApiKeyId, &minted.id);
    let _ = store.set(account_id, SecretKind::PersonalApiKeyPurpose, AGENT_KEY_PURPOSE);
    Ok(minted.key)
}

/// #EXP-1383: the device's agent key for ONE team (the MCP credential of
/// every session in an agent's conversation tree of `team_id`): read from
/// the token store (bounded, [`PERSONAL_KEY_READ_TIMEOUT`]), else minted
/// once ([`mint_agent_team_key`]) and stored per (account, team) with its
/// row id. There is deliberately NO fallback to [`ensure_personal_key`]:
/// an agent tree that cannot get its team key does not run.
pub fn ensure_agent_team_key(
    trpc: &TrpcClient,
    store: &TokenStore,
    account_id: &str,
    team_id: &str,
) -> Result<String, ApiError> {
    let team_id = team_id.trim();
    if team_id.is_empty() {
        return Err(ApiError::InvalidUrl(
            "an agent key needs the session's team".to_string(),
        ));
    }
    if let Some(key) = store.get_bounded(
        account_id,
        SecretKind::AgentTeamKey(team_id.to_string()),
        PERSONAL_KEY_READ_TIMEOUT,
    ) {
        let stored_id = store.get_bounded(
            account_id,
            SecretKind::AgentTeamKeyId(team_id.to_string()),
            PERSONAL_KEY_READ_TIMEOUT,
        );
        if !stored_key_revoked(stored_id.as_deref(), || list_personal_api_keys(trpc)) {
            return Ok(key);
        }
        // #FEED-347: the row is gone on the server (revoked in Settings →
        // API keys, where it is listed): every agent-tree session on this
        // device would answer 401 for life. Mint its successor instead.
        let (id_kind, key_kind) = (SecretKind::AgentTeamKeyId(team_id.to_string()), SecretKind::AgentTeamKey(team_id.to_string()));
        if let Some(key) = replaced_meanwhile(store, account_id, stored_id.as_deref(), id_kind, key_kind)? {
            return Ok(key);
        }
        log::warn!("[personal-key] the stored agent key of team {team_id} was revoked on the server; minting a new one");
    }
    let name = format!("{} (agent)", device_key_name());
    let minted = mint_agent_team_key(trpc, Some(&name), team_id)?;
    store.set(account_id, SecretKind::AgentTeamKey(team_id.to_string()), &minted.key)?;
    let _ = store.set(account_id, SecretKind::AgentTeamKeyId(team_id.to_string()), &minted.id);
    Ok(minted.key)
}

/// The stored key was revoked: is it still the stored one? Gone = a sign-out
/// on this computer revoked it just now ([`revoke_computer_keys`] deletes
/// before it revokes), and a new key would outlive that: an error. Another
/// one = somebody here made its successor already: that. `None` = still it.
fn replaced_meanwhile(
    store: &TokenStore,
    account_id: &str,
    revoked_id: Option<&str>,
    id_kind: SecretKind,
    key_kind: SecretKind,
) -> Result<Option<String>, ApiError> {
    let read = |kind| store.get_bounded(account_id, kind, PERSONAL_KEY_READ_TIMEOUT);
    let signing_out = || ApiError::TokenStore("this computer is being signed out".into());
    let id = read(id_kind).ok_or_else(signing_out)?;
    if revoked_id.map(str::trim) == Some(id.trim()) {
        return Ok(None);
    }
    read(key_kind).ok_or_else(signing_out).map(Some)
}

/// #FEED-347: whether a stored agent key (row `stored_id`) is no
/// longer the account's: the key list answered and does not name it. A key
/// without a remembered id, or a list that failed (offline, a server
/// blip), keeps the stored key: only a positive answer replaces it.
fn stored_key_revoked(
    stored_id: Option<&str>,
    list: impl FnOnce() -> Result<Vec<PersonalKeyMeta>, ApiError>,
) -> bool {
    let Some(stored_id) = stored_id.map(str::trim).filter(|id| !id.is_empty()) else {
        return false;
    };
    match list() {
        Ok(keys) => !keys.iter().any(|key| key.id == stored_id),
        Err(_) => false,
    }
}

/// §7.2 Regenerate — **mint-new-then-revoke-old; order is load-bearing**:
/// never revoke before the new key is safely stored, or a crash mid-operation
/// leaves the device with no working key. `revoke_id` lets the settings row
/// pass the exact listed row; when `None`, the locally remembered id is used.
/// A failed revoke is non-fatal (the new key already works; the stale row
/// stays visible in the list until the next regenerate).
pub fn regenerate_personal_key(
    trpc: &TrpcClient,
    store: &TokenStore,
    account_id: &str,
    revoke_id: Option<&str>,
) -> Result<MintedPersonalKey, ApiError> {
    let old_id = revoke_id.map(str::to_string).or_else(|| {
        store.get_bounded(
            account_id,
            SecretKind::PersonalApiKeyId,
            PERSONAL_KEY_READ_TIMEOUT,
        )
    });

    // 1. Mint the fresh key (EXP-1140: always as the agent's, never scoped).
    let minted =
        mint_personal_api_key(trpc, Some(&device_key_name()), Some(AGENT_KEY_PURPOSE), None)?;
    // 2. Store it — the point of no return for the OLD key.
    store.set(account_id, SecretKind::PersonalApiKey, &minted.key)?;
    let _ = store.set(account_id, SecretKind::PersonalApiKeyId, &minted.id);
    let _ = store.set(account_id, SecretKind::PersonalApiKeyPurpose, AGENT_KEY_PURPOSE);
    // 3. Only now revoke the previous row.
    if let Some(old) = old_id {
        if old != minted.id {
            let _ = revoke_personal_api_key(trpc, &old);
        }
    }
    Ok(minted)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EXP-2653: the kernel's name is the one the `hostname` binary prints
    /// (the device label stays what it was), without the child.
    #[test]
    #[cfg(unix)]
    fn the_unix_hostname_is_the_binarys() {
        let binary = std::process::Command::new("hostname").output().unwrap();
        let binary = String::from_utf8_lossy(&binary.stdout).trim().to_string();
        assert_eq!(unix_hostname().as_deref(), Some(binary.as_str()));
    }
    use crate::trpc::tests::one_shot_server;
    use crate::StaticToken;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let mut path = std::env::temp_dir();
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            path.push(format!("exp-users-test-{tag}-{}-{nanos}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn client(base: &str) -> TrpcClient {
        TrpcClient::new(base, Arc::new(StaticToken("tok".to_string())))
    }

    /// #ARC-44: a sign-out revokes every key this computer keeps for the
    /// account, a backend's own too, and deletes it whatever the server says.
    #[test]
    fn a_sign_out_revokes_this_computers_keys() {
        use std::io::{BufRead as _, BufReader, Read as _, Write as _};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, revoked) = flume::unbounded();
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let (mut reader, mut length, mut line) = (BufReader::new(stream), 0, String::new());
                let mut first = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    if first.is_empty() {
                        first = line.clone();
                    }
                    line.clear();
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                assert!(first.starts_with("POST /api/trpc/users.revokePersonalApiKey"), "{first}");
                let input: serde_json::Value = serde_json::from_slice(&body).unwrap();
                tx.send(input["id"].as_str().unwrap().to_string()).unwrap();
                let ok = r#"{"result":{"data":{"ok":true}}}"#;
                write!(reader.get_mut(), "HTTP/1.1 200 X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ok}", ok.len()).unwrap();
            }
        });
        let dir = TempDir::new("sign-out-keys");
        let stores = [TokenStore::new(dir.0.clone()), TokenStore::new(dir.0.join("backends/work"))];
        let fill = |id: bool| {
            for (n, store) in stores.iter().enumerate() {
                store.set("acct", SecretKind::PersonalApiKey, "expu_secret").unwrap();
                if id {
                    store.set("acct", SecretKind::PersonalApiKeyId, &format!("key-{n}")).unwrap();
                }
                store.set("acct", SecretKind::AgentTeamKey("team-1".into()), "expu_team").unwrap();
                store.set("acct", SecretKind::AgentTeamKeyId("team-1".into()), &format!("team-key-{n}")).unwrap();
            }
        };
        let gone = || stores.iter().all(|store| store.key_ids("acct").is_empty());
        fill(true);
        stores[0].set("other", SecretKind::PersonalApiKey, "expu_other").unwrap();
        stores[0].set("other", SecretKind::PersonalApiKeyId, "other-key").unwrap();
        assert!(revoke_computer_keys(&client(&base), &dir.0, "acct").unwrap());
        let mut ids: Vec<String> = revoked.try_iter().collect();
        ids.sort();
        assert_eq!(ids, ["key-0", "key-1", "team-key-0", "team-key-1"]);
        assert!(gone());
        assert_eq!(stores[0].key_ids("other"), [Some("other-key".to_string())], "another account's stays");
        // Nothing stored: nothing asked.
        assert!(!revoke_computer_keys(&client(&base), &dir.0, "acct").unwrap());
        assert!(revoked.is_empty());
        // A key that can't be read is revoked by its id.
        fill(true);
        for store in &stores {
            store.set("acct", SecretKind::PersonalApiKey, "").unwrap();
            store.set("acct", SecretKind::AgentTeamKey("team-1".into()), "").unwrap();
        }
        revoke_computer_keys(&client(&base), &dir.0, "acct").unwrap();
        assert_eq!((revoked.try_iter().count(), gone()), (4, true));
        // A key without its id can't be revoked: said, and deleted here.
        stores.iter().for_each(|store| store.delete_keys("acct"));
        fill(false);
        assert!(revoke_computer_keys(&client(&base), &dir.0, "acct").is_err() && gone());
        // No server.
        fill(true);
        assert!(revoke_computer_keys(&client("http://127.0.0.1:9"), &dir.0, "acct").is_err() && gone());
    }

    /// A server that refuses the session: `/api/mcp` answers 401 to a key
    /// with "dead" in it and `alive` to every other.
    fn refusing_server(alive: u16) -> String {
        use std::io::{BufRead as _, BufReader, Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut reader = BufReader::new(stream.unwrap());
                let (mut head, mut length) = (String::new(), 0);
                while !head.ends_with("\r\n\r\n") {
                    let from = head.len();
                    if reader.read_line(&mut head).unwrap_or(0) == 0 {
                        break;
                    }
                    if let Some(n) = head[from..].to_ascii_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                }
                reader.read_exact(&mut vec![0; length]).unwrap();
                let status = if head.starts_with("POST /api/mcp ") && !head.contains("dead") { alive } else { 401 };
                let _ = write!(reader.get_mut(), "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
            }
        });
        base
    }

    /// The session is refused: only keys the server refuses too are gone.
    #[test]
    fn a_refused_session_says_nothing_about_the_keys() {
        let dir = TempDir::new("sign-out-refused");
        let store = TokenStore::new(dir.0.clone());
        let revoke = |alive: u16, personal: &str, team: &str| {
            store.set("acct", SecretKind::PersonalApiKey, personal).unwrap();
            store.set("acct", SecretKind::PersonalApiKeyId, "key-1").unwrap();
            store.set("acct", SecretKind::AgentTeamKey("t-1".into()), team).unwrap();
            store.set("acct", SecretKind::AgentTeamKeyId("t-1".into()), "key-t1").unwrap();
            let result = revoke_computer_keys(&client(&refusing_server(alive)), &dir.0, "acct");
            assert!(store.key_ids("acct").is_empty());
            assert!(!matches!(result, Ok(true)), "the session revoked nothing");
            result.is_ok()
        };
        assert!(revoke(200, "expu_dead", "expu_dead_team"), "the computer was removed");
        assert!(!revoke(200, "expu_dead", "expu_team"), "one key still works");
        assert!(!revoke(200, "expu_mine", "expu_dead_team"), "one key still works");
        // A key that can't be read: nobody can try it.
        assert!(!revoke(200, "expu_dead", ""));
        assert!(!revoke(200, "", "expu_dead_team"));
        // The server can't say.
        for status in [403, 429, 500, 503] {
            assert!(!revoke(status, "expu_mine", "expu_team"), "{status}");
        }
    }

    #[test]
    fn what_a_sign_out_left() {
        let gone = || Err(ApiError::Unauthorized);
        let offline = || Err(ApiError::Transport { message: "x".into(), offline: true });
        let refused = || Err(ApiError::Unauthorized);
        assert_eq!(left(&Ok(true), &Ok(())), Some(SIGNED_OUT));
        assert_eq!(left(&Ok(false), &Ok(())), None, "removed already: the server says yes all the same");
        assert_eq!(left(&Ok(false), &gone()), None);
        assert_eq!(left(&refused(), &gone()), Some(KEY_LEFT));
        assert_eq!(left(&Err(ApiError::Decode("x".into())), &Ok(())), Some(KEY_LEFT));
        assert_eq!(left(&refused(), &offline()), Some(SERVER_MISSED));
        assert_eq!(left(&Ok(true), &offline()), Some(SERVER_MISSED));
        assert_eq!(left(&Ok(true), &Err(ApiError::Http { status: 500, message: "x".into() })), Some(SERVER_MISSED));
    }

    /// A key that was revoked while its sign-out runs gets no successor.
    #[test]
    fn a_sign_out_gets_no_new_key() {
        let dir = TempDir::new("sign-out-mint");
        let store = TokenStore::file_only(dir.0.clone());
        let successor = |revoked: Option<&str>| replaced_meanwhile(&store, "acct", revoked, SecretKind::PersonalApiKeyId, SecretKind::PersonalApiKey);
        assert!(successor(Some("key-1")).is_err(), "deleted: signing out");
        store.set("acct", SecretKind::PersonalApiKey, "expu_one").unwrap();
        store.set("acct", SecretKind::PersonalApiKeyId, "key-1").unwrap();
        assert_eq!(successor(Some("key-1")).unwrap(), None, "still the revoked one");
        assert_eq!(successor(Some("key-0")).unwrap().as_deref(), Some("expu_one"), "somebody made a new one");
    }

    const MINT_BODY: &str = r#"{"result":{"data":{
        "key":"expu_rawsecret123","id":"key-1","name":"Device: testbox",
        "start":"expu_ra","prefix":"expu_","createdAt":"2026-07-02T10:00:00.000Z"}}}"#;

    #[test]
    fn mint_decodes_camel_case_envelope() {
        let (base, captured) = one_shot_server(200, MINT_BODY);
        let minted =
            mint_personal_api_key(&client(&base), Some("Device: testbox"), None, None).unwrap();
        assert_eq!(minted.key, "expu_rawsecret123");
        assert_eq!(minted.id, "key-1");
        assert_eq!(minted.start.as_deref(), Some("expu_ra"));
        assert_eq!(
            minted.created_at.as_deref(),
            Some("2026-07-02T10:00:00.000Z")
        );
        let request = captured
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(request.starts_with("POST /api/trpc/users.mintPersonalApiKey HTTP/1.1"));
        assert!(request.ends_with(r#"{"name":"Device: testbox"}"#));
        // FEED-76: an unscoped mint carries no `scope` key at all.
        assert_eq!(minted.scope, None);
    }

    /// FEED-76: a scoped mint sends the web's exact `scope` wire
    /// (`{allTeams, teamIds, boardIds}`) and decodes the resolved scope back.
    #[test]
    fn mint_sends_the_scope_selection_in_camel_case() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{
                "key":"expu_rawsecret123","id":"key-2","name":"Bot",
                "start":"expu_ra","prefix":"expu_","createdAt":"2026-07-02T10:00:00.000Z",
                "scope":{"teams":[{"id":"t-1","name":"Acme"}],
                         "boards":[{"id":"b-1","name":"Web","prefix":"WEB"}]}}}}"#,
        );
        let scope = ScopeSelection {
            all_teams: false,
            team_ids: vec!["t-1".to_string()],
            board_ids: vec!["b-1".to_string()],
        };
        let minted =
            mint_personal_api_key(&client(&base), Some("Bot"), None, Some(&scope)).unwrap();
        assert_eq!(
            scope_caption(minted.scope.as_ref()),
            "Scoped to Acme, Web (WEB)"
        );
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/users.mintPersonalApiKey HTTP/1.1"));
        assert!(request.ends_with(
            r#"{"name":"Bot","scope":{"allTeams":false,"teamIds":["t-1"],"boardIds":["b-1"]}}"#
        ));
    }

    #[test]
    fn scope_selection_everything_and_has_selection_mirror_the_web() {
        let everything = ScopeSelection::everything();
        assert!(everything.all_teams && everything.has_selection());
        assert!(!ScopeSelection::default().has_selection());
        assert!(ScopeSelection {
            board_ids: vec!["b".into()],
            ..ScopeSelection::default()
        }
        .has_selection());
    }

    #[test]
    fn mcp_grants_has_any_decodes_and_uses_get() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"hasAny":true}}}"#);
        assert!(mcp_grants_has_any(&client(&base)).unwrap());
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("GET /api/trpc/mcpGrants.hasAny HTTP/1.1"));
    }

    #[test]
    fn list_decodes_keys_array_and_uses_get() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"keys":[
                {"id":"key-1","name":"Device: a","start":"expu_ra","prefix":"expu_",
                 "createdAt":"2026-07-01T00:00:00.000Z","lastRequest":null},
                {"id":"key-2","name":"Bot","start":"expu_bo","prefix":"expu_",
                 "createdAt":"2026-07-01T00:00:00.000Z","lastRequest":null,
                 "scope":{"teams":[{"id":"t-1","name":"Acme"}],
                          "boards":[{"id":"b-1","name":"Web","prefix":"WEB"}]}}]}}}"#,
        );
        let keys = list_personal_api_keys(&client(&base)).unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].id, "key-1");
        assert_eq!(keys[0].last_request, None);
        // FEED-76: a row without `scope` (every pre-FEED-76 server) is unscoped.
        assert_eq!(keys[0].scope, None);
        let scope = keys[1].scope.as_ref().expect("scoped row");
        assert_eq!(scope.teams[0].name, "Acme");
        assert_eq!(scope.boards[0].prefix, "WEB");
        assert_eq!(scope_caption(keys[1].scope.as_ref()), "Scoped to Acme, Web (WEB)");
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        // tRPC routes reads as GET — POST to a .query 405s (iOS-proven).
        assert!(request.starts_with("GET /api/trpc/users.listPersonalApiKeys HTTP/1.1"));
    }

    #[test]
    fn scope_caption_mirrors_the_web() {
        assert_eq!(scope_caption(None), "All teams");
        assert_eq!(
            scope_caption(Some(&PersonalKeyScope::default())),
            "Scoped to nothing reachable"
        );
        let scope = PersonalKeyScope {
            teams: vec![ScopedTeam { id: "t".into(), name: "Acme".into() }],
            boards: vec![ScopedBoard {
                id: "b".into(),
                name: "Mobile".into(),
                prefix: "MOB".into(),
            }],
        };
        assert_eq!(scope_caption(Some(&scope)), "Scoped to Acme, Mobile (MOB)");
    }

    const TEAM_MINT_BODY: &str = r#"{"result":{"data":{
        "key":"expu_teamsecret","id":"key-t1","name":"Device: testbox (agent)",
        "start":"expu_te","prefix":"expu_","createdAt":"2026-10-24T10:00:00.000Z",
        "scope":{"teams":[{"id":"t-1","name":"Acme"}],"boards":[]}}}}"#;

    /// #EXP-1383: the team key's wire = `{name, purpose: "agent", teamId}`
    /// (never a `scope` selection), stored per (account, team) with its row
    /// id, and read back from the store without the network afterwards.
    #[test]
    fn ensure_agent_team_key_mints_once_per_team() {
        let dir = TempDir::new("team-mint");
        let store = TokenStore::file_only(dir.0.clone());
        let (base, captured) = one_shot_server(200, TEAM_MINT_BODY);
        let key = ensure_agent_team_key(&client(&base), &store, "acct", "t-1").unwrap();
        assert_eq!(key, "expu_teamsecret");
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/users.mintPersonalApiKey HTTP/1.1"));
        let body: serde_json::Value =
            serde_json::from_str(&request[request.find("\r\n\r\n").unwrap() + 4..]).unwrap();
        assert_eq!(body["purpose"], "agent");
        assert_eq!(body["teamId"], "t-1");
        assert!(body.get("scope").is_none());
        assert!(body["name"].as_str().unwrap().ends_with("(agent)"));
        assert_eq!(
            store.get("acct", SecretKind::AgentTeamKey("t-1".to_string())).as_deref(),
            Some("expu_teamsecret")
        );
        assert_eq!(
            store.get("acct", SecretKind::AgentTeamKeyId("t-1".to_string())).as_deref(),
            Some("key-t1")
        );
        // The device's full key is untouched (never minted here).
        assert_eq!(store.get("acct", SecretKind::PersonalApiKey), None);
        // A second need is a store hit: an unroutable server proves it.
        let offline = client("http://127.0.0.1:1");
        assert_eq!(
            ensure_agent_team_key(&offline, &store, "acct", "t-1").unwrap(),
            "expu_teamsecret"
        );
        // Another team is another key: no store hit, so the mint is tried.
        assert!(ensure_agent_team_key(&offline, &store, "acct", "t-2").is_err());
    }

    /// #FEED-347: a stored team key whose row the server no longer lists
    /// (revoked in Settings) is replaced by a fresh mint, never handed to
    /// the agent (it would answer 401 on every MCP call for life). A listed
    /// key, a key with no remembered id and a failed list keep it.
    #[test]
    fn stored_team_key_revoked_only_on_a_list_without_it() {
        let meta = |id: &str| PersonalKeyMeta {
            id: id.to_string(),
            name: None,
            start: None,
            prefix: None,
            created_at: None,
            last_request: None,
            scope: None,
        };
        assert!(stored_key_revoked(Some("key-t1"), || Ok(vec![meta("key-other")])));
        assert!(stored_key_revoked(Some("key-t1"), || Ok(Vec::new())));
        assert!(!stored_key_revoked(Some("key-t1"), || Ok(vec![meta("key-other"), meta("key-t1")])));
        assert!(!stored_key_revoked(Some("key-t1"), || Err(ApiError::Unauthorized)));
        assert!(!stored_key_revoked(None, || panic!("no id = no list")));
        assert!(!stored_key_revoked(Some(" "), || panic!("no id = no list")));
    }

    /// #FEED-347: end to end against a canned list that no longer names
    /// the stored key: the dead key is not returned, a mint is tried.
    #[test]
    fn ensure_agent_team_key_does_not_hand_out_a_revoked_key() {
        let dir = TempDir::new("team-revoked");
        let store = TokenStore::file_only(dir.0.clone());
        store
            .set("acct", SecretKind::AgentTeamKey("t-1".to_string()), "expu_team_dead")
            .unwrap();
        store
            .set("acct", SecretKind::AgentTeamKeyId("t-1".to_string()), "key-dead")
            .unwrap();
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"keys":[{"id":"key-other"}]}}}"#);
        // The one-shot server answered the list; the mint that follows
        // finds it closed, so the call fails instead of returning the dead key.
        assert!(ensure_agent_team_key(&client(&base), &store, "acct", "t-1").is_err());
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("GET /api/trpc/users.listPersonalApiKeys"), "{request}");

        // Still listed: the stored key is used.
        let (base, _captured) = one_shot_server(200, r#"{"result":{"data":{"keys":[{"id":"key-dead"}]}}}"#);
        assert_eq!(ensure_agent_team_key(&client(&base), &store, "acct", "t-1").unwrap(), "expu_team_dead");
    }

    /// #EXP-1383: a server that ignored `teamId` answers with an unscoped
    /// key — refused (and nothing stored), never used as the team's key.
    #[test]
    fn ensure_agent_team_key_refuses_an_unscoped_answer() {
        let dir = TempDir::new("team-unscoped");
        let store = TokenStore::file_only(dir.0.clone());
        let (base, _captured) = one_shot_server(200, MINT_BODY);
        let err = ensure_agent_team_key(&client(&base), &store, "acct", "t-1").unwrap_err();
        assert!(err.to_string().contains(AGENT_TEAM_KEY_UNSCOPED), "{err}");
        assert_eq!(store.get("acct", SecretKind::AgentTeamKey("t-1".to_string())), None);
        // A blank team never mints.
        assert!(ensure_agent_team_key(&client("http://127.0.0.1:1"), &store, "acct", " ").is_err());
    }

    const SESSION_MINT_BODY: &str = r#"{"result":{"data":{
        "key":"expu_sessionsecret","id":"key-s1","name":"Device: testbox (session)",
        "start":"expu_se","prefix":"expu_","createdAt":"2026-11-22T10:00:00.000Z",
        "scope":null,"sessionId":"5e55a0b0-0000-4000-8000-000000000001"}}}"#;

    /// #EXP-2028: a plain chat's launch mints a key bound to its session:
    /// the wire = `{name, purpose: "agent", sessionId}`, nothing stored.
    #[test]
    fn session_key_mints_a_key_bound_to_the_session() {
        let dir = TempDir::new("session-mint");
        let store = TokenStore::file_only(dir.0.clone());
        let (base, captured) = one_shot_server(200, SESSION_MINT_BODY);
        let session = "5e55a0b0-0000-4000-8000-000000000001";
        let key = session_key(&client(&base), &store, "acct", session).unwrap();
        assert_eq!(key, "expu_sessionsecret");
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/users.mintPersonalApiKey HTTP/1.1"));
        let body: serde_json::Value =
            serde_json::from_str(&request[request.find("\r\n\r\n").unwrap() + 4..]).unwrap();
        assert_eq!(body["purpose"], "agent");
        assert_eq!(body["sessionId"], session);
        assert!(body.get("scope").is_none() && body.get("teamId").is_none());
        assert!(body["name"].as_str().unwrap().ends_with("(session)"));
        // Never stored: the device key slot stays empty.
        assert_eq!(store.get("acct", SecretKind::PersonalApiKey), None);
    }

    /// #EXP-2028: a server older than the binding mints an unbound key:
    /// it is revoked again and the session runs on the device key, the
    /// credential such a server always had.
    #[test]
    fn session_key_on_an_older_server_is_the_device_key() {
        let dir = TempDir::new("session-old-server");
        let store = TokenStore::file_only(dir.0.clone());
        let (base, _captured) = one_shot_server(200, MINT_BODY);
        assert!(mint_session_key(&client(&base), None, "s-1").unwrap().is_none());

        store.set("acct", SecretKind::PersonalApiKey, "expu_device").unwrap();
        store.set("acct", SecretKind::PersonalApiKeyPurpose, AGENT_KEY_PURPOSE).unwrap();
        let (base, _captured) = one_shot_server(200, MINT_BODY);
        assert_eq!(session_key(&client(&base), &store, "acct", "s-1").unwrap(), "expu_device");
    }

    #[test]
    fn scoped_to_team_wants_exactly_that_team() {
        let team = |id: &str| ScopedTeam { id: id.to_string(), name: "x".to_string() };
        let scope = |teams: Vec<ScopedTeam>| PersonalKeyScope { teams, boards: Vec::new() };
        assert!(scoped_to_team(Some(&scope(vec![team("t-1")])), "t-1"));
        assert!(!scoped_to_team(Some(&scope(vec![team("t-2")])), "t-1"));
        assert!(!scoped_to_team(Some(&scope(vec![team("t-1"), team("t-2")])), "t-1"));
        assert!(!scoped_to_team(None, "t-1"));
    }

    #[test]
    fn ensure_personal_key_reads_store_without_network() {
        let dir = TempDir::new("ensure-hit");
        let store = TokenStore::file_only(dir.0.clone());
        store
            .set("acct", SecretKind::PersonalApiKey, "expu_existing")
            .unwrap();
        store
            .set("acct", SecretKind::PersonalApiKeyPurpose, AGENT_KEY_PURPOSE)
            .unwrap();
        // Unroutable base: any network call would error — proving the hit
        // path never touches the server.
        let trpc = client("http://127.0.0.1:1");
        let key = ensure_personal_key(&trpc, &store, "acct").unwrap();
        assert_eq!(key, "expu_existing");
    }

    #[test]
    fn ensure_personal_key_mints_and_stores_on_first_need() {
        let dir = TempDir::new("ensure-mint");
        let store = TokenStore::file_only(dir.0.clone());
        let (base, captured) = one_shot_server(200, MINT_BODY);
        let key = ensure_personal_key(&client(&base), &store, "acct").unwrap();
        assert_eq!(key, "expu_rawsecret123");
        // Raw key + row id both kept for later sessions / regenerate.
        assert_eq!(
            store.get("acct", SecretKind::PersonalApiKey).as_deref(),
            Some("expu_rawsecret123")
        );
        assert_eq!(
            store.get("acct", SecretKind::PersonalApiKeyId).as_deref(),
            Some("key-1")
        );
        // EXP-1140: minted AS the agent's key, and remembered as such.
        assert_eq!(
            store.get("acct", SecretKind::PersonalApiKeyPurpose).as_deref(),
            Some(AGENT_KEY_PURPOSE)
        );
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        // The silent mint names the key after the device (§7.2).
        assert!(request.contains(r#"{"name":"Device: "#));
        assert!(request.contains(r#""purpose":"agent"}"#), "{request}");
    }

    /// #EXP-2934: a stored key the server no longer lists (this computer was
    /// removed) is not handed out again.
    #[test]
    fn ensure_personal_key_does_not_hand_out_a_revoked_key() {
        let dir = TempDir::new("ensure-revoked");
        let store = TokenStore::file_only(dir.0.clone());
        store.set("acct", SecretKind::PersonalApiKey, "expu_dead").unwrap();
        store.set("acct", SecretKind::PersonalApiKeyId, "key-dead").unwrap();
        store.set("acct", SecretKind::PersonalApiKeyPurpose, AGENT_KEY_PURPOSE).unwrap();
        // Out of reach: the stored key stays.
        assert_eq!(ensure_personal_key(&client("http://127.0.0.1:1"), &store, "acct").unwrap(), "expu_dead");
        let (base, _captured) = one_shot_server(200, r#"{"result":{"data":{"keys":[]}}}"#);
        assert!(ensure_personal_key(&client(&base), &store, "acct").is_err(), "the list answers once, then a mint is tried");
    }

    /// EXP-1140: a key minted before the agent tag would pass the server's
    /// kind gate like a person's. The first need after the update retags it
    /// by regenerating — new key stored, old row revoked — exactly once.
    #[test]
    fn ensure_personal_key_retags_a_legacy_key_once() {
        let dir = TempDir::new("ensure-retag");
        let store = TokenStore::file_only(dir.0.clone());
        store
            .set("acct", SecretKind::PersonalApiKey, "expu_legacy")
            .unwrap();
        store
            .set("acct", SecretKind::PersonalApiKeyId, "key-0")
            .unwrap();
        // One-shot: serves the mint; the follow-up revoke is best-effort.
        let (base, captured) = one_shot_server(200, MINT_BODY);
        let key = ensure_personal_key(&client(&base), &store, "acct").unwrap();
        assert_eq!(key, "expu_rawsecret123");
        assert_eq!(
            store.get("acct", SecretKind::PersonalApiKeyPurpose).as_deref(),
            Some(AGENT_KEY_PURPOSE)
        );
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.contains(r#""purpose":"agent"}"#), "{request}");
        // Tagged now: the next need is a plain store hit (unroutable base).
        let again = ensure_personal_key(&client("http://127.0.0.1:1"), &store, "acct").unwrap();
        assert_eq!(again, "expu_rawsecret123");
    }

    /// The retag never strands an offline device: the legacy key keeps
    /// working and the retag is retried on the next need.
    #[test]
    fn ensure_personal_key_keeps_a_legacy_key_when_the_retag_fails() {
        let dir = TempDir::new("ensure-retag-offline");
        let store = TokenStore::file_only(dir.0.clone());
        store
            .set("acct", SecretKind::PersonalApiKey, "expu_legacy")
            .unwrap();
        let key = ensure_personal_key(&client("http://127.0.0.1:1"), &store, "acct").unwrap();
        assert_eq!(key, "expu_legacy");
        assert_eq!(store.get("acct", SecretKind::PersonalApiKeyPurpose), None);
    }

    #[test]
    fn regenerate_stores_new_key_before_any_revoke() {
        let dir = TempDir::new("regen");
        let store = TokenStore::file_only(dir.0.clone());
        store
            .set("acct", SecretKind::PersonalApiKey, "expu_old")
            .unwrap();
        store
            .set("acct", SecretKind::PersonalApiKeyId, "key-0")
            .unwrap();
        // One-shot server: serves ONLY the mint; the follow-up revoke call
        // finds the socket closed and fails — which must be non-fatal.
        let (base, _captured) = one_shot_server(200, MINT_BODY);
        let minted = regenerate_personal_key(&client(&base), &store, "acct", None).unwrap();
        assert_eq!(minted.id, "key-1");
        // New key is in the store even though the revoke errored.
        assert_eq!(
            store.get("acct", SecretKind::PersonalApiKey).as_deref(),
            Some("expu_rawsecret123")
        );
        assert_eq!(
            store.get("acct", SecretKind::PersonalApiKeyId).as_deref(),
            Some("key-1")
        );
    }

    #[test]
    fn timezone_query_uses_get_and_decodes_null() {
        let (base, captured) =
            one_shot_server(200, r#"{"result":{"data":{"timezone":null}}}"#);
        assert_eq!(users_timezone(&client(&base)).unwrap(), None);
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("GET /api/trpc/users.timezone HTTP/1.1"));
    }

    #[test]
    fn set_timezone_omits_the_flag_unless_claiming() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"saved":true}}}"#);
        users_set_timezone(&client(&base), "Europe/Berlin", false).unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/users.setTimezone HTTP/1.1"));
        assert!(request.ends_with(r#"{"timezone":"Europe/Berlin"}"#));
    }

    #[test]
    fn set_timezone_claim_sends_camel_case_flag() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"saved":false}}}"#);
        users_set_timezone(&client(&base), "America/New_York", true).unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            request.ends_with(r#"{"timezone":"America/New_York","onlyIfUnset":true}"#)
        );
    }

    const SIGN_IN_METHODS_BODY: &str = r#"{"result":{"data":{
        "email":"ada@example.com","emailVerified":true,"emailOtpEnabled":true,
        "passwordEnabled":true,"passkeyEnabled":true,
        "providers":[
          {"id":"apple","name":"Apple","kind":"apple","available":true,"linked":false,"linkedAt":null},
          {"id":"google","name":"Google","kind":"google","available":true,"linked":true,"linkedAt":"2026-09-01T10:00:00.000Z"},
          {"id":"okta","name":"Okta","kind":"oidc","available":false,"linked":true,"linkedAt":null},
          {"id":"credential","name":"Password","kind":"password","available":true,"linked":true,"linkedAt":"2026-01-02T00:00:00.000Z"}],
        "passkeys":[{"id":"pk-1","name":null,"createdAt":"2026-09-02T00:00:00.000Z","backedUp":true}],
        "waysIn":4}}}"#;

    #[test]
    fn sign_in_methods_decodes_and_uses_get() {
        let (base, captured) = one_shot_server(200, SIGN_IN_METHODS_BODY);
        let methods = sign_in_methods(&client(&base)).unwrap();
        assert_eq!(methods.email, "ada@example.com");
        assert!(methods.email_otp_enabled);
        assert_eq!(methods.ways_in, 4);
        assert_eq!(methods.providers.len(), 4);
        assert_eq!(methods.providers[1].kind, "google");
        assert_eq!(
            methods.providers[1].linked_at.as_deref(),
            Some("2026-09-01T10:00:00.000Z")
        );
        assert!(!methods.providers[2].available);
        assert_eq!(methods.providers[3].id, "credential");
        assert_eq!(methods.passkeys.len(), 1);
        assert_eq!(methods.passkeys[0].name, None);
        assert!(methods.passkeys[0].backed_up);
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("GET /api/trpc/users.signInMethods HTTP/1.1"));
    }

    #[test]
    fn sign_in_methods_tolerates_missing_lists() {
        let (base, _captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"email":"a@b.c","waysIn":1}}}"#,
        );
        let methods = sign_in_methods(&client(&base)).unwrap();
        assert!(methods.providers.is_empty());
        assert!(methods.passkeys.is_empty());
    }

    #[test]
    fn unlink_sends_the_provider_id() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        unlink_sign_in_method(&client(&base), "google").unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/users.unlinkSignInMethod HTTP/1.1"));
        assert!(request.ends_with(r#"{"providerId":"google"}"#));
    }

    #[test]
    fn unlink_refusal_carries_the_server_message() {
        let (base, _captured) = one_shot_server(
            412,
            r#"{"error":{"message":"This is your only way to sign in. Add another method first, or delete your account.","code":-32600,"data":{"code":"PRECONDITION_FAILED","httpStatus":412}}}"#,
        );
        let err = unlink_sign_in_method(&client(&base), "google").unwrap_err();
        assert_eq!(err.user_message(), LAST_SIGN_IN_METHOD_MESSAGE);
    }

    #[test]
    fn delete_passkey_sends_the_id() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        delete_passkey(&client(&base), "pk-1").unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/users.deletePasskey HTTP/1.1"));
        assert!(request.ends_with(r#"{"id":"pk-1"}"#));
    }

    #[test]
    fn mint_link_ticket_sends_the_provider_and_decodes() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"ticket":"tkt.abc","expiresInSeconds":120}}}"#,
        );
        let ticket = mint_sign_in_link_ticket(&client(&base), "apple").unwrap();
        assert_eq!(ticket.ticket, "tkt.abc");
        assert_eq!(ticket.expires_in_seconds, 120);
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/users.mintSignInLinkTicket HTTP/1.1"));
        assert!(request.ends_with(r#"{"provider":"apple"}"#));
    }

    #[test]
    fn can_unlink_needs_a_linked_row_and_another_way_in() {
        let provider = |linked: bool| SignInProvider {
            id: "google".to_string(),
            name: "Google".to_string(),
            kind: "google".to_string(),
            available: true,
            linked,
            linked_at: None,
        };
        let methods = |ways_in: u32| SignInMethods {
            ways_in,
            ..SignInMethods::default()
        };
        assert!(can_unlink(&methods(2), &provider(true)));
        assert!(!can_unlink(&methods(1), &provider(true)));
        assert!(!can_unlink(&methods(0), &provider(true)));
        assert!(!can_unlink(&methods(3), &provider(false)));
        let gone = SignInProvider {
            available: false,
            ..provider(true)
        };
        assert!(can_unlink(&methods(0), &gone));
    }

    #[test]
    fn device_key_name_has_prefix() {
        let name = device_key_name();
        assert!(name.starts_with("Device: "));
        assert!(name.len() > "Device: ".len());
    }
}
