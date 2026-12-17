//! Live, headless: the sample wrapper (samples/providers/tree-fixture)
//! reads epilot-tree's GTK3 fixture app in an eDE agent space through the
//! AT-SPI backend, in the style of epilot-tree's `tests/space.rs`.
//!
//! A real `exponential-compositor` (`EDE_COMPOSITOR=<its binary>`) on a
//! runtime directory of its own (`EXP_RIG_DIR`, else the temp dir): never
//! the person's display or session bus. Skipped when the compositor,
//! AT-SPI or PyGObject's GTK3 is not there, unless `EDE_ATSPI_REQUIRED=1`.
#![cfg(target_os = "linux")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ede_protocol::{Capability, Client, SessionId, Token};
use eengine_provider::body::UiApp;
use eengine_provider::host::Ports;
use eengine_provider::{load_dir, Grants, Instance, LoadOptions, Runner};
use epilot_tree::{atspi::AtspiBackend, Guard, Scope};
use epilot_wrap::{Health, Launched, SpaceHost, UiPort};
use serde_json::json;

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

fn skip(why: &str) {
    assert!(std::env::var_os("EDE_ATSPI_REQUIRED").is_none_or(|v| v != "1"), "EDE_ATSPI_REQUIRED=1 but {why}");
    eprintln!("skipped: {why}");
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

fn compositor() -> Option<(Compositor, PathBuf, Token)> {
    let Some(binary) = std::env::var_os("EDE_COMPOSITOR") else {
        skip("EDE_COMPOSITOR is unset");
        return None;
    };
    if !Path::new("/usr/libexec/at-spi-bus-launcher").exists() && !Path::new("/usr/lib/at-spi2-core/at-spi-bus-launcher").exists() {
        skip("AT-SPI (at-spi2-core) is not installed");
        return None;
    }
    let gtk3 = Command::new("python3").args(["-c", "import gi; gi.require_version('Gtk', '3.0'); from gi.repository import Gtk"]).env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY").output().is_ok_and(|o| o.status.success());
    if !gtk3 {
        skip("python3 has no GTK3");
        return None;
    }
    let base = std::env::var_os("EXP_RIG_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    // Short: the space's bus sockets live below it (107 bytes at most).
    let own = base.join(format!("ew-{}", nanos % 1_000_000));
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
        .env("RUST_LOG", "warn")
        .env("EDE_SPACE_GUARD_SOCKET", "")
        .spawn()
        .unwrap();
    eprintln!("compositor pid {} in {}", child.id(), own.display());
    let compositor = Compositor { child, own: own.clone() };
    let (socket, token) = until("the compositor never opened its socket", Duration::from_secs(15), || {
        let dir = own.join("exponential-desktop");
        let socket = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "sock"))?;
        let token = Token::new(std::fs::read_to_string(socket.with_extension("token")).ok()?.trim()).ok()?;
        Client::connect(&socket, token.clone()).ok()?;
        Some((socket, token))
    });
    Some((compositor, socket, token))
}

/// eDE as the wrapper's space host: the app is launched into the agent's
/// space with the pinned environment; its tree is that space's bus.
struct EdeSpace {
    agent: Mutex<Client>,
    fixtures: PathBuf,
}

impl SpaceHost for EdeSpace {
    fn launch(&self, app: &UiApp, env: &BTreeMap<String, String>) -> Result<Launched, String> {
        let mut agent = self.agent.lock().unwrap();
        let mut env = env.clone();
        // The space's display, as epilot-tree's test launches it.
        env.insert("GDK_BACKEND".into(), "wayland".into());
        env.insert("GSK_RENDERER".into(), "cairo".into());
        let pid = agent.launch(app.argv.clone(), env, Some(self.fixtures.display().to_string())).map_err(|e| e.to_string())?;
        // The compositor started it; its start time, read at once (the
        // compositor does not hand one over).
        let started = epilot_wrap::process_start(pid);
        let access = until("the space's bus never came up", Duration::from_secs(15), || agent.space_accessibility().ok());
        let guard = Guard { identities: Vec::new(), pids: Vec::new(), processes: Some(access.processes.iter().map(|p| (p.pid, p.protected)).collect()) };
        let backend = AtspiBackend::connect(&access.bus, guard).map_err(|e| e.to_string())?;
        Ok(Launched { backend: Arc::new(backend), pid: Some(pid), by_window_name: false, stop: Box::new(|| {}), signal: true, started, windows: None })
    }
}

