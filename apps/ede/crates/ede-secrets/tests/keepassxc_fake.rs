//! The keepassxc-cli runner against a stand-in script (#EDE-316 slice 2):
//! what the child gets (argv, environment, stdin), the version probe, the
//! time limit, and errors that never repeat stderr. No KeePass involved.

mod common;

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use common::{kdbx, random_bytes};
use ede_secrets::{
    adapter::Secret,
    sync::{
        keeper::{Credentials, MergeTool},
        keepassxc::{KeepassxcCli, Unusable, Version},
    },
};

const SCRIPT: &str = r#"#!/bin/sh
d=$(dirname "$0")
cmd=$1
printf '%s\n' "$@" > "$d/args.$cmd"
env > "$d/env.$cmd"
case "$cmd" in
  --version) cat "$d/version"; exit 0 ;;
esac
cat > "$d/stdin.$cmd"
[ -f "$d/hang" ] && exec sleep 30
for a in "$@"; do last=$a; done
case "$cmd" in
  export) cat "$last.xml" ;;
  merge) cat "$d/merge-output"; printf 'secret-looking stderr\n' >&2; exit $(cat "$d/merge-status") ;;
esac
"#;

struct Fake {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    target: PathBuf,
    source: PathBuf,
}

fn fake(version: &str) -> Fake {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let script = dir.join("keepassxc-cli");
    fs::write(&script, SCRIPT).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(dir.join("version"), version).unwrap();
    let target = dir.join("main.kdbx");
    let source = dir.join("main.sync-conflict-20261215-101112-ABCDEFG.kdbx");
    fs::write(dir.join("main.kdbx.xml"), kdbx::scenario1(kdbx::Side::Main, false)).unwrap();
    fs::write(dir.join("main.sync-conflict-20261215-101112-ABCDEFG.kdbx.xml"), kdbx::scenario1(kdbx::Side::Conflict, false)).unwrap();
    fs::write(dir.join("merge-output"), include_str!("data/keepassxc-2.8.0-dry-run-1.txt")).unwrap();
    fs::write(dir.join("merge-status"), "0").unwrap();
    Fake { _tmp: tmp, dir, target, source }
}

fn password() -> Vec<u8> {
    random_bytes(16).iter().map(|b| format!("{b:02x}")).collect::<String>().into_bytes()
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap()
}

