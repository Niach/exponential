//! #EXP-1868: an ENDED session takes everything it started with it.
//!
//! ## The bug
//!
//! On 2026-11-15 mint's `expbg.slice` (every agent run's scope) sat at 17.4 GB
//! against its 16 GB `memory.high` for hours: every process in it was
//! throttled (`docker info`, curl, ssh hung; prod looked down). What filled
//! it were leftovers of sessions whose work was done: vite dev servers (2-3.6
//! GB each), a 2.3 GB gradle JVM and their docker compose stacks.
//!
//! A session's agent runs in its own systemd scope (`eagent::run_scope`), and
//! its end killed the agent's PROCESS GROUP (`ChildGuard`). A background
//! `bun dev`, a gradle or kotlin daemon `setsid`s into a group of its own, so
//! it survived; the scope (`--collect`) stayed alive around it, named
//! `run-<random>`, so nothing could find it again. Compose containers are not
//! in the scope at all: they run under dockerd.
//!
//! ## The fix
//!
//! - Every scope is named after its session (`run-exp-<session>-<n>.scope`)
//!   and the end stops exactly those scopes ([`end_session_processes`]): by
//!   cgroup, never by process name.
//! - The compose stacks the session started from ITS OWN worktree (a
//!   container's `com.docker.compose.project.working_dir` or one of its
//!   `config_files` inside it) go `docker compose -p <project> down`
//!   WITH their volumes (a session stack's data is its own). A worktree another live run still works in keeps its
//!   stacks; the main checkout never matches (it is not inside a session
//!   worktree).
//! - An idle session (suspended, released) keeps its manifest and compose
//!   stacks: only an END tears those down. #EXP-2335: its SCOPES go once no
//!   run here has driven them for [`LEFTOVER_GRACE`] ([`leftover_picks`]):
//!   an idle-released, stalled or failed run gives its memory back. Whatever the session created OUTSIDE its scope and listed in
//!   its manifest (simulators, AVDs, build dirs, compose projects) goes too
//!   ([`crate::session_manifest`]). Each host's sweep ([`sweep_ended`]: the
//!   daemon and the desktop app) catches a session that ended while no run
//!   of it was live here (it idled first, or the host restarted), and every
//!   end the engine's own end sequence leaves to the row (#EXP-1909: a lost
//!   run, a failed start, a root chat whose CLI exited stay alive on the
//!   server).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use domain::rows::SessionRow;

/// `docker ps` under a throttled slice can hang: never longer than this.
const DOCKER_LIST_TIMEOUT: Duration = Duration::from_secs(30);
/// One `docker compose down` (stops, removes containers and networks).
const COMPOSE_DOWN_TIMEOUT: Duration = Duration::from_secs(180);

/// The `docker ps` format [`compose_projects_in`] parses: project, working
/// dir, config files (comma-separated), tab-separated.
const COMPOSE_FORMAT: &str = "{{.Label \"com.docker.compose.project\"}}\t{{.Label \"com.docker.compose.project.working_dir\"}}\t{{.Label \"com.docker.compose.project.config_files\"}}";

/// Stops everything `session_id` started on this host: its scopes (the agent,
/// vite, gradle/kotlin daemons, emulators) and the compose stacks started
/// from `worktree`, unless another live run works in that worktree (a shared
/// issue worktree). Blocking (systemctl, docker): call it off any UI thread.
/// Returns the compose projects it brought down.
pub fn end_session_processes(data_dir: &Path, session_id: &str, worktree: Option<&Path>) -> Vec<String> {
    teardown(data_dir, session_id, worktree, Some(session_id))
}

/// [`end_session_processes`]. `own` = the session whose run record does not
/// count as a live holder of `worktree`: the ending run's own (its host
/// clears its pid only at the end); `None` on the sweep, where a live run of
/// the session itself means it was revived.
fn teardown(data_dir: &Path, session_id: &str, worktree: Option<&Path>, own: Option<&str>) -> Vec<String> {
    eagent::run_scope::stop_session_scopes(session_id);
    session_wide_teardown(data_dir, session_id, worktree, own)
}

/// #EXP-1917: the teardown of ONE run's end, on its own thread: the scope
/// units `units` that run owned when it ended ([`eagent::run_scope::session_scope_units`],
/// read before the thread), by name, never the session's pattern. What
/// belongs to the SESSION (its manifest, its worktree's compose stacks) goes
/// only while no run of it is live here: a revive that started meanwhile
/// keeps them, and its own scope.
fn teardown_run(data_dir: &Path, session_id: &str, worktree: Option<&Path>, units: &[String]) -> Vec<String> {
    if !units.is_empty() {
        eagent::run_scope::stop_scope_units(units);
    }
    if live_on_host(data_dir, session_id) {
        log::info!("session teardown [{session_id}]: revived meanwhile, the new run keeps its manifest and stacks");
        return Vec::new();
    }
    session_wide_teardown(data_dir, session_id, worktree, Some(session_id))
}

/// The session's manifest and its worktree's compose stacks ([`teardown`]).
fn session_wide_teardown(data_dir: &Path, session_id: &str, worktree: Option<&Path>, own: Option<&str>) -> Vec<String> {
    // Its opened copies of encrypted files.
    api::chat_files::purge_session(data_dir, session_id);
    // What it created outside its scope (simulators, AVDs, build dirs,
    // compose projects it listed): its manifest, same on macOS and Linux.
    if let Some(manifests) = crate::session_manifest::manifest_dir() {
        crate::session_manifest::clean(&manifests, session_id, worktree);
    }
    let Some(worktree) = worktree.filter(|worktree| is_session_worktree(worktree)) else {
        return Vec::new();
    };
    if held_by_live_run(data_dir, own, worktree) {
        log::info!(
            "session teardown [{session_id}]: {} is shared with a live run, its compose stacks stay",
            worktree.display()
        );
        return Vec::new();
    }
    down_compose_stacks(session_id, worktree)
}

/// [`end_session_processes`] for the run ending NOW, on a side thread (the
/// end never waits on docker). #EXP-1917: run-scoped: the run's scope units
/// are read here, before the thread, and only they are stopped; a revive of
/// the session that starts before the thread runs keeps its new scope.
pub fn end_session_processes_soon(data_dir: PathBuf, session_id: String, worktree: Option<PathBuf>) {
    let units = eagent::run_scope::session_scope_units(&session_id);
    let spawned = std::thread::Builder::new().name("exp-session-teardown".to_string()).spawn(move || {
        let downed = teardown_run(&data_dir, &session_id, worktree.as_deref(), &units);
        if !downed.is_empty() {
            log::info!("session teardown [{session_id}]: compose stacks down: {}", downed.join(", "));
        }
    });
    if let Err(err) = spawned {
        log::warn!("session teardown: thread failed to spawn: {err}");
    }
}

/// A directory a session's run owns: inside a `<clone>.worktrees/` dir (the
/// launcher's `git_worktree::worktrees_dir`). The main checkout, a home dir
/// or `/` never are: their compose stacks are nobody's leftovers.
pub fn is_session_worktree(dir: &Path) -> bool {
    dir.parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(".worktrees"))
        && dir.file_name().is_some()
}

/// Does a run a live host process drives work in `worktree`? `own`'s record
/// does not count ([`teardown`]).
fn held_by_live_run(data_dir: &Path, own: Option<&str>, worktree: &Path) -> bool {
    crate::run_registry::live_host_runs(data_dir)
        .into_iter()
        .any(|(session, cwd)| own != Some(session.as_str()) && same_dir(&cwd, worktree))
}

