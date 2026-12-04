//! The VMM's root and its start: the jailer (chroot, a uid per VM, cgroup v2
//! limits, its own pid namespace and our netns; Firecracker's default seccomp
//! filters stay on) or, for development and the KVM tests, firecracker
//! directly.

use std::path::Path;

use anyhow::{Context, Result};

use crate::config::{rel, HostConfig, Launch, Layout};
use crate::network::{Slot, TAP};
use crate::guest_contract::GATEWAY_IP;
use crate::platform::{Cmd, Spawn};
use crate::tier::{Limits, PIDS_MAX};

/// uid/gid the VM runs as (root's for direct launches: whoever runs us).
pub fn vm_ids(cfg: &HostConfig, slot: Slot) -> (u32, u32) {
    match cfg.launch {
        Launch::Jailer { uid_base, gid, .. } => (uid_base + slot.0, gid),
        // SAFETY: getuid/getgid cannot fail.
        Launch::Direct { .. } => unsafe { (libc::getuid(), libc::getgid()) },
    }
}

/// Rebuild the VMM's root: the image files, the overlay and (on resume) the
/// snapshot. File system work happens here; privileged steps come back as
/// commands. Jailed roots hard-link (the chroot cannot follow a symlink out),
/// direct roots symlink.
pub fn stage(
    cfg: &HostConfig,
    layout: &Layout,
    slot: Slot,
    image_dir: &Path,
    overlay_dev: &str,
    overlay_dev_numbers: Option<(u32, u32)>,
    with_snapshot: bool,
) -> Result<Vec<Cmd>> {
    if layout.root.exists() {
        std::fs::remove_dir_all(&layout.root).with_context(|| format!("clear {}", layout.root.display()))?;
    }
    std::fs::create_dir_all(layout.root.join("run"))?;
    std::fs::create_dir_all(layout.root.join("snapshot"))?;
    let link = |src: &Path, name: &str| -> Result<()> {
        let dst = layout.host(name);
        if layout.jailed {
            std::fs::hard_link(src, &dst)
        } else {
            std::os::unix::fs::symlink(src, &dst)
        }
        .with_context(|| format!("link {} -> {}", src.display(), dst.display()))
    };
    link(&image_dir.join("vmlinux"), rel::KERNEL)?;
    link(&image_dir.join("rootfs.ext4"), rel::ROOTFS)?;
    if with_snapshot {
        link(&layout.snapshot_state(), rel::SNAP_STATE)?;
        link(&layout.snapshot_mem(), rel::SNAP_MEM)?;
    }
    let mut cmds = vec![];
    let (uid, gid) = vm_ids(cfg, slot);
    let owner = format!("{uid}:{gid}");
    let host = |r: &str| layout.host(r).to_string_lossy().into_owned();
    match overlay_dev_numbers {
        // The opened LUKS mapping, as a device node only this VM's uid can use.
        Some((major, minor)) => {
            cmds.push(Cmd::new("mknod", &["-m", "0600", &host(rel::OVERLAY), "b", &major.to_string(), &minor.to_string()]));
            cmds.push(Cmd::new("chown", &[&owner, &host(rel::OVERLAY)]));
        }
        None => link(Path::new(overlay_dev), rel::OVERLAY)?,
    }
    if layout.jailed {
        // Only what the VM writes: never the hard-linked shared base files.
        cmds.push(Cmd::new("chown", &["-R", &owner, &host("run"), &host("snapshot")]));
    }
    Ok(cmds)
}

/// The VMM start. Jailed: `jailer … -- --api-sock …` (with `--new-pid-ns`
/// the jailer forks; the VMM's pid is then read from `<root>/firecracker.pid`).
pub fn spawn(cfg: &HostConfig, layout: &Layout, slot: Slot, vm_id: &str, limits: &Limits, netns_rules: Option<&Path>) -> Spawn {
    let fc = cfg.firecracker_bin.to_string_lossy().into_owned();
    let api = layout.vmm(rel::API_SOCK);
    match &cfg.launch {
        Launch::Jailer { jailer_bin, gid, parent_cgroup, .. } => {
            let (uid, _) = vm_ids(cfg, slot);
            let args: Vec<String> = [
                "--id", vm_id,
                "--exec-file", &fc,
                "--uid", &uid.to_string(),
                "--gid", &gid.to_string(),
                "--chroot-base-dir", &cfg.jail_base().to_string_lossy(),
                "--netns", &format!("/var/run/netns/{}", slot.netns()),
                "--cgroup-version", "2",
                "--parent-cgroup", parent_cgroup,
                "--cgroup", &format!("cpu.max={}", limits.cpu_max()),
                "--cgroup", &format!("memory.max={}", limits.memory_max_bytes()),
                "--cgroup", &format!("pids.max={PIDS_MAX}"),
                "--new-pid-ns",
                "--resource-limit", "no-file=1024",
                "--",
                "--api-sock", &api,
            ]
            .iter()
            .map(|s| s.to_string())
            .collect();
            Spawn { program: jailer_bin.to_string_lossy().into_owned(), args, log: layout.console_log() }
        }
        Launch::Direct { userns_net: false } => Spawn {
            program: fc,
            args: vec!["--api-sock".into(), api],
            log: layout.console_log(),
        },
        // An unprivileged user + network namespace stands in for the jail's
        // netns: the tap and the egress ruleset are real, inside it.
        Launch::Direct { userns_net: true } => {
            let nft = netns_rules.map(|p| format!("nft -f '{}' && ", p.display())).unwrap_or_default();
            let hook = cfg.test_netns_hook.as_ref().map(|h| format!("{h} && ")).unwrap_or_default();
            let script = format!(
                "ip link set lo up && ip tuntap add dev {TAP} mode tap && ip addr add {GATEWAY_IP}/30 dev {TAP} && ip link set {TAP} up && {nft}{hook}exec '{fc}' --api-sock '{api}'"
            );
            Spawn {
                program: "unshare".into(),
                args: vec!["-Urn".into(), "--".into(), "sh".into(), "-c".into(), script],
                log: layout.console_log(),
            }
        }
    }
}

