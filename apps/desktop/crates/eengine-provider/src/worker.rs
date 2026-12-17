//! Running a job: in a worker process (the sandbox: one process per call,
//! an empty environment, its heap capped by [`CappedAlloc`], killed on
//! timeout) or in process (tests only: no memory cap, no crash isolation).

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::alloc::{GlobalAlloc, Layout, System};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::engine::{self, CallError, HostLink, Link};
use crate::error::{Failure, FailureKind, HostError};
use crate::host::{HostSide, Reply};
use crate::rpc::{self, Done, Job, Message};

/// How a job ended.
pub type Outcome = Result<Done, Failure>;

/// Where jobs run.
#[derive(Debug, Clone)]
pub enum Runner {
    /// A worker process `program` speaking [`rpc`] on stdio
    /// (`eengine-provider-worker`).
    Process { program: PathBuf },
    /// In this process: for tests only. No memory cap and no isolation; a
    /// call still ends at its deadline (the script thread is left to stop
    /// at its own wall-clock limit).
    InProcess,
}

impl Runner {
    pub fn process(program: impl Into<PathBuf>) -> Self {
        Runner::Process { program: program.into() }
    }

    /// Runs a job against the host side.
    pub fn run(&self, job: &Job, host: &mut HostSide<'_>) -> Outcome {
        match self {
            Runner::InProcess => in_process::run(job, host),
            Runner::Process { program } => run_process(Command::new(program), job, host),
        }
    }
}

/// What the worker writes to stderr when its heap would pass the cap.
pub const OUT_OF_MEMORY: &str = "eengine-provider-worker: out of memory";

static LIVE: AtomicUsize = AtomicUsize::new(0);
static CAP: AtomicUsize = AtomicUsize::new(0);
static OVER: AtomicBool = AtomicBool::new(false);

/// The worker binary's allocator: the system's, with the live heap counted
/// and capped at the job's `max_memory_mb` (0 = no cap yet). Past the cap
/// the worker says [`OUT_OF_MEMORY`] on stderr and exits, on every
/// platform and between any two polls of the host's watchdog.
pub struct CappedAlloc;

impl CappedAlloc {
    fn grow(size: usize) {
        let live = LIVE.fetch_add(size, Ordering::Relaxed) + size;
        let cap = CAP.load(Ordering::Relaxed);
        if cap != 0 && live > cap && !OVER.swap(true, Ordering::Relaxed) {
            use std::io::Write as _;
            let _ = std::io::stderr().write_all(OUT_OF_MEMORY.as_bytes());
            std::process::exit(97);
        }
    }
}

unsafe impl GlobalAlloc for CappedAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        Self::grow(layout.size());
        // SAFETY: the caller's contract, passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        Self::grow(layout.size());
        // SAFETY: as above.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if new_size > layout.size() {
            Self::grow(new_size - layout.size());
        } else {
            LIVE.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
        }
        // SAFETY: as above.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// The worker's end: serves one job over stdin/stdout and returns the exit
/// code. Nothing else may write to stdout.
pub fn worker_main() -> i32 {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = stdin.lock();
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return 2;
    }
    let job = serde_json::from_str::<Message>(&line).ok().filter(|m| m.method.as_deref() == Some("run")).and_then(|m| m.params).and_then(|p| serde_json::from_value::<Job>(p).ok());
    let Some(job) = job else {
        let _ = stdout.lock().write_all(Message::err(rpc::RUN_ID, -32600, "expected a run request".into(), None).line().as_bytes());
        return 2;
    };
    drop(line);
    // From here the heap is capped (CappedAlloc, when the binary uses it).
    let _ = std::io::stderr().write_all(b"");
    CAP.store(usize::try_from(job.limits.max_memory_mb.saturating_mul(1 << 20)).unwrap_or(usize::MAX), Ordering::Relaxed);
    let stdio = Rc::new(RefCell::new(StdioLink { reader: Box::new(reader), writer: Box::new(stdout.lock()), next_id: 1 }));
    let link: Link = stdio.clone();
    let reply = match engine::execute(&job, &link) {
        Ok(done) => Message::ok(rpc::RUN_ID, serde_json::to_value(done).unwrap_or(Value::Null)),
        Err(f) => Message::err(rpc::RUN_ID, rpc::RUN_FAILED, f.to_string(), serde_json::to_value(&f).ok()),
    };
    drop(link);
    stdio.borrow_mut().send(&reply);
    0
}

struct StdioLink {
    reader: Box<dyn BufRead>,
    writer: Box<dyn Write>,
    next_id: u64,
}

impl StdioLink {
    fn send(&mut self, m: &Message) -> bool {
        self.writer.write_all(m.line().as_bytes()).is_ok() && self.writer.flush().is_ok()
    }
}

