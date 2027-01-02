//! The person's Exponential apps on the ARC (#ARC-67, amendments 23): the
//! phone lists them (`apps.get`) and shows one on an ARC (`apps.show`); this
//! computer reads and writes the app with its own Exponential sign-in, and
//! the app's screen goes to the ARC as A2UI, like any screen a host shows.
//!
//! An app is listed when it brings a screen for the ARC (a widget with the
//! `arc` slot, `app_host::slot`, #AOS-5) or this computer has a face for it: a
//! file in `<data dir>/app-faces/*.json` that says which of the app's numbers
//! the round screen shows and which action saves it (`app_host::Face`). Faces
//! are the person's own and stay out of every repository. The screens saved
//! as apps on this computer (`app_host::save`) are listed too.
//!
//! The person also chooses which of them an ARC has in its own list
//! (`apps.choose`, amendments 35, [`crate::app_lists`]). That ARC gets their
//! names (`apps.on`) and opens one itself (`apps.open`).
//!
//! One thread does the work: listing, reading and saving block on
//! Exponential, and the hub must not wait for them. A second one saves the
//! presses that count and reads a shown app's rows again, so the first can
//! take the next press meanwhile. Nothing of an app's data,
//! its definition or the app's own messages is logged.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use app_host::count::MAX_WAITING;
use app_host::host::{AppRef, Clock, Io, IoError, LocalClock, Running};
use app_host::{slot, Do, Done, Face, Job, Phase, Press, Shown, SlotApp};
use arc_proto::sealed::{AppItem, AppName, Event, MAX_APPS, MAX_APP_ID, MAX_APP_NAME};
use serde_json::{json, Value};

use crate::app_lists::Lists;
use crate::exponential::{self, CallError, Desk, LocalDesk, Standing};
use crate::session::{ArcStanding, Trust};
use crate::store::Store;

/// Where the faces are, in the data folder.
pub const FACES: &str = "app-faces";
/// A phone that doesn't ask again this long gets no more changes.
const INTEREST: Duration = Duration::from_secs(90);
/// An app the ARC opens is looked up again in a list older than this. While
/// Exponential can't be reached, the last list for the same account counts on:
/// the server checks every read and save itself.
const FRESH: Duration = Duration::from_secs(60);
/// An ARC that connects gets a new look at a list older than this.
const RELIST: Duration = Duration::from_secs(600);
/// When a list that couldn't be read is tried again for an ARC that waits.
const RETRY: Duration = Duration::from_secs(30);
/// How often the rows of an app that shows are read again.
const AGAIN: Duration = Duration::from_secs(12);
/// Rows read per call, and the most read of one kind.
const PAGE: usize = 200;
const MAX_ROWS: usize = 5000;
/// The most of an app's description the phone lists.
const MAX_ABOUT: usize = 80;
/// What the engine is told runs the action.
const DEVICE: &str = "arc";

/// What the hub asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// `apps.get`.
    Get { phone: String },
    /// `apps.show` / `apps.hide`.
    Show {
        phone: String,
        id: String,
        arc: [u8; 32],
    },
    Hide {
        phone: String,
        id: String,
        arc: [u8; 32],
    },
    /// `apps.choose`: the apps in `arc`'s own list.
    Choose {
        phone: String,
        arc: [u8; 32],
        ids: Vec<String>,
    },
    /// `arc` has a new session, or missed something: it gets its list.
    Here { arc: [u8; 32] },
    /// `apps.open`: the person opened an app of that list on `arc`.
    Open { arc: [u8; 32], id: String },
    /// The user's device list changed.
    Devices,
    /// The phone's connection closed.
    Gone { phone: String },
    /// A tap on the app's screen, or the orange key on its first button that
    /// runs an action, did this.
    Press {
        arc: [u8; 32],
        press: Press,
        at: Instant,
    },
    /// The orange key where no button runs an action.
    Key { arc: [u8; 32] },
    /// The blue key (`display.close`): back.
    Back { arc: [u8; 32] },
    /// Something else took the screen (the agent's `show`), or the ARC can't
    /// have it.
    Displaced,
    /// Email has another screen ([`crate::mail`]).
    Mail,
}

/// What the thread tells the hub.
#[derive(Debug, Clone, PartialEq)]
pub enum Told {
    /// `apps.info` for these phones.
    Info { to: Vec<String>, event: Event },
    /// `apps.on`: the whole list of `arc`.
    Names { arc: [u8; 32], apps: Vec<AppName> },
    /// The app's whole screen as A2UI messages; `fresh` = show it as a new
    /// surface even when only its data changed (the ARC left it).
    Screen {
        arc: [u8; 32],
        messages: Vec<Value>,
        fresh: bool,
        /// The functions whose every press counts.
        repeat: Vec<String>,
        /// For this ARC alone, sealed, and kept nowhere.
        private: bool,
    },
    /// The app left the ARC: clear its screen.
    Off { arc: [u8; 32] },
}

/// Answers the phones' `apps.*` and runs the shown app. `tell` reaches the
/// hub; `store` keeps the ARCs' lists, `trust` knows the user's ARCs, `fetch`
/// takes over a phone's device list.
pub fn watch(machine_dir: PathBuf, store: Store, trust: Arc<dyn Trust>, fetch: impl Fn(&str) + Send + 'static, tell: impl Fn(Told) + Send + 'static) -> flume::Sender<Ask> {
    let (tx, rx) = flume::unbounded::<Ask>();
    #[cfg(unix)]
    let own = tx.downgrade();
    let run = move || {
        let desk = || DeskIo::new(LocalDesk { machine_dir: machine_dir.clone() });
        let (io, side) = (desk(), desk());
        let (work, jobs) = flume::unbounded::<(u64, Job)>();
        let (ended, done) = flume::unbounded::<(u64, Done)>();
        let sender = move || {
            while let Ok((app, job)) = jobs.recv() {
                if ended.send((app, job.go(&side))).is_err() {
                    return;
                }
            }
        };
        if let Err(e) = std::thread::Builder::new().name("arc-apps-save".into()).spawn(sender) {
            return log::error!("arc: the apps' save thread: {e}");
        }
        let mut host = Host::new(
            machine_dir,
            app_host::save::apps_dir(),
            Box::new(io),
            Box::new(LocalClock),
            Box::new(tell),
        )
        .with_lists(Lists::load(store), trust)
        .with_fetch(Box::new(fetch));
        #[cfg(unix)]
        {
            host.mail = crate::mail::door().map(|door| {
                // Weak: this thread ends when the hub is gone.
                let wake = move || drop(own.upgrade().map(|tx| tx.send(Ask::Mail)));
                (door, Arc::new(wake) as Arc<dyn Fn() + Send + Sync>)
            });
        }
        host.worker = Some(work);
        enum Came {
            Ask(Result<Ask, flume::RecvError>),
            Done(Result<(u64, Done), flume::RecvError>),
        }
        loop {
            let came = flume::Selector::new().recv(&rx, Came::Ask).recv(&done, Came::Done).wait_timeout(host.pause());
            match came {
                Ok(Came::Ask(Ok(ask))) => host.on(ask),
                Ok(Came::Done(Ok((app, done)))) => host.finished(app, done),
                Ok(_) => return,
                Err(_) => host.tick(),
            }
        }
    };
    if let Err(e) = std::thread::Builder::new()
        .name("arc-apps".into())
        .spawn(run)
    {
        log::error!("arc: the apps thread: {e}");
    }
    tx
}

/// An app the phone can show.
struct Listed {
    app: AppRef,
    about: Option<String>,
    drawn: Drawn,
}

/// What draws it on the ARC.
#[derive(Clone)]
enum Drawn {
    /// Its own `arc` screen; the package when it is an app of this computer.
    Slot(Option<Value>),
    Face(Face),
    /// Email, by arcOS' shell.
    #[cfg(unix)]
    Mail,
}

impl Drawn {
    /// It is an app of this computer, and needs no sign-in.
    fn here(&self) -> bool {
        match self {
            Drawn::Slot(envelope) => envelope.is_some(),
            Drawn::Face(_) => false,
            #[cfg(unix)]
            Drawn::Mail => true,
        }
    }

    /// Only the ARC whose list has it gets its screen.
    fn private(&self) -> bool {
        match self {
            Drawn::Slot(_) | Drawn::Face(_) => false,
            #[cfg(unix)]
            Drawn::Mail => true,
        }
    }
}

