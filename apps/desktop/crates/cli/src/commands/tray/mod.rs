//! `exponential __tray` (#EXP-2808): the runner's half of the ARC tray app
//! (`crates/arc-tray`, which starts it). It prints what the app shows as
//! JSON lines ([`view`] has the words) and does what was pressed: connects
//! the ARC, signs in, starts the service. Other lines on stdout (the
//! commands it uses print for a terminal) the app skips.
//!
//! #EXP-2939: where Exponential is on the computer it is THE tray: its first
//! page has a row each for CI ([`runner::ci_switch`]), the voice agent (in
//! the app, [`app`]) and the ARC. With an ARC alone it opens on the ARC's.
//!
//! The Exponential app draws the same tray itself ([`run_in_app`]); on arcOS
//! the panel's device popup has the first page's rows ([`panel`]), the ARC's
//! page is a window of the app's ([`run_window`]), and this one has nothing
//! to show. Settings there has the ARC's pages too ([`page`]).
//!
//! It ends when its stdin closes, or when an update replaced this binary:
//! the app then starts the new one.

mod app;
mod page;
pub mod panel;
mod ui;
pub(crate) mod view;

use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use api::accounts::AuthStore;
use api::login::{AuthClient, DeviceSignInError};
use backend_arc::answers::{self, Info, State, Who};
use backend_arc::here::{self, unix_now, Here};
use backend_arc::kind::{self, AddArgs, Settings};
use backend_arc::pair::Progress;
use eagent::agent::CodingAgent;
use etalk::voice::TrayIcon;
use runner::{background, ci_switch, prefs};
use runner_core::backends::{AgentPolicy, Entry, Registry};
use serde_json::{json, Value};
use tokio::sync::oneshot;

use self::app::{Act, App};
use self::view::{Browser, Computer, Connected, Exponential, Offered, Phone, Setup};
use super::{backends, CommandResult};
use crate::context;

/// How often files are looked at, and the CLIs are asked (each is a process
/// started): often while the setup window waits for them.
const LOOK: Duration = Duration::from_secs(1);
const ASK_SOON: Duration = Duration::from_secs(2);
const ASK_IDLE: Duration = Duration::from_secs(60);
/// How long a window waits for the CLIs' first answer: it opens with all it
/// shows, at its height, in the middle of the screen.
const WHOLE: Duration = Duration::from_secs(2);
/// A phone that was here this recently is online (it says so every minute).
const ONLINE: Duration = Duration::from_secs(150);
/// How long a browser sign-in of a CLI may take.
const SIGN_IN: Duration = Duration::from_secs(15 * 60);
/// How long "Remove" and a fresh start may take until the popup may say that
/// the service isn't running.
const START_GRACE: Duration = Duration::from_secs(20);
/// How long a phone that scanned has to start signing this computer in,
/// counted from the pairing: the service starts and the phone comes back.
/// An older app never does.
const PHONE_ASKS: Duration = Duration::from_secs(20);
/// How long after a try for a code that found no connection the next one
/// starts by itself (#ARC-116); the try itself takes about 10 s.
const OFFLINE_RETRY: Duration = Duration::from_secs(3);
/// How often the switch is read again (the IDE turns it too).
const BACKGROUND_READ: Duration = Duration::from_secs(10);

/// How long the CI switch stays where the person put it before the service
/// has to have followed.
const WISH: Duration = Duration::from_secs(15);
/// How long the app may take over a press, until the page shows again what
/// really is.
const TRUTH: Duration = Duration::from_secs(2);
/// How long an app that starts with the computer itself has for it.
const APP_STARTS: Duration = Duration::from_secs(10);

const LOGO: &str = include_str!("../../../../../assets/icons/logo-white.svg");

const LOCK: &str = "tray.lock";
/// A second start asks the first one to the front with this file.
const FRONT: &str = "tray.front";

enum Event {
    Press(Value),
    /// The Exponential app: what it says now, `None` = it is closed.
    App(Option<Value>),
    Closed,
    Pairing { run: u64, progress: Progress },
    Paired { run: u64, result: Result<Offered, String> },
    /// A sign-in in the browser ended.
    SignedIn { run: u64, result: Result<(), String> },
    /// The CLI's program is there; its browser page opens.
    Installed { run: u64 },
    Info(Option<Info>),
    /// `failed` = the pairing is still there: what to show.
    Removed { run: u64, failed: Option<Setup> },
    /// Nobody is signed in to Exponential here any more.
    SignedOut,
    /// Something that ran beside failed.
    Failed(Setup),
}

/// The popup's pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    First,
    Arc,
    Voice,
    Settings,
}

/// `--hidden`: nobody opened the app just now. `--opened` beside it: the
/// person did before (this binary was updated since). `--pages`: its window shows the page
/// named here, in the look and with the icon sent along.
///
/// #EXP-2931: with "Run in the background" off, a tray the person opened is
/// an open app like the IDE: the service runs with it. One the system
/// started leaves with the last open app, or at once when there is none.
pub fn run(args: &[String]) -> CommandResult {
    let hidden = args.iter().any(|arg| arg == "--hidden");
    let opened = !hidden || args.iter().any(|arg| arg == "--opened");
    let pages = args.iter().any(|arg| arg == "--pages");
    let data_dir = context::data_dir();
    if on_arcos() {
        if !hidden {
            open_on_arcos(&data_dir);
        }
        // An older ARC app has its icon up already: it quits on this.
        print_line(&json!({"already": true}));
        return Ok(ExitCode::SUCCESS);
    }
    std::fs::create_dir_all(&data_dir).with_context(|| format!("create {}", data_dir.display()))?;
    let lock = std::fs::File::create(data_dir.join(LOCK)).context("open the tray's lock")?;
    if lock.try_lock().is_err() {
        if !hidden {
            std::fs::write(data_dir.join(FRONT), "").context("ask the running app to the front")?;
        }
        print_line(&json!({"already": true}));
        return Ok(ExitCode::SUCCESS);
    }
    if opened {
        background::open(&data_dir);
    }
    let (tx, rx) = flume::unbounded();
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                match serde_json::from_str(&line) {
                    Ok(press) => drop(tx.send(Event::Press(press))),
                    Err(err) => log::warn!("tray: {err}"),
                }
            }
            let _ = tx.send(Event::Closed);
        });
    }
    let started = Started { hidden, opened, pages, window: false, binary: Some(runner::self_update::BinaryStamp::now()) };
    show(data_dir, tx, rx, started, &mut print_line);
    drop(lock);
    Ok(ExitCode::SUCCESS)
}

/// How often the app asks whether the computer's one tray is free.
const TURN: Duration = Duration::from_secs(3);

