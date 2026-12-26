//! Signed-in account set + session-token lifecycle (masterplan-v3 §5.7,
//! §5.10) — the desktop analogue of iOS `AccountStore`/`AuthRepository`.
//!
//! Multi-account is first-class: an account is one (instance URL, user)
//! pair. Non-secret metadata persists in `{data_dir}/accounts.json`; the
//! session token lives in the [`TokenStore`] (0600 file store) and is
//! mirrored in memory so [`TokenProvider`] reads are lock-cheap and
//! **call-time** (§5.7: a re-login updates every in-flight loop's next
//! request).
//!
//! This module is also the **401→reauth signal surface** the sync engine
//! consumes: when any shape thread or tRPC call gets a hard
//! 401, the pipeline owner calls [`AuthStore::handle_unauthorized`], which
//! deletes the stored session token and emits
//! [`AuthEvent::Unauthorized`] — the app shell drains [`AuthStore::events`]
//! and routes that account to the login screen. Never an empty board, never
//! an anonymous retry.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use crate::error::ApiError;
use crate::login::{normalize_instance_url, AuthUser};
use crate::token_store::{SecretKind, TokenStore};
use crate::TokenProvider;

/// One signed-in (or signed-out-but-remembered) server account. Non-secret —
/// this struct is what `accounts.json` persists; the token never rides here.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    /// Stable id derived from (instance URL, user id) —
    /// [`account_id_for`]. Filesystem-safe: it names the per-account dirs
    /// (`accounts/{id}/sync-v2.sqlite`) and token files.
    pub id: String,
    /// Normalized instance base URL (`https://app.exponential.at`).
    pub instance_url: String,
    /// Better Auth user id (text, not UUID).
    pub user_id: String,
    pub email: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub is_admin: bool,
    /// ISO timestamp when onboarding finished; `None` gates the wizard.
    #[serde(default)]
    pub onboarding_completed_at: Option<String>,
    // EXP-589: the EXP-470 `gettingStartedDismissedAt` stamp is GONE (the
    // checklist hides itself once every entry is done, and the server column
    // is deleted). Removing the field is safe for existing accounts.json
    // files: this struct does NOT set `deny_unknown_fields`, so serde simply
    // ignores the leftover key on the next read and drops it on the next
    // write.
}

impl Account {
    /// #EXP-1727: a Local desktop of the IDE: no instance, no token; its
    /// calls go to the desktop's executor, nothing leaves the machine.
    pub fn is_local(&self) -> bool {
        self.instance_url.starts_with(LOCAL_SCHEME)
    }
}

/// The instance URL scheme a Local desktop's account carries.
pub const LOCAL_SCHEME: &str = "local://";

/// Derive the stable, filesystem-safe account id for (instance URL, user id).
/// E.g. `app.exponential.at-8Jk3…` — readable in `accounts/` and unique per
/// server+user (the same user on two instances is two accounts, like iOS).
pub fn account_id_for(instance_url: &str, user_id: &str) -> String {
    let base = normalize_instance_url(instance_url);
    let host = base
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let sanitize = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect()
    };
    format!("{}--{}", sanitize(host), sanitize(user_id))
}

/// Auth lifecycle events, drained by ONE app-shell foreground task
/// (flume is MPMC — each event goes to a single consumer; don't fan out).
#[derive(Clone, Debug, PartialEq)]
pub enum AuthEvent {
    /// A (re-)login completed; the SyncManager reconcile spawns this
    /// account's 16 shape threads (§5.10).
    SignedIn { account_id: String },
    /// User-initiated sign-out; threads stop, SQLite stays on disk.
    SignedOut { account_id: String },
    /// The session token was rejected (hard 401). The token is
    /// already deleted; the UI must route this account to the login screen.
    Unauthorized { account_id: String },
}

#[derive(Default, Serialize, Deserialize)]
struct AccountsFile {
    #[serde(default)]
    accounts: Vec<Account>,
}

struct State {
    accounts: Vec<Account>,
    /// In-memory token mirror — the call-time source for [`TokenProvider`].
    tokens: HashMap<String, String>,
}

/// How [`AuthStore::sign_in_first`] ended.
pub enum First {
    SignedIn(Arc<AuthStore>, Account),
    /// Somebody is signed in already: nothing changed.
    Taken,
    /// The caller no longer wants it: nothing changed.
    Stopped,
}

