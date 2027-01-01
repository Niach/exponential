//! What the runs with the real `exponential` need beside the phone: where its
//! service listens and how it is asked to end, on each system, and a
//! small stand-in for the server ([`StandIn`]).
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use enet_core::{NetConfig, RelayChoice};
use serde_json::{json, Value};

/// The scripted phone's network: every address of its own, and the relay in
/// `LINK_REAL_RELAY`. A computer pairs through its relay only (#700), so a
/// program that shows a code to scan has to be built for that same one.
pub fn net() -> NetConfig {
    let relay = std::env::var("LINK_REAL_RELAY").map_or(RelayChoice::Disabled, |url| RelayChoice::Custom(vec![url]));
    NetConfig { relay, ..NetConfig::default() }
}

/// Where the ARC's part of the service listens: the relay, which finds it
/// otherwise, isn't on the run's network.
pub fn service_at(dir: &Path) -> Option<Vec<SocketAddr>> {
    let pid = std::fs::read_to_string(dir.join("backends/arc/worker.pid")).ok()?;
    let ports = udp_ports(pid.trim())?;
    Some(ports.into_iter().map(|port| SocketAddr::from(([127, 0, 0, 1], port))).collect()).filter(|ports: &Vec<_>| !ports.is_empty())
}

/// `lsof`'s fields: `n*:50123`.
#[cfg(target_os = "macos")]
fn udp_ports(pid: &str) -> Option<Vec<u16>> {
    let said = Command::new("/usr/sbin/lsof").args(["-nP", "-a", "-p", pid, "-iUDP", "-Fn"]).output().ok()?;
    let rows = String::from_utf8_lossy(&said.stdout).into_owned();
    let mine = rows.lines().filter(|line| line.starts_with('n') && !line.contains("->"));
    let ports: std::collections::BTreeSet<u16> = mine.filter_map(|line| line.rsplit(':').next()?.parse().ok()).collect();
    Some(ports.into_iter().collect())
}

#[cfg(target_os = "linux")]
fn udp_ports(pid: &str) -> Option<Vec<u16>> {
    let sockets: Vec<String> = std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?
        .flatten()
        .filter_map(|fd| std::fs::read_link(fd.path()).ok()?.to_str().map(str::to_string))
        .collect();
    let udp = std::fs::read_to_string("/proc/net/udp").ok()?;
    let mine = udp.lines().skip(1).filter_map(|line| {
        let of: Vec<&str> = line.split_whitespace().collect();
        let port = u16::from_str_radix(of.get(1)?.split_once(':')?.1, 16).ok()?;
        sockets.contains(&format!("socket:[{}]", of.get(9)?)).then_some(port)
    });
    Some(mine.collect())
}

/// `netstat`'s rows: `UDP  0.0.0.0:50123  *:*  4711`.
#[cfg(windows)]
fn udp_ports(pid: &str) -> Option<Vec<u16>> {
    let said = Command::new("netstat").args(["-ano", "-p", "UDP"]).output().ok()?;
    let rows = String::from_utf8_lossy(&said.stdout).into_owned();
    let mine = rows.lines().filter_map(|line| {
        let of: Vec<&str> = line.split_whitespace().collect();
        (of.first() == Some(&"UDP") && of.last() == Some(&pid)).then(|| of[1].rsplit_once(':')?.1.parse().ok())?
    });
    Some(mine.collect())
}

/// Asks the runner's process `pid` to end, as its service manager does.
pub fn stop(pid: u32) {
    #[cfg(not(windows))]
    let _ = Command::new("kill").arg(pid.to_string()).status();
    #[cfg(windows)]
    assert!(runner_service::win::request_stop(pid), "the runner {pid} hears no stop");
}

/// Windows keeps the number of a parent that ended and gives it out again: a
/// parent that started after its child is another process (`winlogon.exe` once
/// counted as one of the service's).
#[cfg(windows)]
const PROCESSES: &str = r#"$all = Get-CimInstance Win32_Process; $since = @{}
foreach ($one in $all) { $since[$one.ProcessId] = $one.CreationDate }
foreach ($one in $all) {
  $parent = $one.ParentProcessId
  if ($since[$parent] -and $one.CreationDate -and $since[$parent] -gt $one.CreationDate) { $parent = 0 }
  "$($one.ProcessId) $parent $($one.CommandLine)"
}"#;

