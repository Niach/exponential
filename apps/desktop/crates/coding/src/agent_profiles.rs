//! EXP-792 (EXP-747 B1) — agent ACCOUNT PROFILES: several logins of one
//! agent CLI on one machine, each in its own config dir.
//!
//! claude and codex keep every bit of their state (credentials, trust flags,
//! sessions) under ONE directory the environment can relocate —
//! `CLAUDE_CONFIG_DIR` / `CODEX_HOME`. A profile is nothing more than such
//! a directory under `{data_dir}/agents/<agent>/<id>/`, plus a row in the
//! `profiles.json` index beside it. The CLI itself does every login and
//! holds every credential; the product only decides WHICH directory a run
//! (or a login, or a usage probe) sees.
//!
//! A login is identified by its EMAIL alone: profiles carry no names, and a
//! sign-in COMMITS into the profile already signed in as that address
//! ([`find_by_email`], `agent_login::commit_login`), so one email is one
//! profile. The AMBIENT login (the CLI's own default dir) is never COPIED
//! (EXP-1532); #AOS-1 LINKS it in place instead, as a profile whose row says
//! `linked` ([`eagent::accounts::profiles::link_found`]): runs, probes and
//! refreshes see the CLI's own home, removing it only unlinks.
//!
//! The index also carries the device's per-agent LAST USED login
//! ([`active_profile`], EXP-1158) — the login an unnamed launch runs on and
//! the one the heartbeat flags `active`. Last used = per agent, the login a
//! PERSON last started or switched a run on, on that device
//! (`agent_accounts[agent].profiles[].active`); the last used agent =
//! `launch_defaults.defaultAgent`. Triggered runs, agent-started
//! runs and auto-rotation never move it. A launch naming no account (or the
//! retired `system`) runs on it. Only the launcher writes it
//! ([`note_last_used`]), device-locally.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use crate::agent::CodingAgent;

/// A sign-in's STAGING dir prefix beside the profile dirs ([`staging_dir`]);
/// [`valid_id`] never takes one.
const STAGING_PREFIX: &str = ".login-";

// #EXP-2806: the store's read side lives in eagent, keyed by the MACHINE dir.
pub use eagent::accounts::profiles::{
    config_env_var, is_unpinned, profile_id, valid_id, AgentProfile, LaunchAccount, ProfileIndex as Index,
};
use eagent::accounts::profiles::create_private_dir;

/// #EXP-2751: the logins are the machine's: a backend's worker (its own data
/// dir) reads and signs in the same ones.
fn machine(data_dir: &Path) -> PathBuf {
    runner_core::backends::machine_dir(data_dir)
}

fn agent_root(data_dir: &Path, agent: CodingAgent) -> PathBuf {
    eagent::accounts::profiles::agent_root(&machine(data_dir), agent)
}

#[cfg(test)]
fn index_path(data_dir: &Path, agent: CodingAgent) -> PathBuf {
    agent_root(data_dir, agent).join("profiles.json")
}

fn read_index(data_dir: &Path, agent: CodingAgent) -> Index {
    eagent::accounts::profiles::read_index(&machine(data_dir), agent)
}

fn write_index(data_dir: &Path, agent: CodingAgent, index: &Index) -> io::Result<()> {
    eagent::accounts::profiles::write_index(&machine(data_dir), agent, index)
}

/// 8 random lowercase hex chars (the same uuid v4 generator the batch ids
/// come from).
fn random_hex8() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

/// Every profile of `agent` on this machine, in creation order. An agent
/// without a config-dir variable has none.
pub fn list(data_dir: &Path, agent: CodingAgent) -> Vec<AgentProfile> {
    eagent::accounts::profiles::list(&machine(data_dir), agent)
}

/// The profile `id` names, if it exists.
pub fn get(data_dir: &Path, agent: CodingAgent, id: &str) -> Option<AgentProfile> {
    eagent::accounts::profiles::get(&machine(data_dir), agent, id)
}

fn unsupported(agent: CodingAgent) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!("{} has no account profiles", agent.id()),
    )
}

/// A fresh, unused profile id under `root`. A collision on 32 random bits
/// is a curiosity; still, never reuse a dir.
fn fresh_id(root: &Path) -> String {
    loop {
        let candidate = random_hex8();
        if !root.join(&candidate).exists() {
            return candidate;
        }
    }
}

/// Create a fresh, empty profile dir for `agent` and index it. The dir is
/// 0700 — it will hold a credential.
pub fn create(data_dir: &Path, agent: CodingAgent) -> io::Result<AgentProfile> {
    if config_env_var(agent).is_none() {
        return Err(unsupported(agent));
    }
    let mut index = read_index(data_dir, agent);
    let root = agent_root(data_dir, agent);
    create_private_dir(&root)?;
    let id = fresh_id(&root);
    create_private_dir(&root.join(&id))?;
    link_conversation_store(agent, &root.join(&id))?;
    let profile = AgentProfile::own(id, crate::agent_accounts::now_iso());
    index.profiles.push(profile.clone());
    write_index(data_dir, agent, &index)?;
    Ok(profile)
}

/// #EXP-2161: `agent`'s profiles become exactly `ids` (the host's logins in
/// a member's space, its last used first), with the emails the host knows.
/// The directories of the ones that left stay (a conversation may lie in
/// them), without an index row.
pub fn mirror(data_dir: &Path, agent: CodingAgent, ids: &[String], emails: &[(String, String)]) -> io::Result<()> {
    let ids: Vec<&String> = ids.iter().filter(|id| valid_id(id)).collect();
    let before = read_index(data_dir, agent);
    let mut index = Index { active: before.active.clone(), profiles: Vec::new(), unlinked: before.unlinked.clone() };
    for id in ids {
        let dir = agent_root(data_dir, agent).join(id);
        if !dir.is_dir() {
            create_private_dir(&dir)?;
            link_conversation_store(agent, &dir)?;
        }
        // #AOS-1: a mirrored login lives in its own dir here: never linked.
        let mut profile = before.profiles.iter().find(|profile| profile.id == *id).cloned().unwrap_or_else(|| AgentProfile::own(id.clone(), crate::agent_accounts::now_iso()));
        profile.linked = false;
        index.profiles.push(profile);
    }
    index.active = index.active.filter(|id| index.profiles.iter().any(|profile| &profile.id == id));
    if index != before && (!index.profiles.is_empty() || !before.profiles.is_empty()) {
        write_index(data_dir, agent, &index)?;
    }
    let mut known = read_emails(data_dir, agent);
    let held = known.clone();
    known.extend(emails.iter().filter(|(id, _)| valid_id(id)).cloned());
    if known != held {
        write_emails(data_dir, agent, &known)?;
    }
    Ok(())
}

