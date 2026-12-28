//! One scan also signs this computer in (#ARC-44 step 2, amendments 26): the
//! phone that just scanned this computer's code asks with `agent.link`; the
//! computer starts Exponential's normal device sign-in and hands the phone
//! the code to approve.
//!
//! Whoever is signed in here decides which account runs agents on this
//! computer, so only somebody who stood in front of it may ask: the phone
//! whose scan was proven, within [`WINDOW`] of that pairing, once. The
//! program that pairs ([`remember`]) is another one than the worker that is
//! asked, so it leaves [`FILE`] in the pairing's store; the worker takes the
//! file away when it starts and keeps the window in memory. A restart finds
//! no file: the window stays shut.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use api::login::{AuthClient, DeviceCodeGrant, DeviceSignInError};
use arc_proto::sealed::Event;
use device_registry::DeviceKey;
use runner_core::host::since_boot;
use serde::{Deserialize, Serialize};

use crate::here::unix_now;
use crate::store::Store;

/// How long after the scan the phone may sign this computer in.
pub const WINDOW: Duration = Duration::from_secs(10 * 60);
/// How long one attempt may take: the phone approves by itself.
const ATTEMPT: Duration = Duration::from_secs(2 * 60);
/// How long an attempt goes on without its phone, which may come back.
const AWAY: Duration = Duration::from_secs(15);
/// How long after an attempt the next one may start, however often a phone
/// asks.
const PAUSE: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(5) };
/// How often an open window looks whether its phone is still the user's.
const LOOK: Duration = Duration::from_secs(1);

/// The account a phone's scan signed in (its id), in the backend's store.
pub const ACCOUNT_FILE: &str = "signed-in.json";
/// The scan's file in the backend's store.
pub const FILE: &str = "scanned.json";
/// How far the start of this computer may seem to move (its wall clock gets
/// set) and still be the same start.
const SAME_START_SECS: u64 = 5;

/// A proven scan, from the program that paired to the worker.
#[derive(Serialize, Deserialize)]
struct Scanned {
    /// The phone's device key, hex.
    phone: String,
    /// When, on the clock since this computer started (ms).
    at_ms: u64,
    /// When this computer started (unix s).
    started: u64,
}

fn started(since_boot: Duration, unix: u64) -> u64 {
    unix.saturating_sub(since_boot.as_secs())
}

/// Right after a pairing by scan: `phone` may sign this computer in.
pub fn remember(store: &Store, phone: &DeviceKey) -> std::io::Result<()> {
    remember_at(store, phone, since_boot(), unix_now())
}

fn remember_at(store: &Store, phone: &DeviceKey, now: Duration, unix: u64) -> std::io::Result<()> {
    let scanned = Scanned {
        phone: crate::session::hex(phone),
        at_ms: now.as_millis() as u64,
        started: started(now, unix),
    };
    store.save_scanned(&serde_json::to_vec(&scanned)?)
}

/// The phone that may sign this computer in, and until when (since boot).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    phone: DeviceKey,
    ends: Duration,
}

impl Window {
    /// Takes the scan's file away. `None` = no phone may: there was none, it
    /// is broken, too old, from the future or from before a reboot, its
    /// phone is not one of the user's (`here`), or it can't be deleted.
    pub fn take(store: &Store, here: impl Fn(&DeviceKey) -> bool) -> Option<Window> {
        Self::take_at(store, here, since_boot(), unix_now())
    }

    fn take_at(store: &Store, here: impl Fn(&DeviceKey) -> bool, now: Duration, unix: u64) -> Option<Window> {
        let path = store.file(FILE);
        let raw = std::fs::read(&path);
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
            Err(err) => {
                log::warn!("arc: {FILE} stays, so no phone may sign this computer in: {err}");
                return None;
            }
        }
        let scanned: Scanned = serde_json::from_slice(&raw.ok()?).ok()?;
        let phone = key(&scanned.phone)?;
        let at = Duration::from_millis(scanned.at_ms);
        let same_start = started(now, unix).abs_diff(scanned.started) <= SAME_START_SECS;
        let ends = at.checked_add(WINDOW)?;
        (same_start && at <= now && now < ends && here(&phone)).then_some(Window { phone, ends })
    }
}

