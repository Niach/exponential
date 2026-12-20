//! EXP-792 (EXP-747 B1) — agent ACCOUNT PROFILES: several logins of one
//! agent CLI on one machine, each in its own config dir. #EXP-2806: the
//! store itself, out of `coding::agent_profiles` (which keeps the sign-in
//! side and resolves its data dir to the machine's, #EXP-2751), so any host
//! of the machine reads the same logins.
//!
//! claude and codex keep every bit of their state (credentials, trust flags,
//! sessions) under ONE directory the environment can relocate —
//! `CLAUDE_CONFIG_DIR` / `CODEX_HOME`. A profile is nothing more than such
//! a directory under `{dir}/agents/<agent>/<id>/`, plus a row in the
//! `profiles.json` index beside it. The CLI itself does every login and
//! holds every credential; the product only decides WHICH directory a run
//! (or a login, or a usage probe) sees. Every `dir` here is the MACHINE's
//! data dir.
//!
//! #AOS-1: a LINKED profile is the CLI's own login on this computer
//! (`$CLAUDE_CONFIG_DIR|~/.claude`, `$CODEX_HOME|~/.codex`, [`cli_home`]),
//! used IN PLACE: its row carries `linked` and no directory of ours. A run,
//! a probe or a refresh on it sees the CLI's own home exactly as the CLI
//! outside does (no config-dir variable, [`config_root`] = `None`), so there
//! is one credential in one place and nothing to go stale (a COPY is what
//! killed the removed import, #EXP-1532). Nothing here ever writes into,
//! moves or deletes the CLI's home; unlinking drops the row and remembers
//! the address so it is not linked again ([`unlink`]). One linked row per
//! agent at most, and none for an address an own profile already has (one
//! agent + one email = one account, `domain::agent_accounts`).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::agent::CodingAgent;

/// The retired id of the ambient login. A stored launch/trigger/run
/// `account` still spelling it reads as UNPINNED ([`is_unpinned`]).
const LEGACY_SYSTEM: &str = "system";

/// The index file beside the profile dirs.
const INDEX_FILE: &str = "profiles.json";

/// EXP-1013 — the last email each login of `agent` was seen signed in as.
const EMAILS_FILE: &str = "emails.json";

/// One profile row. `created_at` / `last_login_at` are ISO instants. An
/// unknown key is read past and dropped on the next write.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentProfile {
    pub id: String,
    #[serde(default)]
    pub created_at: String,
    /// When a sign-in last committed into this profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_login_at: Option<String>,
    /// #AOS-1: the CLI's own login, used in place ([`cli_home`]): no
    /// directory under the agent root.
    #[serde(default, skip_serializing_if = "is_false")]
    pub linked: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl AgentProfile {
    /// A fresh own row (its directory is the caller's to create).
    pub fn own(id: impl Into<String>, created_at: impl Into<String>) -> AgentProfile {
        AgentProfile { id: id.into(), created_at: created_at.into(), last_login_at: None, linked: false }
    }
}

/// `profiles.json`: the profiles and the last used id. An unknown key is
/// read past and dropped on the next write.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProfileIndex {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    pub profiles: Vec<AgentProfile>,
    /// #AOS-1: addresses the person unlinked: the CLI's own login signed in
    /// as one of them is not linked again ([`link_found`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unlinked: Vec<String>,
}

/// Whether `account` names NO profile: `None`, blank or the retired
/// `system` — the device's last used login decides.
pub fn is_unpinned(account: Option<&str>) -> bool {
    account
        .map(str::trim)
        .is_none_or(|id| id.is_empty() || id == LEGACY_SYSTEM)
}

/// EXP-909 — the PROFILE ID behind a launch's `account` slot: the trimmed
/// id, or empty for an unpinned slot ([`is_unpinned`]).
///
/// The usage cache's entry key, the heartbeat's `profiles[].id`, the synced
/// `sessions.account` and the live-usage registry are all keyed
/// by this string, while [`account_dir`] is keyed by the `Option`. One
/// function, so a run's config dir and the cache row its numbers land in can
/// never disagree about which login it is.
pub fn profile_id(account: Option<&str>) -> String {
    if is_unpinned(account) {
        return String::new();
    }
    account.map(str::trim).unwrap_or_default().to_string()
}

/// The env var that relocates `agent`'s config dir; `None` for an agent with
/// no profiles.
pub fn config_env_var(agent: CodingAgent) -> Option<&'static str> {
    match agent {
        CodingAgent::Claude => Some("CLAUDE_CONFIG_DIR"),
        CodingAgent::Codex => Some("CODEX_HOME"),
    }
}

