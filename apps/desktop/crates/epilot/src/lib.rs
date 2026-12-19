//! EXP-1273: computer use for coding runs, FOREGROUND only, on a thin
//! backend of our own ([`backend`]): the agent drives the person's real
//! pointer and keyboard through the OS input APIs (XTest, CGEvent,
//! SendInput; on eDE the compositor's `ede-protocol`, #EDE-23), sees the
//! screen as a fitted screenshot ([`tools`]), and the
//! person's own input is locked while it works (XInput2 slave grabs, a
//! CGEventTap, low-level hooks) with Esc as the abort ([`host`]). No
//! background mode, no second pointer, no accessibility tree: pixels only.
//!
//! The host process (the IDE or the `exponential` daemon) serves ONE
//! loopback MCP endpoint ([`server`]); the launcher hands a run a [`Grant`]
//! when the device's Computer use switch is on. Unrestricted by decision:
//! the switch is the one gate.
//!
//! gpui-free: the IDE's banner ("Computer use in progress · Esc to abort")
//! follows [`set_presence_observer`]; a host without one (the daemon) says
//! it with a system notification ([`notice`], #EDE-69). #EXP-2842: every
//! call on the person's screen waits until the banner is on it.

mod ax;
mod backend;
mod hearing;
mod host;
mod keys;
mod notice;
mod screen_run;
mod server;
mod tools;

pub use host::Banner;
// The eDE VM checks; their helpers exist on Linux only.
#[cfg(all(test, target_os = "linux"))]
mod vm_run;
pub mod work_screen;
pub mod visible;

/// #ERR-29: every `log` record of a test binary (one logger per process):
/// only an `error!` becomes a GlitchTip event, so the tests of a dead end
/// look for one (here and in epilot-screen's).
#[cfg(any(test, feature = "test-support"))]
pub mod log_capture {
    use std::sync::{Mutex, Once};
    use std::thread::ThreadId;

    static RECORDS: Mutex<Vec<(ThreadId, log::Level, String)>> = Mutex::new(Vec::new());

    struct Capture;

    impl log::Log for Capture {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }

        fn log(&self, record: &log::Record) {
            RECORDS.lock().unwrap_or_else(|e| e.into_inner()).push((std::thread::current().id(), record.level(), record.args().to_string()));
        }

        fn flush(&self) {}
    }

    pub fn start() {
        static START: Once = Once::new();
        START.call_once(|| {
            let _ = log::set_logger(&Capture);
            log::set_max_level(log::LevelFilter::Trace);
        });
    }

    /// Every record so far, of every thread (and test) of the binary.
    pub fn records() -> Vec<(log::Level, String)> {
        RECORDS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(_, level, text)| (*level, text.clone())).collect()
    }

    /// Whether THIS thread logged an error with exactly this text (tests
    /// run as threads of one binary: another test's record never counts).
    pub fn error_logged(message: &str) -> bool {
        let here = std::thread::current().id();
        RECORDS.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(thread, level, text)| *thread == here && *level == log::Level::Error && text == message)
    }

    /// [`error_logged`] for an error another thread logs (a reader, a lock
    /// thread): any thread's, so its text must be the test's alone.
    pub fn error_logged_anywhere(message: &str) -> bool {
        records().iter().any(|(level, text)| *level == log::Level::Error && text == message)
    }
}

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

pub use server::SERVER_NAME;

/// The env var the run's token rides in; the MCP config only ever says
/// `Bearer ${EXP_COMPUTER_TOKEN}`.
pub const TOKEN_ENV: &str = "EXP_COMPUTER_TOKEN";

/// What a run needs to reach the endpoint. #EXP-2805: `url` is the host's
/// LOCAL endpoint (`unix:<socket>`, [`emcp::local`]) on Linux and macOS: the
/// run's config names [`emcp::local::run_endpoint`] (Linux: loopback with no
/// header; macOS: the `__mcp-bridge` relay), and `token` stays in this process
/// (code mode's in-process upstream); never in the agent's env. Windows:
/// the loopback URL and the token as before.
#[derive(Clone, PartialEq, Eq)]
pub struct Grant {
    pub url: String,
    pub token: String,
}

impl std::fmt::Debug for Grant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Grant({}, <redacted>)", self.url)
    }
}

/// Whether this machine can do computer use right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    /// An OS permission the person has to grant; the text names it.
    MissingPermission(String),
    /// Nothing to drive here (a display-less box, a Wayland session other
    /// than eDE, an eDE session without its control socket).
    Unsupported(String),
}

/// One OS permission computer use needs on this machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// macOS Screen Recording.
    ScreenRecording,
    /// macOS Accessibility.
    Accessibility,
}

impl Permission {
    /// The wire key (`device-doctor.json` labels).
    pub fn key(self) -> &'static str {
        match self {
            Permission::ScreenRecording => "screen_recording",
            Permission::Accessibility => "accessibility",
        }
    }
}

/// A rectangle of the screen in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// EXP-1273: where the IDE's banner goes on X11. The toolkit's X11 display
/// is the whole X screen (every monitor side by side) in logical pixels,
/// so centring on it lands on the seam between two monitors; the primary
/// monitor and the panel-free work area come from the server instead, in
/// physical pixels, and [`ScreenLayout::banner_origin`] scales them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenLayout {
    /// The root's size (all monitors).
    pub root: (u32, u32),
    /// The primary monitor.
    pub primary: ScreenRect,
    /// What the panels leave of the root (`_NET_WORKAREA`), when published.
    pub work_area: Option<ScreenRect>,
}

