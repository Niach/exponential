//! Linux on eDE (#EDE-23): the compositor's own control plane,
//! `ede-protocol`, instead of XTest (which Wayland does not have).
//!
//! Input is `input` on the person's seat (`input:person`): pointer motion,
//! evdev buttons, wheel notches, and keys as keysyms the compositor looks up
//! on its own layout (Shift/AltGr included). The screen is `capture` of an
//! output (protected windows black), windows are `list_windows` (the active
//! workspace's only) and `focus_window`. Displays and windows are in the
//! compositor's logical units, the ones the pointer speaks; a display's
//! pixels are its output's mode ([`pixel_size`]). The compositor refuses input on protected surfaces and
//! while the session is locked; those refusals are the tool's error.
//!
//! The lock is `hold_input` on a connection of its own: the person's keys,
//! pointer and wheel reach no window while it lives; their Esc ends it in
//! the compositor and comes back as `input.escape`, which is [`LockGuard`]'s
//! `on_esc`. Dropping the guard closes the connection, which releases the
//! hold (a crashed host never leaves the person locked out).
//!
//! The clipboard (`paste_text`, `copy_selection`, `read_clipboard`) is the
//! compositor's: `clipboard_serial` moves on every selection change,
//! `clipboard_snapshot` reads every type the selection offers,
//! `clipboard_set` makes the compositor own the selection (served to the
//! focused window only), `clipboard_taken` says whether a window read it.
//! An eDE older than these ops cannot read them
//! ([`ede_protocol::Error::Unsupported`]): the tool says to update eDE.
//!
//! eDE = `XDG_CURRENT_DESKTOP` names `Exponential` and its socket
//! (`$XDG_RUNTIME_DIR/exponential-desktop/$WAYLAND_DISPLAY.sock`) is there.
//! Grants by default (#EDE-22): the root token file only mints, once per
//! process and compositor, a grant for `epilot` holding `capture`,
//! `input:person` and `ui` (`focus_window`), for what no run asks (the
//! doctor, the screen state, the banner); turning computer use off revokes
//! it. A person run's calls use a grant of the run's own (#EXP-1925:
//! session id = the run's, an expiry renewed while the run calls), revoked
//! at the run's end. `EDE_TOKEN` (a grant handed to this process) is used
//! as it is when it cannot mint.
//!
//! #EXP-1514 (D 5): a space belongs to its SESSION and is kept by the host:
//! ONE keeper per compositor socket (a host has one eDE session) renews the
//! kept space grants of every session in [`KEPT`], apart from
//! [`RUN_GRANTS`] (the person runs'), over one root connection a round, and
//! says `space_busy` for every kept session whose turn runs. A space run's
//! end leaves its space and its grants; [`close_space`] and the switch
//! going off destroy the space, then revoke the grants. #EDE-193: a space
//! run's calls mint on the keeper's [`SPACE_TIMING`] too, so no grant of a
//! space outlives its host by more than one kept grant's life: a host that
//! dies (`kill -9`) leaves its spaces to close within 5 minutes and the
//! compositor's grace of its last renewal.
//!
//! #EXP-1514: an agent space is made only after the compositor's hello says
//! `space-readiness` and it answers `ready` ([`Session::space_ready`]):
//! eDE 0.2.29 says `spaces` and gets none. The answer is kept per
//! compositor ([`READINESS`]); hosts read it through [`space_offer`],
//! refreshed on a thread of its own.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ede_protocol::{Capability, CaptureTarget, ClipboardItem, Client, ErrorCode, InputEvent, Request, RunId, SessionId, SpaceInfo, Token, WindowId, CLIPBOARD_SECRET_HINT, CLIPBOARD_TEXT_MIMES};

use crate::{SpaceBlock, SpaceOffer};
use crate::screen_run::Answer;

use crate::backend::{finish_displays, Backend, Button, Clipboard, DisplayInfo, Image, LockGuard, Pasted, SavedClipboard, Target, WindowInfo};
use crate::keys::Key;

/// Where an eDE session's control plane lives, read from the environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Session {
    pub socket: PathBuf,
    pub token_file: PathBuf,
    /// `EDE_TOKEN`, when set (wins over the file).
    pub token: Option<String>,
}

/// `Some` = this is an eDE session (`XDG_CURRENT_DESKTOP` names
/// `Exponential`): its paths, or why it cannot be driven.
pub(crate) fn session() -> Option<Result<Session, String>> {
    session_of(|name| std::env::var(name).ok())
}

fn session_of(env: impl Fn(&str) -> Option<String>) -> Option<Result<Session, String>> {
    if !env("XDG_CURRENT_DESKTOP")?.split(':').any(|desktop| desktop == "Exponential") {
        return None;
    }
    let (Some(runtime), Some(display)) = (env("XDG_RUNTIME_DIR"), env("WAYLAND_DISPLAY")) else {
        return Some(Err("This eDE session has no XDG_RUNTIME_DIR or WAYLAND_DISPLAY.".to_string()));
    };
    let runtime = Path::new(&runtime);
    Some(Ok(Session {
        socket: ede_protocol::socket_path(runtime, &display),
        token_file: ede_protocol::token_path(runtime, &display),
        token: env("EDE_TOKEN").filter(|token| !token.trim().is_empty()),
    }))
}

/// Why this eDE session cannot be driven (the doctor line), without
/// connecting.
pub(crate) fn unsupported(session: &Result<Session, String>) -> Option<String> {
    match session {
        Err(reason) => Some(reason.clone()),
        Ok(session) if !session.socket.exists() => {
            Some(format!("eDE's control socket is missing ({}); log in to the eDE session again.", session.socket.display()))
        }
        Ok(session) if session.token.is_none() && !session.token_file.exists() => {
            Some(format!("eDE's token file is missing ({}).", session.token_file.display()))
        }
        Ok(_) => None,
    }
}

/// The grant minted for this process, per compositor socket: one mint per
/// process, not one per tool call (the hub opens a backend per call).
static GRANT: Mutex<Option<(PathBuf, Token)>> = Mutex::new(None);

/// #EXP-1925: how long a person run's grant lives; a call with less than
/// [`RUN_GRANT_RENEW`] of it left mints the next one. The ones before
/// expire on their own (a call in flight keeps its connection). Never a
/// space's (#EDE-193): a space grant keeps its space at the compositor for
/// as long as it lives, so a space's grants all live [`SPACE_GRANT_TTL`].
const RUN_GRANT_TTL: Duration = Duration::from_secs(15 * 60);
const RUN_GRANT_RENEW: Duration = Duration::from_secs(5 * 60);

/// #EDE-126: how often the keeper looks at the clock.
const KEEPER_TICK: Duration = Duration::from_secs(10);

/// #EXP-1514 (C 12): a kept space grant lives 5 minutes and the next is
/// minted when less than 4 are left (every minute): a host that stalls for
/// up to four minutes keeps its spaces, and the compositor's grace is on top.
/// #EDE-193: the grant a space run's call mints is a kept one of the same
/// life: a host that dies keeps no space past it.
const SPACE_GRANT_TTL: Duration = Duration::from_secs(5 * 60);
const SPACE_GRANT_RENEW: Duration = Duration::from_secs(4 * 60);
/// A call takes a kept grant with at least this much left, else mints.
const SPACE_CALL_LEFT: Duration = Duration::from_secs(60);

/// The lifetimes a run's grants are minted and renewed by (the tests'
/// are short, or on a clock that jumps).
#[derive(Clone, Copy)]
pub(crate) struct Timing {
    ttl: Duration,
    renew: Duration,
    tick: Duration,
    /// Unix milliseconds: the wall clock.
    now: fn() -> i64,
}

const RUN_TIMING: Timing = Timing { ttl: RUN_GRANT_TTL, renew: RUN_GRANT_RENEW, tick: KEEPER_TICK, now: now_ms };
pub(crate) const SPACE_TIMING: Timing = Timing { ttl: SPACE_GRANT_TTL, renew: SPACE_GRANT_RENEW, tick: KEEPER_TICK, now: now_ms };

/// The keeper of each compositor socket, and which one (a keeper that
/// found nothing to keep ends; the next kept space starts a new one).
static KEEPERS: LazyLock<Mutex<HashMap<PathBuf, u64>>> = LazyLock::new(Default::default);

/// #EXP-1514 (D 5): a session's space as this host keeps it, from its
/// first `create_space` (or the host's start, [`hold_spaces`]) until
/// [`close_space`], the switch going off, or the process's end.
struct Kept {
    socket: PathBuf,
    /// Its space grants not yet expired, newest last.
    grants: Vec<RunGrant>,
    /// Its space, once it has one.
    space: Option<SpaceInfo>,
    /// Held at the host's start and not settled yet ([`settle_spaces`]).
    held: bool,
}

/// Per session: its kept space. Never a person run's grant
/// ([`RUN_GRANTS`]): `connect_run` takes the newest grant of a session,
/// and a kept `[space]` grant there would be handed to its next person run.
static KEPT: LazyLock<Mutex<HashMap<String, Kept>>> = LazyLock::new(Default::default);

/// The sessions with an admitted space run ([`admit`]): a call of any other
/// makes no grant and no space (a call that passed the host's check just
/// before its run's end, or one after a [`close_space`]).
static ADMITTED: LazyLock<Mutex<std::collections::HashSet<String>>> = LazyLock::new(Default::default);

/// The sessions whose TURN runs ([`turn`]): the keeper says `space_busy`
/// for their spaces each round (D 10).
static TURNS: LazyLock<Mutex<std::collections::HashSet<String>>> = LazyLock::new(Default::default);

/// The sessions that had a space: in this process, or by the host's run
/// record ([`admit`]). Such a session's first call that finds no space
/// says it is new and empty; any other gets its first one silently.
static HAD: LazyLock<Mutex<std::collections::HashSet<String>>> = LazyLock::new(Default::default);

/// Who hears a session's first space ([`crate::set_space_made_observer`]).
static MADE: Mutex<Option<std::sync::Arc<dyn Fn(&str) + Send + Sync>>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// One grant minted for a run.
#[derive(Clone)]
struct RunGrant {
    socket: PathBuf,
    token: Token,
    /// Unix milliseconds.
    expires_at: i64,
}

/// Per person run: the grants minted for it and not yet expired, newest last.
static RUN_GRANTS: LazyLock<Mutex<HashMap<String, Vec<RunGrant>>>> = LazyLock::new(Default::default);

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// What a tool call needs: the screen, the person's seat, and `ui` for
/// `focus_window` (`activate_window`, #EXP-1897).
const CAPABILITIES: [Capability; 3] = [Capability::Capture, Capability::InputPerson, Capability::Ui];

/// #EXP-2804: what this process's own grant holds (the doctor, the screen
/// state, the banner, screen memory): it sees, never drives. The person's
/// seat is driven only by a run's grant, which eDE mints only for a run
/// registered on the person's screen (`confirm_screen_run`).
const PROCESS_CAPABILITIES: [Capability; 2] = [Capability::Capture, Capability::Ui];
/// The session this process's own grant is minted for: eDE lets it capture
/// without a run's yes (its screen memory).
const SCREEN_MEMORY: &str = "epilot";