/// Does a live host process on this machine (this one, the desktop app, the
/// daemon) drive a run of `session_id`? The run registry's word.
fn live_on_host(data_dir: &Path, session_id: &str) -> bool {
    crate::run_registry::live_host_runs(data_dir).into_iter().any(|(session, _)| session == session_id)
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let canon = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    canon(a) == canon(b)
}

/// The compose projects in a [`COMPOSE_FORMAT`] listing that were started
/// from inside `worktree` (working dir or any config file under it, whole
/// path components), each once, in listing order.
pub fn compose_projects_in(listing: &str, worktree: &Path) -> Vec<String> {
    let mut projects: Vec<String> = Vec::new();
    for line in listing.lines() {
        let mut fields = line.split('\t');
        let project = fields.next().unwrap_or("").trim();
        if project.is_empty() || projects.iter().any(|known| known == project) {
            continue;
        }
        let working_dir = fields.next().unwrap_or("").trim();
        let config_files = fields.next().unwrap_or("");
        let inside = |path: &str| !path.is_empty() && Path::new(path).starts_with(worktree);
        if inside(working_dir) || config_files.split(',').map(str::trim).any(inside) {
            projects.push(project.to_string());
        }
    }
    projects
}

/// `docker compose -p <project> down --volumes` for every stack started from
/// `worktree`. No docker, or a docker that does not answer: nothing.
fn down_compose_stacks(session_id: &str, worktree: &Path) -> Vec<String> {
    let listing = match run_bounded(
        "docker",
        &["ps", "-a", "--filter", "label=com.docker.compose.project", "--format", COMPOSE_FORMAT],
        DOCKER_LIST_TIMEOUT,
    ) {
        Some((true, stdout)) => stdout,
        _ => return Vec::new(),
    };
    let mut downed = Vec::new();
    for project in compose_projects_in(&listing, worktree) {
        match run_bounded(
            "docker",
            &["compose", "-p", &project, "down", "--volumes", "--remove-orphans", "--timeout", "10"],
            COMPOSE_DOWN_TIMEOUT,
        ) {
            Some((true, _)) => downed.push(project),
            _ => log::warn!("session teardown [{session_id}]: docker compose -p {project} down failed"),
        }
    }
    downed
}

/// Runs `program args` with stdin closed, killed at `timeout`: `(success,
/// stdout)`, `None` when it never started or timed out. On the login
/// shell's PATH, like the manifest's commands (launchd's has no docker).
fn run_bounded(program: &str, args: &[&str], timeout: Duration) -> Option<(bool, String)> {
    use std::io::Read as _;
    let mut child = terminal::process::background_command(program)
        .args(args)
        .env("PATH", terminal::pty::login_path())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut out = String::new();
        let _ = stdout.read_to_string(&mut out);
        out
    });
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    Some((status.success(), reader.join().unwrap_or_default()))
}

/// The hosts' sweep (the daemon's and the desktop app's, #EXP-1909): tears
/// down every session with a scope or a manifest on this host whose synced
/// row (`rows`) is ended and that no run in `live` drives (it idled before
/// its end, or its host restarted). `still_ended` reads the session's row
/// and the live runs AGAIN right before its teardown, and a session another
/// host process here drives is never touched ([`sweep_each`]). Blocking.
/// Returns the sessions it tore down.
pub fn sweep_ended(
    data_dir: &Path,
    rows: &[SessionRow],
    live: &HashSet<String>,
    still_ended: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    crate::sealed_files::expire(data_dir, rows);
    // A session leaves a scope (Linux) or a manifest (any OS), or both.
    let mut scoped = eagent::run_scope::sessions_with_scopes();
    if let Some(manifests) = crate::session_manifest::manifest_dir() {
        scoped.extend(crate::session_manifest::sessions_with_manifests(&manifests));
    }
    // #EXP-2150: or a private cargo target in `~/.cache/exp-<id>` it never
    // listed (or whose record an older build dropped).
    let cache = crate::session_manifest::cache_home();
    if let Some(cache) = &cache {
        let known = rows.iter().map(|row| row.id.as_str());
        scoped.extend(crate::session_manifest::sessions_with_cache_targets(cache, known));
    }
    scoped.extend(api::chat_files::sessions(data_dir));
    scoped.sort();
    scoped.dedup();
    let ended = ended_with_scopes(rows, &scoped, live);
    sweep_each(data_dir, &ended, still_ended, |session_id| {
        let worktree = crate::run_registry::get(data_dir, session_id).map(|record| record.cwd);
        log::info!("session teardown [{session_id}]: ended with leftovers on this host");
        teardown(data_dir, session_id, worktree.as_deref(), None);
        if let (Some(cache), Some(manifests)) = (&cache, crate::session_manifest::manifest_dir()) {
            crate::session_manifest::remove_cache_targets(&manifests, cache, session_id);
        }
    })
}

/// The sweep's loop: one `teardown` per session of `ended`, in order, each
/// only if `still_ended` says so right before it (#EXP-1909: `ended` is a
/// snapshot, and one teardown can block for minutes on docker). Returns the
/// sessions it tore down.
///
/// #EXP-1911: a session with a live run in the HOST-WIDE run registry is never swept,
/// whatever the caller's rows say: the desktop app and the daemon share a
/// machine and a data dir, and one's stale rows must not stop a run the
/// other drives.
fn sweep_each(
    data_dir: &Path,
    ended: &[String],
    still_ended: &dyn Fn(&str) -> bool,
    mut teardown: impl FnMut(&str),
) -> Vec<String> {
    let mut swept = Vec::new();
    for session_id in ended {
        if live_on_host(data_dir, session_id) {
            log::info!("session teardown [{session_id}]: a host process here drives a run of it, it keeps everything");
            continue;
        }
        if !still_ended(session_id) {
            log::info!("session teardown [{session_id}]: not ended any more (or live here again), it keeps everything");
            continue;
        }
        teardown(session_id);
        swept.push(session_id.clone());
    }
    swept
}

// ---- #FEED-331: a leftover scope that holds the slice over its limit ----
//
// 2026-11-30, mint: `run-exp-d2821233-…-3068217x9.scope` held 8.1 GB of
// expbg.slice's 25.4 (memory.high 24 GB) for hours. Its owner (the app
// process 3068217) had quit at 01:28; d2821233 never started again because
// the guard refused every start on that very pressure, so nothing ever
// stopped the leftover cargo build in its scope. Under pressure the sweep
// now stops the heaviest scope whose owner process is gone (an earlier app
// or daemon) of a session no run here drives. A live process's scope (this
// one's starts and idle runs, the daemon beside the app) is never touched,
// nor a session any process here runs.
//
// #FEED-330/#FEED-332/#EXP-2335, 2026-12-02/03 on mint: the owner was ALIVE
// (the app, pid 649012) every time. A run the stall watchdog ended
// (6377ebbf's `x88` scope, 10.4 GB at 00:26 UTC, 28 minutes after its run
// ended), an idle-released run, a failed start and an account switch's
// earlier run (1dad7222's `x74`: vite + a relay, 2 GB, beside its live
// `x146`) all leave their scope behind: the agent's process went, its
// builds, dev servers, gradle daemons and browsers stayed, and nothing but
// the session's END stopped them. Every throttled start and every 20-minute
// "silent mid-turn" stall that night ran in a slice those leftovers held
// over its `memory.high`. Now:
// - a scope of THIS process (or of a dead one) whose session no run here
//   drives is stopped once it has been run-less for [`LEFTOVER_GRACE`]
//   ([`leftover_picks`]), pressure or not: an idle session gives back
//   everything it started once its agent is released (S-4, 30 quiet
//   minutes), a stalled or failed run at once after the grace;
// - under pressure, a LIVE session's earlier scopes (same owner, an older
//   nonce than its newest) go too, heaviest first ([`reap_pick`]);
// - weight = what reclaim cannot take back (anon + shmem): a cargo build's
//   scope read 9.6 GB of which 8.2 GB was page cache.