/// The account/session store. gpui-free; `Arc`-shared across the app shell,
/// the tRPC clients, and the sync manager's token providers.
pub struct AuthStore {
    state: RwLock<State>,
    token_store: TokenStore,
    accounts_path: PathBuf,
    events_tx: flume::Sender<AuthEvent>,
    events_rx: flume::Receiver<AuthEvent>,
    /// #EDE-226: every [`AuthStore::watch`]er hears each [`AuthStore::reload`].
    watchers: std::sync::Mutex<Vec<flume::Sender<AuthEvent>>>,
}

impl AuthStore {
    /// Production store: file-based secrets under `data_dir`
    /// ([`crate::default_data_dir`]).
    pub fn load(data_dir: PathBuf) -> Arc<Self> {
        let token_store = TokenStore::new(data_dir.clone());
        Self::load_with_token_store(data_dir, token_store)
    }

    /// Seam for tests / headless deployments (pass
    /// [`TokenStore::file_only`]).
    pub fn load_with_token_store(data_dir: PathBuf, token_store: TokenStore) -> Arc<Self> {
        let accounts_path = data_dir.join("accounts.json");
        let accounts = fs::read_to_string(&accounts_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<AccountsFile>(&raw).ok())
            .map(|f| f.accounts)
            .unwrap_or_default();

        // Hydrate tokens from the secret store. Unbounded on purpose: at app
        // start, waiting out a Keychain prompt beats booting to a spurious
        // login screen (the ~2s bound of §7.2 is for the launcher hot path).
        let mut tokens = HashMap::new();
        for account in &accounts {
            if let Some(token) = token_store.get(&account.id, SecretKind::SessionToken) {
                tokens.insert(account.id.clone(), token);
            }
            // EXP-792: an upgraded install drops the retired device-held MCP
            // credentials the first time it boots with this account.
            token_store.purge_retired_mcp(&account.id);
        }

        let (events_tx, events_rx) = flume::unbounded();
        Arc::new(Self {
            state: RwLock::new(State { accounts, tokens }),
            token_store,
            accounts_path,
            events_tx,
            events_rx,
            watchers: Default::default(),
        })
    }

    /// Snapshot of the remembered accounts.
    pub fn accounts(&self) -> Vec<Account> {
        self.state.read().unwrap().accounts.clone()
    }

    /// One account by id.
    pub fn account(&self, account_id: &str) -> Option<Account> {
        self.state
            .read()
            .unwrap()
            .accounts
            .iter()
            .find(|a| a.id == account_id)
            .cloned()
    }

    /// Accounts that currently hold a session token — the signed-in set the
    /// SyncManager reconciles against (§5.10).
    pub fn signed_in_accounts(&self) -> Vec<Account> {
        let state = self.state.read().unwrap();
        state
            .accounts
            .iter()
            .filter(|a| state.tokens.contains_key(&a.id))
            .cloned()
            .collect()
    }

    /// The current session token for an account (call-time read).
    pub fn token(&self, account_id: &str) -> Option<String> {
        self.state.read().unwrap().tokens.get(account_id).cloned()
    }

    /// The shared secret store (the coding launcher reads the personal
    /// key through this — see [`crate::users`]).
    pub fn token_store(&self) -> &TokenStore {
        &self.token_store
    }

    /// A [`TokenProvider`] bound to one account, reading the token **at call
    /// time** (§5.7).
    pub fn token_provider(self: &Arc<Self>, account_id: &str) -> Arc<dyn TokenProvider> {
        let store = Arc::clone(self);
        let id = account_id.to_string();
        Arc::new(move || store.token(&id))
    }

    /// The §5.7 plain-closure form the sync crate consumes
    /// (`token_provider: Arc<dyn Fn() -> Option<String> + Send + Sync>` —
    /// sync must not depend on `api`, §3.1 dependency direction).
    pub fn token_provider_fn(
        self: &Arc<Self>,
        account_id: &str,
    ) -> Arc<dyn Fn() -> Option<String> + Send + Sync> {
        let store = Arc::clone(self);
        let id = account_id.to_string();
        Arc::new(move || store.token(&id))
    }

    /// Plain-closure 401 reporter for the sync pipeline: the shape thread
    /// that hits a hard 401 calls this with its account id (§5.6b).
    pub fn unauthorized_handler_fn(self: &Arc<Self>) -> Arc<dyn Fn(&str) + Send + Sync> {
        let store = Arc::clone(self);
        Arc::new(move |account_id: &str| store.handle_unauthorized(account_id))
    }

