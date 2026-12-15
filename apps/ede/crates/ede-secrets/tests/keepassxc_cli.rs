//! The whole keeper with the real `keepassxc-cli` (#EDE-316 slice 2),
//! ignored by default: it needs keepassxc-cli 2.7.10 or newer at
//! /usr/bin or /usr/local/bin. Only THROWAWAY databases, made here from
//! the XML in `common::kdbx`, protected by a throwaway key file and a
//! random password this test generates and never prints. Run it with the
//! temporary folder in a place of your own:
//!
//! ```sh
//! TMPDIR=~/.cache/exp-<session> cargo test -p ede-secrets --test keepassxc_cli -- --ignored --test-threads 1
//! ```

mod common;

use std::{
    cell::Cell,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::SystemTime,
};

use common::{
    kdbx::{self, Side as S, WEIRD},
    random_bytes, snapshot,
};
use ede_secrets::{
    adapter::Secret,
    sync::{
        backup::{self, MANIFEST, MOVED_DIR},
        keeper::*,
        keepassxc::KeepassxcCli,
        scan::conflicts_of,
    },
};

const COPY_A: &str = "Passwords.sync-conflict-20261201-080000-AAAAAAA.kdbx";
const COPY_B: &str = "Passwords.sync-conflict-20261215-101112-BBBBBBB.kdbx";

struct Rig {
    _tmp: tempfile::TempDir,
    synced: PathBuf,
    backups: PathBuf,
    main: PathBuf,
    cli: KeepassxcCli,
    credentials: Credentials,
}

/// The fixed environment the runner uses, for the test's own CLI calls.
fn cli(cli: &KeepassxcCli, args: &[&str], stdin: &[u8]) -> (bool, Vec<u8>) {
    let mut child = Command::new(cli.binary())
        .args(args)
        .env_clear()
        .env("LC_ALL", "C")
        .env("LANGUAGE", "en")
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/nonexistent")
        .env("XDG_CONFIG_HOME", "/nonexistent")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.success(), out.stdout)
}

impl Rig {
    fn new() -> Self {
        let cli = KeepassxcCli::find().expect("keepassxc-cli 2.7.10+ at /usr/bin or /usr/local/bin");
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let synced = root.join("Sync");
        fs::create_dir(&synced).unwrap();
        let key = root.join("throwaway.key");
        fs::write(&key, random_bytes(64)).unwrap();
        // 32 hex characters, never printed.
        let password: Vec<u8> = random_bytes(16).iter().map(|b| format!("{b:02x}")).collect::<String>().into_bytes();
        let credentials = Credentials { password: Secret::new(password), key_file: Some(key) };
        let rig = Self { backups: root.join("backups"), main: synced.join("Passwords.kdbx"), _tmp: tmp, synced, cli, credentials };
        rig.import(&kdbx::scenario1(S::Main, true), &rig.main);
        rig.import(&kdbx::scenario1(S::Conflict, true), &rig.synced.join(COPY_A));
        rig.import(&kdbx::scenario1(S::Later, true), &rig.synced.join(COPY_B));
        rig
    }

    fn import(&self, xml: &str, to: &Path) {
        let source = to.with_extension("xml");
        fs::write(&source, xml).unwrap();
        let mut twice = self.credentials.password.expose().to_vec();
        twice.push(b'\n');
        twice.extend_from_within(..);
        let key = self.credentials.key_file.as_ref().unwrap();
        let (ok, _) = cli(&self.cli, &["import", "-q", "-p", "--set-key-file", key.to_str().unwrap(), source.to_str().unwrap(), to.to_str().unwrap()], &twice);
        fs::remove_file(&source).unwrap();
        assert!(ok, "import {}", to.display());
    }