fn key(hex: &str) -> Option<DeviceKey> {
    let valid = hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then(|| crate::kind::unhex32(hex))
}

/// Exponential's device sign-in on this computer.
pub trait SignIn: Send + Sync + 'static {
    /// The server's address.
    fn server(&self) -> String;
    /// Somebody is signed in to Exponential here.
    fn signed_in(&self) -> bool;
    fn start(&self) -> Result<DeviceCodeGrant, DeviceSignInError>;
    /// Waits until the code is approved and keeps the sign-in, unless
    /// `stopped` says so first.
    fn finish(&self, grant: &DeviceCodeGrant, stopped: &dyn Fn() -> bool) -> Result<(), DeviceSignInError>;
}

impl std::fmt::Debug for dyn SignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SignIn({})", self.server())
    }
}

/// What the host does once an account is there (it runs its backend then).
pub type SignedIn = Arc<dyn Fn(&std::path::Path) + Send + Sync>;

/// The real one.
pub struct ComputerSignIn {
    pub machine_dir: PathBuf,
    pub instance: String,
    pub signed_in: Option<SignedIn>,
    /// The pairing's: keeps which account came from its phone's scan.
    pub store: Store,
}

impl SignIn for ComputerSignIn {
    fn server(&self) -> String {
        self.instance.clone()
    }

    fn signed_in(&self) -> bool {
        crate::exponential::standing(&self.machine_dir) != crate::exponential::Standing::SignedOut
            // Nobody can tell = somebody.
            || api::accounts::anybody_signed_in(&self.machine_dir).unwrap_or(true)
    }

    fn start(&self) -> Result<DeviceCodeGrant, DeviceSignInError> {
        let grant = AuthClient::new().request_device_code(&self.instance);
        grant.map_err(|_| DeviceSignInError::Failed("the server gave no code"))
    }

    fn finish(&self, grant: &DeviceCodeGrant, stopped: &dyn Fn() -> bool) -> Result<(), DeviceSignInError> {
        let client = AuthClient::new();
        let token = client.wait_for_device(&self.instance, grant, stopped)?;
        client.sign_in_computer(&self.machine_dir, &self.instance, &token, stopped)?;
        // Nobody was signed in before, so it is this one.
        let accounts = api::accounts::AuthStore::load(self.machine_dir.clone()).signed_in_accounts();
        if let Some(account) = accounts.iter().find(|account| !account.is_local()) {
            if let Err(err) = self.store.save_scan_account(&account.id) {
                log::warn!("arc: {ACCOUNT_FILE}: {err}");
            }
        }
        if let Some(signed_in) = &self.signed_in {
            signed_in(&self.machine_dir);
        }
        Ok(())
    }
}

/// What a phone wants (`phone` = its device key).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// `agent.link`.
    Link { phone: DeviceKey },
    /// `agent.link.cancel`.
    Cancel { phone: DeviceKey },
    /// Its connection closed.
    Gone { phone: DeviceKey },
}

enum Told {
    Ask(Ask),
    /// The attempt has its code (never logged).
    Code(String),
    Ended(Result<(), DeviceSignInError>),
}

/// The attempt that runs; there is only one.
struct Attempt {
    stop: Arc<AtomicBool>,
    /// It saw somebody signed in here.
    taken: Arc<AtomicBool>,
    code: Option<String>,
    /// Asked for again while it was ending.
    again: bool,
    /// Since when its phone is gone.
    away: Option<Instant>,
}

/// Where the phones' `agent.link*` go.
#[derive(Clone)]
pub struct Link {
    tx: flume::Sender<Told>,
    busy: Arc<AtomicBool>,
    ended: Ended,
}

/// Every thread of a [`Link`] holds the other end.
#[derive(Clone)]
pub struct Ended(flume::Receiver<()>);

impl Ended {
    /// Once the last [`Link`] is dropped: waits until no attempt runs any
    /// more, `most` at the longest. One that breaks off may still have to
    /// end its session on the server.
    pub fn wait(&self, most: Duration) -> bool {
        self.0.recv_timeout(most) == Err(flume::RecvTimeoutError::Disconnected)
    }
}

impl Link {
    pub fn ask(&self, ask: Ask) {
        let _ = self.tx.send(Told::Ask(ask));
    }

