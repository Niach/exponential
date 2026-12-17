//! Who answers on this computer (#ARC-63, #EXP-2808): Exponential's
//! Assistant, Claude or Codex. The choice is kept per backend
//! (`answers.json`); the phone (`agent.*`, amendments 21), this computer's
//! setup window and `arcd agent use` all change it here, and the last one
//! wins. [`info`] says who is chosen and what is still missing.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use arc_proto::sealed::{AgentOption, Event};
use eagent::accounts::AccountStore;
use eagent::agent::CodingAgent;
use runner_core::backends::Entry;
use serde::{Deserialize, Serialize};

use crate::accounts::{self, Choice};
use crate::agent::{self, Agent};
use crate::exponential::{self, Standing};
use crate::kind::Settings;
use crate::store::Store;

/// The choice's file in the backend's store.
pub const FILE: &str = "answers.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    /// The person's own Assistant in Exponential.
    Exponential,
    Claude,
    Codex,
}

impl Who {
    pub const ALL: [Who; 3] = [Who::Exponential, Who::Claude, Who::Codex];

    pub fn id(self) -> &'static str {
        match self {
            Who::Exponential => "exponential",
            Who::Claude => "claude",
            Who::Codex => "codex",
        }
    }

    pub fn parse(s: &str) -> Option<Who> {
        Who::ALL.into_iter().find(|w| w.id() == s)
    }

    fn cli(self) -> Option<CodingAgent> {
        match self {
            Who::Exponential => None,
            Who::Claude => Some(CodingAgent::Claude),
            Who::Codex => Some(CodingAgent::Codex),
        }
    }

    fn of(agent: CodingAgent) -> Who {
        match agent {
            CodingAgent::Codex => Who::Codex,
            _ => Who::Claude,
        }
    }
}

/// The choice on disk. `Err` = none was ever made (a pairing from before
/// #ARC-63 has none); `Ok(None)` = nobody is chosen.
fn read(store: &Store) -> Result<Option<Who>, ()> {
    let raw = std::fs::read(store.file(FILE)).map_err(drop)?;
    let v: serde_json::Value = serde_json::from_slice(&raw).map_err(|e| log::warn!("arc: {FILE}: {e}"))?;
    Ok(v["who"].as_str().and_then(Who::parse))
}

/// Who answers; `None` = nobody is chosen. A pairing from before #ARC-63 has
/// no choice: there it is the CLI picked with `arcd agent use`, else
/// `agent`, the one it was paired with.
pub fn chosen(store: &Store, agent: CodingAgent) -> Option<Who> {
    read(store).unwrap_or_else(|()| {
        let choice = Choice::load(&store.file(accounts::FILE), agent);
        Some(Who::of(choice.agent))
    })
}

/// `who` answers from the next turn on, also while a sign-in is missing.
/// `None` = nobody is chosen (any more).
pub fn choose(store: &Store, who: Option<Who>) -> std::io::Result<()> {
    if let Some(agent) = who.and_then(Who::cli) {
        // The login and model picked for this CLI stay.
        if Choice::load(&store.file(accounts::FILE), agent).agent != agent {
            store.save_choice(&Choice {
                agent,
                account: None,
                model: None,
            })?;
        }
    }
    store.save_answers(who)
}

/// Right after a new pairing: what the phone chose there. 0 nothing, 1 Exponential, 2 this
/// computer's Claude or Codex: the one that is signed in, when exactly one
/// is. Asks the CLIs, which takes a moment.
pub fn from_pairing(store: &Store, answer: u8) -> std::io::Result<()> {
    let who = match answer {
        1 => Some(Who::Exponential),
        2 => {
            let accounts = accounts::machine_store();
            let signed_in = |who: &Who| cli_state(store, *who, accounts.as_ref()) == State::Ready;
            match [Who::Claude, Who::Codex].into_iter().filter(signed_in).collect::<Vec<_>>()[..] {
                [one] => Some(one),
                _ => None,
            }
        }
        _ => None,
    };
    choose(store, who)
}

/// What one of them needs on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Ready,
    /// Signed in, its service isn't up yet.
    Starting,
    SignIn,
    /// Exponential waits for approval; the person compares this code.
    Approve(String),
    /// Exponential is ready, Claude's or Codex's sign-in is missing.
    AgentSignIn,
}

/// The speech on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voice {
    Ready,
    /// With the percent of the download, while it runs.
    Loading(Option<u8>),
    /// Replies are text on the ARC.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub who: Option<Who>,
    pub voice: Voice,
    pub options: Vec<(Who, State)>,
}