/// The apps thread's state.
pub struct Host {
    machine_dir: PathBuf,
    /// Where the apps of this computer are.
    apps_dir: Option<PathBuf>,
    /// Where Email's screen comes from, and what says that it has another.
    #[cfg(unix)]
    mail: Option<(crate::mail::Door, Arc<dyn Fn() + Send + Sync>)>,
    /// The ARCs whose app is private.
    private: BTreeSet<[u8; 32]>,
    /// The ARCs that got a private screen, until its app is off their list.
    had_private: BTreeSet<[u8; 32]>,
    /// The ARC left the page before, and the next one isn't there yet.
    late: BTreeSet<[u8; 32]>,
    io: Box<dyn AppsIo>,
    clock: Box<dyn Clock>,
    tell: Box<dyn Fn(Told) + Send>,
    phones: Vec<(String, Instant)>,
    listed: Vec<Listed>,
    /// Whose apps `listed` has, and when they were read; `None` = not yet, or
    /// Exponential couldn't be asked for this account.
    listed_for: Option<String>,
    listed_at: Option<Instant>,
    signed_in: bool,
    /// The apps in each ARC's own list, and who knows the user's ARCs.
    lists: Lists,
    trust: Option<Arc<dyn Trust>>,
    /// Takes over a phone's device list ([`crate::net::Net::fetch_list`]).
    fetch: Option<Box<dyn Fn(&str) + Send>>,
    /// What each ARC that was here got last; `None` = nothing yet.
    names: HashMap<[u8; 32], Option<Vec<AppName>>>,
    retry: Option<Instant>,
    /// The app on each ARC (one app per ARC; the ARCs share one screen
    /// today, so one app at a time).
    showing: HashMap<[u8; 32], Box<dyn Shown>>,
    /// The number of each shown app, for what its jobs bring.
    numbers: HashMap<[u8; 32], u64>,
    /// Apps that left the ARC before their presses were saved.
    leaving: Vec<(u64, Box<dyn Shown>)>,
    last: u64,
    /// Does the jobs; `None` = they are done at once (tests).
    worker: Option<flume::Sender<(u64, Job)>>,
    /// When the shown app's rows are read again.
    again: Instant,
    /// When the last app's work ended: a save pressed before it is not
    /// another save.
    done: Instant,
}

/// [`Io`] plus who is signed in.
pub trait AppsIo: Io {
    /// The signed-in person's user id; `None` = nobody is.
    fn me(&self) -> Option<String>;
    fn signed_in(&self) -> bool;
}

impl Host {
    pub fn new(
        machine_dir: PathBuf,
        apps_dir: Option<PathBuf>,
        io: Box<dyn AppsIo>,
        clock: Box<dyn Clock>,
        tell: Box<dyn Fn(Told) + Send>,
    ) -> Host {
        Host {
            machine_dir,
            apps_dir,
            #[cfg(unix)]
            mail: None,
            private: BTreeSet::new(),
            had_private: BTreeSet::new(),
            late: BTreeSet::new(),
            io,
            clock,
            tell,
            phones: Vec::new(),
            listed: Vec::new(),
            listed_for: None,
            listed_at: None,
            signed_in: false,
            lists: Lists::default(),
            trust: None,
            fetch: None,
            names: HashMap::new(),
            retry: None,
            showing: HashMap::new(),
            numbers: HashMap::new(),
            leaving: Vec::new(),
            last: 0,
            worker: None,
            again: Instant::now() + AGAIN,
            done: Instant::now(),
        }
    }

    pub fn with_lists(mut self, lists: Lists, trust: Arc<dyn Trust>) -> Host {
        (self.lists, self.trust) = (lists, Some(trust));
        self.forget_removed();
        self
    }

    pub fn with_fetch(mut self, fetch: Box<dyn Fn(&str) + Send>) -> Host {
        self.fetch = Some(fetch);
        self
    }

    fn standing(&self, arc: &[u8; 32]) -> ArcStanding {
        self.trust.as_ref().map_or(ArcStanding::Unknown, |t| t.arc(arc))
    }

    /// A removed ARC's choice goes; whether there was one.
    fn forget_removed(&mut self) -> bool {
        let Some(trust) = self.trust.clone() else { return false };
        self.lists.forget(|arc| trust.arc(arc) == ArcStanding::Removed)
    }

    /// Reads the list again that couldn't be read.
    fn relist(&mut self) {
        self.list();
        if self.listed_at.is_some() {
            self.info(None);
        }
    }

    pub fn on(&mut self, ask: Ask) {
        self.take(ask);
        self.work();
    }

    /// How long nothing is to be done.
    fn pause(&self) -> Duration {
        let again = (!self.showing.is_empty()).then_some(self.again);
        let next = again.into_iter().chain(self.retry).min();
        next.map_or(Duration::from_secs(3600), |at| at.saturating_duration_since(Instant::now()))
    }

    /// The pause is over.
    fn tick(&mut self) {
        if self.retry.is_some_and(|at| at <= Instant::now()) {
            self.relist();
        }
        self.work();
    }

    /// Starts what the apps need done.
    fn work(&mut self) {
        let due = !self.showing.is_empty() && Instant::now() >= self.again;
        let shown = self.showing.iter_mut().filter_map(|(arc, r)| Some((*self.numbers.get(arc)?, r.job(due)?)));
        let left = self.leaving.iter_mut().filter_map(|(app, r)| Some((*app, r.job(false)?)));
        let jobs: Vec<(u64, Job)> = left.chain(shown).collect();
        if due {
            // An app that is busy or has something unsaved is asked again soon.
            let reads = jobs.iter().any(|(_, job)| job.reads()) || self.private.len() == self.showing.len();
            self.again = Instant::now() + if reads { AGAIN } else { Duration::from_secs(1) };
        }
        for (app, job) in jobs {
            match &self.worker {
                Some(worker) => {
                    let _ = worker.send((app, job));
                }
                None => {
                    let done = job.go(self.io.as_ref());
                    self.finished(app, done);
                }
            }
        }
    }

    /// What came of a job of `app`.
    fn finished(&mut self, app: u64, done: Done) {
        if let Some(arc) = self.numbers.iter().find(|(_, n)| **n == app).map(|(arc, _)| *arc) {
            if let Some(r) = self.showing.get_mut(&arc) {
                r.finished(self.clock.as_ref(), done);
                self.send(arc, false);
            }
        } else if let Some((_, r)) = self.leaving.iter_mut().find(|(n, _)| *n == app) {
            r.finished(self.clock.as_ref(), done);
        }
        let left = !self.leaving.is_empty();
        self.leaving.retain(|(_, r)| {
            if r.waits() {
                log::warn!("arc: an app left the ARC and {} press(es) of it didn't land", r.unfinished());
            }
            !r.waits() && r.unfinished() > 0
        });
        if left && self.leaving.is_empty() {
            // Shown again meanwhile: its number is an old one.
            self.again = Instant::now();
        }
        self.work();
    }

    /// Takes the app off `arc`; presses on their way are still saved.
    fn leave(&mut self, arc: &[u8; 32]) -> bool {
        let Some(r) = self.showing.remove(arc) else { return false };
        self.private.remove(arc);
        self.late.remove(arc);
        if let Some(number) = self.numbers.remove(arc).filter(|_| r.unfinished() > 0 && !r.waits()) {
            self.leaving.push((number, r));
        }
        true
    }

    fn leave_all(&mut self) {
        let arcs: Vec<[u8; 32]> = self.showing.keys().copied().collect();
        arcs.iter().for_each(|arc| {
            self.leave(arc);
        });
    }

    fn take(&mut self, ask: Ask) {
        match ask {
            Ask::Choose { phone, arc, ids } => {
                self.interested(&phone);
                if let (ArcStanding::Unknown, Some(fetch)) = (self.standing(&arc), &self.fetch) {
                    // An ARC paired after this phone connected: only the
                    // phone knows of it yet.
                    fetch(&phone);
                }
                if self.standing(&arc) == ArcStanding::Mine {
                    if self.io.me() != self.listed_for {
                        self.list();
                    }
                    self.lists.choose(&arc, ids);
                    self.names_changed();
                } else {
                    log::info!("arc: apps.choose for an ARC that isn't one of the user's");
                }
                self.info(None);
            }
            Ask::Here { arc } => {
                self.names.insert(arc, None);
                if self.io.me() != self.listed_for {
                    // Never the names of another account's apps.
                    return self.list();
                }
                self.names_changed();
                // Nobody waits for a list while an app is open.
                let old = self.listed_at.is_none_or(|at| at.elapsed() >= RELIST);
                if old && self.showing.is_empty() && !self.lists.of(&arc).is_empty() {
                    self.list();
                }
            }
            Ask::Open { arc, id } => {
                if self.io.me() != self.listed_for || self.listed_at.is_none_or(|at| at.elapsed() >= FRESH) {
                    self.list();
                }
                if self.lists.of(&arc).contains(&id) && self.show(&id, arc) {
                    self.info(None);
                } else {
                    log::info!("arc: the ARC {} opened an app it can't", &hex(&arc)[..8]);
                    self.names.insert(arc, None);
                    self.names_changed();
                }
            }
            Ask::Devices => {
                if self.forget_removed() {
                    self.names_changed();
                    self.info(None);
                }
            }
            Ask::Gone { phone } => self.phones.retain(|(p, _)| *p != phone),
            Ask::Get { phone } => {
                self.list();
                self.interested(&phone);
                self.info(Some(&phone));
            }
            Ask::Show { phone, id, arc } => {
                self.interested(&phone);
                if !self.listed.iter().any(|l| l.app.id == id) {
                    self.list();
                }
                self.show(&id, arc);
                self.info(None);
            }
            Ask::Hide { phone, id, arc } => {
                self.interested(&phone);
                if self.showing.get(&arc).is_some_and(|r| r.app().id == id) {
                    self.off(arc);
                }
                self.info(None);
            }
            Ask::Press { arc, press, at } => {
                let Some(r) = self.showing.get_mut(&arc) else {
                    return;
                };
                if matches!(press, Press::Call { .. }) && !r.counts(&press) && at < self.done {
                    return;
                }
                // Together with what apps that left still have to save.
                let waiting = r.unfinished() + self.leaving.iter().map(|(_, r)| r.unfinished()).sum::<usize>();
                if r.counts(&press) && waiting >= MAX_WAITING {
                    return log::warn!("arc: {waiting} presses wait, another one isn't taken");
                }
                let todo = r.press(self.clock.as_ref(), press);
                self.run(arc, todo, false);
            }
            Ask::Key { arc } => {
                let Some(r) = self.showing.get_mut(&arc) else {
                    return;
                };
                let todo = r.key();
                self.run(arc, todo, false);
            }
            Ask::Back { arc } => {
                let Some(r) = self.showing.get_mut(&arc) else {
                    return;
                };
                match r.back() {
                    Some(Do::Close) => {
                        self.off(arc);
                        self.info(None);
                    }
                    // "Änderungen verwerfen?" on a screen the ARC has left.
                    todo => self.run(arc, todo, true),
                }
            }
            Ask::Mail => {
                let arcs: Vec<[u8; 32]> = self.private.iter().copied().collect();
                arcs.into_iter().for_each(|arc| self.send(arc, false));
            }
            Ask::Displaced => {
                if !self.showing.is_empty() {
                    self.leave_all();
                    self.info(None);
                }
            }
        }
    }

