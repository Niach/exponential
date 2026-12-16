//! Reap agent processes that escaped their host (EXP-300).
//!
//! ## The bug
//!
//! Quitting the app left it "running in the background" and made the next
//! launch do nothing. The main process was NOT hung — it exited cleanly. What
//! survived was its **Launch Services registration**:
//!
//! ```text
//! "Exponential" ASN:0x0-0x6c06c  pid = 3129 ... (exited-with-subordinates)
//! coalition: 1720  { 3921 3937 3938 3956 3995 }
//! ```
//!
//! macOS keeps an app's ASN registered while its **coalition** still has live
//! members. Those five were all `claude` processes spawned by a coding
//! session. Because the ASN stays registered, the next launch is delivered to
//! the dead instance as a re-open instead of starting a new process — the
//! reported "you have to launch it twice".
//!
//! Killing the survivors releases the registration immediately (verified: the
//! entry vanished the moment the session leader died, and the very next launch
//! opened normally).
//!
//! ## Why the obvious fixes do not work
//!
//! Killing the spawned child is not enough:
//! `claude` spawns a background daemon that `setsid`s into its own session, so
//! it is neither in the child's process group (no `killpg`) nor in our process
//! tree by the time we look (`ppid == 1` — already reparented to launchd, so
//! walking DOWN from our child finds nothing).
//!
//! ## Selection rule
//!
//! Anchored on `<data_dir>/claude-hooks/`, a directory only this app ever
//! writes. A process carrying that path in its argv is definitionally ours,
//! so a user's own `claude` session — even one running inside the same repo —
//! can never match. Settings files live one level down in a per-process dir
//! (`claude-hooks/<pid>/<session>.settings.json`), which encodes WHICH
//! exponential process spawned the session: a machine running both the
//! desktop app and the CLI daemon shares one data dir (REV-20), and one
//! side's quit sweep must not kill the sibling's healthy live sessions.
//! Mirroring the registry's EXP-295 pid guard, a seed whose owner pid is a
//! LIVE process other than us is skipped; a dead owner — or the legacy flat
//! layout from before the per-pid dirs — is fair game. From the surviving
//! seeds:
//!
//! - **down**: every descendant (the daemon's own children carry no marker of
//!   their own — `claude bg-pty-host`, `claude bg-spare`).
//! - **up**: ancestors that are ALREADY ORPHANED (`ppid == 1`). This is the
//!   case that matters and the one a tree-walk misses: the marker-carrying
//!   processes were *children* of the detached daemon, and that daemon is what
//!   pinned the coalition. Orphaned-ness is what makes walking up safe — a
//!   live parent (a shell, the terminal app, us) never has `ppid == 1`, so the
//!   walk cannot climb out into processes we do not own.
//!
//! Never selects our own pid.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

/// One row of the process table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    pub pid: i32,
    pub ppid: i32,
    pub command: String,
}

/// The marker directory: `<data_dir>/claude-hooks`. Written only by
/// [`crate::launcher`], which is what makes it a safe anchor.
///
/// EXP-746: selection matches this path in the process COMMAND LINE, not on
/// disk — so the ACP path, which has no hooks sidecar at all, still writes an
/// EMPTY `{}` settings file here and still passes `--settings <that path>`
/// (`launcher::write_acp_reaper_anchor`). Drop the flag and every ACP claude
/// becomes invisible to the quit sweep.
pub fn hook_marker(data_dir: &Path) -> String {
    data_dir.join("claude-hooks").to_string_lossy().into_owned()
}

/// The owner pid encoded in a per-process settings path
/// (`<marker>/<pid>/<session>.settings.json`), or `None` for the legacy flat
/// layout (`<marker>/<session>.settings.json`) — session ids are UUIDs, so a
/// flat filename can never parse as an all-digit path segment.
fn owner_pid(command: &str, marker: &str) -> Option<i32> {
    let rest = command.get(command.find(marker)? + marker.len()..)?;
    let (segment, _) = rest.strip_prefix('/')?.split_once('/')?;
    if segment.is_empty() || !segment.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    segment.parse().ok()
}

