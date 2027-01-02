//! #EXP-2807: an Exponential account and an ARC side by side under ONE
//! daemon, and an older arcd brought over and put back, against a scratch
//! home with a stand-in `systemctl` (it runs the units' commands). No
//! network: the account's instance is a dead local port, the ARC's endpoint
//! is local.
#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use api::accounts::AuthStore;
use api::login::AuthUser;
use serde_json::{json, Value};

/// Starts, stops and restarts user units: the pid of each in `$UNIT_PIDS`.
const SYSTEMCTL: &str = r#"#!/bin/bash
[ "$1" = --user ] && shift
verb=$1; shift
now=; unit=
for arg in "$@"; do case "$arg" in --now) now=1;; -*) ;; *) unit=${arg%.service};; esac; done
file="$XDG_CONFIG_HOME/systemd/user/$unit.service"
pidfile="$UNIT_PIDS/$unit"
echo "$verb $now $unit" >> "$UNIT_PIDS/log"
stop() {
  [ -f "$pidfile" ] || return 0
  pid=$(cat "$pidfile"); rm -f "$pidfile"
  kill -TERM "$pid" 2>/dev/null
  for _ in $(seq 300); do kill -0 "$pid" 2>/dev/null || return 0; sleep 0.1; done
  kill -KILL "$pid" 2>/dev/null
}
start() {
  [ -f "$file" ] || exit 5
  exec=$(sed -n 's/^ExecStart=//p' "$file")
  env=$(sed -n 's/^Environment=//p' "$file")
  # systemd creates the unit's log.
  log=$(sed -n 's/^StandardOutput=append://p' "$file"); [ -z "$log" ] || : >> "$log"
  setsid env $env $exec </dev/null >>"$UNIT_PIDS/$unit.log" 2>&1 &
  echo $! > "$pidfile"
}
runs() { kill -0 "$(cat "$pidfile" 2>/dev/null || echo 0x)" 2>/dev/null; }
link="$XDG_CONFIG_HOME/systemd/user/default.target.wants/$unit.service"
case "$verb" in
  enable) mkdir -p "${link%/*}"; ln -sf "$file" "$link"; if [ -n "$now" ]; then runs || start; fi;;
  start) runs || start;;
  stop) stop;;
  restart) stop; start;;
  disable) rm -f "$link"; if [ -n "$now" ]; then stop; fi;;
esac
exit 0
"#;

/// The older arcd: holds its pidfile, and says when it let go of the key.
const OLD_ARCD: &str = r#"#!/bin/bash
trap 'sleep 1; rm -f "$ARCD_DATA_DIR/cli-daemon.pid"; date +%s%N > "$UNIT_PIDS/old-arcd-ended"; exit 0' TERM
echo $$ > "$ARCD_DATA_DIR/cli-daemon.pid"
while :; do sleep 0.1; done
"#;

/// Once the test run `$1` is gone: ends what still runs out of its home `$2`
/// and removes that. A killed run does neither itself.
const CLEAN_UP: &str = r#"
while kill -0 "$1" 2>/dev/null; do sleep 1; done
[ -d "$2" ] && [ ! -e "$2/kept" ] || exit 0
# By the home in their environment, not by a pid from back then: that may be somebody else's by now.
left() { grep -lsF -- "$2/" /proc/[0-9]*/environ | cut -d/ -f3; }
for signal in TERM KILL; do
  for pid in $(left "$@"); do kill -$signal "$pid" 2>/dev/null; done
  for _ in $(seq 50); do [ -n "$(left "$@")" ] || break; sleep 0.1; done
done
rm -rf -- "$2"
"#;

fn clean_up_after(run: &str, root: &Path) {
    use std::os::unix::process::CommandExt as _;
    let none = std::process::Stdio::null;
    Command::new("/bin/sh").args(["-c", CLEAN_UP, "sh", run]).arg(root)
        // A group of its own: Ctrl-C ends the run, not this.
        .process_group(0)
        .stdin(none()).stdout(none()).stderr(none())
        .spawn()
        .unwrap();
}

/// What runs left behind that were killed together with their clean-up.
fn clean_up_older_runs() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        for entry in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(run) = name.strip_prefix("exp-arc-").and_then(|rest| rest.rsplit('-').next()) else { continue };
            if run.parse::<u32>().is_ok() && !Path::new("/proc").join(run).exists() {
                clean_up_after(run, &entry.path());
            }
        }
    });
}

