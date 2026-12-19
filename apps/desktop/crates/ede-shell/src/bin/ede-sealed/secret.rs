//! #EDE-316: `exponential-sealed secret`, the secret manager's sealed
//! prompts (`apps/ede/sealed/secret.json`, `secret-password.json`).
//!
//! Shown only when the compositor started this process for the
//! `exponential-secrets` service: the request comes over the socket the
//! compositor hands to `take_secret_request` on the channel it started
//! this process with (fd 3). Without that channel, or with one the
//! compositor did not make for a secret prompt, nothing shows and the
//! process exits 3. The request and the answer never pass argv, the
//! environment, stdout or a file.
//!
//! **What it shows is the policy's prompt and nothing else** (review S4):
//! the frame, its checks, its digest and the answer are
//! `ede_secrets::sealed`'s. The sentences are composed here from the
//! prompt's enums; every name is the policy's own escaped text, refused
//! (exit 4, nothing shown) when it fails the display rule or its cap,
//! never cut or stripped (S2), and stands in a paragraph of its own,
//! isolated left to right ([`iso`]): right-to-left letters reorder nothing
//! around them. A fill names the field from the prompt and the space and
//! window as the COMPOSITOR knows them (`secret_fill_target`, S5).
//!
//! What no other process of the person reaches here:
//!
//! - its memory, descriptors and `/proc` files: `PR_SET_DUMPABLE 0` is the
//!   first thing `main` does in this mode; the installed binary is mode
//!   0711, so the kernel never makes it dumpable at exec (S9); no crash
//!   monitor, no Sentry (S8); a log filter fixed in code (S1);
//! - its widgets: a screen reader reads them (#EDE-322: who asks, the
//!   operation, the item's name, the destination; the password field as a
//!   "password text" with no text, never a value), but nothing on the
//!   accessibility bus acts on them (`gpui_linux::refuse_accessibility_actions`,
//!   every mode);
//! - a press it did not mean (S6) or nobody's hands made (#EDE-322): no
//!   allowing press counts before the prompt is [`armed`] ([`ARMED_AFTER`]
//!   after it showed). Then it counts as the person's
//!   ([`answered_by_person`]) after their click into the card (the
//!   pointer moved inside it once armed, the click within
//!   [`CLICK_COUNTS`]), or, on the approval (as on consent and the share
//!   chooser), after their Enter on a focus they moved with their own Tab:
//!   an app-wide keystroke interceptor ([`guard_keys`], ahead of every
//!   binding) lets Tab, Shift+Tab and Enter through only then, nothing is
//!   focused when it appears, Space never; Escape declines or cancels. The
//!   compositor refuses driven input on it and drops virtual devices'
//!   events while it is up, so both come from the person's hardware.
//!
//! A provider action confirmed per call (#EXP-2791) also allows nothing
//! before its whole body was shown ([`Gate`]): it fits the card, or the
//! person scrolled it to its end. Nothing else scrolls it: no command
//! here, no field of the request, no agent's pointer (the compositor
//! refuses those).
//!
//! One request per prompt: the asker starts one for each (its `position`
//! says "1 of 3"); once shown, nothing the asker sends changes it (more
//! bytes on the socket end the prompt unanswered).
//!
//! Exit codes: 0 allowed (the password prompt: answered, or the asker went
//! away), 1 declined, cancelled or unanswered (the asker went away), 3 not
//! started by the compositor, 4 a request it must not show.

use std::{
    cell::{Cell, RefCell},
    os::unix::net::UnixStream,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

use ede_protocol::secret::{FillTarget, PromptKind};
use ede_secrets::{
    grants::Holder,
    policy::{shown_text, Change, Destination, DestinationKind, Operation, Readable, Scope, Setting, ShownItem},
    sealed::{self, AnswerChoice, PasswordFrame, Position, PromptAnswer, ShownConsumer, ShownPrompt, ShownSubject},
};
use eui_gpui::view::SurfaceView;
use gpui::{App, Entity};
use serde_json::{json, Value};

use super::{control, keys, open, run_on, Act, Open, SECRET, SECRET_PASSWORD};

thread_local! {
    static SHOWN: Cell<Option<Instant>> = const { Cell::new(None) };
    static ASKED: Cell<bool> = const { Cell::new(false) };
    static CLICKED: Cell<Option<Instant>> = const { Cell::new(None) };
    static FIRST_AT: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
    static MOVED: Cell<bool> = const { Cell::new(false) };
    /// #EDE-322: the person's Enter on the focus they moved, once armed.
    static KEYED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// #EDE-322 (review K2): the keyboard path's state ([`super::keys`]).
    static GATE: RefCell<keys::Gate> = RefCell::new(keys::Gate::default());
    /// The prompt's surface, for the keyboard path's focus moves.
    static VIEW: RefCell<Option<Entity<SurfaceView>>> = const { RefCell::new(None) };
    static PUSHED: Cell<bool> = const { Cell::new(false) };
}

/// #EDE-322: the prompt's surface (the keyboard path moves its focus).
pub fn set_view(view: Entity<SurfaceView>) {
    VIEW.with(|v| *v.borrow_mut() = Some(view));
}

/// #EDE-322 (review K2): a key went up: the keyboard's quiet second
/// restarts.
pub fn note_key_up(key: &str) {
    GATE.with(|g| g.borrow_mut().up(key, Instant::now()));
}

/// #EDE-322 (review K2): a modifier changed (`held`: one is down now).
pub fn note_modifiers(held: bool) {
    GATE.with(|g| g.borrow_mut().modifiers(held, Instant::now()));
}

/// How long a paste waits for the clipboard's owner.
pub const CLIPBOARD_READ: Duration = Duration::from_millis(300);

/// An allowing press counts only this soon after the person's click.
pub const CLICK_COUNTS: Duration = Duration::from_millis(1500);

/// Review S6: no allowing press counts this soon after the prompt showed
/// (an agent picks the moment a request appears, under a click the person
/// was about to make).
pub const ARMED_AFTER: Duration = Duration::from_millis(700);

/// The prompt's surface is being drawn: the clock starts at the frame
/// after its first, once that one is on the screen (the compositor's
/// frame callback), not when it is laid out.
pub fn note_drawn(window: &mut gpui::Window) {
    if !ASKED.with(|a| a.replace(true)) {
        window.on_next_frame(|_, _| {
            let now = Instant::now();
            SHOWN.with(|s| s.set(Some(now)));
            GATE.with(|g| g.borrow_mut().shown(now));
        });
    }
}

/// A mouse button went down in a sealed surface (the person's: the
/// compositor refuses agents' pointers on it).
pub fn note_click() {
    CLICKED.with(|c| c.set(Some(Instant::now())));
}

/// The pointer is at `at`, `inside` the card or not. The first position
/// is where it already was when the prompt came up (an enter, no move).
/// Only a move once the prompt is armed counts (review W6): one made
/// before [`ARMED_AFTER`] is part of what the person was doing already.
pub fn note_move(at: (f32, f32), inside: bool) {
    let first = FIRST_AT.with(|f| {
        let first = f.get();
        if first.is_none() {
            f.set(Some(at));
        }
        first
    });
    let ready = SHOWN.with(Cell::get).is_some_and(|shown| shown.elapsed() >= ARMED_AFTER);
    if first.is_some_and(|first| first != at) && inside && ready {
        MOVED.with(|m| m.set(true));
    }
}

/// #EDE-322: is this prompt armed, for `hand`? The pointer: [`ARMED_AFTER`]
/// has passed since it showed. The keyboard: it was quiet for
/// [`keys::QUIET`] once the prompt showed ([`keys::Gate::armed`]). Both
/// only once the person's Ctrl+Alt+Delete armed it (#EDE-322, PR C:
/// [`super::arm`]).
pub fn armed_for(hand: Hand) -> bool {
    let shown = SHOWN.with(Cell::get).is_some_and(|shown| shown.elapsed() >= ARMED_AFTER) && super::arm::armed();
    match hand {
        Hand::Pointer => shown,
        Hand::Keyboard => shown && GATE.with(|g| g.borrow_mut().armed(Instant::now())),
    }
}

/// What answers a prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    Pointer,
    Keyboard,
}

/// The pointer's arming ([`armed_for`]).
pub fn armed() -> bool {
    armed_for(Hand::Pointer)
}

/// Whether a click now is the person's: armed, moved, clicked after it.
pub fn clicked_by_person() -> bool {
    let shown = SHOWN.with(Cell::get);
    let ready = armed();
    let moved = MOVED.with(Cell::get);
    let clicked = shown.is_some_and(|shown| CLICKED.with(Cell::get).is_some_and(|at| at.elapsed() < CLICK_COUNTS && at >= shown + ARMED_AFTER));
    if !(ready && moved && clicked) {
        tracing::warn!(shown = shown.is_some(), ready, moved, clicked, "the prompt is not armed for an allowing click");
    }
    ready && moved && clicked
}

/// #EDE-322: whether an allowing press now is the person's: their click
/// ([`clicked_by_person`]) or their Enter on a focus they moved with their
/// own Tab, both once armed ([`guard_keys`]).
pub fn answered_by_person() -> bool {
    keyed_by_person() || clicked_by_person()
}

/// The person's own Enter on an allowing button, a moment ago.
fn keyed_by_person() -> bool {
    KEYED.with(Cell::get).is_some_and(|at| at.elapsed() < CLICK_COUNTS)
}

/// The card was laid out again at a new size: its buttons moved. Every
/// approval prompt starts its arming over (#359's review): the 700 ms
/// count from the first frame drawn with the new layout ([`note_drawn`]
/// asks for it again; until then no allowing press counts), a fresh move
/// of the person's hand inside the card (the first pointer event after
/// this is only the new starting point) and a click after both.
/// #EDE-322 (read 3): the keyboard path too: its gate starts over (a quiet
/// keyboard after the new first frame, then the person's own Tabs) and
/// the focus goes, so an Enter on the button Tab had reached before the
/// resize answers nothing.
fn rearm(open: &Open, cx: &mut App) {
    rearm_state();
    if let Some(view) = VIEW.with(|v| v.borrow().clone()) {
        let _ = open.handle.update(cx, |_, window, cx| view.update(cx, |v, cx| v.clear_focus(window, cx)));
    }
}

/// [`rearm`]'s state: the pointer's and the keyboard's arming.
fn rearm_state() {
    SHOWN.with(|s| s.set(None));
    ASKED.with(|a| a.set(false));
    MOVED.with(|m| m.set(false));
    FIRST_AT.with(|f| f.set(None));
    CLICKED.with(|c| c.set(None));
    KEYED.with(|k| k.set(None));
    GATE.with(|g| *g.borrow_mut() = keys::Gate::default());
}

/// The person's wheel went down over a body that had nowhere left to go.
pub fn note_scroll_down() {
    PUSHED.with(|p| p.set(true));
}

/// A body lower than this shows no whole line: scrolling it shows nothing.
const ONE_LINE: f32 = 24.0;

/// The prompt's body (`body`) as it was last laid out, in logical px.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    window: (f32, f32),
    width: f32,
    viewport: f32,
    content: f32,
    offset: f32,
}

impl Look {
    fn fits(&self) -> bool {
        self.content <= self.viewport + 0.5
    }

    /// No room for one line of a body that does not fit: the person
    /// cannot see what is asked (#403's read).
    fn too_small(&self) -> bool {
        self.viewport < ONE_LINE && !self.fits()
    }

    fn at_end(&self) -> bool {
        self.viewport >= ONE_LINE && self.offset + self.viewport >= self.content - 1.0
    }

    /// The same text in the same room (or more of it: the cue went).
    fn same_room(&self, was: &Look) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() <= 0.5;
        near(self.window.0, was.window.0) && near(self.window.1, was.window.1) && near(self.width, was.width) && near(self.content, was.content) && self.viewport >= was.viewport - 0.5
    }
}

/// #EXP-2791 (#359's review): a provider action confirmed per call allows
/// nothing the person could not see. Its whole body has to have been
/// shown: it fits, or the PERSON scrolled it to its end (a layout that
/// puts the end there does not count). A body that no longer fits after
/// its output changed has to be scrolled again.
struct Gate {
    /// This prompt waits for its body to be shown.
    waits: bool,
    last: Option<Look>,
    /// Since when all of the body has been shown.
    shown: Option<Instant>,
    /// The prompt is laid out but its body is not wholly inside the window
    /// (an output too small for the card, #403's read).
    unseen: bool,
    /// #EDE-322 (413560c9's rule): too small, so the footer is drawn
    /// reduced: the too-small line and the buttons, no `footer_full`
    /// (the arm's lines, where it goes, what can be read, the warning).
    reduced: bool,
    /// The room `footer_full` takes (its gap included) at a window width,
    /// measured while it was drawn: too small is decided on the FULL
    /// layout, so the decision cannot flip once the footer is reduced.
    full_room: Option<(f32, f32)>,
    /// #EDE-322 (3f53d17b's re-measure): the FULL layout has no room for
    /// one line of the body in this window ([`full_body_room`]), worked
    /// out from this window's frames on every look, whatever was drawn
    /// before: a function of the window's size alone.
    small: bool,
}

impl Gate {
    fn new(prompt: &ShownPrompt) -> Self {
        Self { waits: whole_body_first(prompt), last: None, shown: None, unseen: false, reduced: false, full_room: None, small: false }
    }

