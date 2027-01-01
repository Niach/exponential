//! #EXP-2892: a step the kernel's OOM killer ended says so in the job log,
//! instead of a bare "exited with signal 15" (systemd stops the rest of the
//! scope with SIGTERM); a step that fails by itself keeps its plain line.
//! Needs a systemd user manager with the memory controller; without one a
//! step has no cap to hit, and the test only says so.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ci_runner::{Containment, JobSandbox};
use ecode::{GitRemote, JobSpec, JobStep, MapSecrets, MemorySink};

fn scope_with_memory() -> bool {
    Command::new("systemd-run")
        .args(["--user", "--scope", "--quiet", "--collect", "-p", "MemoryMax=64M", "--", "sh", "-c"])
        .arg("test \"$(cat /sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)/memory.max)\" = 67108864")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn log_of(root: &Path, sha: &str, id: &str, script: &str) -> String {
    let containment = Containment { memory_max_mb: Some(64), ..Default::default() };
    let step = JobStep {
        name: "step".into(),
        run: script.into(),
        env: Default::default(),
        timeout_min: None,
        continue_on_error: false,
        working_directory: None,
    };
    let job = JobSpec {
        id: id.into(),
        check: "test".into(),
        sha: sha.into(),
        git_ref: None,
        timeout_min: 2,
        env: Default::default(),
        secrets: vec![],
        steps: vec![step],
    };
    let mut sink = MemorySink::default();
    let sandbox = JobSandbox::new(root.join("work"), containment);
    let remote = GitRemote::anonymous(root.join("origin").to_string_lossy());
    ecode::run_job(&sandbox, &remote, &MapSecrets::default(), &job, &mut sink);
    sink.text
}

#[test]
fn a_step_killed_for_memory_says_so() {
    if !scope_with_memory() {
        eprintln!("no systemd user scope with a memory cap here; nothing to prove");
        return;
    }
    let root: PathBuf = std::env::temp_dir().join(format!("exp-ci-oom-{}", std::process::id()));
    let origin = root.join("origin");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "--quiet", "-b", "main"]);
    git(&origin, &["commit", "--quiet", "--allow-empty", "-m", "one"]);
    let sha = git(&origin, &["rev-parse", "HEAD"]);

    // A child eats the memory (at most 256 MB, should the cap not hold); no swap, or it would go there.
    let oom = log_of(&root, &sha, "oom", "echo 0 > /sys/fs/cgroup$(sed -n 's/^0:://p' /proc/self/cgroup)/memory.swap.max\n(head -c 256M /dev/zero | tail -c 256M > /dev/null) || true\nsleep 5\necho survived");
    let plain = log_of(&root, &sha, "plain", "exit 3");
    let _ = std::fs::remove_dir_all(&root);
    assert!(oom.contains("##[error]out of memory (its limit: 0.1 GiB): the kernel killed a process of this step; exited with "), "{oom}");
    assert!(!oom.contains("survived"), "{oom}");
    assert!(plain.contains("##[error]exited with code 3\n"), "{plain}");
}
