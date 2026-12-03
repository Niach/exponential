//! #EXP-2312: a Codex profile that runs on a custom Responses backend (a
//! gateway route, llama-server, Ollama, LM Studio) instead of OpenAI.
//!
//! The profile's own `config.toml` is the one source of truth: whoever sets a
//! profile up (the gateway account, the local-model doctor, a person) writes
//! `model_provider = "<id>"` plus `[model_providers.<id>]` there, and Codex
//! reads it as usual. Exponential only needs to know two things about it:
//!
//! - it needs no ChatGPT login (`requires_openai_auth = false`), so
//!   `codex login status` saying "Not logged in" must not refuse the launch;
//! - its `base_url` is where the Responses proxy
//!   ([`crate::engine::responses_proxy`]) forwards, because such backends
//!   drop Codex's `namespace` tools (#EXP-2317).
//!
//! Provider-neutral on purpose: nothing here names a vendor.

use std::path::Path;

/// Codex's built-in providers that talk to OpenAI (or AWS) and need their own
/// sign-in: never proxied, never "signed in by config".
const HOSTED_BUILT_INS: [&str; 3] = ["openai", "amazon-bedrock", "amazon-bedrock-runtime"];

/// Codex's built-in local providers (`--oss`): their base URL comes from
/// `CODEX_OSS_BASE_URL` / `CODEX_OSS_PORT`, else these ports.
const LOCAL_BUILT_INS: [(&str, u16); 2] = [("ollama", 11434), ("lmstudio", 1234)];

/// The provider a profile's config selects, when it is not OpenAI's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomProvider {
    /// The `model_providers` key (`model_provider = "<id>"`).
    pub id: String,
    /// Its Responses base URL (`…/v1`).
    pub base_url: String,
    /// A Codex built-in (`ollama`, `lmstudio`): its URL can only be moved
    /// through `CODEX_OSS_BASE_URL`, not a `model_providers.<id>` override.
    pub built_in: bool,
    /// The entry still wants a ChatGPT / OpenAI login.
    pub requires_openai_auth: bool,
}

impl CustomProvider {
    /// Runs without any Codex sign-in.
    pub fn needs_no_login(&self) -> bool {
        !self.requires_openai_auth
    }

    /// The `--config` key that moves this provider's URL, or `None` for a
    /// built-in (moved by env instead) or an id `-c`'s dotted path cannot
    /// spell.
    pub fn base_url_override_key(&self) -> Option<String> {
        if self.built_in || !self.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return None;
        }
        Some(format!("model_providers.{}.base_url", self.id))
    }
}