    /// An attempt runs: no time to restart.
    pub fn busy(&self) -> Arc<AtomicBool> {
        self.busy.clone()
    }

    pub fn ended(&self) -> Ended {
        self.ended.clone()
    }
}

/// Answers the phones' `agent.link*` on a thread of its own. `here` = the
/// phone is still one of the user's; `tell` sends to one.
pub fn watch(
    window: Option<Window>,
    sign_in: Arc<dyn SignIn>,
    here: impl Fn(&DeviceKey) -> bool + Send + Sync + 'static,
    tell: impl Fn(&DeviceKey, Event) + Send + 'static,
) -> Link {
    watch_with(window, sign_in, here, tell, since_boot)
}

fn watch_with(
    window: Option<Window>,
    sign_in: Arc<dyn SignIn>,
    here: impl Fn(&DeviceKey) -> bool + Send + Sync + 'static,
    tell: impl Fn(&DeviceKey, Event) + Send + 'static,
    now: impl Fn() -> Duration + Send + Sync + 'static,
) -> Link {
    let (tx, rx) = flume::unbounded();
    let busy = Arc::new(AtomicBool::new(false));
    let (runs, ended) = flume::bounded(0);
    let link = Link {
        tx: tx.clone(),
        busy: busy.clone(),
        ended: Ended(ended),
    };
    let watcher = Watcher {
        window,
        attempt: None,
        waits: None,
        next: Instant::now(),
        sign_in,
        here: Arc::new(here),
        tell,
        now: Arc::new(now),
        // Weak: the thread ends once nobody can ask any more.
        tx: tx.downgrade(),
        busy,
        runs,
    };
    if let Err(err) = std::thread::Builder::new().name("arc-link".into()).spawn(move || watcher.run(rx)) {
        log::error!("arc: the thread that signs this computer in: {err}");
    }
    link
}

fn tell(tx: &flume::WeakSender<Told>, told: Told) -> bool {
    tx.upgrade().is_some_and(|tx| tx.send(told).is_ok())
}

/// Says how an attempt ended when it is dropped, also by a panic.
struct End {
    tx: flume::WeakSender<Told>,
    result: Result<(), DeviceSignInError>,
}

impl Drop for End {
    fn drop(&mut self) {
        tell(&self.tx, Told::Ended(self.result.clone()));
    }
}

impl<T> Drop for Watcher<T> {
    fn drop(&mut self) {
        if let Some(attempt) = &self.attempt {
            attempt.stop.store(true, Ordering::SeqCst);
        }
        self.busy.store(false, Ordering::SeqCst);
    }
}

struct Watcher<T> {
    window: Option<Window>,
    /// The window's phone's.
    attempt: Option<Attempt>,
    /// The window's phone asked during the [`PAUSE`]; since when it is gone.
    waits: Option<Option<Instant>>,
    /// When the next attempt may start.
    next: Instant,
    sign_in: Arc<dyn SignIn>,
    here: Arc<dyn Fn(&DeviceKey) -> bool + Send + Sync>,
    tell: T,
    now: Arc<dyn Fn() -> Duration + Send + Sync>,
    tx: flume::WeakSender<Told>,
    busy: Arc<AtomicBool>,
    /// See [`Ended`].
    runs: flume::Sender<()>,
}

impl<T: Fn(&DeviceKey, Event)> Watcher<T> {
    fn run(mut self, rx: flume::Receiver<Told>) {
        let mut held = None;
        loop {
            let told = match (held.take(), &self.window) {
                (Some(told), _) => Ok(told),
                // A window ends by itself: its time, or its phone removed.
                (None, Some(_)) => rx.recv_timeout(match self.waits {
                    Some(_) => LOOK.min(self.next.saturating_duration_since(Instant::now())),
                    None => LOOK,
                }),
                (None, None) => rx.recv().map_err(|_| flume::RecvTimeoutError::Disconnected),
            };
            match told {
                Ok(told) => {
                    // The same again and again counts once.
                    if let Told::Ask(ask) = &told {
                        held = rx.try_iter().find(|next| !matches!(next, Told::Ask(next) if next == ask));
                    }
                    self.on(told);
                }
                Err(flume::RecvTimeoutError::Timeout) => {}
                Err(flume::RecvTimeoutError::Disconnected) => break,
            }
            self.look();
        }
    }