/// #EDE-126: what a space run's grant holds: its space and nothing else.
const SPACE_CAPABILITIES: [Capability; 1] = [Capability::Space];
/// A new space's output: the frame the vision models read best.
const SPACE_SIZE: (i32, i32) = (crate::tools::MAX_WIDTH as i32, crate::tools::MAX_HEIGHT as i32);

const NO_SPACES: &str = "This eDE makes no agent spaces (update eDE); nothing was done.";
const NO_SPACE_GRANT: &str = "eDE gave this run no space grant of its own (the token here cannot mint one); nothing was done.";
const SPACE_ENDED: &str = "The agent space had ended, so nothing was done. A new one was made: it is new and empty, whatever ran in the old one is gone. Take a screenshot and start again.";
/// #EXP-1514 (rows 7 and 8 of the design's state table): `create_space`
/// answered `limit`, every space in use, by the count or by memory.
const SPACES_FULL: &str = "The person can stop one in the taskbar's computer-use tray.";
const SPACES_OUT_OF_MEMORY: &str = "The agent spaces on this desktop are out of memory and every one is in use. The person can stop one in the taskbar's computer-use tray.";
/// #EDE-272: the person pressed Stop in the computer-use tray: the
/// session's computer use is parked until they allow it again. One tool
/// error the agent can explain; nothing in ePilot tries again.
const STOPPED_BY_USER: &str = "Computer use was stopped by user: the person pressed Stop in the computer-use tray, so nothing was done and no new agent space was made. Do not try again: tell the person, who can turn it back on with \"Allow computer use again\" in that tray.";

/// #EDE-272: the compositor's refusal of a parked session (`conflict`, its
/// words start with [`ede_protocol::STOPPED_BY_USER`]'s "stopped by user").
fn stopped_by_user(err: &ede_protocol::Error) -> bool {
    matches!(err, ede_protocol::Error::Failed(failure) if failure.code == ErrorCode::Conflict && failure.message.starts_with("stopped by user"))
}

/// The cause of [`SpaceBlock::Unavailable`] for a root that cannot mint.
const NO_MINT: &str = "the token here cannot mint a space grant";

/// #EXP-1514: how long the gate trusts a `ready` answer ([`Session::space_ready`]).
const READY_FOR: Duration = Duration::from_secs(30);
/// How long the gate's question may take: connect, hello and the answer.
const GATE_WITHIN: Duration = Duration::from_secs(5);
/// How long the offer's refresh may take ([`space_offer`]).
const OFFER_WITHIN: Duration = Duration::from_secs(2);
/// How old the offer's answer may get before a read refreshes it.
const OFFER_REFRESH: Duration = Duration::from_secs(10);

/// What a compositor said last about agent spaces.
#[derive(Clone, Debug)]
struct Said {
    at: Instant,
    offer: SpaceOffer,
    /// How many spaces it holds at most ([`ede_protocol::SpaceReadiness::max`]).
    max: Option<u32>,
    /// It says that its space guard cannot refuse a space's signals to the
    /// person's apps here ([`ede_protocol::SpaceReadiness::signals`]).
    signals_open: bool,
}

/// Per compositor socket: its last answer ([`ask`]), and whether a refresh
/// of it runs now.
static READINESS: LazyLock<Mutex<HashMap<PathBuf, (Option<Said>, bool)>>> = LazyLock::new(Default::default);

/// #EXP-1514: ask the compositor whether it gives a run a space now, all
/// of it within `within`. A hello without `space-readiness` (eDE 0.2.29)
/// = [`SpaceBlock::OlderDesktop`]; a root that cannot mint =
/// [`SpaceBlock::Unavailable`]; then its answer. No socket, a refused
/// connect, no answer in time = [`SpaceOffer::Unknown`], never an older
/// desktop (#EXP-2065: eDE's consent question holds the hello).
fn ask(session: &Session, within: Duration) -> Said {
    let at = Instant::now();
    let said = |offer, max| Said { at, offer, max, signals_open: false };
    let Ok(token) = session.root_token() else { return said(SpaceOffer::Unknown, None) };
    let Ok(mut root) = Client::connect_within(&session.socket, token, within) else { return said(SpaceOffer::Unknown, None) };
    if !root.hello.offers_spaces() || !root.hello.says_space_readiness() {
        return said(SpaceOffer::No(SpaceBlock::OlderDesktop), None);
    }
    if !root.hello.capabilities.contains(&Capability::System) {
        return said(SpaceOffer::No(SpaceBlock::Unavailable(NO_MINT.to_string())), None);
    }
    match root.space_readiness() {
        Ok(answer) if answer.ready => Said { signals_open: answer.signals.as_deref() == Some("open"), ..said(SpaceOffer::Offered, answer.max) },
        Ok(answer) => said(SpaceOffer::No(block_of(answer.block.as_deref())), answer.max),
        Err(ede_protocol::Error::Unsupported(_)) => said(SpaceOffer::No(SpaceBlock::OlderDesktop), None),
        Err(_) => said(SpaceOffer::Unknown, None),
    }
}

/// The compositor's block, as a [`SpaceBlock`]: one this build does not
/// know is still a no, with its word as the cause.
fn block_of(block: Option<&str>) -> SpaceBlock {
    match block {
        Some("driver") => SpaceBlock::Driver,
        Some("no_user_manager") => SpaceBlock::Unavailable("no systemd user manager".to_string()),
        Some("session") => SpaceBlock::Unavailable("an agent space's session did not start".to_string()),
        Some("guard") => SpaceBlock::Unavailable("the space guard or polkit does not guard agent spaces".to_string()),
        Some(other) => SpaceBlock::Unavailable(other.to_string()),
        None => SpaceBlock::Unavailable("not ready".to_string()),
    }
}

fn remember(socket: &Path, said: Said) {
    READINESS.lock().unwrap_or_else(|p| p.into_inner()).entry(socket.to_path_buf()).or_default().0 = Some(said);
}

/// #EXP-1514 (row 6 of the design's state table): what a space run's call
/// answers when no space can be made here. Never the person's screen.
pub(crate) fn no_space(offer: &SpaceOffer) -> String {
    let why = match offer {
        SpaceOffer::Offered => return "This desktop offers an agent space.".to_string(),
        SpaceOffer::No(SpaceBlock::NotDesktop) => "it is not Exponential Desktop".to_string(),
        SpaceOffer::No(SpaceBlock::OlderDesktop) => "its Exponential Desktop is too old for agent spaces (the person can update it)".to_string(),
        SpaceOffer::No(SpaceBlock::Unavailable(cause)) => format!("agent spaces are not available here ({cause})"),
        SpaceOffer::No(SpaceBlock::Driver) => "apps do not start in an agent space on this graphics driver yet".to_string(),
        SpaceOffer::Unknown => "Exponential Desktop did not answer; try again in a moment".to_string(),
    };
    format!("This desktop offers no agent space: {why}. Nothing was done.")
}

/// #EXP-1514: what the compositor said last, read without waiting (the
/// heartbeat and the IDE's foreground call it); an answer older than
/// [`OFFER_REFRESH`], or none, starts a refresh on a thread of its own.
/// No answer (yet, or in time) = [`SpaceOffer::Unknown`]: never an older
/// desktop (#EXP-2065), only a hello without `space-readiness` says that.
/// A launch reads [`launch_offer`] instead.
pub(crate) fn space_offer(session: &Session) -> SpaceOffer {
    cached_offer(session)
}

/// #EXP-2065: the offer a launch places its run by: the cache's real answer
/// while it is fresh, else the compositor asked now (within [`GATE_WITHIN`]).
/// An empty cache or one holding a timeout is never read as an answer: a
/// launch right after the person allowed eDE's consent question gets the
/// space, not the screen. A real answer is remembered; no answer is not.
pub(crate) fn launch_offer(session: &Session) -> SpaceOffer {
    let fresh = READINESS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&session.socket)
        .and_then(|(said, _)| said.clone())
        .filter(|said| said.offer != SpaceOffer::Unknown && said.at.elapsed() < OFFER_REFRESH);
    if let Some(said) = fresh {
        return said.offer;
    }
    let said = ask(session, GATE_WITHIN);
    if said.offer != SpaceOffer::Unknown {
        remember(&session.socket, said.clone());
    }
    said.offer
}

/// #EXP-1514: [`space_offer`], once this process's cache holds the
/// compositor's first answer or `within` has passed: for a process that
/// asks once and ends (`exponential doctor`), never for a host's beat.
pub(crate) fn space_offer_settled(session: &Session, within: Duration) -> SpaceOffer {
    let deadline = Instant::now() + within;
    let _ = space_offer(session);
    let answered = || READINESS.lock().unwrap_or_else(|p| p.into_inner()).get(&session.socket).is_some_and(|(said, asking)| said.is_some() && !*asking);
    while !answered() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    space_offer(session)
}

/// #EDE-340: whether the compositor's last answer ([`space_offer`]'s cache;
/// nothing is asked here) said that signals are open in its agent spaces.
pub(crate) fn space_signals_open(session: &Session) -> bool {
    READINESS.lock().unwrap_or_else(|p| p.into_inner()).get(&session.socket).and_then(|(said, _)| said.as_ref()).is_some_and(|said| said.signals_open)
}

/// [`space_offer`]'s cache read and refresh.
fn cached_offer(session: &Session) -> SpaceOffer {
    let (last, refresh) = {
        let mut all = READINESS.lock().unwrap_or_else(|p| p.into_inner());
        let (said, asking) = all.entry(session.socket.clone()).or_default();
        let stale = said.as_ref().is_none_or(|said| said.at.elapsed() >= OFFER_REFRESH);
        let refresh = stale && !*asking;
        *asking |= refresh;
        (said.as_ref().map(|said| said.offer.clone()), refresh)
    };
    if refresh {
        let asked = session.clone();
        let spawned = std::thread::Builder::new().name("computer-use-space-offer".into()).spawn(move || {
            let said = ask(&asked, OFFER_WITHIN);
            let mut all = READINESS.lock().unwrap_or_else(|p| p.into_inner());
            *all.entry(asked.socket.clone()).or_default() = (Some(said), false);
        });
        if spawned.is_err() {
            READINESS.lock().unwrap_or_else(|p| p.into_inner()).entry(session.socket.clone()).or_default().1 = false;
        }
    }
    last.unwrap_or(SpaceOffer::Unknown)
}

/// Each display's rect (logical units) with its size in pixels, as the last
/// [`Backend::displays`] read them (#EXP-1897).
static PIXELS: Mutex<Vec<((i32, i32, u32, u32), (u32, u32))>> = Mutex::new(Vec::new());

/// The pixel size of the display at this rect; `None` = not an eDE display.
pub(crate) fn pixel_size(x: i32, y: i32, width: u32, height: u32) -> Option<(u32, u32)> {
    PIXELS.lock().unwrap_or_else(|p| p.into_inner()).iter().find(|(rect, _)| *rect == (x, y, width, height)).map(|(_, pixels)| *pixels)
}

