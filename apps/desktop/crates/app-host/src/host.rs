//! One app running for one screen: its rows read through [`Io`] (the
//! computer's Exponential sign-in), its face worked out, its save action run
//! by the engine and committed once.
//!
//! The caller owns the thread: [`Running::tap`] and friends only change the
//! screen and say what to do; [`Running::perform`] does it (it blocks on
//! Exponential). Send [`Running::messages`] after each, so "Wird
//! gespeichert…" shows before the save goes out.

use serde_json::Value;

use crate::count::{Done, Job};
use crate::face::{Face, Inputs};
use crate::run::{self, Refused};
use crate::screen::{Do, HoursScreen, Phase};

/// One of the user's apps, as Exponential lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRef {
    /// The apps row.
    pub id: String,
    /// The package id (`express.id`), what a face names.
    pub package: String,
    pub slug: String,
    pub team_id: String,
    /// The team's name, as the phone shows it.
    pub team: String,
    pub name: String,
    /// The published version members run; `None` = never published.
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IoError {
    /// Exponential can't be reached; nothing was done.
    Unreachable(String),
    /// Exponential said no; nothing was done.
    Refused(String),
    /// It may have been done (the answer was lost).
    Unclear(String),
}

/// Exponential as the host needs it, with the computer's sign-in.
pub trait Io: Send {
    /// The user's apps that are published.
    fn apps(&self) -> Result<Vec<AppRef>, IoError>;
    /// The published format 7 package (`{format, version, id, body, …}`).
    fn envelope(&self, app: &AppRef) -> Result<Value, IoError>;
    /// Every row of these kinds the user can read: `{id, kind, data,
    /// createdAt?, authorId?}`. Only as `me`, whom the screen shows them to:
    /// refused when somebody else is signed in by now.
    fn rows(&self, app: &AppRef, me: &str, kinds: &[String]) -> Result<Vec<Value>, IoError>;
    /// One action's writes as one transaction; `write_id` lands it once.
    /// Only as `me`, who pressed: refused when somebody else is signed in by
    /// now.
    fn commit(&self, app: &AppRef, me: &str, writes: &[Value], write_id: &str) -> Result<(), IoError>;
}

/// The computer's local date and time.
pub trait Clock: Send {
    fn now_ms(&self) -> i64;
    /// `YYYY-MM-DD`.
    fn today(&self) -> String;
}

pub struct LocalClock;

impl Clock for LocalClock {
    fn now_ms(&self) -> i64 {
        chrono::Utc::now().timestamp_millis()
    }
    fn today(&self) -> String {
        chrono::Local::now().format("%Y-%m-%d").to_string()
    }
}

/// What a tap on an app's screen did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    /// It fired this event.
    Event(String),
    /// It wrote this into the screen's data.
    Set { path: String, value: Value },
    /// It calls this function.
    Call { name: String, args: Value },
}

/// An app on one ARC, however it draws itself. [`Self::press`] and
/// [`Self::back`] only change the screen and say what to do,
/// [`Self::perform`] does it (it blocks on Exponential) and says what
/// follows. Send [`Self::messages`], the whole screen, after each.
pub trait Shown {
    fn app(&self) -> &AppRef;
    fn phase(&self) -> Phase;
    fn press(&mut self, clock: &dyn Clock, press: Press) -> Option<Do>;
    /// The orange key where no button on the screen runs an action.
    fn key(&mut self) -> Option<Do> {
        None
    }
    fn back(&mut self) -> Option<Do>;
    fn perform(&mut self, io: &dyn Io, clock: &dyn Clock, todo: Do) -> Option<Do>;
    fn messages(&mut self) -> Vec<Value>;

    /// Whether `press` is one of many ("+1"): never taken for another try.
    fn counts(&self, _press: &Press) -> bool {
        false
    }
    /// The functions whose every press counts, for the ARC (it sends each at
    /// once, `MicroSurface::set_repeat`).
    fn repeats(&self) -> Vec<String> {
        Vec::new()
    }
    /// What to do next beside the screen, one at a time; `due` = time to
    /// read the rows again. [`Self::finished`] takes what came of it.
    fn job(&mut self, _due: bool) -> Option<Job> {
        None
    }
    fn finished(&mut self, _clock: &dyn Clock, _done: Done) {}
    /// The presses that haven't landed.
    fn unfinished(&self) -> usize {
        0
    }
    /// They wait for the person ("Try again").
    fn waits(&self) -> bool {
        false
    }
}

/// One app with a face on one screen.
pub struct Running {
    pub app: AppRef,
    face: Face,
    me: String,
    envelope: Option<Value>,
    rows: Vec<Value>,
    screen: HoursScreen,
    device: String,
}

impl Running {
    /// The screen starts as "loading": [`Self::perform`] its [`Do::Load`].
    pub fn new(app: AppRef, face: Face, me: &str, surface: &str, device: &str) -> (Running, Do) {
        let screen = HoursScreen::new(surface, &face.title);
        let running = Running {
            app,
            face,
            me: me.into(),
            envelope: None,
            rows: Vec::new(),
            screen,
            device: device.into(),
        };
        (running, Do::Load)
    }

    pub fn screen(&self) -> &HoursScreen {
        &self.screen
    }

    /// What to send to bring the screen up to date.
    pub fn messages(&mut self) -> Vec<Value> {
        self.screen.messages()
    }

    /// The screen comes back (reconnect, shown again): whole next time.
    pub fn reset(&mut self) {
        self.screen.reset();
    }

