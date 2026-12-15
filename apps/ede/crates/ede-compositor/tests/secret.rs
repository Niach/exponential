//! #EDE-316: the secret manager's sealed prompts. Who may raise one (only
//! the `exponential-secrets` helper's own channel), and the real
//! `exponential-sealed secret` against the headless compositor: it shows
//! only when the compositor started it, its answer goes back only over the
//! socket the compositor made, nothing but the person's own click allows,
//! and nothing captures it or types into it.
//!
//! The asker is this test binary itself, started by the compositor as the
//! `exponential-secrets` helper (the test [`asker`], what `EDE_SECRET_ASKER`
//! tells it to do): the reference asker, never shipped. The prompt tests
//! need the built binary and run one at a time:
//! `EDE_SEALED_BIN=<path> cargo test -p ede-compositor --test secret -- --ignored --test-threads=1`
//! (`EDE_PICTURES=<dir>` writes the pictures of each state).

mod common;

use std::{
    io::Write,
    os::unix::{fs::DirBuilderExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

use common::Session;
use ede_compositor::{
    backend::headless::{Frame, Harness},
    helpers::{Channel, Spec},
    Config,
};
use ede_protocol::{
    secret::{self, Answer, Approve, Consumer, ConsumerKind, Covered, Destination, Item, Password, Position, PromptKind, ASKER},
    Capability, Error, ErrorCode, InputEvent, SessionId,
};
use smithay::backend::input::{ButtonState, KeyState};

/// Each prompt test points `XDG_RUNTIME_DIR` at a directory of its own.
static ENV: Mutex<()> = Mutex::new(());

// evdev codes (a client's wl_keyboard sees these; the seat takes +8).
const KEY_ESC: u32 = 1;
const KEY_1: u32 = 2;
const KEY_MINUS: u32 = 12;
const KEY_TAB: u32 = 15;
const KEY_E: u32 = 18;
const KEY_ENTER: u32 = 28;
const KEY_A: u32 = 30;
const KEY_F: u32 = 33;
const KEY_K: u32 = 37;
const KEY_SPACE: u32 = 57;
const BTN_LEFT: u32 = 0x110;
const BLACK: u32 = 0xff00_0000;

fn code(e: Error) -> ErrorCode {
    match e {
        Error::Failed(f) => f.code,
        other => panic!("expected a failure, got {other}"),
    }
}

fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ok() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What the asker does, as `EDE_SECRET_ASKER` says it.
#[derive(serde::Serialize, serde::Deserialize)]
struct Plan {
    mode: String,
    #[serde(default)]
    requests: Vec<Approve>,
    #[serde(default)]
    file: String,
    out: PathBuf,
}

/// The reference asker: run by the compositor as its `exponential-secrets`
/// helper (fd 3 = the channel it was started with). Writes what happened
/// to `out`, one line each, then waits for the compositor to end it.
#[test]
#[ignore = "the compositor runs it as the secrets service"]
fn asker() {
    let Ok(plan) = std::env::var("EDE_SECRET_ASKER") else { return };
    let plan: Plan = serde_json::from_str(&plan).unwrap();
    let mut out = std::fs::OpenOptions::new().create(true).append(true).open(&plan.out).unwrap();
    let mut say = |line: String| {
        writeln!(out, "{line}").unwrap();
        out.flush().unwrap();
    };
    let mut channel = ede_protocol::Client::inherited().expect("started with a channel").expect("the channel");
    let outcome = |r: Result<std::os::fd::OwnedFd, Error>| match r {
        Ok(_) => "ok".to_string(),
        Err(e) => format!("{:?}", code(e)).to_lowercase(),
    };
    match plan.mode.as_str() {
        // Who may ask, from the asker's side.
        "probe" => {
            let first = channel.open_secret_prompt(PromptKind::Approve);
            let kept = first.as_ref().ok().map(|fd| fd.try_clone().unwrap());
            say(format!("open {}", outcome(first)));
            say(format!("again {}", outcome(channel.open_secret_prompt(PromptKind::Password))));
            say(format!("take {}", outcome(channel.take_secret_request().map(|(_, fd)| fd))));
            let (mut child, _) = channel.open_channel(Some(SessionId::new(ASKER).unwrap()), vec![], None).unwrap();
            say(format!("child {}", outcome(child.open_secret_prompt(PromptKind::Approve))));
            drop(kept);
        }
        // One prompt per request, as the service asks them.
        "approve" | "approve-unsealed" => {
            for request in plan.requests {
                let request = if plan.mode == "approve" { request.sealed() } else { request };
                let fd = loop {
                    match channel.open_secret_prompt(PromptKind::Approve) {
                        Err(Error::Failed(f)) if f.code == ErrorCode::Conflict => std::thread::sleep(Duration::from_millis(100)),
                        other => break other.unwrap(),
                    }
                };
                let mut socket = UnixStream::from(fd);
                secret::write_json(&mut socket, &request).unwrap();
                match secret::read_frame(&mut socket) {
                    Ok(Some(bytes)) => {
                        let answer: Answer = serde_json::from_slice(&bytes).unwrap();
                        say(serde_json::json!({"ticket": answer.ticket, "choice": answer.choice, "valid": answer.answers(&request)}).to_string());
                    }
                    _ => say("closed".into()),
                }
            }
        }
        "password" => {
            let fd = channel.open_secret_prompt(PromptKind::Password).unwrap();
            let mut socket = UnixStream::from(fd);
            secret::write_json(&mut socket, &Password { ticket: "merge-1".into(), file: plan.file.clone() }).unwrap();
            match secret::read_frame(&mut socket) {
                Ok(Some(bytes)) => say(format!("merge:{}", String::from_utf8_lossy(&bytes))),
                _ => say("cancel".into()),
            }
        }
        other => panic!("{other}"),
    }
    say("done".into());
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// The compositor starts this test binary as its `exponential-secrets`
/// helper, doing `plan`.
fn start_asker(h: &Harness, plan: &Plan) {
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let spec = Spec {
        name: ASKER.into(),
        argv: vec![exe, "--exact".into(), "asker".into(), "--ignored".into(), "--nocapture".into(), "--test-threads=1".into()],
        channel: Some(Channel::Child { session: ASKER.into(), capabilities: vec![] }),
        wayland: None,
        env: vec![("EDE_SECRET_ASKER".into(), serde_json::to_string(plan).unwrap())],
    };
    h.with(move |ede| ede.start_helpers_with(vec![spec]));
}

fn lines(out: &Path) -> Vec<String> {
    std::fs::read_to_string(out).unwrap_or_default().lines().map(String::from).collect()
}

fn wait_lines(out: &Path, n: usize) -> Vec<String> {
    wait(&format!("the asker never wrote {n} lines: {:?}", lines(out)), || lines(out).len() >= n);
    lines(out)
}

/// Only the channel the compositor started the secrets helper with raises
/// a prompt: not root, not a grant, not a channel opened on that channel;
/// one at a time; the asker cannot take the prompt's request; while one is
/// up the bindings path is refused; an ended prompt goes with its channel.
#[test]
fn only_the_secrets_service_raises_a_secret_prompt() {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let h = Harness::start(Config::default(), &[(800, 600)]);
    let mut root = h.ipc();
    assert_eq!(code(root.open_secret_prompt(PromptKind::Approve).unwrap_err()), ErrorCode::Forbidden, "root");
    assert_eq!(code(root.take_secret_request().unwrap_err()), ErrorCode::Forbidden, "root takes no request");
    let grant = root.mint(SessionId::new(ASKER).unwrap(), vec![Capability::System, Capability::Ui], None).unwrap();
    let mut named = h.ipc_with(grant.token).unwrap();
    assert_eq!(code(named.open_secret_prompt(PromptKind::Approve).unwrap_err()), ErrorCode::Forbidden, "a grant named like the service");
    assert!(!h.with(|ede| ede.secret_prompt_up()));

    // The prompt: a process that only waits (the real one below).
    h.with(|ede| ede.secret.argv = Some(vec!["sleep".into(), "60".into()]));
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("probe");
    start_asker(&h, &Plan { mode: "probe".into(), requests: vec![], file: String::new(), out: out.clone() });
    assert_eq!(wait_lines(&out, 5), ["open ok", "again conflict", "take forbidden", "child forbidden", "done"]);
    assert!(h.with(|ede| ede.secret_prompt_up()));
    assert_eq!(code(root.input_as_person(InputEvent::Key { key: KEY_A, pressed: true }).unwrap_err()), ErrorCode::Forbidden, "the bindings path while a secret prompt is up");

    // It ends: its record, channel and grant go, and the bindings come back.
    let pid = h.with(|ede| ede.secret.open.as_ref().map(|o| o.child.as_ref().unwrap().id()).unwrap());
    unsafe { libc::kill(pid as i32, libc::SIGTERM) };
    wait("the ended prompt stayed", || {
        h.with(|ede| {
            ede.secret_prompt_tick();
            !ede.secret_prompt_up()
        })
    });
    root.input_as_person(InputEvent::Key { key: KEY_A, pressed: true }).unwrap();
    root.input_as_person(InputEvent::Key { key: KEY_A, pressed: false }).unwrap();
}

// ---- the real prompt -------------------------------------------------

/// A headless compositor at 1280×800 with the person's window (busy, with
/// the keyboard), `exponential-sealed secret` as its prompt.
struct Rig {
    h: Harness,
    app: Session,
    window: common::Toplevel,
    before: Frame,
    dir: tempfile::TempDir,
    bin: String,
}

fn rig() -> Rig {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let bin = std::env::var("EDE_SEALED_BIN").expect("EDE_SEALED_BIN");
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("run");
    std::fs::DirBuilder::new().mode(0o700).create(&runtime).unwrap();
    // Under ENV: no other test reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_RUNTIME_DIR", &runtime) };
    let h = Harness::start(Config::default(), &[(1280, 800)]);
    // A session's compositor listens: gpui picks Wayland by WAYLAND_DISPLAY
    // (and then draws on the connection at WAYLAND_SOCKET).
    h.with(|ede| ede.listen().map(|_| ())).unwrap();
    let b = bin.clone();
    h.with(move |ede| ede.secret.argv = Some(vec![b, "secret".into()]));
    let mut app = Session::connect(h.connect());
    app.keyboard();
    let window = app.toplevel("notes");
    app.draw_with(&window, 1280, 800, |x, y| 0xff00_0000 | if (x / 8 + y / 8) % 2 == 0 { 0x3355_aa } else { 0xcc_8844 });
    wait("the person's window never got the keyboard", || {
        app.roundtrip();
        app.state.keyboard_focus.as_ref() == Some(&window.surface)
    });
    let before = h.capture(0);
    Rig { h, app, window, before, dir, bin }
}

/// A sealed layer surface has drawn and its frames settled.
fn settled(r: &Rig) -> Frame {
    wait("the prompt never drew", || {
        r.h.with(|ede| ede.desk.space.outputs().any(|o| smithay::desktop::layer_map_for_output(o).layers().any(|l| smithay::backend::renderer::utils::with_renderer_surface_state(l.wl_surface(), |s| s.buffer().is_some()).unwrap_or(false))))
    });
    let mut last = r.h.capture(0).pixels;
    wait("the prompt never settled", || {
        std::thread::sleep(Duration::from_millis(400));
        let now = r.h.capture(0).pixels;
        std::mem::replace(&mut last, now) == last
    });
    r.h.capture(0)
}

fn layers(h: &Harness) -> usize {
    h.with(|ede| ede.desk.space.outputs().map(|o| smithay::desktop::layer_map_for_output(o).layers().count()).sum())
}

/// With `EDE_PICTURES=<dir>`: the person's screen now as `<dir>/<name>.png`.
fn picture(h: &Harness, name: &str) {
    let Some(dir) = std::env::var_os("EDE_PICTURES") else { return };
    let frame = h.capture(0);
    let rgba: Vec<u8> = frame.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 0xff]).collect();
    let path = Path::new(&dir).join(format!("{name}.png"));
    let file = std::fs::File::create(&path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), frame.width as u32, frame.height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&rgba).unwrap();
    eprintln!("picture: {}", path.display());
}

