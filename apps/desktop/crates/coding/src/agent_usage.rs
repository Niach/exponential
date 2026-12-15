//! EXP-484 — how much of each agent's rate-limit windows this machine has
//! used, as the `devices.agentUsage` wire map, plus the collector that keeps
//! it fresh without ever spending more requests than the policy allows.
//!
//! ```json
//! { "claude": { "fetchedAt": "2026-08-28T10:00:00.000Z", "stale": false,
//!               "windows": [ { "key": "session", "label": "5h",
//!                              "percent": 42, "resetsAt": "…" } ] } }
//! ```
//!
//! Three sources, one shape:
//!
//! * **claude** — the OAuth usage endpoint, read with the CLI's OWN
//!   credential, straight from the store `claude` keeps it in. It is
//!   borrowed for exactly one GET and dropped, and — when its own expiry
//!   comes due (EXP-852/EXP-909, no setting) — REFRESHED in place under the
//!   CLI's own `.oauth_refresh.lock` ([`crate::claude_oauth`]), so the daemon
//!   and the user's own CLI go on sharing one login. Either way it is never
//!   logged, never copied off this machine, and never written to any store
//!   but the one it came from. An API-key/Bedrock login is not eligible at
//!   all ([`crate::doctor::ClaudeAuthStatus::usage_eligible`]).
//! * **codex** — its own `codex app-server` JSON-RPC surface
//!   ([`crate::codex_app_server`]); `~/.codex/auth.json` is never READ. The
//!   one thing this crate ever does to it is delete it, when the person asks
//!   for a sign-out (EXP-1137, [`crate::agent_login::sign_out_in`]).
//!
//! Two of them also have a LIVE publisher ([`live`]): a running codex
//! session is pushed `account/rateLimits/updated`, a running claude session
//! prints a `rate_limit_event` per turn (EXP-819), and both land here
//! without a request of their own.
//!
//! Poll policy lives in [`crate::usage_cache`]; this module is the parsing
//! and the orchestration. Everything is BLOCKING — callers run
//! [`collect_if_due`] off the UI/main thread (the desktop's device-sync beat,
//! the daemon's device worker).

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::CodingAgent;
use crate::agent_accounts::{iso_from_unix_secs, now_iso, AgentAccount, AgentAccounts};
use crate::claude_oauth::{self, RefreshOutcome, RefreshRequest, StoreRead, WriteOutcome};
use crate::doctor::{DoctorReport, MIN_CLAUDE_VERSION};
use crate::settings::Settings;
use crate::usage_cache::{self, AgentCacheEntry, PollOutcome};

// EXP-1426 part 4c: the window vocabulary, the live-limit parsers and the
// live registry are the agent runtime's.
pub use eagent::usage::{
    claude_window_identity, live, merge_live_windows, parse_claude_rate_limit_windows,
    parse_codex_rate_limits, read_percent, read_reset, ClaudeLimitingWindow, UsageWindow,
    MAX_WINDOWS,
};

/// The Anthropic OAuth usage endpoint.
pub const CLAUDE_USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";

/// The OAuth scope the usage endpoint wants. A login without it (a
/// `claude setup-token` login carries `user:inference` alone) is never sent
/// there.
pub const USAGE_SCOPE: &str = "user:profile";

/// EXP-1626 — the longest `retry-after` a usage 429 is honoured for. Past
/// six hours the header is more likely wrong than meant, and a login nobody
/// re-reads for a day shows numbers nobody should trust. (The held numbers
/// ship `stale` meanwhile: a 429 dims them.)
pub const MAX_RETRY_AFTER_SECS: u64 = 6 * 3600;

/// Whole-request budget for the usage GET.
const FETCH_TIMEOUT: Duration = Duration::from_secs(10);

/// EXP-808 — how many account PROFILES of ONE agent a collection pass fans
/// out to.
///
/// The cap is a REQUEST-RATE bound, not a wire bound: the floors
/// ([`usage_cache::MIN_POLL_SECS`], [`usage_cache::SHARED_TTL_SECS`]) are per
/// LOGIN, so N monitored logins are N times the request rate against an
/// endpoint that tolerates ~20/hour. The device's ACTIVE login is always
/// inside it — it is ordered first, never truncated away.
///
/// EXP-849 raised it from 5: a person juggling a handful of client accounts
/// had their sixth login silently drop out of the numbers. Anything still
/// past the cap is reported with `unmonitored: true`
/// ([`crate::agent_accounts::AgentProfileEntry::unmonitored`]) rather than
/// looking like a login with no usage — the identity always ships, only the
/// probe is rationed. It must stay ≤ the server's own clamp on
/// `agentAccounts[].profiles` (`MAX_AGENT_PROFILES` in
/// `packages/db-schema/src/schema.ts`), or a row nobody can read would cost
/// a request.
pub const MAX_USAGE_PROFILES: usize = 12;

/// EXP-808 — the stagger window for the NON-ACTIVE profiles.
///
/// The poll floors ([`usage_cache::MIN_POLL_SECS`],
/// [`usage_cache::SHARED_TTL_SECS`]) are per cache ENTRY, i.e. per LOGIN, so
/// N profiles are N times the request rate against an endpoint that tolerates
/// ~20/hour — and, worse, one beat would fan out into N keychain reads, N
/// `codex app-server` spawns and N GETs at once. So at most ONE non-active
/// profile ACROSS THE MACHINE is probed per window: a beat costs at most one
/// probe more than the pre-profile build did.
///
/// EXP-862: the window is a SPACING, not a slot lottery — the due login with
/// the oldest numbers takes it, and a login this machine has never read at all
/// skips the queue entirely (see [`usage_targets`]).
pub const PROFILE_STAGGER_SECS: u64 = 60;

/// One agent's usage snapshot. `stale` = these numbers are older than the
/// last attempt (an expired credential, a 401/429, a failed fetch) — the
/// clients dim them and caption "as of …" rather than lying.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentUsage {
    pub fetched_at: String,
    pub stale: bool,
    pub windows: Vec<UsageWindow>,
}

/// `{ agent: usage }` — `BTreeMap` for a deterministic wire.
pub type AgentUsageMap = BTreeMap<String, AgentUsage>;

// ---------------------------------------------------------------------------
// Claude — the OAuth usage body
// ---------------------------------------------------------------------------

/// Parse the usage endpoint's body into windows.
///
/// The modern answer carries a `limits[]` array (each entry a window with a
/// type, a utilization and a reset); an older one carries the two named
/// `five_hour`/`seven_day` objects. An enabled `extra_usage` becomes the
/// `credits` window.
///
/// EXP-688: entries flagged `is_active: false` are KEPT at 0%. Claude's own
/// app shows the idle session window ("0% used · starts when a message is
/// sent"); dropping it made the whole "Current session" group disappear on a
/// machine that had not talked to the agent yet.
///
/// `None` = not a usage body at all (an error page, a changed schema): the
/// caller keeps its previous numbers and marks them stale rather than
/// showing zeroes.
pub fn parse_claude_usage(body: &str) -> Option<Vec<UsageWindow>> {
    let value: Value = serde_json::from_str(body).ok()?;
    let mut windows = Vec::new();
    match value.get("limits").and_then(Value::as_array) {
        Some(limits) => {
            for entry in limits {
                if let Some(window) = claude_window(entry) {
                    windows.push(window);
                }
            }
        }
        None => {
            for (field, kind) in [("five_hour", "session"), ("seven_day", "weekly")] {
                let Some(entry) = value.get(field) else {
                    continue;
                };
                let Some((key, label)) = claude_window_identity(kind, None) else {
                    continue;
                };
                let Some(percent) = read_percent(entry) else {
                    continue;
                };
                windows.push(UsageWindow {
                    key,
                    label,
                    percent,
                    resets_at: read_reset(entry),
                });
            }
            if windows.is_empty() && value.get("extra_usage").is_none() {
                return None;
            }
        }
    }
    if let Some(extra) = value.get("extra_usage") {
        if extra.get("is_enabled").and_then(Value::as_bool) == Some(true) {
            windows.push(UsageWindow {
                key: "credits".to_string(),
                label: "Credits".to_string(),
                percent: read_percent(extra).unwrap_or(0),
                resets_at: read_reset(extra),
            });
        }
    }
    windows.truncate(MAX_WINDOWS);
    Some(windows)
}

fn claude_window(entry: &Value) -> Option<UsageWindow> {
    let inactive = entry.get("is_active").and_then(Value::as_bool) == Some(false);
    // Live shape (verified 2026-08-27): `kind` ∈ session|weekly_all|
    // weekly_scoped, the scoped window naming its model under
    // `scope.model.display_name`, `percent` 0-100. The older field names
    // stay accepted so a schema wobble degrades to "still parses".
    let kind = entry
        .get("kind")
        .or_else(|| entry.get("type"))
        .or_else(|| entry.get("name"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let display = entry
        .get("scope")
        .and_then(|scope| scope.get("model"))
        .and_then(|model| model.get("display_name"))
        .or_else(|| entry.get("display_name"))
        .or_else(|| entry.get("displayName"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|display| !display.is_empty());
    let (key, label) = claude_window_identity(kind, display)?;
    Some(UsageWindow {
        key,
        label,
        // An INACTIVE window reports no utilization at all — that is 0%,
        // not a reason to hide it (EXP-688). An active one without a readable
        // percent is a schema wobble and is dropped rather than shown as 0%.
        percent: match read_percent(entry) {
            Some(percent) => percent,
            None if inactive => 0,
            None => return None,
        },
        resets_at: read_reset(entry),
    })
}

/// The User-Agent the CLI itself sends — the usage endpoint answers a
/// browser-shaped agent differently. `version` is the doctor's version line
/// (`"2.1.215 (Claude Code)"`); an unknown one falls back to the minimum
/// supported release.
pub fn claude_user_agent(version: Option<&str>) -> String {
    let fallback = format!(
        "{}.{}.{}",
        MIN_CLAUDE_VERSION.0, MIN_CLAUDE_VERSION.1, MIN_CLAUDE_VERSION.2
    );
    let version = version
        .and_then(|line| line.split_whitespace().next())
        .filter(|token| !token.is_empty())
        .unwrap_or(&fallback);
    format!("claude-cli/{version} (external, cli)")
}

// ---------------------------------------------------------------------------
// Codex — the app-server answers
// ---------------------------------------------------------------------------

/// `account/read` → the account row. `{"account": null}` is an explicit
/// signed-out answer; an `apiKey` account names no address and captions
/// `api key`. `None` = an answer this build cannot read (fail open — the
/// doctor's presence-only row stands).
pub fn parse_codex_account(value: &Value, now: &str) -> Option<crate::agent_accounts::AgentAccount> {
    use crate::agent_accounts::AgentAccount;
    let account = value.get("account").unwrap_or(value);
    if account.is_null() {
        return Some(AgentAccount {
            signed_in: false,
            checked_at: now.to_string(),
            ..AgentAccount::default()
        });
    }
    let object = account.as_object()?;
    let text = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|found| !found.is_empty())
            .map(str::to_string)
    };
    let kind = text("type").unwrap_or_default();
    let api_key = kind.eq_ignore_ascii_case("apikey") || kind.eq_ignore_ascii_case("api_key");
    let plan = if api_key {
        Some("api key".to_string())
    } else {
        text("planType").or_else(|| text("plan_type")).or_else(|| text("plan"))
    };
    Some(AgentAccount {
        signed_in: true,
        email: text("email"),
        plan,
        checked_at: now.to_string(),
        ..AgentAccount::default()
    })
}

// ---------------------------------------------------------------------------
// The credential (borrowed for one GET, never logged)
// ---------------------------------------------------------------------------

/// An agent's own OAuth credential, borrowed for exactly one usage GET.
/// `Debug` is redacted — this struct must never be able to print a token.
#[derive(Clone, PartialEq, Eq)]
pub struct ClaudeOauthCredential {
    pub access_token: String,
    /// Expiry in unix MILLIseconds (the field's own unit); `None` = unknown,
    /// which is treated as live (the endpoint's 401 is the real gate).
    pub expires_at_ms: Option<i64>,
    pub subscription_type: Option<String>,
    /// EXP-1626: the credential names its scopes and `user:profile` is not
    /// among them — an inference-only login (what `claude setup-token`
    /// mints). The usage endpoint does not serve it (measured on 2.1.316: a
    /// 429 with a `retry-after`, not a 401/403), so it is never asked.
    pub inference_only: bool,
}

impl fmt::Debug for ClaudeOauthCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClaudeOauthCredential")
            .field("access_token", &"<redacted>")
            .field("expires_at_ms", &self.expires_at_ms)
            .field("subscription_type", &self.subscription_type)
            .field("inference_only", &self.inference_only)
            .finish()
    }
}