/// Every executable these tests run is written by a child `sh` (`$1` = the
/// source, `$2` = `to`). A write descriptor of this process could leak into a
/// sibling test's fork (open there until that child execs), and running the
/// file meanwhile fails with ETXTBSY (#EXP-2907; as `coding`'s run shim).
fn write_by_child(script: &str, source: &str, to: &Path) {
    let status = Command::new("/bin/sh").args(["-c", script, "sh", source]).arg(to).status().unwrap();
    assert!(status.success(), "writing {}: {status}", to.display());
}

struct Machine {
    root: PathBuf,
}

impl Machine {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("exp-arc-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        clean_up_older_runs();
        let machine = Self { root };
        for dir in ["fake", "units", "run/systemd"] {
            std::fs::create_dir_all(machine.root.join(dir)).unwrap();
        }
        clean_up_after(&std::process::id().to_string(), &machine.root);
        std::fs::create_dir_all(machine.config().join("systemd/user")).unwrap();
        std::fs::create_dir_all(machine.bin()).unwrap();
        std::fs::create_dir_all(machine.data()).unwrap();
        std::fs::write(machine.data().join("settings.json"), "{\"cliAutoUpdate\": false}\n").unwrap();
        machine.script("fake/systemctl", SYSTEMCTL);
        machine.script("fake/loginctl", "#!/bin/sh\necho yes\n");
        write_by_child(
            r#"cp -- "$1" "$2" && chmod 755 "$2""#,
            env!("CARGO_BIN_EXE_exponential"),
            &machine.bin().join("exponential"),
        );
        machine
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }
    fn config(&self) -> PathBuf {
        self.home().join(".config")
    }
    fn bin(&self) -> PathBuf {
        self.home().join(".local/bin")
    }
    fn data(&self) -> PathBuf {
        self.home().join(".local/share/exponential")
    }
    fn old(&self) -> PathBuf {
        self.home().join(".local/share/arcd")
    }
    fn units(&self) -> PathBuf {
        self.root.join("units")
    }

    fn script(&self, path: &str, text: &str) {
        write_by_child(r#"printf '%s' "$1" > "$2" && chmod 755 "$2""#, text, &self.root.join(path));
    }

    fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", self.root.join("fake").display()))
            .env("HOME", self.home())
            .env("USER", "tester")
            .env("XDG_DATA_HOME", self.home().join(".local/share"))
            .env("XDG_CONFIG_HOME", self.config())
            .env("XDG_CACHE_HOME", self.home().join(".cache"))
            .env("XDG_RUNTIME_DIR", self.root.join("run"))
            .env("UNIT_PIDS", self.units())
            .env("EXP_DIAGNOSTICS", "0")
            .env("RUST_LOG", "info")
            .stdin(std::process::Stdio::null());
        command
    }

    fn run(&self, name: &str, args: &[&str]) -> Output {
        self.command(&self.bin().join(name)).args(args).output().unwrap()
    }

    fn systemctl(&self, args: &[&str]) {
        assert!(self.command(&self.root.join("fake/systemctl")).args(args).status().unwrap().success());
    }

    fn sign_in(&self) {
        let user = AuthUser {
            id: "user-a".into(),
            email: "a@example.test".into(),
            name: None,
            is_admin: None,
            onboarding_completed_at: None,
        };
        AuthStore::load(self.data()).sign_in("http://127.0.0.1:9", "token", &user).unwrap();
    }

    /// A pairing under `data`, from the proto's test vectors.
    fn pair(&self, data: &Path) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../arc/fixtures/registry/chain.json");
        let chain: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let text = |value: &Value| value.as_str().unwrap().to_string();
        let device = text(&chain["endpoint"]["ed25519_pk"]);
        let store = data.join("arc").join(&device);
        std::fs::create_dir_all(store.join("voices/mine")).unwrap();
        std::fs::write(store.join("voices/mine/voice.wav"), "wav").unwrap();
        std::fs::create_dir_all(store.join("speech/talk/models")).unwrap();
        std::fs::write(store.join("speech/talk/models/stt.gguf"), "stt").unwrap();
        std::fs::write(store.join("identity"), unhex(&text(&chain["endpoint"]["ed25519_seed"]))).unwrap();
        std::fs::set_permissions(store.join("identity"), std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(store.join("cert"), unhex(&text(&chain["endpoint"]["cert"]))).unwrap();
        let mut registry = unhex(&text(&chain["user_pk"]));
        for side in ["arc", "endpoint"] {
            let cert = unhex(&text(&chain[side]["cert"]));
            registry.push(1);
            registry.extend((cert.len() as u16).to_le_bytes());
            registry.extend(cert);
        }
        std::fs::write(store.join("registry"), registry).unwrap();
        let backends = json!({"backends": [{
            "id": "arc",
            "kind": "arc",
            "config": {
                "device": device, "user": text(&chain["user_pk"]), "name": "box", "agent": "claude",
                "cwd": self.home(), "language": "auto", "speech": false, "local": true,
            },
        }]});
        std::fs::write(data.join("backends.json"), backends.to_string()).unwrap();
        device
    }

