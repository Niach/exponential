//! EXP-1099: the desktop's and the CLI's ONE logger, plus the heartbeat's
//! failure policy both device loops share.
//!
//! * [`RotatingFile`]: a hand-rolled, size-capped appender
//!   (`{data_dir}/logs/<name>`, rotated at [`MAX_LOG_BYTES`] into `.1..=.3`).
//!   A failed open never panics: the logger simply has no file.
//!   #EXP-1892: the logger never writes it on the caller's thread: lines
//!   queue to one writer thread ([`FileSink`]), and a full queue drops lines
//!   instead of waiting, so a stalled disk can no longer freeze the app's
//!   main thread (and with it the heartbeat). A full disk is reported to
//!   `eagent::disk_health` (the doctor's Disk writes row).
//! * [`ExpLogger`]: the `log::Log` both binaries install. File sink, plus an
//!   optional stderr sink (the CLI keeps its `[level] msg` terminal output).
//!   Workspace crates log at the `EXP_LOG` level; third-party crates are
//!   capped at `warn` so the file stays about us.
//! * [`install_panic_hook`]: a panic ALSO lands in the log file (with a
//!   backtrace) before the default hook prints it.
//! * [`HeartbeatHealth`]: warn-level heartbeat failures with the HTTP status,
//!   one `info` on recovery, and the optional-payload back-off: a beat whose
//!   `agentAccounts`/`agentUsage` payload drew a 4xx is followed
//!   by BARE beats, so `last_seen_at` still lands.

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Rotate once the live file would pass 5 MB.
pub const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
/// Rotated files kept beside the live one (`<name>.1` newest … `.3` oldest).
pub const KEEP_ROTATED: usize = 3;

/// `{data_dir}/logs` — every log file lives here.
pub fn logs_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("logs")
}

/// `EXP_LOG` → a level (`trace|debug|info|warn|error|off`, default `info`).
pub fn parse_level(value: Option<&str>) -> log::LevelFilter {
    match value.map(|value| value.trim().to_ascii_lowercase()).as_deref() {
        Some("trace") => log::LevelFilter::Trace,
        Some("debug") => log::LevelFilter::Debug,
        Some("warn") | Some("warning") => log::LevelFilter::Warn,
        Some("error") => log::LevelFilter::Error,
        Some("off") => log::LevelFilter::Off,
        _ => log::LevelFilter::Info,
    }
}

/// The level `EXP_LOG` asks for.
pub fn level_from_env() -> log::LevelFilter {
    parse_level(std::env::var("EXP_LOG").ok().as_deref())
}

// ---------------------------------------------------------------------------
// The rotating file
// ---------------------------------------------------------------------------

struct OpenFile {
    file: File,
    len: u64,
}

/// A size-capped append-only file with numbered rotations.
pub struct RotatingFile {
    path: PathBuf,
    max_bytes: u64,
    keep: usize,
    state: Mutex<Option<OpenFile>>,
}

