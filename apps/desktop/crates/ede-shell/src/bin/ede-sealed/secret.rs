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
//!   pointer moved inside it since it showed, the click within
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
//! Exit codes: 0 answered (or the asker went away), 1 cancelled, 3 not
//! started by the compositor, 4 a request it must not show.

use std::{
    cell::Cell,
    os::unix::net::UnixStream,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

use ede_protocol::secret::PromptKind;
use ede_secrets::{
    grants::Holder,
    policy::{shown_text, Change, Destination, DestinationKind, Operation, Readable, Scope, Setting, ShownItem},
    sealed::{self, AnswerChoice, PasswordFrame, Position, PromptAnswer, ShownConsumer, ShownPrompt, ShownSubject},
};
use gpui::App;
use serde_json::{json, Value};

use super::{control, open, run_on, Act, SECRET, SECRET_PASSWORD};

thread_local! {
    static SHOWN: Cell<Option<Instant>> = const { Cell::new(None) };
    static ASKED: Cell<bool> = const { Cell::new(false) };
    static CLICKED: Cell<Option<Instant>> = const { Cell::new(None) };
    static FIRST_AT: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
    static MOVED: Cell<bool> = const { Cell::new(false) };
    /// #EDE-322: the person's own Tab moved the focus, once armed.
    static TABBED: Cell<bool> = const { Cell::new(false) };
    /// #EDE-322: the person's Enter on the focus they moved, once armed.
    static KEYED: Cell<Option<Instant>> = const { Cell::new(None) };
}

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
        window.on_next_frame(|_, _| SHOWN.with(|s| s.set(Some(Instant::now()))));
    }
}

/// A mouse button went down in a sealed surface (the person's: the
/// compositor refuses agents' pointers on it).
pub fn note_click() {
    CLICKED.with(|c| c.set(Some(Instant::now())));
}

/// The pointer is at `at`, `inside` the card or not. The first position
/// is where it already was when the prompt came up (an enter, no move).
pub fn note_move(at: (f32, f32), inside: bool) {
    let first = FIRST_AT.with(|f| {
        let first = f.get();
        if first.is_none() {
            f.set(Some(at));
        }
        first
    });
    if first.is_some_and(|first| first != at) && inside {
        MOVED.with(|m| m.set(true));
    }
}

/// #EDE-322: is this prompt armed? Today: [`ARMED_AFTER`] has passed since
/// it showed. The one place a reserved "arm" key would be required too, if
/// that is decided; clicks and keys both wait for it.
pub fn armed() -> bool {
    SHOWN.with(Cell::get).is_some_and(|shown| shown.elapsed() >= ARMED_AFTER)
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
    let (kind, fd) = match taken {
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
        PromptKind::Approve => approve(stream, app),
        PromptKind::Password => password(stream, app),
    }
}

