//! The Local desktops of this machine (elocal's `desktops.json`, the
//! machine's one index shared with the IDE, #EDE-65) and the login's one
//! Exponential account (the IDE's `accounts.json` and token store, shared).
//! #EXP-2782: no switcher: no team is ever current; a Local desktop the
//! person opens is a view, the login stays connected.
//!
//! #EDE-238: ONE STORE per login. The shell syncs nothing: the login's
//! holder (`exponential-app`) syncs the account into its store
//! (`<app data>/accounts/<id>/sync-v2.sqlite`) and the shell reads that file
//! READ-ONLY ([`sync::store::ShapeStore::open_read_only`]): the teams, the
//! tray's inbox and Needs you, the team chat's rows, a connected team's app
//! records. A watch on the file stands in for the sync's deltas
//! ([`Workspaces::deltas`]). The shell holds no account connection; what it
//! writes goes over tRPC when the person acts (a send, a mark read, a
//! queued app record).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::Value;
use sync::store::ShapeStore;
use sync::ShapeDelta;
use uicore_model::LocalDesktop;

pub struct Workspaces {
    pub desktops: elocal::Desktops,
    pub auth: Arc<api::AuthStore>,
    /// #EDE-238: the holder's data directory (its account stores).
    holder_dir: PathBuf,
    /// The holder's stores, opened read-only on first use.
    stores: Mutex<HashMap<String, Arc<ShapeStore>>>,
    /// The shell's own queue of a connected team's app record writes
    /// (`outbox.sqlite` per account in its data directory).
    outboxes: Mutex<HashMap<String, Arc<ShapeStore>>>,
    data_dir: PathBuf,
    /// #EDE-223: what the watch on `accounts.json` saw change.
    changes: flume::Receiver<api::AuthEvent>,
    demo: bool,
}

/// #EDE-238: the holder's store of an account (`api::account_db_path`'s
/// file, without its clean-up of older files: they are the holder's).
pub fn holder_store_path(holder_dir: &Path, account_id: &str) -> PathBuf {
    holder_dir.join("accounts").join(account_id).join("sync-v2.sqlite")
}

/// The store file's and its WAL's size and time (a commit moves one).
fn store_stamp(path: &Path) -> Vec<Option<(u64, std::time::SystemTime)>> {
    let wal = path.with_file_name("sync-v2.sqlite-wal");
    [path.to_path_buf(), wal].iter().map(|p| std::fs::metadata(p).ok().and_then(|m| Some((m.len(), m.modified().ok()?)))).collect()
}

/// The shapes the shell reads per account (#EDE-238: off the holder's
/// store; a change of the file counts as a change of each): the login's teams;
/// #VAPP-273: the members (the viewer's role), the apps (the team's
/// published packages) and their records, for a connected desktop;
/// #EDE-65: what the tray's inbox and Needs you read (`inbox::SHAPES`),
/// and the viewer's read marks (the rail's unread count, the IDE's rule).
pub(crate) const SHAPES: &[&str] = &[
    "teams",
    "team_members",
    "apps",
    "app_records",
    "notifications",
    "issues",
    "boards",
    "sessions",
    // #EXP-1730: no `conversations`: messages name their session and
    // sessions carry their digest.
    "session_issues",
    "agents",
    // #EDE-65 lane I: the agent chat's conversations (the IDE syncs the
    // same shape) and the people its transcript names.
    "messages",
    "users",
    "session_reads",
    // #EDE-134: the team's prompts (the chat's `/` and + menus).
    "prompts",
];

impl Workspaces {
    /// Opens the machine's Local desktops index (the IDE's, #EDE-65; the
    /// goldens keep theirs under `config_dir`) and the shared accounts.
    pub fn open(config_dir: &Path, demo: bool) -> Result<Self, String> {
        let root = if demo { config_dir.to_path_buf() } else { elocal::machine_root() };
        let desktops = elocal::Desktops::open(root).map_err(|e| format!("desktops.json: {e}"))?;
        let auth = api::AuthStore::load(api::default_data_dir());
        let data_dir = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local").join("share"))
            .join("exponential-desktop");
        if !demo {
            forget_switcher_pick(config_dir);
        }
        Ok(Self::with(desktops, auth, api::default_data_dir(), data_dir, demo))
    }