/// The processes that run now: pid → its parent's, and what it runs.
pub fn processes() -> BTreeMap<u32, (u32, String)> {
    #[cfg(not(windows))]
    let said = Command::new("ps").args(["-eo", "pid=,ppid=,args="]).output();
    #[cfg(windows)]
    let said = Command::new("powershell")
        .args(["-NoProfile", "-Command", PROCESSES])
        .output();
    let rows = String::from_utf8_lossy(&said.expect("the processes").stdout).into_owned();
    let row = |line: &str| {
        let (pid, rest) = line.trim().split_once(char::is_whitespace)?;
        let (parent, runs) = rest.trim_start().split_once(char::is_whitespace).unwrap_or((rest.trim(), ""));
        Some((pid.parse().ok()?, (parent.parse().ok()?, runs.trim().to_string())))
    };
    let found: BTreeMap<u32, (u32, String)> = rows.lines().filter_map(row).collect();
    // An empty list would read as "nothing is left".
    assert!(found.contains_key(&std::process::id()), "this process isn't among the {} listed: the list is wrong", found.len());
    found
}

/// What `pid` started, and what that started.
pub fn started_by(pid: u32) -> BTreeMap<u32, String> {
    let all = processes();
    let (mut found, mut of) = (BTreeMap::new(), vec![pid]);
    while let Some(parent) = of.pop() {
        for (child, (_, runs)) in all.iter().filter(|(child, (up, _))| *up == parent && **child != parent) {
            if found.insert(*child, runs.clone()).is_none() {
                of.push(*child);
            }
        }
    }
    found
}

/// The ARC's worker outlived its service (which waited for it): ends it for
/// good, so the run can go on, and says which it was.
pub fn left_over(dir: &Path) -> Option<u32> {
    let pid = runner_core::host::live_pid(&dir.join("backends/arc/worker.pid"))?;
    println!("LEFT OVER: the ARC's worker (pid {pid}) runs on without its service");
    kill(pid);
    #[cfg(windows)]
    let _ = Command::new("taskkill").args(["/F", "/T", "/PID", &pid.to_string()]).output();
    Some(pid)
}

/// Ends the process `pid` alone, at once and unasked: a crash.
pub fn kill(pid: u32) {
    #[cfg(not(windows))]
    let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
    #[cfg(windows)]
    let _ = Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).output();
}

struct Code {
    user_code: String,
    /// Who opened it on their phone.
    claimed: Option<String>,
    approved: Option<bool>,
}

/// Exponential, as far as signing a computer in and out goes: accounts, the
/// device codes, sessions, keys and devices, all in memory. Everything else
/// is a 404. It checks what the real one checks about who asks.
#[derive(Default)]
pub struct StandIn {
    /// User id → address.
    people: BTreeMap<String, String>,
    /// Session → user id.
    sessions: BTreeMap<String, String>,
    /// Polling code → its state.
    codes: BTreeMap<String, Code>,
    /// How many codes it gave.
    asked: usize,
    /// Key id → user id, key.
    keys: BTreeMap<String, (String, String)>,
    /// (User id, device id) → public key.
    devices: BTreeMap<(String, String), String>,
    /// Paths it doesn't know, and how often they were asked.
    pub unknown: BTreeMap<String, usize>,
}

pub type Shared = Arc<Mutex<StandIn>>;

fn held(server: &Shared) -> MutexGuard<'_, StandIn> {
    server.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn random() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).unwrap();
    hex::encode(bytes)
}

/// Every secret it gives out has this in it, so a log or a file that holds
/// one is found.
pub const SECRET: &str = "standin-secret-";

fn secret() -> String {
    format!("{SECRET}{}", random())
}

/// Starts one on this computer: its address and what it holds.
pub fn serve() -> (String, Shared) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = Shared::default();
    let state = server.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let state = state.clone();
            std::thread::spawn(move || answer(stream, &state));
        }
    });
    (base, server)
}

fn answer(stream: TcpStream, server: &Shared) {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    if reader.read_line(&mut first).unwrap_or(0) == 0 {
        return;
    }
    let (mut length, mut bearer) = (0, String::new());
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        let Some((name, value)) = line.split_once(':') else { continue };
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().unwrap_or(0),
            "authorization" => bearer = value.trim().trim_start_matches("Bearer ").to_string(),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    let _ = reader.read_exact(&mut body);
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let of: Vec<&str> = first.split_whitespace().collect();
    let (status, said) = held(server).on(of[0], of.get(1).copied().unwrap_or_default(), &bearer, &body);
    let said = said.to_string();
    let _ = write!(
        reader.get_mut(),
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{said}",
        said.len()
    );
}

