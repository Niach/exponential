//! #EXP-2351: the processes a session started that live outside its run.
//!
//! Every run is a `run-exp-<session>-<nonce>.scope` (`eagent::run_scope`):
//! its memory counts against expbg.slice's cap, the sweeps stop it, and its
//! end ends everything in it. A process the agent hands to the user manager
//! (`systemd-run --user --unit …`, a user service) leaves all of that: on
//! 2026-12-03 a 15.6 GB llama-server of session 4d96941c, started as
//! `exp2312-llama.service` in app.slice, took mint into a global OOM. The
//! run's environment still marks such a process (`EXP_MCP_SESSION_ID`; the
//! `crate::run_shim` stamps every `--user` unit with it), so each host's
//! sweep beat ([`sweep`]) reads `/proc` for this user's processes that carry
//! a session id but live in no scope of that session (nor in a host's own
//! cgroup: the app's and the daemon's helpers), grouped by cgroup. Each such
//! group is logged and told to its session ONCE (a device notice: its
//! parent hears it through the bus, a session watching it does not, #FEED-370), and the device doctor shows the
//! biggest (`device_doctor::add_escaped`). Nothing that escaped is ever
//! stopped here: it may be the very server the person asked for.
//!
//! ADOPTED (2026-12-05): a session's own capped scope for a build
//! (`systemd-run --user --scope -p MemoryMax=… <cmd>`, what `lane.sh` and
//! the run shim make) lands in the slice its runs live in (expbg.slice): its
//! memory counts against that slice's cap, so it is no escape. Such a group
//! ([`adopted`]) is never told; once its session has had no run on this
//! host for `session_teardown::LEFTOVER_GRACE`, the sweep stops its unit,
//! as it stops a run's own leftover scope. Only a session that ran from this
//! data folder (#EXP-2869): a second daemon knows none of the others'.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

/// One of this user's processes as the scan reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcSeen {
    pub pid: u32,
    pub comm: String,
    /// Its cgroup v2 path (`/user.slice/…/app.slice/exp2312-llama.service`).
    pub cgroup: String,
    /// The `EXP_MCP_SESSION_ID` of its environment.
    pub session: Option<String>,
    /// Its resident memory (`VmRSS`), bytes.
    pub rss: u64,
}

/// One group of processes that escaped a session's run: one cgroup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Escape {
    pub session: String,
    /// The cgroup's unit (`exp2312-llama.service`), else its last component.
    pub unit: String,
    pub cgroup: String,
    /// The group's first process (lowest pid) and its name.
    pub pid: u32,
    pub comm: String,
    pub pids: usize,
    /// The group's resident memory, bytes.
    pub rss: u64,
}