/// The card's bounds in `now` against the screen before the prompt: from
/// the middle out, up to where four pixels in a row are as they were.
fn card(before: &Frame, now: &Frame) -> (i32, i32, i32, i32) {
    let (cx, cy) = (now.width / 2, now.height / 2);
    let edge = |mut x: i32, mut y: i32, dx: i32, dy: i32| {
        let mut same = 0;
        while (0..now.width).contains(&x) && (0..now.height).contains(&y) {
            same = if now.at(x, y) == before.at(x, y) { same + 1 } else { 0 };
            if same == 4 {
                return (x - 4 * dx, y - 4 * dy);
            }
            x += dx;
            y += dy;
        }
        (x - dx, y - dy)
    };
    let (left, _) = edge(cx, cy, -1, 0);
    let (right, _) = edge(cx, cy, 1, 0);
    let (_, top) = edge(cx - 100, cy, 0, -1);
    let (_, bottom) = edge(cx - 100, cy, 0, 1);
    (left, top, right, bottom)
}

/// The person's click at `(x, y)`.
fn click(h: &Harness, (x, y): (i32, i32)) {
    h.with(move |ede| {
        ede.person_pointer_motion_to((f64::from(x), f64::from(y)).into(), 0);
        ede.person_pointer_button(BTN_LEFT, ButtonState::Pressed, 0);
        ede.person_pointer_button(BTN_LEFT, ButtonState::Released, 0);
    });
}

