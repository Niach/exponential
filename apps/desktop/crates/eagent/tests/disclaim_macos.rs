//! #EXP-2820: every agent-side spawn path on macOS starts with its TCC
//! responsibility disclaimed, so nothing it runs inherits the app's privacy
//! grants (Screen Recording above all). This binary is its own probe:
//! started with [`REPORT`], it prints `<pid> <responsible pid>` for itself,
//! a grandchild and a double-forked orphan; started as `app-server`, it is a
//! fake codex app-server answering `account/read` with the same report.
//! A spawn is disclaimed when the probe answers for itself and never to this
//! test process or whoever answers for it.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::process::Command;
use std::time::Duration;

use eagent::disclaim;

const REPORT: &str = "--exp-2820-report";
const TREE: &str = "tree";

fn main() {
    disclaim::run_trampoline_if_asked();
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some(REPORT) => return report(args.get(2).is_some_and(|mode| mode == TREE)),
        Some("app-server") => return fake_codex(),
        // `$SHELL -lic …`: the login-PATH probe, answering with a PATH that
        // carries this process's report as one entry.
        Some("-lic") => {
            let (pid, report) = (std::process::id(), line_of(std::process::id()));
            let responsible = report.split_whitespace().nth(1).unwrap_or("0").to_string();
            return print!("/usr/bin:/bin:/usr/sbin:/sbin:/exp2820/{pid}/{responsible}");
        }
        _ => {}
    }
    // Before anything reads the login PATH (it is resolved once).
    std::env::set_var("SHELL", exe());
    if !cfg!(target_os = "macos") {
        println!("disclaim_macos: macOS only, nothing to test");
        return;
    }
    // `true` = the probe is the spawned process itself (it must answer for
    // itself); `false` = it runs under the spawned program (git's alias).
    let checks: [(&str, bool, fn() -> Vec<String>); 7] = [
        ("spawn::login_path ($SHELL -lic: the person's rc files)", true, via_login_path),
        ("engine::transport::spawn_lines (every agent run)", true, via_spawn_lines),
        ("detect::agent_output_with_timeout (CLI probes, installs, updates)", true, via_agent_output),
        ("codex_app_server::probe_in", true, via_codex_probe),
        ("disclaim::pty_spec + spawn::open_pty (agent tabs, sign-in)", true, via_pty),
        ("disclaim::prepare_inherited (emcp's hook: MCP stdio, local.sh)", true, via_emcp_hook),
        ("git_command::Git (every git the app runs: hooks, fsmonitor, filters)", false, via_git),
    ];
    let own = std::process::id();
    let ours = disclaim::responsible_pid(own).expect("responsibility_get_pid_responsible_for_pid exists");
    let mut failed = 0;
    for (name, direct, check) in checks {
        let lines = check();
        let mut problems = Vec::new();
        if lines.is_empty() {
            problems.push("no report".to_string());
        }
        for (index, line) in lines.iter().enumerate() {
            let mut fields = line.split_whitespace().map(|field| field.parse::<u32>().unwrap_or(0));
            let (pid, responsible) = (fields.next().unwrap_or(0), fields.next().unwrap_or(0));
            if responsible == 0 || responsible == own || responsible == ours {
                problems.push(format!("pid {pid} answers to {responsible} (this test: {own}, its responsible: {ours})"));
            }
            if direct && index == 0 && responsible != pid {
                problems.push(format!("the spawned pid {pid} answers to {responsible}, not itself"));
            }
        }
        if problems.is_empty() {
            println!("ok   {name}: {lines:?}");
        } else {
            failed += 1;
            println!("FAIL {name}: {}", problems.join("; "));
        }
    }
    // The control: a plain spawn answers to whoever answers for us, so a
    // probe that cannot tell the difference fails here, not silently.
    let plain = Command::new(exe()).arg(REPORT).output().expect("the probe runs");
    let plain = String::from_utf8_lossy(&plain.stdout).trim().to_string();
    if !plain.ends_with(&format!(" {ours}")) {
        failed += 1;
        println!("FAIL control: a plain child reported {plain:?}, expected responsible {ours}");
    }
    if failed > 0 {
        std::process::exit(1);
    }
    println!("disclaim_macos: every agent-side spawn path is disclaimed");
}

fn exe() -> String {
    std::env::current_exe().unwrap().to_string_lossy().into_owned()
}

