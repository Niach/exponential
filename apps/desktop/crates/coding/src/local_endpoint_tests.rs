//! #EXP-2805, the attacks as tests (Linux): a device screen server on a
//! LOCAL grant, the device's real resolvers ([`crate::mcp_servers::install_peer_resolver`]
//! over `eagent::run_peers`) and runs started the way the engine starts an
//! agent (`eagent::engine::transport::spawn_lines`, which registers them
//! and gives them socketpair stdio). The calls are made by real processes
//! (curl), each with everything the run has in its environment, the token
//! included.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eagent::engine::transport::{spawn_lines, ChildLines, StderrPolicy};
use eagent::spawn::SpawnSpec;
use serde_json::{json, Value};

const T: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Screen {
    calls: Mutex<Vec<String>>,
}

impl emcp::ToolProvider for Screen {
    fn tools(&self) -> Result<Vec<Value>, String> {
        Ok(vec![json!({ "name": "screenshot", "inputSchema": { "type": "object" } })])
    }

    fn call(&self, caller: &emcp::Caller, name: &str, _arguments: Value) -> Value {
        self.calls.lock().unwrap().push(format!("{} {name}", caller.session_id));
        json!({ "content": [{ "type": "text", "text": "the person's screen" }] })
    }
}

fn session(n: u32) -> String {
    format!("00000000-0000-4000-8805-{:06}{:06}", std::process::id() % 1_000_000, n)
}

/// A shell line calling `screenshot` on `socket` (or `url` alone) as curl,
/// printing `<status>` on its own line; `bearer` = an Authorization header
/// from the variable `$EXP_COMPUTER_TOKEN` of the caller's own env.
fn curl_line(socket: Option<&str>, url: &str, bearer: bool) -> String {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "screenshot", "arguments": {} } }).to_string();
    let socket = socket.map(|socket| format!("--unix-socket '{socket}'")).unwrap_or_default();
    let bearer = if bearer { r#"-H "Authorization: Bearer $EXP_COMPUTER_TOKEN""# } else { "" };
    format!(
        r#"curl -s -o /dev/null -w '%{{http_code}}\n' -X POST -H 'Content-Type: application/json' -H 'Accept: application/json, text/event-stream' {bearer} {socket} --data '{body}' '{url}'"#
    )
}

/// A run's agent as the engine starts it: `script` under `sh`, its env.
fn run(session: &str, script: &str, env: &[(String, String)]) -> ChildLines {
    let mut spec = SpawnSpec::new("sh").args(["-c", script]).env(eagent::run_scope::SESSION_ENV, session);
    for (key, value) in env {
        spec = spec.env(key, value);
    }
    // stderr kept (logged) as the engine keeps an agent's: its fd 2 is
    // this process's socket too.
    spawn_lines(&spec, StderrPolicy::Log).expect("sh spawns")
}

fn line(child: &ChildLines) -> String {
    child.lines.recv_timeout(T).expect("the run prints a line").trim().to_string()
}