/// A stand-in for the API of `claude`, whose first answer in a conversation
/// takes a while: `words` words, one every `every`, or (`tool`) a command that runs
/// that long. Every other answer comes at once.
pub struct SlowAnswers {
    pub base: String,
    pub told: Arc<Mutex<Asked>>,
}

#[derive(Default)]
pub struct Asked {
    /// Conversation (its first words) → how many words of its slow answer
    /// went out, and how that ended: read to its end, or hung up on.
    pub slow: BTreeMap<String, (usize, Option<&'static str>)>,
    /// Each request for an answer: its messages as role and start.
    pub asked: Vec<Vec<String>>,
}

pub fn slow_answers(words: usize, every: Duration, tool: Option<String>) -> SlowAnswers {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let told: Arc<Mutex<Asked>> = Arc::default();
    let state = told.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let (state, tool) = (state.clone(), tool.clone());
            std::thread::spawn(move || model(stream, &state, words, every, tool));
        }
    });
    SlowAnswers { base, told }
}

/// A stand-in for the list of releases with one newer one, whose program is
/// the file `program`: its address, for `EXP_UPDATE_API`.
#[cfg(unix)]
pub fn releases(program: &Path) -> String {
    let name = format!("exponential-{}-unknown-linux-gnu", std::env::consts::ARCH);
    let bytes = Arc::new(std::fs::read(program).unwrap());
    let sum = Command::new("sha256sum").arg(program).output().unwrap().stdout;
    let sums = format!("{}  {name}\n", String::from_utf8_lossy(&sum).split_whitespace().next().unwrap());
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let asset = |name: &str| json!({"name": name, "browser_download_url": format!("{base}/{name}")});
    let list = json!([{"tag_name": "cli-v99.0.0", "assets": [asset(&name), asset("SHA256SUMS.txt")]}]).to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            let (bytes, sums, list, name) = (bytes.clone(), sums.clone(), list.clone(), name.clone());
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream);
                let mut first = String::new();
                let _ = reader.read_line(&mut first);
                let mut line = String::new();
                while line != "\r\n" && reader.read_line({ line.clear(); &mut line }).unwrap_or(0) > 0 {}
                let path = first.split_whitespace().nth(1).unwrap_or_default().to_string();
                let body: &[u8] = match path.as_str() {
                    "/list" => list.as_bytes(),
                    "/SHA256SUMS.txt" => sums.as_bytes(),
                    _ if path == format!("/{name}") => &bytes,
                    _ => b"",
                };
                let status = if body.is_empty() { "404 X" } else { "200 OK" };
                let _ = write!(reader.get_mut(), "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = reader.get_mut().write_all(body);
            });
        }
    });
    format!("{base}/list")
}

/// What a message says, shortened.
pub fn gist(message: &Value) -> String {
    let texts: Vec<String> = match &message["content"] {
        Value::Array(parts) => parts
            .iter()
            .filter(|part| !part["text"].as_str().is_some_and(|text| text.starts_with("<system-reminder>")))
            .map(|part| part["text"].as_str().map_or_else(|| format!("[{}]", part["type"].as_str().unwrap_or("?")), str::to_string))
            .collect(),
        text => vec![text.as_str().unwrap_or_default().to_string()],
    };
    let text = texts.join(" | ");
    format!("{}: {}", message["role"].as_str().unwrap_or("?"), text.chars().take(160).collect::<String>().replace('\n', " "))
}

