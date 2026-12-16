//! #EXP-2805 (c): the held Computer use switch for REAL, on a throwaway Mac
//! where the test may use root without a password (GitHub's hosted macOS
//! runner, `check-desktop-macos.yml` job `held-switch`).
//!
//! It runs only on macOS, only in a build with `held-computer-switch`, and
//! only where `EXP_DISPOSABLE_MAC=1` says the machine is thrown away after:
//! it writes `/Library/Application Support/Exponential` as root and may add
//! a user. Never on a person's Mac.
#![cfg(all(target_os = "macos", feature = "held-computer-switch"))]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use coding::computer_switch::{self as switch, macos::record_ok_on_disk, record_path, root_command};

const TREE: &str = "/Library/Application Support/Exponential";

fn disposable() -> bool {
    std::env::var("EXP_DISPOSABLE_MAC").as_deref() == Ok("1")
}

fn uid() -> u32 {
    // SAFETY: getuid cannot fail.
    unsafe { libc::getuid() }
}

/// `sudo -n /bin/sh -c <script>` (the runner's sudo needs no password).
fn root(script: &str) {
    let status = Command::new("/usr/bin/sudo").args(["-n", "/bin/sh", "-c", script]).status().expect("sudo");
    assert!(status.success(), "as root: {script}");
}

fn quoted(path: &Path) -> String {
    format!("'{}'", path.display())
}

/// The record must read off with `broken` applied, and on again after `restore`.
fn rejects(name: &str, broken: &str, restore: &str) {
    let record = record_path(uid());
    root(broken);
    assert!(!record_ok_on_disk(&record, uid()), "{name}: must read off");
    assert!(!switch::store().held(), "{name}: the store reads off too");
    root(restore);
    assert!(record_ok_on_disk(&record, uid()), "{name}: on again once restored");
}