/// Pick the processes to kill. Pure — [`reap`] supplies the process table and
/// does the signalling, so the whole selection rule is testable.
pub fn select(procs: &[Proc], marker: &str, self_pid: i32) -> Vec<i32> {
    let by_pid: HashMap<i32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
    let mut children: HashMap<i32, Vec<i32>> = HashMap::new();
    for p in procs {
        children.entry(p.ppid).or_default().push(p.pid);
    }

    let mut selected: BTreeSet<i32> = BTreeSet::new();

    // Protected: marked processes a LIVE sibling exponential process still
    // owns (REV-20: desktop + daemon share the data dir; neither's quit
    // sweep may kill the other's healthy sessions), plus their descendants —
    // a subtree, not just a seed filter, because a shared orphaned ancestor
    // reached from one of OUR seeds must not pull the down-walk through the
    // sibling's live tree. Liveness = presence in this same `ps` snapshot;
    // like the registry's EXP-295 pid guard this trades a rare recycled-pid
    // false negative (the escapee survives one quit) for never killing live
    // work.
    let mut protected: BTreeSet<i32> = BTreeSet::new();
    let mut stack: Vec<i32> = procs
        .iter()
        .filter(|p| p.pid != self_pid && p.command.contains(marker))
        .filter(|p| {
            matches!(owner_pid(&p.command, marker),
                Some(owner) if owner != self_pid && by_pid.contains_key(&owner))
        })
        .map(|p| p.pid)
        .collect();
    while let Some(pid) = stack.pop() {
        if protected.insert(pid) {
            stack.extend(children.get(&pid).map(Vec::as_slice).unwrap_or(&[]));
        }
    }

    // Seeds: processes carrying the app-owned marker path.
    let seeds: Vec<i32> = procs
        .iter()
        .filter(|p| p.pid != self_pid && p.command.contains(marker) && !protected.contains(&p.pid))
        .map(|p| p.pid)
        .collect();

    // Up: orphaned ancestors (the detached daemon). Bounded by the `ppid == 1`
    // requirement — the climb stops the moment a parent is still attached.
    for &seed in &seeds {
        let mut cur = seed;
        while let Some(proc) = by_pid.get(&cur) {
            let parent = proc.ppid;
            if parent <= 1 || parent == self_pid || protected.contains(&parent) {
                break;
            }
            match by_pid.get(&parent) {
                Some(p) if p.ppid == 1 => {
                    selected.insert(parent);
                    cur = parent;
                }
                _ => break,
            }
        }
    }

    // Down: every descendant of everything selected so far (seeds included).
    let mut stack: Vec<i32> = seeds.iter().copied().chain(selected.iter().copied()).collect();
    selected.extend(seeds.iter().copied());
    while let Some(pid) = stack.pop() {
        for &child in children.get(&pid).map(Vec::as_slice).unwrap_or(&[]) {
            if child != self_pid && !protected.contains(&child) && selected.insert(child) {
                stack.push(child);
            }
        }
    }

    selected.remove(&self_pid);
    selected.into_iter().collect()
}

/// Read the process table via `ps`. `None` when it cannot be read — a failed
/// reap must never block a quit.
#[cfg(unix)]
fn process_table() -> Option<Vec<Proc>> {
    let out = terminal::process::background_command(terminal::process::system_tool("ps"))
        .args(["-ax", "-o", "pid=,ppid=,command="])
        .output()
        .ok()?;
    Some(parse_ps(&String::from_utf8_lossy(&out.stdout)))
}

/// Parse `ps -ax -o pid=,ppid=,command=`.
pub fn parse_ps(text: &str) -> Vec<Proc> {
    text.lines()
        .filter_map(|line| {
            // Columns are right-aligned and padded, so split on the FIRST
            // whitespace run twice and keep the remainder verbatim — the
            // command contains spaces and must survive intact.
            let (pid, rest) = line.trim_start().split_once(char::is_whitespace)?;
            let (ppid, command) = rest.trim_start().split_once(char::is_whitespace)?;
            Some(Proc {
                pid: pid.parse().ok()?,
                ppid: ppid.parse().ok()?,
                command: command.trim_start().to_string(),
            })
        })
        .collect()
}

