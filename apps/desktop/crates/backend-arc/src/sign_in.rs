//! The phones sign Claude or Codex in on this computer (amendments 40): the
//! agent's own sign-in runs here ([`AgentSignIn`]), its page opens on the
//! phone. Every attempt belongs to the phone that started it, by its device
//! key and the attempt's id; nobody else hears of it or may touch it.
//!
//! The person leaves the app for the browser, so the phone comes and goes:
//! asking again with the same id starts nothing and gets what is so now.
//! Neither the page's address nor a code is ever logged.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use arc_proto::sealed::Event;
use coding::CodingAgent;
use device_registry::DeviceKey;
use runner_core::host::since_boot;

use crate::link::Ended;

/// How long the person has from the page on, and the computer to get there.
pub const LIMIT: Duration = Duration::from_secs(10 * 60);
/// How often a running attempt looks at its time and its phone.
const LOOK: Duration = if cfg!(test) { Duration::from_millis(20) } else { Duration::from_secs(1) };
/// The ended attempts a phone may still ask about.
const KEPT: usize = 16;

/// What a phone wants (`phone` = its device key).
#[derive(Clone, PartialEq, Eq)]
pub enum Ask {
    /// `agent.sign_in`.
    Start {
        phone: DeviceKey,
        id: String,
        who: String,
        account: Option<String>,
    },
    /// `agent.sign_in.code`.
    Code { phone: DeviceKey, id: String, code: String },
    /// `agent.sign_in.cancel`.
    Cancel { phone: DeviceKey, id: String },
}

/// Why an attempt ended without a login.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Claude or OpenAI refused the code.
    Refused,
    /// The agent's program is missing or wouldn't start.
    NotStarted,
    Cancelled,
    Expired,
    /// Another phone is signing the same agent in.
    Busy,
    /// This computer has no such login.
    Account,
    /// Nothing is known of this id (any more).
    Unknown,
    Failed,
}

impl Why {
    /// `reason` in `agent.sign_in.info`.
    fn reason(self) -> &'static str {
        match self {
            Why::Refused => "refused",
            Why::NotStarted => "not_started",
            Why::Cancelled => "cancelled",
            Why::Expired => "expired",
            Why::Busy => "busy",
            Why::Account => "account",
            Why::Unknown => "unknown",
            Why::Failed => "failed",
        }
    }
}

/// One attempt, as the agent's sign-in sees it.
pub struct Attempt<'a> {
    /// The machine's data dir: its logins are there.
    pub machine_dir: &'a Path,
    pub agent: CodingAgent,
    /// The login to renew.
    pub account: Option<&'a str>,
    /// Told once where the person signs in, with what they type there.
    pub page: &'a (dyn Fn(String, Option<String>) + Send + Sync),
    /// What the page showed the person.
    pub codes: flume::Receiver<String>,
    /// Breaks it off.
    pub stop: Arc<AtomicBool>,
    /// Asked right before the login is stored.
    pub may: &'a (dyn Fn() -> bool + Send + Sync),
}

/// Claude's and Codex's own sign-in on this computer.
pub trait AgentSignIn: Send + Sync + 'static {
    /// This computer has that login.
    fn has(&self, machine_dir: &Path, agent: CodingAgent, account: &str) -> bool;
    /// Blocks until it ended; `Ok` = the login is stored.
    fn run(&self, attempt: Attempt<'_>) -> Result<(), Why>;
}

impl std::fmt::Debug for dyn AgentSignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AgentSignIn(..)")
    }
}

enum Told {
    Ask(Ask),
    Page { run: u64, url: String, code: Option<String> },
    Ended { run: u64, result: Result<(), Why> },
}

/// Where the phones' `agent.sign_in*` go.
#[derive(Clone)]
pub struct SignIns {
    tx: flume::Sender<Told>,
    busy: Arc<AtomicBool>,
    ended: Ended,
}

