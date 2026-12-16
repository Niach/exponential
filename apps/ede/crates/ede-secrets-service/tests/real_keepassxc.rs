//! #EDE-316: two late fixes of the KeePassXC adapter (#226), re-run
//! against a REAL, isolated KeePassXC 2.8.0 through the adapter in this
//! tree. Never the person's KeePassXC: `scripts/real-keepassxc.sh` (beside
//! this crate) builds the throwaway setup (own HOME, XDG folders, runtime
//! folder, TMPDIR, a private session bus, a private Xvfb display, two
//! throwaway databases with random passwords and association keys, one
//! passkey) and runs this test with:
//!
//! - `KEEPASSXC_SOCKET`: the instance's browser socket;
//! - `KPX_WORK_ID`/`KPX_WORK_KEY`, `KPX_HOME_ID`/`KPX_HOME_KEY`: the two
//!   databases' associations; `KPX_DISPLAY`: the private display;
//! - the work database open and in front, the home database opened LOCKED
//!   in the second tab.
//!
//! (a) A passkey request the person cancels in KeePassXC's dialog (22) and
//! one with no matching credential (15) come back as errors, and nothing
//! reaches the sink. (b) With two associations, the locked database brought
//! to the front makes EVERY backend `NeedsAttention` (front locked), none
//! `Locked`; with a single association, `Locked`.

use std::{
    process::Command,
    thread,
    time::{Duration, Instant},
};

use ede_secrets::{
    adapter::*,
    keepassxc::*,
    policy::{testing, ClearedAction, Destination, ItemRef},
};

struct Collect(Vec<Field>);

impl Sink for Collect {
    fn destination(&self) -> Destination {
        Destination::Pipe
    }
    fn accept(&mut self, field: Field, _: Secret) -> Result<(), SinkError> {
        self.0.push(field);
        Ok(())
    }
}

fn var(k: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| panic!("{k} is not set: run scripts/real-keepassxc.sh"))
}

fn assoc(id: &str, key: &str, hash: &str) -> Association {
    Association { id: var(id), key: Secret::new(var(key).into_bytes()), hash: hash.into() }
}

fn passkey(adapter: &dyn Adapter, rp: &str) -> Result<(), AdapterError> {
    let challenge: String = (0..43).map(|i| b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_"[(i * 7 + 3) % 64] as char).collect();
    let request = format!(r#"{{"publicKey":{{"challenge":"{challenge}","rpId":"{rp}","allowCredentials":[],"userVerification":"discouraged","timeout":60000}},"origin":"https://{rp}"}}"#);
    let mut sink = Collect(Vec::new());
    let handover = testing::handover(testing::person(), ItemRef { backend: adapter.info().backend, id: ItemId("any".into()) }, ClearedAction::Use(UseOp::Passkey { request: request.into_bytes() }), Destination::Pipe);
    let out = adapter.use_item(handover, &mut sink);
    assert!(sink.0.is_empty(), "nothing reaches the sink on {rp}: {out:?}");
    out
}

fn xdotool(args: &[&str]) -> String {
    let out = Command::new("xdotool").args(args).env_clear().env("DISPLAY", var("KPX_DISPLAY")).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn windows() -> Vec<String> {
    xdotool(&["search", "--onlyvisible", "--name", "."]).lines().map(str::to_owned).collect()
}

/// The visible windows' names, for the report.
fn names() -> Vec<String> {
    windows().iter().map(|w| xdotool(&["getwindowname", w]).trim().to_owned()).collect()
}

/// The next tab of KeePassXC's main window.
fn next_tab() {
    let main = windows().into_iter().find(|w| xdotool(&["getwindowname", w]).contains("KeePassXC")).expect("KeePassXC's main window");
    xdotool(&["windowfocus", "--sync", &main]);
    xdotool(&["key", "--clearmodifiers", "ctrl+Page_Down"]);
    thread::sleep(Duration::from_secs(1));
}

#[test]
#[ignore = "needs an isolated KeePassXC: scripts/real-keepassxc.sh"]
fn late_fixes_against_a_real_keepassxc() {
    let socket = var("KEEPASSXC_SOCKET");
    // The work database's hash: bring its (unlocked) tab to the front.
    let probe = Connection::new(Box::new(UnixSocket::new(&socket)), Box::new(MemoryStore::new()));
    let mut hash = probe.active_database();
    for _ in 0..3 {
        if hash.is_ok() {
            break;
        }
        next_tab();
        hash = probe.active_database();
    }
    let hash = hash.expect("an unlocked database in some tab");
    let both = MemoryStore::new();
    both.insert(BackendId("work".into()), assoc("KPX_WORK_ID", "KPX_WORK_KEY", &hash));
    both.insert(BackendId("home".into()), assoc("KPX_HOME_ID", "KPX_HOME_KEY", "home-not-seen-unlocked"));
    let connection = Connection::new(Box::new(UnixSocket::new(&socket)), Box::new(both.clone()));
    let work = connection.adapter(BackendId("work".into()), "Work");
    let home = connection.adapter(BackendId("home".into()), "Home");
    // Precondition: the work database in front (the tab order is KeePassXC's).
    for _ in 0..3 {
        if work.state() == BackendState::Open {
            break;
        }
        next_tab();
    }
    assert_eq!(work.state(), BackendState::Open, "precondition: the work database in front, unlocked; windows: {:?}", names());
    assert!(matches!(home.state(), BackendState::NeedsAttention { .. }), "the home database is not in front");

    // (a) 15: no credential for this relying party.
    let none = passkey(&work, "nomatch.example");
    eprintln!("(a) no matching credential: {none:?}");
    assert!(matches!(none, Err(AdapterError::NotFound(_))), "{none:?}");

    // (a) 22: KeePassXC's dialog, cancelled with Escape on the private display.
    let before = windows();
    let canceller = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(60);
        while Instant::now() < deadline {
            let now = windows();
            if let Some(dialog) = now.iter().find(|w| !before.contains(w)) {
                let name = xdotool(&["getwindowname", dialog]).trim().to_owned();
                thread::sleep(Duration::from_millis(500));
                xdotool(&["windowfocus", "--sync", dialog]);
                xdotool(&["key", "--clearmodifiers", "Escape"]);
                return Some(name);
            }
            thread::sleep(Duration::from_millis(200));
        }
        None
    });
    let cancelled = passkey(&work, "passkey.example");
    let dialog = canceller.join().unwrap();
    eprintln!("(a) the dialog {dialog:?} cancelled: {cancelled:?}");
    assert!(dialog.is_some(), "KeePassXC showed no dialog; windows: {:?}", names());
    assert_eq!(cancelled, Err(AdapterError::Backend(BackendFailure::Refused)));

    // (b) The locked home database brought to the front.
    next_tab();
    eprintln!("(b) windows now: {:?}", names());
    let (w, h) = (work.state(), home.state());
    eprintln!("(b) two associations: work {w:?}, home {h:?}");
    let front_locked = BackendState::NeedsAttention { reason: Attention::Other };
    assert_eq!((w, h), (front_locked.clone(), front_locked), "every backend: front locked, none Locked");

    for only in ["home", "work"] {
        let one = MemoryStore::new();
        one.insert(BackendId(only.into()), both.get(&BackendId(only.into())).unwrap());
        let single = Connection::new(Box::new(UnixSocket::new(&socket)), Box::new(one));
        let state = single.adapter(BackendId(only.into()), only).state();
        eprintln!("(b) a single association ({only}): {state:?}");
        assert_eq!(state, BackendState::Locked);
    }
}
