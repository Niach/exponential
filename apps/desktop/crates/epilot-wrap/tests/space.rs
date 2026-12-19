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
    compositor_with("").map(|(c, socket, token, _)| (c, socket, token))
}

/// A compositor with `extra` in its config; its `XDG_DATA_HOME` (the
/// wrapper profiles' root) is its own directory's `data`, returned.
fn compositor_with(extra: &str) -> Option<(Compositor, PathBuf, Token, PathBuf)> {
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
    std::fs::write(own.join("compositor.toml"), format!("background = \"#102030\"\n{extra}")).unwrap();
    let data = own.join("data");
    std::fs::create_dir_all(own.join("home")).unwrap();
    let mut cmd = Command::new(binary);
    // #494 review 7: nothing of the person's session or home reaches it (or
    // the apps it launches): no eDE variable this test did not set, no
    // socket of a live desktop, its own HOME.
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(|n| n.starts_with("EDE_")) {
            cmd.env_remove(&name);
        }
    }
    let child = cmd
        .args(["--headless", "800x600", "--no-xwayland", "--config"])
        .arg(own.join("compositor.toml"))
        .env("HOME", own.join("home"))
        .env_remove("EXPONENTIAL_DESKTOP_SOCKET")
        .env_remove("AT_SPI_BUS_ADDRESS")
        .env("XDG_RUNTIME_DIR", &own)
        .env("XDG_CACHE_HOME", own.join("cache"))
        // Never the person's ~/.local/share: the profiles land here.
        .env("XDG_DATA_HOME", &data)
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
    Some((compositor, socket, token, data))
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
        Ok(Launched { backend: Arc::new(backend), pid: Some(pid), by_window_name: false, stop: Box::new(|| {}), signal: true, started, windows: None, managed: None })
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

/// A consent for exactly the sample's launch line (a test's stand-in: the
/// real consent sheet is #VAPP-354).
struct ThisLaunchOnly(Vec<String>);

impl epilot_wrap::ede::LaunchConsent for ThisLaunchOnly {
    fn allowed(&self, _: &str, _: &str, argv: &[String]) -> Result<(), String> {
        if argv == self.0.as_slice() { Ok(()) } else { Err(format!("not allowed: {argv:?}")) }
    }
}

/// The sample package with its `argv[0]` found on `PATH` as an absolute
/// path: a real host pins a file, never a name (app-wrappers.md 17.1).
fn tree_fixture(repo: &Path) -> eengine_provider::Provider {
    let mut p = load_dir(&repo.join("samples/providers/tree-fixture"), LoadOptions { allow_unsigned: true }).unwrap();
    let app = &mut p.spec.ui.as_mut().unwrap().app;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let program = std::env::split_paths(&path).map(|dir| dir.join(&app.argv[0])).find(|file| file.is_file()).unwrap_or_else(|| panic!("{} is not on PATH", app.argv[0]));
    app.argv[0] = program.to_string_lossy().into_owned();
    p
}