/// The tray inside the Exponential app, which draws it (`app::tray`): `out`
/// gets every state, until `presses` ends. While another tray runs (ARC's)
/// it waits for its turn.
pub fn run_in_app(data_dir: &Path, presses: flume::Receiver<Value>, mut out: impl FnMut(&Value)) {
    let lock = loop {
        match std::fs::File::create(data_dir.join(LOCK)) {
            Ok(lock) if lock.try_lock().is_ok() => break lock,
            Ok(_) => {}
            Err(err) => log::warn!("tray: open its lock: {err}"),
        }
        if matches!(presses.recv_timeout(TURN), Err(flume::RecvTimeoutError::Disconnected)) {
            return;
        }
    };
    let (tx, rx) = flume::unbounded();
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for press in presses {
                let _ = tx.send(Event::Press(press));
            }
            let _ = tx.send(Event::Closed);
        });
    }
    show(data_dir.to_path_buf(), tx, rx, Started { hidden: true, opened: true, pages: true, window: false, binary: None }, &mut out);
    drop(lock);
}

/// The ARC's page as a window of its own, in the app that runs on arcOS
/// (`app::tray`): no icon, until `presses` ends.
pub fn run_window(data_dir: &Path, presses: flume::Receiver<Value>, mut out: impl FnMut(&Value)) {
    let (tx, rx) = flume::unbounded();
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for press in presses {
                let _ = tx.send(Event::Press(press));
            }
            let _ = tx.send(Event::Closed);
        });
    }
    show(data_dir.to_path_buf(), tx, rx, Started { hidden: true, opened: true, pages: true, window: true, binary: None }, &mut out);
}

/// How it was started ([`run`] has the words).
struct Started {
    hidden: bool,
    opened: bool,
    pages: bool,
    /// Only the ARC's pages ([`run_window`]).
    window: bool,
    /// The program it runs from, with whose update it ends; `None` = it is
    /// the app's ([`run_in_app`]).
    binary: Option<runner::self_update::BinaryStamp>,
}

/// Says what to show and does what is pressed, until it is over.
fn show(data_dir: PathBuf, tx: flume::Sender<Event>, rx: flume::Receiver<Event>, started: Started, out: &mut dyn FnMut(&Value)) {
    let Started { hidden, opened, pages, window, binary } = started;
    {
        let tx = tx.clone();
        app::follow(&data_dir, move |says| tx.send(Event::App(says)).is_ok());
    }
    let mut tray = Tray::new(data_dir, tx, pages);
    tray.in_app = binary.is_none();
    tray.window = window;
    // Nothing connected yet: the app's first start is the setup.
    if !hidden && tray.entry().is_none() && !tray.exponential_here() {
        tray.pair();
    }
    // "Run in the background": the voice agent starts with the computer too.
    let mut start_app = (!opened).then(Instant::now);
    let mut look = None;
    let (opening, mut whole) = (Instant::now(), !window);
    let mut printed = Value::Null;
    loop {
        // In this order: what a sign-out says comes before it is over.
        // The window's ARC was removed: nothing left to show.
        let removed = window && tray.setup.is_none() && !tray.busy() && tray.entry().is_none();
        if removed || (!window && tray.left_alone() && rx.is_empty()) {
            // What a second start says: the app quits on it.
            out(&json!({"already": true}));
            break;
        }
        if start_app.is_some_and(|since| since.elapsed() >= APP_STARTS) {
            start_app = None;
            if tray.background == Some(true) {
                tray.app.start_for_voice();
            }
        }
        // A window of the app's has its look.
        let exponential = window || (pages && tray.exponential_here());
        if look != Some(exponential) {
            look = Some(exponential);
            // The setup keeps the ARC's look, also on a computer with Exponential.
            let package = if window { ui::arcos_package() } else if exponential { ui::exponential_package() } else { ui::package() };
            out(&json!({"package": package, "dark": !exponential, "setupPackage": ui::package()}));
            printed = Value::Null;
        }
        if tray.truth.is_some_and(|at| at.elapsed() >= TRUTH) {
            tray.truth = None;
            printed = Value::Null;
        }
        let mut state = tray.state();
        whole = whole || tray.info.is_some() || tray.setup.is_some() || opening.elapsed() >= WHOLE;
        if whole && state != printed {
            out(&state);
            // Asked once, not a state to come back to.
            state["front"] = Value::Null;
            printed = state;
        }
        match rx.recv_timeout(LOOK) {
            Ok(Event::Closed) | Err(flume::RecvTimeoutError::Disconnected) => break,
            Ok(Event::Press(press)) if press["do"] == "quit" => {
                // Sessions at work finish first.
                background::quit(&tray.data_dir, background::working(&tray.data_dir) == 0);
                break;
            }
            Ok(event) => tray.on(event),
            // Never in the middle of a setup.
            Err(flume::RecvTimeoutError::Timeout) if tray.setup.is_none() && !tray.busy() && binary.as_ref().is_some_and(|binary| binary.replaced()) => break,
            Err(flume::RecvTimeoutError::Timeout) => {}
        }
        tray.look();
    }
    tray.stop_running();
}

fn print_line(line: &Value) {
    let mut out = std::io::stdout().lock();
    // A line of its own, whatever a command left unfinished.
    let _ = write!(out, "\n{line}\n").and_then(|()| out.flush());
}

struct Tray {
    data_dir: PathBuf,
    /// This computer's.
    name: String,
    tx: flume::Sender<Event>,
    setup: Option<Setup>,
    info: Option<Info>,
    /// Asks the CLIs; `true` = soon again.
    ask: flume::Sender<bool>,
    asked: Instant,
    /// The pairing [`Tray::info`] is about: another place may pair, too.
    about: Option<String>,
    /// What runs beside: only the newest one's events count.
    run: u64,
    stop: Arc<AtomicBool>,
    stop_pairing: Option<oneshot::Sender<()>>,
    /// The person's answer to "Does this code match?".
    same: Option<oneshot::Sender<bool>>,
    /// The sign-in page to open again.
    sign_in_page: Arc<std::sync::Mutex<Option<String>>>,
    /// The setup window came up by itself after a pairing: it ends with
    /// hello. Otherwise it closes once nothing is missing.
    first: bool,
    /// Since when the service may still be coming up.
    starting: Option<Instant>,
    /// The phone that connects scanned the code (no codes were compared).
    scanned: bool,
    /// When it was paired: it may sign this computer in now.
    asks: Option<Instant>,
    /// When the last try for a code found nobody ([`offline`]).
    offline: Option<Instant>,
    /// Held by every sign-out that runs: the tray stays for its end.
    signing_out: Arc<()>,
    /// Somebody just signed out: Settings says so until it closes.
    signed_out: bool,
    /// "Run in the background", and when it was read (Windows: a process).
    background: Option<bool>,
    background_read: Instant,
    /// #EXP-2939: the window follows [`Tray::page`].
    pages: bool,
    /// The Exponential app draws it ([`run_in_app`]).
    in_app: bool,
    /// Only the ARC's pages, as a window on arcOS ([`run_window`]).
    window: bool,
    page: Page,
    app: App,
    /// The CI switch as the person put it, and when.
    wish: Option<(bool, Instant)>,
    /// A switch of the app's was pressed then: it may have refused.
    truth: Option<Instant>,
}