    /// [`Self::open`] over given parts (the tests: a temporary data directory).
    fn with(desktops: elocal::Desktops, auth: Arc<api::AuthStore>, holder_dir: PathBuf, data_dir: PathBuf, demo: bool) -> Self {
        // #EDE-223: a sign-in or sign-out in another process (the app, the
        // CLI) shows up while the shell runs; the demo has no accounts.
        let changes = if demo { flume::unbounded().1 } else { auth.watch(std::time::Duration::from_secs(2)) };
        Self { desktops, auth, holder_dir, stores: Mutex::default(), outboxes: Mutex::default(), data_dir, changes, demo }
    }

    /// #EDE-223: the accounts that signed in or out in another process.
    pub fn account_changes(&self) -> flume::Receiver<api::AuthEvent> {
        self.changes.clone()
    }

    /// #EDE-226: the login's one account ([`crate::session_account`]), as a
    /// list: everything the shell shows and syncs goes through it.
    pub fn session_accounts(&self) -> Vec<api::accounts::Account> {
        crate::session_account::session_account(self.auth.signed_in_accounts(), None).into_iter().collect()
    }

    pub fn session_account(&self) -> Option<api::accounts::Account> {
        self.session_accounts().pop()
    }

    /// #EDE-226: a signed-out account's own store goes with its entry.
    pub fn wipe_when_forgotten(&self, account_id: &str) {
        crate::session_account::wipe_when_forgotten(self.auth.clone(), self.data_dir.clone(), account_id.to_string());
    }

    /// #EDE-223: a signed-out account's store closes (the holder's file
    /// is the holder's).
    pub fn stop_account(&self, account_id: &str) {
        self.stores.lock().unwrap_or_else(|p| p.into_inner()).remove(account_id);
        self.outboxes.lock().unwrap_or_else(|p| p.into_inner()).remove(account_id);
    }

    /// #EXP-2782: the Local desktop the shell starts on: none with the
    /// login signed in (the login, every team), else the index's current.
    /// The demo (the goldens): its first desktop.
    pub fn start_open(&self) -> Option<String> {
        if self.demo {
            return demo_desktops().into_iter().next().map(|d| d.id);
        }
        if self.session_account().is_some() {
            return None;
        }
        self.desktops.current().map(str::to_string)
    }