    /// The older arcd, installed and running.
    fn old_arcd(&self) -> String {
        std::fs::create_dir_all(self.old()).unwrap();
        let device = self.pair(&self.old());
        self.script("home/.local/bin/arcd", OLD_ARCD);
        std::fs::write(
            self.config().join("systemd/user/arcd.service"),
            format!(
                "[Service]\nExecStart={} daemon\nEnvironment=ARCD_DATA_DIR={}\n",
                self.bin().join("arcd").display(),
                self.old().display()
            ),
        )
        .unwrap();
        self.systemctl(&["--user", "enable", "--now", "arcd.service"]);
        wait("the older arcd", || self.old_pid().is_some());
        device
    }

    fn old_pid(&self) -> Option<u32> {
        runner_core::host::daemon_pid(&self.old())
    }

    fn worker(&self, id: &str) -> Option<u32> {
        runner_core::host::live_pid(&self.data().join("backends").join(id).join("worker.pid"))
    }

    fn ids(&self) -> Vec<String> {
        let registry = runner_core::backends::Registry::load(&self.data()).unwrap().unwrap_or_default();
        registry.ids().into_iter().map(str::to_string).collect()
    }

    /// What the daemon said, for a failed assertion.
    fn logs(&self) -> String {
        let mut text = String::new();
        for dir in [self.data().join("logs"), self.units()] {
            for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let log = std::fs::read_to_string(file.path()).unwrap_or_default();
                text.push_str(&format!("\n== {}\n{log}", file.path().display()));
            }
        }
        text
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        for unit in ["arcd", "exponential-daemon"] {
            let _ = self
                .command(&self.root.join("fake/systemctl"))
                .args(["disable", "--now", unit])
                .status();
        }
        if std::thread::panicking() {
            // Stays for a look.
            let _ = std::fs::write(self.root.join("kept"), "");
        } else {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap()).collect()
}

fn wait(what: &str, until: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !until() {
        assert!(Instant::now() < deadline, "{what}: not in 60s");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn text(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

/// The ARC's settings in the registry of `data`.
fn config(data: &Path) -> Value {
    let registry: Value = serde_json::from_slice(&std::fs::read(data.join("backends.json")).unwrap()).unwrap();
    registry["backends"].as_array().unwrap().iter().find(|entry| entry["kind"] == "arc").unwrap()["config"].clone()
}

fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = vec![];
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push((path.clone(), std::fs::read(&path).unwrap()));
        }
    }
    found.sort();
    found
}