impl Tray {
    fn new(data_dir: PathBuf, tx: flume::Sender<Event>, pages: bool) -> Self {
        let (ask, asks) = flume::unbounded::<bool>();
        let (dir, told) = (data_dir.clone(), tx.clone());
        std::thread::spawn(move || {
            while asks.recv().is_ok() {
                // One answer for everyone who asked meanwhile.
                while asks.try_recv().is_ok() {}
                let info = arc_entry(&dir).and_then(|entry| answers::info(&entry, &dir).map_err(|err| log::warn!("tray: {err}")).ok());
                if told.send(Event::Info(info)).is_err() {
                    break;
                }
            }
        });
        let _ = ask.send(true);
        Tray {
            about: pairing(&data_dir),
            app: App::new(&data_dir),
            pages,
            in_app: false,
            window: false,
            page: Page::First,
            wish: None,
            truth: None,
            data_dir,
            name: computer_name(),
            tx,
            setup: None,
            info: None,
            ask,
            asked: Instant::now(),
            run: 0,
            stop: Arc::default(),
            stop_pairing: None,
            same: None,
            sign_in_page: Arc::default(),
            first: false,
            starting: None,
            scanned: false,
            asks: None,
            offline: None,
            signing_out: Arc::default(),
            signed_out: false,
            background: background::is_on(),
            background_read: Instant::now(),
        }
    }

    fn here(&self) -> Here {
        let settings = self.entry().and_then(|entry| Settings::of(&entry, &self.data_dir).ok());
        settings.map(|settings| Here::load(settings.store.dir())).unwrap_or_default()
    }

    /// Whether the phone signs this computer in.
    fn phone(&self) -> Phone {
        match self.here().link {
            Some(here::Link::Confirm) => Phone::Confirm,
            // Only right after the pairing it was about.
            Some(here::Link::Failed) if self.asks.is_some() => Phone::Failed,
            None if self.asks.is_some_and(|since| since.elapsed() < PHONE_ASKS) => Phone::Soon,
            _ => Phone::None,
        }
    }

    /// The system started this tray, "Run in the background" is off and no
    /// app is open (any more); never in the middle of a setup or a sign-out.
    fn left_alone(&mut self) -> bool {
        if self.background_read.elapsed() >= BACKGROUND_READ {
            self.read_background();
        }
        // An app that restarts onto an update leaves the service running.
        self.background == Some(false)
            && self.setup.is_none()
            && !self.busy()
            && !background::is_open()
            && !background::any_open(&self.data_dir)
            && runner_core::host::daemon_pid(&self.data_dir).is_none()
    }

    /// Signs somebody out right now.
    fn busy(&self) -> bool {
        Arc::strong_count(&self.signing_out) > 1
    }

    fn read_background(&mut self) {
        self.background = background::is_on();
        self.background_read = Instant::now();
    }

    fn set_background(&mut self, on: bool) {
        // The person is at this tray: it is an open app from here on.
        background::open(&self.data_dir);
        if let Err(err) = background::set(on) {
            log::error!("tray: run in the background: {err:#}");
        }
        self.read_background();
    }

    fn entry(&self) -> Option<Entry> {
        arc_entry(&self.data_dir)
    }

    /// This computer has Exponential, not just an ARC.
    fn exponential_here(&self) -> bool {
        self.app.installed() || self.account().is_some()
    }

    fn account(&self) -> Option<api::accounts::Account> {
        AuthStore::load(self.data_dir.clone()).signed_in_accounts().into_iter().find(|account| !account.is_local())
    }

    fn exponential(&mut self) -> Exponential {
        // The Mac and Windows apps can't run CI; a computer without the app,
        // or with CI on already, can.
        let can = |ci: &ci_switch::Ci| cfg!(target_os = "linux") || ci.on || ci.off || !self.app.installed();
        let mut ci = ci_switch::ci(&self.data_dir).filter(can);
        if let (Some(ci), Some((on, since))) = (&mut ci, self.wish) {
            if ci.on != on && since.elapsed() < WISH {
                (ci.on, ci.off) = (on, !on);
            } else {
                self.wish = None;
            }
        }
        Exponential { ci, voice: self.app.voice() }
    }

    /// What the window needs beside the pages an ARC alone has.
    fn paged(&mut self, state: &mut Value, computer: &Computer) {
        if self.window || !self.exponential_here() {
            state["page"] = if self.page == Page::Settings { "settings" } else { "tray" }.into();
            return;
        }
        let exponential = self.exponential();
        let voice = exponential.voice.clone().unwrap_or_default();
        // It moved to another computer, its app closed, or the ARC was removed.
        if (self.page == Page::Voice && !view::has_voice_page(&voice)) || (self.page == Page::Arc && !computer.paired) {
            self.page = Page::First;
        }
        let (home, voice_page) = (view::home(computer, self.info.as_ref(), &exponential), view::voice_agent(&voice));
        state["height"]["home"] = ui::home_height(&home).into();
        state["height"]["arc"] = ui::arc_height(&state["tray"]).into();
        state["height"]["voice_agent"] = ui::voice_height(&voice_page).into();
        state["arc"] = state["tray"].clone();
        state["home"] = home;
        state["voice_agent"] = voice_page;
        state["page"] = match self.page {
            Page::First => "home",
            Page::Arc => "arc",
            Page::Voice => "voice_agent",
            Page::Settings => "settings",
        }
        .into();
        let icon = match voice["dot"].as_str() {
            Some("listening") => TrayIcon::Listening,
            Some("recording") => TrayIcon::Recording,
            _ => TrayIcon::App,
        };
        state["icon"] = json!({"title": "Exponential", "svg": etalk::tray_svg::icon_svg(LOGO, icon), "tint": etalk::tray_svg::templated(icon)});
    }

    fn state(&mut self) -> Value {
        let computer = self.computer();
        let front = std::fs::remove_file(self.data_dir.join(FRONT)).is_ok();
        let popup = view::tray(&computer, self.info.as_ref());
        let settings = view::settings(&computer, self.info.as_ref());
        let phone = if matches!(self.setup, Some(Setup::Steps { .. })) { self.phone() } else { Phone::None };
        let mut state = json!({
            "setup": self.setup.as_ref().map(|setup| view::setup(setup, self.info.as_ref(), phone, &computer)),
            "height": {"tray": ui::popup_height(&popup), "settings": ui::settings_height(&settings)},
            "tray": popup,
            "settings": settings,
            "front": front.then_some(true),
        });
        if self.pages {
            self.paged(&mut state, &computer);
        }
        if computer.quit_stops_arc {
            state["quit"] = etalk::voice::VOICE.copy.tray_quit_arc.as_str().into();
        }
        ui::fill(&mut state);
        state
    }

