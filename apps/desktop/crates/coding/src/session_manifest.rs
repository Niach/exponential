//! #EXP-1868: what a session created OUTSIDE its cgroup scope, deleted when it
//! ends.
//!
//! The scope stop ([`crate::session_teardown`]) takes every process a session
//! started, but not what those processes left on disk or in other daemons: an
//! iOS simulator (~30 GB each; the MacBook went 41 GB → 0 in 5 h on
//! 2026-11-16, one simulator per capture session), an Android AVD, a
//! DerivedData or `/tmp` build dir, a compose project and its volumes. Those
//! are listed by whoever creates them (`scripts/lanes/session-manifest.sh add
//! <kind> <value>`, the Fastfile, the capture scripts) in ONE file per session,
//! `~/.local/state/exponential/session-manifests/<session id>`, one
//! `<kind>\t<value>` line each, and [`clean`] deletes exactly those when the
//! session ends or the daemon's sweep reaps it after a crash. No guessing by
//! name. Same on macOS and Linux.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// Overrides [`manifest_dir`] (tests, isolated setups).
pub const MANIFEST_DIR_ENV: &str = "EXP_SESSION_MANIFEST_DIR";

/// One thing a session created.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// An iOS simulator UDID: `xcrun simctl delete`.
    Simulator(String),
    /// An Android AVD name: `avdmanager delete avd`, else its files.
    Avd(String),
    /// A directory: `rm -rf`, only under [`dir_allowed`]'s roots.
    Dir(PathBuf),
    /// A compose project: `docker compose -p <name> down --volumes`.
    Compose(String),
    /// #FEED-306: a running `scripts/lanes/lane.sh` (its pid): its whole
    /// process tree is ended (TERM, then KILL), only while that pid still
    /// runs a lane.sh of THIS session ([`lane_is_sessions`]).
    Lane(u32),
}

/// `~/.local/state/exponential/session-manifests` (XDG_STATE_HOME honoured),
/// the same dir `scripts/lanes/session-manifest.sh` writes.
pub fn manifest_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(MANIFEST_DIR_ENV).filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let state = std::env::var_os("XDG_STATE_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))?;
    Some(state.join("exponential/session-manifests"))
}

fn valid_session(session: &str) -> bool {
    !session.is_empty() && session.len() <= 64 && session.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The sessions that have a manifest in `dir`.
pub fn sessions_with_manifests(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut sessions: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| valid_session(name))
        .collect();
    sessions.sort();
    sessions
}

/// Append a `dir` entry to `session`'s manifest in `dir` (once; best-effort).
/// The Rust twin of `scripts/lanes/session-manifest.sh add dir <path>`.
pub fn record_dir(dir: &Path, session: &str, path: &Path) {
    if !valid_session(session) || !path.is_absolute() {
        return;
    }
    let file = dir.join(session);
    let line = format!("dir\t{}", path.display());
    if std::fs::read_to_string(&file).is_ok_and(|text| text.lines().any(|existing| existing == line)) {
        return;
    }
    let appended = std::fs::create_dir_all(dir).and_then(|()| {
        use std::io::Write as _;
        let mut out = std::fs::OpenOptions::new().create(true).append(true).open(&file)?;
        writeln!(out, "{line}")
    });
    if let Err(err) = appended {
        log::warn!("session manifest [{session}]: could not record {}: {err:#}", path.display());
    }
}

/// A manifest's entries in order, each once. Unknown kinds and malformed lines
/// are skipped (a newer writer's kind is no reason to keep the rest).
pub fn parse(text: &str) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    for line in text.lines() {
        let Some((kind, value)) = line.split_once('\t') else { continue };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        let entry = match kind {
            "sim" if valid_udid(value) => Entry::Simulator(value.to_string()),
            "avd" if valid_name(value) => Entry::Avd(value.to_string()),
            "dir" if value.starts_with('/') => Entry::Dir(PathBuf::from(value)),
            "compose" if valid_name(value) => Entry::Compose(value.to_string()),
            "lane" => match value.parse::<u32>() {
                Ok(pid) if pid > 1 && pid <= i32::MAX as u32 => Entry::Lane(pid),
                _ => continue,
            },
            _ => continue,
        };
        if !entries.contains(&entry) {
            entries.push(entry);
        }
    }
    entries
}

fn valid_udid(value: &str) -> bool {
    value.len() == 36 && value.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// An AVD or compose project name: letters, digits, `_`, `-`, `.` (never a path).
fn valid_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !value.starts_with('.')
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// May a manifest's `dir` be deleted? Only strictly INSIDE one of `roots` (a
/// temp dir, Xcode's DerivedData, fastlane's caches, the session's worktree), after `..` and
/// symlinks are resolved: never a root itself, a home, a repo or `/`.
pub fn dir_allowed(dir: &Path, roots: &[PathBuf]) -> bool {
    let Ok(dir) = std::fs::canonicalize(dir) else { return false };
    roots.iter().filter_map(|root| std::fs::canonicalize(root).ok()).any(|root| dir != root && dir.starts_with(&root))
}

/// #EXP-2150: where sessions keep their private builds (`CARGO_TARGET_DIR`
/// under `~/.cache/exp-<id>/`): never a root of its own ([`dir_allowed`]
/// would then take `~/.cache/uv`), only its `exp-*` entries
/// ([`cache_dir_allowed`]).
pub fn cache_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
}