impl SignIns {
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

/// Answers the phones on a thread of its own. `here` = it is still one of the
/// user's phones; `tell` sends to one.
pub fn watch(
    machine_dir: PathBuf,
    sign_in: Option<Arc<dyn AgentSignIn>>,
    here: impl Fn(&DeviceKey) -> bool + Send + Sync + 'static,
    tell: impl Fn(&DeviceKey, Event) + Send + 'static,
) -> SignIns {
    watch_with(machine_dir, sign_in, here, tell, since_boot)
}

fn watch_with(
    machine_dir: PathBuf,
    sign_in: Option<Arc<dyn AgentSignIn>>,
    here: impl Fn(&DeviceKey) -> bool + Send + Sync + 'static,
    tell: impl Fn(&DeviceKey, Event) + Send + 'static,
    now: impl Fn() -> Duration + Send + 'static,
) -> SignIns {
    let (tx, rx) = flume::unbounded();
    let busy = Arc::new(AtomicBool::new(false));
    let (alive, ended) = flume::bounded(0);
    let sign_ins = SignIns {
        tx: tx.clone(),
        busy: busy.clone(),
        ended: Ended(ended),
    };
    let watcher = Watcher {
        machine_dir,
        sign_in,
        here: Arc::new(here),
        tell,
        now,
        runs: Vec::new(),
        over: VecDeque::new(),
        count: 0,
        tx: tx.downgrade(),
        busy,
        alive,
    };
    if let Err(err) = std::thread::Builder::new().name("arc-sign-in".into()).spawn(move || watcher.run(rx)) {
        log::error!("arc: the thread for the sign-ins of Claude and Codex: {err}");
    }
    sign_ins
}

/// What the phone is told.
#[derive(Clone)]
struct Info {
    state: &'static str,
    url: Option<String>,
    code: Option<String>,
    reason: Option<&'static str>,
}

impl Info {
    fn of(state: &'static str) -> Info {
        Info { state, url: None, code: None, reason: None }
    }

    fn failed(why: Why) -> Info {
        Info { reason: Some(why.reason()), ..Info::of("failed") }
    }

    fn event(&self, id: &str) -> Event {
        Event::AgentSignInInfo {
            id: id.into(),
            state: self.state.into(),
            url: self.url.clone(),
            code: self.code.clone(),
            reason: self.reason.map(Into::into),
        }
    }
}

/// Whose attempt it is: the phone that started it, and its id for it.
type Whose = (DeviceKey, String);

struct Run {
    number: u64,
    whose: Whose,
    agent: CodingAgent,
    info: Info,
    codes: flume::Sender<String>,
    stop: Arc<AtomicBool>,
    /// Why it was told to stop.
    why: Option<Why>,
    ends: Duration,
    /// The same phone started over: this one comes next.
    next: Option<(Whose, Option<String>)>,
}

impl Run {
    fn stop(&mut self, why: Why) {
        self.why.get_or_insert(why);
        self.stop.store(true, Ordering::SeqCst);
    }
}

struct Watcher<T, N> {
    machine_dir: PathBuf,
    sign_in: Option<Arc<dyn AgentSignIn>>,
    here: Arc<dyn Fn(&DeviceKey) -> bool + Send + Sync>,
    tell: T,
    now: N,
    /// At most one per agent.
    runs: Vec<Run>,
    over: VecDeque<(Whose, Info)>,
    count: u64,
    /// Weak: the thread ends once nobody can ask any more.
    tx: flume::WeakSender<Told>,
    busy: Arc<AtomicBool>,
    /// See [`Ended`].
    alive: flume::Sender<()>,
}

impl<T, N> Drop for Watcher<T, N> {
    fn drop(&mut self) {
        for run in &mut self.runs {
            run.stop(Why::Cancelled);
        }
        self.busy.store(false, Ordering::SeqCst);
    }
}

/// Says how an attempt ended when it is dropped, also by a panic.
struct End {
    tx: flume::WeakSender<Told>,
    run: u64,
    result: Result<(), Why>,
}

impl Drop for End {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.upgrade() {
            let _ = tx.send(Told::Ended { run: self.run, result: self.result });
        }
    }
}

impl<T: Fn(&DeviceKey, Event), N: Fn() -> Duration> Watcher<T, N> {
    fn run(mut self, rx: flume::Receiver<Told>) {
        loop {
            let told = match self.runs.is_empty() {
                true => rx.recv().map_err(|_| flume::RecvTimeoutError::Disconnected),
                false => rx.recv_timeout(LOOK),
            };
            match told {
                Ok(told) => self.on(told),
                Err(flume::RecvTimeoutError::Timeout) => {}
                Err(flume::RecvTimeoutError::Disconnected) => break,
            }
            self.look();
            self.busy.store(!self.runs.is_empty(), Ordering::SeqCst);
        }
    }