    /// Its time is up, or its phone was removed.
    fn over(&self, window: &Window) -> bool {
        (self.now)() >= window.ends || !(self.here)(&window.phone)
    }

    fn look(&mut self) {
        let Some(window) = &self.window else { return };
        let over = self.over(window);
        if let Some(attempt) = &mut self.attempt {
            if over || attempt.away.is_some_and(|since| since.elapsed() >= AWAY) {
                attempt.stop.store(true, Ordering::SeqCst);
                attempt.again = false;
            }
            return;
        }
        // Somebody signed in: this scan is used up, also once they sign out.
        let phone = window.phone;
        let taken = !over && self.sign_in.signed_in();
        let away = self.waits.flatten().is_some_and(|since| since.elapsed() >= AWAY);
        if over || taken {
            self.window = None;
        }
        if over || taken || away {
            if self.waits.take().is_some() {
                self.say(&phone, if taken { "already" } else { "failed" });
            }
        } else if self.waits.is_some() && Instant::now() >= self.next {
            self.waits = None;
            self.start();
        }
    }

    fn on_window(&self, phone: &DeviceKey) -> bool {
        self.window.as_ref().is_some_and(|window| window.phone == *phone)
    }

    fn on(&mut self, told: Told) {
        // An old window never answers, whatever `look` has seen so far.
        self.look();
        match told {
            Told::Ask(Ask::Link { phone }) => self.link(phone),
            Told::Ask(Ask::Cancel { phone }) if self.on_window(&phone) => {
                if let Some(attempt) = &mut self.attempt {
                    attempt.stop.store(true, Ordering::SeqCst);
                    attempt.again = false;
                } else if self.waits.take().is_some() {
                    self.say(&phone, "failed");
                }
            }
            Told::Ask(Ask::Gone { phone }) if self.on_window(&phone) => {
                if let Some(attempt) = &mut self.attempt {
                    attempt.away.get_or_insert_with(Instant::now);
                } else if let Some(away) = &mut self.waits {
                    away.get_or_insert_with(Instant::now);
                }
            }
            // Another phone's.
            Told::Ask(Ask::Cancel { .. } | Ask::Gone { .. }) => {}
            Told::Code(code) => {
                let Some(attempt) = &mut self.attempt else { return };
                attempt.code = Some(code);
                if !attempt.stop.load(Ordering::SeqCst) {
                    self.confirm();
                }
            }
            Told::Ended(result) => self.ended(result),
        }
    }

    fn link(&mut self, phone: DeviceKey) {
        // Nothing new for the phone: `agent.info` says so too.
        if self.attempt.is_none() && self.sign_in.signed_in() {
            self.window = None;
            self.waits = None;
            return self.say(&phone, "already");
        }
        if self.window.as_ref().is_none_or(|window| window.phone != phone) {
            return self.say(&phone, "local");
        }
        match &mut self.attempt {
            Some(attempt) => {
                attempt.away = None;
                if attempt.stop.load(Ordering::SeqCst) {
                    attempt.again = true;
                } else {
                    self.confirm();
                }
            }
            None if Instant::now() < self.next => self.waits = Some(None),
            None => self.start(),
        }
    }

    fn start(&mut self) {
        let Some(window) = self.window.clone() else { return };
        let (stop, taken) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        self.attempt = Some(Attempt {
            stop: stop.clone(),
            taken: taken.clone(),
            code: None,
            again: false,
            away: None,
        });
        self.busy.store(true, Ordering::SeqCst);
        log::info!("arc: the phone that scanned the code signs this computer in");
        let (sign_in, here, now, tx) = (self.sign_in.clone(), self.here.clone(), self.now.clone(), self.tx.clone());
        let ends = window.ends.min(now() + ATTEMPT);
        let runs = self.runs.clone();
        let run = move || {
            // The first one here goes last.
            let _runs = runs;
            // Told however the thread ends, or nobody could ask again.
            let mut end = End {
                tx,
                result: Err(DeviceSignInError::Failed("the attempt broke off")),
            };
            // Asked again right before the account is kept.
            let stopped = || {
                if sign_in.signed_in() {
                    taken.store(true, Ordering::SeqCst);
                }
                taken.load(Ordering::SeqCst) || stop.load(Ordering::SeqCst) || now() >= ends || !here(&window.phone)
            };
            end.result = sign_in.start().and_then(|grant| {
                if !tell(&end.tx, Told::Code(grant.user_code.clone())) {
                    return Err(DeviceSignInError::Stopped);
                }
                sign_in.finish(&grant, &stopped)
            });
        };
        if std::thread::Builder::new().name("arc-link-sign-in".into()).spawn(run).is_err() {
            self.ended(Err(DeviceSignInError::Failed("no thread")));
        }
    }