impl Info {
    /// `agent.info` (amendments 21).
    pub fn event(&self) -> Event {
        let (voice, progress) = match self.voice {
            Voice::Ready => ("ready", None),
            Voice::Loading(progress) => ("loading", progress),
            Voice::Unavailable => ("unavailable", None),
        };
        let option = |(who, state): &(Who, State)| {
            let (state, code) = match state {
                State::Ready => ("ready", None),
                State::Starting => ("starting", None),
                State::SignIn => ("sign_in", None),
                State::Approve(code) => ("approve", Some(code.clone())),
                State::AgentSignIn => ("agent_sign_in", None),
            };
            AgentOption {
                who: who.id().into(),
                state: state.into(),
                code,
            }
        };
        Event::AgentInfo {
            who: self.who.map(Who::id).unwrap_or_default().into(),
            voice: voice.into(),
            progress,
            options: self.options.iter().map(option).collect(),
        }
    }
}

/// The state of an ARC backend of this computer. Asks the CLIs whether they
/// are signed in: takes a moment, never call it on a UI thread.
pub fn info(entry: &Entry, machine_dir: &Path) -> Result<Info, String> {
    let s = Settings::of(entry, machine_dir)?;
    Ok(Looker::new(s.store, machine_dir.to_path_buf(), s.agent, s.speech).info(Duration::ZERO))
}

fn cli_state(store: &Store, who: Who, accounts: Option<&AccountStore>) -> State {
    let Some(agent) = who.cli() else { return State::SignIn };
    let picked = Choice::load(&store.file(accounts::FILE), agent);
    let choice = if picked.agent == agent {
        picked
    } else {
        Choice {
            agent,
            account: None,
            model: None,
        }
    };
    match agent::ready(&choice, accounts).0 {
        Some(true) => State::Ready,
        _ => State::SignIn,
    }
}

fn exponential_state(standing: Standing, cli: &[State]) -> State {
    match standing {
        Standing::SignedOut => State::SignIn,
        Standing::Starting => State::Starting,
        Standing::Approve(code) => State::Approve(code),
        Standing::Ready if cli.contains(&State::Ready) => State::Ready,
        Standing::Ready => State::AgentSignIn,
    }
}

/// Reads a backend's state again and again.
struct Looker {
    store: Store,
    machine_dir: PathBuf,
    /// The CLI of the pairing.
    agent: CodingAgent,
    speech: bool,
    /// Claude's and Codex's state, and when it was asked.
    clis: Option<(Instant, [State; 2])>,
}

impl Looker {
    fn new(store: Store, machine_dir: PathBuf, agent: CodingAgent, speech: bool) -> Self {
        Looker {
            store,
            machine_dir,
            agent,
            speech,
            clis: None,
        }
    }