impl HostLink for StdioLink {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, CallError> {
        let id = self.next_id;
        self.next_id += 1;
        if !self.send(&Message::request(id, method, params)) {
            return Err(CallError::Abort("the host is gone".into()));
        }
        let mut line = String::new();
        if self.reader.read_line(&mut line).unwrap_or(0) == 0 {
            return Err(CallError::Abort("the host is gone".into()));
        }
        let m: Message = serde_json::from_str(&line).map_err(|e| CallError::Abort(format!("bad host message: {e}")))?;
        if m.id != Some(id) {
            return Err(CallError::Abort("the host answered another call".into()));
        }
        match (m.result, m.error) {
            (_, Some(e)) => Err(CallError::Host(e.data.and_then(|d| serde_json::from_value::<HostError>(d).ok()).unwrap_or_else(|| HostError::new(crate::ErrorKind::Host, e.message)))),
            (Some(v), None) => Ok(v),
            (None, None) => Ok(Value::Null),
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(&Message::notification(method, params));
    }
}

mod in_process {
    //! The engine's closures must be `'static`, the host side is not: the
    //! script runs on a second thread that speaks [`rpc`] over channels and
    //! this thread serves its calls, the same protocol as a process.

    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc::{channel, Receiver, Sender};

    use serde_json::Value;

    use super::{CallError, Done, Failure, FailureKind, HostLink, HostSide, Job, Link, Outcome, Reply};
    use crate::engine;
    use crate::error::HostError;

    enum Up {
        Call(String, Value),
        Notify(String, Value),
        Done(Result<Done, Failure>),
    }

    enum Down {
        Value(Value),
        Error(HostError),
        Stop,
    }

    struct ChanLink {
        up: Sender<Up>,
        down: Receiver<Down>,
    }

    impl HostLink for ChanLink {
        fn call(&mut self, method: &str, params: Value) -> Result<Value, CallError> {
            if self.up.send(Up::Call(method.into(), params)).is_err() {
                return Err(CallError::Abort("the host is gone".into()));
            }
            match self.down.recv() {
                Ok(Down::Value(v)) => Ok(v),
                Ok(Down::Error(e)) => Err(CallError::Host(e)),
                Ok(Down::Stop) | Err(_) => Err(CallError::Abort("the host ended the call".into())),
            }
        }

        fn notify(&mut self, method: &str, params: Value) {
            let _ = self.up.send(Up::Notify(method.into(), params));
        }
    }

