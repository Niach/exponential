//! git via argv: the ops gitoxide does not cover yet (push, fetch, squash
//! merge, `rebase --onto`, bundles) run as `git` with explicit arguments,
//! never through a shell, never with a secret in the argv. Every captured
//! output is scrubbed by the caller's redactor before it becomes an error.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::{Error, Result};

/// Whether a `git` binary runs.
pub fn git_available() -> bool {
    Command::new("git").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// One git invocation being built.
pub struct GitCommand {
    cwd: Option<PathBuf>,
    args: Vec<OsString>,
    env: Vec<(OsString, OsString)>,
    unset: Vec<OsString>,
    scrub: Vec<String>,
}

/// A finished invocation.
pub(crate) struct GitOutput {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

impl GitCommand {
    pub fn new(cwd: Option<&Path>) -> Self {
        Self { cwd: cwd.map(Path::to_path_buf), args: vec![], env: vec![], unset: vec![], scrub: vec![] }
    }

    pub fn arg(mut self, arg: impl Into<OsString>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn args<I: IntoIterator<Item = S>, S: Into<OsString>>(mut self, args: I) -> Self {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn env(mut self, key: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    /// A variable the child does not inherit.
    pub fn env_remove(mut self, key: impl Into<OsString>) -> Self {
        self.unset.push(key.into());
        self
    }

    /// Texts to redact from any output (tokens).
    pub fn scrub(mut self, secret: impl Into<String>) -> Self {
        let secret = secret.into();
        if !secret.is_empty() {
            self.scrub.push(secret);
        }
        self
    }

    fn command(&self) -> Result<Command> {
        let mut command = Command::new("git");
        if let Some(cwd) = &self.cwd {
            command.current_dir(cwd);
        }
        // Never prompt (a missing credential fails instead of hanging) and
        // never read the user's hooks into a library operation.
        command
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ASKPASS", "")
            .env("SSH_ASKPASS", "")
            .env("LC_ALL", "C")
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(&self.args)
            .stdin(Stdio::null());
        // #EXP-2932: started from a program without a console (the desktop
        // app, also as git's helper), each git would open a console window.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        for key in &self.unset {
            command.env_remove(key);
        }
        for (key, value) in &self.env {
            command.env(key, value);
        }
        // #EXP-2820: a repository's config is its writer's (filters, drivers).
        crate::spawn_policy::apply(&mut command, false).map_err(|e| Error::git(self.describe(), format!("spawn git: {e}")))?;
        Ok(command)
    }

    /// Runs it with `stdin` from a file and `stdout` into a file (packs:
    /// `pack-objects`, `index-pack`; never held in memory). `Err` on a
    /// non-zero exit, with the scrubbed stderr.
    pub fn run_files(&self, stdin: Option<&Path>, stdout: Option<&Path>) -> Result<()> {
        let op = self.describe();
        let mut command = self.command()?;
        if let Some(path) = stdin {
            command.stdin(std::fs::File::open(path).map_err(|e| Error::git(&op, format!("open {}: {e}", path.display())))?);
        }
        command.stdout(match stdout {
            Some(path) => Stdio::from(std::fs::File::create(path).map_err(|e| Error::git(&op, format!("create {}: {e}", path.display())))?),
            None => Stdio::null(),
        });
        let out = command.stderr(Stdio::piped()).output().map_err(|e| Error::git(&op, format!("spawn git: {e}")))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(Error::git(op, ecode_core::redact(String::from_utf8_lossy(&out.stderr).trim(), &self.scrub)))
        }
    }

    /// Runs it with `stdin` from an open file (#EXP-2836: a pack that has no
    /// name left on disk) and answers its (scrubbed) stdout. `Err` on a
    /// non-zero exit, with the scrubbed stderr.
    pub(crate) fn run_stdin(&self, stdin: std::fs::File) -> Result<String> {
        let op = self.describe();
        let mut command = self.command()?;
        command.stdin(stdin);
        let out = command.output().map_err(|e| Error::git(&op, format!("spawn git: {e}")))?;
        if out.status.success() {
            Ok(ecode_core::redact(&String::from_utf8_lossy(&out.stdout), &self.scrub))
        } else {
            Err(Error::git(op, ecode_core::redact(String::from_utf8_lossy(&out.stderr).trim(), &self.scrub)))
        }
    }

    /// Runs it and captures the (scrubbed) output.
    pub(crate) fn output(&self) -> Result<GitOutput> {
        let op = self.describe();
        let out = self.command()?.output().map_err(|e| Error::git(&op, format!("spawn git: {e}")))?;
        let clean = |bytes: &[u8]| ecode_core::redact(&String::from_utf8_lossy(bytes), &self.scrub);
        Ok(GitOutput { success: out.status.success(), stdout: clean(&out.stdout), stderr: clean(&out.stderr) })
    }

    /// Runs it; `Err` on a non-zero exit, with the scrubbed stderr.
    pub fn run(&self) -> Result<String> {
        let out = self.output()?;
        if out.success {
            Ok(out.stdout)
        } else {
            let detail = if out.stderr.trim().is_empty() { out.stdout } else { out.stderr };
            Err(Error::git(self.describe(), detail.trim()))
        }
    }

    /// `git <first arg>`: the op's name in errors (never the full argv,
    /// which may hold a URL).
    fn describe(&self) -> String {
        let verb = self
            .args
            .iter()
            .map(|a| a.to_string_lossy())
            .find(|a| !a.starts_with('-') && !a.contains('='))
            .unwrap_or_default();
        format!("git {verb}")
    }
}