    fn computer(&mut self) -> Computer {
        let entry = self.entry();
        let up = runner_core::host::daemon_pid(&self.data_dir).is_some();
        if up {
            self.starting = None;
        }
        let mut computer = Computer {
            name: self.name.clone(),
            version: crate::cli_version().to_string(),
            paired: entry.is_some(),
            quit_stops_arc: entry.is_some() && background::stops_with_quit(&self.data_dir),
            running: up || self.starting.is_some_and(|since| since.elapsed() < START_GRACE),
            auto_update: prefs::auto_update(&self.data_dir).unwrap_or(false),
            background: self.background,
            arcos: self.window,
            ..Default::default()
        };
        if let Some(settings) = entry.and_then(|entry| Settings::of(&entry, &self.data_dir).ok()) {
            let here = Here::load(settings.store.dir());
            if let Ok(paired) = settings.store.load() {
                let now = unix_now();
                let name_of = |device: &str| {
                    let named = paired.registry.certs().find(|cert| backend_arc::session::hex(&cert.device) == device);
                    named.map_or_else(|| "your phone".to_string(), |cert| device_registry::shown_name(&cert.name, "your phone"))
                };
                for device in paired.registry.devices(now).into_iter().filter(|device| device.status == device_registry::Status::Current) {
                    let id = backend_arc::session::hex(&device.cert.device);
                    if device.cert.kind == device_registry::DeviceKind::Remote {
                        computer.arcs.push((device_registry::shown_name(&device.cert.name, "ARC"), here.arcs.get(&id).map(|via| name_of(via))));
                    }
                }
            }
            let now = unix_now();
            computer.phones = settings
                .phones()
                .into_iter()
                .map(|phone| Connected {
                    online: now.saturating_sub(phone.seen) < ONLINE.as_secs() || here.arcs.values().any(|via| *via == phone.id),
                    id: phone.id,
                    name: phone.name,
                })
                .collect();
        }
        if let Some(account) = self.account() {
            computer.emails.insert(Who::Exponential.id().into(), account.email);
        }
        self.signed_out &= computer.emails.is_empty();
        computer.signed_out = self.signed_out;
        computer
    }

    /// What changes without anybody pressing: files, time.
    fn look(&mut self) {
        self.app.look();
        let about = pairing(&self.data_dir);
        if about != self.about {
            self.about = about;
            self.info = None;
            self.ask_now();
        }
        let waiting = matches!(self.setup, Some(Setup::Steps { .. })) || self.info.as_ref().is_some_and(|info| view::speaks(info).is_some());
        if self.asked.elapsed() >= if waiting { ASK_SOON } else { ASK_IDLE } {
            self.ask_now();
        }
        // #ARC-116: tries again behind the words that it is offline, until the
        // code is there.
        if self.offline.is_some_and(|since| since.elapsed() >= OFFLINE_RETRY) && self.setup == Some(offline()) {
            self.start_pairing();
        }
        if let Some(Setup::Hello { since }) = &self.setup {
            if self.here().answered.is_some_and(|at| at >= *since) {
                self.setup = Some(Setup::Works);
            }
        }
    }

    fn ask_now(&mut self) {
        self.asked = Instant::now();
        let _ = self.ask.send(true);
    }

    /// The thing beside (a pairing, a sign-in) ends; what it still says is
    /// old. The number of the next one.
    fn stop_running(&mut self) -> u64 {
        self.stop.store(true, Ordering::SeqCst);
        self.stop = Arc::default();
        self.stop_pairing = None;
        self.same = None;
        *self.sign_in_page.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        self.run += 1;
        self.run
    }

    fn on(&mut self, event: Event) {
        match event {
            Event::Press(press) => self.press(&press),
            Event::App(says) => self.app.told(says),
            Event::Pairing { run, progress } if run == self.run => {
                self.scanned = matches!(progress, Progress::Scanned { .. });
                self.setup = Some(match progress {
                    Progress::Waiting(waiting) => Setup::Scan { link: waiting.link, ticket: waiting.ticket, replaces: self.entry().is_some() },
                    Progress::Scanned { phone } => Setup::Connecting { title: format!("Connecting {phone}…") },
                    Progress::Compare { code, same } => {
                        self.same = Some(same);
                        Setup::Compare { code }
                    }
                });
            }
            Event::Paired { run, result } if run == self.run => match result {
                Ok(offered) => {
                    self.first = true;
                    self.asks = self.scanned.then(Instant::now);
                    // What was known is about the pairing before.
                    self.info = None;
                    self.setup = Some(Setup::Steps { offered, browser: None });
                    self.start_service();
                    self.ask_now();
                }
                Err(err) => {
                    log::warn!("tray: pairing: {err}");
                    let offline_now = err == kind::OFFLINE;
                    self.offline = offline_now.then(Instant::now);
                    self.setup = Some(if offline_now { offline() } else { trouble("Couldn’t connect", true) });
                }
            },
            Event::Installed { run } if run == self.run => {
                if let Some(Some(Browser::Agent { installing, .. })) = self.browser_now() {
                    *installing = false;
                }
            }
            Event::SignedIn { run, result } if run == self.run => {
                self.stop_running();
                match result {
                    Ok(()) => {
                        if let Some(browser) = self.browser_now() {
                            *browser = None;
                        }
                        // A new account is one more the service runs.
                        self.start_service();
                        self.ask_now();
                    }
                    Err(err) => {
                        log::warn!("tray: sign in: {err}");
                        self.setup = Some(trouble("Couldn’t sign in", false));
                    }
                }
            }
            Event::Info(info) => {
                self.info = info;
                // The phone signed this computer in meanwhile: the browser's
                // sign-in ends.
                let signed_in = self.info.as_ref().is_some_and(|info| view::state(info, Who::Exponential) != &State::SignIn);
                if signed_in && matches!(self.browser_now(), Some(Some(Browser::Exponential))) {
                    self.stop_running();
                    if let Some(browser) = self.browser_now() {
                        *browser = None;
                    }
                }
                let done = self.info.as_ref().is_some_and(view::ready);
                if done && matches!(self.setup, Some(Setup::Steps { browser: None, .. })) {
                    // "Say hello" is for a computer that can hear it.
                    self.setup = (self.first && view::possible()).then(|| Setup::Hello { since: unix_now() });
                }
            }
            Event::Removed { run, failed } if run == self.run => {
                self.setup = self.said(failed);
                self.info = None;
                self.ask_now();
            }
            Event::SignedOut => {
                self.asks = None;
                // "Say hello" waits for an answer nobody gives now.
                let answered = self.info.as_ref().is_some_and(|info| info.who == Some(Who::Exponential));
                if answered && matches!(self.setup, Some(Setup::Hello { .. } | Setup::Works)) {
                    self.info = None;
                    self.steps();
                } else {
                    self.ask_now();
                }
            }
            Event::Failed(setup) => {
                if let Some(setup) = self.said(Some(setup)) {
                    self.setup = Some(setup);
                }
            }
            _ => {}
        }
    }