/// How long a scope must have had no run here before the sweep stops it:
/// longer than a start's three attempts (a start in flight is a live
/// registry entry anyway) and a host's restart.
pub const LEFTOVER_GRACE: Duration = Duration::from_secs(15 * 60);

/// One session scope as the reap reads it ([`reap_pick`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopeSeen {
    pub unit: String,
    pub session: String,
    /// What reclaim cannot free: the scope's `anon` + `shmem`
    /// (`memory.stat`), else its `memory.current`.
    pub bytes: u64,
    /// Its parent slice is over its `memory.high` right now.
    pub over_high: bool,
}

/// The process that started a scope: its nonce's pid
/// (`run-exp-<session>-<pid>x<n>.scope`, `eagent::run_scope`).
pub fn scope_owner_pid(unit: &str) -> Option<u32> {
    scope_nonce(unit).map(|(pid, _)| pid)
}

/// The scope's nonce: its owner pid and that process's spawn counter.
pub fn scope_nonce(unit: &str) -> Option<(u32, u64)> {
    let rest = unit.strip_suffix(".scope")?;
    let (_, nonce) = rest.rsplit_once('-')?;
    let (pid, counter) = nonce.split_once('x')?;
    Some((pid.parse().ok()?, counter.parse().ok()?))
}

/// A scope of `self_pid` that an older run of a session left beside its
/// newer one (an account switch, a resume): not the newest of its session's
/// own scopes.
fn superseded(scope: &ScopeSeen, scopes: &[ScopeSeen], self_pid: u32) -> bool {
    let Some((pid, counter)) = scope_nonce(&scope.unit) else { return false };
    pid == self_pid
        && scopes
            .iter()
            .filter(|other| other.session == scope.session)
            .filter_map(|other| scope_nonce(&other.unit))
            .any(|(other_pid, other_counter)| other_pid == self_pid && other_counter > counter)
}

/// #FEED-331 (pure): the scope the sweep stops, if any: under pressure, the
/// heaviest one of a session neither in `live` nor in `live_elsewhere`,
/// whose owner is no longer `alive` (never `self_pid`: a start in flight
/// here is no run yet), or (#EXP-2335) an older scope this process left
/// beside a live session's newest ([`superseded`]).
pub fn reap_pick<'a>(
    scopes: &'a [ScopeSeen],
    live: &HashSet<String>,
    live_elsewhere: &dyn Fn(&str) -> bool,
    self_pid: u32,
    alive: &dyn Fn(u32) -> bool,
) -> Option<&'a ScopeSeen> {
    let orphan = |scope: &ScopeSeen| {
        !live.contains(&scope.session)
            && scope_owner_pid(&scope.unit).is_some_and(|pid| pid != self_pid && !alive(pid))
            && !live_elsewhere(&scope.session)
    };
    scopes
        .iter()
        .filter(|scope| scope.over_high)
        .filter(|scope| orphan(scope) || superseded(scope, scopes, self_pid))
        .max_by_key(|scope| scope.bytes)
}

/// #EXP-2335 (pure): the scopes the sweep stops whatever the pressure: each
/// of a session no run here drives (not in `live`, not `live_elsewhere`),
/// owned by this process (`self_pid`: its run ended, was released or failed
/// to start) or by a dead one, and seen run-less for [`LEFTOVER_GRACE`]
/// (`run_less_since`, updated here: a scope's first run-less sighting, gone
/// once it is driven again or gone). A scope another LIVE process owns (the
/// daemon beside the app) is that process's to sweep.
pub fn leftover_picks(
    scopes: &[ScopeSeen],
    live: &HashSet<String>,
    live_elsewhere: &dyn Fn(&str) -> bool,
    self_pid: u32,
    alive: &dyn Fn(u32) -> bool,
    now: std::time::Instant,
    run_less_since: &mut std::collections::HashMap<String, std::time::Instant>,
) -> Vec<String> {
    let run_less: Vec<&ScopeSeen> = scopes
        .iter()
        .filter(|scope| !live.contains(&scope.session))
        .filter(|scope| scope_owner_pid(&scope.unit).is_some_and(|pid| pid == self_pid || !alive(pid)))
        .filter(|scope| !live_elsewhere(&scope.session))
        .collect();
    run_less_since.retain(|unit, _| run_less.iter().any(|scope| &scope.unit == unit));
    let mut picks = Vec::new();
    for scope in run_less {
        let since = *run_less_since.entry(scope.unit.clone()).or_insert(now);
        if now.saturating_duration_since(since) >= LEFTOVER_GRACE {
            picks.push(scope.unit.clone());
        }
    }
    picks.sort_unstable();
    picks
}

/// The scope's cgroup directory (`systemctl show -p ControlGroup`).
fn scope_cgroup(unit: &str) -> Option<PathBuf> {
    let output = eagent::process::background_command("systemctl")
        .args(["--user", "show", "-p", "ControlGroup", "--value", unit])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let group = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!group.is_empty()).then(|| Path::new(eagent::engine::starved::CGROUP_ROOT).join(group.trim_start_matches('/')))
}

fn read_u64(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// What reclaim cannot take back from a cgroup: `anon` + `shmem` of its
/// `memory.stat` text ([`ScopeSeen::bytes`]); `None` when neither is there.
pub fn unreclaimable(memory_stat: &str) -> Option<u64> {
    let field = |name: &str| {
        memory_stat
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(' ')?.trim().parse::<u64>().ok())
    };
    match (field("anon"), field("shmem")) {
        (None, None) => None,
        (anon, shmem) => Some(anon.unwrap_or(0) + shmem.unwrap_or(0)),
    }
}

/// One scope's [`ScopeSeen`] read off its cgroup `dir`.
pub fn scope_seen(unit: &str, session: &str, dir: &Path) -> ScopeSeen {
    let bytes = std::fs::read_to_string(dir.join("memory.stat"))
        .ok()
        .and_then(|stat| unreclaimable(&stat))
        .or_else(|| read_u64(&dir.join("memory.current")))
        .unwrap_or(0);
    let over_high = dir.parent().is_some_and(|slice| {
        matches!(
            (read_u64(&slice.join("memory.current")), read_u64(&slice.join("memory.high"))),
            (Some(current), Some(high)) if current > high
        )
    });
    ScopeSeen { unit: unit.to_string(), session: session.to_string(), bytes, over_high }
}

/// #EXP-2869 (pure): the scopes this host may sweep: of a session that ran
/// from its data folder (`here`, [`crate::run_registry::sessions_here`]), or
/// that this process started (a start that failed has no record). A second
/// daemon's leftovers are that daemon's, whoever is alive.
pub fn ours_to_sweep(scopes: Vec<ScopeSeen>, here: &HashSet<String>, self_pid: u32) -> Vec<ScopeSeen> {
    scopes
        .into_iter()
        .filter(|scope| here.contains(&scope.session) || scope_owner_pid(&scope.unit) == Some(self_pid))
        .collect()
}