/// Tests: the CLI's own login of `agent` linked as `email`, its home under
/// `<data_dir>/cli` (never the person's).
#[cfg(test)]
pub(crate) fn link_for_test(data_dir: &Path, agent: CodingAgent, email: &str) -> AgentProfile {
    eagent::accounts::profiles::set_test_cli_homes(Some(&data_dir.join("cli")));
    eagent::accounts::profiles::link_found(&machine(data_dir), agent, Some(email), "now").unwrap().expect("linked")
}

/// [`create`] under a FIXED id — tests that need a known profile id.
#[cfg(test)]
pub(crate) fn create_with_id(data_dir: &Path, agent: CodingAgent, id: &str) -> io::Result<AgentProfile> {
    assert!(valid_id(id), "{id}");
    let mut index = read_index(data_dir, agent);
    create_private_dir(&agent_root(data_dir, agent).join(id))?;
    link_conversation_store(agent, &agent_root(data_dir, agent).join(id))?;
    let profile = AgentProfile::own(id, crate::agent_accounts::now_iso());
    index.profiles.push(profile.clone());
    write_index(data_dir, agent, &index)?;
    Ok(profile)
}

/// A sign-in's STAGING dir: a fresh, 0700 `{agent root}/.login-<8hex>/`
/// the login runs in (its config-dir variable points here), so a sign-in
/// never touches an existing profile or the ambient login before it is
/// known WHO signed in ([`crate::agent_login::commit_login`]). Never listed:
/// [`valid_id`] refuses the name.
pub fn staging_dir(data_dir: &Path, agent: CodingAgent) -> io::Result<PathBuf> {
    if config_env_var(agent).is_none() {
        return Err(unsupported(agent));
    }
    let root = agent_root(data_dir, agent);
    create_private_dir(&root)?;
    let dir = loop {
        let candidate = root.join(format!("{STAGING_PREFIX}{}", random_hex8()));
        if !candidate.exists() {
            break candidate;
        }
    };
    create_private_dir(&dir)?;
    Ok(dir)
}

/// Held while a finished sign-in of `agent` is stored: every program of this
/// machine that signs in (the app, the service, a backend's worker) takes its
/// turn. A holder that died is taken over at once.
pub fn store_lock(data_dir: &Path, agent: CodingAgent) -> Result<crate::lockfile::LockGuard, String> {
    store_lock_for(data_dir, agent, STORE_WAIT)
}

/// One sign-in asks every login of the agent who it is before it is stored.
const STORE_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

fn store_lock_for(data_dir: &Path, agent: CodingAgent, wait: std::time::Duration) -> Result<crate::lockfile::LockGuard, String> {
    use crate::lockfile::{acquire_held, LockError, LockOptions};
    use std::time::{Duration, Instant};
    const ONCE: LockOptions = LockOptions {
        stale: Duration::from_secs(30),
        update: Duration::from_secs(5),
        attempts: 1,
        backoff: Duration::ZERO,
        jitter: Duration::ZERO,
    };
    let root = agent_root(data_dir, agent);
    create_private_dir(&root).map_err(|err| format!("Could not store the sign-in: {err}"))?;
    let path = root.join(".sign-in.lock");
    let end = Instant::now() + wait;
    loop {
        match acquire_held(&path, ONCE, &|| true) {
            Err(LockError::Contended) if Instant::now() < end => std::thread::sleep(Duration::from_millis(100)),
            Err(LockError::Contended) => return Err("Another sign-in is being stored on this machine. Please try again.".into()),
            Err(LockError::Io(err)) => return Err(format!("Could not store the sign-in: {err}")),
            Ok(guard) => return Ok(guard),
        }
    }
}

/// Index `staging` as a NEW profile: the dir is renamed into place under a
/// fresh id (the credential the CLI wrote there moves with it).
pub fn adopt_dir(data_dir: &Path, agent: CodingAgent, staging: &Path) -> io::Result<AgentProfile> {
    adopt_dir_as(data_dir, agent, staging, None)
}

/// [`adopt_dir`]; `linked` = the linked row (#AOS-1) the new sign-in becomes:
/// it turns into an own profile under the SAME id (launches pinned to it
/// keep it), the CLI's own home untouched.
pub fn adopt_dir_as(data_dir: &Path, agent: CodingAgent, staging: &Path, linked: Option<&str>) -> io::Result<AgentProfile> {
    if config_env_var(agent).is_none() {
        return Err(unsupported(agent));
    }
    let mut index = read_index(data_dir, agent);
    let root = agent_root(data_dir, agent);
    create_private_dir(&root)?;
    let requested = linked.filter(|id| index.profiles.iter().any(|profile| profile.linked && profile.id == *id));
    let linked = requested.filter(|id| !root.join(id).exists());
    let id = linked.map_or_else(|| fresh_id(&root), str::to_string);
    if let Some(gone) = requested.filter(|gone| *gone != id) {
        // Its id is taken on disk (a leftover): the sign-in still REPLACES the
        // linked row (one agent + email = one profile), under a fresh id.
        index.profiles.retain(|profile| profile.id != gone);
        if index.active.as_deref() == Some(gone) {
            index.active = Some(id.clone());
        }
        let machine = machine(data_dir);
        let mut emails = eagent::accounts::profiles::read_emails(&machine, agent);
        if emails.remove(gone).is_some() {
            eagent::accounts::profiles::write_emails(&machine, agent, &emails)?;
        }
    }
    std::fs::rename(staging, root.join(&id))?;
    if agent == CodingAgent::Claude {
        // EXP-1794: a sign-in's dir rarely holds a conversation, but whatever
        // it holds merges into the store by the migration's rules. Best
        // effort: an unlinked profile works exactly as before, and the next
        // start's migration retries it.
        let mut conflicts = Vec::new();
        if let Err(err) = eagent::claude_store::migrate_profile(&root, &id, &mut conflicts) {
            log::warn!("agent_profiles: the new login {id} stays unlinked for now: {err}");
        }
    }
    let profile = match index.profiles.iter_mut().find(|profile| profile.id == id) {
        Some(row) => {
            row.linked = false;
            row.clone()
        }
        None => {
            let profile = AgentProfile::own(id, crate::agent_accounts::now_iso());
            index.profiles.push(profile.clone());
            profile
        }
    };
    write_index(data_dir, agent, &index)?;
    Ok(profile)
}

