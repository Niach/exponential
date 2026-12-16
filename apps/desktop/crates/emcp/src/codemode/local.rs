//! #EXP-2285: the built-ins a script reaches besides MCP tools:
//! `tools.local.{sh, read, write, edit, glob, grep}`, the shell and file
//! work Claude's Bash/Read/Edit/Write/Glob/Grep (and Codex's shell) do,
//! implemented HERE in the host, never in the script's worker (which keeps
//! its no-fs, no-network isolation and only ever asks the host for a call).
//!
//! Scope ([`LocalScope`]): the run's worktree. Every path a call names is
//! resolved under it (relative to it, or absolute inside it), symlinks
//! followed, and refused when it lands outside; `.git` is never written.
//! `sh` runs in the worktree (or a directory under it) through the run's
//! [`Shell`]: the launcher hands the run's own environment without its
//! `EXP_*` tokens, and a sandboxed run's shell runs in its sandbox. Every
//! command is killed (its whole process group) at its own timeout, at the
//! script's deadline and at the run's revoke; each stream keeps its first
//! [`OUTPUT_MAX`] bytes (FEED-355: a script reads them, not the model, so
//! the cap is generous; a cut sets `truncated` and `omittedBytes`, and the
//! kept text is an exact prefix: no note is ever spliced into it).
//!
//! Permissions: the same as the agent's own built-ins. Coding sessions run
//! their CLI with approvals bypassed (`argv.rs`, EXP-690), so a script's
//! `sh` asks no one either; what bounds it is the worktree, the run's env
//! and the device's sandbox, exactly as for the agent's own shell.

use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::codemode::catalog::ToolSpec;

/// The server name scripts spell (`tools.local.sh`), and the call log's
/// `local.<tool>` (`script-card.json` `localServer`).
pub const LOCAL_SERVER: &str = "local";

/// `sh`'s own default and ceiling. #EXP-2596: the ceiling is the exec's own
/// ([`crate::codemode::runtime::MAX_TIMEOUT`]), so a call's `timeout_ms` is
/// honoured up to whatever is left of the script's deadline, which always
/// cuts it shorter.
pub const SH_DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
pub const SH_MAX_TIMEOUT: Duration = crate::codemode::runtime::MAX_TIMEOUT;
/// FEED-355: bytes of a stream kept, from its start; the rest is counted in
/// `omittedBytes` (never replaced by a note inside the text).
pub const OUTPUT_MAX: usize = 4 * 1024 * 1024;
/// `read`: lines by default and at most; files above [`FILE_MAX_BYTES`]
/// are refused (read and edit), like a binary file.
const READ_DEFAULT_LINES: usize = 2000;
const READ_MAX_LINES: usize = 20_000;
const FILE_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// `glob`/`grep` answer at most this many entries (`truncated` says more).
const GLOB_MAX: usize = 1000;
const GREP_DEFAULT: usize = 200;
const GREP_MAX: usize = 2000;
/// A grep match line is cut to this many characters.
const GREP_LINE_MAX: usize = 300;
/// grep skips files bigger than this.
const GREP_FILE_MAX: u64 = 4 * 1024 * 1024;
/// #EXP-2297: a write/edit answer's `_meta` key for its change (the file's
/// old and new text), which the dispatcher takes off for the script's
/// report before the script sees the answer.
pub(crate) const CHANGE_META_KEY: &str = "exponential/change";
/// #EXP-2297 (`script-card.json` `editTextMaxBytes`): a change whose old or
/// new text is bigger keeps no text (its row shows, its patch does not).
pub const CHANGE_TEXT_MAX_BYTES: usize = 262_144;

/// How the run's shell is started. The launcher's: the run's own env (no
/// `EXP_*` tokens), the device's sandbox for a sandboxed run.
pub trait Shell: Send + Sync {
    /// A command running `script` under the platform shell in `cwd` (a
    /// directory inside the run's worktree). Stdio is set by the caller.
    fn command(&self, script: &str, cwd: &Path) -> Result<Command, String>;
}

/// The plain shell: `/bin/sh -c` (`cmd /C` on Windows): this process's
/// environment without its `EXP_*` variables, `env_remove` removed, then
/// `env` (the run's own pairs, already without its tokens) on top.
#[derive(Clone, Debug, Default)]
pub struct PlainShell {
    pub env: Vec<(String, String)>,
    pub env_remove: Vec<String>,
}

impl Shell for PlainShell {
    fn command(&self, script: &str, cwd: &Path) -> Result<Command, String> {
        #[cfg(windows)]
        let mut command = {
            let mut command = Command::new("cmd");
            command.arg("/C").arg(script);
            command
        };
        #[cfg(not(windows))]
        let mut command = {
            let mut command = Command::new("/bin/sh");
            command.arg("-c").arg(script);
            command
        };
        command.current_dir(cwd);
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("EXP_") {
                command.env_remove(key);
            }
        }
        for key in &self.env_remove {
            command.env_remove(key);
        }
        for (key, value) in &self.env {
            command.env(key, value);
        }
        Ok(command)
    }
}

/// Where a run's local calls may act.
#[derive(Clone)]
pub struct LocalScope {
    /// The worktree, canonical.
    root: PathBuf,
    shell: Arc<dyn Shell>,
}

impl std::fmt::Debug for LocalScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LocalScope({})", self.root.display())
    }
}

