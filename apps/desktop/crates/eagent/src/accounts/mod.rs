//! #EXP-2806: Exponential's AGENT ACCOUNT STORE, for every host of the
//! machine (the desktop, the CLI daemon, arcd): the logins under
//! `{dir}/agents/<cli>/<id>/` ([`profiles`], EXP-792), each one's health and
//! usage as the daemon's usage cache last read them ([`usage_snapshot`],
//! `agent-usage.json`), and the login a launch runs on ([`pick_verified`]):
//! the one path Exponential's own sessions take (`coding::launcher` resolves
//! the account, then the start pick moves a signed-out or walled login).
//! Out of `coding`, which re-exports every item.
//!
//! Nothing here refreshes a credential or writes the usage cache: the
//! Exponential daemon keeps those. A host with no daemon running reads the
//! last numbers it left, and a login never read is `unknown`, not broken.
//!
//! ```no_run
//! use eagent::accounts::AccountStore;
//! use eagent::agent::CodingAgent;
//! use eagent::local::{LocalAgent, RunRequest};
//!
//! let store = AccountStore::new(AccountStore::default_dir().unwrap());
//! let agent = LocalAgent::new(CodingAgent::Claude).with_store(store.clone());
//! for login in store.usage(CodingAgent::Claude) {
//!     println!("{} {} {:?}", login.profile_id, login.name, login.health);
//! }
//! let pick = agent.pick_account(Some("0a1b2c3d"), Some("opus"));
//! let run = agent.start(
//!     RunRequest::new(".").account(pick.account.unwrap()).model("opus").prompt("hi"),
//! );
//! ```

pub mod identity;
pub mod pick;
pub mod profiles;
pub mod setup_token;

use std::path::{Path, PathBuf};

use serde::Deserialize;

pub use pick::{Health, ProfileUsage, StartPick};

use crate::agent::CodingAgent;
use crate::usage::UsageWindow;

/// One machine's account store: Exponential's data dir.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountStore {
    dir: PathBuf,
}

impl AccountStore {
    pub fn new(dir: impl Into<PathBuf>) -> AccountStore {
        AccountStore { dir: dir.into() }
    }