/// A session id the launcher sets: ASCII letters, digits and `-`.
fn valid_session(session: &str) -> bool {
    !session.is_empty() && session.len() <= 64 && session.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// (pure) The `EXP_MCP_SESSION_ID` of a `/proc/<pid>/environ`.
pub fn environ_session(environ: &[u8]) -> Option<String> {
    let wanted = format!("{}=", eagent::run_scope::SESSION_ENV);
    environ
        .split(|byte| *byte == 0)
        .find_map(|pair| pair.strip_prefix(wanted.as_bytes()))
        .and_then(|value| std::str::from_utf8(value).ok())
        .filter(|value| valid_session(value))
        .map(str::to_string)
}

/// (pure) `VmRSS` of a `/proc/<pid>/status`, bytes (0 when absent).
pub fn status_rss(status: &str) -> u64 {
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
        .map_or(0, |kb| kb * 1024)
}

/// (pure) Whether `cgroup` lies in one of `session`'s run scopes.
pub fn in_run_of(cgroup: &str, session: &str) -> bool {
    cgroup.split('/').any(|part| eagent::run_scope::scope_session(part) == Some(session))
}

/// (pure) The process that started a run scope `cgroup` lies in, if any.
fn scope_owner(cgroup: &str) -> Option<u32> {
    cgroup
        .split('/')
        .filter(|part| eagent::run_scope::scope_session(part).is_some())
        .find_map(crate::session_teardown::scope_owner_pid)
}

/// (pure) The unit `cgroup` belongs to: its innermost `.service` or
/// `.scope`, else its last component.
pub fn unit_of(cgroup: &str) -> String {
    let parts: Vec<&str> = cgroup.split('/').filter(|part| !part.is_empty()).collect();
    parts
        .iter()
        .rev()
        .find(|part| part.ends_with(".service") || part.ends_with(".scope"))
        .or(parts.last())
        .map_or_else(|| cgroup.to_string(), |part| part.to_string())
}

fn under(cgroup: &str, dir: &str) -> bool {
    cgroup == dir || cgroup.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
}

/// (pure) The slices runs live in: the parent of every run scope a process
/// in `procs` lies in (`…/expbg.slice`).
pub fn run_slices(procs: &[ProcSeen]) -> Vec<String> {
    let mut slices: Vec<String> = procs
        .iter()
        .filter_map(|proc| {
            let parts: Vec<&str> = proc.cgroup.split('/').collect();
            let at = parts.iter().position(|part| eagent::run_scope::scope_session(part).is_some())?;
            Some(parts[..at].join("/"))
        })
        .filter(|slice| !slice.is_empty())
        .collect();
    slices.sort();
    slices.dedup();
    slices
}

/// (pure) The escaped groups in `procs`: processes with a session id whose
/// cgroup is none of that session's run scopes, not a host's own (the
/// cgroup of `self_pid`, of each of `host_pids`, or of a process that
/// started a run scope: the app and the daemon) and not inside a slice runs
/// live in ([`adopted`] has those), one per (session, cgroup), biggest
/// first.
pub fn escapes(procs: &[ProcSeen], host_pids: &[u32], self_pid: u32) -> Vec<Escape> {
    let slices = run_slices(procs);
    outside_runs(procs, host_pids, self_pid, &|cgroup| !slices.iter().any(|slice| under(cgroup, slice)))
}

/// (pure) The ADOPTED groups: what [`escapes`] leaves out because it lives
/// in a slice runs live in (a session's own capped build scope), same
/// shape.
pub fn adopted(procs: &[ProcSeen], host_pids: &[u32], self_pid: u32) -> Vec<Escape> {
    let slices = run_slices(procs);
    outside_runs(procs, host_pids, self_pid, &|cgroup| slices.iter().any(|slice| under(cgroup, slice)))
}

fn outside_runs(procs: &[ProcSeen], host_pids: &[u32], self_pid: u32, keep: &dyn Fn(&str) -> bool) -> Vec<Escape> {
    let mut hosts: HashSet<u32> = host_pids.iter().copied().collect();
    hosts.insert(self_pid);
    hosts.extend(procs.iter().filter_map(|proc| scope_owner(&proc.cgroup)));
    let host_cgroups: Vec<&str> =
        procs.iter().filter(|proc| hosts.contains(&proc.pid)).map(|proc| proc.cgroup.as_str()).collect();
    let mut groups: HashMap<(String, String), Escape> = HashMap::new();
    for proc in procs {
        let Some(session) = &proc.session else { continue };
        if hosts.contains(&proc.pid)
            || proc.cgroup.is_empty()
            || in_run_of(&proc.cgroup, session)
            || host_cgroups.iter().any(|host| under(&proc.cgroup, host))
            || !keep(&proc.cgroup)
        {
            continue;
        }
        let group = groups.entry((session.clone(), proc.cgroup.clone())).or_insert_with(|| Escape {
            session: session.clone(),
            unit: unit_of(&proc.cgroup),
            cgroup: proc.cgroup.clone(),
            pid: proc.pid,
            comm: proc.comm.clone(),
            pids: 0,
            rss: 0,
        });
        group.pids += 1;
        group.rss += proc.rss;
        if proc.pid < group.pid {
            group.pid = proc.pid;
            group.comm = proc.comm.clone();
        }
    }
    let mut escapes: Vec<Escape> = groups.into_values().collect();
    escapes.sort_by(|a, b| b.rss.cmp(&a.rss).then_with(|| a.cgroup.cmp(&b.cgroup)).then_with(|| a.session.cmp(&b.session)));
    escapes
}

/// (pure) The key an escape is told once by: its session and its cgroup.
pub fn report_key(escape: &Escape) -> String {
    // FNV-1a: a short stable file name for a cgroup path.
    let hash = escape.cgroup.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{}-{hash:016x}", escape.session)
}

/// (pure) The once-per-unit memory: the escapes not told yet (`told` = the
/// keys already told), and the told keys whose escape is gone (forgotten:
/// one that comes back is told again).
pub fn to_tell<'a>(escapes: &'a [Escape], told: &HashSet<String>) -> (Vec<&'a Escape>, Vec<String>) {
    let current: HashSet<String> = escapes.iter().map(report_key).collect();
    let new = escapes.iter().filter(|escape| !told.contains(&report_key(escape))).collect();
    let mut gone: Vec<String> = told.iter().filter(|key| !current.contains(*key)).cloned().collect();
    gone.sort();
    (new, gone)
}