impl LocalScope {
    /// The run's worktree `root` (it must exist) and its shell.
    pub fn new(root: &Path, shell: Arc<dyn Shell>) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|err| format!("{}: {err}", root.display()))?;
        if !root.is_dir() {
            return Err(format!("{} is not a directory", root.display()));
        }
        Ok(Self { root, shell })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `path` (relative to the worktree, or absolute) as a real path inside
    /// it: lexically normalized, its existing part's symlinks resolved, and
    /// refused when the result lies outside.
    fn resolve(&self, path: &str) -> Result<PathBuf, String> {
        let text = path.trim();
        let given = Path::new(if text.is_empty() { "." } else { text });
        let joined = if given.is_absolute() { given.to_path_buf() } else { self.root.join(given) };
        let mut normal = PathBuf::new();
        for component in joined.components() {
            match component {
                Component::ParentDir => {
                    normal.pop();
                }
                Component::CurDir => {}
                other => normal.push(other.as_os_str()),
            }
        }
        // The deepest part that exists, resolved; the rest is appended (it
        // holds no `..` any more, and no link since it does not exist).
        let mut existing = normal.as_path();
        let mut rest = Vec::new();
        let real = loop {
            match existing.canonicalize() {
                Ok(real) => break real,
                Err(_) => {
                    let Some(name) = existing.file_name() else {
                        return Err(format!("{path}: not found"));
                    };
                    rest.push(name.to_os_string());
                    existing = existing.parent().ok_or_else(|| format!("{path}: not found"))?;
                }
            }
        };
        let real = rest.into_iter().rev().fold(real, |acc, name| acc.join(name));
        if !real.starts_with(&self.root) {
            return Err(format!("{path} is outside this session's worktree ({})", self.root.display()));
        }
        Ok(real)
    }

    /// The path as the agent should read it: relative to the worktree.
    fn display(&self, real: &Path) -> String {
        let relative = real.strip_prefix(&self.root).unwrap_or(real);
        let text = relative.to_string_lossy().replace('\\', "/");
        if text.is_empty() { ".".to_string() } else { text }
    }

    fn existing_file(&self, path: &str) -> Result<PathBuf, String> {
        let real = self.resolve(path)?;
        let meta = std::fs::metadata(&real).map_err(|err| format!("{path}: {err}"))?;
        if !meta.is_file() {
            return Err(format!("{path} is not a file"));
        }
        if meta.len() > FILE_MAX_BYTES {
            return Err(format!("{path} is {} bytes; files over {FILE_MAX_BYTES} bytes are not read here", meta.len()));
        }
        Ok(real)
    }

    fn writable(&self, path: &str) -> Result<PathBuf, String> {
        let real = self.resolve(path)?;
        if real == self.root {
            return Err(format!("{path} is the worktree itself"));
        }
        if real.strip_prefix(&self.root).is_ok_and(|inside| inside.components().next().is_some_and(|first| first.as_os_str() == ".git")) {
            return Err(format!("{path} is inside .git; use git through sh"));
        }
        Ok(real)
    }
}

/// The six tools as the catalog lists them.
pub(crate) fn specs() -> Vec<ToolSpec> {
    let spec = |name: &str, description: &str, input_schema: Value| ToolSpec {
        server: LOCAL_SERVER.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        input_schema,
    };
    let path = json!({ "type": "string", "description": "Relative to the worktree, or absolute inside it." });
    vec![
        spec(
            "edit",
            "Replace an exact string in a file. `old` must match exactly once unless `all` is true; a miss names the closest line. Answers {path, replacements}.",
            json!({ "type": "object", "properties": {
                "path": path,
                "old": { "type": "string" },
                "new": { "type": "string" },
                "all": { "type": "boolean", "default": false }
            }, "required": ["path", "old", "new"] }),
        ),
        spec(
            "glob",
            "Files matching a glob (`**/*.rs`), .gitignore respected, sorted. Answers {files, truncated}.",
            json!({ "type": "object", "properties": {
                "pattern": { "type": "string" },
                "path": { "type": "string", "description": "Directory to search, default the worktree." }
            }, "required": ["pattern"] }),
        ),
        spec(
            "grep",
            "Lines matching a regex, .gitignore respected. Answers {matches: [{path, line, text, lineCut?}], truncated}; a line over 300 characters is its first 300 with lineCut: true.",
            json!({ "type": "object", "properties": {
                "pattern": { "type": "string", "description": "A Rust regex." },
                "path": { "type": "string", "description": "File or directory, default the worktree." },
                "glob": { "type": "string", "description": "Only files matching this glob." },
                "ignoreCase": { "type": "boolean", "default": false },
                "limit": { "type": "integer", "default": GREP_DEFAULT, "maximum": GREP_MAX }
            }, "required": ["pattern"] }),
        ),
        spec(
            "read",
            "Read a UTF-8 text file. Answers {path, content, startLine, totalLines, truncated}.",
            json!({ "type": "object", "properties": {
                "path": path,
                "offset": { "type": "integer", "description": "First line, 1-based.", "default": 1 },
                "limit": { "type": "integer", "description": "Lines.", "default": READ_DEFAULT_LINES, "maximum": READ_MAX_LINES }
            }, "required": ["path"] }),
        ),
        spec(
            "sh",
            "Run a shell command in the worktree. Resolves {exitCode, stdout, stderr, timedOut, truncated} whatever the exit code; each stream keeps its first 4 MiB, exact (truncated + omittedBytes {stdout, stderr} when cut; redirect to a file for more). timeout_ms defaults to 120 s and runs up to the script's own deadline.",
            json!({ "type": "object", "properties": {
                "command": { "type": "string" },
                "cwd": { "type": "string", "description": "A directory inside the worktree, default its root." },
                "timeout_ms": { "type": "integer", "default": SH_DEFAULT_TIMEOUT.as_millis() as u64, "maximum": SH_MAX_TIMEOUT.as_millis() as u64 },
                "description": { "type": "string", "description": "What it does, in a few words (the session's feed shows this, never the command)." }
            }, "required": ["command"] }),
        ),
        spec(
            "write",
            "Write a file (created with its directories, or replaced). Answers {path, created, bytes}.",
            json!({ "type": "object", "properties": {
                "path": path,
                "content": { "type": "string" }
            }, "required": ["path", "content"] }),
        ),
    ]
}