    /// The body is now as `look` says (`None` = not laid out, or not all
    /// of it inside the window); `pushed` = [`note_scroll_down`] since the
    /// last look.
    fn look(&mut self, look: Option<Look>, pushed: bool, now: Instant) {
        let was = std::mem::replace(&mut self.last, look);
        let Some(look) = look else {
            self.shown = None;
            return;
        };
        let same = was.is_some_and(|was| look.same_room(&was));
        if !same {
            self.shown = None;
        }
        // In the same room only the person's input moves the offset:
        // nothing here scrolls, and the layout only clamps in another one.
        let scrolled = pushed || was.is_some_and(|was| (was.offset - look.offset).abs() > 0.01 && (was.viewport - look.viewport).abs() <= 0.5);
        if self.shown.is_none() && (look.fits() || (same && scrolled && look.at_end())) {
            self.shown = Some(now);
        }
    }

    /// The body was last laid out with no room for one line, or not
    /// wholly inside the window.
    fn too_small(&self) -> bool {
        self.unseen || self.small || self.last.is_some_and(|look| look.too_small())
    }

    /// An allowing press is held back: every prompt while its body has no
    /// room for one line, a waiting one until its whole body was shown.
    fn held(&self) -> bool {
        self.too_small() || (self.waits && self.shown.is_none())
    }

    /// The cue above the actions, once the body is known not to fit.
    /// On a body without room for one line there is nothing to scroll:
    /// the cue says so instead (#403's read), in the policy's words.
    fn cue(&self) -> &'static str {
        if self.too_small() {
            sealed::act_words::TOO_SMALL
        } else if self.last.is_some() && self.held() {
            sealed::act_words::UNARMED
        } else {
            ""
        }
    }

    /// The person's last click came after the whole body was shown.
    fn passes(&self, clicked: Option<Instant>) -> bool {
        !self.too_small() && (!self.waits || self.shown.is_some_and(|shown| clicked.is_some_and(|at| at >= shown)))
    }
}

/// Whether `prompt` allows nothing before its whole body was shown.
/// A per-call action; and a secret use asked again after outside text
/// (#403's review: why it is asked again must have been seen).
fn whole_body_first(prompt: &ShownPrompt) -> bool {
    matches!(&prompt.subject, ShownSubject::Act { act, .. } if act.per_call) || matches!(&prompt.subject, ShownSubject::Use { facts, .. } if !facts.is_empty())
}

/// Whether `choice` counts now, however it was made (the one check every
/// answer goes through): declining always, allowing only [`armed`] and
/// past the [`Gate`].
fn counts(choice: AnswerChoice, gate: &Gate) -> bool {
    // #EDE-322: the person's click or their own keys, after the body,
    // each hand on its own time: a refused Enter never stands in for a
    // click the pointer did not move for (the reader on 673cfe2c8aea).
    choice.declines()
        || (keyed_by_person() && gate.passes(KEYED.with(Cell::get)))
        || (clicked_by_person() && gate.passes(CLICKED.with(Cell::get)))
}

/// The body in the open prompt's window (`None`: not laid out yet, or a
/// part of it outside the window, as while it takes a new size): the
/// body, header and footer all three as drawn.
fn body_look(open: &Open, window: (f32, f32), cx: &App) -> Option<Look> {
    let v = open.view.read(cx);
    let frame = v.frame(v.index_of("body")?)?;
    let (offset, viewport, content) = v.scroll_extent("body")?;
    // The header (who asks, what) and the footer (where it goes, what the
    // agent can read, the actions) must be wholly shown too (#403's read):
    // the body giving up its room first is today's layout, not a rule.
    // #EDE-322: all three as drawn; a reduced footer is judged as drawn.
    let rect = |id: &str| v.index_of(id).and_then(|i| v.frame(i)).map(|f| (f.x, f.y, f.w, f.h));
    let parts = [Some((frame.x, frame.y, frame.w, frame.h)), rect("header"), rect("footer")];
    wholly_shown(window, &parts).then_some(Look { window, width: frame.w, viewport, content, offset })
}

/// Every part (x, y, w, h) laid out, at least a pixel each way, and wholly
/// inside `window`; a part not laid out or of no size counts as not shown.
fn wholly_shown(window: (f32, f32), parts: &[Option<(f32, f32, f32, f32)>]) -> bool {
    parts.iter().all(|p| p.is_some_and(|(x, y, w, h)| w >= 1.0 && h >= 1.0 && x >= -0.5 && y >= -0.5 && x + w <= window.0 + 0.5 && y + h <= window.1 + 0.5))
}

/// `secret`'s padding around the card, top and bottom (`$spacing.xl`):
/// the card is never taller than the window less twice this.
const WINDOW_PAD: f32 = 24.0;
/// The card's own padding (`$spacing.xl`) and border under its footer.
const CARD_BOTTOM: f32 = 25.0;
/// The scroll cue's room in the footer when it says [`sealed::act_words::UNARMED`]:
/// one muted line and the footer's gap (checked against the drawn cue).
const CUE_ROOM: f32 = 30.0;

/// #EDE-322 (3f53d17b's re-measure, 413560c9's rule): the body's room in
/// the FULL layout of this window, and the body's content, from this
/// window's frames whatever is drawn: what the card holds besides the
/// body as drawn (the footer's end counted even past the card), less the
/// cue drawn now, plus `footer_full`'s `room` when the footer is drawn
/// reduced, plus the scroll cue a waiting prompt shows in the full layout
/// when its body does not fit. A card content-sized or capped, reduced or
/// full: the same answer for the same window.
fn full_body_room(open: &Open, window: (f32, f32), room: f32, cue: bool, waits: bool, cx: &App) -> Option<(f32, f32)> {
    let v = open.view.read(cx);
    let frame = |id: &str| v.index_of(id).and_then(|i| v.frame(i));
    let (card, body, footer, actions) = (frame("card")?, frame("body")?, frame("footer")?, frame("actions")?);
    let (_, _, content) = v.scroll_extent("body")?;
    let cue_now = if cue { frame("unread").filter(|u| u.h > 0.5).map_or(0.0, |u| actions.y - u.y) } else { 0.0 };
    let besides = footer.y + footer.h + CARD_BOTTOM - card.y - body.h - cue_now + room;
    let free = window.1 - 2.0 * WINDOW_PAD - besides;
    let free = if waits && content > free + 0.5 { free - CUE_ROOM } else { free };
    Some((free.max(0.0), content))
}

/// The room `footer_full` takes in the drawn footer: from its top to the
/// top of what follows it (the cue line when `cue` shows, else the
/// actions). `None` while it is not drawn.
fn full_footer_room(open: &Open, cue: bool, cx: &App) -> Option<f32> {
    let v = open.view.read(cx);
    let frame = |id: &str| v.index_of(id).and_then(|i| v.frame(i)).filter(|f| f.h > 0.5);
    let full = frame("footer_full")?;
    let next = if cue { frame("unread")? } else { frame("actions")? };
    (next.y >= full.y + full.h - 0.5).then_some(next.y - full.y)
}

/// Follows the window to a new size (its output's), looks at the body and
/// draws what the gate says.
fn look_again(open: &Open, gate: &mut Gate, cx: &mut App) {
    let Ok(window) = open.handle.update(cx, |_, window, _| {
        let s = window.viewport_size();
        (f32::from(s.width), f32::from(s.height))
    }) else {
        return;
    };
    let v = open.view.read(cx);
    let laid_out = v.index_of("secret").and_then(|i| v.frame(i));
    if laid_out.is_some_and(|f| (f.w - window.0).abs() > 0.5 || (f.h - window.1).abs() > 0.5) && window.0 >= 1.0 && window.1 >= 1.0 {
        super::resize(open, SECRET, window, cx);
        rearm(open, cx);
    }
    let (held, cue) = (gate.held(), gate.cue());
    // #EDE-322 (413560c9's rule): too small is decided on the full layout,
    // the arm's two lines counted; drawn reduced, the body's extra room is
    // taken back. A new width has no measure yet: drawn full once for it.
    if !gate.reduced {
        if let Some(room) = full_footer_room(open, !cue.is_empty(), cx) {
            gate.full_room = Some((window.0, room));
        }
    }
    let room = match (gate.reduced, gate.full_room) {
        (false, _) => 0.0,
        (true, Some((width, room))) if (width - window.0).abs() <= 0.5 => room,
        (true, _) => {
            gate.reduced = false;
            super::set(open, "/small", json!(false), cx);
            return;
        }
    };
    gate.small = full_body_room(open, window, room, !cue.is_empty(), gate.waits, cx).is_some_and(|(free, content)| free < ONE_LINE && content > free + 0.5);
    let look = body_look(open, window, cx);
    let v = open.view.read(cx);
    gate.unseen = look.is_none() && v.index_of("body").and_then(|i| v.frame(i)).is_some();
    gate.look(look, PUSHED.with(|p| p.replace(false)), Instant::now());
    if gate.too_small() != gate.reduced {
        gate.reduced = gate.too_small();
        super::set(open, "/small", json!(gate.reduced), cx);
    }
    if gate.held() != held {
        super::set(open, "/held", json!(gate.held()), cx);
    }
    if gate.cue() != cue {
        super::set(open, "/unread", json!(gate.cue()), cx);
    }
}

/// Ends the prompt at once: `_exit` (no exit handlers or thread-local
/// destructors run under gpui's borrowed state; a plain `exit` from inside
/// it aborted on one). Nothing is reported anywhere.
pub fn leave(code: i32) -> ! {
    // Safety: ends this process; nothing after it runs.
    unsafe { libc::_exit(code) }
}

/// Review S1: the log, its filter fixed here and never from the
/// environment: this program's own lines from INFO, every dependency's
/// from WARN, to stderr (the helpers' journal stream). No trace or debug
/// of any dependency, ever: a text shaper's trace line held the password.
pub fn init_log() {
    // Review W6: a panic says where, never what: the default hook prints
    // the message, and a slicing panic in the toolkit quotes the text it
    // sliced (what the person typed).
    std::panic::set_hook(Box::new(|info| {
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        eprintln!("exponential-sealed secret: panicked at {at}");
    }));
    // Review W6: a paste waits this long for the clipboard's owner, not
    // the toolkit's 4 s (the read blocks the prompt).
    gpui_linux::set_clipboard_read_timeout(CLIPBOARD_READ);
    use tracing_subscriber::{filter::Targets, layer::SubscriberExt, util::SubscriberInitExt, Layer};
    let filter = Targets::new().with_default(tracing::Level::WARN).with_target("exponential_sealed", tracing::Level::INFO);
    let fmt = tracing_subscriber::fmt::layer().with_writer(std::io::stderr).with_ansi(false).with_filter(filter);
    let _ = tracing_subscriber::registry().with(fmt).try_init();
}

pub fn run() {
    if !control::held() {
        eprintln!("exponential-sealed secret: only the compositor starts it; nothing is shown");
        leave(3);
    }
    // Drawn on the Wayland connection the compositor made for it (fd 4),
    // never on one of its own: the surfaces of that one alone are sealed.
    if std::env::var_os("WAYLAND_SOCKET").is_none_or(|v| v.is_empty()) || std::env::var_os("WAYLAND_DISPLAY").is_none() {
        eprintln!("exponential-sealed secret: no Wayland connection from the compositor; nothing is shown");
        leave(3);
    }
    let taken = control::with(|c| c.take_secret_request(), || Err(ede_protocol::Error::Protocol("no channel".into())));
    let (kind, fd, controllable) = match taken {
        Ok(taken) => taken,
        Err(e) => {
            eprintln!("exponential-sealed secret: the compositor did not start it for a secret prompt ({e}); nothing is shown");
            leave(3);
        }
    };
    tracing::info!(?kind, "the compositor's secret prompt took its request");
    let stream = UnixStream::from(fd);
    // #EDE-322: read by a screen reader, acted on by nothing on the bus.
    let app = gpui_platform::application();
    match kind {
        PromptKind::Approve => approve(stream, app, ede_protocol::prompt::warning_line(&controllable)),
        PromptKind::Password => password(stream, app),
    }
}

/// The prompt's keys. Escape sends `escape()`. A press-kind prompt
/// (`press`: consent, the share chooser, the approval; #EDE-322, review
/// K2): [`keys::Gate`] decides every key: nothing until the keyboard was
/// quiet for a second, then the person's Tab and Shift+Tab move the focus
/// without wrapping (Shift+Tab from nothing onto the declining button),
/// a fresh plain Enter half a second after the Tab that reached an
/// allowing button presses it, Enter on the declining button declines;
/// Space and every other key reach nothing. A password prompt (`press` =
/// false): Space is typed; Enter and Tab reach nothing.
pub fn guard_keys(cx: &mut App, acts: mpsc::Sender<Act>, escape: fn() -> Act, press: bool) {
    guard_keys_with(cx, acts, escape, escape, press);
}