/// An output's pixels: its current mode (what a capture carries), else its
/// logical size times its scale.
fn pixels_of(output: &ede_protocol::OutputInfo) -> (u32, u32) {
    if let Some(mode) = output.modes.iter().find(|mode| mode.current) {
        return (mode.width.max(1) as u32, mode.height.max(1) as u32);
    }
    let scale = if output.scale.is_finite() && output.scale > 0.0 { output.scale } else { 1.0 };
    let scaled = |units: i32| (f64::from(units.max(1)) * scale).round() as u32;
    (scaled(output.width), scaled(output.height))
}

/// The switch turned off: the grants this process minted end (#EXP-1897),
/// every run's too (#EXP-1925), and every space this host keeps closes
/// (#EXP-1514, row 10: `destroy_space`, then the revokes).
pub(crate) fn revoke_grant() {
    if let Some(Ok(session)) = session() {
        let kept: Vec<String> = lock(&KEPT).iter().filter(|(_, kept)| kept.socket == session.socket).map(|(run, _)| run.clone()).collect();
        session.close_spaces(&kept);
        session.revoke();
        let runs: Vec<String> = lock(&RUN_GRANTS).keys().cloned().collect();
        for run in runs {
            session.end_run(&run);
        }
    }
}

/// #EXP-2804: what an eDE that cannot raise the per-run screen prompt says.
pub(crate) const NO_SCREEN_PROMPT: &str = "this Exponential Desktop cannot register runs on it yet (the person can update eDE)";

/// #EXP-2804: per run the person allowed onto their screen, the
/// connection that asked: the compositor's yes lives as long as it does
/// (a parked one too: the next turn continues it on the same connection).
static YES_CONNECTIONS: LazyLock<Mutex<HashMap<String, (PathBuf, Client)>>> = LazyLock::new(Default::default);

/// #EXP-2804: per run (session), the turn the person allowed now: its
/// grants on the person's seat are minted for it.
static ALLOWED_TURNS: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);

/// #EXP-2804: register `run`'s turn `question` on the person's screen
/// (`confirm_screen_run`, answered at once, never a prompt: Danny's rule,
/// Computer use is asked once per app). The compositor checks this app's
/// Computer use permission, the lock, Agent space only and the person's
/// take-back itself, logs the use, and refuses the run's `input:person`
/// mints and person captures without a registration. The registration is
/// tied to its connection: it stays open for the turn ([`end_screen_run`]
/// closes it). `tree` = the session's root session, which the desktop pins
/// (none: refused). The connection says Agent space only first: the
/// desktop never assumes it off. An eDE without the op is
/// [`Answer::Unavailable`], never a yes.
pub(crate) fn confirm_screen_run(session: &Session, run: &str, question: &str, tree: Option<&str>, permission: crate::screen_run::Permission, spoken: bool) -> Answer {
    let Some(tree) = tree else {
        return Answer::Unavailable("this run's session tree is not known here".to_string());
    };
    let ids = SessionId::new(run).map_err(|err| err.to_string()).and_then(|id| Ok((id, RunId::new(question).map_err(|err| err.to_string())?, SessionId::new(tree).map_err(|err| err.to_string())?)));
    let (id, turn, tree) = match ids {
        Ok(ids) => ids,
        Err(reason) => return Answer::Unavailable(reason),
    };
    let mut root = match session.root_token().and_then(|token| session.connect_token(token)) {
        Ok(root) => root,
        Err(reason) => return Answer::Unavailable(reason),
    };
    let space_only = crate::work_display().as_deref().map(str::trim) == Some(crate::work_screen::SPACE_PICK);
    match root.set_space_only(space_only) {
        Ok(()) => {}
        Err(ede_protocol::Error::Unsupported(_)) => return Answer::Unavailable(NO_SCREEN_PROMPT.to_string()),
        Err(err) => return Answer::Unavailable(format!("eDE ({}): {err}", session.socket.display())),
    }
    let answer = answer_of(root.confirm_screen_run_spoken(id, turn, tree, wire_permission(permission), spoken), &session.socket);
    if answer == Answer::Allowed {
        // Grants of an earlier turn are not this turn's.
        end_run(run);
        lock(&ALLOWED_TURNS).insert(run.to_string(), question.to_string());
        lock(&YES_CONNECTIONS).insert(run.to_string(), (session.socket.clone(), root));
    }
    answer
}

/// #EXP-2818: does the app hold `permission` for `run` (a session of the
/// tree `root`) at the compositor now (`screen_run_holds`: never a prompt,
/// decided at this call)? Asked on a root connection: the compositor takes
/// the asking process from it, never from what is sent. `Err` = it cannot
/// say; an eDE older than the op is one of those, never a yes.
pub(crate) fn screen_run_permits(session: &Session, run: &str, root: &str, permission: crate::screen_run::Permission) -> Result<crate::screen_run::Verdict, String> {
    match screen_run_holds(session, run, root, permission)? {
        Held::Verdict(verdict, _) => Ok(verdict),
        // Only a voice check is answered so, and that one asks
        // [`screen_run_hears`]: never a yes here.
        Held::Listening(Some(_)) => Ok(crate::screen_run::Verdict::Allowed),
        Held::Listening(None) => Ok(crate::screen_run::Verdict::Allowed),
        Held::NotListening => Err("their desktop says the app that hears them listens no more".to_string()),
    }
}

/// #EXP-2818 (Voice listening): [`screen_run_permits`] of "Voice may read
/// the screen", with the desktop's listening generation.
pub(crate) fn screen_run_hears(session: &Session, run: &str, root: &str) -> Result<crate::screen_run::Heard, String> {
    use crate::screen_run::{Heard, Verdict};
    Ok(match screen_run_holds(session, run, root, crate::screen_run::Permission::VoiceScreenRead)? {
        Held::Listening(Some(generation)) => Heard::Listening(generation),
        Held::Listening(None) => Heard::Unsaid,
        Held::NotListening => Heard::NotListening,
        // Never reached for an allowed answer; a contradiction is a no.
        Held::Verdict(Verdict::Allowed, _) => Heard::Unsaid,
        Held::Verdict(refused, listening) => Heard::Refused(refused, listening),
    })
}

/// What `screen_run_holds` said.
enum Held {
    /// A refusal ([`crate::screen_run::Verdict`], never `Allowed`), and the
    /// listening generation the desktop named with it (voice checks).
    Verdict(crate::screen_run::Verdict, Option<u64>),
    /// Allowed; the listening generation the desktop named (voice checks).
    Listening(Option<u64>),
    NotListening,
}

fn screen_run_holds(session: &Session, run: &str, root: &str, permission: crate::screen_run::Permission) -> Result<Held, String> {
    use crate::screen_run::Verdict;
    use ede_protocol::HoldReason;
    let id = SessionId::new(run).map_err(|err| err.to_string())?;
    let tree = SessionId::new(root).map_err(|err| err.to_string())?;
    let permission = wire_permission(permission);
    let mut client = session.connect_token(session.root_token()?)?;
    // The connection says Agent space only first, as a registration's does:
    // the desktop never assumes it off (`unstated`).
    let space_only = crate::work_display().as_deref().map(str::trim) == Some(crate::work_screen::SPACE_PICK);
    client.set_space_only(space_only).map_err(|err| match err {
        ede_protocol::Error::Unsupported(_) => "update Exponential Desktop".to_string(),
        err => format!("eDE ({}): {err}", session.socket.display()),
    })?;
    let holds = client.screen_run_holds(&id, &tree, permission).map_err(|err| match err {
        ede_protocol::Error::Unsupported(_) => "update Exponential Desktop".to_string(),
        err => format!("eDE ({}): {err}", session.socket.display()),
    })?;
    let listening = holds.listening;
    Ok(Held::Verdict(match holds.reason {
        // Both must say yes: a reply that contradicts itself is a no.
        HoldReason::Allowed if holds.allowed => return Ok(Held::Listening(holds.listening)),
        HoldReason::Allowed | HoldReason::NotAllowed => Verdict::NotAllowed,
        HoldReason::Withdrawn => Verdict::Withdrawn,
        HoldReason::Locked => Verdict::Locked,
        HoldReason::SpaceOnly => Verdict::SpaceOnly,
        HoldReason::TakenBack => Verdict::TakenBack,
        HoldReason::NotListening => return Ok(Held::NotListening),
        // This host names the launch row's root and nothing else: a root
        // the desktop refuses, and a connection it knows too little of,
        // are answers it cannot give, never a yes.
        HoldReason::BadRoot => return Err("their desktop knows this session under another conversation".to_string()),
        HoldReason::Unstated => return Err("their desktop was not told this computer's Work screen setting".to_string()),
    }, listening))
}

/// #EXP-2818 (Voice listening): the connection this process, the app that
/// HEARS the person, says its listening on, and its number. The desktop
/// keeps the state per hearing app and takes a closed connection for "not
/// listening", so the connection is HELD for the process's life; a new one
/// (the desktop restarted, the line broke, another desktop) gets the next
/// number, so what was learned on the old one is asked again
/// ([`crate::hearing::Hearing`]).
struct Line {
    /// The connection, its desktop's socket, and that socket file's identity
    /// when it was opened (a desktop that restarts makes a new file).
    held: Option<(PathBuf, Client, Option<(u64, u64)>)>,
    number: u64,
}

static LINE: LazyLock<Mutex<Line>> = LazyLock::new(|| Mutex::new(Line { held: None, number: 0 }));

/// The socket file's identity (device, inode); `None` = it is not there.
fn socket_file(socket: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(socket).ok().map(|file| (file.dev(), file.ino()))
}

impl Line {
    /// The held connection is `session`'s desktop as it stands now.
    fn stands(&self, session: &Session) -> bool {
        self.held.as_ref().is_some_and(|(socket, _, file)| *socket == session.socket && *file == socket_file(&session.socket))
    }
}

/// [`crate::hearing::Wire::connection`]: the number the next say goes out
/// on, without saying anything. The held connection's while its desktop
/// stands; the next number once that desktop's socket is another file (it
/// restarted), is gone, or another desktop answers.
pub(crate) fn voice_connection(session: &Session) -> u64 {
    let line = lock(&LINE);
    if line.stands(session) { line.number } else { line.number + 1 }
}

/// [`crate::backend::DesktopWire`]: one say on the held connection, or on a
/// new one when its desktop does not stand any more or the line broke. A
/// sender needs no grant: the desktop takes the peer for the app by its own
/// examination.
pub(crate) fn voice_listening(session: &Session, listening: bool) -> (crate::hearing::Said, u64) {
    use crate::hearing::Said;
    let mut line = lock(&LINE);
    for fresh in [false, true] {
        if fresh || !line.stands(session) {
            line.number += 1;
            let file = socket_file(&session.socket);
            line.held = match Client::anonymous_at(&session.socket) {
                Ok(client) => Some((session.socket.clone(), client, file)),
                Err(err) => return (Said::Failed(session.said(err)), line.number),
            };
        }
        let number = line.number;
        let Some((_, client, _)) = line.held.as_mut() else { continue };
        match client.voice_listening(listening) {
            Ok(_) => return (Said::Taken, number),
            // A desktop from before it keeps none: its checks name no
            // generation, which already closes every spoken turn.
            Err(ede_protocol::Error::Unsupported(_)) => return (Said::Nothing, number),
            // The desktop said no: a peer it does not take for the app.
            Err(err) if err.has_code(ErrorCode::Forbidden) => return (Said::Forbidden(session.said(err)), number),
            Err(err @ ede_protocol::Error::Failed(_)) => return (Said::Failed(session.said(err)), number),
            // The line broke: once more on a new one.
            Err(err) if fresh => {
                line.held = None;
                return (Said::Failed(format!("eDE ({}): {err}", session.socket.display())), number);
            }
            Err(_) => {}
        }
    }
    (Said::Failed(format!("eDE ({}): no answer", session.socket.display())), line.number)
}