impl ScreenLayout {
    /// The top-left of a `width` x `height` (logical) banner floating
    /// `gap` above the bottom centre of the primary monitor's visible
    /// area, in the toolkit's logical pixels, given the root's logical
    /// width (its physical width over the scale factor). `None` when the
    /// numbers make no sense.
    pub fn banner_origin(&self, logical_root_width: f32, width: f32, height: f32, gap: f32) -> Option<(f32, f32)> {
        if logical_root_width <= 0. || self.root.0 == 0 {
            return None;
        }
        let scale = self.root.0 as f32 / logical_root_width;
        let primary = self.primary;
        let mut bottom = primary.y + primary.height as i32;
        if let Some(area) = self.work_area {
            let area_bottom = area.y + area.height as i32;
            if area_bottom > primary.y && area_bottom < bottom {
                bottom = area_bottom;
            }
        }
        let x = (primary.x as f32 + (primary.width as f32 - width * scale) / 2.) / scale;
        let y = bottom as f32 / scale - height - gap;
        Some((x, y))
    }

    /// The primary monitor's width in the toolkit's logical pixels (the
    /// room the banner may take, EXP-1372). `None` when the numbers make
    /// no sense.
    pub fn primary_logical_width(&self, logical_root_width: f32) -> Option<f32> {
        if logical_root_width <= 0. || self.root.0 == 0 {
            return None;
        }
        Some(self.primary.width as f32 * logical_root_width / self.root.0 as f32)
    }
}

/// The screen layout the banner is placed by (X11 only; `None` elsewhere
/// and without a display).
pub fn screen_layout() -> Option<ScreenLayout> {
    #[cfg(target_os = "linux")]
    {
        backend::screen_layout()
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

struct Live {
    server: emcp::Server,
    host: Arc<host::Hosts>,
}

/// The process-wide endpoint, started on the first grant. An `Err` (no free
/// port) is remembered: it will not change under a running process.
static LIVE: OnceLock<Result<Live, String>> = OnceLock::new();

fn live() -> Result<&'static Live, String> {
    LIVE.get_or_init(|| {
        let host = Arc::new(host::Hosts::default());
        let server = server::serve(host.clone())?;
        log::info!("[computer] serving computer use on {}", server.url());
        host.set_presence(PRESENCE.get().cloned().unwrap_or_else(notice::presence));
        Ok(Live { server, host })
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// #FEED-313: why computer use could not run for a session, as its last
/// call (or its launch) said; a call that works clears it.
static CANNOT_RUN: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn cannot_run_map() -> std::sync::MutexGuard<'static, BTreeMap<String, String>> {
    CANNOT_RUN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// #FEED-313: computer use cannot run for `session_id` now, and why (the
/// launcher's answer, or a call the screen refused); `None` = it ran.
pub fn note_cannot_run(session_id: &str, reason: Option<&str>) {
    match reason {
        Some(reason) => cannot_run_map().insert(session_id.to_string(), reason.to_string()),
        None => cannot_run_map().remove(session_id),
    };
}

/// #FEED-313: why computer use could not run for `session_id`, when that is
/// how its last try went: what its end says when the agent says nothing.
pub fn cannot_run(session_id: &str) -> Option<String> {
    cannot_run_map().get(session_id).cloned()
}

/// The IDE's banner, registered before the endpoint exists.
static PRESENCE: OnceLock<host::Presence> = OnceLock::new();

/// NEW-59: one display as the device reports it (`doctor.displays`) and as
/// the overlay and the banner place by: its stable `id` (#FEED-161, the
/// stored Work screen value), the 1-based `number` in the OS's order
/// (list_windows' index + 1, the label only), the rect in the OS's screen
/// units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Display {
    pub id: String,
    pub number: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

/// NEW-59: the screen as the work-screen rules read it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenState {
    pub displays: Vec<Display>,
    /// 0-based indexes of the displays holding a fullscreen window.
    pub fullscreen: Vec<usize>,
    /// 0-based indexes agents may drive ([`work_screen::work_displays`]).
    pub work: Vec<usize>,
}

/// NEW-59: the device's Work screen setting (`launch_defaults.computerUseDisplayId`,
/// the picked [`Display::id`]; `None` = Auto). The hub resolves it to the
/// display carrying that id on every call (#FEED-161).
///
/// #EXP-1514: `Some("space")` (Agent space only) restricts DRIVING: a
/// person run's hold is released at once (on a thread of its own, after
/// the driving call in flight) and every later seat call is refused
/// `spaceOnly`; the voice overlay reads it as Auto. #EXP-2818: screen
/// memory keeps nothing and reads nothing under it ([`screen_capture`]).
pub fn set_work_display(id: Option<String>) {
    let space_only = id.as_deref() == Some(work_screen::SPACE_PICK);
    let was = work_screen::picked(backend::Target::Person).as_deref() == Some(work_screen::SPACE_PICK);
    work_screen::set_picked(backend::Target::Person, id);
    // #EXP-2804: Exponential Desktop's compositor enforces it too.
    if space_only != was {
        // One at a time, each sending the value as it is when it runs, so
        // two quick changes never land in the wrong order.
        static TELLING: Mutex<()> = Mutex::new(());
        let _ = std::thread::Builder::new().name("computer-use-space-only".into()).spawn(|| {
            let _one = TELLING.lock().unwrap_or_else(|p| p.into_inner());
            backend::set_space_only(work_display().as_deref() == Some(work_screen::SPACE_PICK));
        });
    }
    if space_only {
        if let Some(Ok(live)) = LIVE.get() {
            let host = live.host.clone();
            let _ = std::thread::Builder::new().name("computer-use-release".into()).spawn(move || host.release_person_hold());
        }
    }
}

/// The Work screen setting as the hub reads it now ([`set_work_display`]).
pub fn work_display() -> Option<String> {
    work_screen::picked(backend::Target::Person)
}

/// #EXP-1919 SAME MONITOR (`work-screen.json` `pickCases`): the display a
/// stored Work screen pick names now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickedDisplay {
    /// The id it carries now: the pick to store.
    pub id: String,
    /// Its `base@connector` form, to hand back as `seen` next time; `None`
    /// = no connector tells it from a twin.
    pub seen: Option<String>,
}

/// #EXP-1919 SAME MONITOR: the connected display the stored pick names,
/// `seen` = the [`PickedDisplay::seen`] kept from the last call for this
/// pick. A display's id changes form when its twin connects or goes; this
/// follows the monitor (its connector), never the order. `None` = not
/// connected (or no display to read).
pub fn picked_display(stored: &str, seen: Option<&str>) -> Option<PickedDisplay> {
    work_screen::pick_now(stored, seen)
}

/// #FEED-164 TWINS UPGRADE (`work-screen.json` `legacyIdCases`): the id
/// among `ids` (the reported displays, in order) a stored Work screen pick
/// names: itself, or for an id stored before twins carried their connector
/// (`base`, `base#n`) the twin the old scheme named; `None` = not connected.
pub fn picked_display_id<'a>(ids: &[&'a str], stored: &str) -> Option<&'a str> {
    work_screen::picked_index(ids, stored).map(|index| ids[index])
}