/// Is `dir` an `exp-*` entry of `cache`, or inside one (symlinks and `..`
/// resolved)? Every recorded `~/.cache/exp-<id>/target` was refused until
/// #EXP-2150, and its record went with the manifest: 7 targets of 14-18 GB
/// filled mint's disk on 2026-11-25.
pub fn cache_dir_allowed(dir: &Path, cache: &Path) -> bool {
    let (Ok(dir), Ok(cache)) = (std::fs::canonicalize(dir), std::fs::canonicalize(cache)) else { return false };
    dir.strip_prefix(&cache)
        .ok()
        .and_then(|rest| rest.components().next())
        .is_some_and(|first| first.as_os_str().to_string_lossy().starts_with("exp-"))
}

/// The session of `dir`'s manifests, other than `session`, whose own `dir`
/// entry overlaps `path` (the same dir, inside it, or around it): what two
/// sessions list is not one's to delete.
fn listed_by_another(manifests: &Path, session: &str, path: &Path) -> Option<String> {
    let resolve = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let path = resolve(path);
    sessions_with_manifests(manifests).into_iter().filter(|other| other != session).find(|other| {
        std::fs::read_to_string(manifests.join(other)).is_ok_and(|text| {
            parse(&text).iter().any(|entry| {
                matches!(entry, Entry::Dir(dir) if { let dir = resolve(dir); dir.starts_with(&path) || path.starts_with(&dir) })
            })
        })
    })
}

/// Why a cache dir stays although its session ended: another session lists
/// it, a process has it open (or its cwd in it), or that cannot be told.
fn cache_dir_held(manifests: &Path, session: &str, path: &Path) -> Option<String> {
    if let Some(other) = listed_by_another(manifests, session, path) {
        return Some(format!("session {other} lists it too"));
    }
    let real = std::fs::canonicalize(path).ok()?;
    match crate::cargo_target_gc::open_files_under(&real) {
        Some(open) if open.is_empty() => None,
        Some(_) => Some("a process has it open".to_string()),
        None => Some("its open files cannot be read".to_string()),
    }
}

/// The session id prefix an `exp-<8 hex>[-…]` cache dir is named after.
fn cache_dir_session(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("exp-")?;
    let prefix = rest.get(..8)?;
    let hex = prefix.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    (hex && matches!(rest.as_bytes().get(8), None | Some(b'-'))).then_some(prefix)
}

/// The cargo targets in `cache`'s dirs named after `session` (the dir itself
/// or up to two levels in), whether or not its manifest lists them.
fn cache_targets_of(cache: &Path, session: &str) -> Vec<PathBuf> {
    let mut targets = Vec::new();
    let Ok(entries) = std::fs::read_dir(cache) else { return targets };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if cache_dir_session(&name).is_some_and(|prefix| session.starts_with(prefix)) {
            collect_targets(&entry.path(), 2, &mut targets);
        }
    }
    targets.sort();
    targets
}

/// A dir cargo made, by the tag it writes (never some other tool's cache).
fn is_cargo_made(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("CACHEDIR.TAG")).is_ok_and(|tag| tag.contains("created by cargo"))
}

fn collect_targets(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if !dir.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return;
    }
    if is_cargo_made(dir) {
        out.push(dir.to_path_buf());
    } else if depth > 0 {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            collect_targets(&entry.path(), depth - 1, out);
        }
    }
}

/// #EXP-2150: the sessions of `known` that still have a cargo target in a
/// cache dir named after them. A name two known sessions could own is
/// nobody's ([`remove_cache_targets`] takes only what this returns).
pub fn sessions_with_cache_targets<'a>(cache: &Path, known: impl Iterator<Item = &'a str> + Clone) -> Vec<String> {
    let mut sessions = Vec::new();
    for entry in std::fs::read_dir(cache).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(prefix) = cache_dir_session(&name) else { continue };
        let mut owners = known.clone().filter(|id| id.starts_with(prefix));
        let (Some(owner), None) = (owners.next(), owners.next()) else { continue };
        if !cache_targets_of(cache, owner).is_empty() {
            sessions.push(owner.to_string());
        }
    }
    sessions.sort();
    sessions.dedup();
    sessions
}

/// #EXP-2150: deletes the ended `session`'s cargo targets in the cache dirs
/// named after it (nothing else there: a dir can hold a rig's scripts), each
/// only while no other session lists it and no process has it open.
pub fn remove_cache_targets(manifests: &Path, cache: &Path, session: &str) -> Vec<(PathBuf, Outcome)> {
    if !valid_session(session) {
        return Vec::new();
    }
    cache_targets_of(cache, session)
        .into_iter()
        .map(|target| {
            let outcome = match cache_dir_held(manifests, session, &target) {
                Some(why) => Outcome::Kept(why),
                None => match std::fs::remove_dir_all(&target) {
                    Ok(()) => Outcome::Removed,
                    Err(err) => Outcome::Kept(err.to_string()),
                },
            };
            log::info!("session manifest [{session}]: target {} → {outcome:?}", target.display());
            (target, outcome)
        })
        .collect()
}