#[test]
fn an_older_arcd_moves_in_beside_the_account_and_back() {
    let machine = Machine::new("beside");
    machine.sign_in();
    let installed = machine.run("exponential", &["daemon", "install"]);
    assert!(installed.status.success(), "{}", text(&installed));
    wait("the account's daemon", || runner_core::host::daemon_pid(&machine.data()).is_some());
    // The host adopts the signed-in account as its root backend (#AOS-1).
    wait("the adopted account", || machine.ids().len() == 1);
    let account_only = machine.ids();
    let device = machine.old_arcd();
    let before = files(&machine.old().join("arc"));

    // Pairing again would make a second runner of this machine.
    let pair = machine.run("exponential", &["arc", "pair"]);
    assert!(text(&pair).contains("arcd migrate"), "{}", text(&pair));

    let dry = machine.run("exponential", &["arc", "migrate", "--dry-run"]);
    assert!(dry.status.success() && text(&dry).contains("nothing changed"), "{}", text(&dry));
    assert!(machine.old_pid().is_some() && machine.ids() == account_only);

    let moved = machine.run("exponential", &["arc", "migrate"]);
    assert!(moved.status.success(), "{}{}", text(&moved), machine.logs());
    // One service, one host, a worker each; the older arcd is gone.
    assert!(machine.old_pid().is_none());
    assert!(!machine.config().join("systemd/user/arcd.service").exists());
    assert!(machine.config().join("systemd/user/exponential-daemon.service").exists());
    let ids = machine.ids();
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert!(ids.contains(&"arc".to_string()), "{ids:?}");
    let pids: Vec<u32> = ids.iter().map(|id| machine.worker(id).unwrap_or_else(|| panic!("{id}{}", machine.logs()))).collect();
    let host = runner_core::host::daemon_pid(&machine.data()).expect("the host runs");
    assert!(pids[0] != pids[1] && !pids.contains(&host), "{pids:?} {host}");
    // The same key, never held twice.
    let store = machine.data().join("arc").join(&device);
    assert_eq!(std::fs::metadata(store.join("identity")).unwrap().permissions().mode() & 0o777, 0o600);
    let ended: u128 = std::fs::read_to_string(machine.units().join("old-arcd-ended")).unwrap().trim().parse().unwrap();
    let started = std::fs::metadata(machine.data().join("backends/arc/worker.pid")).unwrap().modified().unwrap();
    assert!(started.duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() > ended);
    assert!(store.join("voices/mine/voice.wav").exists() && !store.join("speech").exists());
    assert_eq!(std::fs::read(machine.data().join("talk/models/stt.gguf")).unwrap(), b"stt");
    // `arcd` is the runner now.
    let doctor = machine.run("arcd", &["doctor"]);
    assert!(text(&doctor).contains("daemon       running"), "{}", text(&doctor));

    // One stops, the other goes on.
    let account = ids.iter().position(|id| id != "arc").unwrap();
    unsafe { libc::kill(pids[1 - account] as i32, libc::SIGTERM) };
    wait("a new ARC worker", || machine.worker("arc").is_some_and(|pid| pid != pids[1 - account]));
    assert_eq!(machine.worker(&ids[account]), Some(pids[account]));

    // A voice added since goes back too.
    std::fs::write(store.join("voices/mine/new.wav"), "new").unwrap();
    let back = machine.run("arcd", &["migrate", "--rollback"]);
    assert!(back.status.success(), "{}{}", text(&back), machine.logs());
    wait("the older arcd again", || machine.old_pid().is_some());
    assert!(machine.worker("arc").is_none() && machine.ids() == account_only);
    assert!(!store.exists());
    assert!(std::fs::read_to_string(machine.bin().join("arcd")).unwrap().starts_with("#!"));
    let after = files(&machine.old().join("arc"));
    for (path, bytes) in &before {
        let now = after.iter().find(|(other, _)| other == path).unwrap_or_else(|| panic!("{} is gone", path.display()));
        if path.ends_with("identity") || path.ends_with("cert") || path.ends_with("voice.wav") {
            assert_eq!(&now.1, bytes, "{}", path.display());
        }
    }
    assert!(after.iter().any(|(path, _)| path.ends_with("new.wav")));
    wait("the account's own daemon", || runner_core::host::daemon_pid(&machine.data()).is_some());
}

#[test]
fn a_machine_with_only_an_arc_needs_no_account() {
    let machine = Machine::new("only");
    machine.old_arcd();
    let moved = machine.run("exponential", &["arc", "install"]);
    assert!(moved.status.success(), "{}{}", text(&moved), machine.logs());
    assert_eq!(machine.ids(), ["arc"]);
    assert!(machine.worker("arc").is_some() && machine.old_pid().is_none());

    let back = machine.run("arcd", &["migrate", "--rollback"]);
    assert!(back.status.success(), "{}{}", text(&back), machine.logs());
    wait("the older arcd again", || machine.old_pid().is_some());
    assert!(!machine.config().join("systemd/user/exponential-daemon.service").exists());
    assert!(runner_core::host::daemon_pid(&machine.data()).is_none());
}

#[test]
fn a_failed_migration_puts_the_older_arcd_back() {
    let machine = Machine::new("fails");
    machine.old_arcd();
    // The unit is written but nothing starts.
    machine.script("fake/systemctl", &SYSTEMCTL.replace("restart) stop; start;;", "restart) ;;"));
    let moved = machine.run("exponential", &["arc", "migrate"]);
    assert!(!moved.status.success(), "{}", text(&moved));
    assert!(text(&moved).contains("nothing was migrated"), "{}", text(&moved));
    wait("the older arcd again", || machine.old_pid().is_some());
    assert!(machine.ids().is_empty() && machine.worker("arc").is_none());
    assert!(!machine.data().join("arcd-migration.json").exists());
}