    fn ended(&mut self, result: Result<(), DeviceSignInError>) {
        let Some(attempt) = self.attempt.take() else { return };
        self.busy.store(false, Ordering::SeqCst);
        self.next = Instant::now() + PAUSE;
        let Some(window) = self.window.clone() else { return };
        let phone = window.phone;
        if self.over(&window) {
            self.window = None;
        }
        match result {
            Ok(()) => {
                log::info!("arc: this computer is signed in to Exponential");
                self.window = None;
                self.say(&phone, "done");
            }
            Err(why) => {
                log::info!("arc: this computer is not signed in by the phone: {why}");
                let taken = attempt.taken.load(Ordering::SeqCst) || self.sign_in.signed_in();
                if taken {
                    self.window = None;
                }
                self.say(&phone, if taken { "already" } else { "failed" });
                if attempt.again && !taken {
                    self.link(phone);
                }
            }
        }
    }

    fn confirm(&self) {
        let (Some(window), Some(code)) = (&self.window, self.attempt.as_ref().and_then(|a| a.code.clone())) else { return };
        let event = Event::AgentLinkInfo {
            state: "confirm".into(),
            server: Some(self.sign_in.server()),
            code: Some(code),
        };
        (self.tell)(&window.phone, event);
    }

    fn say(&self, phone: &DeviceKey, state: &str) {
        let event = Event::AgentLinkInfo {
            state: state.into(),
            server: None,
            code: None,
        };
        (self.tell)(phone, event);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU64;
    use std::sync::Mutex;

    use super::*;

    const PHONE: DeviceKey = [0x41; 32];
    const OTHER: DeviceKey = [0x42; 32];
    const UNIX: u64 = 1_800_000_000;

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn store(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("arc-link-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Store::new(dir)
    }

    /// Exponential, played: `approve` ends the wait.
    #[derive(Default)]
    struct Fake {
        signed_in: AtomicBool,
        answer: Mutex<Option<Result<(), DeviceSignInError>>>,
        started: AtomicU64,
        /// Accounts kept.
        kept: AtomicU64,
        /// The next attempt panics.
        breaks: AtomicBool,
    }

    impl Fake {
        fn answer(&self, answer: Result<(), DeviceSignInError>) {
            *self.answer.lock().unwrap() = Some(answer);
        }
    }

    impl SignIn for Fake {
        fn server(&self) -> String {
            "https://exp.test".into()
        }
        fn signed_in(&self) -> bool {
            self.signed_in.load(Ordering::SeqCst)
        }
        fn start(&self) -> Result<DeviceCodeGrant, DeviceSignInError> {
            let n = self.started.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(serde_json::from_value(serde_json::json!({
                "device_code": "polls-with-this", "user_code": format!("CODE{n}"),
                "verification_uri": "https://exp.test/auth/device", "expires_in": 600,
            }))
            .unwrap())
        }
        fn finish(&self, _: &DeviceCodeGrant, stopped: &dyn Fn() -> bool) -> Result<(), DeviceSignInError> {
            assert!(!self.breaks.swap(false, Ordering::SeqCst), "made to break");
            loop {
                if stopped() {
                    return Err(DeviceSignInError::Stopped);
                }
                if let Some(answer) = self.answer.lock().unwrap().take() {
                    if answer.is_ok() {
                        self.kept.fetch_add(1, Ordering::SeqCst);
                        self.signed_in.store(true, Ordering::SeqCst);
                    }
                    return answer;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    struct Rig {
        link: Link,
        fake: Arc<Fake>,
        clock: Arc<AtomicU64>,
        here: Arc<AtomicBool>,
        told: flume::Receiver<(DeviceKey, Event)>,
    }

    fn rig(window: Option<Window>) -> Rig {
        let (fake, here) = (Arc::new(Fake::default()), Arc::new(AtomicBool::new(true)));
        let clock = Arc::new(AtomicU64::new(1000));
        let (tell, told) = flume::unbounded();
        let (at, still) = (clock.clone(), here.clone());
        let link = watch_with(
            window,
            fake.clone(),
            move |_| still.load(Ordering::SeqCst),
            move |phone, event| drop(tell.send((*phone, event))),
            move || secs(at.load(Ordering::SeqCst)),
        );
        Rig {
            link,
            fake,
            clock,
            here,
            told,
        }
    }

    /// Paired at second 1000.
    fn open() -> Rig {
        rig(Some(Window {
            phone: PHONE,
            ends: secs(1000) + WINDOW,
        }))
    }

    impl Rig {
        fn hears(&self, phone: DeviceKey) -> (String, Option<String>) {
            let (to, event) = self.told.recv_timeout(secs(10)).expect("an answer");
            assert_eq!(to, phone);
            let bytes = arc_proto::voice_wire::encode(&arc_proto::sealed::Sealed::Event(event.clone())).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains("polls-with-this"), "the polling code stays here");
            let Event::AgentLinkInfo { state, server, code } = event else { panic!() };
            assert_eq!((server.is_some(), code.is_some()), (state == "confirm", state == "confirm"));
            (state, code)
        }

        fn link(&self, phone: DeviceKey) -> String {
            self.link.ask(Ask::Link { phone });
            self.hears(phone).0
        }

        fn quiet(&self) {
            assert!(self.told.recv_timeout(Duration::from_millis(100)).is_err());
        }
    }

    #[test]
    fn the_phone_that_scanned_signs_the_computer_in_once() {
        let r = open();
        r.link.ask(Ask::Link { phone: PHONE });
        assert_eq!(r.hears(PHONE), ("confirm".into(), Some("CODE1".into())));
        assert!(r.link.busy().load(Ordering::SeqCst));
        // Asked again (the answer got lost): the same attempt.
        r.link.ask(Ask::Link { phone: PHONE });
        assert_eq!(r.hears(PHONE), ("confirm".into(), Some("CODE1".into())));
        r.fake.answer(Ok(()));
        assert_eq!(r.hears(PHONE).0, "done");
        assert!(!r.link.busy().load(Ordering::SeqCst));
        assert_eq!(r.link(PHONE), "already");
        // Signed out at the computer: this scan was used.
        r.fake.signed_in.store(false, Ordering::SeqCst);
        assert_eq!(r.link(PHONE), "local");
        assert_eq!((r.fake.started.load(Ordering::SeqCst), r.fake.kept.load(Ordering::SeqCst)), (1, 1));
    }

    #[test]
    fn another_phone_may_not() {
        let r = open();
        assert_eq!(r.link(OTHER), "local");
        assert_eq!(r.link(PHONE), "confirm");
        // Nor does it see, or stop, what runs.
        assert_eq!(r.link(OTHER), "local");
        r.link.ask(Ask::Cancel { phone: OTHER });
        r.link.ask(Ask::Gone { phone: OTHER });
        r.quiet();
        r.fake.answer(Ok(()));
        assert_eq!(r.hears(PHONE).0, "done");
        assert_eq!(rig(None).link(PHONE), "local", "no scan at all");
    }

    #[test]
    fn a_signed_in_computer_keeps_its_account() {
        let r = open();
        r.fake.signed_in.store(true, Ordering::SeqCst);
        assert_eq!(r.link(PHONE), "already");
        assert_eq!(r.fake.started.load(Ordering::SeqCst), 0);
        // Somebody signs in at the computer while the phone has the code.
        let r = open();
        assert_eq!(r.link(PHONE), "confirm");
        r.fake.signed_in.store(true, Ordering::SeqCst);
        assert_eq!(r.hears(PHONE).0, "already");
        assert_eq!(r.fake.kept.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn ten_minutes_and_no_longer() {
        let r = open();
        r.clock.store(1000 + 599, Ordering::SeqCst);
        assert_eq!(r.link(PHONE), "confirm");
        // The attempt ends with the window, too.
        r.clock.store(1000 + 600, Ordering::SeqCst);
        assert_eq!(r.hears(PHONE).0, "failed");
        assert_eq!(r.link(PHONE), "local");
        assert_eq!(r.fake.kept.load(Ordering::SeqCst), 0);
        // One attempt has two minutes; the next is a new one.
        let r = open();
        assert_eq!(r.link(PHONE), "confirm");
        r.clock.store(1000 + ATTEMPT.as_secs(), Ordering::SeqCst);
        assert_eq!(r.hears(PHONE).0, "failed");
        assert_eq!(r.link(PHONE), "confirm");
    }

    #[test]
    fn cancelled_declined_or_expired_leaves_it_signed_out_and_usable() {
        let r = open();
        assert_eq!(r.link(PHONE), "confirm");
        r.link.ask(Ask::Cancel { phone: PHONE });
        assert_eq!(r.hears(PHONE).0, "failed");
        for answer in [DeviceSignInError::Denied, DeviceSignInError::Expired] {
            assert_eq!(r.link(PHONE), "confirm");
            r.fake.answer(Err(answer));
            assert_eq!(r.hears(PHONE).0, "failed");
        }
        assert!(!r.fake.signed_in());
        // And it still works.
        assert_eq!(r.link(PHONE), "confirm");
        r.fake.answer(Ok(()));
        assert_eq!(r.hears(PHONE).0, "done");
        assert_eq!(r.fake.kept.load(Ordering::SeqCst), 1);
        // A cancel with nothing running says nothing.
        r.link.ask(Ask::Cancel { phone: PHONE });
        r.quiet();
    }

    /// Whoever signs in at the computer uses the scan up, also when they are
    /// out again before the phone asks.
    #[test]
    fn a_sign_in_at_the_computer_ends_the_window() {
        let r = open();
        r.fake.signed_in.store(true, Ordering::SeqCst);
        std::thread::sleep(LOOK + Duration::from_millis(500));
        r.fake.signed_in.store(false, Ordering::SeqCst);
        assert_eq!(r.link(PHONE), "local");
        // The phone asked meanwhile.
        let r = open();
        r.fake.signed_in.store(true, Ordering::SeqCst);
        assert_eq!(r.link(PHONE), "already");
        r.fake.signed_in.store(false, Ordering::SeqCst);
        assert_eq!(r.link(PHONE), "local");
        // While its attempt ran.
        let r = open();
        assert_eq!(r.link(PHONE), "confirm");
        r.fake.signed_in.store(true, Ordering::SeqCst);
        assert_eq!(r.hears(PHONE).0, "already");
        r.fake.signed_in.store(false, Ordering::SeqCst);
        assert_eq!(r.link(PHONE), "local");
        assert_eq!(r.fake.kept.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn asking_again_and_again_starts_one_attempt() {
        let r = open();
        for _ in 0..500 {
            r.link.ask(Ask::Link { phone: PHONE });
        }
        assert_eq!(r.hears(PHONE), ("confirm".into(), Some("CODE1".into())));
        r.link.ask(Ask::Cancel { phone: PHONE });
        let from = Instant::now();
        while r.hears(PHONE).0 != "failed" {}
        for _ in 0..500 {
            r.link.ask(Ask::Link { phone: PHONE });
        }
        assert_eq!(r.hears(PHONE), ("confirm".into(), Some("CODE2".into())));
        assert!(from.elapsed() >= PAUSE - Duration::from_millis(50), "a pause between two");
        assert_eq!(r.fake.started.load(Ordering::SeqCst), 2);
        // Cancelled during the pause: the next one never starts.
        r.link.ask(Ask::Cancel { phone: PHONE });
        while r.hears(PHONE).0 != "failed" {}
        r.link.ask(Ask::Link { phone: PHONE });
        r.link.ask(Ask::Cancel { phone: PHONE });
        assert_eq!(r.hears(PHONE).0, "failed");
        std::thread::sleep(PAUSE * 2);
        assert_eq!(r.fake.started.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn an_attempt_that_breaks_off_ends() {
        let r = open();
        r.fake.breaks.store(true, Ordering::SeqCst);
        r.link.ask(Ask::Link { phone: PHONE });
        while r.hears(PHONE).0 != "failed" {}
        assert!(!r.link.busy().load(Ordering::SeqCst));
        assert_eq!(r.link(PHONE), "confirm");
    }

    /// Removing the phone ends its window for good, and what it started.
    #[test]
    fn a_removed_phone_may_not() {
        let r = open();
        assert_eq!(r.link(PHONE), "confirm");
        r.here.store(false, Ordering::SeqCst);
        assert_eq!(r.hears(PHONE).0, "failed");
        r.here.store(true, Ordering::SeqCst);
        assert_eq!(r.link(PHONE), "local");
        assert_eq!(r.fake.kept.load(Ordering::SeqCst), 0);
        // Removed while nothing runs, then paired again without a scan here.
        let r = open();
        r.here.store(false, Ordering::SeqCst);
        std::thread::sleep(LOOK + Duration::from_millis(500));
        r.here.store(true, Ordering::SeqCst);
        assert_eq!(r.link(PHONE), "local");
    }

    #[test]
    fn a_scan_counts_until_the_worker_restarts() {
        let s = store("restart");
        let yes = |_: &DeviceKey| true;
        remember(&s, &PHONE).unwrap();
        let window = Window::take(&s, yes).expect("a fresh scan");
        assert_eq!(window.phone, PHONE);
        assert!(!s.file(FILE).exists());
        assert_eq!(Window::take(&s, yes), None, "after a restart");
        s.remove().unwrap();
    }

    #[test]
    fn a_scan_that_does_not_count() {
        let s = store("file");
        let yes = |_: &DeviceKey| true;
        let at = |now: u64, unix: u64| {
            remember_at(&s, &PHONE, secs(1000), UNIX).unwrap();
            let taken = Window::take_at(&s, yes, secs(now), unix);
            assert!(!s.file(FILE).exists());
            taken.map(|w| w.ends)
        };
        assert_eq!(at(1010, UNIX + 10), Some(secs(1600)));
        assert_eq!(at(1599, UNIX + 599), Some(secs(1600)), "a service that came late has the rest");
        assert_eq!(at(1600, UNIX + 600), None, "too old");
        // The clock was set back: the time since the start still counts.
        assert_eq!(at(1700, UNIX + 10), None);
        assert_eq!(at(990, UNIX - 10), None, "from the future");
        assert_eq!(at(1100, UNIX + 1200), None, "started again since");
        remember_at(&s, &PHONE, secs(1000), UNIX).unwrap();
        assert_eq!(Window::take_at(&s, |phone| *phone != PHONE, secs(1010), UNIX + 10), None, "a removed phone");
        for broken in [&b""[..], b"{", b"{\"phone\":\"41\",\"at_ms\":1000000,\"started\":1799999000}"] {
            std::fs::write(s.file(FILE), broken).unwrap();
            assert_eq!(Window::take_at(&s, yes, secs(1010), UNIX + 10), None);
            assert!(!s.file(FILE).exists());
        }
        s.remove().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_scans_file_is_private_and_must_go() {
        use std::os::unix::fs::PermissionsExt as _;
        let s = store("private");
        remember(&s, &PHONE).unwrap();
        assert_eq!(std::fs::metadata(s.file(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        let mode = |mode| std::fs::set_permissions(s.dir(), std::fs::Permissions::from_mode(mode)).unwrap();
        mode(0o500);
        // Root deletes it anyway.
        if std::fs::File::create(s.file("probe")).is_err() {
            assert_eq!(Window::take(&s, |_| true), None, "it can't be deleted");
        }
        mode(0o700);
        s.remove().unwrap();
    }

    /// The window counts sleep: this clock is never behind the one that
    /// stands still meanwhile.
    #[test]
    fn the_clock_counts_sleep() {
        let before = since_boot();
        std::thread::sleep(Duration::from_millis(20));
        assert!(since_boot() >= before + Duration::from_millis(15));
        #[cfg(target_os = "linux")]
        {
            let uptime = std::fs::read_to_string("/proc/uptime").unwrap();
            let uptime: f64 = uptime.split(' ').next().unwrap().parse().unwrap();
            assert!((since_boot().as_secs_f64() - uptime).abs() < 5.0, "the time awake and asleep");
        }
    }
}