/// The roots a session's `dir` entries may live under on this machine.
pub fn dir_roots(worktree: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = vec![std::env::temp_dir(), PathBuf::from("/tmp"), PathBuf::from("/var/tmp")];
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        roots.push(home.join("Library/Developer/Xcode/DerivedData"));
        // The Fastfile's per-tag snapshot caches (`exp-<tag>-sg`).
        roots.push(home.join("Library/Caches/tools.fastlane"));
    }
    if let Some(worktree) = worktree.filter(|worktree| crate::session_teardown::is_session_worktree(worktree)) {
        roots.push(worktree.to_path_buf());
    }
    roots
}

/// What one entry's cleanup runs (pure; `None` = refused or nothing to run).
/// `Dir` and an `Avd` without `avdmanager` are file removals, not commands.
pub fn command_for(entry: &Entry) -> Option<Vec<String>> {
    let argv = |args: &[&str]| Some(args.iter().map(|arg| arg.to_string()).collect());
    match entry {
        Entry::Simulator(udid) => argv(&["xcrun", "simctl", "delete", udid]),
        Entry::Avd(name) => argv(&["avdmanager", "delete", "avd", "-n", name]),
        Entry::Compose(project) => {
            argv(&["docker", "compose", "-p", project, "down", "--volumes", "--remove-orphans", "--timeout", "10"])
        }
        Entry::Dir(_) | Entry::Lane(_) => None,
    }
}

/// What runs before a simulator's delete (its failure is ignored).
pub fn shutdown_command(udid: &str) -> Vec<String> {
    ["xcrun", "simctl", "shutdown", udid].iter().map(|arg| arg.to_string()).collect()
}

/// How one entry went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Removed,
    /// Already gone (nothing to do).
    Gone,
    /// Refused (a `dir` outside the allowed roots) or failed: kept on record.
    Kept(String),
}

/// Deletes every entry of `session`'s manifest under `dir`, then the manifest
/// itself. Entries that failed are logged, never retried for ever: the
/// manifest goes either way (a simulator that cannot be deleted now will not
/// be deletable by a later sweep either). Blocking.
pub fn clean(dir: &Path, session: &str, worktree: Option<&Path>) -> Vec<(Entry, Outcome)> {
    let mut results = clean_with(dir, session, &dir_roots(worktree), cache_home().as_deref());
    // 2026-12-05 (9894c609's MacBook audit): what sessions leave behind
    // without listing it. Linux needs neither: the run's scopes take its
    // processes, and its temp dirs are a scope's too.
    if cfg!(target_os = "macos") && valid_session(session) {
        for dir in session_temp_dirs(&temp_roots(), session) {
            let entry = Entry::Dir(dir);
            let outcome = clean_entry(&entry, &temp_roots());
            log::info!("session manifest [{session}]: unlisted {entry:?} → {outcome:?}");
            results.push((entry, outcome));
        }
        for (pid, outcome) in end_session_processes(session) {
            log::info!("session manifest [{session}]: leftover process {pid} → {outcome:?}");
            results.push((Entry::Lane(pid), outcome));
        }
    }
    results
}

/// The temp roots a session's unlisted build dirs live under.
fn temp_roots() -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/tmp"), std::env::temp_dir()];
    roots.dedup();
    roots
}

/// (pure on the listing) The dirs directly under `roots` a session named
/// after itself: `<id8>`, `<id8>-*`, `exp-<id8>` and `exp-<id8>-*`, where
/// `<id8>` = the session id's first 8 characters (9894c609 found 9.4 GB of
/// `/tmp/<id8>-*` DerivedData and logs of ended sessions on the MacBook).
pub fn session_temp_dirs(roots: &[PathBuf], session: &str) -> Vec<PathBuf> {
    let id8: String = session.chars().take(8).collect();
    if id8.len() < 8 {
        return Vec::new();
    }
    let ours = |name: &str| temp_dir_id8(name) == Some(id8.as_str());
    let mut dirs: Vec<PathBuf> = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else { continue };
        for entry in entries.flatten() {
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_dir && entry.file_name().to_str().is_some_and(ours) && !dirs.contains(&entry.path()) {
                dirs.push(entry.path());
            }
        }
    }
    dirs.sort();
    dirs
}

/// (pure) The `<id8>` a temp dir is named after: `<id8>`, `<id8>-*`,
/// `exp-<id8>` or `exp-<id8>-*`, `<id8>` = 8 lowercase hex characters (a
/// session id's first 8). [`session_temp_dirs`] and [`crate::disk_keeper`]
/// match by it.
pub fn temp_dir_id8(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("exp-").unwrap_or(name);
    let id8 = rest.get(..8)?;
    let hex = id8.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    (hex && matches!(rest.as_bytes().get(8), None | Some(b'-'))).then_some(id8)
}

/// (pure) The pids of a `ps -A -E -ww -o pid= -o command=` listing whose
/// environment names `session` (`EXP_MCP_SESSION_ID=<session>` as a whole
/// word), never `self_pid`.
pub fn session_pids(listing: &str, session: &str, self_pid: u32) -> Vec<u32> {
    let wanted = format!("EXP_MCP_SESSION_ID={session}");
    listing
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let (pid, rest) = line.split_once(char::is_whitespace)?;
            let pid: u32 = pid.parse().ok()?;
            (pid != self_pid && rest.split_whitespace().any(|word| word == wanted)).then_some(pid)
        })
        .collect()
}