    /// What is left to show after a sign-out: a plain one is a line in
    /// Settings, not a window.
    fn said(&mut self, setup: Option<Setup>) -> Option<Setup> {
        self.signed_out |= matches!(setup, Some(Setup::Left(api::users::SIGNED_OUT)));
        setup.filter(|setup| !matches!(setup, Setup::Left(api::users::SIGNED_OUT)))
    }

    fn press(&mut self, press: &Value) {
        let who = || press["who"].as_str().or(press["id"].as_str()).and_then(Who::parse);
        match press["do"].as_str().unwrap_or_default() {
            "connect" => self.connect(),
            "back" | "closed" => {
                self.page = Page::First;
                self.signed_out = false;
            }
            "settings" => self.page = Page::Settings,
            "open" => self.open(None),
            "feature" => match press["id"].as_str().unwrap_or_default() {
                "arc" if self.entry().is_none() => self.connect(),
                "arc" => self.page = Page::Arc,
                "voice" if self.app.voice().is_some_and(|voice| view::has_voice_page(&voice)) => self.page = Page::Voice,
                "voice" => self.open(Some("voice")),
                _ => self.open(Some("device")),
            },
            "switch" => {
                if let (Some(id), Some(on)) = (press["id"].as_str(), press["value"].as_bool()) {
                    self.switch(id, on);
                }
            }
            "voice" => {
                self.app.act(Act("menu", press["id"].as_str().map(str::to_string)));
                self.truth = Some(Instant::now());
            }
            "code_same" | "code_differs" => {
                if let Some(same) = self.same.take() {
                    let matches = press["do"] == "code_same";
                    let _ = same.send(matches);
                    if matches {
                        self.setup = Some(Setup::Connecting { title: "Now tap “It matches” on your phone".into() });
                    }
                }
            }
            "sign_in_exponential" => self.sign_in_exponential(),
            "sign_in_agent" => {
                if let Some(who) = who() {
                    self.sign_in_agent(who);
                }
            }
            "choose" => {
                if let Some(who) = who() {
                    self.choose(who);
                }
            }
            "retry" => match &self.setup {
                Some(Setup::Trouble { connect: true, .. } | Setup::NoVoice) => self.pair(),
                // Read: on with the first setup, else that was it.
                Some(Setup::Left(_)) if self.first && self.entry().is_some() => self.steps(),
                Some(Setup::Left(_)) => self.setup = None,
                Some(Setup::Steps { .. }) if self.get_part() => {}
                _ => {
                    self.hear_again();
                    self.start_service();
                    self.steps();
                }
            },
            "need" => {
                if runner_core::host::daemon_pid(&self.data_dir).is_none() {
                    self.start_service();
                } else if !self.get_part() {
                    self.hear_again();
                    self.steps();
                }
            }
            // The tick is kept here: every place that draws it sends it first.
            "leave" => {
                if let (Some(Setup::Remove { leave, .. } | Setup::Disconnect { leave, .. }), Some(on)) = (&mut self.setup, press["value"].as_bool()) {
                    *leave = on;
                }
            }
            "disconnect" => match &self.setup {
                Some(Setup::Remove { leave, .. }) => self.remove("Removing…", Setup::Remove { failed: true, leave: *leave }, *leave),
                Some(Setup::Disconnect { phone, others, leave, .. }) => {
                    let failed = Setup::Disconnect { phone: phone.clone(), others: *others, failed: true, leave: *leave, back: None };
                    self.remove("Disconnecting…", failed, *leave);
                }
                _ => {}
            },
            "manage" => {
                if let Some(back) = self.setup.take_if(|setup| matches!(setup, Setup::Steps { .. })) {
                    self.setup = Some(Setup::Devices { back: Box::new(back) });
                }
            }
            "connected" if press["what"] == "account" => self.sign_out(),
            "connected" => self.ask_disconnect(press["id"].as_str().unwrap_or_default()),
            "later" if matches!(self.setup, Some(Setup::Disconnect { back: Some(_), .. })) => {
                if let Some(Setup::Disconnect { back, .. }) = self.setup.take() {
                    self.setup = back.map(|back| *back);
                }
            }
            "later" if matches!(self.setup, Some(Setup::Devices { .. })) => {
                if let Some(Setup::Devices { back }) = self.setup.take() {
                    self.setup = Some(*back);
                    self.ask_now();
                }
            }
            "later" | "done" => {
                self.stop_running();
                self.first = false;
                self.asks = None;
                self.setup = None;
            }
            "remove" => {
                self.hold_retry();
                self.setup = Some(Setup::Remove { failed: false, leave: false });
            }
            "set" if press["key"] == "autoUpdate" => {
                if let Some(on) = press["value"].as_bool() {
                    prefs::set_auto_update(&self.data_dir, on);
                }
            }
            "set" if press["key"] == "background" => {
                if let Some(on) = press["value"].as_bool() {
                    self.set_background(on);
                }
            }
            "logs" => {
                let _ = open_folder(&coding::logging::logs_dir(&self.data_dir), press["activationToken"].as_str());
            }
            other => log::warn!("tray: unknown press `{other}`"),
        }
    }

    fn switch(&mut self, id: &str, on: bool) {
        if id == "voice" {
            self.app.act(Act("voice", Some(if on { "on" } else { "off" }.into())));
            self.truth = Some(Instant::now());
            return;
        }
        if let Err(err) = self.switch_ci(on) {
            log::error!("tray: the CI switch: {err}");
            self.truth = Some(Instant::now());
        }
    }

    fn switch_ci(&mut self, on: bool) -> std::io::Result<()> {
        ci_switch::set(&self.data_dir, on)?;
        self.wish = Some((on, Instant::now()));
        Ok(())
    }

    /// The app, on one of its pages; without the app, its website.
    fn open(&mut self, page: Option<&str>) {
        if self.app.act(Act("open", page.map(str::to_string))) {
            return;
        }
        if let Some(account) = self.account() {
            let path = if page.is_some() { "/devices" } else { "" };
            let _ = open::that_detached(format!("{}{path}", account.instance_url.trim_end_matches('/')));
        }
    }

    /// The setup window, on whatever is missing.
    fn deaf(&self) -> bool {
        self.info.as_ref().is_some_and(|info| info.voice == answers::Voice::Deaf)
    }

    /// Opens the page of a part of Windows that is missing; once it is there
    /// the service hears by itself. `false` = that isn't it.
    fn get_part(&self) -> bool {
        let Some(link) = view::get_part(self.info.as_ref()) else { return false };
        if let Err(err) = open::that_detached(link) {
            log::warn!("tray: open {link}: {err}");
        }
        true
    }

