//! The seat's CLIPBOARD for ePilot's paste (`ede-protocol`'s `clipboard_*`
//! ops): a serial that moves on every selection change, a snapshot of
//! every type the selection offers, a selection the compositor owns itself
//! (served from memory to the focused client and to Xwayland), and whether
//! a client read it.
//!
//! Nothing here blocks the event loop: a client's (or Xwayland's) types
//! are read through pipes the loop polls, one type at a time, each with a
//! [`ede_protocol::CLIPBOARD_READ_MS`] timeout, and the call's reply is
//! deferred until the read is done ([`Ede::ipc_reply_later`]). Our own
//! bytes go out the same way. Contents are never logged.
//!
//! #EDE-126: every desk has its own ([`crate::desk::Desk::clipboard`]). A
//! read keeps its desk's id across turns of the loop and looks the desk up
//! again each time: a space that closed under it ends the read
//! ([`Ede::clipboard_closed`]). #EDE-138: each desk's Xwayland (the
//! person's, a space's own) shares that desk's CLIPBOARD and no other.
//!
//! eDE has no wlr/ext data-control global: a Wayland client reads the
//! selection while it holds the keyboard (Wayland's rule). #EDE-365: the X11
//! apps on the person's Xwayland read it freely, focused or not, as on any
//! desktop (a clipboard manager, xclip); a space's X11 client only while it
//! holds its space's keyboard, and only its space's (`allow_selection_access`).
//! #EDE-315: eDE's own clipboard manager is the shell's, over ede-protocol:
//! every desk's change is announced to `system` subscribers
//! ([`Ede::clipboard_announce`], `clipboard.changed`, no types or bytes),
//! and [`Want::History`] reads what a history keeps. A selection whose
//! offered types carry a password manager's hint ([`is_secret`]), made in a
//! protected window, or a sensitive one of ours, is refused from its type
//! list alone: its source is never asked for a byte.
//!
//! The compositor is the clipboard manager instead: every copy a client
//! (Wayland or X11) makes is read into memory as it is set ([`Want::Keep`]:
//! its text types and one picture type, [`KEEP_TOTAL`] at most), and when
//! that client quits with the selection still its own ("Copy error and
//! quit"), the kept copy becomes our selection ([`Ede::clipboard_source_gone`]).
//! A copy marked secret ([`is_secret`]) or made while a
//! protected surface ([`crate::protected`]) holds the keyboard is never kept.

use std::{
    cell::Cell,
    collections::VecDeque,
    io::{Read, Write},
    os::fd::OwnedFd,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use ede_protocol::{is_secret, ClipboardItem, ClipboardSnapshot, ClipboardTaken, ClipboardText, ErrorCode, Failure, CLIPBOARD_ITEM_MAX, CLIPBOARD_READ_MS, CLIPBOARD_SECRET_HINT, CLIPBOARD_TEXT_MIMES, CLIPBOARD_TOTAL_MAX};
use smithay::{
    reexports::{
        calloop::{
            generic::Generic,
            timer::{TimeoutAction, Timer},
            Interest, Mode, PostAction, RegistrationToken,
        },
        rustix::{
            fs::{fcntl_setfl, OFlags},
            pipe::{pipe_with, PipeFlags},
        },
    },
    wayland::selection::data_device::{clear_data_device_selection, request_data_device_client_selection, set_data_device_selection},
};

use crate::{desk::DeskId, state::Ede};

/// A whole snapshot gives up after this long, whatever is left unread.
const SNAPSHOT_MS: u64 = 3000;
/// Our bytes to a reader that stopped reading are dropped after this long.
const WRITE_MS: u64 = 10_000;
/// What a kept copy holds at most (its text and one picture).
pub const KEEP_TOTAL: usize = 8 << 20;
/// A type no source offers: asks smithay whether a client's selection is
/// still there without asking the client anything.
const PROBE_MIME: &str = "\u{0}ede-probe";
/// X11's selection plumbing, never data.
const META_TARGETS: [&str; 7] = ["TARGETS", "MULTIPLE", "TIMESTAMP", "SAVE_TARGETS", "DELETE", "INSERT_SELECTION", "INSERT_PROPERTY"];

/// The selection's user data: who serves a compositor-side selection.
#[derive(Clone, Debug)]
pub enum Selection {
    /// An X11 client owns the clipboard; the XWM reads it.
    X11,
    /// Ours ([`Ede::clipboard_set`]).
    Ours(Arc<Owned>),
}

/// A selection the compositor owns: its serial and its bytes.
pub struct Owned {
    pub serial: u64,
    pub items: Vec<ClipboardItem>,
    pub sensitive: bool,
    /// A paste's own: it ends with this connection (#EDE-69).
    transient: Option<u64>,
}

impl std::fmt::Debug for Owned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Owned(serial {}, {} types, sensitive {})", self.serial, self.items.len(), self.sensitive)
    }
}

