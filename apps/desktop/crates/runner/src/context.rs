//! Shared command context: data dir, accounts, the tRPC client and coding
//! settings — the CLI's slice of what the desktop's `AuthContext` +
//! `CodingHub` globals hold.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{anyhow, bail, Context as _};
use api::accounts::{Account, AuthStore};
use api::token_store::TokenStore;
use api::trpc::TrpcClient;
use coding::Settings;

pub struct Ctx {
    pub data_dir: PathBuf,
    pub auth: Arc<AuthStore>,
    pub account: Account,
    pub trpc: Arc<TrpcClient>,
    pub token_store: Arc<TokenStore>,
    pub settings: Settings,
    /// #EXP-2750: the account as this host's backend (presence, the work
    /// source, the sinks its pickup and runs write through).
    pub backend: Arc<backend_exponential::ExponentialBackend>,
}

impl Ctx {
    /// The CLI's persistent per-machine device id (`{data_dir}/cli-device-id`,
    /// resolved once per process). Deliberately DISTINCT from the desktop
    /// app's `device-id`: the relay evicts same-id reconnects
    /// (CLOSE_REPLACED), so a desktop and a daemon on one machine must be
    /// two devices.
    pub fn device_id(&self) -> String {
        api::device_identity::cli_device_id(&self.data_dir)
    }

    /// The backend's sink for the pickup and the runs.
    pub fn work(&self) -> Arc<dyn runner_core::WorkSink> {
        self.backend.work()
    }
}

pub fn data_dir() -> PathBuf {
    api::default_data_dir()
}

/// Load the signed-in context or fail with a "run `exponential login`" hint.
/// Several accounts may exist (shared data dir with the desktop app); the
/// account is, in order:
/// 1. `EXP_ACCOUNT` (account id or email);
/// 2. #EXP-2751: in a backend's worker, that backend's account;
/// 3. the only signed-in account;
/// 4. #EXP-2751: the machine's root backend's (`exponential backends`), so
///    several signed-in accounts are no longer an error once the machine
///    runs them as backends;
/// 5. else the ambiguity is an error listing the candidates.
pub fn load() -> anyhow::Result<Ctx> {
    let data_dir = data_dir();
    let auth = AuthStore::load(data_dir.clone());
    let signed_in = auth.signed_in_accounts();
    if signed_in.is_empty() {
        bail!("Not signed in. Run `exponential login` first.");
    }
    let account = pick_account(&signed_in, &data_dir)?;
    build(data_dir, auth, account)
}

/// [`load`]'s pick among the `signed_in` accounts.
fn pick_account(signed_in: &[Account], data_dir: &std::path::Path) -> anyhow::Result<Account> {
    let find = |selector: &str| {
        signed_in.iter().find(|account| account.id == selector || account.email == selector).cloned()
    };
    if let Some(selector) = std::env::var("EXP_ACCOUNT").ok().filter(|value| !value.is_empty()) {
        return find(&selector).ok_or_else(|| anyhow!("EXP_ACCOUNT `{selector}` does not match a signed-in account"));
    }
    if let Some(scope) = runner_core::backends::current() {
        let registry = runner_core::backends::Registry::load(&scope.machine_dir).map_err(|err| anyhow!(err))?;
        let account_id = registry
            .as_ref()
            .and_then(|registry| registry.get(&scope.id))
            .and_then(|entry| entry.config_str(crate::exponential_kind::ACCOUNT_ID).map(str::to_string));
        if let Some(account_id) = account_id {
            return find(&account_id)
                .ok_or_else(|| anyhow!("backend `{}`: its account is not signed in (`exponential login`)", scope.id));
        }
    }
    if signed_in.len() == 1 {
        return Ok(signed_in[0].clone());
    }
    let root = runner_core::backends::Registry::load(data_dir)
        .ok()
        .flatten()
        .and_then(|registry| registry.primary().cloned())
        .filter(|entry| entry.kind == crate::exponential_kind::KIND);
    if let Some(account) = root.and_then(|entry| find(entry.config_str(crate::exponential_kind::ACCOUNT_ID)?)) {
        return Ok(account);
    }
    let list = signed_in
        .iter()
        .map(|account| format!("  {} ({})", account.email, account.instance_url))
        .collect::<Vec<_>>()
        .join("\n");
    bail!(
        "Several accounts are signed in — set EXP_ACCOUNT=<email> to pick one, or run them all with `exponential backends add exponential --account <email>`:\n{list}"
    );
}

/// The context of `account` (signed in on `auth`, the store under `data_dir`).
pub fn build(data_dir: PathBuf, auth: Arc<AuthStore>, account: Account) -> anyhow::Result<Ctx> {
    let trpc = Arc::new(TrpcClient::new(
        &account.instance_url,
        auth.token_provider(&account.id),
    ));
    let settings = Settings::load(&Settings::default_path(&data_dir));
    let token_store = Arc::new(TokenStore::new(data_dir.clone()));
    let backend = backend_exponential::ExponentialBackend::new(
        account.clone(),
        Arc::clone(&auth),
        Arc::clone(&trpc),
        Arc::clone(&token_store),
    );
    Ok(Ctx {
        data_dir,
        auth,
        account,
        trpc,
        token_store,
        settings,
        backend,
    })
}

/// The hidden `expu_` personal key for this account — minted on demand
/// (`Device: <hostname>`), stored in the file token store. The launcher
/// needs it for the agent MCP wiring; the activity redactor gets it as an
/// exact-match secret.
pub fn ensure_personal_key(ctx: &Ctx) -> anyhow::Result<String> {
    api::users::ensure_personal_key(&ctx.trpc, &ctx.token_store, &ctx.account.id)
        .context("mint the personal API key")
}

/// An MCP tool's refusal reads as its own sentence ("Session is not live"),
/// never `HTTP 400: …`; the 426/401 variants stay typed so `main` still
/// recognises the upgrade gate.
pub fn tool_error(err: api::ApiError) -> anyhow::Error {
    match err {
        api::ApiError::Http { .. } | api::ApiError::Transport { .. } => {
            anyhow::anyhow!(err.user_message())
        }
        other => other.into(),
    }
}