    /// The service tries again to fetch and load what hearing needs.
    fn hear_again(&mut self) {
        if !self.deaf() {
            return;
        }
        if let Some(settings) = self.entry().and_then(|entry| Settings::of(&entry, &self.data_dir).ok()) {
            backend_arc::doctor::hear_again(settings.store.dir());
        }
        // Shown at once; the service is asked behind it.
        if let Some(info) = &mut self.info {
            info.voice = answers::Voice::Loading(None);
        }
    }

    fn steps(&mut self) {
        self.stop_running();
        self.setup = Some(Setup::Steps { offered: Offered::All, browser: None });
        self.ask_now();
    }

    fn choose(&mut self, who: Who) {
        let Some(settings) = self.entry().and_then(|entry| Settings::of(&entry, &self.data_dir).ok()) else { return };
        if let Err(err) = answers::choose(&settings.store, Some(who)) {
            log::warn!("tray: save who answers: {err}");
            return;
        }
        // Shown at once; the CLIs are asked again behind it.
        if let Some(info) = &mut self.info {
            info.who = Some(who);
            let missing = view::state(info, who) != &State::Ready;
            if missing && self.setup.is_none() {
                self.setup = Some(Setup::Steps { offered: Offered::All, browser: None });
            }
        }
        self.ask_now();
    }

    /// Pairs an ARC; where it can't be talked to, the person hears that first.
    fn connect(&mut self) {
        if view::possible() {
            self.pair();
        } else {
            self.setup = Some(Setup::NoVoice);
        }
    }

    fn pair(&mut self) {
        // #AOS-2: on arcOS the ARC pairs on the Agent page (the daemon's,
        // in System Settings): no second copy here.
        if open_arc_page() {
            return;
        }
        self.setup = Some(Setup::Connecting { title: "One moment…".into() });
        self.start_pairing();
    }

    /// [`Tray::pair`] behind what the setup shows, until there is a code.
    fn start_pairing(&mut self) {
        let run = self.stop_running();
        self.offline = None;
        let (stop, stopped) = oneshot::channel::<()>();
        self.stop_pairing = Some(stop);
        let (data_dir, tx) = (self.data_dir.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let result = pair(&data_dir, stopped, |progress| {
                let _ = tx.send(Event::Pairing { run, progress });
            });
            let _ = tx.send(Event::Paired { run, result });
        });
    }

    /// Before a question takes the place of [`offline`]: the try that runs
    /// behind those words would put its result over it. Back on them, the
    /// tries go on. Only there: a sign-in in the browser goes on behind one.
    fn hold_retry(&mut self) {
        if self.setup == Some(offline()) {
            self.stop_running();
            self.offline = Some(Instant::now());
        }
    }

    /// The setup's sign-in in the browser, also behind the question whether
    /// to disconnect and the list that leads to it.
    fn browser_now(&mut self) -> Option<&mut Option<Browser>> {
        let mut setup = self.setup.as_mut()?;
        loop {
            setup = match setup {
                Setup::Steps { browser, .. } => return Some(browser),
                Setup::Disconnect { back, .. } => back.as_deref_mut()?,
                Setup::Devices { back } => back,
                _ => return None,
            };
        }
    }

    /// Signs this computer out of Exponential; the ARC and the CLIs' logins
    /// stay.
    fn sign_out(&mut self) {
        let Some(account) = self.account() else { return };
        let (data_dir, tx, running) = (self.data_dir.clone(), self.tx.clone(), self.signing_out.clone());
        std::thread::spawn(move || {
            let _running = running;
            let trouble = sign_out(&data_dir, &account.id);
            let _ = tx.send(Event::SignedOut);
            if let Some(trouble) = trouble {
                let _ = tx.send(Event::Failed(trouble));
            }
        });
    }

    fn sign_in_exponential(&mut self) {
        let page = self.sign_in_page.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        if let Some(page) = page {
            let _ = open::that_detached(page);
            return;
        }
        let run = self.stop_running();
        self.browser(Browser::Exponential);
        let (tx, stop, page) = (self.tx.clone(), self.stop.clone(), self.sign_in_page.clone());
        let data_dir = self.data_dir.clone();
        std::thread::spawn(move || {
            let result = sign_in_exponential(&data_dir, &stop, &page).map_err(|err| format!("{err:#}"));
            let _ = tx.send(Event::SignedIn { run, result });
        });
    }

    fn sign_in_agent(&mut self, who: Who) {
        let agent = match who {
            Who::Exponential => return,
            Who::Claude => CodingAgent::Claude,
            Who::Codex => CodingAgent::Codex,
        };
        // The one whose account the person has is the one to answer, unless
        // Exponential does.
        if self.info.as_ref().is_some_and(|info| info.who != Some(Who::Exponential)) {
            self.choose(who);
        }
        let run = self.stop_running();
        self.browser(Browser::Agent { who, installing: true });
        let (tx, stop, data_dir) = (self.tx.clone(), self.stop.clone(), self.data_dir.clone());
        std::thread::spawn(move || {
            let installed = || drop(tx.send(Event::Installed { run }));
            let result = sign_in_agent(&data_dir, agent, &stop, installed);
            let _ = tx.send(Event::SignedIn { run, result });
        });
    }

    fn browser(&mut self, now: Browser) {
        let offered = match self.setup {
            Some(Setup::Steps { offered, .. }) => offered,
            _ => Offered::All,
        };
        self.setup = Some(Setup::Steps { offered, browser: Some(now) });
    }

    /// Installs or starts the service; one that runs picks changes up itself.
    fn start_service(&mut self) {
        if runner_core::host::daemon_pid(&self.data_dir).is_some() {
            return;
        }
        // arcOS has its own service.
        if self.window {
            if let Err(err) = background::start() {
                log::error!("tray: start the service: {err:#}");
                self.setup = Some(Setup::Trouble { title: "ARC couldn’t start".into(), line: TRY_LATER, connect: false });
            }
            return;
        }
        // An app that can't be the service (a dev build, staging) never
        // becomes it by accident.
        if self.in_app && runner::inside_app::program().is_none() {
            self.setup = Some(Setup::Trouble { title: "ARC couldn’t start".into(), line: "Install the Exponential app to use ARC here.", connect: false });
            return;
        }
        self.starting = Some(Instant::now());
        // A data dir of its own (a test, a second setup) has no service:
        // the runner runs beside the app instead, as long as it does.
        if api::data_dir_override().is_some() {
            let started = std::env::current_exe().and_then(|exe| terminal::process::background_command(exe).arg("daemon").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).spawn());
            if let Err(err) = started {
                log::error!("tray: start the runner: {err}");
                self.setup = Some(Setup::Trouble { title: "ARC couldn’t start".into(), line: TRY_LATER, connect: false });
            }
            return;
        }
        let tx = self.tx.clone();
        let off = self.background == Some(false);
        std::thread::spawn(move || {
            let started = if off { background::start() } else { super::daemon::run(&["install".to_string()]).map(drop) };
            if let Err(err) = started {
                log::error!("tray: start the service: {err:#}");
                let _ = tx.send(Event::Failed(Setup::Trouble { title: "ARC couldn’t start".into(), line: TRY_LATER, connect: false }));
            }
        });
    }

    /// "Disconnect" beside the phone `id`: asks once more.
    fn ask_disconnect(&mut self, id: &str) {
        let phones = self.computer().phones;
        let Some(phone) = phones.iter().find(|phone| phone.id == id) else { return };
        self.hold_retry();
        let back = match self.setup.take() {
            Some(Setup::Disconnect { back, .. }) => back,
            before => before.map(Box::new),
        };
        self.setup = Some(Setup::Disconnect { phone: phone.name.clone(), others: phones.len() > 1, failed: false, leave: false, back });
    }

    /// The pairing goes, with everything it could do. It is all of it also
    /// for one of several phones: each holds the user's key and could let
    /// itself in again. `leave` = the account goes too.
    fn remove(&mut self, title: &str, failed: Setup, leave: bool) {
        let Some(entry) = self.entry() else {
            self.setup = None;
            return;
        };
        self.stop_running();
        self.first = false;
        self.setup = Some(Setup::Connecting { title: title.into() });
        let (data_dir, tx) = (self.data_dir.clone(), self.tx.clone());
        let account = self.account().filter(|_| leave);
        let (run, running) = (self.run, self.signing_out.clone());
        std::thread::spawn(move || {
            let _running = running;
            let result = disconnect(&data_dir, &entry);
            if let Err(err) = &result {
                log::error!("tray: remove: {err}");
            }
            // After the pairing: no phone can sign it in again. Also when that
            // failed: it was asked for.
            let trouble = account.and_then(|account| sign_out(&data_dir, &account.id));
            let _ = tx.send(Event::Removed { run, failed: result.is_err().then_some(failed).or(trouble) });
        });
    }
}