impl ClaudeOauthCredential {
    /// Whether the token is past its own expiry.
    ///
    /// EXP-881: an expired token is ALWAYS given a rotation attempt first
    /// (EXP-909: there is no setting) — an expired credential makes
    /// every usage read 401, and a 401 is read as `Needs re-login`. So
    /// reaching here means the rotation was tried on this beat and could NOT
    /// happen (a sibling process holds the machine-wide claim, the store
    /// carries no refresh token, the grant came back `invalid_grant`). The
    /// answer is then the same as it always was: no numbers this pass, the
    /// previous ones stay, dimmed.
    pub fn expired(&self, now_ms: i64) -> bool {
        self.expires_at_ms.is_some_and(|at| now_ms >= at)
    }
}

/// Parse `claude`'s credential JSON (the keychain item's payload and the
/// `.credentials.json` file share it). Only the OAuth branch is read —
/// nothing else in the object is touched.
pub fn parse_claude_credentials(raw: &str) -> Option<ClaudeOauthCredential> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let oauth = value.get("claudeAiOauth").unwrap_or(&value);
    let access_token = ["accessToken", "access_token", "access"]
        .into_iter()
        .find_map(|field| oauth.get(field).and_then(Value::as_str))
        .map(str::trim)
        .filter(|token| !token.is_empty())?
        .to_string();
    let expires_at_ms = ["expiresAt", "expires_at", "expires"]
        .into_iter()
        .find_map(|field| oauth.get(field).and_then(Value::as_i64));
    let subscription_type = ["subscriptionType", "subscription_type"]
        .into_iter()
        .find_map(|field| oauth.get(field).and_then(Value::as_str))
        .map(str::to_string);
    // No `scopes` at all = an older store that never wrote them: assume the
    // browser login's full set, as the CLI does.
    let inference_only = oauth
        .get("scopes")
        .and_then(Value::as_array)
        .is_some_and(|scopes| {
            !scopes
                .iter()
                .filter_map(Value::as_str)
                .any(|scope| scope == USAGE_SCOPE)
        });
    Some(ClaudeOauthCredential {
        access_token,
        expires_at_ms,
        subscription_type,
        inference_only,
    })
}


/// What a credential read produced. `Denied` is its own answer on purpose:
/// a macOS Keychain ACL prompt on a headless daemon must back OFF for an
/// hour, not retry every three minutes.
#[derive(Debug, PartialEq, Eq)]
pub enum CredentialRead {
    Found(ClaudeOauthCredential),
    /// No credential anywhere — the CLI is signed out (or signed in some
    /// other way).
    Missing,
    /// The store refused or timed out.
    Denied,
}

/// Read claude's OAuth credential for the AMBIENT login, for one usage GET:
/// the macOS keychain item first (`security find-generic-password -w`,
/// read-only), else the `.credentials.json` file under `CLAUDE_CONFIG_DIR`
/// (or `~/.claude`). Never logged.
pub fn read_claude_credential() -> CredentialRead {
    read_claude_credential_in(None)
}

/// [`read_claude_credential`] for ONE config dir — EXP-792: an account
/// profile's `CLAUDE_CONFIG_DIR`. The file under that dir is read first
/// (the credential a relocated config keeps beside itself); on macOS the
/// keychain item claude names after a non-default dir (the service suffixed
/// with the dir's hash) is tried when the file is absent. `None` = the
/// ambient login, keychain first (never a usage target any more).
///
/// EXP-852: the store itself is [`crate::claude_oauth`]'s — the module that
/// also WRITES it — so the search order, the keychain service naming and the
/// `Denied` rule have exactly one implementation. This is the read-only view
/// of it: the whole document reduced to the three fields a usage GET needs.
pub fn read_claude_credential_in(config_dir: Option<&Path>) -> CredentialRead {
    match claude_oauth::read_store(config_dir) {
        // A document with no readable OAuth branch (an API-key install) is
        // nothing to borrow, not a refusal.
        StoreRead::Found(store) => store
            .credential()
            .map(CredentialRead::Found)
            .unwrap_or(CredentialRead::Missing),
        StoreRead::Missing => CredentialRead::Missing,
        StoreRead::Denied => CredentialRead::Denied,
    }
}

/// The outcome of one usage GET.
#[derive(Debug, PartialEq, Eq)]
pub enum UsageFetch {
    Ok(String),
    /// 401/403 — the credential no longer answers for usage.
    Unauthorized,
    /// 429 — back off past the policy's floor, or past the response's own
    /// `retry-after` when it asks for longer (EXP-1626: the endpoint answers
    /// an inference-only token this way too, so a 429 is never retried on the
    /// ordinary cadence).
    RateLimited { retry_after_secs: Option<u64> },
    Failed,
}

/// EXP-1626 — a `retry-after` header's wait in seconds: delta-seconds or an
/// HTTP-date (RFC 7231), `None` when it is neither. A date in the past is a
/// zero wait (the policy's floor still applies on top).
pub fn parse_retry_after(value: &str, now_secs: u64) -> Option<u64> {
    let value = value.trim();
    if let Ok(secs) = value.parse::<u64>() {
        return Some(secs);
    }
    let at = chrono::DateTime::parse_from_rfc2822(value).ok()?.timestamp();
    Some(u64::try_from(at).unwrap_or(0).saturating_sub(now_secs))
}

/// GET the OAuth usage endpoint with `access_token`. Blocking, 10 s, over
/// the app's ONE shared HTTP client (EXP-304).
pub fn fetch_oauth_usage(access_token: &str, user_agent: &str) -> UsageFetch {
    let Ok(client) = api::http::shared() else { return UsageFetch::Failed };
    let response = client
        .get(CLAUDE_USAGE_URL)
        .header("Authorization", format!("Bearer {access_token}"))
        .header("anthropic-beta", "oauth-2025-04-20")
        .header("User-Agent", user_agent)
        .header("Accept", "application/json")
        .timeout(FETCH_TIMEOUT)
        .send();
    match response {
        Ok(response) => match response.status().as_u16() {
            200 => match response.text() {
                Ok(body) => UsageFetch::Ok(body),
                Err(_) => UsageFetch::Failed,
            },
            401 | 403 => UsageFetch::Unauthorized,
            429 => UsageFetch::RateLimited {
                retry_after_secs: response
                    .headers()
                    .get("retry-after")
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| parse_retry_after(value, crate::run_registry::now_secs())),
            },
            _ => UsageFetch::Failed,
        },
        Err(_) => UsageFetch::Failed,
    }
}

// ---------------------------------------------------------------------------
// Live windows, published by a running session
// ---------------------------------------------------------------------------


// ---------------------------------------------------------------------------
// The collector
// ---------------------------------------------------------------------------

/// What one collection pass produced — the two jsonb columns the register
/// and the heartbeat carry.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AgentStatusPayload {
    pub accounts: AgentAccounts,
    pub usage: AgentUsageMap,
}

impl AgentStatusPayload {
    /// `agentAccounts` as a wire value; `None` when there is nothing to say
    /// (no agent installed) so the column is left untouched.
    pub fn accounts_json(&self) -> Option<Value> {
        (!self.accounts.is_empty())
            .then(|| serde_json::to_value(&self.accounts).ok())
            .flatten()
    }

    /// `agentUsage` as a wire value; `None` when no agent reported windows.
    pub fn usage_json(&self) -> Option<Value> {
        (!self.usage.is_empty())
            .then(|| serde_json::to_value(&self.usage).ok())
            .flatten()
    }
}

/// Refresh whatever the poll policy says is due and answer the CURRENT
/// status for every installed agent (cached numbers included — a pass that
/// fetches nothing still reports).
///
/// Blocking: keychain reads, one HTTPS GET per due agent, one `codex
/// app-server` spawn. Callers run it off the UI/main thread. `now` is unix
/// seconds — passed in so one pass stamps one instant (and tests are
/// deterministic).
///
/// EXP-754: a login a LIVE session already reports for ([`live`]) skips all
/// of that — no spawn, no request, and no poll floor either — for as long as
/// its last frame is CURRENT ([`live_probe`], EXP-881: a frame that has aged
/// past the cadence, or whose window has reset, stops answering and the poll
/// takes over). The one exception is identity: a rate-limit frame names
/// nobody, so a due beat with no cached account still spends one probe to
/// name it — for an agent whose probe CAN name one ([`probe_names_account`]).
/// EXP-819: claude's live frame covers only the session and weekly windows,
/// so the endpoint is still read every
/// [`usage_cache::LIVE_ENDPOINT_POLL_SECS`] for the others (the model-scoped
/// weekly, credits) — they used to freeze for the whole run.
///
/// EXP-909: the live registry is keyed by `(agent, LOGIN)`, so every profile
/// in the plan consults its own sessions. A run on a secondary account moves
/// that account's `profiles[].usage` row and nothing else.
///
/// EXP-808: the pass covers every ACCOUNT PROFILE of every agent, not just
/// the device's active login — each profile's numbers land in its own
/// `profiles[].usage` row (the top-level `agentUsage` map stays the active
/// login's). The fan-out is capped at [`MAX_USAGE_PROFILES`] per agent and
/// staggered by [`PROFILE_STAGGER_SECS`], so one beat never spends a probe
/// on every login of every agent.
pub fn collect_if_due(
    data_dir: &Path,
    settings: &Settings,
    report: &DoctorReport,
    now: u64,
) -> AgentStatusPayload {
    let _pass = one_pass();
    collect_inner(data_dir, settings, report, now, Forced::None)
}