    /// #EDE-238: the change stream of the accounts' stores: the holder's
    /// file watched once a second (its size and time, the WAL's too); a
    /// change is a full change of every shape the shell reads.
    pub fn deltas(&self) -> flume::Receiver<ShapeDelta> {
        let (tx, rx) = flume::unbounded();
        if self.demo {
            return rx;
        }
        let (auth, holder_dir) = (self.auth.clone(), self.holder_dir.clone());
        let spawned = std::thread::Builder::new().name("ede-shell-store-watch".into()).spawn(move || {
            let mut seen: HashMap<String, Vec<Option<(u64, std::time::SystemTime)>>> = HashMap::new();
            loop {
                let accounts = crate::session_account::session_account(auth.signed_in_accounts(), None);
                for account in accounts {
                    let path = holder_store_path(&holder_dir, &account.id);
                    let now = store_stamp(&path);
                    if seen.get(&account.id) == Some(&now) {
                        continue;
                    }
                    seen.insert(account.id.clone(), now);
                    for shape in SHAPES {
                        let delta = ShapeDelta::Applied { account_id: account.id.clone(), shape, keys: Vec::new(), full_replace: true, up_to_date: true };
                        if tx.send(delta).is_err() {
                            return;
                        }
                    }
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        });
        if let Err(e) = spawned {
            tracing::warn!("store watch: {e}");
        }
        rx
    }

    /// #EDE-238: a (re)signed-in account's store is opened afresh.
    pub fn start_account(&self, account: &api::accounts::Account) {
        self.stores.lock().unwrap_or_else(|p| p.into_inner()).remove(&account.id);
    }

    /// #EXP-2782: the active Local desktops (no teams: none is ever current).
    pub fn local_list(&self) -> Vec<LocalDesktop> {
        if self.demo {
            return demo_desktops();
        }
        self.desktops.active().into_iter().map(|d| LocalDesktop::new(&d.id, &d.name)).collect()
    }

    /// #EXP-2782: the login's teams (id, name), by name. The demo: two.
    pub fn login_teams(&self) -> Vec<(String, String)> {
        if self.demo {
            return vec![("t-feedback".into(), "Feedback".into()), ("t-side".into(), "Side project".into())];
        }
        let Some(account) = self.session_account() else { return Vec::new() };
        let Some(store) = self.store(&account.id) else { return Vec::new() };
        let Some(spec) = sync::shapes::shape_by_name("teams") else { return Vec::new() };
        let mut teams: Vec<(String, String)> = store
            .read_all(spec)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|row| Some((row.get("id")?.as_str()?.to_string(), row.get("name")?.as_str()?.to_string())))
            .collect();
        teams.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        teams
    }

    /// A signed-in account by id.
    pub fn account(&self, account_id: &str) -> Option<api::accounts::Account> {
        self.auth.account(account_id)
    }

    /// #EDE-238: an account's store: the holder's, read-only (none until
    /// the holder created it).
    pub fn store(&self, account_id: &str) -> Option<Arc<ShapeStore>> {
        let mut stores = self.stores.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(store) = stores.get(account_id) {
            return Some(store.clone());
        }
        let path = holder_store_path(&self.holder_dir, account_id);
        let store = Arc::new(ShapeStore::open_read_only(&path).map_err(|e| tracing::debug!(path = %path.display(), "the holder's store: {e}")).ok()?);
        stores.insert(account_id.to_string(), store.clone());
        Some(store)
    }

    /// #EDE-238: the shell's own queue of an account's app record writes.
    pub fn outbox(&self, account_id: &str) -> Option<Arc<ShapeStore>> {
        let mut outboxes = self.outboxes.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(store) = outboxes.get(account_id) {
            return Some(store.clone());
        }
        let path = self.data_dir.join("accounts").join(account_id).join("outbox.sqlite");
        let store = Arc::new(ShapeStore::open(&path).map_err(|e| tracing::warn!(path = %path.display(), "outbox: {e}")).ok()?);
        outboxes.insert(account_id.to_string(), store.clone());
        Some(store)
    }



    /// A tRPC client on the account's instance with its token.
    pub fn trpc(&self, account: &api::accounts::Account) -> api::TrpcClient {
        api::TrpcClient::new(&account.instance_url, self.auth.token_provider(&account.id))
    }


    /// The demo feed (the goldens): no accounts, no hand-off.
    pub fn demo(&self) -> bool {
        self.demo
    }

    /// #EDE-65: the signed-in accounts as (id, email).
    pub fn signed_in(&self) -> Vec<(String, String)> {
        if self.demo {
            return vec![("demo".into(), "danny@example.com".into())];
        }
        self.session_accounts().into_iter().map(|a| (a.id, a.email)).collect()
    }

    /// #EDE-65: every signed-in account's store the tray reads (the inbox,
    /// Needs you), with the account's id and user. #EDE-141: the stores,
    /// not their rows: the tray reads them off the main loop.
    pub fn tray_sources(&self) -> Vec<(String, String, Arc<sync::store::ShapeStore>)> {
        if self.demo {
            return Vec::new();
        }
        self.session_accounts().into_iter().filter_map(|a| Some((a.id.clone(), a.user_id.clone(), self.store(&a.id)?))).collect()
    }

    /// #EDE-65: `notifications.markRead` on the account's instance, one call
    /// per row like the IDE's group press; the shape's echo clears them.
    pub fn mark_read(&self, account_id: &str, ids: Vec<String>) {
        let Some(account) = (!self.demo).then(|| self.account(account_id)).flatten() else { return };
        let trpc = self.trpc(&account);
        std::thread::spawn(move || {
            for id in ids {
                if let Err(e) = api::notifications::notifications_mark_read(&trpc, &id) {
                    tracing::warn!("notifications.markRead({id}): {e}");
                }
            }
        });
    }

    /// #VAPP-357: `notifications.runAction` on the account's instance:
    /// BLOCKING, the returned call runs off the main loop (None = no such
    /// account here).
    pub fn run_action(&self, account_id: &str, id: String, action: u32) -> Option<impl FnOnce() -> Result<(), String> + Send + 'static> {
        let account = (!self.demo).then(|| self.account(account_id)).flatten()?;
        let trpc = self.trpc(&account);
        Some(move || api::notifications::notifications_run_action(&trpc, &id, action).map(|_| ()).map_err(|e| e.to_string()))
    }

