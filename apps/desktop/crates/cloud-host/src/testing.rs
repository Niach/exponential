//! The recording fake the lifecycle's unit tests drive. Log lines:
//! `<cmd>` for exec, `spawn <program> <args>`, `<METHOD> <path>[ <json>]`
//! for API calls, `kill <pid>`, `vsock <port> <line>`, `serve_uffd <socket> <mem>`,
//! `write <path> <contents>`.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use anyhow::{bail, Result};
use serde_json::Value;

use crate::guest_contract::VsockMessage;
use crate::platform::{Cmd, Platform, Spawn};

#[derive(Default)]
pub struct FakePlatform {
    log: Mutex<Vec<String>>,
    now: Mutex<u64>,
    egress: Mutex<u64>,
    cpu_usec: Mutex<u64>,
    fail_api: Mutex<Option<String>>,
    fail_exec: Mutex<Option<(String, String)>>,
    next_pid: Mutex<u32>,
    /// How often the box was rebooted.
    boots: Mutex<u32>,
    /// The VMM is gone (killed, or ended by itself) until the next spawn.
    vmm_gone: AtomicBool,
    /// Commands and API calls starting with this block until it is released.
    hold: Mutex<Option<String>>,
    released: Condvar,
    held: AtomicBool,
}

impl FakePlatform {
    pub fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
    pub fn clear(&self) {
        self.log.lock().unwrap().clear();
    }
    pub fn advance(&self, ms: u64) {
        *self.now.lock().unwrap() += ms;
    }
    pub fn set_egress(&self, bytes: u64) {
        *self.egress.lock().unwrap() = bytes;
    }
    pub fn set_cpu_usec(&self, usec: u64) {
        *self.cpu_usec.lock().unwrap() = usec;
    }
    pub fn fail_api(&self, path: &str) {
        *self.fail_api.lock().unwrap() = Some(path.into());
    }
    pub fn ok_api(&self) {
        *self.fail_api.lock().unwrap() = None;
    }
    pub fn fail_exec(&self, prefix: &str, err: &str) {
        *self.fail_exec.lock().unwrap() = Some((prefix.into(), err.into()));
    }
    /// Every pid is another process from now on.
    pub fn reboot(&self) {
        *self.boots.lock().unwrap() += 1;
    }
    /// The VMM ends by itself: a crash, or a reboot inside the guest.
    pub fn end_vmm(&self) {
        self.vmm_gone.store(true, Ordering::SeqCst);
    }
    pub fn hold_exec(&self, prefix: &str) {
        self.held.store(false, Ordering::SeqCst);
        *self.hold.lock().unwrap() = Some(prefix.into());
    }
    pub fn release_exec(&self) {
        *self.hold.lock().unwrap() = None;
        self.released.notify_all();
    }
    /// Until a command is blocked by [`FakePlatform::hold_exec`].
    pub async fn wait_held(&self) {
        for _ in 0..1000 {
            if self.is_held() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no command reached the hold");
    }
    pub fn is_held(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }
    fn block_on_hold(&self, line: &str) {
        let mut hold = self.hold.lock().unwrap();
        while hold.as_ref().is_some_and(|p| line.starts_with(p.as_str())) {
            self.held.store(true, Ordering::SeqCst);
            hold = self.released.wait(hold).unwrap();
        }
    }
    fn push(&self, line: String) {
        self.log.lock().unwrap().push(line);
    }
}

impl Platform for FakePlatform {
    fn exec(&self, cmd: &Cmd) -> Result<String> {
        let line = cmd.to_string();
        self.push(line.clone());
        self.block_on_hold(&line);
        if let Some((prefix, err)) = &*self.fail_exec.lock().unwrap() {
            if line.starts_with(prefix.as_str()) {
                bail!("{err}");
            }
        }
        if cmd.program.ends_with("restic") {
            if cmd.args.iter().any(|a| a == "backup") {
                return Ok("{\"message_type\":\"summary\",\"data_added\":42,\"total_bytes_processed\":4096,\"snapshot_id\":\"snap1\"}\n".into());
            }
            if cmd.args.iter().any(|a| a == "restore") {
                // restic restores the snapshot's absolute path under --target.
                let target = cmd.args.iter().skip_while(|a| *a != "--target").nth(1).unwrap();
                let dir = Path::new(target).join("srv/elsewhere/backup");
                std::fs::create_dir_all(&dir)?;
                std::fs::write(dir.join("overlay.img"), b"restored")?;
            }
        }
        if line.contains("nft -j list counter") {
            let bytes = *self.egress.lock().unwrap();
            return Ok(format!(r#"{{"nftables": [{{"metainfo": {{}}}}, {{"counter": {{"name": "egress", "packets": 1, "bytes": {bytes}}}}}]}}"#));
        }
        Ok(String::new())
    }

    fn spawn(&self, spawn: &Spawn) -> Result<u32> {
        self.push(format!("spawn {} {}", spawn.program, spawn.args.join(" ")));
        self.vmm_gone.store(false, Ordering::SeqCst);
        let mut pid = self.next_pid.lock().unwrap();
        *pid += 1;
        Ok(1000 + *pid)
    }

    fn wait_api(&self, _sock: &Path, _timeout: Duration) -> Result<()> {
        if self.fail_api.lock().unwrap().as_deref() == Some("/") {
            bail!("firecracker API not up");
        }
        Ok(())
    }

    fn api(&self, sock: &Path, method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
        self.push(match body {
            Some(b) => format!("{method} {path} {b}"),
            None => format!("{method} {path}"),
        });
        self.block_on_hold(&format!("{method} {path}"));
        if self.fail_api.lock().unwrap().as_deref() == Some(path) {
            bail!("firecracker {method} {path}: 400 fake failure");
        }
        if path == "/snapshot/create" {
            // <root>/run/firecracker.socket → <root>/snapshot/…
            let root = sock.parent().unwrap().parent().unwrap();
            std::fs::write(root.join("snapshot/vm.state"), b"state")?;
            std::fs::write(root.join("snapshot/vm.mem"), b"mem")?;
        }
        Ok(Value::Null)
    }

    fn kill(&self, pid: u32) -> Result<()> {
        self.push(format!("kill {pid}"));
        self.end_vmm();
        Ok(())
    }

    fn process_mark(&self, pid: u32) -> Result<Option<String>> {
        let gone = self.vmm_gone.load(Ordering::SeqCst);
        Ok((!gone).then(|| format!("boot{}/{pid}", self.boots.lock().unwrap())))
    }

    fn vsock_exchange(&self, _uds: &Path, port: u32, msg: &VsockMessage, _timeout: Duration) -> Result<VsockMessage> {
        self.push(format!("vsock {port} {}", msg.line().trim_end()));
        Ok(VsockMessage::Ack { v: 1 })
    }

    fn read_to_string(&self, path: &Path) -> Result<String> {
        if path.ends_with("firecracker.pid") {
            return Ok("4242\n".into());
        }
        if path.ends_with("cpu.stat") {
            let usec = match *self.cpu_usec.lock().unwrap() {
                0 => 123456,
                n => n,
            };
            return Ok(format!("usage_usec {usec}\nuser_usec 100000\n"));
        }
        bail!("no fake file {}", path.display())
    }

    fn write_file(&self, path: &Path, contents: &str) -> Result<()> {
        self.push(format!("write {} {contents}", path.display()));
        Ok(())
    }

    fn serve_uffd(&self, socket: &Path, mem_file: &Path) -> Result<()> {
        self.push(format!("serve_uffd {} {}", socket.display(), mem_file.display()));
        Ok(())
    }

    fn block_dev(&self, _path: &Path) -> Result<(u32, u32)> {
        Ok((252, 7))
    }

    fn now_unix_ms(&self) -> u64 {
        1_764_786_000_000 + *self.now.lock().unwrap()
    }
}