/// Something went wrong on the way through the internet.
fn trouble(title: &str, connect: bool) -> Setup {
    Setup::Trouble { title: title.into(), line: "Check your internet connection, then try again.", connect }
}

/// No code without the internet: [`kind::OFFLINE`] on the setup's screen.
fn offline() -> Setup {
    let (title, line) = kind::OFFLINE.split_once(". ").unwrap_or((kind::OFFLINE, ""));
    Setup::Trouble { title: title.into(), line, connect: true }
}

/// Something on this computer went wrong.
const TRY_LATER: &str = "Try again in a moment. If it keeps failing, restart this computer.";

/// The name the person gave this computer, else its network name.
fn computer_name() -> String {
    #[cfg(target_os = "macos")]
    if let Ok(said) = terminal::process::background_command("/usr/sbin/scutil").args(["--get", "ComputerName"]).output() {
        let name = String::from_utf8_lossy(&said.stdout).trim().to_string();
        if said.status.success() && !name.is_empty() {
            return name;
        }
    }
    let host = api::users::hostname();
    host.strip_suffix(".local").map_or(host.clone(), str::to_string)
}

/// Signs `account` out; what to show when something of it stays.
fn sign_out(data_dir: &Path, account: &str) -> Option<Setup> {
    match runner::machine::sign_out(data_dir, account) {
        Ok(left) => left.map(Setup::Left),
        Err(err) => {
            log::error!("tray: sign out: {err}");
            Some(Setup::Trouble { title: "Couldn’t sign out".into(), line: TRY_LATER, connect: false })
        }
    }
}

/// Ends the pairing `entry`: its worker stops, with it the scan's window and
/// a sign-in that runs, and its identity is deleted.
fn disconnect(data_dir: &Path, entry: &Entry) -> Result<(), String> {
    match backends::unregister(data_dir, &entry.id) {
        Ok(_) => Ok(()),
        // Somebody else was faster.
        Err(_) if entry.config_str("device").is_some_and(|device| kind::disconnected(data_dir, device)) => Ok(()),
        Err(err) => Err(format!("{err:#}")),
    }
}

fn arc_entry(data_dir: &Path) -> Option<Entry> {
    let registry = Registry::load(data_dir).map_err(|err| log::warn!("tray: {err}")).ok()??;
    registry.backends.into_iter().find(|entry| entry.kind == "arc")
}

/// Which pairing: each has a key of its own.
fn pairing(data_dir: &Path) -> Option<String> {
    arc_entry(data_dir)?.config_str("device").map(str::to_string)
}

/// Whether an ARC is connected to this computer.
pub fn paired(data_dir: &Path) -> bool {
    arc_entry(data_dir).is_some()
}

/// The folder in the person's file manager. `token` brings it to the front
/// where a window needs one for that (arcOS).
fn open_folder(path: &Path, token: Option<&str>) -> std::io::Result<()> {
    let Some(token) = token else { return open::that_detached(path) };
    let mut last = Ok(());
    for mut open in open::commands(path) {
        open.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        match with_token(&mut open, token).spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
                return Ok(());
            }
            Err(e) => last = Err(e),
        }
    }
    last
}

fn with_token<'a>(command: &'a mut Command, token: &str) -> &'a mut Command {
    command.env("XDG_ACTIVATION_TOKEN", token).env("DESKTOP_STARTUP_ID", token)
}

fn on_arcos() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| desktops.split(':').any(|d| d == "Exponential"))
}

/// The ARC app opened on arcOS: the same window its panel opens, or the
/// ARC's page in Settings while none is connected.
fn open_on_arcos(data_dir: &Path) {
    let token = std::env::var("XDG_ACTIVATION_TOKEN").ok();
    match api::bus::arc_open(&api::bus::socket_path(data_dir), token) {
        Ok(Ok(())) => {}
        Ok(Err(why)) => {
            log::info!("tray: the ARC's window: {why}");
            open_arc_page();
        }
        Err(err) => {
            log::warn!("tray: the ARC's window: {err}");
            open_arc_page();
        }
    }
}

/// #AOS-2: on arcOS, asks its shell to open the ARC's page in Settings (the
/// daemon's `settings:arc`); `false` = not on arcOS, or no shell answers.
fn open_arc_page() -> bool {
    if !on_arcos() {
        return false;
    }
    #[cfg(unix)]
    {
        let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) else { return false };
        let path = Path::new(&dir).join(api::holder::URL_SOCKET);
        let Ok(sock) = std::os::unix::net::UnixDatagram::unbound() else { return false };
        sock.send_to(b"settings:arc", &path).map_err(|err| log::warn!("tray: open the ARC's page: {err}")).is_ok()
    }
    #[cfg(not(unix))]
    false
}

/// #AOS-2: the Agent page's ARC pairing (`runner::pages`), this tray's.
#[derive(Default)]
pub struct PagesArc {
    /// While somebody looks at a connected ARC.
    page: std::sync::Mutex<Option<page::ArcPage>>,
}