/// The service moves an older arcd in by itself; one cut off half way goes
/// back and moves again; a person's way back stays.
#[test]
fn the_service_moves_an_older_arcd_in_by_itself() {
    let machine = Machine::new("itself");
    machine.sign_in();
    let device = machine.old_arcd();
    let old_store = files(&machine.old().join("arc").join(&device));
    let old_config = config(&machine.old());
    // A migration killed after the older arcd stopped: nobody has the key.
    machine.systemctl(&["--user", "disable", "--now", "arcd.service"]);
    let old = machine.old();
    std::fs::create_dir_all(machine.data().join("arc").join(&device)).unwrap();
    let record = json!({
        "moved": [], "legacy": old, "backends": [], "devices": [device.clone()], "root": null,
        "link": null, "service": true, "installed": true, "unfinished": true,
    });
    std::fs::write(machine.data().join("arcd-migration.json"), record.to_string()).unwrap();

    let installed = machine.run("exponential", &["daemon", "install"]);
    assert!(installed.status.success(), "{}", text(&installed));
    let whole = || {
        let record = std::fs::read_to_string(machine.data().join("arcd-migration.json")).unwrap_or_default();
        record.contains("\"unfinished\": false")
    };
    wait(&format!("the older arcd moved{}", machine.logs()), whole);
    assert!(machine.old_pid().is_none() && !old.exists());
    assert!(!machine.config().join("systemd/user/arcd.service").exists());
    assert_eq!(machine.ids().len(), 2, "{:?}{}", machine.ids(), machine.logs());
    // The same pairing with the same settings.
    let store = machine.data().join("arc").join(&device);
    let kept = || {
        for name in ["identity", "cert", "registry", "voices/mine/voice.wav"] {
            let before = old_store.iter().find(|(path, _)| path.ends_with(name)).unwrap();
            assert_eq!(std::fs::read(store.join(name)).unwrap(), before.1, "{name}");
        }
        assert_eq!(config(&machine.data()), old_config);
    };
    let worker = machine.worker("arc").unwrap_or_else(|| panic!("no worker{}", machine.logs()));
    kept();

    // Started again, there is nothing left to do.
    let done = || ["arcd-migration.json", "backends.json"].map(|name| std::fs::read(machine.data().join(name)).unwrap());
    let before = done();
    machine.systemctl(&["--user", "restart", "exponential-daemon"]);
    wait("the ARC's worker again", || machine.worker("arc").is_some_and(|pid| pid != worker));
    let worker = machine.worker("arc");
    std::thread::sleep(Duration::from_secs(15));
    assert!(done() == before && machine.worker("arc") == worker && machine.old_pid().is_none(), "a second start changes nothing{}", machine.logs());
    kept();

    let back = machine.run("exponential", &["arc", "migrate", "--rollback"]);
    assert!(back.status.success(), "{}{}", text(&back), machine.logs());
    wait("the older arcd again", || machine.old_pid().is_some());
    machine.systemctl(&["--user", "restart", "exponential-daemon"]);
    std::thread::sleep(Duration::from_secs(20));
    assert!(machine.old_pid().is_some() && !machine.ids().contains(&"arc".to_string()), "a person put it back{}", machine.logs());
}

/// #EXP-3063: while another migration holds the lock the service starts none,
/// and a person's command waits a few seconds for it, then works on what is
/// there by then.
#[test]
fn a_migration_by_hand_waits_for_the_one_that_runs() {
    let machine = Machine::new("waits");
    machine.sign_in();
    machine.old_arcd();
    let hold = || {
        let lock = std::fs::File::create(machine.data().join("arcd-migration.lock")).unwrap();
        lock.lock().unwrap();
        lock
    };
    let start = |args: &[&str]| {
        let piped = std::process::Stdio::piped;
        machine.command(&machine.bin().join("exponential")).args(args).stdout(piped()).stderr(piped()).spawn().unwrap()
    };

    let lock = hold();
    let installed = machine.run("exponential", &["daemon", "install"]);
    assert!(installed.status.success(), "{}", text(&installed));
    wait("the account's daemon", || runner_core::host::daemon_pid(&machine.data()).is_some());
    let asked = Instant::now();
    let refused = machine.run("exponential", &["arc", "migrate"]);
    assert!(!refused.status.success() && text(&refused).contains("try again in a minute"), "{}", text(&refused));
    assert!(asked.elapsed() > Duration::from_secs(3), "gave up after {:?}", asked.elapsed());
    // Past the service's first look (10 s).
    std::thread::sleep(Duration::from_secs(5));
    assert!(!machine.logs().contains("moving it into this runner"), "the service waits its turn{}", machine.logs());

    let mut moving = start(&["arc", "migrate"]);
    std::thread::sleep(Duration::from_secs(2));
    assert!(moving.try_wait().unwrap().is_none() && machine.old_pid().is_some(), "it waits");
    drop(lock);
    let moved = moving.wait_with_output().unwrap();
    assert!(moved.status.success(), "{}{}", text(&moved), machine.logs());
    assert!(machine.old_pid().is_none() && machine.worker("arc").is_some());

    // The record is there only once the other one is done.
    let (record, aside) = (machine.data().join("arcd-migration.json"), machine.root.join("record"));
    let lock = hold();
    std::fs::rename(&record, &aside).unwrap();
    let mut back = start(&["arc", "migrate", "--rollback"]);
    std::thread::sleep(Duration::from_secs(2));
    assert!(back.try_wait().unwrap().is_none(), "it waits");
    std::fs::rename(&aside, &record).unwrap();
    drop(lock);
    let back = back.wait_with_output().unwrap();
    assert!(back.status.success(), "{}{}", text(&back), machine.logs());
    wait("the older arcd again", || machine.old_pid().is_some());
    assert!(!machine.ids().contains(&"arc".to_string()) && machine.worker("arc").is_none());
}

