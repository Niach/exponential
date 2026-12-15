//! #EDE-316: `exponential-sealed secret`, the secret manager's sealed
//! prompts (`apps/ede/sealed/secret.json`, `secret-password.json`).
//!
//! Shown only when the compositor started this process for the
//! `exponential-secrets` service: the request comes over the socket the
//! compositor hands to `take_secret_request` on the channel it started
//! this process with (fd 3). Without that channel, or with one the
//! compositor did not make for a secret prompt, nothing shows and the
//! process exits 3. The request and the answer never pass argv, the
//! environment, stdout or a file (`ede_protocol::secret`).
//!
//! What no other process of the person reaches here:
//!
//! - its memory, descriptors and `/proc` files: `PR_SET_DUMPABLE 0` is the
//!   first thing `main` does in this mode, and no crash monitor runs;
//! - its widgets: no AccessKit adapter (`Application::new_inaccessible`),
//!   so nothing on the accessibility bus reads its text or presses a
//!   button by `DoAction`;
//! - an allowing press by anything but the person's hands: an app-wide
//!   keystroke interceptor ([`guard_keys`], ahead of every binding) lets
//!   Tab, Shift+Tab and Enter through only once the prompt is armed
//!   ([`armed`]) and Enter only after the person's own Tab moved the focus
//!   (nothing is focused when it appears); Space never; Escape denies or
//!   cancels. An allowing press counts only within [`CLICK_COUNTS`] of the
//!   person's click or such an Enter ([`answered_by_person`]). The
//!   compositor refuses driven input on it and drops virtual devices'
//!   events while it is up, so both come from real hardware (#EDE-322).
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

use ede_protocol::secret::{self, Answer, Approve, Choice, ConsumerKind, Destination, Password, PromptKind};
use gpui::App;
use serde_json::{json, Value};

use super::{control, open, run_on, Act, SECRET, SECRET_PASSWORD};

thread_local! {
    static CLICKED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// When the prompt drew its first frame ([`note_drawn`]).
    static OPENED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The person's own Tab moved the focus, once armed.
    static TABBED: Cell<bool> = const { Cell::new(false) };
    /// The person's Enter on the focus they moved, once armed.
    static KEYED: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// #EDE-322: how long after it opens a press-kind prompt takes no Tab or
/// Enter (someone typing when it appears must not Tab+Enter into Allow).
/// The click's arming delay (#253) is to be this same constant.
pub const ARMING: Duration = Duration::from_millis(700);

/// The prompt drew its first frame: the arming delay starts. (#253's
/// rework has its own `note_drawn`; one of the two goes at the merge.)
pub fn note_drawn() {
    OPENED.with(|o| {
        if o.get().is_none() {
            o.set(Some(Instant::now()));
        }
    });
}

pub fn drawn() -> bool {
    OPENED.with(|o| o.get().is_some())
}

/// Is this prompt armed? Today: [`ARMING`] has passed since it opened. The
/// one place a reserved "arm" key would be required too, if decided.
pub fn armed() -> bool {
    OPENED.with(|o| o.get().is_some_and(|at| at.elapsed() >= ARMING))
}

/// An allowing press is the person's: right after their click, or after
/// their Enter on a focus they moved with their own Tab.
pub fn answered_by_person() -> bool {
    clicked_lately() || KEYED.with(|k| k.get().is_some_and(|at| at.elapsed() < CLICK_COUNTS))
}

/// An allowing press counts only this soon after the person's click.
pub const CLICK_COUNTS: Duration = Duration::from_millis(1500);

/// A mouse button went down in a sealed surface (the person's: the
/// compositor refuses agents' pointers on it).
pub fn note_click() {
    CLICKED.with(|c| c.set(Some(Instant::now())));
}

pub fn clicked_lately() -> bool {
    CLICKED.with(|c| c.get().is_some_and(|at| at.elapsed() < CLICK_COUNTS))
}

/// Ends the prompt at once: what is queued for GlitchTip goes first, then
/// `_exit` (no exit handlers or thread-local destructors run under gpui's
/// borrowed state; a plain `exit` from inside it aborted on one).
pub fn leave(code: i32) -> ! {
    ede_observability::flush();
    // Safety: ends this process; nothing after it runs.
    unsafe { libc::_exit(code) }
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
    let app = gpui::Application::new_inaccessible(gpui_platform::current_platform(false));
    match kind {
        PromptKind::Approve => approve(stream, app),
        PromptKind::Password => password(stream, app),
    }
}

/// The prompt's keys. Escape sends `escape()`. A press-kind prompt
/// (`press`: consent, the share chooser, the approval; #EDE-322): once
/// [`armed`], the person's Tab and Shift+Tab move the focus (Deny before
/// Allow) and their Enter presses the focused button; Space and anything
/// before that reach nothing. A password prompt (`press` = false): Space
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

fn deny() -> Act {
    Act::Call { name: "sealed_answer".into(), args: json!({"choice": "deny"}) }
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
fn request<T: serde::de::DeserializeOwned>(stream: &mut UnixStream) -> T {
    match secret::read_frame(stream) {
        Ok(Some(bytes)) => match serde_json::from_slice::<T>(&bytes) {
            Ok(request) => request,
            Err(_) => {
                eprintln!("exponential-sealed secret: a request it cannot read; nothing is shown");
                leave(4);
            }
        },
        // The asker went before it asked.
        _ => leave(0),
    }
}

fn approve(mut stream: UnixStream, app: gpui::Application) {
    let request: Approve = request(&mut stream);
    if let Some(why) = request.refused() {
        tracing::error!("a secret request was refused before anything showed");
        eprintln!("exponential-sealed secret: a request it must not show: {why}");
        leave(4);
    }
    let gone = Arc::new(AtomicBool::new(false));
    match stream.try_clone() {
        Ok(reader) => watch_gone(reader, gone.clone()),
        Err(_) => leave(3),
    }
    let mut writer = stream;
    run_on(app, move |cx| {
        let (acts_tx, acts) = mpsc::channel::<Act>();
        guard_keys(cx, acts_tx.clone(), deny, true);
        let Some(_open) = open(SECRET, approve_data(&request), acts_tx, None, cx) else { leave(1) };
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
                let choice = serde_json::from_value::<Choice>(args["choice"].clone()).unwrap_or(Choice::Deny);
                if !choice.offered(&request) {
                    continue;
                }
                if choice != Choice::Deny && !answered_by_person() {
                    tracing::warn!("an allowing press without the person's click or keys was ignored");
                    continue;
                }
                let answer = Answer { ticket: request.ticket.clone(), digest: secret::digest(&request), choice };
                let written = secret::write_json(&mut writer, &answer);
                leave(if written.is_ok() { 0 } else { 1 });
            }
            cx.background_executor().timer(Duration::from_millis(50)).await;
        })
        .detach();
    });
}