impl PagesArc {
    fn with<T>(&self, dir: &Path, then: impl FnOnce(&mut page::ArcPage) -> T) -> T {
        let mut page = self.page.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        then(page.get_or_insert_with(|| page::ArcPage::new(dir)))
    }
}

#[cfg(unix)]
impl runner::pages::ArcPairing for PagesArc {
    fn phone_sign_in(&self, dir: &Path) -> runner::pages::PhoneSignIn {
        let settings = arc_entry(dir).and_then(|entry| Settings::of(&entry, dir).ok());
        match settings.and_then(|settings| Here::load(settings.store.dir()).link) {
            Some(here::Link::Confirm) => runner::pages::PhoneSignIn::Confirm,
            _ => runner::pages::PhoneSignIn::None,
        }
    }

    fn paired(&self, dir: &Path) -> Option<String> {
        arc_entry(dir).map(|entry| entry.config_str("name").filter(|name| !name.is_empty()).unwrap_or("ARC").to_string())
    }

    fn page(&self, dir: &Path) -> Vec<Value> {
        self.with(dir, page::ArcPage::draw)
    }

    fn press(&self, dir: &Path, name: &str, context: &Value) -> Option<String> {
        self.with(dir, |page| page.press(name, context))
    }

    fn leave(&self) {
        *self.page.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }

    fn pair(&self, dir: &Path, stop: std::sync::mpsc::Receiver<()>, on_step: &mut dyn FnMut(runner::pages::ArcStep)) -> Result<String, String> {
        use runner::pages::ArcStep;
        let (stop_tx, stopped) = oneshot::channel::<()>();
        std::thread::spawn(move || {
            // A stop, or the page gone (the sender dropped).
            let _ = stop.recv();
            let _ = stop_tx.send(());
        });
        pair(dir, stopped, |progress| match progress {
            Progress::Waiting(waiting) => on_step(ArcStep::Code(waiting.link)),
            Progress::Scanned { phone } => on_step(ArcStep::Scanned(phone)),
            Progress::Compare { code, same } => on_step(ArcStep::Compare { code, answer: Box::new(move |matches| drop(same.send(matches))) }),
        })?;
        Ok(self.paired(dir).unwrap_or_else(|| "ARC".to_string()))
    }
}

fn pair(data_dir: &Path, stopped: oneshot::Receiver<()>, on_progress: impl FnMut(Progress)) -> Result<Offered, String> {
    let args = AddArgs { name: computer_name(), timeout: Duration::from_secs(u64::from(u32::MAX)), ..AddArgs::parse(&[])? };
    let stop = async {
        let _ = stopped.await;
    };
    let (config, answer) = kind::pair_new(data_dir, &args, stop, on_progress)?;
    // Newcomers keep it up to date without knowing there is something to update.
    if prefs::auto_update(data_dir).is_none() {
        prefs::set_auto_update(data_dir, true);
    }
    // A new phone (the old one is lost) takes the old one's place. Until it
    // scanned the code, nothing changed.
    if let Some(before) = arc_entry(data_dir) {
        let dir = data_dir.to_path_buf();
        // Gone from the list at once; its worker takes a moment to end.
        let id = before.id.clone();
        std::thread::spawn(move || {
            if let Err(err) = backends::unregister(&dir, &before.id) {
                log::error!("tray: remove the old pairing: {err:#}");
            }
        });
        let started = Instant::now();
        while arc_entry(data_dir).is_some_and(|entry| entry.id == id) && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let kind = super::arc::kind();
    backends::register(data_dir, &kind, config.clone(), None, AgentPolicy::default()).map_err(|err| {
        if let Some(device) = config["device"].as_str() {
            let _ = backend_arc::store::Store::of(data_dir, device).remove();
        }
        format!("{err:#}")
    })?;
    background::turn_on_if_off();
    Ok(if answer == device_registry::Answer::Computer { Offered::Clis } else { Offered::All })
}

/// The browser sign-in of `exponential login`. An account that is here by
/// then (the phone was faster) stays.
fn sign_in_exponential(data_dir: &Path, stop: &AtomicBool, page: &std::sync::Mutex<Option<String>>) -> anyhow::Result<()> {
    let client = AuthClient::new();
    let instance = api::login::default_instance();
    let grant = client.request_device_code(&instance).context("start the sign-in")?;
    let url = grant.verification_uri_complete.clone().unwrap_or_else(|| grant.verification_uri.clone());
    *page.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(url.clone());
    open::that_detached(url).context("open the browser")?;
    let stopped = || stop.load(Ordering::SeqCst);
    let token = client.wait_for_device(&instance, &grant, &stopped)?;
    match client.sign_in_computer(data_dir, &instance, &token, &stopped) {
        Ok(()) => backends::prepare_install(data_dir),
        Err(DeviceSignInError::AlreadySignedIn) => Ok(()),
        Err(err) => Err(err.into()),
    }
}

/// Claude's or Codex's own browser sign-in, with the program installed first
/// when it is missing. It lands in this computer's logins.
fn sign_in_agent(data_dir: &Path, agent: CodingAgent, stop: &AtomicBool, installed: impl Fn()) -> Result<(), String> {
    let settings = coding::Settings::load(&coding::Settings::default_path(data_dir));
    coding::managed_codex::ensure_for(&settings, data_dir, agent)?;
    let path = eagent::spawn::login_path();
    let tool = match agent {
        CodingAgent::Claude => eagent::detect::Tool::Claude,
        CodingAgent::Codex => eagent::detect::Tool::Codex,
    };
    let mut program = settings.resolved_path_for(agent);
    if !eagent::detect::check_tool(tool, &program, &path).ok {
        eagent::install::install(agent, &path)?;
        program = eagent::install::resolve_program(agent, &path);
    }
    installed();
    let (staging, env) = coding::agent_login::begin_login(data_dir, agent)?;
    let signed_in = (|| {
        let mut command = eagent::login::login_command(agent, program, false);
        if agent == CodingAgent::Codex {
            // With a browser right here it needs no code to type.
            command.args = vec!["login".to_string()];
        }
        command.env.push(env);
        let mut login = eagent::login::LocalLogin::spawn(agent, &command, &path).map_err(|err| err.to_string())?;
        let started = Instant::now();
        loop {
            // Answers a question on its screen; the link is in the browser.
            let _ = login.poll();
            if let Some(done) = login.try_wait().map_err(|err| err.to_string())? {
                return done.then_some(()).ok_or_else(|| "the sign-in ended without an account".to_string());
            }
            if stop.load(Ordering::SeqCst) || started.elapsed() > SIGN_IN {
                return Err("stopped".to_string());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    })();
    match signed_in {
        Ok(()) => coding::agent_login::commit_login(&settings, data_dir, agent, &staging, None).map(drop),
        Err(err) => {
            coding::agent_login::abandon_login(agent, &staging);
            Err(err)
        }
    }
}