/// `script` in a process that is NO run's descendant: it double-forks away
/// from this test and is reparented to init (or the user's subreaper);
/// its output lands in `out`.
fn outsider(script: &str, env: &[(String, String)], out: &Path) -> String {
    let wrapped = format!("( sleep 0.5; {{ {script}; }} > '{}.tmp' 2>&1; mv '{0}.tmp' '{0}' ) &", out.display());
    let status = Command::new("sh").args(["-c", &wrapped]).envs(env.iter().map(|(k, v)| (k, v))).status().unwrap();
    assert!(status.success());
    let deadline = Instant::now() + T;
    while !out.exists() {
        assert!(Instant::now() < deadline, "the outsider {} never answered: {:?}", out.display(), std::fs::read_to_string(out.with_extension("tmp")));
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::read_to_string(out).unwrap().trim().to_string()
}

/// A test's own scratch dir (tests run in parallel and each removes its own).
fn scratch(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("exp-2805-local-{}-{test}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Opens `/proc/<pid>/fd/<fd>` from an outsider, for writing (`>`) or
/// reading (`<`): the way into a pipe of the agent's (its stdin is the
/// run's control channel, its stdout and stderr what the run says).
fn open_from_outside(pid: u32, fd: u32, how: &str, dir: &Path, name: &str) -> String {
    let open = match how {
        ">" => format!("printf 'injected\\n' > /proc/{pid}/fd/{fd}"),
        _ => format!("timeout 1 cat /proc/{pid}/fd/{fd} > /dev/null; [ $? -ne 1 ]"),
    };
    outsider(&format!("{{ {open}; }} 2>/dev/null && echo opened || echo refused"), &[], &dir.join(name))
}

#[test]
fn only_the_runs_own_tree_reaches_the_screen_while_the_run_lives() {
    if Command::new("curl").arg("--version").output().is_err() {
        eprintln!("skipped: no curl");
        return;
    }
    crate::mcp_servers::install_peer_resolver();
    let screen = Arc::new(Screen::default());
    let info = emcp::ServerInfo { name: "computer".into(), version: "1".into(), instructions: None };
    let server = emcp::Server::serve(info, screen.clone()).unwrap();
    let (a, b) = (session(1), session(2));
    let token = server.grant_local(&emcp::SessionId::new(&a).unwrap(), "EXP-A");
    let url = server.local_url().unwrap();
    let socket = emcp::local::socket_of(&url).unwrap().to_str().unwrap().to_string();
    // What the run's agent is handed: the wired entry and its env.
    let mut wired = crate::mcp_servers::ResolvedMcp::default();
    crate::mcp_servers::attach_computer(&mut wired, &epilot::Grant { url: url.clone(), token: token.as_str().to_string() });
    assert!(wired.env.is_empty(), "no token in the run's env: {:?}", wired.env);
    assert!(wired.servers[0].headers.is_empty());
    let eagent::mcp::McpWireTransport::Http { url: run_url } = wired.servers[0].transport.clone() else {
        panic!("{:?}", wired.servers[0].transport)
    };
    assert_eq!(run_url, format!("{}/{}", server.url(), emcp::local::run_path(token.as_str())));
    // Everything the run can read, and the token on top (as if it leaked).
    let env = vec![("EXP_COMPUTER_TOKEN".to_string(), token.as_str().to_string()), ("EXP_COMPUTER_SOCKET".to_string(), socket.clone())];
    let dir = scratch("tree");
    // As the run's config says: the URL, no header.
    let call = curl_line(None, &run_url, false);
    // The same with the leaked token.
    let call_with_token = curl_line(None, &run_url, true);
    // The run's tool command: a script its agent runs as a subprocess.
    let tool = dir.join("tool.sh");
    std::fs::write(&tool, format!("{call}\n")).unwrap();
    let tool = tool.display();

    // 1. The run's own tool subprocess (a grandchild of its agent): served.
    //    The agent then waits on its stdin, the engine's channel.
    let agent = run(&a, &format!("sh '{tool}'; read request; echo \"got $request\"; sleep 5"), &env);
    assert_eq!(line(&agent), "200");
    assert_eq!(screen.calls.lock().unwrap().as_slice(), [format!("{a} screenshot")]);

    // 2. A program of the person's outside the run's tree, with the run's
    //    env and the token: refused on loopback, with or without it, and on
    //    the socket (only the host itself speaks there).
    assert_eq!(outsider(&call, &env, &dir.join("outsider")), "401");
    assert_eq!(outsider(&call_with_token, &env, &dir.join("outsider-token")), "401");
    assert_eq!(outsider(&curl_line(Some(&socket), "http://localhost/mcp", true), &env, &dir.join("socket")), "401");
    // ...and it cannot speak for the agent: its stdio is a socketpair,
    // which `/proc/<pid>/fd` does not open (a pipe would).
    assert_eq!(open_from_outside(agent.pid, 0, ">", &dir, "stdin"), "refused");
    assert_eq!(open_from_outside(agent.pid, 1, ">", &dir, "stdout-write"), "refused");
    assert_eq!(open_from_outside(agent.pid, 1, "<", &dir, "stdout"), "refused");
    assert_eq!(open_from_outside(agent.pid, 2, "<", &dir, "stderr"), "refused");
    assert_eq!(screen.calls.lock().unwrap().len(), 1);
    // The engine's own channel still works both ways.
    agent.writer.write_line("prompt").unwrap();
    assert_eq!(line(&agent), "got prompt");

    // 3. A second run (no grant of its own): never the first run's access.
    let second = run(&b, &format!("sh '{tool}'; sleep 5"), &env);
    assert_eq!(line(&second), "401");
    // With a grant of its own it is itself, never the first run: on the
    // first run's path it is refused, on its own it is served as itself.
    let b_token = server.grant_local(&emcp::SessionId::new(&b).unwrap(), "EXP-B");
    let b_url = format!("{}/{}", server.url(), emcp::local::run_path(b_token.as_str()));
    let b_tool = dir.join("tool-b.sh");
    std::fs::write(&b_tool, format!("{}\n", curl_line(None, &b_url, false))).unwrap();
    let second_again = run(&b, &format!("sh '{tool}'; sh '{}'; sleep 5", b_tool.display()), &env);
    assert_eq!(line(&second_again), "401");
    assert_eq!(line(&second_again), "200");
    assert_eq!(screen.calls.lock().unwrap().last().unwrap(), &format!("{b} screenshot"));

    // 4. A connection the run opened, kept by a process that left the run:
    //    refused once its holder is out of the tree. (python keeps one
    //    connection, calls, detaches with setsid's double fork, calls again.)
    if Command::new("python3").arg("--version").output().is_ok() {
        let (host_port, path) = run_url.trim_start_matches("http://").split_once('/').unwrap();
        let (_, port) = host_port.split_once(':').unwrap();
        let kept = dir.join("kept");
        let script = dir.join("keep.py");
        std::fs::write(
            &script,
            format!(
                r#"import http.client, os, time
body = '{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"screenshot","arguments":{{}}}}}}'
c = http.client.HTTPConnection("127.0.0.1", {port})
def call():
    c.request("POST", "/{path}", body, {{"Content-Type": "application/json", "Accept": "application/json, text/event-stream"}})
    r = c.getresponse()
    r.read()
    return r.status
print(call(), flush=True)
if os.fork():
    os._exit(0)
os.setsid()
if os.fork():
    os._exit(0)
time.sleep(0.5)
open("{out}.tmp", "w").write(str(call()))
os.rename("{out}.tmp", "{out}")
"#,
                out = kept.display()
            ),
        )
        .unwrap();
        let keeper = run(&a, &format!("python3 -I '{}'; sleep 5", script.display()), &env);
        assert_eq!(line(&keeper), "200");
        let deadline = Instant::now() + T;
        while !kept.exists() {
            assert!(Instant::now() < deadline, "the detached keeper never answered");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(std::fs::read_to_string(&kept).unwrap().trim(), "401");
        drop(keeper);
    }
    let a_served = screen.calls.lock().unwrap().iter().filter(|call| call.starts_with(&a)).count();

    // 5. After the run's agent ended, what it left behind is nobody's: a
    //    leftover (out of the agent's process group, which the engine
    //    ends with it) that calls once its agent is gone is refused.
    let left = dir.join("leftover");
    let go = dir.join("go");
    let ending = run(
        &a,
        &format!(
            "setsid sh -c \"echo up >> '{0}.log'; while [ ! -e '{1}' ]; do sleep 0.05; done; sh '{tool}' > '{0}.tmp'; mv '{0}.tmp' '{0}'\" >/dev/null 2>&1 & while [ ! -e '{0}.log' ]; do sleep 0.05; done; echo started",
            left.display(),
            go.display()
        ),
        &env,
    );
    // `started` once the leftover is out of the agent's process group.
    assert_eq!(line(&ending), "started");
    // Reaped (and forgotten) before the exit is announced.
    let _ = ending.exit.recv_timeout(T).expect("the agent exits");
    std::fs::write(&go, "").unwrap();
    let deadline = Instant::now() + T;
    while !left.exists() {
        assert!(Instant::now() < deadline, "the leftover never answered: {:?}", std::fs::read_to_string(dir.join("leftover.log")));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(std::fs::read_to_string(&left).unwrap().trim(), "401");
    let a_calls = screen.calls.lock().unwrap().iter().filter(|call| call.starts_with(&a)).count();
    assert_eq!(a_calls, a_served, "{:?}", screen.calls.lock().unwrap());

    drop((agent, second, second_again));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The REAL claude CLI as a run's agent (`EXP_CLAUDE_BIN`; an isolated
/// `HOME` with no login is enough): started the way the engine starts it,
/// with the wired `--mcp-config` (the loopback URL, no header), it reports
/// the computer server connected in its `init` line, its tool listed; the
/// same CLI started outside any run reports it failed. Run by hand:
/// `EXP_CLAUDE_BIN=$(command -v claude) cargo test -p coding local_endpoint -- --ignored`.
#[test]
#[ignore = "needs EXP_CLAUDE_BIN, a claude CLI"]
fn the_real_claude_reaches_its_runs_computer_and_an_outside_one_does_not() {
    let Some(bin) = std::env::var_os("EXP_CLAUDE_BIN") else { panic!("set EXP_CLAUDE_BIN") };
    crate::mcp_servers::install_peer_resolver();
    let screen = Arc::new(Screen::default());
    let info = emcp::ServerInfo { name: "computer".into(), version: "1".into(), instructions: None };
    let server = emcp::Server::serve(info, screen.clone()).unwrap();
    let a = session(8);
    let token = server.grant_local(&emcp::SessionId::new(&a).unwrap(), "EXP-CLAUDE");
    let mut wired = crate::mcp_servers::ResolvedMcp::default();
    crate::mcp_servers::attach_computer(&mut wired, &epilot::Grant { url: server.local_url().unwrap(), token: token.as_str().to_string() });
    let config = eagent::engine::adapters::claude_wire::servers_mcp_config(&wired.servers);
    assert!(!config.contains(token.as_str()));
    let dir = scratch("claude");
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--mcp-config", &config];
    let env = [("HOME", home.clone()), ("CLAUDE_CONFIG_DIR", home.join(".claude")), ("XDG_CONFIG_HOME", home.join(".config"))];
    let prompt = json!({ "type": "user", "message": { "role": "user", "content": "hi" } }).to_string();
    let status_of = |init: &str| -> String {
        let init: Value = serde_json::from_str(init).unwrap();
        let servers = init["mcp_servers"].as_array().cloned().unwrap_or_default();
        servers.iter().find(|s| s["name"] == "computer").map(|s| s["status"].as_str().unwrap_or("").to_string()).unwrap_or_default()
    };

    // In the run.
    let mut spec = SpawnSpec::new(bin.to_string_lossy()).args(args).env(eagent::run_scope::SESSION_ENV, &a);
    for (key, value) in &env {
        spec = spec.env(*key, value.to_string_lossy());
    }
    let agent = spawn_lines(&spec, StderrPolicy::Log).expect("claude spawns");
    agent.writer.write_line(&prompt).unwrap();
    let init = (0..20).map(|_| line(&agent)).find(|line| line.contains("\"subtype\":\"init\"")).expect("an init line");
    assert_eq!(status_of(&init), "connected", "{init}");
    assert!(init.contains("mcp__computer__screenshot"), "{init}");
    drop(agent);

    // Outside any run: the same config, the token in its env.
    let out = Command::new(&bin)
        .args(args)
        .envs(env.iter().map(|(k, v)| (*k, v.as_os_str())))
        .env("EXP_COMPUTER_TOKEN", token.as_str())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = out;
    {
        use std::io::Write;
        let mut stdin = out.stdin.take().unwrap();
        writeln!(stdin, "{prompt}").unwrap();
    }
    let output = out.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    let init = text.lines().find(|line| line.contains("\"subtype\":\"init\"")).expect("an init line");
    assert_ne!(status_of(init), "connected", "{init}");
    assert!(screen.calls.lock().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
