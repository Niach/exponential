//! What the runs with the installed ARC share (examples/arc_installed.rs,
//! examples/arc_removed.rs): steps with a time limit and a report, and what a
//! phone sees of the computer.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use api::accounts::AuthStore;
use arc_proto::sealed::{Command as Say, Event as Told};
use enet_core::EndpointId;
use serde_json::{json, Value};

use crate::phone::arc::{Arc, Got};
use crate::phone::Phone;
use crate::rig;

pub const EMAIL: &str = "anna@example.test";

pub type Res<T = ()> = Result<T, String>;

/// The step that runs, and when it is a hang.
static STEP: Mutex<Option<(String, Instant)>> = Mutex::new(None);
static REPORT: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn step(name: &str, limit: u64) {
    println!("\n== {name} (at most {limit} s)");
    REPORT.lock().unwrap().push(format!("\n**{name}**"));
    *STEP.lock().unwrap() = Some((name.into(), Instant::now() + Duration::from_secs(limit)));
}

/// A line for the report.
pub fn say(line: impl Into<String>) {
    let line = line.into();
    println!("{line}");
    REPORT.lock().unwrap().push(format!("- {line}"));
}

pub fn check(what: &str, holds: bool) -> Res {
    say(format!("{}: {what}", if holds { "ok" } else { "FAILED" }));
    holds.then_some(()).ok_or_else(|| what.to_string())
}

pub fn report(out: &Path) {
    let _ = std::fs::write(out.join("report.md"), REPORT.lock().unwrap().join("\n"));
}

/// Ends the whole run once a step takes longer than it may.
pub fn watch(out: PathBuf, ours: impl Fn() -> Vec<String> + Send + 'static) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        let late = STEP.lock().unwrap().as_ref().filter(|(_, until)| Instant::now() > *until).map(|(name, _)| name.clone());
        if let Some(name) = late {
            say(format!("HANGS: \"{name}\" is not done within its time limit"));
            // Written first: listing the processes may hang, too.
            report(&out);
            for one in ours() {
                println!("  runs: {one}");
            }
            std::process::exit(1);
        }
    });
}

pub fn until<T>(what: &str, within: u64, mut look: impl FnMut() -> Option<T>) -> Res<T> {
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

/// Files below `dir` and their bytes, per entry of `dir`.
pub fn sizes(dir: &Path) -> BTreeMap<String, (usize, u64)> {
    fn of(path: &Path) -> (usize, u64) {
        match std::fs::read_dir(path) {
            Ok(entries) => entries.flatten().map(|entry| of(&entry.path())).fold((0, 0), |(n, b), (m, c)| (n + m, b + c)),
            Err(_) => (1, std::fs::metadata(path).map_or(0, |meta| meta.len())),
        }
    }
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| (entry.file_name().to_string_lossy().into_owned(), of(&entry.path()))).collect()
}

pub fn what_stays(data: &Path) {
    let all = sizes(data);
    let (files, bytes) = all.values().fold((0, 0), |(n, b), (m, c)| (n + m, b + c));
    say(format!("stays in the data folder: {files} files, {:.1} MB", bytes as f64 / 1e6));
    for (name, (files, bytes)) in all {
        say(format!("  {name}: {files} files, {:.1} KB", bytes as f64 / 1e3));
    }
}

/// The programs the service's processes run: all the installed one, and at
/// most one worker of the ARC's.
pub fn service(data: &Path) -> Option<(u32, u32)> {
    let host = runner_core::host::daemon_pid(data)?;
    let worker = runner_core::host::live_pid(&data.join("backends/arc/worker.pid"))?;
    Some((host, worker))
}

pub fn signed_in(data: &Path) -> bool {
    AuthStore::load(data.into()).signed_in_accounts().iter().any(|account| account.email == EMAIL)
}

/// The phones find the service where it listens now: the relay isn't used.
pub fn meets(phone: &Phone, other: &Phone, computer: EndpointId, data: &Path) -> Res {
    for addr in until("the service's ports", 90, || rig::service_at(data))? {
        phone.meet(computer, addr);
        other.meet(computer, addr);
    }
    Ok(())
}