    /// The CLIs are asked again when their answer is older than `max_age`.
    fn info(&mut self, max_age: Duration) -> Info {
        let clis = match &self.clis {
            Some((at, clis)) if at.elapsed() < max_age => clis.clone(),
            _ => {
                let accounts = accounts::machine_store();
                let clis = [Who::Claude, Who::Codex].map(|who| cli_state(&self.store, who, accounts.as_ref()));
                self.clis = Some((Instant::now(), clis.clone()));
                clis
            }
        };
        let exponential = exponential_state(exponential::standing(&self.machine_dir), &clis);
        let [claude, codex] = clis;
        Info {
            who: chosen(&self.store, self.agent),
            voice: if self.speech {
                crate::doctor::voice(&self.machine_dir, self.store.dir(), unix_now())
            } else {
                Voice::Unavailable
            },
            options: vec![
                (Who::Exponential, exponential),
                (Who::Claude, claude),
                (Who::Codex, codex),
            ],
        }
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// What a phone wants of the [`Watch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// `agent.get`.
    Get { phone: String },
    /// `agent.use`; an unknown name changes nothing.
    Use { phone: String, who: String },
    /// Its connection closed.
    Gone { phone: String },
}

/// How often the state is looked at while a phone's page shows it, and how
/// often the CLIs are asked then (each is a process started).
const LOOK: Duration = Duration::from_secs(2);
const ASK_CLIS: Duration = Duration::from_secs(10);
/// A phone that doesn't ask again this long has its page closed.
pub const INTEREST: Duration = Duration::from_secs(90);

/// Answers the phones' `agent.*` and tells them every change. `tell` sends
/// to phones; a thread of its own does the looking.
pub fn watch(
    store: Store,
    machine_dir: PathBuf,
    agent: CodingAgent,
    speech: bool,
    tell: impl Fn(Vec<String>, Event) + Send + 'static,
) -> flume::Sender<Ask> {
    let (tx, rx) = flume::unbounded::<Ask>();
    let run = move || {
        let mut looker = Looker::new(store, machine_dir, agent, speech);
        let mut phones: Vec<(String, Instant)> = vec![];
        let mut told: Option<Info> = None;
        loop {
            let ask = if phones.is_empty() {
                match rx.recv() {
                    Ok(ask) => Some(ask),
                    Err(_) => return,
                }
            } else {
                match rx.recv_timeout(LOOK) {
                    Ok(ask) => Some(ask),
                    Err(flume::RecvTimeoutError::Timeout) => None,
                    Err(flume::RecvTimeoutError::Disconnected) => return,
                }
            };
            let asker = match ask {
                Some(Ask::Gone { phone }) => {
                    phones.retain(|(p, _)| *p != phone);
                    continue;
                }
                Some(Ask::Use { phone, who }) => {
                    if let Some(who) = Who::parse(&who) {
                        log::info!("arc: {} answers from now on, chosen on the phone", who.id());
                        if let Err(e) = choose(&looker.store, Some(who)) {
                            log::warn!("arc: save who answers: {e}");
                        }
                    }
                    Some(phone)
                }
                Some(Ask::Get { phone }) => Some(phone),
                None => None,
            };
            phones.retain(|(_, since)| since.elapsed() < INTEREST);
            if let Some(phone) = &asker {
                phones.retain(|(p, _)| p != phone);
                phones.push((phone.clone(), Instant::now()));
            }
            let info = looker.info(ASK_CLIS);
            let changed = told.as_ref() != Some(&info);
            let to: BTreeSet<String> = phones
                .iter()
                .map(|(p, _)| p)
                .filter(|p| changed || asker.as_ref() == Some(p))
                .cloned()
                .collect();
            if !to.is_empty() {
                tell(to.into_iter().collect(), info.event());
            }
            told = Some(info);
        }
    };
    if let Err(e) = std::thread::Builder::new().name("arc-answers".into()).spawn(run) {
        log::error!("arc: the thread that says who answers: {e}");
    }
    tx
}

/// The agent of a backend: whoever is chosen when a turn starts.
pub struct Chosen {
    store: Store,
    cli: Box<dyn Agent>,
    exponential: Box<dyn Agent>,
    /// The turn at hand is Exponential's.
    in_exponential: bool,
}

impl Chosen {
    pub fn new(store: Store, cli: Box<dyn Agent>, exponential: Box<dyn Agent>) -> Self {
        Chosen {
            store,
            cli,
            exponential,
            in_exponential: false,
        }
    }

    fn now(&mut self) -> &mut dyn Agent {
        if self.in_exponential {
            &mut *self.exponential
        } else {
            &mut *self.cli
        }
    }
}

impl Agent for Chosen {
    fn prompt(&mut self, turn: u32, text: &str) {
        let exponential = read(&self.store) == Ok(Some(Who::Exponential));
        if exponential != self.in_exponential {
            // What the other one still says is not this turn's answer.
            self.now().reset();
            self.in_exponential = exponential;
        }
        self.now().prompt(turn, text);
    }

    fn answer(&mut self, ask: &str, option: u32) {
        self.now().answer(ask, option);
    }

    fn interrupt(&mut self) {
        self.now().interrupt();
    }