/// The prompt's keys. Escape sends `escape()`. A press-kind prompt
/// (`press`: consent, the share chooser, the approval; #EDE-322): once
/// [`armed`], the person's Tab and Shift+Tab move the focus (Deny before
/// Allow) and their Enter presses the focused button; Space, and anything
/// before that, reach nothing. A password prompt (`press` = false): Space
/// is typed; Enter and Tab reach nothing.
pub fn guard_keys(cx: &mut App, acts: mpsc::Sender<Act>, escape: fn() -> Act, press: bool) {
    cx.intercept_keystrokes(move |event, _, cx| match event.keystroke.key.as_str() {
        "escape" => {
            let _ = acts.send(escape());
            cx.stop_propagation();
        }
        "tab" if press && armed() => TABBED.with(|t| t.set(true)),
        "enter" if press && armed() && TABBED.with(Cell::get) => KEYED.with(|k| k.set(Some(Instant::now()))),
        "enter" | "tab" => cx.stop_propagation(),
        "space" if press => cx.stop_propagation(),
        _ => {}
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

/// What the compositor knows of the space a fill types into (raw).
pub struct FillTarget {
    pub space: String,
    pub session: String,
    pub window: Option<String>,
}

fn approve(mut stream: UnixStream, app: gpui::Application) {
    let (prompt, position) = ShownPrompt::from_frame(&request(&mut stream)).unwrap_or_else(|why| refused(why));
    let target = match &prompt.subject {
        ShownSubject::Use { destination: Destination::Fill { space, .. }, .. } => match control::with(|c| c.secret_fill_target(*space), || Err(ede_protocol::Error::Protocol("no channel".into()))) {
            Ok((space, session, window)) => Some(FillTarget { space, session, window }),
            // A fill into a space the compositor does not have.
            Err(_) => refused(sealed::Refusal::Inconsistent),
        },
        _ => None,
    };
    let offered = prompt.offered();
    let data = approve_data(&prompt, position, target.as_ref());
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
                // The asker stopped waiting: nobody to answer.
                leave(0);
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
                let answer = PromptAnswer { ticket: prompt.ticket, digest: prompt.compute_digest(), choice };
                let written = serde_json::to_vec(&answer).map_err(std::io::Error::other).and_then(|bytes| sealed::write_frame(&mut writer, &bytes));
                leave(if written.is_ok() { 0 } else { 1 });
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

/// The approval document's data for `prompt`.
pub fn approve_data(prompt: &ShownPrompt, position: Option<Position>, target: Option<&FillTarget>) -> Value {
    let mut lines: Vec<Value> = Vec::new();
    let mut line = |label: &str, value: &str| {
        let id = lines.len().to_string();
        lines.push(json!({"id": id, "label": label, "value": iso(value)}));
    };
    let (who, detail, ask, item, goes_text, readable) = match &prompt.subject {
        ShownSubject::Use { consumer, item, operation, destination, readable, payload_sha256 } => {
            let actor = actor(consumer);
            let (who, detail) = match consumer {
                ShownConsumer::Session { id } => ("Agent session".to_string(), iso(id)),
                ShownConsumer::Package { id, hash } => (iso(id), iso(hash)),
                ShownConsumer::Person => ("You".to_string(), String::new()),
            };
            if let Destination::Fill { field, .. } = destination {
                line("Field", field);
                if let Some(target) = target {
                    // The compositor's texts, through the policy's display rule.
                    line("Space", &shown_text(&target.space).0);
                    line("Its session", &shown_text(&target.session).0);
                    match &target.window {
                        Some(window) => line("Window", &shown_text(window).0),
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
                ("Keys".to_string(), String::new(), "asks to change a setting".to_string(), item.as_ref(), String::new(), String::new())
            }
            Change::CreateStanding { holder, operations, destination, field, .. } => {
                match holder {
                    Holder::AnySession => line("For", "Every agent session"),
                    Holder::Session { id } => line("For the agent session", &id.0),
                    Holder::Package { id, hash } => {
                        line("For the app", id);
                        line("At", hash);
                    }
                    Holder::Person => line("For", "You"),
                }
                let ops: Vec<&str> = operations.iter().map(|o| operation_word(*o)).collect();
                line("Uses", &ops.join(", "));
                if let Some(field) = field {
                    line("Field", field);
                }
                let readable = readable.map(|r| readable_line(r, holder_actor(holder))).unwrap_or_default();
                ("Keys".to_string(), String::new(), "asks to always allow".to_string(), item.as_ref(), goes_kind(*destination).to_string(), readable)
            }
        },
    };
    let offered = prompt.offered();
    let offer = |c: AnswerChoice| offered.contains(&c);
    let position = position.filter(|p| p.of > 1).map(|p| format!("{} of {}", p.index, p.of)).unwrap_or_default();
    let shown_item = |i: Option<&ShownItem>| match i {
        Some(i) => json!({"visible": true, "name": iso(&i.name), "backend": iso(&i.backend_name), "marked": i.marked}),
        None => json!({"visible": false, "name": "", "backend": "", "marked": false}),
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
            item: ShownItem { backend: "vault".into(), backend_name: "Passwords.kdbx".into(), id: "e1".into(), name: "Hetzner".into(), marked: false },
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

    #[test]
    fn the_prompt_says_who_what_which_and_where() {
        let target = FillTarget { space: "space-2".into(), session: "413560c9".into(), window: Some("Hetzner Console \u{2014} Firefox".into()) };
        let data = approve_data(&prompt(session(), Destination::Fill { space: 2, field: "password".into() }), Some(Position { index: 1, of: 3 }), Some(&target));
        assert_eq!(data["who"], "Agent session");
        assert_eq!(data["whoDetail"], iso("413560c9"));
        assert_eq!(data["position"], "1 of 3");
        assert_eq!(data["item"]["backend"], iso("Passwords.kdbx"));
        assert_eq!(data["goes"], "Typed into a window");
        assert_eq!(data["readable"], "The agent will be able to read this value");
        let lines: Vec<(String, String)> = data["lines"].as_array().unwrap().iter().map(|l| (l["label"].as_str().unwrap().into(), l["value"].as_str().unwrap().into())).collect();
        assert_eq!(lines[0], ("Field".into(), iso("password")));
        assert_eq!(lines[1], ("Space".into(), iso("space-2")));
        assert_eq!(lines[3], ("Window".into(), iso("Hetzner Console \u{2014} Firefox")));
        let package = Consumer::from_channel("package", Some("hetzner-wrapper"), Some("aaaa1111")).unwrap();
        let data = approve_data(&prompt(package, Destination::Fill { space: 2, field: "password".into() }), None, None);
        assert_eq!(data["readable"], "The app will be able to read this value");
        assert_eq!(data["offer"]["standing"], true);
        assert_eq!(data["offer"]["session"], false);
    }

    #[test]
    fn a_long_run_wraps_and_shows_nothing_more() {
        let hash = "ab12".repeat(16);
        let shown = iso(&hash);
        assert_eq!(shown.matches('\u{200b}').count(), 3);
        assert_eq!(shown.replace(['\u{200b}', '\u{2066}', '\u{2069}'], ""), hash);
        assert_eq!(iso("Hetzner Console"), "\u{2066}Hetzner Console\u{2069}");
    }

    #[test]
    fn a_window_title_runs_through_the_display_rule() {
        let target = FillTarget { space: "space-2".into(), session: "s".into(), window: Some("Bank\u{2028}Allow always".into()) };
        let data = approve_data(&prompt(session(), Destination::Fill { space: 2, field: "password".into() }), None, Some(&target));
        assert_eq!(data["lines"][3]["value"], iso("Bank\\u{2028}Allow always"));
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
            assert!(s.set_nested(tree).issues.is_empty());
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
        let mut app = surface(SECRET, approve_data(&prompt(package, Destination::Pipe), None, None));
        assert_eq!(press(&mut app, "standing").as_deref(), Some("standing"));
        assert!(app.index_of("session").is_none());
        let password = surface(SECRET_PASSWORD, password_data(&PasswordFrame { ticket: TicketId([3; 32]), file: "Passwords.kdbx".into(), copies: 2 }));
        assert!(password.index_of("merge").is_some());
    }
}
