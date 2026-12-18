//! NEW-58: the voice device's SCREEN MEMORY (`fixtures/screen-memory.json`
//! is the spec): the last 10 minutes of the screen as deduplicated frames
//! in THIS PROCESS'S MEMORY (#EXP-2818: never a file, which every agent run
//! on the machine could read), and the `get_screenshots` host tool the voice agent's session reaches over
//! a loopback MCP endpoint (`screen`), like the `computer` grant.
//!
//! The IDE turns it on and off (`start` / `stop`) from the tray's Screen
//! memory switch on the member's voice device, hears paused/active through
//! [`set_status_observer`], and hands the voice agent's run a [`Grant`].

mod capture;
mod engine;
mod fixture;
mod hash;
mod ring;
mod server;
mod shrink;
mod store;
mod tool;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

pub const SERVER_NAME: &str = "screen";
/// The env var the run's token rides in (`Bearer ${EXP_SCREEN_TOKEN}`).
pub const TOKEN_ENV: &str = "EXP_SCREEN_TOKEN";

/// What a run needs to reach the endpoint.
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

/// What the tray item shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Off,
    Active,
    /// A denylisted window is focused, or the pause hotkey holds it.
    Paused,
    /// #EXP-2818: on, and nothing new is kept: why.
    Held(Hold),
    /// The capture ended for good (the person stopped the sharing from the
    /// desktop's own indicator, the portal went away): nothing is captured
    /// until it is started again.
    Ended,
}

/// #EXP-2818: why the switch is on and nothing new is kept
/// (`fixtures/screen-memory.json` `copy.captureState`): the capture passes
/// the same verdict as a session's read (`epilot::screen_capture`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// Reading is not allowed (never, or withdrawn in Settings): what was
    /// kept is forgotten.
    NoPermission,
    /// The person stopped the reading in the tray: what was kept stays
    /// (unreadable meanwhile) and ages out.
    Stopped,
    /// The Work screen is Agent space only: what was kept is forgotten.
    SpaceOnly,
    /// The screen is locked: what was kept stays.
    Locked,
}

impl Hold {
    /// The key of its state line in `copy.captureState`.
    pub fn key(self) -> &'static str {
        match self {
            Hold::NoPermission => "noPermission",
            Hold::Stopped => "stopped",
            Hold::SpaceOnly => "spaceOnly",
            Hold::Locked => "locked",
        }
    }
}

/// Why the capture is [`Status::Ended`], for the host's notice.
pub const ENDED: &str = "The screen sharing session ended.";

/// The running screen memory, `None` while off.
static RUNNING: Mutex<Option<engine::Memory>> = Mutex::new(None);
/// The data dir of the last start: where `stop(true)` deletes what an
/// older build left.
static LAST_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static STATUS: Mutex<Status> = Mutex::new(Status::Off);
type Observer = Arc<dyn Fn(Status) + Send + Sync>;
static OBSERVER: Mutex<Option<Observer>> = Mutex::new(None);
static HOTKEY: LazyLock<Arc<AtomicBool>> = LazyLock::new(|| Arc::new(AtomicBool::new(false)));

fn publish(status: Status) {
    let changed = std::mem::replace(&mut *STATUS.lock().unwrap(), status) != status;
    if changed {
        let observer = OBSERVER.lock().unwrap().clone();
        if let Some(observer) = observer {
            observer(status);
        }
    }
}

struct Live {
    server: emcp::Server,
}

/// The process-wide endpoint, started on the first grant; an `Err` (no
/// free port) is remembered.
static LIVE: OnceLock<Result<Live, String>> = OnceLock::new();