impl RotatingFile {
    /// Open (creating `path`'s directory) for appending. Never fails: an
    /// unopenable path yields a file that drops every line.
    pub fn open(path: PathBuf, max_bytes: u64, keep: usize) -> Self {
        let state = open_append(&path);
        Self {
            path,
            max_bytes: max_bytes.max(1),
            keep,
            state: Mutex::new(state),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether a file is actually open.
    pub fn is_open(&self) -> bool {
        self.lock().is_some()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<OpenFile>> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Append one line (a trailing newline is added when missing), rotating
    /// first when it would push the file past the cap.
    pub fn write_line(&self, line: &str) {
        let _ = self.try_write_line(line);
    }

    /// [`Self::write_line`] with the write's outcome (no open file = an
    /// error that is not a full disk).
    pub fn try_write_line(&self, line: &str) -> std::io::Result<()> {
        let mut state = self.lock();
        let needed = line.len() as u64 + u64::from(!line.ends_with('\n'));
        if state
            .as_ref()
            .is_some_and(|open| open.len > 0 && open.len + needed > self.max_bytes)
        {
            *state = None; // close before renaming (Windows)
            *state = self.rotate();
        }
        let Some(open) = state.as_mut() else {
            return Err(std::io::Error::other("no log file open"));
        };
        let mut written = open.file.write_all(line.as_bytes());
        if written.is_ok() && !line.ends_with('\n') {
            written = open.file.write_all(b"\n");
        }
        if written.is_ok() {
            open.len += needed;
        }
        written
    }

    /// Shift `.1..keep` up one (dropping the oldest), move the live file to
    /// `.1` and open a fresh one. A failed rename truncates instead, so the
    /// cap holds either way.
    fn rotate(&self) -> Option<OpenFile> {
        if self.keep == 0 {
            return truncate(&self.path);
        }
        let _ = std::fs::remove_file(rotated_path(&self.path, self.keep));
        for index in (1..self.keep).rev() {
            let from = rotated_path(&self.path, index);
            if from.exists() {
                let _ = std::fs::rename(&from, rotated_path(&self.path, index + 1));
            }
        }
        if std::fs::rename(&self.path, rotated_path(&self.path, 1)).is_err() {
            return truncate(&self.path);
        }
        open_append(&self.path)
    }
}

/// `<path>.<index>`.
pub fn rotated_path(path: &Path, index: usize) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{index}"));
    PathBuf::from(name)
}

/// A new log is the user's alone.
fn private() -> OpenOptions {
    #[allow(unused_mut)]
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// Makes a log that another program (the service manager) writes, if it
/// isn't there yet: the user's alone, as ours are.
pub fn make(path: &Path) {
    let _ = open_append(path);
}

fn open_append(path: &Path) -> Option<OpenFile> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ok()?;
    }
    let file = private().create(true).append(true).open(path).ok()?;
    let len = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    Some(OpenFile { file, len })
}

fn truncate(path: &Path) -> Option<OpenFile> {
    let file = private().create(true).write(true).truncate(true).open(path).ok()?;
    Some(OpenFile { file, len: 0 })
}

// ---------------------------------------------------------------------------
// The writer thread (#EXP-1892)
// ---------------------------------------------------------------------------

/// Lines queued before the writer drops new ones (a stalled disk).
const QUEUE_LINES: usize = 4096;
/// How long [`FileSink::flush`] waits for the queue to drain.
const FLUSH_WAIT: Duration = Duration::from_secs(2);

/// Lines handed to the writer and not yet written.
#[derive(Default)]
struct Pending {
    count: Mutex<u64>,
    drained: Condvar,
}

impl Pending {
    fn add(&self, delta: i64) {
        let mut count = self.count.lock().unwrap_or_else(|poison| poison.into_inner());
        *count = count.saturating_add_signed(delta);
        if *count == 0 {
            self.drained.notify_all();
        }
    }
}

/// A [`RotatingFile`] written by its own thread: [`Self::write_line`]
/// only queues, never waits on the disk. A write that never returns (a
/// near-full APFS volume, a dead network mount) stalls that thread alone;
/// the lines logged meanwhile are dropped and counted, and the next line
/// that gets through says how many.
pub struct FileSink {
    path: PathBuf,
    open: bool,
    queue: SyncSender<String>,
    pending: Arc<Pending>,
    dropped: AtomicU64,
}

impl FileSink {
    pub fn new(file: RotatingFile) -> Self {
        Self::with_capacity(file, QUEUE_LINES)
    }

