//! The keeper's real merge tool (#EDE-316 slice 2): `keepassxc-cli merge
//! --same-credentials <target> <source>` (conflict copies have the main
//! file's credentials), `--dry-run` for [`MergeTool::dry_run`].
//!
//! - The password goes to the child's stdin only, followed by a line break,
//!   then stdin is closed; it is never in argv, the environment, a log or
//!   an error text, and the buffer is zeroed. An empty password with a key
//!   file runs with `--no-password`.
//! - The child gets a fixed environment (`LC_ALL=C`, `LANGUAGE=en`, a
//!   `PATH` of system folders, `HOME` and the XDG folders pointing nowhere so
//!   no configuration is read), the binary's absolute path resolved once,
//!   and a time limit after which that child, and only it, is killed.
//! - Below 2.7.10 (no `--dry-run`) the tool is [`Unusable`] instead of
//!   merging blind.
//! - The report ([`report`]): the CLI's English change list ([`output`]),
//!   read strictly, checked against each file's titles, groups, times and
//!   deleted objects ([`xml`], from `export -f xml` on a pipe, values
//!   dropped unread). Errors are mapped to fixed texts; stderr is never
//!   repeated.

pub mod output;
pub mod report;
pub mod xml;

use std::{
    ffi::OsString,
    fmt,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

use zeroize::Zeroizing;

use super::keeper::{Credentials, MergeError, MergeTool, Report};

/// The oldest version with `merge --dry-run`.
pub const MIN_VERSION: Version = Version(2, 7, 10);
/// Where the binary is looked for, in order; never through `PATH`.
pub const SEARCH: &[&str] = &["/usr/bin/keepassxc-cli", "/usr/local/bin/keepassxc-cli"];
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
/// The change list is short; more than this is not a merge's output.
const MAX_STDOUT: u64 = 16 * 1024 * 1024;
const MAX_STDERR: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// `keepassxc-cli 2.8.0` (or the bare number; a suffix such as
    /// `-snapshot` after the third part is ignored).
    pub fn parse(text: &str) -> Option<Self> {
        let word = text.split_whitespace().last()?;
        let mut parts = word.splitn(3, '.');
        let mut number = |all: bool| -> Option<u32> {
            let part = parts.next()?;
            let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
            (!digits.is_empty() && (!all || digits.len() == part.len())).then(|| digits.parse().ok()).flatten()
        };
        Some(Self(number(true)?, number(true)?, number(false)?))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// Why there is no usable `keepassxc-cli`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unusable {
    NotFound,
    NotAbsolute(PathBuf),
    /// `--version` failed or printed something else.
    Probe(String),
    TooOld(Version),
}

impl fmt::Display for Unusable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("keepassxc-cli is not installed"),
            Self::NotAbsolute(p) => write!(f, "{} is not an absolute path", p.display()),
            Self::Probe(why) => write!(f, "keepassxc-cli did not report its version: {why}"),
            Self::TooOld(v) => write!(f, "keepassxc-cli {v} has no dry run; {MIN_VERSION} or newer is needed"),
        }
    }
}

impl std::error::Error for Unusable {}

/// `keepassxc-cli` as a [`MergeTool`].
#[derive(Clone, Debug)]
pub struct KeepassxcCli {
    binary: PathBuf,
    version: Version,
    timeout: Duration,
}

struct Ran<T> {
    stdout: T,
    status: ExitStatus,
    stderr: String,
}

/// Reads what is left on a pipe through a zeroed buffer (an export's
/// rest holds values), so the child never blocks on a full pipe.
fn drain(mut from: impl Read) {
    let mut buf = Zeroizing::new(vec![0u8; 8192]);
    while matches!(from.read(&mut buf), Ok(n) if n > 0) {}
}

impl KeepassxcCli {
    /// The first of [`SEARCH`] that exists, probed.
    pub fn find() -> Result<Self, Unusable> {
        let found = SEARCH.iter().map(Path::new).find(|p| p.is_file()).ok_or(Unusable::NotFound)?;
        Self::at(found)
    }

