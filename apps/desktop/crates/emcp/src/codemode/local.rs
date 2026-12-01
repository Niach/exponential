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
//! script's deadline and at the run's revoke; its output is cut at
//! [`OUTPUT_HEAD`] + [`OUTPUT_TAIL`] bytes per stream.
//!
//! Permissions: the same as the agent's own built-ins. Coding sessions run
//! their CLI with approvals bypassed (`argv.rs`, EXP-690), so a script's
//! `sh` asks no one either; what bounds it is the worktree, the run's env
//! and the device's sandbox, exactly as for the agent's own shell.

use std::io::Read as _;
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

/// `sh`'s own default and ceiling (the script's deadline cuts it shorter).
pub const SH_DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
pub const SH_MAX_TIMEOUT: Duration = Duration::from_secs(600);
/// Bytes of a stream kept from its start and from its end; the middle is
/// replaced by a note.
pub const OUTPUT_HEAD: usize = 32 * 1024;
pub const OUTPUT_TAIL: usize = 96 * 1024;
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
            "Lines matching a regex, .gitignore respected. Answers {matches: [{path, line, text}], truncated}.",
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
            "Run a shell command in the worktree. Resolves {exitCode, stdout, stderr, timedOut, truncated} whatever the exit code.",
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
    let answer = match tool {
        "sh" => sh(scope, args, deadline, cancelled),
        "read" => read(scope, args),
        "write" => write(scope, args),
        "edit" => edit(scope, args),
        "glob" => glob(scope, args),
        "grep" => grep(scope, args),
        other => Err(format!("tool_unavailable: local.{other} (local has sh, read, write, edit, glob, grep)")),
    }?;
    Ok(json!({
        "content": [{ "type": "text", "text": answer.to_string() }],
        "structuredContent": answer,
    }))
}

fn required<'a>(args: &'a Value, key: &str, tool: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).ok_or_else(|| format!("local.{tool}: `{key}` (a string) is required"))
}

fn optional<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str).filter(|text| !text.trim().is_empty())
}

// ------------------------------------------------------------------ sh

/// One stream's bytes: the first [`OUTPUT_HEAD`], the last [`OUTPUT_TAIL`].
struct Capture {
    head: Vec<u8>,
    tail: std::collections::VecDeque<u8>,
    dropped: usize,
}

impl Capture {
    fn new() -> Self {
        Self { head: Vec::new(), tail: std::collections::VecDeque::new(), dropped: 0 }
    }

    fn push(&mut self, mut bytes: &[u8]) {
        let room = OUTPUT_HEAD - self.head.len();
        if room > 0 {
            let take = room.min(bytes.len());
            self.head.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
        }
        self.tail.extend(bytes);
        while self.tail.len() > OUTPUT_TAIL {
            let over = self.tail.len() - OUTPUT_TAIL;
            self.tail.drain(..over);
            self.dropped += over;
        }
    }

    fn text(self) -> (String, bool) {
        let mut text = String::from_utf8_lossy(&self.head).into_owned();
        if self.dropped > 0 {
            text.push_str(&format!("\n… [{} bytes omitted] …\n", self.dropped));
        }
        let tail: Vec<u8> = self.tail.into_iter().collect();
        text.push_str(&String::from_utf8_lossy(&tail));
        (text, self.dropped > 0)
    }
}

fn drain(mut stream: impl std::io::Read + Send + 'static) -> mpsc::Receiver<Capture> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut capture = Capture::new();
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
    let mut child = process.spawn().map_err(|err| format!("local.sh: could not start the shell: {err}"))?;
    let stdout = child.stdout.take().map(drain);
    let stderr = child.stderr.take().map(drain);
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
    Ok(json!({
        "exitCode": status.and_then(|status| status.code()),
        "stdout": out,
        "stderr": err,
        "timedOut": stopped.is_some(),
        "truncated": out_cut || err_cut,
        "ms": started.elapsed().as_millis() as u64,
    }))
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

fn write(scope: &LocalScope, args: &Value) -> Result<Value, String> {
    let path = required(args, "path", "write")?;
    let content = required(args, "content", "write")?;
    let real = scope.writable(path)?;
    if real.is_dir() {
        return Err(format!("{path} is a directory"));
    }
    let created = !real.exists();
    if let Some(parent) = real.parent() {
        std::fs::create_dir_all(parent).map_err(|err| format!("{path}: {err}"))?;
    }
    std::fs::write(&real, content).map_err(|err| format!("{path}: {err}"))?;
    Ok(json!({ "path": scope.display(&real), "created": created, "bytes": content.len() }))
}

fn edit(scope: &LocalScope, args: &Value) -> Result<Value, String> {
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
    std::fs::write(&real, replaced).map_err(|err| format!("{path}: {err}"))?;
    Ok(json!({ "path": scope.display(&real), "replacements": count }))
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
                matches.push(json!({
                    "path": scope.display(entry.path()),
                    "line": index + 1,
                    "text": line.chars().take(GREP_LINE_MAX).collect::<String>(),
                }));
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
        let big = run(&scope, "sh", json!({ "command": "head -c 300000 /dev/zero | tr '\\0' a" })).unwrap();
        assert_eq!(big["truncated"], json!(true));
        assert!(big["stdout"].as_str().unwrap().len() < OUTPUT_HEAD + OUTPUT_TAIL + 100);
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
