//! #EXP-2751: the Exponential backend kind ([`runner_core::backends::Kind`]):
//! one signed-in Exponential account as one of the machine's backends.
//!
//! - **Config**: `{accountId, email, instanceUrl}`; the account signs in with
//!   `exponential login` (the machine's account store, shared with the
//!   desktop app), never through `backends.json`.
//! - **Identity and token store**: the root backend's are the machine's
//!   (nothing moves). Every other backend's worker runs on its own data dir,
//!   whose account store holds only its account: the host mirrors the
//!   machine's sign-in into it ([`mirror_account`], on every
//!   [`runner_core::backends::Kind::tick`]), so `exponential login` /
//!   `logout` reach the worker, and a token the worker's server refused is
//!   not copied back until the machine signs in anew.
//! - **Machine-wide**: the agent logins and the managed codex resolve to the
//!   machine's dir ([`runner_core::backends::machine_dir`]); the settings
//!   are seeded from the machine's on the backend's first start (its repos
//!   root, so the worktrees are the machine's).
//! - **The worker**: the daemon loop ([`crate::daemon::run_backend`]) on the
//!   backend's context.

use std::hash::{Hash as _, Hasher as _};
use std::path::Path;

use api::accounts::{Account, AuthStore};
use runner_core::backends::{Entry, Kind, Worker};

/// The kind's name.
pub const KIND: &str = "exponential";
/// The config's account id key.
pub const ACCOUNT_ID: &str = "accountId";
/// The settings a new backend starts from (the machine's copy).
const SEEDED: &[&str] = &["settings.json"];
/// The fingerprint of the machine sign-in last mirrored into a backend.
const MIRRORED: &str = "account-mirror";

pub struct ExponentialKind;

impl Kind for ExponentialKind {
    fn name(&self) -> &'static str {
        KIND
    }

    fn usage(&self) -> &'static str {
        "--account <email|account id>   an account signed in on this machine (`exponential login --instance <url>` first)"
    }

    fn configure(&self, data_dir: &Path, args: &[String]) -> Result<serde_json::Value, String> {
        let mut selector = None;
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--account" => selector = args.next().cloned(),
                other => match other.strip_prefix("--account=") {
                    Some(value) => selector = Some(value.to_string()),
                    None => return Err(format!("unknown flag `{other}` for an exponential backend")),
                },
            }
        }
        let selector = selector.filter(|value| !value.trim().is_empty()).ok_or("--account <email|account id> is required")?;
        let auth = AuthStore::load(data_dir.to_path_buf());
        let account = find_account(&auth.signed_in_accounts(), selector.trim()).ok_or_else(|| {
            format!("`{selector}` is not signed in on this machine: run `exponential login` for it first")
        })?;
        Ok(config_of(&account))
    }

    fn suggest_id(&self, config: &serde_json::Value) -> String {
        let email = config.get("email").and_then(serde_json::Value::as_str).unwrap_or("");
        email.split('@').next().filter(|local| !local.is_empty()).unwrap_or("exponential").to_string()
    }

    fn same(&self, a: &serde_json::Value, b: &serde_json::Value) -> bool {
        a.get(ACCOUNT_ID).is_some() && a.get(ACCOUNT_ID) == b.get(ACCOUNT_ID)
    }

    fn may_be_root(&self) -> bool {
        true
    }

    fn updates_runner(&self) -> bool {
        true
    }

    /// #AOS-1: a machine with no registry whose one account (or the one
    /// `EXP_ACCOUNT` names) is signed in serves it as the root backend: on
    /// the machine's data dir, so the device id, the machine key and the
    /// agent logins the local backend made stay this computer's.
    fn adopt(&self, data_dir: &Path) -> Option<Entry> {
        // A Local desktop's account (`local://`) is no Exponential account.
        let signed_in: Vec<Account> =
            AuthStore::load(data_dir.to_path_buf()).signed_in_accounts().into_iter().filter(|account| !account.is_local()).collect();
        let account = match std::env::var("EXP_ACCOUNT").ok().filter(|value| !value.is_empty()) {
            Some(selector) => find_account(&signed_in, &selector)?,
            None => match signed_in.as_slice() {
                [only] => only.clone(),
                _ => return None,
            },
        };
        let config = config_of(&account);
        Some(Entry {
            id: runner_core::backends::free_id(&self.suggest_id(&config), &[crate::local_kind::KIND]),
            kind: KIND.to_string(),
            config,
            agents: Default::default(),
            added_at: Some(chrono::Utc::now().to_rfc3339()),
            root: true,
            adopted: false,
        })
    }

    /// #AOS-1: the adopted root serves the signed-in account: its own signed
    /// out and another the one [`Kind::adopt`] would take, that one.
    fn follow(&self, entry: &Entry, data_dir: &Path) -> Option<Entry> {
        if !entry.root || !entry.adopted || entry.kind != KIND {
            return None;
        }
        let own = entry.config_str(ACCOUNT_ID)?;
        if AuthStore::load(data_dir.to_path_buf()).signed_in_accounts().iter().any(|account| account.id == own) {
            return None;
        }
        let adopted = self.adopt(data_dir)?;
        Some(Entry { config: adopted.config, ..entry.clone() })
    }

    fn describe(&self, entry: &Entry) -> String {
        let email = entry.config_str("email").unwrap_or("?");
        let instance = entry.config_str("instanceUrl").unwrap_or("?");
        format!("{email} on {instance}")
    }

    fn run(&self, worker: Worker) -> Result<u8, String> {
        let account_id = worker
            .entry
            .config_str(ACCOUNT_ID)
            .ok_or_else(|| format!("backend `{}` names no account", worker.entry.id))?
            .to_string();
        if !worker.entry.root {
            prepare(&worker.data_dir, &worker.dir, &account_id);
        }
        let auth = AuthStore::load(worker.dir.clone());
        let account = auth
            .signed_in_accounts()
            .into_iter()
            .find(|account| account.id == account_id)
            .ok_or_else(|| format!("backend `{}`: its account is not signed in (`exponential login`)", worker.entry.id))?;
        let ctx = crate::context::build(worker.dir.clone(), auth, account).map_err(|err| format!("{err:#}"))?;
        crate::daemon::run_backend(ctx, &worker).map_err(|err| format!("{err:#}"))
    }

    fn tick(&self, entry: &Entry, data_dir: &Path) {
        if entry.root {
            return;
        }
        if let Some(account_id) = entry.config_str(ACCOUNT_ID) {
            mirror_account(data_dir, &runner_core::backends::backend_dir(data_dir, &entry.id), account_id);
        }
    }
}