/// ePilot's permission as the wire names it.
fn wire_permission(permission: crate::screen_run::Permission) -> ede_protocol::Permission {
    use crate::screen_run::Permission;
    match permission {
        Permission::ComputerUse => ede_protocol::Permission::ComputerUse,
        Permission::ScreenMemoryRead => ede_protocol::Permission::ScreenMemoryRead,
        Permission::VoiceScreenRead => ede_protocol::Permission::VoiceScreenRead,
    }
}

/// The compositor's reply to `confirm_screen_run`, as ePilot reads it.
fn answer_of(said: Result<ede_protocol::prompt::screen_run::Answer, ede_protocol::Error>, socket: &Path) -> Answer {
    match said {
        Ok(answer) if answer.allowed => Answer::Allowed,
        Ok(answer) => match answer.reason.as_deref() {
            Some("locked") => Answer::Locked,
            Some("space_only") => Answer::SpaceOnly,
            Some("taken_back") => Answer::TakenBack,
            Some("withdrawn") => Answer::Revoked,
            // #EXP-2818 (Voice listening): a voice or spoken registration
            // while a hearing app does not listen.
            Some("not_listening") => Answer::VoiceOver,
            Some("unstated") => Answer::Unavailable("this app did not say whether the Work screen is Agent space only".to_string()),
            Some("bad_root") => Answer::Unavailable("Exponential Desktop does not know this session's tree".to_string()),
            // `not_allowed`, `not_registrable`, `other_permission`, and a
            // reason this build does not know: a no.
            _ => Answer::NotAllowed,
        },
        Err(ede_protocol::Error::Unsupported(_)) => Answer::Unavailable(NO_SCREEN_PROMPT.to_string()),
        Err(err) => Answer::Unavailable(format!("eDE ({}): {err}", socket.display())),
    }
}

/// #EXP-2804: `run`'s registration ended (its turn's or its own end, Esc,
/// the tray's Stop): the compositor drops it (`end_screen_run`, its
/// `input:person` grants with it) and ePilot's own grants of the run on
/// the person's seat end.
pub(crate) fn end_screen_run(session: &Session, run: &str) {
    end_run(run);
    lock(&ALLOWED_TURNS).remove(run);
    let Ok(id) = SessionId::new(run) else { return };
    let kept = lock(&YES_CONNECTIONS).remove(run).filter(|(socket, _)| *socket == session.socket).map(|(_, client)| client);
    let root = match kept {
        Some(client) => Ok(client),
        None => session.root_token().and_then(|token| session.connect_token(token)),
    };
    let ended = root.and_then(|mut root| match root.end_screen_run(id) {
        Ok(()) | Err(ede_protocol::Error::Unsupported(_)) => Ok(()),
        Err(err) => Err(err.to_string()),
    });
    if let Err(err) = ended {
        log::warn!("computer use: eDE was not told a run's screen registration ended: {err}");
    }
}

/// #EXP-2804: tell the compositor whether this device's Work screen is
/// "Agent space only" (`set_space_only`): while on it refuses every
/// registration on the person's screen and ends the live ones. Sent at
/// every change and after each new connection of this process.
pub(crate) fn set_space_only(session: &Session, on: bool) -> Result<(), String> {
    let mut root = session.root_token().and_then(|token| session.connect_token(token))?;
    match root.set_space_only(on) {
        Ok(()) | Err(ede_protocol::Error::Unsupported(_)) => Ok(()),
        Err(err) => Err(err.to_string()),
    }
}

/// #EXP-2804 (review S4): a person run where this process cannot mint
/// (no `system` on its root, a handed `EDE_TOKEN`).
const NO_RUN_GRANT: &str = "Exponential Desktop gave this app no way to make this run its own grant on the person's screen; nothing was done.";

/// #EXP-2804 (review S2): `run`'s yes ended where no desktop answers (its
/// session is gone): what this process holds of it goes all the same (the
/// allowed turn, the asking connection, the cached grants).
pub(crate) fn forget_screen_run(run: &str) {
    lock(&ALLOWED_TURNS).remove(run);
    drop(lock(&YES_CONNECTIONS).remove(run));
    lock(&RUN_GRANTS).remove(run);
}

/// #EXP-1925: the person run `run` ended: the grants minted for it end.
/// Touches nothing when none was.
pub(crate) fn end_run(run: &str) {
    if !lock(&RUN_GRANTS).contains_key(run) {
        return;
    }
    if let Some(Ok(session)) = session() {
        session.end_run(run);
    }
}

/// #EXP-1514 (row 13): the space run `run` ended (its MCP token is dead):
/// nothing at the compositor. Its space and kept grant stay with the host
/// for the session's next run; a call of this one that arrives late makes
/// nothing.
pub(crate) fn end_space_run(run: &str) {
    lock(&ADMITTED).remove(run);
}

/// #EXP-1514: the space run `run` was admitted ([`crate::grant_space`]);
/// `had_space` = the host's run record says the session had a space.
pub(crate) fn admit(run: &str, had_space: bool) {
    lock(&ADMITTED).insert(run.to_string());
    if had_space {
        lock(&HAD).insert(run.to_string());
    }
    // A space held at the host's start is this run's now.
    if let Some(kept) = lock(&KEPT).get_mut(run) {
        kept.held = false;
    }
}

/// #EXP-1514 (D 10): `run`'s turn started (`true`) or ended.
pub(crate) fn turn(run: &str, running: bool) {
    let mut turns = lock(&TURNS);
    if running {
        turns.insert(run.to_string());
    } else {
        turns.remove(run);
    }
}

pub(crate) fn set_space_made(hook: std::sync::Arc<dyn Fn(&str) + Send + Sync>) {
    *lock(&MADE) = Some(hook);
}

/// #EXP-1514: the sessions this host keeps a space for (its sweep reads them).
pub(crate) fn kept_spaces(session: &Session) -> Vec<String> {
    let mut kept: Vec<String> = lock(&KEPT).iter().filter(|(_, kept)| kept.socket == session.socket).map(|(run, _)| run.clone()).collect();
    kept.sort();
    kept
}

/// #EXP-1514 (rows 3, 14, 19): `run`'s space closes, whoever's grants keep
/// it: `destroy_space`, then this host's revokes. A run of it makes no new
/// space until its next grant.
pub(crate) fn close_space(session: &Session, run: &str) {
    session.close_spaces(&[run.to_string()]);
}

/// #EXP-1514 (row 15), step 1, at the host's start: a kept grant at once
/// for every space whose session `registry` (the host's run registry,
/// which outlives it) lists, so nothing expires while the rows load; with
/// the switch off they are destroyed instead. The others are left to
/// their own grants. Answers the sessions held.
pub(crate) fn hold_spaces(session: &Session, registry: &[String], switch_on: bool, timing: Timing) -> Vec<String> {
    let listed = session.root_token().and_then(|root| session.connect_token(root)).and_then(|mut root| {
        if !root.hello.capabilities.contains(&Capability::System) {
            return Err(NO_MINT.to_string());
        }
        let spaces = root.spaces().map_err(e("eDE spaces"))?;
        Ok((root, spaces))
    });
    let (mut root, spaces) = match listed {
        Ok(listed) => listed,
        Err(err) => {
            log::debug!("computer use: no agent space was adopted: {err}");
            return Vec::new();
        }
    };
    let ours: Vec<SpaceInfo> = spaces.into_iter().filter(|space| registry.iter().any(|run| run == space.session_id.as_str())).collect();
    if !switch_on {
        for space in ours {
            if let Err(err) = root.destroy_space(space.id.clone()) {
                log::warn!("computer use: an agent space of the switch that is off was not closed: {err}");
            }
        }
        return Vec::new();
    }
    let mut held = Vec::new();
    for space in ours {
        let run = space.session_id.as_str().to_string();
        if lock(&KEPT).contains_key(&run) {
            continue;
        }
        let expires_at = (timing.now)() + timing.ttl.as_millis() as i64;
        match root.mint(space.session_id.clone(), SPACE_CAPABILITIES.to_vec(), Some(expires_at)) {
            Ok(grant) => {
                let grants = vec![RunGrant { socket: session.socket.clone(), token: grant.token, expires_at }];
                lock(&KEPT).insert(run.clone(), Kept { socket: session.socket.clone(), grants, space: Some(space), held: true });
                lock(&HAD).insert(run.clone());
                held.push(run);
            }
            Err(err) => log::warn!("computer use: an agent space was not held: {err}"),
        }
    }
    drop(root);
    if !held.is_empty() {
        session.ensure_keeper(timing);
    }
    held
}

/// #EXP-1514 (row 15), step 2, once the host's rows are in sync: each held
/// session asked. `Live` here = kept; `Ended` = destroyed, but only while
/// `live_run` (the host-wide run registry, read right before) has no live
/// run of it (the desktop app and the daemon are two devices on one
/// machine); else, and `Unknown`, the hold is dropped and its own grants
/// decide.
pub(crate) fn settle_spaces(session: &Session, here: impl Fn(&str) -> crate::SessionHere, live_run: impl Fn(&str) -> bool) {
    let held: Vec<String> = lock(&KEPT).iter().filter(|(_, kept)| kept.held && kept.socket == session.socket).map(|(run, _)| run.clone()).collect();
    for run in held {
        match here(&run) {
            crate::SessionHere::Live => {
                if let Some(kept) = lock(&KEPT).get_mut(&run) {
                    kept.held = false;
                }
            }
            crate::SessionHere::Ended if !live_run(&run) => close_space(session, &run),
            crate::SessionHere::Ended | crate::SessionHere::Unknown => session.drop_hold(&run),
        }
    }
}

impl Session {
    fn root_token(&self) -> Result<Token, String> {
        let token = match &self.token {
            Some(token) => token.clone(),
            None => std::fs::read_to_string(&self.token_file).map_err(|err| format!("eDE token {}: {err}", self.token_file.display()))?,
        };
        Token::new(token.trim()).map_err(|err| format!("eDE token: {err}"))
    }

    fn connect_token(&self, token: Token) -> Result<Client, String> {
        self.hello(token).map_err(|err| self.said(err))
    }

    /// [`Session::connect_token`] with the compositor's answer as it gave
    /// it: a grant it no longer knows (a restart) is `unauthorized`
    /// ([`forgotten`]).
    fn hello(&self, token: Token) -> Result<Client, ede_protocol::Error> {
        Client::connect(&self.socket, token)
    }

    fn said(&self, err: ede_protocol::Error) -> String {
        format!("eDE ({}): {err}", self.socket.display())
    }