/// NEW-59: the displays for the doctor (`doctor.displays`). Empty without a
/// display (a server, Wayland) or when the backend does not open.
pub fn displays() -> Vec<Display> {
    work_screen::displays()
}

/// NEW-59: `display`'s size in physical pixels (the doctor's `displays`
/// and the Work screen labels): macOS reports [`Display`] in points and eDE
/// in logical units, so a Retina panel or a scaled output reads its native
/// pixels here; elsewhere the rect already is pixels.
pub fn pixel_size(display: &Display) -> (u32, u32) {
    backend::pixel_size(display.x, display.y, display.width, display.height)
}

/// NEW-58: the focused window as screen memory reads it: the owning app
/// (its name and, where the OS names it cheaply, its id: the macOS bundle
/// id), its title, the 1-based display it overlaps most (#FEED-161; the
/// [`displays`] order) and its rect within that display in PHYSICAL pixels (the frame's
/// own pixels), clipped to the display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusedWindow {
    pub app: String,
    /// The app's id (macOS bundle id); `None` where the OS has none to hand.
    pub app_id: Option<String>,
    pub title: String,
    pub display: u32,
    pub rect: ScreenRect,
}

/// NEW-58: the top window of one display (the first of the window list
/// that overlaps it most).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopWindow {
    /// 1-based.
    pub display: u32,
    pub app: String,
    /// The app's id (macOS bundle id), like [`FocusedWindow::app_id`]; the
    /// denylist matches it (#FEED-164).
    pub app_id: Option<String>,
    pub title: String,
}

/// NEW-58: what screen memory reads on every poll, from ONE window-list
/// read: the focused window (`None` = the focus is on no listed window or
/// off every display), the work displays (1-based,
/// [`work_screen::work_displays`]) and each display's top window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScreenView {
    pub focused: Option<FocusedWindow>,
    pub work: Vec<u32>,
    pub tops: Vec<TopWindow>,
}

/// NEW-58: the screen as screen memory reads it now; `None` without a
/// display or a window list (Wayland, a refused list). One window-list read
/// (a few ms; [`visible::screen_look`]'s, the ONE display cache, dropped
/// when the monitor set changes).
pub fn screen_view() -> Option<ScreenView> {
    visible::screen_look().map(|look| look.view)
}

/// NEW-59: the displays, their fullscreen windows and the work displays now;
/// `None` without a display. Reads the OS (a few ms): call it when the
/// overlay opens, not per frame.
pub fn screen_state() -> Option<ScreenState> {
    work_screen::screen_state()
}

/// NEW-59: the display the computer-use banner floats on: the engaged run's
/// current display (the work screen), else `None` (the primary).
pub fn banner_display() -> Option<Display> {
    work_screen::banner_display(backend::Target::Person)
}

/// #EXP-1916: that display's 0-based index, or `None`; a plain read (no OS
/// call), so the banner's owner can watch it for the run moving to another
/// display while the hold lasts.
pub fn banner_index() -> Option<usize> {
    work_screen::banner_index(backend::Target::Person)
}

/// Admit the run `session_id`; a grant it held before stops working.
/// `label` is what the banner shows for the run (the issue's identifier,
/// the action's name).
pub fn grant(session_id: &str, label: &str) -> Result<Grant, String> {
    if let Some(reason) = backend::unsupported() {
        return Err(reason);
    }
    let id = emcp::SessionId::new(session_id).map_err(|err| err.to_string())?;
    let live = live()?;
    let url = endpoint(&live.server)?;
    live.host.admit(id.as_str(), backend::Target::Person);
    Ok(Grant { url, token: mint(&live.server, &id, label).into() })
}

/// #EXP-2805: the grant's URL: the LOCAL endpoint (`unix:<socket>`; the
/// run's own process tree reaches the server, never a bearer) wherever
/// there is one; Windows keeps the loopback URL, where any
/// program of the person's can already drive the screen itself.
fn endpoint(server: &emcp::Server) -> Result<String, String> {
    match emcp::local::supported() {
        true => server.local_url(),
        false => Ok(server.url().to_string()),
    }
}