/// [`guard_keys`] with Escape and the person's Enter on the declining
/// button told apart (#EDE-327, piece B: the consent prompt, where Escape
/// dismisses and only the gated Don't allow is an answer): `escape` for
/// Escape, `decline` for that Enter. Every other prompt passes the same
/// act for both ([`guard_keys`]).
pub fn guard_keys_with(cx: &mut App, acts: mpsc::Sender<Act>, escape: fn() -> Act, decline: fn() -> Act, press: bool) {
    cx.intercept_keystrokes(move |event, window, cx| {
        let key = event.keystroke.key.as_str();
        if !press {
            match key {
                "escape" => {
                    let _ = acts.send(escape());
                    cx.stop_propagation();
                }
                "enter" | "tab" => cx.stop_propagation(),
                // #EDE-322 (PR C): no text before the person's Ctrl+Alt+Delete.
                _ if !super::arm::armed() => cx.stop_propagation(),
                _ => {}
            }
            return;
        }
        let m = &event.keystroke.modifiers;
        let mods = keys::Mods { shift: m.shift, other: m.control || m.alt || m.platform || m.function };
        let view = VIEW.with(|v| v.borrow().clone());
        let focused = view.as_ref().and_then(|v| v.read(cx).focused_id());
        let focus = keys::Focus::of(focused.as_deref());
        // The pointer's arming counts too: no key before it, nor before the
        // person's Ctrl+Alt+Delete (#EDE-322, PR C).
        let verdict = if (SHOWN.with(Cell::get).is_some() && super::arm::armed()) || key == "escape" { GATE.with(|g| g.borrow_mut().down(key, mods, focus, Instant::now())) } else {
            GATE.with(|g| g.borrow_mut().event(Instant::now()));
            keys::Verdict::Stop
        };
        match verdict {
            keys::Verdict::Pass => {}
            keys::Verdict::Allow => KEYED.with(|k| k.set(Some(Instant::now()))),
            keys::Verdict::Decline => {
                let _ = acts.send(if key == "escape" { escape() } else { decline() });
                cx.stop_propagation();
            }
            keys::Verdict::Stop => cx.stop_propagation(),
            // Re-check K2 a: any other key clears the focus.
            keys::Verdict::Disarm => {
                cx.stop_propagation();
                if let Some(view) = view {
                    view.update(cx, |v, cx| v.clear_focus(window, cx));
                }
            }
            keys::Verdict::FocusDeclining => {
                cx.stop_propagation();
                if let Some(view) = view {
                    view.update(cx, |v, cx| {
                        for id in keys::DECLINING {
                            if v.focus_id_by_key(id, window, cx).is_some() {
                                break;
                            }
                        }
                    });
                }
            }
            keys::Verdict::Step { back } => {
                cx.stop_propagation();
                if let Some(view) = view {
                    view.update(cx, |v, cx| v.focus_step_no_wrap(back, window, cx));
                }
            }
        }
    })
    .detach();
}

/// Escape on an approval: its Deny, or a change's Refuse.
fn decline() -> Act {
    Act::Call { name: "sealed_answer".into(), args: json!({"choice": "decline"}) }
}

fn cancel() -> Act {
    Act::Call { name: "sealed_cancel".into(), args: Value::Null }
}

/// Turns `gone` true when the asker closes its end, or writes anything
/// more (one request per prompt: nothing changes what is shown).
fn watch_gone(mut stream: UnixStream, gone: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let mut byte = [0u8; 1];
        let _ = std::io::Read::read(&mut stream, &mut byte);
        gone.store(true, Ordering::SeqCst);
    });
}

/// The one request this prompt shows, read before anything is drawn.
fn request(stream: &mut UnixStream) -> Vec<u8> {
    match sealed::read_frame(stream) {
        Ok(Some(bytes)) => bytes,
        // #EDE-322 (read 3): the asker hung up first: nobody answered.
        Ok(None) => leave(1),
        Err(_) => {
            eprintln!("exponential-sealed secret: a request it cannot read; nothing is shown");
            leave(4);
        }
    }
}

fn refused(why: sealed::Refusal) -> ! {
    tracing::error!(%why, "a secret request was refused before anything showed");
    eprintln!("exponential-sealed secret: a request it must not show: {why}");
    leave(4);
}

fn approve(mut stream: UnixStream, app: gpui::Application, warning: String) {
    let (prompt, position) = ShownPrompt::from_frame(&request(&mut stream)).unwrap_or_else(|why| refused(why));
    let target = match &prompt.subject {
        ShownSubject::Use { destination: Destination::Fill { space, .. }, .. } => match control::with(|c| c.secret_fill_target(*space), || Err(ede_protocol::Error::Protocol("no channel".into()))) {
            Ok(target) => Some(target),
            // A fill into a space the compositor does not have.
            Err(_) => refused(sealed::Refusal::Inconsistent),
        },
        _ => None,
    };
    let offered = prompt.offered();
    let mut data = approve_data(&prompt, position, target.as_ref());
    // Review K4: the line about a keyboard or mouse other programs control.
    data["warning"] = Value::String(warning);
    // Review W2: a fill's answer names the window the prompt showed.
    let window = target.and_then(|t| t.window).map(|w| w.id);
    let gone = Arc::new(AtomicBool::new(false));
    match stream.try_clone() {
        Ok(reader) => watch_gone(reader, gone.clone()),
        Err(_) => leave(3),
    }
    let mut writer = stream;
    let mut gate = Gate::new(&prompt);
    run_on(app, move |cx| {
        let (acts_tx, acts) = mpsc::channel::<Act>();
        guard_keys(cx, acts_tx.clone(), decline, true);
        let Some(open) = open(SECRET, data, acts_tx, None, cx) else { leave(1) };
        tracing::info!("a secret request shows");
        cx.spawn(async move |cx| loop {
            if gone.load(Ordering::SeqCst) {
                // The asker stopped waiting (its timeout): nobody to
                // answer; #EDE-322 (K2 rule 4): an unanswered approval.
                leave(1);
            }
            // Before any answer: a press made before a resize that took
            // the end away counts for nothing.
            cx.update(|cx| look_again(&open, &mut gate, cx));
            while let Ok(act) = acts.try_recv() {
                let Act::Call { name, args } = act else { continue };
                if name != "sealed_answer" {
                    continue;
                }
                let choice = match args["choice"].as_str() {
                    Some("decline") => offered[0],
                    _ => match serde_json::from_value::<AnswerChoice>(args["choice"].clone()) {
                        Ok(choice) => choice,
                        Err(_) => continue,
                    },
                };
                if !offered.contains(&choice) {
                    continue;
                }
                if !counts(choice, &gate) {
                    tracing::warn!(held = gate.held(), "an allowing press before the prompt was armed, or without the person's click, was ignored");
                    continue;
                }
                let answer = PromptAnswer { ticket: prompt.ticket, digest: prompt.compute_digest(), choice, window: window.clone() };
                let written = serde_json::to_vec(&answer).map_err(std::io::Error::other).and_then(|bytes| sealed::write_frame(&mut writer, &bytes));
                // #EDE-322 (K2 rule 4): a decline ends non-zero, so the
                // compositor holds the asker's next approval back a moment;
                // its own code says it was the person's (read 3).
                leave(match (written.is_ok(), choice.declines()) {
                    (true, false) => 0,
                    (true, true) => ede_protocol::prompt::EXIT_DECLINED,
                    (false, _) => 1,
                });
            }
            cx.background_executor().timer(Duration::from_millis(50)).await;
        })
        .detach();
    });
}

fn password(mut stream: UnixStream, app: gpui::Application) {
    let (request, _) = PasswordFrame::from_frame(&request(&mut stream)).unwrap_or_else(|why| refused(why));
    let gone = Arc::new(AtomicBool::new(false));
    match stream.try_clone() {
        Ok(reader) => watch_gone(reader, gone.clone()),
        Err(_) => leave(3),
    }
    let mut writer = stream;
    run_on(app, move |cx| {
        let (acts_tx, acts) = mpsc::channel::<Act>();
        guard_keys(cx, acts_tx.clone(), cancel, false);
        let Some(open) = open(SECRET_PASSWORD, password_data(&request), acts_tx, None, cx) else { leave(1) };
        cx.spawn(async move |cx| loop {
            if gone.load(Ordering::SeqCst) {
                // The asker stopped waiting: nobody answered.
                leave(1);
            }
            while let Ok(act) = acts.try_recv() {
                match act {
                    // Each change of the field: dropped, its text zeroed.
                    Act::Input { value, .. } => wipe(value),
                    Act::Call { name, .. } if name == "sealed_cancel" => leave(1),
                    Act::Call { name, mut args } if name == "sealed_merge" => {
                        let typed = args["password"].take();
                        wipe(args);
                        if !clicked_by_person() {
                            wipe(typed);
                            tracing::warn!("a merge press before the prompt was armed, or without the person's click, was ignored");
                            continue;
                        }
                        let Value::String(typed) = typed else { continue };
                        let mut bytes = typed.into_bytes();
                        let written = sealed::write_frame(&mut writer, &bytes);
                        bytes.fill(0);
                        drop(bytes);
                        cx.update(|cx| super::assign(&open, "/password", json!(""), cx));
                        leave(if written.is_ok() { 0 } else { 1 });
                    }
                    Act::Call { args, .. } => wipe(args),
                }
            }
            cx.background_executor().timer(Duration::from_millis(50)).await;
        })
        .detach();
    });
}

/// Zeroes every string in `value` before it is freed. What it cannot
/// reach (review S11): the copies gpui's text input and eUI's data model
/// made while the person typed, freed unzeroed; the process is not
/// dumpable and ends right after the answer.
fn wipe(value: Value) {
    match value {
        Value::String(s) => s.into_bytes().fill(0),
        Value::Array(items) => items.into_iter().for_each(wipe),
        Value::Object(map) => map.into_iter().for_each(|(_, v)| wipe(v)),
        _ => {}
    }
}

/// `text` (already through the display rule) as a paragraph of its own,
/// isolated left to right: its base direction is fixed, and right-to-left
/// letters in it cannot move what stands around it (review S2).
/// A run of more than [`BREAK_EVERY`] characters without a space (a hash,
/// a long id) gets a zero-width break opportunity after each such stretch:
/// it wraps inside the card instead of running past its edge, and nothing
/// visible is added.
pub fn iso(text: &str) -> String {
    let mut out = String::from('\u{2066}');
    let mut run = 0;
    for c in text.chars() {
        if run == BREAK_EVERY {
            out.push('\u{200b}');
            run = 0;
        }
        out.push(c);
        run = if c == ' ' { 0 } else { run + 1 };
    }
    out.push('\u{2069}');
    out
}

/// See [`iso`].
const BREAK_EVERY: usize = 16;

/// Who asks: the agent, the app, or nobody (the person).
fn actor(consumer: &ShownConsumer) -> Option<&'static str> {
    match consumer {
        ShownConsumer::Session { .. } => Some("agent"),
        ShownConsumer::Package { .. } => Some("app"),
        ShownConsumer::Person => None,
    }
}

fn holder_actor(holder: &Holder) -> Option<&'static str> {
    match holder {
        Holder::Session { .. } | Holder::AnySession => Some("agent"),
        Holder::Package { .. } => Some("app"),
        Holder::Person => None,
    }
}

/// Review S11: worded by who will read it.
fn readable_line(readable: Readable, actor: Option<&str>) -> String {
    match (readable, actor) {
        (Readable::Value, Some(a)) => format!("The {a} will be able to read this value"),
        (Readable::Code, Some(a)) => format!("The {a} will be able to read one current code"),
        _ => String::new(),
    }
}

fn wants(operation: Operation) -> &'static str {
    match operation {
        Operation::UseLogin => "wants to use this login",
        Operation::UseTotp => "wants a one-time code of this item",
        Operation::UsePasskey => "wants to sign in with this passkey",
        Operation::Sign => "wants to sign with this key",
        Operation::Reveal => "wants to see this item's value",
        Operation::GrantCreate | Operation::GrantRevoke | Operation::SettingChange => "wants to change the policy",
    }
}

fn operation_word(operation: Operation) -> &'static str {
    match operation {
        Operation::UseLogin => "Login",
        Operation::UseTotp => "One-time code",
        Operation::UsePasskey => "Passkey",
        Operation::Sign => "Signature",
        Operation::Reveal => "Value",
        Operation::GrantCreate | Operation::GrantRevoke | Operation::SettingChange => "Policy",
    }
}

fn goes(destination: &Destination, actor: Option<&str>) -> &'static str {
    match (destination, actor) {
        (Destination::Pipe, Some("agent")) => "Handed to the agent",
        (Destination::Pipe, Some(_)) => "Handed to the app",
        (Destination::Pipe, None) => "Handed to you",
        (Destination::Fill { .. }, _) => "Typed into a window",
        (Destination::Clipboard, _) => "Copied to the clipboard",
        (Destination::View, _) => "Shown to you",
    }
}

fn goes_kind(kind: DestinationKind) -> &'static str {
    match kind {
        DestinationKind::Pipe => "Handed over",
        DestinationKind::Fill => "Typed into a window",
        DestinationKind::Clipboard => "Copied to the clipboard",
        DestinationKind::View => "Shown to you",
    }
}