pub async fn still_paired(phone: &Phone, other: &Phone, computer: EndpointId, data: &Path) -> Res {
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
pub fn answers(words: usize) -> rig::SlowAnswers {
    let api = rig::slow_answers(words, Duration::from_millis(500), None);
    let dir = dirs::home_dir().expect("a home").join(".claude");
    std::fs::create_dir_all(&dir).unwrap();
    let env = json!({"ANTHROPIC_BASE_URL": api.base, "ANTHROPIC_AUTH_TOKEN": "made-up", "DISABLE_AUTOUPDATER": "1", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"});
    std::fs::write(dir.join("settings.json"), json!({"env": env}).to_string()).unwrap();
    api
}

/// What an earlier answer drew: the person asks by tapping it. The worker
/// reads it when it starts.
pub async fn shows_a_button(phone: &Phone, other: &Phone, computer: EndpointId, data: &Path) -> Res {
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
pub async fn replies(phone: &mut Phone, arc: &mut Arc, within: u64) -> Res<usize> {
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

/// Where the worker keeps the conversation it goes on with.
pub fn conversation_file(data: &Path, computer: EndpointId) -> PathBuf {
    data.join("arc").join(hex::encode(computer.as_bytes())).join("agent-session")
}

/// `exponential __tray` of the installed program, whose lines this reads and
/// to which it writes: what the ARC app does otherwise.
pub struct Tray {
    runs: Child,
    press: Option<ChildStdin>,
    state: std::sync::Arc<Mutex<Value>>,
}

impl Tray {
    pub fn start(program: &Path, args: &[&str], env: &[(&'static str, String)]) -> Res<Tray> {
        let mut runs = Command::new(program)
            .arg("__tray")
            .args(args)
            .envs(env.iter().cloned())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("__tray: {err}"))?;
        let state = std::sync::Arc::new(Mutex::new(Value::Null));
        let (told, lines) = (state.clone(), BufReader::new(runs.stdout.take().unwrap()));
        std::thread::spawn(move || {
            for line in lines.lines().map_while(Result::ok) {
                if let Some(state) = serde_json::from_str::<Value>(&line).ok().filter(|line| line.get("tray").is_some()) {
                    *told.lock().unwrap() = state;
                }
            }
        });
        let press = runs.stdin.take();
        Ok(Tray { runs, press, state })
    }

    /// Everything it shows now.
    pub fn shows(&self) -> Value {
        self.state.lock().unwrap().clone()
    }

    pub fn press(&mut self, press: Value) {
        if let Some(input) = &mut self.press {
            let _ = writeln!(input, "{press}").and_then(|()| input.flush());
        }
    }

    /// Waits for its end, without its input.
    pub fn ends(mut self) -> Res {
        self.press = None;
        until("the runner's half ends", 30, || self.runs.try_wait().ok().flatten()).map(|_| ())
    }

    /// The phone scans the code, pairs and signs the computer in.
    pub async fn scan(&mut self, data: &Path, server: &rig::Shared, session: &str, phone: &mut Phone, other: &Phone) -> Res<EndpointId> {
        let mut goes_on = false;
        let link = until("the code to scan", 60, || {
            let setup = self.shows()["setup"].clone();
            // Without a voice of its own it asks first.
            if !goes_on && setup["data"]["button"] == "Continue with text" {
                goes_on = true;
                say(format!("it says first: {}", setup["data"]["title"]));
                self.press(json!({"do": "retry"}));
            }
            setup["data"]["link"].as_str().map(str::to_string)
        })
        .inspect_err(|_| {
            // Never the code itself: the log is public.
            let setup = self.shows()["setup"].clone();
            say(format!("the app shows: {} {} {}", setup["screen"], setup["data"]["title"], setup["data"]["line"]));
        })?;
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
        Ok(computer)
    }
}
