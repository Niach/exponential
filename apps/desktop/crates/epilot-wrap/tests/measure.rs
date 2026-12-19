//! #EXP-2840, live and opt-in (`WRAP_MEASURE=1`, `EDE_COMPOSITOR=<binary>`):
//! what a whole read and an op cost on epilot-tree's fixture app, in GTK3
//! and in Qt 6 (PyQt6; not a protected app), in a headless eDE agent space.
//! D-Bus calls (the backend's own count) and wall time, printed as one JSON
//! line per toolkit (`measure <toolkit> {...}`); nothing asserted but that
//! the ops answer. Never the person's display or session bus: the
//! compositor runs headless on a runtime directory of its own.
#![cfg(target_os = "linux")]

mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ede_protocol::{Capability, Client, SessionId, Token};
use eengine_provider::body::UiApp;
use eengine_provider::host::Ports;
use eengine_provider::{Grants, Instance, Runner};
use epilot_tree::{atspi::AtspiBackend, Guard, Scope, TreeBackend};
use epilot_wrap::{Health, Launched, SpaceHost, UiPort};
use serde_json::{json, Value};

struct Compositor {
    child: Child,
    own: PathBuf,
}

impl Drop for Compositor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.own);
    }
}

fn until<T>(what: &str, within: Duration, mut ok: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + within;
    loop {
        if let Some(found) = ok() {
            return found;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn compositor() -> (Compositor, PathBuf, Token) {
    let binary = std::env::var_os("EDE_COMPOSITOR").expect("EDE_COMPOSITOR");
    let base = std::env::var_os("EXP_RIG_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let own = base.join(format!("em-{}", nanos % 1_000_000));
    std::fs::create_dir_all(own.join("cache")).unwrap();
    std::fs::set_permissions(&own, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    std::fs::write(own.join("compositor.toml"), "background = \"#102030\"\n").unwrap();
    let child = Command::new(binary)
        .args(["--headless", "800x600", "--no-xwayland", "--config"])
        .arg(own.join("compositor.toml"))
        .env("XDG_RUNTIME_DIR", &own)
        .env("XDG_CACHE_HOME", own.join("cache"))
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env_remove("AT_SPI_BUS_ADDRESS")
        .env("RUST_LOG", "warn")
        .env("EDE_SPACE_GUARD_SOCKET", "")
        .spawn()
        .unwrap();
    let compositor = Compositor { child, own: own.clone() };
    let (socket, token) = until("the compositor never opened its socket", Duration::from_secs(15), || {
        let dir = own.join("exponential-desktop");
        let socket = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "sock"))?;
        let token = Token::new(std::fs::read_to_string(socket.with_extension("token")).ok()?.trim()).ok()?;
        Client::connect(&socket, token.clone()).ok()?;
        Some((socket, token))
    });
    (compositor, socket, token)
}

/// The fixture app in the agent's space, in `toolkit`; its backend kept
/// for the call counts.
struct FixtureSpace {
    agent: Mutex<Client>,
    fixtures: PathBuf,
    toolkit: String,
    backend: Mutex<Option<Arc<AtspiBackend>>>,
}

impl SpaceHost for FixtureSpace {
    fn launch(&self, _app: &UiApp, env: &BTreeMap<String, String>) -> Result<Launched, String> {
        let mut agent = self.agent.lock().unwrap();
        let mut env = env.clone();
        for (k, v) in [("GDK_BACKEND", "wayland"), ("QT_QPA_PLATFORM", "wayland"), ("GSK_RENDERER", "cairo")] {
            env.insert(k.into(), v.into());
        }
        let argv = vec!["python3".to_string(), "tree_app.py".into(), self.toolkit.clone(), format!("at.exponential.TreeFixture.{}", self.toolkit)];
        let pid = agent.launch(argv, env, Some(self.fixtures.display().to_string())).map_err(|e| e.to_string())?;
        let started = epilot_wrap::process_start(pid);
        let access = until("the space's bus never came up", Duration::from_secs(15), || agent.space_accessibility().ok());
        let guard = Guard { identities: Vec::new(), pids: Vec::new(), processes: Some(access.processes.iter().map(|p| (p.pid, p.protected)).collect()) };
        let backend = Arc::new(AtspiBackend::connect(&access.bus, guard).map_err(|e| e.to_string())?);
        *self.backend.lock().unwrap() = Some(backend.clone());
        Ok(Launched { backend, pid: Some(pid), by_window_name: false, stop: Box::new(|| {}), signal: true, started, windows: None, managed: None })
    }
}

const SCRIPT: &str = r#"
fn status() { ui_read(locator("status")) }
fn entries() {
    let rows = [];
    for row in ui_table(locator("entries")) { rows.push(#{ title: row.Title, user: row.User }); }
    rows
}
fn overview() {
    let w = ui_find(locator("window")).name;
    let s = ui_read(locator("status"));
    let t = ui_exists(locator("entries"));
    `${w} | ${s} | ${t}`
}
"#;

fn package() -> eengine_provider::Provider {
    let body = json!({
        "interface": {
            "kind": "demo.fixture",
            "ops": {
                "status": { "class": "read", "params": [], "result": "Text" },
                "overview": { "class": "read", "params": [], "result": "Text" },
                "entries": { "class": "read", "params": [], "result": "List<Row>" }
            },
            "types": { "Row": { "fields": { "title": { "type": "Text" }, "user": { "type": "Text" } } } }
        },
        "runtime": "rhai",
        "entry": "main.rhai",
        "ports": { "screen": { "kind": "ui", "why": "Read the fixture's window.", "group": "window", "scope": {} } },
        "app": { "name": "Tree Fixture", "argv": ["python3", "tree_app.py"], "window": "Tree Fixture*", "language": "en", "theme": "light", "size": { "width": 800, "height": 600 }, "versions": ["tree_app.py"] },
        "locators": {
            "window": { "role": "Window", "name": "Tree Fixture*" },
            "entries": { "role": "Table", "name": "Entries", "within": "window" },
            "status": { "role": "Label", "name": "pressed*", "within": "window" }
        },
        "dialogs": {}
    });
    common::package_with(body, SCRIPT).unwrap_or_else(|r| panic!("{r}"))
}

fn python_has(toolkit: &str) -> bool {
    let probe = match toolkit {
        "gtk3" => "import gi; gi.require_version('Gtk', '3.0'); from gi.repository import Gtk",
        _ => "from PyQt6.QtWidgets import QApplication",
    };
    Command::new("python3").args(["-c", probe]).env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY").output().is_ok_and(|o| o.status.success())
}

/// The median of `runs` measurements of `f`: (D-Bus calls, ms).
fn median(backend: &AtspiBackend, runs: usize, mut f: impl FnMut()) -> (u64, u64) {
    let mut calls = Vec::new();
    let mut ms = Vec::new();
    for _ in 0..runs {
        let before = backend.calls();
        let started = Instant::now();
        f();
        ms.push(started.elapsed().as_millis() as u64);
        calls.push(backend.calls() - before);
    }
    calls.sort();
    ms.sort();
    (calls[runs / 2], ms[runs / 2])
}

#[test]
fn measure_the_fixture_app() {
    if std::env::var_os("WRAP_MEASURE").is_none() {
        return;
    }
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    let fixtures = repo.join("apps/desktop/crates/epilot-tree/tests/fixtures");
    let p = package();
    for toolkit in ["gtk3", "qt"] {
        if !python_has(toolkit) {
            eprintln!("measure {toolkit}: not installed");
            continue;
        }
        let (compositor, socket, root) = compositor();
        let mut root = Client::connect(&socket, root).unwrap();
        let grant = root.mint(SessionId::new("wrap-measure").unwrap(), vec![Capability::Space], None).unwrap();
        let mut agent = Client::connect(&socket, grant.token).unwrap();
        agent.create_space(800, 600).unwrap();
        let host = Arc::new(FixtureSpace { agent: Mutex::new(agent), fixtures: fixtures.clone(), toolkit: toolkit.into(), backend: Mutex::new(None) });
        let port = UiPort::new(&p, host.clone()).unwrap();
        assert_eq!(port.start(Duration::from_secs(30)).unwrap(), Health::Ready);
        let backend = host.backend.lock().unwrap().clone().unwrap();
        let instance = Instance::new(p.clone(), Grants::all(&p), port.ports(Ports::default()), Runner::InProcess).unwrap();
        // Settled, then each measured 5 times (the median).
        std::thread::sleep(Duration::from_secs(2));
        let app = backend.apps().unwrap().into_iter().find(|a| a.windows.iter().any(|w| w.name.starts_with("Tree Fixture"))).unwrap();
        let mut nodes = 0;
        let whole = median(&backend, 5, || nodes = backend.snapshot(&Scope::App(app.node.clone()), 200).unwrap().nodes);
        let mut out = serde_json::Map::new();
        out.insert("nodes".into(), json!(nodes));
        out.insert("whole_read".into(), json!({ "dbus_calls": whole.0, "ms": whole.1 }));
        for op in ["status", "overview", "entries"] {
            let mut answer = Value::Null;
            let cost = median(&backend, 5, || {
                let o = instance.call(op, &json!({}));
                answer = o.outcome.clone().unwrap_or_else(|e| panic!("{toolkit} {op}: {e:?}\n{:#?}", o.trace));
            });
            out.insert(op.into(), json!({ "dbus_calls": cost.0, "ms": cost.1, "answer": answer }));
        }
        eprintln!("measure {toolkit} {}", Value::Object(out));
        port.stop();
        drop(instance);
        drop(compositor);
    }
}