    /// Record a completed sign-in (password or OAuth): upsert the account,
    /// persist metadata, store the token (file + memory), emit
    /// [`AuthEvent::SignedIn`]. Returns the account.
    pub fn sign_in(
        &self,
        instance_url: &str,
        token: &str,
        user: &AuthUser,
    ) -> Result<Account, ApiError> {
        let instance_url = normalize_instance_url(instance_url);
        let account = Account {
            id: account_id_for(&instance_url, &user.id),
            instance_url,
            user_id: user.id.clone(),
            email: user.email.clone(),
            name: user.name.clone(),
            is_admin: user.is_admin.unwrap_or(false),
            onboarding_completed_at: user.onboarding_completed_at.clone(),
        };

        self.token_store
            .set(&account.id, SecretKind::SessionToken, token)?;
        // EXP-792: same as the load path, for an account that was signed
        // out before the upgrade and comes back now.
        self.token_store.purge_retired_mcp(&account.id);

        {
            let mut state = self.state.write().unwrap();
            self.adopt_disk_locked(&mut state);
            state.tokens.insert(account.id.clone(), token.to_string());
            match state.accounts.iter_mut().find(|a| a.id == account.id) {
                Some(existing) => {
                    // Preserve the previously-known one-way flag so a login
                    // response that omits it doesn't re-trigger the wizard
                    // (iOS AuthRepository parity).
                    let onboarding = account
                        .onboarding_completed_at
                        .clone()
                        .or_else(|| existing.onboarding_completed_at.clone());
                    *existing = Account {
                        onboarding_completed_at: onboarding,
                        ..account.clone()
                    };
                }
                None => state.accounts.push(account.clone()),
            }
            self.persist_locked(&state);
        }

        let _ = self.events_tx.send(AuthEvent::SignedIn {
            account_id: account.id.clone(),
        });
        Ok(account)
    }

    /// [`Self::sign_in`] on a computer nobody is signed in on (a Local
    /// desktop's account is nobody): one that has an account keeps it. The
    /// sign-ins that go through here (the phone's, the tray's, the Agent
    /// page's; several processes) wait for each other, so only the first
    /// counts. `stopped` is asked last, inside.
    pub fn sign_in_first(
        data_dir: &std::path::Path,
        instance_url: &str,
        token: &str,
        user: &AuthUser,
        stopped: &dyn Fn() -> bool,
    ) -> Result<First, ApiError> {
        let lock = fs::File::create(data_dir.join("sign-in.lock"))
            .and_then(|file| file.lock().map(|()| file))
            .map_err(|err| ApiError::Io(err.to_string()))?;
        let store = Self::load(data_dir.to_path_buf());
        if store.signed_in_accounts().iter().any(|account| !account.is_local()) {
            return Ok(First::Taken);
        }
        if stopped() {
            return Ok(First::Stopped);
        }
        let account = store.sign_in(instance_url, token, user)?;
        drop(lock);
        Ok(First::SignedIn(store, account))
    }

    /// One-way LOCAL stamp mirroring the server's `onboarding.complete`
    /// (EXP-367): warm starts never re-fetch the session, so accounts.json is
    /// the only local source of the onboarding gate between logins — without
    /// this, finishing the wizard would re-show it on the next launch. Only
    /// ever sets a missing value (`sign_in` preserves a known `Some` the same
    /// way); no event — the wizard advances on its own state.
    pub fn set_onboarding_completed(&self, account_id: &str, completed_at: &str) {
        let mut state = self.state.write().unwrap();
        self.adopt_disk_locked(&mut state);
        if let Some(account) = state.accounts.iter_mut().find(|a| a.id == account_id) {
            if account.onboarding_completed_at.is_none() {
                account.onboarding_completed_at = Some(completed_at.to_string());
                self.persist_locked(&state);
            }
        }
    }

    /// EXP-1126: adopt the account's new email (and name) after a change —
    /// the identity header and the rail read accounts.json, and warm starts
    /// never re-fetch the session. Persists only; NO [`AuthEvent`] (a
    /// `SignedIn` would make the shell reconcile sync for nothing — the
    /// account, its id and its token are unchanged). `name: None` keeps the
    /// known name.
    pub fn update_identity(&self, account_id: &str, email: &str, name: Option<&str>) {
        let mut state = self.state.write().unwrap();
        self.adopt_disk_locked(&mut state);
        if let Some(account) = state.accounts.iter_mut().find(|a| a.id == account_id) {
            let name = name.map(str::to_string).or_else(|| account.name.clone());
            if account.email == email && account.name == name {
                return;
            }
            account.email = email.to_string();
            account.name = name;
            self.persist_locked(&state);
        }
    }