    fn interested(&mut self, phone: &str) {
        self.phones
            .retain(|(p, since)| p != phone && since.elapsed() < INTEREST);
        self.phones.push((phone.to_string(), Instant::now()));
    }

    /// Lists the apps the ARC can show: the person's in Exponential, and the
    /// ones of this computer (they need no connection).
    fn list(&mut self) {
        self.signed_in = self.io.signed_in();
        let me = self.io.me();
        if let Some(me) = &me {
            self.lists.claim(me);
        }
        let mut listed = Vec::new();
        if me != self.listed_for {
            // Another account's apps are no answer for this one.
            self.listed.clear();
            self.listed_at = None;
        }
        self.listed_for = me;
        self.retry = None;
        if !self.signed_in {
            self.listed_at = Some(Instant::now());
        } else {
            match self.published() {
                Ok(apps) => {
                    listed = apps;
                    self.listed_at = Some(Instant::now());
                }
                Err(e) => {
                    log::info!("arc: listing the apps failed: {}", what(&e));
                    // The person's from the last list stay.
                    listed = std::mem::take(&mut self.listed);
                    listed.retain(|l| !l.drawn.here());
                    if self.listed_at.is_none() && self.names.keys().any(|arc| !self.lists.of(arc).is_empty()) {
                        self.retry = Some(Instant::now() + RETRY);
                    }
                }
            }
        }
        #[cfg(unix)]
        if let (Some(dir), Some((door, _))) = (&self.apps_dir, &self.mail) {
            listed.extend(email(dir, door.key.as_deref()));
        }
        listed.extend(self.apps_dir.iter().flat_map(|dir| on_this_computer(dir)));
        listed.truncate(MAX_APPS);
        self.listed = listed;
        self.names_changed();
    }

    /// The list of every ARC that was here goes out where it isn't what the
    /// ARC has. The person's order; an app that isn't listed now is left out.
    fn names_changed(&mut self) {
        // Taken off an ARC's list, or not on this computer any more: its
        // screen ends with it. Said also when the app isn't on any more: then
        // the hub decides whether something is left.
        let gone = |arc: &[u8; 32]| !self.listed.iter().any(|l| l.drawn.private() && self.lists.of(arc).contains(&l.app.id));
        let gone: Vec<[u8; 32]> = self.had_private.iter().copied().filter(gone).collect();
        for arc in gone {
            self.had_private.remove(&arc);
            if self.private.contains(&arc) {
                self.off(arc);
            } else if !self.showing.contains_key(&arc) {
                (self.tell)(Told::Off { arc });
            }
        }
        for (arc, had) in &mut self.names {
            let ids = self.lists.of(arc);
            if self.listed_at.is_none() && !ids.is_empty() {
                // Not known yet: what the ARC has may well be right.
                continue;
            }
            let listed = |id: &String| self.listed.iter().find(|l| l.app.id == *id && id.len() <= MAX_APP_ID);
            let apps: Vec<AppName> = ids.iter().filter_map(listed).map(|l| AppName { id: l.app.id.clone(), name: short(&l.app.name) }).collect();
            if had.as_ref() != Some(&apps) {
                *had = Some(apps.clone());
                (self.tell)(Told::Names { arc: *arc, apps });
            }
        }
    }

    fn published(&self) -> Result<Vec<Listed>, IoError> {
        let mut faces = Face::all_in(&self.machine_dir.join(FACES));
        let mut out = Vec::new();
        for app in self.io.apps()? {
            let listed = if let Some(face) = faces.remove(&app.package) {
                Listed { app, about: face.about.clone(), drawn: Drawn::Face(face) }
            } else {
                match self.io.envelope(&app) {
                    Ok(envelope) if draws(&envelope) => Listed { app, about: about(&envelope), drawn: Drawn::Slot(None) },
                    Ok(_) | Err(IoError::Refused(_)) => continue,
                    Err(e) => return Err(e),
                }
            };
            out.push(listed);
        }
        Ok(out)
    }

    fn info(&mut self, asker: Option<&str>) {
        self.phones.retain(|(_, since)| since.elapsed() < INTEREST);
        let to: BTreeSet<String> = self
            .phones
            .iter()
            .map(|(p, _)| p.clone())
            .chain(asker.map(str::to_string))
            .collect();
        if to.is_empty() {
            return;
        }
        let apps = self
            .listed
            .iter()
            .map(|l| {
                let arc = self
                    .showing
                    .iter()
                    .find(|(_, r)| r.app().id == l.app.id)
                    .map(|(arc, _)| *arc);
                AppItem {
                    id: l.app.id.clone(),
                    name: l.app.name.clone(),
                    about: l.about.clone(),
                    team: l.app.team.clone(),
                    state: if arc.is_some() {
                        "showing"
                    } else {
                        "available"
                    }
                    .into(),
                    arc,
                    on: Some(self.lists.with(&l.app.id)),
                }
            })
            .collect();
        let event = Event::AppsInfo {
            // The phone shows a list only then, and this computer's own apps
            // need no sign-in.
            signed_in: self.signed_in || !self.listed.is_empty(),
            apps,
        };
        (self.tell)(Told::Info {
            to: to.into_iter().collect(),
            event,
        });
    }

    /// Whether it shows now.
    fn show(&mut self, id: &str, arc: [u8; 32]) -> bool {
        let Some(listed) = self.listed.iter().find(|l| l.app.id == id) else {
            log::info!("arc: apps.show for an app that isn't listed here");
            return false;
        };
        if listed.drawn.private() && !self.lists.of(&arc).contains(&listed.app.id) {
            log::info!("arc: apps.show for an app that isn't in this ARC's list");
            return false;
        }
        let me = self.io.me();
        if me.is_none() && !listed.drawn.here() {
            return false;
        }
        let me = me.unwrap_or_default();
        let (app, drawn) = (listed.app.clone(), listed.drawn.clone());
        let private = drawn.private();
        // The ARCs share one screen: the app replaces whatever showed.
        self.leave_all();
        log::info!("arc: an app shows on the ARC {}", &hex(&arc)[..8]);
        let (shown, todo): (Box<dyn Shown>, Do) = match drawn {
            Drawn::Face(face) => {
                let (running, todo) = Running::new(app, face, &me, "app", DEVICE);
                (Box::new(running), todo)
            }
            Drawn::Slot(envelope) => {
                let (slot, todo) = SlotApp::new(app, envelope, &me, DEVICE);
                (Box::new(slot), todo)
            }
            #[cfg(unix)]
            Drawn::Mail => {
                let Some((door, wake)) = self.mail.clone() else { return false };
                let (mail, todo) = crate::mail::Mail::new(app, door, wake);
                (Box::new(mail), todo)
            }
        };
        self.showing.insert(arc, shown);
        if private {
            self.private.insert(arc);
            self.had_private.insert(arc);
        }
        self.last += 1;
        self.numbers.insert(arc, self.last);
        self.again = Instant::now() + AGAIN;
        self.run(arc, Some(todo), true);
        true
    }

    /// Sends the screen, then does `todo` and what follows, sending the
    /// screen after each step ("Wird gespeichert…" before the save).
    fn run(&mut self, arc: [u8; 32], mut todo: Option<Do>, fresh: bool) {
        self.send(arc, fresh);
        while let Some(t) = todo {
            if t == Do::Close {
                return self.off(arc);
            }
            let Some(r) = self.showing.get_mut(&arc) else {
                return;
            };
            todo = r.perform(self.io.as_ref(), self.clock.as_ref(), t);
            self.done = Instant::now();
            self.send(arc, false);
        }
    }

    fn send(&mut self, arc: [u8; 32], fresh: bool) {
        let Some(r) = self.showing.get_mut(&arc) else {
            return;
        };
        // Always the whole screen: the hub sends only what changed.
        let (messages, repeat) = (r.messages(), r.repeats());
        if messages.is_empty() {
            if fresh {
                self.late.insert(arc);
            }
            return;
        }
        let fresh = self.late.remove(&arc) || fresh;
        (self.tell)(Told::Screen {
            arc,
            messages,
            fresh,
            repeat,
            private: self.private.contains(&arc),
        });
    }

    fn off(&mut self, arc: [u8; 32]) {
        if self.leave(&arc) {
            (self.tell)(Told::Off { arc });
        }
    }