/// 2026-12-05: the processes of an ENDED session still running on a Mac
/// (no scopes there): an `enet_feed_stub` 15 days old, `dev:capture`
/// stacks. Found by the session id in their environment (`ps -E`, own
/// processes only), never by name; each with its tree: TERM, then KILL.
#[cfg(unix)]
fn end_session_processes(session: &str) -> Vec<(u32, Outcome)> {
    let Some(listing) = ps(&["-A", "-E", "-ww", "-o", "pid=", "-o", "command="]) else { return Vec::new() };
    let found = session_pids(&listing, session, std::process::id());
    if found.is_empty() {
        return Vec::new();
    }
    let table = ps(&["-A", "-o", "pid=", "-o", "ppid="]).unwrap_or_default();
    let mut pids: Vec<u32> = Vec::new();
    for pid in &found {
        for member in tree_pids(&table, *pid) {
            if !pids.contains(&member) && member != std::process::id() {
                pids.push(member);
            }
        }
    }
    signal_all(&pids, libc::SIGTERM);
    let deadline = std::time::Instant::now() + LANE_KILL_GRACE;
    while any_running(&pids) && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    if any_running(&pids) {
        signal_all(&pids, libc::SIGKILL);
    }
    found
        .into_iter()
        .map(|pid| (pid, if any_running(&[pid]) { Outcome::Kept("survived KILL".to_string()) } else { Outcome::Removed }))
        .collect()
}

#[cfg(not(unix))]
fn end_session_processes(_session: &str) -> Vec<(u32, Outcome)> {
    Vec::new()
}

fn clean_with(dir: &Path, session: &str, roots: &[PathBuf], cache: Option<&Path>) -> Vec<(Entry, Outcome)> {
    if !valid_session(session) {
        return Vec::new();
    }
    let path = dir.join(session);
    let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
    let results: Vec<(Entry, Outcome)> =
        parse(&text).into_iter().map(|entry| {
            let outcome = match &entry {
                Entry::Lane(pid) => end_lane(*pid, session),
                // #EXP-2150: `~/.cache/exp-*`, outside every root.
                Entry::Dir(path)
                    if !dir_allowed(path, roots) && cache.is_some_and(|cache| cache_dir_allowed(path, cache)) =>
                {
                    match cache_dir_held(dir, session, path) {
                        Some(why) => Outcome::Kept(format!("{}: {why}", path.display())),
                        None => clean_entry(&entry, &[cache.unwrap_or(path).to_path_buf()]),
                    }
                }
                _ => clean_entry(&entry, roots),
            };
            log::info!("session manifest [{session}]: {entry:?} → {outcome:?}");
            (entry, outcome)
        }).collect();
    let _ = std::fs::remove_file(&path);
    results
}

fn clean_entry(entry: &Entry, roots: &[PathBuf]) -> Outcome {
    match entry {
        Entry::Dir(dir) => {
            if !dir.exists() {
                return Outcome::Gone;
            }
            if !dir_allowed(dir, roots) {
                return Outcome::Kept(format!("{} is outside the temp, DerivedData and worktree roots", dir.display()));
            }
            match std::fs::remove_dir_all(dir) {
                Ok(()) => Outcome::Removed,
                Err(err) => Outcome::Kept(err.to_string()),
            }
        }
        Entry::Avd(name) => {
            let ran = command_for(entry).and_then(|argv| run(&argv));
            if ran == Some(true) {
                return Outcome::Removed;
            }
            remove_avd_files(name)
        }
        Entry::Simulator(_) if !cfg!(target_os = "macos") => Outcome::Kept("no simctl here".to_string()),
        Entry::Simulator(udid) => {
            // A booted simulator refuses `delete`: shut it down first (an
            // already shut-down one fails this, harmlessly).
            let _ = run(&shutdown_command(udid));
            match command_for(entry).and_then(|argv| run(&argv)) {
                Some(true) => Outcome::Removed,
                Some(false) => Outcome::Kept("the command failed".to_string()),
                None => Outcome::Kept("the command did not run".to_string()),
            }
        }
        _ => match command_for(entry).and_then(|argv| run(&argv)) {
            Some(true) => Outcome::Removed,
            Some(false) => Outcome::Kept("the command failed".to_string()),
            None => Outcome::Kept("the command did not run".to_string()),
        },
    }
}

/// How long a lane job gets between TERM and KILL (lane.sh's own
/// `LANE_KILL_GRACE_SECONDS` default is longer: a teardown should not wait
/// on a build that ignores TERM).
const LANE_KILL_GRACE: Duration = Duration::from_secs(10);