/// EXP-1005 — the per-profile usage of ONE agent, NOW, in the shape
/// [`crate::account_rotation`] weighs: a FORCED collection for every
/// monitored profile of `agent`, past the poll schedule and the shared TTL
/// ([`usage_cache::force_due`] — the 429 floor, the EXP-817 reset pin and a
/// keychain refusal survive, each for its own reason), then the cache read
/// back as [`profile_usage_snapshot`]. The fan-out cap
/// ([`MAX_USAGE_PROFILES`]) still applies: [`monitored_profiles`] is the one
/// place it is enforced, and the forced set is exactly that list.
///
/// Blocking (one GET per profile). Called ONLY at a wall — the one moment a
/// burst against an endpoint that tolerates ~20/hour is worth it, because
/// the decision it feeds must not run off cached numbers.
pub fn collect_now(
    agent: CodingAgent,
    data_dir: &Path,
    settings: &Settings,
    report: &DoctorReport,
    now: u64,
) -> Vec<crate::account_rotation::ProfileUsage> {
    let _pass = one_pass();
    {
        let mut cache = usage_cache::load(data_dir);
        for profile in monitored_profiles(data_dir, agent) {
            let cache_id = usage_cache::entry_key(agent.id(), &profile.id);
            let mut entry = cache.get(&cache_id).cloned().unwrap_or_default();
            // A login inside its 429 floor keeps its numbers: the endpoint
            // asked for that, and the pick simply weighs what it holds.
            if usage_cache::force_due(&mut entry, now).is_ok() {
                cache.insert(cache_id, entry);
            }
        }
        usage_cache::save(data_dir, &cache);
    }
    let _ = collect_inner(data_dir, settings, report, now, Forced::Agent(agent));
    profile_usage_snapshot(agent, data_dir)
}

/// EXP-1005 — `agent`'s profiles with the usage the cache HOLDS, no probe:
/// what the start-time pick reads (the cache is fresh enough to avoid an
/// obviously walled login, and a launch must not wait on a fetch). The
/// active login first, so a tie in the picker keeps it.
///
/// Sign-in and health come off the cache too: `health: ok` is stamped only
/// by a successful probe of a signed-in login, and a login never probed reads
/// `unknown` — which the pickers skip, so it is never chosen blind.
pub fn profile_usage_snapshot(
    agent: CodingAgent,
    data_dir: &Path,
) -> Vec<crate::account_rotation::ProfileUsage> {
    use crate::account_rotation::{ProfileUsage, UsageWindows, Window};
    let cache = usage_cache::load(data_dir);
    monitored_profiles(data_dir, agent)
        .into_iter()
        .map(|profile| {
            let entry = cache.get(&usage_cache::entry_key(agent.id(), &profile.id));
            let account = entry.and_then(|entry| entry.account.as_ref());
            // EXP-1626: a PERSISTED login (a valid token) is usable whatever
            // its browser login's cache row says — runs spend the token, so
            // a dead refresh grant never takes it out of the rotation.
            let persisted = holds_valid_token(data_dir, agent, &profile.id);
            let health = match persisted {
                true => crate::agent_accounts::Health::Ok,
                false => entry
                    .and_then(|entry| entry.health.as_deref())
                    .map(crate::agent_accounts::Health::parse)
                    .unwrap_or(crate::agent_accounts::Health::Unknown),
            };
            let signed_in = persisted
                || account.map(|account| account.signed_in).unwrap_or(
                    health == crate::agent_accounts::Health::Ok,
                );
            let mut windows = UsageWindows::default();
            if let Some(usage) = entry.and_then(|entry| entry.usage.as_ref()) {
                for window in &usage.windows {
                    let parsed = Window {
                        percent: window.percent,
                        resets_at: window
                            .resets_at
                            .as_deref()
                            .and_then(crate::agent_accounts::unix_millis_from_iso),
                    };
                    match window.key.as_str() {
                        "session" => windows.session = Some(parsed),
                        "weekly" => windows.weekly = Some(parsed),
                        key => {
                            if let Some(alias) = key.strip_prefix("model:") {
                                windows.model.insert(alias.to_string(), parsed);
                            }
                        }
                    }
                }
            }
            // `accountName`: the email the login last answered with, else
            // its plan (a signed-out login's cache row may name nobody).
            let email = account
                .and_then(|account| account.email.clone())
                .or_else(|| crate::agent_profiles::known_email(data_dir, agent, &profile.id));
            let name = crate::agent_accounts::account_name(
                email.as_deref(),
                account.and_then(|account| account.plan.as_deref()),
            );
            ProfileUsage {
                profile_id: profile.id,
                agent,
                signed_in,
                health,
                windows,
                name,
            }
        })
        .collect()
}