#[test]
fn the_sample_wrapper_reads_the_fixture_app_in_a_space() {
    let Some((compositor, socket, root)) = compositor() else { return };
    let mut root = Client::connect(&socket, root).unwrap();
    let grant = root.mint(SessionId::new("wrap-test").unwrap(), vec![Capability::Space], None).unwrap();
    let mut agent = Client::connect(&socket, grant.token).unwrap();
    agent.create_space(800, 600).unwrap();
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    let p = load_dir(&repo.join("samples/providers/tree-fixture"), LoadOptions { allow_unsigned: true }).unwrap();
    let host = Arc::new(EdeSpace { agent: Mutex::new(agent), fixtures: repo.join("apps/desktop/crates/epilot-tree/tests/fixtures") });
    let port = UiPort::new(&p, host).unwrap();
    assert_eq!(port.start(Duration::from_secs(30)).unwrap(), Health::Ready);
    let instance = Instance::new(p.clone(), Grants::all(&p), port.ports(Ports::default()), Runner::InProcess).unwrap();

    let started = Instant::now();
    let status = instance.call("status", &json!({}));
    eprintln!("status in {:?}: {:?}\n{:#?}", started.elapsed(), status.outcome, status.trace);
    assert_eq!(status.outcome, Ok(json!("pressed 0")));
    assert_eq!(status.labels, ["untrusted:tree-fixture"]);
    let started = Instant::now();
    let entries = instance.call("entries", &json!({}));
    eprintln!("entries in {:?}: {:?}", started.elapsed(), entries.outcome);
    assert_eq!(entries.outcome, Ok(json!([{ "title": "Mail", "user": "me" }, { "title": "Bank", "user": "you" }])));
    assert_eq!(port.health(), Health::Ready);
    port.stop();
    drop(compositor);
}

/// The real tree of the fixture app, written to `EPILOT_WRAP_RECORD` (a
/// file) when set: what the sample's recorded tests are shaped after.
#[test]
fn record_the_fixture_apps_tree() {
    let Some(out) = std::env::var_os("EPILOT_WRAP_RECORD") else { return };
    let Some((_compositor, socket, root)) = compositor() else { return };
    let mut root = Client::connect(&socket, root).unwrap();
    let grant = root.mint(SessionId::new("wrap-record").unwrap(), vec![Capability::Space], None).unwrap();
    let mut agent = Client::connect(&socket, grant.token).unwrap();
    agent.create_space(800, 600).unwrap();
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    let p = load_dir(&repo.join("samples/providers/tree-fixture"), LoadOptions { allow_unsigned: true }).unwrap();
    let host = EdeSpace { agent: Mutex::new(agent), fixtures: repo.join("apps/desktop/crates/epilot-tree/tests/fixtures") };
    let launched = host.launch(&p.spec.ui.as_ref().unwrap().app, &epilot_wrap::launch_env(&p.spec.ui.as_ref().unwrap().app)).unwrap();
    let app = until("the app never showed its tree", Duration::from_secs(30), || launched.backend.apps().ok()?.into_iter().find(|a| a.pid == launched.pid && !a.windows.is_empty()));
    let snapshot = launched.backend.snapshot(&Scope::App(app.node.clone()), 32).unwrap();
    std::fs::write(Path::new(&out), snapshot.to_json()).unwrap();
}