/// The run's token for [`endpoint`]: a local grant (the loopback listener
/// refuses it) wherever there is a local endpoint.
fn mint(server: &emcp::Server, id: &emcp::SessionId, label: &str) -> emcp::Token {
    match emcp::local::supported() {
        true => server.grant_local(id, label),
        false => server.grant(id, label),
    }
}

/// #EXP-1514: whether this desktop gives a run an agent space of its own
/// now ([`space_offer`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpaceOffer {
    /// Exponential Desktop says a space is ready.
    Offered,
    /// A stable no, and why.
    No(SpaceBlock),
    /// Exponential Desktop did not answer (yet). Never the person's screen:
    /// a run admitted on it asks again at its first call and makes no
    /// space unless the answer is ready.
    Unknown,
}

/// Why [`SpaceOffer::No`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpaceBlock {
    /// Not Exponential Desktop (another desktop, macOS, Windows).
    NotDesktop,
    /// An Exponential Desktop that cannot say a space is ready (eDE 0.2.29
    /// and before, which already say `spaces`).
    OlderDesktop,
    /// No space here (no systemd user manager, a space whose session did
    /// not start, a token that cannot mint): the cause, for the log and
    /// `exponential doctor`.
    Unavailable(String),
    /// Apps do not start in a space on this graphics driver.
    Driver,
}

/// #EXP-1514: whether this desktop offers a run an agent space now. Read
/// from a cache, never waiting on the desktop (the heartbeat and the IDE's
/// foreground may call it): an answer older than a few seconds is
/// refreshed on a thread of its own. No answer (none yet, or none in time)
/// is [`SpaceOffer::Unknown`], never [`SpaceBlock::OlderDesktop`]
/// (#EXP-2065): only a desktop that answers without `space-readiness` is
/// older.
pub fn space_offer() -> SpaceOffer {
    backend::space_offer()
}

/// #EXP-2065: [`space_offer`] for a launch placing its run: the cache's
/// real answer while fresh, else the desktop asked now (up to a few
/// seconds). A cached timeout or an empty cache is never the answer.
pub fn space_offer_now() -> SpaceOffer {
    backend::space_offer_now()
}

/// #EXP-1514: [`space_offer`] for a process that asks once and ends
/// (`exponential doctor`): it waits up to `within` for the desktop's first
/// answer instead of reading an empty cache. Never on a host's beat.
pub fn space_offer_settled(within: std::time::Duration) -> SpaceOffer {
    backend::space_offer_settled(within)
}

/// #EDE-340: whether the desktop's last answer to [`space_offer`] said that
/// programs in an agent space can signal (end) the person's apps here. Read
/// from its cache, never asked.
pub fn space_signals_open() -> bool {
    backend::space_signals_open()
}

/// #EDE-126: admit the run `session_id` into an agent space of its own
/// (eDE): it drives that space and nothing of the person's. No round trip
/// (#EXP-1514): its first call asks the desktop, and a desktop that does
/// not say a space is ready answers that call with why, never the person's
/// seat. `Err` = not Exponential Desktop.
///
/// #EXP-1514 (D 5): the space is the SESSION's and the host keeps it: the
/// session's next run drives the same space, with what ran in it.
/// `had_space` = the host's run record says the session had a space
/// ([`set_space_made_observer`]): a first call that then finds none says
/// it is new and empty; a session that never had one gets its first one
/// silently.
pub fn grant_space(session_id: &str, label: &str, had_space: bool) -> Result<Grant, String> {
    if !backend::makes_spaces() {
        return Err("Agent spaces need Exponential Desktop.".to_string());
    }
    let id = emcp::SessionId::new(session_id).map_err(|err| err.to_string())?;
    let live = live()?;
    let url = endpoint(&live.server)?;
    backend::admit_space(id.as_str(), had_space);
    live.host.admit_space(id.as_str(), false);
    Ok(Grant { url, token: mint(&live.server, &id, label).into() })
}

/// #EXP-2804: [`grant_space`] for a run whose turns START on the person's
/// screen (the device's Work screen is a display, and the desktop offers
/// a space): its calls go to the person's screen until it moves to its
/// space (`use_screen`), and each turn starts there again. Its space is
/// made on its first call there, as for every space run.
pub fn grant_space_from_person(session_id: &str, label: &str, had_space: bool) -> Result<Grant, String> {
    if !backend::makes_spaces() {
        return Err("Agent spaces need Exponential Desktop.".to_string());
    }
    let id = emcp::SessionId::new(session_id).map_err(|err| err.to_string())?;
    let live = live()?;
    let url = endpoint(&live.server)?;
    backend::admit_space(id.as_str(), had_space);
    live.host.admit_space(id.as_str(), true);
    Ok(Grant { url, token: mint(&live.server, &id, label).into() })
}

/// #EXP-2804: `session_id`'s root session (its chat or agent
/// conversation; itself for a root), from its row: Exponential Desktop
/// pins it at the session's first run on the person's screen, and the
/// person's Stop takes the screen back from that whole tree.
pub fn set_run_root(session_id: &str, root_id: &str) {
    screen_run::set_root(session_id, root_id);
}

/// #EXP-2818: whether `session_id`'s turns can be SPOKEN ones, from its
/// launch brief: `Some(call)` = it is the member's private voice
/// conversation with their Assistant (`false`) or a call's own session of
/// it (`true`: spoken only while this process's microphone holds the call);
/// `None` = any other session. Told at every launch, whether or not Screen
/// memory is on and also in the background service: "Voice may read the
/// screen" binds a spoken turn of such a session wherever it runs. Its tree
/// is the one [`set_run_root`] named.
pub fn set_voice_session(session_id: &str, call: Option<bool>) {
    screen_run::set_talker(session_id, call);
}

pub use screen_run::Opener;

