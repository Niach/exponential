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

use super::{control, keys, open, run_on, Act, SECRET, SECRET_PASSWORD};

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
fn clicked_by_person() -> bool {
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
    KEYED.with(Cell::get).is_some_and(|at| at.elapsed() < CLICK_COUNTS) || clicked_by_person()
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
                let _ = acts.send(escape());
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
        Ok(None) => leave(0),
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
    run_on(app, move |cx| {
        let (acts_tx, acts) = mpsc::channel::<Act>();
        guard_keys(cx, acts_tx.clone(), decline, true);
        let Some(_open) = open(SECRET, data, acts_tx, None, cx) else { leave(1) };
        tracing::info!("a secret request shows");
        cx.spawn(async move |cx| loop {
            if gone.load(Ordering::SeqCst) {
                // The asker stopped waiting (its timeout): nobody to
                // answer; #EDE-322 (K2 rule 4): an unanswered approval.
                leave(1);
            }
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
                if !choice.declines() && !answered_by_person() {
                    tracing::warn!("an allowing press before the prompt was armed, or without the person's click, was ignored");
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
                leave(0);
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
    let mut lines: Vec<Value> = Vec::new();
    // An empty value = the app set none: said by the mark, never by a
    // value an app could set as well.
    let mut line = |label: &str, value: &str| {
        let id = lines.len().to_string();
        let (value, mark) = if value.is_empty() { (String::new(), "None set".to_string()) } else { (iso(value), mark_of(value)) };
        lines.push(json!({"id": id, "label": label, "value": value, "mark": mark}));
    };
    let (who, detail, ask, item, goes_text, readable) = match &prompt.subject {
        ShownSubject::Use { consumer, item, operation, destination, readable, payload_sha256 } => {
            let actor = actor(consumer);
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
}