    pub(super) fn run(job: &Job, host: &mut HostSide<'_>) -> Outcome {
        let (up_tx, up_rx) = channel();
        let (down_tx, down_rx) = channel();
        let job = job.clone();
        let script = std::thread::spawn(move || {
            let done_tx = up_tx.clone();
            let link: Link = Rc::new(RefCell::new(ChanLink { up: up_tx, down: down_rx }));
            let r = engine::execute(&job, &link);
            let _ = done_tx.send(Up::Done(r));
        });
        let deadline = host.deadline + std::time::Duration::from_secs(2);
        let outcome = loop {
            let wait = deadline.saturating_duration_since(std::time::Instant::now());
            let m = match up_rx.recv_timeout(wait) {
                Ok(m) => m,
                // Left to stop at its own wall-clock limit.
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return Err(Failure::limit("timeout", "the script did not stop in time")),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break Err(Failure::new(FailureKind::Crashed, "the script thread ended")),
            };
            match m {
                Up::Call(method, params) => match host.dispatch(&method, &params) {
                    Reply::Value(v) => {
                        let _ = down_tx.send(Down::Value(v));
                    }
                    Reply::Error(e) => {
                        let _ = down_tx.send(Down::Error(e));
                    }
                    Reply::Stop(f) => {
                        let _ = down_tx.send(Down::Stop);
                        break Err(f);
                    }
                },
                Up::Notify(method, params) => {
                    if method == "log" {
                        if let Some(f) = host.log(&params) {
                            break Err(f);
                        }
                    }
                }
                Up::Done(r) => break r,
            }
        };
        drop(down_tx);
        drop(up_rx);
        // A stopped script ends at its next host call or operation check.
        let _ = script;
        outcome
    }
}

/// The resident memory of a process in KiB, where the platform tells
/// (Linux `/proc`, else `ps`; None on Windows).
fn rss_kib(pid: u32) -> Option<u64> {
    if let Ok(s) = std::fs::read_to_string(format!("/proc/{pid}/status")) {
        return s.lines().find_map(|l| l.strip_prefix("VmRSS:")).and_then(|v| v.split_whitespace().next()?.parse().ok());
    }
    if cfg!(windows) {
        return None;
    }
    let out = Command::new("/bin/ps").args(["-o", "rss=", "-p", &pid.to_string()]).stderr(Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

enum Line {
    Text(String),
    TooLong,
}

fn kill(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn write_line(stdin: &mut ChildStdin, m: &Message) -> bool {
    stdin.write_all(m.line().as_bytes()).is_ok() && stdin.flush().is_ok()
}

/// Runs a job in a worker process with an empty environment.
pub fn run_process(mut cmd: Command, job: &Job, host: &mut HostSide<'_>) -> Outcome {
    let crashed = |m: String| Failure::new(FailureKind::Crashed, m);
    cmd.env_clear();
    // Windows processes need SystemRoot to load their system DLLs.
    if cfg!(windows) {
        if let Some(root) = std::env::var_os("SystemRoot") {
            cmd.env("SystemRoot", root);
        }
    }
    let no_start = |e: std::io::Error| crashed(format!("cannot start the worker: {e}"));
    cmd.current_dir(std::env::temp_dir()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    crate::spawn_policy::apply(&mut cmd, true).map_err(no_start)?;
    let mut child = cmd.spawn().map_err(no_start)?;
    let pid = child.id();
    let mut stdin = child.stdin.take().expect("piped");
    let stdout = child.stdout.take().expect("piped");
    let mut stderr = child.stderr.take().expect("piped");
    let err_tail = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stderr).take(64 << 10).read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    });
    // At most two lines wait: a flood of lines blocks the worker's own
    // writes instead of the host's memory.
    let (tx, rx) = mpsc::sync_channel(2);
    std::thread::spawn(move || {
        let mut r = BufReader::new(stdout);
        loop {
            let mut buf = Vec::new();
            match (&mut r).take(rpc::MAX_LINE as u64 + 1).read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) if buf.len() > rpc::MAX_LINE => {
                    let _ = tx.send(Line::TooLong);
                    break;
                }
                Ok(_) => {
                    if tx.send(Line::Text(String::from_utf8_lossy(&buf).into_owned())).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let request = Message::request(rpc::RUN_ID, "run", serde_json::to_value(job).unwrap_or(Value::Null));
    if !write_line(&mut stdin, &request) {
        kill(&mut child);
        return Err(crashed(format!("the worker did not start: {}", err_tail.join().unwrap_or_default())));
    }
    let limits = *host.limits();
    // The worker stops itself on time; the host waits a grace period.
    let deadline = host.deadline + Duration::from_secs(2);
    let max_kib = limits.max_memory_mb.saturating_mul(1024);
    let mut last_rss = Instant::now();
    let outcome = loop {
        let now = Instant::now();
        if now >= deadline {
            kill(&mut child);
            break Err(Failure::limit("timeout", "the worker did not stop in time"));
        }
        if now.duration_since(last_rss) >= Duration::from_millis(100) {
            last_rss = now;
            if rss_kib(pid).is_some_and(|k| k > max_kib) {
                kill(&mut child);
                break Err(Failure::limit("memory", format!("the worker used more than {} MiB", limits.max_memory_mb)));
            }
        }
        let line = match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Line::Text(l)) => l,
            Ok(Line::TooLong) => {
                kill(&mut child);
                break Err(Failure::new(FailureKind::Protocol, "a message longer than allowed"));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let status = child.wait().map(|s| s.to_string()).unwrap_or_default();
                break Err(crashed(format!("the worker exited ({status})")));
            }
        };
        let Ok(m) = serde_json::from_str::<Message>(&line) else {
            kill(&mut child);
            break Err(Failure::new(FailureKind::Protocol, "not JSON-RPC"));
        };
        match (m.id, m.method) {
            (None, Some(method)) => {
                if method == "log" {
                    if let Some(f) = host.log(&m.params.unwrap_or(Value::Null)) {
                        kill(&mut child);
                        break Err(f);
                    }
                }
            }
            (Some(id), Some(method)) if id != rpc::RUN_ID => {
                let reply = match host.dispatch(&method, &m.params.unwrap_or(Value::Null)) {
                    Reply::Value(v) => Message::ok(id, v),
                    Reply::Error(e) => Message::err(id, rpc::HOST_ERROR, e.to_string(), serde_json::to_value(&e).ok()),
                    Reply::Stop(f) => {
                        kill(&mut child);
                        break Err(f);
                    }
                };
                if !write_line(&mut stdin, &reply) {
                    kill(&mut child);
                    break Err(crashed("the worker stopped reading".into()));
                }
            }
            (Some(rpc::RUN_ID), None) => {
                let _ = child.wait();
                break match (m.result, m.error) {
                    (Some(v), None) => serde_json::from_value::<Done>(v).map_err(|e| Failure::new(FailureKind::Protocol, e.to_string())),
                    (_, Some(e)) => Err(e.data.and_then(|d| serde_json::from_value::<Failure>(d).ok()).unwrap_or_else(|| Failure::new(FailureKind::Script, e.message))),
                    (None, None) => Err(Failure::new(FailureKind::Protocol, "an empty run result")),
                };
            }
            _ => {
                kill(&mut child);
                break Err(Failure::new(FailureKind::Protocol, "an unexpected message"));
            }
        }
    };
    drop(stdin);
    let tail = err_tail.join().unwrap_or_default();
    outcome.map_err(|mut f| {
        if tail.contains(OUT_OF_MEMORY) {
            return Failure::limit("memory", format!("the worker's heap passed {} MiB", limits.max_memory_mb));
        }
        if f.kind == FailureKind::Crashed && !tail.trim().is_empty() {
            f.message = format!("{}: {}", f.message, host.redact(tail.trim()));
        }
        f
    })
}
