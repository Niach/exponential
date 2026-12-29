//! ARC as a person gets it on Windows (#ARC-44): the released `ARC-Setup.exe`
//! installs, a phone scans and signs the computer in, the installer of a newer
//! version runs over it, also while an answer runs, and it is removed as
//! "Installed apps" does. `.github/workflows/smoke-arc-installer.yml` runs it,
//! ONLY on a machine nobody uses: it works in the person's own folders.
//!
//! `arc_installed install <older ARC-Setup.exe> <newer ARC-Setup.exe> <older version>
//! <newer version> <window-windows.ps1> <dir for pictures and the report>`
//!
//! `arc_installed voice <ARC-Setup.exe> <version> deaf|hears <window-windows.ps1>
//! <dir>`: whether a computer without Microsoft's Visual C++ runtime hears a
//! question. It takes the runtime's files out of `System32` first, and for
//! `deaf` puts them back at the end: then it has to hear.
//!
//! The server is the stand-in of `tests/rig`, the agent the real `claude` with
//! a stand-in for its API. What the installer starts is never replaced. Only
//! for the scan this program runs the installed `exponential.exe __tray`
//! itself, which the ARC app runs otherwise: so it reads the code to scan.

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use api::accounts::AuthStore;
use arc_proto::sealed::{Command as Say, Event as Told};
use enet_core::{EndpointId, NetConfig, RelayChoice};
use phone::arc::Got;
use phone::Phone;
use serde_json::{json, Value};

#[path = "../tests/phone/mod.rs"]
mod phone;
#[path = "../tests/rig/mod.rs"]
mod rig;

const EMAIL: &str = "anna@example.test";
const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const ENTRY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\ARC";
/// The words of the first answer, and of the one an update meets.
const SHORT: usize = 6;
const LONG: usize = 90;

type Res<T = ()> = Result<T, String>;

/// The step that runs, and when it is a hang.
static STEP: Mutex<Option<(String, Instant)>> = Mutex::new(None);
static REPORT: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn step(name: &str, limit: u64) {
    println!("\n== {name} (at most {limit} s)");
    REPORT.lock().unwrap().push(format!("\n**{name}**"));
    *STEP.lock().unwrap() = Some((name.into(), Instant::now() + Duration::from_secs(limit)));
}

/// A line for the report.
fn say(line: impl Into<String>) {
    let line = line.into();
    println!("{line}");
    REPORT.lock().unwrap().push(format!("- {line}"));
}

fn check(what: &str, holds: bool) -> Res {
    say(format!("{}: {what}", if holds { "ok" } else { "FAILED" }));
    holds.then_some(()).ok_or_else(|| what.to_string())
}

fn report(out: &Path) {
    let _ = std::fs::write(out.join("report.md"), REPORT.lock().unwrap().join("\n"));
}

/// Ends the whole run once a step takes longer than it may.
fn watch(out: PathBuf) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        let late = STEP.lock().unwrap().as_ref().filter(|(_, until)| Instant::now() > *until).map(|(name, _)| name.clone());
        if let Some(name) = late {
            say(format!("HANGS: \"{name}\" is not done within its time limit"));
            // Written first: listing the processes may hang, too.
            report(&out);
            for one in ours() {
                println!("  runs: {one:?}");
            }
            std::process::exit(1);
        }
    });
}

