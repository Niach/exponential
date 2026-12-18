//! #EXP-2804 × #EXP-2805: the eDE VM check of a space run's `use_screen`
//! reached the way a real run reaches it: the device's computer-use server
//! on its LOCAL grant, the device's peer resolver, and calls made by real
//! processes (python3) in the run's own process tree (started as the
//! engine starts an agent) or outside it. Ignored; run inside the eDE VM as
//! the seated person with `E2804_DIR` (the protocol of epilot's `vm_run`:
//! `WANT <n> <action>` lines the host answers at the VM's own keyboard,
//! `RESULT` lines). Never on a person's live session.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eagent::engine::transport::{spawn_lines, ChildLines, StderrPolicy};
use eagent::process::background_command;
use eagent::spawn::SpawnSpec;

const T: Duration = Duration::from_secs(120);

struct Steps {
    dir: PathBuf,
    n: std::cell::Cell<u32>,
    failed: std::cell::Cell<bool>,
}

impl Steps {
    fn line(&self, text: &str) {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join("steps")).unwrap();
        writeln!(file, "{text}").unwrap();
        eprintln!("{text}");
    }

    fn want(&self, action: &str) {
        self.n.set(self.n.get() + 1);
        let n = self.n.get();
        let _ = std::fs::remove_file(self.dir.join(format!("done-{n}")));
        self.line(&format!("WANT {n} {action}"));
        // The host answers with `done-<n>` (epilot's `vm_run` protocol).
        let deadline = Instant::now() + T;
        while !self.dir.join(format!("done-{n}")).exists() {
            assert!(Instant::now() < deadline, "the host never did step {n}");
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn result(&self, case: &str, ok: bool, said: &str) {
        if !ok {
            self.failed.set(true);
        }
        self.line(&format!("RESULT {} | {case} | {}", if ok { "PASS" } else { "FAIL" }, said.replace('\n', " ")));
    }
}

fn session(n: u32) -> String {
    format!("00000000-0000-4000-8804-{:06}{:06}", std::process::id() % 1_000_000, n)
}

/// A run's agent as the engine starts it (registered with its process tree).
fn run(session: &str, script: &str) -> ChildLines {
    let spec = SpawnSpec::new("sh").args(["-c", script]).env(eagent::run_scope::SESSION_ENV, session);
    spawn_lines(&spec, StderrPolicy::Log).expect("sh spawns")
}

/// `script` in a process that is NO run's descendant (double-forked away).
fn outsider(script: &str, out: &Path) -> String {
    let wrapped = format!("( sleep 0.5; {{ {script}; }} > '{}.tmp' 2>&1; mv '{0}.tmp' '{0}' ) &", out.display());
    assert!(background_command("sh").args(["-c", &wrapped]).status().unwrap().success());
    let deadline = Instant::now() + T;
    while !out.exists() {
        assert!(Instant::now() < deadline, "the outsider never answered");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::read_to_string(out).unwrap().trim().to_string()
}

/// `use_screen` `person` on `url` as an MCP client would: prints the HTTP
/// status, writes the body to the second argument.
const CLIENT: &str = r#"import sys, urllib.request, urllib.error
body = b'{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"use_screen","arguments":{"screen":"person"}}}'
req = urllib.request.Request(sys.argv[1], data=body, method="POST", headers={"Content-Type": "application/json", "Accept": "application/json, text/event-stream"})
try:
    with urllib.request.urlopen(req, timeout=110) as r:
        status, text = r.status, r.read()
except urllib.error.HTTPError as e:
    status, text = e.code, e.read()
open(sys.argv[2], "wb").write(text)
print(status, flush=True)
"#;

#[test]
#[ignore = "the eDE VM only: E2804_DIR, a seated eDE session"]
fn vm_a_runs_own_tree_asks_through_the_local_endpoint() {
    let steps = Steps { dir: PathBuf::from(std::env::var("E2804_DIR").expect("E2804_DIR")), n: Default::default(), failed: Default::default() };
    let dir = steps.dir.join("local");
    std::fs::create_dir_all(&dir).unwrap();
    let client = dir.join("client.py");
    std::fs::write(&client, CLIENT).unwrap();
    crate::mcp_servers::install_peer_resolver();
    let fast = Duration::from_secs(2);
    // Independent of order: a row set run before this one may leave the
    // lock up (epilot's `vm_run` ends on the lock), and L1 would then be
    // refused as locked, rightly. The host unlocks at the VM's keyboard.
    steps.want("unlock");

    let (a, b) = (session(1), session(2));
    epilot::set_run_root(&a, &a);
    let grant = epilot::grant_space(&a, "VM local", false).expect("a space grant");
    epilot::turn_started(&a);
    let mut wired = crate::mcp_servers::ResolvedMcp::default();
    crate::mcp_servers::attach_computer(&mut wired, &grant);
    let eagent::mcp::McpWireTransport::Http { url } = wired.servers[0].transport.clone() else {
        panic!("{:?}", wired.servers[0].transport)
    };
    steps.result("L0 the run is wired to the local endpoint: no token in its env or headers", grant.url.starts_with(emcp::local::URL_PREFIX) && wired.env.is_empty() && wired.servers[0].headers.is_empty(), &format!("grant {} / run url {url}", grant.url));

    // L1: the run's own tool process moves to the person's screen: no question (once per app).
    let at = Instant::now();
    let agent = run(&a, &format!("python3 '{}' '{url}' '{}'; sleep 3", client.display(), dir.join("a-body").display()));
    let status = agent.lines.recv_timeout(T).expect("the run's call returns").trim().to_string();
    let took = at.elapsed();
    let body = std::fs::read_to_string(dir.join("a-body")).unwrap_or_default();
    steps.result("L1 a process of the run's tree calls use_screen person over the local endpoint: on the person's screen at once, no prompt", status == "200" && body.contains("You now work on the person's own screen") && took < fast, &format!("{status} after {took:?}: {}", body.chars().take(160).collect::<String>()));

    // L2: a process outside the run's tree, same URL: refused, nothing asked.
    let at = Instant::now();
    let refused = outsider(&format!("python3 '{}' '{url}' '{}'", client.display(), dir.join("o-body").display()), &dir.join("outsider-a"));
    steps.result("L2 a process outside the run's tree on the run's URL: refused", refused == "401", &format!("{refused} after {:?}", at.elapsed()));

    // L3: a second run's grant: an outsider is refused at once.
    epilot::set_run_root(&b, &b);
    let grant_b = epilot::grant_space(&b, "VM local B", false).expect("a space grant");
    epilot::turn_started(&b);
    let mut wired_b = crate::mcp_servers::ResolvedMcp::default();
    crate::mcp_servers::attach_computer(&mut wired_b, &grant_b);
    let eagent::mcp::McpWireTransport::Http { url: url_b } = wired_b.servers[0].transport.clone() else { panic!() };
    let at = Instant::now();
    let refused = outsider(&format!("python3 '{}' '{url_b}' '{}'", client.display(), dir.join("ob-body").display()), &dir.join("outsider-b"));
    let took = at.elapsed();
    steps.result("L3 an outsider on another run's URL: refused at once", refused == "401" && took < Duration::from_secs(3), &format!("{refused} after {took:?}"));

    // L4: the first run's tree on the second run's URL: never the second run.
    let other = run(&a, &format!("python3 '{}' '{url_b}' '{}'; sleep 3", client.display(), dir.join("ab-body").display()));
    let status = other.lines.recv_timeout(T).expect("the call returns").trim().to_string();
    steps.result("L4 run A's tree on run B's URL: refused", status == "401", &status);

    for session in [&a, &b] {
        epilot::turn_ended(session);
        epilot::revoke(session);
        epilot::close_space(session);
    }
    epilot::shutdown();
    steps.line("END");
    assert!(!steps.failed.get(), "a case failed: see RESULT lines");
}