/// #FEED-211 — ONE pass at a time per process. The beat's pass and a forced
/// refresh run on threads of their own; two passes side by side would read
/// the same cache and could both spend a request on a login. Every public
/// entry into [`collect_inner`] holds it, its own cache prep included.
fn one_pass() -> std::sync::MutexGuard<'static, ()> {
    static PASS: std::sync::Mutex<()> = std::sync::Mutex::new(());
    // #EXP-2653: a pass holds it across keychain reads, HTTPS and a codex
    // app-server spawn.
    let _wait = main_wait::wait("usage.pass");
    PASS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Which logins a pass puts past the stagger (and, for a forced refresh,
/// past the poll schedule).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Forced<'a> {
    /// A beat: nothing forced.
    None,
    /// ONE login (`agent_usage_refresh`, a popover glance).
    Profile(CodingAgent, &'a str),
    /// EVERY monitored login of the agent (EXP-1005: a wall's rotation).
    Agent(CodingAgent),
}

/// [`collect_if_due`], plus the ONE login a forced refresh
/// ([`force_collect`]) puts past the stagger.
fn collect_inner(
    data_dir: &Path,
    settings: &Settings,
    report: &DoctorReport,
    now: u64,
    forced: Forced<'_>,
) -> AgentStatusPayload {
    let stamp = iso_from_unix_secs(now as i64).unwrap_or_else(now_iso);
    // EXP-792 (EXP-747 B3): the heartbeat's account map carries this
    // machine's profiles. EXP-808: the same pass answers which of those
    // logins may be asked for usage at all, so no profile is probed twice.
    let detail = report.agent_accounts_detailed(settings, data_dir, &stamp);
    let mut accounts = detail.accounts;
    let mut usage = AgentUsageMap::new();
    let mut cache = usage_cache::load(data_dir);
    // EXP-849/EXP-852: read off the run registry at most ONCE per pass, and
    // only when a keep-alive (either agent's) is actually in question.
    let used_logins = std::sync::OnceLock::new();

    // EXP-862: the plan reads the cache this pass then updates — one load,
    // taken before the loop so "has this login ever been read?" and the
    // probe accounting can never disagree.
    let plan = usage_targets(data_dir, report, &detail.usage_eligible, &cache, now, forced);

    // #FEED-211: every login's slow work (the keep-alive POST, the usage GET,
    // the codex app-server, the token CLI probe) runs on its OWN thread. In
    // series, three claude logins each waiting out a refresh lock and a
    // timeout made one pass take minutes; in parallel a pass takes as long as
    // its slowest login. Each login's state is its own cache entry, so the
    // threads share nothing but the per-entry writes ([`usage_cache::store_entry`]).
    let passes: Vec<TargetPass> = std::thread::scope(|scope| {
        let handles: Vec<_> = plan
            .iter()
            .map(|target| {
                let entry = cache
                    .get(&usage_cache::entry_key(target.agent.id(), &target.profile))
                    .cloned()
                    .unwrap_or_default();
                let (stamp, used_logins) = (&stamp, &used_logins);
                let fallback = entry.clone();
                let handle = std::thread::Builder::new()
                    .name(format!("usage-{}", target.agent.id()))
                    .spawn_scoped(scope, move || {
                        collect_target(data_dir, settings, report, now, stamp, target, entry, used_logins)
                    });
                (handle, fallback)
            })
            .collect();
        handles
            .into_iter()
            .map(|(handle, fallback)| {
                // A login whose thread could not start or panicked reports what
                // the cache holds, exactly like a login that was not due.
                handle.ok().and_then(|handle| handle.join().ok()).unwrap_or_else(|| {
                    log::error!("usage collection: a login's probe thread failed — its cached numbers stand");
                    TargetPass::untouched(fallback)
                })
            })
            .collect()
    });

    let mut changed_entries = Vec::new();
    for (target, pass) in plan.iter().zip(passes) {
        let id = target.agent.id();
        let cache_id = usage_cache::entry_key(id, &target.profile);
        let TargetPass { entry, changed, polled, probed_account } = pass;
        if let Some(account) = probed_account {
            apply_account(&mut accounts, id, target, account);
        }
        // A pass that did not probe — nothing due, the live numbers answered,
        // or this login's stagger slot has not come round — keeps the
        // identity the last probe named: it still enriches what the doctor's
        // presence-only check could not name (codex's email/plan), and a
        // rate-limit frame names nobody.
        if let (false, Some(account)) = (polled, &entry.account) {
            let mut account = account.clone();
            account.checked_at = stamp.clone();
            enrich_account(&mut accounts, id, target, account);
        }
        // EXP-808: the top-level `agentUsage` map is the ACTIVE login's;
        // every login also carries its own numbers in its profile row, so a
        // beat that polled nobody still reports what the cache holds.
        // #FEED-304: the wire copy says so when it has aged out or a window
        // of it has reset; the cache keeps its own meaning of `stale`.
        let wire = entry.usage.as_ref().map(|usage| AgentUsage {
            stale: usage_cache::wire_stale(usage, now),
            ..usage.clone()
        });
        if let Some(snapshot) = &wire {
            if target.active {
                usage.insert(id.to_string(), snapshot.clone());
            }
            if let Some(row) = profile_row(&mut accounts, id, &target.profile) {
                row.usage = Some(snapshot.clone());
                // EXP-1626: the persisted token's probe answers for it.
                row.usage_source = entry
                    .usage_from_token
                    .then(|| crate::agent_accounts::USAGE_SOURCE_TOKEN.to_string());
            }
        }
        if changed {
            changed_entries.push((cache_id.clone(), entry.clone()));
        }
        cache.insert(cache_id, entry);
    }

    usage_cache::store_entries(data_dir, &changed_entries);
    // EXP-849: last, so it sees every outcome this pass folded in.
    apply_health(&mut accounts, &cache, data_dir);
    // EXP-1013: the usage probe may have named (or cleared) an email since.
    crate::agent_profiles::remember_emails(data_dir, &mut accounts);
    // The install's CLI version rides every top-level row (the device
    // settings' per-agent Update control reads it) — stamped last, since the
    // probe rows folded in above carry none.
    report.stamp_versions(&mut accounts);
    AgentStatusPayload { accounts, usage }
}

/// #FEED-211 — what one login's share of a pass produced: its updated cache
/// entry, whether that entry moved, whether a probe was spent, and the
/// identity a probe named (folded into the wire map by the caller, in plan
/// order).
struct TargetPass {
    entry: AgentCacheEntry,
    changed: bool,
    polled: bool,
    probed_account: Option<AgentAccount>,
}

impl TargetPass {
    fn untouched(entry: AgentCacheEntry) -> Self {
        Self { entry, changed: false, polled: false, probed_account: None }
    }
}

/// #FEED-211 — ONE login's share of [`collect_inner`], run on its own thread.
/// Every write it makes before a slow step (the claimed poll slot, the
/// keep-alive's backoff) lands at once through [`usage_cache::store_entry`],
/// so the sibling process sharing this login sees it as taken.
#[allow(clippy::too_many_arguments)]
fn collect_target(
    data_dir: &Path,
    settings: &Settings,
    report: &DoctorReport,
    now: u64,
    stamp: &str,
    target: &UsageTarget,
    mut entry: AgentCacheEntry,
    used_logins: &std::sync::OnceLock<std::collections::BTreeSet<String>>,
) -> TargetPass {
    let agent = target.agent;
    let id = agent.id().to_string();
    // EXP-792 (EXP-747 B6): the cache is keyed per LOGIN
    // (`agent:profileId`), so one profile's 429 never backs off its
    // siblings.
    let cache_id = usage_cache::entry_key(&id, &target.profile);
    let check = report.check_for(agent);
    let mut polled = false;
    let mut changed = false;
    let mut probed_account: Option<AgentAccount> = None;
    // EXP-849 — codex keep-alive: a probe this pass was going to make
    // anyway asks codex to refresh the login's own token while it answers,
    // once per [`usage_cache::CODEX_REFRESH_INTERVAL_SECS`] per login.
    //
    // Only for a login this machine RUNS: the last used login, or one some
    // recorded run used. A parked account (added, signed in, never run
    // here) is deliberately left to expire — keeping a credential warm is
    // the machine asserting it needs it, and this machine does not.
    let keep_alive = agent == CodingAgent::Codex
        && usage_cache::refresh_due(&entry, now)
        && (target.active || {
            let used = used_logins
                .get_or_init(|| logins_used_on_this_machine(data_dir));
            used.contains(&cache_id)
        });
    // EXP-852/EXP-909 — the claude refresh, ONE path: every login this
    // machine monitors is rotated when its token is due — inside the
    // margin before expiry or already past it (`claude_refresh_due`
    // reads a cached `expiresAt`, so a healthy login costs nothing on a
    // beat). No setting and no "this machine runs this login" rule: a
    // usage read on an expired token 401s, a 401 paints `Needs re-login`
    // on an account that is perfectly fine, and a PARKED account's
    // numbers are shown like everybody's — so its token is kept good
    // like everybody's. The SAME machine-wide claim as codex's below.
    //
    // Deliberately NOT riding the usage probe the way codex's does:
    // codex's is a flag on a request the poll already makes, claude's is a
    // separate POST to another host that the usage budget does not ration
    // — and a secondary profile's probe slot can be 20+ minutes apart
    // (60s stagger × up to 12 profiles × 2 agents, ANDed with the poll
    // floors), longer than any sane margin. So it runs here, every beat,
    // before the live/poll match; on success the probe below rides the
    // NEW token and skips a second store read.
    // EXP-1607: a token-only login has no browser login to keep warm.
    let claude_refresh = agent == CodingAgent::Claude
        && !target.token_usage
        && usage_cache::claude_refresh_due(&entry, now);
    // ONE refresh actor per login, MACHINE-WIDE: the shared poll floors
    // keep the two processes from spending two requests, but a refresh
    // also ROTATES the credential — the IDE and the daemon both
    // refreshing one profile would rotate it twice, the loser writing a
    // token the winner already replaced. The claim is held across the
    // work below and released when this iteration ends; a process that
    // cannot take it probes WITHOUT the refresh.
    let refresh_claim = (keep_alive || claude_refresh)
        .then(|| usage_cache::claim_refresh(data_dir, &id, &target.profile, now))
        .flatten();
    let keep_alive = keep_alive && refresh_claim.is_some();
    let claude_refresh = claude_refresh && refresh_claim.is_some();
    let fresh_token = if claude_refresh {
        let token = claude_keep_alive_step(target.dir.as_deref(), &mut entry, now);
        // EXP-881: a rotation on a login whose numbers are DIMMED takes
        // down the wall the failure put up — the next read is the one
        // that can undim them, so it happens on THIS beat rather than
        // after the failure backoff. The 429 floor is untouched.
        if token.is_some() && entry.usage.as_ref().is_some_and(|usage| usage.stale) {
            usage_cache::note_token_rotated(&mut entry, now);
        }
        // Persist the backoff / dead marker / new expiry NOW, before the
        // slow probe, so the sibling process sees the attempt as taken.
        changed = true;
        usage_cache::store_entry(data_dir, &cache_id, &entry);
        token
    } else {
        None
    };
    // EXP-754: a live session on this login has already been told the
    // numbers. Reading them spawns nothing, sends nothing and contends
    // with no sibling process, so this runs BEFORE (and instead of) the
    // poll policy. EXP-909: EVERY login is consulted, not just the active
    // one — the registry is keyed by `(agent, profile)`, so a run on a
    // secondary account answers for THAT account and for nothing else.
    let live = live_probe(agent, &target.profile, &entry, now);
    // A PARTIAL frame (claude) never carries the endpoint's other windows,
    // so the endpoint keeps its own slower cadence under a live session —
    // otherwise the model-scoped weekly froze at its pre-run number for
    // as long as the run kept turning.
    let endpoint_owed = live.is_some()
        && !target.token_usage
        && live_source(agent) == Some(LiveSource::Partial)
        && target.may_poll
        && usage_cache::live_endpoint_due(&entry, now);
    match live.filter(|_| !endpoint_owed) {
        Some(probe) => {
            // Read BEFORE the apply: `apply_outcome` stamps `fetched_at`,
            // which is what `poll_due` keys on.
            let due = usage_cache::poll_due(&entry, now);
            // A failed probe left the numbers dimmed. A live session
            // confirming those exact numbers is the freshest attempt
            // there is, so it clears the flag (and refreshes the
            // sibling's `fetched_at`) even mid-backoff.
            let dimmed = entry.usage.as_ref().is_some_and(|usage| usage.stale);
            // EXP-881: `due` is NOT a reason to apply. A poll being owed
            // says nothing about the frame, and re-applying an UNCHANGED
            // frame restamped `fetched_at` — which made numbers that had
            // not moved in hours read as freshly fetched, the whole bug.
            // Only a frame that says something new, or one that clears a
            // dim, touches the cache.
            if dimmed || probe.outcome == PollOutcome::Changed {
                // Deliberately past `MIN_POLL_SECS`: the floor exists to
                // ration requests, and a live read is not one. Moving
                // numbers reach the bar as fast as codex reports them.
                changed = true;
                usage_cache::apply_outcome(&mut entry, probe.outcome, probe.windows, now, stamp);
            }
            // A rate-limit frame names nobody, so a machine that has
            // never probed (fresh cache, or a login just called
            // `usage_cache::forget`) would report codex's presence-only
            // row for the whole session. Spend ONE app-server probe on
            // the identity when a beat is due; every later beat rides
            // the live shortcut above.
            // EXP-909: `may_poll` too — a secondary login's identity
            // probe is still a request, and it waits its stagger slot
            // like every other one.
            if due && target.may_poll && entry.account.is_none() && probe_names_account(agent) {
                polled = true;
                changed = true;
                // Claim the slot before the (slow) spawn, as the poll arm
                // does — the live apply already moved it, never backwards.
                entry.next_poll_at_secs = entry
                    .next_poll_at_secs
                    .max(now + usage_cache::MIN_POLL_SECS);
                usage_cache::store_entry(data_dir, &cache_id, &entry);
                let probe = probe_agent(
                    agent,
                    settings,
                    check.version.as_deref(),
                    target.dir.as_deref(),
                    &mut entry,
                    now,
                    keep_alive,
                    fresh_token.as_deref(),
                );
                // Only the identity: the live windows are at least as
                // fresh as this probe's, so its outcome never dims them.
                if let Some(account) = probe.account {
                    entry.account = Some(account.clone());
                    probed_account = Some(account);
                }
            }
        }
        // No live session (or its numbers went stale): today's path.
        None if target.may_poll
            && if target.token_usage {
                // EXP-1607: the probe is a model request, so a PARKED
                // login (never run here) is read once and on demand,
                // never on the cadence.
                usage_cache::token_probe_due(&entry, now, target.forced)
                    && (target.active
                        || target.forced
                        || entry.fetched_at_secs == 0
                        || used_logins
                            .get_or_init(|| logins_used_on_this_machine(data_dir))
                            .contains(&cache_id))
            } else {
                endpoint_owed || usage_cache::poll_due(&entry, now)
            } =>
        {
            polled = true;
            changed = true;
            // EXP-1626: may the CLI probe stand in for an endpoint that
            // declines this login? Judged BEFORE the slot is claimed (the
            // claim makes nothing due), on the token probe's own rationed
            // cadence — it is a model request, never one per endpoint beat.
            let holds_token = agent == CodingAgent::Claude
                && !target.token_usage
                && target
                    .dir
                    .as_deref()
                    .and_then(crate::claude_token::valid)
                    .is_some();
            let token_fallback =
                holds_token && usage_cache::token_probe_due(&entry, now, target.forced);
            // Claim the slot BEFORE the (slow) fetch and persist it, so the
            // sibling process sharing this token (IDE vs daemon) sees the
            // poll as taken instead of spending a second request.
            entry.next_poll_at_secs = now + usage_cache::MIN_POLL_SECS;
            entry.endpoint_due_at_secs = Some(now + usage_cache::LIVE_ENDPOINT_POLL_SECS);
            usage_cache::store_entry(data_dir, &cache_id, &entry);
            let probe = if target.token_usage {
                token_probe(data_dir, settings, target.dir.as_deref())
            } else if holds_token && entry.relogin_required {
                // EXP-1626: a PERSISTED login whose browser refresh grant
                // is known dead: the browser login cannot serve usage any
                // more, so the endpoint is not asked at all — the token
                // answers (runs already spend it).
                AgentProbe { endpoint_declined: true, ..AgentProbe::NONE }
            } else {
                probe_agent(
                    agent,
                    settings,
                    check.version.as_deref(),
                    target.dir.as_deref(),
                    &mut entry,
                    now,
                    keep_alive,
                    fresh_token.as_deref(),
                )
            };
            let rate_limited_secs = probe.rate_limited_secs;
            // EXP-1626: the browser login cannot serve this login's usage
            // — the endpoint declined it (inference-only, 429), refused
            // it (401/403: the browser login is dead) or was never asked
            // (its grant is dead, above).
            let browser_declined = browser_cannot_serve(&probe);
            // A declined endpoint on a profile that holds a token: the
            // token probe answers in its place when its cadence is due;
            // between two of its probes the decline dims nothing (the
            // token's numbers are the ones shown), only the 429's hold
            // stands. Never `needs_relogin` for it either: runs spend the
            // token ([`apply_health`]).
            let (probe, from_token) = match (browser_declined && holds_token, token_fallback) {
                (true, true) => (Some(token_probe(data_dir, settings, target.dir.as_deref())), true),
                (true, false) => (None, false),
                (false, _) => (Some(probe), target.token_usage),
            };
            if probe.is_none() {
                polled = false;
            }
            if let Some(probe) = probe {
                // EXP-1626: which login the reported numbers came from
                // (`usageSource`), moved only by a read that produced some.
                if probe.windows.is_some() {
                    entry.usage_from_token = from_token;
                }
                if let Some(account) = probe.account {
                    // Persist the identity: the not-due beats in between re-use it
                    // instead of dropping back to the doctor's presence-only row.
                    entry.account = Some(account.clone());
                    probed_account = Some(account);
                }
                // EXP-881: the ENDPOINT answered, so stamp the read that a
                // live frame is compared against. Only here — a live apply
                // moves `fetched_at_secs`, never this.
                if probe.windows.is_some() {
                    entry.endpoint_fetched_at_secs = Some(now);
                }
                usage_cache::apply_outcome(&mut entry, probe.outcome, probe.windows, now, stamp);
            }
            if let Some(secs) = rate_limited_secs {
                usage_cache::hold_rate_limited(&mut entry, now, secs);
            }
            usage_cache::schedule_live_endpoint(&mut entry, now);
        }
        None => {}
    }
    // Every probe this login could make is behind us: release the
    // keep-alive claim now rather than at the end of the iteration.
    drop(refresh_claim);
    TargetPass { entry, changed, polled, probed_account }
}


/// EXP-792: a FORCED refresh for ONE login (`agent_usage_refresh`): the
/// poll policy's schedule and the shared TTL are set aside for this one
/// pass; the 429 floor, the EXP-817 reset pin and the keychain-refusal hour
/// are not ([`usage_cache::force_due`] spells out why each survives).
/// `Err(until)` names the unix second the 429 floor lifts (the host replies
/// with it instead of polling); `Ok` is the same payload [`collect_if_due`]
/// would answer, with that login re-read.
///
/// EXP-808: `profile` names the account profile to refresh (an unknown or
/// blank id = the last used one). The forced login is also put past the
/// stagger for this pass — a person pressing Refresh is not a beat.
pub fn force_collect(
    data_dir: &Path,
    settings: &Settings,
    report: &DoctorReport,
    agent: CodingAgent,
    profile: &str,
    now: u64,
) -> Result<AgentStatusPayload, u64> {
    let _pass = one_pass();
    // An id this machine does not have — a picker that raced a profile
    // deletion — refreshes the last used login, the one a run without an
    // account lands on. No profile at all: nothing to read.
    let Some(profile) = crate::agent_profiles::get(data_dir, agent, profile)
        .map(|row| row.id)
        .or_else(|| crate::agent_profiles::active_profile(data_dir, agent))
    else {
        return Ok(collect_inner(data_dir, settings, report, now, Forced::None));
    };
    let cache_id = usage_cache::entry_key(agent.id(), &profile);
    {
        let mut cache = usage_cache::load(data_dir);
        let mut entry = cache.get(&cache_id).cloned().unwrap_or_default();
        usage_cache::force_due(&mut entry, now)?;
        cache.insert(cache_id, entry);
        usage_cache::save(data_dir, &cache);
    }
    Ok(collect_inner(
        data_dir,
        settings,
        report,
        now,
        Forced::Profile(agent, &profile),
    ))
}

/// EXP-909 — a usage overlay just OPENED on a run hosted here: read THAT
/// login's numbers now, if the policy allows one.
///
/// Deliberately NOT [`force_collect`]: that one is a person pressing Refresh
/// and sets the shared TTL aside, while opening a popover is a glance. This
/// keeps every floor ([`usage_cache::poll_due`] — the schedule, the
/// machine-wide TTL, the 429, a refused keychain) and only puts the login past
/// the secondary STAGGER, so a run on a parked account still gets one read
/// instead of waiting out its rotation slot. `None` = nothing was due and the
/// caller keeps what it has.
pub fn refresh_on_demand(
    data_dir: &Path,
    settings: &Settings,
    report: &DoctorReport,
    agent: CodingAgent,
    profile: &str,
    now: u64,
) -> Option<AgentStatusPayload> {
    let _pass = one_pass();
    let profile = crate::agent_profiles::get(data_dir, agent, profile)
        .map(|row| row.id)
        .or_else(|| crate::agent_profiles::active_profile(data_dir, agent))?;
    let cache_id = usage_cache::entry_key(agent.id(), &profile);
    let due = usage_cache::load(data_dir)
        .get(&cache_id)
        .is_none_or(|entry| usage_cache::poll_due(entry, now));
    due.then(|| collect_inner(data_dir, settings, report, now, Forced::Profile(agent, &profile)))
}

/// Whether `profile`'s login of `agent` is signed in as `report` (fresh
/// for `agent`) probed it inside its config dir.
fn profile_signed_in(report: &DoctorReport, agent: CodingAgent, profile: &str) -> bool {
    report
        .check_for(agent)
        .profiles
        .iter()
        .any(|probe| probe.id == profile && probe.account.signed_in)
}

/// EXP-1137 — the accounts the runs a host is executing right now, as
/// `(agent, profile id, session id)` (`agent_profiles::profile_id`): the
/// guard [`sign_out_profile`] and [`remove_profile`] apply before pulling a
/// credential out from under a turn.
pub type LiveAccounts = [(CodingAgent, String, String)];

/// The sentence both bodies refuse with when a live run holds the login.
pub const LIVE_RUN_USES_ACCOUNT: &str =
    "A live session on this machine still uses that account. End it first.";

/// #FEED-363: [`LIVE_RUN_USES_ACCOUNT`] naming the sessions that hold the
/// login (their 8-char ids), so a refusal says WHICH session to end.
pub fn live_run_uses_account(session_ids: &[&str]) -> String {
    if session_ids.is_empty() {
        return LIVE_RUN_USES_ACCOUNT.to_string();
    }
    let ids: Vec<String> = session_ids.iter().map(|id| id.chars().take(8).collect()).collect();
    format!(
        "A live session on this machine still uses that account ({}). End it first.",
        ids.join(", ")
    )
}

fn refuse_if_live(live: &LiveAccounts, agent: CodingAgent, profile: &str) -> Result<(), String> {
    let holders: Vec<&str> = live
        .iter()
        .filter(|(live_agent, account, _)| *live_agent == agent && account.trim() == profile)
        .map(|(_, _, session_id)| session_id.as_str())
        .collect();
    if !holders.is_empty() {
        return Err(live_run_uses_account(&holders));
    }
    Ok(())
}

/// EXP-1137 — "sign out": sign `profile`'s login of `agent` out on THIS
/// machine and keep its row.
///
/// The ONE body behind every entry point (the desktop's own row, its
/// `agent_profile_sign_out` command handler and the CLI daemon's), so the
/// refusals are the same sentence wherever the sign-out was asked for. The
/// credential goes the agent's own way ([`crate::agent_login::sign_out_in`]:
/// claude's `auth logout` in that config dir, codex's file deleted — never
/// `codex logout`); the profile dir, its index row and its remembered email
/// stay, so the row reads "signed out" and offers a sign-in.
///
/// The verdict is re-probed rather than assumed: the returned report carries
/// a fresh check of `agent` (the caller's may be minutes old and would keep
/// naming the login), and a login still there afterwards is an error — a
/// codex build keeping its credential somewhere the file delete cannot
/// reach.
///
/// `Err` is the sentence to show: an id this machine does not have, a login
/// a LIVE run here is on, a sign-out the CLI refused, or one that did not
/// take.
pub fn sign_out_profile(
    data_dir: &Path,
    settings: &Settings,
    report: &DoctorReport,
    agent: CodingAgent,
    profile: &str,
    live: &LiveAccounts,
    now: u64,
) -> Result<(AgentStatusPayload, DoctorReport), String> {
    let profile = crate::agent_profiles::profile_id(Some(profile));
    if crate::agent_profiles::get(data_dir, agent, &profile).is_none() {
        return Err(format!("No such {} account on this machine.", agent.id()));
    }
    // #EXP-2815: a login this machine already judged dead (an expired
    // OAuth session, a spent grant) holds nothing a live run can use — every
    // request on it fails — so a run on it never blocks the sign-out.
    if !login_is_dead(data_dir, agent, &profile) {
        refuse_if_live(live, agent, &profile)?;
    }
    // #EXP-2815: nothing left to sign out of is not an error. An expired
    // login's own `auth logout` can fail; the stored credential is then
    // dropped by hand and the re-probe below is the verdict.
    let refused = crate::agent_login::sign_out_in(settings, data_dir, agent, &profile).err();
    if let Some(err) = &refused {
        log::warn!("coding: the {} sign-out of {profile} failed ({err}); dropping its stored credential", agent.label());
        drop_stored_credential(data_dir, agent, &profile);
    }
    let mut report = report.clone();
    report.reprobe_agent(settings, data_dir, agent);
    if profile_signed_in(&report, agent, &profile) {
        return Err(refused.unwrap_or_else(|| {
            format!(
                "{} still reports that login after the sign-out. Sign out in a terminal on that machine instead.",
                agent.label()
            )
        }));
    }
    // Its numbers go: a signed-out login has none of its own (the server
    // shows the account's newest read from another machine), and a stale
    // bar would read as a live one. Its identity stays in `emails.json`.
    usage_cache::forget_profile(data_dir, agent.id(), &profile);
    // EXP-1158: a signed-out login is no longer the last used one — an
    // unnamed launch must not be bound for it. Best effort.
    if let Err(err) = crate::agent_profiles::forget_last_used(data_dir, agent, &profile) {
        log::warn!("coding: last used login not cleared after the sign-out ({profile}): {err}");
    }
    Ok((collect_if_due(data_dir, settings, &report, now), report))
}

/// #EXP-2815 — whether this machine's cache already calls `profile`'s login
/// of `agent` unusable (`signed_out` or `needs_relogin`): a launch found it
/// signed out, or its refresh grant died.
fn login_is_dead(data_dir: &Path, agent: CodingAgent, profile: &str) -> bool {
    use crate::agent_accounts::Health;
    usage_cache::load(data_dir)
        .get(&usage_cache::entry_key(agent.id(), profile))
        .and_then(|entry| entry.health.as_deref())
        .map(Health::parse)
        .is_some_and(|health| matches!(health, Health::SignedOut | Health::NeedsRelogin))
}

/// #EXP-2815 — the fallback when the agent's own sign-out failed: delete the
/// stored credential in the profile's config dir (claude's
/// `.credentials.json`; codex's file is what its sign-out already deletes).
/// A keychain-held login (macOS) is out of reach here; the re-probe says so.
fn drop_stored_credential(data_dir: &Path, agent: CodingAgent, profile: &str) {
    let Some(home) = crate::agent_profiles::profile_dir(data_dir, agent, profile) else {
        return;
    };
    let file = match agent {
        CodingAgent::Claude => crate::claude_oauth::CREDENTIALS_FILE,
        CodingAgent::Codex => crate::agent_login::CODEX_AUTH_FILE,
    };
    match std::fs::remove_file(home.join(file)) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => log::warn!("coding: could not delete the {} credential of {profile}: {err}", agent.label()),
    }
}