fn until<T>(what: &str, within: u64, mut look: impl FnMut() -> Option<T>) -> Res<T> {
    let start = Instant::now();
    loop {
        if let Some(seen) = look() {
            return Ok(seen);
        }
        if start.elapsed() > Duration::from_secs(within) {
            return Err(format!("{what}: not within {within} s"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn var(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name}")))
}

/// Where the installer puts the programs.
fn installed() -> PathBuf {
    var("LOCALAPPDATA").join(r"Programs\Exponential CLI")
}

fn shortcut() -> PathBuf {
    var("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs\ARC.lnk")
}

/// A value of the registry, as `reg` says it.
fn registry(key: &str, value: &str) -> Option<String> {
    let done = Command::new("reg").args(["query", key, "/v", value]).stderr(Stdio::null()).output().expect("reg");
    let said = String::from_utf8_lossy(&done.stdout).into_owned();
    said.lines().find_map(|line| {
        let (name, rest) = line.trim().split_once("    REG_")?;
        (name == value).then(|| rest.split_once("    ").map_or(String::new(), |(_, data)| data.trim().to_string()))
    })
}

fn there(key: &str) -> bool {
    Command::new("reg").args(["query", key]).stdout(Stdio::null()).stderr(Stdio::null()).status().expect("reg").success()
}

#[derive(Debug, Clone)]
struct Runs {
    pid: u32,
    name: String,
    line: String,
}

/// Every process of ours, the uninstaller's too. Not this program, nor what
/// it downloaded.
fn ours() -> Vec<Runs> {
    let ask = "Get-CimInstance Win32_Process | ForEach-Object { \"$($_.ProcessId)|$($_.Name)|$($_.ExecutablePath)|$($_.CommandLine)\" }";
    let said = Command::new("powershell").args(["-NoProfile", "-Command", ask]).output().expect("the processes");
    let rows = String::from_utf8_lossy(&said.stdout).into_owned();
    let all: Vec<(Runs, String)> = rows
        .lines()
        .filter_map(|line| {
            let mut of = line.splitn(4, '|');
            let (pid, name, path, line) = (of.next()?.trim().parse().ok()?, of.next()?, of.next()?, of.next()?);
            Some((Runs { pid, name: name.into(), line: line.into() }, path.to_lowercase()))
        })
        .collect();
    // An empty list would read as "nothing is left".
    assert!(all.iter().any(|(one, _)| one.pid == std::process::id()), "this process isn't among the {} listed", all.len());
    let dir = installed().to_string_lossy().to_lowercase();
    let mine = |name: &str, path: &str| {
        let name = name.to_lowercase();
        name == "arc.exe" || name.contains("exponential") || name.contains("uninstall arc") || path.starts_with(&dir)
    };
    all.into_iter().filter(|(one, path)| mine(&one.name, path)).map(|(one, _)| one).collect()
}

fn workers(all: &[Runs]) -> usize {
    all.iter().filter(|one| one.line.contains("--backend arc")).count()
}

/// The file a process runs, under the name it has now.
fn image(pid: u32) -> Option<PathBuf> {
    #[cfg(windows)]
    return runner_service::win::image(pid);
    #[cfg(not(windows))]
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

fn version() -> String {
    let done = Command::new(installed().join("exponential.exe")).arg("version").output();
    done.map(|done| String::from_utf8_lossy(&done.stdout).split_whitespace().last().unwrap_or_default().to_string()).unwrap_or_default()
}

/// Files below `dir` and their bytes, per entry of `dir`.
fn sizes(dir: &Path) -> BTreeMap<String, (usize, u64)> {
    fn of(path: &Path) -> (usize, u64) {
        match std::fs::read_dir(path) {
            Ok(entries) => entries.flatten().map(|entry| of(&entry.path())).fold((0, 0), |(n, b), (m, c)| (n + m, b + c)),
            Err(_) => (1, std::fs::metadata(path).map_or(0, |meta| meta.len())),
        }
    }
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| (entry.file_name().to_string_lossy().into_owned(), of(&entry.path()))).collect()
}

struct Rig {
    script: PathBuf,
    out: PathBuf,
    /// For everything that is started: the stand-in instead of the cloud.
    env: Vec<(&'static str, String)>,
}

impl Rig {
    fn picture(&self, name: &str) {
        let file = self.out.join(format!("{name}.png"));
        let shot = Command::new("pwsh")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&self.script)
            .args(["shot", "-Out"])
            .arg(file)
            .output();
        println!("picture {name}: {}", shot.is_ok_and(|shot| shot.status.success()));
    }

    /// Opens the setup as a double click does, until it ends by itself.
    fn install(&self, setup: &Path, version_of: &str) -> Res {
        let from = Instant::now();
        let mut run = Command::new(setup).envs(self.env.iter().cloned()).spawn().map_err(|err| format!("the setup: {err}"))?;
        let status = until("the installer ends by itself", 120, || run.try_wait().ok().flatten())?;
        say(format!("the installer of {version_of} ended by itself after {:.1?} ({status})", from.elapsed()));
        check("it says it went well", status.success())
    }

    /// The app, as the system starts it at sign-in.
    fn sign_in(&self) -> Res {
        let line = registry(RUN, "ARC").ok_or("no start at sign-in")?;
        let exe = line.split('"').nth(1).ok_or("the start at sign-in names no program")?.to_string();
        let mut app = Command::new(&exe).arg("--hidden").envs(self.env.iter().cloned()).stdin(Stdio::null()).spawn().map_err(|err| format!("{exe}: {err}"))?;
        std::thread::spawn(move || app.wait());
        until("the app and its half of the runner", 60, app_runs)
    }

    fn uninstall(&self) -> Res<Duration> {
        let quiet = registry(ENTRY, "QuietUninstallString").ok_or("no QuietUninstallString")?;
        println!("it is removed with {quiet}");
        let exe = quiet.split('"').nth(1).ok_or("it names no program")?;
        check("it asks nothing (/S)", quiet.trim_end().ends_with(" /S"))?;
        let from = Instant::now();
        let mut run = Command::new(exe).arg("/S").envs(self.env.iter().cloned()).spawn().map_err(|err| format!("the uninstaller: {err}"))?;
        until("the uninstaller's first half", 30, || run.try_wait().ok().flatten())?;
        // It copies itself and goes on as another program ("Un_A.exe"): the
        // entry under "Installed apps" goes after the service has stopped.
        let gone = until("removing ARC", 180, || (!there(ENTRY)).then(|| from.elapsed()));
        if let Err(err) = &gone {
            for one in ours() {
                println!("  still runs: {one:?}");
            }
            return Err(err.clone());
        }
        let folder = until("the program folder goes", 20, || (!installed().exists()).then(|| from.elapsed()));
        let took = folder.unwrap_or_else(|_| from.elapsed());
        say(format!("removed: the entry was gone after {:.1?}, the program folder {}", gone.unwrap(), if installed().exists() { "STAYS".into() } else { format!("after {took:.1?}") }));
        Ok(took)
    }
}

fn app_runs() -> Option<()> {
    let all = ours();
    let tray = |one: &Runs| one.name.eq_ignore_ascii_case("exponential.exe") && one.line.contains("__tray");
    (all.iter().any(|one| one.name == "ARC.exe") && all.iter().any(tray)).then_some(())
}

fn is_installed(version_of: &str) -> Res {
    check("ARC.exe, exponential.exe and exponential-service.exe are there", ["ARC.exe", "exponential.exe", "exponential-service.exe"].iter().all(|name| installed().join(name).is_file()))?;
    let runtime: Vec<_> = RUNTIME.iter().filter(|name| installed().join(name).is_file()).collect();
    say(format!("of Microsoft's runtime files beside it: {runtime:?}"));
    check(&format!("the program says {version_of}"), version() == version_of)?;
    check("the start menu entry", shortcut().is_file())?;
    check("the start at sign-in", registry(RUN, "ARC").is_some_and(|line| line.contains("ARC.exe") && line.contains("--hidden")))?;
    check(&format!("the entry under \"Installed apps\", {version_of}"), registry(ENTRY, "DisplayName").as_deref() == Some("ARC") && registry(ENTRY, "DisplayVersion").as_deref() == Some(version_of))?;
    until("the app runs", 60, app_runs)?;
    check("ARC started", true)
}

/// Everything that has to be gone. All of it is said before it fails.
fn is_removed() -> Res {
    // The runner deletes its own program a moment after it ended.
    let _ = until("our processes end", 20, || ours().is_empty().then_some(()));
    let left = ours();
    let rest: Vec<_> = sizes(&installed()).into_keys().collect();
    let found = [
        ("no process of ours is left", left.is_empty(), format!("{left:?}")),
        ("no start at sign-in of the app", registry(RUN, "ARC").is_none(), String::new()),
        ("no start at sign-in of the service", registry(RUN, "ExponentialService").is_none(), String::new()),
        ("no start menu entry", !shortcut().exists(), String::new()),
        ("no entry under \"Installed apps\"", !there(ENTRY), String::new()),
        ("no program folder", !installed().exists(), format!("in it: {rest:?}")),
    ];
    let mut bad = Vec::new();
    for (what, holds, more) in found {
        if check(what, holds).is_err() {
            if !more.is_empty() {
                say(more);
            }
            bad.push(what);
        }
    }
    if registry(APPROVED, "ExponentialService").is_some() {
        say("stays: Windows' own note that the service's start was allowed (StartupApproved)");
    }
    let temp: Vec<_> = sizes(&std::env::temp_dir()).into_iter().filter(|(name, _)| name.contains("exponential.") || name.starts_with("~nsu")).collect();
    say(format!("in the temporary folder: {temp:?}"));
    bad.is_empty().then_some(()).ok_or_else(|| format!("not so: {}", bad.join("; ")))
}

fn what_stays(data: &Path) {
    let all = sizes(data);
    let (files, bytes) = all.values().fold((0, 0), |(n, b), (m, c)| (n + m, b + c));
    say(format!("stays in the data folder: {files} files, {:.1} MB", bytes as f64 / 1e6));
    for (name, (files, bytes)) in all {
        say(format!("  {name}: {files} files, {:.1} KB", bytes as f64 / 1e3));
    }
}

/// The programs the service's processes run: all the installed one, and at
/// most one worker of the ARC's.
fn service(data: &Path) -> Option<(u32, u32)> {
    let host = runner_core::host::daemon_pid(data)?;
    let worker = runner_core::host::live_pid(&data.join("backends/arc/worker.pid"))?;
    Some((host, worker))
}

/// Watches for a second worker while something else happens.
struct Counts {
    most: Arc<AtomicUsize>,
    done: Arc<AtomicBool>,
    looks: std::thread::JoinHandle<usize>,
}

impl Counts {
    fn start() -> Counts {
        let (most, done) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let (seen, over) = (most.clone(), done.clone());
        let looks = std::thread::spawn(move || {
            let mut looks = 0;
            while !over.load(Ordering::SeqCst) {
                seen.fetch_max(workers(&ours()), Ordering::SeqCst);
                looks += 1;
            }
            looks
        });
        Counts { most, done, looks }
    }

    fn end(self) -> Res {
        self.done.store(true, Ordering::SeqCst);
        let looks = self.looks.join().unwrap_or(0);
        let most = self.most.load(Ordering::SeqCst);
        check(&format!("never two workers: at most {most} in {looks} looks"), most == 1)
    }
}

/// The service and its worker run the program that is installed now.
fn runs_the_new_one(data: &Path, before: (u32, u32), within: u64) -> Res {
    let from = Instant::now();
    let new = |pid: u32| image(pid).is_some_and(|file| file == installed().join("exponential.exe"));
    let now = until("the service runs the new version", within, || service(data).filter(|now| now.0 != before.0 && now.1 != before.1 && new(now.0) && new(now.1)));
    if now.is_err() {
        for one in ours() {
            println!("  runs: {one:?} {:?}", image(one.pid));
        }
        println!("  before {before:?}, now {:?}", service(data));
    }
    let _ = now?;
    say(format!("ok: the service and its worker run the new version {:.1?} after the installer ended", from.elapsed()));
    Ok(())
}

/// `exponential.exe __tray` of the installed program, whose lines this reads.
async fn scans(rig: &Rig, data: &Path, server: &rig::Shared, session: &str, phone: &mut Phone, other: &Phone) -> Res<EndpointId> {
    // As the installer closes it.
    let _ = Command::new("taskkill").args(["/F", "/IM", "ARC.exe"]).output();
    until("the app and its half of the runner end", 30, || (!ours().iter().any(|one| one.name == "ARC.exe" || one.line.contains("__tray"))).then_some(()))?;
    let mut tray = Command::new(installed().join("exponential.exe"))
        .arg("__tray")
        .envs(rig.env.iter().cloned())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("__tray: {err}"))?;
    let state = Arc::new(Mutex::new(Value::Null));
    let (told, lines) = (state.clone(), BufReader::new(tray.stdout.take().unwrap()));
    std::thread::spawn(move || {
        for line in lines.lines().map_while(Result::ok) {
            if let Some(state) = serde_json::from_str::<Value>(&line).ok().filter(|line| line.get("tray").is_some()) {
                *told.lock().unwrap() = state;
            }
        }
    });
    let shows = || state.lock().unwrap().clone();
    let link = until("the code to scan", 60, || shows()["setup"]["data"]["link"].as_str().map(str::to_string))?;
    let from = Instant::now();
    let computer = phone.pair(&link, other).await;
    meets(phone, other, computer, data)?;
    check("the phone paired and the service runs", service(data).is_some())?;
    let (state, _, code) = phone.asks(computer).await;
    check("the phone is asked to confirm the sign-in", state == "confirm" && code.is_some())?;
    check("it approves", server.lock().unwrap().answer(session, &code.unwrap(), true))?;
    check("the phone hears done", phone.ends().await == "done")?;
    until("the account is kept", 30, || signed_in(data).then_some(()))?;
    say(format!("signed in {:.1?} after the scan", from.elapsed()));
    let mut press = tray.stdin.take().unwrap();
    let _ = writeln!(press, "{}", json!({"do": "later"}));
    std::thread::sleep(Duration::from_secs(1));
    // It ends with its input, as when the app is closed.
    drop(press);
    until("the runner's half ends", 30, || tray.try_wait().ok().flatten())?;
    Ok(computer)
}

fn signed_in(data: &Path) -> bool {
    AuthStore::load(data.into()).signed_in_accounts().iter().any(|account| account.email == EMAIL)
}

/// The phones find the service where it listens now: the relay isn't used.
fn meets(phone: &Phone, other: &Phone, computer: EndpointId, data: &Path) -> Res {
    for addr in until("the service's ports", 90, || rig::service_at(data))? {
        phone.meet(computer, addr);
        other.meet(computer, addr);
    }
    Ok(())
}

async fn still_paired(phone: &Phone, other: &Phone, computer: EndpointId, data: &Path) -> Res {
    let from = Instant::now();
    loop {
        meets(phone, other, computer, data)?;
        if phone.say(computer, Say::AgentLinkCancel).await {
            break;
        }
        if from.elapsed() > Duration::from_secs(60) {
            return check("the same phone reaches the computer, without a new scan", false);
        }
    }
    check("the same phone reaches the computer, without a new scan", true)?;
    check("the account is still signed in", signed_in(data))
}

/// The agent's API from here on, whose first answer has `words` words.
fn answers(words: usize) -> rig::SlowAnswers {
    let api = rig::slow_answers(words, Duration::from_millis(500), None);
    let dir = var("USERPROFILE").join(".claude");
    std::fs::create_dir_all(&dir).unwrap();
    let env = json!({"ANTHROPIC_BASE_URL": api.base, "ANTHROPIC_AUTH_TOKEN": "made-up", "DISABLE_AUTOUPDATER": "1", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"});
    std::fs::write(dir.join("settings.json"), json!({"env": env}).to_string()).unwrap();
    api
}

/// What an earlier answer drew: the person asks by tapping it. The worker
/// reads it when it starts.
async fn shows_a_button(phone: &Phone, other: &Phone, computer: EndpointId, data: &Path) -> Res {
    let button = json!({"id": "merge", "component": "Button", "props": {"label": "Merge"}, "on": {"press": {"event": {"name": "merge", "context": {"pr": 31}}}}});
    let surface = json!({"version": "1.0", "root": {"id": "root", "component": "Stack", "children": [button]}, "data": {}});
    let dir = data.join("arc").join(hex::encode(computer.as_bytes()));
    std::fs::write(dir.join("surface.json"), surface.to_string()).map_err(|err| format!("the surface: {err}"))?;
    let (_, old) = service(data).ok_or("no service")?;
    rig::kill(old);
    until("a new worker", 60, || service(data).filter(|now| now.1 != old))?;
    std::thread::sleep(Duration::from_secs(2));
    meets(phone, other, computer, data)
}

/// The reply's words, once it is there.
async fn replies(phone: &mut Phone, arc: &mut phone::arc::Arc, within: u64) -> Res<usize> {
    let until = Instant::now() + Duration::from_secs(within);
    while let Some(got) = phone.got(arc, until).await {
        match got {
            Got::Said(Told::Reply { text, .. }) => return Ok(text.split_whitespace().count()),
            Got::Said(Told::Notify { text, .. }) => println!("the ARC is told: {text}"),
            Got::Gone => return Err("the connection closed before the answer".into()),
            _ => {}
        }
    }
    Err(format!("no answer within {within} s"))
}

struct Given {
    older: PathBuf,
    newer: PathBuf,
    old: String,
    new: String,
}

async fn run(rig: &Rig, given: &Given, data: &Path, server: &rig::Shared, session: &str) -> Res {
    let mut seed = [0u8; 2];
    getrandom::fill(&mut seed).unwrap();
    let net = || NetConfig { relay: RelayChoice::Disabled, ..NetConfig::default() };
    let mut phone = Phone::new(seed[0], seed[1], net(), &[EMAIL, session]).await;
    let other = Phone::new(seed[0].wrapping_add(1), seed[1], net(), &[]).await;
    let api = answers(SHORT);

    step(&format!("1. Install {} on a clean Windows", given.old), 240);
    check("nothing of ours is there before", !installed().exists() && !there(ENTRY) && !data.exists() && ours().is_empty())?;
    rig.install(&given.older, &given.old)?;
    is_installed(&given.old)?;
    std::thread::sleep(Duration::from_secs(5));
    rig.picture("1-installed");

    step("2. Scan, connect, sign in", 300);
    let computer = scans(rig, data, server, session, &mut phone, &other).await?;
    check("the service starts at sign-in", registry(RUN, "ExponentialService").is_some())?;
    rig.sign_in()?;
    check("the app starts as at sign-in", true)?;
    still_paired(&phone, &other, computer, data).await?;

    step("3. A question and its answer", 240);
    check("the phone picks Claude", phone.say(computer, Say::AgentUse { who: "claude".into(), account: None, model: None }).await)?;
    std::thread::sleep(Duration::from_secs(3));
    shows_a_button(&phone, &other, computer, data).await?;
    let from = Instant::now();
    let mut arc = phone.arc(computer).await;
    phone.taps(&mut arc).await;
    let words = replies(&mut phone, &mut arc, 120).await.inspect_err(|_| println!("the API was asked: {:?}", api.told.lock().unwrap().asked))?;
    check(&format!("the answer came after {:.1?}, {words} of {SHORT} words", from.elapsed()), words == SHORT)?;

    step(&format!("4. Install {} over it while ARC and its service run", given.new), 360);
    let before = service(data).ok_or("the service doesn't run")?;
    let counts = Counts::start();
    rig.install(&given.newer, &given.new)?;
    is_installed(&given.new)?;
    runs_the_new_one(data, before, 150)?;
    // Long enough for a second one to show.
    std::thread::sleep(Duration::from_secs(10));
    counts.end()?;
    still_paired(&phone, &other, computer, data).await?;

    step("5. Remove it as \"Installed apps\" does", 300);
    let first = rig.uninstall()?;
    let removed = is_removed();
    check("the phone reaches nothing", !phone.say(computer, Say::AgentLinkCancel).await)?;
    what_stays(data);
    removed?;

    step(&format!("6. Install {} again after removing it", given.old), 300);
    let api = answers(LONG);
    rig.install(&given.older, &given.old)?;
    is_installed(&given.old)?;
    until("the service starts by itself", 90, || service(data))?;
    still_paired(&phone, &other, computer, data).await?;

    step(&format!("7. Install {} over it while an answer runs", given.new), 420);
    let mut arc = phone.arc(computer).await;
    phone.taps(&mut arc).await;
    let went_out = || api.told.lock().unwrap().slow.values().next().map_or(0, |(words, _)| *words);
    until("the answer runs", 90, || (went_out() >= 6).then_some(()))?;
    let before = service(data).ok_or("the service doesn't run")?;
    let counts = Counts::start();
    rig.install(&given.newer, &given.new)?;
    say(format!("{} of {LONG} words were out when it ended", went_out()));
    check("the answer still ran", went_out() < LONG)?;
    let words = replies(&mut phone, &mut arc, 120).await?;
    check(&format!("the phone gets the whole answer: {words} of {LONG} words"), words == LONG)?;
    is_installed(&given.new)?;
    runs_the_new_one(data, before, 150)?;
    std::thread::sleep(Duration::from_secs(10));
    counts.end()?;
    still_paired(&phone, &other, computer, data).await?;

    step("8. Remove it again", 300);
    let second = rig.uninstall()?;
    is_removed()?;
    check("the phone reaches nothing", !phone.say(computer, Say::AgentLinkCancel).await)?;
    say(format!("removing took {first:.1?} and {second:.1?}"));
    Ok(())
}

// ---- without the Visual C++ runtime ----

const RUNTIME: [&str; 4] = ["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll", "vcomp140.dll"];

fn system32() -> PathBuf {
    var("SystemRoot").join("System32")
}

/// Every folder Windows may look in for a library of the service's.
fn searched() -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    [system32(), var("SystemRoot"), var("SystemRoot").join("System"), installed()].into_iter().chain(std::env::split_paths(&path)).collect()
}

fn runtime_files() -> Vec<PathBuf> {
    searched().iter().flat_map(|dir| RUNTIME.map(|name| dir.join(name))).filter(|file| file.exists()).collect()
}

/// Renamed: some are in use. They belong to Windows, so they are taken first.
fn take_runtime() -> Res {
    for name in RUNTIME {
        let file = system32().join(name);
        if !file.exists() {
            say(format!("{name} wasn't there"));
            continue;
        }
        let path = file.display().to_string();
        let _ = Command::new("takeown").args(["/F", &path]).output();
        let _ = Command::new("icacls").args([&path, "/grant", "*S-1-5-32-544:F"]).output();
        std::fs::rename(&file, file.with_extension("dll.away")).map_err(|err| format!("take {name} away: {err}"))?;
    }
    let left = runtime_files();
    check(&format!("none of the four files is in System32 or another folder Windows looks in {left:?}"), left.is_empty())
}

fn runtime_back() -> Res {
    for name in RUNTIME {
        let file = system32().join(name);
        if file.with_extension("dll.away").exists() {
            std::fs::rename(file.with_extension("dll.away"), &file).map_err(|err| format!("put {name} back: {err}"))?;
        }
    }
    Ok(())
}

/// The libraries the service's processes have loaded: ours for the speech,
/// and the runtime's.
fn loaded() -> Vec<String> {
    let ask = "Get-Process exponential -ErrorAction SilentlyContinue | ForEach-Object { $_.Modules } | ForEach-Object { $_.FileName } | Sort-Object -Unique";
    let said = Command::new("powershell").args(["-NoProfile", "-Command", ask]).output().expect("the libraries");
    let rows = String::from_utf8_lossy(&said.stdout).to_lowercase();
    let wanted = |line: &&str| RUNTIME.iter().any(|name| line.ends_with(name)) || line.contains("crispasr") || line.contains("ggml");
    rows.lines().map(str::trim).filter(wanted).map(str::to_string).collect()
}

/// Said by the voice that comes with the app.
fn sentence() -> Vec<i16> {
    let wav = include_bytes!("../../etalk-engine/assets/builtin-en.wav");
    let at = wav.windows(4).position(|four| four == b"data").unwrap() + 8;
    let sound: Vec<i16> = wav[at..].chunks_exact(2).map(|two| i16::from_le_bytes([two[0], two[1]])).collect();
    let rate = u32::from_le_bytes(wav[24..28].try_into().unwrap()) as usize;
    (0..sound.len() * 16_000 / rate).map(|i| sound[i * rate / 16_000]).collect()
}

/// Asks by voice: what was heard, and what came back.
async fn asks_aloud(phone: &mut Phone, computer: EndpointId, turn: u32) -> (String, Vec<String>) {
    let mut arc = phone.arc(computer).await;
    phone.speaks(&mut arc, turn, &sentence()).await;
    let from = Instant::now();
    let (mut heard, mut told) = (String::new(), Vec::new());
    while let Some(got) = phone.got(&mut arc, from + Duration::from_secs(90)).await {
        match got {
            Got::Said(Told::Transcript { text, .. }) if !text.trim().is_empty() => heard = text,
            Got::Said(Told::Reply { text, .. }) => {
                told.push(format!("{:.1?} an answer: {text:?}", from.elapsed()));
                break;
            }
            Got::Said(Told::Notify { title, text, .. }) => told.push(format!("{:.1?} a notice: {title:?} {text:?}", from.elapsed())),
            Got::Said(Told::Ask { text, .. }) => told.push(format!("{:.1?} a question: {text:?}", from.elapsed())),
            Got::Said(Told::State { s }) => told.push(format!("{:.1?} {s:?}", from.elapsed())),
            Got::Gone => {
                told.push("the connection closed".into());
                break;
            }
            _ => {}
        }
    }
    (heard, told)
}

async fn voice(rig: &Rig, setup: &Path, version_of: &str, deaf: bool, data: &Path, server: &rig::Shared, session: &str) -> Res {
    let mut seed = [0u8; 2];
    getrandom::fill(&mut seed).unwrap();
    let net = || NetConfig { relay: RelayChoice::Disabled, ..NetConfig::default() };
    let mut phone = Phone::new(seed[0], seed[1], net(), &[EMAIL, session]).await;
    let other = Phone::new(seed[0].wrapping_add(1), seed[1], net(), &[]).await;
    let _api = answers(SHORT);

    step("1. Windows without the Visual C++ runtime", 60);
    take_runtime()?;

    step(&format!("2. Install {version_of}, scan, connect"), 420);
    std::fs::create_dir_all(data).unwrap();
    std::fs::write(data.join("settings.json"), "{\"cliAutoUpdate\": false}\n").unwrap();
    rig.install(setup, version_of)?;
    is_installed(version_of)?;
    if deaf {
        check("the installer brought none of the files", runtime_files().is_empty())?;
    }
    let computer = scans(rig, data, server, session, &mut phone, &other).await?;
    check("the phone picks Claude", phone.say(computer, Say::AgentUse { who: "claude".into(), account: None, model: None }).await)?;

    step("3. It loads what hearing needs", 1500);
    let store = data.join("arc").join(hex::encode(computer.as_bytes()));
    println!("the store: {:?}", sizes(&store));
    let from = Instant::now();
    let why = || backend_arc::doctor::deaf(&data.join("arc")).or_else(|| backend_arc::doctor::deaf(&store));
    until("the models are on disk", 1400, || etalk_crispasr::hearing_on_disk(data).then_some(()))?;
    say(format!("the models were there after {:.0?}", from.elapsed()));
    // It loads them now, or says that it can't.
    std::thread::sleep(Duration::from_secs(45));
    say(format!("why it can't hear, as the computer says it: {:?}", why()));

    step("4. A question by voice, without the files in System32", 300);
    let (heard, told) = asks_aloud(&mut phone, computer, 1).await;
    say(format!("heard: {heard:?}"));
    told.iter().for_each(|line| say(format!("then: {line}")));
    let libraries = loaded();
    libraries.iter().for_each(|file| say(format!("loaded: `{file}`")));
    say(format!("why it can't hear, as the computer says it: {:?}", why()));
    rig.picture("after-the-question");
    if !deaf {
        check("the question was heard", !heard.is_empty())?;
        check("an answer came", told.iter().any(|line| line.contains("an answer")))?;
        let dir = installed().to_string_lossy().to_lowercase();
        let own = |name: &str| libraries.iter().any(|file| *file == format!("{dir}\\{name}")) && !libraries.iter().any(|file| file.ends_with(name) && !file.starts_with(&dir));
        for name in RUNTIME {
            check(&format!("{name} is loaded from the program folder, and from nowhere else"), own(name))?;
        }
        step("5. Remove it", 300);
        rig.uninstall()?;
        return is_removed();
    }
    check("the question was NOT heard", heard.is_empty())?;

    step("5. The same question with the files back in System32", 420);
    runtime_back()?;
    // A new worker, as after a restart of the computer.
    let (_, old) = service(data).ok_or("no service")?;
    rig::kill(old);
    until("a new worker", 60, || service(data).filter(|now| now.1 != old))?;
    std::thread::sleep(Duration::from_secs(60));
    meets(&phone, &other, computer, data)?;
    let (heard, told) = asks_aloud(&mut phone, computer, 2).await;
    say(format!("heard: {heard:?}"));
    told.iter().for_each(|line| say(format!("then: {line}")));
    loaded().iter().for_each(|file| say(format!("loaded: `{file}`")));
    check("now it is heard: the files alone make the difference", !heard.is_empty())
}

#[tokio::main(flavor = "multi_thread", worker_threads = 6)]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (script, out) = match args.as_slice() {
        ["install", _, _, _, _, script, out] | ["voice", _, _, "deaf" | "hears", script, out] => (PathBuf::from(script), PathBuf::from(out)),
        _ => {
            eprintln!("arc_installed install <older setup> <newer setup> <older version> <newer version> <window-windows.ps1> <out dir>");
            eprintln!("arc_installed voice <setup> <version> deaf|hears <window-windows.ps1> <out dir>");
            std::process::exit(2);
        }
    };
    if !cfg!(windows) || std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        eprintln!("only on GitHub's Windows: this installs and removes ARC for the person who runs it");
        std::process::exit(2);
    }
    std::fs::create_dir_all(&out).unwrap();
    watch(out.clone());
    let (address, server) = rig::serve();
    let session = server.lock().unwrap().sign_up(EMAIL);
    let env = vec![("EXP_INSTANCE", address), ("EXP_DIAGNOSTICS", "0".into()), ("RUST_LOG", "info".into())];
    let rig = Rig { script, out: out.clone(), env };
    let data = api::default_data_dir();
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let went = tokio::spawn(async move {
        let went = if args[0] == "voice" {
            voice(&rig, args[1].as_ref(), &args[2], args[3] == "deaf", &data, &server, &session).await
        } else {
            let given = Given { older: (&args[1]).into(), newer: (&args[2]).into(), old: args[3].clone(), new: args[4].clone() };
            run(&rig, &given, &data, &server, &session).await
        };
        if went.is_err() {
            rig.picture("failed");
            for one in ours() {
                println!("  runs: {one:?}");
            }
        }
        println!("asked for and not there: {:?}", server.lock().unwrap().unknown);
        went
    })
    .await;
    let failed = match went {
        Ok(Ok(())) => None,
        Ok(Err(err)) => Some(err),
        Err(err) => Some(format!("the test itself: {err}")),
    };
    say(failed.as_ref().map_or("All steps passed.".into(), |err| format!("FAILED: {err}")));
    report(&out);
    std::process::exit(i32::from(failed.is_some()));
}