/// What the prompt says of texts the policy or the compositor had to
/// change: escaped, cut at the display cap, an empty name shown as the
/// placeholder (review W2, W5; re-check: an item really named
/// `(no name)` shows escaped, so the placeholder is always marked).
pub fn marks_of(texts: &[&str]) -> String {
    let mut parts = Vec::new();
    if texts.iter().any(|t| sealed::escaped(t)) {
        parts.push("shown as codes");
    }
    if texts.iter().any(|t| sealed::was_cut(t)) {
        parts.push("shortened");
    }
    if texts.iter().any(|t| sealed::unnamed(t)) {
        parts.push("no name");
    }
    let joined = parts.join(", ");
    let mut chars = joined.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// [`marks_of`] one text.
pub fn mark_of(text: &str) -> String {
    marks_of(&[text])
}

/// A text from the compositor (a title, an app id: the app's own claims)
/// as the prompt shows it: through the display rule, cut at its cap and
/// marked (outside the digest, so cutting is allowed here).
fn compositor_text(text: &str) -> String {
    shown_text(text).0
}

/// The approval document's data for `prompt`. The heading is always who
/// asks in our words ("Agent session", "App", "You", "Keys"), never a name
/// the asker chose (review W1); an app's own name is a labelled line.
pub fn approve_data(prompt: &ShownPrompt, position: Option<Position>, target: Option<&FillTarget>) -> Value {
    // A provider action's words are composed by the policy's crate
    // (#EXP-2791, `sealed::act_view`): drawn here, never composed.
    let act_view = sealed::act_view(prompt);
    let mut act_lines: Vec<Value> = Vec::new();
    let mut lines: Vec<Value> = Vec::new();
    // An empty value = the app set none: said by the mark, never by a
    // value an app could set as well.
    let mut line = |label: &str, value: &str| {
        let id = lines.len().to_string();
        let (value, mark) = if value.is_empty() { (String::new(), "None set".to_string()) } else { (iso(value), mark_of(value)) };
        lines.push(json!({"id": id, "label": label, "value": value, "mark": mark}));
    };
    let (who, detail, ask, item, goes_text, readable) = match &prompt.subject {
        ShownSubject::Use { consumer, item, operation, destination, readable, payload_sha256, facts } => {
            let actor = actor(consumer);
            // #EXP-2791: the agent's tree has read outside text (the policy
            // asks again): the fact line first, each source on its own line.
            for (i, source) in facts.sources.iter().enumerate() {
                line(if i == 0 { sealed::act_words::FACT } else { "" }, source);
            }
            if facts.more > 0 {
                line(sealed::act_words::MORE_READ, &facts.more.to_string());
            }
            let (who, detail) = match consumer {
                ShownConsumer::Session { id } => ("Agent session", iso(id)),
                ShownConsumer::Package { id, hash } => {
                    line("Name given by the app", id);
                    line("Content hash", hash);
                    ("App", String::new())
                }
                ShownConsumer::Person => ("You", String::new()),
            };
            if let Destination::Fill { field, .. } = destination {
                line("Field", field);
                if let Some(target) = target {
                    line("Space", &compositor_text(&target.space));
                    line("Its session", &compositor_text(&target.session));
                    match &target.window {
                        Some(window) => {
                            // Review W2: the title is the app's claim, the
                            // app id what the compositor knows of it.
                            match window.title.as_deref().filter(|t| !t.is_empty()) {
                                Some(title) => line("Window title (set by the app)", &compositor_text(title)),
                                None => line("Window title (set by the app)", ""),
                            }
                            match window.app_id.as_deref().filter(|a| !a.is_empty()) {
                                Some(app_id) => line("App id", &compositor_text(app_id)),
                                None => line("App id", ""),
                            }
                        }
                        None => line("Window", "No window has its keyboard"),
                    }
                }
            }
            if let Some(hash) = payload_sha256 {
                line(if *operation == Operation::Sign { "Data to sign (SHA-256)" } else { "Request (SHA-256)" }, hash);
            }

            (who, detail, wants(*operation).to_string(), Some(item), goes(destination, actor).to_string(), readable_line(*readable, actor))
        }
        ShownSubject::Act { .. } => {
            let view = act_view.as_ref().expect("an action prompt has its words");
            for l in view.lines.iter().map(|l| (l.label.as_str(), l.value.as_str(), l.mark.as_str())).chain([(sealed::act_words::SCOPE_LABEL, view.scope.as_str(), "")]) {
                let (label, value, mark) = l;
                let value = if value.is_empty() { String::new() } else { iso(value) };
                act_lines.push(json!({"label": label, "value": value, "mark": mark}));
            }
            let detail = if view.who_detail.is_empty() { String::new() } else { iso(&view.who_detail) };
            (view.who.as_str(), detail, view.ask.clone(), None, view.class_line.clone(), view.fact.clone())
        }
        ShownSubject::Change { change, item, readable } => match change {
            Change::SetSetting { scope, setting } => {
                if let Scope::Folder { backend, path } = scope {
                    line("Backend", &backend.0);
                    for folder in path {
                        line("Folder", folder);
                    }
                }
                let setting = match setting {
                    Some(Setting::Ask) => "Ask every time",
                    Some(Setting::Never) => "Never",
                    None => "As its folder says",
                };
                line("Setting", setting);
                ("Keys", String::new(), "asks to change a setting".to_string(), item.as_ref(), String::new(), String::new())
            }
            Change::CreateStanding { holder, operations, destination, field, .. } => {
                match holder {
                    Holder::AnySession => line("For", "Every agent session"),
                    Holder::Session { id } => line("For the agent session", &id.0),
                    Holder::Package { id, hash } => {
                        line("For the app named by itself", id);
                        line("Content hash", hash);
                    }
                    Holder::Person => line("For", "You"),
                }
                let ops: Vec<&str> = operations.iter().map(|o| operation_word(*o)).collect();
                line("Uses", &ops.join(", "));
                if let Some(field) = field {
                    line("Field", field);
                }
                let readable = readable.map(|r| readable_line(r, holder_actor(holder))).unwrap_or_default();
                ("Keys", String::new(), "asks to always allow".to_string(), item.as_ref(), goes_kind(*destination).to_string(), readable)
            }
        },
    };
    for mut l in act_lines {
        l["id"] = json!(lines.len().to_string());
        lines.push(l);
    }
    let offered = prompt.offered();
    let offer = |c: AnswerChoice| offered.contains(&c);
    let position = position.filter(|p| p.of > 1).map(|p| format!("{} of {}", p.index, p.of)).unwrap_or_default();
    let shown_item = |i: Option<&ShownItem>| match i {
        Some(i) => {
            // Review W5: the folder tells two entries of one title apart;
            // a cut name says so.
            let texts: Vec<&str> = [i.name.as_str(), i.backend_name.as_str()].into_iter().chain(i.folder.iter().map(String::as_str)).collect();
            let mark = marks_of(&texts);
            let folder = if i.folder.is_empty() { String::new() } else { iso(&format!("In {}", i.folder.join(" / "))) };
            json!({"visible": true, "name": iso(&i.name), "backend": iso(&i.backend_name), "folder": folder, "mark": mark})
        }
        None => json!({"visible": false, "name": "", "backend": "", "folder": "", "mark": ""}),
    };
    json!({
        "who": who,
        "whoDetail": detail,
        "position": position,
        "ask": ask,
        "item": shown_item(item),
        "lines": lines,
        "goes": goes_text,
        "readable": readable,
        "unread": "",
        "held": whole_body_first(prompt),
        "small": false,
        "offer": {
            "deny": offer(AnswerChoice::Deny),
            "once": offer(AnswerChoice::Once),
            "session": offer(AnswerChoice::Session),
            "standing": offer(AnswerChoice::Standing),
            "refuse": offer(AnswerChoice::Refuse),
            "accept": offer(AnswerChoice::Accept),
        },
    })
}

/// The password document's data: who asks (Keys, the sync keeper) and
/// what for (review S11).
pub fn password_data(request: &PasswordFrame) -> Value {
    let purpose = match request.copies {
        1 => "to merge 1 conflict copy".to_string(),
        n => format!("to merge {n} conflict copies"),
    };
    json!({"who": "Keys", "file": iso(&request.file), "purpose": purpose, "password": ""})
}

#[cfg(test)]
mod tests {
    use super::*;
    use ede_secrets::policy::{Consumer, Digest, Nonce, Prompt, PromptSubject, TicketId, UnixTime};

    pub fn prompt(consumer: Consumer, destination: Destination) -> ShownPrompt {
        let subject = PromptSubject::Use {
            consumer,
            item: ShownItem { backend: "vault".into(), backend_name: "Passwords.kdbx".into(), id: "e1".into(), name: "Hetzner".into(), folder: vec!["Work".into(), "Servers".into()], marked: false },
            operation: Operation::UseLogin,
            destination,
            readable: Readable::Value,
            payload_sha256: None,
            facts: Default::default(),
        };
        let mut p = Prompt { ticket: TicketId([1; 32]), subject, nonce: Nonce([2; 32]), expires: UnixTime(1), digest: Digest([0; 32]) };
        p.digest = p.compute_digest();
        ShownPrompt::from_frame(&sealed::approve_frame(&p, Some(Position { index: 1, of: 3 }))).unwrap().0
    }

    fn session() -> Consumer {
        Consumer::from_channel("session", Some("413560c9"), None).unwrap()
    }

    fn target(title: Option<&str>, app_id: Option<&str>) -> FillTarget {
        let window = Some(ede_protocol::secret::FillWindow { id: "w7".into(), title: title.map(Into::into), app_id: app_id.map(Into::into) });
        FillTarget { space: "space-2".into(), session: "413560c9".into(), window }
    }

    fn lines(data: &Value) -> Vec<(String, String, String)> {
        data["lines"].as_array().unwrap().iter().map(|l| (l["label"].as_str().unwrap().into(), l["value"].as_str().unwrap().into(), l["mark"].as_str().unwrap().into())).collect()
    }

    /// #EDE-322 (read 3): a resize starts the keyboard path over: the
    /// person's Tab had reached Allow once, the card was laid out again,
    /// and their next Enter answers nothing.
    #[test]
    fn a_resize_rearms_the_keyboard_path() {
        let plain = keys::Mods::default();
        let t0 = Instant::now() - Duration::from_secs(10);
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        GATE.with(|g| {
            let mut g = g.borrow_mut();
            *g = keys::Gate::default();
            g.shown(t0);
            assert!(!matches!(g.down("tab", plain, keys::Focus::Nothing, at(1200)), keys::Verdict::Allow));
            g.up("tab", at(1250));
            assert!(!matches!(g.down("tab", plain, keys::Focus::Declining, at(1800)), keys::Verdict::Allow));
            g.up("tab", at(1850));
        });
        KEYED.with(|k| k.set(Some(Instant::now())));
        assert!(answered_by_person(), "the stand-in Enter before the resize");
        rearm_state();
        assert!(!answered_by_person(), "the Enter before the resize still counts");
        let enter = GATE.with(|g| {
            let mut g = g.borrow_mut();
            g.shown(at(2400));
            g.down("enter", plain, keys::Focus::Allowing, at(2400))
        });
        assert!(!matches!(enter, keys::Verdict::Allow), "Enter on the old focus allowed after a resize: {enter:?}");
        // The same Enter without the resize answers (the control).
        let control = GATE.with(|g| {
            let mut g = g.borrow_mut();
            *g = keys::Gate::default();
            g.shown(t0);
            g.down("tab", plain, keys::Focus::Nothing, at(1200));
            g.up("tab", at(1250));
            g.down("tab", plain, keys::Focus::Declining, at(1800));
            g.up("tab", at(1850));
            g.down("enter", plain, keys::Focus::Allowing, at(2400))
        });
        assert!(matches!(control, keys::Verdict::Allow), "the control did not allow: {control:?}");
    }

    #[test]
    fn the_prompt_says_who_what_which_and_where() {
        let target = target(Some("Hetzner Console \u{2014} Firefox"), Some("firefox"));
        let data = approve_data(&prompt(session(), Destination::Fill { space: 2, field: "password".into() }), Some(Position { index: 1, of: 3 }), Some(&target));
        assert_eq!(data["who"], "Agent session");
        assert_eq!(data["whoDetail"], iso("413560c9"));
        assert_eq!(data["position"], "1 of 3");
        assert_eq!(data["item"]["backend"], iso("Passwords.kdbx"));
        assert_eq!(data["item"]["folder"], iso("In Work / Servers"));
        assert_eq!(data["goes"], "Typed into a window");
        assert_eq!(data["readable"], "The agent will be able to read this value");
        let lines = lines(&data);
        assert_eq!(lines[0], ("Field".into(), iso("password"), "".into()));
        assert_eq!(lines[1], ("Space".into(), iso("space-2"), "".into()));
        assert_eq!(lines[3], ("Window title (set by the app)".into(), iso("Hetzner Console \u{2014} Firefox"), "".into()));
        assert_eq!(lines[4], ("App id".into(), iso("firefox"), "".into()));
        let package = Consumer::from_channel("package", Some("hetzner-wrapper"), Some("aaaa1111")).unwrap();
        let data = approve_data(&prompt(package, Destination::Fill { space: 2, field: "password".into() }), None, None);
        assert_eq!(data["readable"], "The app will be able to read this value");
        assert_eq!(data["offer"]["standing"], true);
        assert_eq!(data["offer"]["session"], false);
    }

    /// An agent's call saying `text`: a message to a room (asked per
    /// call), or one to a repository its app declares sends to nobody.
    fn act_frame(text: &str, per_call: bool) -> Vec<u8> {
        use ede_secrets::policy::{render_text, ActClass, Argument, Arguments, Op, Provider, ShownAct, Target, TargetKind};
        let act = ShownAct {
            asker: Some("Book a table".into()),
            provider: Provider { id: "chat-wrapper".into(), hash: "b3".repeat(32), name: "Chat".into() },
            op: Op { id: "sendMessage".into(), name: "Send message".into() },
            // A room is always asked per call: the grant-covered case acts on a repository.
            destination: if per_call { Target { kind: TargetKind::Room, id: "room-general".into(), label: "#general".into() } } else { Target { kind: TargetKind::Repository, id: "repo-web".into(), label: "web".into() } },
            class: Some(if per_call { ActClass::SendsToPeople } else { ActClass::Other }),
            per_call,
            facts: vec!["mail-wrapper".into()],
            more_facts: 0,
            arguments: Arguments { values: vec![Argument { name: "text".into(), value: render_text(text) }], sha256: "a1".repeat(32) },
            marked: false,
        };
        let mut p = Prompt { ticket: TicketId([1; 32]), subject: PromptSubject::Act { consumer: session(), act }, nonce: Nonce([2; 32]), expires: UnixTime(1), digest: Digest([0; 32]) };
        p.digest = p.compute_digest();
        sealed::approve_frame(&p, None)
    }

    fn act_prompt(text: &str, per_call: bool) -> ShownPrompt {
        ShownPrompt::from_frame(&act_frame(text, per_call)).unwrap().0
    }

    /// #EXP-2791: an action prompt draws the policy's words; every name is
    /// a labelled line, the class and the fact line are ours.
    #[test]
    fn an_action_prompt_draws_the_policys_words() {
        let shown = act_prompt("Table for two at 8?\n\nThanks", true);
        let data = approve_data(&shown, None, None);
        assert_eq!(data["who"], "Agent session");
        assert_eq!(data["ask"], sealed::act_words::ASK_SESSION);
        assert_eq!(data["goes"], sealed::act_words::SENDS_TO_PEOPLE);
        assert_eq!(data["readable"], sealed::act_words::FACT);
        assert_eq!(data["item"]["visible"], false);
        let lines = lines(&data);
        assert!(lines.contains(&(sealed::act_words::APP.into(), iso("Chat"), "".into())));
        assert!(lines.contains(&("Room id".into(), iso("room-general"), "".into())));
        assert!(lines.contains(&("".into(), "".into(), "".into())), "a blank line of the message stays blank");
        assert_eq!(lines.last().unwrap(), &(sealed::act_words::SCOPE_LABEL.into(), iso(sealed::act_words::PER_CALL), "".into()));
        assert_eq!((data["offer"]["once"].as_bool(), data["offer"]["session"].as_bool(), data["offer"]["standing"].as_bool()), (Some(true), Some(false), Some(false)));
    }

    /// #EXP-2791: a secret use asked again after the agent's tree read
    /// outside text names where, under the fact line, each on its own line.
    #[test]
    fn a_use_after_outside_text_names_what_it_read() {
        let mut p = prompt(session(), Destination::Pipe);
        if let ShownSubject::Use { facts, .. } = &mut p.subject {
            *facts = ede_secrets::policy::Facts { sources: vec!["chat-wrapper".into(), "mail-wrapper".into()], more: 2, marked: false };
        }
        let lines = lines(&approve_data(&p, None, None));
        assert!(lines.contains(&(sealed::act_words::FACT.into(), iso("chat-wrapper"), "".into())));
        assert!(lines.contains(&("".into(), iso("mail-wrapper"), "".into())));
        assert!(lines.contains(&(sealed::act_words::MORE_READ.into(), iso("2"), "".into())));
        let clean = lines_of_clean();
        assert!(!clean.iter().any(|l| l.0 == sealed::act_words::FACT), "nothing read, no fact line");
    }

    fn lines_of_clean() -> Vec<(String, String, String)> {
        lines(&approve_data(&prompt(session(), Destination::Pipe), None, None))
    }

    /// Review W1: an app's id never becomes the heading: "You", "Keys" and
    /// "Agent session" as ids are labelled lines under "App".
    #[test]
    fn an_app_cannot_name_itself_like_the_person_or_keys() {
        for name in ["You", "Keys", "Agent session"] {
            let package = Consumer::from_channel("package", Some(name), Some("aaaa1111")).unwrap();
            let data = approve_data(&prompt(package, Destination::Fill { space: 2, field: "password".into() }), None, None);
            assert_eq!(data["who"], "App");
            assert_eq!(data["whoDetail"], "");
            let lines = lines(&data);
            assert_eq!(lines[0], ("Name given by the app".into(), iso(name), "".into()));
            assert_eq!(lines[1], ("Content hash".into(), iso("aaaa1111"), "".into()));
        }
    }

    /// Review W2: the title is the app's claim and says so; an empty one is
    /// said by the mark, not shown as the app id; a long or escaped one is
    /// cut and marked.
    #[test]
    fn a_window_title_is_labelled_cut_and_marked() {
        let fill = || prompt(session(), Destination::Fill { space: 2, field: "password".into() });
        let data = approve_data(&fill(), None, Some(&target(Some("Bank\u{2028}Allow always"), Some("firefox"))));
        assert_eq!(lines(&data)[3], ("Window title (set by the app)".into(), iso("Bank\\u{2028}Allow always"), "Shown as codes".into()));
        let data = approve_data(&fill(), None, Some(&target(Some(""), Some("firefox"))));
        assert_eq!(lines(&data)[3], ("Window title (set by the app)".into(), "".into(), "None set".into()));
        assert_eq!(lines(&data)[4].1, iso("firefox"));
        let long = "a".repeat(4000);
        let data = approve_data(&fill(), None, Some(&target(Some(&long), None)));
        let (label, value, mark) = lines(&data)[3].clone();
        assert_eq!((label.as_str(), mark.as_str()), ("Window title (set by the app)", "Shortened"));
        assert!(value.chars().count() < 160, "cut at the cap");
        assert_eq!(lines(&data)[4], ("App id".into(), "".into(), "None set".into()));
    }

    /// Review W5: a name cut at the cap says so on the item.
    #[test]
    fn a_cut_name_is_marked_on_the_item() {
        let mut p = prompt(session(), Destination::Pipe);
        if let ShownSubject::Use { item, .. } = &mut p.subject {
            let (name, marked) = shown_text(&"b".repeat(300));
            item.name = name;
            item.marked = marked;
        }
        assert_eq!(approve_data(&p, None, None)["item"]["mark"], "Shortened");
        assert_eq!(approve_data(&prompt(session(), Destination::Pipe), None, None)["item"]["mark"], "");
    }

    #[test]
    fn a_long_run_wraps_and_shows_nothing_more() {
        let hash = "ab12".repeat(16);
        let shown = iso(&hash);
        assert_eq!(shown.matches('\u{200b}').count(), 3);
        assert_eq!(shown.replace(['\u{200b}', '\u{2066}', '\u{2069}'], ""), hash);
        assert_eq!(iso("Hetzner Console"), "\u{2066}Hetzner Console\u{2069}");
    }

    /// Re-check: the placeholder for an empty name is always marked, and a
    /// name that really is `(no name)` shows escaped: the two never look
    /// alike.
    #[test]
    fn an_empty_name_and_a_name_called_no_name_look_different() {
        let with_name = |raw: &str| {
            let mut p = prompt(session(), Destination::Pipe);
            if let ShownSubject::Use { item, .. } = &mut p.subject {
                let (name, marked) = shown_text(raw);
                item.name = name;
                item.marked = marked;
            }
            approve_data(&p, None, None)["item"].clone()
        };
        let empty = with_name("");
        let called = with_name(ede_secrets::policy::NO_NAME);
        assert_eq!(empty["mark"], "No name");
        assert_eq!(called["mark"], "Shown as codes");
        assert_ne!(empty["name"], called["name"]);
    }

    /// Re-check: at 1024×600 the card fits, the body ends above the pinned
    /// footer and scrolls what does not fit (the window's lines and their
    /// marks once lay under the footer).
    #[test]
    fn a_small_output_scrolls_the_body_above_the_footer() {
        use eui_core::{
            measure::FixedMeasure,
            surface::{Surface, SurfaceOptions},
            NestedNode,
        };
        let package = Consumer::from_channel("package", Some("hetzner-console"), Some("aaaa1111")).unwrap();
        let title = format!("Hetzner \u{2028} {}", "Console ".repeat(30));
        let data = approve_data(&prompt(package, Destination::Fill { space: 2, field: "password".into() }), Some(Position { index: 1, of: 3 }), Some(&target(Some(&title), None)));
        for (w, h) in [(1024.0, 600.0), (1280.0, 800.0), (800.0, 480.0)] {
            let parsed: Value = serde_json::from_str(SECRET).unwrap();
            let tree: NestedNode = serde_json::from_value(parsed["root"].clone()).unwrap();
            let mut s = Surface::new("secret", SurfaceOptions::default());
            let issues = s.set_nested(tree).issues;
            assert!(issues.is_empty(), "{issues:?}");
            for (k, v) in data.as_object().unwrap() {
                s.set_data(&format!("/{k}"), Some(v.clone())).unwrap();
            }
            s.set_viewport(w, h, None);
            let out = s.layout(&mut FixedMeasure { sizes: Default::default(), wrap: true });
            let frame = |id: &str| {
                let i = s.index_of(id).unwrap_or_else(|| panic!("{id}"));
                *out.frames.iter().find(|f| f.index == i).unwrap_or_else(|| panic!("{id} laid out"))
            };
            let (card, body, footer) = (frame("card"), frame("body"), frame("footer"));
            assert!(card.x >= 0.0 && card.y >= 0.0 && card.x + card.w <= w && card.y + card.h <= h, "{w}×{h}: the card {card:?}");
            assert!(body.y + body.h <= footer.y + 0.5, "{w}×{h}: the body {body:?} runs under the footer {footer:?}");
            assert!(footer.y + footer.h <= card.y + card.h + 0.5, "{w}×{h}: the footer {footer:?} leaves the card {card:?}");
            let scroll = out.scrolls.iter().find(|o| o.index == s.index_of("body").unwrap()).expect("the body scrolls");
            if (w, h) != (1280.0, 800.0) {
                assert!(scroll.content_height > body.h, "{w}×{h}: all of it fits? {scroll:?}");
            }
        }
    }

    /// The documents as eUI lays them out: each offered answer is a button
    /// that answers its own choice; what is not offered does not show.
    #[test]
    fn each_prompt_offers_its_buttons_and_each_answers_its_choice() {
        use eui_core::{
            measure::FixedMeasure,
            surface::{OutEvent, Surface, SurfaceOptions},
            NestedNode,
        };
        let surface = |doc: &str, data: Value| {
            let parsed: Value = serde_json::from_str(doc).expect("the prompt");
            let tree: NestedNode = serde_json::from_value(parsed["root"].clone()).expect("its tree");
            let mut s = Surface::new("secret", SurfaceOptions::default());
            let issues = s.set_nested(tree).issues;
            assert!(issues.is_empty(), "{issues:?}");
            for (k, v) in data.as_object().unwrap() {
                s.set_data(&format!("/{k}"), Some(v.clone())).unwrap();
            }
            s.set_viewport(1280.0, 800.0, None);
            s.layout(&mut FixedMeasure { sizes: Default::default(), wrap: true });
            s
        };
        let press = |s: &mut Surface, id: &str| {
            let index = s.index_of(id).unwrap_or_else(|| panic!("{id} shows"));
            s.event(index, "press", None).into_iter().find_map(|e| match e {
                OutEvent::FunctionCall { name, args, .. } if name == "sealed_answer" => Some(args["choice"].as_str().unwrap().to_string()),
                _ => None,
            })
        };
        let mut use_ = surface(SECRET, approve_data(&prompt(session(), Destination::Pipe), None, None));
        for (id, choice) in [("deny", "deny"), ("once", "once"), ("session", "session")] {
            assert_eq!(press(&mut use_, id).as_deref(), Some(choice));
        }
        for id in ["standing", "refuse", "accept"] {
            assert!(use_.index_of(id).is_none(), "no {id} on an agent's use");
        }
        let package = Consumer::from_channel("package", Some("hetzner-wrapper"), Some("aaaa1111")).unwrap();
        let mut app = surface(SECRET, approve_data(&prompt(package, Destination::Fill { space: 2, field: "password".into() }), None, None));
        assert_eq!(press(&mut app, "standing").as_deref(), Some("standing"));
        assert!(app.index_of("session").is_none());
        let password = surface(SECRET_PASSWORD, password_data(&PasswordFrame { ticket: TicketId([3; 32]), file: "Passwords.kdbx".into(), copies: 2 }));
        assert!(password.index_of("merge").is_some());
    }

    // ---- #EXP-2791: what the person allows, they have seen ------------

    use gpui::{point, px, size, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext};

    const TALL: (f32, f32) = (1280.0, 1400.0);
    const LAPTOP: (f32, f32) = (1280.0, 800.0);
    /// An output whose body has no room for one line (with the card at
    /// 500: from 346 px, where header and footer still fit, to 357).
    const TOO_SMALL_AT: (f32, f32) = (1280.0, 350.0);

    /// More lines than a List shows without windowing.
    fn long_text() -> String {
        (1..=80).map(|i| format!("Line {i}")).collect::<Vec<_>>().join("\n")
    }

    /// The prompt in a headless window, as `approve` runs it: its keys
    /// guarded, its own surface (with the person's input hooks), its loop's
    /// look at every [`Rig::settle`].
    struct Rig {
        open: Open,
        gate: Gate,
        acts: mpsc::Receiver<Act>,
        app: TestAppContext,
        cx: VisualTestContext,
    }

    fn rig(prompt: &ShownPrompt, at: (f32, f32), cx: &mut TestAppContext) -> Rig {
        for cell in [&SHOWN, &CLICKED] {
            cell.with(|c| c.set(None));
        }
        FIRST_AT.with(|f| f.set(None));
        for cell in [&MOVED, &PUSHED] {
            cell.with(|c| c.set(false));
        }
        // The tests say when it showed, not the first frame.
        ASKED.with(|a| a.set(true));
        // #EDE-322 (PR C): the person's Ctrl+Alt+Delete armed it.
        super::super::arm::arm_in_test(true);
        cx.update(gpui_component::init);
        let (tx, acts) = mpsc::channel();
        let open = cx.update(|cx| {
            guard_keys(cx, tx.clone(), decline, true);
            open(SECRET, approve_data(prompt, None, None), tx, Some(at), cx).expect("the prompt's window")
        });
        let window = VisualTestContext::from_window(open.handle.into(), cx);
        let mut r = Rig { open, gate: Gate::new(prompt), acts, app: cx.clone(), cx: window };
        r.resize(at);
        // The prompt has been up long enough for today's arming.
        r.time_passes();
        r
    }

    impl Rig {
        fn settle(&mut self) {
            for _ in 0..4 {
                self.cx.update(|window, cx| window.draw(cx).clear(cx));
                self.cx.run_until_parked();
                let (open, gate) = (&self.open, &mut self.gate);
                self.app.update(|cx| look_again(open, gate, cx));
            }
        }

        fn resize(&mut self, (w, h): (f32, f32)) {
            self.cx.simulate_resize(size(px(w), px(h)));
            self.settle();
        }

        /// Longer than [`ARMED_AFTER`] since the (new) layout was drawn:
        /// the tests say when it showed, not the frame callback.
        fn time_passes(&mut self) {
            self.settle();
            ASKED.with(|a| a.set(true));
            SHOWN.with(|s| s.set(Some(Instant::now() - ARMED_AFTER * 2)));
        }

        fn frame(&mut self, id: &str) -> (f32, f32, f32, f32) {
            let view = self.open.view.clone();
            self.cx.update(|_, cx| {
                let v = view.read(cx);
                let f = v.frame(v.index_of(id).unwrap_or_else(|| panic!("{id} shows"))).unwrap();
                (f.x, f.y, f.w, f.h)
            })
        }

        fn has(&mut self, id: &str) -> bool {
            let view = self.open.view.clone();
            self.cx.update(|_, cx| view.read(cx).surface().index_of(id).is_some())
        }

        /// Whether `id` is laid out disabled: its `disabled` prop as
        /// resolved from the data (this path puts no "disabled" state).
        fn disabled(&mut self, id: &str) -> bool {
            let view = self.open.view.clone();
            self.cx.update(|_, cx| {
                let v = view.read(cx);
                let n = v.placed_nodes().iter().find(|n| n.id == id && !n.removed).unwrap_or_else(|| panic!("{id} shows"));
                n.props.get("disabled").and_then(Value::as_bool) == Some(true) || n.states.iter().any(|s| s == "disabled")
            })
        }

        fn extent(&mut self) -> (f32, f32, f32) {
            let view = self.open.view.clone();
            self.cx.update(|_, cx| view.read(cx).scroll_extent("body").expect("the body laid out"))
        }

        /// The person's wheel over the body, `dy` px down.
        fn wheel(&mut self, dy: f32) {
            let (x, y, w, h) = self.frame("body");
            self.cx.simulate_event(ScrollEvent { position: point(px(x + w / 2.0), px(y + h / 2.0)), delta: ScrollDelta::Pixels(point(px(0.0), px(-dy))), ..Default::default() });
            self.settle();
        }

        /// The person's hand: a move inside the card, then a press on
        /// `id`. What the prompt would answer.
        fn click(&mut self, id: &str) -> Option<AnswerChoice> {
            let (x, y, _, _) = self.frame("card");
            self.cx.simulate_mouse_move(point(px(x + 10.0), px(y + 10.0)), None::<MouseButton>, Modifiers::default());
            let (x, y, w, h) = self.frame(id);
            let at = point(px(x + w / 2.0), px(y + h / 2.0));
            self.cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
            self.cx.simulate_click(at, Modifiers::default());
            self.answer()
        }

        /// What the loop would write for what was done since the last look.
        fn answer(&mut self) -> Option<AnswerChoice> {
            self.settle();
            let mut answer = None;
            while let Ok(act) = self.acts.try_recv() {
                let Act::Call { name, args } = act else { continue };
                assert_eq!(name, "sealed_answer");
                let choice = match args["choice"].as_str() {
                    Some("decline") => AnswerChoice::Deny,
                    _ => serde_json::from_value(args["choice"].clone()).unwrap(),
                };
                if counts(choice, &self.gate) {
                    answer.get_or_insert(choice);
                }
            }
            answer
        }
    }

    /// 1: a body taller than the card arms Allow once at its end, not
    /// before; one that fits needs no scroll, only today's arming.
    #[gpui::test]
    fn allow_once_waits_for_the_whole_body(cx: &mut TestAppContext) {
        let mut r = rig(&act_prompt(&long_text(), true), LAPTOP, cx);
        let (_, viewport, content) = r.extent();
        assert!(content > viewport * 2.0, "the body is taller than the card: {viewport} of {content}");
        assert_eq!(r.click("once"), None, "allowed with the end unseen");
        r.wheel(content - viewport - 40.0);
        assert!(r.extent().0 > 0.0, "the wheel scrolls the body");
        assert_eq!(r.click("once"), None, "allowed 40 px before the end");
        r.wheel(400.0);
        assert!(!r.gate.held());
        // Reading again from the top takes nothing back.
        r.wheel(-4000.0);
        assert_eq!(r.extent().0, 0.0);
        assert_eq!(r.click("once"), Some(AnswerChoice::Once));

        let mut short = rig(&act_prompt("Table for two at 8?", true), TALL, cx);
        let (_, viewport, content) = short.extent();
        assert!(content <= viewport + 0.5, "the body fits: {viewport} of {content}");
        assert!(!short.gate.held());
        SHOWN.with(|s| s.set(Some(Instant::now())));
        assert_eq!(short.click("once"), None, "today's 700 ms still count");
        SHOWN.with(|s| s.set(Some(Instant::now() - ARMED_AFTER * 2)));
        assert_eq!(short.click("once"), Some(AnswerChoice::Once));

        // Only a per-call action waits.
        for other in [act_prompt(&long_text(), false), prompt(session(), Destination::Pipe)] {
            assert!(!Gate::new(&other).held());
            assert_eq!(approve_data(&other, None, None)["held"], false);
        }
    }

    /// The click has to come after the end was shown, not before.
    #[test]
    fn a_click_made_before_the_end_was_shown_does_not_count() {
        let mut gate = Gate::new(&act_prompt("x", true));
        let look = |offset| Some(Look { window: LAPTOP, width: 392.0, viewport: 400.0, content: 1000.0, offset });
        let t = Instant::now();
        gate.look(look(0.0), false, t);
        gate.look(look(600.0), false, t + Duration::from_millis(50));
        assert!(!gate.held());
        assert!(!gate.passes(None));
        assert!(!gate.passes(Some(t + Duration::from_millis(49))));
        assert!(gate.passes(Some(t + Duration::from_millis(50))));
    }

    /// The reader on 673cfe2c8aea: an Enter refused while the body was
    /// unread, then the end scrolled into view, then a click within
    /// [`CLICK_COUNTS`] with no pointer move: the Enter's person-check does
    /// not stand in for the move, nor its time for the click's.
    #[test]
    fn a_refused_enter_never_lets_an_unmoved_click_through() {
        rearm_state();
        // #EDE-322 (PR C): the person's Ctrl+Alt+Delete armed it.
        super::super::arm::arm_in_test(true);
        let mut gate = Gate::new(&act_prompt("x", true));
        let look = |offset| Some(Look { window: LAPTOP, width: 392.0, viewport: 400.0, content: 1000.0, offset });
        ASKED.with(|a| a.set(true));
        SHOWN.with(|s| s.set(Some(Instant::now() - ARMED_AFTER * 2)));
        gate.look(look(0.0), false, Instant::now());
        // The person's Enter on Allow once, the end unread: refused.
        KEYED.with(|k| k.set(Some(Instant::now())));
        assert!(!counts(AnswerChoice::Once, &gate), "an Enter before the end counted");
        std::thread::sleep(Duration::from_millis(5));
        gate.look(look(600.0), false, Instant::now());
        assert!(!gate.held());
        std::thread::sleep(Duration::from_millis(5));
        // A click where the pointer already rested: no move.
        note_click();
        assert!(!MOVED.with(Cell::get));
        for choice in [AnswerChoice::Once, AnswerChoice::Session, AnswerChoice::Standing, AnswerChoice::Accept] {
            assert!(!counts(choice, &gate), "{choice:?}: an unmoved click counted on a refused Enter");
        }
        // Each hand still answers on its own: a moved click, a fresh Enter.
        MOVED.with(|m| m.set(true));
        note_click();
        assert!(counts(AnswerChoice::Once, &gate), "the person's click after the end");
        MOVED.with(|m| m.set(false));
        CLICKED.with(|c| c.set(None));
        KEYED.with(|k| k.set(Some(Instant::now())));
        assert!(counts(AnswerChoice::Once, &gate), "the person's Enter after the end");
    }

    /// 2: the gate is on the answer, not on the button: every allowing
    /// choice is refused while it holds, whatever sent it; the keys reach
    /// nothing, and the disabled button sends nothing.
    #[gpui::test]
    fn no_way_of_answering_passes_the_gate(cx: &mut TestAppContext) {
        let mut r = rig(&act_prompt(&long_text(), true), LAPTOP, cx);
        assert_eq!(r.click("once"), None);
        let allowing = [AnswerChoice::Once, AnswerChoice::Session, AnswerChoice::Standing, AnswerChoice::Accept];
        let click_now = || CLICKED.with(|c| c.set(Some(Instant::now())));
        click_now();
        assert!(armed(), "today's arming alone would let it through");
        for choice in allowing {
            assert!(!counts(choice, &r.gate), "{choice:?}");
        }
        for key in ["tab", "enter", "space", "tab", "tab", "enter", "space", "shift-tab", "enter", "ctrl-enter"] {
            r.cx.simulate_keystrokes(key);
        }
        r.settle();
        assert!(r.acts.try_recv().is_err(), "a key answered");
        assert_eq!(r.extent().0, 0.0, "a key that reaches nothing scrolled the body");
        // The button itself sends nothing while it is held.
        let (x, y, w, h) = r.frame("once");
        r.cx.simulate_click(point(px(x + w / 2.0), px(y + h / 2.0)), Modifiers::default());
        r.settle();
        assert!(r.acts.try_recv().is_err(), "the disabled button answered");
        r.wheel(100_000.0);
        click_now();
        for choice in allowing {
            assert!(counts(choice, &r.gate), "{choice:?} after the end");
        }
        for key in ["tab", "enter", "space"] {
            r.cx.simulate_keystrokes(key);
        }
        r.settle();
        assert!(r.acts.try_recv().is_err(), "a key answered after the end");
    }

    /// 3: while it holds, the policy's words stand beside the actions;
    /// they go at the end, and a prompt that does not wait never has them.
    #[gpui::test]
    fn the_cue_shows_while_allow_once_is_held(cx: &mut TestAppContext) {
        let mut r = rig(&act_prompt(&long_text(), true), LAPTOP, cx);
        assert_eq!(r.gate.cue(), sealed::act_words::UNARMED);
        let (_, y, w, h) = r.frame("unread");
        let (_, fy, _, fh) = r.frame("footer");
        assert!(w > 0.0 && h > 0.0 && y >= fy && y + h <= fy + fh + 0.5, "the cue stands in the footer");
        let view = r.open.view.clone();
        let text = r.cx.update(|_, cx| view.read(cx).surface().get_data("/unread").cloned());
        assert_eq!(text, Some(json!(sealed::act_words::UNARMED)));
        r.wheel(100_000.0);
        assert_eq!(r.gate.cue(), "");
        assert!(!r.has("unread"), "the cue stayed at the end");
        let mut fits = rig(&act_prompt("Table for two at 8?", true), TALL, cx);
        assert!(!fits.has("unread"));
        let mut other = rig(&act_prompt(&long_text(), false), LAPTOP, cx);
        assert!(!other.has("unread"));
    }

    /// 4: Deny counts at any moment: by its button and by Escape, before
    /// the end was shown and before the prompt is armed.
    #[gpui::test]
    fn deny_never_waits(cx: &mut TestAppContext) {
        let mut r = rig(&act_prompt(&long_text(), true), LAPTOP, cx);
        SHOWN.with(|s| s.set(None));
        assert!(r.gate.held() && !armed());
        assert_eq!(r.click("deny"), Some(AnswerChoice::Deny));
        r.cx.simulate_keystrokes("escape");
        assert_eq!(r.answer(), Some(AnswerChoice::Deny));
    }

    /// 5: an output that gets too small for the body holds Allow once
    /// again until the person scrolls to the end, from a body that fitted
    /// and from one read to its end; where the new layout puts the end in
    /// view by itself, the person's wheel still has to say so.
    #[gpui::test]
    fn a_resize_that_unfits_the_body_holds_again(cx: &mut TestAppContext) {
        let text = (1..=8).map(|i| format!("Line {i}")).collect::<Vec<_>>().join("\n");
        let mut r = rig(&act_prompt(&text, true), TALL, cx);
        assert!(!r.gate.held(), "it fits {TALL:?}");
        r.resize((1280.0, 500.0));
        let (card, root) = (r.frame("card"), r.frame("secret"));
        assert_eq!((root.2, root.3), (1280.0, 500.0), "the prompt follows its output");
        assert!(card.1 >= 0.0 && card.1 + card.3 <= 500.0, "the card left the output: {card:?}");
        assert!(r.gate.held());
        assert!(r.has("unread"));
        assert_eq!(r.click("once"), None);
        r.wheel(100_000.0);
        assert!(!r.gate.held());
        // Read to its end, then another size it does not fit either.
        r.resize((1280.0, 520.0));
        assert!(r.gate.held(), "what was read in another layout still counts");
        assert_eq!(r.click("once"), None);
        r.wheel(100_000.0);
        assert!(!r.gate.held());
        r.time_passes();
        assert_eq!(r.click("once"), Some(AnswerChoice::Once));
        r.resize(TALL);
        assert!(!r.gate.held(), "it fits again");
    }

    /// 5, 6: a layout that puts the end in view by itself (a clamped
    /// offset) arms nothing; the person's wheel there does, though it
    /// moves nothing.
    #[test]
    fn a_layout_never_stands_in_for_the_person() {
        let mut gate = Gate::new(&act_prompt("x", true));
        let look = |h: f32, viewport, offset| Some(Look { window: (1280.0, h), width: 392.0, viewport, content: 1000.0, offset });
        let t = Instant::now();
        gate.look(look(800.0, 400.0, 0.0), false, t);
        gate.look(look(800.0, 400.0, 600.0), false, t);
        assert!(!gate.held());
        gate.look(look(900.0, 400.0, 600.0), false, t);
        assert!(gate.held(), "the window is new, the layout still the old one");
        gate.look(look(900.0, 500.0, 500.0), false, t);
        gate.look(look(900.0, 500.0, 500.0), false, t);
        assert!(gate.held(), "clamped to the end");
        gate.look(look(900.0, 500.0, 500.0), true, t);
        assert!(!gate.held());
    }

    /// A body without room for one line shows nothing, however it scrolls;
    /// one partly outside the window is not shown either.
    #[test]
    fn a_body_out_of_sight_is_never_shown() {
        let mut gate = Gate::new(&act_prompt("x", true));
        let look = |offset| Some(Look { window: LAPTOP, width: 392.0, viewport: 10.0, content: 100.0, offset });
        let t = Instant::now();
        gate.look(look(0.0), false, t);
        gate.look(look(90.0), true, t);
        assert!(gate.held());
        gate.look(Some(Look { window: LAPTOP, width: 392.0, viewport: 100.0, content: 100.0, offset: 0.0 }), false, t);
        assert!(!gate.held());
        gate.look(None, true, t);
        assert!(gate.held());
    }

    /// 6: only the person's input moves the body: the request has no field
    /// for it, new data and a new size do not arm it, and nothing in this
    /// binary or the document scrolls.
    #[gpui::test]
    fn only_the_person_scrolls_the_body(cx: &mut TestAppContext) {
        let frame: Value = serde_json::from_slice(&act_frame(&long_text(), true)).unwrap();
        assert!(ShownPrompt::from_frame(&serde_json::to_vec(&frame).unwrap()).is_ok());
        for key in ["scroll", "offset", "held", "unread"] {
            let mut forged = frame.clone();
            forged[key] = json!(100_000);
            assert!(ShownPrompt::from_frame(&serde_json::to_vec(&forged).unwrap()).is_err(), "the request takes {key}");
            let mut forged = frame.clone();
            forged["prompt"]["subject"]["act"][key] = json!(100_000);
            assert!(ShownPrompt::from_frame(&serde_json::to_vec(&forged).unwrap()).is_err(), "the action takes {key}");
        }
        let mut r = rig(&act_prompt(&long_text(), true), LAPTOP, cx);
        for _ in 0..5 {
            r.settle();
        }
        r.resize((1280.0, 700.0));
        assert_eq!(r.extent().0, 0.0);
        assert!(r.gate.held());
        // A wheel beside the body is no scroll of it.
        let (x, y, _, _) = r.frame("card");
        r.cx.simulate_event(ScrollEvent { position: point(px(x - 50.0), px(y + 50.0)), delta: ScrollDelta::Pixels(point(px(0.0), px(-900.0))), ..Default::default() });
        r.settle();
        assert_eq!(r.extent().0, 0.0);
        assert!(r.gate.held());

        let here = include_str!("secret.rs").split("#[cfg(test)]").next().unwrap();
        for (file, code) in [("secret.rs", here), ("main.rs", include_str!("main.rs"))] {
            for word in ["scroll_to", "ScrollIntoView", "ScrollToIndex", "scroll_into_view", "surface_mut"] {
                assert!(!code.contains(word), "{file} scrolls with {word}");
            }
        }
        let document: Value = serde_json::from_str(SECRET).unwrap();
        let tree = document["root"].to_string();
        assert_eq!(tree.matches("\"@call\":\"sealed_").count(), tree.matches("\"@call\":\"sealed_answer\"").count());
        for word in ["scroll", "follow"] {
            assert!(!tree.contains(word), "the document has {word}");
        }
    }

    /// #359's review: a resize moves the buttons, so every approval prompt
    /// arms again: a click right after it is ignored, a pointer event
    /// without a move arms nothing, and after 700 ms a real move and a new
    /// click count. For a secret use and for a per-call action that fits.
    #[gpui::test]
    fn a_resize_arms_every_prompt_again(cx: &mut TestAppContext) {
        for prompt in [self::prompt(session(), Destination::Pipe), act_prompt("Table for two at 8?", true)] {
            let mut r = rig(&prompt, TALL, cx);
            assert!(!r.gate.held(), "it fits");
            assert_eq!(r.click("once"), Some(AnswerChoice::Once), "armed before the resize");
            r.resize((1280.0, 1300.0));
            assert!(SHOWN.with(Cell::get).is_none_or(|s| s.elapsed() < ARMED_AFTER), "the count starts over at the new layout");
            assert!(!MOVED.with(Cell::get) && FIRST_AT.with(Cell::get).is_none() && CLICKED.with(Cell::get).is_none());
            assert_eq!(r.click("once"), None, "a click right after the resize");
            // Deny stays immediate.
            assert_eq!(r.click("deny"), Some(AnswerChoice::Deny));
            r.resize((1280.0, 1250.0));
            r.time_passes();
            // A pointer event where the hand already is, then a press: no move.
            let (x, y, w, h) = r.frame("once");
            let at = point(px(x + w / 2.0), px(y + h / 2.0));
            r.cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
            r.cx.simulate_click(at, Modifiers::default());
            assert_eq!(r.answer(), None, "a pointer event without a move armed it");
            // A real move inside the card and a new click.
            assert_eq!(r.click("once"), Some(AnswerChoice::Once));
        }
    }

    /// #403's review: a secret use asked again after outside text holds
    /// Allow once until the whole body (with why) was shown, as a per-call
    /// action does; one without facts does not wait.
    #[gpui::test]
    fn a_use_with_facts_waits_for_the_whole_body(cx: &mut TestAppContext) {
        let mut p = prompt(session(), Destination::Pipe);
        if let ShownSubject::Use { facts, .. } = &mut p.subject {
            *facts = ede_secrets::policy::Facts { sources: (0..8).map(|i| format!("p{i}-wrapper")).collect(), more: 3, marked: false };
        }
        // At 1280x350 the body gets no room for one line: nothing to
        // scroll, so it stays held (fails closed).
        let mut none = rig(&p, TOO_SMALL_AT, cx);
        // On the full layout (#EDE-322: the reduced footer's room is not
        // the body's).
        assert!(none.gate.small, "the body has room for a line at 350: {:?}", none.gate.last);
        none.wheel(100_000.0);
        assert!(none.gate.held());
        assert_eq!(none.click("once"), None, "allowed with no body shown");
        // Why, in the policy's words: nothing to scroll here.
        assert_eq!(none.gate.cue(), sealed::act_words::TOO_SMALL);
        let small = (1280.0, 600.0);
        let mut r = rig(&p, small, cx);
        let (_, viewport, content) = r.extent();
        assert!(content > viewport, "the body is taller than the card: {viewport} of {content}");
        assert!(r.gate.held());
        // #403: while held, every allowing button looks held, Deny does not.
        assert!(r.disabled("once") && r.disabled("session"), "an allowing button looks live while held");
        assert!(!r.disabled("deny"), "deny waits");
        assert_eq!(r.click("once"), None, "allowed with why unseen");
        assert_eq!(r.gate.cue(), sealed::act_words::UNARMED, "room to scroll: the scroll cue");
        r.wheel(100_000.0);
        assert!(!r.gate.held());
        assert!(!r.disabled("once") && !r.disabled("session"), "an allowing button stays greyed after the end");
        assert!(!r.disabled("deny"));
        // A session's use offers no Allow always: its binding is the check.
        let document: Value = serde_json::from_str(SECRET).unwrap();
        let mut bound = Vec::new();
        fn walk(n: &Value, bound: &mut Vec<(String, Value)>) {
            if let (Some(id), Some(_)) = (n["id"].as_str(), n.get("component")) {
                bound.push((id.to_string(), n["props"]["disabled"].clone()));
            }
            let kids: Vec<&Value> = match n {
                Value::Object(o) => o.values().collect(),
                Value::Array(a) => a.iter().collect(),
                _ => Vec::new(),
            };
            for c in kids {
                walk(c, bound);
            }
        }
        walk(&document["root"], &mut bound);
        let of = |id: &str| bound.iter().find(|(i, _)| i == id).unwrap_or_else(|| panic!("{id} in SECRET")).1.clone();
        for id in ["once", "session", "standing", "accept"] {
            assert_eq!(of(id), json!({ "@path": "/held" }), "{id} is not held with the others");
        }
        assert_eq!(of("deny"), Value::Null, "deny is bound to wait");
        assert_eq!(r.click("once"), Some(AnswerChoice::Once));
        let mut plain = rig(&prompt(session(), Destination::Pipe), small, cx);
        assert!(!plain.gate.held(), "nothing read, nothing to wait for");
        assert_eq!(plain.click("once"), Some(AnswerChoice::Once));
    }

    /// The ask-again use of [`a_use_with_facts_waits_for_the_whole_body`].
    fn reask() -> ShownPrompt {
        let mut p = prompt(session(), Destination::Pipe);
        if let ShownSubject::Use { facts, .. } = &mut p.subject {
            *facts = ede_secrets::policy::Facts { sources: (0..8).map(|i| format!("p{i}-wrapper")).collect(), more: 3, marked: false };
        }
        p
    }

    /// #403's read: at 1280x350 the two-sentence too-small cue never pushes
    /// Deny off the card or the output, and Deny still answers.
    #[gpui::test]
    fn too_small_keeps_deny_on_the_card_and_the_output(cx: &mut TestAppContext) {
        let mut none = rig(&reask(), TOO_SMALL_AT, cx);
        assert_eq!(none.gate.cue(), sealed::act_words::TOO_SMALL);
        let (cx0, cy0, cw, ch) = none.frame("card");
        for id in ["deny", "once", "session"] {
            eprintln!("at 350: {id} disabled={} frame={:?} card={:?}", none.disabled(id), none.frame(id), (cx0, cy0, cw, ch));
        }
        let (x, y, w, h) = none.frame("deny");
        assert!(x >= cx0 && y >= cy0 && x + w <= cx0 + cw && y + h <= cy0 + ch, "deny {:?} leaves the card {:?}", (x, y, w, h), (cx0, cy0, cw, ch));
        assert!(x >= 0.0 && y >= 0.0 && x + w <= TOO_SMALL_AT.0 && y + h <= TOO_SMALL_AT.1, "deny {:?} leaves the 1280x350 output", (x, y, w, h));
        assert_eq!(none.click("deny"), Some(AnswerChoice::Deny), "deny at 350");
    }

    /// #403: at 1280x350 a waiting prompt's body (under its cue) has no
    /// room for one line: it says the screen is too small; every allowing
    /// button looks held and Deny does not. #EDE-322: with the chord's two
    /// lines counted a plain use has no room for one line at 350 either
    /// (the price, on #EDE-316): held, drawn with the reduced footer, Deny
    /// on the card ([`too_small_keeps_deny_on_the_card_and_the_output`]).
    #[gpui::test]
    fn too_small_holds_every_prompt_and_greys_every_allowing_button(cx: &mut TestAppContext) {
        let mut plain = rig(&prompt(session(), Destination::Pipe), TOO_SMALL_AT, cx);
        assert!(plain.gate.held() && plain.gate.reduced, "a plain use at 350: {:?}", plain.gate.last);
        assert_eq!(plain.click("deny"), Some(AnswerChoice::Deny), "plain: deny at 350");
        for (name, p) in [("reask", reask())] {
            let mut none = rig(&p, TOO_SMALL_AT, cx);
            for id in ["deny", "once", "session"] {
                eprintln!("{name} at 350: {id} disabled={} frame={:?}", none.disabled(id), none.frame(id));
            }
            eprintln!("{name} at 350: body {:?} card {:?}", none.extent(), none.frame("card"));
            assert!(none.gate.held(), "{name} at 350 is not held");
            assert_eq!(none.gate.cue(), sealed::act_words::TOO_SMALL, "{name}");
            assert!(none.disabled("once"), "{name}: Allow once looks live at 350");
            assert!(none.disabled("session"), "{name}: Allow for this session looks live at 350");
            assert!(!none.disabled("deny"), "{name}: deny looks held at 350");
            assert_eq!(none.click("once"), None, "{name}: allowed with nothing shown");
            assert_eq!(none.click("deny"), Some(AnswerChoice::Deny), "{name}: deny at 350");
        }
        let mut plain = rig(&prompt(session(), Destination::Pipe), LAPTOP, cx);
        assert!(!plain.gate.held(), "a plain use with room holds");
        assert_eq!(plain.click("once"), Some(AnswerChoice::Once));
    }

    /// #EDE-322 (413560c9's rule, 3f53d17b's re-measure): too small is a
    /// function of the window's size alone, worked out on the FULL layout
    /// (the arm's two lines counted) whatever was drawn before: a prompt
    /// opened fresh at a height, one swept down from 800 and one swept up
    /// from 280 decide the same at every height, and the footer is drawn
    /// reduced exactly while too small, steady over more looks. Prints the
    /// limits (the first height up from 280 that is not too small).
    #[gpui::test]
    fn too_small_depends_on_the_window_alone(cx: &mut TestAppContext) {
        let heights: Vec<u32> = (280..=440).step_by(5).collect();
        for (name, p) in [("plain", prompt(session(), Destination::Pipe)), ("reask", reask())] {
            let mut fresh = Vec::new();
            for &h in &heights {
                let r = rig(&p, (1280.0, h as f32), cx);
                fresh.push(r.gate.too_small());
            }
            for (way, sweep) in [("down", heights.iter().rev().copied().collect::<Vec<_>>()), ("up", heights.clone())] {
                let mut r = rig(&p, if way == "down" { LAPTOP } else { (1280.0, 280.0) }, cx);
                for h in sweep {
                    r.resize((1280.0, h as f32));
                    let now = (r.gate.too_small(), r.gate.reduced);
                    assert_eq!(now.0, now.1, "{name} {way} at {h}: reduced={} while too small={}", now.1, now.0);
                    let i = heights.iter().position(|x| *x == h).unwrap();
                    assert_eq!(now.0, fresh[i], "{name} {way} at {h}: too small={} but {} opened fresh", now.0, fresh[i]);
                    for _ in 0..3 {
                        r.settle();
                        assert_eq!((r.gate.too_small(), r.gate.reduced), now, "{name} {way} at {h}: flipped between full and reduced");
                    }
                }
            }
            let limit = heights.iter().zip(&fresh).find(|(_, small)| !**small).map(|(h, _)| *h);
            eprintln!("{name}: too small below {limit:?} (5 px steps)");
            assert!(fresh.windows(2).all(|w| w[0] || !w[1]), "{name}: too small again above a height that was not: {fresh:?}");
        }
    }

    /// The constants [`full_body_room`] counts with are the drawn ones: the
    /// card's padding and border under the footer, and the scroll cue's room.
    #[gpui::test]
    fn the_full_layouts_numbers_are_the_drawn_ones(cx: &mut TestAppContext) {
        let mut r = rig(&act_prompt(&long_text(), true), LAPTOP, cx);
        assert_eq!(r.gate.cue(), sealed::act_words::UNARMED);
        let (card, footer, unread, actions) = (r.frame("card"), r.frame("footer"), r.frame("unread"), r.frame("actions"));
        assert!((card.1 + card.3 - (footer.1 + footer.3) - CARD_BOTTOM).abs() < 0.5, "the card under its footer: {card:?} {footer:?}");
        assert!((actions.1 - unread.1 - CUE_ROOM).abs() < 0.5, "the scroll cue's room: {unread:?} {actions:?}");
        assert!((card.3 - (LAPTOP.1 - 2.0 * WINDOW_PAD)).abs() < 0.5, "the card at its cap: {card:?}");
    }

    /// #EDE-322 (413560c9's rule with #442): a prompt arms only when its
    /// header, its body as drawn and its footer as drawn each lie wholly
    /// inside the window: whenever it is not held, all three are.
    #[gpui::test]
    fn it_arms_only_with_header_body_and_footer_wholly_shown(cx: &mut TestAppContext) {
        for (name, p) in [("plain", prompt(session(), Destination::Pipe)), ("act", act_prompt(&long_text(), false))] {
            let mut armed = 0;
            for h in (280..=800).step_by(20) {
                let window = (1280.0, h as f32);
                let mut r = rig(&p, window, cx);
                if r.gate.held() {
                    continue;
                }
                armed += 1;
                let parts = ["header", "body", "footer"].map(|id| Some(r.frame(id)));
                assert!(wholly_shown(window, &parts), "{name} at {h}: not held with a part cut: {parts:?}");
            }
            assert!(armed > 0, "{name}: never armed between 280 and 800");
        }
    }

    /// The lead's fail-closed check: at 1280x300 header, gaps and footer no
    /// longer fit. Every prompt is held, a plain use too: no allowing press
    /// counts, whatever is drawn or cut; an allowing button drawn (partly)
    /// outside the card is disabled; Escape answers Deny, and so does the
    /// Deny button if it is drawn.
    #[gpui::test]
    fn too_small_for_the_card_fails_closed(cx: &mut TestAppContext) {
        let tiny = (1280.0, 300.0);
        for (name, p) in [("plain", prompt(session(), Destination::Pipe)), ("reask", reask())] {
            let mut r = rig(&p, tiny, cx);
            let card = r.frame("card");
            let (header, footer) = (r.frame("header"), r.frame("footer"));
            eprintln!("{name} at 300: held={} unseen={} last={:?} card={card:?} header={header:?} footer={footer:?}", r.gate.held(), r.gate.unseen, r.gate.last);
            for id in ["deny", "once", "session"] {
                eprintln!("{name} at 300: {id} disabled={} frame={:?}", r.disabled(id), r.frame(id));
            }
            assert!(r.gate.held(), "{name} at 300 is not held");
            CLICKED.with(|c| c.set(Some(Instant::now())));
            for choice in [AnswerChoice::Once, AnswerChoice::Session, AnswerChoice::Standing, AnswerChoice::Accept] {
                assert!(!counts(choice, &r.gate), "{name}: {choice:?} counts at 300");
            }
            for id in ["once", "session"] {
                assert!(r.disabled(id), "{name}: {id} is live at 300");
            }
            let (x, y, w, h) = r.frame("once");
            if y + h / 2.0 < tiny.1 && x + w / 2.0 < tiny.0 {
                assert_eq!(r.click("once"), None, "{name}: Allow once answered at 300");
            }
            r.cx.simulate_keystrokes("escape");
            assert_eq!(r.answer(), Some(AnswerChoice::Deny), "{name}: Escape at 300");
            let (_, y, _, h) = r.frame("deny");
            if y + h / 2.0 < tiny.1 {
                assert_eq!(r.click("deny"), Some(AnswerChoice::Deny), "{name}: the Deny button at 300");
            } else {
                eprintln!("{name} at 300: deny is not drawn");
            }
        }
    }

    /// A change of the policy, as the policy shows it.
    fn change_prompt() -> ShownPrompt {
        let subject = PromptSubject::Change { change: Change::SetSetting { scope: Scope::Folder { backend: ede_secrets::adapter::BackendId("vault".into()), path: vec!["Work".into(), "Servers".into()] }, setting: Some(Setting::Ask) }, item: None, readable: None };
        let mut p = Prompt { ticket: TicketId([1; 32]), subject, nonce: Nonce([2; 32]), expires: UnixTime(1), digest: Digest([0; 32]) };
        p.digest = p.compute_digest();
        ShownPrompt::from_frame(&sealed::approve_frame(&p, Some(Position { index: 1, of: 3 }))).unwrap().0
    }

    fn id_of(choice: AnswerChoice) -> String {
        serde_json::to_value(choice).unwrap().as_str().unwrap().to_string()
    }

    /// #403's read: the six-button set cannot occur. No consumer, operation
    /// or action is ever offered both Allow for this session and Allow
    /// always (and a use never Refuse or Accept).
    #[test]
    fn no_prompt_offers_both_session_and_standing() {
        use ede_secrets::policy::{act_choice_offered, choice_offered, Choice, TargetKind};
        let ops = [Operation::UseLogin, Operation::UseTotp, Operation::UsePasskey, Operation::Sign, Operation::Reveal, Operation::GrantCreate, Operation::GrantRevoke];
        for (session, package) in [(true, false), (false, true), (false, false)] {
            for op in ops {
                assert!(!(choice_offered(Choice::Session, op, session, package) && choice_offered(Choice::Standing, op, session, package)), "{op:?} session={session} package={package}");
            }
            for per_call in [false, true] {
                for kind in [TargetKind::Room, TargetKind::Person, TargetKind::Repository, TargetKind::Account, TargetKind::Url, TargetKind::None] {
                    assert!(!act_choice_offered(Choice::Standing, session, per_call, kind), "an action offers Allow always");
                }
            }
        }
        for p in offered_prompts().into_iter().map(|(_, p)| p) {
            let offered = p.offered();
            assert!(!(offered.contains(&AnswerChoice::Session) && offered.contains(&AnswerChoice::Standing)), "{offered:?}");
        }
    }

    /// Every set of buttons the policy offers: a use by a session, a
    /// package and the person; an action per call and not; a change.
    fn offered_prompts() -> Vec<(&'static str, ShownPrompt)> {
        let package = Consumer::from_channel("package", Some("hetzner-wrapper"), Some("aaaa1111")).unwrap();
        let person = Consumer::from_channel("person", None, None).unwrap();
        vec![
            ("use by a session", prompt(session(), Destination::Pipe)),
            ("use by a package", prompt(package, Destination::Fill { space: 2, field: "password".into() })),
            ("use by the person", prompt(person, Destination::Clipboard)),
            ("action per call", act_prompt("Table for two at 8?", true)),
            ("action", act_prompt("Table for two at 8?", false)),
            ("change", change_prompt()),
        ]
    }

    /// #403's read: for each set of buttons the policy offers, held and
    /// not, at 350, 360, 600 and 800, every offered button lies inside the card
    /// and the output, the actions wrapping inside the pinned footer; Deny
    /// or Refuse comes first and is never disabled.
    #[gpui::test]
    fn every_button_lies_inside_the_card_and_the_output(cx: &mut TestAppContext) {
        let all = ["deny", "refuse", "once", "session", "standing", "accept"];
        let mut faults = Vec::new();
        let mut sets = Vec::new();
        for (name, p) in offered_prompts() {
            let offered: Vec<String> = p.offered().into_iter().map(id_of).collect();
            sets.push(offered.clone());
            for (w, h) in [TOO_SMALL_AT, (1280.0, 360.0), (1280.0, 600.0), LAPTOP] {
                for held in [false, true] {
                    let mut r = rig(&p, (w, h), cx);
                    if held && !r.gate.held() {
                        // Held as a waiting prompt is, with the longest cue.
                        let open = &r.open;
                        r.app.update(|cx| {
                            super::super::set(open, "/held", json!(true), cx);
                            super::super::set(open, "/unread", json!(sealed::act_words::TOO_SMALL), cx);
                        });
                        r.settle();
                    }
                    let case = format!("{name} ({}) at {w}x{h}", if held { "held" } else { "as it comes" });
                    let card = r.frame("card");
                    eprintln!("{case}: gate held={} card={card:?} header={:?} body={:?} footer={:?} actions={:?}", r.gate.held(), r.frame("header"), r.extent(), r.frame("footer"), r.frame("actions"));
                    let (cx0, cy0, cw, ch) = card;
                    let shown: Vec<&str> = all.into_iter().filter(|id| r.has(id)).collect();
                    if shown != offered.iter().map(String::as_str).collect::<Vec<_>>() {
                        faults.push(format!("{case}: shows {shown:?}, offered {offered:?}"));
                    }
                    for id in &shown {
                        let (x, y, bw, bh) = r.frame(id);
                        eprintln!("{case}: {id} disabled={} frame={:?}", r.disabled(id), (x, y, bw, bh));
                        if !(x >= cx0 - 0.5 && y >= cy0 - 0.5 && x + bw <= cx0 + cw + 0.5 && y + bh <= cy0 + ch + 0.5) {
                            faults.push(format!("{case}: {id} {:?} leaves the card {card:?}", (x, y, bw, bh)));
                        }
                        if !(x >= -0.5 && y >= -0.5 && x + bw <= w + 0.5 && y + bh <= h + 0.5) {
                            faults.push(format!("{case}: {id} {:?} leaves the output", (x, y, bw, bh)));
                        }
                    }
                    match shown.first() {
                        Some(&first) if first == "deny" || first == "refuse" => {
                            if r.disabled(first) {
                                faults.push(format!("{case}: {first} is disabled"));
                            }
                        }
                        other => faults.push(format!("{case}: {other:?} comes first")),
                    }
                    if held && shown.iter().any(|id| !matches!(*id, "deny" | "refuse") && !r.disabled(id)) {
                        faults.push(format!("{case}: an allowing button looks live while held"));
                    }
                }
            }
        }
        eprintln!("offered sets: {sets:?}");
        assert!(faults.is_empty(), "{}", faults.join("\n"));
    }

    /// #403's read: the prompt counts as unseen (held) when its header or its
    /// footer is cut, not only its body; whatever the layout gives up first.
    #[test]
    fn a_cut_header_or_footer_is_unseen() {
        let window = (1280.0, 600.0);
        let body = Some((390.0, 200.0, 500.0, 100.0));
        let header = Some((390.0, 100.0, 500.0, 84.0));
        let footer = Some((390.0, 312.0, 500.0, 140.0));
        assert!(wholly_shown(window, &[body, header, footer]));
        assert!(!wholly_shown(window, &[body, Some((390.0, -10.0, 500.0, 84.0)), footer]), "header above the window");
        assert!(!wholly_shown(window, &[body, header, Some((390.0, 500.0, 500.0, 140.0))]), "footer below the window");
        assert!(!wholly_shown(window, &[body, header, Some((1000.0, 312.0, 500.0, 140.0))]), "footer past the right edge");
        assert!(!wholly_shown(window, &[body, None, footer]), "a header not laid out");
        assert!(!wholly_shown(window, &[body, Some((390.0, 100.0, 500.0, 0.0)), footer]), "a header of no height");
        assert!(!wholly_shown(window, &[Some((390.0, 200.0, 500.0, 0.0)), header, footer]), "a body of no height");
        // And a gate fed such a look (None) holds every prompt.
        let mut gate = Gate::new(&prompt(session(), Destination::Pipe));
        gate.look(Some(Look { window, width: 500.0, viewport: 100.0, content: 100.0, offset: 0.0 }), false, Instant::now());
        assert!(!gate.held(), "all of it shown");
        gate.unseen = true;
        assert!(gate.held(), "a part cut: held, whatever the prompt");
    }
}