#[test]
fn the_password_reaches_stdin_only_and_the_environment_is_fixed() {
    let f = fake("keepassxc-cli 2.8.0\n");
    let tool = KeepassxcCli::at(&f.dir.join("keepassxc-cli")).unwrap();
    assert_eq!(tool.version(), Version(2, 8, 0));
    let pw = password();
    let key = f.dir.join("key.keyx");
    let credentials = Credentials { password: Secret::new(pw.clone()), key_file: Some(key.clone()) };
    std::env::set_var("EDE_SECRETS_CANARY", "inherited");
    let report = tool.dry_run(&f.target, &f.source, &credentials).unwrap();
    assert!(report.unparsed.is_empty(), "{:?}", report.unparsed);
    assert_eq!(report.added.len(), 2);
    let pw = String::from_utf8(pw).unwrap();
    for cmd in ["export", "merge"] {
        assert_eq!(read(&f.dir, &format!("stdin.{cmd}")), format!("{pw}\n"), "{cmd}: the password and one line break on stdin");
        let args = read(&f.dir, &format!("args.{cmd}"));
        let env = read(&f.dir, &format!("env.{cmd}"));
        assert!(!args.contains(&pw) && !env.contains(&pw), "{cmd}: never in argv or the environment");
        assert!(!env.contains("EDE_SECRETS_CANARY"), "nothing inherited");
        for line in env.lines() {
            let name = line.split('=').next().unwrap();
            assert!(["LC_ALL", "LANG", "LANGUAGE", "PATH", "HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "PWD", "SHLVL", "_"].contains(&name), "{cmd}: unexpected {name}");
        }
        assert!(env.contains("LC_ALL=C\n") && env.contains("LANGUAGE=en\n") && env.contains("HOME=/nonexistent\n"));
    }
    let args: Vec<String> = read(&f.dir, "args.merge").lines().map(Into::into).collect();
    let expected = ["merge", "--same-credentials", "--dry-run", "--key-file", key.to_str().unwrap(), "--", f.target.to_str().unwrap(), f.source.to_str().unwrap()];
    assert_eq!(args, expected);
    let args: Vec<String> = read(&f.dir, "args.export").lines().map(Into::into).collect();
    assert_eq!(args[..5], ["export", "--format", "xml", "--key-file", key.to_str().unwrap()]);

    // Merge without --dry-run; an empty password with a key file = --no-password, nothing on stdin.
    fs::write(f.dir.join("merge-output"), include_str!("data/keepassxc-2.8.0-merge-1.txt")).unwrap();
    let keyfile_only = Credentials { password: Secret::new(Vec::new()), key_file: Some(key.clone()) };
    let report = tool.merge(&f.target, &f.source, &keyfile_only).unwrap();
    assert!(report.unparsed.is_empty());
    let args = read(&f.dir, "args.merge");
    assert!(args.contains("--no-password\n") && !args.contains("--dry-run"));
    assert_eq!(read(&f.dir, "stdin.merge"), "");
}

#[test]
fn refused_before_running() {
    let f = fake("keepassxc-cli 2.8.0\n");
    let tool = KeepassxcCli::at(&f.dir.join("keepassxc-cli")).unwrap();
    let key = Some(f.dir.join("key.keyx"));
    let cases = [
        (Credentials { password: Secret::new(Vec::new()), key_file: None }, "neither a password nor a key file"),
        (Credentials { password: Secret::new(b"two\nlines".to_vec()), key_file: key.clone() }, "the password has a line break or a zero byte, which keepassxc-cli cannot read"),
        (Credentials { password: Secret::new(vec![0xff, 0xfe]), key_file: key }, "the password is not UTF-8 text"),
        (Credentials { password: Secret::new(b"x".to_vec()), key_file: Some(PathBuf::from("key.keyx")) }, "the key file's path is not absolute"),
    ];
    for (credentials, expected) in cases {
        assert_eq!(tool.dry_run(&f.target, &f.source, &credentials).unwrap_err().0, expected);
    }
    let ok = Credentials { password: Secret::new(b"x".to_vec()), key_file: None };
    assert_eq!(tool.dry_run(Path::new("main.kdbx"), &f.source, &ok).unwrap_err().0, "a database path is not absolute");
    assert!(!f.dir.join("args.merge").exists() && !f.dir.join("args.export").exists(), "nothing ran");
}

#[test]
fn a_failed_merge_says_what_failed_not_what_stderr_said() {
    let f = fake("keepassxc-cli 2.8.0\n");
    let tool = KeepassxcCli::at(&f.dir.join("keepassxc-cli")).unwrap();
    fs::write(f.dir.join("merge-status"), "3").unwrap();
    let credentials = Credentials { password: Secret::new(password()), key_file: None };
    let e = tool.merge(&f.target, &f.source, &credentials).unwrap_err();
    assert_eq!(e.0, "keepassxc-cli failed (exit status 3)");
}

#[test]
fn old_or_odd_versions_are_unusable() {
    for (printed, expected) in [
        ("keepassxc-cli 2.7.9\n", Unusable::TooOld(Version(2, 7, 9))),
        ("keepassxc-cli 2.6.6\n", Unusable::TooOld(Version(2, 6, 6))),
        ("something else\n", Unusable::Probe("no version number".into())),
    ] {
        let f = fake(printed);
        assert_eq!(KeepassxcCli::at(&f.dir.join("keepassxc-cli")).unwrap_err(), expected);
    }
    let f = fake("keepassxc-cli 2.7.10\n");
    assert_eq!(KeepassxcCli::at(&f.dir.join("keepassxc-cli")).unwrap().version(), Version(2, 7, 10));
    assert!(matches!(KeepassxcCli::at(Path::new("keepassxc-cli")), Err(Unusable::NotAbsolute(_))));
    assert_eq!(KeepassxcCli::at(&f.dir.join("missing")).unwrap_err(), Unusable::NotFound);
}

#[test]
fn a_child_past_its_time_limit_is_stopped() {
    let f = fake("keepassxc-cli 2.8.0\n");
    let tool = KeepassxcCli::at(&f.dir.join("keepassxc-cli")).unwrap().with_timeout(Duration::from_millis(300));
    fs::write(f.dir.join("hang"), "").unwrap();
    let credentials = Credentials { password: Secret::new(password()), key_file: None };
    let start = Instant::now();
    let e = tool.dry_run(&f.target, &f.source, &credentials).unwrap_err();
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
    assert!(e.0.starts_with("keepassxc-cli did not finish within"), "{}", e.0);
}
