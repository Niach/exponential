//! `exponential-cloud-guest boot`: every boot, as root, before the daemon
//! (`exponential-cloud-boot.service`). Idempotent:
//!
//! 1. route `169.254.169.254` over eth0 (MMDS),
//! 2. read `/exponential` from MMDS (retrying while the link comes up),
//! 3. write `/etc/resolv.conf` (MMDS `nameserver`, else the `ip=` gateway),
//! 4. write the marker `/etc/exponential/cloud-guest.json` (no token; the
//!    CLI registers as kind `cloud` when it exists) and the daemon's label,
//! 5. first boot only: `exponential login` as the `exp` user with the
//!    one-time install token, then mark the guest logged in.
//!
//! Everything lands on the overlay (vdb), so it survives image updates and
//! snapshot restores; a Reset is a new overlay, i.e. a new first boot.

use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{bail, Context as _};

use crate::contract::{MmdsConfig, MMDS_ADDR};

/// Where the guest's state lives (all on the overlay).
#[derive(Clone, Debug)]
pub struct Paths {
    pub marker: PathBuf,
    pub daemon_env: PathBuf,
    pub resolv_conf: PathBuf,
    pub logged_in: PathBuf,
    pub cmdline: PathBuf,
    pub passwd: PathBuf,
    pub cli: PathBuf,
}

impl Default for Paths {
    fn default() -> Self {
        Self {
            marker: "/etc/exponential/cloud-guest.json".into(),
            daemon_env: "/etc/exponential/daemon.env".into(),
            resolv_conf: "/etc/resolv.conf".into(),
            logged_in: "/var/lib/exponential-cloud/logged-in".into(),
            cmdline: "/proc/cmdline".into(),
            passwd: "/etc/passwd".into(),
            cli: "/usr/local/bin/exponential".into(),
        }
    }
}

/// The unprivileged user the daemon (and every agent) runs as.
pub const GUEST_USER: &str = "exp";

#[derive(Debug, PartialEq, Eq)]
pub enum LoginPlan<'a> {
    /// Already signed in on this overlay.
    Skip,
    /// First boot: redeem this one-time token.
    Login(&'a str),
    /// Not signed in, and the host already nulled the token (it was used,
    /// or it expired): nothing can sign this guest in; the scheduler's
    /// create times out and the device goes `failed`.
    Stuck,
}

pub fn plan_login(logged_in: bool, config: &MmdsConfig) -> LoginPlan<'_> {
    match (logged_in, config.install_token()) {
        (true, _) => LoginPlan::Skip,
        (false, Some(token)) => LoginPlan::Login(token),
        (false, None) => LoginPlan::Stuck,
    }
}

/// The gateway of the kernel's `ip=<client>:<server>:<gw>:<mask>:…`.
pub fn gateway_from_cmdline(cmdline: &str) -> Option<String> {
    cmdline
        .split_whitespace()
        .find_map(|arg| arg.strip_prefix("ip="))
        .and_then(|spec| spec.split(':').nth(2))
        .map(str::trim)
        .filter(|gateway| !gateway.is_empty())
        .map(str::to_string)
}

pub fn resolv_conf(config: &MmdsConfig, cmdline: &str) -> Option<String> {
    let server = config
        .nameserver
        .as_deref()
        .map(str::trim)
        .filter(|server| !server.is_empty())
        .map(str::to_string)
        .or_else(|| gateway_from_cmdline(cmdline))?;
    Some(format!("# exponential-cloud-guest: the host's resolver (MMDS)\nnameserver {server}\n"))
}

/// systemd `EnvironmentFile` line for the daemon's `--label`.
pub fn daemon_env(config: &MmdsConfig) -> String {
    let label: String = config
        .device_name
        .chars()
        .filter(|c| !c.is_control() && *c != '"' && *c != '\\')
        .collect();
    let label = if label.trim().is_empty() { "Cloud device".to_string() } else { label };
    format!("EXP_DAEMON_LABEL=\"{label}\"\nEXP_INSTANCE=\"{}\"\n", config.server_url.trim())
}

/// uid, gid and home of `user` in a passwd file.
pub fn passwd_entry(passwd: &str, user: &str) -> Option<(u32, u32, String)> {
    passwd.lines().find_map(|line| {
        let fields: Vec<&str> = line.split(':').collect();
        (fields.len() >= 7 && fields[0] == user)
            .then(|| Some((fields[2].parse().ok()?, fields[3].parse().ok()?, fields[5].to_string())))?
    })
}

