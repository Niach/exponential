//! #EXP-2304: an eCode git job runs in a child of the host's own executable
//! (`__ecode-job`), inside the CI sandbox, and its answer comes back as the
//! JSON the server parses. The stand-in server refuses the connection, so the
//! answer is the job's own failure, proving the job ran in the child (and not
//! the runner's "could not start" or "stopped" answer).

use std::path::PathBuf;
use std::time::Duration;

use ci_runner::ecode_jobs::{run_job_child, EcodeCommand};
use ci_runner::{Containment, Runner};
use serde_json::{json, Value};

fn command(op: &str) -> EcodeCommand {
    let payload = json!({"repositoryId": "r1", "token": "job-token", "args": json!({"op": op, "sha": "a".repeat(40), "path": "x"}).to_string(), "memoryMaxMb": 512});
    EcodeCommand::parse(&payload).unwrap()
}

fn runner(hide: bool, name: &str) -> Runner {
    let root = std::env::temp_dir().join(format!("exp-ecode-child-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("data")).unwrap();
    let helper = PathBuf::from(env!("CARGO_BIN_EXE_ci-sandbox-helper"));
    let containment = Containment {
        hide_dirs: if hide { vec![root.join("data")] } else { vec![] },
        hide_files: vec![],
        helper: hide.then(|| helper.clone()),
        memory_max_mb: None,
    };
    let mut runner = Runner::new(root.join("work"), containment, hide);
    runner.ecode_exe = Some(helper);
    runner
}

fn answer_of(runner: &Runner) -> (bool, Value) {
    // Port 9 on loopback: nothing listens, the job's first request fails.
    let (ok, text) = run_job_child(runner, "http://127.0.0.1:9", &command("read_file"), Duration::from_secs(60));
    (ok, serde_json::from_str(&text).unwrap_or_else(|_| panic!("not JSON: {text}")))
}

#[test]
fn a_daemon_job_runs_in_its_child_and_answers() {
    plain_spawn_policy();
    let (ok, answer) = answer_of(&runner(false, "plain"));
    assert!(!ok);
    assert_eq!(answer["ok"], json!(false));
    let message = answer["message"].as_str().unwrap_or_default();
    assert!(!message.contains("stopped") && !message.contains("could not start"), "{answer}");
}

#[test]
fn a_desktop_job_runs_in_its_child_inside_the_sandbox() {
    plain_spawn_policy();
    let runner = runner(true, "hidden");
    if runner.readiness().is_err() {
        eprintln!("skipped: no unprivileged user namespaces here");
        return;
    }
    let (ok, answer) = answer_of(&runner);
    assert!(!ok);
    let message = answer["message"].as_str().unwrap_or_default();
    assert!(!message.contains("stopped") && !message.contains("could not start"), "{answer}");
}

/// #EXP-2820: a test process is no host: it spawns with the plain policy
/// (a host installs the disclaiming one; without any, macOS refuses).
fn plain_spawn_policy() {
    ecode::spawn_policy::install(|_, _| Ok(()));
}