fn line_of(pid: u32) -> String {
    format!("{pid} {}", disclaim::responsible_pid(pid).unwrap_or(0))
}

/// The probe: itself, then (tree) a grandchild through a shell and an
/// orphan through a double fork, each reporting from its own process.
fn report(tree: bool) {
    println!("{}", line_of(std::process::id()));
    if tree {
        let me = exe();
        let script = format!("'{me}' {REPORT}; ( '{me}' {REPORT} & ); sleep 0.5");
        let output = Command::new("/bin/sh").args(["-c", &script]).output().expect("sh runs");
        print!("{}", String::from_utf8_lossy(&output.stdout));
    }
    std::io::stdout().flush().unwrap();
}

/// A codex app-server stand-in: answers every request; `account/read`
/// (id 2) with this process's report.
fn fake_codex() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        let Some(id) = value.get("id").and_then(serde_json::Value::as_u64) else { continue };
        let result = if id == 2 { serde_json::json!({"report": line_of(std::process::id())}) } else { serde_json::json!({}) };
        writeln!(stdout, "{}", serde_json::json!({"jsonrpc": "2.0", "id": id, "result": result})).unwrap();
        stdout.flush().unwrap();
    }
}

fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_string).collect()
}

fn via_spawn_lines() -> Vec<String> {
    let spec = eagent::spawn::SpawnSpec::new(exe()).args([REPORT, TREE]);
    let child = eagent::engine::transport::spawn_lines(&spec, eagent::engine::transport::StderrPolicy::Drop).expect("spawn_lines starts the probe");
    let mut out = Vec::new();
    while let Ok(line) = child.lines.recv_timeout(Duration::from_secs(10)) {
        out.push(line);
        if out.len() == 3 {
            break;
        }
    }
    out
}

fn via_agent_output() -> Vec<String> {
    let mut cmd = Command::new(exe());
    cmd.args([REPORT, TREE]);
    let output = eagent::detect::agent_output_with_timeout(cmd, Duration::from_secs(20)).expect("the probe runs");
    lines(&String::from_utf8_lossy(&output.stdout))
}

fn via_codex_probe() -> Vec<String> {
    let path = std::env::var("PATH").unwrap_or_default();
    let probe = eagent::codex_app_server::probe_in(&exe(), &path, &[], Duration::from_secs(10), false).expect("the fake app-server answers");
    probe.account.and_then(|account| account.get("report").and_then(|report| report.as_str()).map(str::to_string)).into_iter().collect()
}

fn via_pty() -> Vec<String> {
    let spec = disclaim::pty_spec(&eagent::spawn::SpawnSpec::new(exe()).args([REPORT, TREE])).expect("this host answers the trampoline");
    let mut pty = eagent::spawn::open_pty(&spec, 120, 24, (8, 16)).expect("the pty opens");
    let mut reader = pty.take_reader();
    let (sent, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let mut buf = [0u8; 512];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            text.push_str(&String::from_utf8_lossy(&buf[..n]));
            if lines(&text).len() >= 3 {
                break;
            }
        }
        let _ = sent.send(text);
    });
    let text = received.recv_timeout(Duration::from_secs(20)).unwrap_or_default();
    pty.kill();
    lines(&text)
}

fn via_emcp_hook() -> Vec<String> {
    let hook: fn(&mut Command) -> std::io::Result<()> = disclaim::prepare_inherited;
    let mut cmd = Command::new(exe());
    cmd.args([REPORT, TREE]).stdout(std::process::Stdio::piped());
    hook(&mut cmd).expect("the hook prepares");
    let mut child = cmd.spawn().expect("the probe runs");
    let mut text = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_to_string(&mut text).unwrap();
    let _ = child.wait();
    lines(&text)
}

/// A git alias stands in for an agent-planted hook or `core.fsmonitor`.
fn via_git() -> Vec<String> {
    let alias = format!("alias.exp2820=!'{}' {REPORT} {TREE}", exe());
    let output = eagent::git_command::Git::new().args(["-c", alias.as_str(), "exp2820"]).command().expect("git's command").output().expect("git runs");
    lines(&String::from_utf8_lossy(&output.stdout))
}

/// The startup PATH probe runs the person's rc files, which a run can
/// append to: never with the app's grants.
fn via_login_path() -> Vec<String> {
    eagent::spawn::login_path()
        .split(':')
        .filter_map(|entry| entry.strip_prefix("/exp2820/"))
        .map(|report| report.replace('/', " "))
        .collect()
}