    /// A connection under `run`'s own grant (#EXP-1925), minted on its
    /// first call and again once less than [`RUN_GRANT_RENEW`] is left (or
    /// the compositor no longer knows it); `None`, or a root that cannot
    /// mint, = [`Session::connect`].
    /// #459, the VM check of Voice listening: the rig's root connection
    /// and the compositor's socket (a launched sender's anonymous hello).
    #[cfg(test)]
    pub(crate) fn vm_root(&self) -> Result<(Client, PathBuf), String> {
        Ok((self.connect_token(self.root_token()?)?, self.socket.clone()))
    }

    /// [`Session::vm_root`]: a connection holding `token`.
    #[cfg(test)]
    pub(crate) fn vm_with(&self, token: Token) -> Result<Client, String> {
        self.connect_token(token)
    }

    /// The VM check's tray Stop (`park_session`).
    #[cfg(test)]
    pub(crate) fn vm_park(&self, run: &str, parked: bool) -> Result<(), String> {
        let mut root = self.connect_token(self.root_token()?)?;
        let session = SessionId::new(run).map_err(|err| err.to_string())?;
        root.park_session(Some((session, parked))).map(|_| ()).map_err(|err| err.to_string())
    }

    /// #EXP-2818, the VM check: `voice_listening` said once on `space_run`'s
    /// space grant (`Some`) or on an anonymous connection (`None`): `ok` and
    /// the generation, or the refusal's code.
    #[cfg(test)]
    pub(crate) fn vm_voice_listening(&self, space_run: Option<&str>, listening: bool) -> String {
        let client = match space_run {
            Some(space_run) => self.connect_space(space_run, SPACE_TIMING),
            None => Client::anonymous_at(&self.socket).map_err(|err| self.said(err)),
        };
        match client.and_then(|mut client| client.voice_listening(listening).map_err(|err| match err {
            ede_protocol::Error::Failed(failure) => format!("{:?}", failure.code),
            err => format!("error: {err}"),
        })) {
            Ok(generation) => format!("ok {generation}"),
            Err(said) => said,
        }
    }

    /// #EXP-2818, the VM check: what the screen-memory read check
    /// (`screen_run_holds`) answers on `space_run`'s space grant (`Some`) or
    /// on an anonymous connection (`None`): the refusal's code, or what went
    /// through.
    #[cfg(test)]
    pub(crate) fn vm_holds_refused(&self, space_run: Option<&str>, run: &str, root: &str) -> String {
        let client = match space_run {
            Some(space_run) => self.connect_space(space_run, SPACE_TIMING),
            None => Client::anonymous_at(&self.socket).map_err(|err| self.said(err)),
        };
        let mut client = match client {
            Ok(client) => client,
            Err(err) => return format!("no connection: {err}"),
        };
        let (Ok(session), Ok(root)) = (SessionId::new(run), SessionId::new(root)) else { return "bad ids".to_string() };
        match client.screen_run_holds(&session, &root, ede_protocol::Permission::ScreenMemoryRead) {
            Err(ede_protocol::Error::Failed(failure)) => format!("{:?}", failure.code),
            Err(err) => format!("error: {err}"),
            Ok(holds) => format!("went through: {holds:?}"),
        }
    }

    fn connect_as(&self, run: Option<&str>) -> Result<Client, String> {
        let client = match run {
            None => self.connect()?,
            // #EXP-2804 (review S4): a run works on the person's seat only
            // through a grant minted for it, never this process's own.
            Some(run) => match self.connect_run(run, &CAPABILITIES, RUN_TIMING)? {
                Some(client) => client,
                None => return Err(NO_RUN_GRANT.to_string()),
            },
        };
        // #EXP-1514: a space grant is never a person run's: its scope is an
        // agent space, and the person's hold, gate and Esc would not be.
        if client.hello.capabilities.contains(&Capability::Space) || client.hello.unknown_capabilities.iter().any(|name| name == Capability::Space.as_str()) {
            return Err("eDE answered a person run with an agent space's grant; nothing was done.".to_string());
        }
        Ok(client)
    }

    /// #EDE-126: a connection under a space run's own grant. The
    /// invariant: its hello says `[space]` exactly, the run as its
    /// session, and a compositor that makes spaces; anything else is an
    /// error before a single op goes out. Never [`Session::connect`]: a
    /// space run has no hold, no gate and no Esc, so this process's person
    /// grant there would type on the person's seat. #EXP-1514: the
    /// session's kept grant ([`KEPT`]) while it has [`SPACE_CALL_LEFT`],
    /// else one minted now and kept.
    fn connect_space(&self, run: &str, timing: Timing) -> Result<Client, String> {
        let floor = (timing.now)() + SPACE_CALL_LEFT.min(timing.ttl / 2).as_millis() as i64;
        let cached = lock(&KEPT).get(run).filter(|kept| kept.socket == self.socket).and_then(|kept| kept.grants.last()).filter(|grant| grant.expires_at > floor).map(|grant| grant.token.clone());
        let client = match cached.map(|token| self.hello(token)) {
            Some(Ok(client)) => client,
            Some(Err(err)) if !forgotten(&err) => return Err(self.said(err)),
            _ => {
                let mut root = self.connect_token(self.root_token()?)?;
                if !root.hello.capabilities.contains(&Capability::System) {
                    return Err(NO_SPACE_GRANT.to_string());
                }
                // Read before the mint: an older compositor would serve a
                // `[space]` grant the capability-free ops on the person's desk.
                if !root.hello.offers_spaces() {
                    return Err(NO_SPACES.to_string());
                }
                let token = self.mint_kept(&mut root, run, timing)?;
                drop(root);
                self.connect_token(token)?
            }
        };
        if !client.hello.offers_spaces() {
            return Err(NO_SPACES.to_string());
        }
        // Exact: a capability this build does not know is more than `[space]`.
        if client.hello.capabilities != SPACE_CAPABILITIES || !client.hello.unknown_capabilities.is_empty() || client.hello.session_id.as_str() != run {
            return Err(NO_SPACE_GRANT.to_string());
        }
        Ok(client)
    }

    /// A space grant for `run` over `root`, kept ([`KEPT`]).
    /// #EXP-2098: the keeper's renewal of `run`'s kept grant. It only adds
    /// to a space still kept: one closed since the round read it
    /// ([`close_space`] took it out of [`KEPT`] before it returned) is
    /// never put back, and the grant minted for it is revoked at once.
    fn renew_kept(&self, root: &mut Client, run: &str, timing: Timing) -> Result<(), String> {
        let now = (timing.now)();
        let expires_at = now + timing.ttl.as_millis() as i64;
        let session = SessionId::new(run).map_err(|err| err.to_string())?;
        let token = root.mint(session, SPACE_CAPABILITIES.to_vec(), Some(expires_at)).map_err(e("eDE grant"))?.token;
        {
            let mut kept = lock(&KEPT);
            if let Some(entry) = kept.get_mut(run).filter(|entry| entry.socket == self.socket) {
                entry.grants.retain(|grant| grant.expires_at > now);
                entry.grants.push(RunGrant { socket: self.socket.clone(), token, expires_at });
                return Ok(());
            }
        }
        revoke_token(root, token)
    }

    fn mint_kept(&self, root: &mut Client, run: &str, timing: Timing) -> Result<Token, String> {
        let now = (timing.now)();
        let expires_at = now + timing.ttl.as_millis() as i64;
        let session = SessionId::new(run).map_err(|err| err.to_string())?;
        let token = root.mint(session, SPACE_CAPABILITIES.to_vec(), Some(expires_at)).map_err(e("eDE grant"))?.token;
        let mut kept = lock(&KEPT);
        // #EXP-2116: a close (or the run's end) since `open_space` checked
        // [`ADMITTED`] keeps nothing: the grant just minted is revoked.
        // Read under the `KEPT` lock, as `close_spaces` takes both.
        if !lock(&ADMITTED).contains(run) {
            drop(kept);
            revoke_token(root, token)?;
            return Err(crate::host::ENDED.to_string());
        }
        let entry = kept.entry(run.to_string()).or_insert_with(|| Kept { socket: self.socket.clone(), grants: Vec::new(), space: None, held: false });
        if entry.socket != self.socket {
            // Another compositor's (a new login): that one's space is gone.
            *entry = Kept { socket: self.socket.clone(), grants: Vec::new(), space: None, held: false };
        }
        entry.grants.retain(|grant| grant.expires_at > now);
        entry.grants.push(RunGrant { socket: self.socket.clone(), token: token.clone(), expires_at });
        Ok(token)
    }

    /// `run`'s own grant holding `capabilities`; `None` = the root here
    /// cannot mint.
    fn connect_run(&self, run: &str, capabilities: &[Capability], timing: Timing) -> Result<Option<Client>, String> {
        let fresh = (timing.now)() + timing.renew.as_millis() as i64;
        let cached = RUN_GRANTS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(run)
            .and_then(|grants| grants.last())
            .filter(|grant| grant.socket == self.socket && grant.expires_at > fresh)
            .map(|grant| grant.token.clone());
        if let Some(token) = cached {
            match self.hello(token) {
                Ok(client) => return Ok(Some(client)),
                Err(err) if forgotten(&err) => {}
                Err(err) => return Err(self.said(err)),
            }
        }
        let mut root = self.connect_token(self.root_token()?)?;
        if !root.hello.capabilities.contains(&Capability::System) {
            return Ok(None);
        }
        let now = (timing.now)();
        let expires_at = now + timing.ttl.as_millis() as i64;
        let session = SessionId::new(run).map_err(|err| err.to_string())?;
        // #EXP-2804: minted for the turn the person allowed: eDE refuses
        // `input:person` (and a capture of their desk) for any other.
        let turn = lock(&ALLOWED_TURNS).get(run).cloned().map(RunId::new).transpose().map_err(|err| err.to_string())?;
        let token = root.mint_for_run(session, turn, capabilities.to_vec(), Some(expires_at)).map_err(e("eDE grant"))?.token;
        drop(root);
        {
            let mut runs = RUN_GRANTS.lock().unwrap_or_else(|p| p.into_inner());
            let grants = runs.entry(run.to_string()).or_default();
            grants.retain(|grant| grant.expires_at > now);
            grants.push(RunGrant { socket: self.socket.clone(), token: token.clone(), expires_at });
        }
        self.connect_token(token).map(Some)
    }