/// #EXP-2818: `session_id` lost the app's screen memory (`epilot-screen`'s
/// revoke): it reads no more, and its utterance marks are forgotten.
pub fn end_screen_memory_reader(session_id: &str) {
    if let Some(Ok(live)) = LIVE.get() {
        live.host.set_remembers(session_id, None);
    }
}

/// #EXP-2818: this device's microphone sent an utterance to `session_id`
/// (push to talk, the wake word) and the server stored it as the
/// `messages` row `message_id`: only the turn THAT row opens is a spoken
/// one. On Exponential Desktop a spoken turn of the screen-memory reader
/// uses the person's screen under "Voice may read the screen"
/// (`voiceScreenRead`: it sees, a tool that acts needs Computer use), and
/// with that permission off it reaches nothing there.
pub fn voice_said(session_id: &str, message_id: &str) {
    screen_run::voice_said(session_id, message_id);
}

/// #EXP-2888 (etalk voice.json SPOKEN MARK, THE TURN'S SCREEN): the
/// `messages` row `message_id` is handed to `session_id`'s run as a prompt;
/// `via` = the row's synced `via`, `person` = its `author_kind` is `user`
/// and it names no author session. Told by whoever hands rows to runs, in
/// EVERY process (the app, the CLI daemon), before the prompt reaches the
/// turn: a turn with an own prompt marked `voice` is a spoken one (its
/// screen falls under "Voice may read the screen"), one marked `arc` gets
/// the person's screen only with both permissions and never just sees. A
/// typed row tells nothing.
pub fn prompt_row(session_id: &str, message_id: &str, via: Option<&str>, person: bool) {
    if let Some(mark) = screen_run::Mark::of(via, person) {
        screen_run::row_marked(session_id, message_id, mark);
    }
}

/// #EXP-2818: this process's voice pipeline is about to send an utterance
/// to `session_id` (`None` = the server makes the conversation): told at
/// SEND time, before any row exists, because only the pipeline knows that
/// the prompt is a spoken one. Until [`voice_said`] names its row (or
/// [`voice_unsent`] says it failed) a turn of that session whose row is not
/// known here counts as spoken, and a prompt of the person's own without a
/// row (the message that starts a run, a steer) is a spoken one if and
/// only if such an utterance waits for it.
pub fn voice_sending(session_id: Option<&str>) {
    screen_run::voice_sending(session_id);
}

/// #EXP-2818: that send failed: nothing waits for a turn.
pub fn voice_unsent(session_id: Option<&str>) {
    screen_run::voice_unsent(session_id);
}

/// #EXP-2818: `session_id` was handed the app's screen memory
/// (`epilot-screen`'s grant). `root_id` = the root session of its tree, from
/// its launch row: every read is checked for that tree
/// ([`screen_memory_gate`]), so a take-back of the tree stops each session
/// in it. `call` = a CALL's own session: it reads only while this process's
/// own microphone holds its call ([`voice_call_began`]); a call streamed in
/// or dialled out, a daemon's and one that is over read nothing, on every
/// desktop.
pub fn set_screen_memory_reader(session_id: &str, root_id: &str, call: bool) {
    // The hub comes up for it: a hub that cannot start reads nothing.
    let Ok(live) = live() else { return };
    live.host.set_remembers(session_id, Some(root_id));
    if call {
        live.host.set_call_reader(session_id);
    }
}

/// #EXP-2818: a call whose microphone is THIS device's own (never one
/// streamed in or dialled out) runs in `session_id`, its own session.
pub fn voice_call_began(session_id: &str) {
    screen_run::call_here(session_id, true);
}

/// #EXP-2818: this process's own microphone holds `session_id`'s call now.
pub fn voice_call_here(session_id: &str) -> bool {
    screen_run::call_is_here(session_id)
}

/// #EXP-2818: that call is over (hung up, failed, the app's end): its
/// session reads no more, and a spoken turn of it that still runs gets the
/// person's screen no more.
pub fn voice_call_ended(session_id: &str) {
    screen_run::voice_ended(Some(session_id));
    screen_run::call_here(session_id, false);
    // The desktop too: a call's end closes every running spoken turn here.
    if let Err(why) = closing_event(&mut backend::DesktopWire) {
        log::warn!("[voice] the desktop was not told that the call ended: {why}");
    }
}

/// #EXP-2818: listening on this device's microphone ended or changed
/// (Mute, voice off or moved, a call took the microphone, sign-out): a
/// spoken turn that still runs gets the person's screen no more, neither to
/// see nor to act, until it ends; it never becomes a typed turn. What is
/// said afterwards opens the NEXT turn as a spoken one again.
pub fn voice_over() {
    screen_run::voice_ended(None);
    if let Err(why) = closing_event(&mut backend::DesktopWire) {
        log::warn!("[voice] the desktop was not told that listening ended: {why}");
    }
}

/// #EXP-2818 (Voice listening): the person muted this app's microphone (the
/// tray's Mute), or unmuted it. Muted, the desktop is told this app
/// listens no more and stays so: every spoken or ARC turn that would see or
/// act on THIS desktop is closed, in whichever process it runs and wherever
/// it was heard, until the person unmutes. `Err` = the desktop could not be
/// told: the caller SHOWS it (Mute never fails silently). A desktop that
/// does not take this build for the app that hears the person refuses its
/// "listening": that is nothing the person did and is not an `Err`
/// ([`hearing::Hearing`]). Turns this process hosts are closed either way
/// ([`voice_over`]).
pub fn voice_muted(muted: bool) -> Result<(), String> {
    voice_muted_on(&mut backend::DesktopWire, muted)
}

