//! ARC's real windows on Windows (#ARC-44): the tray app and the
//! `exponential` built with it, a scripted phone that scans the code in the
//! window, and pictures of what a person sees on the way. The buttons are
//! pressed with the mouse. `.github/workflows/smoke-arc-windows.yml` runs it:
//!
//! `arc_windows <arc-tray.exe> <exponential.exe> <window-windows.ps1> <empty
//! dir for the data> <dir for the pictures>`
//!
//! The server is the stand-in of `tests/rig`. The app starts this program as
//! its runner (`ARC_TRAY_RUNNER`): it starts the real one, hands every line
//! through both ways, and so knows what the app was told to show.

use std::io::{BufRead as _, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use api::accounts::AuthStore;
use arc_proto::sealed::Command as Say;
use phone::Phone;
use serde_json::{json, Value};

#[path = "../tests/phone/mod.rs"]
mod phone;
#[path = "../tests/rig/mod.rs"]
mod rig;

const REAL: &str = "ARC_WINDOWS_REAL";
/// Where the box "Also sign out of Exponential" is, from the window's top.
const TICK: u32 = 387;
const PORT: &str = "ARC_WINDOWS_PORT";
const EMAIL: &str = "anna@example.test";

/// Between the app and the real runner: what is said goes to the driver too,
/// and what the driver says goes to the runner like a press.
fn between(real: String, args: Vec<String>) {
    let mut runner = Command::new(real).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("the runner");
    let port: u16 = std::env::var(PORT).unwrap().parse().unwrap();
    let mut driver = TcpStream::connect(("127.0.0.1", port)).expect("the driver");
    let stdin = Arc::new(Mutex::new(runner.stdin.take()));
    let into = |from: Box<dyn std::io::Read + Send>, ends: bool| {
        let stdin = stdin.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(from).lines().map_while(Result::ok) {
                if let Some(stdin) = stdin.lock().unwrap().as_mut() {
                    let _ = writeln!(stdin, "{line}").and_then(|()| stdin.flush());
                }
            }
            if ends {
                stdin.lock().unwrap().take();
            }
        });
    };
    into(Box::new(std::io::stdin()), true);
    into(Box::new(driver.try_clone().unwrap()), false);
    for line in BufReader::new(runner.stdout.take().unwrap()).lines().map_while(Result::ok) {
        let mut app = std::io::stdout().lock();
        let _ = writeln!(app, "{line}").and_then(|()| app.flush());
        let _ = writeln!(driver, "{line}");
    }
    std::process::exit(runner.wait().ok().and_then(|status| status.code()).unwrap_or(1));
}