/// The tools that change files: their answers' `path` lands in the exec's
/// `changed` list.
pub(crate) fn changes_files(tool: &str) -> bool {
    matches!(tool, "write" | "edit")
}

/// What a local call was ABOUT, for the call log (never a command line,
/// which may carry a secret): `sh`'s `description`, else the command's
/// first word; a file tool's path; glob's and grep's pattern.
pub(crate) fn subject(tool: &str, args: &Value) -> Option<String> {
    let text = |key: &str| args.get(key).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty());
    let subject = match tool {
        "sh" => text("description").map(str::to_string).or_else(|| {
            text("command").and_then(|command| command.split_whitespace().next()).map(|word| {
                word.rsplit('/').next().unwrap_or(word).to_string()
            })
        }),
        "read" | "write" | "edit" => text("path").map(str::to_string),
        "glob" | "grep" => text("pattern").map(str::to_string),
        _ => None,
    }?;
    Some(subject.chars().take(crate::codemode::runtime::SUBJECT_MAX_CHARS).collect::<String>().trim_end().to_string())
}

/// Run one local call. `Ok` = an MCP-shaped answer (`structuredContent`),
/// `Err` = the refusal the script's promise rejects with.
pub(crate) fn call(scope: &LocalScope, tool: &str, args: &Value, deadline: Instant, cancelled: &AtomicBool) -> Result<Value, String> {
    let (answer, change) = match tool {
        "sh" => sh(scope, args, deadline, cancelled).map(|answer| (answer, None)),
        "read" => read(scope, args).map(|answer| (answer, None)),
        "write" => write(scope, args).map(|(answer, change)| (answer, Some(change))),
        "edit" => edit(scope, args).map(|(answer, change)| (answer, Some(change))),
        "glob" => glob(scope, args).map(|answer| (answer, None)),
        "grep" => grep(scope, args).map(|answer| (answer, None)),
        other => Err(format!("tool_unavailable: local.{other} (local has sh, read, write, edit, glob, grep)")),
    }?;
    let mut result = json!({
        "content": [{ "type": "text", "text": answer.to_string() }],
        "structuredContent": answer,
    });
    if let Some(change) = change {
        result["_meta"] = json!({ CHANGE_META_KEY: change });
    }
    Ok(result)
}

/// #EXP-2297: a file change as its answer's `_meta` carries it: the old text
/// (`null` = the call created the file) and the new one, or neither when
/// either is over [`CHANGE_TEXT_MAX_BYTES`] (`{"over": true}`).
fn change_meta(old: Option<&str>, new: &str) -> Value {
    if new.len() > CHANGE_TEXT_MAX_BYTES || old.is_some_and(|old| old.len() > CHANGE_TEXT_MAX_BYTES) {
        return json!({ "over": true });
    }
    json!({ "old": old, "new": new })
}

/// #EXP-2297: the change a write/edit result carries, taken off it (the
/// script never sees it): `Some(None)` = a change over the text cap.
pub(crate) fn take_change(result: &mut Value) -> Option<Option<(Option<String>, String)>> {
    let meta = result.get_mut("_meta")?.as_object_mut()?;
    let change = meta.remove(CHANGE_META_KEY)?;
    if meta.is_empty() {
        result.as_object_mut()?.remove("_meta");
    }
    if change.get("over").and_then(Value::as_bool).unwrap_or(false) {
        return Some(None);
    }
    let new = change.get("new").and_then(Value::as_str)?.to_string();
    let old = change.get("old").and_then(Value::as_str).map(str::to_string);
    Some(Some((old, new)))
}

fn required<'a>(args: &'a Value, key: &str, tool: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).ok_or_else(|| format!("local.{tool}: `{key}` (a string) is required"))
}

fn optional<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str).filter(|text| !text.trim().is_empty())
}

// ------------------------------------------------------------------ sh

/// One stream's bytes: its first [`OUTPUT_MAX`] (FEED-355), the rest
/// counted, never kept and never replaced by a note IN the text.
struct Capture {
    kept: Vec<u8>,
    max: usize,
    dropped: usize,
}

impl Capture {
    fn new(max: usize) -> Self {
        Self { kept: Vec::new(), max, dropped: 0 }
    }

    fn push(&mut self, bytes: &[u8]) {
        let take = (self.max - self.kept.len()).min(bytes.len());
        self.kept.extend_from_slice(&bytes[..take]);
        self.dropped += bytes.len() - take;
    }

    /// The kept bytes as text, and how many bytes of the stream it lacks.
    /// A cut that split a UTF-8 character drops that character's start too
    /// (counted), so the text is a byte-exact prefix of a UTF-8 stream.
    fn text(mut self) -> (String, usize) {
        if self.dropped > 0 {
            if let Err(err) = std::str::from_utf8(&self.kept) {
                if err.error_len().is_none() {
                    self.dropped += self.kept.len() - err.valid_up_to();
                    self.kept.truncate(err.valid_up_to());
                }
            }
        }
        let text = match String::from_utf8(self.kept) {
            Ok(text) => text,
            Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
        };
        (text, self.dropped)
    }
}