    /// Their time is up, or their phone was removed.
    fn look(&mut self) {
        let now = (self.now)();
        for run in &mut self.runs {
            if !(self.here)(&run.whose.0) {
                run.next = None;
                run.stop(Why::Cancelled);
            } else if now >= run.ends {
                run.stop(Why::Expired);
            }
        }
    }

    fn on(&mut self, told: Told) {
        match told {
            Told::Ask(ask) => self.asked(ask),
            Told::Page { run, url, code } => {
                let ends = (self.now)() + LIMIT;
                let Some(run) = self.runs.iter_mut().find(|r| r.number == run && r.why.is_none()) else { return };
                if !url.starts_with("https://") || url.len() > arc_proto::sealed::MAX_SIGN_IN_URL {
                    return run.stop(Why::Failed);
                }
                run.ends = ends;
                run.info = Info { url: Some(url), code, ..Info::of("page") };
                let (whose, info) = (run.whose.clone(), run.info.clone());
                self.say(&whose, &info);
            }
            Told::Ended { run, result } => self.ended(run, result),
        }
    }

    fn asked(&mut self, ask: Ask) {
        match ask {
            Ask::Start { phone, id, who, account } => {
                let whose = (phone, id);
                if whose.1.is_empty() || self.say_known(&whose) {
                    return;
                }
                let Some(agent) = CodingAgent::parse(&who) else { return self.over(whose, Info::failed(Why::Failed)) };
                let Some(sign_in) = &self.sign_in else { return self.over(whose, Info::failed(Why::Failed)) };
                if account.as_ref().is_some_and(|account| !sign_in.has(&self.machine_dir, agent, account)) {
                    return self.over(whose, Info::failed(Why::Account));
                }
                match self.runs.iter_mut().find(|run| run.agent == agent) {
                    None => self.start(whose, agent, account),
                    Some(run) if run.whose.0 == phone => {
                        // It lost the first one, or the person started over.
                        run.stop(Why::Cancelled);
                        if let Some((before, _)) = run.next.replace((whose, account)) {
                            self.over(before, Info::failed(Why::Cancelled));
                        }
                    }
                    Some(_) => self.over(whose, Info::failed(Why::Busy)),
                }
            }
            Ask::Code { phone, id, code } => {
                let whose = (phone, id);
                let code = code.trim();
                // It is typed at a program: nothing but what can be seen.
                let typed = !code.is_empty() && code.bytes().all(|b| b.is_ascii_graphic());
                if let Some(run) = self.runs.iter_mut().find(|run| run.whose == whose) {
                    let asks = run.info.state == "page" && run.info.code.is_none() && run.why.is_none();
                    if asks && typed && run.codes.send(code.to_string()).is_ok() {
                        run.info = Info::of("checking");
                    }
                }
                if !self.say_known(&whose) {
                    self.say(&whose, &Info::failed(Why::Unknown));
                }
            }
            Ask::Cancel { phone, id } => {
                let whose = (phone, id);
                if let Some(run) = self.runs.iter_mut().find(|run| run.whose == whose) {
                    return run.stop(Why::Cancelled);
                }
                let waits = |run: &&mut Run| run.next.as_ref().is_some_and(|(next, _)| *next == whose);
                if let Some(run) = self.runs.iter_mut().find(waits) {
                    run.next = None;
                    self.over(whose, Info::failed(Why::Cancelled));
                } else if !self.say_known(&whose) {
                    self.say(&whose, &Info::failed(Why::Unknown));
                }
            }
        }
    }

    /// Tells what is so with `whose`; `false` = nothing is known of it.
    fn say_known(&self, whose: &Whose) -> bool {
        let running = self.runs.iter().find(|run| run.whose == *whose).map(|run| run.info.clone());
        let waits = || self.runs.iter().any(|run| run.next.as_ref().is_some_and(|(next, _)| next == whose));
        let over = || self.over.iter().find(|(w, _)| w == whose).map(|(_, info)| info.clone());
        match running.or_else(|| waits().then(|| Info::of("starting"))).or_else(over) {
            Some(info) => self.say(whose, &info),
            None => return false,
        }
        true
    }