/// EXP-862 — "remove account": delete `profile`'s login from THIS machine.
///
/// The ONE body behind every entry point (the desktop's own chip, its
/// `agent_profile_remove` command handler and the CLI daemon's), so the
/// refusals are the same sentence wherever the removal was asked for.
///
/// What it removes is the machine's copy of a login: the profile's config dir
/// (its credentials, the agent CLI's own files) and its index row. The ACCOUNT
/// itself is untouched — no `codex logout`, which would revoke it server-wide,
/// and no request of any kind leaves this machine. The last used login falls
/// back to the first remaining profile when the removed one held it.
///
/// `Err` is the sentence to show: an id this machine does not have, a login a
/// LIVE run here is using, or an unwritable index. The returned report is
/// re-probed for `agent` (the removed login must leave its check).
pub fn remove_profile(
    data_dir: &Path,
    settings: &Settings,
    report: &DoctorReport,
    agent: CodingAgent,
    profile: &str,
    live: &LiveAccounts,
    now: u64,
) -> Result<(AgentStatusPayload, DoctorReport), String> {
    let profile = crate::agent_profiles::profile_id(Some(profile));
    if crate::agent_profiles::get(data_dir, agent, &profile).is_none() {
        return Err(format!("No such {} account on this machine.", agent.id()));
    }
    // A live run reads the profile's config dir for as long as it turns:
    // pulling the credentials out from under it would break the run mid-turn
    // with an error nobody could place.
    refuse_if_live(live, agent, &profile)?;
    crate::agent_profiles::remove(data_dir, agent, &profile)
        .map_err(|err| format!("Could not remove the {} account here: {err}", agent.id()))?;
    // Its numbers and its identity go with it: a later profile created under
    // a recycled id must never inherit them.
    usage_cache::forget_profile(data_dir, agent.id(), &profile);
    let mut report = report.clone();
    report.reprobe_agent(settings, data_dir, agent);
    Ok((collect_if_due(data_dir, settings, &report, now), report))
}

