//! EXP-1533 — a claude profile's LONG-LIVED login: the token `claude
//! setup-token` mints (one year, `user:inference` scope), kept beside the
//! profile's own config and handed to every run as `CLAUDE_CODE_OAUTH_TOKEN`
//! (#FEED-175: no refresh grant, so nothing can rotate it away). #EXP-2806:
//! the stored token, out of `coding::claude_token` (which keeps the minting
//! and the usage probe), so every host's runs spend it.
//!
//! The token is a secret: it is written 0600 ([`crate::atomic_file`]),
//! never logged, never `Debug`ged, and never leaves the machine.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The file inside the profile's config dir. Dot-named like the CLI's own
/// `.credentials.json`, and ours alone: the CLI never reads it.
pub const TOKEN_FILE: &str = ".exp-setup-token.json";

/// The env var the CLI takes a setup token from (it wins over any stored
/// credential, so a profile's browser login cannot shadow it).
pub const TOKEN_ENV: &str = "CLAUDE_CODE_OAUTH_TOKEN";

/// How long `claude setup-token` says its token lives (the CLI's own
/// constant, `31536000` seconds), used when the screen names no duration.
pub const TOKEN_LIFETIME_SECS: i64 = 365 * 24 * 60 * 60;

/// The token prefix the CLI mints (`sk-ant-oat01-…`): the scraper's anchor.
pub const TOKEN_PREFIX: &str = "sk-ant-oat";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupToken {
    pub token: String,
    /// ISO instant the token was minted.
    pub created_at: String,
    /// ISO instant it stops working.
    pub expires_at: String,
}

impl std::fmt::Debug for SetupToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SetupToken")
            .field("token", &"<redacted>")
            .field("created_at", &self.created_at)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

impl SetupToken {
    /// A token minted at `now` that lives `lifetime_secs`.
    pub fn minted(token: String, now: chrono::DateTime<chrono::Utc>, lifetime_secs: i64) -> Self {
        let expires = now + chrono::Duration::seconds(lifetime_secs.max(0));
        Self {
            token,
            created_at: now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            expires_at: expires.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        }
    }

    /// Whether the token still works at `now` (an unreadable expiry counts as
    /// expired: a token we cannot date is not one we promise).
    pub fn valid_at(&self, now: chrono::DateTime<chrono::Utc>) -> bool {
        chrono::DateTime::parse_from_rfc3339(&self.expires_at)
            .map(|expires| expires.with_timezone(&chrono::Utc) > now)
            .unwrap_or(false)
    }
}

/// The token stored in `profile_dir`, if any (expired or not).
pub fn read(profile_dir: &Path) -> Option<SetupToken> {
    let raw = std::fs::read_to_string(profile_dir.join(TOKEN_FILE)).ok()?;
    let token: SetupToken = serde_json::from_str(&raw).ok()?;
    token.token.starts_with(TOKEN_PREFIX).then_some(token)
}

/// The token stored in `profile_dir` when it still works now.
pub fn valid(profile_dir: &Path) -> Option<SetupToken> {
    read(profile_dir).filter(|token| token.valid_at(chrono::Utc::now()))
}

/// Store `token` in `profile_dir` (0600, one rename).
pub fn write(profile_dir: &Path, token: &SetupToken) -> std::io::Result<()> {
    let json = serde_json::to_string_pretty(token).map_err(std::io::Error::other)?;
    crate::atomic_file::write_atomic(&profile_dir.join(TOKEN_FILE), &json)
}

/// Forget the token (a sign-out). A missing file is already forgotten.
pub fn remove(profile_dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(profile_dir.join(TOKEN_FILE)) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// The spawn env pair a run in `profile_dir` gets: the token when it still
/// works, nothing otherwise (the run then uses the profile's browser login).
pub fn env(profile_dir: &Path) -> Option<(String, String)> {
    valid(profile_dir).map(|token| (TOKEN_ENV.to_string(), token.token))
}