/// Delete a profile: its dir (credentials included — the CLI's own files,
/// gone with the login) and its index row. A claude profile's conversations
/// are NOT in its dir but in the device's store (EXP-1794): they stay. Removing the last used profile
/// clears the pointer. #AOS-1: a LINKED profile is only unlinked: the CLI's
/// own home is the person's, never ours to delete.
pub fn remove(data_dir: &Path, agent: CodingAgent, id: &str) -> io::Result<()> {
    if eagent::accounts::profiles::unlink(&machine(data_dir), agent, id)? {
        return Ok(());
    }
    let mut index = read_index(data_dir, agent);
    let before = index.profiles.len();
    index.profiles.retain(|profile| profile.id != id);
    if index.profiles.len() == before {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no such profile"));
    }
    if index.active.as_deref() == Some(id) {
        index.active = None;
    }
    let dir = agent_root(data_dir, agent).join(id);
    if dir.is_dir() {
        // EXP-1794: the LINKS into the conversation store go first, so the
        // delete can never reach what they point at: a removed claude login's
        // conversations stay on the device.
        eagent::claude_store::unlink_store(&dir)?;
        std::fs::remove_dir_all(&dir)?;
    }
    write_index(data_dir, agent, &index)
}

/// EXP-1794 — a fresh claude profile's conversation entries are links into
/// the device's one store ([`eagent::claude_store`]); codex keeps its own.
fn link_conversation_store(agent: CodingAgent, dir: &Path) -> io::Result<()> {
    if agent == CodingAgent::Claude {
        eagent::claude_store::link_store(dir)?;
    }
    Ok(())
}

/// EXP-1794 — the start-time migration of every claude profile of this data
/// dir onto the store: whichever host starts first runs it, under the
/// store's machine-wide lock, skipping a profile a claude process is live
/// on. A no-op (one `symlink_metadata` per entry) once everything is linked.
pub fn migrate_claude_store(data_dir: &Path) -> eagent::claude_store::MigrationReport {
    let agent = CodingAgent::Claude;
    // #AOS-1: a linked login's home is the CLI's own, never relinked.
    let ids: Vec<String> = list(data_dir, agent).into_iter().filter(|profile| !profile.linked).map(|profile| profile.id).collect();
    let report = eagent::claude_store::migrate(&agent_root(data_dir, agent), &ids, &crate::process::is_alive);
    if !report.is_noop() {
        log::info!(
            "claude store: linked {:?}, live (retry next start) {:?}, unlinked after an error {:?}, {} diverged cop(y/ies) under store/conflicts",
            report.linked,
            report.skipped_live,
            report.failed,
            report.conflicts.len()
        );
    }
    report
}

/// EXP-1794 — the diverged copies the migration parked
/// (`store/conflicts/<id>/…`), for the doctor. Nothing is ever deleted;
/// this only says where to look.
pub fn claude_store_conflicts(data_dir: &Path) -> usize {
    let dir = eagent::claude_store::store_root(&agent_root(data_dir, CodingAgent::Claude))
        .join(eagent::claude_store::CONFLICTS_DIR);
    fn count(dir: &Path) -> usize {
        std::fs::read_dir(dir).map_or(0, |entries| {
            entries
                .flatten()
                .map(|entry| match entry.file_type() {
                    Ok(kind) if kind.is_dir() => count(&entry.path()),
                    Ok(_) => 1,
                    Err(_) => 0,
                })
                .sum()
        })
    }
    count(&dir)
}

/// The config dir behind `id` — `None` for an unknown id.
pub fn profile_dir(data_dir: &Path, agent: CodingAgent, id: &str) -> Option<PathBuf> {
    eagent::accounts::profiles::profile_dir(&machine(data_dir), agent, id)
}

/// The config root a probe or a refresh on `id` hands the CLI
/// ([`eagent::accounts::profiles::config_root`]): `None` for a linked login
/// (the CLI's own home) and an unknown id.
pub fn config_root(data_dir: &Path, agent: CodingAgent, id: &str) -> Option<PathBuf> {
    eagent::accounts::profiles::config_root(&machine(data_dir), agent, id)
}

/// Whether `id` is the CLI's own login used in place (#AOS-1).
pub fn is_linked(data_dir: &Path, agent: CodingAgent, id: &str) -> bool {
    eagent::accounts::profiles::is_linked(&machine(data_dir), agent, id)
}

/// The machine's account store behind `data_dir` (#AOS-1: what Local
/// desktop runs and every other host spend logins from).
pub fn store(data_dir: &Path) -> eagent::accounts::AccountStore {
    eagent::accounts::AccountStore::new(machine(data_dir))
}

/// [`profile_dir`] over a launch's `account` slot: an unpinned slot → `None`,
/// a non-builtin (external) agent → `None`.
pub fn account_dir(data_dir: &Path, agent: Option<CodingAgent>, account: Option<&str>) -> Option<PathBuf> {
    eagent::accounts::profiles::account_dir(&machine(data_dir), agent, account)
}

