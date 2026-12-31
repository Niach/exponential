//! EXP-637 — the on-disk record of the sessions this install launched
//! (`<data_dir>/runs.json`), so a session whose agent process is gone can
//! be RESUMED: the row id alone says nothing about which agent ran, where,
//! on what branch, or with which options. EXP-1292: one record per
//! `sessions` row, keyed by its id — a message waking an idle session
//! re-spawns the SAME row's agent CLI from it (no new row, no resume chain).
//!
//! Deliberately its OWN file, not an extension of
//! `coding-session-registry.json`: that one has a byte contract shared with
//! the CLI's crash reconcile (`cli/src/registry.rs` + `ui/src/
//! session_registry.rs` round-trip each other's entries), and adding fields
//! there would be silently dropped by whichever side rewrites first. This
//! file is written and read by the SAME struct on both hosts.
//!
//! gpui-free and dependency-light on purpose — the desktop app and the
//! headless CLI daemon both record into it and both resume out of it.
//!
//! Everything here is best-effort: a corrupt or missing file simply means
//! "no resumable runs", never a failed launch.
//!
//! EXP-886: records are kept FOREVER by default, uncapped. The only thing
//! that ever expires one is the per-device "Keep session history" setting
//! ([`crate::session_retention`]), applied by [`prune_older_than`] at boot
//! and when the window shrinks. Age alone never made a record useless: a
//! resume re-creates a reclaimed worktree from the recorded branch
//! ([`RunRecord::workspace_reclaimed`]), and a garbage-collected agent
//! transcript degrades to a fresh session on the same workspace.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::agent::CodingAgent;

/// Serializes every load-modify-save, exactly like the session registry:
/// the trigger host records on its own threads while the cleanup path
/// removes concurrently.
static LOCK: Mutex<()> = Mutex::new(());

/// The registry's read-modify-write section, held for one whole operation.
///
/// EXP-766: the process mutex alone was never enough. The desktop app and the
/// CLI daemon share ONE data dir (REV-20), so two hosts could load the same
/// file, each append their own record and each write it back — the second
/// rename silently dropping the first's run. The advisory `flock` on a
/// sibling `runs.json.lock` makes the section machine-wide. It is a separate
/// file on purpose: `runs.json` itself is replaced by rename, so a lock taken
/// on it would guard an unlinked inode.
///
/// Non-unix keeps the in-process mutex only — there is no flock without a new
/// dependency, and the shared-data-dir deployment is unix.
struct RegistryGuard {
    _process: std::sync::MutexGuard<'static, ()>,
    #[cfg(unix)]
    file: Option<std::fs::File>,
}

#[cfg(unix)]
impl Drop for RegistryGuard {
    fn drop(&mut self) {
        use std::os::unix::io::AsRawFd;
        if let Some(file) = self.file.as_ref() {
            // SAFETY: our own open fd; LOCK_UN cannot fail meaningfully here
            // (closing the file would release it anyway).
            unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
        }
    }
}

fn locked(data_dir: &Path) -> RegistryGuard {
    // #EXP-2653: machine-wide (a flock the engines and the CLI daemon take
    // across a whole-file rewrite and its fsync).
    let _wait = main_wait::wait("run_registry");
    let process = match LOCK.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    #[cfg(unix)]
    {
        let file = open_lock_file(data_dir);
        RegistryGuard {
            _process: process,
            file,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = data_dir;
        RegistryGuard { _process: process }
    }
}

/// Open `runs.json.lock` and take it exclusively, blocking until it is ours.
/// Every failure degrades to the in-process mutex (`None`): a read-only data
/// dir must not make recording impossible.
#[cfg(unix)]
fn open_lock_file(data_dir: &Path) -> Option<std::fs::File> {
    use std::os::unix::io::AsRawFd;
    let _ = std::fs::create_dir_all(data_dir);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data_dir.join("runs.json.lock"))
        .ok()?;
    loop {
        // SAFETY: our own open fd.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0 {
            return Some(file);
        }
        // A signal interrupted the wait — keep waiting; anything else means
        // the filesystem cannot lock (some network mounts), so carry on
        // without it.
        if std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
            return None;
        }
    }
}

/// Which kind of session tree root the recorded session belongs to
/// (EXP-1292, `sessions.kind`): a chat (children included) or a team
/// agent's channel, which never ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunKind {
    Thread,
    Agent,
}

impl RunKind {
    /// The row's kind (NEW-2: derived from `agent_id`, never the legacy
    /// `kind` shim; anything but an agent's conversation = a chat; the wire value stays `thread`).
    pub fn of(row: &runner_core::WorkItem) -> Self {
        if row.is_agent() {
            Self::Agent
        } else {
            Self::Thread
        }
    }

    /// The contract kind string.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Thread => domain::contract::SESSION_KIND_THREAD,
            Self::Agent => domain::contract::SESSION_KIND_AGENT,
        }
    }

    /// EXP-1341: the kind's traits (`domain::session_kind`); behaviour
    /// branches on these, never on the variant.
    pub fn traits(self) -> domain::session_kind::SessionTraits {
        domain::session_kind::session_traits(Some(self.as_str()))
    }

    /// A persistent session (never ends; revived by its device).
    pub fn is_persistent(self) -> bool {
        self.traits().persistent
    }
}

/// Everything a resume needs about one session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord {
    /// The `sessions` row id — the record's primary key.
    pub session_id: String,
    pub account_id: String,
    pub agent: CodingAgent,
    pub kind: RunKind,
    #[serde(default)]
    pub team_id: String,
    /// The root's linked issue identifiers at launch (`EXP-42`), link order;
    /// they name the record ([`Self::display_name`]). Empty for a session
    /// with no issue.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<String>,
    /// What the session was called at launch (`launcher::session_label`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The spawn cwd — a session worktree or a scratch dir.
    pub cwd: PathBuf,
    /// The clone the worktree hangs off; `None` on repo-less scratch runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone: Option<PathBuf>,
    /// `owner/name` — resolves the repo for the resume's token mint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// The team `repositories` row id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
    /// The session's branch (`exp/<IDENTIFIER>` / `exp/session-<id8>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// What the branch was cut from (`origin/<base_branch>`; a child's is
    /// its parent's branch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    /// EXP-443 identity pins — the strongest resume handles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_originator: Option<String>,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub effort: String,
    /// EXP-746: which engine ran it. EXP-773 left ONE
    /// ([`crate::launcher::ACP_TRANSPORT`]) and the field stays on the
    /// record so an older reader still parses it. A pre-773 `"pty"` value
    /// (and a missing one) means the run has no ACP session id to reopen —
    /// see [`RunRecord::is_acp`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    /// EXP-746: the ACP `sessionId` `session/load` takes — upserted by the
    /// engine once `session/new` answers (this file is written at PREPARE
    /// time, before any handshake).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acp_session_id: Option<String>,
    /// EXP-746: what the ADAPTER reports underneath (claude's stream-json
    /// session id, codex's thread id). The EXP-443 pins above stay the
    /// PTY-side truth; this is the ACP-side one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_native_session_id: Option<String>,
    /// EXP-758: the ACP child's pid and the pid of the host process that
    /// spawned it, written by the engine at spawn and CLEARED by its end
    /// sequence. A record still carrying both while its host is dead names
    /// an orphan (Cmd-Q with a live codex run) for
    /// [`crate::reaper::reap_recorded`] on the next start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acp_child_pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_pid: Option<u32>,
    /// Unix seconds — the retention prune's key ([`prune_older_than`]).
    pub recorded_at: u64,
    /// Every field of this entry this build does not know — the desktop app
    /// and the CLI daemon share the file and update independently, so a
    /// record a NEWER build widened must survive an older host's
    /// load-modify-save byte-for-byte instead of being re-serialized without
    /// it. Sorted so the rewritten JSON stays stable.
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, serde_json::Value>,
}

/// EXP-792: the [`RunRecord::extra`] key carrying the launch's team MCP
/// server picks (`mcp_servers` row ids, pick order) — a resume re-resolves
/// them against the CURRENT secret store, so a rotated token is picked up
/// and a server that lost its credential refuses the resume by name. Rides
/// `extra` rather than a declared field so an older host round-trips it
/// untouched.
pub const MCP_SERVER_IDS_KEY: &str = "mcpServerIds";

impl RunRecord {
    /// EXP-792: the recorded team MCP server ids (empty when none, or when
    /// the entry is not the string array this build writes).
    pub fn mcp_server_ids(&self) -> Vec<String> {
        self.extra
            .get(MCP_SERVER_IDS_KEY)
            .and_then(|value| value.as_array())
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| id.as_str())
                    .filter(|id| !id.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// EXP-792: record the pick. An empty pick REMOVES the key, so a run
    /// without servers serializes exactly as before.
    pub fn set_mcp_server_ids(&mut self, ids: &[String]) {
        self.extra.remove(MCP_SERVER_IDS_KEY);
        self.extra.extend(mcp_server_ids_extra(ids));
    }
}

/// EXP-792: the [`RunRecord::extra`] entries a pick writes — empty for an
/// empty pick. The ONE writer of [`MCP_SERVER_IDS_KEY`]; the launcher seeds a
/// fresh record's `extra` from it.
pub fn mcp_server_ids_extra(ids: &[String]) -> BTreeMap<String, serde_json::Value> {
    let mut extra = BTreeMap::new();
    if !ids.is_empty() {
        extra.insert(
            MCP_SERVER_IDS_KEY.to_string(),
            serde_json::Value::Array(
                ids.iter().map(|id| serde_json::Value::String(id.clone())).collect(),
            ),
        );
    }
    extra
}

/// #EXP-1658: the [`RunRecord::extra`] key carrying the session's team skill
/// pick the launch resolved (sorted ids). Rides `extra` like
/// [`MCP_SERVER_IDS_KEY`], so an older host round-trips it untouched.
pub const SKILL_IDS_KEY: &str = "skillIds";

impl RunRecord {
    /// #EXP-1658: the recorded skill ids (empty when none).
    pub fn skill_ids(&self) -> Vec<String> {
        self.extra
            .get(SKILL_IDS_KEY)
            .and_then(|value| value.as_array())
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| id.as_str())
                    .filter(|id| !id.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// #EXP-1658: record the pick; an empty one REMOVES the key.
    pub fn set_skill_ids(&mut self, ids: &[String]) {
        self.extra.remove(SKILL_IDS_KEY);
        self.extra.extend(skill_ids_extra(ids));
    }
}

/// #EXP-1658: the [`RunRecord::extra`] entries a skill pick writes (empty
/// for an empty pick).
pub fn skill_ids_extra(ids: &[String]) -> BTreeMap<String, serde_json::Value> {
    let mut extra = BTreeMap::new();
    if !ids.is_empty() {
        extra.insert(
            SKILL_IDS_KEY.to_string(),
            serde_json::Value::Array(ids.iter().map(|id| serde_json::Value::String(id.clone())).collect()),
        );
    }
    extra
}

/// EXP-792 (EXP-747 B7): the [`RunRecord::extra`] key carrying the run's
/// agent ACCOUNT PROFILE id — a resume must reopen the SAME config dir
/// (credentials, trust flags, codex rollouts). Absent on a legacy record
/// that ran on the retired ambient login.
pub const ACCOUNT_KEY: &str = "account";

impl RunRecord {
    /// EXP-792: the recorded account profile; `None` = a legacy record (the
    /// retired ambient login), which resumes on the device's resolved one.
    pub fn account(&self) -> Option<String> {
        self.extra
            .get(ACCOUNT_KEY)
            .and_then(|value| value.as_str())
            .filter(|id| !crate::agent_profiles::is_unpinned(Some(id)))
            .map(|id| id.trim().to_string())
    }