fn drain(mut stream: impl std::io::Read + Send + 'static, max: usize) -> mpsc::Receiver<Capture> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut capture = Capture::new(max);
        let mut buffer = [0u8; 8192];
        loop {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => capture.push(&buffer[..n]),
            }
        }
        let _ = tx.send(capture);
    });
    rx
}

fn sh(scope: &LocalScope, args: &Value, deadline: Instant, cancelled: &AtomicBool) -> Result<Value, String> {
    let command = required(args, "command", "sh")?;
    if command.trim().is_empty() {
        return Err("local.sh: `command` is empty".to_string());
    }
    let cwd = match optional(args, "cwd") {
        Some(cwd) => {
            let real = scope.resolve(cwd)?;
            if !real.is_dir() {
                return Err(format!("local.sh: {cwd} is not a directory"));
            }
            real
        }
        None => scope.root.clone(),
    };
    let timeout = args
        .get("timeout_ms")
        .and_then(Value::as_u64)
        .map(Duration::from_millis)
        .unwrap_or(SH_DEFAULT_TIMEOUT)
        .clamp(Duration::from_millis(1), SH_MAX_TIMEOUT);
    let started = Instant::now();
    let until = (started + timeout).min(deadline);
    let mut process = scope.shell.command(command, &cwd)?;
    process.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Its own process group: the kill reaches what the command started.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut process, 0);
    // #EXP-2820: the run's command, never with the app's privacy grants.
    crate::spawn_policy::apply(&mut process).map_err(|err| format!("local.sh: could not start the shell: {err}"))?;
    let mut child = process.spawn().map_err(|err| format!("local.sh: could not start the shell: {err}"))?;
    let stdout = child.stdout.take().map(|stream| drain(stream, OUTPUT_MAX));
    let stderr = child.stderr.take().map(|stream| drain(stream, OUTPUT_MAX));
    let mut wait = Duration::from_millis(2);
    let (status, stopped) = loop {
        match child.try_wait() {
            Ok(Some(status)) => break (Some(status), None),
            Ok(None) => {}
            Err(err) => return Err(format!("local.sh: {err}")),
        }
        let stop = if cancelled.load(Ordering::Acquire) {
            Some("the session ended")
        } else if Instant::now() >= until {
            Some(if until < started + timeout { "the script's deadline passed" } else { "timed out" })
        } else {
            None
        };
        if let Some(why) = stop {
            kill(&mut child);
            break (child.wait().ok(), Some(why));
        }
        std::thread::sleep(wait.min(until.saturating_duration_since(Instant::now())).max(Duration::from_millis(1)));
        wait = (wait * 2).min(Duration::from_millis(50));
    };
    // A grandchild that left the group may still hold a pipe: wait a moment,
    // then answer with what arrived.
    let collect = |rx: Option<mpsc::Receiver<Capture>>| {
        rx.and_then(|rx| rx.recv_timeout(Duration::from_secs(2)).ok()).map(Capture::text).unwrap_or_default()
    };
    let (out, out_cut) = collect(stdout);
    let (err, err_cut) = collect(stderr);
    if let Some(why) = stopped {
        if why == "the session ended" {
            return Err("local.sh: the session ended".to_string());
        }
    }
    let mut answer = json!({
        "exitCode": status.and_then(|status| status.code()),
        "stdout": out,
        "stderr": err,
        "timedOut": stopped.is_some(),
        "truncated": out_cut > 0 || err_cut > 0,
        "ms": started.elapsed().as_millis() as u64,
    });
    // FEED-355: what a cut stream lacks, beside it, never inside it.
    if out_cut > 0 || err_cut > 0 {
        answer["omittedBytes"] = json!({ "stdout": out_cut, "stderr": err_cut });
    }
    if let Some(why) = stopped {
        answer["stopped"] = json!(why);
    }
    Ok(answer)
}

fn kill(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        // SAFETY: a plain syscall on the group this child leads.
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
    }
    let _ = child.kill();
}

// ------------------------------------------------------------------ files

fn read_text(real: &Path, path: &str) -> Result<String, String> {
    let bytes = std::fs::read(real).map_err(|err| format!("{path}: {err}"))?;
    String::from_utf8(bytes).map_err(|_| format!("{path} is not UTF-8 text"))
}

fn read(scope: &LocalScope, args: &Value) -> Result<Value, String> {
    let path = required(args, "path", "read")?;
    let real = scope.existing_file(path)?;
    let text = read_text(&real, path)?;
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
    let limit = args.get("limit").and_then(Value::as_u64).map(|n| n as usize).unwrap_or(READ_DEFAULT_LINES).clamp(1, READ_MAX_LINES);
    let total = text.lines().count();
    let content = if offset == 1 && total <= limit {
        text
    } else {
        text.split_inclusive('\n').skip(offset - 1).take(limit).collect()
    };
    Ok(json!({
        "path": scope.display(&real),
        "content": content,
        "startLine": offset,
        "totalLines": total,
        "truncated": offset - 1 + limit < total,
    }))
}