impl Owned {
    fn item(&self, mime: &str) -> Option<&ClipboardItem> {
        self.items.iter().find(|item| item.mime == mime)
    }
}

/// Who holds the selection now.
#[derive(Clone, Debug, Default)]
pub enum Owner {
    #[default]
    Empty,
    /// A Wayland client's source, offering these types.
    Client(Vec<String>),
    /// An X11 client's, through the XWM.
    X11(Vec<String>),
    Ours(Arc<Owned>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Snapshot,
    Text,
    /// The compositor's own copy of a client's selection, nobody's call.
    Keep,
    /// #EDE-315: the shell's clipboard manager (`clipboard_history`): what
    /// a history keeps ([`history_types`]), never a secret's.
    History,
}

/// A client's selection, read as it was set: it takes the selection's
/// place when its client quits.
#[derive(Debug)]
struct Kept {
    serial: u64,
    items: Vec<ClipboardItem>,
}

#[derive(Debug, Default)]
pub struct Clipboard {
    /// Moves on every selection change.
    pub serial: u64,
    pub owner: Owner,
    /// A client read a type (not the hint) of our selection at `serial`.
    taken: bool,
    jobs: Vec<Job>,
    next_job: u64,
    /// The copy of the selection at `serial` ([`Want::Keep`]).
    kept: Option<Kept>,
    /// The source at `serial` went away while its copy was still read.
    gone: bool,
    /// The selection was made while a protected surface had the keyboard.
    protected: bool,
    /// #EDE-315: the serial last announced to the clipboard manager.
    announced: u64,
}

impl Clipboard {
    /// The selection changed hands.
    pub fn changed(&mut self, owner: Owner) -> u64 {
        self.serial += 1;
        self.taken = false;
        self.owner = owner;
        self.kept = None;
        self.gone = false;
        self.protected = false;
        self.serial
    }

    /// A client asked for `mime` of our selection `owned`.
    pub fn served(&mut self, owned: &Owned, mime: &str) {
        if owned.serial == self.serial && mime != CLIPBOARD_SECRET_HINT {
            self.taken = true;
        }
    }

    /// The reads that wait for their source (a call's, never a keep).
    pub fn pending(&self) -> usize {
        self.jobs.iter().filter(|job| job.want != Want::Keep).count()
    }

    /// The types of the kept copy of the current selection.
    pub fn kept(&self) -> Option<Vec<String>> {
        self.kept.as_ref().filter(|kept| kept.serial == self.serial).map(|kept| kept.items.iter().map(|item| item.mime.clone()).collect())
    }