/// #FEED-306: the lane.sh at `pid` and every process under it, ended. A
/// session's lane job must not outlive the session: on 2026-11-24 a stopped
/// session's cargo build (its lane.sh reparented to pid 1) held mint's
/// `expbg.slice` over its `memory.high` for four hours, and every new engine
/// start there failed. Only a pid that still runs a lane.sh of `session`
/// ([`lane_is_sessions`]): a pid reused since by anything else is left alone.
#[cfg(unix)]
fn end_lane(pid: u32, session: &str) -> Outcome {
    if !crate::process::is_alive(pid) {
        return Outcome::Gone;
    }
    let args = ps(&["-o", "args=", "-p", &pid.to_string()]).unwrap_or_default();
    if !lane_is_sessions(&args, &process_environ(pid), session) {
        return Outcome::Gone;
    }
    let tree = || ps(&["-A", "-o", "pid=", "-o", "ppid="]).map(|table| tree_pids(&table, pid)).unwrap_or_else(|| vec![pid]);
    let mut pids = tree();
    signal_all(&pids, libc::SIGTERM);
    let deadline = std::time::Instant::now() + LANE_KILL_GRACE;
    while any_running(&pids) && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    if any_running(&pids) {
        // Whatever forked meanwhile goes too.
        for extra in tree() {
            if !pids.contains(&extra) {
                pids.push(extra);
            }
        }
        signal_all(&pids, libc::SIGKILL);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while any_running(&pids) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    if any_running(&pids) {
        Outcome::Kept(format!("lane job {pid}: a process of its tree survived KILL"))
    } else {
        Outcome::Removed
    }
}

#[cfg(not(unix))]
fn end_lane(_pid: u32, _session: &str) -> Outcome {
    Outcome::Kept("no lane jobs here".to_string())
}

/// Is the process whose command line is `args` and environment `environ`
/// (NUL- or space-separated `KEY=value`s) a lane.sh started by `session`?
pub fn lane_is_sessions(args: &str, environ: &str, session: &str) -> bool {
    let wanted = format!("EXP_MCP_SESSION_ID={session}");
    args.contains("lane.sh")
        && environ.split(|c: char| c == '\0' || c.is_whitespace()).any(|pair| pair == wanted)
}

/// `pid` and all its descendants in a `ps -A -o pid= -o ppid=` table.
pub fn tree_pids(table: &str, pid: u32) -> Vec<u32> {
    let rows: Vec<(u32, u32)> = table
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace().map(|field| field.parse::<u32>().ok());
            Some((fields.next()??, fields.next()??))
        })
        .collect();
    let mut tree = vec![pid];
    let mut grown = true;
    while grown {
        grown = false;
        for (child, parent) in &rows {
            if tree.contains(parent) && !tree.contains(child) {
                tree.push(*child);
                grown = true;
            }
        }
    }
    tree
}