fn live() -> Result<&'static Live, String> {
    LIVE.get_or_init(|| {
        let call: server::Call = Arc::new(|name, arguments| {
            let store = RUNNING.lock().unwrap().as_ref().map(|memory| memory.store.clone());
            // Only frames of a display that is a work display NOW go out.
            let work = match store {
                Some(_) => epilot::screen_view().map(|view| view.work).unwrap_or_default(),
                None => Vec::new(),
            };
            tool::call(store.as_deref(), name, arguments, engine::now_ms(), &work)
        });
        // #EXP-2818: every call first asks whether THIS session may read
        // the person's stored screen now (never a question to them).
        let server = server::serve(call, Arc::new(epilot::screen_memory_gate))?;
        log::info!("[screen] serving screen memory on {}", server.url());
        Ok(Live { server })
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// Whether screen memory can ever capture here: it needs the computer
/// crate's window list (PAUSE fails closed without one). eDE is the one
/// Wayland session that has it; every other one and a display-less session
/// lack it, so the Screen memory row hides there.
pub fn available() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux", target_os = "windows")) && epilot::visible::window_list_supported()
}

/// Bumped by every stop: a start asked for before it is cancelled.
static STOPS: AtomicU64 = AtomicU64::new(0);
/// One capturer opens at a time (a second start waits for the first's
/// portal dialog, then finds it running or cancelled).
static OPENING: Mutex<()> = Mutex::new(());

/// What a cancelled start answers.
pub const CANCELLED: &str = "Screen memory was switched off while it started.";

/// A start as asked for: a [`stop`] (or [`forget`]) after [`ticket`]
/// cancels it, even while it waits on the Linux portal's dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(u64);

/// Take when the start is ASKED for (in order with the stops), then hand to
/// [`start_with`] on any thread.
pub fn ticket() -> Ticket {
    Ticket(STOPS.load(Ordering::Acquire))
}

/// #EXP-2827: while held, a start waits (the update's notice says why macOS
/// is about to ask before anything asks); a stop meanwhile cancels it.
static HELD: AtomicBool = AtomicBool::new(false);

/// Hold every start until released (the app, around its update notice).
pub fn hold_starts(on: bool) {
    HELD.store(on, Ordering::SeqCst);
}

/// Start capturing into this process's memory; a no-op while running.
/// `data_dir` holds no frame: only the capturer's state (the Linux portal's
/// restore token), and an older build's plain store there is deleted first.
/// `Err` = this machine cannot capture.
pub fn start(data_dir: PathBuf) -> Result<(), String> {
    start_with(data_dir, ticket())
}

/// [`start`] for a start asked for at `ticket`: a stop since then cancels it
/// ([`CANCELLED`]); one that comes while the capturer opens (the portal's
/// dialog) does not wait for it: the capturer, once open, is closed at once.
pub fn start_with(data_dir: PathBuf, ticket: Ticket) -> Result<(), String> {
    while HELD.load(Ordering::SeqCst) {
        if STOPS.load(Ordering::Acquire) != ticket.0 {
            return Err(CANCELLED.to_string());
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    let state_dir = data_dir.clone();
    start_inner(data_dir, ticket, move || capture::open(&state_dir), Box::new(epilot::visible::screen_look), Box::new(epilot::visible::display_epoch), Box::new(epilot::screen_capture))
}

pub(crate) fn start_inner(
    data_dir: PathBuf,
    ticket: Ticket,
    open: impl FnOnce() -> Result<Box<dyn capture::Capturer>, String>,
    view: engine::ViewSource,
    epoch: engine::EpochSource,
    allowed: engine::CaptureSource,
) -> Result<(), String> {
    let cancelled = || STOPS.load(Ordering::Acquire) != ticket.0;
    let _opening = OPENING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if cancelled() {
        return Err(CANCELLED.to_string());
    }
    if RUNNING.lock().unwrap().is_some() {
        return Ok(());
    }
    // #EXP-2818: an older build's plain store goes first, not only once
    // the portal's dialog is answered (EXP-1913).
    store::purge_files(&data_dir);
    let capturer = open()?;
    let mut running = RUNNING.lock().unwrap();
    // Under the lock: a stop either came before (cancelled here) or waits
    // for this start and stops it.
    if cancelled() {
        drop(running);
        drop(capturer);
        return Err(CANCELLED.to_string());
    }
    if running.is_some() {
        return Ok(());
    }
    let memory = engine::Memory::start(capturer, view, epoch, allowed, engine::Timing::from_fixture(), HOTKEY.clone(), Arc::new(publish))?;
    *LAST_DIR.lock().unwrap() = Some(data_dir);
    *running = Some(memory);
    Ok(())
}

/// Stop capturing. Every frame is forgotten either way (#EXP-2818: they
/// live in the running memory only); `forget` (sign out, another voice
/// device or account) also deletes what an older build left on disk.
/// Cancels every start asked for before it, without waiting for one still
/// opening.
pub fn stop(forget: bool) {
    STOPS.fetch_add(1, Ordering::AcqRel);
    let memory = RUNNING.lock().unwrap().take();
    if let Some(memory) = memory {
        memory.stop();
    }
    if forget {
        if let Some(dir) = LAST_DIR.lock().unwrap().clone() {
            store::purge_files(&dir);
        }
    }
    publish(Status::Off);
}

/// Stop, and delete what an older build left under `data_dir`, whether or
/// not this process started there (sign-out before any start).
pub fn forget(data_dir: &Path) {
    stop(true);
    store::purge_files(data_dir);
}

/// Whether `data_dir` still holds an older build's plain store (frames or
/// the index with its side files): the host deletes it when it starts
/// ([`purge`]), whatever the switch says; `true` after a purge = some of it
/// could not be deleted (each failure is in the log).
pub fn leftover(data_dir: &Path) -> bool {
    store::old_files(data_dir)
}

/// #EXP-2818: delete an older build's plain store under `data_dir` (the
/// frames, the index and its WAL, SHM and journal) and touch nothing else:
/// a running capture goes on. The host calls it first thing when it starts
/// (the app and the background service alike), switch on or off, on a
/// machine that can capture or not.
pub fn purge(data_dir: &Path) {
    store::purge_files(data_dir);
}

pub fn status() -> Status {
    *STATUS.lock().unwrap()
}

/// Who hears Off / Active / Paused changes (the tray). Called at once.
/// A later observer replaces an earlier one.
pub fn set_status_observer(observer: impl Fn(Status) + Send + Sync + 'static) {
    let observer: Observer = Arc::new(observer);
    *OBSERVER.lock().unwrap() = Some(observer.clone());
    observer(status());
}

/// NEW-57's pause hotkey: holds capture paused while `true` (the loop
/// reads it on its next focus poll).
pub fn set_hotkey_paused(paused: bool) {
    HOTKEY.store(paused, Ordering::Release);
}

/// The label of the one reader's token (only the member's private
/// conversation with their Assistant, and its call, get a grant; the host
/// decides that).
const READER: &str = "Your Assistant";

/// [`grant`] on `server`. #EXP-2818: `mark` (the session is a reader now,
/// of this tree) is called FIRST, before either endpoint is chosen: a grant
/// that returned without it would leave every call refused.
fn admit(server: &emcp::Server, id: &emcp::SessionId, session_id: &str, mark: &dyn Fn(&str)) -> Result<Grant, String> {
    mark(session_id);
    // #EXP-2805: the LOCAL endpoint where there is one (the run's own
    // process tree reaches it; the token never leaves this process).
    if emcp::local::supported() {
        let url = server.local_url()?;
        return Ok(Grant { url, token: server.grant_local(id, READER).into() });
    }
    Ok(Grant { url: server.url().to_string(), token: server.grant(id, READER).into() })
}

/// Admit `session_id` (the voice agent's conversation run, or its call's)
/// to `get_screenshots`; `Err` while screen memory is off. A grant held
/// over a stop answers `copy.off` until screen memory is on again.
///
/// #EXP-2818: `root_id` = the root session of its tree, from its launch
/// row: every read is checked for it (`epilot::screen_memory_gate`).
/// `call` = the session is a CALL's own: it reads only while this desk's
/// own microphone holds that call.
pub fn grant(session_id: &str, root_id: &str, call: bool) -> Result<Grant, String> {
    if RUNNING.lock().unwrap().is_none() {
        return Err(fixture::copy("off").to_string());
    }
    let id = emcp::SessionId::new(session_id).map_err(|err| err.to_string())?;
    let live = live()?;
    admit(&live.server, &id, session_id, &|session_id| epilot::set_screen_memory_reader(session_id, root_id, call))
}

/// The run ended: its token is dead.
pub fn revoke(session_id: &str) {
    // An id that breaks the id rule was never granted.
    if let (Some(Ok(live)), Ok(id)) = (LIVE.get(), emcp::SessionId::new(session_id)) {
        live.server.revoke(&id);
    }
    epilot::end_screen_memory_reader(session_id);
}

/// #EXP-2818: the person withdrew the permission to read (the desktop's
/// `permissions_changed`): what was kept is forgotten at once, and frames
/// still being encoded with it. The capture's next look hears the verdict
/// itself and keeps nothing.
pub fn forget_kept() {
    if let Some(memory) = RUNNING.lock().unwrap().as_ref() {
        memory.store.lock().unwrap().clear(engine::now_ms());
    }
}

#[cfg(test)]
mod tests;