    /// #EXP-1514: the gate in a space run's own path, before a grant is
    /// minted or a space made: the compositor said `ready` within
    /// [`READY_FOR`], or says it now. A run admitted while the desktop did
    /// not answer, or on an eDE that says only `spaces` (0.2.29), makes no
    /// space. `Ok` = how many spaces it holds at most, when it says.
    fn space_ready(&self) -> Result<Option<u32>, String> {
        let fresh = READINESS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&self.socket)
            .and_then(|(said, _)| said.clone())
            .filter(|said| said.offer == SpaceOffer::Offered && said.at.elapsed() < READY_FOR);
        let said = match fresh {
            Some(said) => said,
            None => {
                let said = ask(self, GATE_WITHIN);
                remember(&self.socket, said.clone());
                said
            }
        };
        match said.offer {
            SpaceOffer::Offered => Ok(said.max),
            offer => Err(no_space(&offer)),
        }
    }

    /// #EXP-1514 (rows 7 and 8): what a refused `create_space` tells the
    /// agent, by its code: `limit` with as many spaces open as the desktop
    /// holds = full, with fewer = out of memory; `unavailable` = it could
    /// not make one.
    fn refused_space(&self, err: &ede_protocol::Error) -> String {
        let ede_protocol::Error::Failed(failure) = err else { return format!("eDE space: {err}") };
        if stopped_by_user(err) {
            return STOPPED_BY_USER.to_string();
        }
        match failure.code {
            ErrorCode::Limit => {
                let max = READINESS.lock().unwrap_or_else(|p| p.into_inner()).get(&self.socket).and_then(|(said, _)| said.as_ref()?.max);
                let open = self.root_token().and_then(|root| self.connect_token(root)).ok().and_then(|mut root| root.spaces().ok()).map(|spaces| spaces.len());
                match (max, open) {
                    (Some(max), Some(open)) if open < max as usize => SPACES_OUT_OF_MEMORY.to_string(),
                    (Some(max), _) => format!("Every agent space on this desktop is in use ({max} at most). {SPACES_FULL}"),
                    (None, _) => format!("Every agent space on this desktop is in use. {SPACES_FULL}"),
                }
            }
            ErrorCode::Unavailable => format!("This desktop could not make an agent space: {}.", failure.message),
            _ => format!("eDE space: {err}"),
        }
    }

    /// #EXP-1514 (D 5, C 12): ONE keeper for this compositor: a thread that
    /// keeps every kept space's grant alive while no call does (a renewal
    /// runs only inside a call, and the compositor closes a space whose
    /// grant stayed expired), and says `space_busy` for every kept session
    /// whose turn runs (D 10). It wakes every [`Timing::tick`] and compares
    /// the wall clock, so the first round after a suspend renews them all.
    /// It ends when nothing is kept here; the next kept space starts it.
    fn ensure_keeper(&self, timing: Timing) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let mine = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        match lock(&KEEPERS).entry(self.socket.clone()) {
            std::collections::hash_map::Entry::Occupied(_) => return,
            std::collections::hash_map::Entry::Vacant(slot) => drop(slot.insert(mine)),
        }
        let session = self.clone();
        let _ = std::thread::Builder::new().name("computer-use-space-keeper".into()).spawn(move || loop {
            std::thread::sleep(timing.tick);
            let mut keepers = lock(&KEEPERS);
            if keepers.get(&session.socket) != Some(&mine) {
                return;
            }
            if !lock(&KEPT).values().any(|kept| kept.socket == session.socket) {
                keepers.remove(&session.socket);
                return;
            }
            drop(keepers);
            session.keeper_round(timing);
        });
    }

    /// One round of the keeper: every kept grant with less than
    /// [`Timing::renew`] left is minted anew, all over ONE root connection;
    /// then `space_busy` for each kept session whose turn runs.
    fn keeper_round(&self, timing: Timing) {
        let fresh = (timing.now)() + timing.renew.as_millis() as i64;
        let due: Vec<String> = lock(&KEPT)
            .iter()
            .filter(|(_, kept)| kept.socket == self.socket && kept.space.is_some() && kept.grants.last().is_none_or(|grant| grant.expires_at <= fresh))
            .map(|(run, _)| run.clone())
            .collect();
        if !due.is_empty() {
            match self.root_token().and_then(|root| self.connect_token(root)) {
                Ok(mut root) => {
                    for run in due {
                        if let Err(err) = self.renew_kept(&mut root, &run, timing) {
                            log::debug!("computer use: a kept agent space's eDE grant was not renewed: {err}");
                        }
                    }
                }
                Err(err) => log::debug!("computer use: the kept agent spaces' eDE grants were not renewed: {err}"),
            }
        }
        let now = (timing.now)();
        let turns = lock(&TURNS).clone();
        let busy: Vec<Token> = lock(&KEPT)
            .iter()
            .filter(|(run, kept)| kept.socket == self.socket && kept.space.is_some() && turns.contains(*run))
            .filter_map(|(_, kept)| kept.grants.last().filter(|grant| grant.expires_at > now).map(|grant| grant.token.clone()))
            .collect();
        for token in busy {
            // An older compositor cannot read it: its spaces never give way.
            if let Err(err) = self.hello(token).and_then(|mut client| client.space_busy()) {
                log::debug!("computer use: space_busy was not said: {err}");
            }
        }
    }

    /// #EXP-1514: the spaces of `runs` close: each `destroy_space` (the one
    /// kept, or any the compositor lists for the session: another
    /// process's grant may keep it, a revoke alone would not close it),
    /// then this host's revokes, over one root connection. A run of them
    /// makes no new space until its next grant.
    fn close_spaces(&self, runs: &[String]) {
        // #EDE-27: their spaces' listings go with them.
        for run in runs {
            crate::ax::forget(run);
        }
        if runs.is_empty() {
            return;
        }
        let mut grants = Vec::new();
        {
            let (mut kept, mut admitted) = (lock(&KEPT), lock(&ADMITTED));
            for run in runs {
                admitted.remove(run);
                if kept.get(run).is_some_and(|kept| kept.socket == self.socket) {
                    grants.extend(kept.remove(run).map(|kept| kept.grants).unwrap_or_default());
                }
            }
        }
        let closed = self.root_token().and_then(|root| self.connect_token(root)).and_then(|mut root| {
            let spaces = root.spaces().map_err(e("eDE spaces"))?;
            for space in spaces.into_iter().filter(|space| runs.iter().any(|run| run == space.session_id.as_str())) {
                match root.destroy_space(space.id) {
                    Err(err) if !err.has_code(ErrorCode::NotFound) => return Err(format!("eDE space: {err}")),
                    _ => {}
                }
            }
            let now = now_ms();
            for grant in grants.into_iter().filter(|grant| grant.expires_at > now) {
                revoke_token(&mut root, grant.token)?;
            }
            Ok(())
        });
        if let Err(err) = closed {
            log::warn!("computer use: an agent space was not closed: {err}");
        }
    }

    /// #EXP-1514 (row 15): the hold of `run`'s space at the host's start
    /// goes and its own grants decide: this host's grants are revoked, its
    /// space is not destroyed. (Also a grant minted for a space that could
    /// not be made.)
    fn drop_hold(&self, run: &str) {
        let grants = {
            let mut kept = lock(&KEPT);
            match kept.get(run) {
                Some(entry) if entry.socket == self.socket => kept.remove(run).map(|kept| kept.grants).unwrap_or_default(),
                _ => return,
            }
        };
        let now = now_ms();
        let live: Vec<Token> = grants.into_iter().filter(|grant| grant.expires_at > now).map(|grant| grant.token).collect();
        let dropped = self.root_token().and_then(|root| self.connect_token(root)).and_then(|mut root| live.into_iter().try_for_each(|token| revoke_token(&mut root, token)));
        if let Err(err) = dropped {
            log::warn!("computer use: a held agent space's eDE grant was not revoked: {err}");
        }
    }

    /// The person run `run`'s grants on this compositor end; the compositor
    /// forgets them.
    fn end_run(&self, run: &str) {
        let grants = {
            let mut runs = lock(&RUN_GRANTS);
            let Some(grants) = runs.get_mut(run) else { return };
            let ours: Vec<RunGrant> = grants.iter().filter(|grant| grant.socket == self.socket).cloned().collect();
            grants.retain(|grant| grant.socket != self.socket);
            if grants.is_empty() {
                runs.remove(run);
            }
            ours
        };
        let now = now_ms();
        let live: Vec<Token> = grants.into_iter().filter(|grant| grant.expires_at > now).map(|grant| grant.token).collect();
        if live.is_empty() {
            return;
        }
        let revoked = self.root_token().and_then(|root| self.connect_token(root)).and_then(|mut root| live.into_iter().try_for_each(|token| revoke_token(&mut root, token)));
        if let Err(err) = revoked {
            log::warn!("computer use: a run's eDE grant was not revoked: {err}");
        }
    }

    /// A connection under this process's own grant, minted on first use
    /// (or again when the compositor no longer knows it: a restart).
    fn connect(&self) -> Result<Client, String> {
        let cached = GRANT.lock().unwrap_or_else(|p| p.into_inner()).clone().filter(|(socket, _)| *socket == self.socket).map(|(_, token)| token);
        if let Some(token) = cached {
            match self.hello(token) {
                Ok(client) => return Ok(client),
                Err(err) if forgotten(&err) => {}
                Err(err) => return Err(self.said(err)),
            }
        }
        let mut root = self.connect_token(self.root_token()?)?;
        let token = if root.hello.capabilities.contains(&Capability::System) {
            let session = SessionId::new(SCREEN_MEMORY).map_err(|err| err.to_string())?;
            root.mint(session, PROCESS_CAPABILITIES.to_vec(), None).map_err(e("eDE grant"))?.token
        } else {
            root.token().clone()
        };
        // #EXP-2804: a compositor that has not heard this app's Agent space
        // only yet (this process's first grant there, or a restart) hears it
        // now; every change after is told by `set_work_display`.
        let space_only = crate::work_display().as_deref().map(str::trim) == Some(crate::work_screen::SPACE_PICK);
        match root.set_space_only(space_only) {
            Ok(()) | Err(ede_protocol::Error::Unsupported(_)) => {}
            Err(err) => log::warn!("computer use: eDE was not told the Work screen's Agent space only: {err}"),
        }
        drop(root);
        *GRANT.lock().unwrap_or_else(|p| p.into_inner()) = Some((self.socket.clone(), token.clone()));
        self.connect_token(token)
    }

    /// Forget the cached grant and have the compositor forget it too; the
    /// next connection mints a new one. A token handed to this process
    /// (`EDE_TOKEN` without `system`) is not ours to revoke.
    fn revoke(&self) {
        let cached = GRANT.lock().unwrap_or_else(|p| p.into_inner()).take_if(|(socket, _)| *socket == self.socket);
        let Some((_, token)) = cached else { return };
        let revoked = self.root_token().and_then(|root| self.connect_token(root)).and_then(|mut root| {
            if *root.token() == token {
                return Ok(());
            }
            root.call(Request::RevokeGrant { token }).map(|_| ()).map_err(e("eDE grant"))
        });
        if let Err(err) = revoked {
            log::warn!("computer use: the eDE grant was not revoked: {err}");
        }
    }
}

/// The backend under this process's own grant.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn open(session: &Session) -> Result<Box<dyn Backend>, String> {
    open_as(session, None, Target::Person)
}

/// The backend for `run`'s call on `target`, under its own grant
/// ([`Session::connect_as`]; a space run's: [`Session::connect_space`], and
/// its space, made on its first call). #EDE-193: a space run's grants are
/// the keeper's ([`SPACE_TIMING`]), never a person run's 15 minutes.
pub(crate) fn open_as(session: &Session, run: Option<&str>, target: Target) -> Result<Box<dyn Backend>, String> {
    let ede = |client, space| Ede { client: Mutex::new(client), session: session.clone(), run: run.map(str::to_string), target, space, notice: Mutex::new(None) };
    if target == Target::Person {
        return Ok(Box::new(ede(session.connect_as(run)?, None)));
    }
    open_space(session, run.ok_or("An agent space belongs to a run.")?, target, SPACE_TIMING)
}