fn write(scope: &LocalScope, args: &Value) -> Result<(Value, Value), String> {
    let path = required(args, "path", "write")?;
    let content = required(args, "content", "write")?;
    let real = scope.writable(path)?;
    if real.is_dir() {
        return Err(format!("{path} is a directory"));
    }
    let created = !real.exists();
    // #EXP-2297: what the file held, for the script's patch; a file too big
    // or not text keeps no text at all.
    let change = if created {
        change_meta(None, content)
    } else {
        match std::fs::metadata(&real) {
            Ok(meta) if meta.len() <= CHANGE_TEXT_MAX_BYTES as u64 => match std::fs::read(&real).map(String::from_utf8) {
                Ok(Ok(old)) => change_meta(Some(&old), content),
                _ => json!({ "over": true }),
            },
            _ => json!({ "over": true }),
        }
    };
    if let Some(parent) = real.parent() {
        std::fs::create_dir_all(parent).map_err(|err| format!("{path}: {err}"))?;
    }
    std::fs::write(&real, content).map_err(|err| format!("{path}: {err}"))?;
    Ok((json!({ "path": scope.display(&real), "created": created, "bytes": content.len() }), change))
}

fn edit(scope: &LocalScope, args: &Value) -> Result<(Value, Value), String> {
    let path = required(args, "path", "edit")?;
    let old = required(args, "old", "edit")?;
    let new = required(args, "new", "edit")?;
    let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
    if old.is_empty() {
        return Err(format!("local.edit {path}: `old` is empty; use write to create a file"));
    }
    if old == new {
        return Err(format!("local.edit {path}: `old` and `new` are the same"));
    }
    let real = scope.writable(path)?;
    let meta = std::fs::metadata(&real).map_err(|err| format!("{path}: {err}"))?;
    if !meta.is_file() || meta.len() > FILE_MAX_BYTES {
        return Err(format!("{path} is not a text file this can edit"));
    }
    let text = read_text(&real, path)?;
    let (replaced, count) = replace_unique(&text, old, new, all).map_err(|why| format!("local.edit {path}: {why}"))?;
    std::fs::write(&real, &replaced).map_err(|err| format!("{path}: {err}"))?;
    Ok((json!({ "path": scope.display(&real), "replacements": count }), change_meta(Some(&text), &replaced)))
}

/// `old` → `new` in `text`: exactly one match, or every match with `all`;
/// a miss names the closest line, an ambiguous match names its lines.
pub(crate) fn replace_unique(text: &str, old: &str, new: &str, all: bool) -> Result<(String, usize), String> {
    let starts: Vec<usize> = text.match_indices(old).map(|(at, _)| at).collect();
    match starts.len() {
        0 => Err(no_match(text, old)),
        1 => Ok((text.replacen(old, new, 1), 1)),
        n if all => Ok((text.replace(old, new), n)),
        n => {
            let lines: Vec<String> = starts.iter().take(5).map(|at| (text[..*at].matches('\n').count() + 1).to_string()).collect();
            Err(format!(
                "`old` matches {n} times (lines {}{}); add context to make it unique, or pass all: true",
                lines.join(", "),
                if n > 5 { ", …" } else { "" }
            ))
        }
    }
}

/// The refusal for an `old` found nowhere: where it WOULD match with other
/// whitespace, else the line most like its first line.
fn no_match(text: &str, old: &str) -> String {
    let squash = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let wanted = squash(old);
    let lines: Vec<&str> = text.lines().collect();
    let span = old.lines().count().max(1);
    for (index, window) in lines.windows(span.min(lines.len().max(1))).enumerate() {
        if squash(&window.join("\n")) == wanted {
            return format!(
                "`old` was not found; it matches at line {} when whitespace is ignored (re-read the file and copy it exactly)",
                index + 1
            );
        }
    }
    let first = old.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("");
    let best = lines
        .iter()
        .enumerate()
        .map(|(index, line)| (similarity(first, line.trim()), index))
        .filter(|(score, _)| *score > 0.3)
        .max_by(|a, b| a.0.total_cmp(&b.0));
    match best {
        Some((_, index)) => {
            let line: String = lines[index].trim().chars().take(160).collect();
            format!("`old` was not found; the closest line is {}: `{line}`", index + 1)
        }
        None => "`old` was not found and no line is close to it; re-read the file".to_string(),
    }
}