/// Files of an older arcd without its service: the service leaves them, and
/// the pairing in use, alone.
#[test]
fn leftovers_of_an_older_arcd_stay_where_they_are() {
    let machine = Machine::new("leftovers");
    std::fs::create_dir_all(machine.old()).unwrap();
    machine.pair(&machine.old());
    let left = files(&machine.old());
    std::fs::create_dir_all(machine.data()).unwrap();
    add_pairing(&machine.data(), "arc", 1);
    let settings = config(&machine.data());
    let store = machine.data().join("arc").join(settings["device"].as_str().unwrap());
    let key = || ["identity", "cert", "registry"].map(|name| std::fs::read(store.join(name)).unwrap());
    let pairing = key();

    let installed = machine.run("exponential", &["daemon", "install"]);
    assert!(installed.status.success(), "{}", text(&installed));
    wait("the ARC's worker", || machine.worker("arc").is_some());
    // Past the service's first look (10 s).
    std::thread::sleep(Duration::from_secs(20));
    assert!(files(&machine.old()) == left, "the leftovers stay{}", machine.logs());
    assert!(key() == pairing && config(&machine.data()) == settings, "the pairing in use stays{}", machine.logs());
    assert_eq!(machine.ids(), ["arc"]);
    assert_eq!(std::fs::read_dir(machine.data().join("arc")).unwrap().count(), 1);
    for note in ["arcd-migration.json", "arcd-stays"] {
        assert!(!machine.data().join(note).exists(), "{note}{}", machine.logs());
    }
}

/// Cut off at any point, the way back has the older arcd running as it was.
#[test]
fn a_migration_cut_off_anywhere_leaves_the_older_arcd_usable() {
    let next = std::sync::atomic::AtomicUsize::new(1);
    let whole = std::sync::atomic::AtomicUsize::new(usize::MAX);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if at >= whole.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                if !cut_off(at) {
                    whole.fetch_min(at, std::sync::atomic::Ordering::SeqCst);
                    return;
                }
            });
        }
    });
    // Seven notes at least: each is a cut before and one after.
    assert!(whole.into_inner() > 14, "the cuts reach the end");
}

/// `false` = the migration has no point `at`: it went through.
fn cut_off(at: usize) -> bool {
    let machine = Machine::new(&format!("cut-{at}"));
    let device = machine.old_arcd();
    let store = machine.old().join("arc").join(&device);
    let (before, settings) = (files(&store), config(&machine.old()));
    let moved = machine.command(&machine.bin().join("exponential")).args(["arc", "migrate"]).env("EXP_TEST_CUT", at.to_string()).output().unwrap();
    if moved.status.success() {
        return false;
    }
    assert_eq!(moved.status.code(), Some(99), "cut {at}: {}", text(&moved));
    if machine.data().join("arcd-migration.json").exists() {
        let back = machine.run("exponential", &["arc", "migrate", "--rollback"]);
        assert!(back.status.success(), "cut {at}: {}{}", text(&back), machine.logs());
    }
    wait(&format!("the older arcd after cut {at}"), || machine.old_pid().is_some());
    assert_eq!(files(&store), before, "cut {at}");
    assert_eq!(config(&machine.old()), settings, "cut {at}");
    assert!(std::fs::read_to_string(machine.bin().join("arcd")).unwrap().starts_with("#!"), "cut {at}: its own program");
    // One holder of the key.
    assert!(machine.ids().is_empty() && machine.worker("arc").is_none(), "cut {at}: {:?}", machine.ids());
    assert!(!machine.data().join("arc").join(&device).exists(), "cut {at}");
    true
}