    /// #EDE-65: what the start menu's issue search reads: every signed-in
    /// account's store and every active Local desktop's (None = the demo's).
    pub fn issue_sources(&self) -> Option<Vec<crate::issues::Source>> {
        if self.demo {
            return None;
        }
        // #EDE-258: the teams' issues are the holder's search (one store).
        let mut sources: Vec<crate::issues::Source> = Vec::new();
        for d in self.desktops.active() {
            sources.push(crate::issues::Source::Local { id: d.id.clone(), name: d.name.clone(), path: self.desktops.desktop_dir(&d.id).join("local.sqlite") });
        }
        Some(sources)
    }

    /// #EDE-258: the active Local desktops (id, name, store path).
    pub fn local_desktops(&self) -> Vec<(String, String, std::path::PathBuf)> {
        if self.demo {
            return Vec::new();
        }
        self.desktops.active().iter().map(|d| (d.id.clone(), d.name.clone(), self.desktops.desktop_dir(&d.id).join("local.sqlite"))).collect()
    }

    /// `/accounts`: what Settings' Account page lists.
    pub fn accounts_json(&self) -> Value {
        if self.demo {
            return serde_json::json!([{"id": "demo", "email": "danny@example.com", "instance": "https://app.exponential.at", "name": "Danny"}]);
        }
        Value::Array(
            self.auth
                .signed_in_accounts()
                .iter()
                .map(|a| serde_json::json!({"id": a.id, "email": a.email, "instance": a.instance_url, "name": a.name.clone().unwrap_or_else(|| a.email.clone())}))
                .collect(),
        )
    }
}

/// #EXP-2782: the deep link that brings the Exponential app back to the
/// login from a Local desktop: no team in it (none is ever current).
pub fn login_deep_link() -> String {
    format!("{}://login", api::login::OAUTH_CALLBACK_SCHEME)
}

/// #EDE-65: the new-issue button: the Exponential app's new issue, on the team when one is current.
pub fn new_issue_deep_link(team_id: Option<&str>) -> String {
    match team_id {
        Some(team) => format!("{}://new-issue/{team}", api::login::OAUTH_CALLBACK_SCHEME),
        None => format!("{}://new-issue", api::login::OAUTH_CALLBACK_SCHEME),
    }
}

/// #EDE-355: the panel's `+`: the Exponential app's New composer.
pub fn new_composer_deep_link() -> String {
    format!("{}://new", api::login::OAUTH_CALLBACK_SCHEME)
}

/// #EDE-65: the deep link that brings the Exponential app onto a Local
/// desktop (the machine's one index, so the app knows the id).
pub fn local_deep_link(desktop_id: &str) -> String {
    format!("{}://local/{desktop_id}", api::login::OAUTH_CALLBACK_SCHEME)
}

/// A deep link to the running Exponential app's single-instance socket
/// (false: nothing runs or the send failed).
pub fn ide_send(link: &str) -> bool {
    crate::inbox::hand_off(link)
}

/// #EDE-227: one request to the login's holder (eDE's component, or a
/// standalone app) over the session bus; `None` = no holder serves one.
pub fn holder_call(request: &api::bus::Request) -> Option<api::bus::Reply> {
    match api::bus::call(&api::bus::socket_path(&api::default_data_dir()), request) {
        Ok(reply) => Some(reply),
        Err(e) => {
            tracing::info!("exp-desktop.bus: {e}");
            None
        }
    }
}

/// #EDE-226/#EDE-227: what the shell asks of the login's account and
/// install, over the bus (false: nobody took it). #EXP-2464: every holder
/// since desktop 0.14.186 serves the bus, so the link-socket fallback for
/// an app without one is gone.
pub fn holder_command(command: api::holder::Command) -> bool {
    use api::bus::{Reply, Request};
    match holder_call(&Request::Holder { command }) {
        Some(Reply::Done) => true,
        Some(Reply::Refused { message }) => {
            tracing::warn!(message, "the holder refused a command");
            false
        }
        Some(other) => {
            tracing::warn!("the holder answered a command with {other:?}");
            false
        }
        None => false,
    }
}

/// The goldens' Local desktops (their account has two teams, [`Workspaces::login_teams`]).
fn demo_desktops() -> Vec<LocalDesktop> {
    vec![LocalDesktop::new("local", "Local"), LocalDesktop::new("work", "Work")]
}