#[cfg(unix)]
fn ps(args: &[&str]) -> Option<String> {
    let out = terminal::process::background_command(terminal::process::system_tool("ps")).args(args).stdin(std::process::Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The environment of `pid`: `/proc` on Linux, `ps eww` elsewhere (it
/// appends the environment of our own processes to the command).
#[cfg(unix)]
fn process_environ(pid: u32) -> String {
    if let Ok(bytes) = std::fs::read(format!("/proc/{pid}/environ")) {
        return String::from_utf8_lossy(&bytes).into_owned();
    }
    ps(&["eww", "-o", "command=", "-p", &pid.to_string()]).unwrap_or_default()
}

#[cfg(unix)]
fn signal_all(pids: &[u32], signal: libc::c_int) {
    for pid in pids {
        if *pid > 1 && *pid <= i32::MAX as u32 {
            // SAFETY: a plain signal to a positive pid of the tree.
            unsafe { libc::kill(*pid as libc::pid_t, signal) };
        }
    }
}

/// Any of `pids` still running (a zombie has ended: only its parent's
/// wait is left).
#[cfg(unix)]
fn any_running(pids: &[u32]) -> bool {
    pids.iter().any(|pid| {
        crate::process::is_alive(*pid)
            && ps(&["-o", "stat=", "-p", &pid.to_string()]).is_some_and(|stat| {
                let stat = stat.trim();
                !stat.is_empty() && !stat.starts_with('Z')
            })
    })
}

/// `avdmanager` missing or failing: the AVD's `<name>.avd` dir and `<name>.ini`
/// under `ANDROID_AVD_HOME` (else `~/.android/avd`).
fn remove_avd_files(name: &str) -> Outcome {
    let home = std::env::var_os("ANDROID_AVD_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".android/avd")));
    let Some(home) = home else { return Outcome::Kept("no AVD home".to_string()) };
    let avd = home.join(format!("{name}.avd"));
    let ini = home.join(format!("{name}.ini"));
    if !avd.exists() && !ini.exists() {
        return Outcome::Gone;
    }
    let dir = std::fs::remove_dir_all(&avd);
    let _ = std::fs::remove_file(&ini);
    match dir {
        Ok(()) => Outcome::Removed,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Outcome::Removed,
        Err(err) => Outcome::Kept(err.to_string()),
    }
}

/// Runs `argv` quietly, bounded: `Some(success)`, `None` = never started.
/// On the login shell's PATH: a macOS app starts with launchd's bare one,
/// where docker (`/usr/local/bin`, `/opt/homebrew/bin`) never resolves.
fn run(argv: &[String]) -> Option<bool> {
    let (program, args) = argv.split_first()?;
    let mut child = terminal::process::background_command(program)
        .args(args)
        .env("PATH", terminal::pty::login_path())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let deadline = std::time::Instant::now() + Duration::from_secs(180);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status.success()),
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Some(false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_sessions_unlisted_temp_dirs_are_named_after_it() {
        let root = std::env::temp_dir().join(format!("sm-temp-{}", std::process::id()));
        for name in ["d239f874", "d239f874-dd", "exp-d239f874-stack", "d239f8745", "xd239f874", "d239f87"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        std::fs::write(root.join("d239f874-log.txt"), b"").unwrap();
        let names: Vec<String> = super::session_temp_dirs(&[root.clone()], "d239f874-aaaa-4bbb-8ccc-000000000000")
            .iter()
            .map(|dir| dir.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["d239f874", "d239f874-dd", "exp-d239f874-stack"]);
        assert!(super::session_temp_dirs(&[root.clone()], "short").is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_sessions_processes_are_found_by_its_id_in_their_environment() {
        let session = "38919a1b-aaaa-4bbb-8ccc-000000000000";
        let listing = format!(
            "  101 node enet_feed_stub.js HOME=/Users/d EXP_MCP_SESSION_ID={session} PATH=/bin\n\
               102 node dev:capture EXP_MCP_SESSION_ID={session}x\n\
               103 bun dev EXP_MCP_SESSION_ID=other\n\
               104 sh -c x EXP_MCP_SESSION_ID={session}\n"
        );
        assert_eq!(super::session_pids(&listing, session, 104), vec![101]);
        assert_eq!(super::session_pids(&listing, session, 1), vec![101, 104]);
    }

    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("exp-manifest-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_manifest_parses_each_entry_once_and_skips_what_it_cannot_trust() {
        let text = "sim\tA1B2C3D4-0000-4000-8000-00000000E868\n\
                    sim\tA1B2C3D4-0000-4000-8000-00000000E868\n\
                    sim\tnot-a-udid\n\
                    avd\texp_s339_pixel\n\
                    avd\t../../.ssh\n\
                    dir\t/tmp/s339-dd\n\
                    dir\trelative/dir\n\
                    compose\tcap9122\n\
                    compose\tbad name\n\
                    volume\tsomething-newer\n\
                    no tab here\n";
        assert_eq!(
            parse(text),
            vec![
                Entry::Simulator("A1B2C3D4-0000-4000-8000-00000000E868".into()),
                Entry::Avd("exp_s339_pixel".into()),
                Entry::Dir("/tmp/s339-dd".into()),
                Entry::Compose("cap9122".into()),
            ]
        );
    }

    #[test]
    fn a_recorded_dir_is_written_once_and_cleaned_with_the_session() {
        let manifests = temp("record");
        let xdg = std::env::temp_dir().join(format!("exp-manifest-record-xdg-{}", std::process::id()));
        std::fs::create_dir_all(xdg.join("data")).unwrap();
        record_dir(&manifests, "s1875", &xdg);
        record_dir(&manifests, "s1875", &xdg);
        record_dir(&manifests, "../bad", &xdg);
        assert_eq!(parse(&std::fs::read_to_string(manifests.join("s1875")).unwrap()), vec![Entry::Dir(xdg.clone())]);
        assert_eq!(std::fs::read_dir(&manifests).unwrap().count(), 1);
        clean(&manifests, "s1875", None);
        assert!(!xdg.exists());
        let _ = std::fs::remove_dir_all(&manifests);
    }

    /// #EXP-2150 regression: a private target under `~/.cache/exp-<id>` was
    /// recorded, refused at the session's end, and its record dropped.
    #[test]
    fn a_recorded_private_target_goes_with_its_session() {
        let base = temp("cache");
        let cache = base.join("cache");
        let manifests = base.join("manifests");
        std::fs::create_dir_all(&manifests).unwrap();
        for dir in ["exp-5e551010/target/debug", "exp-5e551011/target", "uv/wheels", "exp-shared", "exponential-desktop"] {
            std::fs::create_dir_all(cache.join(dir)).unwrap();
        }
        let list = |session: &str, dirs: &[&str]| {
            let text: String = dirs.iter().map(|dir| format!("dir\t{}\n", cache.join(dir).display())).collect();
            std::fs::write(manifests.join(session), text).unwrap();
        };
        list("5e551010-aaaa", &["exp-5e551010", "uv", "exp-shared", "exponential-desktop", "exp-5e551010/../uv"]);
        list("5e551011-bbbb", &["exp-shared/mine"]);
        let results = clean_with(&manifests, "5e551010-aaaa", &[], Some(&cache));
        assert_eq!(results[0].1, Outcome::Removed, "the session's own cache dir");
        assert!(!cache.join("exp-5e551010").exists());
        assert!(matches!(results[1].1, Outcome::Kept(_)) && cache.join("uv/wheels").exists(), "never another cache");
        assert!(matches!(&results[2].1, Outcome::Kept(why) if why.contains("5e551011-bbbb")), "{:?}", results[2]);
        assert!(matches!(results[3].1, Outcome::Kept(_)) && cache.join("exponential-desktop").exists());
        assert!(cache.join("uv").exists(), "`..` resolves out of it");
        assert!(cache.join("exp-shared").exists() && cache.join("exp-5e551011/target").exists());
        assert!(!cache_dir_allowed(&cache, &cache), "never the cache itself");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// #EXP-2150: a private target nobody recorded, in a dir named after its
    /// session: only the cargo target goes, only when the name has one
    /// owner, and never while a process has it open.
    #[test]
    fn an_unrecorded_private_target_goes_once_its_one_session_ended() {
        let base = temp("orphan");
        let cache = base.join("cache");
        let manifests = base.join("manifests");
        std::fs::create_dir_all(&manifests).unwrap();
        let target = |dir: &str| {
            std::fs::create_dir_all(cache.join(dir)).unwrap();
            std::fs::write(cache.join(dir).join("CACHEDIR.TAG"), "# This file is a cache directory tag created by cargo.\n").unwrap();
        };
        for dir in ["exp-aaaa1111/target", "exp-aaaa1111-b/wt/target", "exp-bbbb2222/target", "exp-ede224/target", "exp-cccc3333/target"] {
            target(dir);
        }
        std::fs::write(cache.join("exp-aaaa1111/rig.sh"), "").unwrap();
        std::fs::create_dir_all(cache.join("exp-aaaa1111/other-cache")).unwrap();
        std::fs::write(cache.join("exp-aaaa1111/other-cache/CACHEDIR.TAG"), "some other tool").unwrap();
        // Two sessions could own exp-bbbb2222; nobody known owns cccc3333.
        let known = ["aaaa1111-0000", "bbbb2222-0000", "bbbb2222-1111"];
        assert_eq!(sessions_with_cache_targets(&cache, known.iter().copied()), ["aaaa1111-0000"]);

        let held = cache.join("exp-aaaa1111/target/held.lock");
        let open = std::fs::File::create(&held).unwrap();
        let results = remove_cache_targets(&manifests, &cache, "aaaa1111-0000");
        #[cfg(target_os = "linux")]
        {
            assert!(held.exists(), "a process has it open: {results:?}");
            assert!(!cache.join("exp-aaaa1111-b/wt/target").exists(), "{results:?}");
        }
        drop(open);
        remove_cache_targets(&manifests, &cache, "aaaa1111-0000");
        assert!(!cache.join("exp-aaaa1111/target").exists());
        assert!(cache.join("exp-aaaa1111/rig.sh").exists(), "only the target");
        assert!(cache.join("exp-aaaa1111/other-cache").exists(), "only a target cargo made");
        for dir in ["exp-bbbb2222/target", "exp-ede224/target", "exp-cccc3333/target"] {
            assert!(cache.join(dir).exists(), "{dir}");
        }
        assert!(sessions_with_cache_targets(&cache, known.iter().copied()).is_empty(), "nothing left to sweep");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn each_kind_runs_its_own_delete() {
        let argv = |entry: Entry| command_for(&entry).unwrap().join(" ");
        assert_eq!(argv(Entry::Simulator("U".into())), "xcrun simctl delete U");
        assert_eq!(shutdown_command("U").join(" "), "xcrun simctl shutdown U");
        assert_eq!(argv(Entry::Avd("a".into())), "avdmanager delete avd -n a");
        assert_eq!(argv(Entry::Compose("c".into())), "docker compose -p c down --volumes --remove-orphans --timeout 10");
        assert_eq!(command_for(&Entry::Dir("/tmp/x".into())), None);
    }

    #[test]
    fn a_dir_goes_only_from_inside_an_allowed_root() {
        let root = temp("roots");
        let inside = root.join("s339-dd");
        std::fs::create_dir_all(inside.join("Build")).unwrap();
        let roots = vec![root.clone()];
        assert!(dir_allowed(&inside, &roots));
        assert!(!dir_allowed(&root, &roots), "never a root itself");
        assert!(!dir_allowed(&inside.join("../.."), &roots), "`..` resolves out of it");
        assert!(!dir_allowed(Path::new("/"), &roots));
        #[cfg(unix)]
        {
            let link = root.join("link-out");
            std::os::unix::fs::symlink("/", &link).unwrap();
            assert!(!dir_allowed(&link, &roots), "a symlink out of the root is not inside it");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The whole path on disk: a session's manifest lists a build dir inside a
    /// temp root, a dir outside every root and an AVD; the end deletes the
    /// first and the AVD's files, refuses the second, and drops the manifest.
    #[test]
    fn clean_deletes_what_the_manifest_lists_and_nothing_else() {
        let base = temp("clean");
        let manifests = base.join("manifests");
        std::fs::create_dir_all(&manifests).unwrap();
        let build = std::env::temp_dir().join(format!("exp-manifest-build-{}", std::process::id()));
        std::fs::create_dir_all(build.join("DerivedData")).unwrap();
        let outside = base.join("not-a-temp-root");
        std::fs::create_dir_all(&outside).unwrap();
        let session = "00000000-0000-4000-8000-00000000e868";
        std::fs::write(
            manifests.join(session),
            format!("dir\t{}\ndir\t/definitely/not/there\n", build.display()),
        )
        .unwrap();
        let results = clean(&manifests, session, None);
        assert_eq!(results[0], (Entry::Dir(build.clone()), Outcome::Removed));
        assert!(!build.exists(), "the listed build dir is gone");
        assert_eq!(results[1].1, Outcome::Gone);
        assert!(!manifests.join(session).exists(), "the manifest goes with the session");
        assert!(outside.exists(), "an unlisted dir is never touched");
        // A dir outside every root is refused even when listed (roots of
        // their own: a CI checkout can itself live under the temp dir).
        let root = base.join("root");
        std::fs::create_dir_all(root.join("build")).unwrap();
        let roots = vec![root.clone()];
        assert!(dir_allowed(&root.join("build"), &roots));
        assert!(!dir_allowed(&outside, &roots), "a dir beside the root is not inside it");
        assert_eq!(clean_entry(&Entry::Dir(outside.clone()), &roots), Outcome::Kept(format!(
            "{} is outside the temp, DerivedData and worktree roots",
            outside.display()
        )));
        assert!(outside.exists(), "a refused dir stays");
        assert!(clean(&manifests, session, None).is_empty(), "nothing left to clean");
        assert_eq!(sessions_with_manifests(&manifests), Vec::<String>::new());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_lane_entry_is_a_pid_and_its_tree_is_read_off_ps() {
        assert_eq!(parse("lane\t4242\nlane\t1\nlane\tabc\nlane\t-3\n"), vec![Entry::Lane(4242)]);
        let table = "    1     0\n  100     1\n  200   100\n  201   200\n  300     1\n  202   201\n";
        let mut tree = tree_pids(table, 100);
        tree.sort();
        assert_eq!(tree, vec![100, 200, 201, 202]);
        assert!(lane_is_sessions("/bin/sh scripts/lanes/lane.sh heavy x -- cargo build", "A=1\0EXP_MCP_SESSION_ID=s306\0", "s306"));
        assert!(!lane_is_sessions("/bin/sh scripts/lanes/lane.sh heavy x", "EXP_MCP_SESSION_ID=s3060\0", "s306"), "another session");
        assert!(!lane_is_sessions("cargo build", "EXP_MCP_SESSION_ID=s306\0", "s306"), "a reused pid");
    }

    /// #FEED-306 regression: a session's lane job (lane.sh and the build
    /// under it) outlived the session. The session's end now ends the job
    /// its manifest lists, and never another session's.
    #[cfg(unix)]
    #[test]
    fn the_sessions_lane_job_ends_with_the_session() {
        let base = temp("lane");
        let manifests = base.join("manifests");
        std::fs::create_dir_all(&manifests).unwrap();
        // A stand-in lane.sh (only its name and env matter) with a child.
        let script = base.join("lane.sh");
        std::fs::write(&script, "sleep 300 &\nwait\n").unwrap();
        let start = |session: &str| {
            std::process::Command::new("sh").arg(&script).env("EXP_MCP_SESSION_ID", session).spawn().unwrap()
        };
        let mut ours = start("s306-ours");
        let mut theirs = start("s306-theirs");
        std::thread::sleep(Duration::from_millis(300));
        let table = ps(&["-A", "-o", "pid=", "-o", "ppid="]).unwrap();
        let ours_tree = tree_pids(&table, ours.id());
        assert_eq!(ours_tree.len(), 2, "lane.sh and its sleep: {ours_tree:?}");
        std::fs::write(manifests.join("s306-ours"), format!("lane\t{}\nlane\t{}\n", ours.id(), theirs.id())).unwrap();
        let results = clean(&manifests, "s306-ours", None);
        assert_eq!(results[0], (Entry::Lane(ours.id()), Outcome::Removed));
        assert_eq!(results[1], (Entry::Lane(theirs.id()), Outcome::Gone), "another session's lane.sh is not ours");
        let _ = ours.wait();
        assert!(!any_running(&ours_tree), "the job's whole tree ended");
        assert!(any_running(&[theirs.id()]), "the other session's job runs on");
        let table = ps(&["-A", "-o", "pid=", "-o", "ppid="]).unwrap();
        let theirs_tree = tree_pids(&table, theirs.id());
        signal_all(&theirs_tree, libc::SIGKILL);
        let _ = theirs.wait();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn manifests_are_listed_by_session() {
        let dir = temp("list");
        std::fs::write(dir.join("aaaa-1"), "").unwrap();
        std::fs::write(dir.join("bbbb"), "").unwrap();
        std::fs::write(dir.join(".hidden"), "").unwrap();
        assert_eq!(sessions_with_manifests(&dir), vec!["aaaa-1".to_string(), "bbbb".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_avd_without_avdmanager_loses_its_files() {
        let home = temp("avd");
        std::fs::create_dir_all(home.join("exp_s1.avd")).unwrap();
        std::fs::write(home.join("exp_s1.ini"), "").unwrap();
        std::fs::write(home.join("other.ini"), "").unwrap();
        // The only test reading ANDROID_AVD_HOME.
        std::env::set_var("ANDROID_AVD_HOME", &home);
        assert_eq!(remove_avd_files("exp_s1"), Outcome::Removed);
        assert!(!home.join("exp_s1.avd").exists() && !home.join("exp_s1.ini").exists());
        assert!(home.join("other.ini").exists(), "another AVD stays");
        assert_eq!(remove_avd_files("exp_s1"), Outcome::Gone);
        std::env::remove_var("ANDROID_AVD_HOME");
        let _ = std::fs::remove_dir_all(&home);
    }
}