fn voice_muted_on(wire: &mut dyn hearing::Wire, muted: bool) -> Result<(), String> {
    // This process's own latch first: whatever the desktop answers, the
    // spoken turns it hosts are closed.
    if muted {
        screen_run::voice_ended(None);
    }
    let said = hearing().muted(wire, muted);
    say_again();
    said
}

static HEARING: std::sync::LazyLock<std::sync::Mutex<hearing::Hearing>> = std::sync::LazyLock::new(Default::default);

fn hearing() -> std::sync::MutexGuard<'static, hearing::Hearing> {
    HEARING.lock().unwrap_or_else(|p| p.into_inner())
}

/// A closing event that is not Mute (voice off or moved, sign-out, a call's
/// end, a call taking the microphone): the desktop hears "not listening",
/// which moves its generation and ends what spoken turns hold, and then
/// "listening" again unless the person muted, so only turns that start
/// LATER get the screen.
fn closing_event(wire: &mut dyn hearing::Wire) -> Result<(), String> {
    let said = hearing().closing(wire);
    say_again();
    said
}

/// How often the standing state is said again (a restarted desktop
/// forgets it).
const HEARING_SAID_AGAIN: std::time::Duration = std::time::Duration::from_secs(5);

/// Once a desktop answered: the timer that says the standing state again.
/// One thread for the process's life; it says nothing for an undeclared
/// sender ([`hearing::Hearing::again`]).
fn say_again() {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if cfg!(test) || !hearing().reached || STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let timer = || {
        let mut failed: Option<String> = None;
        loop {
            std::thread::sleep(HEARING_SAID_AGAIN);
            // Said once per failure, not every five seconds.
            match hearing().again(&mut backend::DesktopWire) {
                Err(why) if failed.as_deref() != Some(why.as_str()) => {
                    log::warn!("[voice] the desktop was not told whether this app listens: {why}");
                    failed = Some(why);
                }
                Err(_) => {}
                Ok(()) => failed = None,
            }
        }
    };
    if std::thread::Builder::new().name("voice-listening".to_string()).spawn(timer).is_err() {
        STARTED.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// #EXP-2818: may `session_id` read the STORED screen (screen memory's
/// last ten minutes) now? `Err` = the refusal the agent reads; nothing was
/// read. Never a question to the person: on Exponential Desktop the
/// permission they gave the app once (`screenMemoryRead`), checked at the
/// desktop at this read for the session and its tree (the lock, "Agent
/// space only", a take-back in the tray and a withdrawal in Settings end
/// the reading at the next call); elsewhere the Screen memory switch is the
/// consent. A hub that cannot start = no.
pub fn screen_memory_gate(session_id: &str) -> Result<(), String> {
    let live = live()?;
    match live.host.memory_gate(session_id) {
        None => Ok(()),
        Some(refused) => Err(refused["content"][0]["text"].as_str().unwrap_or("The person's stored screen is closed to this session.").to_string()),
    }
}

/// #EXP-2818: what the app's own capture for Screen memory does now
/// ([`screen_capture`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenCapture {
    /// It keeps what is on the screen.
    Keep,
    /// Reading is not allowed (never, or withdrawn): nothing is kept, and
    /// what was kept goes.
    NoPermission,
    /// The Work screen is Agent space only: nothing is kept, and what was
    /// kept goes.
    SpaceOnly,
    /// The person stopped the reading in the tray: nothing NEW is kept.
    Stopped,
    /// The screen is locked: nothing NEW is kept.
    Locked,
    /// Nobody could say (the desktop gave no answer, the hub did not
    /// start): nothing NEW is kept, and nothing is forgotten for it.
    Unknown,
}

/// #EXP-2818: may the app's capture for Screen memory keep what is on the
/// screen now? The same verdict as a session's read: where nothing may be
/// read, nothing new is kept. What was kept is forgotten only on an ANSWER
/// that says so (never allowed, withdrawn, Agent space only): a desktop that
/// could not say and a hub that cannot start keep nothing new and forget
/// nothing ([`ScreenCapture::Unknown`]), so a restart of the desktop never
/// wipes what the person wanted kept. Reads stay closed meanwhile.
pub fn screen_capture() -> ScreenCapture {
    let Ok(live) = live() else { return ScreenCapture::Unknown };
    match live.host.capture_verdict() {
        Some(screen_run::Verdict::Allowed) => ScreenCapture::Keep,
        Some(screen_run::Verdict::NotAllowed | screen_run::Verdict::Withdrawn) => ScreenCapture::NoPermission,
        Some(screen_run::Verdict::SpaceOnly) => ScreenCapture::SpaceOnly,
        Some(screen_run::Verdict::TakenBack) => ScreenCapture::Stopped,
        Some(screen_run::Verdict::Locked) => ScreenCapture::Locked,
        None => ScreenCapture::Unknown,
    }
}

/// #EXP-2804: a prompt went into `session_id`'s turn, written by `opener`
/// (recorded with the turn; no permission depends on it).
pub fn turn_prompt(session_id: &str, opener: Opener) {
    turn_prompt_of(session_id, opener, None);
}

/// #EXP-2818: [`turn_prompt`] with the id of the `messages` row the prompt
/// is (`None` = no row: a run's seed, a steer): only the turn of a row
/// this device's microphone sent ([`voice_said`]) is a spoken turn.
pub fn turn_prompt_of(session_id: &str, opener: Opener, message_id: Option<&str>) {
    if let Some(Ok(live)) = LIVE.get() {
        live.host.turn_prompt_of(session_id, opener, message_id);
    }
}

/// The run ended: its token is dead, its call in flight stopped (this waits
/// for it to return, [`host::Host::end`]), its abort state gone, the lock
/// released when it was the last user. A person run's desktop grant is
/// revoked with it; a space run's space and kept grant stay with the host
/// for its session's next run (#EXP-1514, D 5): only [`close_space`], the
/// switch going off ([`shutdown`]) or the process's end close it.
pub fn revoke(session_id: &str) {
    // An id that breaks the id rule was never granted.
    if let (Some(Ok(live)), Ok(id)) = (LIVE.get(), emcp::SessionId::new(session_id)) {
        live.server.revoke(&id);
    }
}

/// The run's turn began (the person's next message): an Esc that aborted
/// it is answered, its calls work again. #EXP-1514 (D 10): while the turn
/// runs its kept space never gives way to a new one on a full desktop.
pub fn turn_started(session_id: &str) {
    if let Some(Ok(live)) = LIVE.get() {
        live.host.turn_started(session_id);
    }
    backend::turn(session_id, true);
}

/// #EDE-69: the person's Stop of the turn: the run's call in flight stops
/// like on Esc; its grant and the hold stay (the next turn works on).
pub fn turn_cancelled(session_id: &str) {
    if let Some(Ok(live)) = LIVE.get() {
        live.host.turn_cancelled(session_id);
    }
}

/// #EXP-1514 (D 10): the run's turn ended (the engine's turn signal, not
/// the session's busy flag, which a background task keeps on for hours):
/// its kept space may give way from now on.
pub fn turn_ended(session_id: &str) {
    // #EXP-2804: the turn's yes for the person's screen ends with it.
    if let Some(Ok(live)) = LIVE.get() {
        live.host.turn_ended(session_id);
    }
    backend::turn(session_id, false);
}

/// #EXP-1514 (rows 3, 14): the session's agent space closes now, whatever
/// grants keep it (`destroy_space`, then this host's revokes): the session
/// ended, was deleted or left this device, or its next run is a person
/// run. A space run of it makes no new space until its next grant. A no-op
/// where there are no spaces.
pub fn close_space(session_id: &str) {
    backend::close_space(session_id);
}

/// #EXP-1514: the sessions this host keeps an agent space for (its sweep
/// checks them against their rows).
pub fn kept_spaces() -> Vec<String> {
    backend::kept_spaces()
}

/// #EXP-1514: who hears that a session got its first agent space (the
/// host's run record keeps it as `had_space`, [`grant_space`]).
pub fn set_space_made_observer(observer: impl Fn(&str) + Send + Sync + 'static) {
    backend::set_space_made(Arc::new(observer));
}

/// #EXP-1514 (row 15): where a session is, as the host's rows say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionHere {
    /// Live on this device.
    Live,
    /// Ended, deleted, or on another device.
    Ended,
    /// Not known (yet): a row that is not there is this, never `Ended`.
    Unknown,
}