    /// One attribute of an entry in the merged file (throwaway values).
    fn show(&self, entry: &str, attribute: &str) -> String {
        let key = self.credentials.key_file.as_ref().unwrap();
        let mut stdin = self.credentials.password.expose().to_vec();
        stdin.push(b'\n');
        let (ok, out) = cli(&self.cli, &["show", "-q", "-k", key.to_str().unwrap(), "-a", attribute, "--", self.main.to_str().unwrap(), entry], &stdin);
        assert!(ok, "show {entry} {attribute}");
        String::from_utf8(out).unwrap().trim_end().to_string()
    }

    fn config(&self) -> KeeperConfig {
        KeeperConfig { enabled: true, known: vec![self.main.clone()], synced_folders: vec![self.synced.clone()], backup_root: Some(self.backups.clone()), ..KeeperConfig::default() }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Pass,
    /// The second merge fails after the real one ran.
    FailSecondMerge,
    /// KeePassXC saves the main file during the first merge.
    SaveMain,
}

/// The real tool, watched: the main file keeps its bytes until the end.
struct Watched<'a> {
    cli: &'a KeepassxcCli,
    main: &'a Path,
    original: Vec<u8>,
    mode: Mode,
    merges: Cell<usize>,
    saved: Vec<u8>,
}

impl MergeTool for Watched<'_> {
    fn dry_run(&self, target: &Path, source: &Path, credentials: &Credentials) -> Result<Report, MergeError> {
        assert_eq!(fs::read(self.main).unwrap(), self.original, "the main file is untouched during the dry run");
        assert!(!target.starts_with(self.main.parent().unwrap()), "the tool never runs in the synced folder");
        self.cli.dry_run(target, source, credentials)
    }

    fn merge(&self, target: &Path, source: &Path, credentials: &Credentials) -> Result<Report, MergeError> {
        let n = self.merges.get() + 1;
        self.merges.set(n);
        if !(self.mode == Mode::SaveMain && n > 1) {
            assert_eq!(fs::read(self.main).unwrap(), self.original, "the main file is untouched until the merges are done");
        }
        let report = self.cli.merge(target, source, credentials)?;
        match self.mode {
            Mode::FailSecondMerge if n == 2 => return Err(MergeError("forced failure".into())),
            Mode::SaveMain if n == 1 => fs::write(self.main, &self.saved).unwrap(),
            _ => {}
        }
        Ok(report)
    }
}

fn titles<'a>(list: impl IntoIterator<Item = &'a EntryRef>) -> Vec<String> {
    let mut v: Vec<String> = list.into_iter().map(|e| e.title.clone()).collect();
    v.sort();
    v
}

