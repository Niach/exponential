//! The KeePassXC associations in the keyring (#EDE-316), against an
//! ISOLATED keyring only: a private `dbus-run-session` whose configuration
//! has an empty service folder (nothing is activated), a throwaway
//! `gnome-keyring-daemon` in a throwaway HOME and runtime folder, unlocked
//! with a random password this test generates and never prints. Never the
//! person's keyring or session bus. Ignored by default (needs
//! dbus-run-session and gnome-keyring-daemon):
//!
//! ```sh
//! EXP_TEST_TMP=~/.cache/exp-<session> cargo test -p ede-secrets-service --test keyring -- --ignored
//! ```

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use ede_secrets::{
    adapter::{BackendId, Secret},
    keepassxc::{Association, AssociationStore},
};
use ede_secrets_service::keyring::KeyringStore;

/// Kills only the children this test started, by their handles.
struct Rig {
    _tmp: tempfile::TempDir,
    bus: Child,
    keyring: Option<Child>,
    address: String,
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Some(mut k) = self.keyring.take() {
            let _ = k.kill();
            let _ = k.wait();
        }
        // Closing its stdin ends the shell; dbus-run-session then ends its bus.
        drop(self.bus.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if matches!(self.bus.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.bus.kill();
        let _ = self.bus.wait();
    }
}

fn random(n: usize) -> String {
    let mut bytes = vec![0u8; n];
    std::io::Read::read_exact(&mut fs::File::open("/dev/urandom").unwrap(), &mut bytes).unwrap();
    bytes.iter().map(|b| b"abcdefghijklmnopqrstuvwxyz0123456789"[*b as usize % 36] as char).collect()
}

fn rig() -> Rig {
    let tmp = match std::env::var_os("EXP_TEST_TMP") {
        Some(d) => tempfile::tempdir_in(d).unwrap(),
        None => tempfile::tempdir().unwrap(),
    };
    let root = tmp.path().canonicalize().unwrap();
    let (home, run, services) = (root.join("home"), root.join("run"), root.join("services"));
    for d in [&home, &run, &services] {
        fs::create_dir_all(d).unwrap();
    }
    fs::set_permissions(&run, fs::Permissions::from_mode(0o700)).unwrap();
    // A session bus that activates nothing: one empty service folder.
    let config = root.join("bus.conf");
    fs::write(
        &config,
        format!(
            r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:dir={}</listen><servicedir>{}</servicedir>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"#,
            run.display(),
            services.display()
        ),
    )
    .unwrap();
    let env = |c: &mut Command| {
        c.env_clear().env("HOME", &home).env("XDG_RUNTIME_DIR", &run).env("XDG_DATA_HOME", home.join(".local/share")).env("XDG_CONFIG_HOME", home.join(".config")).env("XDG_CACHE_HOME", home.join(".cache")).env("PATH", "/usr/bin:/bin");
    };
    let mut bus = Command::new("dbus-run-session");
    env(&mut bus);
    bus.arg(format!("--config-file={}", config.display())).args(["--", "/bin/sh", "-c", r#"printf '%s\n' "$DBUS_SESSION_BUS_ADDRESS"; exec cat >/dev/null"#]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut bus = bus.spawn().unwrap();
    let mut address = String::new();
    BufReader::new(bus.stdout.take().unwrap()).read_line(&mut address).unwrap();
    let address = address.trim().to_string();
    assert!(address.starts_with("unix:"), "the private bus: {address:?}");
    assert!(address.contains(run.to_str().unwrap()), "the bus lives in the throwaway runtime folder");

    let mut keyring = Command::new("gnome-keyring-daemon");
    env(&mut keyring);
    keyring.env("DBUS_SESSION_BUS_ADDRESS", &address).args(["--foreground", "--unlock", "--components=secrets"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut keyring = keyring.spawn().unwrap();
    let password = random(32);
    keyring.stdin.take().unwrap().write_all(password.as_bytes()).unwrap();
    drop(password);
    let mut rig = Rig { _tmp: tmp, bus, keyring: Some(keyring), address };
    // Wait for its name on the private bus.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if KeyringStore::at(&rig.address).and_then(|s| s.load()).is_ok() {
            break;
        }
        assert!(Instant::now() < deadline, "the throwaway keyring did not come up");
        assert!(rig.keyring.as_mut().unwrap().try_wait().unwrap().is_none(), "gnome-keyring-daemon ended");
        thread::sleep(Duration::from_millis(100));
    }
    rig
}

#[test]
#[ignore = "needs dbus-run-session and gnome-keyring-daemon; run by hand (see the module doc)"]
fn associations_live_in_an_isolated_keyring() {
    let rig = rig();
    let mut store = KeyringStore::at(&rig.address).unwrap();
    assert!(store.load().unwrap().is_empty(), "a fresh keyring");
    let key = random(44);
    store.save(&BackendId("keepass:/t/Work.kdbx".into()), Association { id: "ede-test".into(), key: Secret::new(key.clone().into_bytes()), hash: "hash-work".into() }).unwrap();
    store.save(&BackendId("keepass:/t/Home.kdbx".into()), Association { id: "ede-home".into(), key: Secret::new(b"other".to_vec()), hash: "hash-home".into() }).unwrap();
    // Again for the same backend: replaced, not doubled.
    store.save(&BackendId("keepass:/t/Work.kdbx".into()), Association { id: "ede-test".into(), key: Secret::new(key.clone().into_bytes()), hash: "hash-work".into() }).unwrap();

    let other = KeyringStore::at(&rig.address).unwrap();
    let loaded = other.load().unwrap();
    let got: Vec<(&str, &str, &str)> = loaded.iter().map(|(b, a)| (b.0.as_str(), a.id.as_str(), a.hash.as_str())).collect();
    assert_eq!(got, [("keepass:/t/Home.kdbx", "ede-home", "hash-home"), ("keepass:/t/Work.kdbx", "ede-test", "hash-work")]);
    assert_eq!(loaded[1].1.key.expose(), key.as_bytes());
    assert!(!format!("{loaded:?}").contains(&key), "the key prints as its type");
}