    pub fn taken(&self, serial: u64) -> ClipboardTaken {
        ClipboardTaken { serial: self.serial, taken: serial == self.serial && self.taken }
    }
}

/// The types a snapshot reads (or the one text type a text read takes),
/// in the source's order.
pub fn wanted(offered: &[String], want: Want) -> Vec<String> {
    match want {
        Want::Text => CLIPBOARD_TEXT_MIMES.iter().find(|mime| offered.iter().any(|o| o == *mime)).map(|mime| vec![mime.to_string()]).unwrap_or_default(),
        Want::Snapshot => {
            let mut out: Vec<String> = Vec::new();
            for mime in offered {
                if !META_TARGETS.contains(&mime.as_str()) && !out.contains(mime) {
                    out.push(mime.clone());
                }
            }
            out
        }
        Want::Keep => keepable(offered),
        Want::History => history_types(offered),
    }
}

/// #EDE-315: what the clipboard manager's history reads of the types a
/// source offers: its text types, its first picture, a file list (the
/// standard one and GNOME's) and GTK's colour; nothing of a secret.
pub fn history_types(offered: &[String]) -> Vec<String> {
    if is_secret(offered.iter().map(String::as_str)) {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    let mut picture = false;
    for mime in offered {
        if META_TARGETS.contains(&mime.as_str()) || out.contains(mime) {
            continue;
        }
        let lower = mime.to_ascii_lowercase();
        if lower.starts_with("image/") {
            if !picture {
                picture = true;
                out.push(mime.clone());
            }
        } else if lower.starts_with("text/") || CLIPBOARD_TEXT_MIMES.contains(&mime.as_str()) || lower == "x-special/gnome-copied-files" || lower == "application/x-color" {
            out.push(mime.clone());
        }
    }
    out
}

/// What a copy keeps of the types a source offers: its text types and its
/// first picture type; nothing of a copy marked secret.
pub fn keepable(offered: &[String]) -> Vec<String> {
    if is_secret(offered.iter().map(String::as_str)) {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    let mut picture = false;
    for mime in offered {
        if META_TARGETS.contains(&mime.as_str()) || out.contains(mime) {
            continue;
        }
        if mime.starts_with("image/") {
            if !picture {
                picture = true;
                out.push(mime.clone());
            }
        } else if mime.starts_with("text/") || CLIPBOARD_TEXT_MIMES.contains(&mime.as_str()) {
            out.push(mime.clone());
        }
    }
    out
}

/// The items a `clipboard_set` asked for, checked: unique types, the hint
/// added when sensitive, the total in bounds.
pub fn owned_items(mut items: Vec<ClipboardItem>, sensitive: bool) -> Result<Vec<ClipboardItem>, Failure> {
    let mut seen: Vec<&str> = Vec::new();
    for item in &items {
        if item.mime.is_empty() || seen.contains(&item.mime.as_str()) {
            return Err(Failure::new(ErrorCode::Invalid, "every clipboard type needs a mime, once"));
        }
        seen.push(&item.mime);
    }
    if items.iter().map(|item| item.data.len()).sum::<usize>() > CLIPBOARD_TOTAL_MAX {
        return Err(Failure::new(ErrorCode::Invalid, "the clipboard holds 32 MiB at most"));
    }
    if sensitive && !items.is_empty() && !items.iter().any(|item| item.mime == CLIPBOARD_SECRET_HINT) {
        items.push(ClipboardItem { mime: CLIPBOARD_SECRET_HINT.into(), data: b"secret".to_vec() });
    }
    Ok(items)
}

/// The text of a read, `None` without a text type.
fn text_of(items: &[ClipboardItem]) -> Option<String> {
    CLIPBOARD_TEXT_MIMES.iter().find_map(|mime| items.iter().find(|item| item.mime == *mime)).map(|item| String::from_utf8_lossy(&item.data).into_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Client,
    X11,
}

#[derive(Debug)]
struct Job {
    id: u64,
    conn: u64,
    call_id: u64,
    want: Want,
    from: Source,
    serial: u64,
    mimes: VecDeque<String>,
    items: Vec<ClipboardItem>,
    /// The types this read left out (#EXP-1900): the reply names them.
    unread: Vec<String>,
    total: usize,
    /// What this read takes at most.
    cap: usize,
    deadline: Instant,
    /// Bumped per type: a stale pipe or timer callback sees another one.
    attempt: u64,
    reading: Option<Reading>,
}

#[derive(Debug)]
struct Reading {
    mime: String,
    buf: Vec<u8>,
    pipe: Option<RegistrationToken>,
    timer: Option<RegistrationToken>,
}

enum Step {
    More,
    Done,
    /// Too large, or past the total.
    Skip,
    /// The pipe failed mid-read: what came is not the type.
    Failed,
}

impl Ede {
    /// Owns the selection with `items` (empty = clears it): its serial.
    pub fn clipboard_set(&mut self, desk: DeskId, items: Vec<ClipboardItem>, sensitive: bool) -> Result<u64, Failure> {
        self.clipboard_set_for(desk, items, sensitive, None)
    }

    /// The connection `conn` closed: the paste it left in flight is not the
    /// person's clipboard (what they had was in the dead host's memory).
    pub(crate) fn clipboard_end_transient(&mut self, desk: DeskId, conn: u64) {
        let left = self.try_desk(desk).is_some_and(|d| matches!(&d.clipboard.owner, Owner::Ours(owned) if owned.transient == Some(conn)));
        if left {
            let _ = self.clipboard_set(desk, Vec::new(), false);
        }
    }

    /// A client's copy nobody but the person reads (#EDE-69): marked secret,
    /// or made in a protected window.
    pub(crate) fn clipboard_secret(&self, desk: DeskId) -> bool {
        let clipboard = &self.desk(desk).clipboard;
        match &clipboard.owner {
            Owner::Client(mimes) | Owner::X11(mimes) => clipboard.protected || is_secret(mimes.iter().map(String::as_str)),
            Owner::Empty | Owner::Ours(_) => false,
        }
    }

    /// #EDE-315: a selection the clipboard manager never reads: a client's
    /// copy marked secret or made in a protected window, or a sensitive one
    /// of ours.
    fn clipboard_history_secret(&self, desk: DeskId) -> bool {
        match &self.desk(desk).clipboard.owner {
            Owner::Ours(owned) => owned.sensitive || is_secret(owned.items.iter().map(|item| item.mime.as_str())),
            _ => self.clipboard_secret(desk),
        }
    }

    /// #EDE-315: each desk whose selection moved since the last turn is
    /// announced (`clipboard.changed`, its space and serial, no types) to
    /// the `system` subscribers: the shell's clipboard manager. Once per
    /// turn of the loop, after the frames.
    pub fn clipboard_announce(&mut self) {
        let desks: Vec<DeskId> = std::iter::once(DeskId::PERSON).chain(self.spaces.iter().map(|space| space.desk.id)).collect();
        for desk in desks {
            let Some(clipboard) = self.try_desk_mut(desk).map(|d| &mut d.clipboard) else { continue };
            if clipboard.announced == clipboard.serial {
                continue;
            }
            clipboard.announced = clipboard.serial;
            let serial = clipboard.serial;
            let space = if desk == DeskId::PERSON { None } else { self.spaces.iter().find(|s| s.desk.id == desk).map(|s| s.id.clone()) };
            let data = serde_json::to_value(ede_protocol::ClipboardChanged { space, serial }).unwrap();
            self.emit_system(ede_protocol::events::CLIPBOARD_CHANGED, data);
        }
    }

    /// [`Ede::clipboard_set`]; `transient` = the connection it ends with.
    pub(crate) fn clipboard_set_for(&mut self, desk: DeskId, items: Vec<ClipboardItem>, sensitive: bool, transient: Option<u64>) -> Result<u64, Failure> {
        let items = owned_items(items, sensitive)?;
        if items.is_empty() {
            let serial = self.desk_mut(desk).clipboard.changed(Owner::Empty);
            clear_data_device_selection(&self.display_handle, &self.desk(desk).seat);
            self.xwm_selection(desk, None);
            return Ok(serial);
        }
        let mimes: Vec<String> = items.iter().map(|item| item.mime.clone()).collect();
        let owned = Arc::new(Owned { serial: self.desk(desk).clipboard.serial + 1, items, sensitive, transient });
        let serial = self.desk_mut(desk).clipboard.changed(Owner::Ours(owned.clone()));
        set_data_device_selection(&self.display_handle, &self.desk(desk).seat, mimes.clone(), Selection::Ours(owned));
        self.xwm_selection(desk, Some(mimes));
        Ok(serial)
    }

    pub fn clipboard_taken(&self, desk: DeskId, serial: u64) -> ClipboardTaken {
        self.desk(desk).clipboard.taken(serial)
    }

    /// `desk`'s Xwayland is new (it started, or started again): its
    /// CLIPBOARD takes what the desk holds, a Wayland client's or ours (an
    /// X11 copy went with the server before it).
    #[cfg(feature = "xwayland")]
    pub(crate) fn xwm_selection_now(&mut self, desk: DeskId) {
        let mimes = match self.try_desk(desk).map(|d| &d.clipboard.owner) {
            Some(Owner::Client(mimes)) => mimes.clone(),
            Some(Owner::Ours(owned)) => owned.items.iter().map(|item| item.mime.clone()).collect(),
            _ => return,
        };
        self.xwm_selection(desk, Some(mimes));
    }

    /// The CLIPBOARD of `desk`'s Xwayland follows the desk's (`None` = it
    /// was cleared).
    pub(crate) fn xwm_selection(&mut self, desk: DeskId, mimes: Option<Vec<String>>) {
        self.xwm_selection_of(desk, smithay::wayland::selection::SelectionTarget::Clipboard, mimes);
    }

    /// The `target` selection (CLIPBOARD or PRIMARY, #EDE-365) of `desk`'s
    /// Xwayland follows the desk's Wayland one (`None` = it was cleared).
    #[allow(unused_variables)]
    pub(crate) fn xwm_selection_of(&mut self, desk: DeskId, target: smithay::wayland::selection::SelectionTarget, mimes: Option<Vec<String>>) {
        #[cfg(feature = "xwayland")]
        if let Some(xwm) = self.desk_xwm(desk) {
            if let Err(e) = xwm.new_selection(target, mimes) {
                tracing::warn!("clipboard to X11: {e:?}");
            }
            // smithay's `new_selection` leaves the SetSelectionOwner in the
            // connection's buffer until the next X event: an X client
            // pasting right away would find no owner. An empty restack is
            // the public call that flushes.
            let _ = xwm.update_stacking_order_upwards(std::iter::empty::<&smithay::xwayland::X11Surface>());
        }
    }

    /// A client (Wayland or X11) of `desk` reads `mime` of our selection
    /// there into `fd`.
    pub(crate) fn serve_owned(&mut self, desk: DeskId, owned: &Arc<Owned>, mime: &str, fd: OwnedFd) {
        let Some(index) = owned.items.iter().position(|item| item.mime == mime) else { return };
        let Some(clipboard) = self.try_desk_mut(desk).map(|desk| &mut desk.clipboard) else { return };
        clipboard.served(owned, mime);
        let _ = fcntl_setfl(&fd, OFlags::WRONLY | OFlags::NONBLOCK);
        let file = std::fs::File::from(fd);
        let owned = owned.clone();
        let mut at = 0usize;
        if !write_some(&file, &owned.items[index].data, &mut at) {
            return;
        }
        let done = Rc::new(Cell::new(false));
        let flag = done.clone();
        let token = self.loop_handle.insert_source(Generic::new(file, Interest::WRITE, Mode::Level), move |_, file, _| {
            let file: &std::fs::File = file;
            if write_some(file, &owned.items[index].data, &mut at) {
                Ok(PostAction::Continue)
            } else {
                flag.set(true);
                Ok(PostAction::Remove)
            }
        });
        let Ok(token) = token else { return };
        let _ = self.loop_handle.insert_source(Timer::from_duration(Duration::from_millis(WRITE_MS)), move |_, _, state| {
            if !done.get() {
                state.loop_handle.remove(token);
            }
            TimeoutAction::Drop
        });
    }

    /// `clipboard_snapshot` / `clipboard_text`: the reply now (`Some`),
    /// or later once the source's pipes are read (`None`).
    pub fn clipboard_read(&mut self, desk: DeskId, conn: u64, call_id: u64, want: Want) -> Option<serde_json::Value> {
        let serial = self.desk(desk).clipboard.serial;
        // #EDE-315: the manager's read of a secret is answered from the
        // type list: no pipe, no request to the source, not one byte.
        if want == Want::History && self.clipboard_history_secret(desk) {
            return Some(reply(want, serial, Vec::new(), vec![CLIPBOARD_SECRET_HINT.to_string()]));
        }
        let (from, offered) = match self.desk(desk).clipboard.owner.clone() {
            Owner::Empty => return Some(reply(want, serial, Vec::new(), Vec::new())),
            Owner::Ours(owned) => {
                let items = wanted(&owned.items.iter().map(|item| item.mime.clone()).collect::<Vec<_>>(), want)
                    .iter()
                    .filter_map(|mime| owned.item(mime).cloned())
                    .collect();
                return Some(reply(want, serial, items, Vec::new()));
            }
            Owner::Client(mimes) => (Source::Client, mimes),
            Owner::X11(mimes) => (Source::X11, mimes),
        };
        if !self.start_job(desk, conn, call_id, want, from, &offered) {
            return Some(reply(want, serial, Vec::new(), Vec::new()));
        }
        None
    }

    /// A client of `desk` (or its Xwayland's) just copied: the compositor
    /// keeps a copy unless it is secret or a protected surface made it.
    /// Read once the loop is idle: smithay names the new source to the
    /// handler before the seat holds it.
    pub(crate) fn clipboard_keep(&mut self, desk: DeskId) {
        if self.keyboard_focus_protected(desk) {
            if let Some(desk) = self.try_desk_mut(desk) {
                desk.clipboard.protected = true;
            }
            return;
        }
        let Some(serial) = self.try_desk(desk).map(|desk| desk.clipboard.serial) else { return };
        self.loop_handle.insert_idle(move |state| state.clipboard_keep_now(desk, serial));
    }

    fn clipboard_keep_now(&mut self, desk: DeskId, serial: u64) {
        let Some(clipboard) = self.try_desk(desk).map(|desk| &desk.clipboard).filter(|clipboard| clipboard.serial == serial) else { return };
        let (from, offered) = match &clipboard.owner {
            Owner::Client(mimes) => (Source::Client, mimes.clone()),
            Owner::X11(mimes) => (Source::X11, mimes.clone()),
            _ => return,
        };
        self.start_job(desk, 0, 0, Want::Keep, from, &offered);
    }

    /// Reads `want` of what `from` offers; `false` = nothing to read.
    fn start_job(&mut self, desk: DeskId, conn: u64, call_id: u64, want: Want, from: Source, offered: &[String]) -> bool {
        let mimes: VecDeque<String> = wanted(offered, want).into();
        if mimes.is_empty() {
            return false;
        }
        let serial = self.desk(desk).clipboard.serial;
        self.desk_mut(desk).clipboard.next_job += 1;
        let id = self.desk(desk).clipboard.next_job;
        self.desk_mut(desk).clipboard.jobs.push(Job {
            id,
            conn,
            call_id,
            want,
            from,
            serial,
            mimes,
            items: Vec::new(),
            unread: Vec::new(),
            total: 0,
            cap: if matches!(want, Want::Keep | Want::History) { KEEP_TOTAL } else { CLIPBOARD_TOTAL_MAX },
            deadline: Instant::now() + Duration::from_millis(SNAPSHOT_MS),
            attempt: 0,
            reading: None,
        });
        self.read_next(desk, id);
        true
    }

    /// Whether `desk`'s selection is still a Wayland client's source
    /// (smithay drops it, unannounced, when its client quits).
    fn client_source_alive(&self, desk: DeskId) -> bool {
        let Some(desk) = self.try_desk(desk) else { return false };
        let Ok((_read, write)) = pipe_with(PipeFlags::CLOEXEC) else { return true };
        !matches!(
            request_data_device_client_selection(&desk.seat, PROBE_MIME.to_string(), write),
            Err(smithay::wayland::selection::data_device::SelectionRequestError::NoSelection)
        )
    }

    /// After the loop served the clients: a Wayland client that quit
    /// holding its desk's selection leaves its kept copy behind.
    pub(crate) fn clipboard_clients_gone(&mut self) {
        let desks: Vec<DeskId> = std::iter::once(DeskId::PERSON).chain(self.spaces.iter().map(|space| space.desk.id)).collect();
        for desk in desks {
            let client = self.try_desk(desk).is_some_and(|d| matches!(d.clipboard.owner, Owner::Client(_)));
            if client && !self.client_source_alive(desk) {
                self.clipboard_source_gone(desk);
            }
        }
    }

    /// The client (Wayland or X11) holding `desk`'s selection went away:
    /// its kept copy becomes our selection, else the clipboard is empty.
    /// A copy still being read takes over once it is read.
    pub(crate) fn clipboard_source_gone(&mut self, desk: DeskId) {
        let Some(clipboard) = self.try_desk_mut(desk).map(|desk| &mut desk.clipboard) else { return };
        if !matches!(clipboard.owner, Owner::Client(_) | Owner::X11(_)) {
            return;
        }
        let serial = clipboard.serial;
        if clipboard.jobs.iter().any(|job| job.want == Want::Keep && job.serial == serial) {
            clipboard.gone = true;
            return;
        }
        match clipboard.kept.take().filter(|kept| kept.serial == serial) {
            Some(kept) => {
                if let Err(e) = self.clipboard_set(desk, kept.items, false) {
                    tracing::warn!("keep the clipboard: {}", e.message);
                }
            }
            None => {
                clipboard.changed(Owner::Empty);
                clear_data_device_selection(&self.display_handle, &self.desk(desk).seat);
                self.xwm_selection(desk, None);
            }
        }
    }

    /// The job `id` of `desk`'s clipboard; `None` when it is done or its
    /// desk is gone (a space that closed).
    fn job(&mut self, desk: DeskId, id: u64) -> Option<&mut Job> {
        self.try_desk_mut(desk)?.clipboard.jobs.iter_mut().find(|j| j.id == id)
    }

    /// #EDE-126: the space this clipboard was on closed: what still read
    /// from its clients ends, each call answered `unavailable`.
    pub(crate) fn clipboard_closed(&mut self, clipboard: Clipboard) {
        for job in clipboard.jobs {
            for token in job.reading.into_iter().flat_map(|reading| [reading.pipe, reading.timer]).flatten() {
                self.loop_handle.remove(token);
            }
            if job.want != Want::Keep {
                self.ipc_reply_later(job.conn, job.call_id, Err(Failure::new(ErrorCode::Unavailable, "the space closed")));
            }
        }
    }

    /// Starts the job's next type, or finishes it.
    fn read_next(&mut self, desk: DeskId, id: u64) {
        loop {
            let Some(job) = self.job(desk, id) else { return };
            job.reading = None;
            job.attempt += 1;
            let attempt = job.attempt;
            let from = job.from;
            let next = if Instant::now() < job.deadline && job.total < job.cap { job.mimes.pop_front() } else { None };
            let Some(mime) = next else { return self.finish_job(desk, id) };
            let Ok((read, write)) = pipe_with(PipeFlags::CLOEXEC) else {
                job.unread.push(mime);
                return self.finish_job(desk, id);
            };
            let _ = fcntl_setfl(&read, OFlags::NONBLOCK);
            if !self.ask_source(desk, from, &mime, write) {
                // A selection that is gone has nothing left to lose.
                if !self.try_desk(desk).is_some_and(|desk| !matches!(desk.clipboard.owner, Owner::Client(_) | Owner::X11(_))) {
                    self.leave_unread(desk, id, mime);
                }
                continue;
            }
            let file = std::fs::File::from(read);
            let pipe = self.loop_handle.insert_source(Generic::new(file, Interest::READ, Mode::Level), move |_, file, state| {
                let file: &std::fs::File = file;
                Ok(state.read_some(desk, id, attempt, file))
            });
            let Ok(pipe) = pipe else {
                self.leave_unread(desk, id, mime);
                continue;
            };
            let timer = self.loop_handle.insert_source(Timer::from_duration(Duration::from_millis(CLIPBOARD_READ_MS)), move |_, _, state| {
                state.read_timed_out(desk, id, attempt);
                TimeoutAction::Drop
            });
            let Some(job) = self.job(desk, id) else { return };
            job.reading = Some(Reading { mime, buf: Vec::new(), pipe: Some(pipe), timer: timer.ok() });
            return;
        }
    }

    /// Hands `fd` to whoever owns `desk`'s selection; `false` = it cannot serve.
    fn ask_source(&mut self, desk: DeskId, from: Source, mime: &str, fd: OwnedFd) -> bool {
        let Some(clipboard) = self.try_desk_mut(desk) else { return false };
        match from {
            Source::Client => match request_data_device_client_selection(&clipboard.seat, mime.to_string(), fd) {
                Ok(()) => true,
                Err(smithay::wayland::selection::data_device::SelectionRequestError::NoSelection) => {
                    // The source died without a new selection.
                    self.clipboard_source_gone(desk);
                    false
                }
                Err(_) => false,
            },
            // The desk's own Xwayland: a space's X11 owner is read through
            // the space's window manager, never the person's.
            #[cfg(feature = "xwayland")]
            Source::X11 => self.desk_xwm(desk).is_some_and(|xwm| xwm.send_selection(smithay::wayland::selection::SelectionTarget::Clipboard, mime.to_string(), fd).is_ok()),
            #[cfg(not(feature = "xwayland"))]
            Source::X11 => false,
        }
    }

    fn read_some(&mut self, desk: DeskId, id: u64, attempt: u64, mut file: &std::fs::File) -> PostAction {
        let step = {
            let Some(job) = self.job(desk, id).filter(|j| j.attempt == attempt) else { return PostAction::Remove };
            let Some(reading) = job.reading.as_mut() else { return PostAction::Remove };
            let mut chunk = [0u8; 65536];
            loop {
                match file.read(&mut chunk) {
                    Ok(0) => break Step::Done,
                    Ok(n) => {
                        reading.buf.extend_from_slice(&chunk[..n]);
                        if reading.buf.len() > CLIPBOARD_ITEM_MAX || job.total + reading.buf.len() > job.cap {
                            break Step::Skip;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break Step::More,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break Step::Failed,
                }
            }
        };
        match step {
            Step::More => PostAction::Continue,
            Step::Done | Step::Skip | Step::Failed => {
                let Some(job) = self.job(desk, id) else { return PostAction::Remove };
                let reading = job.reading.take().expect("reading");
                if let Some(timer) = reading.timer {
                    self.loop_handle.remove(timer);
                }
                let Some(job) = self.job(desk, id) else { return PostAction::Remove };
                if matches!(step, Step::Done) {
                    job.total += reading.buf.len();
                    job.items.push(ClipboardItem { mime: reading.mime, data: reading.buf });
                } else {
                    let past_total = matches!(step, Step::Skip) && reading.buf.len() <= CLIPBOARD_ITEM_MAX;
                    job.unread.push(reading.mime);
                    if past_total {
                        // Nothing more fits.
                        job.unread.extend(job.mimes.drain(..));
                    }
                }
                self.read_next(desk, id);
                PostAction::Remove
            }
        }
    }

    fn read_timed_out(&mut self, desk: DeskId, id: u64, attempt: u64) {
        let Some(job) = self.job(desk, id).filter(|j| j.attempt == attempt) else { return };
        let Some(reading) = job.reading.take() else { return };
        job.unread.push(reading.mime);
        if let Some(pipe) = reading.pipe {
            self.loop_handle.remove(pipe);
        }
        self.read_next(desk, id);
    }

    fn leave_unread(&mut self, desk: DeskId, id: u64, mime: String) {
        if let Some(job) = self.job(desk, id) {
            job.unread.push(mime);
        }
    }

    fn finish_job(&mut self, desk: DeskId, id: u64) {
        let Some(jobs) = self.try_desk_mut(desk).map(|desk| &mut desk.clipboard.jobs) else { return };
        let Some(index) = jobs.iter().position(|j| j.id == id) else { return };
        let mut job = jobs.remove(index);
        // The deadline or the total ended the read: the rest was never asked.
        job.unread.extend(job.mimes.drain(..));
        if job.want == Want::Keep {
            return self.kept(desk, job.serial, job.items);
        }
        let value = reply(job.want, job.serial, job.items, job.unread);
        self.ipc_reply_later(job.conn, job.call_id, Ok(value));
    }
}

impl Ede {
    /// A keep read of `desk`'s selection at `serial` is done.
    fn kept(&mut self, desk: DeskId, serial: u64, mut items: Vec<ClipboardItem>) {
        // A source that quit mid-write left nothing worth pasting.
        items.retain(|item| !item.data.is_empty());
        let Some(clipboard) = self.try_desk_mut(desk).map(|desk| &mut desk.clipboard) else { return };
        if clipboard.serial != serial {
            return;
        }
        if !items.is_empty() {
            clipboard.kept = Some(Kept { serial, items });
        }
        if std::mem::take(&mut clipboard.gone) {
            self.clipboard_source_gone(desk);
        }
    }
}

fn reply(want: Want, serial: u64, items: Vec<ClipboardItem>, unread: Vec<String>) -> serde_json::Value {
    match want {
        Want::Snapshot | Want::History => serde_json::to_value(ClipboardSnapshot { serial, items, unread: Some(unread) }).unwrap(),
        Want::Text | Want::Keep => serde_json::to_value(ClipboardText { serial, text: text_of(&items) }).unwrap(),
    }
}

/// Writes what the pipe takes; `true` = more to write later.
fn write_some(mut file: &std::fs::File, data: &[u8], at: &mut usize) -> bool {
    while *at < data.len() {
        match file.write(&data[*at..]) {
            Ok(0) => return false,
            Ok(n) => *at += n,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return true,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(mime: &str, data: &[u8]) -> ClipboardItem {
        ClipboardItem { mime: mime.into(), data: data.to_vec() }
    }

    #[test]
    fn the_serial_moves_and_taken_counts_only_the_current_selection() {
        let mut clipboard = Clipboard::default();
        let owned = Owned { serial: 1, items: vec![item("text/plain", b"a")], sensitive: false, transient: None };
        assert_eq!(clipboard.changed(Owner::Empty), 1);
        assert!(!clipboard.taken(1).taken);
        clipboard.served(&owned, CLIPBOARD_SECRET_HINT);
        assert!(!clipboard.taken(1).taken, "the hint is not the text");
        clipboard.served(&owned, "text/plain");
        assert_eq!(clipboard.taken(1), ClipboardTaken { serial: 1, taken: true });
        assert_eq!(clipboard.taken(0), ClipboardTaken { serial: 1, taken: false });
        clipboard.changed(Owner::Client(vec!["text/plain".into()]));
        assert_eq!(clipboard.taken(1), ClipboardTaken { serial: 2, taken: false });
        // A read of an older selection of ours does not count.
        clipboard.served(&owned, "text/plain");
        assert!(!clipboard.taken(2).taken);
    }

    #[test]
    fn a_snapshot_skips_x11_plumbing_and_text_takes_the_best_type() {
        let offered: Vec<String> = ["TARGETS", "UTF8_STRING", "text/plain", "TIMESTAMP", "text/html", "text/plain"].iter().map(|s| s.to_string()).collect();
        assert_eq!(wanted(&offered, Want::Snapshot), ["UTF8_STRING", "text/plain", "text/html"]);
        assert_eq!(wanted(&offered, Want::Text), ["text/plain"]);
        assert_eq!(wanted(&["image/png".to_string()], Want::Text), Vec::<String>::new());
        assert_eq!(text_of(&[item("STRING", b"x"), item("text/plain;charset=utf-8", "ü".as_bytes())]).as_deref(), Some("ü"));
    }

    #[test]
    fn a_keep_takes_text_and_one_picture_and_nothing_secret() {
        let offered: Vec<String> = ["TARGETS", "text/plain", "UTF8_STRING", "chromium/x-web-custom-data", "image/png", "image/bmp", "text/html"].iter().map(|s| s.to_string()).collect();
        assert_eq!(wanted(&offered, Want::Keep), ["text/plain", "UTF8_STRING", "image/png", "text/html"]);
        let secret: Vec<String> = ["text/plain", CLIPBOARD_SECRET_HINT].iter().map(|s| s.to_string()).collect();
        assert!(keepable(&secret).is_empty());
    }

    #[test]
    fn a_history_read_takes_what_a_history_shows_and_nothing_secret() {
        let offered: Vec<String> = ["TARGETS", "text/plain", "x-special/gnome-copied-files", "text/uri-list", "application/x-color", "chromium/x-web-custom-data", "image/png", "image/bmp"].iter().map(|s| s.to_string()).collect();
        assert_eq!(wanted(&offered, Want::History), ["text/plain", "x-special/gnome-copied-files", "text/uri-list", "application/x-color", "image/png"]);
        for hint in ["x-kde-passwordManagerHint", "org.nspasteboard.ConcealedType", "application/org.nspasteboard.TransientType"] {
            let secret: Vec<String> = ["text/plain", hint].iter().map(|s| s.to_string()).collect();
            assert!(wanted(&secret, Want::History).is_empty(), "{hint}");
            assert!(keepable(&secret).is_empty(), "{hint}");
        }
    }

    #[test]
    fn a_sensitive_set_carries_the_hint_and_bad_sets_are_refused() {
        let items = owned_items(vec![item("text/plain", b"pw")], true).unwrap();
        assert_eq!(items[1].mime, CLIPBOARD_SECRET_HINT);
        assert_eq!(items[1].data, b"secret");
        assert_eq!(owned_items(vec![item("text/plain", b"pw")], false).unwrap().len(), 1);
        assert!(owned_items(vec![], true).unwrap().is_empty(), "clearing adds no hint");
        assert!(owned_items(vec![item("a", b""), item("a", b"")], false).is_err());
        assert!(owned_items(vec![item("", b"")], false).is_err());
    }
}