    fn with_capacity(file: RotatingFile, lines: usize) -> Self {
        let path = file.path().to_path_buf();
        let open = file.is_open();
        let (queue, lines) = std::sync::mpsc::sync_channel::<String>(lines);
        let pending = Arc::new(Pending::default());
        let drained = pending.clone();
        let spawned = std::thread::Builder::new().name("exp-log-writer".into()).spawn(move || {
            for line in lines {
                let written = file.try_write_line(&line);
                eagent::disk_health::note("log", &written);
                drained.add(-1);
            }
        });
        if spawned.is_err() {
            // No thread = no file: every line is dropped, never blocks.
            eprintln!("[exponential] could not start the log writer thread: no log file");
        }
        Self { path, open: open && spawned.is_ok(), queue, pending, dropped: AtomicU64::new(0) }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Queue `line`; a full queue drops it.
    pub fn write_line(&self, line: String) {
        let dropped = self.dropped.swap(0, Ordering::Relaxed);
        if dropped > 0 && !self.offer(format!("{} WARN  coding::logging: {dropped} log lines dropped (the log file stalled)", chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ"))) {
            self.dropped.fetch_add(dropped, Ordering::Relaxed);
        }
        if !self.offer(line) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn offer(&self, line: String) -> bool {
        self.pending.add(1);
        match self.queue.try_send(line) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                self.pending.add(-1);
                false
            }
        }
    }

    /// Wait (at most `wait`) until every queued line is written; whether it was.
    pub fn flush(&self, wait: Duration) -> bool {
        let count = self.pending.count.lock().unwrap_or_else(|poison| poison.into_inner());
        let (count, _) = self
            .pending
            .drained
            .wait_timeout_while(count, wait, |count| *count > 0)
            .unwrap_or_else(|poison| poison.into_inner());
        *count == 0
    }
}

// ---------------------------------------------------------------------------
// The logger
// ---------------------------------------------------------------------------

/// Crate roots logged at the full `EXP_LOG` level; everything else is capped
/// at `warn` (gpui, reqwest, … would otherwise fill the file).
const WORKSPACE_TARGETS: &[&str] = &[
    "app",
    "exp_desktop",
    "exponential",
    "exp_cli",
    "ui",
    "coding",
    "api",
    "domain",
    "steer",
    "engine",
    // EXP-1273: the device's computer-use and code-mode servers (#ERR-33:
    // Computer use is epilot + epilot-screen since the `computer` crate).
    "epilot",
    "epilot_screen",
    "codemode",
    "sync",
    "theme",
    "updater",
    "terminal",
    "gpui_markdown_editor",
    // S-3: the voice stack (the speech worker's stderr logs under `talk`).
    "talk",
    "etalk",
    "etalk_engine",
    "etalk_crispasr",
    "etalk_codec",
    // #ERR-33: the IDE's Voice UI (push to talk, calls, meetings, the tray).
    "etalk_gpui",
    // #ARC-63: an ARC's turns (ids and times, never words).
    "backend_arc",
    // #FEED-417: the daemon's host loop and its CI runners (served, held,
    // registered, claimed job), crates of their own since #EXP-2749.
    "runner",
    "ci_runner",
];

fn is_workspace_target(target: &str) -> bool {
    let root = target.split("::").next().unwrap_or(target);
    WORKSPACE_TARGETS.contains(&root)
}

/// #ERR-4: a record with an EMPTY target (gpui-pre-util's `log_err` derives
/// it from a `crates/` path segment, which registry paths lack) is named by
/// its call site: `<crate dir>/src/…/file.rs:<line>`, so the log line and
/// the diagnostics event point at the code that logged it.
pub fn call_site_target(file: Option<&str>, line: Option<u32>, module_path: Option<&str>) -> String {
    let Some(file) = file.filter(|file| !file.is_empty()) else {
        return module_path.filter(|path| !path.is_empty()).unwrap_or("unknown").to_string();
    };
    let parts: Vec<&str> = file.split(['/', '\\']).filter(|part| !part.is_empty()).collect();
    // From the crate directory: the component before the LAST `src`
    // (`~/.cargo/registry/src/<index>/<crate>/src/…` has two).
    let start = parts.iter().rposition(|part| *part == "src").map_or(0, |src| src.saturating_sub(1));
    let short = parts[start..].join("/");
    match line {
        Some(line) => format!("{short}:{line}"),
        None => short,
    }
}

/// The line format: `<UTC ms timestamp> <LEVEL> <target>: <message>`.
pub fn format_line(level: log::Level, target: &str, message: &std::fmt::Arguments<'_>) -> String {
    format!(
        "{} {:<5} {target}: {message}",
        chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ"),
        level.as_str()
    )
}

/// The installed logger: a file sink plus an optional stderr sink.
pub struct ExpLogger {
    level: log::LevelFilter,
    file: Option<FileSink>,
    /// Stderr sink: the formatter and the minimum level it prints.
    stderr: Option<(fn(&log::Record), log::LevelFilter)>,
    /// #LOGS-2: every written record also goes here (diagnostics).
    tap: Option<fn(&log::Record)>,
}

impl ExpLogger {
    pub fn new(level: log::LevelFilter) -> Self {
        Self {
            level,
            file: None,
            stderr: None,
            tap: None,
        }
    }

    /// Add the rotating `{data_dir}/logs/<file_name>` sink.
    pub fn with_file(mut self, data_dir: &Path, file_name: &str) -> Self {
        self.file = Some(FileSink::new(RotatingFile::open(
            logs_dir(data_dir).join(file_name),
            MAX_LOG_BYTES,
            KEEP_ROTATED,
        )));
        self
    }