/// #EXP-1514 (row 15): [`adopt_spaces`]' second step.
#[must_use = "settle the adoption once the host's rows are in sync"]
pub struct Adoption(());

/// #EXP-1514 (row 15), at the host's start (the desktop app's, the
/// daemon's), in two steps. This one, at once: a grant for every agent
/// space whose session `registry` (the host's run registry, which outlives
/// a restart) lists, so nothing expires while the rows load; others are
/// left to their own grants. With the switch OFF those spaces are
/// destroyed instead and nothing is held. Then [`Adoption::settle`].
pub fn adopt_spaces(registry: &[String], switch_on: bool) -> Adoption {
    backend::hold_spaces(registry, switch_on);
    Adoption(())
}

impl Adoption {
    /// Once the host's rows are in sync: each held session as `here` says.
    /// `Live` = kept; `Ended` = destroyed, but only while `live_run` (the
    /// host-wide run registry, read right before) has no live run of it:
    /// the desktop app and the daemon are two devices on one machine, and
    /// one's stale row must not close a space the other's run drives;
    /// else, and `Unknown`, the hold goes and its own grants decide.
    pub fn settle(self, here: impl Fn(&str) -> SessionHere, live_run: impl Fn(&str) -> bool) {
        backend::settle_spaces(&here, &live_run);
    }
}

/// What the host does when the person's Esc aborts `session_id`'s computer
/// use: the engine's Cancel of the running turn. A run's grant precedes its
/// engine, so an endpoint that is not up yet has no run to hook: nothing
/// starts here.
pub fn on_abort(session_id: &str, hook: Arc<dyn Fn() + Send + Sync>) {
    if let Some(Ok(live)) = LIVE.get() {
        live.host.set_hook(session_id, hook);
    }
}

/// Who shows the banner (`computer-use-banner.json`): `Some` while a run
/// uses the person's screen (looking included, #EXP-2842; `holds` while
/// their input is held), `None` once it goes: the IDE's banner. Called at
/// once with the current state. The observer says whether the banner is
/// on screen ([`Banner::visible`]); until it does, no call reaches the
/// screen.
pub fn set_presence_observer(observer: impl Fn(Option<Banner>) + Send + Sync + 'static) {
    let presence: host::Presence = Arc::new(observer);
    if PRESENCE.set(presence.clone()).is_err() {
        log::warn!("[computer] a presence observer was already set");
        return;
    }
    match LIVE.get() {
        Some(Ok(live)) => live.host.set_presence(presence),
        _ => presence(None),
    }
}

/// Every OS permission computer use needs here and whether it is granted,
/// read WITHOUT prompting (the device doctor's rows). Empty where the OS
/// asks for none up front (Windows, X11).
pub fn permissions() -> Vec<(Permission, bool)> {
    backend::permissions()
}