/// #EXP-2782: the old switcher's saved pick goes (no team is current). An
/// eDE up to 0.2.53 started on a saved Local pick with the login signed in,
/// its start menu, Chats and Devices empty (mint, 2026-12-15).
fn forget_switcher_pick(config_dir: &Path) {
    let _ = std::fs::remove_file(config_dir.join("switcher.json"));
}

#[cfg(test)]
mod tests {
    use super::*;
    /// #EDE-223: a temporary data directory with one signed-in account,
    /// its token, its synced `teams` and one Local desktop.
    fn signed_in(dir: &Path, teams: &[(&str, &str)]) -> (Workspaces, api::accounts::Account) {
        let data = dir.join("exponential");
        let auth = api::AuthStore::load_with_token_store(data.clone(), api::TokenStore::file_only(data.clone()));
        let user = api::login::AuthUser { id: "user-1".into(), email: "danny@example.com".into(), name: None, is_admin: None, onboarding_completed_at: None };
        let account = auth.sign_in("http://localhost:3000", "tok", &user).unwrap();
        let desktops = elocal::Desktops::open(data.join("desktops")).unwrap();
        let workspaces = Workspaces::with(desktops, auth, data.clone(), dir.join("shell"), false);
        if !teams.is_empty() {
            // #EDE-238: the holder's store; the shell opens it read-only.
            let db = holder_store_path(&data, &account.id);
            let store = Arc::new(sync::store::ShapeStore::open(&db).unwrap());
            let spec = sync::shapes::shape_by_name("teams").unwrap();
            let rows: Vec<sync::protocol::ShapeMessage> = teams
                .iter()
                .map(|(id, name)| sync::protocol::ShapeMessage::Insert { key: sync::protocol::RowKey::Single(id.to_string()), value: serde_json::json!({"id": id, "name": name}).as_object().unwrap().clone() })
                .collect();
            store.apply_batch(spec, &rows, None).unwrap();
        }
        (workspaces, account)
    }

    /// #EXP-2782: signed in, the shell starts on the login (no team, no
    /// Local desktop open); its teams are listed by name, none current.
    #[test]
    fn a_signed_in_account_starts_on_the_login_with_no_team_current() {
        let dir = tempfile::tempdir().unwrap();
        let (workspaces, _account) = signed_in(dir.path(), &[("t2", "Side project"), ("t1", "Acme")]);
        assert_eq!(workspaces.desktops.active().len(), 1, "one Local desktop");
        assert_eq!(workspaces.start_open(), None);
        assert_eq!(workspaces.login_teams(), vec![("t1".to_string(), "Acme".to_string()), ("t2".to_string(), "Side project".to_string())]);
        assert_eq!(workspaces.local_list().len(), 1, "only Local desktops are listed");
    }