    /// Echo records at `min` or more severe (and within the logger's level)
    /// through `print`.
    pub fn with_stderr(mut self, print: fn(&log::Record), min: log::LevelFilter) -> Self {
        self.stderr = Some((print, min));
        self
    }

    /// #LOGS-2: hand every written record to `tap` too
    /// (`observability::log_tap`).
    pub fn with_tap(mut self, tap: fn(&log::Record)) -> Self {
        self.tap = Some(tap);
        self
    }

    pub fn level(&self) -> log::LevelFilter {
        self.level
    }

    /// The file this logger writes, when one is open.
    pub fn file_path(&self) -> Option<&Path> {
        self.file.as_ref().filter(|file| file.is_open()).map(FileSink::path)
    }

    /// Write one line to the FILE only (a startup banner that must not reach
    /// an interactive terminal).
    pub fn file_only(&self, level: log::Level, target: &str, message: std::fmt::Arguments<'_>) {
        if let Some(file) = &self.file {
            file.write_line(format_line(level, target, &message));
        }
    }
}

impl log::Log for ExpLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        let cap = if is_workspace_target(metadata.target()) {
            self.level
        } else {
            self.level.min(log::LevelFilter::Warn)
        };
        metadata.level() <= cap
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let named;
        let rebuilt;
        let record = if record.target().is_empty() {
            named = call_site_target(record.file(), record.line(), record.module_path());
            rebuilt = log::Record::builder()
                .args(*record.args())
                .level(record.level())
                .target(&named)
                .file(record.file())
                .line(record.line())
                .module_path(record.module_path())
                .build();
            &rebuilt
        } else {
            record
        };
        if let Some(file) = &self.file {
            file.write_line(format_line(record.level(), record.target(), record.args()));
        }
        if let Some((print, min)) = self.stderr {
            if record.level() <= min {
                print(record);
            }
        }
        if let Some(tap) = self.tap {
            tap(record);
        }
    }

    /// #EXP-1892: wait (bounded) for the writer to land the queued lines.
    fn flush(&self) {
        if let Some(file) = &self.file {
            file.flush(FLUSH_WAIT);
        }
    }
}

/// Install `logger` as THE process logger (leaked: it lives for the process).
/// Returns the installed reference, or `None` when a logger already exists.
pub fn install(logger: ExpLogger) -> Option<&'static ExpLogger> {
    let level = logger.level;
    let logger: &'static ExpLogger = Box::leak(Box::new(logger));
    log::set_logger(logger).ok()?;
    log::set_max_level(level);
    Some(logger)
}

/// A panic payload's message (`&str` / `String` payloads; else a placeholder).
pub fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "non-string panic payload".to_string()
    }
}

/// Route every panic through `log::error!` (location, thread, message and a
/// backtrace) and then the previous hook (stderr), so a panic on a detached
/// task leaves a trace in the log file.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|at| format!("{}:{}", at.file(), at.line()))
            .unwrap_or_else(|| "unknown location".to_string());
        let thread = std::thread::current();
        log::error!(
            // `observability::log_tap` knows it: the words stay in this file.
            target: "coding::panic",
            "panic on thread {:?} at {location}: {}\n{}",
            thread.name().unwrap_or("<unnamed>"),
            panic_message(info.payload()),
            std::backtrace::Backtrace::force_capture()
        );
        // The writer is another thread: land the trace before an abort.
        log::logger().flush();
        previous(info);
    }));
}

// ---------------------------------------------------------------------------
// The heartbeat failure policy (desktop device_sync + CLI daemon)
// ---------------------------------------------------------------------------

/// Beats between warn lines once a failure streak is long (the first
/// [`WARN_FIRST`] failures always warn).
const WARN_EVERY: u32 = 10;
const WARN_FIRST: u32 = 3;
/// The bare-beat stretch after a payload rejection doubles per repeat, up to
/// this many beats (~10 min at 30s).
const MAX_BARE_BEATS: u32 = 20;

/// One device loop's heartbeat health.
#[derive(Debug, Default)]
pub struct HeartbeatHealth {
    /// Consecutive failed beats.
    failures: u32,
    /// Bare beats (no optional payload) still owed.
    bare_beats_left: u32,
    /// Consecutive payload rejections (reset by an accepted FULL beat).
    payload_rejections: u32,
}