/// App-wrappers.md 17.4: the sample wrapper answers a call through the
/// REAL host (`epilot_wrap::ede`) in a headless compositor: a service
/// space (refused with `[spaces] wrappers = 0`), its profile under the
/// `XDG_DATA_HOME` this test set, the start time from the compositor, a
/// graceful stop through the compositor's pidfd, the idle stop and a
/// relaunch, and the uninstall.
#[test]
fn the_sample_wrapper_answers_through_the_real_host() {
    use epilot_wrap::ede::{uninstall, EdeOptions, EdeSpaceHost, NoConsentScreen, SocketControl};
    use epilot_wrap::Stopped;
    use sha2::Digest;
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    let fixtures = repo.join("apps/desktop/crates/epilot-tree/tests/fixtures");
    let p = tree_fixture(&repo);
    let argv = p.spec.ui.as_ref().unwrap().app.argv.clone();
    assert_eq!(p.spec.ui.as_ref().unwrap().app.memory_max, 1024 * 1024 * 1024, "the default memory_max_mb");
    let key = "wrapper:tree-fixture@test/0";
    let options = EdeOptions { idle: Duration::from_secs(4), grant_life: Duration::from_secs(30) };

    // `[spaces] wrappers = 0` (the default): no service space, nothing launched.
    {
        let Some((compositor, socket, root, data)) = compositor_with("") else { return };
        let control = Arc::new(SocketControl { socket, token: root });
        let host = Arc::new(EdeSpaceHost::new(control, Arc::new(ThisLaunchOnly(argv.clone())), key, "Tree fixture", options.clone()).with_cwd(fixtures.display().to_string()));
        let port = UiPort::new(&p, host.clone()).unwrap();
        host.attach(&port);
        let refused = port.start(Duration::from_secs(10)).unwrap_err();
        assert!(format!("{refused:?}").contains("wrappers = 0"), "{refused:?}");
        assert!(host.launched().is_none());
        assert!(!data.join("exponential-desktop/wrapper-homes").exists());
        drop(compositor);
    }

    let Some((compositor, socket, root, data)) = compositor_with("[spaces]\nwrappers = 1\n") else { return };
    let profile: String = sha2::Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let profile = data.join("exponential-desktop/wrapper-homes").join(profile);
    let control = Arc::new(SocketControl { socket: socket.clone(), token: root.clone() });

    // Without consent (what exists today): refused before anything starts.
    {
        let host = Arc::new(EdeSpaceHost::new(control.clone(), Arc::new(NoConsentScreen), key, "Tree fixture", options.clone()));
        let port = UiPort::new(&p, host.clone()).unwrap();
        let refused = port.start(Duration::from_secs(10)).unwrap_err();
        assert!(format!("{refused:?}").contains("VAPP-354"), "{refused:?}");
        assert!(host.space().is_none() && !profile.exists());
    }

    let host = Arc::new(EdeSpaceHost::new(control.clone(), Arc::new(ThisLaunchOnly(argv.clone())), key, "Tree fixture", options.clone()).with_cwd(fixtures.display().to_string()));
    let port = UiPort::new(&p, host.clone()).unwrap();
    host.attach(&port);
    assert_eq!(port.start(Duration::from_secs(30)).unwrap(), Health::Ready);
    let instance = Instance::new(p.clone(), Grants::all(&p), port.ports(Ports::default()), Runner::InProcess).unwrap();
    let status = instance.call("status", &json!({}));
    eprintln!("status: {:?}\n{:#?}", status.outcome, status.trace);
    assert_eq!(status.outcome, Ok(json!("pressed 0")));
    assert_eq!(status.labels, ["untrusted:tree-fixture"]);
    // The service space, under the label, and the profile where this test's XDG_DATA_HOME says.
    let space = host.space().expect("a live space");
    let mut list = Client::connect(&socket, root.clone()).unwrap();
    let listed = list.spaces().unwrap();
    let mine = listed.iter().find(|s| s.id == space).unwrap();
    assert_eq!(mine.service.as_ref().map(|o| (o.key.as_str(), o.label.as_str())), Some((key, "Tree fixture")));
    assert_eq!(mine.session_id, *host.session());
    assert!(profile.join("config").is_dir(), "{}", profile.display());
    // The start time is the compositor's, read at the spawn: the same as /proc's now.
    let (pid, started) = host.launched().unwrap();
    assert!(started.is_some());
    assert_eq!(started, epilot_wrap::process_start(pid));
    let report = port.report();
    eprintln!("report: {report:?}");
    assert_eq!((report.memory_stop, report.memory_max), (None, 1024 * 1024 * 1024));

    // Idle: the runtime stops the app (gracefully, through the compositor) and closes the space.
    until("the idle stop never came", Duration::from_secs(20), || host.space().is_none().then_some(()));
    assert_eq!(port.health(), Health::Starting, "an idle stop is no stop of the instance");
    until("the idle-stopped app lived on", Duration::from_secs(10), || (!Path::new(&format!("/proc/{pid}")).exists() || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.contains(") Z"))).then_some(()));
    assert!(profile.join("config").is_dir(), "the profile outlived its space");
    // The next call launches it again, in a new space with the same profile.
    let entries = instance.call("entries", &json!({}));
    assert_eq!(entries.outcome, Ok(json!([{ "title": "Mail", "user": "me" }, { "title": "Bank", "user": "you" }])));
    assert!(host.space().is_some_and(|s| s != space));

    // The uninstall: the app ends gracefully, the space closes, the profile goes.
    let how = uninstall(&port, control.as_ref(), key).unwrap();
    assert!(matches!(how, Stopped::Graceful { .. }), "{how:?}");
    assert!(!profile.exists(), "the uninstall left the profile");
    assert!(host.space().is_none());
    drop(compositor);
}

/// A control plane whose mints can be cut: the runtime that held it is
/// gone (it renews nothing, stops nothing, closes nothing).
struct Cuttable {
    inner: epilot_wrap::ede::SocketControl,
    cut: std::sync::atomic::AtomicBool,
}

