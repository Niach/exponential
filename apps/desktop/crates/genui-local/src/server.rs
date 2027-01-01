//! #EXP-2302: the device's `llama-server` (genui-model.json THE DEVICE): one
//! process per machine install, started lazily on 127.0.0.1 on a random
//! port with a per-start token, the GGUF mmapped (llama.cpp's default; never
//! `--mlock`), on the graphics card where there is one ([`room`]), kept warm
//! `tool.localWarmMinutes` after the last completion, then stopped. Only the
//! child this process spawned is ever killed (its own handle, never a name
//! or a pattern); on Linux it also dies with this process (`PR_SET_PDEATHSIG`, [`spawn`]).

use std::ffi::OsString;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use etalk_crispasr::gpu_memory::{card, check, Card};
use serde_json::{json, Value};

use crate::weights::Weights;

/// The context the server allocates (prompt + answer; the training rows'
/// screens fit with room to spare).
const CONTEXT: u32 = 8192;
/// The longest draft (as the bench).
pub const MAX_TOKENS: u32 = 4096;
/// The longest critique answer (round 8's critique bench: the critique
/// lines plus the whole screen again).
pub const MAX_TOKENS_CRITIQUE: u32 = 6144;
/// How long a start may take until `/health` answers.
const START_LIMIT: Duration = Duration::from_secs(60);
/// What a server has on the card besides its files: 420 MiB with the 4B
/// (b13056, Vulkan, 2027-01-01).
const WORK_BYTES: u64 = 512 << 20;
/// What stays free for the others, as llama.cpp's `--fit` leaves it.
const MARGIN_BYTES: u64 = 1 << 30;

/// One completion request.
#[derive(Clone, Debug)]
pub struct Completion {
    pub system: String,
    pub user: String,
    pub grammar: Option<String>,
    pub temperature: f32,
    pub max_tokens: u32,
    pub timeout: Duration,
    /// Start on a full card too ([`room`]): nobody else would draw.
    pub beside_others: bool,
}

struct Running {
    child: Child,
    /// The thread that started it lives as long as this ([`spawn`]).
    _starter: mpsc::Sender<()>,
    port: u16,
    token: String,
    weights: Weights,
    last: Instant,
}

impl Running {
    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

/// The machine's local model server.
pub struct Server {
    data_dir: PathBuf,
    warm: Duration,
    running: Mutex<Option<Running>>,
    /// One completion at a time (one slot; a second caller waits).
    turn: Mutex<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

static GLOBAL: OnceLock<Arc<Server>> = OnceLock::new();

/// The process's server (the first caller's data dir and warm time win).
pub fn global(data_dir: &Path, warm: Duration) -> Arc<Server> {
    GLOBAL
        .get_or_init(|| {
            let server = Arc::new(Server::new(data_dir, warm));
            let weak = Arc::downgrade(&server);
            // The reaper: stops an idle server after its warm time.
            let _ = std::thread::Builder::new().name("genui-local-reaper".into()).spawn(move || loop {
                std::thread::sleep(Duration::from_secs(15));
                let Some(server) = weak.upgrade() else { return };
                server.stop_if_idle();
            });
            server
        })
        .clone()
}

/// Stop the process's server now, if one runs (the host is shutting down).
pub fn shutdown() {
    if let Some(server) = GLOBAL.get() {
        server.stop();
    }
}

/// Whether to start at all: `Err` while a card that is big enough has too
/// little free (a game). The processor would be busy for minutes per view
/// beside it, so the job's next model draws. With a smaller card, with none
/// that can be asked, or as the last model ([`Completion::beside_others`])
/// the processor does what doesn't fit ([`args`]).
fn room(files: u64, card: Option<Card>) -> Result<(), String> {
    let needs = files + WORK_BYTES + MARGIN_BYTES;
    match card {
        Some(card) if card.total >= needs => check(needs, Some(card.free)),
        _ => Ok(()),
    }
}

/// The server's command line. It never names the layers on the card: then
/// llama.cpp takes as many as fit and leaves 1 GiB free (`--fit`, its
/// default), and the rest runs on the processor. Any `-ngl` turns that off.
fn args(weights: &Weights, port: u16) -> Vec<OsString> {
    let mut args = weights.args();
    args.extend(["-c", &CONTEXT.to_string(), "--parallel", "1", "--host", "127.0.0.1", "--port", &port.to_string()].map(OsString::from));
    args.extend(["--jinja", "--reasoning-budget", "0", "--no-webui", "--cache-ram", "0"].map(OsString::from));
    args.extend(["--chat-template-kwargs", r#"{"enable_thinking": false}"#].map(OsString::from));
    args
}

/// Start it from a thread of its own, which ends when the sender is dropped:
/// Linux sends the parent-death signal when the THREAD that started a child
/// ends, and a caller's (a pool's) ends seconds after its answer.
fn spawn(mut command: Command) -> std::io::Result<(Child, mpsc::Sender<()>)> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: prctl is async-signal-safe; nothing else runs here.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
    }
    let (started, child) = mpsc::channel();
    let (starter, held) = mpsc::channel::<()>();
    std::thread::Builder::new().name("genui-local-server".into()).spawn(move || {
        let _ = started.send(command.spawn());
        let _ = held.recv();
    })?;
    Ok((child.recv().map_err(std::io::Error::other)??, starter))
}

impl Server {
    pub fn new(data_dir: &Path, warm: Duration) -> Server {
        Server { data_dir: data_dir.to_path_buf(), warm, running: Mutex::new(None), turn: Mutex::new(()) }
    }

