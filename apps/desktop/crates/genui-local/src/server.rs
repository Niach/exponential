//! #EXP-2302: the device's `llama-server` (genui-model.json THE DEVICE):
//! started lazily on 127.0.0.1 on a random port with a per-start token, the
//! GGUF mmapped (llama.cpp's default; never `--mlock`), on the graphics card
//! where there is one ([`room`]).
//!
//! #AOS-70: ONE per computer, for every background process of the person
//! that draws. Whoever needs it first starts it and writes down where it is
//! ([`Meeting`]); the others find it there. A lock file is held from that
//! look until the answer: one view at a time, and never two starts.
//!
//! Only its starter ever ends it (its own handle, never a name or a
//! pattern): `tool.localWarmMinutes` after anybody's last view, when the
//! file no longer names it, and when the starter itself ends (on Linux also
//! by `PR_SET_PDEATHSIG`). A view lost that way is asked once more.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use etalk_crispasr::gpu_memory::{card, check, Card};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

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
/// How often a starter looks after its server.
const LOOK: Duration = Duration::from_millis(250);
/// How long a server that is no longer wanted may take to leave.
const LEAVES: Duration = Duration::from_secs(5);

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

/// Where the computer's server is, in a file only the person can read. The
/// file's time is the last view's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Meeting {
    port: u16,
    token: String,
    weights: Weights,
}