    fn say(&self, whose: &Whose, info: &Info) {
        if (self.here)(&whose.0) {
            (self.tell)(&whose.0, info.event(&whose.1));
        }
    }

    /// It ended, or never began; the phone may ask again what became of it.
    fn over(&mut self, whose: Whose, info: Info) {
        self.say(&whose, &info);
        self.over.truncate(KEPT - 1);
        self.over.push_front((whose, info));
    }

    fn start(&mut self, whose: Whose, agent: CodingAgent, account: Option<String>) {
        let Some(sign_in) = self.sign_in.clone() else { return };
        self.count += 1;
        let number = self.count;
        let (codes, code_rx) = flume::unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let info = Info::of("starting");
        log::info!("arc: a phone signs {} in on this computer", agent.id());
        self.say(&whose, &info);
        let machine_dir = self.machine_dir.clone();
        let (tx, alive, here, phone, stopped) = (self.tx.clone(), self.alive.clone(), self.here.clone(), whose.0, stop.clone());
        let attempt = move || {
            // The first one here goes last.
            let _alive = alive;
            let mut end = End { tx: tx.clone(), run: number, result: Err(Why::Failed) };
            let page = move |url, code| {
                if let Some(tx) = tx.upgrade() {
                    let _ = tx.send(Told::Page { run: number, url, code });
                }
            };
            let may = || !stopped.load(Ordering::SeqCst) && here(&phone);
            end.result = sign_in.run(Attempt {
                machine_dir: &machine_dir,
                agent,
                account: account.as_deref(),
                page: &page,
                codes: code_rx,
                stop: stopped.clone(),
                may: &may,
            });
        };
        self.runs.push(Run {
            number,
            whose,
            agent,
            info,
            codes,
            stop,
            why: None,
            ends: (self.now)() + LIMIT,
            next: None,
        });
        if std::thread::Builder::new().name("arc-agent-sign-in".into()).spawn(attempt).is_err() {
            self.ended(number, Err(Why::Failed));
        }
    }