/// Dice coefficient over character bigrams, 0..=1.
fn similarity(a: &str, b: &str) -> f64 {
    let bigrams = |s: &str| -> Vec<(char, char)> {
        let chars: Vec<char> = s.chars().collect();
        chars.windows(2).map(|pair| (pair[0], pair[1])).collect()
    };
    let (a, mut b) = (bigrams(a), bigrams(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let total = a.len() + b.len();
    let mut shared = 0;
    for pair in &a {
        if let Some(at) = b.iter().position(|other| other == pair) {
            b.swap_remove(at);
            shared += 1;
        }
    }
    2.0 * shared as f64 / total as f64
}

// ------------------------------------------------------------------ search

fn walker(base: &Path) -> ignore::Walk {
    ignore::WalkBuilder::new(base)
        .hidden(false)
        .git_ignore(true)
        .git_exclude(true)
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build()
}

fn matcher(pattern: &str) -> Result<(globset::GlobMatcher, bool), String> {
    let glob = globset::GlobBuilder::new(pattern)
        .literal_separator(true)
        .build()
        .map_err(|err| format!("bad glob `{pattern}`: {err}"))?;
    // A pattern without a slash matches a file NAME anywhere (`*.rs`).
    Ok((glob.compile_matcher(), !pattern.contains('/')))
}

fn glob_hit(matcher: &(globset::GlobMatcher, bool), relative: &Path) -> bool {
    if matcher.1 {
        relative.file_name().is_some_and(|name| matcher.0.is_match(name))
    } else {
        matcher.0.is_match(relative)
    }
}

fn glob(scope: &LocalScope, args: &Value) -> Result<Value, String> {
    let pattern = required(args, "pattern", "glob")?;
    let base = scope.resolve(optional(args, "path").unwrap_or("."))?;
    let matcher = matcher(pattern)?;
    let mut files = Vec::new();
    let mut truncated = false;
    for entry in walker(&base).flatten() {
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let relative = entry.path().strip_prefix(&base).unwrap_or(entry.path());
        if glob_hit(&matcher, relative) {
            if files.len() == GLOB_MAX {
                truncated = true;
                break;
            }
            files.push(scope.display(entry.path()));
        }
    }
    files.sort();
    Ok(json!({ "files": files, "truncated": truncated }))
}

fn grep(scope: &LocalScope, args: &Value) -> Result<Value, String> {
    let pattern = required(args, "pattern", "grep")?;
    let regex = regex::RegexBuilder::new(pattern)
        .case_insensitive(args.get("ignoreCase").and_then(Value::as_bool).unwrap_or(false))
        .build()
        .map_err(|err| format!("local.grep: bad regex: {err}"))?;
    let base = scope.resolve(optional(args, "path").unwrap_or("."))?;
    let filter = optional(args, "glob").map(matcher).transpose()?;
    let limit = args.get("limit").and_then(Value::as_u64).map(|n| n as usize).unwrap_or(GREP_DEFAULT).clamp(1, GREP_MAX);
    let mut matches = Vec::new();
    let mut truncated = false;
    'files: for entry in walker(&base).flatten() {
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let relative = entry.path().strip_prefix(&base).unwrap_or(entry.path());
        if filter.as_ref().is_some_and(|filter| !glob_hit(filter, relative)) {
            continue;
        }
        if entry.metadata().map(|meta| meta.len() > GREP_FILE_MAX).unwrap_or(true) {
            continue;
        }
        let Ok(bytes) = std::fs::read(entry.path()) else { continue };
        if bytes.iter().take(8192).any(|byte| *byte == 0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        for (index, line) in text.lines().enumerate() {
            if regex.is_match(line) {
                if matches.len() == limit {
                    truncated = true;
                    break 'files;
                }
                let mut hit = json!({
                    "path": scope.display(entry.path()),
                    "line": index + 1,
                    "text": line.chars().take(GREP_LINE_MAX).collect::<String>(),
                });
                // FEED-355: a cut line says so (its text is an exact prefix).
                if line.chars().nth(GREP_LINE_MAX).is_some() {
                    hit["lineCut"] = json!(true);
                }
                matches.push(hit);
            }
        }
    }
    Ok(json!({ "matches": matches, "truncated": truncated }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("exp-2285-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn scope(dir: &Path) -> LocalScope {
        LocalScope::new(dir, Arc::new(PlainShell::default())).unwrap()
    }

    fn run(scope: &LocalScope, tool: &str, args: Value) -> Result<Value, String> {
        call(scope, tool, &args, Instant::now() + Duration::from_secs(30), &AtomicBool::new(false))
            .map(|answer| answer["structuredContent"].clone())
    }

    /// #EXP-2297: a write or edit result carries the file's old and new
    /// text under a private `_meta` key the dispatcher takes off; a text over
    /// the cap keeps neither.
    #[test]
    fn writes_and_edits_carry_their_change_for_the_report() {
        let dir = scratch("change");
        let scope = scope(&dir);
        let call_with = |tool: &str, args: Value| {
            call(&scope, tool, &args, Instant::now() + Duration::from_secs(30), &AtomicBool::new(false)).unwrap()
        };
        let mut created = call_with("write", json!({ "path": "a.txt", "content": "one\n" }));
        assert_eq!(take_change(&mut created), Some(Some((None, "one\n".to_string()))));
        assert!(created.get("_meta").is_none(), "the script never sees it");
        let mut edited = call_with("edit", json!({ "path": "a.txt", "old": "one", "new": "two" }));
        assert_eq!(take_change(&mut edited), Some(Some((Some("one\n".to_string()), "two\n".to_string()))));
        let mut rewritten = call_with("write", json!({ "path": "a.txt", "content": "three\n" }));
        assert_eq!(take_change(&mut rewritten), Some(Some((Some("two\n".to_string()), "three\n".to_string()))));
        let big = "x".repeat(CHANGE_TEXT_MAX_BYTES + 1);
        let mut over = call_with("write", json!({ "path": "big.txt", "content": big }));
        assert_eq!(take_change(&mut over), Some(None));
        let mut read = call_with("read", json!({ "path": "a.txt" }));
        assert_eq!(take_change(&mut read), None);
        let fixture: Value =
            serde_json::from_str(include_str!("../../../../../../packages/domain-contract/fixtures/script-card.json")).unwrap();
        assert_eq!(fixture["editTextMaxBytes"], json!(CHANGE_TEXT_MAX_BYTES));
        assert_eq!(fixture["editTools"], json!(["edit", "write"]));
        assert!(changes_files("edit") && changes_files("write") && !changes_files("sh"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn paths_resolve_inside_the_worktree_and_refuse_outside() {
        let dir = scratch("paths");
        let scope = scope(&dir);
        std::fs::write(dir.join("a.txt"), "a").unwrap();
        assert!(scope.resolve("a.txt").is_ok());
        assert!(scope.resolve("new/deep/file").is_ok(), "a path that does not exist yet");
        assert!(scope.resolve(&dir.join("a.txt").to_string_lossy()).is_ok(), "absolute inside");
        assert!(scope.resolve("../escape").unwrap_err().contains("outside"));
        assert!(scope.resolve("/etc/passwd").unwrap_err().contains("outside"));
        assert!(scope.resolve("sub/../../escape").unwrap_err().contains("outside"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", dir.join("link")).unwrap();
            assert!(scope.resolve("link/passwd").unwrap_err().contains("outside"), "a link out is followed and refused");
            assert!(run(&scope, "write", json!({ "path": "link/x", "content": "x" })).is_err());
        }
        assert!(run(&scope, "write", json!({ "path": ".git/config", "content": "x" })).unwrap_err().contains(".git"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_write_and_edit_round_trip_with_the_unique_match_rule() {
        let dir = scratch("files");
        let scope = scope(&dir);
        let wrote = run(&scope, "write", json!({ "path": "src/lib.rs", "content": "fn a() {}\nfn b() {}\nfn b() {}\n" })).unwrap();
        assert_eq!(wrote, json!({ "path": "src/lib.rs", "created": true, "bytes": 30 }));
        let read = run(&scope, "read", json!({ "path": "src/lib.rs", "offset": 2, "limit": 1 })).unwrap();
        assert_eq!(read["content"], json!("fn b() {}\n"));
        assert_eq!((read["totalLines"].as_u64(), read["truncated"].as_bool()), (Some(3), Some(true)));
        let ambiguous = run(&scope, "edit", json!({ "path": "src/lib.rs", "old": "fn b() {}", "new": "fn c() {}" })).unwrap_err();
        assert!(ambiguous.contains("2 times") && ambiguous.contains("lines 2, 3"), "{ambiguous}");
        let edited = run(&scope, "edit", json!({ "path": "src/lib.rs", "old": "fn a() {}", "new": "fn z() {}" })).unwrap();
        assert_eq!(edited["replacements"], json!(1));
        let all = run(&scope, "edit", json!({ "path": "src/lib.rs", "old": "fn b", "new": "fn y", "all": true })).unwrap();
        assert_eq!(all["replacements"], json!(2));
        assert_eq!(std::fs::read_to_string(dir.join("src/lib.rs")).unwrap(), "fn z() {}\nfn y() {}\nfn y() {}\n");
        let missed = run(&scope, "edit", json!({ "path": "src/lib.rs", "old": "fn zz() {}", "new": "x" })).unwrap_err();
        assert!(missed.contains("closest line is 1"), "{missed}");
        let spaced = run(&scope, "edit", json!({ "path": "src/lib.rs", "old": "fn  y() {}", "new": "x" })).unwrap_err();
        assert!(spaced.contains("whitespace is ignored"), "{spaced}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn glob_and_grep_respect_gitignore() {
        let dir = scratch("search");
        let scope = scope(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("target")).unwrap();
        std::fs::write(dir.join(".gitignore"), "target/\n").unwrap();
        std::fs::write(dir.join("src/a.rs"), "// TODO one\nfn a() {}\n").unwrap();
        std::fs::write(dir.join("src/b.ts"), "// todo two\n").unwrap();
        std::fs::write(dir.join("target/c.rs"), "// TODO hidden\n").unwrap();
        let found = run(&scope, "glob", json!({ "pattern": "*.rs" })).unwrap();
        assert_eq!(found["files"], json!(["src/a.rs"]));
        let nested = run(&scope, "glob", json!({ "pattern": "src/*.ts" })).unwrap();
        assert_eq!(nested["files"], json!(["src/b.ts"]));
        let hits = run(&scope, "grep", json!({ "pattern": "todo", "ignoreCase": true })).unwrap();
        let mut paths: Vec<&str> = hits["matches"].as_array().unwrap().iter().map(|hit| hit["path"].as_str().unwrap()).collect();
        paths.sort();
        assert_eq!(paths, ["src/a.rs", "src/b.ts"]);
        let only = run(&scope, "grep", json!({ "pattern": "TODO", "glob": "*.rs" })).unwrap();
        assert_eq!(only["matches"], json!([{ "path": "src/a.rs", "line": 1, "text": "// TODO one" }]));
        std::fs::write(dir.join("src/long.md"), format!("LONG {}\n", "x".repeat(400))).unwrap();
        let long = run(&scope, "grep", json!({ "pattern": "LONG" })).unwrap();
        assert_eq!(long["matches"][0]["text"].as_str().unwrap().len(), GREP_LINE_MAX);
        assert_eq!(long["matches"][0]["lineCut"], json!(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn sh_runs_in_the_worktree_with_the_runs_env_and_dies_at_its_timeout() {
        let dir = scratch("sh");
        let shell = PlainShell { env: vec![("KEEP".into(), "y".into())], env_remove: vec!["HOME".into()] };
        let scope = LocalScope::new(&dir, Arc::new(shell)).unwrap();
        let out = run(&scope, "sh", json!({ "command": "pwd; echo ${HOME:-none} $KEEP; echo err >&2; exit 3" })).unwrap();
        assert_eq!(out["exitCode"], json!(3));
        assert_eq!(out["stdout"], json!(format!("{}\nnone y\n", scope.root().display())));
        assert_eq!(out["stderr"], json!("err\n"));
        let started = Instant::now();
        let slow = run(&scope, "sh", json!({ "command": "sleep 30 & sleep 30", "timeout_ms": 300 })).unwrap();
        assert_eq!(slow["timedOut"], json!(true));
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        let cancelled = AtomicBool::new(true);
        assert!(call(&scope, "sh", &json!({ "command": "sleep 5" }), Instant::now() + Duration::from_secs(9), &cancelled).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #EXP-2820: `local.sh` goes through the host's spawn policy (on
    /// macOS the hosts install `eagent::disclaim`, so the run's command never
    /// carries the app's privacy grants). The hook here only marks the env;
    /// other tests' shells may carry the mark too, harmlessly.
    #[cfg(unix)]
    #[test]
    fn sh_goes_through_the_hosts_spawn_policy() {
        crate::spawn_policy::install(|command| {
            command.env("EXP2820_POLICY", "applied");
            Ok(())
        });
        let dir = scratch("sh-policy");
        let out = run(&scope(&dir), "sh", json!({ "command": "echo ${EXP2820_POLICY:-none}" })).unwrap();
        assert_eq!(out["stdout"], json!("applied\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// FEED-355: `base64 -w0` of a 98 KB file came back with
    /// `\n… [248 bytes omitted] …\n` spliced in at 32 KiB. A stream under
    /// the cap comes back byte-exact, with no `omittedBytes`.
    #[cfg(unix)]
    #[test]
    fn sh_stdout_over_32_kib_round_trips_byte_exact() {
        let dir = scratch("sh-exact");
        let scope = scope(&dir);
        // 300 KB of varied lines: past the old 32 KiB head + 96 KiB tail.
        let text: String = (0..20_000).map(|n| format!("{n:05} {}\n", "abcdefghij".repeat(n % 3))).collect();
        assert!(text.len() > 128 * 1024 && text.len() < OUTPUT_MAX);
        std::fs::write(dir.join("big.txt"), &text).unwrap();
        let out = run(&scope, "sh", json!({ "command": "cat big.txt; cat big.txt >&2" })).unwrap();
        assert_eq!(out["stdout"].as_str().unwrap(), text, "stdout byte-exact");
        assert_eq!(out["stderr"].as_str().unwrap(), text, "stderr byte-exact");
        assert_eq!(out["truncated"], json!(false));
        assert!(out.get("omittedBytes").is_none(), "{:?}", out.get("omittedBytes"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// FEED-355: past the cap a stream is an exact PREFIX, `truncated` is
    /// true and `omittedBytes` counts the rest; nothing is spliced in.
    #[cfg(unix)]
    #[test]
    fn sh_output_past_the_cap_is_an_exact_prefix_and_flagged() {
        let dir = scratch("sh-cut");
        let scope = scope(&dir);
        let total = OUTPUT_MAX + 300_000;
        let out = run(&scope, "sh", json!({ "command": format!("head -c {total} /dev/zero | tr '\\0' a") })).unwrap();
        assert_eq!(out["truncated"], json!(true));
        let stdout = out["stdout"].as_str().unwrap();
        assert_eq!(stdout.len(), OUTPUT_MAX);
        assert!(stdout.bytes().all(|byte| byte == b'a'), "no note spliced into the data");
        assert_eq!(out["omittedBytes"], json!({ "stdout": total - OUTPUT_MAX, "stderr": 0 }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_capture_keeps_an_exact_prefix_and_never_splits_a_character() {
        let mut capture = Capture::new(8);
        capture.push(b"abcdef");
        capture.push(b"gh");
        assert_eq!(capture.text(), ("abcdefgh".to_string(), 0), "exactly the cap: nothing cut");
        let mut capture = Capture::new(8);
        capture.push(b"abcdef");
        capture.push(b"ghijk");
        assert_eq!(capture.text(), ("abcdefgh".to_string(), 3));
        // `é` is 2 bytes; a cut through it drops its first byte too.
        let mut capture = Capture::new(8);
        capture.push("abcdefgé!".as_bytes());
        assert_eq!(capture.text(), ("abcdefg".to_string(), 3));
    }

    /// #EXP-2596: a call's own timeout_ms is honoured past the old 120 s
    /// default and 600 s ceiling, up to the exec's own maximum; the script's
    /// deadline still cuts it, and says so.
    #[cfg(unix)]
    #[test]
    fn sh_honours_its_timeout_up_to_the_scripts_deadline() {
        assert_eq!(SH_MAX_TIMEOUT, crate::codemode::runtime::MAX_TIMEOUT);
        let spec = specs().into_iter().find(|spec| spec.name == "sh").unwrap();
        assert_eq!(spec.input_schema["properties"]["timeout_ms"]["maximum"], json!(1_800_000));
        let dir = scratch("sh-deadline");
        let scope = scope(&dir);
        let long = run(&scope, "sh", json!({ "command": "echo ok", "timeout_ms": 1_200_000 })).unwrap();
        assert_eq!((long["stdout"].as_str(), long["timedOut"].as_bool()), (Some("ok\n"), Some(false)));
        let started = Instant::now();
        let cut = call(
            &scope,
            "sh",
            &json!({ "command": "sleep 30", "timeout_ms": 1_200_000 }),
            Instant::now() + Duration::from_millis(300),
            &AtomicBool::new(false),
        )
        .unwrap()["structuredContent"]
            .clone();
        assert_eq!(cut["timedOut"], json!(true));
        assert_eq!(cut["stopped"], json!("the script's deadline passed"));
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        let own = run(&scope, "sh", json!({ "command": "sleep 30", "timeout_ms": 200 })).unwrap();
        assert_eq!(own["stopped"], json!("timed out"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn subjects_never_carry_a_command_line() {
        assert_eq!(subject("sh", &json!({ "command": "/usr/bin/curl -H 'Authorization: x' u" })), Some("curl".into()));
        assert_eq!(subject("sh", &json!({ "command": "cargo test", "description": "Run tests" })), Some("Run tests".into()));
        assert_eq!(subject("edit", &json!({ "path": "src/a.rs", "old": "x" })), Some("src/a.rs".into()));
        assert_eq!(subject("grep", &json!({ "pattern": "TODO" })), Some("TODO".into()));
        assert_eq!(subject("sh", &json!({})), None);
    }
}
