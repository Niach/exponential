//! Firecracker v1.18's API (`firecracker_spec-v1.18.0.yaml`) over its unix
//! socket: a minimal HTTP/1.1 client and the typed calls the lifecycle uses.

use std::io::{BufRead, Write};
use std::io::BufReader;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};

use crate::guest_contract::{GUEST_CID, GUEST_MAC, MMDS_IPV4, MMDS_VERSION};
use crate::platform::Platform;
use crate::tier::{bandwidth_bucket, Limits};

/// One request, one connection: `Connection: close`, read by Content-Length.
pub fn http_call(sock: &Path, method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
    let mut s = UnixStream::connect(sock).with_context(|| format!("connect {}", sock.display()))?;
    s.set_read_timeout(Some(Duration::from_secs(120)))?;
    let payload = body.map(|b| b.to_string()).unwrap_or_default();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nAccept: application/json\r\nConnection: close\r\n");
    if body.is_some() {
        req.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", payload.len()));
    }
    req.push_str("\r\n");
    req.push_str(&payload);
    s.write_all(req.as_bytes())?;
    let (status, text) = read_response(&mut BufReader::new(s))?;
    if !(200..300).contains(&status) {
        bail!("firecracker {method} {path}: {status} {text}");
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|e| anyhow!("firecracker {method} {path}: bad JSON {e}: {text}"))
}

pub(crate) fn read_response(r: &mut impl BufRead) -> Result<(u16, String)> {
    let mut status_line = String::new();
    r.read_line(&mut status_line)?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| anyhow!("bad status line {status_line:?}"))?;
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 {
            break;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse()?;
            }
        }
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}

/// Typed calls on one VMM's socket.
pub struct Fc<'a> {
    pub platform: &'a dyn Platform,
    pub sock: &'a Path,
}

impl<'a> Fc<'a> {
    fn put(&self, path: &str, body: Value) -> Result<Value> {
        self.platform.api(self.sock, "PUT", path, Some(&body))
    }
    fn patch(&self, path: &str, body: Value) -> Result<Value> {
        self.platform.api(self.sock, "PATCH", path, Some(&body))
    }

    pub fn machine_config(&self, limits: &Limits) -> Result<()> {
        self.put("/machine-config", json!({"vcpu_count": limits.vcpus, "mem_size_mib": limits.mem_mib, "smt": false}))?;
        Ok(())
    }
    pub fn boot_source(&self, kernel: &str, boot_args: &str) -> Result<()> {
        self.put("/boot-source", json!({"kernel_image_path": kernel, "boot_args": boot_args}))?;
        Ok(())
    }
    pub fn drive(&self, id: &str, path: &str, root: bool, read_only: bool) -> Result<()> {
        // The guest's flushes reach the disk: without them (the default) a
        // power cut can destroy its file system.
        let cache = if read_only { "Unsafe" } else { "Writeback" };
        self.put(
            &format!("/drives/{id}"),
            json!({"drive_id": id, "path_on_host": path, "is_root_device": root, "is_read_only": read_only, "cache_type": cache}),
        )?;
        Ok(())
    }
    pub fn network(&self, tap: &str, egress_mbit: u32) -> Result<()> {
        self.put(
            "/network-interfaces/eth0",
            json!({
                "iface_id": "eth0",
                "host_dev_name": tap,
                "guest_mac": GUEST_MAC,
                "tx_rate_limiter": {"bandwidth": bandwidth_bucket(egress_mbit)},
                "rx_rate_limiter": {"bandwidth": bandwidth_bucket(egress_mbit)}
            }),
        )?;
        Ok(())
    }
    /// Egress speed change at runtime (the monthly throttle and back).
    pub fn set_egress_mbit(&self, mbit: u32) -> Result<()> {
        self.patch(
            "/network-interfaces/eth0",
            json!({"iface_id": "eth0", "tx_rate_limiter": {"bandwidth": bandwidth_bucket(mbit)}}),
        )?;
        Ok(())
    }
    pub fn vsock(&self, uds: &str) -> Result<()> {
        self.put("/vsock", json!({"guest_cid": GUEST_CID, "uds_path": uds}))?;
        Ok(())
    }
    pub fn balloon(&self) -> Result<()> {
        self.put(
            "/balloon",
            json!({"amount_mib": 0, "deflate_on_oom": true, "stats_polling_interval_s": 5, "free_page_reporting": true}),
        )?;
        Ok(())
    }
    pub fn set_balloon(&self, amount_mib: u32) -> Result<()> {
        self.patch("/balloon", json!({"amount_mib": amount_mib}))?;
        Ok(())
    }
    pub fn balloon_stats(&self) -> Result<Value> {
        self.platform.api(self.sock, "GET", "/balloon/statistics", None)
    }
    pub fn mmds_config(&self) -> Result<()> {
        self.put("/mmds/config", json!({"version": MMDS_VERSION, "network_interfaces": ["eth0"], "ipv4_address": MMDS_IPV4}))?;
        Ok(())
    }
    pub fn mmds_put(&self, tree: Value) -> Result<()> {
        self.put("/mmds", tree)?;
        Ok(())
    }
    pub fn mmds_patch(&self, patch: Value) -> Result<()> {
        self.patch("/mmds", patch)?;
        Ok(())
    }
    pub fn start(&self) -> Result<()> {
        self.put("/actions", json!({"action_type": "InstanceStart"}))?;
        Ok(())
    }
    pub fn pause(&self) -> Result<()> {
        self.patch("/vm", json!({"state": "Paused"}))?;
        Ok(())
    }
    pub fn resume(&self) -> Result<()> {
        self.patch("/vm", json!({"state": "Resumed"}))?;
        Ok(())
    }
    pub fn snapshot_create(&self, state: &str, mem: &str) -> Result<()> {
        self.put("/snapshot/create", json!({"snapshot_type": "Full", "snapshot_path": state, "mem_file_path": mem}))?;
        Ok(())
    }
    /// `backend` = ("File", mem file) or ("Uffd", handler socket).
    pub fn snapshot_load(&self, state: &str, backend: (&str, &str)) -> Result<()> {
        self.put(
            "/snapshot/load",
            json!({
                "snapshot_path": state,
                "mem_backend": {"backend_type": backend.0, "backend_path": backend.1},
                "resume_vm": true,
                // kvmclock jumps by the time the VM slept; the vsock ping steps the wall clock.
                "clock_realtime": true
            }),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_firecracker_response() {
        let raw = b"HTTP/1.1 400 \r\nServer: Firecracker API\r\nContent-Type: application/json\r\nContent-Length: 27\r\n\r\n{\"fault_message\":\"nope 1\"}\n";
        let (status, body) = read_response(&mut &raw[..]).unwrap();
        assert_eq!(status, 400);
        assert_eq!(body, "{\"fault_message\":\"nope 1\"}\n");
        let raw = b"HTTP/1.1 204 \r\nServer: Firecracker API\r\n\r\n";
        assert_eq!(read_response(&mut &raw[..]).unwrap(), (204, String::new()));
    }
}