#[test]
#[ignore = "needs keepassxc-cli; run by hand (see the module doc)"]
fn the_keeper_merges_real_databases_and_reports_every_case() {
    let rig = Rig::new();
    let original = fs::read(&rig.main).unwrap();
    let copies: Vec<(PathBuf, Vec<u8>)> = conflicts_of(&rig.main).unwrap().into_iter().map(|c| (c.path.clone(), fs::read(&c.path).unwrap())).collect();
    assert_eq!(copies.len(), 2);
    let tool = Watched { cli: &rig.cli, main: &rig.main, original: original.clone(), mode: Mode::Pass, merges: Cell::new(0), saved: Vec::new() };
    let config = rig.config();
    let outcome = Keeper { config: &config, tool: &tool }.run(&rig.main, &rig.credentials, SystemTime::now());
    assert!(outcome.error.is_none(), "{}", outcome.error.as_ref().unwrap());
    assert_eq!(outcome.trail, [Phase::Detected, Phase::BackedUp, Phase::DryRun, Phase::Merged, Phase::Moved, Phase::Done]);

    // Copy A (the other device): the six cases.
    for report in [&outcome.dry_run[0].report, &outcome.merged[0].report] {
        assert!(report.unparsed.is_empty(), "{:?}", report.unparsed);
        assert_eq!(titles(&report.added), ["New 'one'/x", "Y"]);
        let both: Vec<(&str, Side)> = report.changed_both.iter().map(|b| (b.entry.title.as_str(), b.winner)).collect();
        assert_eq!(both, [("E1", Side::Target), ("E2", Side::Target)]);
        let returned: Vec<(&str, Side)> = report.returned.iter().map(|r| (r.entry.title.as_str(), r.deleted_on)).collect();
        assert_eq!(returned, [("D", Side::Target)]);
    }
    // Copy B (deleted D and D2 permanently, added Z), merged after A.
    let b = &outcome.merged[1].report;
    assert!(b.unparsed.is_empty(), "{:?}", b.unparsed);
    assert_eq!(titles(&b.added), ["Z"]);
    assert!(b.changed_both.is_empty(), "{:?}", b.changed_both);
    let mut returned: Vec<(&str, Side)> = b.returned.iter().map(|r| (r.entry.title.as_str(), r.deleted_on)).collect();
    returned.sort_by_key(|r| r.0);
    assert_eq!(returned, [("D", Side::Source), ("D2", Side::Source)]);

    // The merged main file.
    assert_ne!(fs::read(&rig.main).unwrap(), original);
    assert_eq!(rig.show("E1", "UserName"), "new-user", "the newer side won as a whole");
    assert_eq!(rig.show("E1", "Password"), "throwaway-old");
    assert_eq!(rig.show("Recycle Bin/E2", "Password"), "throwaway-main", "binned there, the change here kept");
    for back in ["D", "D2", "X", "Y", "Z"] {
        assert_eq!(rig.show(back, "Title"), back);
    }
    assert_eq!(rig.show("T", "otp"), kdbx::OTP, "TOTP untouched");
    // Names with slashes are no CLI paths: read them from the summary.
    let summary = rig.cli.summary(&rig.main, &rig.credentials).unwrap();
    assert_eq!(summary.entries.len(), 11);
    assert_eq!(summary.entries[&kdbx::uuid(13)].group, ["Root", kdbx::WEIRD_GROUP], "the move kept");
    assert_eq!(summary.entries[&kdbx::uuid(15)].title, WEIRD);
    assert_eq!(summary.entries[&kdbx::uuid(15)].history.len(), 1, "the one-sided change, its old version in History");

    // Backups verified; the conflict copies moved into the backup.
    let backup = outcome.backup.unwrap();
    backup::verify(&backup).unwrap();
    assert_eq!(fs::read(backup.dir.join("Passwords.kdbx")).unwrap(), original);
    for (path, bytes) in &copies {
        let name = path.file_name().unwrap();
        assert!(!path.exists());
        assert_eq!(&fs::read(backup.dir.join(MOVED_DIR).join(name)).unwrap(), bytes);
        assert_eq!(&fs::read(backup.dir.join(name)).unwrap(), bytes);
    }
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(backup.dir.join(MANIFEST)).unwrap()).unwrap();
    assert_eq!(manifest["moved"].as_array().unwrap().len(), 2);
    let names: Vec<String> = fs::read_dir(&rig.synced).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(names, ["Passwords.kdbx"]);
    // No XML export anywhere: only the databases, the manifest and the key.
    for (path, _) in snapshot(rig._tmp.path()) {
        assert!(path.extension().is_some_and(|e| e == "kdbx" || e == "json" || e == "key"), "{}", path.display());
    }
}