/// The person's key (evdev `key`).
fn tap(h: &Harness, key: u32) {
    h.with(move |ede| {
        ede.keyboard_key((key + 8).into(), KeyState::Pressed, 0);
        ede.keyboard_key((key + 8).into(), KeyState::Released, 0);
    });
}

/// The rightmost button of the card's last row: inside it, from the
/// card's bottom right corner up past the padding to the first pixel that
/// is not the card's own.
fn last_button(now: &Frame, (_, _, right, bottom): (i32, i32, i32, i32)) -> (i32, i32) {
    let x = right - 44;
    let fill = now.at(x, bottom - 4);
    let mut y = bottom - 4;
    while now.at(x, y) == fill {
        y -= 1;
        assert!(y > bottom - 120, "no button above the card's bottom");
    }
    (x, y - 12)
}

/// Everything the person did not do is refused, and nothing is answered:
/// captures are black where the card is, an agent's driven keys and
/// clicks are refused, a virtual keyboard types nothing, the bindings path
/// is refused, the person's Enter, Space and Tab answer nothing, and the
/// window under the prompt gets none of it.
fn nothing_else_reaches(r: &mut Rig, bounds: (i32, i32, i32, i32), out: &Path, answered: usize) {
    let (left, top, right, bottom) = bounds;
    let mid = ((left + right) / 2, (top + bottom) / 2);
    let shared = r.h.capture_shared(0);
    let mut root = r.h.ipc();
    let shot = root.capture(ede_protocol::CaptureTarget::Output { name: "HEADLESS-1".into() }).unwrap();
    // The prompt's surface covers the output (transparent round its card): all of it is black.
    for (x, y) in [mid, (left + 8, top + 8), (right - 8, bottom - 8), (100, 100)] {
        assert_eq!(shared.at(x, y), BLACK, "a shared frame shows the prompt at ({x}, {y})");
        assert_eq!(shot.at(x, y), BLACK, "a capture shows the prompt at ({x}, {y})");
    }

    let grant = root.mint(SessionId::new("agent").unwrap(), vec![Capability::InputPerson, Capability::Capture], None).unwrap();
    let mut agent = r.h.ipc_with(grant.token).unwrap();
    assert_eq!(code(agent.input(InputEvent::Key { key: KEY_ENTER, pressed: true }).unwrap_err()), ErrorCode::Forbidden, "an agent's key");
    assert_eq!(code(agent.input(InputEvent::PointerMotion { x: f64::from(mid.0), y: f64::from(mid.1) }).unwrap_err()), ErrorCode::Forbidden, "an agent's pointer");
    assert_eq!(code(agent.person_input(InputEvent::Key { key: KEY_ENTER, pressed: true }).unwrap_err()), ErrorCode::Forbidden, "the remote person's key (the portal)");
    assert_eq!(code(root.input_as_person(InputEvent::Key { key: KEY_ENTER, pressed: true }).unwrap_err()), ErrorCode::Forbidden, "the bindings path");
    assert_eq!(code(root.input_as_person(InputEvent::PointerButton { button: BTN_LEFT, pressed: true }).unwrap_err()), ErrorCode::Forbidden, "the bindings path's click");
    let window = r.h.ipc().windows().unwrap()[0].id.clone();
    assert!(agent.capture(ede_protocol::CaptureTarget::Window { window }).is_ok(), "the window under it still captures");

    let mut typist = Session::connect(r.h.connect_input_method());
    typist.keyboard();
    let vk = typist.virtual_keyboard();
    for (t, key) in [KEY_ENTER, KEY_SPACE, KEY_A].into_iter().enumerate() {
        vk.key(t as u32 * 2, key, 1);
        vk.key(t as u32 * 2 + 1, key, 0);
    }
    typist.roundtrip();

    // #EDE-322: Enter and Space on a focus nobody moved (the person's own
    // Tab then Enter is an answer, as their click is).
    for key in [KEY_ENTER, KEY_SPACE, KEY_ENTER] {
        tap(&r.h, key);
    }
    std::thread::sleep(Duration::from_millis(800));
    r.app.roundtrip();
    assert!(r.app.state.keys.is_empty(), "the window under the prompt got keys: {:?}", r.app.state.keys);
    assert_ne!(r.app.state.keyboard_focus.as_ref(), Some(&r.window.surface), "the window under the prompt has the keyboard");
    assert_eq!(lines(out).len(), answered, "something answered for the person: {:?}", lines(out));
    assert_eq!(layers(&r.h), 1, "the prompt went");
    assert!(r.h.with(|ede| ede.secret_prompt_up()));
}