/// Terminate every agent process this app spawned that outlived its PTY.
///
/// SIGTERM, a short grace, then SIGKILL the holdouts — `claude bg-pty-host`
/// and the ClaudeCode helper were both observed to ignore SIGTERM. Bounded
/// and best-effort: this runs on the quit path, so it must never be the thing
/// that hangs a quit.
///
/// EXP-1011: the quit path's ONE sweep also kills this process's in-flight
/// network gits ([`crate::git_worktree::kill_inflight_network_ops`]): each
/// leads its own process group, out of reach of the terminal's Ctrl-C, and
/// would outlive the daemon's SIGINT/SIGTERM exit (and the IDE's quit).
#[cfg(unix)]
pub fn reap(data_dir: &Path) -> usize {
    kill_inflight_git();
    let marker = hook_marker(data_dir);
    let Some(procs) = process_table() else {
        return 0;
    };
    let self_pid = std::process::id() as i32;
    let targets = select(&procs, &marker, self_pid);
    if targets.is_empty() {
        return 0;
    }
    log::info!(
        "reaping {} escaped agent process(es) holding the app coalition open: {targets:?}",
        targets.len()
    );
    for &pid in &targets {
        // SAFETY: `kill` on a pid we selected; an invalid pid is an errno, not UB.
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    for &pid in &targets {
        // SAFETY: as above. ESRCH (already gone) is the expected common case.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    targets.len()
}

/// EXP-758: the pure half of [`reap_recorded`] — which recorded ACP children
/// are orphans this host may signal. `(session id, child pid)` pairs, in
/// record order.
///
/// Three guards, each a reason NOT to kill:
///
/// - **A live host.** `host_pid` present in the snapshot and not our own
///   means a sibling desktop/daemon on the shared data dir (REV-20) is still
///   driving that run. Our own pid is fair game: this runs at START, so a
///   record naming it belongs to the dead process that had it before us.
/// - **A dead child.** Nothing in the table under `acp_child_pid` — already
///   gone; the record is still cleaned up, which is why the caller re-records
///   every candidate rather than only the killed ones.
/// - **A recycled pid.** The command line must still look like the recorded
///   agent ([`looks_like_agent`]) AND the process must be ORPHANED
///   ([`orphaned_or_ours`]) — the marker sweep's own up-walk rule. A recorded
///   child that died before a reboot can have its number handed to the user's
///   own interactive `claude`, which passes the command-line test; what it
///   cannot pass is the parentage one, because a live shell (or the terminal
///   app) is still its parent. A false negative here only leaves an escapee
///   alive one more time; a false positive kills a stranger.
pub fn select_recorded(
    records: &[crate::run_registry::RunRecord],
    procs: &[Proc],
    self_pid: i32,
) -> Vec<(String, i32)> {
    select_recorded_with(records, procs, self_pid, &|_, _| false)
}

/// [`select_recorded`] with the host's word on a child's cgroup:
/// `in_session_scope(session id, pid)` = the process sits in a scope of that
/// session ([`in_session_scope`]). #EXP-1910: such a child is ours whatever
/// its parent (a recycled pid cannot be in the session's scope).
pub fn select_recorded_with(
    records: &[crate::run_registry::RunRecord],
    procs: &[Proc],
    self_pid: i32,
    in_session_scope: &dyn Fn(&str, i32) -> bool,
) -> Vec<(String, i32)> {
    records
        .iter()
        .filter_map(|record| {
            let child = record.acp_child_pid? as i32;
            let host = record.host_pid? as i32;
            if child == self_pid || child <= 1 {
                return None;
            }
            let host_alive = host != self_pid && procs.iter().any(|proc| proc.pid == host);
            if host_alive {
                return None;
            }
            let proc = procs.iter().find(|proc| proc.pid == child)?;
            let unparented =
                orphaned_or_ours(proc, procs, self_pid) || in_session_scope(&record.session_id, child);
            (unparented && looks_like_agent(&proc.command, record)).then(|| (record.session_id.clone(), child))
        })
        .collect()
}

/// Is `proc` unparented (reparented to init, or our own child)? The rule
/// [`select`]'s up-walk climbs on: a process whose parent is some OTHER live
/// process is somebody's — a shell's `claude`, a sibling's agent — and never
/// an orphan our dead host left behind. An ACP child of a host that is gone
/// is always `ppid == 1` (the kernel reparents it) or ours.
///
/// #EXP-1910: or, under a systemd user manager, a child of `systemd --user`:
/// it is a child subreaper, so the kernel hands it every orphan of the
/// user's services (the Linux daemon is one) instead of pid 1. Like init it
/// is never a shell or a terminal.
fn orphaned_or_ours(proc: &Proc, procs: &[Proc], self_pid: i32) -> bool {
    proc.ppid <= 1
        || proc.ppid == self_pid
        || procs.iter().any(|parent| parent.pid == proc.ppid && is_user_manager(&parent.command))
}

/// `systemd --user` (`/usr/lib/systemd/systemd --user`, `/lib/systemd/...`).
fn is_user_manager(command: &str) -> bool {
    let mut words = command.split_whitespace();
    words.next().is_some_and(|program| basename(program) == "systemd") && words.any(|arg| arg == "--user")
}

/// #EXP-1910: does `pid`'s cgroup name a scope of `session_id`
/// (`run-exp-<session>-<n>.scope`, `eagent::run_scope`)? Linux only: no
/// `/proc` = no.
fn in_session_scope(session_id: &str, pid: i32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/cgroup"))
        .is_ok_and(|cgroup| cgroup_names_session(&cgroup, session_id))
}

/// The pure half of [`in_session_scope`] over a `/proc/<pid>/cgroup` text.
fn cgroup_names_session(cgroup: &str, session_id: &str) -> bool {
    cgroup
        .lines()
        .flat_map(|line| line.split('/'))
        .any(|unit| eagent::run_scope::scope_session(unit) == Some(session_id))
}

/// Does `command` still belong to the agent this run recorded? The pid may
/// have been recycled since the host died, so the answer has to come off the
/// command line, not the number.
fn looks_like_agent(command: &str, record: &crate::run_registry::RunRecord) -> bool {
    let expected = record.agent.default_binary().to_ascii_lowercase();
    if expected.is_empty() {
        return false;
    }
    let program = basename(command.split_whitespace().next().unwrap_or(""))
        .to_ascii_lowercase();
    // Windows spells the same binary `codex.exe` / `codex.cmd`.
    let stem = program
        .strip_suffix(".exe")
        .or_else(|| program.strip_suffix(".cmd"))
        .or_else(|| program.strip_suffix(".bat"))
        .unwrap_or(&program);
    if stem == expected {
        return true;
    }
    // codex's ACP child is `codex app-server --listen stdio://` however the
    // binary is spelled (a wrapper script, an npm shim), so the subcommand is
    // a second, equally exclusive marker. Deliberately not generalized: a
    // bare-substring rule on the binary name would match `python3
    // pipeline.py`.
    record.agent == crate::agent::CodingAgent::Codex && command.contains("app-server")
}

/// The last path segment of `path` (both separators — a Windows command line
/// rides through the same code).
fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// EXP-758: kill the ACP children a DEAD host left behind. Every ACP run
/// records its child's pid (`RunRecord::acp_child_pid`) and the host pid that
/// owns it; a record whose host is gone while the child still runs is an
/// orphan (Cmd-Q with a live codex run, a crashed daemon). Runs on every
/// desktop/daemon start, next to [`reap`]. Never signals a pid whose host is
/// still alive (the sibling process on a shared data dir, REV-20) or whose
/// command no longer looks like the recorded agent (a recycled pid).
///
/// [`reap`] cannot see these: it anchors on the `claude-hooks/<pid>/` segment
/// in the command line, and only claude ever carries one — a codex child is
/// invisible to it.
#[cfg(unix)]
pub fn reap_recorded(data_dir: &Path) -> usize {
    let records = crate::run_registry::all(data_dir);
    if records.is_empty() {
        return 0;
    }
    let Some(procs) = process_table() else {
        return 0;
    };
    let self_pid = std::process::id() as i32;
    let targets = select_recorded_with(&records, &procs, self_pid, &in_session_scope);
    let mut killed = 0;
    for (session_id, pid) in &targets {
        log::info!("reaping the orphaned ACP child of session {session_id} (pid {pid})");
        // SAFETY: `kill`/`killpg` on a pid we selected out of the live
        // process table; an invalid pid is an errno, not UB.
        //
        // The GROUP too, like the engine's own child guard (`cmd
        // .process_group(0)` in `engine::transport`, portable-pty's `setsid`)
        // — the agent's helpers sit in it and would otherwise outlive their
        // leader. But ONLY when the child actually leads one: `killpg` takes a
        // group id, so on a non-leader's pid it would name a stranger's group.
        unsafe {
            if libc::getpgid(*pid) == *pid {
                libc::killpg(*pid, libc::SIGKILL);
            }
            libc::kill(*pid, libc::SIGKILL);
        }
        killed += 1;
    }
    // Clear the pids on every candidate, killed or already dead: they name a
    // host that is gone, so leaving them would re-run this decision (against
    // an ever more recycled pid) on every future start.
    for mut record in records
        .into_iter()
        .filter(|record| record.acp_child_pid.is_some() || record.host_pid.is_some())
    {
        // The same liveness guard [`select_recorded`] applies: a sibling's
        // live run keeps its pids.
        let host_alive = record.host_pid.is_some_and(|host| {
            host as i32 != self_pid && procs.iter().any(|proc| proc.pid == host as i32)
        });
        if host_alive {
            continue;
        }
        record.acp_child_pid = None;
        record.host_pid = None;
        crate::run_registry::record(data_dir, record);
    }
    killed
}

/// Non-unix: there is no process table to read and no signal to send.
#[cfg(not(unix))]
pub fn reap_recorded(_data_dir: &Path) -> usize {
    0
}

#[cfg(not(unix))]
pub fn reap(_data_dir: &Path) -> usize {
    // The coalition/ASN mechanic is macOS-only, and Windows has no equivalent
    // orphan-holds-the-registration behaviour. The in-flight network gits
    // (EXP-1011) still go: a quit must not orphan a hung transport helper.
    kill_inflight_git();
    0
}

fn kill_inflight_git() {
    let killed = crate::git_worktree::kill_inflight_network_ops();
    if killed > 0 {
        log::info!("quit: killed {killed} in-flight network git operation(s)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The exact topology captured from the reproduced bug. 3938/3995 carry
    /// the marker; 3921 is their ALREADY-ORPHANED parent and is what actually
    /// pinned the coalition; 3937/3956 are its unmarked children.
    fn observed() -> Vec<Proc> {
        let marker = "/Users/u/Library/Application Support/at.exponential/claude-hooks";
        vec![
            Proc { pid: 1, ppid: 0, command: "/sbin/launchd".into() },
            Proc { pid: 3921, ppid: 1, command: "claude daemon run --origin transient".into() },
            Proc { pid: 3937, ppid: 3921, command: "claude bg-pty-host".into() },
            Proc {
                pid: 3938,
                ppid: 3921,
                command: format!("claude --bg-pty-host --settings {marker}/b98.settings.json"),
            },
            Proc { pid: 3956, ppid: 3937, command: "claude bg-spare".into() },
            Proc {
                pid: 3995,
                ppid: 3938,
                command: format!("claude 2.1.220 --settings {marker}/b98.settings.json"),
            },
        ]
    }

    const MARKER: &str = "/Users/u/Library/Application Support/at.exponential/claude-hooks";

    #[test]
    fn selects_the_whole_escaped_tree_including_the_orphaned_daemon() {
        let got = select(&observed(), MARKER, 999);
        assert_eq!(got, vec![3921, 3937, 3938, 3956, 3995]);
    }

    /// The regression that matters: a tree-walk that only goes DOWN from the
    /// marked processes misses 3921 — the one whose death released the ASN.
    #[test]
    fn includes_the_orphaned_parent_not_just_descendants() {
        assert!(select(&observed(), MARKER, 999).contains(&3921));
    }

    /// A user's own `claude`, even in the same repo, carries no app-written
    /// path and must survive.
    #[test]
    fn never_touches_a_users_own_session() {
        let mut procs = observed();
        procs.push(Proc {
            pid: 7000,
            ppid: 6000,
            command: "claude --resume /Users/u/Exponential/repos/Niach/exponential".into(),
        });
        procs.push(Proc { pid: 6000, ppid: 500, command: "-fish".into() });
        let got = select(&procs, MARKER, 999);
        assert!(!got.contains(&7000), "killed a user session: {got:?}");
        assert!(!got.contains(&6000), "killed a user shell: {got:?}");
    }

    /// The upward walk must stop at an ATTACHED parent, or it would climb out
    /// of the processes we own and into the terminal that launched us.
    #[test]
    fn does_not_climb_through_a_live_parent() {
        let procs = vec![
            Proc { pid: 1, ppid: 0, command: "/sbin/launchd".into() },
            Proc { pid: 400, ppid: 1, command: "/Applications/Ghostty.app".into() },
            Proc { pid: 500, ppid: 400, command: "-fish".into() },
            Proc {
                pid: 600,
                ppid: 500,
                command: format!("claude --settings {MARKER}/x.settings.json"),
            },
        ];
        let got = select(&procs, MARKER, 999);
        assert_eq!(got, vec![600], "climbed into the shell/terminal: {got:?}");
    }

    /// REV-20: the desktop's quit sweep runs while the CLI daemon (pid 800,
    /// alive in the same `ps` snapshot) hosts a healthy session — every
    /// process whose settings path sits under the daemon's pid dir must
    /// survive, descendants included.
    #[test]
    fn spares_a_live_siblings_sessions() {
        let procs = vec![
            Proc { pid: 1, ppid: 0, command: "/sbin/launchd".into() },
            Proc { pid: 800, ppid: 1, command: "exponential daemon run".into() },
            Proc {
                pid: 801,
                ppid: 800,
                command: format!("claude --settings {MARKER}/800/s1.settings.json"),
            },
            Proc { pid: 802, ppid: 801, command: "claude bg-spare".into() },
        ];
        assert!(select(&procs, MARKER, 999).is_empty());
    }

    /// A per-pid dir whose owner is DEAD (not in the snapshot) is an escapee
    /// from a crashed instance; our own pid dir is ours. Both stay reapable.
    #[test]
    fn reaps_own_and_dead_owner_pid_dirs() {
        let procs = vec![
            Proc { pid: 1, ppid: 0, command: "/sbin/launchd".into() },
            Proc {
                pid: 700,
                ppid: 999,
                command: format!("claude --settings {MARKER}/999/a.settings.json"),
            },
            Proc {
                pid: 701,
                ppid: 1,
                command: format!("claude --settings {MARKER}/12345/b.settings.json"),
            },
        ];
        assert_eq!(select(&procs, MARKER, 999), vec![700, 701]);
    }

    /// The sibling's live tree must survive even when it hangs under the SAME
    /// orphaned claude daemon as one of our reapable seeds — the down-walk
    /// from the shared ancestor must not pull the protected subtree in.
    #[test]
    fn shared_orphan_ancestor_does_not_pull_in_a_live_siblings_subtree() {
        let procs = vec![
            Proc { pid: 1, ppid: 0, command: "/sbin/launchd".into() },
            Proc { pid: 800, ppid: 1, command: "exponential daemon run".into() },
            Proc { pid: 300, ppid: 1, command: "claude daemon run --origin transient".into() },
            Proc {
                pid: 301,
                ppid: 300,
                command: format!("claude --bg-pty-host --settings {MARKER}/999/a.settings.json"),
            },
            Proc {
                pid: 302,
                ppid: 300,
                command: format!("claude --bg-pty-host --settings {MARKER}/800/b.settings.json"),
            },
            Proc { pid: 303, ppid: 302, command: "claude bg-spare".into() },
        ];
        let got = select(&procs, MARKER, 999);
        assert_eq!(got, vec![300, 301], "sibling subtree not spared: {got:?}");
    }

    #[test]
    fn owner_pid_parses_per_pid_dirs_and_rejects_the_flat_layout() {
        let command = format!("claude --settings {MARKER}/4321/s.settings.json");
        assert_eq!(owner_pid(&command, MARKER), Some(4321));
        let flat = format!("claude --settings {MARKER}/b98.settings.json");
        assert_eq!(owner_pid(&flat, MARKER), None);
        assert_eq!(owner_pid("claude", MARKER), None);
    }

    #[test]
    fn never_selects_self() {
        let procs = vec![Proc {
            pid: 42,
            ppid: 1,
            command: format!("exp-desktop --settings {MARKER}/x.settings.json"),
        }];
        assert!(select(&procs, MARKER, 42).is_empty());
    }

    // ---- EXP-758: the recorded-pid reaper ----

    use crate::agent::CodingAgent;
    use crate::run_registry::{sample_record, RunRecord};

    /// One ACP run: agent, child pid, host pid.
    fn acp_record(session_id: &str, agent: CodingAgent, child: u32, host: u32) -> RunRecord {
        let mut record = sample_record(session_id);
        record.agent = agent;
        record.transport = Some("acp".to_string());
        record.acp_child_pid = Some(child);
        record.host_pid = Some(host);
        record
    }

    fn codex_procs() -> Vec<Proc> {
        vec![
            Proc { pid: 1, ppid: 0, command: "/sbin/launchd".into() },
            Proc {
                pid: 4001,
                ppid: 1,
                command: "/opt/homebrew/bin/codex app-server --listen stdio://".into(),
            },
            Proc { pid: 4002, ppid: 1, command: "/usr/local/bin/claude --resume".into() },
        ]
    }

    /// The case the whole thing exists for: a host that died with a live
    /// codex app-server under it (Cmd-Q, a crash). No `claude-hooks` anchor
    /// is involved, so [`select`] cannot see it at all.
    #[test]
    fn selects_the_child_of_a_dead_host() {
        let records = vec![acp_record("sess-1", CodingAgent::Codex, 4001, 3000)];
        assert_eq!(
            select_recorded(&records, &codex_procs(), 9999),
            vec![("sess-1".to_string(), 4001)]
        );
        // The marker sweep is blind to it.
        assert!(select(&codex_procs(), MARKER, 9999).is_empty());
    }

    /// REV-20: the desktop and the CLI daemon share one data dir. A record
    /// whose host is STILL RUNNING belongs to the sibling, and its healthy
    /// live session must survive our start.
    #[test]
    fn skips_a_child_whose_host_is_still_alive() {
        let mut procs = codex_procs();
        procs.push(Proc { pid: 3000, ppid: 1, command: "/Applications/Exponential".into() });
        let records = vec![acp_record("sess-1", CodingAgent::Codex, 4001, 3000)];
        assert!(select_recorded(&records, &procs, 9999).is_empty());
        // ...but a record naming OUR OWN pid is the dead process that held it
        // before us: this runs at start, so we are never that host.
        let ours = vec![acp_record("sess-1", CodingAgent::Codex, 4001, 9999)];
        assert_eq!(
            select_recorded(&ours, &procs, 9999),
            vec![("sess-1".to_string(), 4001)]
        );
    }

    /// A recycled pid: the number is live, the command is a stranger's.
    #[test]
    fn skips_a_recycled_pid_and_a_dead_child() {
        let strangers = vec![
            Proc { pid: 4001, ppid: 1, command: "/usr/bin/python3 pipeline.py".into() },
            Proc { pid: 4002, ppid: 1, command: "/usr/bin/python3 pipeline.py".into() },
        ];
        let records = vec![
            acp_record("sess-codex", CodingAgent::Codex, 4001, 3000),
            // `claude` vs `pipeline.py`: the guard matches the PROGRAM,
            // never a bare substring of the command line.
            acp_record("sess-claude", CodingAgent::Claude, 4002, 3000),
            // Nothing in the table under this pid at all.
            acp_record("sess-gone", CodingAgent::Claude, 4777, 3000),
        ];
        assert!(select_recorded(&records, &strangers, 9999).is_empty());
    }

    /// The pid-recycle case the command-line guard alone cannot catch: after
    /// a reboot the recorded number belongs to the USER'S OWN `claude`, run
    /// from a shell. It looks exactly like the recorded agent — what saves it
    /// is that a live shell is still its parent.
    #[test]
    fn skips_a_recycled_pid_whose_parent_is_a_live_process() {
        let procs = vec![
            Proc { pid: 1, ppid: 0, command: "/sbin/launchd".into() },
            Proc { pid: 500, ppid: 1, command: "-fish".into() },
            Proc { pid: 4001, ppid: 500, command: "/usr/local/bin/claude --resume".into() },
        ];
        let records = vec![acp_record("sess-1", CodingAgent::Claude, 4001, 3000)];
        assert!(
            select_recorded(&records, &procs, 9999).is_empty(),
            "killed a user's own claude on a recycled pid"
        );
        // Orphaned (its host died and the kernel reparented it), it is ours.
        let orphan = vec![
            Proc { pid: 1, ppid: 0, command: "/sbin/launchd".into() },
            Proc { pid: 4001, ppid: 1, command: "/usr/local/bin/claude --resume".into() },
        ];
        assert_eq!(
            select_recorded(&records, &orphan, 9999),
            vec![("sess-1".to_string(), 4001)]
        );
    }

    /// claude is named by its own program; a record without both pids (a PTY
    /// run, or one the engine's end sequence already cleared) is never a
    /// candidate.
    #[test]
    fn matches_the_agent_program_and_ignores_half_records() {
        let mut half = acp_record("sess-half", CodingAgent::Codex, 4001, 3000);
        half.host_pid = None;
        let mut pty = sample_record("sess-pty");
        pty.agent = CodingAgent::Claude;

        let procs = codex_procs();
        let records = vec![
            acp_record("sess-claude", CodingAgent::Claude, 4002, 3000),
            half,
            pty,
        ];
        assert_eq!(
            select_recorded(&records, &procs, 9999),
            vec![("sess-claude".to_string(), 4002)]
        );
    }

    #[test]
    fn parses_ps_output() {
        let got = parse_ps("  3921     1 /usr/bin/claude daemon run --origin transient\n 1 0 /sbin/launchd\n");
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].pid, 3921);
        assert_eq!(got[0].ppid, 1);
        assert_eq!(got[0].command, "/usr/bin/claude daemon run --origin transient");
        assert_eq!(got[1].pid, 1);
    }
    /// #EXP-1910: under a systemd user manager an orphan's parent is
    /// `systemd --user` (a child subreaper), never pid 1: the dead daemon's
    /// agent must still be found. A `claude` under a live shell stays a
    /// stranger.
    #[test]
    fn an_orphan_under_the_systemd_user_manager_is_reaped() {
        let procs = vec![
            Proc { pid: 1, ppid: 0, command: "/sbin/init splash".into() },
            Proc { pid: 2566, ppid: 1, command: "/usr/lib/systemd/systemd --user".into() },
            Proc { pid: 4001, ppid: 2566, command: "/home/u/.local/bin/claude -p --verbose".into() },
            Proc { pid: 5000, ppid: 2566, command: "/bin/bash".into() },
            Proc { pid: 5001, ppid: 5000, command: "claude".into() },
        ];
        let records = vec![
            acp_record("s-orphan", CodingAgent::Claude, 4001, 777),
            acp_record("s-shell", CodingAgent::Claude, 5001, 778),
        ];
        assert_eq!(select_recorded(&records, &procs, 9999), vec![("s-orphan".to_string(), 4001)]);
    }

    /// #EXP-1910: a recorded child in a scope of ITS session is ours
    /// whatever its parent; any other scope, slice or session is not.
    #[test]
    fn a_child_in_its_sessions_scope_is_ours_whatever_its_parent() {
        let session = "00000000-0000-4000-8000-00000000e910";
        let cgroup = format!("0::/user.slice/user-1000.slice/user@1000.service/expbg.slice/run-exp-{session}-41x0.scope\n");
        assert!(cgroup_names_session(&cgroup, session));
        assert!(!cgroup_names_session(&cgroup, "00000000-0000-4000-8000-00000000e911"));
        assert!(!cgroup_names_session("0::/user.slice/user-1000.slice/session-2.scope\n", session));
        let procs = vec![
            Proc { pid: 3000, ppid: 1, command: "/usr/bin/some-supervisor".into() },
            Proc { pid: 4001, ppid: 3000, command: "claude -p".into() },
        ];
        let records = vec![acp_record(session, CodingAgent::Claude, 4001, 777)];
        assert!(select_recorded(&records, &procs, 9999).is_empty(), "a live parent, no scope: somebody's");
        assert_eq!(
            select_recorded_with(&records, &procs, 9999, &|id, pid| id == session && pid == 4001),
            vec![(session.to_string(), 4001)]
        );
    }

}
