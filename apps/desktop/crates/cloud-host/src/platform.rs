//! The seam between the lifecycle and the machine: commands, the VMM
//! process, its API socket, vsock and files. `SystemPlatform` is the real
//! one; the unit tests drive the lifecycle through a recording fake.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

use crate::guest_contract::VsockMessage;
use crate::secret::Secret;

/// One external command. `stdin` carries secrets (LUKS keys) and is never
/// printed: `Display` shows `<secret>`.
#[derive(Clone, PartialEq, Eq)]
pub struct Cmd {
    pub program: String,
    pub args: Vec<String>,
    pub stdin: Option<Secret>,
}

impl Cmd {
    pub fn new(program: &str, args: &[&str]) -> Self {
        Self { program: program.into(), args: args.iter().map(|a| a.to_string()).collect(), stdin: None }
    }
    pub fn arg(mut self, a: impl Into<String>) -> Self {
        self.args.push(a.into());
        self
    }
    pub fn with_stdin(mut self, s: Secret) -> Self {
        self.stdin = Some(s);
        self
    }
    /// Run inside a network namespace.
    pub fn in_netns(self, ns: &str) -> Self {
        let mut args = vec!["netns".to_string(), "exec".into(), ns.into(), self.program];
        args.extend(self.args);
        Self { program: "ip".into(), args, stdin: self.stdin }
    }
}

impl std::fmt::Display for Cmd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.program)?;
        for a in &self.args {
            write!(f, " {a}")?;
        }
        if self.stdin.is_some() {
            write!(f, " <secret>")?;
        }
        Ok(())
    }
}

impl std::fmt::Debug for Cmd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cmd({self})")
    }
}

/// How to start one VMM process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spawn {
    pub program: String,
    pub args: Vec<String>,
    /// Firecracker's stdout/stderr (the serial console) go here.
    pub log: PathBuf,
}

pub trait Platform: Send + Sync {
    /// Run a command to completion; Ok(stdout) on exit 0.
    fn exec(&self, cmd: &Cmd) -> Result<String>;
    /// Start the VMM (jailer or firecracker); returns its pid.
    fn spawn(&self, spawn: &Spawn) -> Result<u32>;
    /// Wait until the API socket answers.
    fn wait_api(&self, sock: &Path, timeout: Duration) -> Result<()>;
    /// One Firecracker API call; Ok(body as JSON, `Null` when empty).
    fn api(&self, sock: &Path, method: &str, path: &str, body: Option<&Value>) -> Result<Value>;
    /// SIGKILL one of OUR VMM pids (recorded at spawn; never by name).
    fn kill(&self, pid: u32) -> Result<()>;
    /// Which process has this pid now: the box's boot and the process's start
    /// in it. A pid alone is reused; None = no such process, an error = it
    /// could not be read.
    fn process_mark(&self, pid: u32) -> Result<Option<String>>;
    /// Host-initiated vsock exchange: connect, send, read one reply line.
    fn vsock_exchange(&self, uds: &Path, port: u32, msg: &VsockMessage, timeout: Duration) -> Result<VsockMessage>;
    fn read_to_string(&self, path: &Path) -> Result<String>;
    /// Overwrite a (cgroup) file, e.g. `cpu.max`.
    fn write_file(&self, path: &Path, contents: &str) -> Result<()>;
    /// Listen on `socket` for Firecracker's UFFD handshake and serve the
    /// guest's page faults from `mem_file` (a thread; ends with the VMM).
    fn serve_uffd(&self, socket: &Path, mem_file: &Path) -> Result<()>;
    /// (major, minor) of a block device (for the jail's device node).
    fn block_dev(&self, path: &Path) -> Result<(u32, u32)>;
    fn now_unix_ms(&self) -> u64;
}

pub struct SystemPlatform;

/// `starttime` of `/proc/<pid>/stat` (field 22; the name in field 2 may hold
/// spaces and brackets, so count after its last one).
/// None for one that has ended and only waits to be reaped.
fn start_ticks(stat: &str) -> Option<u64> {
    let fields = stat.rsplit_once(')')?.1;
    if fields.trim_start().starts_with(['Z', 'X']) {
        return None;
    }
    fields.split_whitespace().nth(19)?.parse().ok()
}