impl Meeting {
    fn read(path: &Path) -> Option<Meeting> {
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    /// Never seen half written.
    fn write(&self, path: &Path) -> std::io::Result<()> {
        let fresh = path.with_extension(format!("{}.new", uuid::Uuid::new_v4().simple()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&fresh)?.write_all(&serde_json::to_vec(self)?)?;
        fs::rename(&fresh, path)
    }

    /// Whether a llama-server is there and has loaded its model. `/props`
    /// answers without the token too; only a view's own request needs it.
    fn answers(&self, client: &reqwest::blocking::Client) -> bool {
        let request = client.get(format!("http://127.0.0.1:{}/props", self.port)).bearer_auth(&self.token);
        request.send().is_ok_and(|response| response.status().is_success())
    }

    fn wait_until_gone(&self) {
        let since = Instant::now();
        while since.elapsed() < LEAVES && TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).is_ok() {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// A view happened now.
fn touch(path: &Path) {
    let _ = OpenOptions::new().write(true).open(path).and_then(|file| file.set_modified(std::time::SystemTime::now()));
}

/// Since the last view by anybody.
fn idle(path: &Path) -> Duration {
    fs::metadata(path).and_then(|there| there.modified()).ok().and_then(|last| last.elapsed().ok()).unwrap_or_default()
}

/// The server this process started: its thread ends it once the sender is
/// dropped ([`keep`]).
struct Mine {
    until: mpsc::Sender<()>,
    thread: JoinHandle<()>,
}

type Program = dyn Fn(&Path, &Weights, u16) -> Result<Command, String> + Send + Sync;

/// This process's way to the computer's local model server.
pub struct Server {
    data_dir: PathBuf,
    warm: Duration,
    mine: Mutex<Option<Mine>>,
    program: Box<Program>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Why there is no answer.
enum Missed {
    /// The server went away over it.
    Lost(String),
    Late(String),
    Failed(String),
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

static GLOBAL: OnceLock<Arc<Server>> = OnceLock::new();

/// The process's way there (the first caller's data dir and warm time win).
pub fn global(data_dir: &Path, warm: Duration) -> Arc<Server> {
    GLOBAL.get_or_init(|| Arc::new(Server::new(data_dir, warm))).clone()
}

/// Stop the server now if this process started it (it is shutting down).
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

/// The downloaded `llama-server`, as [`args`] has it.
fn llama_server(data_dir: &Path, weights: &Weights, port: u16) -> Result<Command, String> {
    crate::runtime::verify(data_dir)?;
    let mut command = Command::new(crate::runtime::server_path(data_dir));
    command.args(args(weights, port)).current_dir(crate::runtime::dir(data_dir));
    Ok(command)
}

/// From start to end, in a thread of its own: Linux sends the parent-death
/// signal when the THREAD that started a child ends, and a caller's (a
/// pool's) ends seconds after its answer. `up` hears once when it is ready.
fn keep(mut command: Command, me: &Meeting, path: &Path, warm: Duration, told: &mpsc::Receiver<()>, up: &mpsc::Sender<Result<(), String>>) {
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => return drop(up.send(Err(format!("start llama-server: {err}")))),
    };
    let ready = comes_up(&mut child, me, told).and_then(|()| me.write(path).map_err(|err| format!("write {}: {err}", path.display())));
    let up_now = ready.is_ok();
    let _ = up.send(ready);
    let mut turn = None;
    while up_now && told.recv_timeout(LOOK) == Err(RecvTimeoutError::Timeout) && alive(&mut child) && Meeting::read(path).as_ref() == Some(me) {
        if idle(path) >= warm {
            turn = take_turn(path, File::try_lock).ok();
            // Again: a view may just have ended.
            if turn.is_some() && idle(path) >= warm {
                break;
            }
            turn = None;
        }
    }
    if Meeting::read(path).as_ref() == Some(me) {
        let _ = fs::remove_file(path);
    }
    let _ = child.kill();
    let _ = child.wait();
    drop(turn);
    log::info!("genui-local: llama-server {} stopped", child.id());
}

fn alive(child: &mut Child) -> bool {
    matches!(child.try_wait(), Ok(None))
}

fn comes_up(child: &mut Child, me: &Meeting, told: &mpsc::Receiver<()>) -> Result<(), String> {
    let client = http(Duration::from_secs(2))?;
    let started = Instant::now();
    while !me.answers(&client) {
        if !alive(child) {
            return Err("llama-server exited while it started".into());
        }
        if started.elapsed() > START_LIMIT {
            return Err(format!("llama-server did not answer in {} s", START_LIMIT.as_secs()));
        }
        if told.recv_timeout(Duration::from_millis(100)) != Err(RecvTimeoutError::Timeout) {
            return Err("stopped while it started".into());
        }
    }
    log::info!("genui-local: llama-server {} on port {} for {}", child.id(), me.port, me.weights.model.display());
    Ok(())
}

/// The computer's turn: the operating system frees it with the file, also
/// when its process crashes. One for all builds, beside their meeting files.
fn take_turn<E>(meeting: &Path, lock: impl Fn(&File) -> Result<(), E>) -> Result<File, String>
where
    E: std::fmt::Display,
{
    let path = meeting.with_file_name("server.lock");
    let failed = |err: &dyn std::fmt::Display| format!("lock {}: {err}", path.display());
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(|err| failed(&err))?;
    lock(&file).map_err(|err| failed(&err))?;
    Ok(file)
}

impl Server {
    pub fn new(data_dir: &Path, warm: Duration) -> Server {
        Server { data_dir: data_dir.to_path_buf(), warm, mine: Mutex::new(None), program: Box::new(llama_server) }
    }

    /// The [`Meeting`]'s file. Its name carries what two builds must share
    /// to use one server: the runtime and the arguments.
    fn meeting_path(&self) -> PathBuf {
        let mut hash = Sha256::new();
        hash.update(crate::runtime::RUNTIME_DIR);
        for arg in args(&Weights { model: PathBuf::new(), adapter: PathBuf::new() }, 0) {
            hash.update(arg.as_encoded_bytes());
            hash.update([0]);
        }
        let key: String = hash.finalize()[..6].iter().map(|byte| format!("{byte:02x}")).collect();
        crate::store::ui_dir(&self.data_dir).join(format!("server-{key}.json"))
    }

    /// Stop the server if this process started it.
    pub fn stop(&self) {
        if let Some(Mine { until, thread }) = lock(&self.mine).take() {
            drop(until);
            let _ = thread.join();
        }
    }

    /// The computer's server for `weights`; `true` = it was there already.
    /// Only with the turn.
    fn ensure(&self, path: &Path, weights: &Weights, beside_others: bool) -> Result<(Meeting, bool), String> {
        if let Some(there) = Meeting::read(path) {
            if there.weights == *weights && there.answers(&http(Duration::from_secs(2))?) {
                touch(path);
                return Ok((there, true));
            }
            // Its starter sees that and ends it.
            let _ = fs::remove_file(path);
            there.wait_until_gone();
        }
        self.stop();
        if !beside_others {
            room(weights.bytes(), card())?;
        }
        let me = Meeting { port: free_port()?, token: uuid::Uuid::new_v4().simple().to_string(), weights: weights.clone() };
        let mut command = (self.program)(&self.data_dir, weights, me.port)?;
        command
            // The token through the environment, never the command line.
            .env("LLAMA_ARG_API_KEY", &me.token)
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
        let (until, told) = mpsc::channel();
        let (up, ready) = mpsc::channel();
        let (meeting, path, warm) = (me.clone(), path.to_path_buf(), self.warm);
        let thread = std::thread::Builder::new()
            .name("genui-local-server".into())
            .spawn(move || keep(command, &meeting, &path, warm, &told, &up))
            .map_err(|err| format!("start llama-server: {err}"))?;
        *lock(&self.mine) = Some(Mine { until, thread });
        ready.recv().unwrap_or_else(|_| Err("llama-server did not start".into()))?;
        Ok((me, false))
    }

    /// One chat completion with `weights`: the answer's text.
    pub fn complete(&self, weights: &Weights, request: &Completion) -> Result<String, String> {
        let path = self.meeting_path();
        let _turn = take_turn(&path, File::lock)?;
        let (meeting, found) = self.ensure(&path, weights, request.beside_others)?;
        let asked = Instant::now();
        let mut result = ask(&meeting, request, request.timeout);
        if found && matches!(result, Err(Missed::Lost(_))) {
            // Its starter ended (an update, a restart).
            let (meeting, _) = self.ensure(&path, weights, request.beside_others)?;
            result = ask(&meeting, request, request.timeout.saturating_sub(asked.elapsed()));
        }
        if matches!(result, Err(Missed::Late(_))) {
            // A runaway: its starter ends it on the GPU too.
            let _ = fs::remove_file(&path);
        }
        touch(&path);
        result.map_err(|(Missed::Lost(why) | Missed::Late(why) | Missed::Failed(why))| why)
    }
}

fn ask(meeting: &Meeting, request: &Completion, timeout: Duration) -> Result<String, Missed> {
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
    let missed = |err: reqwest::Error| {
        if err.is_timeout() {
            Missed::Late(format!("no answer within {} s", request.timeout.as_secs()))
        } else {
            Missed::Lost(format!("llama-server: {err}"))
        }
    };
    let response = http(timeout)
        .map_err(Missed::Failed)?
        .post(format!("http://127.0.0.1:{}/v1/chat/completions", meeting.port))
        .bearer_auth(&meeting.token)
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()
        .map_err(missed)?;
    let status = response.status();
    let text = response.text().map_err(missed)?;
    if !status.is_success() {
        return Err(Missed::Failed(format!("llama-server answered {status}: {}", text.chars().take(200).collect::<String>())));
    }
    let value: Value = serde_json::from_str(&text).map_err(|err| Missed::Failed(format!("llama-server: {err}")))?;
    let answer = value["choices"][0]["message"]["content"].as_str().map(str::to_string);
    answer.ok_or_else(|| Missed::Failed("llama-server answered no text".into()))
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
    use std::io::{BufRead, BufReader, Read};

    use super::*;

    /// Not a test: the `llama-server` of the tests below, this program
    /// started again. It answers after the milliseconds the view asks for,
    /// with its pid and model.
    #[test]
    fn plays_the_server() {
        let Ok(play) = std::env::var("GENUI_LOCAL_PLAY") else { return };
        let (port, model) = play.split_once(' ').unwrap();
        let token = format!("bearer {}", std::env::var("LLAMA_ARG_API_KEY").unwrap().to_lowercase());
        for stream in TcpListener::bind((Ipv4Addr::LOCALHOST, port.parse().unwrap())).unwrap().incoming() {
            let mut reader = BufReader::new(stream.unwrap());
            let (mut head, mut length) = (String::new(), 0);
            while reader.read_line(&mut head).is_ok_and(|read| read > 2) {}
            let head = head.to_lowercase();
            if let Some(line) = head.lines().find_map(|line| line.strip_prefix("content-length:")) {
                length = line.trim().parse().unwrap();
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let status = if head.contains(&token) { "200 OK" } else { "401 Unauthorized" };
            if let Ok(body) = serde_json::from_slice::<Value>(&body) {
                std::thread::sleep(Duration::from_millis(body["messages"][1]["content"].as_str().unwrap().parse().unwrap()));
            }
            let answer = json!({"choices": [{"message": {"content": format!("{} {model}", std::process::id())}}]}).to_string();
            let _ = write!(reader.get_mut(), "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{answer}", answer.len());
        }
    }

    /// A computer's data dir, and one background process's way to the server.
    struct Computer(PathBuf);

    impl Computer {
        fn new() -> Computer {
            let dir = std::env::temp_dir().join(format!("genui-server-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(crate::store::ui_dir(&dir)).unwrap();
            Computer(dir)
        }

        fn process(&self, warm: Duration) -> Server {
            let program = |_: &Path, weights: &Weights, port: u16| {
                let mut command = Command::new(std::env::current_exe().unwrap());
                command.args(["--exact", "server::tests::plays_the_server"]).env("GENUI_LOCAL_PLAY", format!("{port} {}", weights.model.display()));
                Ok(command)
            };
            Server { data_dir: self.0.clone(), warm, mine: Mutex::new(None), program: Box::new(program) }
        }
    }

    impl Drop for Computer {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const LONG: Duration = Duration::from_secs(60);

    fn view(server: &Server, model: &str, takes: u64, timeout: Duration) -> Result<String, String> {
        let weights = Weights { model: model.into(), adapter: "a.gguf".into() };
        let request = Completion { system: String::new(), user: takes.to_string(), grammar: None, temperature: 0.0, max_tokens: 1, timeout, beside_others: true };
        server.complete(&weights, &request)
    }

    fn until(what: impl Fn() -> bool) {
        let since = Instant::now();
        while !what() {
            assert!(since.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn there(server: &Server) -> Option<Meeting> {
        Meeting::read(&server.meeting_path())
    }

    fn listens(meeting: &Meeting) -> bool {
        TcpStream::connect((Ipv4Addr::LOCALHOST, meeting.port)).is_ok()
    }

    #[test]
    fn two_that_ask_at_once_share_one_server() {
        let computer = Computer::new();
        let (one, other) = (computer.process(LONG), computer.process(LONG));
        let (a, b) = std::thread::scope(|scope| {
            let a = scope.spawn(|| view(&one, "m", 200, LONG).unwrap());
            let b = scope.spawn(|| view(&other, "m", 200, LONG).unwrap());
            (a.join().unwrap(), b.join().unwrap())
        });
        assert_eq!(a, b, "the same pid");
        // The threads that asked are gone, the server is not.
        std::thread::sleep(LOOK * 2);
        assert_eq!(view(&one, "m", 0, LONG).unwrap(), a);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(one.meeting_path()).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn a_view_survives_the_end_of_the_server_s_starter() {
        let computer = Computer::new();
        let (starter, other) = (computer.process(LONG), computer.process(LONG));
        let first = view(&starter, "m", 0, LONG).unwrap();
        let gone = there(&starter).unwrap();
        std::thread::scope(|scope| {
            let second = scope.spawn(|| view(&other, "m", 1500, LONG).unwrap());
            std::thread::sleep(Duration::from_millis(700));
            assert!(!second.is_finished());
            drop(starter);
            assert_ne!(second.join().unwrap(), first);
        });
        assert!(!listens(&gone));
    }

    #[test]
    fn another_model_ends_the_old_server() {
        let computer = Computer::new();
        let (one, other) = (computer.process(LONG), computer.process(LONG));
        view(&one, "m", 0, LONG).unwrap();
        let old = there(&one).unwrap();
        assert!(view(&other, "n", 0, LONG).unwrap().ends_with(" n"));
        assert!(!listens(&old), "before the new one started");
        assert!(listens(&there(&one).unwrap()));
    }

    #[test]
    fn it_leaves_after_everybody_s_last_view() {
        let computer = Computer::new();
        let (starter, other) = (computer.process(Duration::from_secs(2)), computer.process(LONG));
        let first = view(&starter, "m", 0, LONG).unwrap();
        let server = there(&starter).unwrap();
        for takes in [1200, 1200, 2500] {
            assert_eq!(view(&other, "m", takes, LONG).unwrap(), first, "the others' views count, and none is cut off");
        }
        until(|| !listens(&server));
        assert_eq!(there(&starter), None);
    }

    #[test]
    fn a_runaway_is_ended_by_whoever_started_it() {
        let computer = Computer::new();
        let (starter, other) = (computer.process(LONG), computer.process(LONG));
        view(&starter, "m", 0, LONG).unwrap();
        let server = there(&starter).unwrap();
        assert!(view(&other, "m", 60_000, Duration::from_secs(1)).unwrap_err().starts_with("no answer within"));
        until(|| !listens(&server));
    }

    #[test]
    fn a_file_left_by_a_crash_and_a_stranger_on_its_port_are_passed_by() {
        let computer = Computer::new();
        let server = computer.process(LONG);
        let stranger = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = stranger.local_addr().unwrap().port();
        let left = Meeting { port, token: "t".into(), weights: Weights { model: "m".into(), adapter: "a.gguf".into() } };
        left.write(&server.meeting_path()).unwrap();
        assert!(view(&server, "m", 0, LONG).unwrap().ends_with(" m"));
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