    /// A tap's event. What is left stays as stored while the hours are
    /// edited: it changes only once a save is confirmed.
    pub fn tap(&mut self, _clock: &dyn Clock, name: &str) -> Option<Do> {
        self.screen.tap(name)
    }

    pub fn key_save(&mut self) -> Option<Do> {
        self.screen.key_save()
    }

    pub fn back(&mut self) -> Option<Do> {
        self.screen.back()
    }

    fn inputs<'a>(&'a self, clock: &dyn Clock, today: &'a str) -> Inputs<'a> {
        Inputs {
            rows: &self.rows,
            me: &self.me,
            today,
            now_ms: clock.now_ms() as f64,
        }
    }

    /// What is left at the hours stored.
    fn figure(&mut self, clock: &dyn Clock) {
        let today = clock.today();
        let hours = None;
        if let Ok(f) = self.face.figures(&self.inputs(clock, &today), hours) {
            self.screen.remaining(f.remaining);
        }
    }

    /// Does `todo` (blocks on Exponential). Returns what follows: a load
    /// after a save, or nothing.
    pub fn perform(&mut self, io: &dyn Io, clock: &dyn Clock, todo: Do) -> Option<Do> {
        match todo {
            Do::Load => {
                self.load(io, clock);
                None
            }
            Do::Save { hours, write_id } => self.save(io, clock, hours, &write_id),
            Do::Close | Do::Run { .. } => None,
        }
    }

    fn load(&mut self, io: &dyn Io, clock: &dyn Clock) {
        let read = || -> Result<(Value, Vec<Value>), IoError> {
            let envelope = match &self.envelope {
                Some(e) => e.clone(),
                None => io.envelope(&self.app)?,
            };
            Ok((envelope, io.rows(&self.app, &self.me, &self.face.kinds())?))
        };
        match read() {
            Ok((envelope, rows)) => {
                self.envelope = Some(envelope);
                self.rows = rows;
                let today = clock.today();
                let i = self.inputs(clock, &today);
                let stored = self.face.recorded(&i);
                match stored {
                    Ok(stored) => {
                        self.screen.loaded(stored, 0.0);
                        // What is left at the hours shown (an edit may stay).
                        self.figure(clock);
                    }
                    Err(e) => {
                        log::warn!("apps: {}: {e}", self.app.package);
                        self.screen.offline();
                    }
                }
            }
            Err(e) => {
                log::info!("apps: {}: reading failed: {}", self.app.package, kind(&e));
                self.screen.offline();
            }
        }
    }

    fn save(&mut self, io: &dyn Io, clock: &dyn Clock, hours: f64, write_id: &str) -> Option<Do> {
        // Fresh rows: the action works on what is stored now.
        match io.rows(&self.app, &self.me, &self.face.kinds()) {
            Ok(rows) => self.rows = rows,
            Err(e) => {
                log::info!("apps: {}: reading before a save failed: {}", self.app.package, kind(&e));
                self.screen.refused();
                return None;
            }
        }
        let Some(envelope) = self.envelope.clone() else {
            self.screen.refused();
            return None;
        };
        let today = clock.today();
        let args = match self.face.save_args(&self.inputs(clock, &today), hours) {
            Ok(a) => a,
            Err(e) => {
                log::warn!("apps: {}: {e}", self.app.package);
                self.screen.refused();
                return None;
            }
        };
        // The engine takes 32 random bytes.
        let rand = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        let writes = match run::plan(&self.app.id, &envelope, &self.rows, &self.face.save.action, &args, clock.now_ms(), &rand, &self.device) {
            Ok(w) => w,
            Err(Refused::App(_)) => {
                // The app's own message can carry its data: not logged.
                log::info!("apps: {}: the app refused the save", self.app.package);
                self.screen.refused();
                return None;
            }
            Err(Refused::Host(e)) => {
                log::warn!("apps: {}: {e}", self.app.package);
                self.screen.refused();
                return None;
            }
        };
        if writes.is_empty() {
            return Some(self.screen.saved());
        }
        match io.commit(&self.app, &self.me, &writes, write_id) {
            Ok(()) => {
                log::info!("apps: {}: saved ({} writes)", self.app.package, writes.len());
                Some(self.screen.saved())
            }
            Err(IoError::Unclear(_)) => {
                log::info!("apps: {}: a save's answer was lost; reading again", self.app.package);
                Some(self.screen.lost())
            }
            Err(e) => {
                log::info!("apps: {}: the save didn't land: {}", self.app.package, kind(&e));
                self.screen.refused();
                None
            }
        }
    }
}

impl Shown for Running {
    fn app(&self) -> &AppRef {
        &self.app
    }
    fn phase(&self) -> Phase {
        self.screen.phase()
    }
    fn press(&mut self, clock: &dyn Clock, press: Press) -> Option<Do> {
        match press {
            Press::Event(name) => self.tap(clock, &name),
            _ => None,
        }
    }
    fn key(&mut self) -> Option<Do> {
        self.key_save()
    }
    fn back(&mut self) -> Option<Do> {
        Running::back(self)
    }
    fn perform(&mut self, io: &dyn Io, clock: &dyn Clock, todo: Do) -> Option<Do> {
        Running::perform(self, io, clock, todo)
    }
    fn messages(&mut self) -> Vec<Value> {
        self.reset();
        Running::messages(self)
    }
}

fn kind(e: &IoError) -> &'static str {
    match e {
        IoError::Unreachable(_) => "unreachable",
        IoError::Refused(_) => "refused",
        IoError::Unclear(_) => "no answer",
    }
}