impl Platform for SystemPlatform {
    fn exec(&self, cmd: &Cmd) -> Result<String> {
        log::debug!("exec {cmd}");
        let mut child = Command::new(&cmd.program)
            .args(&cmd.args)
            .stdin(if cmd.stdin.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("spawn {}", cmd.program))?;
        if let Some(secret) = &cmd.stdin {
            let mut stdin = child.stdin.take().expect("piped");
            stdin.write_all(secret.expose())?;
        }
        let out = child.wait_with_output()?;
        if !out.status.success() {
            bail!("{cmd} failed ({}): {}", out.status, String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn spawn(&self, spawn: &Spawn) -> Result<u32> {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(&spawn.log)?;
        let child = Command::new(&spawn.program)
            .args(&spawn.args)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .with_context(|| format!("spawn {}", spawn.program))?;
        let pid = child.id();
        // Reap it in the background so it never lingers as a zombie.
        std::thread::spawn(move || {
            let mut child = child;
            let _ = child.wait();
        });
        Ok(pid)
    }

    fn wait_api(&self, sock: &Path, timeout: Duration) -> Result<()> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if sock.exists() && self.api(sock, "GET", "/", None).is_ok() {
                return Ok(());
            }
            if std::time::Instant::now() > deadline {
                bail!("firecracker API {} not up after {timeout:?}", sock.display());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn api(&self, sock: &Path, method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
        crate::fc_api::http_call(sock, method, path, body)
    }

    fn kill(&self, pid: u32) -> Result<()> {
        // SAFETY: plain syscall on a pid this daemon spawned.
        let r = unsafe { libc::kill(pid as i32, libc::SIGKILL) };
        if r != 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::ESRCH) {
                return Err(e).context("kill vmm");
            }
        }
        Ok(())
    }

    fn process_mark(&self, pid: u32) -> Result<Option<String>> {
        let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => Ok(start_ticks(&stat).map(|ticks| format!("{}/{ticks}", boot.trim()))),
            // (ESRCH: it ended between the open and the read)
            Err(e) if e.kind() == std::io::ErrorKind::NotFound || e.raw_os_error() == Some(libc::ESRCH) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn vsock_exchange(&self, uds: &Path, port: u32, msg: &VsockMessage, timeout: Duration) -> Result<VsockMessage> {
        let mut s = UnixStream::connect(uds).with_context(|| format!("connect {}", uds.display()))?;
        s.set_read_timeout(Some(timeout))?;
        s.set_write_timeout(Some(timeout))?;
        s.write_all(format!("CONNECT {port}\n").as_bytes())?;
        let mut r = BufReader::new(s.try_clone()?);
        let mut ok = String::new();
        r.read_line(&mut ok)?;
        if !ok.starts_with("OK ") {
            bail!("vsock CONNECT {port} refused: {:?}", ok.trim());
        }
        s.write_all(msg.line().as_bytes())?;
        let mut line = String::new();
        r.read_line(&mut line)?;
        serde_json::from_str(line.trim()).map_err(|e| anyhow!("vsock reply {line:?}: {e}"))
    }

    fn read_to_string(&self, path: &Path) -> Result<String> {
        let mut s = String::new();
        std::fs::File::open(path)
            .with_context(|| format!("open {}", path.display()))?
            .read_to_string(&mut s)?;
        Ok(s)
    }

    fn write_file(&self, path: &Path, contents: &str) -> Result<()> {
        std::fs::write(path, contents).with_context(|| format!("write {}", path.display()))
    }

    fn serve_uffd(&self, socket: &Path, mem_file: &Path) -> Result<()> {
        crate::uffd::serve(socket, mem_file)
    }

    fn block_dev(&self, path: &Path) -> Result<(u32, u32)> {
        use std::os::unix::fs::MetadataExt;
        let rdev = std::fs::metadata(path)?.rdev();
        Ok((libc::major(rdev), libc::minor(rdev)))
    }

    fn now_unix_ms(&self) -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_mark_names_one_process() {
        assert_eq!(start_ticks("7 (a ) b) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 4711 20"), Some(4711));
        assert_eq!(start_ticks("7 (b) Z 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 4711 20"), None, "ended");
        let p = SystemPlatform;
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let mark = p.process_mark(child.id()).unwrap().unwrap();
        assert_eq!(p.process_mark(child.id()).unwrap(), Some(mark.clone()), "stable");
        assert!(mark.len() > 37 && Some(mark) != p.process_mark(1).unwrap(), "boot id and start");
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(p.process_mark(child.id()).unwrap(), None);
    }
}
