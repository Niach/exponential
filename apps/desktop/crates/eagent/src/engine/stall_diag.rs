//! #ERR-37: why a run stayed silent through its stall interrupt.
//!
//! "engine: session <uuid> still silent 1500s after the interrupt — ending
//! the run" reached GlitchTip 85 times in 69 issues (the uuid split every
//! event into its own issue) and never said what the CLI was waiting on. On
//! mint, 2026-12-02/03, the bursts (six at 19:00–19:22 UTC, four at 23:58)
//! fell in hours when `expbg.slice` sat over its `memory.high`. At the end
//! the watchdog now reads the agent's child once ([`diagnose`]): is it gone,
//! throttled on memory, in uninterruptible sleep, or waiting on a tool
//! process it started; and the error names that [`StallCause`] (one GlitchTip
//! issue per cause), the details riding as the breadcrumb before it.
//! Linux only (`/proc`); read-only.

use std::path::Path;

/// What a stalled run's child was doing when the watchdog gave up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StallCause {
    /// No child process (it exited, or was never known).
    ChildGone,
    /// Its cgroup (named) is over `memory.high` or stalling on memory.
    MemoryStarved(String),
    /// A tool process it started still runs (the first, by command name).
    WaitingOnTool(String),
    /// The child itself sleeps uninterruptibly (`D`: I/O, a frozen mount).
    Uninterruptible,
    /// Alive, nothing below it, not starved: the CLI waits on the API or
    /// is wedged itself.
    CliSilent,
}

impl StallCause {
    /// The fixed words the error line carries (no ids: one issue per cause).
    pub fn label(&self) -> &'static str {
        match self {
            StallCause::ChildGone => "its agent process is gone",
            StallCause::MemoryStarved(_) => "its agent is throttled on memory",
            StallCause::WaitingOnTool(_) => "its agent waits on a tool process",
            StallCause::Uninterruptible => "its agent is in uninterruptible sleep",
            StallCause::CliSilent => "its agent process is alive and idle",
        }
    }
}

/// One process as the diagnosis reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    /// `/proc/<pid>/stat` state (`R`, `S`, `D`, `Z`, `T`).
    pub state: char,
    pub comm: String,
    /// `/proc/<pid>/wchan`, if readable and not `0`.
    pub wchan: Option<String>,
}

/// The diagnosis: the cause and a one-line detail for the breadcrumb.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnosis {
    pub cause: StallCause,
    pub detail: String,
}

/// (pure) The cause from what was read: the child (`None` = gone), the
/// cgroup throttling it (`starved`), and its live descendants.
pub fn classify(child: Option<&Proc>, starved: Option<&str>, descendants: &[Proc]) -> StallCause {
    let Some(child) = child.filter(|child| child.state != 'Z') else {
        return StallCause::ChildGone;
    };
    if let Some(cgroup) = starved {
        return StallCause::MemoryStarved(cgroup.to_string());
    }
    if let Some(tool) = descendants.iter().find(|proc| proc.state != 'Z') {
        return StallCause::WaitingOnTool(tool.comm.clone());
    }
    if child.state == 'D' {
        return StallCause::Uninterruptible;
    }
    StallCause::CliSilent
}

/// (pure) The `state` and `comm` of a `/proc/<pid>/stat` line.
pub fn parse_stat(stat: &str) -> Option<(char, String)> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let comm = stat.get(open + 1..close)?.to_string();
    let state = stat.get(close + 1..)?.trim_start().chars().next()?;
    Some((state, comm))
}

fn read_proc(root: &Path, pid: u32) -> Option<Proc> {
    let dir = root.join(pid.to_string());
    let (state, comm) = parse_stat(&std::fs::read_to_string(dir.join("stat")).ok()?)?;
    let wchan = std::fs::read_to_string(dir.join("wchan")).ok().map(|w| w.trim().to_string()).filter(|w| !w.is_empty() && w != "0");
    Some(Proc { pid, state, comm, wchan })
}

/// Every descendant of `pid` (at most 64), via each task's `children` file.
fn descendants(root: &Path, pid: u32) -> Vec<Proc> {
    descendants_max(root, pid, 64)
}