    /// Exponential's data dir on this machine, as its CLI and desktop app
    /// find it (`api::default_data_dir`, release builds): a non-empty
    /// `EXP_DATA_DIR`, else `<data dir>/at.exponential` on macOS and
    /// `<data dir>/exponential` elsewhere.
    pub fn default_dir() -> Option<PathBuf> {
        if let Some(dir) = std::env::var_os("EXP_DATA_DIR").filter(|dir| !dir.is_empty()) {
            return Some(PathBuf::from(dir));
        }
        let base = dirs::data_dir().or_else(dirs::home_dir)?;
        Some(base.join(if cfg!(target_os = "macos") { "at.exponential" } else { "exponential" }))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Every login of `agent` here with its health and usage, the last used
    /// first ([`monitored`]).
    pub fn usage(&self, agent: CodingAgent) -> Vec<ProfileUsage> {
        usage_snapshot(&self.dir, &self.dir, agent, MAX_USAGE_PROFILES)
    }

    /// #AOS-1: link the CLIs' own logins on this computer in place
    /// ([`profiles::link_found`]): each agent whose CLI is signed in at its
    /// own home, as an address no profile here has yet. `program(agent)` =
    /// the CLI to ask. Returns the linked rows (new or kept). Best effort: a
    /// failed write is logged and the next call tries again.
    pub fn link_found(&self, program: impl Fn(CodingAgent) -> String, path_env: &str) -> Vec<(CodingAgent, profiles::AgentProfile)> {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        CodingAgent::ALL
            .into_iter()
            .filter_map(|agent| {
                let email = identity::cli_login(agent, &program(agent), path_env)?;
                match profiles::link_found(&self.dir, agent, email.as_deref(), &now) {
                    Ok(linked) => linked.map(|profile| (agent, profile)),
                    Err(err) => {
                        log::warn!("eagent: linking the {} login on this computer: {err}", agent.label());
                        None
                    }
                }
            })
            .collect()
    }

    /// The spawn env of a run on the login `id` ([`profiles::launch_env`]);
    /// `None` = no such login here.
    pub fn launch_env(&self, agent: CodingAgent, id: &str) -> Option<Vec<(String, String)>> {
        profiles::profile_dir(&self.dir, agent, id)?;
        Some(profiles::launch_env(&self.dir, agent, Some(id)))
    }
}

/// The logins the usage side watches per agent (`coding`'s
/// `MAX_USAGE_PROFILES`): the pickers weigh exactly these.
pub const MAX_USAGE_PROFILES: usize = 12;

/// The logins of `agent` the usage side watches: the last used first, the
/// rest in creation order, at most `max`.
pub fn monitored(dir: &Path, agent: CodingAgent, max: usize) -> Vec<profiles::AgentProfile> {
    let active = profiles::active_profile(dir, agent);
    let mut list = profiles::list(dir, agent);
    // Stable: the active login first, the rest in list order.
    list.sort_by_key(|profile| Some(&profile.id) != active.as_ref());
    list.truncate(max);
    list
}

/// The usage cache's file under a host's data dir.
pub const USAGE_CACHE_FILE: &str = "agent-usage.json";

/// What the pick reads of one cache entry (`coding::usage_cache`'s
/// `AgentCacheEntry`, which writes it; its other keys are the poll
/// policy's).
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct CacheRow {
    usage: Option<CacheUsage>,
    account: Option<CacheAccount>,
    health: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct CacheUsage {
    windows: Vec<UsageWindow>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct CacheAccount {
    signed_in: bool,
    email: Option<String>,
    plan: Option<String>,
}

fn read_cache(cache_dir: &Path) -> serde_json::Map<String, serde_json::Value> {
    std::fs::read_to_string(cache_dir.join(USAGE_CACHE_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// The usage of every watched login of `agent` ([`monitored`] under
/// `profiles_dir`, the machine's) off the cache under `cache_dir` (the
/// host's), in the shape the start pick weighs. No probe.
pub fn usage_snapshot(profiles_dir: &Path, cache_dir: &Path, agent: CodingAgent, max: usize) -> Vec<ProfileUsage> {
    use pick::{UsageWindows, Window};
    let cache = read_cache(cache_dir);
    monitored(profiles_dir, agent, max)
        .into_iter()
        .map(|profile| {
            let entry: Option<CacheRow> = cache
                .get(&format!("{}:{}", agent.id(), profile.id))
                .and_then(|value| serde_json::from_value(value.clone()).ok());
            let account = entry.as_ref().and_then(|entry| entry.account.as_ref());
            // EXP-1626: a PERSISTED login (a valid token) is usable whatever
            // its browser login's cache row says — runs spend the token, so
            // a dead refresh grant never takes it out of the rotation.
            let persisted = agent == CodingAgent::Claude
                && profiles::config_root(profiles_dir, agent, &profile.id)
                    .and_then(|dir| setup_token::valid(&dir))
                    .is_some();
            let health = match persisted {
                true => Health::Ok,
                false => entry
                    .as_ref()
                    .and_then(|entry| entry.health.as_deref())
                    .map(Health::parse)
                    .unwrap_or(Health::Unknown),
            };
            let signed_in = persisted || account.map(|account| account.signed_in).unwrap_or(health == Health::Ok);
            let mut windows = UsageWindows::default();
            for window in entry.as_ref().and_then(|entry| entry.usage.as_ref()).map(|usage| usage.windows.as_slice()).unwrap_or_default() {
                let parsed = Window { percent: window.percent, resets_at: window.resets_at.as_deref().and_then(unix_millis_from_iso) };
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
            // `accountName`: the email the login last answered with, else
            // its plan (a signed-out login's cache row may name nobody).
            let email = account
                .and_then(|account| account.email.clone())
                .or_else(|| profiles::known_email(profiles_dir, agent, &profile.id));
            let name = pick::account_name(email.as_deref(), account.and_then(|account| account.plan.as_deref()));
            ProfileUsage { profile_id: profile.id, agent, signed_in, health, windows, name }
        })
        .collect()
}

/// An ISO instant → unix milliseconds.
pub fn unix_millis_from_iso(iso: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(iso).ok().map(|at| at.timestamp_millis())
}

/// EXP-1532 (#FEED-181) — the start pick, VERIFIED: `account` (the login
/// [`profiles::resolve_launch_account`] settled on) is kept, or moved by the
/// start pick ([`pick::apply_start_pick`]: always as named, EXP-1107) off a
/// login the usage calls broken or walled. The pick judges logins off the
/// cache, which can still call a login healthy that the CLI already signed
/// out, so the picked login is then probed (`signed_out`): a sign-out is
/// reported (`on_signed_out`, which stamps the cache) and the pick runs
/// again, until a login answers signed in or none is left.
///
/// `snapshot(now_ms)` = the logins to weigh, already narrowed to the ones
/// this host may use.
pub fn pick_verified(
    account: &mut Option<String>,
    auto_rotate: bool,
    agent: CodingAgent,
    model: Option<&str>,
    mut snapshot: impl FnMut(i64) -> Vec<ProfileUsage>,
    signed_out: impl Fn(&str) -> bool,
    on_signed_out: impl Fn(&str),
) -> Option<StartPick> {
    let requested = account.clone();
    let mut tries = 0usize;
    loop {
        let now_ms = chrono::Utc::now().timestamp_millis();
        let profiles = snapshot(now_ms);
        *account = requested.clone();
        let pick = pick::apply_start_pick(account, true, &profiles, auto_rotate, agent, model, now_ms);
        let Some(id) = account.clone() else {
            return pick;
        };
        let known_out = profiles.iter().any(|profile| profile.profile_id == id && !profile.signed_in);
        tries += 1;
        if known_out || tries > profiles.len() || !signed_out(&id) {
            return pick;
        }
        log::warn!("eagent: the {} login {id} is signed out — picking another", agent.label());
        on_signed_out(&id);
    }
}

/// Where [`AccountStore::pick`] settled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountPick {
    /// The login the run spends; `None` = no login of the agent can take it
    /// (none here, or all signed out).
    pub account: Option<String>,
    /// The start pick moved the run off the asked login, and why.
    pub moved: Option<StartPick>,
}

impl AccountStore {
    /// The login a run of `agent` on `model` spends when the host asks for
    /// `account` (`None` = the machine's last used login): the path
    /// Exponential's own launches take ([`profiles::resolve_launch_account`],
    /// then [`pick_verified`] with rotation on), so a signed-out or walled
    /// login falls back to the next healthy one. `signed_out` = the CLI's own
    /// answer for a login ([`crate::local::LocalAgent::pick_account`] asks
    /// it). Never writes the store.
    pub fn pick(
        &self,
        agent: CodingAgent,
        account: Option<&str>,
        model: Option<&str>,
        signed_out: impl Fn(&str) -> bool,
    ) -> AccountPick {
        let model = model.map(str::trim).filter(|model| !model.is_empty());
        let resolved =
            profiles::resolve_launch_account(&self.dir, agent, account.map(str::to_string), |_| true, &signed_out);
        let mut account = resolved.account;
        if account.is_none() {
            return AccountPick { account: None, moved: None };
        }
        // The store is never written here, so a login the CLI just said is
        // signed out is marked so in the next snapshot (Exponential's launch
        // stamps the cache instead): the pick moves on to a healthy sibling.
        let out = std::cell::RefCell::new(std::collections::BTreeSet::<String>::new());
        let snapshot = |_| {
            let mut usage = self.usage(agent);
            for login in usage.iter_mut().filter(|login| out.borrow().contains(&login.profile_id)) {
                login.signed_in = false;
                login.health = Health::SignedOut;
            }
            usage
        };
        let moved = pick_verified(&mut account, true, agent, model, snapshot, &signed_out, |id| {
            out.borrow_mut().insert(id.to_string());
        });
        AccountPick { account, moved }
    }
}

#[cfg(test)]
mod tests {
    use super::profiles::tests::{add_profile, temp_dir};
    use super::*;

    fn write_cache(dir: &Path, rows: serde_json::Value) {
        std::fs::write(dir.join(USAGE_CACHE_FILE), rows.to_string()).unwrap();
    }

    fn row(signed_in: bool, email: &str, session: u8, resets_at: &str) -> serde_json::Value {
        serde_json::json!({
            "account": { "signedIn": signed_in, "email": email, "plan": "max" },
            "health": if signed_in { "ok" } else { "signed_out" },
            "usage": { "fetchedAt": "", "stale": false, "windows": [
                { "key": "session", "label": "5h", "percent": session, "resetsAt": resets_at },
            ] },
            "fetchedAtSecs": 1,
        })
    }

    const LATER: &str = "2999-01-01T00:00:00.000Z";

    #[test]
    fn the_store_reads_each_logins_health_usage_and_name() {
        let dir = temp_dir("usage");
        add_profile(&dir, CodingAgent::Claude, "0000000a");
        add_profile(&dir, CodingAgent::Claude, "0000000b");
        add_profile(&dir, CodingAgent::Claude, "0000000c");
        write_cache(&dir, serde_json::json!({
            "claude:0000000a": row(true, "a@x.at", 40, LATER),
            "claude:0000000b": row(false, "b@x.at", 0, LATER),
        }));
        let usage = AccountStore::new(&dir).usage(CodingAgent::Claude);
        let ids: Vec<_> = usage.iter().map(|login| login.profile_id.as_str()).collect();
        assert_eq!(ids, ["0000000a", "0000000b", "0000000c"]);
        assert_eq!((usage[0].health, usage[0].signed_in, usage[0].name.as_str()), (Health::Ok, true, "a@x.at"));
        assert_eq!(usage[0].windows.session.as_ref().unwrap().percent, 40);
        assert_eq!((usage[1].health, usage[1].signed_in), (Health::SignedOut, false));
        assert_eq!((usage[2].health, usage[2].signed_in, usage[2].name.as_str()), (Health::Unknown, false, "No email"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_named_healthy_login_is_kept() {
        let dir = temp_dir("keep");
        add_profile(&dir, CodingAgent::Claude, "0000000a");
        add_profile(&dir, CodingAgent::Claude, "0000000b");
        write_cache(&dir, serde_json::json!({
            "claude:0000000a": row(true, "a@x.at", 80, LATER),
            "claude:0000000b": row(true, "b@x.at", 0, LATER),
        }));
        // More headroom elsewhere never overrides a person's pick (EXP-1107).
        let pick = AccountStore::new(&dir).pick(CodingAgent::Claude, Some("0000000a"), Some("opus"), |_| false);
        assert_eq!(pick, AccountPick { account: Some("0000000a".into()), moved: None });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_walled_or_signed_out_login_falls_back_to_the_next_healthy_one() {
        let dir = temp_dir("fallback");
        add_profile(&dir, CodingAgent::Claude, "0000000a");
        add_profile(&dir, CodingAgent::Claude, "0000000b");
        add_profile(&dir, CodingAgent::Claude, "0000000c");
        write_cache(&dir, serde_json::json!({
            "claude:0000000a": row(true, "a@x.at", 100, LATER),
            "claude:0000000b": row(false, "b@x.at", 0, LATER),
            "claude:0000000c": row(true, "c@x.at", 20, LATER),
        }));
        let store = AccountStore::new(&dir);
        let walled = store.pick(CodingAgent::Claude, Some("0000000a"), None, |_| false);
        assert_eq!(walled.account.as_deref(), Some("0000000c"));
        assert!(walled.moved.unwrap().message.contains("a@x.at hit its 5h limit"));
        let signed_out = store.pick(CodingAgent::Claude, Some("0000000b"), None, |_| false);
        assert_eq!(signed_out.account.as_deref(), Some("0000000c"));
        // The CLI itself says c is signed out (the cache did not know yet):
        // nothing usable is left, so the run stays on the asked login and its
        // own wall is what the host says.
        let probed = store.pick(CodingAgent::Claude, Some("0000000a"), None, |id| id == "0000000c");
        assert_eq!(probed, AccountPick { account: Some("0000000a".into()), moved: None });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The cache still calls a healthy, but its CLI says signed out: the
    /// pick moves to the healthy sibling, as Exponential's launch does.
    #[test]
    fn a_login_its_cli_calls_signed_out_falls_back_too() {
        let dir = temp_dir("probe-out");
        add_profile(&dir, CodingAgent::Claude, "0000000a");
        add_profile(&dir, CodingAgent::Claude, "0000000c");
        write_cache(&dir, serde_json::json!({
            "claude:0000000a": row(true, "a@x.at", 10, LATER),
            "claude:0000000c": row(true, "c@x.at", 20, LATER),
        }));
        let pick = AccountStore::new(&dir).pick(CodingAgent::Claude, Some("0000000a"), None, |id| id == "0000000a");
        assert_eq!(pick.account.as_deref(), Some("0000000c"));
        assert!(pick.moved.unwrap().message.contains("a@x.at is signed out"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_login_here_picks_none() {
        let dir = temp_dir("empty");
        let pick = AccountStore::new(&dir).pick(CodingAgent::Codex, None, None, |_| false);
        assert_eq!(pick, AccountPick { account: None, moved: None });
        assert_eq!(AccountStore::new(&dir).launch_env(CodingAgent::Codex, "0000000a"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