impl epilot_wrap::ede::Control for Cuttable {
    fn mint_service_grant(&self, session: &SessionId, service: &ede_protocol::ServiceGrant, expires_at: i64) -> Result<Token, String> {
        if self.cut.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("this runtime is gone".into());
        }
        self.inner.mint_service_grant(session, service, expires_at)
    }
    fn connect(&self, token: &Token) -> Result<Client, String> {
        self.inner.connect(token)
    }
    fn delete_service_profile(&self, key: &str) -> Result<(), String> {
        self.inner.delete_service_profile(key)
    }
}

/// App-wrappers.md 17.3, the restart rule: the runtime dies mid-use (its
/// app runs on in the service space); a new runtime does not adopt the
/// app and does not close the space the hard way: it stops the app
/// gracefully through the compositor, launches it again in the same
/// space, and the profile is as it was.
#[test]
fn a_restarted_runtime_stops_the_old_app_gracefully_and_comes_back_on_the_same_profile() {
    use epilot_wrap::ede::{uninstall, EdeOptions, EdeSpaceHost, SocketControl};
    use sha2::Digest;
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    let fixtures = repo.join("apps/desktop/crates/epilot-tree/tests/fixtures");
    let p = tree_fixture(&repo);
    let argv = p.spec.ui.as_ref().unwrap().app.argv.clone();
    let key = "wrapper:tree-fixture@test/1";
    let options = EdeOptions { idle: Duration::from_secs(120), grant_life: Duration::from_secs(60) };
    let Some((compositor, socket, root, data)) = compositor_with("[spaces]\nwrappers = 1\n") else { return };
    let profile: String = sha2::Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let profile = data.join("exponential-desktop/wrapper-homes").join(profile);

    let first = Arc::new(Cuttable { inner: SocketControl { socket: socket.clone(), token: root.clone() }, cut: Default::default() });
    let host = Arc::new(EdeSpaceHost::new(first.clone(), Arc::new(ThisLaunchOnly(argv.clone())), key, "Tree fixture", options.clone()).with_cwd(fixtures.display().to_string()));
    let port = UiPort::new(&p, host.clone()).unwrap();
    host.attach(&port);
    assert_eq!(port.start(Duration::from_secs(30)).unwrap(), Health::Ready);
    let instance = Instance::new(p.clone(), Grants::all(&p), port.ports(Ports::default()), Runner::InProcess).unwrap();
    assert_eq!(instance.call("status", &json!({})).outcome, Ok(json!("pressed 0")));
    assert!(host.restarted().is_none());
    std::fs::write(profile.join("config/kept"), "signed in").unwrap();
    let (old_pid, _) = host.launched().unwrap();
    let space = host.space().unwrap();

    // The runtime dies: nothing of it renews, stops or closes anything.
    first.cut.store(true, std::sync::atomic::Ordering::SeqCst);
    std::mem::forget(instance);
    std::mem::forget(port);
    std::mem::forget(host);

    // A new runtime for the same instance.
    let control = Arc::new(SocketControl { socket: socket.clone(), token: root.clone() });
    let host = Arc::new(EdeSpaceHost::new(control.clone(), Arc::new(ThisLaunchOnly(argv.clone())), key, "Tree fixture", options).with_cwd(fixtures.display().to_string()));
    let port = UiPort::new(&p, host.clone()).unwrap();
    host.attach(&port);
    assert_eq!(port.start(Duration::from_secs(90)).unwrap(), Health::Ready);
    assert_eq!(host.restarted(), Some(ede_protocol::StopOutcome::Graceful), "the old app was not stopped gracefully");
    let gone = |pid: u32| !Path::new(&format!("/proc/{pid}")).exists() || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.contains(") Z"));
    assert!(gone(old_pid), "the old app runs on");
    let (pid, _) = host.launched().unwrap();
    assert_ne!(pid, old_pid);
    assert_eq!(host.space(), Some(space), "the same space, never closed the hard way");
    let instance = Instance::new(p.clone(), Grants::all(&p), port.ports(Ports::default()), Runner::InProcess).unwrap();
    assert_eq!(instance.call("status", &json!({})).outcome, Ok(json!("pressed 0")));
    assert_eq!(std::fs::read_to_string(profile.join("config/kept")).unwrap(), "signed in", "the profile was not kept");
    let how = uninstall(&port, control.as_ref(), key).unwrap();
    assert!(matches!(how, epilot_wrap::Stopped::Graceful { .. }), "{how:?}");
    assert!(!profile.exists());
    drop(compositor);
}