    fn ended(&mut self, number: u64, result: Result<(), Why>) {
        let Some(at) = self.runs.iter().position(|run| run.number == number) else { return };
        let run = self.runs.swap_remove(at);
        let info = match result {
            Ok(()) => Info::of("done"),
            Err(why) => Info::failed(run.why.unwrap_or(why)),
        };
        log::info!("arc: a phone's sign-in of {}: {}", run.agent.id(), info.reason.unwrap_or(info.state));
        self.over(run.whose, info);
        if let Some((whose, account)) = run.next {
            self.start(whose, run.agent, account);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU64;
    use std::sync::Mutex;
    use std::time::Instant;

    use super::*;

    const PHONE: DeviceKey = [0x41; 32];
    const OTHER: DeviceKey = [0x42; 32];
    const PAGE: &str = "https://claude.ai/oauth/authorize?state=xyz";

    /// Claude's and Codex's sign-in, played: a page, then the code `good`.
    #[derive(Default)]
    struct Agents {
        started: AtomicU64,
        stored: AtomicU64,
        /// Codex: its code is typed on the page, and this is when.
        typed: AtomicBool,
        page: Mutex<Option<String>>,
    }

    impl AgentSignIn for Agents {
        fn has(&self, _: &Path, _: CodingAgent, account: &str) -> bool {
            account == "mine"
        }

        fn run(&self, attempt: Attempt<'_>) -> Result<(), Why> {
            self.started.fetch_add(1, Ordering::SeqCst);
            let codex = attempt.agent == CodingAgent::Codex;
            let page = self.page.lock().unwrap().clone().unwrap_or(PAGE.into());
            (attempt.page)(page, codex.then(|| "ABCD-1234".into()));
            loop {
                if attempt.stop.load(Ordering::SeqCst) {
                    return Err(Why::Cancelled);
                }
                match attempt.codes.try_recv() {
                    Ok(code) if code == "good" => break,
                    Ok(code) if code == "panic" => panic!("played"),
                    Ok(_) => return Err(Why::Refused),
                    Err(_) if self.typed.load(Ordering::SeqCst) => break,
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
            if !(attempt.may)() {
                return Err(Why::Cancelled);
            }
            self.stored.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    struct Computer {
        sign_ins: SignIns,
        agents: Arc<Agents>,
        told: flume::Receiver<(DeviceKey, Event)>,
        removed: Arc<Mutex<Vec<DeviceKey>>>,
        clock: Arc<AtomicU64>,
    }

    impl Computer {
        fn new() -> Computer {
            let agents = Arc::new(Agents::default());
            let (removed, clock) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicU64::new(100)));
            let (gone, now) = (removed.clone(), clock.clone());
            let (tx, told) = flume::unbounded();
            let sign_ins = watch_with(
                PathBuf::new(),
                Some(agents.clone()),
                move |phone: &DeviceKey| !gone.lock().unwrap().contains(phone),
                move |phone: &DeviceKey, event| tx.send((*phone, event)).unwrap(),
                move || Duration::from_secs(now.load(Ordering::SeqCst)),
            );
            Computer { sign_ins, agents, told, removed, clock }
        }

        fn start(&self, phone: DeviceKey, id: &str, who: &str, account: Option<&str>) {
            let (id, who, account) = (id.into(), who.into(), account.map(Into::into));
            self.sign_ins.ask(Ask::Start { phone, id, who, account });
        }

        fn code(&self, phone: DeviceKey, id: &str, code: &str) {
            self.sign_ins.ask(Ask::Code { phone, id: id.into(), code: code.into() });
        }

        fn cancel(&self, phone: DeviceKey, id: &str) {
            self.sign_ins.ask(Ask::Cancel { phone, id: id.into() });
        }

        /// The next thing `phone` hears of `id`: its state, or why it failed.
        fn hears(&self, phone: DeviceKey, id: &str) -> String {
            let (to, event) = self.told.recv_timeout(Duration::from_secs(10)).expect("it hears something");
            let Event::AgentSignInInfo { id: of, state, url, code, reason } = event else { panic!() };
            assert_eq!((to, of.as_str()), (phone, id));
            assert_eq!(url.is_some(), state == "page");
            assert!(code.is_none() || state == "page");
            assert_eq!(reason.is_some(), state == "failed");
            reason.unwrap_or(state)
        }

        fn silent(&self) {
            assert!(self.told.recv_timeout(Duration::from_millis(150)).is_err());
        }

        fn count(&self) -> (u64, u64) {
            (self.agents.started.load(Ordering::SeqCst), self.agents.stored.load(Ordering::SeqCst))
        }

        /// Started, and its page is there.
        fn on_page(&self, phone: DeviceKey, id: &str, who: &str) {
            self.start(phone, id, who, None);
            assert_eq!(self.hears(phone, id), "starting");
            assert_eq!(self.hears(phone, id), "page");
        }
    }

    #[test]
    fn a_phone_signs_in_and_the_same_id_starts_nothing() {
        let c = Computer::new();
        c.on_page(PHONE, "a", "claude");
        // Back from the browser on a new connection.
        c.start(PHONE, "a", "claude", None);
        assert_eq!(c.hears(PHONE, "a"), "page");
        assert!(c.sign_ins.busy().load(Ordering::SeqCst));
        c.code(PHONE, "a", " good ");
        assert_eq!(c.hears(PHONE, "a"), "checking");
        assert_eq!(c.hears(PHONE, "a"), "done");
        c.silent();
        c.start(PHONE, "a", "claude", None);
        assert_eq!(c.hears(PHONE, "a"), "done");
        assert_eq!(c.count(), (1, 1));
        assert!(!c.sign_ins.busy().load(Ordering::SeqCst));

        // Codex: nothing to enter here, and a code for it goes nowhere.
        c.on_page(PHONE, "b", "codex");
        c.code(PHONE, "b", "good");
        assert_eq!(c.hears(PHONE, "b"), "page");
        c.agents.typed.store(true, Ordering::SeqCst);
        assert_eq!(c.hears(PHONE, "b"), "done");
    }

    #[test]
    fn another_phone_gets_nowhere_with_it() {
        let c = Computer::new();
        c.on_page(PHONE, "a", "claude");
        c.code(OTHER, "a", "good");
        assert_eq!(c.hears(OTHER, "a"), "unknown");
        c.cancel(OTHER, "a");
        assert_eq!(c.hears(OTHER, "a"), "unknown");
        // Its own, with the same id: one at a time per agent.
        c.start(OTHER, "a", "claude", None);
        assert_eq!(c.hears(OTHER, "a"), "busy");
        c.on_page(OTHER, "b", "codex");
        c.code(PHONE, "a", "good");
        assert_eq!(c.hears(PHONE, "a"), "checking");
        assert_eq!(c.hears(PHONE, "a"), "done");
        assert_eq!(c.count(), (2, 1));
    }

    #[test]
    fn a_removed_phone_signs_nothing_in() {
        let c = Computer::new();
        c.on_page(PHONE, "a", "codex");
        c.removed.lock().unwrap().push(PHONE);
        // Even if the person finishes on the page right then.
        c.agents.typed.store(true, Ordering::SeqCst);
        c.silent();
        assert_eq!(c.count(), (1, 0));
        assert!(!c.sign_ins.busy().load(Ordering::SeqCst));
    }

    #[test]
    fn it_ends_once_and_says_why() {
        let c = Computer::new();
        c.code(PHONE, "never", "good");
        assert_eq!(c.hears(PHONE, "never"), "unknown");
        c.cancel(PHONE, "never");
        assert_eq!(c.hears(PHONE, "never"), "unknown");
        for (id, who, account, why) in [("x", "claude", Some("nobody's"), "account"), ("y", "gemini", None, "failed")] {
            c.start(PHONE, id, who, account);
            assert_eq!(c.hears(PHONE, id), why);
        }
        assert_eq!(c.count(), (0, 0));
        c.start(PHONE, "z", "claude", Some("mine"));
        assert_eq!((c.hears(PHONE, "z"), c.hears(PHONE, "z")), ("starting".into(), "page".into()));

        // Nothing that isn't a code is typed at the program.
        for code in ["", "  ", "a\rb", "\u{1b}[A", "good one"] {
            c.code(PHONE, "z", code);
            assert_eq!(c.hears(PHONE, "z"), "page");
        }
        c.code(PHONE, "z", "wrong");
        assert_eq!((c.hears(PHONE, "z"), c.hears(PHONE, "z")), ("checking".into(), "refused".into()));

        c.on_page(PHONE, "c", "claude");
        c.cancel(PHONE, "c");
        assert_eq!(c.hears(PHONE, "c"), "cancelled");

        c.on_page(PHONE, "d", "claude");
        c.clock.fetch_add(LIMIT.as_secs() - 1, Ordering::SeqCst);
        c.silent();
        c.clock.fetch_add(1, Ordering::SeqCst);
        assert_eq!(c.hears(PHONE, "d"), "expired");

        c.on_page(PHONE, "e", "claude");
        c.code(PHONE, "e", "panic");
        assert_eq!((c.hears(PHONE, "e"), c.hears(PHONE, "e")), ("checking".into(), "failed".into()));

        *c.agents.page.lock().unwrap() = Some("http://claude.ai/".into());
        c.start(PHONE, "f", "claude", None);
        assert_eq!((c.hears(PHONE, "f"), c.hears(PHONE, "f")), ("starting".into(), "failed".into()));
        assert_eq!(c.agents.stored.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_same_phone_may_start_over() {
        let c = Computer::new();
        c.on_page(PHONE, "a", "claude");
        c.start(PHONE, "b", "claude", None);
        assert_eq!(c.hears(PHONE, "a"), "cancelled");
        assert_eq!((c.hears(PHONE, "b"), c.hears(PHONE, "b")), ("starting".into(), "page".into()));
        c.code(PHONE, "b", "good");
        assert_eq!((c.hears(PHONE, "b"), c.hears(PHONE, "b")), ("checking".into(), "done".into()));
        assert_eq!(c.count(), (2, 1));
    }

    #[test]
    fn nothing_goes_on_once_nobody_can_ask() {
        let c = Computer::new();
        c.on_page(PHONE, "a", "claude");
        let (ended, from) = (c.sign_ins.ended(), Instant::now());
        drop(c.sign_ins);
        assert!(ended.wait(Duration::from_secs(5)), "{:?}", from.elapsed());
        assert_eq!(c.agents.stored.load(Ordering::SeqCst), 0);
    }
}