    /// #EXP-2751: this store's copy of `account` (a backend's own store,
    /// mirroring the machine's): the account as given, with `token` (`None`
    /// = signed out here). Emits the sign-in / sign-out a watcher of this
    /// store hears. Returns whether anything changed.
    pub fn mirror(&self, account: &Account, token: Option<&str>) -> Result<bool, ApiError> {
        let (changed_account, had_token) = {
            let mut state = self.state.write().unwrap();
            self.adopt_disk_locked(&mut state);
            let changed_account = state.accounts.iter().find(|a| a.id == account.id) != Some(account);
            if changed_account {
                state.accounts.retain(|a| a.id != account.id);
                state.accounts.push(account.clone());
                self.persist_locked(&state);
            }
            (changed_account, state.tokens.get(&account.id).cloned())
        };
        if had_token.as_deref() == token {
            return Ok(changed_account);
        }
        match token {
            Some(token) => {
                self.token_store.set(&account.id, SecretKind::SessionToken, token)?;
                self.state.write().unwrap().tokens.insert(account.id.clone(), token.to_string());
                let _ = self.events_tx.send(AuthEvent::SignedIn { account_id: account.id.clone() });
            }
            None => self.sign_out(&account.id),
        }
        Ok(true)
    }

    /// User-initiated sign-out (§5.10): drop the session token (memory +
    /// secret store), keep the account metadata AND its on-disk sync DB for
    /// offline resume, emit [`AuthEvent::SignedOut`]. Server-side revocation
    /// (`AuthClient::sign_out`) is the caller's best-effort extra.
    pub fn sign_out(&self, account_id: &str) {
        let had_token = {
            let mut state = self.state.write().unwrap();
            state.tokens.remove(account_id).is_some()
        };
        self.token_store.delete(account_id, SecretKind::SessionToken);
        if had_token {
            let _ = self.events_tx.send(AuthEvent::SignedOut {
                account_id: account_id.to_string(),
            });
        }
    }

    /// Full removal ("Delete local data" is separate and explicit, §5.10 —
    /// this removes the account entry + every secret, not the sync DB).
    pub fn remove_account(&self, account_id: &str) {
        let had_token = {
            let mut state = self.state.write().unwrap();
            self.adopt_disk_locked(&mut state);
            let had = state.tokens.remove(account_id).is_some();
            state.accounts.retain(|a| a.id != account_id);
            self.persist_locked(&state);
            had
        };
        self.token_store.delete_all(account_id);
        if had_token {
            let _ = self.events_tx.send(AuthEvent::SignedOut {
                account_id: account_id.to_string(),
            });
        }
    }

    /// The hard-401 path (§5.6b, §5.7): delete the stored
    /// session token, clear the in-memory mirror, emit
    /// [`AuthEvent::Unauthorized`] exactly once (16 shape threads may all
    /// 401 at the same instant; only the first caller finds a token to
    /// clear). The account metadata stays so login can prefill.
    pub fn handle_unauthorized(&self, account_id: &str) {
        let had_token = {
            let mut state = self.state.write().unwrap();
            state.tokens.remove(account_id).is_some()
        };
        if had_token {
            self.token_store.delete(account_id, SecretKind::SessionToken);
            let _ = self.events_tx.send(AuthEvent::Unauthorized {
                account_id: account_id.to_string(),
            });
        }
    }