// ---------------------------------------------------------------------------
// EXP-808 — which logins a pass touches
// ---------------------------------------------------------------------------

/// One LOGIN a collection pass looks at.
#[derive(Clone, Debug, PartialEq, Eq)]
struct UsageTarget {
    agent: CodingAgent,
    /// The account profile's id.
    profile: String,
    /// The profile's config dir (`CLAUDE_CONFIG_DIR` / `CODEX_HOME`).
    dir: Option<PathBuf>,
    /// The device's last used login for this agent: it owns the top-level
    /// account fields and the top-level `agentUsage` entry.
    active: bool,
    /// Whether this pass may spend a probe on it. Always true for the
    /// active login, for a forced refresh and for a login this machine has
    /// never read (EXP-862 — no cache entry); for the others it is the
    /// [`PROFILE_STAGGER_SECS`] rotation's answer. A target that may not
    /// poll still REPORTS what the cache holds.
    may_poll: bool,
    /// EXP-1607: a claude login whose only usable sign-in is its long-lived
    /// token ([`crate::claude_token`]): the usage endpoint is out of its
    /// scope, so its windows come from its runs' live frames and, between
    /// runs, from the rationed CLI probe ([`token_probe`]).
    token_usage: bool,
    /// A person (or a popover) asked for THIS login's numbers this pass.
    forced: bool,
}

/// The logins this pass may look at, in agent order with each agent's ACTIVE
/// login first (so [`MAX_USAGE_PROFILES`] can never truncate it away).
///
/// A login that cannot answer for usage at all is not a target: an
/// uninstalled agent, a signed-out one, an API-key/Bedrock/Vertex claude
/// (whose account row still ships — a stale OAuth item in the keychain must
/// never be polled on its behalf), and any profile whose own `auth status`
/// did not come back signed in.
///
/// EXP-862: a login this machine has NEVER read (no cache entry at all — just
/// added, just signed in, just [`usage_cache::forget_profile`]d) is read on the
/// very next pass. Waiting for its rotation slot is what left a fresh account
/// captionless for minutes; the first read is also the cheapest one, since a
/// machine only ever gains an account by a person adding it.
///
/// Past that first read, at most ONE non-active login is probed per pass, the
/// one whose numbers are OLDEST, and never within [`PROFILE_STAGGER_SECS`] of
/// the previous secondary probe: the poll floors are per LOGIN, so an unspaced
/// fan-out would multiply this machine's request rate by the number of
/// accounts on it. Both clocks are [`endpoint_clock`], never `fetched_at_secs`
/// — the rotation rations REQUESTS, and a live frame is not one.
/// EXP-881 — the secondary rotation's clock for one login: when the ENDPOINT
/// last answered for it.
///
/// Deliberately not `fetched_at_secs`, which a LIVE frame moves too. A frame
/// costs no request, so keying the stagger on it let one busy secondary hold
/// every idle sibling out of the pass's single endpoint slot for as long as
/// its run lasted — the sibling's numbers froze while a session it has nothing
/// to do with kept publishing.
///
/// `None` = an older host's row, or one only live applies have ever written:
/// `fetched_at_secs` is the only evidence such a row carries, and the first
/// real fetch replaces the guess for good.
fn endpoint_clock(entry: &AgentCacheEntry) -> u64 {
    entry
        .endpoint_fetched_at_secs
        .unwrap_or(entry.fetched_at_secs)
}

fn usage_targets(
    data_dir: &Path,
    report: &DoctorReport,
    eligible: &BTreeMap<String, bool>,
    cache: &usage_cache::UsageCache,
    now: u64,
    forced: Forced<'_>,
) -> Vec<UsageTarget> {
    let mut targets: Vec<UsageTarget> = Vec::new();
    // (index into `targets`, whether a window of its RESET since the numbers
    // were read, its numbers' age) for every non-active login a probe could
    // go to right now. EXP-964: a reset-due login wins the pass's one slot
    // ahead of a merely old one — its 100 % is a number the person is
    // watching for, and a login's own reset can sit behind several staler
    // siblings in the rotation for hours. Each pass takes one, so a machine
    // with several reset-due logins clears them one beat apart.
    let mut secondary: Vec<(usize, bool, u64)> = Vec::new();
    // When this machine last spent a probe on a non-active login, as the
    // cache records it: the spacing the rotation keys on.
    let mut last_secondary_probe_secs: u64 = 0;
    for agent in CodingAgent::ALL {
        // Installed = a version resolved; each profile's own probe gates it.
        if report.check_for(agent).version.is_none() {
            continue;
        }
        let active = crate::agent_profiles::active_profile(data_dir, agent);
        let profiles = monitored_profiles(data_dir, agent);
        for profile in profiles {
            let is_active = Some(&profile.id) == active.as_ref();
            let key = usage_cache::entry_key(agent.id(), &profile.id);
            let dir = crate::agent_profiles::profile_dir(data_dir, agent, &profile.id);
            // A login the profile probe never judged is never read — unless
            // it holds a valid long-lived token (EXP-1607): the probe judges
            // the browser login only, and the token answers on its own.
            let browser = eligible.get(&key).copied().unwrap_or(false);
            let token_usage = !browser
                && agent == CodingAgent::Claude
                && dir.as_deref().and_then(crate::claude_token::valid).is_some();
            if !browser && !token_usage {
                continue;
            }
            // EXP-862: never read here = read now. Everything else waits its
            // turn below.
            let entry = cache.get(&key);
            let first_read = entry.is_none();
            targets.push(UsageTarget {
                agent,
                profile: profile.id,
                dir,
                active: is_active,
                may_poll: is_active || first_read,
                token_usage,
                forced: false,
            });
            if let (false, Some(entry)) = (is_active, entry) {
                let clock = endpoint_clock(entry);
                last_secondary_probe_secs = last_secondary_probe_secs.max(clock);
                if usage_cache::poll_due(entry, now) {
                    secondary.push((
                        targets.len() - 1,
                        usage_cache::reset_due(entry, now),
                        clock,
                    ));
                }
            }
        }
    }
    if now.saturating_sub(last_secondary_probe_secs) >= PROFILE_STAGGER_SECS {
        // EXP-964: a login whose window has reset first, then oldest numbers;
        // ties keep the listing order, so the choice is deterministic for one
        // machine's state.
        if let Some((index, _, _)) =
            secondary.iter().min_by_key(|(_, reset, fetched)| (!*reset, *fetched))
        {
            targets[*index].may_poll = true;
        }
    }
    match forced {
        Forced::None => {}
        Forced::Profile(agent, profile) => {
            for target in targets.iter_mut() {
                if target.agent == agent && target.profile == profile {
                    target.may_poll = true;
                    target.forced = true;
                }
            }
        }
        Forced::Agent(agent) => {
            for target in targets.iter_mut() {
                if target.agent == agent {
                    target.may_poll = true;
                    target.forced = true;
                }
            }
        }
    }
    targets
}

/// EXP-849 — the logins of `agent` a pass may spend a probe on at all: every
/// profile on the machine, the ACTIVE one first, truncated at
/// [`MAX_USAGE_PROFILES`]. The ONE place the cap is applied, so the
/// `unmonitored` flag the wire carries and the probe fan-out can never
/// disagree about which logins are inside it.
fn monitored_profiles(
    data_dir: &Path,
    agent: CodingAgent,
) -> Vec<crate::agent_profiles::AgentProfile> {
    let active = crate::agent_profiles::active_profile(data_dir, agent);
    let mut profiles = crate::agent_profiles::list(data_dir, agent);
    // Stable: the active login first, the rest in list order.
    profiles.sort_by_key(|profile| Some(&profile.id) != active.as_ref());
    profiles.truncate(MAX_USAGE_PROFILES);
    profiles
}

/// EXP-849 — the logins (`agent:profile` cache keys) some recorded run on this
/// machine actually used. The keep-alive's "is this account in use here?"
/// test: a login nothing ever ran on is PARKED, and parking an account means
/// letting it go cold.
fn logins_used_on_this_machine(data_dir: &Path) -> std::collections::BTreeSet<String> {
    crate::run_registry::all(data_dir)
        .into_iter()
        .filter_map(|record| {
            let account = record.account()?;
            Some(usage_cache::entry_key(record.agent.id(), &account))
        })
        .collect()
}

/// EXP-849 — stamp every wire row's `health` (and the `unmonitored` flag)
/// from what the probe CACHE knows, after the pass folded its own results in.
///
/// Health is deliberately not a by-product of the probe loop: a login the
/// pass never looked at (not due, past the stagger, past the cap, signed out)
/// still has a health to report, and the one source that can answer for all
/// of them is the cache. `signed_in == false` short-circuits to `signed_out`
/// — an old `needs_relogin` from before the sign-out must not outlive it.
fn apply_health(
    accounts: &mut AgentAccounts,
    cache: &usage_cache::UsageCache,
    data_dir: &Path,
) {
    let health_of = |agent: &str, profile: &str, signed_in: bool| {
        if !signed_in {
            return crate::agent_accounts::Health::SignedOut;
        }
        // EXP-1533: runs spend a valid long-lived token, which no refresh
        // can rotate away: the browser login's 401 (or dead grant) does not
        // make this login need a re-login.
        if agent == CodingAgent::Claude.id() && holds_valid_token(data_dir, CodingAgent::Claude, profile) {
            return crate::agent_accounts::Health::Ok;
        }
        cache
            .get(&usage_cache::entry_key(agent, profile))
            .and_then(|entry| entry.health.as_deref())
            .map(crate::agent_accounts::Health::parse)
            // Signed in, never probed: say so rather than claiming health.
            .unwrap_or(crate::agent_accounts::Health::Unknown)
    };
    for (agent, account) in accounts.iter_mut() {
        if account.profiles.is_empty() {
            // No profile: nobody to be healthy, the row reads signed out.
            account.health = Some(
                crate::agent_accounts::Health::from_signed_in(account.signed_in)
                    .as_str()
                    .to_string(),
            );
            continue;
        }
        let monitored: Vec<String> = CodingAgent::parse(agent)
            .map(|agent| monitored_profiles(data_dir, agent))
            .unwrap_or_default()
            .into_iter()
            .map(|profile| profile.id)
            .collect();
        for row in &mut account.profiles {
            let health = health_of(agent, &row.id, row.signed_in);
            // #EXP-2815: one verdict per login. `auth status` still names a
            // login whose OAuth session expired (the credential file is
            // there), while a launch found it signed out; the clients got
            // `signedIn: true` beside `health: signed_out` and offered Sign
            // out instead of Sign in. The health is the device's verdict.
            if health == crate::agent_accounts::Health::SignedOut {
                row.signed_in = false;
            }
            row.health = Some(health.as_str().to_string());
            row.unmonitored = !monitored.contains(&row.id);
        }
        // The top-level fields mirror the ACTIVE profile, health included.
        if let Some((health, signed_in)) = account
            .profiles
            .iter()
            .find(|row| row.active)
            .and_then(|row| Some((row.health.clone()?, row.signed_in)))
        {
            account.health = Some(health);
            account.signed_in = signed_in;
        }
    }
}

/// EXP-1533/1626 — `profile` of `agent` holds a valid PERSISTED token
/// (claude only): its runs spend it ([`crate::launcher::long_lived_env`]),
/// so it is usable whatever its browser login says.
fn holds_valid_token(data_dir: &Path, agent: CodingAgent, profile: &str) -> bool {
    agent == CodingAgent::Claude
        && crate::agent_profiles::profile_dir(data_dir, agent, profile)
            .and_then(|dir| crate::claude_token::valid(&dir))
            .is_some()
}