/// Every session scope on this host whose session `keep` accepts, read
/// once (the real-cgroup test reads only its own).
pub fn scopes_on_host(keep: &dyn Fn(&str) -> bool) -> Vec<ScopeSeen> {
    let mut scopes = Vec::new();
    for session in eagent::run_scope::sessions_with_scopes() {
        if !keep(&session) {
            continue;
        }
        for unit in eagent::run_scope::session_scope_units(&session) {
            let Some(dir) = scope_cgroup(&unit) else { continue };
            scopes.push(scope_seen(&unit, &session, &dir));
        }
    }
    scopes
}

/// #FEED-331: the hosts' sweep beat: under memory pressure, stops the
/// heaviest leftover scope ([`reap_pick`]), one per beat. Linux only;
/// blocking (systemctl). Returns the unit it stopped.
pub fn reap_scope_under_pressure(data_dir: &Path, live: &HashSet<String>) -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let here = crate::run_registry::sessions_here(data_dir);
    let scopes = ours_to_sweep(scopes_on_host(&|_| true), &here, std::process::id());
    let alive = |pid: u32| Path::new(&format!("/proc/{pid}")).exists();
    let elsewhere = |session: &str| live_on_host(data_dir, session);
    let pick = reap_pick(&scopes, live, &elsewhere, std::process::id(), &alive)?;
    log::warn!(
        "session teardown [{}]: {} holds {:.1} GB (beyond page cache) of a slice over its limit and no run drives it: stopping it",
        pick.session,
        pick.unit,
        pick.bytes as f64 / (1u64 << 30) as f64
    );
    eagent::run_scope::stop_scope_units(std::slice::from_ref(&pick.unit)).then(|| pick.unit.clone())
}

/// #EXP-2335: the hosts' sweep beat: stops every scope run-less for
/// [`LEFTOVER_GRACE`] ([`leftover_picks`]), pressure or not. Linux only;
/// blocking (systemctl). Returns the units it stopped.
pub fn sweep_leftover_scopes(data_dir: &Path, live: &HashSet<String>) -> Vec<String> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    static RUN_LESS: std::sync::Mutex<Option<std::collections::HashMap<String, std::time::Instant>>> =
        std::sync::Mutex::new(None);
    let here = crate::run_registry::sessions_here(data_dir);
    let scopes = ours_to_sweep(scopes_on_host(&|_| true), &here, std::process::id());
    let alive = |pid: u32| Path::new(&format!("/proc/{pid}")).exists();
    let elsewhere = |session: &str| live_on_host(data_dir, session);
    let picks = {
        let mut seen = RUN_LESS.lock().unwrap_or_else(|p| p.into_inner());
        let seen = seen.get_or_insert_with(Default::default);
        leftover_picks(&scopes, live, &elsewhere, std::process::id(), &alive, std::time::Instant::now(), seen)
    };
    if picks.is_empty() {
        return picks;
    }
    for unit in &picks {
        let held = scopes.iter().find(|scope| &scope.unit == unit).map_or(0, |scope| scope.bytes);
        log::info!(
            "session teardown: {unit} has had no run here for {} min ({:.1} GB beyond page cache): stopping it",
            LEFTOVER_GRACE.as_secs() / 60,
            held as f64 / (1u64 << 30) as f64
        );
    }
    eagent::run_scope::stop_scope_units(&picks);
    picks
}

/// The sweep (pure): the sessions with a scope on this host whose
/// synced row is ENDED and that no run here drives right now. A row this
/// host cannot see (another team, not synced yet) is never swept.
pub fn ended_with_scopes(rows: &[SessionRow], scoped: &[String], live: &HashSet<String>) -> Vec<String> {
    scoped
        .iter()
        .filter(|session| !live.contains(session.as_str()))
        .filter(|session| rows.iter().any(|row| row.id == **session && row.is_ended()))
        .cloned()
        .collect()
}

// ---- #EXP-1514: the agent spaces this host keeps for its sessions ----
//
// A space lives with its SESSION (D 5), kept by the host that launched its
// space run: the run's end leaves it (row 13), and only these close it: an
// attached engine's end for a session that ended, was deleted or left this
// device (`engine::lifecycle`), this host's sweep beat for one that did so
// while no run of it was live here ([`sweep_spaces`]), the person signing out
// ([`close_account_spaces`]), the switch going off (`epilot::shutdown`) and
// the list's Close. A person's chat never ends by itself, so these are all.
// At its start a host takes its own sessions' spaces over ([`start_spaces`],
// [`settle_spaces`], row 15); never another host's (the desktop app and the
// daemon are two devices on one machine and share the run records).

/// #EXP-1514: the kept sessions whose row this process has seen (a launch
/// here, the adoption's settle, a sweep): gone after that = deleted.
static SPACE_ROWS_SEEN: std::sync::Mutex<Option<HashSet<String>>> = std::sync::Mutex::new(None);

fn spaces_seen<T>(with: impl FnOnce(&mut HashSet<String>) -> T) -> T {
    let mut seen = SPACE_ROWS_SEEN.lock().unwrap_or_else(|p| p.into_inner());
    with(seen.get_or_insert_with(HashSet::new))
}

/// #EXP-1514: a launch here made `session_id` a space run: its row exists.
pub fn saw_space_row(session_id: &str) {
    spaces_seen(|seen| seen.insert(session_id.to_string()));
}

/// #EXP-1514 (row 15): where a session is, as this host's synced row says:
/// ended, or on another device = `Ended`; no row = `Unknown`, never ended.
pub fn space_session_here(row: Option<&SessionRow>, device_id: &str) -> crate::computer::SessionHere {
    match row {
        None => crate::computer::SessionHere::Unknown,
        Some(row) if row.is_ended() || !row.on_device(device_id) => crate::computer::SessionHere::Ended,
        Some(_) => crate::computer::SessionHere::Live,
    }
}

/// #EXP-1514 (row 15), step 1, at the host's start, before any launch: its
/// run record notes each session's first space from now on (`had_space`),
/// the offer's cache starts to fill (the first launch then reads a real
/// answer), and the spaces of the sessions whose records name THIS host
/// (`device_id`) are held, or destroyed when the switch is off. Settle the
/// answer once the rows are in sync ([`settle_spaces`]).
pub fn start_spaces(data_dir: &Path, device_id: &str, switch_on: bool) -> crate::computer::Adoption {
    let records = data_dir.to_path_buf();
    crate::computer::set_space_made_observer(move |session_id| crate::run_registry::note_space_made(&records, session_id));
    let _ = crate::computer::space_offer();
    let ours = crate::run_registry::space_sessions(data_dir, device_id);
    if !ours.is_empty() {
        log::info!("computer use: adopting the agent spaces of {} session(s) of this host (switch {})", ours.len(), if switch_on { "on" } else { "off" });
    }
    crate::computer::adopt_spaces(&ours, switch_on)
}

/// #EXP-1514 (row 15), step 2: the held spaces as this host's synced rows
/// say: live here = kept; ended or elsewhere = destroyed unless a host
/// process here drives a run of it (the run registry, read right before);
/// no row = the hold goes and its own grants decide. Blocking (the
/// compositor): off any UI thread.
pub fn settle_spaces(adoption: crate::computer::Adoption, data_dir: &Path, rows: &[SessionRow], device_id: &str) {
    adoption.settle(
        |session_id| {
            let row = rows.iter().find(|row| row.id == session_id);
            if row.is_some() {
                saw_space_row(session_id);
            }
            space_session_here(row, device_id)
        },
        |session_id| live_on_host(data_dir, session_id),
    );
}