#[test]
fn the_held_switch_on_a_throwaway_mac() {
    if !disposable() {
        eprintln!("skipped: not a throwaway Mac (EXP_DISPOSABLE_MAC=1 says it is)");
        return;
    }
    let uid = uid();
    let record = record_path(uid);
    let folder: PathBuf = record.parent().unwrap().to_path_buf();
    let base: PathBuf = folder.parent().unwrap().to_path_buf();
    root(&format!("/bin/rm -rf {}", quoted(Path::new(TREE))));
    assert!(!switch::store().held(), "no record: off");

    // The root command exactly as the app's prompt and the CLI's sudo line run it.
    let line = format!("/usr/bin/sudo -n {}", root_command(uid));
    let status = Command::new("/bin/sh").args(["-c", &line]).status().unwrap();
    assert!(status.success(), "the root command: {line}");
    assert!(record_ok_on_disk(&record, uid), "the real record reads on");
    assert!(switch::store().held());
    assert!(!switch::effective(true), "a record alone grants nothing before this process's first reconcile");
    switch::note_reconciled();
    assert!(switch::effective(true), "after it: on");
    let meta = std::fs::symlink_metadata(&record).unwrap();
    assert_eq!(meta.permissions().mode() & 0o7777, 0o644);

    // As this (admin) user: nothing can be added, renamed, linked or written.
    let denied = |what: &str, result: std::io::Result<()>| {
        let err = result.err().unwrap_or_else(|| panic!("{what} must fail"));
        assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied, "{what}: {err}");
    };
    denied("create in the folder", std::fs::write(folder.join("planted"), "x"));
    denied("create a second record name", std::fs::write(folder.join(".on.1"), "{}"));
    denied("rename the record", std::fs::rename(&record, folder.join("on2")));
    denied("hard-link into the folder", std::fs::hard_link(&record, folder.join("on2")));
    denied("write the record", std::fs::OpenOptions::new().append(true).open(&record).map(drop));
    denied("create in ComputerUse", std::fs::create_dir(base.join("999999")));
    let mine = std::env::temp_dir().join(format!("exp-held-{}", std::process::id()));
    std::fs::write(&mine, format!("{{\"v\":1,\"uid\":{uid}}}\n")).unwrap();
    denied("move a look-alike in", std::fs::rename(&mine, folder.join("on3")));
    assert!(!record_ok_on_disk(&mine, uid), "a user-owned copy reads off");
    let _ = std::fs::remove_file(&mine);

    // A hard link made elsewhere (macOS lets anyone link a file they can
    // read): the record then has two links and reads off until it is gone.
    let elsewhere = std::env::temp_dir().join(format!("exp-held-link-{}", std::process::id()));
    if std::fs::hard_link(&record, &elsewhere).is_ok() {
        assert!(!record_ok_on_disk(&record, uid), "nlink > 1 reads off");
        std::fs::remove_file(&elsewhere).unwrap();
        assert!(record_ok_on_disk(&record, uid));
    } else {
        eprintln!("note: this macOS refuses a hard link to root's file from another folder");
    }

    // Look-alikes root itself could leave: each one reads off.
    let r = quoted(&record);
    let f = quoted(&folder);
    rejects("a user-owned record", &format!("/usr/sbin/chown {uid} {r}"), &format!("/usr/sbin/chown 0 {r}"));
    rejects("a group-writable record", &format!("/bin/chmod 664 {r}"), &format!("/bin/chmod 644 {r}"));
    rejects("a world-writable record", &format!("/bin/chmod 646 {r}"), &format!("/bin/chmod 644 {r}"));
    rejects("a second link beside it", &format!("/bin/ln {r} {f}/twin"), &format!("/bin/rm {f}/twin"));
    rejects(
        "a directory in its place",
        &format!("/bin/mv {r} {f}/kept && /bin/mkdir {r}"),
        &format!("/bin/rmdir {r} && /bin/mv {f}/kept {r}"),
    );
    rejects(
        "a fifo in its place",
        &format!("/bin/mv {r} {f}/kept && /usr/bin/mkfifo {r}"),
        &format!("/bin/rm {r} && /bin/mv {f}/kept {r}"),
    );
    rejects(
        "a symlink as the record",
        &format!("/bin/mv {r} {f}/kept && /bin/ln -s {f}/kept {r}"),
        &format!("/bin/rm {r} && /bin/mv {f}/kept {r}"),
    );
    for (dir, name) in [(&folder, "the user's folder"), (&base, "ComputerUse"), (&PathBuf::from(TREE), "Exponential")] {
        let d = quoted(dir);
        let real = quoted(&dir.with_extension("real"));
        rejects(
            &format!("a symlink at {name}"),
            &format!("/bin/mv {d} {real} && /bin/ln -s {real} {d}"),
            &format!("/bin/rm {d} && /bin/mv {real} {d}"),
        );
        rejects(&format!("a group-writable {name}"), &format!("/bin/chmod 775 {d}"), &format!("/bin/chmod 755 {d}"));
        rejects(&format!("a world-writable {name}"), &format!("/bin/chmod 757 {d}"), &format!("/bin/chmod 755 {d}"));
        rejects(&format!("a user-owned {name}"), &format!("/usr/sbin/chown {uid} {d}"), &format!("/usr/sbin/chown 0 {d}"));
    }

    // Another user cannot delete it (only this user's ACL entry may).
    let other = "expheldtest";
    let password = format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());
    let added = Command::new("/usr/bin/sudo")
        .args(["-n", "/usr/sbin/sysadminctl", "-addUser", other, "-password", &password])
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false);
    if added {
        let removed = Command::new("/usr/bin/sudo")
            .args(["-n", "-u", other, "/bin/rm", "-f"])
            .arg(&record)
            .status()
            .unwrap();
        assert!(!removed.success(), "another user deleted the record");
        assert!(record_ok_on_disk(&record, uid), "still on");
        let _ = Command::new("/usr/bin/sudo").args(["-n", "/usr/sbin/sysadminctl", "-deleteUser", other]).status();
    } else {
        eprintln!("note: this runner did not let the test add a second user; the other-user delete was not checked");
    }

    // Off: this user deletes it, no root; it cannot come back without root.
    switch::store().clear().expect("off needs no root");
    assert!(!record.exists() && !switch::store().held(), "off");
    denied("re-create the record", std::fs::write(&record, format!("{{\"v\":1,\"uid\":{uid}}}\n")));
    assert!(!switch::effective(true), "asked on, no record, no grandfather: not on");

    // The upgrade path, device-side: a grandfathered device is on with no
    // record, its first off spends it, then on needs the record.
    switch::note_grandfathered(Some(true));
    assert!(switch::effective(true), "grandfathered: on without a record");
    assert_eq!(switch::local_push_value(true), Some(true));
    switch::settle(false);
    switch::note_grandfathered(Some(true));
    assert!(!switch::effective(true), "the first off spent it, whatever a later beat says");
    assert_eq!(switch::local_push_value(true), Some(false), "an unconfirmed on is pushed as off");
    let status = Command::new("/bin/sh").args(["-c", &line]).status().unwrap();
    assert!(status.success());
    assert!(switch::effective(true), "confirmed again: on");
    switch::settle(false);
    assert!(!record.exists(), "the off dropped the record");

    root(&format!("/bin/rm -rf {}", quoted(Path::new(TREE))));
}
