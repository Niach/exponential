//! The host's config (`/etc/exponential-cloud-host/config.json`) and the
//! on-disk layout of one VM.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostConfig {
    pub host_id: String,
    /// apps/web's host endpoint (`wss://…/api/cloud-hosts/ws`).
    pub server_url: String,
    /// The URL guests sign in against (MMDS `server_url`).
    pub guest_server_url: String,
    /// VM records, overlays, snapshots, the jail tree.
    pub data_dir: PathBuf,
    /// The ed25519 host key (PKCS#8, 0600).
    pub key_path: PathBuf,
    pub firecracker_bin: PathBuf,
    /// `<imagesDir>/<version>/{vmlinux,rootfs.ext4}` (#EXP-2365's layout).
    pub images_dir: PathBuf,
    pub launch: Launch,
    pub network: Network,
    pub encryption: Encryption,
    pub restore: Restore,
    /// VM slots on this box (uids, netns and veth subnets are per slot).
    pub max_vms: u32,
    /// Overrides the guest init (tests boot a stock rootfs).
    #[serde(default)]
    pub guest_init: Option<String>,
    /// The miner watchdog's thresholds (#EXP-2367; defaults = production).
    #[serde(default)]
    pub watchdog: crate::abuse::WatchdogConfig,
    /// Tests only (`launch: direct, userNs`): a shell command run inside the
    /// VM's namespace after the ruleset loads, before firecracker starts
    /// (the escape suite's sink "internet").
    #[serde(default)]
    pub test_netns_hook: Option<String>,
}