    /// The pid of the running server, if any (tests, the e2e proof).
    pub fn pid(&self) -> Option<u32> {
        lock(&self.running).as_mut().and_then(|r| r.alive().then(|| r.child.id()))
    }

    /// Stop the server (its own child only).
    pub fn stop(&self) {
        if let Some(mut running) = lock(&self.running).take() {
            let _ = running.child.kill();
            let _ = running.child.wait();
            log::info!("genui-local: llama-server stopped");
        }
    }

    fn stop_if_idle(&self) {
        let idle = lock(&self.running).as_ref().is_some_and(|r| r.last.elapsed() >= self.warm);
        if idle && self.turn.try_lock().is_ok() {
            self.stop();
        }
    }

    /// Ensure a server for `weights` runs; returns (port, token).
    fn ensure(&self, weights: &Weights, beside_others: bool) -> Result<(u16, String), String> {
        let mut guard = lock(&self.running);
        if let Some(running) = guard.as_mut() {
            if running.weights == *weights && running.alive() {
                running.last = Instant::now();
                return Ok((running.port, running.token.clone()));
            }
        }
        if let Some(mut old) = guard.take() {
            let _ = old.child.kill();
            let _ = old.child.wait();
        }
        if !beside_others {
            room(weights.bytes(), card())?;
        }
        crate::runtime::verify(&self.data_dir)?;
        let binary = crate::runtime::server_path(&self.data_dir);
        let port = free_port()?;
        let token = uuid::Uuid::new_v4().simple().to_string();
        let mut command = Command::new(&binary);
        command
            .args(args(weights, port))
            // The token through the environment, never the command line.
            .env("LLAMA_ARG_API_KEY", &token)
            .current_dir(crate::runtime::dir(&self.data_dir))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // #EXP-2820: a downloaded binary, never with the host's privacy grants.
        crate::spawn_policy::apply(&mut command).map_err(|err| format!("start the local model server: {err}"))?;
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let (child, starter) = spawn(command).map_err(|err| format!("start llama-server: {err}"))?;
        let mut running = Running { child, _starter: starter, port, token: token.clone(), weights: weights.clone(), last: Instant::now() };
        let started = Instant::now();
        let client = http(Duration::from_secs(2))?;
        loop {
            if !running.alive() {
                return Err("llama-server exited while it started".into());
            }
            let ok = client
                .get(format!("http://127.0.0.1:{port}/health"))
                .send()
                .is_ok_and(|response| response.status().is_success());
            if ok {
                break;
            }
            if started.elapsed() > START_LIMIT {
                let _ = running.child.kill();
                let _ = running.child.wait();
                return Err(format!("llama-server did not answer in {} s", START_LIMIT.as_secs()));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        log::info!("genui-local: llama-server {} on port {port} for {}", running.child.id(), weights.model.display());
        *guard = Some(running);
        Ok((port, token))
    }

    /// One chat completion with `weights`: the answer's text.
    pub fn complete(&self, weights: &Weights, request: &Completion) -> Result<String, String> {
        let _turn = lock(&self.turn);
        let (port, token) = self.ensure(weights, request.beside_others)?;
        let mut body = json!({
            "messages": [
                {"role": "system", "content": request.system},
                {"role": "user", "content": request.user},
            ],
            "temperature": request.temperature,
            "top_p": 0.8,
            "max_tokens": request.max_tokens,
            "chat_template_kwargs": {"enable_thinking": false},
        });
        if let Some(grammar) = &request.grammar {
            body["grammar"] = Value::String(grammar.clone());
        }
        let result = http(request.timeout)?
            .post(format!("http://127.0.0.1:{port}/v1/chat/completions"))
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .map_err(|err| if err.is_timeout() { format!("no answer within {} s", request.timeout.as_secs()) } else { format!("llama-server: {err}") })
            .and_then(|response| {
                let status = response.status();
                let text = response.text().map_err(|err| format!("llama-server: {err}"))?;
                if !status.is_success() {
                    return Err(format!("llama-server answered {status}: {}", text.chars().take(200).collect::<String>()));
                }
                let value: Value = serde_json::from_str(&text).map_err(|err| format!("llama-server: {err}"))?;
                value["choices"][0]["message"]["content"]
                    .as_str()
                    .map(str::to_string)
                    .ok_or_else(|| "llama-server answered no text".to_string())
            });
        if let Some(running) = lock(&self.running).as_mut() {
            running.last = Instant::now();
        }
        if result.as_ref().is_err_and(|err| err.starts_with("no answer within")) {
            // A runaway: end it on the GPU too.
            self.stop();
        }
        result
    }
}

fn http(timeout: Duration) -> Result<reqwest::blocking::Client, String> {
    exp_http::blocking().timeout(timeout).no_proxy().build().map_err(|err| format!("http client: {err}"))
}

/// A port nobody listens on right now (bound and released: the server
/// binds it a moment later).
fn free_port() -> Result<u16, String> {
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .map(|addr| addr.port())
        .map_err(|err| format!("no free port: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn a_server_outlives_the_thread_that_asked_for_it() {
        let sleep = || {
            let mut command = Command::new("sleep");
            command.arg("30");
            spawn(command).unwrap()
        };
        let (mut child, starter) = std::thread::spawn(sleep).join().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(child.try_wait().unwrap().is_none());
        drop(starter);
        assert!(!child.wait().unwrap().success());
    }

    #[test]
    fn a_full_card_leaves_the_view_to_the_next_model() {
        const GB: u64 = 1_000_000_000;
        let files = 2_862_862_848;
        assert_eq!(room(files, Some(Card { total: 24 * GB, free: 6 * GB })), Ok(()));
        assert_eq!(room(files, Some(Card { total: 24 * GB, free: 3 * GB })), Err("only 3.0 GB of graphics memory is free, it needs 4.5 GB".into()));
        assert_eq!(room(files, Some(Card { total: 4 * GB, free: GB })), Ok(()), "never enough there: the processor helps");
        assert_eq!(room(files, None), Ok(()), "no card: the processor");
    }

    #[test]
    fn the_command_line_leaves_the_layers_to_llama_cpp() {
        let weights = Weights { model: "m.gguf".into(), adapter: "a.gguf".into() };
        let args: Vec<String> = args(&weights, 4711).into_iter().map(|arg| arg.into_string().unwrap()).collect();
        assert_eq!(
            args.join(" "),
            "-m m.gguf --lora a.gguf -c 8192 --parallel 1 --host 127.0.0.1 --port 4711 --jinja --reasoning-budget 0 \
             --no-webui --cache-ram 0 --chat-template-kwargs {\"enable_thinking\": false}"
        );
    }
}