/// #EXP-1514 (row 14), pure: which of this host's kept spaces (`kept`)
/// close on its sweep beat: those whose session is ended, on another
/// device, or gone after this host saw its row (`seen`: deleted). Judged
/// only by the rows of the account they belong to (`account_of`, their run
/// record's: an account switch is no deletion), never while a host process
/// here drives a run of them (`live`: its engine's end decides). A row this
/// host never saw says nothing: kept. Notes the rows it sees in `seen`.
pub fn spaces_to_close(
    kept: &[String],
    rows: &[SessionRow],
    account_id: &str,
    device_id: &str,
    seen: &mut HashSet<String>,
    account_of: &dyn Fn(&str) -> Option<String>,
    live: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    seen.retain(|session| kept.contains(session));
    let mut close = Vec::new();
    for session in kept {
        if account_of(session).is_some_and(|account| account != account_id) {
            continue;
        }
        let row = rows.iter().find(|row| row.id == *session);
        if row.is_some() {
            seen.insert(session.clone());
        }
        if live(session) {
            continue;
        }
        let gone = match row {
            Some(row) => row.is_ended() || !row.on_device(device_id),
            None => seen.contains(session),
        };
        if gone {
            close.push(session.clone());
        }
    }
    close
}

/// #EXP-1514 (row 14): the host's sweep beat (the daemon's and the desktop
/// app's, every [`crate::computer::kept_spaces`] against `rows`, which must
/// be in sync and of `account_id`): a kept session that ended, was deleted
/// or left this device while no run of it was live here has its space
/// closed now. Blocking (the compositor). Returns the sessions closed.
pub fn sweep_spaces(data_dir: &Path, rows: &[SessionRow], account_id: &str, device_id: &str) -> Vec<String> {
    let kept = crate::computer::kept_spaces();
    if kept.is_empty() {
        return Vec::new();
    }
    let close = spaces_seen(|seen| {
        spaces_to_close(
            &kept,
            rows,
            account_id,
            device_id,
            seen,
            &|session| crate::run_registry::get(data_dir, session).map(|record| record.account_id),
            &|session| live_on_host(data_dir, session),
        )
    });
    for session in &close {
        log::info!("session teardown [{session}]: ended, deleted or moved away: its agent space closes");
        crate::computer::close_space(session);
    }
    close
}

/// #EXP-1514 (row 14), pure: the kept spaces a sign-out of `account_id`
/// closes: its sessions' (by their run records), and any whose record is
/// gone.
pub fn spaces_of_account(kept: &[String], account_id: &str, account_of: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    kept.iter().filter(|session| account_of(session).is_none_or(|account| account == account_id)).cloned().collect()
}

/// #EXP-1514 (row 14): the person signs out of `account_id` here: every
/// space this host keeps for that account's sessions closes. Blocking (the
/// compositor): off any UI thread.
pub fn close_account_spaces(data_dir: &Path, account_id: &str) -> Vec<String> {
    let kept = crate::computer::kept_spaces();
    let close = spaces_of_account(&kept, account_id, &|session| crate::run_registry::get(data_dir, session).map(|record| record.account_id));
    for session in &close {
        log::info!("session teardown [{session}]: signed out: its agent space closes");
        crate::computer::close_space(session);
    }
    close
}