/// #AOS-1: the config dir a run on `account` READS ([`account_dir`], but
/// `None` for a linked login: it runs on the CLI's own ambient config, so
/// trust, onboarding and transcripts are looked up there, as for no profile).
pub fn run_config_dir(data_dir: &Path, agent: Option<CodingAgent>, account: Option<&str>) -> Option<PathBuf> {
    let dir = account_dir(data_dir, agent, account)?;
    (!is_linked(data_dir, agent?, account?.trim())).then_some(dir)
}

/// The one env pair a profile run carries — `(CLAUDE_CONFIG_DIR|CODEX_HOME,
/// dir)` — or nothing for an unpinned slot / an unknown profile.
pub fn config_env(data_dir: &Path, agent: CodingAgent, account: Option<&str>) -> Option<(String, String)> {
    eagent::accounts::profiles::config_env(&machine(data_dir), agent, account)
}

/// The whole spawn env of a run on `account`
/// ([`eagent::accounts::profiles::launch_env`]).
pub fn launch_env(data_dir: &Path, agent: CodingAgent, account: Option<&str>) -> Vec<(String, String)> {
    eagent::accounts::profiles::launch_env(&machine(data_dir), agent, account)
}

fn read_emails(data_dir: &Path, agent: CodingAgent) -> BTreeMap<String, String> {
    eagent::accounts::profiles::read_emails(&machine(data_dir), agent)
}

fn write_emails(data_dir: &Path, agent: CodingAgent, emails: &BTreeMap<String, String>) -> io::Result<()> {
    eagent::accounts::profiles::write_emails(&machine(data_dir), agent, emails)
}

/// The email `id` was last seen signed in as (`emails.json`).
pub fn known_email(data_dir: &Path, agent: CodingAgent, id: &str) -> Option<String> {
    eagent::accounts::profiles::known_email(&machine(data_dir), agent, id)
}

/// The profile of `agent` signed in as `email` — the commit target of a
/// sign-in. Each profile's address is `probe(id)` (what its CLI
/// says right now) or, when that names nobody, the one it last answered
/// with ([`known_email`]). First match in creation order.
pub fn find_by_email(
    data_dir: &Path,
    agent: CodingAgent,
    email: &str,
    probe: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let emails = read_emails(data_dir, agent);
    list(data_dir, agent).into_iter().map(|profile| profile.id).find(|id| {
        probe(id)
            .or_else(|| emails.get(id).cloned())
            .is_some_and(|seen| domain::agent_accounts::same_email(Some(&seen), Some(email)))
    })
}

/// A sign-in COMMITTED into `id`: stamp its `lastLoginAt` and
/// remember the address it signed in as.
pub fn stamp_login(data_dir: &Path, agent: CodingAgent, id: &str, email: Option<&str>) -> io::Result<()> {
    let mut index = read_index(data_dir, agent);
    let Some(profile) = index.profiles.iter_mut().find(|profile| profile.id == id) else {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no such profile"));
    };
    profile.last_login_at = Some(crate::agent_accounts::now_iso());
    write_index(data_dir, agent, &index)?;
    if let Some(email) = email.map(str::trim).filter(|email| !email.is_empty()) {
        let mut emails = read_emails(data_dir, agent);
        if emails.get(id).map(String::as_str) != Some(email) {
            emails.insert(id.to_string(), email.to_string());
            write_emails(data_dir, agent, &emails)?;
        }
    }
    Ok(())
}

/// EXP-1013 — a login is named by its EMAIL on every client, signed in or
/// not. A signed-out CLI names nobody, so the device remembers the last
/// address each profile answered with and fills it back into a row that has
/// none. An email is identity, never a credential.
///
/// Learns from every row that names an address, forgets removed profiles,
/// and writes only on a change. Best effort: an unwritable file costs the
/// memory, never the heartbeat.
pub fn remember_emails(data_dir: &Path, accounts: &mut crate::agent_accounts::AgentAccounts) {
    for agent in CodingAgent::ALL {
        let Some(account) = accounts.get_mut(agent.id()) else {
            continue;
        };
        let before = read_emails(data_dir, agent);
        let mut emails = before.clone();
        let known: Vec<String> = list(data_dir, agent).into_iter().map(|p| p.id).collect();
        emails.retain(|id, _| known.contains(id));
        let active = account
            .profiles
            .iter()
            .find(|row| row.active)
            .map(|row| row.id.clone());
        // A signed-IN row with no address is a real answer (codex's API-key
        // login): a plan proves it, and the memory goes. Presence-only
        // (no plan yet) says nothing either way.
        let mut settle =
            |id: &str, signed_in: bool, plan: Option<&str>, email: &mut Option<String>| {
                match email.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
                    Some(seen) => {
                        emails.insert(id.to_string(), seen.to_string());
                    }
                    None if !signed_in => *email = emails.get(id).cloned(),
                    None if plan.is_some() => {
                        emails.remove(id);
                    }
                    None => {}
                }
            };
        for row in &mut account.profiles {
            settle(&row.id, row.signed_in, row.plan.as_deref(), &mut row.email);
        }
        if let Some(active) = active {
            settle(&active, account.signed_in, account.plan.as_deref(), &mut account.email);
        }
        if emails != before {
            let _ = write_emails(data_dir, agent, &emails);
        }
    }
}

/// The device's per-agent LAST USED login (EXP-1158): the profile a launch
/// naming no account runs on, and the one the heartbeat flags `active`.
pub fn active_profile(data_dir: &Path, agent: CodingAgent) -> Option<String> {
    eagent::accounts::profiles::active_profile(&machine(data_dir), agent)
}