    /// #EDE-223: adopts what another process wrote: `accounts.json` and the
    /// session tokens (a sign-in or sign-out in the app, the shell or the
    /// CLI, all on one data directory). Emits [`AuthEvent::SignedIn`] for an
    /// account that gained a token (or a new one), [`AuthEvent::SignedOut`]
    /// for one that lost it, and returns them. An `accounts.json` that does
    /// not parse (caught mid-write) is skipped, never read as no accounts.
    pub fn reload(&self) -> Vec<AuthEvent> {
        let accounts = match fs::read_to_string(&self.accounts_path) {
            Ok(raw) => match serde_json::from_str::<AccountsFile>(&raw) {
                Ok(file) => file.accounts,
                Err(_) => return Vec::new(),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(_) => return Vec::new(),
        };
        let tokens: HashMap<String, String> = accounts
            .iter()
            .filter_map(|a| {
                self.token_store
                    .get(&a.id, SecretKind::SessionToken)
                    .map(|t| (a.id.clone(), t))
            })
            .collect();
        let events = {
            let mut state = self.state.write().unwrap();
            if state.accounts == accounts && state.tokens == tokens {
                return Vec::new();
            }
            let mut events = Vec::new();
            for (id, token) in &tokens {
                if state.tokens.get(id) != Some(token) {
                    events.push(AuthEvent::SignedIn {
                        account_id: id.clone(),
                    });
                }
            }
            for id in state.tokens.keys() {
                if !tokens.contains_key(id) {
                    events.push(AuthEvent::SignedOut {
                        account_id: id.clone(),
                    });
                }
            }
            state.accounts = accounts;
            state.tokens = tokens;
            events
        };
        for event in &events {
            let _ = self.events_tx.send(event.clone());
        }
        let mut watchers = self.watchers.lock().unwrap_or_else(|p| p.into_inner());
        watchers.retain(|watcher| events.iter().all(|event| watcher.send(event.clone()).is_ok()));
        events
    }

    /// #EDE-223: follows `accounts.json` and the tokens while the process
    /// runs ([`Self::reload`] every `every`): what changed arrives on the
    /// returned stream, its own (the [`Self::events`] stream is drained by
    /// one consumer). The thread ends with the store or the receiver.
    pub fn watch(self: &Arc<Self>, every: std::time::Duration) -> flume::Receiver<AuthEvent> {
        let (tx, rx) = flume::unbounded();
        let dropped = tx.clone();
        self.watchers.lock().unwrap_or_else(|p| p.into_inner()).push(tx);
        let store = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("accounts-watch".into())
            .spawn(move || loop {
                std::thread::sleep(every);
                if dropped.is_disconnected() {
                    return;
                }
                let Some(store) = store.upgrade() else { return };
                store.reload();
            });
        if let Err(e) = spawned {
            log::warn!("accounts watch: {e}");
        }
        rx
    }

    /// The event stream. Drain from ONE foreground task (flume is MPMC:
    /// cloned receivers steal, they don't broadcast).
    pub fn events(&self) -> flume::Receiver<AuthEvent> {
        self.events_rx.clone()
    }

    /// #EDE-226: a deliberate sign-out of the whole login (eDE's Settings →
    /// Account): the account's entry, its secrets and its directory (the
    /// sync store, the install's identity, its keys, the chat store) go.
    /// `false`: it is signed in again meanwhile, nothing was touched.
    pub fn forget_account(&self, account_id: &str, data_dir: &std::path::Path) -> bool {
        self.reload();
        if self.token(account_id).is_some() {
            return false;
        }
        self.remove_account(account_id);
        // An id names one directory below `accounts`, never a path out of it.
        let plain = !account_id.is_empty() && !account_id.starts_with('.') && !account_id.contains(['/', '\\']);
        if plain {
            let dir = data_dir.join("accounts").join(account_id);
            if let Err(e) = fs::remove_dir_all(&dir) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    log::warn!("sign-out: {}: {e}", dir.display());
                }
            }
        }
        true
    }

    /// #EDE-226: several processes share `accounts.json`: a write starts from
    /// what is on disk, so it never puts back what another process removed
    /// and never drops what it added. Unreadable = this process's own.
    fn adopt_disk_locked(&self, state: &mut State) {
        let disk = fs::read_to_string(&self.accounts_path).ok().and_then(|raw| serde_json::from_str::<AccountsFile>(&raw).ok());
        if let Some(file) = disk {
            state.accounts = file.accounts;
        }
    }

    fn persist_locked(&self, state: &State) {
        if let Some(dir) = self.accounts_path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let file = AccountsFile {
            accounts: state.accounts.clone(),
        };
        if let Ok(json) = serde_json::to_string_pretty(&file) {
            // In one step (#EDE-226): the other processes follow this file.
            if let Err(e) = crate::token_store::write_private(&self.accounts_path, json.as_bytes()) {
                log::warn!("accounts.json: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let mut path = std::env::temp_dir();
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            path.push(format!("exp-auth-test-{tag}-{}-{nanos}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn test_store(dir: &TempDir) -> Arc<AuthStore> {
        AuthStore::load_with_token_store(dir.0.clone(), TokenStore::file_only(dir.0.clone()))
    }

    fn user() -> AuthUser {
        AuthUser {
            id: "user-1".to_string(),
            email: "danny@example.com".to_string(),
            name: Some("Danny".to_string()),
            is_admin: Some(false),
            onboarding_completed_at: Some("2026-01-01T00:00:00.000Z".to_string()),
        }
    }

    /// #ARC-44: only the first sign-in of a computer counts and a stopped one
    /// leaves nothing.
    #[test]
    fn only_the_first_sign_in_counts() {
        let dir = TempDir::new("first");
        let go = || false;
        let first = |user: &AuthUser, stopped: &dyn Fn() -> bool| {
            AuthStore::sign_in_first(&dir.0, "https://one.example", "token-1", user, stopped).unwrap()
        };
        assert!(matches!(first(&user(), &|| true), First::Stopped));
        assert!(AuthStore::load(dir.0.clone()).signed_in_accounts().is_empty());
        assert!(matches!(first(&user(), &go), First::SignedIn(..)));
        let other = AuthUser { id: "user-2".into(), email: "other@example.com".into(), ..user() };
        assert!(matches!(first(&other, &go), First::Taken));
        let accounts = AuthStore::load(dir.0.clone()).signed_in_accounts();
        assert_eq!(accounts.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["danny@example.com"]);
    }

    /// #EXP-2751: a backend's own store mirrors the machine's sign-in and
    /// sign-out of its account; an unchanged mirror changes nothing.
    #[test]
    fn a_backend_store_mirrors_the_machines_sign_in_and_sign_out() {
        let (machine_dir, backend_dir) = (TempDir::new("mirror-machine"), TempDir::new("mirror-backend"));
        let machine = test_store(&machine_dir);
        let account = machine.sign_in("app.exponential.at", "tok-A", &user()).unwrap();
        let backend = test_store(&backend_dir);
        let events = backend.events();
        assert!(backend.mirror(&account, machine.token(&account.id).as_deref()).unwrap());
        assert_eq!(events.try_recv().ok(), Some(AuthEvent::SignedIn { account_id: account.id.clone() }));
        assert_eq!(backend.token(&account.id).as_deref(), Some("tok-A"));
        assert!(!backend.mirror(&account, Some("tok-A")).unwrap(), "unchanged");
        // What another process of the backend loads.
        let reloaded = test_store(&backend_dir);
        assert_eq!(reloaded.signed_in_accounts(), vec![account.clone()]);
        assert!(backend.mirror(&account, None).unwrap());
        assert!(backend.signed_in_accounts().is_empty());
        assert_eq!(test_store(&backend_dir).accounts(), vec![account]);
    }

    /// #EDE-223: a sign-in and a sign-out in another process (its own
    /// store on the same data directory) reach a store that loaded before.
    #[test]
    fn another_process_s_sign_in_and_sign_out_reach_a_loaded_store() {
        let dir = TempDir::new("reload");
        let shell = test_store(&dir);
        assert!(shell.reload().is_empty(), "nothing on disk, nothing changed");
        let app = test_store(&dir);
        let account = app.sign_in("app.exponential.at", "tok-A", &user()).unwrap();
        assert!(shell.signed_in_accounts().is_empty(), "read once at load");
        assert_eq!(shell.reload(), vec![AuthEvent::SignedIn { account_id: account.id.clone() }]);
        assert_eq!(shell.signed_in_accounts(), vec![account.clone()]);
        assert_eq!(shell.token(&account.id).as_deref(), Some("tok-A"));
        assert!(shell.reload().is_empty(), "unchanged: no event");
        app.sign_out(&account.id);
        assert_eq!(shell.reload(), vec![AuthEvent::SignedOut { account_id: account.id.clone() }]);
        assert!(shell.signed_in_accounts().is_empty());
        // Caught mid-write: skipped, never read as no accounts.
        app.sign_in("app.exponential.at", "tok-B", &user()).unwrap();
        shell.reload();
        fs::write(dir.0.join("accounts.json"), "{\"accounts\": [").unwrap();
        assert!(shell.reload().is_empty());
        assert_eq!(shell.signed_in_accounts().len(), 1);
    }

    /// #EDE-226: a write never undoes another process's: the shell removed
    /// the account, the app (loaded before) stamps it; and the other way
    /// round a sign-in keeps the account another process added.
    #[test]
    fn a_write_starts_from_what_another_process_wrote() {
        let dir = TempDir::new("disk");
        let shell = test_store(&dir);
        let account = shell.sign_in("app.exponential.at", "tok-A", &AuthUser { onboarding_completed_at: None, ..user() }).unwrap();
        let app = test_store(&dir);
        shell.remove_account(&account.id);
        app.set_onboarding_completed(&account.id, "2026-11-25T00:00:00.000Z");
        app.update_identity(&account.id, "other@example.com", None);
        assert!(test_store(&dir).accounts().is_empty(), "the removed account stays removed");

        let first = shell.sign_in("app.exponential.at", "tok-B", &user()).unwrap();
        let second = app.sign_in("app.exponential.at", "tok-C", &AuthUser { id: "user-2".into(), ..user() }).unwrap();
        let ids: Vec<String> = test_store(&dir).accounts().into_iter().map(|a| a.id).collect();
        assert_eq!(ids, vec![first.id, second.id]);
    }

    /// #EDE-226: the sign-out of the whole login leaves nothing of the
    /// account behind, and never touches one that signed in again.
    #[test]
    fn forgetting_an_account_removes_its_entry_its_secrets_and_its_directory() {
        let dir = TempDir::new("forget");
        let store = test_store(&dir);
        let account = store.sign_in("app.exponential.at", "tok-A", &user()).unwrap();
        let home = dir.0.join("accounts").join(&account.id);
        fs::write(home.join("seal-keys"), "k").unwrap();
        assert!(!store.forget_account(&account.id, &dir.0), "signed in: kept");
        assert!(home.join("seal-keys").exists());
        store.sign_out(&account.id);
        assert!(store.forget_account(&account.id, &dir.0));
        assert!(!home.exists());
        assert!(test_store(&dir).accounts().is_empty());
        assert!(store.forget_account("..", &dir.0) && dir.0.exists(), "never a path out of accounts/");
    }

    #[test]
    fn the_watch_delivers_another_process_s_sign_in() {
        let dir = TempDir::new("watch");
        let shell = test_store(&dir);
        let changes = shell.watch(Duration::from_millis(20));
        let account = test_store(&dir).sign_in("app.exponential.at", "tok-A", &user()).unwrap();
        assert_eq!(changes.recv_timeout(Duration::from_secs(5)).unwrap(), AuthEvent::SignedIn { account_id: account.id });
    }

    #[test]
    fn account_id_is_stable_and_filesystem_safe() {
        let id = account_id_for("https://app.exponential.at/", "u_8Jk3");
        assert_eq!(id, "app.exponential.at--u-8Jk3");
        // Scheme/trailing-slash variants collapse to the same id.
        assert_eq!(id, account_id_for("app.exponential.at", "u_8Jk3"));
        // Separators can never smuggle a path segment into accounts/{id}/.
        let hostile = account_id_for("http://localhost:5173", "../../etc");
        assert!(!hostile.contains('/'));
        assert_eq!(hostile, "localhost-5173--..-..-etc");
    }

    /// EXP-792: the retired device-held MCP credentials go the first time
    /// the account is activated after the upgrade, at load (every host's
    /// startup) and at sign-in, not only when the account is removed.
    #[test]
    fn activating_an_account_purges_the_retired_mcp_credentials() {
        let dir = TempDir::new("mcp-purge");
        let seed = |id: &str| {
            let mcp = dir.0.join("accounts").join(id).join("mcp");
            fs::create_dir_all(mcp.join("x")).unwrap();
            fs::write(mcp.join("x").join("oauth"), r#"{"access":"t"}"#).unwrap();
            mcp
        };
        let store = test_store(&dir);
        let account = store
            .sign_in("app.exponential.at", "tok-A", &user())
            .unwrap();

        // Load: every remembered account, its live token untouched.
        let mcp = seed(&account.id);
        drop(store);
        let store = test_store(&dir);
        assert!(!mcp.exists());
        assert_eq!(store.token(&account.id).as_deref(), Some("tok-A"));

        // Sign-in: the same purge.
        let mcp = seed(&account.id);
        store
            .sign_in("app.exponential.at", "tok-B", &user())
            .unwrap();
        assert!(!mcp.exists());
        assert_eq!(store.token(&account.id).as_deref(), Some("tok-B"));
    }

    #[test]
    fn sign_in_persists_and_token_provider_reads_call_time() {
        let dir = TempDir::new("signin");
        let store = test_store(&dir);
        let account = store
            .sign_in("app.exponential.at", "tok-A", &user())
            .unwrap();

        assert_eq!(store.token(&account.id).as_deref(), Some("tok-A"));
        assert_eq!(store.signed_in_accounts().len(), 1);

        let provider = store.token_provider_fn(&account.id);
        assert_eq!(provider().as_deref(), Some("tok-A"));

        // Re-login rotates the token; the SAME provider sees it (call-time).
        store
            .sign_in("app.exponential.at", "tok-B", &user())
            .unwrap();
        assert_eq!(provider().as_deref(), Some("tok-B"));

        // Events: two sign-ins.
        let events = store.events();
        assert_eq!(
            events.recv_timeout(Duration::from_secs(1)).unwrap(),
            AuthEvent::SignedIn {
                account_id: account.id.clone()
            }
        );
        assert_eq!(
            events.recv_timeout(Duration::from_secs(1)).unwrap(),
            AuthEvent::SignedIn {
                account_id: account.id.clone()
            }
        );
    }

    #[test]
    fn update_identity_persists_without_an_event() {
        let dir = TempDir::new("identity");
        let store = test_store(&dir);
        let account = store
            .sign_in("app.exponential.at", "tok-A", &user())
            .unwrap();
        let events = store.events();
        // Drain the sign-in event.
        events.recv_timeout(Duration::from_secs(1)).unwrap();

        store.update_identity(&account.id, "new@example.com", None);
        let updated = store.account(&account.id).unwrap();
        assert_eq!(updated.email, "new@example.com");
        assert_eq!(updated.name.as_deref(), Some("Danny"));
        assert_eq!(updated.id, account.id);
        assert!(events.try_recv().is_err(), "update_identity must not emit");

        // Persisted: a restart reads the new address.
        drop(store);
        let reloaded = test_store(&dir);
        let reread = reloaded.account(&account.id).unwrap();
        assert_eq!(reread.email, "new@example.com");
        assert_eq!(reloaded.token(&account.id).as_deref(), Some("tok-A"));

        // Unknown ids are a no-op.
        reloaded.update_identity("nobody", "x@example.com", Some("X"));
        assert_eq!(reloaded.accounts().len(), 1);
    }

    #[test]
    fn relogin_preserves_one_way_flags_and_local_stamps_set_once() {
        let dir = TempDir::new("flags");
        let store = test_store(&dir);
        let account = store
            .sign_in("app.exponential.at", "tok-A", &user())
            .unwrap();
        let read = |store: &AuthStore| {
            store
                .signed_in_accounts()
                .into_iter()
                .find(|a| a.id == account.id)
                .unwrap()
        };

        // A re-login whose session response omits the one-way flag must not
        // resurrect the wizard.
        let bare = AuthUser {
            onboarding_completed_at: None,
            ..user()
        };
        store.sign_in("app.exponential.at", "tok-B", &bare).unwrap();
        assert_eq!(
            read(&store).onboarding_completed_at.as_deref(),
            Some("2026-01-01T00:00:00.000Z")
        );
    }

    #[test]
    fn restart_rehydrates_accounts_and_tokens() {
        let dir = TempDir::new("restart");
        let account_id = {
            let store = test_store(&dir);
            store
                .sign_in("app.exponential.at", "tok-A", &user())
                .unwrap()
                .id
        };
        // Fresh store over the same dir = app restart.
        let store = test_store(&dir);
        assert_eq!(store.accounts().len(), 1);
        assert_eq!(store.token(&account_id).as_deref(), Some("tok-A"));
        assert_eq!(
            store.account(&account_id).unwrap().email,
            "danny@example.com"
        );
    }

    #[test]
    fn handle_unauthorized_clears_token_and_emits_once() {
        // Dead token → token gone + ONE Unauthorized event,
        // even when all 16 shape threads report simultaneously.
        let dir = TempDir::new("unauth");
        let store = test_store(&dir);
        let account = store
            .sign_in("app.exponential.at", "tok-A", &user())
            .unwrap();
        let events = store.events();
        let _ = events.recv_timeout(Duration::from_secs(1)).unwrap(); // SignedIn

        let handler = store.unauthorized_handler_fn();
        for _ in 0..15 {
            handler(&account.id);
        }

        assert_eq!(store.token(&account.id), None);
        assert_eq!(store.signed_in_accounts().len(), 0);
        // Token also gone from the secret store (not just memory).
        assert_eq!(
            store
                .token_store()
                .get(&account.id, SecretKind::SessionToken),
            None
        );
        // Exactly one event.
        assert_eq!(
            events.recv_timeout(Duration::from_secs(1)).unwrap(),
            AuthEvent::Unauthorized {
                account_id: account.id.clone()
            }
        );
        assert!(events.try_recv().is_err());
        // Account metadata survives for login prefill.
        assert!(store.account(&account.id).is_some());
    }

    #[test]
    fn sign_out_keeps_account_remove_deletes_it() {
        let dir = TempDir::new("signout");
        let store = test_store(&dir);
        let account = store
            .sign_in("app.exponential.at", "tok-A", &user())
            .unwrap();

        store.sign_out(&account.id);
        assert_eq!(store.token(&account.id), None);
        assert!(store.account(&account.id).is_some());

        store.remove_account(&account.id);
        assert!(store.account(&account.id).is_none());

        // Removal persisted.
        let reloaded = test_store(&dir);
        assert!(reloaded.accounts().is_empty());
    }
}
