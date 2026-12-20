//! Who a login is signed in as, read off the CLI's own files or its own
//! answer: identity only, never a credential. Out of `coding`'s sign-in
//! (which re-exports it) for #AOS-1's link-in-place, which every host runs.

use std::path::Path;

use crate::agent::CodingAgent;

/// The credential file codex keeps in its home.
pub const CODEX_AUTH_FILE: &str = "auth.json";

/// Who a codex `auth.json` is signed in as: the `email` claim of its
/// `tokens.id_token` (a JWT payload, read WITHOUT verifying — identity only,
/// never trusted for anything else) and the ChatGPT plan beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodexIdentity {
    pub email: Option<String>,
    pub plan: Option<String>,
}

pub fn codex_identity(auth_json: &Path) -> CodexIdentity {
    let claims = std::fs::read_to_string(auth_json)
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|doc| doc["tokens"]["id_token"].as_str().map(str::to_string))
        .and_then(|jwt| jwt.split('.').nth(1).and_then(base64url_decode))
        .and_then(|payload| serde_json::from_slice::<serde_json::Value>(&payload).ok());
    let Some(claims) = claims else {
        return CodexIdentity::default();
    };
    let text = |value: &serde_json::Value| {
        value.as_str().map(str::trim).filter(|value| !value.is_empty()).map(str::to_string)
    };
    CodexIdentity {
        email: text(&claims["email"]),
        plan: text(&claims["https://api.openai.com/auth"]["chatgpt_plan_type"]),
    }
}

/// Unpadded (or padded) base64url → bytes; `None` on any other byte.
fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    for byte in input.trim_end_matches('=').bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Whether the CLI's own login on this computer is signed in, and as whom
/// ([`super::profiles::cli_home`]): claude's `auth status` with no
/// config-dir variable, codex's `auth.json` (else `login status`) in its
/// home. `None` = signed out or the CLI could not say; `Some(None)` = signed
/// in with no address (an API key).
pub fn cli_login(agent: CodingAgent, program: &str, path_env: &str) -> Option<Option<String>> {
    match agent {
        CodingAgent::Claude => crate::detect::probe_claude_auth_status_in(program, path_env, None)
            .filter(|status| status.logged_in)
            .map(|status| status.email.filter(|email| !email.trim().is_empty())),
        CodingAgent::Codex => {
            let home = super::profiles::cli_home(agent)?;
            match codex_identity(&home.join(CODEX_AUTH_FILE)).email {
                Some(email) => Some(Some(email)),
                None => (crate::detect::probe_codex_auth_in(program, path_env, None) == Some(true)).then_some(None),
            }
        }
    }
}

/// The address the CLI's own login is signed in as ([`cli_login`]).
pub fn cli_email(agent: CodingAgent, program: &str, path_env: &str) -> Option<String> {
    cli_login(agent, program, path_env).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_decodes_and_refuses_other_bytes() {
        assert_eq!(base64url_decode("aGk"), Some(b"hi".to_vec()));
        assert_eq!(base64url_decode("a*b"), None);
    }
}