fn model(stream: TcpStream, told: &Mutex<Asked>, words: usize, every: Duration, tool: Option<String>) {
    let mut reader = BufReader::new(stream);
    let (mut first, mut length) = (String::new(), 0);
    if reader.read_line(&mut first).unwrap_or(0) == 0 {
        return;
    }
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length")) {
            length = value.trim().parse().unwrap_or_else(|_| panic!("{name}"));
        }
    }
    let mut body = vec![0; length];
    let _ = reader.read_exact(&mut body);
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let out = reader.get_mut();
    if !first.starts_with("POST /v1/messages") || first.contains("count_tokens") {
        let _ = write!(out, "HTTP/1.1 404 X\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
        return;
    }
    let messages: Vec<String> = body["messages"].as_array().into_iter().flatten().map(gist).collect();
    // The CLI's own small questions (a title) name no tools.
    let answers = body["tools"].as_array().is_some_and(|tools| !tools.is_empty());
    let name = messages.first().cloned().unwrap_or_default();
    let slow = {
        let mut told = told.lock().unwrap();
        if answers {
            told.asked.push(messages);
        }
        let new = answers && !told.slow.contains_key(&name);
        if new {
            told.slow.insert(name.clone(), (0, None));
        }
        new
    };
    let _ = write!(out, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
    let mut says = |kind: &str, mut data: Value| {
        data["type"] = json!(kind);
        write!(out, "event: {kind}\ndata: {data}\n\n").and_then(|()| out.flush()).is_ok()
    };
    let message = json!({"id": format!("msg_{}", random()), "type": "message", "role": "assistant", "model": body["model"], "content": [], "stop_reason": null, "stop_sequence": null, "usage": {"input_tokens": 1, "output_tokens": 1}});
    says("message_start", json!({"message": message}));
    let mut reads = true;
    let stop = match tool.filter(|_| slow) {
        Some(command) => {
            says("content_block_start", json!({"index": 0, "content_block": {"type": "tool_use", "id": "toolu_slow", "name": "Bash", "input": {}}}));
            let input = json!({"command": command, "description": "Runs for a while"}).to_string();
            says("content_block_delta", json!({"index": 0, "delta": {"type": "input_json_delta", "partial_json": input}}));
            "tool_use"
        }
        None => {
            says("content_block_start", json!({"index": 0, "content_block": {"type": "text", "text": ""}}));
            let all: Vec<String> = if slow { (1..=words).map(|n| format!("word{n} ")).collect() } else { vec!["All done.".into()] };
            for word in all {
                reads = says("content_block_delta", json!({"index": 0, "delta": {"type": "text_delta", "text": word}}));
                if !reads {
                    break;
                }
                if slow {
                    told.lock().unwrap().slow.get_mut(&name).unwrap().0 += 1;
                    std::thread::sleep(every);
                }
            }
            "end_turn"
        }
    };
    says("content_block_stop", json!({"index": 0}));
    says("message_delta", json!({"delta": {"stop_reason": stop, "stop_sequence": null}, "usage": {"output_tokens": 9}}));
    reads &= says("message_stop", json!({}));
    if slow {
        told.lock().unwrap().slow.get_mut(&name).unwrap().1 = Some(if reads { "read to its end" } else { "hung up on" });
    }
}

impl StandIn {
    /// Whoever `bearer` is: a session, or a key.
    fn who(&self, bearer: &str) -> Option<String> {
        let key = || self.keys.values().find(|(_, key)| key == bearer).map(|(user, _)| user.clone());
        self.sessions.get(bearer).cloned().or_else(key)
    }

    /// A new account and its session.
    pub fn sign_up(&mut self, email: &str) -> String {
        let (user, session) = (random(), secret());
        self.people.insert(user.clone(), email.into());
        self.sessions.insert(session.clone(), user);
        session
    }

    /// The account of `session` answers `user_code` on its phone.
    pub fn answer(&mut self, session: &str, user_code: &str, approve: bool) -> bool {
        let Some(user) = self.sessions.get(session).cloned() else { return false };
        let Some(code) = self.codes.values_mut().find(|code| code.user_code == user_code && code.approved.is_none()) else { return false };
        code.claimed = Some(user);
        code.approved = Some(approve);
        true
    }

    /// How many keys and how many sessions the account of `session` has.
    pub fn left(&self, session: &str) -> (usize, usize) {
        let Some(user) = self.sessions.get(session) else { return (0, 0) };
        (self.keys.values().filter(|(of, _)| of == user).count(), self.sessions.values().filter(|of| *of == user).count())
    }

    fn on(&mut self, method: &str, target: &str, bearer: &str, body: &Value) -> (u16, Value) {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let text = |key: &str| body[key].as_str().unwrap_or_default().to_string();
        let refused = |error: &str| (400, json!({"error": error}));
        let data = |data: Value| (200, json!({"result": {"data": data}}));
        match (method, path) {
            ("POST", "/api/auth/sign-up/email") => return (200, json!({"token": self.sign_up(&text("email"))})),
            ("POST", "/api/auth/device/code") => {
                self.asked += 1;
                let (code, n) = (secret(), self.asked);
                let grant = json!({"device_code": code, "user_code": format!("TEST{n:04}"), "verification_uri": "/auth/device", "expires_in": 600, "interval": 1});
                self.codes.insert(code, Code { user_code: format!("TEST{n:04}"), claimed: None, approved: None });
                return (200, grant);
            }
            ("POST", "/api/auth/device/token") => {
                let code = text("device_code");
                let user = match self.codes.get(&code) {
                    None => return refused("expired_token"),
                    Some(Code { approved: None, .. }) => return refused("authorization_pending"),
                    Some(Code { approved: Some(false), .. }) => return refused("access_denied"),
                    Some(Code { claimed, .. }) => claimed.clone().unwrap(),
                };
                // Once.
                self.codes.remove(&code);
                let session = secret();
                self.sessions.insert(session.clone(), user);
                return (200, json!({"access_token": session}));
            }
            _ => {}
        }
        let Some(user) = self.who(bearer) else { return (401, json!({"error": {"message": "UNAUTHORIZED", "code": -32001, "data": {"code": "UNAUTHORIZED", "httpStatus": 401}}})) };
        match (method, path) {
            ("GET", "/api/auth/get-session") => (200, json!({"user": {"id": user, "email": self.people[&user]}})),
            ("GET", "/api/auth/list-sessions") => {
                (200, self.sessions.values().filter(|of| **of == user).map(|_| json!({})).collect())
            }
            ("POST", "/api/auth/sign-out") => {
                self.sessions.remove(bearer);
                (200, json!({"success": true}))
            }
            ("GET", "/api/auth/device") => {
                let code = query.strip_prefix("user_code=").unwrap_or_default();
                match self.codes.values_mut().find(|known| known.user_code == code && known.approved.is_none()) {
                    None => refused("invalid_request"),
                    Some(known) => {
                        known.claimed = Some(user);
                        (200, json!({"user_code": code, "status": "pending"}))
                    }
                }
            }
            ("POST", "/api/auth/device/approve" | "/api/auth/device/deny") => {
                let code = text("userCode");
                match self.codes.values_mut().find(|known| known.user_code == code && known.claimed.as_ref() == Some(&user)) {
                    None => refused("access_denied"),
                    Some(known) => {
                        known.approved = Some(path.ends_with("approve"));
                        (200, json!({"success": true}))
                    }
                }
            }
            ("GET", "/api/trpc/users.listPersonalApiKeys") => {
                let mine: Vec<Value> = self.keys.iter().filter(|(_, (of, _))| *of == user).map(|(id, _)| json!({"id": id})).collect();
                data(json!({"keys": mine}))
            }
            ("POST", "/api/trpc/users.mintPersonalApiKey") => {
                let (id, key) = (random(), format!("expu_{}", secret()));
                self.keys.insert(id.clone(), (user, key.clone()));
                data(json!({"id": id, "key": key}))
            }
            ("POST", "/api/trpc/users.revokePersonalApiKey") => {
                let id = text("id");
                if self.keys.get(&id).is_some_and(|(of, _)| *of == user) {
                    self.keys.remove(&id);
                    return data(json!({"ok": true}));
                }
                (404, json!({"error": {"message": "NOT_FOUND", "code": -32004, "data": {"code": "NOT_FOUND", "httpStatus": 404}}}))
            }
            ("POST", "/api/trpc/devices.register") => {
                let key = body["key"]["publicKey"].as_str().unwrap_or("no key").to_string();
                self.devices.insert((user, text("deviceId")), key);
                data(json!({"ok": true, "keyAccepted": true}))
            }
            ("POST", "/api/trpc/devices.heartbeat") => {
                let known = self.devices.contains_key(&(user, text("deviceId")));
                data(json!({"ok": known, "commands": []}))
            }
            ("GET", "/api/trpc/devices.mine") => {
                let mine: Vec<Value> = self.devices.iter().filter(|((of, _), _)| *of == user).map(|((_, id), key)| json!({"deviceId": id, "label": "Computer", "publicKey": key})).collect();
                data(json!(mine))
            }
            _ => {
                *self.unknown.entry(path.to_string()).or_default() += 1;
                (404, json!({"error": {"message": "NOT_FOUND", "code": -32004, "data": {"code": "NOT_FOUND", "httpStatus": 404}}}))
            }
        }
    }
}