/// [`descendants`], at most `max`.
fn descendants_max(root: &Path, pid: u32, max: usize) -> Vec<Proc> {
    let mut found = Vec::new();
    let mut queue = vec![pid];
    while let Some(parent) = queue.pop() {
        let Ok(tasks) = std::fs::read_dir(root.join(parent.to_string()).join("task")) else { continue };
        for task in tasks.flatten() {
            let Ok(children) = std::fs::read_to_string(task.path().join("children")) else { continue };
            for child in children.split_whitespace().filter_map(|pid| pid.parse::<u32>().ok()) {
                if found.len() >= max {
                    return found;
                }
                if let Some(proc) = read_proc(root, child) {
                    found.push(proc);
                    queue.push(child);
                }
            }
        }
    }
    found
}

/// #EXP-2594: (pure) whether one process's command line (NUL-separated, as
/// `/proc/<pid>/cmdline` holds it) is a device lane at work: `lane.sh`
/// queued for or holding a slot, or a shell running `take_lock` by hand.
pub fn is_lane_cmdline(cmdline: &str) -> bool {
    cmdline.split('\0').any(|arg| {
        let base = arg.rsplit('/').next().unwrap_or(arg);
        base == "lane.sh" || arg.contains("lanes/lane.sh") || arg.contains("take_lock")
    })
}

/// #EXP-2594: whether the agent child `pid` has a device lane below it
/// (queued or holding), so its silence has a reason. Linux only; `false`
/// elsewhere or when the child is gone.
pub fn in_lane(pid: Option<u32>) -> bool {
    pid.is_some_and(|pid| in_lane_under(Path::new("/proc"), pid))
}

/// [`in_lane`] over a proc tree at `root` (tests).
pub fn in_lane_under(root: &Path, pid: u32) -> bool {
    // An agent with many MCP servers has dozens of children: look further
    // than the diagnosis does.
    descendants_max(root, pid, 512).iter().filter(|proc| proc.state != 'Z').any(|proc| {
        std::fs::read(root.join(proc.pid.to_string()).join("cmdline"))
            .is_ok_and(|bytes| is_lane_cmdline(&String::from_utf8_lossy(&bytes)))
    })
}

/// Reads the child `pid` (the agent CLI) under `/proc` and names why it is
/// silent. `None` pid = gone.
pub fn diagnose(pid: Option<u32>) -> Diagnosis {
    diagnose_under(Path::new("/proc"), pid, &|pid| super::starved::memory_starved(pid))
}