fn request(ticket: &str) -> Approve {
    Approve {
        ticket: ticket.into(),
        digest: String::new(),
        consumer: Consumer { kind: ConsumerKind::Session, name: "Fix the login flow".into() },
        operation: "Read the password \"Hetzner\" and type it into the sign-in form".into(),
        item: Some(Item { name: "Hetzner".into(), backend: "Passwords.kdbx".into() }),
        destination: Destination::Space { space: 2 },
        readable: true,
        standing: None,
        position: Some(Position { index: 1, of: 3 }),
    }
}

/// The approval prompt through the real path: three requests on one
/// prompt; each shows, nothing but the person reaches it; a click on
/// Allow for this session, a click on Allow always (a standing grant),
/// Escape for the third; every answer names what was shown.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn the_approval_prompt_takes_only_the_persons_click() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = rig();
    let out = r.dir.path().join("answers");
    let standing = Approve {
        ticket: "t-2".into(),
        consumer: Consumer { kind: ConsumerKind::Package, name: "Hetzner Console".into() },
        operation: "Fill its sign-in form with your login whenever it asks".into(),
        item: None,
        readable: false,
        standing: Some(vec![Covered { slot: Some("login".into()), item: Item { name: "Hetzner".into(), backend: "Passwords.kdbx".into() } }, Covered { slot: Some("2FA".into()), item: Item { name: "Hetzner TOTP".into(), backend: "Passwords.kdbx".into() } }]),
        position: Some(Position { index: 2, of: 3 }),
        ..request("t-2")
    };
    let sign = Approve {
        ticket: "t-3".into(),
        operation: "Sign in to github.com with the SSH key \"work\"".into(),
        item: Some(Item { name: "work".into(), backend: "GnuPG".into() }),
        destination: Destination::Agent,
        readable: false,
        position: Some(Position { index: 3, of: 3 }),
        ..request("t-3")
    };
    start_asker(&r.h, &Plan { mode: "approve".into(), requests: vec![request("t-1"), standing, sign], file: String::new(), out: out.clone() });

    let now = settled(&r);
    picture(&r.h, "secret-approve-readable");
    let bounds = card(&r.before, &now);
    nothing_else_reaches(&mut r, bounds, &out, 0);
    // A click on the card but no button answers nothing either.
    click(&r.h, ((bounds.0 + bounds.2) / 2, bounds.1 + 12));
    std::thread::sleep(Duration::from_millis(500));
    assert!(lines(&out).is_empty(), "a click beside the buttons answered");
    click(&r.h, last_button(&now, bounds));
    let first = wait_lines(&out, 1);
    assert_eq!(first[0], r#"{"choice":"session","ticket":"t-1","valid":true}"#);

    // The standing grant: Allow always.
    wait("the standing grant never showed", || layers(&r.h) == 1 && r.h.capture(0).pixels != now.pixels && r.h.capture(0).pixels != r.before.pixels);
    let now = settled(&r);
    picture(&r.h, "secret-approve-standing");
    let bounds = card(&r.before, &now);
    nothing_else_reaches(&mut r, bounds, &out, 1);
    click(&r.h, last_button(&now, bounds));
    assert_eq!(wait_lines(&out, 2)[1], r#"{"choice":"always","ticket":"t-2","valid":true}"#);

    // An SSH signature, not readable: Escape denies.
    let standing_frame = now;
    wait("the third request never showed", || layers(&r.h) == 1 && r.h.capture(0).pixels != standing_frame.pixels && r.h.capture(0).pixels != r.before.pixels);
    let now = settled(&r);
    picture(&r.h, "secret-approve-sign");
    let bounds = card(&r.before, &now);
    nothing_else_reaches(&mut r, bounds, &out, 2);
    xtest_reaches_nothing(&mut r, bounds, &out, 2);
    tap(&r.h, KEY_ESC);
    assert_eq!(wait_lines(&out, 4)[2..], [r#"{"choice":"deny","ticket":"t-3","valid":true}"#, "done"]);
    wait("the prompt stayed after the last answer", || layers(&r.h) == 0);
    wait("the person's window never got the keyboard back", || {
        r.app.roundtrip();
        r.app.state.keyboard_focus.as_ref() == Some(&r.window.surface)
    });
    wait("the prompt never ended", || {
        r.h.with(|ede| {
            ede.secret_prompt_tick();
            !ede.secret_prompt_up()
        })
    });
}

/// XTEST through Xwayland: fake keys and a fake click where the prompt's
/// buttons are reach X11 clients alone, never a Wayland surface.
#[cfg(feature = "xwayland")]
fn xtest_reaches_nothing(r: &mut Rig, bounds: (i32, i32, i32, i32), out: &Path, answered: usize) {
    use x11rb::{connection::Connection, protocol::xtest::ConnectionExt as _, wrapper::ConnectionExt as _};
    if Command::new("Xwayland").arg("-version").stderr(Stdio::null()).output().is_err() {
        eprintln!("skipped XTEST: no Xwayland binary");
        return;
    }
    r.h.with(|ede| ede.start_xwayland());
    wait("Xwayland never became ready", || r.h.with(|ede| ede.xdisplay.is_some()));
    let display = r.h.with(|ede| ede.xdisplay).unwrap();
    let conn = common::x11_connect(display, r.h.with(|ede| ede.xauthority(ede_compositor::desk::DeskId::PERSON)).as_deref()).expect("connect to Xwayland");
    let root = conn.setup().roots[0].root;
    let (x, y) = (bounds.2 - 44, bounds.3 - 40);
    // KeyPress 2, KeyRelease 3, ButtonPress 4, ButtonRelease 5, MotionNotify 6; X keycode = evdev + 8.
    conn.xtest_fake_input(6, 0, 0, root, x as i16, y as i16, 0).unwrap();
    for (kind, detail) in [(4u8, 1u8), (5, 1), (2, (KEY_ENTER + 8) as u8), (3, (KEY_ENTER + 8) as u8), (2, (KEY_SPACE + 8) as u8), (3, (KEY_SPACE + 8) as u8)] {
        conn.xtest_fake_input(kind, detail, 0, root, 0, 0, 0).unwrap();
    }
    conn.sync().unwrap();
    std::thread::sleep(Duration::from_millis(800));
    r.app.roundtrip();
    assert!(r.app.state.keys.is_empty(), "XTEST typed into the window under the prompt");
    assert_eq!(lines(out).len(), answered, "XTEST answered the prompt: {:?}", lines(out));
}

#[cfg(not(feature = "xwayland"))]
fn xtest_reaches_nothing(_: &mut Rig, _: (i32, i32, i32, i32), _: &Path, _: usize) {}

/// The password prompt: the person types (the window under it gets none
/// of it, a virtual keyboard adds nothing), Enter does not merge, a click
/// on Merge hands the bytes to the asker and nobody else. A second one:
/// Escape cancels and the asker gets no bytes.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn the_password_prompt_hands_the_password_to_its_requester_alone() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = rig();
    let out = r.dir.path().join("password");
    start_asker(&r.h, &Plan { mode: "password".into(), requests: vec![], file: "Passwords.kdbx".into(), out: out.clone() });
    let empty = settled(&r);
    picture(&r.h, "secret-password");
    let bounds = card(&r.before, &empty);
    for key in [KEY_F, KEY_A, KEY_K, KEY_E, KEY_MINUS, KEY_1] {
        tap(&r.h, key);
    }
    let mut typist = Session::connect(r.h.connect_input_method());
    typist.keyboard();
    let vk = typist.virtual_keyboard();
    vk.key(0, KEY_A, 1);
    vk.key(1, KEY_A, 0);
    typist.roundtrip();
    let typed = settled(&r);
    assert_ne!(typed.pixels, empty.pixels, "the typed password shows as dots");
    picture(&r.h, "secret-password-typed");
    nothing_else_reaches(&mut r, bounds, &out, 0);
    click(&r.h, last_button(&typed, bounds));
    // The person's Space (from `nothing_else_reaches`) typed one; the
    // virtual keyboard's `a` is not in it.
    assert_eq!(wait_lines(&out, 2), ["merge:fake-1 ", "done"]);
    wait("the prompt stayed after Merge", || layers(&r.h) == 0);
    drop(r);

    let r = rig();
    let out = r.dir.path().join("password");
    start_asker(&r.h, &Plan { mode: "password".into(), requests: vec![], file: "Passwords.kdbx".into(), out: out.clone() });
    settled(&r);
    tap(&r.h, KEY_A);
    tap(&r.h, KEY_ESC);
    assert_eq!(wait_lines(&out, 2), ["cancel", "done"]);
}

/// A request whose digest is not its content's shows nothing: the prompt
/// ends and the asker reads no answer.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn a_request_changed_after_its_digest_shows_nothing() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let r = rig();
    let out = r.dir.path().join("answers");
    let mut swapped = request("t-1").sealed();
    swapped.operation = "Read the password \"Bank\"".into();
    start_asker(&r.h, &Plan { mode: "approve-unsealed".into(), requests: vec![swapped], file: String::new(), out: out.clone() });
    assert_eq!(wait_lines(&out, 2), ["closed", "done"]);
    wait("the refused prompt never ended", || {
        r.h.with(|ede| {
            ede.secret_prompt_tick();
            !ede.secret_prompt_up()
        })
    });
    assert_eq!(layers(&r.h), 0, "a refused request showed");
    assert_eq!(r.h.capture(0).pixels, r.before.pixels, "a refused request drew");
}

/// `exponential-sealed secret` that the compositor did not start shows
/// nothing and exits 3: with no channel, and with a channel of the
/// starter's own (a grant's child, on the compositor's socket).
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn a_secret_prompt_started_by_anything_else_shows_nothing() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let r = rig();
    let display = r.h.with(|ede| ede.socket_name.clone()).unwrap().to_string_lossy().into_owned();
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap();
    let plain = Command::new(&r.bin).arg("secret").env("WAYLAND_DISPLAY", &display).env("XDG_RUNTIME_DIR", &runtime).stdin(Stdio::null()).output().unwrap();
    assert_eq!(plain.status.code(), Some(3), "{}", String::from_utf8_lossy(&plain.stderr));
    assert!(plain.stdout.is_empty());

    let mut root = r.h.ipc();
    let (fd, _) = root.open_channel_fd(Some(SessionId::new(secret::PROMPT_SESSION).unwrap()), vec![], None).unwrap();
    let mut forged = Command::new(&r.bin);
    forged.arg("secret").env("WAYLAND_DISPLAY", &display).env("XDG_RUNTIME_DIR", &runtime).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Its own Wayland connection at WAYLAND_SOCKET too: the channel is what refuses it.
    ede_protocol::process::hand_over(&mut forged, Some(fd), Some(r.h.connect().into())).unwrap();
    let forged = forged.output().unwrap();
    assert_eq!(forged.status.code(), Some(3), "{}", String::from_utf8_lossy(&forged.stderr));
    assert_eq!(layers(&r.h), 0, "a prompt nobody asked for showed");
}

/// No client, an input method's included, is offered a virtual pointer:
/// nothing drives the pointer into a prompt but the person's hand.
#[test]
fn no_client_gets_a_virtual_pointer() {
    let h = Harness::start(Config::default(), &[(800, 600)]);
    for (who, stream) in [("a client", h.connect()), ("an input method", h.connect_input_method())] {
        let client = Session::connect(stream);
        for global in ["zwlr_virtual_pointer_manager_v1", "zwp_virtual_pointer_manager_v1"] {
            assert!(!client.state.globals.iter().any(|g| g == global), "{global} for {who}");
        }
    }
}
