//! The per-user overlay: a sparse file of the tier's size (the hard quota),
//! LUKS2 with the per-device key the scheduler hands over at create, start
//! and resume (never stored on the host), ext4 inside. The base image stays
//! read-only and shared. Reset = a new disk, nothing kept.

use std::path::Path;

use crate::config::Encryption;
use crate::guest_contract::OVERLAY_LABEL;
use crate::platform::Cmd;
use crate::secret::Secret;

pub fn mapper_name(vm_id: &str) -> String {
    format!("exp-{vm_id}")
}

pub fn mapper_path(vm_id: &str) -> String {
    format!("/dev/mapper/{}", mapper_name(vm_id))
}

/// The device the VMM gets as `vdb`: the opened mapping, or the plain file.
pub fn overlay_device(enc: Encryption, vm_id: &str, file: &Path) -> String {
    match enc {
        Encryption::Luks => mapper_path(vm_id),
        Encryption::Plain => file.to_string_lossy().into_owned(),
    }
}

/// Create the overlay (the caller has already made the sparse file with
/// `set_len`), format and leave it open.
pub fn create(enc: Encryption, vm_id: &str, file: &Path, key: Option<&Secret>) -> anyhow::Result<Vec<Cmd>> {
    let f = file.to_string_lossy();
    Ok(match enc {
        Encryption::Luks => {
            let key = key.ok_or_else(|| anyhow::anyhow!("a LUKS overlay needs the device key"))?;
            vec![
                Cmd::new("cryptsetup", &["luksFormat", "--type", "luks2", "--batch-mode", "--key-file", "-", &f])
                    .with_stdin(key.clone()),
                open_cmd(vm_id, &f, key),
                mkfs(&mapper_path(vm_id)),
            ]
        }
        Encryption::Plain => vec![mkfs(&f)],
    })
}

/// Open before start or resume.
pub fn open(enc: Encryption, vm_id: &str, file: &Path, key: Option<&Secret>) -> anyhow::Result<Vec<Cmd>> {
    Ok(match enc {
        Encryption::Luks => {
            let key = key.ok_or_else(|| anyhow::anyhow!("opening a LUKS overlay needs the device key"))?;
            vec![open_cmd(vm_id, &file.to_string_lossy(), key)]
        }
        Encryption::Plain => vec![],
    })
}

/// Close after the VMM exited (suspend, reset, delete): the key leaves the kernel.
pub fn close(enc: Encryption, vm_id: &str) -> Vec<Cmd> {
    match enc {
        Encryption::Luks => vec![Cmd::new("cryptsetup", &["close", &mapper_name(vm_id)])],
        Encryption::Plain => vec![],
    }
}

fn open_cmd(vm_id: &str, file: &str, key: &Secret) -> Cmd {
    Cmd::new("cryptsetup", &["open", "--type", "luks2", "--key-file", "-", file, &mapper_name(vm_id)]).with_stdin(key.clone())
}

fn mkfs(dev: &str) -> Cmd {
    // -F: a plain file is not a block device; lazy init keeps the file sparse.
    Cmd::new("mkfs.ext4", &["-q", "-F", "-L", OVERLAY_LABEL, "-E", "lazy_itable_init=1,lazy_journal_init=1", dev])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luks_create_formats_opens_and_mkfs_with_the_key_on_stdin_only() {
        let key = Secret::new(b"k3y".to_vec());
        let cmds = create(Encryption::Luks, "vm1", Path::new("/srv/vms/vm1/overlay.img"), Some(&key)).unwrap();
        let text: Vec<String> = cmds.iter().map(|c| c.to_string()).collect();
        assert_eq!(
            text,
            vec![
                "cryptsetup luksFormat --type luks2 --batch-mode --key-file - /srv/vms/vm1/overlay.img <secret>",
                "cryptsetup open --type luks2 --key-file - /srv/vms/vm1/overlay.img exp-vm1 <secret>",
                "mkfs.ext4 -q -F -L exp-overlay -E lazy_itable_init=1,lazy_journal_init=1 /dev/mapper/exp-vm1",
            ]
        );
        assert!(text.iter().all(|t| !t.contains("k3y")));
        assert_eq!(cmds[0].stdin.as_ref().unwrap().expose(), b"k3y");
    }

    #[test]
    fn luks_without_a_key_refuses() {
        assert!(create(Encryption::Luks, "vm1", Path::new("/x"), None).is_err());
        assert!(open(Encryption::Luks, "vm1", Path::new("/x"), None).is_err());
    }

    #[test]
    fn plain_is_a_bare_ext4_file() {
        let cmds = create(Encryption::Plain, "vm1", Path::new("/x/o.img"), None).unwrap();
        assert_eq!(cmds.len(), 1);
        assert!(cmds[0].to_string().ends_with("/x/o.img"));
        assert!(close(Encryption::Plain, "vm1").is_empty());
        assert_eq!(close(Encryption::Luks, "vm1")[0].to_string(), "cryptsetup close exp-vm1");
    }
}