/// The account `selector` (an id or an email) names among `accounts`.
pub fn find_account(accounts: &[Account], selector: &str) -> Option<Account> {
    accounts
        .iter()
        .find(|account| account.id == selector || account.email.eq_ignore_ascii_case(selector))
        .cloned()
}

/// A backend's config for `account`.
pub fn config_of(account: &Account) -> serde_json::Value {
    serde_json::json!({
        ACCOUNT_ID: account.id,
        "email": account.email,
        "instanceUrl": account.instance_url,
    })
}

/// A backend's own data dir before its worker reads it: the machine's
/// settings seeded once, the account's sign-in mirrored.
pub fn prepare(machine_dir: &Path, dir: &Path, account_id: &str) {
    if let Err(err) = std::fs::create_dir_all(dir) {
        log::warn!("backend dir {}: {err}", dir.display());
        return;
    }
    let seeded = runner_core::backends::seed_files(machine_dir, dir, SEEDED);
    if !seeded.is_empty() {
        log::info!("backend dir {}: seeded {} from the machine's", dir.display(), seeded.join(", "));
    }
    mirror_account(machine_dir, dir, account_id);
}

/// Mirrors the machine's sign-in of `account_id` into the backend store in
/// `dir`, once per change of the machine's token: a sign-in or a sign-out
/// reaches the backend; a token the backend's worker dropped after its
/// server refused it is not copied back until the machine has another.
pub fn mirror_account(machine_dir: &Path, dir: &Path, account_id: &str) {
    let machine = AuthStore::load(machine_dir.to_path_buf());
    let Some(account) = machine.account(account_id) else {
        return;
    };
    let token = machine.token(account_id);
    let fingerprint = fingerprint(token.as_deref());
    let marker = dir.join(MIRRORED);
    if std::fs::read_to_string(&marker).ok().as_deref() == Some(fingerprint.as_str()) {
        return;
    }
    let backend = AuthStore::load(dir.to_path_buf());
    match backend.mirror(&account, token.as_deref()) {
        Ok(changed) => {
            if changed {
                log::info!(
                    "backend dir {}: {} {}",
                    dir.display(),
                    account.email,
                    if token.is_some() { "signed in" } else { "signed out" }
                );
            }
            if let Err(err) = std::fs::write(&marker, &fingerprint) {
                log::warn!("backend dir {}: {err}", dir.display());
            }
        }
        Err(err) => log::warn!("backend dir {}: mirroring {}: {err}", dir.display(), account.email),
    }
}

/// A token's fingerprint (never the token): equal tokens, equal prints.
fn fingerprint(token: Option<&str>) -> String {
    match token {
        None => "signed-out".to_string(),
        Some(token) => {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            token.hash(&mut hasher);
            format!("{:016x}", hasher.finish())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str, email: &str) -> Account {
        Account {
            id: id.to_string(),
            instance_url: "http://localhost:3000".to_string(),
            user_id: format!("u-{id}"),
            email: email.to_string(),
            name: None,
            is_admin: false,
            onboarding_completed_at: None,
        }
    }

    #[test]
    fn the_config_names_the_account_and_suggests_its_id() {
        let kind = ExponentialKind;
        let config = config_of(&account("localhost--u1", "Work@x.at"));
        assert_eq!(config[ACCOUNT_ID], "localhost--u1");
        assert_eq!(kind.suggest_id(&config), "Work");
        assert!(kind.same(&config, &config_of(&account("localhost--u1", "other@x.at"))));
        assert!(!kind.same(&config, &config_of(&account("localhost--u2", "Work@x.at"))));
        let accounts = [account("a", "a@x.at"), account("b", "b@x.at")];
        assert_eq!(find_account(&accounts, "B@x.at").map(|a| a.id), Some("b".to_string()));
        assert_eq!(find_account(&accounts, "a").map(|a| a.id), Some("a".to_string()));
        assert!(find_account(&accounts, "c@x.at").is_none());
    }

    #[test]
    fn the_fingerprint_hides_the_token_and_tells_changes() {
        let print = fingerprint(Some("secret-token"));
        assert!(!print.contains("secret"));
        assert_eq!(print, fingerprint(Some("secret-token")));
        assert_ne!(print, fingerprint(Some("other")));
        assert_eq!(fingerprint(None), "signed-out");
    }
}