/// The line the session reads (a device reply).
pub fn reply_text(escape: &Escape) -> String {
    format!(
        "{} (pid {}, {}) that this session started runs outside its run on this device and holds {}: \
         it escaped the run's memory cap, and nothing stops it when the session ends. \
         Stop it (`systemctl --user stop {}`) or run it inside your run (a plain background process, \
         no user service). The device never stops it for you.",
        escape.comm,
        escape.pid,
        escape.unit,
        crate::worktree_lifecycle::format_free(escape.rss),
        escape.unit,
    )
}

/// This user's processes under `proc_root` (`/proc`), each with its cgroup;
/// session and memory read only for those with a session id. Linux.
#[cfg(unix)]
pub fn scan_proc(proc_root: &Path, uid: u32) -> Vec<ProcSeen> {
    use std::os::unix::fs::MetadataExt as _;
    let Ok(entries) = std::fs::read_dir(proc_root) else { return Vec::new() };
    let mut procs = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else { continue };
        let dir = entry.path();
        if !std::fs::metadata(&dir).is_ok_and(|meta| meta.uid() == uid) {
            continue;
        }
        let Ok(cgroup) = std::fs::read_to_string(dir.join("cgroup")) else { continue };
        let Some(cgroup) = crate::memory_pressure::parse_own_cgroup(&cgroup).map(|path| path.trim().to_string()) else {
            continue;
        };
        let session = std::fs::read(dir.join("environ")).ok().and_then(|environ| environ_session(&environ));
        let (comm, rss) = if session.is_some() {
            (
                std::fs::read_to_string(dir.join("comm")).map(|comm| comm.trim().to_string()).unwrap_or_default(),
                std::fs::read_to_string(dir.join("status")).map(|status| status_rss(&status)).unwrap_or(0),
            )
        } else {
            (String::new(), 0)
        };
        procs.push(ProcSeen { pid, comm, cgroup, session, rss });
    }
    procs
}

#[cfg(not(unix))]
pub fn scan_proc(_proc_root: &Path, _uid: u32) -> Vec<ProcSeen> {
    Vec::new()
}

/// What the last sweep of this process found (the doctor reads it).
static LAST: Mutex<Vec<Escape>> = Mutex::new(Vec::new());