/// The jail's cgroup (cpu.stat for metering), when jailed.
pub fn cgroup_dir(cfg: &HostConfig, vm_id: &str) -> Option<std::path::PathBuf> {
    match &cfg.launch {
        Launch::Jailer { parent_cgroup, .. } => Some(Path::new("/sys/fs/cgroup").join(parent_cgroup).join(vm_id)),
        Launch::Direct { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;
    use crate::tier::Tier;

    fn images(dir: &Path) -> std::path::PathBuf {
        let img = dir.join("images/v1");
        std::fs::create_dir_all(&img).unwrap();
        std::fs::write(img.join("vmlinux"), b"k").unwrap();
        std::fs::write(img.join("rootfs.ext4"), b"r").unwrap();
        img
    }

    #[test]
    fn jailer_args_carry_every_limit() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = test_config(dir.path(), true);
        let layout = cfg.layout("vm1");
        let s = spawn(&cfg, &layout, Slot(5), "vm1", &Tier::S.limits(), None);
        assert_eq!(s.program, "/usr/local/bin/jailer");
        let a = s.args.join(" ");
        assert!(a.contains("--id vm1 --exec-file /usr/local/bin/firecracker --uid 900005 --gid 900000"), "{a}");
        assert!(a.contains("--netns /var/run/netns/expvm5 --cgroup-version 2 --parent-cgroup exponential-cloud"));
        assert!(a.contains("--cgroup cpu.max=200000 100000 --cgroup memory.max=2415919104 --cgroup pids.max=64 --new-pid-ns"));
        assert!(a.ends_with("-- --api-sock /run/firecracker.socket"));
    }

    #[test]
    fn jailed_stage_hard_links_and_never_chowns_the_base() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = test_config(dir.path(), true);
        let img = images(dir.path());
        let layout = cfg.layout("vm1");
        std::fs::create_dir_all(layout.snapshot_dir()).unwrap();
        std::fs::write(layout.snapshot_state(), b"s").unwrap();
        std::fs::write(layout.snapshot_mem(), b"m").unwrap();
        let cmds = stage(&cfg, &layout, Slot(2), &img, "/dev/mapper/exp-vm1", Some((252, 7)), true).unwrap();
        assert!(!layout.host(rel::KERNEL).is_symlink());
        assert_eq!(std::fs::read(layout.host(rel::SNAP_MEM)).unwrap(), b"m");
        let text: Vec<String> = cmds.iter().map(|c| c.to_string()).collect();
        let root = layout.root.to_string_lossy();
        assert_eq!(text[0], format!("mknod -m 0600 {root}/overlay b 252 7"));
        assert_eq!(text[1], format!("chown 900002:900000 {root}/overlay"));
        assert_eq!(text[2], format!("chown -R 900002:900000 {root}/run {root}/snapshot"));
        assert!(text.iter().all(|t| !t.contains("vmlinux") && !t.contains("rootfs")));
    }

    #[test]
    fn userns_launch_builds_the_tap_and_loads_the_ruleset() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = test_config(dir.path(), false);
        cfg.launch = Launch::Direct { userns_net: true };
        let layout = cfg.layout("vm1");
        let s = spawn(&cfg, &layout, Slot(0), "vm1", &Tier::S.limits(), Some(Path::new("/r.nft")));
        assert_eq!(s.program, "unshare");
        let script = s.args.last().unwrap();
        assert!(script.contains("ip tuntap add dev tap0 mode tap && ip addr add 172.16.0.1/30 dev tap0"));
        assert!(script.contains("nft -f '/r.nft' && exec '/usr/local/bin/firecracker' --api-sock"));
        cfg.test_netns_hook = Some("sh /sink.sh".into());
        let s = spawn(&cfg, &layout, Slot(0), "vm1", &Tier::S.limits(), Some(Path::new("/r.nft")));
        assert!(s.args.last().unwrap().contains("nft -f '/r.nft' && sh /sink.sh && exec '/usr/local/bin/firecracker'"));
    }
}