impl HeartbeatHealth {
    pub fn new() -> Self {
        Self::default()
    }

    /// Called once per beat: whether this beat may carry the optional
    /// payload (`agentAccounts`/`agentUsage`).
    pub fn begin_beat(&mut self) -> bool {
        if self.bare_beats_left > 0 {
            self.bare_beats_left -= 1;
            false
        } else {
            true
        }
    }

    pub fn failures(&self) -> u32 {
        self.failures
    }

    /// An accepted beat. `carried_optional` = it carried the optional
    /// payload (only such a beat proves the payload is fine again).
    pub fn on_ok(&mut self, tag: &str, carried_optional: bool) {
        if self.failures > 0 {
            log::info!("{tag}: heartbeat recovered after {} failure(s)", self.failures);
        }
        self.failures = 0;
        if carried_optional {
            self.payload_rejections = 0;
        }
    }

    /// A failed beat: log it (warn, damped on long streaks) and, when the
    /// server refused a beat carrying the optional payload with a 4xx, owe
    /// bare beats so `last_seen_at` still lands.
    pub fn on_err(&mut self, tag: &str, err: &api::ApiError, carried_optional: bool) {
        self.failures = self.failures.saturating_add(1);
        let payload_rejected = carried_optional && is_payload_rejection(err);
        let detail = describe_error(err);
        if self.failures <= WARN_FIRST || self.failures % WARN_EVERY == 0 {
            log::warn!(
                "{tag}: heartbeat failed ({} in a row): {detail}{}",
                self.failures,
                if payload_rejected {
                    " — the next beat goes out without the agent/MCP payload"
                } else {
                    ""
                }
            );
        } else {
            log::debug!("{tag}: heartbeat failed ({} in a row): {detail}", self.failures);
        }
        if payload_rejected {
            self.payload_rejections = self.payload_rejections.saturating_add(1);
            let shift = self.payload_rejections.saturating_sub(1).min(5);
            self.bare_beats_left = (1u32 << shift).min(MAX_BARE_BEATS);
        }
    }
}

/// A 4xx that is not 401 (the credential) or 426 (the build): the BODY was
/// refused, and the optional payload is the part that varies.
pub fn is_payload_rejection(err: &api::ApiError) -> bool {
    matches!(err, api::ApiError::Http { status, .. }
        if (400..=499).contains(status) && *status != 401 && *status != 426)
}