/// [`diagnose`] over a proc tree at `root` (tests), with `starved` reading
/// the memory throttling.
pub fn diagnose_under(root: &Path, pid: Option<u32>, starved: &dyn Fn(u32) -> Option<String>) -> Diagnosis {
    let child = pid.and_then(|pid| read_proc(root, pid));
    let below = child.as_ref().map(|child| descendants(root, child.pid)).unwrap_or_default();
    let throttled = child.as_ref().and_then(|child| starved(child.pid));
    let cause = classify(child.as_ref(), throttled.as_deref(), &below);
    let describe = |proc: &Proc| {
        format!("{} {} {}{}", proc.pid, proc.state, proc.comm, proc.wchan.as_deref().map(|w| format!(" @{w}")).unwrap_or_default())
    };
    let mut detail = match &child {
        Some(child) => format!("child {}", describe(child)),
        None => format!("child {} gone", pid.map(|pid| pid.to_string()).unwrap_or_else(|| "unknown".into())),
    };
    if let Some(cgroup) = &throttled {
        detail.push_str(&format!("; {cgroup} throttles it on memory"));
    }
    if !below.is_empty() {
        let shown: Vec<String> = below.iter().take(6).map(describe).collect();
        detail.push_str(&format!("; {} below it: {}", below.len(), shown.join(", ")));
    }
    Diagnosis { cause, detail }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, state: char, comm: &str) -> Proc {
        Proc { pid, state, comm: comm.to_string(), wchan: None }
    }

    #[test]
    fn the_cause_is_named_in_order() {
        let cli = proc(1, 'S', "claude");
        assert_eq!(classify(None, None, &[]), StallCause::ChildGone);
        assert_eq!(classify(Some(&proc(1, 'Z', "claude")), None, &[]), StallCause::ChildGone);
        assert_eq!(classify(Some(&cli), Some("expbg.slice"), &[proc(2, 'R', "cargo")]), StallCause::MemoryStarved("expbg.slice".into()));
        assert_eq!(classify(Some(&cli), None, &[proc(2, 'Z', "sh"), proc(3, 'S', "cargo")]), StallCause::WaitingOnTool("cargo".into()));
        assert_eq!(classify(Some(&proc(1, 'D', "claude")), None, &[]), StallCause::Uninterruptible);
        assert_eq!(classify(Some(&cli), None, &[]), StallCause::CliSilent);
        assert!(!StallCause::CliSilent.label().contains(char::is_numeric));
    }

    #[test]
    fn a_lane_is_read_off_the_command_line() {
        assert!(is_lane_cmdline("/bin/sh\0scripts/lanes/lane.sh\0heavy\0abc\0--\0cargo\0"));
        assert!(is_lane_cmdline("/home/x/repo/scripts/lanes/lane.sh\0light\0"));
        assert!(is_lane_cmdline("lane.sh\0ios\0"));
        assert!(is_lane_cmdline("bash\0-c\0. scripts/lanes/lock.sh && take_lock /tmp/exp-perf-heavy-1 me\0"));
        assert!(!is_lane_cmdline("cargo\0test\0-p\0ui\0"));
        assert!(!is_lane_cmdline("bash\0-c\0grep lanes README.md\0"));
    }

    /// #EXP-2634: `child` as `/proc` shows it once its exec is done.
    /// `spawn` returns when the kernel releases the parent's memory, early
    /// in the exec; the new program's comm and argv (`cmdline`) are set
    /// after that. A preempted child read in between still has the
    /// parent's comm and an EMPTY cmdline, so a test reads its child only
    /// once its argv names `program`.
    fn execed(child: &std::process::Child, program: &str) {
        let cmdline = format!("/proc/{}/cmdline", child.id());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !std::fs::read(&cmdline).is_ok_and(|argv| argv.split(|b| *b == 0).next() == Some(program.as_bytes())) {
            assert!(std::time::Instant::now() < deadline, "{program} never finished its exec");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The real `/proc`: a child whose command line runs `lane.sh` is a
    /// lane; one running `sleep` is not.
    #[test]
    fn a_lane_below_the_child_is_found() {
        if !cfg!(target_os = "linux") {
            return;
        }
        let me = std::process::id();
        let mut plain = std::process::Command::new("sleep").arg("30").spawn().expect("sleep");
        execed(&plain, "sleep");
        let without = in_lane_under(Path::new("/proc"), me);
        let mut lane = std::process::Command::new("sh")
            .args(["-c", "sleep 30; : scripts/lanes/lane.sh", "lane.sh"])
            .spawn()
            .expect("sh");
        execed(&lane, "sh");
        let with = in_lane_under(Path::new("/proc"), me);
        for child in [&mut plain, &mut lane] {
            let _ = child.kill();
            let _ = child.wait();
        }
        assert!(!without, "a plain tool is no lane");
        assert!(with, "a lane.sh below the child is a lane");
        assert!(!in_lane(Some(u32::MAX - 1)));
    }

    #[test]
    fn a_stat_line_reads_its_state_and_name() {
        assert_eq!(parse_stat("4242 (claude) S 1 4242 4242 0 -1"), Some(('S', "claude".to_string())));
        assert_eq!(parse_stat("7 (tokio (rt)) D 1 2"), Some(('D', "tokio (rt)".to_string())));
        assert_eq!(parse_stat("garbage"), None);
    }

    /// The real `/proc`: this test process diagnosed as the "child", a
    /// `sleep` it started as the tool below it.
    #[test]
    fn a_live_child_with_a_tool_below_it_waits_on_the_tool() {
        if !cfg!(target_os = "linux") {
            return;
        }
        let mut sleeper = std::process::Command::new("sleep").arg("30").spawn().expect("sleep");
        execed(&sleeper, "sleep");
        let me = std::process::id();
        let diagnosis = diagnose_under(Path::new("/proc"), Some(me), &|_| None);
        let _ = sleeper.kill();
        let _ = sleeper.wait();
        assert!(matches!(diagnosis.cause, StallCause::WaitingOnTool(_)), "{}", diagnosis.detail);
        assert!(diagnosis.detail.contains("sleep"), "{}", diagnosis.detail);
        let gone = diagnose_under(Path::new("/proc"), Some(u32::MAX - 1), &|_| None);
        assert_eq!(gone.cause, StallCause::ChildGone);
    }
}
