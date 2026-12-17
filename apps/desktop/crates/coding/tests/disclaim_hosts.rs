//! #EXP-2820: the spawn policy as a host installs it
//! ([`coding::disclaim_agent_spawns`], first in this `main` as in the app's
//! and the CLI's). On macOS:
//! - eCode's hook disclaims a CI step (cleared env) and its git and repo
//!   commands;
//! - the one spawn wrapper disclaims a bare-name housekeeping spawn, so a
//!   `ps` a run planted on the PATH answers for itself; system tools go by
//!   absolute path;
//! - a hidden mode started by anything but this binary (`open -a … --args
//!   __ecode-job`) exits before it reads anything, and runs when this binary
//!   starts it.
//! The probe is this binary: `--exp-2820-report` prints `<pid> <responsible
//! pid>`.

use std::process::{Command, Stdio};

const REPORT: &str = "--exp-2820-report";

fn main() {
    coding::disclaim_agent_spawns();
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some(REPORT) => {
            let pid = std::process::id();
            println!("{pid} {}", eagent::disclaim::responsible_pid(pid).unwrap_or(0));
            return;
        }
        // Reached only when the refusal let it through.
        Some("__ecode-job") => {
            println!("ran");
            return;
        }
        _ => {}
    }
    if !cfg!(target_os = "macos") {
        println!("disclaim_hosts: macOS only, nothing to test");
        return;
    }
    let exe = std::env::current_exe().unwrap();
    let exe = exe.to_string_lossy().into_owned();
    let own = std::process::id();
    let ours = eagent::disclaim::responsible_pid(own).expect("the lookup exists");
    let mut failed = 0;
    let mut check = |name: &str, line: String| {
        let mut fields = line.split_whitespace().map(|field| field.parse::<u32>().unwrap_or(0));
        let (pid, responsible) = (fields.next().unwrap_or(0), fields.next().unwrap_or(0));
        if pid == 0 || responsible == 0 || responsible == own || responsible == ours {
            failed += 1;
            println!("FAIL {name}: {line:?} (this test: {own}, its responsible: {ours})");
        } else {
            println!("ok   {name}: {line}");
        }
    };

    // G1: a CI step (env cleared, as ecode's runner spawns it).
    let mut step = Command::new(&exe);
    step.arg(REPORT).env_clear().stdout(Stdio::piped());
    ecode::spawn_policy::apply(&mut step, true).expect("the host's hook is installed");
    check("ecode step (cleared env)", String::from_utf8_lossy(&step.output().unwrap().stdout).trim().to_string());

    // #EXP-2791: the provider runtime's worker (env cleared).
    let mut worker = Command::new(&exe);
    worker.arg(REPORT).env_clear().stdout(Stdio::piped());
    eengine_provider::spawn_policy::apply(&mut worker, true).expect("the host's hook is installed");
    check("provider worker (cleared env)", String::from_utf8_lossy(&worker.output().unwrap().stdout).trim().to_string());

    // G1: a repo command or git (ecode's `GitCommand`, `run_shell`):
    // inherited env.
    let mut repo = Command::new(&exe);
    repo.arg(REPORT).stdout(Stdio::piped());
    ecode::spawn_policy::apply(&mut repo, false).expect("the host's hook is installed");
    check("ecode git / repo command (inherited env)", String::from_utf8_lossy(&repo.output().unwrap().stdout).trim().to_string());
    let dir = std::env::temp_dir().join(format!("exp-2820-hosts-{own}"));
    std::fs::create_dir_all(&dir).unwrap();

    // G2: a `ps` planted first on the PATH, started as the app's housekeeping
    // starts a bare name.
    let planted = dir.join("bin");
    std::fs::create_dir_all(&planted).unwrap();
    let ps = planted.join("ps");
    std::fs::write(&ps, format!("#!/bin/sh\nexec '{exe}' {REPORT}\n")).unwrap();
    std::fs::set_permissions(&ps, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", planted.display(), std::env::var("PATH").unwrap_or_default());
    let mut housekeeping = terminal::process::background_command("ps");
    housekeeping.env("PATH", &path).stdout(Stdio::piped());
    check("a planted `ps` through background_command", String::from_utf8_lossy(&housekeeping.output().unwrap().stdout).trim().to_string());
    if terminal::process::system_tool("ps") != "/bin/ps" {
        failed += 1;
        println!("FAIL system_tool(\"ps\") = {}", terminal::process::system_tool("ps"));
    }

    // Hidden modes: refused for a stranger (here: a shell), run for us.
    let stranger = Command::new("/bin/sh").args(["-c", &format!("'{exe}' __ecode-job </dev/null")]).output().unwrap();
    if stranger.status.code() != Some(2) || String::from_utf8_lossy(&stranger.stdout).contains("ran") {
        failed += 1;
        println!("FAIL a stranger's __ecode-job ran: {stranger:?}");
    } else {
        println!("ok   a stranger's __ecode-job is refused");
    }
    let ours_job = Command::new(&exe).arg("__ecode-job").stdin(Stdio::null()).output().unwrap();
    if !String::from_utf8_lossy(&ours_job.stdout).contains("ran") {
        failed += 1;
        println!("FAIL this binary's own __ecode-job was refused: {ours_job:?}");
    } else {
        println!("ok   this binary's own __ecode-job runs");
    }

    let _ = std::fs::remove_dir_all(&dir);
    if failed > 0 {
        std::process::exit(1);
    }
    println!("disclaim_hosts: the host's spawn policy holds");
}