/// EXP-1138 / EXP-1158 — the profile a FRESH LAUNCH (or an agent shell) of
/// `agent` runs on ([`eagent::accounts::profiles::resolve_launch_account`]),
/// among the logins this process's backend may use (#EXP-2751).
pub fn resolve_launch_account(
    data_dir: &Path,
    agent: CodingAgent,
    account: Option<String>,
    signed_out: impl Fn(&str) -> bool,
) -> LaunchAccount {
    eagent::accounts::profiles::resolve_launch_account(
        &machine(data_dir),
        agent,
        account,
        |id| backend_allows(data_dir, agent, id),
        signed_out,
    )
}

/// #EXP-2751: whether this process's backend may run `agent` on the login
/// `id` (its [`runner_core::backends::AgentPolicy`], by profile id or the
/// email the login last signed in as). Always outside a restricted worker.
pub fn backend_allows(data_dir: &Path, agent: CodingAgent, id: &str) -> bool {
    let policy = runner_core::backends::agent_policy();
    if policy.restricted(agent.id()).is_none() {
        return true;
    }
    let email = known_email(data_dir, agent, id);
    policy.allows(agent.id(), id.trim(), email.as_deref())
}

/// [`resolve_launch_account`]'s account alone, with no sign-in probe.
pub fn launch_account(data_dir: &Path, agent: CodingAgent, account: Option<String>) -> Option<String> {
    resolve_launch_account(data_dir, agent, account, |_| false).account
}

/// EXP-1158 — `profile` stops being `agent`'s last used login, if it was:
/// what a SIGN-OUT does to the pointer ([`remove`] clears it the same way),
/// so the next unnamed launch is not bound for a login that is gone. Writes
/// only on a change.
pub fn forget_last_used(data_dir: &Path, agent: CodingAgent, profile: &str) -> io::Result<()> {
    let mut index = read_index(data_dir, agent);
    if index.active.as_deref() != Some(profile.trim()) {
        return Ok(());
    }
    index.active = None;
    write_index(data_dir, agent, &index)
}