    /// EXP-792: record (or, for an unpinned slot, clear) the profile.
    pub fn set_account(&mut self, account: Option<&str>) {
        self.extra.remove(ACCOUNT_KEY);
        self.extra.extend(account_extra(account));
    }

    /// EXP-849: the synced `sessions.account` this run last honored, as a
    /// profile id (`""` = the row named none). A start pick or a rotation
    /// may run the session on ANOTHER login than the row names; only a row
    /// that moves past this value is a person's switch. A record written
    /// before the key existed honors the login it ran on.
    pub fn honored_row_account(&self) -> String {
        match self.extra.get(ROW_ACCOUNT_KEY).and_then(|value| value.as_str()) {
            Some(id) => crate::agent_profiles::profile_id(Some(id)),
            None => crate::agent_profiles::profile_id(self.account().as_deref()),
        }
    }

    /// EXP-849: stamp the row's account the run was (re)launched for.
    pub fn set_honored_row_account(&mut self, row_account: Option<&str>) {
        self.extra.insert(
            ROW_ACCOUNT_KEY.to_string(),
            serde_json::Value::String(crate::agent_profiles::profile_id(row_account)),
        );
    }
}

impl RunRecord {
    /// #EXP-2863: the repository the chat's worktree works against since its
    /// board moved there ([`crate::follow_repository`]); `None` = the
    /// recorded one ([`Self::repository_id`], which the shared checkout and
    /// its credentials stay on).
    pub fn followed_repository(&self) -> Option<&str> {
        self.extra.get(FOLLOWED_REPOSITORY_KEY).and_then(|value| value.as_str())
    }

    pub fn set_followed_repository(&mut self, repository_id: Option<&str>) {
        match repository_id {
            Some(id) => self.extra.insert(FOLLOWED_REPOSITORY_KEY.to_string(), serde_json::Value::String(id.to_string())),
            None => self.extra.remove(FOLLOWED_REPOSITORY_KEY),
        };
    }
}

/// The [`RunRecord::extra`] key of [`RunRecord::followed_repository`].
const FOLLOWED_REPOSITORY_KEY: &str = "followed_repository";

/// EXP-849: the [`RunRecord::extra`] key of [`RunRecord::honored_row_account`].
pub const ROW_ACCOUNT_KEY: &str = "row_account";

/// EXP-792: the `extra` entry an account pick writes — empty for an
/// unpinned slot.
pub fn account_extra(account: Option<&str>) -> BTreeMap<String, serde_json::Value> {
    let mut extra = BTreeMap::new();
    if !crate::agent_profiles::is_unpinned(account) {
        if let Some(id) = account {
            extra.insert(
                ACCOUNT_KEY.to_string(),
                serde_json::Value::String(id.trim().to_string()),
            );
        }
    }
    extra
}

/// EXP-1051: the [`RunRecord::extra`] key carrying the run's MEASURED base
/// context — `{"tokens": <u64>, "model": "<string>"}`, written by the engine
/// once the agent reports its own count for the run's opening turn.
///
/// A resume re-enters a transcript whose base this launch never built, so the
/// predecessor's number is the only honest one to show; it rides `extra`
/// rather than a declared field so an older host round-trips it untouched.
pub const CONTEXT_BASE_KEY: &str = "contextBase";

impl RunRecord {
    /// EXP-1051: the recorded base context; `None` when the run never got
    /// one, and for an entry this build cannot parse — a carried base is a
    /// hint, never a gate.
    pub fn context_base(&self) -> Option<crate::context_layout::CarriedBase> {
        let value = self.extra.get(CONTEXT_BASE_KEY)?;
        let tokens = value.get("tokens")?.as_u64()?;
        let model = value
            .get("model")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string();
        Some(crate::context_layout::CarriedBase { tokens, model })
    }

