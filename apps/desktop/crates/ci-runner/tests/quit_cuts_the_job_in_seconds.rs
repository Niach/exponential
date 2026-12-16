//! #EXP-2377: closing the desktop app ends every CI job on the machine within
//! seconds. The app's quit hook sets each job's abort flag (`stop_all`); the
//! step loop polls it (about every 250 ms) and kills the step. This runs a
//! real job through the runner's own [`JobSandbox`] (a systemd user scope per
//! step + the namespace sandbox when the machine has them) whose step leaves
//! a grandchild in its own SESSION (`setsid`, outside the step's process
//! group), and proves the cut takes under 3 s and leaves nothing running.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ci_runner::sandbox::hiding_available;
use ci_runner::{Containment, JobSandbox};
use ecode::core::CheckConclusion;
use ecode::{run_job, GitRemote, JobSpec, JobStep, LogSink, MapSecrets, StepState};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("exp-ci-quit-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Cancels (the app's abort flag) `after` the first log line arrives, so the
/// step is surely running when the app "quits".
struct QuitAfterStart {
    work: PathBuf,
    /// The job's `sleep 300`s seen right before the cut (the control: the
    /// leftover check below can see them at all).
    pub seen: usize,
    after: Duration,
    started: Option<Instant>,
    pub cut_at: Option<Instant>,
    pub text: String,
}

impl LogSink for QuitAfterStart {
    fn log(&mut self, text: &str) {
        self.text.push_str(text);
        if self.started.is_none() && self.text.contains("running") {
            self.started = Some(Instant::now());
        }
    }
    fn steps(&mut self, _steps: &[StepState]) {}
    fn cancelled(&mut self) -> bool {
        let quit = self.started.is_some_and(|at| at.elapsed() >= self.after);
        if quit && self.cut_at.is_none() {
            self.seen = sleeps_in(&self.work).len();
            self.cut_at = Some(Instant::now());
        }
        quit
    }
}

fn alive(pid: i32) -> bool {
    // A zombie still answers kill(0): read its state instead.
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .map(|stat| stat.rsplit(')').next().map(|rest| !rest.trim_start().starts_with('Z')).unwrap_or(false))
        .unwrap_or(false)
}

/// Live `sleep 300` processes whose cwd is under `work`.
fn sleeps_in(work: &Path) -> Vec<i32> {
    let mut found = vec![];
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else { continue };
        if std::fs::read(entry.path().join("cmdline")).unwrap_or_default() != b"sleep\0300\0" {
            continue;
        }
        let cwd = std::fs::read_link(entry.path().join("cwd")).unwrap_or_default();
        if cwd.starts_with(work) && alive(pid) {
            found.push(pid);
        }
    }
    found
}

#[test]
fn quitting_the_app_cuts_a_running_job_within_seconds() {
    plain_spawn_policy();
    if !ecode::git_available() {
        return;
    }
    let root = scratch("job");
    let origin = root.join("origin");
    let work = root.join("work");
    let data = root.join("data");
    for dir in [&origin, &work, &data] {
        std::fs::create_dir_all(dir).unwrap();
    }
    git(&origin, &["init", "--quiet", "-b", "main"]);
    std::fs::write(origin.join("hello.txt"), "hi\n").unwrap();
    git(&origin, &["add", "."]);
    git(&origin, &["commit", "--quiet", "-m", "one"]);
    let sha = git(&origin, &["rev-parse", "HEAD"]);

    let containment = Containment {
        hide_dirs: vec![data.clone()],
        hide_files: vec![],
        helper: Some(PathBuf::from(env!("CARGO_BIN_EXE_ci-sandbox-helper"))),
        memory_max_mb: Some(512),
    };
    let namespaces = hiding_available(&containment, &work).is_ok();
    // The grandchild escapes the step's process group AND session; only the
    // sandbox's pid namespace (it dies with its first process) still takes
    // it. Without namespaces (GitHub's Ubuntu 24.04 restricts them) the
    // runner refuses every job (`readiness`, sandbox_hides_data_dir.rs), so
    // there the proof is the step's own group: no escapee.
    let script = if namespaces { "setsid sleep 300 & echo running; sleep 300" } else { "sleep 300 & echo running; sleep 300" }.to_string();
    let spec = JobSpec {
        id: "quit-1".into(),
        check: "quit".into(),
        sha,
        git_ref: None,
        timeout_min: 5,
        env: BTreeMap::new(),
        secrets: vec![],
        steps: vec![JobStep {
            name: "hang".into(),
            run: script,
            env: BTreeMap::new(),
            timeout_min: None,
            continue_on_error: false,
            working_directory: None,
        }],
    };
    let mut sink = QuitAfterStart { work: work.clone(), seen: 0, after: Duration::from_millis(500), started: None, cut_at: None, text: String::new() };
    let sandbox = JobSandbox::new(&work, containment);
    let began = Instant::now();
    let outcome = run_job(
        &sandbox,
        &GitRemote::anonymous(origin.to_string_lossy()),
        &MapSecrets::default(),
        &spec,
        &mut sink,
    );
    let ended = Instant::now();
    if sink.text.contains("cannot hide the app's data") {
        // The probe passed but entering the namespaces did not (GitHub's
        // Ubuntu 24.04: setgroups denied): the job fails closed, nothing ran.
        assert_eq!(outcome.conclusion, CheckConclusion::Failure);
        eprintln!("namespaces refused at run time here; the job failed closed");
        let _ = std::fs::remove_dir_all(&root);
        return;
    }
    assert_eq!(outcome.conclusion, CheckConclusion::Cancelled, "log:\n{}", sink.text);
    let cut = sink.cut_at.expect("the step never logged `running`");
    let took = ended.duration_since(cut);
    eprintln!(
        "namespaces: {namespaces}; job ran {:?}, cut took {:?}",
        cut.duration_since(began),
        took
    );
    assert!(took < Duration::from_secs(3), "the cut took {took:?}");
    assert_eq!(sink.seen, 2, "the step's two sleeps were not both visible before the cut");

    // Nothing of the job survives: every `sleep 300` whose cwd is in this
    // test's work root is gone (the escapee included).
    std::thread::sleep(Duration::from_millis(300));
    let left = sleeps_in(&work);
    let _ = std::fs::remove_dir_all(&root);
    assert!(left.is_empty(), "job processes outlived the cut: {left:?}");
}

/// #EXP-2820: a test process is no host: it spawns with the plain policy
/// (a host installs the disclaiming one; without any, macOS refuses).
fn plain_spawn_policy() {
    ecode::spawn_policy::install(|_, _| Ok(()));
}