    /// The phase of the app on `arc` (tests).
    pub fn phase(&self, arc: &[u8; 32]) -> Option<Phase> {
        self.showing.get(arc).map(|r| r.phase())
    }
}

/// A name the ARC's list takes.
fn short(name: &str) -> String {
    if name.len() <= MAX_APP_NAME {
        return name.into();
    }
    let end = (0..=MAX_APP_NAME - '…'.len_utf8()).rev().find(|i| name.is_char_boundary(*i)).unwrap_or(0);
    format!("{}…", name[..end].trim_end())
}

/// Whether `envelope` brings a screen the ARC draws.
fn draws(envelope: &Value) -> bool {
    let Some(messages) = slot::preview(envelope) else {
        return false;
    };
    let checked = arc_core::a2ui::surface_from_messages(&messages).and_then(|s| s.ok_or_else(|| "nothing to draw".to_string())?.check());
    if let Err(why) = &checked {
        log::info!("arc: an app's screen for the ARC doesn't draw: {why}");
    }
    checked.is_ok()
}

/// One line of the app's description, for the phone's list.
fn about(envelope: &Value) -> Option<String> {
    let text = envelope["description"].as_str()?.trim();
    let line = text.split_inclusive(['.', ':', ';', '\n']).next()?.trim_end_matches([':', ';', '\n']);
    (!line.is_empty()).then(|| line.chars().take(MAX_ABOUT).collect())
}

/// Email, if the store installed it in `dir`: only that one has the mail
/// (arcOS' shell checks the same).
#[cfg(unix)]
fn email(dir: &Path, key: Option<&str>) -> Option<Listed> {
    use crate::mail::{ABOUT, EMAIL};
    let path = dir.join(format!("{EMAIL}.app.json"));
    let bytes = std::fs::read(&path).ok()?;
    let envelope: Value = serde_json::from_slice(&bytes).ok()?;
    let mail = envelope["body"]["ports"].as_object()?.values().any(|p| p["kind"] == "mail");
    if envelope["id"] != EMAIL || !mail || !app_host::store::is_from_store(&path, &bytes, key) {
        return None;
    }
    let app = AppRef {
        package: EMAIL.into(),
        slug: EMAIL.into(),
        id: EMAIL.into(),
        team_id: String::new(),
        team: "This computer".into(),
        name: envelope["name"].as_str()?.into(),
        version: None,
    };
    Some(Listed { app, about: Some(ABOUT.into()), drawn: Drawn::Mail })
}

/// The apps in `dir` with a screen for the ARC. One that keeps records keeps
/// them in the desktop's own store, which isn't read here.
fn on_this_computer(dir: &Path) -> Vec<Listed> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    let read = |path: &PathBuf| {
        let envelope: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let empty = |key: &str| envelope["body"][key].as_object().is_none_or(|o| o.is_empty());
        if !empty("records") || !empty("actions") || !draws(&envelope) {
            return None;
        }
        let id = envelope["id"].as_str()?.to_string();
        let app = AppRef {
            package: id.clone(),
            slug: id.clone(),
            id,
            team_id: String::new(),
            team: "This computer".into(),
            name: envelope["name"].as_str()?.into(),
            version: None,
        };
        Some(Listed { app, about: about(&envelope), drawn: Drawn::Slot(Some(envelope)) })
    };
    files.iter().filter_map(read).collect()
}

fn what(e: &IoError) -> &'static str {
    match e {
        IoError::Unreachable(_) => "unreachable",
        IoError::Refused(_) => "refused",
        IoError::Unclear(_) => "unclear",
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Exponential through this computer's sign-in: reads through its key
/// holder's tools (as the Assistant does, #ARC-63), the save as one
/// `apps.records.batch` with its write id.
pub struct DeskIo {
    desk: LocalDesk,
    /// Published packages by app id and version.
    envelopes: Mutex<BTreeMap<(String, i64), Value>>,
}

/// A read that didn't work, or may have: read again later.
fn unsent(e: CallError) -> IoError {
    match e {
        CallError::NotSent { error, .. } | CallError::Unclear(error) => IoError::Unreachable(error),
    }
}

impl DeskIo {
    pub fn new(desk: LocalDesk) -> DeskIo {
        DeskIo {
            desk,
            envelopes: Mutex::default(),
        }
    }

    fn call(&self, tool: &str, args: Value) -> Result<Value, IoError> {
        self.desk.call(tool, &args).map_err(unsent)
    }

    fn published(
        &self,
        team_id: &str,
        slug: &str,
        id: &str,
        version: i64,
    ) -> Result<Value, IoError> {
        let key = (id.to_string(), version);
        if let Some(e) = self.envelopes.lock().unwrap().get(&key) {
            return Ok(e.clone());
        }
        let got = self.call(
            "exponential_apps",
            json!({ "op": "get", "slug": slug, "teamId": team_id, "version": version }),
        )?;
        let envelope = got["package"].clone();
        if !envelope.is_object() {
            return Err(IoError::Refused("no package".into()));
        }
        self.envelopes.lock().unwrap().insert(key, envelope.clone());
        Ok(envelope)
    }
}

fn list_of(v: &Value, key: &str) -> Vec<Value> {
    v.as_array()
        .or_else(|| v[key].as_array())
        .cloned()
        .unwrap_or_default()
}

impl Io for DeskIo {
    fn apps(&self) -> Result<Vec<AppRef>, IoError> {
        let teams = list_of(
            &self.call("exponential_teams", json!({ "op": "list" }))?,
            "teams",
        );
        let mut out = Vec::new();
        for team in &teams {
            let (Some(team_id), Some(team_name)) = (team["id"].as_str(), team["name"].as_str())
            else {
                continue;
            };
            let apps = list_of(
                &self.call(
                    "exponential_apps",
                    json!({ "op": "list", "teamId": team_id, "limit": PAGE }),
                )?,
                "apps",
            );
            for app in &apps {
                let (Some(id), Some(slug), Some(version)) = (
                    app["id"].as_str(),
                    app["slug"].as_str(),
                    app["publishedVersion"].as_i64(),
                ) else {
                    continue;
                };
                if version < 1 {
                    continue;
                }
                // The package id is what a face names.
                let package = match self.published(team_id, slug, id, version) {
                    Ok(envelope) => envelope["id"].as_str().unwrap_or_default().to_string(),
                    Err(IoError::Refused(_)) => continue,
                    Err(e) => return Err(e),
                };
                out.push(AppRef {
                    id: id.into(),
                    package,
                    slug: slug.into(),
                    team_id: team_id.into(),
                    team: team_name.into(),
                    name: app["name"].as_str().unwrap_or(slug).into(),
                    version: Some(version.to_string()),
                });
            }
        }
        Ok(out)
    }

    fn envelope(&self, app: &AppRef) -> Result<Value, IoError> {
        let version = app
            .version
            .as_deref()
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| IoError::Refused("not published".into()))?;
        self.published(&app.team_id, &app.slug, &app.id, version)
    }

    fn rows(&self, app: &AppRef, me: &str, kinds: &[String]) -> Result<Vec<Value>, IoError> {
        let mut rows = Vec::new();
        for kind in kinds {
            let mut offset = 0;
            loop {
                let args = json!({ "op": "records_list", "slug": app.slug, "teamId": app.team_id, "kind": kind, "limit": PAGE, "offset": offset });
                let mut page = list_of(&self.desk.call_as(me, "exponential_apps", &args).map_err(unsent)?, "records");
                // The server may store the kind under an older spelling.
                page.iter_mut().for_each(|r| r["kind"] = json!(kind));
                let n = page.len();
                rows.extend(page);
                offset += n;
                if n < PAGE || offset >= MAX_ROWS {
                    break;
                }
            }
        }
        Ok(rows)
    }

    fn commit(&self, app: &AppRef, me: &str, writes: &[Value], write_id: &str) -> Result<(), IoError> {
        let (signed_in, trpc) = self.desk.trpc().map_err(|e| match e {
            CallError::NotSent { error, .. } | CallError::Unclear(error) => {
                IoError::Unreachable(error)
            }
        })?;
        if signed_in != me {
            return Err(IoError::Refused("another account is signed in".into()));
        }
        match api::apps::records_batch(&trpc, &app.id, writes, Some(write_id), None) {
            Ok(_) => Ok(()),
            Err(api::ApiError::Transport {
                message,
                offline: true,
            }) => Err(IoError::Unreachable(message)),
            Err(api::ApiError::Http { status, message }) if status < 500 => {
                Err(IoError::Refused(message))
            }
            Err(api::ApiError::Unauthorized) | Err(api::ApiError::UpgradeRequired) => {
                Err(IoError::Refused("sign-in".into()))
            }
            Err(e) => Err(IoError::Unclear(e.to_string())),
        }
    }
}

impl AppsIo for DeskIo {
    fn me(&self) -> Option<String> {
        self.desk.trpc().ok().map(|(me, _)| me)
    }

    fn signed_in(&self) -> bool {
        exponential::standing(&self.desk.machine_dir) != Standing::SignedOut
    }
}