fn password(mut stream: UnixStream, app: gpui::Application) {
    let request: Password = request(&mut stream);
    if request.ticket.is_empty() {
        eprintln!("exponential-sealed secret: a request it cannot read; nothing is shown");
        leave(4);
    }
    let gone = Arc::new(AtomicBool::new(false));
    match stream.try_clone() {
        Ok(reader) => watch_gone(reader, gone.clone()),
        Err(_) => leave(3),
    }
    let mut writer = stream;
    run_on(app, move |cx| {
        let (acts_tx, acts) = mpsc::channel::<Act>();
        guard_keys(cx, acts_tx.clone(), cancel, false);
        let Some(open) = open(SECRET_PASSWORD, json!({"file": shown(&request.file, 80)}), acts_tx, None, cx) else { leave(1) };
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
                        if !clicked_lately() {
                            wipe(typed);
                            tracing::warn!("a merge press without the person's click was ignored");
                            continue;
                        }
                        let Value::String(typed) = typed else { continue };
                        let mut bytes = typed.into_bytes();
                        let written = secret::write_frame(&mut writer, &bytes);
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

/// Zeroes every string in `value` before it is freed.
fn wipe(value: Value) {
    match value {
        Value::String(s) => s.into_bytes().fill(0),
        Value::Array(items) => items.into_iter().for_each(wipe),
        Value::Object(map) => map.into_iter().for_each(|(_, v)| wipe(v)),
        _ => {}
    }
}

/// `text` as one line the prompt may show: no control characters, no
/// bidirectional or invisible formatting, at most `max` characters.
pub fn shown(text: &str, max: usize) -> String {
    let hidden = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{061c}' | '\u{180e}');
    let clean: Vec<char> = text.chars().map(|c| if c == '\n' || c == '\t' { ' ' } else { c }).filter(|c| !hidden(*c)).collect();
    if clean.len() <= max {
        return clean.into_iter().collect();
    }
    clean[..max.saturating_sub(1)].iter().chain(['…'].iter()).collect()
}

/// The approval document's data for `request`.
pub fn approve_data(request: &Approve) -> Value {
    let kind = match request.consumer.kind {
        ConsumerKind::Session => "Agent session",
        ConsumerKind::Package => "App",
        ConsumerKind::Person => "You",
    };
    let destination = match (&request.destination, request.consumer.kind) {
        (Destination::Agent, ConsumerKind::Session) => "To the agent".to_string(),
        (Destination::Agent, ConsumerKind::Package) => "To the app".to_string(),
        (Destination::Agent, ConsumerKind::Person) => "To you".to_string(),
        (Destination::Space { space }, _) => format!("Typed into a window in space {space}"),
        (Destination::Clipboard, _) => "To the clipboard".to_string(),
    };
    let position = request.position.filter(|p| p.of > 1).map(|p| format!("{} of {}", p.index, p.of)).unwrap_or_default();
    let covers: Vec<Value> = request
        .standing
        .iter()
        .flatten()
        .enumerate()
        .map(|(i, c)| {
            let name = shown(&c.item.name, 60);
            let label = match &c.slot {
                Some(slot) => format!("{name} ({})", shown(slot, 30)),
                None => name,
            };
            json!({"id": i.to_string(), "label": label, "backend": shown(&c.item.backend, 40)})
        })
        .collect();
    json!({
        "consumer": shown(&request.consumer.name, 60),
        "consumerKind": kind,
        "position": position,
        "operation": shown(&request.operation, 240),
        "itemName": request.item.as_ref().map(|i| shown(&i.name, 60)).unwrap_or_default(),
        "itemBackend": request.item.as_ref().map(|i| shown(&i.backend, 40)).unwrap_or_default(),
        "standing": request.is_standing(),
        "covers": covers,
        "destination": destination,
        "readable": request.readable,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ede_protocol::secret::{Consumer, Covered, Item, Position};

    pub fn request() -> Approve {
        Approve {
            ticket: "t-1".into(),
            digest: String::new(),
            consumer: Consumer { kind: ConsumerKind::Session, name: "Fix the login flow".into() },
            operation: "Read the password \"Hetzner\"".into(),
            item: Some(Item { name: "Hetzner".into(), backend: "Passwords.kdbx".into() }),
            destination: Destination::Space { space: 2 },
            readable: true,
            standing: None,
            position: Some(Position { index: 1, of: 3 }),
        }
        .sealed()
    }

    #[test]
    fn a_name_cannot_write_its_own_lines_into_the_prompt() {
        assert_eq!(shown("Fix\nthe\u{202e}nigol\u{2066} flow\u{200b}", 60), "Fix thenigol flow");
        assert_eq!(shown(&"a".repeat(70), 60).chars().count(), 60);
        assert!(shown(&"a".repeat(70), 60).ends_with('…'));
    }

    #[test]
    fn the_prompt_says_who_what_which_and_where() {
        let data = approve_data(&request());
        assert_eq!(data["consumer"], "Fix the login flow");
        assert_eq!(data["consumerKind"], "Agent session");
        assert_eq!(data["position"], "1 of 3");
        assert_eq!(data["itemBackend"], "Passwords.kdbx");
        assert_eq!(data["destination"], "Typed into a window in space 2");
        assert_eq!(data["readable"], true);
        assert_eq!(data["standing"], false);
        let standing = Approve { item: None, standing: Some(vec![Covered { slot: Some("login".into()), item: Item { name: "Hetzner".into(), backend: "Passwords.kdbx".into() } }]), position: None, ..request() }.sealed();
        let data = approve_data(&standing);
        assert_eq!(data["standing"], true);
        assert_eq!(data["position"], "");
        assert_eq!(data["covers"][0]["label"], "Hetzner (login)");
    }

    /// The documents as eUI lays them out: a use offers Deny, Allow once
    /// and Allow for this session; a standing grant Deny and Allow always;
    /// each button answers its own choice.
    #[test]
    fn each_variant_offers_its_buttons_and_each_answers_its_choice() {
        use eui_core::{
            measure::FixedMeasure,
            surface::{OutEvent, Surface, SurfaceOptions},
            NestedNode,
        };
        let surface = |data: Value| {
            let parsed: Value = serde_json::from_str(SECRET).expect("the approval prompt");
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
        let mut use_ = surface(approve_data(&request()));
        for (id, choice) in [("deny", "deny"), ("once", "once"), ("session", "session")] {
            assert_eq!(press(&mut use_, id).as_deref(), Some(choice));
        }
        assert!(use_.index_of("always").is_none(), "no Allow always on a use");
        let standing = Approve { item: None, standing: Some(vec![Covered { slot: None, item: Item { name: "work".into(), backend: "GnuPG".into() } }]), ..request() }.sealed();
        let mut standing = surface(approve_data(&standing));
        assert_eq!(press(&mut standing, "always").as_deref(), Some("always"));
        assert_eq!(press(&mut standing, "deny").as_deref(), Some("deny"));
        for id in ["once", "session"] {
            assert!(standing.index_of(id).is_none(), "no {id} on a standing grant");
        }
    }
}