/// The same person is paired with this runner already: the older arcd only
/// goes away.
#[test]
fn an_older_arcd_of_a_person_paired_here_only_goes() {
    let machine = Machine::new("known");
    machine.old_arcd();
    std::fs::create_dir_all(machine.data()).unwrap();
    machine.pair(&machine.data());
    let moved = machine.run("exponential", &["arc", "migrate"]);
    assert!(moved.status.success(), "{}{}", text(&moved), machine.logs());
    assert_eq!(machine.ids(), ["arc"]);
    assert!(machine.old_pid().is_none() && !machine.old().exists());
    let back = machine.run("exponential", &["arc", "migrate", "--rollback"]);
    assert!(back.status.success(), "{}{}", text(&back), machine.logs());
    wait("the older arcd again", || machine.old_pid().is_some());
    assert_eq!(machine.ids(), ["arc"], "this runner's own pairing stays");
}

/// What `exponential arc pair` leaves behind for the phone `n`: its store
/// under `data` and its entry in the registry, as the running daemon sees a
/// pairing appear (#ARC-72).
fn add_pairing(data: &Path, id: &str, n: u8) {
    use device_registry::{net::now_secs, Approver, Caps, CertRequest, DeviceKind, Registry, Seed};
    let seed = [n; 32];
    let device = arc_proto::identity::ed25519_pk(&seed);
    let approver = Approver::new(Seed::from_bytes([n + 100; 32]).user_key());
    let request = CertRequest { device, kind: DeviceKind::Runner, caps: Caps::RUNNER, name: "desk".into() };
    let cert = approver.certify(&request, now_secs(), None).unwrap();
    let mut registry = Registry::new(approver.user());
    registry.add_cert(cert.clone()).unwrap();
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    backend_arc::store::Store::of(data, &hex(&device))
        .save_paired(&backend_arc::store::Paired { seed, cert, registry })
        .unwrap();
    let path = data.join("backends.json");
    let mut backends: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({ "version": 1, "backends": [] }));
    backends["backends"].as_array_mut().unwrap().push(json!({ "id": id, "kind": "arc", "config": {
        "device": hex(&device), "user": hex(&approver.user().0), "name": "desk",
        "agent": "claude", "cwd": data, "language": "en", "speech": false, "local": true,
    }}));
    // As `Registry::save`: never a half-written file.
    let tmp = data.join("backends.json.new");
    std::fs::write(&tmp, backends.to_string()).unwrap();
    std::fs::rename(tmp, path).unwrap();
}

/// #ARC-72 fault 1: the daemon reads the registry again, so a phone paired
/// while it runs is answered without a restart, the account's own daemon
/// included (it turns into the host).
#[test]
fn an_arc_paired_while_the_account_daemon_runs_is_answered() {
    let machine = Machine::new("paired-account");
    machine.sign_in();
    let installed = machine.run("exponential", &["daemon", "install"]);
    assert!(installed.status.success(), "{}", text(&installed));
    wait("the account's daemon", || runner_core::host::daemon_pid(&machine.data()).is_some());
    // The host adopts the signed-in account as its root backend (#AOS-1), as
    // `exponential arc pair` would. Its entry stays as saved: another one in
    // its place restarts the account's worker (#EXP-2907).
    wait("the adopted account", || machine.ids().len() == 1);
    let account = machine.ids().remove(0);
    wait("the account's worker", || machine.worker(&account).is_some());
    let serving = machine.worker(&account);
    add_pairing(&machine.data(), "arc", 1);
    wait(&format!("the ARC's worker{}", machine.logs()), || machine.worker("arc").is_some());
    let first = machine.worker("arc").unwrap();

    add_pairing(&machine.data(), "arc-2", 2);
    wait(&format!("the second ARC's worker{}", machine.logs()), || machine.worker("arc-2").is_some());
    assert_eq!(machine.worker("arc"), Some(first), "the first ARC goes on");
    assert_eq!(machine.worker(&account), serving, "the account goes on too{}", machine.logs());
}

#[test]
fn an_arc_paired_while_an_arc_only_daemon_runs_is_answered() {
    let machine = Machine::new("paired-arc");
    add_pairing(&machine.data(), "arc", 1);
    let installed = machine.run("exponential", &["daemon", "install"]);
    assert!(installed.status.success(), "{}", text(&installed));
    wait(&format!("the ARC's worker{}", machine.logs()), || machine.worker("arc").is_some());
    let first = machine.worker("arc").unwrap();

    add_pairing(&machine.data(), "arc-2", 2);
    wait(&format!("the second ARC's worker{}", machine.logs()), || machine.worker("arc-2").is_some());
    assert_eq!(machine.worker("arc"), Some(first), "the first ARC goes on");
}