    /// The binary at `path` (absolute; symbolic links resolved once),
    /// probed with `--version`.
    pub fn at(path: &Path) -> Result<Self, Unusable> {
        if !path.is_absolute() {
            return Err(Unusable::NotAbsolute(path.to_path_buf()));
        }
        let binary = path.canonicalize().map_err(|_| Unusable::NotFound)?;
        let mut tool = Self { binary, version: Version(0, 0, 0), timeout: Duration::from_secs(20) };
        let ran = tool.run(&[OsString::from("--version")], None, |out| {
            let mut text = String::new();
            out.by_ref().take(4096).read_to_string(&mut text).map(|_| text)
        }).map_err(|e| Unusable::Probe(e.0))?;
        let text = ran.stdout.map_err(|_| Unusable::Probe("unreadable output".into()))?;
        if !ran.status.success() {
            return Err(Unusable::Probe(format!("it exited with {}", status_text(ran.status))));
        }
        let version = Version::parse(&text).ok_or_else(|| Unusable::Probe("no version number".into()))?;
        if version < MIN_VERSION {
            return Err(Unusable::TooOld(version));
        }
        tool.version = version;
        tool.timeout = DEFAULT_TIMEOUT;
        Ok(tool)
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn binary(&self) -> &Path {
        &self.binary
    }

    pub fn version(&self) -> Version {
        self.version
    }

    /// The fixed environment; nothing is inherited.
    fn command(&self, args: &[OsString]) -> Command {
        let mut command = Command::new(&self.binary);
        command
            .args(args)
            .env_clear()
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .env("LANGUAGE", "en")
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", "/nonexistent")
            .env("XDG_CONFIG_HOME", "/nonexistent")
            .env("XDG_CACHE_HOME", "/nonexistent")
            .env("XDG_DATA_HOME", "/nonexistent")
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// Runs the binary with `args`; `password` (with a line break) goes to
    /// stdin, which is then closed; `read` consumes stdout on its own thread
    /// while the time limit runs.
    fn run<T: Send>(&self, args: &[OsString], password: Option<&[u8]>, read: impl FnOnce(&mut ChildStdout) -> T + Send) -> Result<Ran<T>, MergeError> {
        let mut child = self.command(args).spawn().map_err(|e| MergeError(format!("keepassxc-cli could not start ({})", e.kind())))?;
        let mut stdin = child.stdin.take();
        let mut stdout = child.stdout.take().expect("piped");
        let mut stderr = child.stderr.take().expect("piped");
        thread::scope(|scope| {
            let out = scope.spawn(move || {
                let value = read(&mut stdout);
                drain(&mut stdout);
                value
            });
            let err = scope.spawn(move || {
                let mut text = Vec::new();
                let _ = stderr.by_ref().take(MAX_STDERR).read_to_end(&mut text);
                drain(&mut stderr);
                String::from_utf8_lossy(&text).into_owned()
            });
            let mut fed = Ok(());
            if let (Some(pipe), Some(password)) = (stdin.as_mut(), password) {
                let mut line = Zeroizing::new(Vec::with_capacity(password.len() + 1));
                line.extend_from_slice(password);
                line.push(b'\n');
                fed = pipe.write_all(&line).and_then(|_| pipe.flush());
            }
            drop(stdin);
            let status = wait(&mut child, self.timeout);
            let stdout = out.join().map_err(|_| MergeError("reading keepassxc-cli's output failed".into()))?;
            let stderr = err.join().unwrap_or_default();
            let status = status?;
            if fed.is_err() && status.success() {
                return Err(MergeError("the password could not be passed to keepassxc-cli".into()));
            }
            Ok(Ran { stdout, status, stderr })
        })
    }

    fn credential_args(credentials: &Credentials) -> Result<(Vec<OsString>, Option<&[u8]>), MergeError> {
        let password = credentials.password.expose();
        let mut args = Vec::new();
        if let Some(key) = &credentials.key_file {
            if !key.is_absolute() {
                return Err(MergeError("the key file's path is not absolute".into()));
            }
            args.push(OsString::from("--key-file"));
            args.push(key.as_os_str().to_owned());
        }
        if password.is_empty() {
            if credentials.key_file.is_none() {
                return Err(MergeError("neither a password nor a key file".into()));
            }
            args.push(OsString::from("--no-password"));
            return Ok((args, None));
        }
        if password.iter().any(|b| matches!(b, b'\n' | b'\r' | 0)) {
            return Err(MergeError("the password has a line break or a zero byte, which keepassxc-cli cannot read".into()));
        }
        if std::str::from_utf8(password).is_err() {
            return Err(MergeError("the password is not UTF-8 text".into()));
        }
        Ok((args, Some(password)))
    }

    fn check_paths(paths: &[&Path]) -> Result<(), MergeError> {
        if paths.iter().all(|p| p.is_absolute()) {
            Ok(())
        } else {
            Err(MergeError("a database path is not absolute".into()))
        }
    }

    /// The database's [`xml::Summary`], from `export -f xml` on a pipe.
    pub fn summary(&self, database: &Path, credentials: &Credentials) -> Result<xml::Summary, MergeError> {
        Self::check_paths(&[database])?;
        let (mut args, password) = Self::credential_args(credentials)?;
        args.splice(0..0, ["export", "--format", "xml"].map(OsString::from));
        args.push(OsString::from("--"));
        args.push(database.as_os_str().to_owned());
        let ran = self.run(&args, password, |out| xml::summarize(out.by_ref()))?;
        if !ran.status.success() {
            return Err(failure(&ran.stderr, ran.status, false));
        }
        ran.stdout.map_err(|e| MergeError(e.0))
    }

    /// Runs the merge (or its dry run) and returns its stdout.
    fn merge_output(&self, target: &Path, source: &Path, credentials: &Credentials, dry_run: bool) -> Result<String, MergeError> {
        Self::check_paths(&[target, source])?;
        let (mut args, password) = Self::credential_args(credentials)?;
        let mut head = vec![OsString::from("merge"), OsString::from("--same-credentials")];
        if dry_run {
            head.push(OsString::from("--dry-run"));
        }
        args.splice(0..0, head);
        args.extend([OsString::from("--"), target.as_os_str().to_owned(), source.as_os_str().to_owned()]);
        let ran = self.run(&args, password, |out| {
            let mut bytes = Vec::new();
            out.by_ref().take(MAX_STDOUT + 1).read_to_end(&mut bytes).map(|_| bytes)
        })?;
        if !ran.status.success() {
            return Err(failure(&ran.stderr, ran.status, true));
        }
        let bytes = ran.stdout.map_err(|_| MergeError("keepassxc-cli's output could not be read".into()))?;
        if bytes.len() as u64 > MAX_STDOUT {
            return Err(MergeError("keepassxc-cli printed more than a merge does".into()));
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn report(&self, target: &Path, source: &Path, credentials: &Credentials, dry_run: bool) -> Result<Report, MergeError> {
        let before = self.summary(target, credentials)?;
        let from = self.summary(source, credentials)?;
        let stdout = self.merge_output(target, source, credentials, dry_run)?;
        Ok(report::build(&output::parse(&stdout), &before, &from, dry_run))
    }
}

impl MergeTool for KeepassxcCli {
    fn dry_run(&self, target: &Path, source: &Path, credentials: &Credentials) -> Result<Report, MergeError> {
        self.report(target, source, credentials, true)
    }

    fn merge(&self, target: &Path, source: &Path, credentials: &Credentials) -> Result<Report, MergeError> {
        self.report(target, source, credentials, false)
    }
}

/// Waits for `child` up to `limit`; past it, kills that child (by its own
/// handle, never by name or group) and reaps it.
fn wait(child: &mut Child, limit: Duration) -> Result<ExitStatus, MergeError> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if start.elapsed() < limit => thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(MergeError(format!("keepassxc-cli did not finish within {limit:?} and was stopped")));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(MergeError(format!("waiting for keepassxc-cli failed ({})", e.kind())));
            }
        }
    }
}