/// The failure detail a log line names (status + message).
pub fn describe_error(err: &api::ApiError) -> String {
    match err {
        api::ApiError::Http { status, message } => format!("HTTP {status}: {message}"),
        api::ApiError::Unauthorized => "HTTP 401 (credential rejected)".to_string(),
        api::ApiError::UpgradeRequired => "HTTP 426 (this build is below the server's minimum)".to_string(),
        api::ApiError::Transport { message, offline } => format!(
            "{}: {message}",
            if *offline { "offline" } else { "transport error" }
        ),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "exp-logging-{tag}-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[cfg(unix)]
    #[test]
    fn a_new_log_is_the_users_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("exp-log-mode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mode = |name: &str| std::fs::metadata(dir.join(name)).unwrap().permissions().mode() & 0o777;
        make(&dir.join("service.log"));
        assert!(truncate(&dir.join("other.log")).is_some());
        assert_eq!((mode("service.log"), mode("other.log")), (0o600, 0o600));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotates_past_the_cap_and_keeps_three() {
        let dir = temp_dir("rotate");
        let path = dir.join("logs").join("exponential.log");
        let file = RotatingFile::open(path.clone(), 100, 3);
        assert!(file.is_open());
        // 30-byte lines: 3 per file before the cap.
        for index in 0..3 {
            file.write_line(&format!("line-{index:02} {}", "x".repeat(20)));
        }
        assert!(!rotated_path(&path, 1).exists());
        file.write_line(&format!("line-03 {}", "x".repeat(20)));
        assert!(rotated_path(&path, 1).exists(), "the 4th line rotates");
        let first = std::fs::read_to_string(rotated_path(&path, 1)).unwrap();
        assert!(first.starts_with("line-00"));
        // Enough lines for many rotations.
        for index in 4..40 {
            file.write_line(&format!("line-{index:02} {}", "x".repeat(20)));
        }
        for index in 1..=3 {
            assert!(rotated_path(&path, index).exists(), ".{index} kept");
        }
        assert!(!rotated_path(&path, 4).exists(), "keep=3 drops the oldest");
        let oldest = std::fs::read_to_string(rotated_path(&path, 3)).unwrap();
        assert!(!oldest.contains("line-00"), "the first lines were dropped");
        for candidate in [path.clone(), rotated_path(&path, 1), rotated_path(&path, 2)] {
            let len = std::fs::metadata(&candidate).unwrap().len();
            assert!(len <= 100, "{} is {len} bytes", candidate.display());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn appends_to_an_existing_file_and_counts_its_size() {
        let dir = temp_dir("append");
        let path = dir.join("app.log");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "x".repeat(90)).unwrap();
        let file = RotatingFile::open(path.clone(), 100, 3);
        file.write_line("0123456789012");
        assert!(rotated_path(&path, 1).exists(), "the pre-existing size counts");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "0123456789012\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unopenable_path_never_panics() {
        let dir = temp_dir("blocked");
        std::fs::create_dir_all(&dir).unwrap();
        // A FILE where the logs directory should be.
        std::fs::write(dir.join("logs"), "not a dir").unwrap();
        let logger = ExpLogger::new(log::LevelFilter::Info).with_file(&dir, "exponential.log");
        assert!(logger.file_path().is_none());
        logger.file_only(log::Level::Info, "coding", format_args!("dropped"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #EXP-1892: the MacBook hang. A log write that never returns (here: a
    /// fifo nobody reads, the stand-in for a stalled near-full volume) used
    /// to hold every logging thread, the main one first; now only the
    /// writer waits, the callers return at once, and the lines past the
    /// queue are counted.
    #[cfg(unix)]
    #[test]
    fn a_stalled_log_file_never_blocks_the_caller() {
        use std::os::unix::ffi::OsStrExt as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let dir = temp_dir("stalled");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("exponential.log");
        let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        // A reader that never reads: the pipe fills, then every write blocks.
        let _reader = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(&path).unwrap();
        // #EXP-2063: the pipe is full BEFORE the burst, so the writer's first
        // line already blocks. Left to fill it itself, a writer thread that
        // was not scheduled during the burst wrote its few queued lines into
        // an empty pipe and `flush` read "not stuck".
        {
            use std::io::Write as _;
            let mut filler = OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(&path).unwrap();
            for chunk in [4096, 1] {
                while filler.write(&vec![b'.'; chunk]).is_ok() {}
            }
        }
        let sink = FileSink::with_capacity(RotatingFile::open(path.clone(), MAX_LOG_BYTES, 0), 8);
        assert!(sink.is_open());
        let started = std::time::Instant::now();
        let line = "x".repeat(1024);
        for _ in 0..2_000 {
            sink.write_line(line.clone());
        }
        assert!(started.elapsed() < Duration::from_secs(5), "the caller waited {:?}", started.elapsed());
        assert!(!sink.flush(Duration::from_millis(50)), "the writer is stuck in write(2)");
        assert!(sink.dropped.load(Ordering::Relaxed) > 0, "the lines past the queue are dropped");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn queued_lines_land_in_order_and_flush_waits_for_them() {
        let dir = temp_dir("queued");
        let path = dir.join("exponential.log");
        let sink = FileSink::new(RotatingFile::open(path.clone(), MAX_LOG_BYTES, KEEP_ROTATED));
        for index in 0..100 {
            sink.write_line(format!("line-{index:03}"));
        }
        assert!(sink.flush(FLUSH_WAIT));
        let written = std::fs::read_to_string(&path).unwrap();
        let expected: String = (0..100).map(|index| format!("line-{index:03}\n")).collect();
        assert_eq!(written, expected);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn line_format_names_level_and_target() {
        let line = format_line(log::Level::Warn, "ui::device_sync", &format_args!("hello"));
        let (stamp, rest) = line.split_once(' ').unwrap();
        assert!(stamp.ends_with('Z') && stamp.contains('T') && stamp.contains('.'));
        assert_eq!(rest, "WARN  ui::device_sync: hello");
    }

    #[test]
    fn an_empty_target_is_named_by_its_call_site() {
        let registry = "/home/u/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/gpui-pre-linux-0.3.11/src/linux/x11/client.rs";
        assert_eq!(
            call_site_target(Some(registry), Some(1018), Some("gpui::platform")),
            "gpui-pre-linux-0.3.11/src/linux/x11/client.rs:1018"
        );
        let windows = r"C:\Users\u\.cargo\registry\src\index.crates.io-x\gpui-pre-0.3.11\src\app.rs";
        assert_eq!(call_site_target(Some(windows), None, None), "gpui-pre-0.3.11/src/app.rs");
        assert_eq!(call_site_target(None, Some(3), Some("gpui::x11")), "gpui::x11");
        assert_eq!(call_site_target(None, None, None), "unknown");
    }

    static TAPPED: Mutex<Option<String>> = Mutex::new(None);

    #[test]
    fn the_file_line_and_the_tap_name_an_empty_target_by_its_call_site() {
        use log::Log as _;
        let dir = temp_dir("call-site");
        let logger = ExpLogger::new(log::LevelFilter::Info)
            .with_file(&dir, "exponential.log")
            .with_tap(|record| *TAPPED.lock().unwrap() = Some(record.target().to_string()));
        logger.log(
            &log::Record::builder()
                .args(format_args!("relative URL without a base"))
                .level(log::Level::Error)
                .target("")
                .file(Some("/r/.cargo/registry/src/idx/gpui-pre-linux-0.3.11/src/linux/x11/client.rs"))
                .line(Some(1018))
                .build(),
        );
        let site = "gpui-pre-linux-0.3.11/src/linux/x11/client.rs:1018";
        assert_eq!(TAPPED.lock().unwrap().as_deref(), Some(site));
        logger.flush();
        let written = std::fs::read_to_string(logger.file_path().unwrap()).unwrap();
        assert!(written.contains(&format!("ERROR {site}: relative URL without a base")), "{written}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn third_party_targets_are_capped_at_warn() {
        use log::Log as _;
        let logger = ExpLogger::new(log::LevelFilter::Debug);
        let meta = |level, target| log::Metadata::builder().level(level).target(target).build();
        assert!(logger.enabled(&meta(log::Level::Debug, "ui::device_sync")));
        assert!(logger.enabled(&meta(log::Level::Info, "exponential::commands::daemon")));
        // #FEED-417: a CI runner that is held, or takes a job, says so.
        assert!(logger.enabled(&meta(log::Level::Info, "runner::actions_runner")));
        assert!(logger.enabled(&meta(log::Level::Info, "ci_runner::ecode_jobs")));
        assert!(!logger.enabled(&meta(log::Level::Info, "reqwest::connect")));
        assert!(logger.enabled(&meta(log::Level::Warn, "reqwest::connect")));
        assert!(!logger.enabled(&meta(log::Level::Trace, "coding")));
    }

    /// #ERR-33: Computer use (epilot, epilot-screen) and the IDE's Voice UI
    /// (etalk-gpui) write their info lines, at the targets they log under.
    #[test]
    fn computer_use_and_the_voice_ui_log_their_info_lines() {
        use log::Log as _;
        let logger = ExpLogger::new(log::LevelFilter::Info);
        let meta = |target| log::Metadata::builder().level(log::Level::Info).target(target).build();
        for target in [
            "epilot",
            "epilot::host",
            "epilot::backend::linux",
            "epilot_screen",
            "epilot_screen::capture::linux::portal",
            "etalk_gpui::meeting",
            "etalk_gpui::voice_call",
        ] {
            assert!(logger.enabled(&meta(target)), "{target}'s info lines are dropped");
        }
    }

    /// #ERR-33: every root names a crate of this workspace (its package, lib
    /// or binary name), so a renamed crate leaves no stale root behind:
    /// `computer` outlived its crate, and epilot's info lines were capped.
    #[test]
    fn every_workspace_target_is_a_crate_of_the_workspace() {
        // Not a crate: the speech worker's stderr lines, relayed by the host.
        const RELAYED: &[&str] = &["talk"];
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("crates/");
        let mut names = std::collections::BTreeSet::new();
        for entry in std::fs::read_dir(crates).expect("crates/ lists") {
            let Ok(text) = std::fs::read_to_string(entry.expect("an entry").path().join("Cargo.toml")) else {
                continue;
            };
            let manifest: toml::Table = text.parse().expect("a manifest parses");
            let name = |table: &toml::Value| table.get("name").and_then(|name| name.as_str()).map(|name| name.replace('-', "_"));
            names.extend(manifest.get("package").and_then(name));
            names.extend(manifest.get("lib").and_then(name));
            names.extend(manifest.get("bin").and_then(|bins| bins.as_array()).into_iter().flatten().filter_map(name));
        }
        assert!(names.contains("coding") && names.contains("exp_desktop"), "the walk found the workspace: {names:?}");
        for target in WORKSPACE_TARGETS {
            assert!(names.contains(*target) || RELAYED.contains(target), "`{target}` is no crate of this workspace");
        }
    }

    #[test]
    fn exp_log_parses_like_the_cli() {
        assert_eq!(parse_level(None), log::LevelFilter::Info);
        assert_eq!(parse_level(Some("debug")), log::LevelFilter::Debug);
        assert_eq!(parse_level(Some("TRACE")), log::LevelFilter::Trace);
        assert_eq!(parse_level(Some("warn")), log::LevelFilter::Warn);
        assert_eq!(parse_level(Some("nonsense")), log::LevelFilter::Info);
    }

    fn http(status: u16) -> api::ApiError {
        api::ApiError::Http {
            status,
            message: "Invalid input".to_string(),
        }
    }

    #[test]
    fn a_payload_4xx_makes_the_next_beat_bare_then_resumes() {
        let mut health = HeartbeatHealth::new();
        assert!(health.begin_beat());
        health.on_err("t", &http(400), true);
        assert!(!health.begin_beat(), "the next beat drops the optional payload");
        health.on_ok("t", false);
        assert_eq!(health.failures(), 0);
        assert!(health.begin_beat(), "a landed bare beat resumes the full payload");
        health.on_ok("t", true);
        // A later rejection starts over at one bare beat.
        health.on_err("t", &http(422), true);
        assert!(!health.begin_beat());
        assert!(health.begin_beat());
    }

    #[test]
    fn repeated_payload_rejections_back_off_longer() {
        let mut health = HeartbeatHealth::new();
        let bare_after_rejection = |health: &mut HeartbeatHealth| {
            health.on_err("t", &http(400), true);
            let mut bare = 0;
            while !health.begin_beat() {
                bare += 1;
                health.on_ok("t", false);
            }
            bare
        };
        assert!(health.begin_beat());
        assert_eq!(bare_after_rejection(&mut health), 1);
        assert_eq!(bare_after_rejection(&mut health), 2);
        assert_eq!(bare_after_rejection(&mut health), 4);
        for _ in 0..6 {
            bare_after_rejection(&mut health);
        }
        assert_eq!(bare_after_rejection(&mut health), MAX_BARE_BEATS);
        // An accepted FULL beat clears the streak.
        health.on_ok("t", true);
        assert_eq!(bare_after_rejection(&mut health), 1);
    }

    #[test]
    fn other_failures_keep_the_payload() {
        let mut health = HeartbeatHealth::new();
        for err in [
            api::ApiError::Unauthorized,
            api::ApiError::UpgradeRequired,
            http(401),
            http(426),
            http(500),
            api::ApiError::Transport {
                message: "dns".to_string(),
                offline: true,
            },
        ] {
            health.on_err("t", &err, true);
            assert!(health.begin_beat(), "{err:?} is not a payload rejection");
        }
        // A 4xx on a beat that carried nothing is not the payload's fault.
        health.on_err("t", &http(400), false);
        assert!(health.begin_beat());
        assert_eq!(health.failures(), 7);
    }

    #[test]
    fn describe_names_the_status() {
        assert_eq!(describe_error(&http(400)), "HTTP 400: Invalid input");
        assert!(describe_error(&api::ApiError::Unauthorized).contains("401"));
        assert!(describe_error(&api::ApiError::UpgradeRequired).contains("426"));
    }

    #[test]
    fn panic_messages_extract() {
        let caught = std::panic::catch_unwind(|| panic!("boom {}", 1)).unwrap_err();
        assert_eq!(panic_message(caught.as_ref()), "boom 1");
        let caught = std::panic::catch_unwind(|| panic!("static")).unwrap_err();
        assert_eq!(panic_message(caught.as_ref()), "static");
    }
}