/// How the VMM starts. Production: the jailer. `Direct` is for development
/// and the KVM integration tests (no root): firecracker itself, optionally in
/// an unprivileged user+network namespace that stands in for the jail's netns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Launch {
    #[serde(rename_all = "camelCase")]
    Jailer {
        jailer_bin: PathBuf,
        /// First VM uid; slot n runs as `uidBase + n`.
        uid_base: u32,
        gid: u32,
        /// cgroup v2 parent every VM's cgroup lives under.
        parent_cgroup: String,
    },
    #[serde(rename_all = "camelCase")]
    Direct { userns_net: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Network {
    /// Production: a netns per VM with tap + veth + nftables.
    #[serde(rename_all = "camelCase")]
    Netns {
        /// The box's uplink interface (masquerade).
        uplink: String,
        /// The box's own public addresses: guests may not reach them.
        host_addresses: Vec<String>,
        /// The only DNS server guests reach (runs on the host, mining denylist).
        resolver_ip: String,
    },
    /// Tests: whatever the launch gives (a tap inside the user namespace).
    #[serde(rename_all = "camelCase")]
    Test {
        resolver_ip: String,
        /// Stand-ins for the box's public addresses (the escape suite).
        #[serde(default)]
        host_addresses: Vec<String>,
    },
}

impl Network {
    pub fn resolver_ip(&self) -> &str {
        match self {
            Network::Netns { resolver_ip, .. } | Network::Test { resolver_ip, .. } => resolver_ip,
        }
    }

    /// Addresses of the box itself, dropped in every VM's ruleset.
    pub fn host_addresses(&self) -> &[String] {
        match self {
            Network::Netns { host_addresses, .. } | Network::Test { host_addresses, .. } => host_addresses,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Encryption {
    /// LUKS2 with the per-device key the scheduler hands over.
    Luks,
    /// Development only: a plain ext4 file.
    Plain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Restore {
    /// Lazy: pages come from the snapshot through our userfaultfd handler.
    Uffd,
    /// Eager: Firecracker maps the memory file itself.
    File,
}

impl HostConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let cfg: Self = serde_json::from_str(&std::fs::read_to_string(path)?)?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// The production rules: a jailer launch must come with netns networking
    /// and LUKS; the shortcuts exist only for direct (unjailed) runs.
    pub fn validate(&self) -> Result<()> {
        if let Launch::Jailer { .. } = self.launch {
            if self.encryption != Encryption::Luks {
                bail!("a jailed host encrypts overlays (encryption: luks)");
            }
            if !matches!(self.network, Network::Netns { .. }) {
                bail!("a jailed host isolates guests (network: netns)");
            }
        }
        if self.max_vms == 0 || self.max_vms > 1024 {
            bail!("maxVms must be 1..=1024");
        }
        Ok(())
    }

    pub fn jailed(&self) -> bool {
        matches!(self.launch, Launch::Jailer { .. })
    }

    pub fn layout(&self, vm_id: &str) -> Layout {
        let vm_dir = self.data_dir.join("vms").join(vm_id);
        let (root, jailed) = match self.launch {
            // The jailer's convention: <chroot-base>/<exec-file-name>/<id>/root.
            Launch::Jailer { .. } => (self.jail_base().join("firecracker").join(vm_id).join("root"), true),
            Launch::Direct { .. } => (vm_dir.join("root"), false),
        };
        Layout { vm_dir, root, jailed }
    }

    pub fn jail_base(&self) -> PathBuf {
        self.data_dir.join("jail")
    }

    pub fn image_dir(&self, version: &str) -> PathBuf {
        self.images_dir.join(version)
    }
}

/// Where one VM's files live. Persistent state sits in `vm_dir`; `root` is
/// the VMM's view (the chroot when jailed), rebuilt before every start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub vm_dir: PathBuf,
    pub root: PathBuf,
    pub jailed: bool,
}

impl Layout {
    pub fn record(&self) -> PathBuf {
        self.vm_dir.join("record.json")
    }
    pub fn overlay_file(&self) -> PathBuf {
        self.vm_dir.join("overlay.img")
    }
    pub fn snapshot_dir(&self) -> PathBuf {
        self.vm_dir.join("snapshot")
    }
    pub fn snapshot_state(&self) -> PathBuf {
        self.snapshot_dir().join("vm.state")
    }
    pub fn snapshot_mem(&self) -> PathBuf {
        self.snapshot_dir().join("vm.mem")
    }
    pub fn console_log(&self) -> PathBuf {
        self.vm_dir.join("console.log")
    }
    pub fn uffd_socket(&self) -> PathBuf {
        self.root.join("uffd.sock")
    }
    /// A file inside the VMM's root, as the host sees it.
    pub fn host(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }
    /// The same file as the VMM sees it (absolute inside the chroot).
    pub fn vmm(&self, rel: &str) -> String {
        if self.jailed {
            format!("/{rel}")
        } else {
            self.root.join(rel).to_string_lossy().into_owned()
        }
    }
}

/// File names inside the VMM's root.
pub mod rel {
    pub const API_SOCK: &str = "run/firecracker.socket";
    pub const VSOCK: &str = "v.sock";
    pub const KERNEL: &str = "vmlinux";
    pub const ROOTFS: &str = "rootfs.ext4";
    pub const OVERLAY: &str = "overlay";
    pub const SNAP_STATE: &str = "snapshot/vm.state";
    pub const SNAP_MEM: &str = "snapshot/vm.mem";
    pub const UFFD_SOCK: &str = "uffd.sock";
}

#[cfg(test)]
pub(crate) fn test_config(dir: &Path, jailed: bool) -> HostConfig {
    HostConfig {
        host_id: "host-1".into(),
        server_url: "wss://exponential.example/api/cloud-hosts/ws".into(),
        guest_server_url: "https://exponential.example".into(),
        data_dir: dir.join("data"),
        key_path: dir.join("host.key"),
        firecracker_bin: "/usr/local/bin/firecracker".into(),
        images_dir: dir.join("images"),
        launch: if jailed {
            Launch::Jailer { jailer_bin: "/usr/local/bin/jailer".into(), uid_base: 900000, gid: 900000, parent_cgroup: "exponential-cloud".into() }
        } else {
            Launch::Direct { userns_net: false }
        },
        network: if jailed {
            Network::Netns { uplink: "enp5s0".into(), host_addresses: vec!["203.0.113.7".into()], resolver_ip: "10.199.0.1".into() }
        } else {
            Network::Test { resolver_ip: "10.199.0.1".into(), host_addresses: vec![] }
        },
        encryption: if jailed { Encryption::Luks } else { Encryption::Plain },
        restore: if jailed { Restore::Uffd } else { Restore::File },
        max_vms: 200,
        guest_init: None,
        watchdog: Default::default(),
        test_netns_hook: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_refuses_shortcuts() {
        let dir = Path::new("/tmp/x");
        let mut cfg = test_config(dir, true);
        cfg.validate().unwrap();
        cfg.encryption = Encryption::Plain;
        assert!(cfg.validate().is_err());
        let mut cfg = test_config(dir, true);
        cfg.network = Network::Test { resolver_ip: "10.199.0.1".into(), host_addresses: vec![] };
        assert!(cfg.validate().is_err());
        test_config(dir, false).validate().unwrap();
    }

    #[test]
    fn layout_follows_the_jailer_convention() {
        let cfg = test_config(Path::new("/srv"), true);
        let l = cfg.layout("vm1");
        assert_eq!(l.root, Path::new("/srv/data/jail/firecracker/vm1/root"));
        assert_eq!(l.vmm(rel::API_SOCK), "/run/firecracker.socket");
        assert_eq!(l.host(rel::API_SOCK), Path::new("/srv/data/jail/firecracker/vm1/root/run/firecracker.socket"));
        let cfg = test_config(Path::new("/srv"), false);
        let l = cfg.layout("vm1");
        assert_eq!(l.vmm(rel::KERNEL), "/srv/data/vms/vm1/root/vmlinux");
    }

    #[test]
    fn config_json_round_trips() {
        let cfg = test_config(Path::new("/srv"), true);
        let text = serde_json::to_string(&cfg).unwrap();
        assert!(text.contains("\"kind\":\"jailer\""));
        let back: HostConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(back.launch, cfg.launch);
    }
}