fn until<T>(what: &str, within: u64, mut look: impl FnMut() -> Option<T>) -> Result<T, String> {
    let start = Instant::now();
    loop {
        if let Some(seen) = look() {
            return Ok(seen);
        }
        if start.elapsed() > Duration::from_secs(within) {
            return Err(format!("{what}: not within {within} s"));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

struct App {
    child: Child,
    exe: PathBuf,
    script: PathBuf,
    data: PathBuf,
    pictures: PathBuf,
    env: Vec<(&'static str, String)>,
    state: Arc<Mutex<Value>>,
    runner: Arc<Mutex<Option<TcpStream>>>,
    /// The relay, once [`without_the_relay`] started it again.
    relay: Option<Child>,
    /// Presses the mouse didn't get through.
    missed: Vec<String>,
}

impl App {
    fn start(exe: &str, real: &str, script: &str, data: &str, pictures: &str, server: &str) -> App {
        let (exe, data, pictures) = (PathBuf::from(exe), PathBuf::from(data), PathBuf::from(pictures));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&pictures).unwrap();
        std::fs::write(data.join("settings.json"), "{\"cliAutoUpdate\": false}\n").unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let env = vec![
            ("EXP_DATA_DIR", data.display().to_string()),
            ("EXP_INSTANCE", server.to_string()),
            ("EXP_RUN_SCOPE", "off".into()),
            ("EXP_DIAGNOSTICS", "0".into()),
            ("RUST_LOG", "info".into()),
            ("ARC_TRAY_RUNNER", std::env::current_exe().unwrap().display().to_string()),
            (REAL, real.into()),
            (PORT, listener.local_addr().unwrap().port().to_string()),
        ];
        let (state, runner) = (Arc::new(Mutex::new(Value::Null)), Arc::new(Mutex::new(None)));
        let (told, speaks) = (state.clone(), runner.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let (told, speaks) = (told.clone(), speaks.clone());
                std::thread::spawn(move || {
                    let to = stream.try_clone().unwrap();
                    for line in BufReader::new(stream).lines().map_while(Result::ok) {
                        let Ok(line) = serde_json::from_str::<Value>(&line) else { continue };
                        if line["already"] == true {
                            println!("a second start: the first app comes to the front");
                        } else if line.get("tray").is_some() {
                            // The one that runs, not a second start's.
                            *speaks.lock().unwrap() = to.try_clone().ok();
                            *told.lock().unwrap() = line;
                        }
                    }
                });
            }
        });
        let child = launch(&exe, &data, &env);
        App { child, exe, script: script.into(), data, pictures, env, state, runner, relay: None, missed: Vec::new() }
    }

    fn state(&self) -> Value {
        self.state.lock().unwrap().clone()
    }

    fn screen(&self) -> String {
        self.state()["setup"]["screen"].as_str().unwrap_or("none").to_string()
    }

    fn window(&self, what: &[&str]) -> Result<String, String> {
        let mut command = Command::new("pwsh");
        command.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]).arg(&self.script).args(what);
        // No console: it would take the place in front.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        let done = command.output().map_err(|err| format!("pwsh: {err}"))?;
        let said = String::from_utf8_lossy(&done.stdout).trim().to_string();
        match done.status.success() {
            true => Ok(said),
            false => Err(format!("{} {said} {}", what.join(" "), String::from_utf8_lossy(&done.stderr).trim())),
        }
    }

    fn pid(&self) -> String {
        self.child.id().to_string()
    }

    /// A picture of the window, once it had time to paint.
    fn picture(&self, name: &str, kind: &str) -> Result<(), String> {
        std::thread::sleep(Duration::from_secs(3));
        let file = self.pictures.join(format!("{name}.png")).display().to_string();
        println!("windows: {}", self.window(&["list", "-ProcessId", &self.pid()])?.replace("\r\n", "\n  "));
        let said = self.window(&["shot", "-ProcessId", &self.pid(), "-Kind", kind, "-Out", &file])?;
        println!("picture {name}: {}", said.replace("\r\n", "; "));
        match said.lines().next().is_none_or(|first| first.ends_with(", 1 colours")) {
            true => Err(format!("{name}: a picture is empty: {said}")),
            false => Ok(()),
        }
    }

    fn whole_screen(&self, name: &str) {
        let file = self.pictures.join(format!("{name}.png")).display().to_string();
        println!("picture {name}: {:?}", self.window(&["shot", "-Out", &file]));
    }

    fn click(&self, kind: &str, x: u32, y: u32) -> Result<(), String> {
        println!("mouse: {}", self.window(&["click", "-ProcessId", &self.pid(), "-Kind", kind, "-X", &x.to_string(), "-Y", &y.to_string()])?);
        Ok(())
    }

    /// Presses the button at `x`, `y` with the mouse until `done` says so. A
    /// button that wasn't hit is pressed for the runner directly, and said.
    fn press(&mut self, what: &str, kind: &str, (x, y): (u32, u32), direct: Value, done: impl Fn(&Value) -> bool) -> Result<(), String> {
        let clicked = self.click(kind, x, y).and_then(|()| until(what, 15, || done(&self.state()).then_some(())));
        let Err(err) = clicked else { return Ok(println!("{what}: pressed with the mouse")) };
        println!("{what}: NOT with the mouse ({err}); pressed directly");
        self.whole_screen(&format!("missed-{}", self.missed.len() + 1));
        self.missed.push(what.to_string());
        if let Some(runner) = self.runner.lock().unwrap().as_mut() {
            writeln!(runner, "{direct}").map_err(|err| err.to_string())?;
        }
        until(what, 30, || done(&self.state()).then_some(()))
    }

    fn email(&self) -> Option<String> {
        AuthStore::load(self.data.clone()).signed_in_accounts().into_iter().next().map(|account| account.email)
    }

    /// The popup, as a press on the icon opens it; else as a second start of
    /// the app does.
    fn open_popup(&mut self) -> Result<(), String> {
        match self.window(&["icon"]) {
            Ok(said) => println!("icon: {said}"),
            Err(err) => println!("icon: {err}"),
        }
        if until("the popup from the icon", 8, || self.popup()).is_ok() {
            println!("the popup opened from the icon");
            return Ok(());
        }
        self.whole_screen("icon-missed");
        self.missed.push("the icon in the taskbar".into());
        let mut second = launch(&self.exe, &self.data, &self.env);
        let opened = until("the popup from a second start", 30, || self.popup());
        let ended = until("the second app ends", 15, || second.try_wait().ok().flatten());
        println!("the popup opened by a second start: {opened:?}; that one ended: {ended:?}");
        opened
    }

    fn popup(&self) -> Option<()> {
        let list = self.window(&["list", "-ProcessId", &self.pid()]).ok()?;
        list.contains("\"kind\":\"popup\"").then_some(())
    }

    fn height(&self, page: &str) -> u32 {
        self.state()["height"][page].as_f64().unwrap_or(480.0) as u32
    }
}