    /// EXP-1051: record (or, for `None`, clear) the measured base. Called
    /// through [`update`] by the engine.
    pub fn set_context_base(&mut self, base: Option<&crate::context_layout::CarriedBase>) {
        self.extra.remove(CONTEXT_BASE_KEY);
        self.extra.extend(context_base_extra(base));
    }
}

/// EXP-1051: the `extra` entry a measured base writes — empty when there is
/// none, so a record without one serializes exactly as before.
pub fn context_base_extra(
    base: Option<&crate::context_layout::CarriedBase>,
) -> BTreeMap<String, serde_json::Value> {
    let mut extra = BTreeMap::new();
    if let Some(base) = base {
        extra.insert(
            CONTEXT_BASE_KEY.to_string(),
            serde_json::json!({ "tokens": base.tokens, "model": base.model }),
        );
    }
    extra
}

/// EXP-1292: the [`RunRecord::extra`] key carrying the person message ids
/// the run's engine handed to the agent but could not report consumed
/// before it ended (`engine::outbox`). The next wake consumes them instead
/// of delivering them a second time.
pub const PENDING_CONSUMES_KEY: &str = "pendingConsumes";

/// EXP-1292: the [`RunRecord::extra`] key marking a run whose final
/// `ended` report never resolved — the next start's reconcile re-sends that
/// END. Without it a host-less run is reported `idle` (a crash, a suspend),
/// which keeps a chat resumable.
pub const UNREPORTED_END_KEY: &str = "unreportedEnd";

/// EXP-1330: on a `/btw` aside's record, the PARENT session it forked: its
/// cwd is the parent's, never its own to purge. NEW-8: nothing launches an
/// aside any more; a record left from an older build still reads here so
/// its end never purges the parent's dir.
pub const ASIDE_OF_KEY: &str = "asideOf";

impl RunRecord {
    /// EXP-1292: the owed consumes ([`PENDING_CONSUMES_KEY`]).
    pub fn pending_consumes(&self) -> Vec<String> {
        self.extra
            .get(PENDING_CONSUMES_KEY)
            .and_then(serde_json::Value::as_array)
            .map(|ids| {
                ids.iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// EXP-1292: replace the owed consumes (empty clears the key).
    pub fn set_pending_consumes(&mut self, ids: &[String]) {
        self.extra.remove(PENDING_CONSUMES_KEY);
        if !ids.is_empty() {
            self.extra.insert(PENDING_CONSUMES_KEY.to_string(), serde_json::json!(ids));
        }
    }

    /// EXP-1292: whether the run's final `ended` report is still owed
    /// ([`UNREPORTED_END_KEY`]).
    pub fn unreported_end(&self) -> bool {
        self.extra
            .get(UNREPORTED_END_KEY)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    }

    pub fn set_unreported_end(&mut self, owed: bool) {
        self.extra.remove(UNREPORTED_END_KEY);
        if owed {
            self.extra.insert(UNREPORTED_END_KEY.to_string(), serde_json::Value::Bool(true));
        }
    }

    /// EXP-1330: the parent session a `/btw` aside forked ([`ASIDE_OF_KEY`]).
    pub fn aside_of(&self) -> Option<&str> {
        self.extra.get(ASIDE_OF_KEY).and_then(serde_json::Value::as_str)
    }

    pub fn is_aside(&self) -> bool {
        self.aside_of().is_some()
    }

    pub fn set_aside_of(&mut self, parent: &str) {
        self.extra.insert(ASIDE_OF_KEY.to_string(), serde_json::Value::String(parent.to_string()));
    }
}

/// #EXP-1514: the [`RunRecord::extra`] key saying the session had an agent
/// space (its first `create_space`, `epilot::set_space_made_observer`): a
/// later first call that finds none says the space is new and empty.
pub const HAD_SPACE_KEY: &str = "hadSpace";

/// #EXP-1514: the [`RunRecord::extra`] key naming the host (its device id)
/// whose launch made the session a space run: that host keeps the space, and
/// only it adopts the space at its next start ([`space_sessions`]). The
/// desktop app and the daemon share this file and are two devices.
pub const SPACE_HOST_KEY: &str = "spaceHost";

impl RunRecord {
    /// #EXP-1514: [`HAD_SPACE_KEY`].
    pub fn had_space(&self) -> bool {
        self.extra.get(HAD_SPACE_KEY).and_then(serde_json::Value::as_bool).unwrap_or(false)
    }

    pub fn set_had_space(&mut self) {
        self.extra.insert(HAD_SPACE_KEY.to_string(), serde_json::Value::Bool(true));
    }

    /// #EXP-1514: [`SPACE_HOST_KEY`]; `None` = no host keeps a space for it.
    pub fn space_host(&self) -> Option<&str> {
        self.extra.get(SPACE_HOST_KEY).and_then(serde_json::Value::as_str)
    }

    /// `None` clears it (the session's launch is not a space run).
    pub fn set_space_host(&mut self, device_id: Option<&str>) {
        self.extra.remove(SPACE_HOST_KEY);
        if let Some(device_id) = device_id {
            self.extra.insert(SPACE_HOST_KEY.to_string(), serde_json::Value::String(device_id.to_string()));
        }
    }
}

/// #EXP-1514 (row 15): the sessions whose space the host `device_id` keeps,
/// by the run records (which outlive the host): what it adopts at its start
/// (`epilot::adopt_spaces`). Never another host's: the desktop app and the
/// daemon each adopt their own.
pub fn space_sessions(data_dir: &Path, device_id: &str) -> Vec<String> {
    let _guard = locked(data_dir);
    load(data_dir).into_iter().filter(|record| record.space_host() == Some(device_id)).map(|record| record.session_id).collect()
}

/// #EXP-1514: a session got its first agent space here
/// (`epilot::set_space_made_observer`): its record says so from now on.
pub fn note_space_made(data_dir: &Path, session_id: &str) {
    update(data_dir, session_id, |record| {
        if record.had_space() {
            return false;
        }
        record.set_had_space();
        true
    });
}

/// EXP-792: everything a fresh record's `extra` carries off the launch
/// options — the team server pick and the account profile.
pub fn launch_extra(ids: &[String], account: Option<&str>) -> BTreeMap<String, serde_json::Value> {
    let mut extra = mcp_server_ids_extra(ids);
    extra.extend(account_extra(account));
    extra
}

impl RunRecord {
    /// EXP-773: whether this run was recorded on the ACP engine, i.e.
    /// whether its `acpSessionId` can be re-entered with `session/load`. A
    /// missing value, the retired `"pty"` and an id this build does not know
    /// all answer `false` — the resume falls back to the agent's OWN handle
    /// ([`Self::agent_native_session_id`]) instead.
    pub fn is_acp(&self) -> bool {
        self.transport.as_deref() == Some(crate::launcher::ACP_TRANSPORT)
    }

    /// Whether the recorded workspace can still be resumed INTO. A
    /// repo-backed run with a recorded branch always can: its worktree is
    /// re-created on the way in ([`Self::workspace_reclaimed`]) — the prune
    /// reclaims a run worktree the moment its PR lands, and "resume after
    /// the merge" is the most ordinary follow-up there is. A branch-less
    /// repo-backed record (a pre-EXP-637 trunk-clone run) needs its dir,
    /// `.git` link included. EXP-1292: a repo-less session always can — the
    /// resume re-makes its scratch dir where it was (a team agent never
    /// ends, so its channel outlives any purge of the dir).
    pub fn resumable(&self) -> bool {
        if self.clone.is_none() {
            return true;
        }
        self.branch.is_some() || self.workspace_stands()
    }

    /// A repo-backed record whose worktree is gone (removed by the run
    /// cleanup or the prune once the branch landed, or gutted to a bare
    /// dir) but whose branch is recorded — the resume re-creates the
    /// worktree, cut fresh from `origin/<base>` when the branch is gone
    /// too, and tells the agent so.
    pub fn workspace_reclaimed(&self) -> bool {
        self.clone.is_some() && self.branch.is_some() && !self.workspace_stands()
    }

    fn workspace_stands(&self) -> bool {
        self.cwd.is_dir() && self.cwd.join(".git").exists()
    }

    /// What this record is CALLED wherever a resume is offered or narrated
    /// (tab titles, the ended strip): the issue's identifier, `EXP-42 +2`
    /// for several, else the title it launched under, else `Untitled`
    /// (EXP-1341: never a generic `Session`).
    pub fn display_name(&self) -> String {
        match self.issues.as_slice() {
            [] => self
                .title
                .clone()
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| domain::session_title::copy::UNTITLED.to_string()),
            [only] => only.clone(),
            [first, rest @ ..] => format!("{first} +{}", rest.len()),
        }
    }

    /// EXP-637: whether the recorded session owns the worktree it spawned in
    /// — i.e. may have it auto-removed when it ends ([`crate::run_cleanup`]).
    /// EXP-1292: a session with no issue of its own (`exp/session-<id8>`);
    /// an issue's worktree survives its session by design (the prune's).
    pub fn owns_run_worktree(&self) -> bool {
        self.issues.is_empty()
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn registry_path(data_dir: &Path) -> PathBuf {
    data_dir.join("runs.json")
}

/// The file split into what THIS build understands and what it does not.
/// Parsing is PER ENTRY: the desktop app and the CLI daemon share one data
/// dir and update independently, so a newer build widening [`RunKind`] (or
/// the record shape) writes entries this one cannot deserialize — as a
/// whole-file parse they would take every sibling record down with them, and
/// the next `record()` would rewrite the file with its single entry. Unknown
/// entries are instead carried verbatim in [`Registry::unknown`] through every
/// load-modify-save, so an older host never deletes a newer host's records.
///
/// The other half of that promise is [`RunRecord::extra`]: an entry this build
/// CAN parse but which carries fields it has never heard of keeps them too, so
/// a rewrite is not a silent downgrade of the newer host's record.
#[derive(Default)]
struct Registry {
    records: Vec<RunRecord>,
    unknown: Vec<serde_json::Value>,
}

/// Record keys this build DELETED (never keys it merely predates) — dropped
/// on load so [`RunRecord::extra`]'s forward-compat catch-all does not
/// resurrect them on every rewrite. `skipPermissions` went with EXP-690's
/// toggle; its `#[serde(skip_serializing)]` tombstone went with EXP-693.
/// `externalAgent` (EXP-746) named a user-declared external ACP agent; those
/// went with EXP-862, and every build that could still write the key is
/// below the client floor, so a record nobody purged merely loses it (its
/// declared env is where that agent's TOKEN sat). SLOP-3: `stack` (EXP-897)
/// and the EXP-1083 workflow membership (`workflowId`, `workflowNodeId`,
/// `workflowRole`) went with stacked runs and workflows; an old record that
/// carries them resumes as the plain issue or batch run it was. (An old
/// `planWorkflow`/`reviewNode`/`fixReviewFindings` entry no longer parses at
/// all and is carried verbatim as an unknown one until the retention prune.)
/// `ultracode` went with the mode (#EXP-2306).
const DEAD_KEYS: &[&str] = &[
    "skipPermissions",
    "externalAgent",
    "stack",
    "workflowId",
    "workflowNodeId",
    "workflowRole",
    "ultracode",
];

fn load_registry(data_dir: &Path) -> Registry {
    let Ok(raw) = std::fs::read_to_string(registry_path(data_dir)) else {
        return Registry::default();
    };
    let entries: Vec<serde_json::Value> = match serde_json::from_str(&raw) {
        Ok(entries) => entries,
        Err(err) => {
            log::warn!("run registry unreadable ({err}); starting empty");
            return Registry::default();
        }
    };
    let mut registry = Registry::default();
    for entry in entries {
        match RunRecord::deserialize(&entry) {
            Ok(mut record) => {
                // EXP-693: keys this build RETIRED are not keys it never heard
                // of — [`RunRecord::extra`] would otherwise carry a pre-0.15
                // `skipPermissions` through every rewrite forever.
                for dead in DEAD_KEYS {
                    record.extra.remove(*dead);
                }
                registry.records.push(record);
            }
            Err(err) => {
                log::debug!("run registry: keeping an entry this build cannot read ({err})");
                registry.unknown.push(entry);
            }
        }
    }
    registry
}

fn load(data_dir: &Path) -> Vec<RunRecord> {
    load_registry(data_dir).records
}

/// A field off an unknown entry — the only two this build reads out of one
/// (the upsert key and the retention key); everything else stays opaque.
fn entry_session_id(entry: &serde_json::Value) -> Option<&str> {
    entry.get("sessionId")?.as_str()
}

fn entry_recorded_at(entry: &serde_json::Value) -> Option<u64> {
    entry.get("recordedAt")?.as_u64()
}

/// EXP-757: the third key read off an unknown entry — the scratch sweep's
/// keep set must cover a live run a NEWER build recorded.
fn entry_cwd(entry: &serde_json::Value) -> Option<&str> {
    entry.get("cwd")?.as_str()
}

fn save(data_dir: &Path, registry: &Registry) {
    let path = registry_path(data_dir);
    let mut entries: Vec<serde_json::Value> = Vec::with_capacity(registry.records.len());
    for record in &registry.records {
        let Ok(value) = serde_json::to_value(record) else {
            return;
        };
        entries.push(value);
    }
    entries.extend(registry.unknown.iter().cloned());
    let Ok(json) = serde_json::to_string_pretty(&entries) else {
        return;
    };
    // EXP-766: a UNIQUE temp per write (pid + nanos, inside `write_atomic`).
    // The old fixed `runs.json.tmp` was one file two hosts wrote at once, so
    // one could rename the other's half-written bytes into place.
    let _ = api::atomic_file::write_atomic(&path, &json);
}

/// Upsert by `session_id` (a re-record of the same run replaces it). EXP-886:
/// nothing else is expired here — no TTL, no count cap; age-based removal is
/// [`prune_older_than`]'s alone.
pub fn record(data_dir: &Path, record: RunRecord) {
    let _guard = locked(data_dir);
    let mut registry = load_registry(data_dir);
    registry
        .records
        .retain(|old| old.session_id != record.session_id);
    // Unknown entries take the same upsert rule where they expose the key it
    // rides on, and are kept untouched where they don't.
    registry
        .unknown
        .retain(|entry| entry_session_id(entry) != Some(record.session_id.as_str()));
    registry.records.push(record);
    save(data_dir, &registry);
}

/// #EXP-1412: marks the entry [`prune_older_than`] leaves for a run that had
/// an agent session: no [`RunRecord`] (every build carries it as an unknown
/// entry, the next prune or a new record of the session drops it), only the
/// fact that the session did run ([`was_pruned`]).
const PRUNED_RUN_KEY: &str = "prunedRun";

/// #EXP-1412: the retention prune dropped this session's record of a run that
/// did start, so "no record" here does not mean it never ran.
pub fn was_pruned(data_dir: &Path, session_id: &str) -> bool {
    let _guard = locked(data_dir);
    load_registry(data_dir).unknown.iter().any(|entry| {
        entry_session_id(entry) == Some(session_id) && entry.get(PRUNED_RUN_KEY).and_then(serde_json::Value::as_bool) == Some(true)
    })
}

/// EXP-886: drop every record whose `recorded_at` is before `cutoff` (unix
/// seconds) — the "Keep session history" window, applied at boot and when
/// the setting shrinks. Unknown entries take the same rule where they expose
/// `recordedAt` and are kept untouched where they don't. A record whose HOST
/// is still alive is live work and is never dropped, however old. Returns how
/// many entries went; writes nothing when none did.
pub fn prune_older_than(data_dir: &Path, cutoff: u64) -> usize {
    let _guard = locked(data_dir);
    let mut registry = load_registry(data_dir);
    let before = registry.records.len() + registry.unknown.len();
    let mut started = Vec::new();
    registry.records.retain(|record| {
        let keep = record.recorded_at >= cutoff || record.host_pid.is_some_and(crate::process::is_alive);
        if !keep && crate::pickup::run_started(record) {
            started.push(record.session_id.clone());
        }
        keep
    });
    registry.unknown.retain(|entry| {
        let live = entry
            .get("hostPid")
            .and_then(serde_json::Value::as_u64)
            .is_some_and(|pid| u32::try_from(pid).is_ok_and(crate::process::is_alive));
        live || entry_recorded_at(entry).is_none_or(|at| at >= cutoff)
    });
    let removed = before - (registry.records.len() + registry.unknown.len());
    if removed > 0 {
        let now = now_secs();
        registry.unknown.extend(started.iter().map(|id| {
            serde_json::json!({ "sessionId": id, "recordedAt": now, PRUNED_RUN_KEY: true })
        }));
        save(data_dir, &registry);
        log::info!("run registry: pruned {removed} record(s) past the session history window");
    }
    removed
}

/// Mutate ONE record in place, under a single take of the section.
///
/// EXP-781: the read-modify-write a caller would otherwise spell as
/// [`get`] + [`record`] takes the lock TWICE, and anything can happen in the
/// gap — a concurrent [`remove_many`] (the scratch sweep's purge) drops the
/// record, and the `record` that follows puts it straight back, resurrecting
/// a run whose worktree is already gone.
///
/// `mutate` returns whether it changed anything; `false` writes nothing, and
/// so does a `session_id` with no record. Returns whether the file was
/// rewritten.
///
/// No expiry runs here either: this is an update of an existing entry, and
/// expiring neighbours under a caller that asked to touch one record would
/// make the purge race worse rather than better.
pub fn update(
    data_dir: &Path,
    session_id: &str,
    mutate: impl FnOnce(&mut RunRecord) -> bool,
) -> bool {
    let _guard = locked(data_dir);
    let mut registry = load_registry(data_dir);
    let Some(record) = registry
        .records
        .iter_mut()
        .find(|record| record.session_id == session_id)
    else {
        return false;
    };
    if !mutate(record) {
        return false;
    }
    save(data_dir, &registry);
    true
}

/// EXP-758: every record this build can read, oldest first. The orphan reaper
/// ([`crate::reaper::reap_recorded`]) is the caller — it has to look at ALL of
/// them, not one by one, and unknown entries are none of its business (a
/// newer build's record names pids only that build knows how to judge).
pub fn all(data_dir: &Path) -> Vec<RunRecord> {
    let _guard = locked(data_dir);
    load(data_dir)
}

pub fn get(data_dir: &Path, session_id: &str) -> Option<RunRecord> {
    let _guard = locked(data_dir);
    load(data_dir)
        .into_iter()
        .find(|record| record.session_id == session_id)
}

/// #PERF-22: the records as last parsed, keyed by the file's stamp (its
/// path, modification time and length).
type Parsed = (PathBuf, Option<std::time::SystemTime>, u64, std::sync::Arc<std::collections::HashMap<String, RunRecord>>);

static PARSED: Mutex<Option<Parsed>> = Mutex::new(None);

/// #PERF-22: [`get`] for a UI frame: no lock, no parse while the file stands.
/// `runs.json` grows to megabytes on a busy machine, and the session view
/// read it (under the registry's lock, which a sweep holds for long) on
/// every frame. The file is written by atomic rename ([`save`]), so a read
/// without the lock sees a whole file; one parse per change, process-wide.
///
/// #EDE-354: a change is re-parsed OFF the calling thread: the records as
/// last parsed answer until the new parse lands. The daemon rewrites the
/// 2.4 MB file on every run's start, end and update, and each rewrite cost
/// the UI thread's next frame 50-240 ms (the `[hang] … on
/// run_registry.cached` lines), a keystroke's frame among them. Only the
/// first read of a registry parses on the caller.
pub fn get_cached(data_dir: &Path, session_id: &str) -> Option<RunRecord> {
    let path = registry_path(data_dir);
    let (modified, len) = match std::fs::metadata(&path) {
        Ok(meta) => (meta.modified().ok(), meta.len()),
        Err(_) => return None,
    };
    let known = {
        let _wait = main_wait::wait("run_registry.cached");
        let parsed = PARSED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        parsed.as_ref().filter(|(at, _, _, _)| *at == path).map(|(_, when, size, records)| {
            let fresh = when.is_some() && *when == modified && *size == len;
            (fresh, records.clone())
        })
    };
    let records = match known {
        Some((fresh, records)) => {
            if !fresh {
                refresh_cached(data_dir);
            }
            records
        }
        None => parse_cached(data_dir, path, modified, len),
    };
    records.get(session_id).cloned()
}

/// A background re-parse of [`get_cached`]'s records is running.
static REFRESHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Parse `data_dir`'s registry (stamped `modified`/`len`, read before the
/// parse: a write meanwhile is the next refresh's) into [`PARSED`].
fn parse_cached(data_dir: &Path, path: PathBuf, modified: Option<std::time::SystemTime>, len: u64) -> std::sync::Arc<std::collections::HashMap<String, RunRecord>> {
    let records = std::sync::Arc::new(load(data_dir).into_iter().map(|record| (record.session_id.clone(), record)).collect());
    *PARSED.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((path, modified, len, std::sync::Arc::clone(&records)));
    records
}

/// [`parse_cached`] on a thread of its own, one at a time.
fn refresh_cached(data_dir: &Path) {
    use std::sync::atomic::Ordering;
    if REFRESHING.swap(true, Ordering::AcqRel) {
        return;
    }
    let data_dir = data_dir.to_path_buf();
    let spawned = std::thread::Builder::new().name("run-registry-parse".into()).spawn(move || {
        let path = registry_path(&data_dir);
        if let Ok(meta) = std::fs::metadata(&path) {
            parse_cached(&data_dir, path, meta.modified().ok(), meta.len());
        }
        REFRESHING.store(false, Ordering::Release);
    });
    if spawned.is_err() {
        REFRESHING.store(false, Ordering::Release);
    }
}

/// Test aid: wait for a running [`refresh_cached`].
#[cfg(test)]
fn settle_cached() {
    while REFRESHING.load(std::sync::atomic::Ordering::Acquire) {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// EXP-757: the recorded cwds of `session_ids` — the scratch sweep's keep
/// set. Reads unknown entries too: an older host must never sweep the live
/// scratch dir of a run a newer build recorded.
pub fn cwds_for(data_dir: &Path, session_ids: &[String]) -> Vec<PathBuf> {
    let _guard = locked(data_dir);
    let registry = load_registry(data_dir);
    let wanted = |id: &str| session_ids.iter().any(|wanted| wanted == id);
    let mut cwds: Vec<PathBuf> = registry
        .records
        .iter()
        .filter(|record| wanted(&record.session_id))
        .map(|record| record.cwd.clone())
        .collect();
    cwds.extend(
        registry
            .unknown
            .iter()
            .filter(|entry| entry_session_id(entry).is_some_and(wanted))
            .filter_map(|entry| entry_cwd(entry).map(PathBuf::from)),
    );
    cwds
}

/// EXP-766: the cwds of runs whose HOST process is still alive — the prune's
/// cross-process busy set. `busy_paths` only ever knew this process's tabs,
/// so a worktree driven by the sibling on the shared data dir (the CLI
/// daemon, a second desktop; REV-20) looked idle and could be removed under
/// a running agent. Unknown entries count too: a newer build's live run is
/// still live work.
///
/// A recycled pid can only make this set too BIG, which parks a worktree for
/// one pass — the safe direction, and [`crate::reaper`] clears the pids of
/// dead hosts at every start.
pub fn live_host_cwds(data_dir: &Path) -> Vec<PathBuf> {
    live_host_runs(data_dir).into_iter().map(|(_, cwd)| cwd).collect()
}

/// FEED-61: how many runs of `agent` with a LIVE host each account profile
/// is carrying right now. The start pick
/// weighs them: the usage cache only knows what a login has already spent,
/// not the runs currently drawing on it.
pub fn live_runs_per_account(
    data_dir: &Path,
    agent: CodingAgent,
) -> std::collections::BTreeMap<String, u32> {
    let _guard = locked(data_dir);
    let registry = load_registry(data_dir);
    live_account_counts(&registry.records, agent, crate::process::is_alive)
}

fn live_account_counts(
    records: &[RunRecord],
    agent: CodingAgent,
    alive: impl Fn(u32) -> bool,
) -> std::collections::BTreeMap<String, u32> {
    let mut counts = std::collections::BTreeMap::new();
    for record in records {
        // A legacy run on the retired ambient login spends no profile.
        if record.agent == agent && record.host_pid.is_some_and(&alive) {
            if let Some(profile) = record.account() {
                *counts.entry(profile).or_insert(0) += 1;
            }
        }
    }
    counts
}

/// [`live_host_cwds`] with the session id beside each cwd (empty when an
/// unknown entry has none) — FEED-53: a finished run's cleanup must tell
/// its OWN record (whose host clears its pid only at the end) from another
/// live run on the same worktree.
pub fn live_host_runs(data_dir: &Path) -> Vec<(String, PathBuf)> {
    let _guard = locked(data_dir);
    let registry = load_registry(data_dir);
    let mut runs: Vec<(String, PathBuf)> = registry
        .records
        .iter()
        .filter(|record| record.host_pid.is_some_and(crate::process::is_alive))
        .map(|record| (record.session_id.clone(), record.cwd.clone()))
        .collect();
    runs.extend(
        registry
            .unknown
            .iter()
            .filter(|entry| {
                entry
                    .get("hostPid")
                    .and_then(serde_json::Value::as_u64)
                    .is_some_and(|pid| u32::try_from(pid).is_ok_and(crate::process::is_alive))
            })
            .filter_map(|entry| {
                let cwd = entry_cwd(entry)?;
                let session = entry_session_id(entry).unwrap_or_default();
                Some((session.to_string(), PathBuf::from(cwd)))
            }),
    );
    runs
}

/// #EXP-2869: every session that ran from this data folder (its records,
/// unknown ones and the pruned markers). The sweeps read what is on the whole
/// MACHINE (`/proc`, the user manager's units); another daemon's sessions (its
/// own `EXP_DATA_DIR`, account or space) are not in here, and not ours to stop.
pub fn sessions_here(data_dir: &Path) -> std::collections::HashSet<String> {
    let _guard = locked(data_dir);
    let registry = load_registry(data_dir);
    registry
        .records
        .iter()
        .map(|record| record.session_id.clone())
        .chain(registry.unknown.iter().filter_map(entry_session_id).map(str::to_string))
        .collect()
}

/// #EXP-2351: the live host processes (the desktop app, the daemon) that
/// record runs here, each once.
pub fn live_host_pids(data_dir: &Path) -> Vec<u32> {
    let _guard = locked(data_dir);
    let registry = load_registry(data_dir);
    let mut pids: Vec<u32> = registry
        .records
        .iter()
        .filter_map(|record| record.host_pid)
        .chain(
            registry
                .unknown
                .iter()
                .filter_map(|entry| entry.get("hostPid").and_then(serde_json::Value::as_u64))
                .filter_map(|pid| u32::try_from(pid).ok()),
        )
        .filter(|pid| crate::process::is_alive(*pid))
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids
}

/// EXP-1292: the live session (its host process still alive) other than
/// `except` recorded on `branch` of `repository_id` on this machine — a
/// second chat on the same issue must not share its worktree.
pub fn live_branch_holder(
    data_dir: &Path,
    repository_id: &str,
    branch: &str,
    except: &str,
) -> Option<String> {
    let _guard = locked(data_dir);
    load(data_dir)
        .into_iter()
        .filter(|record| record.session_id != except)
        .filter(|record| record.repository_id.as_deref() == Some(repository_id))
        .filter(|record| record.branch.as_deref() == Some(branch))
        .find(|record| record.host_pid.is_some_and(crate::process::is_alive))
        .map(|record| record.session_id)
}

pub fn remove(data_dir: &Path, session_id: &str) {
    remove_many(data_dir, std::slice::from_ref(&session_id.to_string()));
}

/// [`remove`] for a batch of ids in ONE rewrite — the scratch sweep's
/// purge list (EXP-764). Known and unknown entries alike.
pub fn remove_many(data_dir: &Path, session_ids: &[String]) {
    if session_ids.is_empty() {
        return;
    }
    let _guard = locked(data_dir);
    let mut registry = load_registry(data_dir);
    let before = registry.records.len() + registry.unknown.len();
    registry
        .records
        .retain(|record| !session_ids.iter().any(|id| *id == record.session_id));
    registry.unknown.retain(|entry| {
        !entry_session_id(entry).is_some_and(|id| session_ids.iter().any(|wanted| wanted == id))
    });
    if registry.records.len() + registry.unknown.len() != before {
        save(data_dir, &registry);
    }
}

/// Every recorded session branch on `clone` that its session OWNS
/// ([`RunRecord::owns_run_worktree`]) — the prune's nomination list (EXP-637:
/// those worktrees are ours to reclaim, but git still has to confirm the
/// branch landed before anything is removed). An issue's worktree stays
/// governed by the prune's own prefix/keep policy, which a nomination would
/// bypass.
pub fn branches_for_clone(data_dir: &Path, clone: &Path) -> Vec<String> {
    let _guard = locked(data_dir);
    let mut branches: Vec<String> = load(data_dir)
        .into_iter()
        .filter(|record| record.clone.as_deref() == Some(clone))
        .filter(RunRecord::owns_run_worktree)
        .filter_map(|record| record.branch)
        .collect();
    branches.sort();
    branches.dedup();
    branches
}

/// A fully populated repo-backed record for tests in this crate (the scratch
/// sweep's tests need real records without restating the struct).
#[cfg(test)]
pub(crate) fn sample_record(session_id: &str) -> RunRecord {
    RunRecord {
        session_id: session_id.to_string(),
        account_id: "acc-1".to_string(),
        agent: CodingAgent::Claude,
        kind: RunKind::Thread,
        team_id: "ws-1".to_string(),
        issues: Vec::new(),
        title: Some("Code review".to_string()),
        cwd: PathBuf::from("/repos/owner/name.worktrees/session-1a2b3c4d"),
        clone: Some(PathBuf::from("/repos/owner/name")),
        repo: Some("owner/name".to_string()),
        repository_id: Some("repo-1".to_string()),
        branch: Some("exp/session-1a2b3c4d".to_string()),
        base_branch: Some("main".to_string()),
        claude_session_id: Some("cs-1".to_string()),
        codex_originator: None,
        model: "fable".to_string(),
        effort: "high".to_string(),
        recorded_at: now_secs(),
        extra: BTreeMap::new(),
        transport: None,
        acp_session_id: None,
        agent_native_session_id: None,
        acp_child_pid: None,
        host_pid: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "exp-run-registry-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// #EDE-354: a rewritten registry is re-parsed off the reader's thread:
    /// the read right after the write answers from the last parse, the
    /// next one (the parse landed) from the new file.
    #[test]
    fn a_rewritten_registry_is_parsed_off_the_readers_thread() {
        let dir = temp_dir("cached");
        record(&dir, sample_record("s-1"));
        assert!(get_cached(&dir, "s-1").is_some(), "the first read parses");
        record(&dir, sample_record("s-2"));
        assert!(get_cached(&dir, "s-2").is_none(), "the read after the write answers from the last parse");
        assert!(get_cached(&dir, "s-1").is_some());
        settle_cached();
        assert!(get_cached(&dir, "s-2").is_some(), "the parse landed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #EXP-1514: a session's first space lands on its record once and
    /// stays (an older host round-trips the keys untouched); the space host
    /// is set and cleared by the launches.
    #[test]
    fn had_space_and_the_space_host_ride_the_record() {
        let dir = temp_dir("had-space");
        record(&dir, sample_record("s-1"));
        assert!(!get(&dir, "s-1").unwrap().had_space());
        note_space_made(&dir, "s-1");
        note_space_made(&dir, "s-1");
        note_space_made(&dir, "no-record");
        let mut kept = get(&dir, "s-1").unwrap();
        assert!(kept.had_space());
        assert_eq!(kept.space_host(), None);
        kept.set_space_host(Some("dev-1"));
        record(&dir, kept.clone());
        assert_eq!(space_sessions(&dir, "dev-1"), ["s-1"]);
        assert!(space_sessions(&dir, "dev-2").is_empty());
        kept.set_space_host(None);
        record(&dir, kept);
        assert!(space_sessions(&dir, "dev-1").is_empty());
        assert!(get(&dir, "s-1").unwrap().had_space(), "had stays");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #EXP-2869: ours = ran from this folder, also once its record is
    /// pruned; another folder's session is not.
    #[test]
    fn sessions_here_are_this_data_folders_only() {
        let (dir, other) = (temp_dir("here"), temp_dir("here-other"));
        record(&dir, sample_record("s-1"));
        record(&other, sample_record("s-2"));
        std::fs::write(
            registry_path(&other),
            serde_json::json!([{ "sessionId": "s-old", "recordedAt": 1, PRUNED_RUN_KEY: true }]).to_string(),
        )
        .unwrap();
        assert_eq!(sessions_here(&dir), std::collections::HashSet::from(["s-1".to_string()]));
        assert_eq!(sessions_here(&other), std::collections::HashSet::from(["s-old".to_string()]));
        let none = temp_dir("here-none");
        assert!(sessions_here(&none).is_empty());
        for dir in [dir, other, none] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    fn sample(session_id: &str) -> RunRecord {
        sample_record(session_id)
    }

    #[test]
    fn round_trips_a_record() {
        let dir = temp_dir("round-trip");
        // EXP-781: ONE sample, compared against itself. `sample_record`
        // stamps `recorded_at: now_secs()`, so two calls that straddle a
        // second boundary are not equal — and a loaded workspace run puts
        // exactly that gap between the write and the assertion.
        let written = sample("sess-1");
        record(&dir, written.clone());
        assert_eq!(get(&dir, "sess-1").unwrap(), written);
        assert_eq!(get(&dir, "sess-nope"), None);
        remove(&dir, "sess-1");
        assert_eq!(get(&dir, "sess-1"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-781: `update` is the whole read-modify-write under ONE take of the
    /// section. A record that is gone is not recreated (which `get` + `record`
    /// would do, resurrecting a run a concurrent purge just removed), and a
    /// mutation that changed nothing writes nothing.
    #[test]
    fn update_mutates_in_place_and_never_resurrects() {
        let dir = temp_dir("update");
        record(&dir, sample("sess-1"));

        assert!(update(&dir, "sess-1", |record| {
            record.acp_session_id = Some("acp-42".to_string());
            true
        }));
        assert_eq!(
            get(&dir, "sess-1").unwrap().acp_session_id.as_deref(),
            Some("acp-42")
        );
        // The rest of the record is untouched.
        assert_eq!(get(&dir, "sess-1").unwrap().account_id, "acc-1");

        // A mutation that reports no change is a no-op.
        assert!(!update(&dir, "sess-1", |_| false));

        // The purge race: the record is gone by the time the update runs, and
        // the update must leave it gone.
        remove(&dir, "sess-1");
        assert!(!update(&dir, "sess-1", |record| {
            record.host_pid = Some(1);
            true
        }));
        assert_eq!(get(&dir, "sess-1"), None);

        // A sibling record is never touched by another's update.
        record(&dir, sample("sess-a"));
        let sibling = sample("sess-b");
        record(&dir, sibling.clone());
        assert!(update(&dir, "sess-a", |record| {
            record.host_pid = Some(7);
            true
        }));
        assert_eq!(get(&dir, "sess-b").unwrap(), sibling);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-746: an ACP run round-trips its transport and both session ids,
    /// and a record without them still reads as a terminal run — the four
    /// fields are skip-none, so a PTY record's JSON is byte-unchanged.
    #[test]
    fn an_acp_record_round_trips() {
        let dir = temp_dir("acp-record");
        let mut acp = sample("sess-acp");
        acp.transport = Some("acp".to_string());
        acp.acp_session_id = Some("acp-42".to_string());
        acp.agent_native_session_id = Some("claude-99".to_string());
        record(&dir, acp.clone());
        let loaded = get(&dir, "sess-acp").expect("record");
        assert_eq!(loaded, acp);
        assert!(loaded.is_acp());

        // A pre-773 record carries none of the four keys at all.
        record(&dir, sample("sess-pty"));
        let entries: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(registry_path(&dir)).unwrap()).unwrap();
        let pty = entries
            .iter()
            .find(|entry| entry["sessionId"] == "sess-pty")
            .expect("the pty record");
        for key in ["transport", "acpSessionId", "agentNativeSessionId"] {
            assert_eq!(pty.get(key), None, "{key} must not be serialized");
        }
        assert!(!get(&dir, "sess-pty").unwrap().is_acp());
        // An id this build does not know is not the ACP engine either.
        let mut future = sample("sess-future");
        future.transport = Some("quantum".to_string());
        assert!(!future.is_acp());
        // ... and neither is the retired PTY value.
        future.transport = Some("pty".to_string());
        assert!(!future.is_acp());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-862: external ACP agents are gone. A `runs.json` nobody purged may
    /// still carry the retired `externalAgent` key: it is a DEAD key, so the
    /// record stays and only the key goes (its declared env carried the
    /// agent's TOKEN), and the next write takes it out of the file for good.
    #[test]
    fn a_recorded_external_agent_key_is_dropped_at_load() {
        let dir = temp_dir("external-retired");
        let now = now_secs();
        let json = format!(
            r#"[{{
                "sessionId":"sess-1","accountId":"acc-1","agent":"claude","kind":"thread",
                "cwd":"/repos/owner/name.worktrees/code-review-1a2b3c4d","recordedAt":{now},
                "transport":"acp","externalAgent":{{"id":"acme","label":"Acme ACP",
                "command":"acme","args":["--acp"],"env":{{"ACME_TOKEN":"sk-live-1"}}}}
            }},{{
                "sessionId":"sess-null","accountId":"acc-1","agent":"claude","kind":"thread",
                "cwd":"/repos/owner/name.worktrees/code-review-1a2b3c4e","recordedAt":{now},
                "transport":"acp","externalAgent":null
            }}]"#
        );
        std::fs::write(registry_path(&dir), json).unwrap();

        for session_id in ["sess-1", "sess-null"] {
            let loaded = get(&dir, session_id).expect("the record stays");
            assert!(loaded.extra.get("externalAgent").is_none(), "{session_id}");
            assert!(loaded.is_acp());
        }

        // A neighbour's write purges the key (and the token) from the file.
        record(&dir, sample("sess-2"));
        let raw = std::fs::read_to_string(registry_path(&dir)).unwrap();
        assert!(!raw.contains("ACME_TOKEN"), "{raw}");
        assert!(!raw.contains("externalAgent"), "{raw}");
        let entries: Vec<serde_json::Value> = serde_json::from_str(&raw).unwrap();
        for session_id in ["sess-1", "sess-null", "sess-2"] {
            assert!(
                entries.iter().any(|entry| entry["sessionId"] == session_id),
                "{session_id}: {raw}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// NEW-5: a pre-NEW-1 dispatcher's record (`"dispatch": true`) still
    /// parses and resumes like any other; nothing writes the flag any more.
    #[test]
    fn an_old_dispatcher_record_still_parses() {
        let dir = temp_dir("legacy-dispatch");
        let now = now_secs();
        let json = format!(
            r#"[{{
                "sessionId":"disp-1","accountId":"acc-1","agent":"claude","kind":"thread",
                "cwd":"/repos/owner/name.worktrees/_dispatch","clone":"/repos/owner/name",
                "recordedAt":{now},"dispatch":true
            }}]"#
        );
        std::fs::write(registry_path(&dir), json).unwrap();
        let loaded = get(&dir, "disp-1").expect("the old record parses");
        assert_eq!(loaded.kind, RunKind::Thread);
        assert_eq!(loaded.extra.get("dispatch"), Some(&serde_json::Value::Bool(true)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-746: the four new fields ride the SAME forward-compat contract as
    /// the rest — an older host that rewrites this file must hand a newer
    /// host's ACP record back untouched.
    #[test]
    fn a_record_written_by_a_newer_host_survives_a_load_modify_save() {
        let dir = temp_dir("acp-forward-compat");
        let now = now_secs();
        let json = format!(
            r#"[{{
                "sessionId":"sess-1","accountId":"acc-1","agent":"claude","kind":"thread",
                "cwd":"/repos/owner/name.worktrees/exp-EXP-42","recordedAt":{now},
                "transport":"acp","acpSessionId":"acp-42",
                "agentNativeSessionId":"claude-99","acpProtocolVersion":3
            }}]"#
        );
        std::fs::write(registry_path(&dir), json).unwrap();

        let loaded = get(&dir, "sess-1").expect("record");
        assert!(loaded.is_acp());
        assert_eq!(loaded.acp_session_id.as_deref(), Some("acp-42"));
        assert_eq!(loaded.agent_native_session_id.as_deref(), Some("claude-99"));
        // A field this build has never heard of rides `extra`, as ever.
        assert_eq!(
            loaded.extra.get("acpProtocolVersion"),
            Some(&serde_json::json!(3))
        );

        record(&dir, sample("sess-2"));
        let entries: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(registry_path(&dir)).unwrap()).unwrap();
        let kept = entries
            .iter()
            .find(|entry| entry["sessionId"] == "sess-1")
            .expect("the record survives");
        assert_eq!(kept["transport"], "acp");
        assert_eq!(kept["acpSessionId"], "acp-42");
        assert_eq!(kept["agentNativeSessionId"], "claude-99");
        assert_eq!(kept["acpProtocolVersion"], 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_upserts_by_session_id() {
        let dir = temp_dir("upsert");
        record(&dir, sample("sess-1"));
        let mut updated = sample("sess-1");
        updated.branch = Some("exp/session-deadbeef".to_string());
        record(&dir, updated);
        assert_eq!(
            get(&dir, "sess-1").unwrap().branch.as_deref(),
            Some("exp/session-deadbeef")
        );
        assert_eq!(load(&dir).len(), 1, "an upsert must not duplicate");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-886: a write never expires anything — a year-old record survives
    /// a neighbour's `record()`, and so does an unknown entry of any age.
    #[test]
    fn ancient_records_survive_a_write() {
        let dir = temp_dir("no-ttl");
        let mut old = sample("sess-old");
        old.recorded_at = now_secs().saturating_sub(400 * 24 * 60 * 60);
        record(&dir, old.clone());
        for i in 0..50 {
            record(&dir, sample(&format!("sess-{i}")));
        }
        assert_eq!(get(&dir, "sess-old"), Some(old));
        assert_eq!(load(&dir).len(), 51, "no count cap either");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-886: the retention prune drops known AND unknown entries past the
    /// cutoff, keeps an unknown entry with no `recordedAt`, and never drops a
    /// record whose host is still alive.
    #[test]
    fn prune_older_than_drops_only_expired_entries() {
        let dir = temp_dir("prune-older");
        let now = now_secs();
        let day = 24 * 60 * 60;
        let json = format!(
            r#"[{{
                "sessionId":"future-old","accountId":"acc-1","agent":"claude",
                "kind":"someFutureKind","cwd":"/x","recordedAt":{old}
            }},{{
                "sessionId":"future-new","accountId":"acc-1","agent":"claude",
                "kind":"someFutureKind","cwd":"/x","recordedAt":{now}
            }},{{
                "sessionId":"future-undated","kind":"someFutureKind"
            }}]"#,
            old = now - 40 * day,
        );
        std::fs::write(registry_path(&dir), json).unwrap();
        let mut old = sample("sess-old");
        old.recorded_at = now - 40 * day;
        record(&dir, old);
        let mut live_old = sample("sess-live-old");
        live_old.recorded_at = now - 40 * day;
        live_old.host_pid = Some(std::process::id());
        record(&dir, live_old);
        record(&dir, sample("sess-new"));

        // Nothing is past a 60-day window.
        assert_eq!(prune_older_than(&dir, now - 60 * day), 0);

        assert_eq!(prune_older_than(&dir, now - 30 * day), 2);
        assert_eq!(get(&dir, "sess-old"), None);
        assert!(get(&dir, "sess-new").is_some());
        assert!(get(&dir, "sess-live-old").is_some(), "live work is never pruned");
        let entries: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(registry_path(&dir)).unwrap()).unwrap();
        let ids: Vec<&str> = entries
            .iter()
            .filter_map(|entry| entry["sessionId"].as_str())
            .collect();
        assert!(!ids.contains(&"future-old"), "{ids:?}");
        assert!(ids.contains(&"future-new"), "{ids:?}");
        assert!(ids.contains(&"future-undated"), "{ids:?}");

        // Through the setting's helper: unlimited is a no-op.
        assert_eq!(crate::session_retention::prune_run_records(&dir, None), 0);
        assert!(get(&dir, "sess-new").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn branches_for_clone_are_sorted_and_scoped() {
        let dir = temp_dir("branches");
        record(&dir, sample("sess-1"));
        let mut second = sample("sess-2");
        second.branch = Some("exp/session-00000001".to_string());
        record(&dir, second);
        let mut foreign = sample("sess-3");
        foreign.clone = Some(PathBuf::from("/repos/other/repo"));
        foreign.branch = Some("exp/elsewhere-1".to_string());
        record(&dir, foreign);
        let mut repo_less = sample("sess-4");
        repo_less.clone = None;
        repo_less.branch = None;
        record(&dir, repo_less);

        assert_eq!(
            branches_for_clone(&dir, Path::new("/repos/owner/name")),
            vec![
                "exp/session-00000001".to_string(),
                "exp/session-1a2b3c4d".to_string(),
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An issue session's record made from `sample`'s shape — a real
    /// worktree so `resumable()` passes.
    fn issue_sample(dir: &Path, session_id: &str) -> RunRecord {
        let worktree = dir.join(format!("wt-{session_id}"));
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(worktree.join(".git"), "gitdir: /elsewhere").unwrap();
        RunRecord {
            issues: vec!["EXP-42".to_string()],
            title: Some("EXP-42".to_string()),
            cwd: worktree,
            branch: Some("exp/EXP-42".to_string()),
            ..sample(session_id)
        }
    }

    /// EXP-1051: the measured base round-trips through `extra` and through
    /// the file, and clearing it takes the key back out — a run without one
    /// serializes exactly as it did before the key existed.
    #[test]
    fn context_base_round_trips_through_extra() {
        let dir = temp_dir("context-base");
        let base = crate::context_layout::CarriedBase {
            tokens: 18_432,
            model: "claude-opus-5".to_string(),
        };
        let mut written = sample("sess-1");
        assert_eq!(written.context_base(), None);
        written.set_context_base(Some(&base));
        record(&dir, written.clone());

        let loaded = get(&dir, "sess-1").expect("record");
        assert_eq!(loaded, written);
        assert_eq!(loaded.context_base(), Some(base.clone()));
        assert_eq!(
            loaded.extra.get(CONTEXT_BASE_KEY),
            Some(&serde_json::json!({"tokens": 18_432, "model": "claude-opus-5"}))
        );

        // Through the registry's own read-modify-write.
        assert!(update(&dir, "sess-1", |record| {
            record.set_context_base(None);
            true
        }));
        let cleared = get(&dir, "sess-1").expect("record");
        assert_eq!(cleared.context_base(), None);
        assert_eq!(cleared.extra.get(CONTEXT_BASE_KEY), None);
        assert_eq!(cleared.extra, sample("sess-1").extra);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-1051: a base is a hint — anything this build cannot read out of
    /// the key reads as "no carried base", and the entry itself survives the
    /// rewrite (forward compat, as ever).
    #[test]
    fn a_garbled_context_base_reads_as_none() {
        for garbage in [
            serde_json::json!("18432"),
            serde_json::json!(18_432),
            serde_json::json!(null),
            serde_json::json!([18_432, "claude-opus-5"]),
            serde_json::json!({"model": "claude-opus-5"}),
            serde_json::json!({"tokens": "lots", "model": "claude-opus-5"}),
            serde_json::json!({"tokens": -1, "model": "claude-opus-5"}),
        ] {
            let mut record = sample("sess-1");
            record
                .extra
                .insert(CONTEXT_BASE_KEY.to_string(), garbage.clone());
            assert_eq!(record.context_base(), None, "{garbage}");
        }
        // A missing MODEL is not garbage — the count still means something.
        let mut record = sample("sess-1");
        record.extra.insert(
            CONTEXT_BASE_KEY.to_string(),
            serde_json::json!({"tokens": 7}),
        );
        assert_eq!(
            record.context_base(),
            Some(crate::context_layout::CarriedBase {
                tokens: 7,
                model: String::new(),
            })
        );
    }

    #[test]
    fn issue_branches_are_not_prune_nominations() {
        // EXP-662: an issue's worktree stays governed by the prune's own
        // prefix/keep policy — nominating it would hand the prune a worktree
        // the user still expects to find.
        let dir = temp_dir("prune-nominations");
        record(&dir, sample("sess-1"));
        record(&dir, issue_sample(&dir, "sess-2"));
        let mut several = issue_sample(&dir, "sess-3");
        several.issues = vec!["EXP-42".to_string(), "EXP-43".to_string()];
        several.branch = Some("exp/session-a1b2c3d4".to_string());
        record(&dir, several);

        assert_eq!(
            branches_for_clone(&dir, Path::new("/repos/owner/name")),
            vec!["exp/session-1a2b3c4d".to_string()]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn display_name_names_the_issues_then_the_title() {
        let dir = temp_dir("display-name");
        assert_eq!(sample("sess-1").display_name(), "Code review");
        assert_eq!(issue_sample(&dir, "sess-2").display_name(), "EXP-42");
        let mut several = sample("sess-3");
        several.issues = vec!["EXP-42".to_string(), "EXP-43".to_string()];
        assert_eq!(several.display_name(), "EXP-42 +1");
        let mut untitled = sample("sess-4");
        untitled.title = None;
        assert_eq!(untitled.display_name(), "Untitled");
        assert!(sample("sess-1").owns_run_worktree());
        assert!(!issue_sample(&dir, "sess-5").owns_run_worktree());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-1292: the two kinds serialize lowercase and round-trip.
    #[test]
    fn run_kinds_serialize_lowercase() {
        assert_eq!(serde_json::to_value(RunKind::Thread).unwrap(), "thread");
        assert_eq!(serde_json::to_value(RunKind::Agent).unwrap(), "agent");
        assert_eq!(
            serde_json::from_value::<RunKind>(serde_json::json!("agent")).unwrap(),
            RunKind::Agent
        );
    }

    #[test]
    fn a_retired_skip_permissions_key_neither_breaks_a_load_nor_survives_a_write() {
        // EXP-693 removed the `skip_permissions` tombstone field. Records the
        // pre-0.15 builds wrote still carry the key: it must parse (no
        // `deny_unknown_fields` anywhere on `RunRecord`) and must NOT ride
        // `extra` back out — `extra` is for fields a NEWER build added, never
        // for ones this build deleted.
        let dir = temp_dir("dead-key");
        let now = now_secs();
        let json = format!(
            r#"[{{
                "sessionId":"sess-1","accountId":"acc-1","agent":"claude","kind":"thread",
                "title":"Code review","teamId":"ws-1",
                "cwd":"/repos/owner/name.worktrees/code-review-1a2b3c4d",
                "claudeSessionId":"cs-1","model":"fable","effort":"high",
                "ultracode":false,"skipPermissions":true,"recordedAt":{now}
            }}]"#
        );
        std::fs::write(registry_path(&dir), json).unwrap();

        let loaded = get(&dir, "sess-1").expect("a record with the dead key still parses");
        assert_eq!(loaded.title.as_deref(), Some("Code review"));
        assert!(loaded.extra.get("skipPermissions").is_none());
        assert!(loaded.extra.get("ultracode").is_none());

        // And the rewrite drops it for good.
        record(&dir, sample("sess-2"));
        let entries: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(registry_path(&dir)).unwrap()).unwrap();
        assert!(entries
            .iter()
            .all(|entry| entry.get("skipPermissions").is_none() && entry.get("ultracode").is_none()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-1292: a record an older build wrote (an issue/batch/action run of
    /// the retired row model) no longer parses — it is carried verbatim as an
    /// unknown entry, invisible to every read, until the retention prune.
    #[test]
    fn a_pre_exp1292_record_is_carried_but_never_read() {
        let dir = temp_dir("pre-1292-records");
        let now = now_secs();
        let json = format!(
            r#"[{{
                "sessionId":"sess-issue","accountId":"acc-1","agent":"claude","kind":"issue",
                "issueId":"issue-12","issueIdentifier":"EXP-12",
                "cwd":"/repos/owner/name.worktrees/EXP-12","branch":"exp/EXP-12","recordedAt":{now}
            }},{{
                "sessionId":"sess-chat","accountId":"acc-1","agent":"claude","kind":"chat",
                "actionId":"builtin:chat","cwd":"/data/actions/builtin-chat/1a2b3c4d","recordedAt":{now}
            }}]"#
        );
        std::fs::write(registry_path(&dir), json).unwrap();
        assert_eq!(get(&dir, "sess-issue"), None);
        assert_eq!(get(&dir, "sess-chat"), None);
        assert!(load(&dir).is_empty());

        record(&dir, sample("sess-2"));
        let entries: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(registry_path(&dir)).unwrap()).unwrap();
        assert_eq!(entries.len(), 3, "the old entries ride the rewrite");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_entry_this_build_cannot_read_survives_a_write() {
        // The desktop app and the CLI daemon share this file and update
        // independently: an entry a NEWER build wrote (here a widened
        // `RunKind`) must cost nothing but itself — its siblings still load,
        // and the next write carries it through verbatim instead of the older
        // host silently wiping every record it could not parse.
        let dir = temp_dir("unknown-entry");
        let now = now_secs();
        let json = format!(
            r#"[{{
                "sessionId":"sess-1","accountId":"acc-1","agent":"claude","kind":"thread",
                "title":"Code review","teamId":"ws-1",
                "cwd":"/repos/owner/name.worktrees/session-1a2b3c4d",
                "clone":"/repos/owner/name","repo":"owner/name","repositoryId":"repo-1",
                "branch":"exp/session-1a2b3c4d","baseBranch":"main",
                "claudeSessionId":"cs-1","model":"fable","effort":"high",
                "ultracode":false,"skipPermissions":true,"recordedAt":{now}
            }},{{
                "sessionId":"sess-future","accountId":"acc-1","agent":"claude",
                "kind":"someFutureKind","cwd":"/repos/owner/name",
                "somethingNew":{{"deep":[1,2]}},"recordedAt":{now}
            }}]"#
        );
        std::fs::write(registry_path(&dir), json).unwrap();

        // The readable record loads; the other one is invisible to every read.
        assert_eq!(load(&dir).len(), 1);
        assert!(get(&dir, "sess-1").is_some());
        assert_eq!(get(&dir, "sess-future"), None);

        record(&dir, sample("sess-2"));
        let entries: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(registry_path(&dir)).unwrap()).unwrap();
        assert_eq!(entries.len(), 3, "the write kept both siblings");
        let future = entries
            .iter()
            .find(|entry| entry["sessionId"] == "sess-future")
            .expect("the unreadable entry survives a neighbour's write");
        assert_eq!(future["kind"], "someFutureKind");
        assert_eq!(future["somethingNew"]["deep"], serde_json::json!([1, 2]));
        assert_eq!(load(&dir).len(), 2);

        // It is still addressable by session id, so a removal reaches it.
        remove(&dir, "sess-future");
        let entries: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(registry_path(&dir)).unwrap()).unwrap();
        assert_eq!(entries.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_known_entry_keeps_the_fields_this_build_never_heard_of() {
        // The half [`RunRecord::extra`] covers: a NEWER build's record whose
        // `kind` this one already knows parses fine, so the lenient per-entry
        // load cannot save it — without the flattened catch-all the next
        // `record()` would rewrite it stripped of `worktreeMode`, silently
        // downgrading the other host's record.
        let dir = temp_dir("unknown-field");
        let now = now_secs();
        let json = format!(
            r#"[{{
                "sessionId":"sess-1","accountId":"acc-1","agent":"claude","kind":"thread",
                "title":"Code review","teamId":"ws-1",
                "cwd":"/repos/owner/name.worktrees/session-1a2b3c4d",
                "clone":"/repos/owner/name","repo":"owner/name","repositoryId":"repo-1",
                "branch":"exp/session-1a2b3c4d","baseBranch":"main",
                "claudeSessionId":"cs-1","model":"fable","effort":"high",
                "ultracode":false,"skipPermissions":true,"recordedAt":{now},
                "worktreeMode":"scratch"
            }}]"#
        );
        std::fs::write(registry_path(&dir), json).unwrap();

        // It loads as an ordinary record, unknown field and all.
        let loaded = get(&dir, "sess-1").expect("a known kind still parses");
        assert_eq!(loaded.title.as_deref(), Some("Code review"));
        assert_eq!(
            loaded.extra.get("worktreeMode"),
            Some(&serde_json::json!("scratch"))
        );

        // ... and a neighbour's write carries it back out verbatim.
        record(&dir, sample("sess-2"));
        let entries: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(registry_path(&dir)).unwrap()).unwrap();
        assert_eq!(entries.len(), 2);
        let kept = entries
            .iter()
            .find(|entry| entry["sessionId"] == "sess-1")
            .expect("the record survives");
        assert_eq!(kept["worktreeMode"], "scratch");
        assert_eq!(kept["kind"], "thread");
        // A record with nothing extra serializes exactly as before — no
        // empty object, no stray key.
        let plain = entries
            .iter()
            .find(|entry| entry["sessionId"] == "sess-2")
            .expect("the neighbour");
        assert_eq!(plain.get("extra"), None);
        assert_eq!(plain.get("worktreeMode"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-792 (EXP-747 B7): the account profile rides `extra["account"]`;
    /// an unpinned slot (the retired `system` included) writes nothing.
    #[test]
    fn account_round_trips_through_extra_and_system_writes_nothing() {
        let dir = temp_dir("account-extra");
        let mut picked = sample("sess-1");
        picked.set_account(Some("0a1b2c3d"));
        let mut plain = sample("sess-2");
        plain.set_account(Some("system"));
        record(&dir, picked.clone());
        record(&dir, plain.clone());
        assert_eq!(get(&dir, "sess-1").unwrap().account().as_deref(), Some("0a1b2c3d"));
        assert_eq!(get(&dir, "sess-2").unwrap().account(), None);
        assert!(!get(&dir, "sess-2").unwrap().extra.contains_key(ACCOUNT_KEY));
        let extra = launch_extra(&["srv-1".to_string()], Some("0a1b2c3d"));
        assert_eq!(extra.len(), 2);
        assert!(launch_extra(&[], None).is_empty());
        assert!(launch_extra(&[], Some("system")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-792: the MCP server pick rides `extra["mcpServerIds"]` through a
    /// write+load, an empty pick leaves no key, and a foreign shape reads as
    /// none instead of failing the record.
    #[test]
    fn mcp_server_ids_round_trip_through_extra() {
        let dir = temp_dir("mcp-ids");
        let mut picked = sample("sess-1");
        picked.set_mcp_server_ids(&["srv-1".to_string(), "srv-2".to_string()]);
        let mut plain = sample("sess-2");
        plain.set_mcp_server_ids(&[]);
        record(&dir, picked);
        record(&dir, plain);

        let loaded = get(&dir, "sess-1").expect("recorded");
        assert_eq!(loaded.mcp_server_ids(), vec!["srv-1", "srv-2"]);
        assert_eq!(get(&dir, "sess-2").unwrap().mcp_server_ids(), Vec::<String>::new());
        let entries: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(registry_path(&dir)).unwrap()).unwrap();
        let on_disk = entries.iter().find(|entry| entry["sessionId"] == "sess-1").unwrap();
        assert_eq!(on_disk[MCP_SERVER_IDS_KEY], serde_json::json!(["srv-1", "srv-2"]));
        let bare = entries.iter().find(|entry| entry["sessionId"] == "sess-2").unwrap();
        assert!(bare.get(MCP_SERVER_IDS_KEY).is_none());

        // Clearing the pick removes the key again.
        let mut cleared = loaded.clone();
        cleared.set_mcp_server_ids(&[]);
        assert!(cleared.extra.get(MCP_SERVER_IDS_KEY).is_none());
        // A shape this build never wrote (an object) is not a pick.
        let mut foreign = sample("sess-3");
        foreign.extra.insert(MCP_SERVER_IDS_KEY.to_string(), serde_json::json!({ "a": 1 }));
        assert!(foreign.mcp_server_ids().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_corrupt_file_reads_as_empty() {
        let dir = temp_dir("corrupt");
        std::fs::write(registry_path(&dir), "{not json").unwrap();
        assert!(load(&dir).is_empty());
        assert_eq!(get(&dir, "sess-1"), None);
        // ... and a write heals it.
        record(&dir, sample("sess-1"));
        assert!(get(&dir, "sess-1").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resumable_needs_the_workspace_to_still_exist() {
        let dir = temp_dir("resumable");
        let mut record = sample("sess-1");
        record.cwd = dir.join("gone");
        record.clone = Some(dir.clone());
        // A repo-backed run with a recorded branch resumes into a
        // RE-CREATED worktree (the prune reclaims it once the PR lands).
        assert!(record.branch.is_some());
        assert!(record.resumable(), "a reclaimed run worktree is re-created");
        assert!(record.workspace_reclaimed());
        // A branch-less repo-backed record (pre-EXP-637 trunk-clone run)
        // has nothing to re-create from.
        let branch = record.branch.take();
        assert!(!record.resumable(), "a removed worktree is not resumable");
        assert!(!record.workspace_reclaimed());

        let worktree = dir.join("wt");
        std::fs::create_dir_all(&worktree).unwrap();
        record.cwd = worktree.clone();
        assert!(!record.resumable(), "a gutted worktree has no .git");
        std::fs::write(worktree.join(".git"), "gitdir: /elsewhere").unwrap();
        assert!(record.resumable());
        record.branch = branch;
        assert!(record.resumable());
        assert!(!record.workspace_reclaimed(), "a standing worktree is reused");

        // EXP-1292: a repo-less session always is — the resume re-makes its
        // scratch dir where it was.
        record.clone = None;
        record.cwd = dir.join("scratch-gone");
        assert!(record.resumable(), "a purged scratch dir is re-made");
        assert!(!record.workspace_reclaimed(), "nothing to re-cut");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cwds_for_reads_known_and_unknown_entries() {
        let dir = temp_dir("cwds-for");
        let mut known = sample("sess-known");
        known.cwd = PathBuf::from("/data/actions/act-1/aaaaaaaa");
        record(&dir, known);
        record(&dir, sample("sess-other"));
        // An entry this build cannot parse (a newer kind) still names its cwd.
        let mut entries: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(dir.join("runs.json")).unwrap())
                .unwrap();
        entries.push(serde_json::json!({
            "sessionId": "sess-future",
            "kind": "hologram",
            "cwd": "/data/actions/act-2/bbbbbbbb",
            "recordedAt": now_secs()
        }));
        std::fs::write(dir.join("runs.json"), serde_json::to_string(&entries).unwrap()).unwrap();

        let mut cwds = cwds_for(
            &dir,
            &[
                "sess-known".to_string(),
                "sess-future".to_string(),
                "sess-missing".to_string(),
            ],
        );
        cwds.sort();
        assert_eq!(
            cwds,
            vec![
                PathBuf::from("/data/actions/act-1/aaaaaaaa"),
                PathBuf::from("/data/actions/act-2/bbbbbbbb"),
            ]
        );
        assert!(cwds_for(&dir, &[]).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-766: only records whose host process is alive, unknown entries
    /// included (a newer build's live run is still live work).
    #[test]
    fn live_runs_are_counted_per_account_profile() {
        let mut ambient = sample_record("s1");
        ambient.host_pid = Some(1);
        let mut work = sample_record("s2");
        work.host_pid = Some(2);
        work.set_account(Some("work"));
        let mut work_too = sample_record("s3");
        work_too.host_pid = Some(3);
        work_too.set_account(Some("work"));
        let mut dead = sample_record("s4");
        dead.host_pid = Some(99);
        dead.set_account(Some("work"));
        let mut ended = sample_record("s5");
        ended.host_pid = None;
        let records = [ambient, work, work_too, dead, ended];
        let agent = records[0].agent;
        let counts = live_account_counts(&records, agent, |pid| pid != 99);
        assert_eq!(counts.get("work"), Some(&2));
        assert_eq!(counts.len(), 1, "a legacy ambient run spends no profile");
    }

    #[test]
    fn live_host_cwds_reads_known_and_unknown_entries() {
        let dir = temp_dir("live-hosts");
        let mut live = sample("sess-live");
        live.cwd = PathBuf::from("/repos/acme/web.worktrees/live");
        live.host_pid = Some(std::process::id());
        record(&dir, live);
        let mut dead = sample("sess-dead");
        dead.cwd = PathBuf::from("/repos/acme/web.worktrees/dead");
        dead.host_pid = Some(u32::MAX - 1);
        record(&dir, dead);
        // No pid at all (a pre-EXP-758 record) never parks anything.
        record(&dir, sample("sess-pidless"));

        let mut entries: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(dir.join("runs.json")).unwrap())
                .unwrap();
        entries.push(serde_json::json!({
            "sessionId": "sess-future",
            "kind": "hologram",
            "cwd": "/repos/acme/web.worktrees/future",
            "hostPid": std::process::id(),
            "recordedAt": now_secs()
        }));
        std::fs::write(dir.join("runs.json"), serde_json::to_string(&entries).unwrap()).unwrap();

        let mut cwds = live_host_cwds(&dir);
        cwds.sort();
        assert_eq!(
            cwds,
            vec![
                PathBuf::from("/repos/acme/web.worktrees/future"),
                PathBuf::from("/repos/acme/web.worktrees/live"),
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// EXP-766: concurrent recorders never drop each other's runs. Threads
    /// first (the trigger host records while a cleanup removes) …
    #[test]
    fn concurrent_threads_lose_no_record() {
        let dir = temp_dir("concurrent-threads");
        let writers: Vec<_> = (0..6)
            .map(|writer| {
                let dir = dir.clone();
                std::thread::spawn(move || {
                    for index in 0..8 {
                        record(&dir, sample(&format!("sess-{writer}-{index}")));
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        let ids: Vec<String> = all(&dir).into_iter().map(|r| r.session_id).collect();
        assert_eq!(ids.len(), 48, "{ids:?}");
        for writer in 0..6 {
            for index in 0..8 {
                let wanted = format!("sess-{writer}-{index}");
                assert!(ids.contains(&wanted), "{wanted} was dropped");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// … and PROCESSES: the desktop app and the CLI daemon share one data dir
    /// (REV-20), which the in-process mutex could never cover. The child is
    /// this same test binary, re-invoked on the ignored writer below.
    #[cfg(unix)]
    #[test]
    fn a_second_process_loses_no_record() {
        let dir = temp_dir("concurrent-procs");
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let Ok(mut child) = std::process::Command::new(exe)
            .args([
                "--exact",
                "--ignored",
                "--nocapture",
                "run_registry::tests::cross_process_child_writer",
            ])
            .env("EXP_RUN_REGISTRY_CHILD_DIR", &dir)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        else {
            return; // no way to fork a helper here; the thread test stands
        };
        for index in 0..30 {
            record(&dir, sample(&format!("parent-{index}")));
        }
        assert!(child.wait().unwrap().success(), "the child writer failed");

        let ids: Vec<String> = all(&dir).into_iter().map(|r| r.session_id).collect();
        for index in 0..30 {
            assert!(ids.contains(&format!("parent-{index}")), "parent record lost");
            assert!(ids.contains(&format!("child-{index}")), "child record lost");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The child half of [`a_second_process_loses_no_record`] — ignored, so
    /// it only runs when that test names it explicitly.
    #[test]
    #[ignore]
    fn cross_process_child_writer() {
        let Ok(dir) = std::env::var("EXP_RUN_REGISTRY_CHILD_DIR") else {
            return;
        };
        let dir = PathBuf::from(dir);
        for index in 0..30 {
            record(&dir, sample(&format!("child-{index}")));
        }
    }
}