pub fn run(paths: &Paths) -> anyhow::Result<()> {
    // MMDS is reached over eth0 (Firecracker answers on the guest's own
    // interface); `replace` keeps this idempotent across boots.
    let route = Command::new("ip").args(["route", "replace", "169.254.169.254", "dev", "eth0"]).status();
    if !matches!(route, Ok(status) if status.success()) {
        eprintln!("cloud-guest: could not route 169.254.169.254 over eth0 ({route:?})");
    }
    eprintln!("cloud-guest: reading MMDS");
    let config = fetch_with_retry()?;
    eprintln!(
        "cloud-guest: device {} ({}, image {}) on {}",
        config.cloud_device_id, config.tier, config.image_version, config.server_url
    );

    let cmdline = std::fs::read_to_string(&paths.cmdline).unwrap_or_default();
    if let Some(resolv) = resolv_conf(&config, &cmdline) {
        write(&paths.resolv_conf, &resolv)?;
    }
    write(&paths.marker, &format!("{:#}\n", config.marker_json()))?;
    write(&paths.daemon_env, &daemon_env(&config))?;

    match plan_login(paths.logged_in.exists(), &config) {
        LoginPlan::Skip => {
            eprintln!("cloud-guest: already signed in");
            Ok(())
        }
        LoginPlan::Stuck => bail!(
            "not signed in and MMDS has no install token (used or expired): this guest cannot register"
        ),
        LoginPlan::Login(token) => {
            login(paths, &config, token)?;
            write(&paths.logged_in, "")?;
            eprintln!("cloud-guest: signed in");
            Ok(())
        }
    }
}

fn fetch_with_retry() -> anyhow::Result<MmdsConfig> {
    let mut last = None;
    for attempt in 0..30 {
        match crate::mmds::fetch(MMDS_ADDR) {
            Ok(config) => return Ok(config),
            Err(err) => {
                if attempt % 5 == 0 {
                    eprintln!("cloud-guest: MMDS not ready (attempt {}): {err:#}", attempt + 1);
                }
                last = Some(err);
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    Err(last.expect("30 attempts")).context("read the cloud device config from MMDS")
}

/// `exponential login --no-browser` as the guest user. The token rides the
/// environment (`EXP_INSTALL_TOKEN`), never argv (argv is world-readable in
/// /proc).
fn login(paths: &Paths, config: &MmdsConfig, token: &str) -> anyhow::Result<()> {
    let passwd = std::fs::read_to_string(&paths.passwd).context("read /etc/passwd")?;
    let Some((uid, gid, home)) = passwd_entry(&passwd, GUEST_USER) else {
        bail!("the image has no `{GUEST_USER}` user");
    };
    let as_guest = |args: &[&str]| {
        let mut command = Command::new(&paths.cli);
        command
            .args(args)
            .env_clear()
            .env("HOME", &home)
            .env("USER", GUEST_USER)
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("EXP_INSTANCE", config.server_url.trim())
            .current_dir(&home)
            .gid(gid)
            .uid(uid);
        command
    };
    let status = as_guest(&["login", "--no-browser"])
        .env("EXP_INSTALL_TOKEN", token)
        .status()
        .context("run `exponential login`")?;
    if !status.success() {
        bail!("`exponential login` failed ({status})");
    }
    // The CLI lives in the read-only base and is replaced by image updates
    // (cloud-image-v*), never in place: the self-update stays off.
    let status = as_guest(&["update", "--auto", "off"]).status();
    if !matches!(status, Ok(status) if status.success()) {
        eprintln!("cloud-guest: could not switch the CLI's auto-update off ({status:?})");
    }
    Ok(())
}

fn write(path: &Path, contents: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, contents).with_context(|| format!("write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(token: Option<&str>, nameserver: Option<&str>) -> MmdsConfig {
        MmdsConfig {
            v: 1,
            install_token: token.map(str::to_string),
            server_url: "https://app.example ".into(),
            device_name: "Cloud \"S\"\n".into(),
            cloud_device_id: "id".into(),
            tier: "s".into(),
            image_version: "dev".into(),
            nameserver: nameserver.map(str::to_string),
        }
    }

    #[test]
    fn login_plans() {
        assert_eq!(plan_login(false, &config(Some("expi_a"), None)), LoginPlan::Login("expi_a"));
        assert_eq!(plan_login(true, &config(Some("expi_a"), None)), LoginPlan::Skip);
        assert_eq!(plan_login(true, &config(None, None)), LoginPlan::Skip);
        assert_eq!(plan_login(false, &config(None, None)), LoginPlan::Stuck);
    }

    #[test]
    fn the_resolver_comes_from_mmds_then_the_gateway() {
        let cmdline = "console=ttyS0 reboot=k panic=1 pci=off root=/dev/vda ro ip=172.16.0.2::172.16.0.1:255.255.255.252::eth0:off";
        assert_eq!(gateway_from_cmdline(cmdline).as_deref(), Some("172.16.0.1"));
        assert!(resolv_conf(&config(None, Some("10.0.0.53")), cmdline).unwrap().contains("nameserver 10.0.0.53\n"));
        assert!(resolv_conf(&config(None, None), cmdline).unwrap().contains("nameserver 172.16.0.1\n"));
        assert_eq!(resolv_conf(&config(None, None), "root=/dev/vda"), None);
    }

    #[test]
    fn the_daemon_env_is_quoted_safely() {
        assert_eq!(
            daemon_env(&config(None, None)),
            "EXP_DAEMON_LABEL=\"Cloud S\"\nEXP_INSTANCE=\"https://app.example\"\n"
        );
    }

    #[test]
    fn passwd_lookup() {
        let passwd = "root:x:0:0:root:/root:/bin/bash\nexp:x:1000:1000::/home/exp:/bin/bash\n";
        assert_eq!(passwd_entry(passwd, "exp"), Some((1000, 1000, "/home/exp".into())));
        assert_eq!(passwd_entry(passwd, "nobody"), None);
    }
}