/// The custom provider `<codex_home>/config.toml` selects, if any. `env` reads
/// the run's environment (`CODEX_OSS_BASE_URL`, `CODEX_OSS_PORT`).
pub fn custom_provider(codex_home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Option<CustomProvider> {
    let text = std::fs::read_to_string(codex_home.join("config.toml")).ok()?;
    custom_provider_in(&text, env)
}

/// [`custom_provider`] over the config text (split out for tests).
pub fn custom_provider_in(config: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<CustomProvider> {
    let config: toml::Value = toml::from_str(config).ok()?;
    // `profile = "x"` + `[profiles.x] model_provider` wins over the top level,
    // as in codex's own config resolution.
    let from_profile = config
        .get("profile")
        .and_then(toml::Value::as_str)
        .and_then(|name| config.get("profiles")?.get(name)?.get("model_provider")?.as_str());
    let id = from_profile.or_else(|| config.get("model_provider")?.as_str())?.trim();
    if id.is_empty() || HOSTED_BUILT_INS.contains(&id) {
        return None;
    }
    if let Some((_, port)) = LOCAL_BUILT_INS.iter().find(|(name, _)| *name == id) {
        let from_env = |key: &str| env(key).map(|value| value.trim().to_owned()).filter(|value| !value.is_empty());
        let port = from_env("CODEX_OSS_PORT").and_then(|value| value.parse::<u16>().ok()).unwrap_or(*port);
        let base_url = from_env("CODEX_OSS_BASE_URL").unwrap_or_else(|| format!("http://localhost:{port}/v1"));
        return Some(CustomProvider { id: id.to_owned(), base_url, built_in: true, requires_openai_auth: false });
    }
    let entry = config.get("model_providers")?.get(id)?;
    // Codex speaks only the Responses wire now (`chat` was removed); an
    // absent `wire_api` is its default, Responses.
    if entry.get("wire_api").and_then(toml::Value::as_str).is_some_and(|wire| wire != "responses") {
        return None;
    }
    let base_url = entry.get("base_url")?.as_str()?.trim().trim_end_matches('/').to_owned();
    if base_url.is_empty() {
        return None;
    }
    Some(CustomProvider {
        id: id.to_owned(),
        base_url,
        built_in: false,
        requires_openai_auth: entry.get("requires_openai_auth").and_then(toml::Value::as_bool).unwrap_or(false),
    })
}

/// Top-level keys that pick and size the model; carried with the provider.
const CARRIED_KEYS: [&str; 8] = [
    "model",
    "model_provider",
    "model_context_window",
    "model_auto_compact_token_limit",
    "model_reasoning_effort",
    "model_reasoning_summary",
    "model_verbosity",
    "model_supports_reasoning_summaries",
];

/// Provider fields that hold or fetch a credential: never carried.
const CREDENTIAL_FIELDS: [&str; 6] = ["experimental_bearer_token", "auth", "gateway_oauth", "aws", "http_headers", "env_http_headers"];

/// #EXP-2231 × #EXP-2312: what a SANDBOXED run's own `config.toml` gets of
/// a no-login custom-provider profile: the model pick and the selected
/// provider's entry, without any credential field (a teammate's session
/// never sees the owner's secrets) and without the rest of the owner's config
/// (projects, MCP servers). `None` = the profile is not such a profile.
pub fn sandbox_config(config: &str) -> Option<String> {
    let provider = custom_provider_in(config, &|_| None)?;
    if !provider.needs_no_login() {
        return None;
    }
    let parsed: toml::Value = toml::from_str(config).ok()?;
    let mut out = toml::map::Map::new();
    for key in CARRIED_KEYS {
        if let Some(value) = parsed.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    // The profile's own `[profiles.x]` pick, flattened to the top level.
    out.insert("model_provider".to_string(), toml::Value::String(provider.id.clone()));
    if let Some(model) = parsed
        .get("profile")
        .and_then(toml::Value::as_str)
        .and_then(|name| parsed.get("profiles")?.get(name)?.get("model"))
    {
        out.insert("model".to_string(), model.clone());
    }
    if !provider.built_in {
        let mut entry = parsed.get("model_providers")?.get(&provider.id)?.as_table()?.clone();
        for field in CREDENTIAL_FIELDS {
            entry.remove(field);
        }
        let mut providers = toml::map::Map::new();
        providers.insert(provider.id.clone(), toml::Value::Table(entry));
        out.insert("model_providers".to_string(), toml::Value::Table(providers));
    }
    toml::to_string(&toml::Value::Table(out)).ok()
}

/// Whether the proxy is switched off for a run (`EXP_RESPONSES_PROXY=off`):
/// a backend that speaks Codex's `namespace` tools natively needs none.
pub fn proxy_disabled(value: Option<&str>) -> bool {
    value.is_some_and(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn openai_and_no_provider_are_not_custom() {
        assert_eq!(custom_provider_in("model = \"gpt-6-luna\"\n", &none), None);
        assert_eq!(custom_provider_in("model_provider = \"openai\"\n", &none), None);
        assert_eq!(custom_provider_in("model_provider = \"amazon-bedrock\"\n", &none), None);
        assert_eq!(custom_provider_in("not toml [", &none), None);
    }

    #[test]
    fn a_configured_responses_provider_is_custom_and_needs_no_login() {
        let config = r#"
model = "qwen3-coder"
model_provider = "local"
[model_providers.local]
name = "llama-server"
base_url = "http://127.0.0.1:18080/v1/"
wire_api = "responses"
"#;
        let provider = custom_provider_in(config, &none).unwrap();
        assert_eq!(provider.id, "local");
        assert_eq!(provider.base_url, "http://127.0.0.1:18080/v1");
        assert!(provider.needs_no_login());
        assert_eq!(provider.base_url_override_key().as_deref(), Some("model_providers.local.base_url"));
    }

    #[test]
    fn the_active_profile_picks_the_provider() {
        let config = r#"
profile = "gw"
model_provider = "openai"
[profiles.gw]
model_provider = "gateway"
[model_providers.gateway]
base_url = "https://gateway.example/v1"
env_key = "GATEWAY_TOKEN"
"#;
        let provider = custom_provider_in(config, &none).unwrap();
        assert_eq!(provider.id, "gateway");
        assert!(!provider.built_in);
    }

    #[test]
    fn a_provider_that_wants_openai_auth_still_needs_a_login() {
        let config = "model_provider = \"azure\"\n[model_providers.azure]\nbase_url = \"https://x/v1\"\nrequires_openai_auth = true\n";
        assert!(!custom_provider_in(config, &none).unwrap().needs_no_login());
    }

    #[test]
    fn missing_entries_and_other_wires_are_ignored() {
        assert_eq!(custom_provider_in("model_provider = \"ghost\"\n", &none), None);
        let chat = "model_provider = \"x\"\n[model_providers.x]\nbase_url = \"http://h/v1\"\nwire_api = \"chat\"\n";
        assert_eq!(custom_provider_in(chat, &none), None);
    }

    #[test]
    fn built_in_local_providers_follow_codex_oss_env() {
        let ollama = custom_provider_in("model_provider = \"ollama\"\n", &none).unwrap();
        assert_eq!(ollama.base_url, "http://localhost:11434/v1");
        assert!(ollama.built_in);
        assert_eq!(ollama.base_url_override_key(), None);
        let env = |key: &str| (key == "CODEX_OSS_PORT").then(|| "9999".to_owned());
        assert_eq!(custom_provider_in("model_provider = \"lmstudio\"\n", &env).unwrap().base_url, "http://localhost:9999/v1");
        let env = |key: &str| (key == "CODEX_OSS_BASE_URL").then(|| "http://box:1/v1".to_owned());
        assert_eq!(custom_provider_in("model_provider = \"ollama\"\n", &env).unwrap().base_url, "http://box:1/v1");
    }

    #[test]
    fn odd_ids_get_no_dotted_override() {
        let config = "model_provider = \"my.box\"\n[model_providers.\"my.box\"]\nbase_url = \"http://h/v1\"\n";
        assert_eq!(custom_provider_in(config, &none).unwrap().base_url_override_key(), None);
    }

    #[test]
    fn a_sandbox_gets_the_pick_and_provider_without_credentials_or_the_rest() {
        let config = r#"
model = "qwen3-coder"
model_provider = "local"
model_context_window = 65536
approval_policy = "never"
[model_providers.local]
name = "llama-server"
base_url = "http://127.0.0.1:18080/v1"
experimental_bearer_token = "secret"
http_headers = { "X-Key" = "secret" }
[mcp_servers.private]
command = "owner-only"
[projects."/home/owner/repo"]
trust_level = "trusted"
"#;
        let carried = sandbox_config(config).unwrap();
        assert!(!carried.contains("secret"), "{carried}");
        assert!(!carried.contains("owner"), "{carried}");
        assert!(!carried.contains("approval_policy"), "{carried}");
        let provider = custom_provider_in(&carried, &none).unwrap();
        assert_eq!(provider.base_url, "http://127.0.0.1:18080/v1");
        let parsed: toml::Value = toml::from_str(&carried).unwrap();
        assert_eq!(parsed["model"].as_str(), Some("qwen3-coder"));
        assert_eq!(parsed["model_context_window"].as_integer(), Some(65536));
        assert_eq!(sandbox_config("model = \"gpt-6-luna\"\n"), None);
    }

    #[test]
    fn the_proxy_switch() {
        assert!(proxy_disabled(Some("off")));
        assert!(proxy_disabled(Some(" 0 ")));
        assert!(!proxy_disabled(Some("on")));
        assert!(!proxy_disabled(None));
    }
}