    fn reset(&mut self) {
        self.now().reset();
    }
}

/// `arcd doctor`'s words for `info`.
pub(crate) fn describe(info: &Info) -> (Option<bool>, String) {
    let Some(who) = info.who else {
        return (Some(false), "nobody is chosen (in the ARC app, or `arcd agent use`)".into());
    };
    let state = info.options.iter().find(|(w, _)| *w == who).map(|(_, s)| s);
    let (ok, words) = match state {
        Some(State::Ready) => (true, "ready".to_string()),
        Some(State::Starting) => (false, "signed in, but Exponential isn't running here".into()),
        Some(State::SignIn) | None => (false, "not signed in on this computer".into()),
        Some(State::Approve(code)) => (
            false,
            format!("waits for approval, code {code} (approve it on a device you already use)"),
        ),
        Some(State::AgentSignIn) => (false, "needs a Claude or Codex sign-in on this computer".into()),
    };
    (Some(ok), format!("{}: {words}", who.id()))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    type Told = Arc<Mutex<Vec<(Vec<String>, Event)>>>;

    fn store(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("arc-answers-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Store::new(dir)
    }

    #[test]
    fn the_last_choice_is_kept() {
        let s = store("choice");
        let chosen = |s: &Store| chosen(s, CodingAgent::Claude);
        assert_eq!(chosen(&s), Some(Who::Claude), "a pairing from before");
        s.save_choice(&Choice {
            agent: CodingAgent::Codex,
            account: Some("work".into()),
            model: None,
        })
        .unwrap();
        assert_eq!(chosen(&s), Some(Who::Codex), "picked before #ARC-63");
        choose(&s, Some(Who::Exponential)).unwrap();
        assert_eq!(chosen(&s), Some(Who::Exponential));
        // Back to Codex: its login is still the picked one.
        choose(&s, Some(Who::Codex)).unwrap();
        let file = s.file(accounts::FILE);
        assert_eq!(
            Choice::load(&file, CodingAgent::Claude).account.as_deref(),
            Some("work")
        );
        choose(&s, Some(Who::Claude)).unwrap();
        assert_eq!(Choice::load(&file, CodingAgent::Codex).agent, CodingAgent::Claude);
        from_pairing(&s, 0).unwrap();
        assert_eq!(chosen(&s), None);
        from_pairing(&s, 1).unwrap();
        assert_eq!(chosen(&s), Some(Who::Exponential));
        s.remove().unwrap();
    }

    #[test]
    fn what_exponential_needs() {
        let (none, one) = ([State::SignIn, State::SignIn], [State::SignIn, State::Ready]);
        assert_eq!(exponential_state(Standing::SignedOut, &one), State::SignIn);
        assert_eq!(exponential_state(Standing::Starting, &one), State::Starting);
        let code = || "1YNQ9 20192".to_string();
        assert_eq!(
            exponential_state(Standing::Approve(code()), &none),
            State::Approve(code())
        );
        assert_eq!(exponential_state(Standing::Ready, &none), State::AgentSignIn);
        assert_eq!(exponential_state(Standing::Ready, &one), State::Ready);
    }

    #[derive(Clone, Default)]
    struct Said(Arc<Mutex<Vec<String>>>, &'static str);

    impl Agent for Said {
        fn prompt(&mut self, turn: u32, text: &str) {
            self.0.lock().unwrap().push(format!("{} {turn} {text}", self.1));
        }
        fn answer(&mut self, _ask: &str, _option: u32) {}
        fn interrupt(&mut self) {
            self.0.lock().unwrap().push(format!("{} stop", self.1));
        }
        fn reset(&mut self) {
            self.0.lock().unwrap().push(format!("{} reset", self.1));
        }
    }

    #[test]
    fn a_turn_goes_to_the_chosen_one() {
        let s = store("turn");
        let log = Arc::<Mutex<Vec<String>>>::default();
        let mut agent = Chosen::new(
            s.clone(),
            Box::new(Said(log.clone(), "cli")),
            Box::new(Said(log.clone(), "exp")),
        );
        agent.prompt(1, "a");
        choose(&s, Some(Who::Exponential)).unwrap();
        // The running turn is still the other's.
        agent.interrupt();
        agent.prompt(2, "b");
        agent.interrupt();
        assert_eq!(*log.lock().unwrap(), ["cli 1 a", "cli stop", "cli reset", "exp 2 b", "exp stop"]);
        s.remove().unwrap();
    }

    #[test]
    fn phones_are_answered_and_told_of_changes() {
        let s = store("watch");
        let told: Told = Arc::default();
        let sink = told.clone();
        choose(&s, None).unwrap();
        let asks = watch(s.clone(), s.dir().to_path_buf(), CodingAgent::Claude, false, move |to, e| {
            sink.lock().unwrap().push((to, e))
        });
        let until = |n: usize| {
            let end = Instant::now() + Duration::from_secs(30);
            while told.lock().unwrap().len() < n {
                assert!(Instant::now() < end, "{:?}", told.lock().unwrap());
                std::thread::sleep(Duration::from_millis(20));
            }
            let (to, e) = told.lock().unwrap()[n - 1].clone();
            let Event::AgentInfo { who, voice, options, .. } = e else {
                panic!()
            };
            assert_eq!((voice.as_str(), options.len()), ("unavailable", 3));
            (to, who)
        };
        let (a, b) = (|| "a".to_string(), || "b".to_string());
        asks.send(Ask::Get { phone: a() }).unwrap();
        assert_eq!(until(1), (vec![a()], String::new()));
        // An unknown name changes nothing and is answered.
        let who = "somebody".to_string();
        asks.send(Ask::Use { phone: b(), who }).unwrap();
        assert_eq!(until(2), (vec![b()], String::new()));
        let who = "exponential".to_string();
        asks.send(Ask::Use { phone: b(), who }).unwrap();
        assert_eq!(until(3), (vec![a(), b()], "exponential".into()));
        // Chosen on the computer; `a` is gone.
        asks.send(Ask::Gone { phone: a() }).unwrap();
        choose(&s, Some(Who::Claude)).unwrap();
        assert_eq!(until(4), (vec![b()], "claude".into()));
        s.remove().unwrap();
    }
}