/// #EXP-1514 (row 14): a sign-out in a process that keeps nothing (the
/// CLI's `logout`, beside the daemon): the spaces of `account_id`'s
/// sessions whose records name the host `device_id` close at the desktop.
pub fn close_recorded_spaces(data_dir: &Path, device_id: &str, account_id: &str) -> Vec<String> {
    let close: Vec<String> = crate::run_registry::space_sessions(data_dir, device_id)
        .into_iter()
        .filter(|session| crate::run_registry::get(data_dir, session).is_some_and(|record| record.account_id == account_id))
        .collect();
    for session in &close {
        crate::computer::close_space(session);
    }
    close
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stack_started_from_the_worktree_is_its_sessions() {
        let worktree = Path::new("/repos/acme.worktrees/exp-session-c026c74a");
        let listing = "\
c026\t/repos/acme.worktrees/exp-session-c026c74a\t/repos/acme.worktrees/exp-session-c026c74a/docker-compose.yml
c026\t/repos/acme.worktrees/exp-session-c026c74a\t/repos/acme.worktrees/exp-session-c026c74a/docker-compose.yml
cap9122\t/tmp/cap\t/tmp/cap/a.yml,/repos/acme.worktrees/exp-session-c026c74a/apps/web/compose.yml
exponential\t/repos/acme\t/repos/acme/docker-compose.yml
sibling\t/repos/acme.worktrees/exp-session-c026c74a2\t/repos/acme.worktrees/exp-session-c026c74a2/compose.yml
\t/repos/acme.worktrees/exp-session-c026c74a\t
";
        assert_eq!(compose_projects_in(listing, worktree), vec!["c026".to_string(), "cap9122".to_string()]);
    }

    #[test]
    fn only_a_session_worktree_owns_stacks() {
        assert!(is_session_worktree(Path::new("/repos/acme.worktrees/exp-session-c026c74a")));
        assert!(is_session_worktree(Path::new("/repos/acme.worktrees/exp-EXP-42")));
        assert!(!is_session_worktree(Path::new("/repos/acme")), "the main checkout");
        assert!(!is_session_worktree(Path::new("/repos/acme.worktrees")));
        assert!(!is_session_worktree(Path::new("/")));
        assert!(!is_session_worktree(Path::new("/home/u/.local/share/exponential/scratch/abc")));
    }

    #[test]
    fn a_session_that_is_not_the_worktrees_owner_keeps_its_stacks() {
        let dir = std::env::temp_dir().join(format!("exp-teardown-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // The main checkout: no docker is ever asked, nothing comes down
        // (the scope stop for an unknown session is a no-op).
        let session = "00000000-0000-4000-8000-00000000e868";
        assert!(end_session_processes(&dir, session, Some(&dir)).is_empty());
        assert!(end_session_processes(&dir, session, None).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #EXP-1917 (the proof the issue asks for): a run is killed, the
    /// session is revived before the killed run's teardown thread ran: the
    /// teardown stops the old run's scope and the new run's survives. On a
    /// host without run scopes there is nothing to stop.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_killed_runs_teardown_spares_the_revived_runs_scope() {
        let mode = eagent::run_scope::ScopeMode::current();
        if *mode == eagent::run_scope::ScopeMode::Off {
            return;
        }
        let session = format!("00000000-0000-4000-8000-{:012}", 1917_000_000u64 + u64::from(std::process::id()));
        let spawn = || {
            let argv = mode.wrap_for("sleep", &["300".to_string()], Some(&session));
            std::process::Command::new(&argv[0]).args(&argv[1..]).spawn().expect("a scoped sleep")
        };
        let listed = |count: usize| {
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            loop {
                let units = eagent::run_scope::session_scope_units(&session);
                if units.len() >= count || std::time::Instant::now() > deadline {
                    return units;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        let alive = |child: &mut std::process::Child| matches!(child.try_wait(), Ok(None));
        let mut old = spawn();
        // The killed run's end reads its units ...
        let units = listed(1);
        assert_eq!(units.len(), 1, "{units:?}");
        // ... the revive starts a new run (and its record) before the
        // teardown thread got to run.
        let mut revived = spawn();
        assert_eq!(listed(2).len(), 2);
        let dir = std::env::temp_dir().join(format!("exp-teardown-revive-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut record = crate::run_registry::sample_record(&session);
        record.host_pid = Some(std::process::id());
        crate::run_registry::record(&dir, record);
        teardown_run(&dir, &session, None, &units);
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while alive(&mut old) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        let old_gone = !alive(&mut old);
        let revived_alive = alive(&mut revived);
        eagent::run_scope::stop_session_scopes(&session);
        let _ = old.kill();
        let _ = revived.kill();
        let _ = old.wait();
        let _ = revived.wait();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(old_gone, "the killed run's scope is stopped");
        assert!(revived_alive, "the revived run's scope survives the old run's teardown");
    }

    /// #EXP-1909: one teardown can take minutes (docker); a session revived
    /// meanwhile is asked about again right before its turn and stays.
    #[test]
    fn the_sweep_asks_again_before_each_teardown() {
        let dir = std::env::temp_dir().join(format!("exp-teardown-ask-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ended = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let revived = std::cell::Cell::new(false);
        let mut torn = Vec::new();
        let swept = sweep_each(
            &dir,
            &ended,
            &|session| !(session == "b" && revived.get()),
            |session| {
                // While `a` comes down, a person messages `b`.
                revived.set(true);
                torn.push(session.to_string());
            },
        );
        assert_eq!(torn, vec!["a".to_string(), "c".to_string()]);
        assert_eq!(swept, torn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #EXP-1911: the app and the daemon share a machine. A session that
    /// reads ended in THIS host's rows (stale: its sync is behind) while the
    /// other host process drives a run of it keeps everything.
    #[test]
    fn a_session_live_in_the_host_registry_is_never_swept() {
        let dir = std::env::temp_dir().join(format!("exp-teardown-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let live = "00000000-0000-4000-8000-0000000a1911".to_string();
        let mut record = crate::run_registry::sample_record(&live);
        record.host_pid = Some(std::process::id());
        crate::run_registry::record(&dir, record);
        let ended = vec!["00000000-0000-4000-8000-00000000e911".to_string(), live.clone()];
        let mut torn = Vec::new();
        let swept = sweep_each(&dir, &ended, &|_| true, |session| torn.push(session.to_string()));
        assert_eq!(torn, vec![ended[0].clone()], "ended in the rows, live on the host: untouched");
        assert_eq!(swept, torn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #EXP-1909: the ending run's own record never holds its worktree; on
    /// the sweep a live run of the session itself does (it was revived).
    #[test]
    fn on_the_sweep_the_sessions_own_live_run_holds_its_worktree() {
        let dir = std::env::temp_dir().join(format!("exp-teardown-held-{}", std::process::id()));
        let worktree = dir.join("acme.worktrees").join("exp-session-0000e909");
        std::fs::create_dir_all(&worktree).unwrap();
        let session = "00000000-0000-4000-8000-00000000e909";
        let mut record = crate::run_registry::sample_record(session);
        record.cwd = worktree.clone();
        record.host_pid = Some(std::process::id());
        crate::run_registry::record(&dir, record);
        assert!(!held_by_live_run(&dir, Some(session), &worktree), "the end: its own record");
        assert!(held_by_live_run(&dir, None, &worktree), "the sweep: a run of it is live again");
        assert!(held_by_live_run(&dir, Some("another"), &worktree));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn row(id: &str, status: &str) -> SessionRow {
        serde_json::from_value(serde_json::json!({ "id": id, "status": status })).unwrap()
    }

    fn on_device(id: &str, status: &str, device: &str) -> SessionRow {
        serde_json::from_value(serde_json::json!({ "id": id, "status": status, "device_id": device })).unwrap()
    }

    /// #EXP-1514 (row 14): a chat that ended and one deleted after its idle
    /// release (no engine of either here) are closed within a beat; a chat
    /// that idles (released, or this host restarted) keeps its space.
    #[test]
    fn an_ended_and_a_deleted_chat_close_within_a_beat_an_idle_one_keeps_its_space() {
        let kept: Vec<String> = ["ended", "deleted", "idle"].iter().map(|s| s.to_string()).collect();
        let mut seen = HashSet::new();
        let account = |_: &str| Some("acct".to_string());
        let nobody = |_: &str| false;
        // The beat while all three rows are there: the ended one goes.
        let rows = vec![on_device("ended", "ended", "dev"), on_device("deleted", "idle", "dev"), on_device("idle", "idle", "dev")];
        assert_eq!(spaces_to_close(&kept, &rows, "acct", "dev", &mut seen, &account, &nobody), ["ended"]);
        // The person deletes the released chat: its row is gone by the next beat.
        let kept: Vec<String> = ["deleted", "idle"].iter().map(|s| s.to_string()).collect();
        let rows = vec![on_device("idle", "idle", "dev")];
        assert_eq!(spaces_to_close(&kept, &rows, "acct", "dev", &mut seen, &account, &nobody), ["deleted"]);
        // Beats go by: the idle chat keeps its space.
        let kept = vec!["idle".to_string()];
        for _ in 0..3 {
            assert!(spaces_to_close(&kept, &rows, "acct", "dev", &mut seen, &account, &nobody).is_empty());
        }
    }

    /// #EXP-1514: a missing row is unknown: a session whose row this host
    /// never saw keeps its space (a cold store, another team), and the
    /// adoption asks it as `Unknown`, never `Ended`.
    #[test]
    fn a_missing_row_is_unknown() {
        let kept = vec!["never-seen".to_string()];
        let mut seen = HashSet::new();
        assert!(spaces_to_close(&kept, &[], "acct", "dev", &mut seen, &|_| None, &|_| false).is_empty());
        assert!(seen.is_empty());
        assert_eq!(space_session_here(None, "dev"), crate::computer::SessionHere::Unknown);
        assert_eq!(space_session_here(Some(&on_device("s", "idle", "dev")), "dev"), crate::computer::SessionHere::Live);
        assert_eq!(space_session_here(Some(&on_device("s", "running", "dev")), "dev"), crate::computer::SessionHere::Live);
        assert_eq!(space_session_here(Some(&on_device("s", "ended", "dev")), "dev"), crate::computer::SessionHere::Ended);
        assert_eq!(space_session_here(Some(&on_device("s", "idle", "other")), "dev"), crate::computer::SessionHere::Ended);
    }

    /// #EXP-1514: the desktop app and the daemon are two devices on one
    /// machine sharing the run records: each adopts only the spaces its
    /// own launches made, a session that moved to the other is closed only
    /// while no run of it is live there, and another account's sessions are
    /// never judged by this account's rows.
    #[test]
    fn the_app_never_closes_a_daemon_sessions_space_and_the_other_way_round() {
        let dir = std::env::temp_dir().join(format!("exp-spaces-hosts-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for (session, host) in [("s-app", Some("dev-app")), ("s-cli", Some("dev-cli")), ("s-none", None)] {
            let mut record = crate::run_registry::sample_record(session);
            record.set_space_host(host);
            crate::run_registry::record(&dir, record);
        }
        assert_eq!(crate::run_registry::space_sessions(&dir, "dev-app"), ["s-app"]);
        assert_eq!(crate::run_registry::space_sessions(&dir, "dev-cli"), ["s-cli"]);
        // The app keeps s-app; its row moved to the daemon, which drives it now.
        let kept = vec!["s-app".to_string()];
        let rows = vec![on_device("s-app", "running", "dev-cli")];
        let mut seen = HashSet::new();
        let account = |_: &str| Some("acct".to_string());
        assert!(spaces_to_close(&kept, &rows, "acct", "dev-app", &mut seen, &account, &|_| true).is_empty(), "a live run there");
        assert_eq!(spaces_to_close(&kept, &rows, "acct", "dev-app", &mut seen, &account, &|_| false), ["s-app"], "it left: no run of it is live");
        // Another account's session is not judged by these rows.
        let other = |_: &str| Some("acct-2".to_string());
        assert!(spaces_to_close(&kept, &[], "acct", "dev-app", &mut seen, &other, &|_| false).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #EXP-1514 (row 14): a sign-out closes every space this host keeps
    /// for the account's sessions (and any whose record is gone), never
    /// another signed-in account's.
    #[test]
    fn a_sign_out_closes_every_kept_space_of_the_account() {
        let kept: Vec<String> = ["mine-1", "mine-2", "theirs", "no-record"].iter().map(|s| s.to_string()).collect();
        let account_of = |session: &str| match session {
            "theirs" => Some("acct-2".to_string()),
            "no-record" => None,
            _ => Some("acct".to_string()),
        };
        assert_eq!(spaces_of_account(&kept, "acct", &account_of), ["mine-1", "mine-2", "no-record"]);
    }

    #[test]
    fn the_sweep_takes_only_ended_sessions_no_run_here_drives() {
        let rows = vec![row("ended", "ended"), row("idle", "idle"), row("live", "ended"), row("working", "working")];
        let scoped: Vec<String> =
            ["ended", "idle", "live", "working", "unknown"].iter().map(|s| s.to_string()).collect();
        let live: HashSet<String> = ["live".to_string()].into();
        assert_eq!(ended_with_scopes(&rows, &scoped, &live), vec!["ended".to_string()]);
    }

    /// #FEED-331: under pressure the heaviest scope no run drives goes,
    /// never a live session's nor a sibling process's.
    #[test]
    fn the_heaviest_leftover_scope_goes_under_pressure() {
        let scope = |unit: &str, session: &str, gb: u64, over_high: bool| ScopeSeen {
            unit: unit.to_string(),
            session: session.to_string(),
            bytes: gb << 30,
            over_high,
        };
        assert_eq!(scope_owner_pid("run-exp-d2821233-ecfa-45f1-abd0-b7ecab54d163-3068217x9.scope"), Some(3068217));
        assert_eq!(scope_owner_pid("run-exp-aaaa-1-1x0.scope"), Some(1));
        assert_eq!(scope_owner_pid("ssh.service"), None);
        let alive = |pid: u32| pid == 2649 || pid == 10;
        let nobody = |_: &str| false;
        let live: HashSet<String> = HashSet::from(["live".to_string()]);
        let scopes = vec![
            scope("run-exp-orphan-3068217x9.scope", "orphan", 8, true),
            scope("run-exp-small-3068217x2.scope", "small", 1, true),
            scope("run-exp-live-3068217x1.scope", "live", 12, true),
            scope("run-exp-sibling-2649x0.scope", "sibling", 20, true),
        ];
        let pick = |scopes: &[ScopeSeen], elsewhere: &dyn Fn(&str) -> bool| {
            reap_pick(scopes, &live, elsewhere, 10, &alive).map(|scope| scope.session.clone())
        };
        assert_eq!(pick(&scopes, &nobody), Some("orphan".to_string()), "the mint case");
        assert_eq!(pick(&scopes, &|session: &str| session == "orphan"), Some("small".to_string()), "run by another process here");
        // This process's own scopes (a start in flight, an idle run) stay.
        let own = vec![scope("run-exp-idle-10x3.scope", "idle", 2, true)];
        assert_eq!(pick(&own, &nobody), None);
        // No pressure: nothing goes.
        let calm: Vec<ScopeSeen> = scopes.iter().cloned().map(|scope| ScopeSeen { over_high: false, ..scope }).collect();
        assert_eq!(pick(&calm, &nobody), None);
        // #EXP-2335: a live session's earlier scope of this process (the
        // 1dad7222 case: vite + a relay in x74 beside the live x146) goes
        // under pressure; its newest never does, nor a sibling process's.
        let live_both: HashSet<String> = HashSet::from(["switched".to_string()]);
        let switched = vec![
            scope("run-exp-switched-10x74.scope", "switched", 2, true),
            scope("run-exp-switched-10x146.scope", "switched", 3, true),
            scope("run-exp-switched-2649x1.scope", "switched", 9, true),
        ];
        assert_eq!(
            reap_pick(&switched, &live_both, &nobody, 10, &alive).map(|scope| scope.unit.as_str()),
            Some("run-exp-switched-10x74.scope")
        );
        let calm_switch: Vec<ScopeSeen> = switched.iter().cloned().map(|scope| ScopeSeen { over_high: false, ..scope }).collect();
        assert_eq!(reap_pick(&calm_switch, &live_both, &nobody, 10, &alive), None);
    }

    #[test]
    fn a_scope_nonce_is_its_owner_and_counter() {
        assert_eq!(scope_nonce("run-exp-1dad7222-74c8-4981-94bf-b823fe14f590-649012x146.scope"), Some((649012, 146)));
        assert_eq!(scope_nonce("run-exp-x-649012.scope"), None);
        assert_eq!(scope_nonce("run-exp-x-ax1.scope"), None);
    }

    /// #EXP-2335: what a scope weighs is what reclaim cannot take back. The
    /// 2026-12-03 sample: a cargo build's scope read 9.6 GB, 8.2 of it cache.
    #[test]
    fn a_scope_weighs_its_anon_and_shmem_never_its_page_cache() {
        let stat = "anon 1260322816\nfile 8657182720\nkernel 1\nshmem 169959424\nfile_mapped 606711808\n";
        assert_eq!(unreclaimable(stat), Some(1260322816 + 169959424));
        assert_eq!(unreclaimable("anon 5\n"), Some(5));
        assert_eq!(unreclaimable("anon_thp 5\nfile 9\n"), None, "a prefix is no field");
    }

    /// #EXP-2335: a run-less scope of this process (or a dead one) goes
    /// after the grace, pressure or not: the 6377ebbf case (its stalled
    /// run's x88 kept 10.4 GB under the live app). A live run, a run of
    /// another live process here, and a scope driven again keep theirs.
    #[test]
    fn a_run_less_scope_goes_after_the_grace() {
        let scope = |unit: &str, session: &str| ScopeSeen {
            unit: unit.to_string(),
            session: session.to_string(),
            bytes: 1 << 30,
            over_high: false,
        };
        let alive = |pid: u32| pid == 10 || pid == 2649;
        let nobody = |_: &str| false;
        let live: HashSet<String> = HashSet::from(["working".to_string()]);
        let scopes = vec![
            scope("run-exp-stalled-10x88.scope", "stalled"),
            scope("run-exp-working-10x90.scope", "working"),
            scope("run-exp-daemons-2649x3.scope", "daemons"),
            scope("run-exp-quit-3068217x9.scope", "quit"),
        ];
        let mut seen = std::collections::HashMap::new();
        let t0 = std::time::Instant::now();
        let picks = |at: std::time::Instant, seen: &mut std::collections::HashMap<String, std::time::Instant>, scopes: &[ScopeSeen], elsewhere: &dyn Fn(&str) -> bool| {
            leftover_picks(scopes, &live, elsewhere, 10, &alive, at, seen)
        };
        assert!(picks(t0, &mut seen, &scopes, &nobody).is_empty(), "first sighting");
        assert!(picks(t0 + LEFTOVER_GRACE / 2, &mut seen, &scopes, &nobody).is_empty());
        assert_eq!(
            picks(t0 + LEFTOVER_GRACE, &mut seen, &scopes, &nobody),
            vec!["run-exp-quit-3068217x9.scope".to_string(), "run-exp-stalled-10x88.scope".to_string()]
        );
        // Driven again (a resume) before the grace: the clock starts over.
        let mut seen = std::collections::HashMap::new();
        assert!(picks(t0, &mut seen, &scopes, &nobody).is_empty());
        let resumed = |session: &str| session == "stalled";
        assert!(picks(t0 + LEFTOVER_GRACE / 2, &mut seen, &scopes, &resumed).is_empty());
        assert_eq!(
            picks(t0 + LEFTOVER_GRACE, &mut seen, &scopes, &nobody),
            vec!["run-exp-quit-3068217x9.scope".to_string()],
            "stalled was driven meanwhile"
        );
    }

    /// #EXP-2869: a scope of a session this data folder has never run stays,
    /// dead owner or not; this process's own start without a record does not.
    #[test]
    fn another_data_folders_scopes_are_not_ours_to_sweep() {
        let scope = |unit: &str, session: &str| ScopeSeen {
            unit: unit.to_string(),
            session: session.to_string(),
            bytes: 1,
            over_high: true,
        };
        let here: HashSet<String> = HashSet::from(["ours".to_string()]);
        let scopes = vec![
            scope("run-exp-ours-77x1.scope", "ours"),
            scope("run-exp-theirs-77x2.scope", "theirs"),
            scope("run-exp-theirs-2649x3.scope", "theirs"),
            scope("run-exp-failed-10x4.scope", "failed"),
        ];
        let left = ours_to_sweep(scopes, &here, 10);
        let units: Vec<&str> = left.iter().map(|scope| scope.unit.as_str()).collect();
        assert_eq!(units, vec!["run-exp-ours-77x1.scope", "run-exp-failed-10x4.scope"]);
    }

    /// #EXP-2335: the sweep on REAL cgroups, in a private slice whose
    /// `memory.high` (192 MB) a 256 MB hog holds it over: the run-less hog
    /// scope is read (its anon weight, the slice over its limit), picked by
    /// the grace sweep and stopped (its cgroup gone); the live session's scope keeps running. The units are named
    /// `exptest-…`, never `run-…`: the user manager's `run-.scope.d` drop-in
    /// would put a `run-exp-` scope into expbg.slice. Opt-in (a systemd user
    /// manager, python3): `EXP_REAL_CGROUP_TEST=1 cargo test -p coding
    /// real_cgroup -- --ignored`. Touches only its own units.
    #[test]
    #[ignore]
    fn real_cgroup_leftover_scope_is_stopped() {
        if std::env::var("EXP_REAL_CGROUP_TEST").as_deref() != Ok("1") || !cfg!(target_os = "linux") {
            return;
        }
        let pid = std::process::id();
        let slice = format!("exp-cgtest-{pid}.slice");
        let leftover = format!("00000000-0000-4000-8000-{pid:012}");
        let working = format!("00000000-0000-4000-9000-{pid:012}");
        let systemctl = |args: &[&str]| {
            std::process::Command::new("systemctl").arg("--user").args(args).output().expect("systemctl")
        };
        let unit_of = |session: &str, n: u32| format!("exptest-{session}-{pid}x{n}.scope");
        let start = |session: &str, n: u32, hog: bool| {
            let script = if hog {
                "exec python3 -c 'import time; b=bytearray(256<<20); [b.__setitem__(i,1) for i in range(0,len(b),4096)]; time.sleep(600)'"
            } else {
                "exec sleep 600"
            };
            std::process::Command::new("systemd-run")
                .args(["--user", "--scope", "--quiet", "--collect", &format!("--unit={}", unit_of(session, n)), &format!("--slice={slice}")])
                .args(["--", "sh", "-c", script])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("systemd-run")
        };
        let (leftover_unit, working_unit) = (unit_of(&leftover, 1), unit_of(&working, 2));
        let mut working_child = start(&working, 2, false);
        // The slice exists once its first unit runs: cap it, then the hog.
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while std::time::Instant::now() < deadline && scope_cgroup(&working_unit).is_none_or(|dir| !dir.exists()) {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(systemctl(&["set-property", "--runtime", &slice, "MemoryHigh=192M"]).status.success());
        let mut leftover_child = start(&leftover, 1, true);
        let cleanup = || {
            let _ = systemctl(&["stop", &leftover_unit, &working_unit]);
            let _ = systemctl(&["stop", &slice]);
        };
        let read = || -> Vec<ScopeSeen> {
            [(&leftover_unit, &leftover), (&working_unit, &working)]
                .into_iter()
                .filter_map(|(unit, session)| Some(scope_seen(unit, session, &scope_cgroup(unit).filter(|dir| dir.exists())?)))
                .collect()
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        let mut scopes = read();
        while std::time::Instant::now() < deadline {
            scopes = read();
            if scopes.len() == 2 && scopes.iter().any(|scope| scope.unit == leftover_unit && scope.bytes >= 150 << 20 && scope.over_high) {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let cgroup = scope_cgroup(&leftover_unit);
        let hogged = scopes.iter().any(|scope| scope.unit == leftover_unit && scope.bytes >= 150 << 20 && scope.over_high);
        if !hogged || !cgroup.as_ref().is_some_and(|dir| dir.to_string_lossy().contains(&slice)) {
            cleanup();
            panic!("the hog never held its private slice over its limit: {scopes:?} in {cgroup:?}");
        }
        let cgroup = cgroup.unwrap();
        let live: HashSet<String> = HashSet::from([working.clone()]);
        let alive = |pid: u32| Path::new(&format!("/proc/{pid}")).exists();
        let nobody = |_: &str| false;
        let mut seen = std::collections::HashMap::new();
        let t0 = std::time::Instant::now();
        assert!(leftover_picks(&scopes, &live, &nobody, pid, &alive, t0, &mut seen).is_empty());
        let picks = leftover_picks(&scopes, &live, &nobody, pid, &alive, t0 + LEFTOVER_GRACE, &mut seen);
        assert_eq!(picks, vec![leftover_unit.clone()]);
        let mut stop = vec!["stop".to_string(), "--no-block".to_string()];
        stop.extend(picks);
        let stop: Vec<&str> = stop.iter().map(String::as_str).collect();
        assert!(systemctl(&stop).status.success());
        let gone = std::time::Instant::now() + Duration::from_secs(20);
        while std::time::Instant::now() < gone && cgroup.exists() {
            std::thread::sleep(Duration::from_millis(200));
        }
        let stopped = !cgroup.exists();
        let working_left = scope_cgroup(&working_unit).is_some_and(|dir| dir.exists());
        let _ = leftover_child.wait();
        cleanup();
        let _ = working_child.wait();
        assert!(stopped, "the leftover scope's cgroup is gone");
        assert!(working_left, "the live session's scope kept running");
    }
}