/// EXP-1158 — record `profile` as `agent`'s LAST USED login (an unpinned
/// slot clears the pointer). Called ONLY where a PERSON started or switched
/// a run (`launcher::prepare`'s stamp, the desktop's mid-run switch):
/// triggered runs, agent-started runs and auto-rotation never move it.
/// Writes only on a change; an unknown profile is refused.
pub fn note_last_used(data_dir: &Path, agent: CodingAgent, profile: &str) -> io::Result<()> {
    let mut index = read_index(data_dir, agent);
    let next = if is_unpinned(Some(profile)) {
        None
    } else if index.profiles.iter().any(|row| row.id == profile.trim()) {
        Some(profile.trim().to_string())
    } else {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no such profile"));
    };
    if index.active == next {
        return Ok(());
    }
    index.active = next;
    write_index(data_dir, agent, &index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "exp-agent-profiles-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Not a test: [`one_sign_in_is_stored_at_a_time`] runs it in a program of
    /// its own, which holds the lock until it is killed.
    #[test]
    fn holds_the_store_lock_until_killed() {
        let Some(dir) = std::env::var_os("EXP_TEST_STORE_LOCK") else { return };
        let dir = PathBuf::from(dir);
        let _turn = store_lock(&dir, CodingAgent::Codex).unwrap();
        std::fs::write(dir.join("held"), "").unwrap();
        std::thread::sleep(std::time::Duration::from_secs(60));
    }

    #[test]
    fn one_sign_in_is_stored_at_a_time() {
        use std::time::{Duration, Instant};
        let dir = temp_dir("store-lock");
        // Two in this program.
        let turn = store_lock(&dir, CodingAgent::Codex).unwrap();
        assert!(store_lock_for(&dir, CodingAgent::Codex, Duration::from_millis(300)).is_err());
        store_lock_for(&dir, CodingAgent::Claude, Duration::ZERO).expect("the other agent's is another one");
        drop(turn);

        // Another program, which then crashes.
        let mut other = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "agent_profiles::tests::holds_the_store_lock_until_killed", "--nocapture"])
            .env("EXP_TEST_STORE_LOCK", &dir)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        while !dir.join("held").exists() {
            assert!(Instant::now() < until, "the other program never got it");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(store_lock_for(&dir, CodingAgent::Codex, Duration::from_millis(300)).is_err());
        other.kill().unwrap();
        other.wait().unwrap();
        let crashed = Instant::now();
        store_lock(&dir, CodingAgent::Codex).expect("free once its holder is gone");
        assert!(crashed.elapsed() < Duration::from_secs(10), "not only after it went stale");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// #AOS-1: a linked login is known (a launch may name it) but a run on it
    /// reads the CLI's own ambient config: no dir of ours to trust or seed.
    #[test]
    fn a_linked_login_runs_on_the_clis_own_config() {
        let dir = temp_dir("linked-run");
        let linked = link_for_test(&dir, CodingAgent::Claude, "me@x.at");
        let own = create(&dir, CodingAgent::Claude).unwrap();
        let home = eagent::accounts::profiles::cli_home(CodingAgent::Claude).unwrap();
        assert_eq!(account_dir(&dir, Some(CodingAgent::Claude), Some(&linked.id)), Some(home));
        assert_eq!(run_config_dir(&dir, Some(CodingAgent::Claude), Some(&linked.id)), None);
        assert_eq!(config_root(&dir, CodingAgent::Claude, &linked.id), None);
        assert_eq!(run_config_dir(&dir, Some(CodingAgent::Claude), Some(&own.id)), profile_dir(&dir, CodingAgent::Claude, &own.id));
        assert!(launch_env(&dir, CodingAgent::Claude, Some(&linked.id)).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #AOS-1: a space's mirror makes its own copy of every login (never a
    /// linked row there); the host's CLI home is never written.
    #[test]
    fn a_mirrored_login_is_never_linked() {
        let dir = temp_dir("linked-mirror");
        let linked = link_for_test(&dir, CodingAgent::Codex, "me@x.at");
        let home = eagent::accounts::profiles::cli_home(CodingAgent::Codex).unwrap();
        mirror(&dir, CodingAgent::Codex, std::slice::from_ref(&linked.id), &[]).unwrap();
        assert!(!is_linked(&dir, CodingAgent::Codex, &linked.id));
        let own = profile_dir(&dir, CodingAgent::Codex, &linked.id).unwrap();
        assert_ne!(own, home);
        assert!(own.is_dir());
        assert_eq!(std::fs::read_dir(&home).unwrap().count(), 0, "the CLI's home untouched");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #AOS-1: signing in as a linked login's address REPLACES the row (one
    /// agent + email = one profile), even when its id is taken on disk.
    #[test]
    fn a_sign_in_replaces_the_linked_row() {
        let dir = temp_dir("linked-adopt");
        let linked = link_for_test(&dir, CodingAgent::Codex, "me@x.at");
        note_last_used(&dir, CodingAgent::Codex, &linked.id).unwrap();
        // A leftover dir under the linked row's id.
        create_private_dir(&agent_root(&dir, CodingAgent::Codex).join(&linked.id)).unwrap();
        let staging = staging_dir(&dir, CodingAgent::Codex).unwrap();
        let adopted = adopt_dir_as(&dir, CodingAgent::Codex, &staging, Some(&linked.id)).unwrap();
        assert_ne!(adopted.id, linked.id);
        assert!(!adopted.linked);
        let ids: Vec<String> = list(&dir, CodingAgent::Codex).into_iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![adopted.id.clone()], "the linked row is gone");
        assert_eq!(active_profile(&dir, CodingAgent::Codex), Some(adopted.id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-909: the launch slot and the usage side name the same login; the
    /// retired `system` is just an unpinned slot.
    #[test]
    fn a_launchs_account_slot_and_its_profile_id_name_the_same_login() {
        for unpinned in [None, Some(""), Some("  "), Some("system"), Some(" system ")] {
            assert_eq!(profile_id(unpinned), "", "{unpinned:?}");
            assert!(is_unpinned(unpinned));
        }
        assert_eq!(profile_id(Some(" 0a1b2c3d ")), "0a1b2c3d");
        assert!(!is_unpinned(Some("0a1b2c3d")));
        let dir = temp_dir("profile-id");
        assert_eq!(account_dir(&dir, Some(CodingAgent::Claude), None), None);
        assert_eq!(account_dir(&dir, Some(CodingAgent::Claude), Some("system")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn create_list_remove_round_trip_with_no_names() {
        let dir = temp_dir("crud");
        assert!(list(&dir, CodingAgent::Claude).is_empty(), "the ambient login is never a profile");
        assert_eq!(active_profile(&dir, CodingAgent::Claude), None);

        let work = create(&dir, CodingAgent::Claude).unwrap();
        assert!(valid_id(&work.id), "{}", work.id);
        assert!(!work.created_at.is_empty());
        assert_eq!(work.last_login_at, None);
        let home = create(&dir, CodingAgent::Claude).unwrap();
        assert_ne!(work.id, home.id);

        let listed = list(&dir, CodingAgent::Claude);
        assert_eq!(
            listed.iter().map(|profile| profile.id.as_str()).collect::<Vec<_>>(),
            vec![work.id.as_str(), home.id.as_str()]
        );
        let work_dir = profile_dir(&dir, CodingAgent::Claude, &work.id).unwrap();
        assert!(work_dir.is_dir());
        assert_eq!(work_dir, dir.join("agents").join("claude").join(&work.id));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&work_dir).unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert!(get(&dir, CodingAgent::Claude, &home.id).is_some());
        // Codex has its own index — nothing leaks across agents.
        assert!(list(&dir, CodingAgent::Codex).is_empty());
        // Nothing name-shaped is written.
        let raw = std::fs::read_to_string(index_path(&dir, CodingAgent::Claude)).unwrap();
        assert!(!raw.contains("label"), "{raw}");

        remove(&dir, CodingAgent::Claude, &work.id).unwrap();
        assert!(!work_dir.exists());
        assert_eq!(list(&dir, CodingAgent::Claude).len(), 1);
        assert_eq!(profile_dir(&dir, CodingAgent::Claude, &work.id), None);
        assert!(remove(&dir, CodingAgent::Claude, &work.id).is_err(), "already gone");
        // A path-shaped id never becomes a directory lookup.
        assert_eq!(profile_dir(&dir, CodingAgent::Claude, "../etc"), None);
        assert_eq!(account_dir(&dir, None, Some("0a1b2c3d")), None, "external agent");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-1794 — a claude login's conversations live in the device's one
    /// store: a new profile links into it, and "Remove account" deletes the
    /// login and never the conversations. Codex keeps its own dir.
    #[test]
    fn claude_profiles_share_one_store_that_outlives_a_removed_login() {
        use eagent::claude_store::{is_linked, STORE_ENTRIES};
        let dir = temp_dir("store");
        let a = create(&dir, CodingAgent::Claude).unwrap();
        let b = create(&dir, CodingAgent::Claude).unwrap();
        let a_dir = profile_dir(&dir, CodingAgent::Claude, &a.id).unwrap();
        let b_dir = profile_dir(&dir, CodingAgent::Claude, &b.id).unwrap();
        for entry in STORE_ENTRIES {
            assert!(is_linked(&a_dir, entry), "{entry}");
            assert!(is_linked(&b_dir, entry), "{entry}");
        }
        let transcript = a_dir.join("projects").join("-repo").join("s1.jsonl");
        std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        std::fs::write(&transcript, "{}\n").unwrap();
        std::fs::write(a_dir.join(".credentials.json"), "secret").unwrap();
        // B sees A's conversation.
        assert!(b_dir.join("projects").join("-repo").join("s1.jsonl").is_file());

        remove(&dir, CodingAgent::Claude, &a.id).unwrap();
        assert!(!a_dir.exists(), "the login is gone, credential included");
        assert_eq!(
            std::fs::read_to_string(b_dir.join("projects").join("-repo").join("s1.jsonl")).unwrap(),
            "{}\n"
        );

        let codex = create(&dir, CodingAgent::Codex).unwrap();
        let codex_dir = profile_dir(&dir, CodingAgent::Codex, &codex.id).unwrap();
        assert!(std::fs::read_dir(&codex_dir).unwrap().next().is_none(), "codex: no links");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-1794 — a sign-in's staging dir becomes a LINKED profile; a
    /// conversation it already holds merges into the store.
    #[test]
    fn an_adopted_login_links_and_merges_what_it_holds() {
        let dir = temp_dir("adopt-store");
        let staging = staging_dir(&dir, CodingAgent::Claude).unwrap();
        std::fs::create_dir_all(staging.join("projects").join("-repo")).unwrap();
        std::fs::write(staging.join("projects").join("-repo").join("s.jsonl"), "x\n").unwrap();
        std::fs::write(staging.join(".credentials.json"), "secret").unwrap();
        let adopted = adopt_dir(&dir, CodingAgent::Claude, &staging).unwrap();
        let adopted_dir = profile_dir(&dir, CodingAgent::Claude, &adopted.id).unwrap();
        assert!(eagent::claude_store::is_linked(&adopted_dir, "projects"));
        let store = eagent::claude_store::store_entry(&agent_root(&dir, CodingAgent::Claude), "projects");
        assert!(store.join("-repo").join("s.jsonl").is_file());
        assert_eq!(std::fs::read_to_string(adopted_dir.join(".credentials.json")).unwrap(), "secret");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-1794 B2 — the start-time migration over real profile rows.
    #[test]
    fn the_start_migration_moves_existing_profiles_onto_the_store() {
        let dir = temp_dir("migrate");
        let a = create(&dir, CodingAgent::Claude).unwrap();
        let a_dir = profile_dir(&dir, CodingAgent::Claude, &a.id).unwrap();
        // An OLD layout: a real projects dir.
        eagent::claude_store::unlink_store(&a_dir).unwrap();
        std::fs::create_dir_all(a_dir.join("projects").join("-repo")).unwrap();
        std::fs::write(a_dir.join("projects").join("-repo").join("s.jsonl"), "x\n").unwrap();
        assert!(!eagent::claude_store::is_linked(&a_dir, "projects"));
        let report = migrate_claude_store(&dir);
        assert_eq!(report.linked, vec![a.id.clone()]);
        assert!(eagent::claude_store::is_linked(&a_dir, "projects"));
        assert!(a_dir.join("projects").join("-repo").join("s.jsonl").is_file());
        assert!(migrate_claude_store(&dir).is_noop());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A legacy index (labels, a `system` row, `ambientHidden`) reads as its
    /// real profile dirs, and the next write drops every legacy key.
    #[test]
    fn a_legacy_index_reads_its_dirs_and_drops_labels_on_the_next_write() {
        let dir = temp_dir("legacy");
        let real = create(&dir, CodingAgent::Claude).unwrap();
        let path = index_path(&dir, CodingAgent::Claude);
        let raw = format!(
            r#"{{"ambientHidden":true,"profiles":[{{"id":"system","label":"Evil","createdAt":""}},{{"id":"{}","label":"Real","createdAt":"x"}},{{"id":"ffffffff","label":"Ghost","createdAt":"x"}},{{"id":"../../x","label":"Path","createdAt":"x"}}]}}"#,
            real.id
        );
        std::fs::write(&path, raw).unwrap();
        let listed = list(&dir, CodingAgent::Claude);
        assert_eq!(listed.len(), 1, "{listed:?}");
        assert_eq!(listed[0].id, real.id);
        note_last_used(&dir, CodingAgent::Claude, &real.id).unwrap();
        let rewritten = std::fs::read_to_string(&path).unwrap();
        assert!(!rewritten.contains("label"), "{rewritten}");
        assert!(!rewritten.contains("ambientHidden"), "{rewritten}");
        assert!(!rewritten.contains("system"), "{rewritten}");
        // A corrupt file reads as "no profiles", never a panic.
        std::fs::write(&path, "{{{").unwrap();
        assert!(list(&dir, CodingAgent::Claude).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn active_profile_falls_back_to_the_first_and_follows_removal() {
        let dir = temp_dir("active");
        assert!(note_last_used(&dir, CodingAgent::Codex, "deadbeef").is_err());
        let work = create(&dir, CodingAgent::Codex).unwrap();
        let home = create(&dir, CodingAgent::Codex).unwrap();
        assert_eq!(active_profile(&dir, CodingAgent::Codex), Some(work.id.clone()));
        note_last_used(&dir, CodingAgent::Codex, &home.id).unwrap();
        assert_eq!(active_profile(&dir, CodingAgent::Codex), Some(home.id.clone()));
        assert_eq!(
            config_env(&dir, CodingAgent::Codex, Some(&home.id)).unwrap().0,
            "CODEX_HOME"
        );
        assert_eq!(config_env(&dir, CodingAgent::Codex, Some("system")), None);
        assert_eq!(config_env(&dir, CodingAgent::Codex, None), None);
        remove(&dir, CodingAgent::Codex, &home.id).unwrap();
        assert_eq!(active_profile(&dir, CodingAgent::Codex), Some(work.id.clone()));
        // An unpinned id clears the pointer.
        note_last_used(&dir, CodingAgent::Codex, "system").unwrap();
        assert_eq!(active_profile(&dir, CodingAgent::Codex), Some(work.id.clone()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sign-in's staging dir sits beside the profiles, never listed, and is
    /// adopted as a NEW profile under a fresh id with its files.
    #[test]
    fn a_staging_dir_is_never_listed_and_is_adopted_whole() {
        let dir = temp_dir("staging");
        let staging = staging_dir(&dir, CodingAgent::Claude).unwrap();
        assert!(staging
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(STAGING_PREFIX));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&staging).unwrap().permissions().mode() & 0o777, 0o700);
        }
        std::fs::write(staging.join(".credentials.json"), "{}").unwrap();
        assert!(list(&dir, CodingAgent::Claude).is_empty());
        let adopted = adopt_dir(&dir, CodingAgent::Claude, &staging).unwrap();
        assert!(!staging.exists());
        let home = profile_dir(&dir, CodingAgent::Claude, &adopted.id).unwrap();
        assert!(home.join(".credentials.json").is_file());
        assert_eq!(list(&dir, CodingAgent::Claude).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Commit-by-email: the probe wins, `emails.json` fills in for a
    /// signed-out profile, the compare is trimmed and case-insensitive, and a
    /// commit stamps `lastLoginAt` + remembers the address.
    #[test]
    fn a_login_finds_its_profile_by_email_and_stamps_it() {
        let dir = temp_dir("by-email");
        let agent = CodingAgent::Claude;
        let a = create(&dir, agent).unwrap();
        let b = create(&dir, agent).unwrap();
        assert_eq!(find_by_email(&dir, agent, "a@acme.test", |_| None), None);
        stamp_login(&dir, agent, &a.id, Some("a@acme.test")).unwrap();
        assert!(get(&dir, agent, &a.id).unwrap().last_login_at.is_some());
        assert_eq!(get(&dir, agent, &b.id).unwrap().last_login_at, None);
        assert_eq!(known_email(&dir, agent, &a.id).as_deref(), Some("a@acme.test"));
        assert_eq!(
            find_by_email(&dir, agent, "  A@Acme.Test ", |_| None),
            Some(a.id.clone())
        );
        // What the CLI says now beats the memory.
        let b_id = b.id.clone();
        let probe = |id: &str| (id == b_id).then(|| "a@acme.test".to_string());
        let moved = |id: &str| (id == a.id).then(|| "c@acme.test".to_string()).or_else(|| probe(id));
        assert_eq!(find_by_email(&dir, agent, "a@acme.test", moved), Some(b.id.clone()));
        assert!(stamp_login(&dir, agent, "deadbeef", None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_signed_out_login_keeps_the_email_it_last_answered_with() {
        use crate::agent_accounts::{AgentAccount, AgentAccounts, AgentProfileEntry};
        let dir = temp_dir("emails");
        let home = create(&dir, CodingAgent::Claude).unwrap();
        let work = create(&dir, CodingAgent::Claude).unwrap();
        let build = |signed_in: bool, email: Option<&str>| {
            let mut accounts = AgentAccounts::new();
            accounts.insert(
                "claude".into(),
                AgentAccount {
                    signed_in,
                    email: email.map(str::to_string),
                    profiles: vec![
                        AgentProfileEntry {
                            id: home.id.clone(),
                            signed_in,
                            email: email.map(str::to_string),
                            active: true,
                            ..AgentProfileEntry::default()
                        },
                        AgentProfileEntry {
                            id: work.id.clone(),
                            signed_in,
                            email: email.map(|_| "w@acme.test".to_string()),
                            ..AgentProfileEntry::default()
                        },
                    ],
                    ..AgentAccount::default()
                },
            );
            accounts
        };
        let mut seen = build(true, Some("dev@acme.test"));
        remember_emails(&dir, &mut seen);
        let mut out = build(false, None);
        remember_emails(&dir, &mut out);
        let claude = &out["claude"];
        assert!(!claude.signed_in);
        assert_eq!(claude.email.as_deref(), Some("dev@acme.test"));
        assert_eq!(claude.profiles[0].email.as_deref(), Some("dev@acme.test"));
        assert_eq!(claude.profiles[1].email.as_deref(), Some("w@acme.test"));

        // A removed profile takes its memory along.
        remove(&dir, CodingAgent::Claude, &work.id).unwrap();
        let mut after = build(false, None);
        remember_emails(&dir, &mut after);
        assert_eq!(after["claude"].profiles[1].email, None);
        assert_eq!(after["claude"].profiles[0].email.as_deref(), Some("dev@acme.test"));
    }

    /// A launch NEVER runs outside a profile: a named one is kept (signed in
    /// or not), else the last used one unless signed out, else the first
    /// other that is not, else none. An unpinned or stale slot is unnamed.
    #[test]
    fn a_launch_lands_on_a_profile_or_on_nothing() {
        let dir = temp_dir("launch");
        let agent = CodingAgent::Claude;
        assert_eq!(launch_account(&dir, agent, None), None, "no profile, no launch");
        let work = create(&dir, agent).unwrap();
        let home = create(&dir, agent).unwrap();
        // Nothing used yet: the first profile.
        assert_eq!(launch_account(&dir, agent, None), Some(work.id.clone()));
        assert_eq!(launch_account(&dir, agent, Some("system".into())), Some(work.id.clone()));
        assert_eq!(launch_account(&dir, agent, Some("deadbeef".into())), Some(work.id.clone()));
        note_last_used(&dir, agent, &home.id).unwrap();
        assert_eq!(
            resolve_launch_account(&dir, agent, None, |_| false),
            LaunchAccount { account: Some(home.id.clone()), named: false }
        );
        // Named: kept and pinned, whatever its sign-in state.
        assert_eq!(
            resolve_launch_account(&dir, agent, Some(work.id.clone()), |_| true),
            LaunchAccount { account: Some(work.id.clone()), named: true }
        );
        // The last used one signed out: the next one that is not.
        let home_out = |id: &str| id == home.id;
        assert_eq!(
            resolve_launch_account(&dir, agent, None, home_out).account,
            Some(work.id.clone())
        );
        // Every profile signed out: nothing (the gate refuses).
        assert_eq!(resolve_launch_account(&dir, agent, None, |_| true).account, None);
        // A sign-out forgets the pointer only when it named that profile.
        forget_last_used(&dir, agent, &work.id).unwrap();
        assert_eq!(launch_account(&dir, agent, None), Some(home.id.clone()));
        forget_last_used(&dir, agent, &home.id).unwrap();
        assert_eq!(launch_account(&dir, agent, None), Some(work.id.clone()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