fn open_space(session: &Session, run: &str, target: Target, timing: Timing) -> Result<Box<dyn Backend>, String> {
    let ede = |client, space| Ede { client: Mutex::new(client), session: session.clone(), run: Some(run.to_string()), target, space, notice: Mutex::new(None) };
    // #EXP-1514: a session without an admitted run (its end came first, or
    // its space was closed since its grant) makes no grant and no space.
    // #EXP-2116: the host does not serialise a run's calls against
    // `close_space` (the teardown sweep, a sign-out and a person launch
    // close without waiting for them), so a close may land after this
    // check: `mint_kept` reads `ADMITTED` again under the `KEPT` lock, and
    // `keep_space` once the space is there (destroying it when closed).
    if !lock(&ADMITTED).contains(run) {
        return Err(crate::host::ENDED.to_string());
    }
    let kept = lock(&KEPT).get(run).filter(|kept| kept.socket == session.socket).and_then(|kept| kept.space.clone());
    // No grant is minted and no space made on a desktop that does not say
    // a space is ready.
    if kept.is_none() {
        session.space_ready()?;
    }
    let mut client = session.connect_space(run, timing)?;
    session.ensure_keeper(timing);
    let space = match kept {
        Some(space) => space,
        None => {
            // The session's space may be there already (another process of
            // this host made it, a restart before the adoption): it is
            // driven as it is, never told new.
            let listed = client.spaces().ok().and_then(|spaces| spaces.into_iter().next());
            let had = lock(&HAD).contains(run);
            let space = match listed {
                Some(space) => keep_space(session, run, space)?,
                None => {
                    let made = create_space(session, &mut client, run);
                    // No space, nothing to keep: the grant goes.
                    if made.is_err() {
                        session.drop_hold(run);
                    }
                    // "New and empty" only when it is true: the session had one.
                    match made? {
                        _ if had => return Err(SPACE_ENDED.to_string()),
                        space => space,
                    }
                }
            };
            space
        }
    };
    Ok(Box::new(ede(client, Some(space))))
}

/// `space` is `run`'s kept space; the first one a session ever had is told
/// to the host ([`crate::set_space_made_observer`]: its run record's
/// `had_space`). #EXP-2116: a space whose run was closed (or ended) while
/// it was made is no one's: it is destroyed, and the call says ended.
fn keep_space(session: &Session, run: &str, space: SpaceInfo) -> Result<SpaceInfo, String> {
    {
        let mut kept = lock(&KEPT);
        let admitted = lock(&ADMITTED).contains(run);
        match kept.get_mut(run).filter(|kept| kept.socket == session.socket) {
            Some(kept) if admitted => kept.space = Some(space.clone()),
            _ => {
                drop(kept);
                session.close_spaces(&[run.to_string()]);
                return Err(crate::host::ENDED.to_string());
            }
        }
    }
    if lock(&HAD).insert(run.to_string()) {
        let hook = lock(&MADE).clone();
        if let Some(hook) = hook {
            hook(run);
        }
    }
    Ok(space)
}

/// A space for `run`, kept for its session's next calls and runs.
fn create_space(session: &Session, client: &mut Client, run: &str) -> Result<SpaceInfo, String> {
    let space = client.create_space(SPACE_SIZE.0, SPACE_SIZE.1).map_err(|err| session.refused_space(&err))?;
    keep_space(session, run, space)
}

pub(crate) struct Ede {
    client: Mutex<Client>,
    session: Session,
    /// The run whose grant this is; `None` = the process's.
    run: Option<String>,
    target: Target,
    /// A space run's space; `None` = the person's desk.
    space: Option<SpaceInfo>,
    /// #EDE-162: what the space's compositor said with the last capture
    /// (an app's GPU path failed, the space draws in software now).
    notice: Mutex<Option<String>>,
}

fn e(what: &str) -> impl Fn(ede_protocol::Error) -> String + '_ {
    move |err| format!("{what}: {err}")
}

/// `revoke_grant` of `token`; one the compositor no longer lists (it drops
/// expired grants, #EXP-1514) is gone already.
fn revoke_token(root: &mut Client, token: Token) -> Result<(), String> {
    match root.call(Request::RevokeGrant { token }) {
        Err(err) if !err.has_code(ErrorCode::NotFound) => Err(format!("eDE grant: {err}")),
        _ => Ok(()),
    }
}

/// #EXP-1994: the compositor no longer knows the grant (it restarted, or
/// the grant expired): mint a new one. Its code says so, whatever its words.
fn forgotten(err: &ede_protocol::Error) -> bool {
    err.has_code(ErrorCode::Unauthorized)
}

/// evdev `BTN_LEFT` / `BTN_RIGHT` / `BTN_MIDDLE`.
fn evdev_button(button: Button) -> u32 {
    match button {
        Button::Left => 0x110,
        Button::Right => 0x111,
        Button::Middle => 0x112,
    }
}

/// Our window ids are the compositor's `w<n>`.
fn window_number(id: &WindowId) -> Option<u64> {
    id.as_str().strip_prefix('w')?.parse().ok()
}

/// `argb8888` (little-endian `0xAARRGGBB` words, `stride` bytes a row) → RGBA8.
fn rgba_of(capture: &ede_protocol::Capture) -> Result<Image, String> {
    let info = &capture.info;
    if info.format != "argb8888" {
        return Err(format!("Unsupported eDE capture format {:?}.", info.format));
    }
    // Little-endian `0xAARRGGBB` words are B, G, R, A bytes.
    let (width, height, stride) = (info.width.max(0) as u32, info.height.max(0) as u32, info.stride.max(0) as usize);
    Image::from_bgra(&capture.pixels, width, height, stride).ok_or_else(|| "The eDE capture is short.".to_string())
}

impl Ede {
    /// One exchange. A space run's `not_found` may mean its space ended:
    /// then a new one is made and the answer says so ([`SPACE_ENDED`]).
    fn ask<T>(&self, what: &str, call: impl FnOnce(&mut Client) -> Result<T, ede_protocol::Error>) -> Result<T, String> {
        self.ask_told(call, |err| format!("{what}: {err}"))
    }

    /// [`Ede::ask`] with the answer's words of `told`.
    fn ask_told<T>(&self, call: impl FnOnce(&mut Client) -> Result<T, ede_protocol::Error>, told: impl FnOnce(&ede_protocol::Error) -> String) -> Result<T, String> {
        let mut client = self.client.lock().unwrap_or_else(|p| p.into_inner());
        call(&mut client).map_err(|err| {
            if stopped_by_user(&err) {
                return STOPPED_BY_USER.to_string();
            }
            self.space_ended(&mut client, &err).unwrap_or_else(|| told(&err))
        })
    }

    fn space_ended(&self, client: &mut Client, err: &ede_protocol::Error) -> Option<String> {
        let (space, run) = (self.space.as_ref()?, self.run.as_deref()?);
        if !matches!(err, ede_protocol::Error::Failed(failure) if failure.code == ede_protocol::ErrorCode::NotFound) {
            return None;
        }
        if client.spaces().ok()?.iter().any(|live| live.id == space.id) {
            return None;
        }
        if let Some(kept) = lock(&KEPT).get_mut(run) {
            kept.space = None;
        }
        crate::ax::forget(run);
        Some(match self.session.space_ready().and_then(|_| create_space(&self.session, client, run)) {
            Ok(_) => SPACE_ENDED.to_string(),
            // #EDE-272: Stop ended it; the refusal says so on its own.
            Err(err) if err == STOPPED_BY_USER => err,
            Err(err) => format!("The agent space had ended, and no new one was made. {err}"),
        })
    }

    fn input(&self, event: InputEvent) -> Result<(), String> {
        self.ask("eDE input", |client| client.input(event))
    }

    fn keysym(&self, keysym: u32, pressed: bool) -> Result<(), String> {
        self.input(InputEvent::Keysym { keysym, pressed })
    }
}

impl Backend for Ede {
    fn target(&self) -> Target {
        self.target
    }

    // #EDE-80: the compositor releases what a run drove when its hold or
    // its connection ends (and refuses a release after the person's Esc).
    fn lets_go_itself(&self) -> bool {
        true
    }

    fn displays(&self) -> Result<Vec<DisplayInfo>, String> {
        // #EDE-91: the person's desk only. #EDE-126: a space run is
        // listed its own space's output and nothing else.
        let outputs = self.ask("eDE outputs", Client::outputs)?;
        let outputs = if self.space.is_some() { outputs } else { ede_protocol::persons(outputs) };
        if outputs.is_empty() {
            return Err("eDE has no output.".to_string());
        }
        let connectors: Vec<Option<String>> = outputs.iter().map(|output| Some(output.name.clone())).collect();
        // The person's displays only: nothing reads a space's by its rect.
        if self.space.is_none() {
            *PIXELS.lock().unwrap_or_else(|p| p.into_inner()) =
                outputs.iter().map(|output| ((output.x, output.y, output.width.max(1) as u32, output.height.max(1) as u32), pixels_of(output))).collect();
        }
        let displays: Vec<DisplayInfo> = outputs
            .into_iter()
            .enumerate()
            .map(|(index, output)| DisplayInfo {
                id: format!("output:{}", output.name),
                x: output.x,
                y: output.y,
                width: output.width.max(1) as u32,
                height: output.height.max(1) as u32,
                // eDE lays outputs out left to right from the first.
                primary: index == 0,
                name: output.name,
                connector: None,
            })
            .collect();
        finish_displays(displays, &connectors).ok_or_else(|| "eDE has no output.".to_string())
    }

    fn screenshot(&self, display: &DisplayInfo) -> Result<Image, String> {
        let target = CaptureTarget::Output { name: display.name.clone() };
        // #EXP-2804: no run's (screen memory, the doctor): on this app's
        // own root connection, which sees the person's desk without a
        // run's yes and controls nothing on it. A run's capture is always
        // its own grant's.
        let capture = if self.run.is_none() && self.target == Target::Person {
            let mut root = self.session.connect_token(self.session.root_token()?)?;
            root.capture(target).map_err(|err| format!("eDE capture: {err}"))?
        } else {
            self.ask("eDE capture", |client| client.capture(target))?
        };
        if let Some(notice) = capture.info.notice.clone() {
            *self.notice.lock().unwrap() = Some(notice);
        }
        rgba_of(&capture)
    }

    fn take_notice(&self) -> Option<String> {
        self.notice.lock().unwrap().take()
    }

    fn cursor_position(&self) -> Result<(i32, i32), String> {
        let at = self.ask("eDE pointer", Client::pointer)?;
        Ok((at.x.round() as i32, at.y.round() as i32))
    }