/// `{dir}/agents/<agent>`: the profile dirs and their index.
pub fn agent_root(dir: &Path, agent: CodingAgent) -> PathBuf {
    dir.join("agents").join(agent.id())
}

/// A profile id is exactly 8 lowercase hex chars (`coding` mints them);
/// anything else (a staging dir included) is refused before it can become a
/// path component.
pub fn valid_id(id: &str) -> bool {
    id.len() == 8 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The index, holding only rows whose directory exists: a hand-edited index
/// never smuggles a dir-less row or a path in.
/// A linked row is kept while the CLI's home exists, and never names a path.
pub fn read_index(dir: &Path, agent: CodingAgent) -> ProfileIndex {
    let root = agent_root(dir, agent);
    let Ok(raw) = std::fs::read_to_string(root.join(INDEX_FILE)) else {
        return ProfileIndex::default();
    };
    let mut index: ProfileIndex = serde_json::from_str(&raw).unwrap_or_default();
    let home = cli_home(agent).is_some_and(|home| home.is_dir());
    let mut linked = false;
    index.profiles.retain(|profile| {
        valid_id(&profile.id)
            && match profile.linked {
                // One linked row per agent: the CLI has one home.
                true => home && !std::mem::replace(&mut linked, true),
                false => root.join(&profile.id).is_dir(),
            }
    });
    index
}

thread_local! {
    static TEST_CLI_HOME: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Tests (this crate's and its callers'): the CLIs' own homes on this
/// thread are `<root>/<CLAUDE_CONFIG_DIR|CODEX_HOME>`, never the person's.
#[doc(hidden)]
pub fn set_test_cli_homes(root: Option<&Path>) {
    TEST_CLI_HOME.with(|home| *home.borrow_mut() = root.map(Path::to_path_buf));
    for agent in CodingAgent::ALL {
        if let Some(dir) = root.and_then(|_| cli_home(agent)) {
            let _ = std::fs::create_dir_all(dir);
        }
    }
}

/// #AOS-1: the CLI's own home as the CLI resolves it in this process's
/// environment: `$CLAUDE_CONFIG_DIR|~/.claude`, `$CODEX_HOME|~/.codex`.
pub fn cli_home(agent: CodingAgent) -> Option<PathBuf> {
    let var = config_env_var(agent)?;
    if let Some(home) = TEST_CLI_HOME.with(|home| home.borrow().clone()) {
        return Some(home.join(var));
    }
    if let Some(dir) = std::env::var_os(var).filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let leaf = match agent {
        CodingAgent::Claude => ".claude",
        CodingAgent::Codex => ".codex",
    };
    dirs::home_dir().map(|home| home.join(leaf))
}

/// Whether the profile `id` is the CLI's own login used in place.
pub fn is_linked(dir: &Path, agent: CodingAgent, id: &str) -> bool {
    get(dir, agent, id).is_some_and(|profile| profile.linked)
}

/// The config root a probe, a refresh or a spawn on `id` hands the CLI:
/// `Some(dir)` for an own profile (exported as its config-dir variable),
/// `None` for a linked one AND for an unknown id (the CLI resolves its own
/// home, the way it does outside). Callers that must tell the two apart ask
/// [`profile_dir`] first.
pub fn config_root(dir: &Path, agent: CodingAgent, id: &str) -> Option<PathBuf> {
    match get(dir, agent, id) {
        Some(profile) if !profile.linked => profile_dir(dir, agent, id),
        _ => None,
    }
}

pub fn write_index(dir: &Path, agent: CodingAgent, index: &ProfileIndex) -> io::Result<()> {
    let root = agent_root(dir, agent);
    create_private_dir(&root)?;
    let json = serde_json::to_string_pretty(index).map_err(io::Error::other)?;
    crate::atomic_file::write_atomic(&root.join(INDEX_FILE), &json)
}

/// `dir` and its parents, the leaf 0700: it will hold a credential.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Every profile of `agent` on this machine, in creation order. An agent
/// without a config-dir variable has none.
pub fn list(dir: &Path, agent: CodingAgent) -> Vec<AgentProfile> {
    if config_env_var(agent).is_none() {
        return Vec::new();
    }
    read_index(dir, agent).profiles
}

/// The profile `id` names, if it exists.
pub fn get(dir: &Path, agent: CodingAgent, id: &str) -> Option<AgentProfile> {
    list(dir, agent).into_iter().find(|profile| profile.id == id.trim())
}

/// The config dir behind `id` — `None` for an unknown id.
pub fn profile_dir(dir: &Path, agent: CodingAgent, id: &str) -> Option<PathBuf> {
    let id = id.trim();
    if config_env_var(agent).is_none() || !valid_id(id) {
        return None;
    }
    let row = get(dir, agent, id)?;
    if row.linked {
        return cli_home(agent).filter(|home| home.is_dir());
    }
    let profile = agent_root(dir, agent).join(id);
    profile.is_dir().then_some(profile)
}

/// [`profile_dir`] over a launch's `account` slot: an unpinned slot → `None`,
/// a non-builtin (external) agent → `None`.
pub fn account_dir(dir: &Path, agent: Option<CodingAgent>, account: Option<&str>) -> Option<PathBuf> {
    let agent = agent?;
    if is_unpinned(account) {
        return None;
    }
    profile_dir(dir, agent, account?)
}

/// The one env pair a profile run carries — `(CLAUDE_CONFIG_DIR|CODEX_HOME,
/// dir)` — or nothing for an unpinned slot, an unknown profile and a linked
/// one (#AOS-1: the CLI's own home needs no variable, and claude names its
/// macOS keychain item after the variable's presence).
pub fn config_env(dir: &Path, agent: CodingAgent, account: Option<&str>) -> Option<(String, String)> {
    let var = config_env_var(agent)?;
    if is_unpinned(account) {
        return None;
    }
    let profile = config_root(dir, agent, account?)?;
    Some((var.to_string(), profile.to_string_lossy().into_owned()))
}

/// The whole spawn env of a run on `account` (EXP-792 B2): the config-dir
/// pair, plus (EXP-1533) the long-lived setup token of a claude profile
/// that holds a valid one — no refresh grant to lose, so the run cannot be
/// signed out under it. Empty for an unpinned slot and an unknown id.
pub fn launch_env(dir: &Path, agent: CodingAgent, account: Option<&str>) -> Vec<(String, String)> {
    let Some(config) = config_env(dir, agent, account) else {
        return Vec::new();
    };
    let token = (agent == CodingAgent::Claude)
        .then(|| config_root(dir, agent, account?))
        .flatten()
        .and_then(|profile| super::setup_token::env(&profile));
    std::iter::once(config).chain(token).collect()
}

pub fn read_emails(dir: &Path, agent: CodingAgent) -> BTreeMap<String, String> {
    std::fs::read_to_string(agent_root(dir, agent).join(EMAILS_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn write_emails(dir: &Path, agent: CodingAgent, emails: &BTreeMap<String, String>) -> io::Result<()> {
    let root = agent_root(dir, agent);
    create_private_dir(&root)?;
    let json = serde_json::to_string_pretty(emails).map_err(io::Error::other)?;
    crate::atomic_file::write_atomic(&root.join(EMAILS_FILE), &json)
}

/// The email `id` was last seen signed in as (`emails.json`).
pub fn known_email(dir: &Path, agent: CodingAgent, id: &str) -> Option<String> {
    read_emails(dir, agent).remove(id.trim())
}

/// The device's per-agent LAST USED login (EXP-1158): the profile a launch
/// naming no account runs on, and the one the heartbeat flags `active`. The
/// recorded pointer while it names a profile, else the FIRST profile; `None`
/// only for an agent with no profile at all.
pub fn active_profile(dir: &Path, agent: CodingAgent) -> Option<String> {
    let index = read_index(dir, agent);
    index
        .active
        .filter(|id| index.profiles.iter().any(|profile| &profile.id == id))
        .or_else(|| index.profiles.first().map(|profile| profile.id.clone()))
}

/// #AOS-1: link the CLI's own login on this computer, signed in as `email`
/// (what its CLI says in [`cli_home`]), as a profile, unless an own profile
/// already has that address (the same account), the person unlinked it, or
/// a linked row exists (its remembered address follows the CLI's). Returns
/// the linked row when there is one afterwards. Never touches the CLI's home.
pub fn link_found(dir: &Path, agent: CodingAgent, email: Option<&str>, now_iso: &str) -> io::Result<Option<AgentProfile>> {
    if config_env_var(agent).is_none() || !cli_home(agent).is_some_and(|home| home.is_dir()) {
        return Ok(None);
    }
    // No address (an API-key login): linked all the same; it matches nothing.
    let email = email.map(str::trim).unwrap_or_default();
    let mut index = read_index(dir, agent);
    let mut emails = read_emails(dir, agent);
    let same = |seen: &str| !email.is_empty() && seen.trim().eq_ignore_ascii_case(email);
    // One agent + one email = one account: an own profile's address, or
    // one the person unlinked, is never (or no longer) the linked row's.
    // An address-less login the person unlinked is remembered as "".
    let taken = index.unlinked.iter().any(|seen| same(seen) || (email.is_empty() && seen.is_empty()))
        || index.profiles.iter().any(|profile| !profile.linked && emails.get(&profile.id).is_some_and(|seen| same(seen)));
    if let Some(linked) = index.profiles.iter().find(|profile| profile.linked).cloned() {
        if taken {
            // The CLI signed in as an account we already have: the row goes
            // (nothing of the CLI's is touched); a later new address links again.
            index.profiles.retain(|profile| profile.id != linked.id);
            if index.active.as_deref() == Some(linked.id.as_str()) {
                index.active = None;
            }
            write_index(dir, agent, &index)?;
            if emails.remove(&linked.id).is_some() {
                write_emails(dir, agent, &emails)?;
            }
            return Ok(None);
        }
        let held = emails.get(&linked.id).map(String::as_str).unwrap_or_default();
        if held != email {
            match email.is_empty() {
                true => emails.remove(&linked.id),
                false => emails.insert(linked.id.clone(), email.to_string()),
            };
            write_emails(dir, agent, &emails)?;
        }
        return Ok(Some(linked));
    }
    if taken {
        return Ok(None);
    }
    let root = agent_root(dir, agent);
    let id = loop {
        let candidate = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
        if !root.join(&candidate).exists() && !index.profiles.iter().any(|profile| profile.id == candidate) {
            break candidate;
        }
    };
    let profile = AgentProfile { id: id.clone(), created_at: now_iso.to_string(), last_login_at: None, linked: true };
    index.profiles.push(profile.clone());
    write_index(dir, agent, &index)?;
    if !email.is_empty() {
        emails.insert(id, email.to_string());
        write_emails(dir, agent, &emails)?;
    }
    Ok(Some(profile))
}

/// #AOS-1: drop the linked row `id` (the CLI's own login stays exactly as it
/// is) and remember its address, so [`link_found`] does not link it again.
/// `Ok(false)` = `id` is no linked row.
pub fn unlink(dir: &Path, agent: CodingAgent, id: &str) -> io::Result<bool> {
    let mut index = read_index(dir, agent);
    let Some(at) = index.profiles.iter().position(|profile| profile.linked && profile.id == id.trim()) else {
        return Ok(false);
    };
    let row = index.profiles.remove(at);
    if index.active.as_deref() == Some(row.id.as_str()) {
        index.active = None;
    }
    // An address-less login is remembered as "".
    let email = known_email(dir, agent, &row.id).unwrap_or_default();
    if !index.unlinked.iter().any(|seen| seen.eq_ignore_ascii_case(&email)) {
        index.unlinked.push(email);
    }
    write_index(dir, agent, &index)?;
    let mut emails = read_emails(dir, agent);
    if emails.remove(&row.id).is_some() {
        write_emails(dir, agent, &emails)?;
    }
    Ok(true)
}

/// What [`resolve_launch_account`] settled on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchAccount {
    /// The profile the launch runs on; `None` = no profile can take it.
    pub account: Option<String>,
    /// Whether the CALLER named that profile. `false` = resolved from last
    /// used — never a pin for the start-time rotation.
    pub named: bool,
}

/// EXP-1138 / EXP-1158 — the profile a FRESH LAUNCH (or an agent shell) of
/// `agent` runs on. A launch NEVER runs outside a profile dir:
///
/// 1. a NAMED profile that exists here (and `allowed`) → it (kept even when
///    signed out, so the doctor gate refuses it by name);
/// 2. else the LAST USED login ([`active_profile`]) unless it is provably
///    signed out (`signed_out`, the doctor's account gate);
/// 3. else the first other profile that is not;
/// 4. else nothing: [`LaunchAccount::account`] is `None` and the gate
///    refuses with "Sign in to … on this device first."
///
/// An unpinned slot (`None`, blank, the retired `system`) and a stale id
/// both start at 2. `allowed` = the logins this host may use (#EXP-2751).
pub fn resolve_launch_account(
    dir: &Path,
    agent: CodingAgent,
    account: Option<String>,
    allowed: impl Fn(&str) -> bool,
    signed_out: impl Fn(&str) -> bool,
) -> LaunchAccount {
    if let Some(named) = account.as_deref().filter(|account| account_dir(dir, Some(agent), Some(account)).is_some()) {
        if allowed(named) {
            return LaunchAccount { account: Some(named.trim().to_string()), named: true };
        }
        log::warn!("eagent: the {} login {} is not this host's to use: picking one that is", agent.id(), named.trim());
    }
    let active = active_profile(dir, agent).filter(|id| allowed(id));
    let mut candidates: Vec<String> = active.clone().into_iter().collect();
    candidates.extend(
        list(dir, agent)
            .into_iter()
            .map(|profile| profile.id)
            .filter(|id| Some(id) != active.as_ref() && allowed(id)),
    );
    LaunchAccount { account: candidates.into_iter().find(|id| !signed_out(id)), named: false }
}

/// Whether the login in `config_dir` is signed in, as its CLI says now
/// (`auth status` / `login status` against that dir). EXP-1533: a claude
/// profile holding a valid long-lived token is signed in without a probe.
/// `None` = the CLI could not answer (fail open).
/// `config_dir` = [`config_root`]: `None` asks about the CLI's own home (a
/// linked profile).
pub fn probe_signed_in(agent: CodingAgent, program: &str, path_env: &str, config_dir: Option<&Path>) -> Option<bool> {
    let key = config_env_var(agent)?;
    let config = config_dir.map(|dir| (key, dir));
    match agent {
        CodingAgent::Claude if config_dir.and_then(super::setup_token::valid).is_some() => Some(true),
        CodingAgent::Claude => crate::detect::probe_claude_auth_status_in(program, path_env, config)
            .map(|status| status.logged_in),
        CodingAgent::Codex => crate::detect::probe_codex_auth_in(program, path_env, config),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "eagent-accounts-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub(crate) fn add_profile(dir: &Path, agent: CodingAgent, id: &str) -> PathBuf {
        let mut index = read_index(dir, agent);
        let profile = agent_root(dir, agent).join(id);
        create_private_dir(&profile).unwrap();
        index.profiles.push(AgentProfile::own(id, ""));
        write_index(dir, agent, &index).unwrap();
        profile
    }

    /// The CLIs' own homes under `dir` for this thread's test.
    pub(crate) fn cli_homes(dir: &Path) {
        set_test_cli_homes(Some(&dir.join("cli")));
    }

    /// #AOS-1: the CLI's own login is linked in place: no dir of ours, no
    /// config-dir variable, its home as the profile dir; one per agent and
    /// none for an address an own profile has.
    #[test]
    fn the_clis_own_login_is_linked_in_place() {
        let dir = temp_dir("link");
        cli_homes(&dir);
        let agent = CodingAgent::Claude;
        let linked = link_found(&dir, agent, Some("me@x.at"), "now").unwrap().unwrap();
        assert!(linked.linked);
        assert!(!agent_root(&dir, agent).join(&linked.id).exists(), "nothing of ours on disk");
        assert_eq!(profile_dir(&dir, agent, &linked.id), cli_home(agent));
        assert_eq!(config_root(&dir, agent, &linked.id), None, "the CLI's own home: no variable");
        assert!(launch_env(&dir, agent, Some(&linked.id)).is_empty());
        assert_eq!(known_email(&dir, agent, &linked.id).as_deref(), Some("me@x.at"));
        // Found again (even as another address): the same row, its address followed.
        let again = link_found(&dir, agent, Some("other@x.at"), "now").unwrap().unwrap();
        assert_eq!(again.id, linked.id);
        assert_eq!(list(&dir, agent).len(), 1);
        assert_eq!(known_email(&dir, agent, &linked.id).as_deref(), Some("other@x.at"));
        // A launch naming nobody runs on it.
        let pick = resolve_launch_account(&dir, agent, None, |_| true, |_| false);
        assert_eq!(pick.account.as_deref(), Some(linked.id.as_str()));
        // Unlinked: gone, the CLI's home untouched, not linked again.
        assert!(unlink(&dir, agent, &linked.id).unwrap());
        assert!(cli_home(agent).unwrap().is_dir());
        assert!(list(&dir, agent).is_empty());
        assert_eq!(link_found(&dir, agent, Some("other@x.at"), "now").unwrap(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An API-key login names nobody: linked all the same, matching nothing;
    /// unlinked, it stays unlinked.
    #[test]
    fn a_login_without_an_address_is_linked_too() {
        let dir = temp_dir("link-key");
        cli_homes(&dir);
        let agent = CodingAgent::Claude;
        let linked = link_found(&dir, agent, None, "now").unwrap().expect("linked");
        assert_eq!(known_email(&dir, agent, &linked.id), None);
        assert_eq!(link_found(&dir, agent, None, "now").unwrap().map(|p| p.id), Some(linked.id.clone()));
        // The CLI later names an address: the same row follows it.
        assert_eq!(link_found(&dir, agent, Some("me@x.at"), "now").unwrap().map(|p| p.id), Some(linked.id.clone()));
        assert_eq!(known_email(&dir, agent, &linked.id).as_deref(), Some("me@x.at"));
        assert_eq!(link_found(&dir, agent, None, "now").unwrap().map(|p| p.id), Some(linked.id.clone()));
        assert!(unlink(&dir, agent, &linked.id).unwrap());
        assert_eq!(link_found(&dir, agent, None, "now").unwrap(), None, "unlinked stays unlinked");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_address_an_own_profile_has_is_not_linked() {
        let dir = temp_dir("link-dup");
        cli_homes(&dir);
        let agent = CodingAgent::Codex;
        add_profile(&dir, agent, "0000000a");
        let mut emails = read_emails(&dir, agent);
        emails.insert("0000000a".into(), "Me@X.at".into());
        write_emails(&dir, agent, &emails).unwrap();
        assert_eq!(link_found(&dir, agent, Some("me@x.at"), "now").unwrap(), None, "same agent + same email");
        assert!(link_found(&dir, agent, Some("work@x.at"), "now").unwrap().is_some());
        assert_eq!(list(&dir, agent).len(), 2);
        // The CLI signs in as the own profile's account: the linked row goes,
        // never two rows of one agent + email.
        assert_eq!(link_found(&dir, agent, Some(" ME@x.at"), "now").unwrap(), None);
        assert_eq!(list(&dir, agent).iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["0000000a"]);
        assert!(cli_home(agent).unwrap().is_dir(), "the CLI's home untouched");
        // A new address again: linked again.
        assert!(link_found(&dir, agent, Some("work@x.at"), "now").unwrap().is_some());
        // A linked row whose CLI home went is not listed.
        std::fs::remove_dir_all(cli_home(agent).unwrap()).unwrap();
        assert_eq!(list(&dir, agent).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_profile_runs_on_its_own_config_dir() {
        let dir = temp_dir("env");
        let profile = add_profile(&dir, CodingAgent::Codex, "0a1b2c3d");
        assert_eq!(
            launch_env(&dir, CodingAgent::Codex, Some("0a1b2c3d")),
            vec![("CODEX_HOME".to_string(), profile.to_string_lossy().into_owned())]
        );
        assert!(launch_env(&dir, CodingAgent::Codex, None).is_empty(), "unpinned = no profile env");
        assert!(launch_env(&dir, CodingAgent::Codex, Some("ffffffff")).is_empty(), "unknown id");
        assert!(launch_env(&dir, CodingAgent::Codex, Some("../x")).is_empty(), "never a path");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_named_login_is_kept_and_an_unnamed_launch_runs_on_the_last_used() {
        let dir = temp_dir("resolve");
        let agent = CodingAgent::Claude;
        add_profile(&dir, agent, "0000000a");
        add_profile(&dir, agent, "0000000b");
        let mut index = read_index(&dir, agent);
        index.active = Some("0000000b".into());
        write_index(&dir, agent, &index).unwrap();
        let any = |_: &str| true;
        let none = |_: &str| false;

        let named = resolve_launch_account(&dir, agent, Some("0000000a".into()), any, none);
        assert_eq!(named, LaunchAccount { account: Some("0000000a".into()), named: true });
        let last = resolve_launch_account(&dir, agent, None, any, none);
        assert_eq!(last, LaunchAccount { account: Some("0000000b".into()), named: false });
        // The last used one signed out: the next one that is not.
        let next = resolve_launch_account(&dir, agent, None, any, |id| id == "0000000b");
        assert_eq!(next.account.as_deref(), Some("0000000a"));
        // A login this host may not use is never picked, named or not.
        let fenced = resolve_launch_account(&dir, agent, Some("0000000a".into()), |id| id != "0000000a", none);
        assert_eq!(fenced, LaunchAccount { account: Some("0000000b".into()), named: false });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