    /// The 0.2.50 → 0.2.53 upgrade on mint (2026-12-15): the login's last
    /// pick was a Local desktop (`switcher.json` `local`, the index's current
    /// = that desktop), so eDE started on it and its start menu showed only
    /// Local, Chats and Devices empty. Signed in, it starts on the login with
    /// every team, and the old pick is gone.
    #[test]
    fn an_upgrade_with_a_saved_local_pick_starts_on_the_login() {
        let dir = tempfile::tempdir().unwrap();
        let (mut workspaces, _account) = signed_in(dir.path(), &[("t2", "Side project"), ("t1", "Acme")]);
        let local = workspaces.desktops.active()[0].id.clone();
        assert!(workspaces.desktops.set_current(&local).unwrap());
        let config = tempfile::tempdir().unwrap();
        let saved = config.path().join("switcher.json");
        std::fs::write(&saved, format!(r#"{{"kind":"local","id":"{local}","account":null}}"#)).unwrap();
        forget_switcher_pick(config.path());
        assert!(!saved.exists(), "the 0.2.50 pick is forgotten");
        assert_eq!(workspaces.start_open(), None, "signed in: never a Local desktop at the start");
        assert_eq!(workspaces.login_teams().len(), 2, "every team of the login");
    }

    #[test]
    fn accounts_json_written_after_open_shows_up_in_the_login() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("exponential");
        let auth = api::AuthStore::load_with_token_store(data.clone(), api::TokenStore::file_only(data.clone()));
        let workspaces = Workspaces::with(elocal::Desktops::open(data.join("desktops")).unwrap(), auth, data.clone(), dir.path().join("shell"), false);
        assert!(workspaces.start_open().is_some(), "no account: the current Local desktop");
        // Another process signs in on the same data directory.
        let other = api::AuthStore::load_with_token_store(data.clone(), api::TokenStore::file_only(data.clone()));
        let user = api::login::AuthUser { id: "user-1".into(), email: "danny@example.com".into(), name: None, is_admin: None, onboarding_completed_at: None };
        let account = other.sign_in("http://localhost:3000", "tok", &user).unwrap();
        let change = workspaces.account_changes().recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(change, api::AuthEvent::SignedIn { account_id: account.id.clone() });
        assert_eq!(workspaces.signed_in(), vec![(account.id.clone(), "danny@example.com".to_string())]);
        let spec = sync::shapes::shape_by_name("teams").unwrap();
        let store = Arc::new(sync::store::ShapeStore::open(&holder_store_path(&data, &account.id)).unwrap());
        store.apply_batch(spec, &[sync::protocol::ShapeMessage::Insert { key: sync::protocol::RowKey::Single("t1".into()), value: serde_json::json!({"id": "t1", "name": "Acme"}).as_object().unwrap().clone() }], None).unwrap();
        assert_eq!(workspaces.login_teams(), vec![("t1".to_string(), "Acme".to_string())]);
        assert_eq!(workspaces.start_open(), None, "signed in: the login");
        // And a sign-out there.
        other.sign_out(&account.id);
        let change = workspaces.account_changes().recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(change, api::AuthEvent::SignedOut { account_id: account.id });
        assert!(workspaces.login_teams().is_empty());
        assert!(workspaces.start_open().is_some(), "signed out: back on Local");
    }

    #[test]
    fn the_team_link_is_the_one_the_app_parses() {
        assert_eq!(local_deep_link("87858284"), "exponential://local/87858284");
        assert_eq!(login_deep_link(), "exponential://login");
    }

    #[test]
    fn the_hand_off_links_are_the_ones_the_app_parses() {
        assert_eq!(new_issue_deep_link(Some("t1")), "exponential://new-issue/t1");
        assert_eq!(new_issue_deep_link(None), "exponential://new-issue");
        assert_eq!(new_composer_deep_link(), "exponential://new");
    }

    #[test]
    fn the_chats_sync_with_the_teams() {
        for shape in ["sessions", "session_reads"] {
            assert!(SHAPES.contains(&shape), "{shape}");
            assert!(sync::shapes::shape_by_name(shape).is_some(), "{shape} is a synced shape");
        }
        assert!(!SHAPES.contains(&"conversations"), "#EXP-1730: never read");
    }

    /// #EDE-134: every shape the tray reads is synced.
    #[test]
    fn what_the_tray_reads_is_synced() {
        for shape in crate::inbox::SHAPES.iter().chain(&["team_members"]) {
            assert!(SHAPES.contains(shape), "{shape}");
            assert!(sync::shapes::shape_by_name(shape).is_some(), "{shape} is a synced shape");
        }
    }

    /// #EXP-2708: eDE's pre-#EDE-65 `desktops.json` beside its config is no
    /// longer imported (every install at the 0.14.195 floor already did):
    /// the shell opens the machine's index alone and leaves the old files be.
    #[test]
    fn edes_old_index_is_never_imported() {
        let (config, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap().keep());
        std::env::set_var("EXP_DATA_DIR", &data);
        let old = "87858284-4a75-4d80-9c77-fdebc809cbab";
        let index = format!(r#"{{"version": 1, "current": "{old}", "desktops": [{{"id": "{old}", "name": "Local", "createdAt": "2026-11-06T23:40:45.434Z"}}]}}"#);
        std::fs::write(config.path().join("desktops.json"), &index).unwrap();
        let workspaces = Workspaces::open(config.path(), false).unwrap();
        assert_eq!(workspaces.desktops.root(), elocal::machine_root().as_path());
        assert!(workspaces.desktops.get(old).is_none(), "the old index is not read");
        assert_eq!(workspaces.desktops.active().len(), 1, "the machine's own first desktop");
        assert_eq!(std::fs::read_to_string(config.path().join("desktops.json")).unwrap(), index);
        assert!(!config.path().join("desktops.migrated.json").exists());
    }
}