fn status_text(status: ExitStatus) -> String {
    use std::os::unix::process::ExitStatusExt;
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("exit status {code}"),
        (None, Some(signal)) => format!("signal {signal}"),
        _ => "an unknown status".into(),
    }
}

/// A failed run as a fixed text: what kind of failure stderr shows (as
/// measured on 2.8.0), never stderr itself.
fn failure(stderr: &str, status: ExitStatus, merge: bool) -> MergeError {
    let which = if merge && stderr.contains("Error reading merge file") { "the conflict copy" } else { "the database" };
    let text = if stderr.contains("Invalid credentials") {
        format!("the password or key file does not open {which}")
    } else if stderr.contains("Failed to load key file") {
        "the key file could not be read".to_string()
    } else if stderr.contains("Failed to open database file") || stderr.contains("does not exist") {
        format!("{which} could not be opened")
    } else if stderr.contains("Failed to read database file") {
        format!("{which} is not a KeePass database or is damaged")
    } else if stderr.contains("Unable to save database") {
        "the merge result could not be saved".to_string()
    } else {
        format!("keepassxc-cli failed ({})", status_text(status))
    };
    MergeError(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(Version::parse("keepassxc-cli 2.8.0\n"), Some(Version(2, 8, 0)));
        assert_eq!(Version::parse("2.7.10"), Some(Version(2, 7, 10)));
        assert_eq!(Version::parse("keepassxc-cli 2.7.10-snapshot"), Some(Version(2, 7, 10)));
        assert_eq!(Version::parse("keepassxc-cli 2.8"), None);
        assert_eq!(Version::parse("keepassxc-cli x.8.0"), None);
        assert_eq!(Version::parse(""), None);
        assert!(Version(2, 7, 9) < MIN_VERSION && Version(2, 7, 10) >= MIN_VERSION && Version(2, 10, 0) > MIN_VERSION);
    }

    #[test]
    fn failures_carry_no_stderr() {
        use std::os::unix::process::ExitStatusExt;
        let status = ExitStatus::from_raw(1 << 8);
        let cases = [
            ("Enter password to unlock /a.kdbx: \nError while reading the database: Invalid credentials were provided, please try again.\n", "the password or key file does not open the database"),
            ("Enter password to unlock /a.kdbx: \nError reading merge file:\nError while reading the database: Invalid credentials were provided, please try again.", "the password or key file does not open the conflict copy"),
            ("Failed to load key file /k: No such file or directory\n", "the key file could not be read"),
            ("Failed to open database file /n.kdbx: not found\n", "the database could not be opened"),
            ("Error reading merge file:\nFile /n.kdbx does not exist.", "the conflict copy could not be opened"),
            ("Error reading merge file:\nError while reading the database: Failed to read database file.", "the conflict copy is not a KeePass database or is damaged"),
            ("Unable to save database to file : Existing file /a.kdbx is not writable\n", "the merge result could not be saved"),
            ("secret-looking text", "keepassxc-cli failed (exit status 1)"),
        ];
        for (stderr, expected) in cases {
            assert_eq!(failure(stderr, status, true).0, expected);
        }
    }
}