/// One login's row inside the wire map, when the payload carries profiles at
/// all (a single-login machine has none, by design).
fn profile_row<'a>(
    accounts: &'a mut AgentAccounts,
    agent: &str,
    profile: &str,
) -> Option<&'a mut crate::agent_accounts::AgentProfileEntry> {
    accounts
        .get_mut(agent)?
        .profiles
        .iter_mut()
        .find(|row| row.id == profile)
}

/// Fold a probe's identity into the wire map: the ACTIVE login owns the
/// top-level fields (a client that reads only them names the login a default
/// run lands on), and every login owns its own `profiles` row.
///
/// EXP-808: the fields are copied one by one on purpose. A wholesale insert
/// replaced the whole account — and with it the `profiles` array the pass had
/// just built.
fn apply_account(
    accounts: &mut AgentAccounts,
    agent: &str,
    target: &UsageTarget,
    account: AgentAccount,
) {
    if target.active {
        match accounts.get_mut(agent) {
            Some(existing) => {
                existing.signed_in = account.signed_in;
                existing.email = account.email.clone();
                existing.plan = account.plan.clone();
                existing.checked_at = account.checked_at.clone();
            }
            None => {
                accounts.insert(agent.to_string(), account.clone());
            }
        }
    }
    if let Some(row) = profile_row(accounts, agent, &target.profile) {
        row.signed_in = account.signed_in;
        row.email = account.email;
        row.plan = account.plan;
        row.checked_at = account.checked_at;
    }
}

/// [`apply_account`] for a CACHED identity: it fills what the doctor's
/// presence-only check could not name (codex's email/plan) and never
/// overwrites an answer that already names somebody.
fn enrich_account(
    accounts: &mut AgentAccounts,
    agent: &str,
    target: &UsageTarget,
    account: AgentAccount,
) {
    if target.active {
        match accounts.get_mut(agent) {
            Some(existing) => {
                if existing.email.is_none() && existing.plan.is_none() && account.signed_in {
                    existing.signed_in = true;
                    existing.email = account.email.clone();
                    existing.plan = account.plan.clone();
                    existing.checked_at = account.checked_at.clone();
                }
            }
            None => {
                accounts.insert(agent.to_string(), account.clone());
            }
        }
    }
    if let Some(row) = profile_row(accounts, agent, &target.profile) {
        if row.email.is_none() && row.plan.is_none() && account.signed_in {
            row.signed_in = true;
            row.email = account.email;
            row.plan = account.plan;
            row.checked_at = account.checked_at;
        }
    }
}

/// One agent's fetch result, before the cache folds it in.
struct AgentProbe {
    outcome: PollOutcome,
    windows: Option<Vec<UsageWindow>>,
    account: Option<crate::agent_accounts::AgentAccount>,
    /// EXP-1626: the usage endpoint answered 429 — the floor (seconds) its
    /// `retry-after` asked for, at least [`usage_cache::RATE_LIMITED_FLOOR_SECS`].
    /// Held even when the token probe answered in its place.
    rate_limited_secs: Option<u64>,
    /// EXP-1626: the endpoint does not serve this login (an inference-only
    /// credential, never sent; or a 429) — a profile that also holds a
    /// long-lived token reads its windows through the CLI probe instead.
    endpoint_declined: bool,
}

impl AgentProbe {
    /// The defaults every literal spreads: no 429, the endpoint not declined.
    /// (Its own three fields are always spelled out at the literal.)
    const NONE: AgentProbe = AgentProbe {
        outcome: PollOutcome::Failed,
        windows: None,
        account: None,
        rate_limited_secs: None,
        endpoint_declined: false,
    };
}

/// EXP-754/EXP-881 — the windows a live session on `profile` published, when
/// they are still CURRENT.
///
/// "Current" is a question about the FRAME, not about attachment. A frame
/// answers when
/// * it is younger than the cadence that applies — the endpoint's own
///   ([`usage_cache::LIVE_ENDPOINT_POLL_SECS`]) while a session is attached
///   (a live run republishes every turn, so a recent frame is worth a fetch),
///   the machine-wide TTL ([`usage_cache::SHARED_TTL_SECS`]) once nobody is
///   attached — and
/// * no window it carries has RESET since ([`any_reset_passed`]): past its
///   `resets_at` the percentage is a lie about the new window, and reporting
///   it would show a full bar on an account that just came back.
///
/// EXP-881: an ATTACHED session no longer pins its numbers current forever.
/// An idle run publishes nothing, so `sessions > 0` only WIDENS the window a
/// frame is trusted for; it never resurrects an old one.
///
/// `None` means "nobody is telling us" — the caller falls back to the poll
/// policy and its spawn. codex pushes `account/rateLimits/updated` down the
/// app-server connection and claude prints a `rate_limit_event` per turn
/// (EXP-819).
fn live_probe(
    agent: CodingAgent,
    profile: &str,
    entry: &AgentCacheEntry,
    now: u64,
) -> Option<AgentProbe> {
    let source = live_source(agent)?;
    // EXP-909: per LOGIN — a run on another account says nothing about this
    // one's numbers.
    let live = live::snapshot(agent, profile)?;
    if live.windows.is_empty() {
        return None;
    }
    let frame_at = live.updated_at_secs?;
    let currency = if live.sessions > 0 {
        usage_cache::LIVE_ENDPOINT_POLL_SECS
    } else {
        usage_cache::SHARED_TTL_SECS
    };
    if now.saturating_sub(frame_at) >= currency {
        return None;
    }
    if any_reset_passed(&live.windows, now) {
        return None;
    }
    let windows = match source {
        LiveSource::Whole => live.windows,
        LiveSource::Partial => {
            // The frame covers only some keys, so it is laid OVER the last
            // report. A report read AFTER the frame already contains the
            // frame's turn: overlaying it then would drag those keys
            // backwards, so the frame simply stops answering.
            if entry
                .endpoint_fetched_at_secs
                .is_some_and(|read_at| read_at >= frame_at)
            {
                return None;
            }
            let reported = entry
                .usage
                .as_ref()
                .map(|usage| usage.windows.as_slice())
                .unwrap_or_default();
            merge_live_windows(reported, &live.windows)
        }
    };
    let outcome = if usage_cache::windows_hash(&windows) == entry.last_windows_hash {
        PollOutcome::Unchanged
    } else {
        PollOutcome::Changed
    };
    Some(AgentProbe {
        outcome,
        windows: Some(windows),
        // A rate-limit frame names no identity; the cached one stays.
        account: None,
        ..AgentProbe::NONE
    })
}

/// EXP-881 — has any of these windows RESET since it was measured?
///
/// A percentage belongs to the window it was read in; once that window's
/// `resets_at` is behind us the number says nothing about the fresh one (and
/// a stuck 100 % is exactly what the user is waiting to see fall). A window
/// with no `resets_at`, or one whose stamp does not parse, never kills the
/// frame — an unreadable stamp is not evidence of a reset.
///
/// EXP-964: the predicate itself lives in [`usage_cache`], because the CACHED
/// report needs the same question answered the same way.
fn any_reset_passed(windows: &[UsageWindow], now: u64) -> bool {
    usage_cache::any_reset_passed(windows, now)
}

/// What a live publisher's frame covers, relative to the agent's poll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LiveSource {
    /// The same windows the poll would fetch (codex: both come off the
    /// app-server), so the frame REPLACES the report.
    Whole,
    /// A subset of the poll's report (claude: the session and weekly windows,
    /// never the endpoint's model-scoped weekly or credits), laid over it by
    /// key.
    Partial,
}

/// The agents with a live publisher.
fn live_source(agent: CodingAgent) -> Option<LiveSource> {
    match agent {
        CodingAgent::Codex => Some(LiveSource::Whole),
        CodingAgent::Claude => Some(LiveSource::Partial),
    }
}

/// EXP-819 — whether [`probe_agent`] can NAME the login. Only codex's can
/// (`account/read` beside the windows); claude's usage GET names nobody —
/// its identity is the doctor's credential read — so a live session of its
/// own owes the identity no probe: it would spend a request to
/// learn the same `None`.
fn probe_names_account(agent: CodingAgent) -> bool {
    matches!(agent, CodingAgent::Codex)
}

/// EXP-852 — one claude keep-alive attempt for ONE login, under the CLI's own
/// locks ([`claude_oauth::refresh_if_expiring`]). Returns the access token the
/// usage GET should use, when there is one.
fn claude_keep_alive_step(
    config_dir: Option<&Path>,
    entry: &mut AgentCacheEntry,
    now: u64,
) -> Option<String> {
    claude_keep_alive_step_at(claude_oauth::CLAUDE_TOKEN_URL, config_dir, entry, now)
}