fn launch(exe: &Path, data: &Path, env: &[(&'static str, String)]) -> Child {
    let log = std::fs::File::options().create(true).append(true).open(data.join("tray.log")).unwrap();
    Command::new(exe).envs(env.iter().cloned()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(log).spawn().expect("the tray app")
}

/// The rows of who is connected, as `title/button`.
fn rows(connected: &Value) -> Vec<String> {
    let rows = connected.as_array().map(Vec::as_slice).unwrap_or_default();
    rows.iter().map(|row| format!("{}/{}", row["title"].as_str().unwrap_or_default(), row["button"].as_str().unwrap_or_default())).collect()
}

fn check(what: &str, holds: bool) -> Result<(), String> {
    println!("{}: {what}", if holds { "ok" } else { "FAILED" });
    holds.then_some(()).ok_or_else(|| what.to_string())
}

/// #ARC-116: without the relay the window says so; once it is back, the code
/// comes without a press.
fn without_the_relay(app: &mut App) -> Result<(), String> {
    let missing = |name: &str| format!("{name} names the relay to start");
    let program = std::env::var("RELAY_PROGRAM").map_err(|_| missing("RELAY_PROGRAM"))?;
    let config = std::env::var("RELAY_CONFIG").map_err(|_| missing("RELAY_CONFIG"))?;
    let says = |app: &App| app.state()["setup"]["data"]["title"].as_str().unwrap_or_default().to_string();
    until("the words that it is offline", 60, || (says(app) == "Can’t reach ARC’s service").then_some(()))?;
    app.picture("0-setup-offline", "setup")?;
    // Longer than one try: the words stay while it tries again.
    let from = Instant::now();
    while from.elapsed() < Duration::from_secs(20) {
        if says(app) != "Can’t reach ARC’s service" {
            return Err(format!("offline, the window went to `{}`", app.screen()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    app.relay = Some(Command::new(program).args(["--dev", "--config-path", &config]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|err| format!("the relay: {err}"))?);
    let from = Instant::now();
    until("the code, without a press", 60, || app.state()["setup"]["data"]["link"].is_string().then_some(()))?;
    println!("the relay is back: the code came by itself after {:.1?}", from.elapsed());
    Ok(())
}

async fn run(app: &mut App, server: &rig::Shared, session: &str) -> Result<(), String> {
    let mut seed = [0u8; 2];
    getrandom::fill(&mut seed).unwrap();
    let mut phone = Phone::new(seed[0], seed[1], rig::net(), &[EMAIL, session]).await;
    let other = Phone::new(seed[0].wrapping_add(1), seed[1], rig::net(), &[]).await;

    without_the_relay(app)?;

    // Before the scan.
    let link = until("the code to scan", 60, || app.state()["setup"]["data"]["link"].as_str().map(str::to_string))?;
    app.picture("1-setup-before-the-scan", "setup")?;
    app.whole_screen("1-whole-screen");

    // The phone scans.
    let computer = phone.pair(&link, &other).await;
    let ports: Vec<SocketAddr> = until("the service's ports", 90, || rig::service_at(&app.data))?;
    for addr in ports {
        phone.meet(computer, addr);
        other.meet(computer, addr);
    }
    let (state, _, code) = phone.asks(computer).await;
    check("the phone is asked to confirm", state == "confirm" && code.is_some())?;
    until("Confirm on your phone", 30, || app.state()["setup"]["data"]["title"].as_str().filter(|title| *title == "Confirm on your phone").map(drop))?;
    app.picture("2-setup-confirm-on-your-phone", "setup")?;
    check("no way to disconnect beside the wait", app.state()["setup"]["data"]["connected"].is_null())?;
    app.press("Manage connected devices", "setup", (200, 456), json!({"do": "manage"}), |state| state["setup"]["screen"] == "devices")?;
    app.picture("2-setup-connected-devices", "setup")?;
    app.press("Back", "setup", (200, 552), json!({"do": "later"}), |state| state["setup"]["data"]["title"] == "Confirm on your phone")?;

    // It approves: this computer is signed in.
    check("the approval", server.lock().unwrap().answer(session, &code.unwrap(), true))?;
    check("the phone hears done", phone.ends().await == "done")?;
    let connected = until("the phones and the account in the window", 60, || {
        let rows = rows(&app.state()["setup"]["data"]["connected"]);
        rows.contains(&"Exponential/Sign out".to_string()).then_some(rows)
    })?;
    check("the rows are Anna's iPhone, A phone with a very long name 32, Exponential", connected == ["Anna's iPhone/Disconnect", "A phone with a very long name 32/Disconnect", "Exponential/Sign out"])?;
    check("the account is kept", app.email().as_deref() == Some(EMAIL))?;
    let _ = until("the sign-in of Claude or ChatGPT", 60, || (app.screen() == "agent").then_some(()));
    println!("the setup window is on `{}`", app.screen());
    app.picture("3-setup-signed-in", "setup")?;
    let backends: Value = serde_json::from_slice(&std::fs::read(app.data.join("backends.json")).unwrap()).unwrap();
    let cwd = backends["backends"].as_array().into_iter().flatten().find(|entry| entry["kind"] == "arc").map(|entry| entry["config"]["cwd"].clone());
    println!("the ARC's sessions work in {}", cwd.unwrap_or_default());

    // "Disconnect" beside the phone asks first; "Cancel" goes back.
    let asks = |state: &Value| state["setup"]["screen"] == "disconnect";
    let id = app.state()["settings"]["connected"][0]["id"].clone();
    let direct = json!({"do": "connected", "what": "phone", "id": id});
    app.press("Disconnect in the setup window", "setup", (305, 410), direct.clone(), asks)?;
    app.picture("4-setup-disconnect-question", "setup")?;
    app.press("Cancel", "setup", (200, 552), json!({"do": "later"}), |state| state["setup"]["screen"] != "disconnect")?;
    check("the phone still reaches the computer", phone.say(computer, Say::AgentLink).await)?;

    // The window's X, then the popup at the icon and its settings.
    println!("X: {}", app.window(&["close", "-ProcessId", &app.pid(), "-Kind", "setup"])?);
    until("the setup window is closed", 30, || app.state()["setup"].is_null().then_some(()))?;
    app.open_popup()?;
    let on = |page: &'static str| move |state: &Value| state["page"] == page;
    check("the popup opens on the home page", on("home")(&app.state()))?;
    let features: Vec<Value> = app.state()["home"]["rows"].as_array().into_iter().flatten().map(|row| json!([row["title"], row["state"]])).collect();
    println!("home shows {}", json!(features));
    app.picture("5-tray-home", "popup")?;
    app.whole_screen("5-whole-screen");
    // The ARC's row is the last one.
    let row = 55 * features.len() as u32 + 27;
    app.press("the ARC's row", "popup", (120, row), json!({"do": "feature", "id": "arc"}), on("arc"))?;
    app.picture("5-tray-arc", "popup")?;
    app.press("back", "popup", (33, 33), json!({"do": "back"}), on("home"))?;
    app.press("Settings", "popup", (304, app.height("home") - 33), json!({"do": "settings"}), on("settings"))?;
    app.picture("6-tray-settings", "popup")?;
    app.whole_screen("6-whole-screen");
    app.press("Disconnect in the settings", "popup", (276, 166), direct, asks)?;
    app.picture("7-question-from-the-settings", "setup")?;

    // "Disconnect and sign out": the phone and the account go.
    let before = server.lock().unwrap().left(session);
    let data = app.state()["setup"]["data"].clone();
    check("signing out isn't ticked", data["button"] == "Disconnect" && data["signOut"] == false && data["account"] == EMAIL)?;
    app.press("Also sign out of Exponential", "setup", (150, TICK), json!({"do": "leave", "value": true}), |state| state["setup"]["data"]["button"] == "Disconnect and sign out")?;
    app.picture("7-question-ticked", "setup")?;
    let from = Instant::now();
    app.press("Disconnect and sign out", "setup", (200, 504), json!({"do": "disconnect"}), |state| state["tray"]["noArc"] == true && state["setup"].is_null())?;
    println!("disconnected in {:?}", from.elapsed());
    check("the phone reaches nothing", !phone.say(computer, Say::AgentLink).await)?;
    until("the account is gone", 30, || app.email().is_none().then_some(()))?;
    let after = server.lock().unwrap().left(session);
    println!("keys and sessions on the server: {before:?} before, {after:?} after");
    check("its keys and its session ended on the server", before.0 > 0 && before.1 == 2 && after == (0, 1))?;
    check("the service goes on", runner_core::host::daemon_pid(&app.data).is_some())?;
    app.open_popup()?;
    app.picture("8-tray-popup-disconnected", "popup")
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Ok(real) = std::env::var(REAL) {
        return between(real, args);
    }
    let [exe, real, script, data, pictures] = args.as_slice() else {
        eprintln!("arc_windows <arc-tray.exe> <exponential.exe> <window-windows.ps1> <data dir> <pictures dir>");
        std::process::exit(2);
    };
    let (address, server) = rig::serve();
    println!("the server is the stand-in");
    let session = server.lock().unwrap().sign_up(EMAIL);
    let mut app = App::start(exe, real, script, data, pictures, &address);
    let result = run(&mut app, &server, &session).await;
    if let Err(err) = &result {
        println!("FAILED: {err}; the setup window is on `{}`", app.screen());
        app.whole_screen("failed");
    }
    if let Ok(Some(status)) = app.child.try_wait() {
        println!("the tray app ended by itself: {status}");
    }
    // The app goes, then the service it started.
    let _ = app.child.kill();
    let _ = app.child.wait();
    if let Some(pid) = runner_core::host::daemon_pid(&app.data) {
        rig::stop(pid);
        println!("the service ended: {:?}", until("the service", 100, || runner_core::host::daemon_pid(&app.data).is_none().then_some(())));
    }
    if let Some(relay) = &mut app.relay {
        println!("the relay ended: {:?}", relay.kill().and_then(|()| relay.wait()));
    }
    let left_over = rig::left_over(&app.data).is_some();
    println!("not with the mouse: {:?}", app.missed);
    println!("asked for and not there: {:?}", server.lock().unwrap().unknown);
    std::process::exit(i32::from(result.is_err() || left_over));
}