#[test]
#[ignore = "needs keepassxc-cli; run by hand (see the module doc)"]
fn a_failing_tool_or_a_main_file_saved_mid_run_changes_nothing() {
    for mode in [Mode::FailSecondMerge, Mode::SaveMain] {
        let rig = Rig::new();
        let original = fs::read(&rig.main).unwrap();
        let saved = fs::read(rig.synced.join(COPY_B)).unwrap();
        let before = snapshot(&rig.synced);
        let tool = Watched { cli: &rig.cli, main: &rig.main, original, mode, merges: Cell::new(0), saved: saved.clone() };
        let config = rig.config();
        let outcome = Keeper { config: &config, tool: &tool }.run(&rig.main, &rig.credentials, SystemTime::now());
        assert_eq!(outcome.phase(), Some(Phase::Failed));
        let after = snapshot(&rig.synced);
        match mode {
            Mode::FailSecondMerge => {
                assert!(matches!(&outcome.error, Some(KeeperError::Tool(Step::Merge, e)) if e.0 == "forced failure"), "{:?}", outcome.error);
                assert_eq!(after, before, "every file byte for byte as before");
            }
            _ => {
                assert!(matches!(outcome.error, Some(KeeperError::MainChanged)), "{:?}", outcome.error);
                for ((path, bytes), (path2, bytes2)) in before.iter().zip(&after) {
                    assert_eq!(path, path2);
                    if *path == rig.main {
                        assert_eq!(bytes2, &saved, "KeePassXC's save stands");
                    } else {
                        assert_eq!(bytes, bytes2, "{}", path.display());
                    }
                }
            }
        }
        backup::verify(outcome.backup.as_ref().unwrap()).unwrap();
    }
}

#[test]
#[ignore = "needs keepassxc-cli; run by hand (see the module doc)"]
fn wrong_credentials_a_key_file_alone_and_the_time_limit() {
    let rig = Rig::new();
    let copy = rig.synced.join(COPY_A);
    let wrong = Credentials { password: Secret::new(b"not-the-password".to_vec()), key_file: rig.credentials.key_file.clone() };
    assert_eq!(rig.cli.dry_run(&rig.main, &copy, &wrong).unwrap_err().0, "the password or key file does not open the database");
    let missing = Credentials { password: Secret::new(rig.credentials.password.expose().to_vec()), key_file: Some(rig.synced.join("missing.key")) };
    assert_eq!(rig.cli.dry_run(&rig.main, &copy, &missing).unwrap_err().0, "the key file could not be read");
    let fast = rig.cli.clone().with_timeout(std::time::Duration::from_millis(1));
    assert!(fast.dry_run(&rig.main, &copy, &rig.credentials).unwrap_err().0.starts_with("keepassxc-cli did not finish"));

    // A database protected by the key file alone: --no-password.
    let only_key = rig.synced.join("KeyOnly.kdbx");
    let key = rig.credentials.key_file.as_ref().unwrap();
    let xml = rig.synced.join("KeyOnly.xml");
    fs::write(&xml, kdbx::scenario2(S::Main)).unwrap();
    let (ok, _) = cli(&rig.cli, &["import", "-q", "--set-key-file", key.to_str().unwrap(), xml.to_str().unwrap(), only_key.to_str().unwrap()], b"");
    fs::remove_file(&xml).unwrap();
    assert!(ok);
    let other = rig.synced.join("KeyOnly.sync-conflict-20261215-101112-CCCCCCC.kdbx");
    fs::write(&xml, kdbx::scenario2(S::Conflict)).unwrap();
    let (ok, _) = cli(&rig.cli, &["import", "-q", "--set-key-file", key.to_str().unwrap(), xml.to_str().unwrap(), other.to_str().unwrap()], b"");
    fs::remove_file(&xml).unwrap();
    assert!(ok);
    let key_only = Credentials { password: Secret::new(Vec::new()), key_file: rig.credentials.key_file.clone() };
    let report = rig.cli.dry_run(&only_key, &other, &key_only).unwrap();
    assert!(report.unparsed.is_empty(), "{:?}", report.unparsed);
    assert_eq!(titles(&report.added), ["in new group"]);
    assert_eq!(report.changed_both.iter().map(|b| (b.entry.title.as_str(), b.winner)).collect::<Vec<_>>(), [("B2", Side::Source)]);
    assert_eq!(report.returned.iter().map(|r| (r.entry.title.as_str(), r.deleted_on)).collect::<Vec<_>>(), [("D2", Side::Source)]);
}