/// The faces' folder of a data folder.
pub fn faces_dir(machine_dir: &Path) -> PathBuf {
    machine_dir.join(FACES)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The time-tracker sample with its seed, as Exponential.
    struct Fake {
        commits: Arc<Mutex<Vec<String>>>,
    }

    fn repo() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..")
    }

    fn sample(file: &str) -> Value {
        let text = std::fs::read_to_string(repo().join("samples/apps/v7/time-tracker").join(file))
            .unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn app() -> AppRef {
        AppRef {
            id: "00000000-0000-4000-8000-000000000001".into(),
            package: "exponential-time-tracker".into(),
            slug: "time-tracker".into(),
            team_id: "team".into(),
            team: "Exponential".into(),
            name: "Time tracker".into(),
            version: Some("1".into()),
        }
    }

    impl Io for Fake {
        fn apps(&self) -> Result<Vec<AppRef>, IoError> {
            let other = AppRef {
                id: "other".into(),
                package: "no-face".into(),
                ..app()
            };
            Ok(vec![app(), other])
        }
        fn envelope(&self, _: &AppRef) -> Result<Value, IoError> {
            Ok(sample("package.json"))
        }
        fn rows(&self, _: &AppRef, _: &str, _: &[String]) -> Result<Vec<Value>, IoError> {
            let seed = sample("seed.json");
            Ok(seed
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
                .map(
                    |(i, r)| json!({ "id": format!("r{i}"), "kind": r["kind"], "data": r["data"] }),
                )
                .collect())
        }
        fn commit(&self, _: &AppRef, _: &str, _: &[Value], write_id: &str) -> Result<(), IoError> {
            self.commits.lock().unwrap().push(write_id.into());
            Ok(())
        }
    }

    impl AppsIo for Fake {
        fn me(&self) -> Option<String> {
            Some("me".into())
        }
        fn signed_in(&self) -> bool {
            true
        }
    }

    struct Fixed;

    impl Clock for Fixed {
        fn now_ms(&self) -> i64 {
            1_793_800_000_000
        }
        fn today(&self) -> String {
            "2026-11-04".into()
        }
    }

    #[test]
    fn a_phone_lists_shows_and_saves_an_app_with_a_face() {
        let dir = std::env::temp_dir().join(format!("arc-apps-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(FACES)).unwrap();
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../app-host/faces/time-tracker.json"),
            dir.join(FACES).join("time-tracker.json"),
        )
        .unwrap();
        let told = Arc::new(Mutex::new(Vec::<Told>::new()));
        let commits = Arc::new(Mutex::new(Vec::new()));
        let sink = told.clone();
        let mut host = Host::new(
            dir.clone(),
            None,
            Box::new(Fake {
                commits: commits.clone(),
            }),
            Box::new(Fixed),
            Box::new(move |t| sink.lock().unwrap().push(t)),
        );
        let take = || std::mem::take(&mut *told.lock().unwrap());
        let arc = [7u8; 32];

        host.on(Ask::Get { phone: "p".into() });
        let [Told::Info {
            to,
            event:
                Event::AppsInfo {
                    signed_in: true,
                    apps,
                },
        }] = &take()[..]
        else {
            panic!()
        };
        assert_eq!(to, &["p".to_string()]);
        assert_eq!(apps.len(), 1, "only the app with a face");
        assert_eq!((apps[0].state.as_str(), apps[0].arc), ("available", None));

        host.on(Ask::Show {
            phone: "p".into(),
            id: app().id,
            arc,
        });
        let told_now = take();
        let screens: Vec<_> = told_now
            .iter()
            .filter_map(|t| match t {
                Told::Screen {
                    messages, fresh, ..
                } => Some((messages, *fresh)),
                _ => None,
            })
            .collect();
        assert!(screens[0].1, "a new app is a new surface");
        for (messages, _) in &screens {
            arc_core::a2ui::surface_from_messages(messages)
                .unwrap()
                .unwrap();
        }
        assert_eq!(host.phase(&arc), Some(Phase::Ready));
        let Some(Told::Info {
            event: Event::AppsInfo { apps, .. },
            ..
        }) = told_now.last()
        else {
            panic!()
        };
        assert_eq!(
            (apps[0].state.as_str(), apps[0].arc),
            ("showing", Some(arc))
        );

        host.on(Ask::Press {
            arc,
            press: Press::Event("plus".into()),
            at: Instant::now(),
        });
        host.on(Ask::Key { arc });
        assert_eq!(commits.lock().unwrap().len(), 1, "the orange key saved");
        assert_eq!(host.phase(&arc), Some(Phase::Saved));
        take();

        host.on(Ask::Back { arc });
        assert!(
            matches!(&take()[..], [Told::Off { .. }, Told::Info { .. }]),
            "back with nothing unsaved leaves"
        );
        assert_eq!(host.phase(&arc), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #AOS-5: a screen saved on this computer is listed and shown without a
    /// sign-in; one that keeps records isn't, nor is one for no ARC.
    #[test]
    fn a_saved_screen_is_listed_and_shown() {
        struct Out;
        impl Io for Out {
            fn apps(&self) -> Result<Vec<AppRef>, IoError> {
                panic!("nobody is signed in")
            }
            fn envelope(&self, _: &AppRef) -> Result<Value, IoError> {
                panic!()
            }
            fn rows(&self, _: &AppRef, _: &str, _: &[String]) -> Result<Vec<Value>, IoError> {
                panic!()
            }
            fn commit(&self, _: &AppRef, _: &str, _: &[Value], _: &str) -> Result<(), IoError> {
                panic!()
            }
        }
        impl AppsIo for Out {
            fn me(&self) -> Option<String> {
                None
            }
            fn signed_in(&self) -> bool {
                false
            }
        }
        let dir = std::env::temp_dir().join(format!("arc-saved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let save = |name: &str, on_arc: bool| {
            let args = json!({ "name": name, "description": "Rain or sun. And more.", "components": [
                { "id": "root", "component": "Stack", "align": "center", "children": ["temp", "clear"] },
                { "id": "temp", "component": "Heading", "text": { "@path": "/temp" } },
                { "id": "clear", "component": "Button", "label": "Clear", "on": { "press": { "functionCall": { "@call": "set", "args": { "path": "/temp", "value": "" } } } } }
            ], "data": { "temp": "21°" } });
            app_host::save::save(&dir, &args, |_, _| on_arc).unwrap();
        };
        save("Weather", true);
        save("Wide", false);
        let weather = std::fs::read_to_string(dir.join("saved-weather.app.json")).unwrap();
        let mut keeps: Value = serde_json::from_str(&weather).unwrap();
        keeps["id"] = json!("keeps-records");
        keeps["body"]["records"] = json!({ "Entry": { "fields": { "name": { "type": "Text" } } } });
        std::fs::write(dir.join("keeps.json"), keeps.to_string()).unwrap();

        let told = Arc::new(Mutex::new(Vec::<Told>::new()));
        let sink = told.clone();
        let mut host = Host::new(dir.clone(), Some(dir.clone()), Box::new(Out), Box::new(Fixed), Box::new(move |t| sink.lock().unwrap().push(t)));
        let take = || std::mem::take(&mut *told.lock().unwrap());
        host.on(Ask::Get { phone: "p".into() });
        let [Told::Info { event: Event::AppsInfo { signed_in: true, apps }, .. }] = &take()[..] else {
            panic!()
        };
        let [app] = &apps[..] else { panic!("{apps:?}") };
        assert_eq!((app.name.as_str(), app.about.as_deref(), app.team.as_str()), ("Weather", Some("Rain or sun."), "This computer"));

        let arc = [7u8; 32];
        host.on(Ask::Show { phone: "p".into(), id: app.id.clone(), arc });
        let data = |told: Vec<Told>| {
            let messages = told.into_iter().rev().find_map(|t| match t {
                Told::Screen { messages, .. } => Some(messages),
                _ => None,
            });
            arc_core::a2ui::surface_from_messages(&messages.unwrap()).unwrap().unwrap().data.unwrap_or_default()
        };
        assert_eq!(data(take())["temp"], "21°");
        host.on(Ask::Press { arc, press: Press::Set { path: "/temp".into(), value: json!("") }, at: Instant::now() });
        assert_eq!(data(take())["temp"], "");
        host.on(Ask::Back { arc });
        assert_eq!(host.phase(&arc), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #AOS-5: Email from the store, on the one ARC whose list has it, until
    /// it is taken off that list.
    #[cfg(unix)]
    #[test]
    fn email_shows_only_where_it_was_chosen() {
        use crate::mail::{Door, ABOUT, EMAIL};
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixStream;

        struct Mine;
        impl Trust for Mine {
            fn check(&self, _: &arc_proto::noise::HandshakePayload) -> Result<(), String> {
                panic!()
            }
            fn arc(&self, _: &[u8; 32]) -> ArcStanding {
                ArcStanding::Mine
            }
        }
        const KEY: &str = "RWToouV1qeOFm6oIMgh2ixTB5NFcwuTxrMjQqKOI506KKG1XsuVLMFC8";
        let dir = std::env::temp_dir().join(format!("arc-mail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let files = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ede-shell/tests/fixtures/email");
        let put = |name: &str| std::fs::copy(files.join(name), dir.join(name)).unwrap();
        put("at-exponential-email.app.json");

        let (told, doors) = (Arc::new(Mutex::new(Vec::<Told>::new())), flume::unbounded::<UnixStream>());
        let (sink, wakes) = (told.clone(), flume::unbounded::<()>());
        let fake = Fake { commits: Arc::default() };
        let mut h = Host::new(dir.clone(), Some(dir.clone()), Box::new(fake), Box::new(Fixed), Box::new(move |t| sink.lock().unwrap().push(t)))
            .with_lists(Lists::load(Store::new(dir.join("store"))), Arc::new(Mine));
        let open = doors.0.clone();
        let door = move || {
            let (ours, theirs) = UnixStream::pair()?;
            (&theirs).write_all(frame("5 unread", false).as_bytes())?;
            theirs.set_read_timeout(Some(Duration::from_secs(20)))?;
            let _ = open.send(theirs);
            Ok(ours)
        };
        fn frame(text: &str, inner: bool) -> String {
            let messages = json!([{ "version": "1.0", "updateComponents": { "surfaceId": "app", "components": [{ "id": "root", "component": "Text", "text": text }] } }]);
            format!("{}\n", json!({ "messages": messages, "inner": inner }))
        }
        let wake = wakes.0.clone();
        h.mail = Some((Door { key: Some(KEY.into()), open: Arc::new(door) }, Arc::new(move || drop(wake.send(())))));
        let take = || std::mem::take(&mut *told.lock().unwrap());
        let screens = |told: Vec<Told>| {
            let of = |t| match t {
                Told::Screen { arc, messages, fresh, private, .. } => {
                    assert!(private, "never for another ARC");
                    let text = messages[0]["updateComponents"]["components"].as_array().unwrap().iter().find_map(|c| c["text"].as_str()).unwrap().to_string();
                    Some((arc[0], text, fresh))
                }
                _ => None,
            };
            told.into_iter().filter_map(of).collect::<Vec<_>>()
        };
        let (one, two) = ([1u8; 32], [2u8; 32]);
        let choose = |ids: &[&str]| Ask::Choose { phone: "p".into(), arc: one, ids: ids.iter().map(|i| i.to_string()).collect() };
        let show = |arc| Ask::Show { phone: "p".into(), id: EMAIL.into(), arc };
        let listed = |told: Vec<Told>| match told.into_iter().next_back() {
            Some(Told::Info { event: Event::AppsInfo { apps, .. }, .. }) => apps.into_iter().find(|a| a.id == EMAIL),
            other => panic!("{other:?}"),
        };

        // Without the store's note it is another package, and has no screen.
        h.on(Ask::Get { phone: "p".into() });
        assert_eq!(listed(take()), None);
        put("at-exponential-email.from-store");
        h.on(Ask::Get { phone: "p".into() });
        let email = listed(take()).expect("listed");
        assert_eq!((email.name.as_str(), email.about.as_deref()), ("Email", Some(ABOUT)));

        // Not chosen: the phone can't show it either, and nobody is asked.
        h.on(show(one));
        h.on(Ask::Open { arc: one, id: EMAIL.into() });
        assert!(screens(take()).is_empty() && doors.1.is_empty());

        h.on(choose(&[EMAIL]));
        h.on(show(two));
        assert!(screens(take()).is_empty() && doors.1.is_empty(), "chosen for the other one");
        h.on(Ask::Open { arc: one, id: EMAIL.into() });
        assert_eq!(screens(take()), [(1, "Loading…".into(), true), (1, "5 unread".into(), false)]);
        let shell = doors.1.recv().unwrap();
        let mut said = BufReader::new(shell.try_clone().unwrap());
        let mut hears = || {
            let mut line = String::new();
            said.read_line(&mut line).unwrap();
            line
        };
        while wakes.1.try_recv().is_ok() {}

        // A press goes back by its name; what comes is shown.
        h.on(Ask::Press { arc: one, press: Press::Event("n1".into()), at: Instant::now() });
        assert_eq!(hears(), "{\"press\":\"n1\"}\n");
        assert!(screens(take()).iter().all(|s| *s == (1, "5 unread".into(), false)));
        (&shell).write_all(frame("Mira Lane", true).as_bytes()).unwrap();
        wakes.1.recv_timeout(Duration::from_secs(20)).unwrap();
        h.on(Ask::Mail);
        assert_eq!(screens(take()), [(1, "Mira Lane".into(), false)]);

        // Back from there leads to the list, without that page in between.
        h.on(Ask::Back { arc: one });
        assert_eq!(hears(), "{\"back\":true}\n");
        assert!(screens(take()).is_empty());
        (&shell).write_all(frame("4 unread", false).as_bytes()).unwrap();
        wakes.1.recv_timeout(Duration::from_secs(20)).unwrap();
        h.on(Ask::Mail);
        assert_eq!(screens(take()), [(1, "4 unread".into(), true)]);

        // Off the list: gone at once, and the shell is told nothing more.
        h.on(choose(&[]));
        assert!(take().iter().any(|t| matches!(t, Told::Off { arc } if *arc == one)));
        assert_eq!((h.phase(&one), hears().as_str()), (None, ""));

        // Also when something else took its place before: then only the hub
        // knows whether something is left.
        h.on(choose(&[EMAIL]));
        h.on(show(one));
        h.on(Ask::Displaced);
        let _ = (take(), doors.1.drain().count());
        h.on(choose(&[]));
        assert!(take().iter().any(|t| matches!(t, Told::Off { arc } if *arc == one)));
        h.on(choose(&[]));
        assert!(!take().iter().any(|t| matches!(t, Told::Off { .. })), "once");

        // The shell goes away: said, and tried again when the person asks.
        h.on(choose(&[EMAIL]));
        h.on(show(one));
        while wakes.1.try_recv().is_ok() {}
        take();
        drop(doors.1.recv().unwrap());
        wakes.1.recv_timeout(Duration::from_secs(20)).unwrap();
        h.on(Ask::Mail);
        assert_eq!(screens(take()), [(1, "Not connected to your computer".into(), false)]);
        h.on(Ask::Press { arc: one, press: Press::Event("retry".into()), at: Instant::now() });
        assert_eq!(screens(take()).last(), Some(&(1, "5 unread".into(), false)));
        h.on(Ask::Back { arc: one });
        assert_eq!(h.phase(&one), None, "back from the list leaves");

        // Changed by hand: not the store's any more.
        h.on(show(one));
        std::fs::write(dir.join("at-exponential-email.app.json"), "{}").unwrap();
        h.on(Ask::Get { phone: "p".into() });
        assert_eq!((h.phase(&one), listed(take())), (None, None));
        // Nothing of it was written.
        let mut files = vec![dir.clone()];
        while let Some(path) = files.pop() {
            if path.is_dir() {
                files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            } else {
                assert!(!String::from_utf8_lossy(&std::fs::read(&path).unwrap()).contains("Mira"), "{path:?}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Signed in, but Exponential can't be reached: this computer's screens
    /// are still read and open, and the person's apps stay listed.
    #[test]
    fn a_saved_screen_needs_no_connection() {
        use std::sync::atomic::{AtomicBool, Ordering};
        struct Line {
            up: Arc<AtomicBool>,
            envelope: Value,
        }
        impl Io for Line {
            fn apps(&self) -> Result<Vec<AppRef>, IoError> {
                if self.up.load(Ordering::SeqCst) { Ok(vec![app()]) } else { Err(IoError::Unreachable("down".into())) }
            }
            fn envelope(&self, _: &AppRef) -> Result<Value, IoError> {
                Ok(self.envelope.clone())
            }
            fn rows(&self, _: &AppRef, _: &str, _: &[String]) -> Result<Vec<Value>, IoError> {
                Err(IoError::Unreachable("down".into()))
            }
            fn commit(&self, _: &AppRef, _: &str, _: &[Value], _: &str) -> Result<(), IoError> {
                panic!()
            }
        }
        impl AppsIo for Line {
            fn me(&self) -> Option<String> {
                None
            }
            fn signed_in(&self) -> bool {
                true
            }
        }
        let dir = std::env::temp_dir().join(format!("arc-offline-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let save = |name: &str| {
            let args = json!({ "name": name, "description": "Rain or sun.", "components": [{ "id": "root", "component": "Heading", "text": "21°" }], "data": {} });
            app_host::save::save(&dir, &args, |_, _| true).unwrap();
        };
        save("Weather");
        let envelope = serde_json::from_slice(&std::fs::read(dir.join("saved-weather.app.json")).unwrap()).unwrap();
        let up = Arc::new(AtomicBool::new(false));
        let mut host = Host::new(dir.clone(), Some(dir.clone()), Box::new(Line { up: up.clone(), envelope }), Box::new(Fixed), Box::new(|_| {}));
        let get = |host: &mut Host| {
            host.on(Ask::Get { phone: "p".into() });
            host.listed.iter().map(|l| l.app.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(get(&mut host), ["Weather"], "down from the start");
        let (id, arc) = (host.listed[0].app.id.clone(), [7u8; 32]);
        host.on(Ask::Show { phone: "p".into(), id, arc });
        assert_eq!(host.phase(&arc), Some(Phase::Ready));

        up.store(true, Ordering::SeqCst);
        assert_eq!(get(&mut host), ["Time tracker", "Weather"]);
        up.store(false, Ordering::SeqCst);
        save("Tides");
        assert_eq!(get(&mut host), ["Time tracker", "Tides", "Weather"], "saved while it is down, nothing twice");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Amendments 35: the choice is stored, the ARC gets the names, and opens
    /// only what was chosen for it and is listed for the account signed in.
    #[test]
    fn an_arc_opens_the_apps_chosen_for_it() {
        #[derive(Clone)]
        struct World {
            me: Arc<Mutex<Option<String>>>,
            up: Arc<Mutex<bool>>,
            apps: Arc<Mutex<Vec<AppRef>>>,
            gone: Arc<Mutex<Vec<[u8; 32]>>>,
            paired: Arc<Mutex<Vec<[u8; 32]>>>,
        }
        impl Io for World {
            fn apps(&self) -> Result<Vec<AppRef>, IoError> {
                if *self.up.lock().unwrap() { Ok(self.apps.lock().unwrap().clone()) } else { Err(IoError::Unreachable("down".into())) }
            }
            fn envelope(&self, app: &AppRef) -> Result<Value, IoError> {
                Fake { commits: Arc::default() }.envelope(app)
            }
            fn rows(&self, app: &AppRef, me: &str, kinds: &[String]) -> Result<Vec<Value>, IoError> {
                Fake { commits: Arc::default() }.rows(app, me, kinds)
            }
            fn commit(&self, _: &AppRef, _: &str, _: &[Value], _: &str) -> Result<(), IoError> {
                panic!()
            }
        }
        impl AppsIo for World {
            fn me(&self) -> Option<String> {
                self.me.lock().unwrap().clone()
            }
            fn signed_in(&self) -> bool {
                self.me.lock().unwrap().is_some()
            }
        }
        impl Trust for World {
            fn check(&self, _: &arc_proto::noise::HandshakePayload) -> Result<(), String> {
                panic!()
            }
            fn arc(&self, arc: &[u8; 32]) -> ArcStanding {
                match arc[0] {
                    _ if self.gone.lock().unwrap().contains(arc) => ArcStanding::Removed,
                    1 | 2 => ArcStanding::Mine,
                    _ if self.paired.lock().unwrap().contains(arc) => ArcStanding::Mine,
                    _ => ArcStanding::Unknown,
                }
            }
        }

        let dir = std::env::temp_dir().join(format!("arc-lists-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(FACES)).unwrap();
        let face = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../app-host/faces/time-tracker.json")).unwrap();
        std::fs::write(dir.join(FACES).join("time-tracker.json"), face).unwrap();
        let hours = AppRef { name: "Ä".repeat(40), ..app() };
        let world = World {
            me: Arc::new(Mutex::new(Some("me".into()))),
            up: Arc::new(Mutex::new(true)),
            apps: Arc::new(Mutex::new(vec![hours.clone()])),
            gone: Arc::default(),
            paired: Arc::default(),
        };
        let told = Arc::new(Mutex::new(Vec::<Told>::new()));
        let host = || {
            let (sink, store) = (told.clone(), Store::new(dir.join("store")));
            Host::new(dir.clone(), None, Box::new(world.clone()), Box::new(Fixed), Box::new(move |t| sink.lock().unwrap().push(t)))
                .with_lists(Lists::load(store), Arc::new(world.clone()))
        };
        let take = || std::mem::take(&mut *told.lock().unwrap());
        let names = |told: &[Told]| {
            told.iter()
                .filter_map(|t| match t {
                    Told::Names { arc, apps } => Some((arc[0], apps.iter().map(|a| a.id.clone()).collect::<Vec<_>>())),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let on = |told: &[Told]| match told.last() {
            Some(Told::Info { event: Event::AppsInfo { apps, .. }, .. }) => apps[0].on.clone(),
            other => panic!("{other:?}"),
        };
        let shows = |told: &[Told]| told.iter().any(|t| matches!(t, Told::Screen { .. }));
        let (one, two, foreign) = ([1u8; 32], [2u8; 32], [9u8; 32]);
        let id = hours.id.clone();

        let mut h = host();
        h.on(Ask::Here { arc: one });
        assert_eq!(names(&take()), [(1, vec![])], "nothing chosen: an empty list");
        h.on(Ask::Get { phone: "p".into() });
        assert_eq!(on(&take()), Some(vec![]), "always there");

        let choose = |arc, ids: &[&str]| Ask::Choose { phone: "p".into(), arc, ids: ids.iter().map(|i| i.to_string()).collect() };
        h.on(choose(foreign, &[&id]));
        assert_eq!(on(&take()), Some(vec![]), "not one of the user's ARCs");

        // An ARC that only the phone knows of yet: its list is asked for once,
        // and only for an ARC this computer doesn't know.
        let (new, asked) = ([3u8; 32], Arc::new(Mutex::new(Vec::new())));
        let (paired, sink) = (world.paired.clone(), asked.clone());
        h = h.with_fetch(Box::new(move |phone| {
            sink.lock().unwrap().push(phone.to_string());
            paired.lock().unwrap().push(new);
        }));
        h.on(choose(new, &[&id]));
        assert_eq!(on(&take()), Some(vec![new]), "the first choice counts");
        h.on(choose(new, &[]));
        assert_eq!(on(&take()), Some(vec![]));
        world.gone.lock().unwrap().push([4; 32]);
        h.on(choose([4; 32], &[&id]));
        assert_eq!(on(&take()), Some(vec![]), "a removed ARC stays removed");
        assert_eq!(*asked.lock().unwrap(), ["p"]);

        h.on(choose(one, &["not listed now", &id]));
        let got = take();
        assert_eq!((names(&got), on(&got)), (vec![(1, vec![id.clone()])], Some(vec![one])));
        let Some(Told::Names { apps, .. }) = got.first() else { panic!() };
        assert!(apps[0].name.len() <= MAX_APP_NAME && apps[0].name.ends_with('…'), "a long name is shortened");

        // Only what was chosen for this ARC; else it gets its list again.
        h.on(Ask::Here { arc: two });
        take();
        for (arc, open) in [(two, id.as_str()), (one, "not listed now"), (one, "never heard of")] {
            h.on(Ask::Open { arc, id: open.into() });
            let got = take();
            assert!(!shows(&got) && names(&got).len() == 1, "{open}");
        }
        h.on(Ask::Open { arc: one, id: id.clone() });
        assert!(shows(&take()));
        assert_eq!(h.phase(&one), Some(Phase::Ready));
        h.on(Ask::Back { arc: one });
        take();

        // A restart keeps the choice. Without Exponential the ARC isn't told
        // that its list is empty, and gets it when Exponential is back.
        *world.up.lock().unwrap() = false;
        let mut h = host();
        h.on(Ask::Here { arc: one });
        assert_eq!(names(&take()), []);
        assert!(h.retry.is_some());
        *world.up.lock().unwrap() = true;
        h.relist();
        assert_eq!((names(&take()), h.retry), (vec![(1, vec![id.clone()])], None));

        // Signed out, the app can't be opened and leaves the list.
        let me = world.me.lock().unwrap().take();
        h.on(Ask::Open { arc: one, id: id.clone() });
        let got = take();
        assert!(!shows(&got));
        assert_eq!(names(&got).last(), Some(&(1, vec![])));
        // The same person again: the choice was kept.
        *world.me.lock().unwrap() = me;
        h.on(Ask::Get { phone: "p".into() });
        assert_eq!(on(&take()), Some(vec![one]));
        // Somebody else: it isn't carried over, even with Exponential down.
        *world.me.lock().unwrap() = Some("somebody else".into());
        *world.up.lock().unwrap() = false;
        h.on(Ask::Open { arc: one, id: id.clone() });
        assert!(!shows(&take()));
        *world.up.lock().unwrap() = true;
        h.on(Ask::Get { phone: "p".into() });
        assert_eq!(on(&take()), Some(vec![]));

        // Nor does an ARC that connects, or a phone that chooses, get the
        // names of the account before.
        h.on(choose(one, &[&id]));
        take();
        for ask in [Ask::Here { arc: one }, choose(one, &["theirs"])] {
            let next = format!("{}+", world.me.lock().unwrap().clone().unwrap());
            *world.me.lock().unwrap() = Some(next);
            world.apps.lock().unwrap()[0].id += "+";
            h.on(ask);
            let got = take();
            assert!(names(&got).iter().all(|(_, apps)| apps.is_empty()), "{got:?}");
            let listed = &world.apps.lock().unwrap()[0].id;
            assert_eq!(&h.listed[0].app.id, listed, "read again for this account");
        }
        world.apps.lock().unwrap()[0].id = id.clone();
        h.on(Ask::Get { phone: "p".into() });
        take();

        // A removed ARC takes its choice with it.
        h.on(choose(one, &[&id]));
        h.on(choose(two, &[&id]));
        take();
        world.gone.lock().unwrap().push(one);
        h.on(Ask::Devices);
        assert_eq!(on(&take()), Some(vec![two]));
        assert!(Lists::load(Store::new(dir.join("store"))).of(&one).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #ARC-67: a press that counts is saved beside the hub's asks, also
    /// after the person left the app.
    #[test]
    fn presses_that_count_are_saved_after_the_app_left() {
        let dir = std::env::temp_dir().join(format!("arc-counts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let commits = Arc::new(Mutex::new(Vec::new()));
        let mut envelope = sample("package.json");
        for signed in ["hash", "signature"] {
            envelope.as_object_mut().unwrap().remove(signed);
        }
        envelope["body"]["screens"] = json!([{ "template": "arc", "title": "Count", "widget": { "template": "arc", "size": "s", "slots": ["arc"] } }]);
        envelope["body"]["templates"]["arc"] = json!({ "data": {}, "bindings": [{ "path": "/all", "source": "records:Entry?limit=5" }], "components": [
            { "id": "root", "component": "Button", "label": "+1", "on": { "press": { "functionCall": { "@call": "actions_log_hours", "args": { "date": "2026-11-04", "hours": 1 } } } } }
        ] });
        let told = Arc::new(Mutex::new(Vec::<Told>::new()));
        let sink = told.clone();
        let mut host = Host::new(dir.clone(), None, Box::new(Fake { commits: commits.clone() }), Box::new(Fixed), Box::new(move |t| sink.lock().unwrap().push(t)));
        let (worker, jobs) = flume::unbounded();
        host.worker = Some(worker);
        let arc = [7u8; 32];
        let open = |host: &mut Host| {
            host.listed = vec![Listed { app: app(), about: None, drawn: Drawn::Slot(Some(envelope.clone())) }];
            host.show(&app().id, arc);
        };
        open(&mut host);
        let before = Instant::now();
        let press = || Ask::Press { arc, press: Press::Call { name: "actions_log_hours".into(), args: json!({ "date": "2026-11-04", "hours": 1 }) }, at: before };
        host.done = Instant::now();
        (0..3).for_each(|_| host.on(press()));
        assert_eq!(host.phase(&arc), Some(Phase::Saving));
        host.on(Ask::Back { arc });
        assert_eq!(host.phase(&arc), None);
        assert!(matches!(told.lock().unwrap().last(), Some(Told::Off { .. })) || told.lock().unwrap().iter().any(|t| matches!(t, Told::Off { .. })));
        open(&mut host);
        // The limit holds for all of them together.
        (0..60).for_each(|_| host.on(press()));
        let waiting = |host: &Host| host.leaving[0].1.unfinished() + host.showing[&arc].unfinished();
        assert_eq!(waiting(&host), MAX_WAITING);
        host.on(Ask::Displaced);
        open(&mut host);
        while let Ok((app, job)) = jobs.try_recv() {
            assert!(!job.reads());
            let done = job.go(host.io.as_ref());
            host.finished(app, done);
            if commits.lock().unwrap().len() == MAX_WAITING {
                break;
            }
        }
        let ids: BTreeSet<String> = commits.lock().unwrap().iter().cloned().collect();
        assert_eq!((ids.len(), host.leaving.len()), (MAX_WAITING, 0));
        assert!(jobs.try_recv().is_ok_and(|(app, job)| job.reads() && Some(&app) == host.numbers.get(&arc)), "the app shown again reads the new number");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #ARC-67: "+1", another "+1" while the first is still being saved and
    /// "Undo" right after, all tapped on the first screen the ARC got: each
    /// is taken at once and lands once, in order.
    #[test]
    fn quick_presses_all_count_while_the_first_is_saved() {
        struct Store {
            rows: Arc<Mutex<Vec<Value>>>,
            commits: Arc<Mutex<Vec<(String, String)>>>,
        }
        impl Io for Store {
            fn apps(&self) -> Result<Vec<AppRef>, IoError> {
                panic!()
            }
            fn envelope(&self, _: &AppRef) -> Result<Value, IoError> {
                panic!()
            }
            fn rows(&self, _: &AppRef, _: &str, _: &[String]) -> Result<Vec<Value>, IoError> {
                Ok(self.rows.lock().unwrap().clone())
            }
            fn commit(&self, _: &AppRef, _: &str, writes: &[Value], write_id: &str) -> Result<(), IoError> {
                let [w] = writes else { panic!("{writes:?}") };
                let mut rows = self.rows.lock().unwrap();
                let id = w["newId"].as_str().or(w["id"].as_str()).unwrap().to_string();
                match w["op"].as_str() {
                    Some("delete") => rows.retain(|r| r["id"] != id.as_str()),
                    _ => rows.insert(0, json!({ "id": id, "kind": w["kind"], "data": w["data"], "createdAt": "2026-11-04T10:00:00.000Z" })),
                }
                self.commits.lock().unwrap().push((write_id.into(), id));
                Ok(())
            }
        }
        impl AppsIo for Store {
            fn me(&self) -> Option<String> {
                Some("me".into())
            }
            fn signed_in(&self) -> bool {
                true
            }
        }
        struct Ticks(std::sync::atomic::AtomicI64);
        impl Clock for Ticks {
            fn now_ms(&self) -> i64 {
                self.0.fetch_add(1000, std::sync::atomic::Ordering::Relaxed)
            }
            fn today(&self) -> String {
                "2026-11-04".into()
            }
        }
        let mut envelope = sample("package.json");
        for signed in ["hash", "signature"] {
            envelope.as_object_mut().unwrap().remove(signed);
        }
        let button = |id: &str, action: &str| json!({ "id": id, "component": "Button", "label": id, "on": { "press": { "functionCall": { "@call": action, "args": {} } } } });
        let body = &mut envelope["body"];
        body["records"]["Tally"] = json!({ "title": "Tally", "fields": { "at": { "type": "DateTime" } } });
        body["actions"]["add"] = json!({ "params": [{ "name": "now", "type": "DateTime" }], "uses": [], "steps": [{ "op": "insert", "kind": "Tally", "fields": { "at": "now" } }] });
        body["actions"]["undo"] = json!({ "params": [], "uses": [], "steps": [
            { "op": "let", "name": "last", "query": { "kind": "Tally", "orderBy": [{ "field": "at", "desc": true }], "limit": 1 } },
            { "op": "for", "var": "t", "in": "last", "steps": [{ "op": "delete", "target": "t" }] }
        ] });
        body["queries"]["tally"] = json!({ "from": "Tally", "limit": 200 });
        body["screens"] = json!([{ "template": "arc", "title": "Count", "widget": { "template": "arc", "size": "s", "slots": ["arc"] } }]);
        body["templates"]["arc"] = json!({ "data": { "all": { "rows": [] } }, "bindings": [{ "path": "/all", "source": "records:Tally?query=tally" }], "components": [
            { "id": "root", "component": "Stack", "align": "center", "children": ["sum", "plus", "undo"] },
            { "id": "sum", "component": "Heading", "text": { "@call": "expr", "args": { "expr": "text(size(a))", "default": "0", "vars": { "a": { "@path": "/all/rows" } } } } },
            button("plus", "actions_add"),
            button("undo", "actions_undo"),
        ] });

        let (rows, commits, told) = (Arc::<Mutex<Vec<Value>>>::default(), Arc::<Mutex<Vec<(String, String)>>>::default(), Arc::<Mutex<Vec<Told>>>::default());
        let sink = told.clone();
        let store = Store { rows: rows.clone(), commits: commits.clone() };
        let mut host = Host::new(PathBuf::new(), None, Box::new(store), Box::new(Ticks(1_793_800_000_000.into())), Box::new(move |t| sink.lock().unwrap().push(t)));
        let (worker, jobs) = flume::unbounded();
        host.worker = Some(worker);
        let arc = [7u8; 32];
        host.listed = vec![Listed { app: app(), about: None, drawn: Drawn::Slot(Some(envelope)) }];
        host.show(&app().id, arc);

        // The ARC's screen, kept as the hub does.
        let mut display = arc_display::Display::new(None);
        display.refresh(arc, Some(1), None, None);
        let draw = |display: &mut arc_display::Display| -> Value {
            let mut data = Value::Null;
            for t in std::mem::take(&mut *told.lock().unwrap()) {
                let Told::Screen { messages, repeat, .. } = t else { continue };
                let surface = arc_core::a2ui::surface_from_messages(&messages).unwrap().unwrap();
                data = json!(surface.data);
                if display.update(&surface).unwrap().is_none() {
                    display.show_app(surface, repeat, &[arc]).unwrap();
                }
            }
            data
        };
        draw(&mut display);
        let table = display.keyframe(arc).iter().filter_map(|m| eui_micro::wire::decode(m).unwrap().input).next_back().unwrap();
        assert_eq!(table.elements.iter().map(|e| e.repeat).collect::<Vec<_>>(), [true, true]);
        let frame = display.last_frame(&arc);
        let mut tap = |host: &mut Host, el: u16| -> Value {
            let events = display.tap(&arc, table.surface, frame, el).expect("not stale, not off");
            let [eui_core::surface::OutEvent::FunctionCall { name, args, .. }] = &events[..] else { panic!("{events:?}") };
            host.on(Ask::Press { arc, press: Press::Call { name: name.clone(), args: args.clone() }, at: Instant::now() });
            draw(&mut display)
        };
        let shown = |data: &Value| data["all"]["rows"].as_array().map_or(0, Vec::len);
        assert_eq!(shown(&tap(&mut host, 0)), 1);
        let (number, first) = jobs.try_recv().expect("the first is on its way");
        assert_eq!(shown(&tap(&mut host, 0)), 2);
        assert_eq!(shown(&tap(&mut host, 1)), 1);
        assert!(commits.lock().unwrap().is_empty() && jobs.is_empty(), "all three before the first is saved");
        let done = first.go(host.io.as_ref());
        host.finished(number, done);
        while let Ok((number, job)) = jobs.try_recv() {
            let done = job.go(host.io.as_ref());
            host.finished(number, done);
        }
        let commits = commits.lock().unwrap();
        let [(a, one), (b, two), (c, undone)] = &commits[..] else { panic!("{commits:?}") };
        assert!(a != b && b != c && a != c && one != two);
        assert_eq!(undone, two, "Undo takes back the second");
        assert_eq!(rows.lock().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect::<Vec<_>>(), std::slice::from_ref(one));
        assert_eq!(host.phase(&arc), Some(Phase::Saved));
    }
}