    fn list_windows(&self) -> Result<Vec<WindowInfo>, String> {
        // #EXP-2804: no run's (screen memory, its excluded apps): on the
        // root connection, as its capture; a grant without a run's yes
        // learns no window's title or app.
        let mut root = if self.run.is_none() && self.target == Target::Person { Some(self.session.connect_token(self.session.root_token()?)?) } else { None };
        let windows = match root.as_mut() {
            Some(root) => root.windows().map_err(|err| format!("eDE windows: {err}"))?,
            None => self.ask("eDE windows", Client::windows)?,
        };
        // An eDE without workspaces parks nothing; a space has none (the
        // op is the person's and never sent from one).
        let space = self.space.is_some();
        let workspaces = match root.as_mut() {
            Some(root) => root.workspaces().ok(),
            None if space => None,
            None => self.client.lock().unwrap().workspaces().ok(),
        };
        let active = if space { None } else { workspaces.and_then(|all| all.into_iter().find(|workspace| workspace.active)).map(|workspace| workspace.index) };
        // The compositor lists bottom to top, then parked and minimized
        // ones: neither is on screen (#EXP-1897); an agent space's is not
        // the person's (#EDE-91).
        Ok(windows
            .into_iter()
            .rev()
            .filter(|window| (space || window.is_persons()) && !window.minimized && active.is_none_or(|active| window.workspace == active))
            .filter_map(|window| {
                Some(WindowInfo {
                    id: window_number(&window.id)?,
                    title: window.title.unwrap_or_default(),
                    app: window.app_id.unwrap_or_default(),
                    pid: None,
                    x: window.x,
                    y: window.y,
                    width: window.width.max(0) as u32,
                    height: window.height.max(0) as u32,
                    active: window.focused,
                    fullscreen: window.fullscreen,
                })
            })
            .collect())
    }

    fn activate_window(&self, id: u64) -> Result<(), String> {
        let window = WindowId::new(format!("w{id}")).map_err(|err| err.to_string())?;
        self.ask("eDE focus", |client| client.focus(window))
    }

    fn mouse_move(&self, x: i32, y: i32) -> Result<(), String> {
        self.input(InputEvent::PointerMotion { x: f64::from(x), y: f64::from(y) })
    }

    fn mouse_button(&self, button: Button, down: bool) -> Result<(), String> {
        self.input(InputEvent::PointerButton { button: evdev_button(button), pressed: down })
    }

    fn scroll(&self, dx: i32, dy: i32) -> Result<(), String> {
        self.input(InputEvent::PointerAxisDiscrete { dx, dy })
    }

    fn key(&self, key: Key, down: bool) -> Result<(), String> {
        self.keysym(super::linux::keysym_of(key), down)
    }

    fn char_stroke(&self, ch: char, down: bool) -> Result<(), String> {
        self.keysym(super::linux::char_keysym(ch), down)
    }

    fn lock(&self, on_esc: Box<dyn Fn() + Send + Sync>) -> Result<Box<dyn LockGuard>, String> {
        // #EDE-126: the hold is the person's; a space has none to take.
        if self.space.is_some() {
            return Err("an agent space has no input to hold".to_string());
        }
        Ok(Box::new(Hold::take(self.session.connect_as(self.run.as_deref())?, on_esc)?))
    }

    fn clipboard(&self) -> Result<Box<dyn Clipboard + '_>, String> {
        Ok(Box::new(EdeClipboard { client: &self.client, set: Mutex::new(None) }))
    }

    /// No environment and no wrapper of ours: the compositor's launch
    /// decides both (the space's socket and runtime directory, never the
    /// person's displays or bus; which profile an app gets).
    fn launch(&self, argv: &[String], cwd: Option<&str>) -> Result<u32, String> {
        if self.space.is_none() {
            return Err("Only a run in an agent space starts programs.".to_string());
        }
        // #EXP-1514 (row 8): a space that cannot start more, by its code.
        let program = argv.first().map_or("it", String::as_str);
        self.ask_told(
            |client| client.launch(argv.to_vec(), Default::default(), cwd.map(str::to_string)),
            |err| match err {
                ede_protocol::Error::Failed(failure) if matches!(failure.code, ErrorCode::Limit | ErrorCode::Unavailable) => {
                    format!("The agent space could not start {program}: {}.", failure.message)
                }
                err => format!("eDE launch: {err}"),
            },
        )
    }

    /// #EDE-27: the space's a11y bus through its session bus (the
    /// compositor hands it to this grant only), read guarded: protected
    /// apps by the pids of their windows and the compositor's list.
    fn accessibility(&self) -> Result<crate::ax::Accessibility, String> {
        let space = self.space.as_ref().ok_or_else(|| crate::ax::ONLY_SPACES.to_string())?;
        let access = self.ask_told(
            |client| client.space_accessibility(),
            |err| match err {
                ede_protocol::Error::Failed(failure) if failure.code == ErrorCode::Unavailable => format!("{}.", failure.message),
                err => format!("eDE space_accessibility: {err}"),
            },
        )?;
        // The second layer (the compositor keeps protected apps off the
        // bus): only what it vouched for is read, failing closed.
        let guard = epilot_tree::Guard {
            identities: Vec::new(),
            pids: access.windows.iter().filter(|w| w.protected).filter_map(|w| w.pid).collect(),
            processes: Some(access.processes.iter().map(|p| (p.pid, p.protected)).collect()),
        };
        let tree = epilot_tree::atspi::AtspiBackend::connect(&access.bus, guard).map_err(|err| format!("This space's apps cannot be read: {err}."))?;
        let windows = access
            .windows
            .iter()
            .map(|w| epilot_tree::WindowPlace { pid: w.pid, title: w.title.clone(), x: w.x, y: w.y, width: w.width, height: w.height, surface_x: w.surface_x, surface_y: w.surface_y })
            .collect();
        Ok(crate::ax::Accessibility { key: format!("{}{}{:?}", self.run.as_deref().unwrap_or(""), crate::ax::KEY_SEP, space.id), tree: Box::new(tree), windows })
    }
}

/// How often [`Clipboard::wait_pasted`] asks `clipboard_taken`.
const TAKEN_POLL: Duration = Duration::from_millis(25);

/// The compositor's clipboard over the backend's connection.
struct EdeClipboard<'a> {
    client: &'a Mutex<Client>,
    /// The serial of the selection [`Clipboard::set_text`] set.
    set: Mutex<Option<u64>>,
}

/// An eDE without the clipboard ops cannot read them (#EXP-1994: it says
/// so by answering without the call's id, whatever its words).
fn clipboard_error(what: &'static str) -> impl Fn(ede_protocol::Error) -> String {
    move |err| match err {
        ede_protocol::Error::Unsupported(_) => "This eDE is too old for the clipboard; update eDE.".to_string(),
        err => format!("eDE {what}: {err}"),
    }
}

/// `set_text`'s types: every text type carrying the UTF-8 text, the
/// secret hint when sensitive (the compositor adds it too).
fn text_items(text: &str, sensitive: bool) -> Vec<ClipboardItem> {
    let mut items: Vec<ClipboardItem> = CLIPBOARD_TEXT_MIMES.iter().map(|mime| ClipboardItem { mime: mime.to_string(), data: text.as_bytes().to_vec() }).collect();
    if sensitive {
        items.push(ClipboardItem { mime: CLIPBOARD_SECRET_HINT.into(), data: b"secret".to_vec() });
    }
    items
}

impl EdeClipboard<'_> {
    fn client(&self) -> std::sync::MutexGuard<'_, Client> {
        self.client.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl Clipboard for EdeClipboard<'_> {
    fn change_count(&self) -> Result<u64, String> {
        self.client().clipboard_serial().map_err(clipboard_error("clipboard"))
    }

    fn save(&self) -> Result<SavedClipboard, String> {
        let snapshot = self.client().clipboard_snapshot().map_err(clipboard_error("clipboard"))?;
        // An eDE from before `unread` dropped types without saying so: partial.
        let partial = !snapshot.is_whole();
        Ok(SavedClipboard { formats: snapshot.items.into_iter().map(|item| (item.mime, item.data)).collect(), partial })
    }

    fn set_text(&self, text: &str, sensitive: bool) -> Result<(), String> {
        let serial = self.client().clipboard_set_transient(text_items(text, sensitive), sensitive).map_err(clipboard_error("clipboard"))?;
        *self.set.lock().unwrap_or_else(|p| p.into_inner()) = Some(serial);
        Ok(())
    }

    fn wait_pasted(&self, timeout: Duration) -> Pasted {
        let Some(serial) = *self.set.lock().unwrap_or_else(|p| p.into_inner()) else { return Pasted::Missed };
        let until = std::time::Instant::now() + timeout;
        loop {
            match self.client().clipboard_taken(serial) {
                Ok(taken) if taken.taken => return Pasted::Taken,
                // Someone else took the clipboard first.
                Ok(taken) if taken.serial != serial => return Pasted::Missed,
                Ok(_) => {}
                Err(_) => return Pasted::Missed,
            }
            if std::time::Instant::now() >= until {
                return Pasted::Missed;
            }
            std::thread::sleep(TAKEN_POLL);
        }
    }

    fn restore(&self, saved: SavedClipboard) -> Result<(), String> {
        let sensitive = saved.formats.iter().any(|(mime, _)| mime == CLIPBOARD_SECRET_HINT);
        let items = saved.formats.into_iter().map(|(mime, data)| ClipboardItem { mime, data }).collect();
        self.client().clipboard_set(items, sensitive).map(|_| ()).map_err(clipboard_error("clipboard"))
    }

    fn text(&self) -> Result<Option<String>, String> {
        self.client().clipboard_text().map(|text| text.text).map_err(clipboard_error("clipboard"))
    }
}

/// The hold, on a connection of its own; a thread waits for the person's Esc.
struct Hold {
    stream: UnixStream,
    /// Set by the guard's drop: the close the thread then reads is ours.
    dropped: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Hold {
    fn take(mut client: Client, on_esc: Box<dyn Fn() + Send + Sync>) -> Result<Hold, String> {
        client.hold_input().map_err(e("eDE hold"))?;
        let stream = client.try_clone_stream().map_err(|err| format!("eDE hold: {err}"))?;
        let dropped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ours = dropped.clone();
        std::thread::Builder::new()
            .name("computer-use-lock".into())
            .spawn(move || loop {
                match client.next_event() {
                    Ok(event) if event.kind == ede_protocol::events::INPUT_ESCAPE => {
                        on_esc();
                        return;
                    }
                    Ok(_) => {}
                    // Closed. By the guard's drop: done. Otherwise the
                    // compositor went away and the hold with it: the host
                    // must not believe the input is still held, so it
                    // hears an abort (#EXP-1893).
                    Err(_) => {
                        if !ours.load(std::sync::atomic::Ordering::SeqCst) {
                            on_esc();
                        }
                        return;
                    }
                }
            })
            .map_err(|err| format!("lock thread: {err}"))?;
        Ok(Hold { stream, dropped })
    }
}

impl LockGuard for Hold {}

impl Drop for Hold {
    /// Closing the connection ends the hold; never joins (this may run on
    /// the lock's own thread, inside `on_esc`).
    fn drop(&mut self) {
        self.dropped.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

#[cfg(test)]
#[path = "ede_test_client.rs"]
mod test_client;

#[cfg(test)]
mod tests;