/// The escapes the last [`sweep`] found, biggest first.
pub fn current() -> Vec<Escape> {
    LAST.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

fn told_dir(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("scope-escapes")
}

/// (pure) The adopted units to stop: each of a session of this data folder
/// (`ours`, #EXP-2869: two test daemons stopped six running lane jobs of
/// sessions they had never seen) that no run on this host drives (`live`
/// false), seen so for [`crate::session_teardown::LEFTOVER_GRACE`]
/// (`run_less_since`, updated here), and only a `.scope` or `.service`
/// unit that is no run scope.
pub fn adopted_to_stop(
    adopted: &[Escape],
    ours: &dyn Fn(&str) -> bool,
    live: &dyn Fn(&str) -> bool,
    now: std::time::Instant,
    run_less_since: &mut HashMap<String, std::time::Instant>,
) -> Vec<String> {
    let run_less: Vec<&Escape> = adopted
        .iter()
        .filter(|group| ours(&group.session) && !live(&group.session))
        .filter(|group| group.unit.ends_with(".scope") || group.unit.ends_with(".service"))
        .filter(|group| eagent::run_scope::scope_session(&group.unit).is_none())
        .collect();
    run_less_since.retain(|unit, _| run_less.iter().any(|group| &group.unit == unit));
    let mut stop: Vec<String> = Vec::new();
    for group in run_less {
        let since = *run_less_since.entry(group.unit.clone()).or_insert(now);
        if now.saturating_duration_since(since) >= crate::session_teardown::LEFTOVER_GRACE && !stop.contains(&group.unit) {
            stop.push(group.unit.clone());
        }
    }
    stop.sort();
    stop
}

fn stop_run_less_adopted(data_dir: &Path, adopted: &[Escape]) {
    static RUN_LESS: Mutex<Option<HashMap<String, std::time::Instant>>> = Mutex::new(None);
    let live_runs = crate::run_registry::live_host_runs(data_dir);
    let live = |session: &str| live_runs.iter().any(|(run, _)| run == session);
    let here = crate::run_registry::sessions_here(data_dir);
    let ours = |session: &str| here.contains(session);
    let stop = {
        let mut seen = RUN_LESS.lock().unwrap_or_else(|p| p.into_inner());
        adopted_to_stop(adopted, &ours, &live, std::time::Instant::now(), seen.get_or_insert_with(HashMap::new))
    };
    for unit in stop {
        log::info!("scope escapes: {unit} (a session's own capped scope) has had no run of its session here for a while: stopping it");
        let _ = eagent::process::background_command("systemctl")
            .args(["--user", "stop", "--no-block", &unit])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

/// The hosts' sweep beat: find the escapes ([`escapes`]), remember them for
/// the doctor, and tell each new one once: a warning in the log and `reply`
/// (session id, text: `pickup::device_reply`) into its session. The told
/// keys live in `<data_dir>/scope-escapes/` (shared by the app and the
/// daemon: one of them tells). Linux, runs in scopes only; blocking (reads
/// `/proc`). Never stops anything.
pub fn sweep(data_dir: &Path, reply: &dyn Fn(&str, &str) -> Result<String, String>) -> Vec<Escape> {
    let scoped = matches!(eagent::run_scope::ScopeMode::current(), eagent::run_scope::ScopeMode::Systemd { .. });
    if !cfg!(target_os = "linux") || !scoped {
        return Vec::new();
    }
    #[cfg(unix)]
    let uid = unsafe { libc::getuid() };
    #[cfg(not(unix))]
    let uid = 0;
    let procs = scan_proc(Path::new("/proc"), uid);
    let hosts = crate::run_registry::live_host_pids(data_dir);
    let found = escapes(&procs, &hosts, std::process::id());
    stop_run_less_adopted(data_dir, &adopted(&procs, &hosts, std::process::id()));
    *LAST.lock().unwrap_or_else(|p| p.into_inner()) = found.clone();
    let dir = told_dir(data_dir);
    let told: HashSet<String> = std::fs::read_dir(&dir)
        .map(|entries| entries.flatten().filter_map(|entry| entry.file_name().to_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let (new, gone) = to_tell(&found, &told);
    for key in gone {
        let _ = std::fs::remove_file(dir.join(key));
    }
    for escape in new {
        let _ = std::fs::create_dir_all(&dir);
        // Whoever creates the key tells (the app and the daemon both sweep).
        let claimed = std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(report_key(escape))).is_ok();
        if !claimed {
            continue;
        }
        log::warn!(
            "scope escapes [{}]: pid {} ({}) lives in {} outside the session's run scope, {} processes holding {:.1} GB",
            escape.session,
            escape.pid,
            escape.comm,
            escape.cgroup,
            escape.pids,
            escape.rss as f64 / (1u64 << 30) as f64
        );
        if let Err(err) = reply(&escape.session, &reply_text(escape)) {
            log::warn!("scope escapes [{}]: not told: {err}", escape.session);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const LLAMA: &str = "/user.slice/user-1000.slice/user@1000.service/app.slice/exp2312-llama.service";
    const RUN: &str = "/user.slice/user-1000.slice/user@1000.service/expbg.slice/run-exp-4d96941c-500x3.scope";
    const DAEMON: &str = "/user.slice/user-1000.slice/user@1000.service/app.slice/exponential-daemon.service";

    fn seen(pid: u32, cgroup: &str, session: Option<&str>, rss: u64) -> ProcSeen {
        ProcSeen { pid, comm: format!("p{pid}"), cgroup: cgroup.to_string(), session: session.map(str::to_string), rss }
    }

    #[test]
    fn environ_status_and_cgroup_parse() {
        let environ = b"HOME=/home/u\0EXP_MCP_SESSION_ID=4d96941c-dcec\0PATH=/bin\0";
        assert_eq!(environ_session(environ).as_deref(), Some("4d96941c-dcec"));
        assert_eq!(environ_session(b"XEXP_MCP_SESSION_ID=a\0"), None);
        assert_eq!(environ_session(b"EXP_MCP_SESSION_ID=../x\0"), None);
        assert_eq!(environ_session(b""), None);
        assert_eq!(status_rss("Name:\tllama-server\nVmRSS:\t16359424 kB\nThreads:\t9\n"), 16359424 * 1024);
        assert_eq!(status_rss("Name:\tkthreadd\n"), 0);
        assert!(in_run_of(RUN, "4d96941c"));
        assert!(!in_run_of(RUN, "4d96941"), "whole ids");
        assert!(!in_run_of(LLAMA, "4d96941c"));
        assert_eq!(unit_of(LLAMA), "exp2312-llama.service");
        assert_eq!(unit_of("/user.slice/user-1000.slice/session-2.scope"), "session-2.scope");
        assert_eq!(unit_of("/a.slice/b.service/c"), "b.service", "innermost unit");
        assert_eq!(unit_of("/a.slice/b"), "b");
        assert_eq!(scope_owner(RUN), Some(500));
        assert_eq!(scope_owner(LLAMA), None);
    }

    /// The 2026-12-03 picture: the llama service escaped; the run's own
    /// processes, the host's helpers (the daemon that owns the run scope,
    /// its code-mode shells) and processes without a session do not.
    #[test]
    fn escapes_are_grouped_per_cgroup_outside_runs_and_hosts() {
        let s = Some("4d96941c");
        let procs = vec![
            seen(500, DAEMON, None, 0),
            seen(501, DAEMON, s, 10 << 20),
            seen(600, RUN, s, 900 << 20),
            seen(700, LLAMA, s, 15_600 << 20),
            seen(701, LLAMA, s, 100 << 20),
            seen(702, LLAMA, None, 1 << 30),
            seen(800, "/user.slice/user-1000.slice/user@1000.service/expbg.slice/run-u12.scope", Some("other"), 5 << 20),
            seen(900, "", s, 1),
        ];
        let found = escapes(&procs, &[], 42);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            found[0],
            Escape {
                session: "4d96941c".into(),
                unit: "exp2312-llama.service".into(),
                cgroup: LLAMA.into(),
                pid: 700,
                comm: "p700".into(),
                pids: 2,
                rss: 15_700 << 20,
            }
        );
        // A session's own capped scope in the runs' slice is adopted, not
        // an escape (d60ed603's lane.sh java, 2026-12-05).
        let kept = adopted(&procs, &[], 42);
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!((kept[0].session.as_str(), kept[0].unit.as_str()), ("other", "run-u12.scope"));
        // The daemon's cgroup is a host's only because it owns a run scope
        // (or is the sweeping process, or a registry host).
        let without_run: Vec<ProcSeen> = procs.iter().filter(|proc| proc.pid != 600).cloned().collect();
        assert!(escapes(&without_run, &[], 42).iter().any(|escape| escape.cgroup == DAEMON));
        assert!(!escapes(&without_run, &[500], 42).iter().any(|escape| escape.cgroup == DAEMON));
        assert!(!escapes(&without_run, &[], 500).iter().any(|escape| escape.cgroup == DAEMON));
    }

    #[test]
    fn an_adopted_scope_stops_after_its_session_has_no_run_for_the_grace() {
        let group = |unit: &str, session: &str| Escape {
            session: session.into(),
            unit: unit.into(),
            cgroup: format!("/x/expbg.slice/{unit}"),
            pid: 1,
            comm: "java".into(),
            pids: 1,
            rss: 1 << 30,
        };
        let groups = vec![
            group("run-u81174.scope", "gone"),
            group("run-u90000.scope", "working"),
            group("run-exp-gone-10x2.scope", "gone"),
            group("odd", "gone"),
            // #EXP-2869: another daemon's session, unknown to this folder.
            group("run-u95000.scope", "never-seen-here"),
        ];
        let ours = |session: &str| session != "never-seen-here";
        let live = |session: &str| session == "working";
        let mut seen = HashMap::new();
        let t0 = std::time::Instant::now();
        let grace = crate::session_teardown::LEFTOVER_GRACE;
        assert!(adopted_to_stop(&groups, &ours, &live, t0, &mut seen).is_empty(), "first sighting");
        assert_eq!(adopted_to_stop(&groups, &ours, &live, t0 + grace, &mut seen), vec!["run-u81174.scope".to_string()]);
        assert!(
            adopted_to_stop(&groups, &|_| false, &live, t0 + grace * 4, &mut seen).is_empty(),
            "a daemon that ran none of them (or cannot read its registry) stops nothing"
        );
        // Its session runs again before the grace: the clock starts over.
        let mut seen = HashMap::new();
        assert!(adopted_to_stop(&groups, &ours, &live, t0, &mut seen).is_empty());
        assert!(adopted_to_stop(&groups, &ours, &|_| true, t0 + grace / 2, &mut seen).is_empty());
        assert!(adopted_to_stop(&groups, &ours, &live, t0 + grace, &mut seen).is_empty());
    }

    #[test]
    fn each_escape_is_told_once_until_it_is_gone() {
        let procs = vec![
            seen(700, LLAMA, Some("4d96941c"), 1 << 30),
            seen(800, "/user.slice/user-1000.slice/user@1000.service/app.slice/other.service", Some("other"), 1 << 20),
        ];
        let found = escapes(&procs, &[], 1);
        let mut told = HashSet::new();
        let (new, gone) = to_tell(&found, &told);
        assert_eq!(new.len(), 2);
        assert!(gone.is_empty());
        told.extend(new.iter().map(|escape| report_key(escape)));
        let (new, gone) = to_tell(&found, &told);
        assert!(new.is_empty() && gone.is_empty(), "told once");
        // The llama stops; its key is forgotten, a later one is told again.
        let later = escapes(&procs[1..], &[], 1);
        let (new, gone) = to_tell(&later, &told);
        assert!(new.is_empty());
        assert_eq!(gone, vec![report_key(&found[0])]);
        assert!(report_key(&found[0]).starts_with("4d96941c-") && report_key(&found[0]).len() == "4d96941c-".len() + 16);
        assert_ne!(report_key(&found[0]), report_key(&Escape { cgroup: DAEMON.into(), ..found[0].clone() }));
        let text = reply_text(&found[0]);
        assert!(text.contains("pid 700") && text.contains("systemctl --user stop exp2312-llama.service"), "{text}");
    }

    /// The real `/proc`: a child started with a session id in this test's
    /// own cgroup is found with its session, comm and memory; it counts as
    /// the host's own (this process's cgroup), and escapes from a cgroup
    /// outside the runs' slice.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_proc_scan_finds_a_child_with_a_session_id() {
        let session = format!("t{}", uuid::Uuid::new_v4().simple());
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .env(eagent::run_scope::SESSION_ENV, &session)
            .spawn()
            .unwrap();
        let pid = child.id();
        // `environ` is the exec'd image's: wait until `sleep` replaced the fork.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let uid = unsafe { libc::getuid() };
        let mut found = None;
        while std::time::Instant::now() < deadline {
            found = scan_proc(Path::new("/proc"), uid).into_iter().find(|proc| proc.pid == pid && proc.comm == "sleep");
            if found.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        let found = found.expect("the child is in the scan");
        let own = std::fs::read_to_string("/proc/self/cgroup").unwrap();
        assert_eq!(Some(found.cgroup.as_str()), crate::memory_pressure::parse_own_cgroup(&own).map(str::trim));
        assert_eq!(found.session.as_deref(), Some(session.as_str()));
        assert!(found.rss > 0);
        let me = ProcSeen { pid: std::process::id(), comm: String::new(), cgroup: found.cgroup.clone(), session: None, rss: 0 };
        let procs = vec![me, found.clone()];
        assert!(escapes(&procs, &[], std::process::id()).is_empty(), "the host's own cgroup");
        // A fixed cgroup: this test may itself run in a run scope, whose
        // slice is no escape.
        let escaped = escapes(&[ProcSeen { cgroup: LLAMA.into(), ..found }], &[], 0);
        let groups: Vec<(u32, &str)> = escaped.iter().map(|escape| (escape.pid, escape.session.as_str())).collect();
        assert_eq!(groups, [(pid, session.as_str())]);
    }
}