fn readiness_of(permissions: &[(Permission, bool)]) -> Readiness {
    if let Some(reason) = backend::unsupported() {
        return Readiness::Unsupported(reason);
    }
    match permissions.iter().find(|(_, granted)| !granted) {
        Some((Permission::ScreenRecording, _)) => {
            Readiness::MissingPermission("Screen Recording is not granted.".to_string())
        }
        Some((Permission::Accessibility, _)) => {
            Readiness::MissingPermission("Accessibility is not granted.".to_string())
        }
        None => Readiness::Ready,
    }
}

/// #EDE-23: what drives the screen here: `eDE` (an eDE session, through
/// `ede-protocol`), `X11`, `macOS` or `Windows`; [`readiness`] says whether
/// it can.
pub fn backend_name() -> &'static str {
    backend::name()
}

/// Whether this machine can do computer use right now, without prompting
/// and without starting anything (the doctor line).
pub fn readiness() -> Readiness {
    readiness_of(&permissions())
}

/// The switch is on: ask the OS for every permission computer use needs NOW
/// (macOS Screen Recording + Accessibility) and prove the backend opens, so
/// nothing interrupts a run. Blocks while a dialog waits: off the UI
/// thread, see [`prepare_in_background`].
pub fn prepare() -> Readiness {
    let readiness = readiness_of(&backend::request_permissions());
    if readiness == Readiness::Ready {
        match backend::open(backend::Target::Person, None) {
            Ok(backend) => match backend.displays() {
                Ok(displays) => log::info!("[computer] computer use is ready on {} ({} display(s))", backend::name(), displays.len()),
                Err(reason) => log::warn!("[computer] the screen does not answer: {reason}"),
            },
            Err(reason) => log::warn!("[computer] {reason}"),
        }
    }
    readiness
}

/// [`prepare`] on its own thread, once at a time (a local toggle and its
/// synced echo must not stack two dialogs).
pub fn prepare_in_background() {
    static PREPARING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if PREPARING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        match prepare() {
            Readiness::Ready => {}
            Readiness::MissingPermission(reason) | Readiness::Unsupported(reason) => {
                log::warn!("[computer] computer use is not ready: {reason}")
            }
        }
        PREPARING.store(false, std::sync::atomic::Ordering::Release);
    });
}

/// #EXP-1920: the host process is about to exit (the IDE quits or restarts
/// for an update, the daemon stops). On X11 a selection lives in its
/// owner's process: a clipboard `paste_text` or `copy_selection` put back
/// for the person would go with us, so it is handed to the desktop's
/// clipboard manager first (the ICCCM `SAVE_TARGETS` request every toolkit
/// sends on exit); waits for the manager, about a second at most. Without
/// a clipboard manager nothing can keep it: it goes with the process, as
/// any app's does. A no-op elsewhere and when nothing was restored.
pub fn before_exit() {
    backend::before_exit();
}

/// The switch turned off: every run's grant ends, a call in flight stops
/// and the person's input is theirs again. Grants after this work again.
pub fn shutdown() {
    if let Some(Ok(live)) = LIVE.get() {
        live.server.revoke_all();
        live.host.shutdown();
    }
    backend::revoke_grant();
}

/// Whether an agent drives the screen right now (the person's input is
/// locked).
pub fn running() -> bool {
    matches!(LIVE.get(), Some(Ok(live)) if live.host.engaged())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_banner_centres_on_the_primary_monitor_above_the_panel() {
        // Two 5120x2880 monitors side by side at scale 2, a 60 px panel at
        // the bottom: the root is 10240x2880 physical, 5120 logical wide.
        let layout = ScreenLayout {
            root: (10240, 2880),
            primary: ScreenRect { x: 0, y: 0, width: 5120, height: 2880 },
            work_area: Some(ScreenRect { x: 0, y: 0, width: 10240, height: 2820 }),
        };
        let (x, y) = layout.banner_origin(5120., 560., 64., 16.).unwrap();
        assert_eq!((x, y), ((2560. - 560.) / 2., 2820. / 2. - 64. - 16.));
        // The primary on the right, no work area: its own bottom.
        let right = ScreenLayout {
            root: (10240, 2880),
            primary: ScreenRect { x: 5120, y: 0, width: 5120, height: 2880 },
            work_area: None,
        };
        assert_eq!(right.banner_origin(5120., 560., 64., 16.).unwrap(), (2560. + 1000., 1440. - 80.));
        // A work area that ends above the primary (a panel on another
        // monitor) is ignored; nonsense widths give nothing.
        let elsewhere = ScreenLayout { work_area: Some(ScreenRect { x: 0, y: -100, width: 1, height: 50 }), ..right };
        assert_eq!(elsewhere.banner_origin(5120., 560., 64., 16.), right.banner_origin(5120., 560., 64., 16.));
        assert_eq!(right.banner_origin(0., 560., 64., 16.), None);
    }

    #[test]
    fn the_banners_room_is_the_primary_monitor() {
        // EXP-1372: two 5K monitors at scale 2 = 2560 logical each, not
        // the 5120 of the whole X screen.
        let layout = ScreenLayout {
            root: (10240, 2880),
            primary: ScreenRect { x: 5120, y: 0, width: 5120, height: 2880 },
            work_area: None,
        };
        assert_eq!(layout.primary_logical_width(5120.), Some(2560.));
        // A 1920 monitor beside a 2560 one at scale 1.
        let mixed = ScreenLayout { root: (4480, 1440), primary: ScreenRect { x: 0, y: 0, width: 1920, height: 1080 }, ..layout };
        assert_eq!(mixed.primary_logical_width(4480.), Some(1920.));
        assert_eq!(layout.primary_logical_width(0.), None);
    }
}