/// [`claude_keep_alive_step`] against ONE token endpoint — the seam the tests
/// point at a local server, since [`claude_oauth::CLAUDE_TOKEN_URL`] is a
/// const.
fn claude_keep_alive_step_at(
    endpoint: &str,
    config_dir: Option<&Path>,
    entry: &mut AgentCacheEntry,
    now: u64,
) -> Option<String> {
    // The grants this login already knows are dead: cloned because the
    // request borrows them while `entry` is written below.
    let dead = entry.dead_refresh_tokens.clone();
    let outcome = claude_oauth::refresh_if_expiring(RefreshRequest {
        config_dir,
        token_endpoint: endpoint,
        now,
        margin_secs: usage_cache::CLAUDE_REFRESH_MARGIN_SECS,
        dead_refresh_tokens: &dead,
        lock_options: crate::lockfile::LockOptions::oauth_refresh(),
    });
    // A fixed word, never a token: every arm below logs through this.
    let label = outcome.label();
    match outcome {
        RefreshOutcome::Refreshed {
            access_token,
            expires_at_ms,
            wrote,
        } => {
            usage_cache::note_refresh_ok(entry, expires_at_ms, now);
            entry.relogin_required = false;
            match wrote {
                // The keychain refused cleanly and the rotated pair went to
                // `<root>/.credentials.json` instead. Nothing is lost, but the
                // login's store MOVED — worth a line at the next incident.
                WriteOutcome::SavedToFallbackFile => log::warn!(
                    "claude keep-alive: {label} ({wrote:?}) — the credential store refused, so the rotated token went to the fallback file"
                ),
                // A `claude logout` landed during the POST. The grant is
                // spent and the pair is kept for this one probe, but the
                // store stays signed out: the next beat finds it missing and
                // backs off an hour.
                WriteOutcome::StoreGone => log::warn!(
                    "claude keep-alive: {label} ({wrote:?}): the credential store vanished mid-refresh; the logout stands"
                ),
                _ => log::info!("claude keep-alive: {label} ({wrote:?})"),
            }
            Some(access_token)
        }
        RefreshOutcome::NotNeeded {
            access_token,
            expires_at_ms,
        } => {
            usage_cache::note_credential_expiry(entry, expires_at_ms);
            // EXP-1532: the store holds a grant nobody has seen die — a
            // fresh login landed in this profile since.
            entry.relogin_required = false;
            // A document with no (or a non-numeric) `expiresAt` cannot be
            // scheduled off its expiry, and `refresh_if_expiring` never POSTs
            // on a guess: without the hour backoff the `None` gate would
            // re-read the keychain on every beat to learn the same nothing.
            if expires_at_ms.is_none() {
                usage_cache::note_refresh_failed(
                    entry,
                    now,
                    usage_cache::REFRESH_UNSUPPORTED_BACKOFF_SECS,
                );
            }
            log::debug!("claude keep-alive: {label}");
            Some(access_token)
        }
        // A store with no refresh token will not grow one without a relogin:
        // an hour, not ten minutes, or every beat re-reads the keychain.
        RefreshOutcome::NoRefreshToken => {
            usage_cache::note_refresh_failed(
                entry,
                now,
                usage_cache::REFRESH_UNSUPPORTED_BACKOFF_SECS,
            );
            log::debug!("claude keep-alive: {label}");
            None
        }
        RefreshOutcome::InvalidGrant { dead_marker } => {
            usage_cache::note_dead_refresh_token(entry, dead_marker);
            entry.health = Some(
                crate::agent_accounts::Health::NeedsRelogin
                    .as_str()
                    .to_string(),
            );
            // The dead marker alone would still cost a store read every beat
            // (the precheck has to see the token to recognise it), so the
            // same long backoff applies.
            //
            // EXP-1532: and it STAYS `needs_relogin` through a usage GET that
            // still succeeds on the live ACCESS token. Letting that flip it
            // back to `ok` (the EXP-849 rule) was #FEED-175: a login whose
            // grant was spent read healthy for hours while every new run
            // died "Not logged in" — and the start pick kept choosing it.
            entry.relogin_required = true;
            usage_cache::note_refresh_failed(
                entry,
                now,
                usage_cache::REFRESH_UNSUPPORTED_BACKOFF_SECS,
            );
            log::warn!("claude keep-alive: {label} — this login needs a re-login");
            None
        }
        // A sibling process or the CLI itself is refreshing right now. Nothing
        // was spent, and the holder's token lands in the store shortly — but
        // "nothing is owed" is not "ask again in 30 s": the precheck that
        // reaches this arm READS the credential store, which on macOS is a
        // keychain hit per beat for as long as the holder takes. A minute is
        // long enough that a whole POST + write fits inside it and short
        // enough that the gate re-opens the moment the lock clears. Silent on
        // purpose — it is the normal outcome on a machine running both the IDE
        // and the daemon.
        RefreshOutcome::Contended => {
            usage_cache::note_refresh_failed(
                entry,
                now,
                usage_cache::CONTENDED_REFRESH_BACKOFF_SECS,
            );
            None
        }
        // EXP-849's rule: a flaky network is not a broken account, so health
        // is untouched and only the backoff moves.
        RefreshOutcome::Failed(reason) => {
            usage_cache::note_refresh_failed(entry, now, usage_cache::REFRESH_FAILED_BACKOFF_SECS);
            log::warn!("claude keep-alive: {label} ({reason})");
            None
        }
        // A keychain ACL modal nobody will answer: stop asking for an hour,
        // exactly as a refused usage read does.
        RefreshOutcome::Denied => {
            entry.credential_denied_until_secs =
                Some(now + usage_cache::CREDENTIAL_DENIED_BACKOFF_SECS);
            log::warn!("claude keep-alive: {label} — the credential store refused");
            None
        }
    }
}

/// Probe ONE login's usage. EXP-808: `config_dir` is the account profile's
/// config dir — claude reads the credential kept beside it, codex answers
/// with that `CODEX_HOME` in its app-server's env.
///
/// EXP-852: `fresh_access_token` is the token claude's keep-alive just
/// rotated for THIS login, when it ran on this beat — either on its schedule
/// or, EXP-881, because the cached token had already expired and a usage read
/// on a dead token would have looked like a broken account.
// One call site per match arm, and every argument is a fact the CALLER
// already holds (the plan's target, the pass's cache entry, the keep-alive's
// answers): bundling them into a struct would move the same fields one line
// up and hide which of them each agent arm actually reads.
#[allow(clippy::too_many_arguments)]
fn probe_agent(
    agent: CodingAgent,
    settings: &Settings,
    version: Option<&str>,
    config_dir: Option<&Path>,
    entry: &mut AgentCacheEntry,
    now: u64,
    keep_alive: bool,
    fresh_access_token: Option<&str>,
) -> AgentProbe {
    match agent {
        CodingAgent::Claude => {
            let user_agent = claude_user_agent(version);
            // EXP-852: the keep-alive put this exact token in the store a
            // moment ago and handed us a copy. Reading it back out is a
            // wasted keychain shell-out (and, on macOS, a second chance for
            // an ACL prompt) for a value we are already holding.
            if let Some(token) = fresh_access_token {
                return fetch_and_parse(token, &user_agent);
            }
            match read_claude_credential_in(config_dir) {
                CredentialRead::Denied => {
                    // The keychain refused (or nobody answered its prompt):
                    // stop asking for an hour.
                    entry.credential_denied_until_secs =
                        Some(now + usage_cache::CREDENTIAL_DENIED_BACKOFF_SECS);
                    AgentProbe {
                        outcome: PollOutcome::Failed,
                        windows: None,
                        account: None,
                        ..AgentProbe::NONE
                    }
                }
                CredentialRead::Missing => AgentProbe {
                    outcome: PollOutcome::Failed,
                    windows: None,
                    account: None,
                    ..AgentProbe::NONE
                },
                CredentialRead::Found(credential) => {
                    // EXP-852: stamp what this read saw on EVERY read, the
                    // keep-alive's setting notwithstanding — the field is the
                    // refresh cadence's input, so flipping the setting on
                    // must not owe a blind store read first.
                    usage_cache::note_credential_expiry(entry, credential.expires_at_ms);
                    // EXP-1626: an inference-only credential is never sent to
                    // the usage endpoint (it 429s, it never answers) — the
                    // numbers are the CLI probe's, when the profile holds a
                    // long-lived token, and the live frames' otherwise. Not a
                    // 401: the login itself is fine.
                    if credential.inference_only {
                        return AgentProbe {
                            outcome: PollOutcome::Failed,
                            windows: None,
                            account: None,
                            endpoint_declined: true,
                            ..AgentProbe::NONE
                        };
                    }
                    if credential.expired(now as i64 * 1000) {
                        // EXP-881: the rotation ran on this beat whatever the
                        // keep-alive setting said, so this is the arm where it
                        // could not happen — a sibling process holds the
                        // machine-wide claim, the store carries no refresh
                        // token, or the grant is dead. There are no numbers
                        // this pass; the old ones stay, dimmed, until a later
                        // beat rotates it or the user's own CLI does.
                        return AgentProbe {
                            outcome: PollOutcome::Failed,
                            windows: None,
                            account: None,
                            ..AgentProbe::NONE
                        };
                    }
                    fetch_and_parse(&credential.access_token, &user_agent)
                }
            }
        }
        CodingAgent::Codex => {
            let program = settings.resolved_path_for(agent);
            // EXP-808: the profile's `CODEX_HOME`, so the app-server answers
            // for THAT login's account and its windows.
            let env: Vec<(String, String)> = config_dir
                .zip(crate::agent_profiles::config_env_var(agent))
                .map(|(dir, var)| (var.to_string(), dir.to_string_lossy().into_owned()))
                .into_iter()
                .collect();
            match crate::codex_app_server::probe_in(
                &program,
                &terminal::pty::login_path(),
                &env,
                crate::codex_app_server::PROBE_TIMEOUT,
                keep_alive,
            ) {
                Ok(probe) => {
                    // EXP-849: the app-server answered, so the keep-alive (if
                    // this was one) happened — start its next cadence. A
                    // refusal leaves the stamp alone, so the next due poll
                    // tries again instead of waiting out six hours.
                    if keep_alive {
                        entry.refreshed_at_secs = Some(now);
                    }
                    let stamp = iso_from_unix_secs(now as i64).unwrap_or_else(now_iso);
                    let account = probe
                        .account
                        .as_ref()
                        .and_then(|value| parse_codex_account(value, &stamp));
                    let windows = probe.rate_limits.as_ref().map(parse_codex_rate_limits);
                    AgentProbe {
                        outcome: match &windows {
                            Some(_) => PollOutcome::Changed,
                            None => PollOutcome::Failed,
                        },
                        windows,
                        account,
                        ..AgentProbe::NONE
                    }
                }
                Err(_) => AgentProbe {
                    outcome: PollOutcome::Failed,
                    windows: None,
                    account: None,
                    ..AgentProbe::NONE
                },
            }
        }
    }
}

/// EXP-1607 — a token-only claude login's windows, read by ONE minimal run
/// of the CLI itself ([`crate::claude_token::probe_usage`]) in a config home
/// of its own under the data dir. A failure (no token, a spawn error, no
/// frame) dims the old numbers like any failed read; it never touches
/// health, which a valid token pins to ok ([`apply_health`]).
fn token_probe(data_dir: &Path, settings: &Settings, config_dir: Option<&Path>) -> AgentProbe {
    let windows = config_dir
        .and_then(crate::claude_token::valid)
        .and_then(|token| {
            crate::claude_token::probe_usage(
                &settings.resolved_path_for(CodingAgent::Claude),
                &terminal::pty::login_path(),
                &token,
                &data_dir.join(TOKEN_PROBE_DIR),
            )
        });
    AgentProbe {
        outcome: if windows.is_some() { PollOutcome::Changed } else { PollOutcome::Failed },
        windows,
        account: None,
        ..AgentProbe::NONE
    }
}

/// EXP-1626 — the browser login cannot serve this login's usage: the
/// endpoint declined it (an inference-only credential, a 429) or refused it
/// (401/403: the browser login is dead). A profile that holds a persisted
/// token then reads its windows through the token's probe.
fn browser_cannot_serve(probe: &AgentProbe) -> bool {
    probe.endpoint_declined || probe.outcome == PollOutcome::Unauthorized
}

/// The token probe's own config home (`CLAUDE_CONFIG_DIR`), inside the
/// data dir: never a profile's, so the probe cannot touch a stored login.
pub const TOKEN_PROBE_DIR: &str = "claude-usage-probe";

/// EXP-1626 — how long a 429 holds the endpoint: its `retry-after` when it
/// names one, never under [`usage_cache::RATE_LIMITED_FLOOR_SECS`] and never
/// past [`MAX_RETRY_AFTER_SECS`].
fn rate_limit_floor(retry_after_secs: Option<u64>) -> u64 {
    retry_after_secs
        .unwrap_or(0)
        .clamp(usage_cache::RATE_LIMITED_FLOOR_SECS, MAX_RETRY_AFTER_SECS)
}

fn fetch_and_parse(access_token: &str, user_agent: &str) -> AgentProbe {
    match fetch_oauth_usage(access_token, user_agent) {
        UsageFetch::Ok(body) => match parse_claude_usage(&body) {
            Some(windows) => AgentProbe {
                outcome: PollOutcome::Changed,
                windows: Some(windows),
                account: None,
                ..AgentProbe::NONE
            },
            None => AgentProbe {
                outcome: PollOutcome::Failed,
                windows: None,
                account: None,
                ..AgentProbe::NONE
            },
        },
        UsageFetch::Unauthorized => AgentProbe {
            outcome: PollOutcome::Unauthorized,
            windows: None,
            account: None,
            ..AgentProbe::NONE
        },
        UsageFetch::RateLimited { retry_after_secs } => AgentProbe {
            outcome: PollOutcome::RateLimited,
            windows: None,
            account: None,
            rate_limited_secs: Some(rate_limit_floor(retry_after_secs)),
            endpoint_declined: true,
        },
        UsageFetch::Failed => AgentProbe {
            outcome: PollOutcome::Failed,
            windows: None,
            account: None,
            ..AgentProbe::NONE
        },
    }
}

#[cfg(test)]
mod tests;