/// `exponential login` in a terminal of a computer that so far only answers
/// an ARC: its running daemon serves the account too, without a restart. The
/// phone waits for just that after "Sign in to Exponential on it".
#[test]
fn a_login_beside_an_arc_only_daemon_is_served() {
    let machine = Machine::new("login-arc");
    add_pairing(&machine.data(), "arc", 1);
    let installed = machine.run("exponential", &["daemon", "install"]);
    assert!(installed.status.success(), "{}", text(&installed));
    wait(&format!("the ARC's worker{}", machine.logs()), || machine.worker("arc").is_some());
    let first = machine.worker("arc").unwrap();
    assert_eq!(machine.ids(), ["arc"]);

    let instance = session_server();
    let login = |who: &str| {
        let done = machine
            .command(&machine.bin().join("exponential"))
            .args(["login", "--instance", &instance])
            .env("EXP_TOKEN", who)
            .output()
            .unwrap();
        assert!(done.status.success(), "{}", text(&done));
        done
    };
    let is_device = "registered as a device.";
    let first_login = login("a");
    assert!(text(&first_login).contains(is_device), "{}", text(&first_login));
    let ids = machine.ids();
    assert_eq!(ids.len(), 2, "{ids:?} {}", text(&first_login));
    let account = ids.iter().find(|id| *id != "arc").unwrap();
    wait(&format!("the account's worker{}", machine.logs()), || machine.worker(account).is_some());
    assert_eq!(machine.worker("arc"), Some(first), "the ARC goes on{}", machine.logs());

    // A second account is the person's to add, and login says so.
    let second = login("b");
    assert_eq!(machine.ids(), ids);
    assert!(!text(&second).contains(is_device), "{}", text(&second));
    let add = "exponential backends add exponential --account b@example.test";
    assert!(text(&second).contains(add), "{}", text(&second));
}

/// An instance where the token `a` is the session of a@example.test, and
/// nothing else.
fn session_server() -> String {
    use std::io::{BufRead as _, BufReader, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
                let asked = lines.next().unwrap_or_default();
                let head: Vec<String> = lines.take_while(|line| !line.is_empty()).collect();
                let who = head.iter().find_map(|line| line.split_once("Bearer ")).map_or("", |(_, token)| token.trim());
                let (status, body) = if asked.starts_with("GET /api/auth/get-session") {
                    ("200 OK", json!({"user": {"id": format!("user-{who}"), "email": format!("{who}@example.test")}}).to_string())
                } else {
                    ("404 Not Found", "{}".to_string())
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    base
}

/// #EXP-2931: with "Run in the background" off the service runs with the app
/// and ends after it; a login that makes sure of it leaves the switch off.
#[test]
fn a_service_that_is_off_runs_with_the_app() {
    let machine = Machine::new("background");
    let running = || runner_core::host::daemon_pid(&machine.data()).is_some();
    let starts_at_login = || machine.config().join("systemd/user/default.target.wants/exponential-daemon.service").symlink_metadata().is_ok();
    let install = |args: &[&str]| {
        let done = machine.run("exponential", &[&["daemon", "install"], args].concat());
        assert!(done.status.success(), "{}", text(&done));
    };
    install(&["--unless-off"]);
    wait("a first install", running);
    assert!(starts_at_login(), "a new computer's switch is on");

    // The app is open, and the person turns the switch off in it.
    let app = std::fs::File::create(machine.data().join("app-open")).unwrap();
    app.lock_shared().unwrap();
    machine.systemctl(&["--user", "disable", "exponential-daemon"]);
    std::thread::sleep(Duration::from_secs(40));
    assert!(running(), "the app is open{}", machine.logs());
    drop(app);
    wait("the service ends after the app", || !running());

    install(&["--unless-off"]);
    wait("the next login", running);
    assert!(!starts_at_login(), "a login leaves the switch off");
    let removed = machine.run("exponential", &["daemon", "uninstall"]);
    assert!(removed.status.success(), "{}", text(&removed));
    wait("the removed service", || !running());
    install(&["--unless-off"]);
    wait("the login after", running);
    assert!(!starts_at_login(), "a removed service comes back off");
    install(&[]);
    assert!(starts_at_login(), "installing the command line turns it on");
}
