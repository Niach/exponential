//! #EXP-3018: a job's temp files go with it, and a job that writes while the
//! disk is nearly full is stopped, with the reason in its log. #EXP-3048: nor
//! does a program it left running outlive it.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ci_runner::{Containment, DiskLimits, JobSandbox};
use ecode::core::CheckConclusion;
use ecode::{GitRemote, JobSpec, JobStep, MapSecrets, MemorySink};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

struct Root(PathBuf);
impl Root {
    fn new(name: &str) -> (Self, String) {
        let root = std::env::temp_dir().join(format!("exp-ci-bounded-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let origin = root.join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        git(&origin, &["init", "--quiet", "-b", "main"]);
        git(&origin, &["commit", "--quiet", "--allow-empty", "-m", "one"]);
        let sha = git(&origin, &["rev-parse", "HEAD"]);
        (Self(root), sha)
    }
}
impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(root: &Path, sha: &str, limits: DiskLimits, scripts: &[&str]) -> (CheckConclusion, String) {
    let step = |run: &&str| JobStep {
        name: "step".into(),
        run: run.to_string(),
        env: Default::default(),
        timeout_min: None,
        continue_on_error: false,
        working_directory: None,
    };
    let job = JobSpec {
        id: "job".into(),
        check: "test".into(),
        sha: sha.into(),
        git_ref: None,
        timeout_min: 2,
        env: Default::default(),
        secrets: vec![],
        steps: scripts.iter().map(step).collect(),
    };
    let mut sink = MemorySink::default();
    let sandbox = JobSandbox::new(root.join("work"), Containment::default()).with_disk_limits(limits);
    let remote = GitRemote::anonymous(root.join("origin").to_string_lossy());
    let outcome = ecode::run_job(&sandbox, &remote, &MapSecrets::default(), &job, &mut sink);
    (outcome.conclusion, sink.text)
}

#[test]
fn a_jobs_temp_files_are_its_own_and_go_with_it() {
    let (root, sha) = Root::new("tmp");
    let steps = ["echo kept > \"$TMPDIR/note\"; echo \"dir=$TMPDIR\"", "cat \"$TMPDIR/note\"; test \"$(dirname \"$(mktemp)\")\" = \"$TMPDIR\""];
    let (conclusion, log) = run(&root.0, &sha, DiskLimits { floor: 0, blame: 0 }, &steps);
    assert_eq!(conclusion, CheckConclusion::Success, "{log}");
    assert!(log.contains("kept\n"), "{log}");
    let dir = log.lines().find_map(|line| line.strip_prefix("dir=")).unwrap();
    assert_ne!(Path::new(dir), std::env::temp_dir());
    assert!(!Path::new(dir).exists(), "{dir} is left");
}

#[test]
fn a_job_that_writes_on_a_nearly_full_disk_is_stopped_and_its_files_go() {
    let (root, sha) = Root::new("full");
    let started = Instant::now();
    let script = "echo \"dir=$TMPDIR\"; head -c 3000000 /dev/zero > \"$TMPDIR/big\"; sleep 300";
    // Every disk is below this floor.
    let (conclusion, log) = run(&root.0, &sha, DiskLimits { floor: u64::MAX, blame: 1 << 20 }, &[script, "echo never"]);
    assert!(started.elapsed() < Duration::from_secs(90));
    assert_eq!(conclusion, CheckConclusion::Failure, "{log}");
    assert!(log.contains("disk was nearly full"), "{log}");
    assert!(!log.contains("never\n"), "{log}");
    let dir = log.lines().find_map(|line| line.strip_prefix("dir=")).unwrap();
    assert!(!Path::new(dir).exists(), "{dir} is left");
}

/// Needs a systemd user manager: without a scope nothing holds what left the
/// step's process group, and the test only says so.
#[cfg(target_os = "linux")]
#[test]
fn a_program_a_step_left_running_lives_for_the_job_and_no_longer() {
    let (root, sha) = Root::new("left");
    // `$$` and `${pid}` are the shell's: systemd-run must leave them alone.
    // Its own session (so outside the step's process group), deaf to SIGTERM.
    let leave = "setsid sh -c 'trap \"\" TERM; echo $$ > \"$TMPDIR/pid\"; exec sleep 120' > /dev/null 2>&1 < /dev/null &
        while ! test -s \"$TMPDIR/pid\"; do sleep 0.1; done
        cat /proc/self/cgroup";
    let look = "pid=$(cat \"$TMPDIR/pid\"); kill -0 \"$pid\" && echo \"pid=${pid}\"";
    let started = Instant::now();
    let (conclusion, log) = run(&root.0, &sha, DiskLimits { floor: 0, blame: 0 }, &[leave, look]);
    assert_eq!(conclusion, CheckConclusion::Success, "{log}");
    let pid = log.lines().find_map(|line| line.strip_prefix("pid=")).expect("the next step still sees it");
    // A zombie waiting for its new parent is over too.
    let runs = || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.contains(") Z "));
    // Not the scope this test itself may run in (a CI job's own).
    let own = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let scoped = log.lines().any(|line| line.contains("/run-ci-") && line.ends_with(".scope") && line != own.trim());
    let until = Instant::now() + Duration::from_secs(5);
    while scoped && runs() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    let left = runs();
    if left {
        let _ = Command::new("kill").args(["-9", pid]).status();
    }
    if !scoped {
        eprintln!("skipped: no systemd user manager here");
        return;
    }
    assert!(!left, "{pid} outlived its job");
    assert!(started.elapsed() < Duration::from_secs(60), "the job waited for it");
}
