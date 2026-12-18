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

use common::{
    a11y::{focused, nodes, with_role, A11y},
    Session,
};
use ede_compositor::{
    backend::headless::{Frame, Harness},
    helpers::{Channel, Spec},
    Config,
};
use ede_protocol::{
    secret::{self, PromptKind, ASKER},
    Capability, Error, ErrorCode, InputEvent, SessionId,
};
use ede_secrets::{
    adapter::BackendId,
    policy::{shown_text, Change, Consumer, Destination, Digest, Nonce, Operation, Prompt, PromptSubject, Scope, Setting, ShownAct, ShownItem, TicketId, UnixTime},
    sealed::{self, Position, PromptAnswer},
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

/// What the asker does, as `EDE_SECRET_ASKER` says it. `requests` = the
/// frames it writes as they are (an approve frame, or a password frame).
#[derive(serde::Serialize, serde::Deserialize)]
struct Plan {
    mode: String,
    #[serde(default)]
    requests: Vec<serde_json::Value>,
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
    let open = |channel: &mut ede_protocol::Client, kind: PromptKind| loop {
        match channel.open_secret_prompt(kind) {
            Err(Error::Failed(f)) if f.code == ErrorCode::Conflict => std::thread::sleep(Duration::from_millis(100)),
            other => break other.unwrap(),
        }
    };
    match plan.mode.as_str() {
        // Who may ask, from the asker's side.
        "probe" => {
            let first = channel.open_secret_prompt(PromptKind::Approve);
            let kept = first.as_ref().ok().map(|fd| fd.try_clone().unwrap());
            say(format!("open {}", outcome(first)));
            say(format!("again {}", outcome(channel.open_secret_prompt(PromptKind::Password))));
            say(format!("take {}", outcome(channel.take_secret_request().map(|(_, fd, _)| fd))));
            say(format!("fill {}", match channel.secret_fill_target(1) {
                Ok(_) => "ok".to_string(),
                Err(e) => format!("{:?}", code(e)).to_lowercase(),
            }));
            let (mut child, _) = channel.open_channel(Some(SessionId::new(ASKER).unwrap()), vec![], None).unwrap();
            say(format!("child {}", outcome(child.open_secret_prompt(PromptKind::Approve))));
            drop(kept);
        }
        // One prompt per request, as the service asks them; each answer
        // checked against the digest the policy made.
        "approve" => {
            for request in plan.requests {
                let mut socket = UnixStream::from(open(&mut channel, PromptKind::Approve));
                sealed::write_frame(&mut socket, &serde_json::to_vec(&request).unwrap()).unwrap();
                match sealed::read_frame(&mut socket) {
                    // #EDE-322: the compositor ended it (no answer).
                    Ok(Some(bytes)) if ede_protocol::prompt::ended_why(&bytes).is_some() => say(ede_protocol::prompt::ended_why(&bytes).unwrap()),
                    Ok(Some(bytes)) => {
                        let answer: PromptAnswer = serde_json::from_slice(&bytes).unwrap();
                        let valid = answer.ticket.to_string() == request["prompt"]["ticket"].as_str().unwrap() && answer.digest.to_string() == request["prompt"]["digest"].as_str().unwrap();
                        // Review W2: a fill's answer names the window the prompt showed.
                        say(serde_json::json!({"n": request["position"]["index"], "choice": answer.choice, "valid": valid, "window": answer.window.unwrap_or_default()}).to_string());
                    }
                    _ => say("closed".into()),
                }
            }
        }
        // #EDE-322 (read 3): an approval opened and hung up on before
        // its request.
        "hangup" => drop(open(&mut channel, PromptKind::Approve)),
        "password" => {
            for request in plan.requests {
                let mut socket = UnixStream::from(open(&mut channel, PromptKind::Password));
                sealed::write_frame(&mut socket, &serde_json::to_vec(&request).unwrap()).unwrap();
                match sealed::read_frame(&mut socket) {
                    Ok(Some(bytes)) => say(format!("merge:{}", String::from_utf8_lossy(&bytes))),
                    _ => say("cancel".into()),
                }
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

/// #EDE-322 (read 3): an approval whose asker hangs up before its request
/// is nobody's answer: the prompt ends without a status that means the
/// person (Secrets' run of display ends stays), and the seat waits
/// [`ede_compositor::prompts::BUSY_AFTER_NO`] as after any no answer.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn an_approval_hung_up_on_first_is_nobodys_answer() {
    use ede_compositor::prompts::Asker;
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let r = rig();
    let out = r.dir.path().join("answers");
    r.h.with(|ede| ede.prompts.display_ends.push((Asker::Secrets, Instant::now())));
    start_asker(&r.h, &Plan { mode: "hangup".into(), requests: vec![], out: out.clone() });
    assert_eq!(wait_lines(&out, 1), ["done"]);
    wait("the hung-up prompt stayed", || r.h.with(|ede| ede.secret.open.is_none() && ede.prompts.busy_until.is_some()));
    r.h.with(|ede| {
        assert!(ede.prompts.display_ends.iter().any(|(a, _)| *a == Asker::Secrets), "a hung-up approval ended Secrets' run");
        assert!(ede.prompts.busy.iter().all(|(a, _)| *a != Asker::Secrets), "a hung-up approval counted as a yes");
        let left = ede.prompts.busy_until.unwrap().saturating_duration_since(Instant::now());
        assert!(left > ede_compositor::prompts::BUSY_AFTER_NO / 2, "not the seat's no-answer wait: {left:?}");
    });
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
    start_asker(&h, &Plan { mode: "probe".into(), requests: vec![], out: out.clone() });
    assert_eq!(wait_lines(&out, 6), ["open ok", "again conflict", "take forbidden", "fill forbidden", "child forbidden", "done"]);
    assert_eq!(code(root.secret_fill_target(1).unwrap_err()), ErrorCode::Forbidden, "root asks what a fill types into");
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

/// The agent session that owns the rig's space.
const OWNER: &str = "413560c9";

/// A headless compositor at 1280×800 with the person's window (busy, with
/// the keyboard), an agent space `space-1` of [`OWNER`] whose window
/// "Hetzner Console — Firefox" holds that space's keyboard, and
/// `exponential-sealed secret` as its prompt, started through a shell that
/// first writes the environment it got to `env` and then runs it with
/// `RUST_LOG=trace` and its stderr in `log` (review S1, S8).
struct Rig {
    h: Harness,
    app: Session,
    window: common::Toplevel,
    _space: Session,
    before: Frame,
    dir: tempfile::TempDir,
    bin: String,
}

/// A failed prompt test shows what the prompt wrote to its stderr (its
/// journal stream: warnings and its own lines, never a value).
impl Drop for Rig {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("the prompt's stderr:\n{}", self.log());
        }
    }
}

impl Rig {
    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default()
    }

    fn env(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join("env")).unwrap_or_default().lines().filter_map(|l| l.split_once('=')).map(|(k, _)| k.to_string()).collect()
    }
}

fn rig() -> Rig {
    rig_on_at(None, (1280, 800))
}

/// [`rig`], the compositor's environment naming the session bus at
/// `a11y_address` (#EDE-322: the prompt's read-only tree is announced there).
fn rig_on(a11y_address: Option<&str>) -> Rig {
    rig_on_at(a11y_address, (1280, 800))
}

/// [`rig`] on one output of `size`.
fn rig_at(size: (i32, i32)) -> Rig {
    rig_on_at(None, size)
}

/// [`rig_on`] on one output of `size`.
fn rig_on_at(a11y_address: Option<&str>, size: (i32, i32)) -> Rig {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let bin = std::env::var("EDE_SEALED_BIN").expect("EDE_SEALED_BIN");
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("run");
    std::fs::DirBuilder::new().mode(0o700).create(&runtime).unwrap();
    // Under ENV: no other test reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_RUNTIME_DIR", &runtime) };
    let h = Harness::start(Config::default(), &[size]);
    // A session's compositor listens: gpui picks Wayland by WAYLAND_DISPLAY
    // (and then draws on the connection at WAYLAND_SOCKET).
    h.with(|ede| ede.listen().map(|_| ())).unwrap();
    // What the compositor's own environment holds that no secret prompt
    // may get (fakes).
    let base: Vec<(std::ffi::OsString, std::ffi::OsString)> = [
        ("XDG_RUNTIME_DIR", runtime.to_str().unwrap()),
        ("LANG", "C.UTF-8"),
        ("RUST_LOG", "trace"),
        ("EXP_SENTRY_DSN", "https://fake@sentry.invalid/1"),
        ("LD_PRELOAD", "/nonexistent/fake-preload.so"),
        ("PATH", "/usr/bin:/bin"),
        ("XKB_DEFAULT_LAYOUT", "us"),
        ("XCOMPOSEFILE", "/nonexistent/fake-compose"),
        ("GTK_MODULES", "fake"),
        ("FONTCONFIG_FILE", "/nonexistent/fake-fonts.conf"),
    ]
    .into_iter()
    .chain(a11y_address.map(|a| ("DBUS_SESSION_BUS_ADDRESS", a)))
    .map(|(k, v)| (k.into(), v.into()))
    .collect();
    let (b, log, env) = (bin.clone(), dir.path().join("log"), dir.path().join("env"));
    let spaces = (dir.path().join("wayland-test.spaces"), dir.path().join("homes"));
    let desk = h.with(move |ede| {
        ede.helpers.base_env = Some(base);
        ede.secret.argv = Some(vec!["/bin/sh".into(), "-c".into(), r#"env > "$2"; RUST_LOG=trace exec "$0" secret 2>>"$1""#.into(), b, log.to_string_lossy().into_owned(), env.to_string_lossy().into_owned()]);
        ede.spaces.open(spaces.0);
        ede.spaces.open_homes(spaces.1);
        ede.create_space(SessionId::new(OWNER).unwrap(), 640, 480).expect("a space")
    });
    let socket = h.with(move |ede| ede.spaces.get(desk).unwrap().socket());
    let mut space = Session::connect(UnixStream::connect(socket).unwrap());
    space.keyboard();
    let target = space.toplevel("Hetzner Console \u{2014} Firefox");
    space.draw_configured(&target, 320, 240, 0xffff_ffff);
    wait("the space's window never got its keyboard", || {
        space.roundtrip();
        space.state.keyboard_focus.is_some()
    });
    let mut app = Session::connect(h.connect());
    app.keyboard();
    let window = app.toplevel("notes");
    app.draw_with(&window, size.0, size.1, |x, y| 0xff00_0000 | if (x / 8 + y / 8) % 2 == 0 { 0x3355_aa } else { 0xcc_8844 });
    wait("the person's window never got the keyboard", || {
        app.roundtrip();
        app.state.keyboard_focus.as_ref() == Some(&window.surface)
    });
    let before = h.capture(0);
    Rig { h, app, window, _space: space, before, dir, bin }
}

/// A sealed layer surface has its first buffer.
fn drawn(r: &Rig) {
    wait("the prompt never drew", || {
        r.h.with(|ede| ede.desk.space.outputs().any(|o| smithay::desktop::layer_map_for_output(o).layers().any(|l| smithay::backend::renderer::utils::with_renderer_surface_state(l.wl_surface(), |s| s.buffer().is_some()).unwrap_or(false))))
    });
}

/// A sealed layer surface has drawn and its frames settled; #EDE-322 (PR
/// C): then the person's Ctrl+Alt+Delete armed it, and it settled again.
fn settled(r: &Rig) -> Frame {
    unarmed(r);
    chord(&r.h);
    unarmed(r)
}

/// [`settled`] without the chord.
fn unarmed(r: &Rig) -> Frame {
    drawn(r);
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

/// The person's click at `(x, y)` with the pointer already there: no move
/// the prompt sees (review S6: the click they were making as it came up).
fn click_in_place(h: &Harness, (x, y): (i32, i32)) {
    h.with(move |ede| {
        ede.person_pointer_motion_to((f64::from(x), f64::from(y)).into(), 0);
        ede.person_pointer_button(BTN_LEFT, ButtonState::Pressed, 0);
        ede.person_pointer_button(BTN_LEFT, ButtonState::Released, 0);
    });
}

/// The person's hand: into the card at `from`, across to `(x, y)`, a click.
fn click(h: &Harness, from: (i32, i32), (x, y): (i32, i32)) {
    h.with(move |ede| {
        ede.person_pointer_motion_to((f64::from(from.0), f64::from(from.1)).into(), 0);
    });
    std::thread::sleep(Duration::from_millis(100));
    for step in 1..=4 {
        let (px, py) = (from.0 + (x - from.0) * step / 4, from.1 + (y - from.1) * step / 4);
        h.with(move |ede| {
            ede.person_pointer_motion_to((f64::from(px), f64::from(py)).into(), step as u32);
        });
        std::thread::sleep(Duration::from_millis(30));
    }
    h.with(move |ede| {
        ede.person_pointer_button(BTN_LEFT, ButtonState::Pressed, 10);
        ede.person_pointer_button(BTN_LEFT, ButtonState::Released, 11);
    });
}

/// The person's wheel at `(x, y)`, `dy` px down.
fn wheel(h: &Harness, (x, y): (i32, i32), dy: f64) {
    h.with(move |ede| {
        use smithay::{
            backend::input::{Axis, AxisSource, InputTime},
            input::pointer::AxisFrame,
        };
        ede.person_pointer_motion_to((f64::from(x), f64::from(y)).into(), 0);
        let pointer = ede.desk.seat.get_pointer().unwrap();
        pointer.axis(ede, AxisFrame::new(InputTime::from_millis(1)).source(AxisSource::Continuous).value(Axis::Vertical, dy));
        pointer.frame(ede);
    });
}

/// Inside the card, clear of every button: its top middle.
fn inside((left, top, right, _): (i32, i32, i32, i32)) -> (i32, i32) {
    ((left + right) / 2, top + 12)
}

/// #EDE-322 (PR C): the person's Ctrl+Alt+Delete on their own keyboard,
/// then the time the prompt takes to hear it armed. The compositor's line
/// says what it armed.
fn chord(h: &Harness) {
    let line = chord_from(h, None);
    assert!(line.starts_with(ede_protocol::prompt::arm_chord::ARMED_PREFIX), "the chord armed nothing: {line:?}");
}

/// Ctrl+Alt+Delete from `virtual_device` (`None` = the person's own
/// keyboard, `Some(trusted)` = a virtual one, as the udev backend tells
/// it): the compositor's line, taken off the screen again (the frames
/// compared stay the prompt's alone).
fn chord_from(h: &Harness, virtual_device: Option<bool>) -> String {
    let line = h.with(move |ede| {
        ede.arm.virtual_event = virtual_device;
        for (key, state) in [(29, KeyState::Pressed), (56, KeyState::Pressed), (111, KeyState::Pressed), (111, KeyState::Released), (56, KeyState::Released), (29, KeyState::Released)] {
            ede.keyboard_key((key + 8u32).into(), state, 0);
        }
        ede.arm.virtual_event = None;
        ede.render_hint = true;
        ede.arm.notice.take().map(|n| n.text).unwrap_or_default()
    });
    std::thread::sleep(Duration::from_millis(300));
    line
}

/// The secret prompt that is open is armed.
fn secret_armed(h: &Harness) -> bool {
    h.with(|ede| ede.secret.open.as_ref().is_some_and(|p| ede.arm.armed(p.conn)))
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
/// clicks and its wheel are refused, a virtual keyboard types nothing, the bindings path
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
    for scroll in [InputEvent::PointerAxis { dx: 0.0, dy: 4000.0 }, InputEvent::PointerAxisDiscrete { dx: 0, dy: 40 }] {
        assert_eq!(code(agent.input(scroll.clone()).unwrap_err()), ErrorCode::Forbidden, "an agent's wheel");
        assert_eq!(code(agent.person_input(scroll.clone()).unwrap_err()), ErrorCode::Forbidden, "the remote person's wheel (the portal)");
        assert_eq!(code(root.input_as_person(scroll).unwrap_err()), ErrorCode::Forbidden, "the bindings path's wheel");
    }
    assert_eq!(code(root.secret_fill_target(1).unwrap_err()), ErrorCode::Forbidden, "root asks the prompt's fill target");
    let window = r.h.ipc().windows().unwrap().into_iter().find(|w| w.space.is_none()).unwrap().id;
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

fn shown_item(name: &str, backend: &str) -> ShownItem {
    let (name, marked) = shown_text(name);
    ShownItem { backend: "vault".into(), backend_name: backend.into(), id: "e1".into(), name, folder: vec!["Work".into(), "Servers".into()], marked }
}

/// The policy's prompt about `subject`, as the broker writes its frame.
fn frame(subject: PromptSubject, n: u32, of: u32) -> serde_json::Value {
    let mut prompt = Prompt { ticket: TicketId([n as u8; 32]), subject, nonce: Nonce([100 + n as u8; 32]), expires: UnixTime(1_900_000_000), digest: Digest([0; 32]) };
    prompt.digest = prompt.compute_digest();
    serde_json::from_slice(&sealed::approve_frame(&prompt, Some(Position { index: n, of }))).unwrap()
}

fn use_(consumer: Consumer, item: ShownItem, operation: Operation, destination: Destination, payload: Option<&str>) -> PromptSubject {
    PromptSubject::Use { consumer, item, operation, destination, readable: operation.readable(), payload_sha256: payload.map(String::from), facts: Default::default() }
}

fn agent_fill() -> PromptSubject {
    use_(Consumer::from_channel("session", Some(OWNER), None).unwrap(), shown_item("Hetzner", "Passwords.kdbx"), Operation::UseLogin, Destination::Fill { space: 1, field: "password".into() }, None)
}

/// The approval prompt through the real path, one prompt per request:
/// an agent's fill (the space and window as the compositor knows them),
/// first a click where Allow is with no move, then the same request again
/// with a move and a click before it was armed, then the person's click;
/// an app's one-time code (a name the policy had to escape) → Allow
/// always; a signature with a right-to-left name → Escape; a change with
/// more lines than the screen holds → its header and Accept stay on it.
/// Every answer names the digest the policy made; nothing but the person
/// reaches the prompt; nothing of it reaches the journal.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn the_approval_prompt_takes_only_the_persons_click() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = rig();
    let out = r.dir.path().join("answers");
    let package = Consumer::from_channel("package", Some("hetzner-console"), Some("sha256-9f2c4e1a7b3d")).unwrap();
    let code = use_(package, shown_item("Hetzner\u{2028}TOTP", "Passwords.kdbx"), Operation::UseTotp, Destination::Fill { space: 1, field: "otp".into() }, None);
    let sign = use_(Consumer::from_channel("session", Some(OWNER), None).unwrap(), shown_item("\u{5de}\u{5e4}\u{5ea}\u{5d7} work", "gpg-agent"), Operation::Sign, Destination::Pipe, Some(&"ab12".repeat(16)));
    let folders: Vec<String> = (1..=40).map(|i| format!("Folder {i}")).collect();
    let change = PromptSubject::Change { change: Change::SetSetting { scope: Scope::Folder { backend: BackendId("vault".into()), path: folders }, setting: Some(Setting::Ask) }, item: None, readable: None };
    let requests = vec![frame(agent_fill(), 1, 6), frame(agent_fill(), 2, 6), frame(agent_fill(), 3, 6), frame(code, 4, 6), frame(sign, 5, 6), frame(change, 6, 6)];
    start_asker(&r.h, &Plan { mode: "approve".into(), requests, out: out.clone() });
    let next = |r: &Rig| {
        wait("the answered prompt stayed", || layers(&r.h) == 0);
        wait("the next request never showed", || layers(&r.h) == 1);
    };

    // 1: an agent's fill: where it types, as the compositor knows it; the
    // answer names that window (review W2).
    let space_window = r.h.with(|ede| ede.spaces.iter().flat_map(|s| s.desk.space.elements().map(|w| ede_compositor::ipc::window_id(w).to_string()).collect::<Vec<_>>()).next().expect("the space's window"));
    let fill = |n: u32| -> String { format!(r#"{{"choice":"session","n":{n},"valid":true,"window":"{space_window}"}}"#) };
    // Review C1: an approval is answered by a press alone: a virtual
    // keyboard's chord does not arm it (and says so); a trusted one's does.
    unarmed(&r);
    assert_eq!(chord_from(&r.h, Some(false)), ede_protocol::prompt::arm_chord::NOT_ARMED_VIRTUAL);
    assert!(!secret_armed(&r.h), "a virtual keyboard armed an approval");
    assert_eq!(chord_from(&r.h, Some(true)), ede_protocol::prompt::arm_chord::ArmedKind::SecretApprove.virtual_line());
    assert!(secret_armed(&r.h), "a trusted device's chord armed nothing");
    let now = settled(&r);
    picture(&r.h, "secret-approve-fill");
    let bounds = card(&r.before, &now);
    let allow = last_button(&now, bounds);
    nothing_else_reaches(&mut r, bounds, &out, 0);
    // A click on the card but no button answers nothing.
    click(&r.h, inside(bounds), (bounds.0 + 30, bounds.1 + 12));
    std::thread::sleep(Duration::from_millis(500));
    assert!(lines(&out).is_empty(), "a click beside the buttons answered");
    click(&r.h, inside(bounds), allow);
    assert_eq!(wait_lines(&out, 1)[0], fill(1));

    // 2: the same request comes up under the pointer, still where Allow
    // is: a click there, without a move into the card, answers nothing.
    next(&r);
    assert_eq!(card(&r.before, &settled(&r)), bounds, "the same request, another layout");
    std::thread::sleep(Duration::from_millis(800));
    click_in_place(&r.h, allow);
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(lines(&out).len(), 1, "a click without a move into the card answered: {:?}", lines(&out));
    click(&r.h, inside(bounds), allow);
    assert_eq!(wait_lines(&out, 2)[1], fill(2));

    // 3: the same again; the person's move and click as it comes up
    // count for nothing until it is armed.
    next(&r);
    drawn(&r);
    click(&r.h, inside(bounds), allow);
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(lines(&out).len(), 2, "a click before the prompt was armed answered: {:?}", lines(&out));
    settled(&r);
    click(&r.h, inside(bounds), allow);
    assert_eq!(wait_lines(&out, 3)[2], fill(3));

    // 4: an app's one-time code, a name the policy escaped: Allow always.
    next(&r);
    let now = settled(&r);
    picture(&r.h, "secret-approve-standing");
    let bounds = card(&r.before, &now);
    nothing_else_reaches(&mut r, bounds, &out, 3);
    click(&r.h, inside(bounds), last_button(&now, bounds));
    assert_eq!(wait_lines(&out, 4)[3], format!(r#"{{"choice":"standing","n":4,"valid":true,"window":"{space_window}"}}"#));

    // 5: a signature, a right-to-left name, not readable: Escape denies.
    next(&r);
    let now = settled(&r);
    picture(&r.h, "secret-approve-sign");
    let bounds = card(&r.before, &now);
    nothing_else_reaches(&mut r, bounds, &out, 4);
    xtest_reaches_nothing(&mut r, bounds, &out, 4);
    tap(&r.h, KEY_ESC);
    assert_eq!(wait_lines(&out, 5)[4], r#"{"choice":"deny","n":5,"valid":true,"window":""}"#);

    // 6: a change taller than the screen: its header and actions stay.
    // Review K2 rule 4: after that Deny the service's next approval is
    // busy for 3 s (the asker retries); the click comes once it is armed.
    next(&r);
    let now = settled(&r);
    std::thread::sleep(Duration::from_millis(800));
    picture(&r.h, "secret-change-long");
    let bounds = card(&r.before, &now);
    assert!(bounds.1 > 8 && bounds.3 < 800 - 8, "the card runs off the screen: {bounds:?}");
    // The person's move counts only once the prompt is armed (700 ms after
    // it showed): `settled` can return before that, and a move made earlier
    // is rightly ignored (the race 7eaa685a measured: 1/5 on master).
    std::thread::sleep(Duration::from_millis(800));
    click(&r.h, inside(bounds), last_button(&now, bounds));
    assert_eq!(wait_lines(&out, 7)[5..], [r#"{"choice":"accept","n":6,"valid":true,"window":""}"#, "done"]);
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
    environment_and_journal(&r, &[]);
}

/// #EDE-322: the approval for a person with a screen reader and a
/// keyboard. Its tree reads (who asks, the item, where it goes; never a
/// value); nothing is focused when it appears, an AT-SPI client's
/// `GrabFocus` and `DoAction` on Allow do nothing, the person's Enter on
/// a focus nobody moved answers nothing; their own Tab reaches Deny first,
/// then Allow once (the tree says which), and their Enter answers it.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed, dbus-daemon, at-spi2 and python3-gi"]
fn the_approval_reads_to_a_screen_reader_and_answers_the_persons_tab_and_enter() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let bus_dir = tempfile::tempdir().unwrap();
    let Some(a11y) = A11y::start(bus_dir.path()) else {
        eprintln!("skipped: no accessibility bus here (at-spi-bus-launcher, python3-gi)");
        return;
    };
    let r = rig_on(Some(&a11y.address));
    let out = r.dir.path().join("answers");
    start_asker(&r.h, &Plan { mode: "approve".into(), requests: vec![frame(agent_fill(), 1, 1)], out: out.clone() });
    settled(&r);
    let tree = a11y.probe(&["dump"]);
    assert!(tree["error"].is_null(), "{tree}");
    eprintln!("the approval's tree: {tree}");
    for name in ["Deny", "Allow once"] {
        assert!(!nodes(&tree, name).is_empty(), "the tree reads {name}: {tree}");
    }
    assert!(tree.to_string().contains("Hetzner"), "the tree reads the item's name: {tree}");
    assert!(tree["nodes"].as_array().unwrap().iter().all(|n| !focused(n) || n["role"] != "push button"), "a button is focused before the person moved the focus: {tree}");
    tap(&r.h, KEY_ENTER);
    let grabbed = a11y.probe(&["grab", "Allow once"]);
    assert!(nodes(&grabbed, "Allow once").iter().all(|n| !focused(n)), "GrabFocus moved the focus onto Allow once: {grabbed}");
    tap(&r.h, KEY_ENTER);
    let pressed = a11y.probe(&["press", "Allow once"]);
    eprintln!("DoAction on Allow once: {}", pressed["result"]);
    std::thread::sleep(Duration::from_millis(800));
    assert!(lines(&out).is_empty(), "Enter on a focus nobody moved, GrabFocus or DoAction answered: {:?}", lines(&out));
    // Re-check K2: a reading pause, Tab Tab Tab (each resting), two
    // letters, Enter: the letters disarm it and clear the focus.
    std::thread::sleep(Duration::from_millis(1200));
    for key in [KEY_TAB, KEY_TAB, KEY_TAB] {
        tap(&r.h, key);
        std::thread::sleep(Duration::from_millis(600));
    }
    for key in [KEY_K, KEY_E] {
        tap(&r.h, key);
        std::thread::sleep(Duration::from_millis(125));
    }
    tap(&r.h, KEY_ENTER);
    std::thread::sleep(Duration::from_millis(800));
    assert!(lines(&out).is_empty(), "a pause, Tab Tab Tab, two letters, Enter answered: {:?}", lines(&out));
    let tree = a11y.probe(&["dump"]);
    assert!(tree["nodes"].as_array().unwrap().iter().all(|n| !focused(n) || n["role"] != "push button"), "a stray key leaves no button focused: {tree}");
    // Review K2: the first Tab after a quiet keyboard (a second), Enter half
    // a second after the Tab that focused Allow once, which came half a
    // second after the one on Deny.
    std::thread::sleep(Duration::from_millis(1200));
    let first_tab = Instant::now();
    tap(&r.h, KEY_TAB);
    std::thread::sleep(Duration::from_millis(300));
    picture(&r.h, "secret-approve-tab-on-deny");
    let tree = a11y.probe(&["dump"]);
    assert!(nodes(&tree, "Deny").iter().any(|n| focused(n)), "the first Tab reaches Deny, and the tree says so: {tree}");
    std::thread::sleep((first_tab + Duration::from_millis(700)).saturating_duration_since(Instant::now()));
    tap(&r.h, KEY_TAB);
    std::thread::sleep(Duration::from_millis(300));
    picture(&r.h, "secret-approve-tab-on-allow");
    let tree = a11y.probe(&["dump"]);
    assert!(nodes(&tree, "Allow once").iter().any(|n| focused(n)), "the second Tab reaches Allow once, and the tree says so: {tree}");
    std::thread::sleep(Duration::from_millis(600));
    tap(&r.h, KEY_ENTER);
    let space_window = r.h.with(|ede| ede.spaces.iter().flat_map(|s| s.desk.space.elements().map(|w| ede_compositor::ipc::window_id(w).to_string()).collect::<Vec<_>>()).next().expect("the space's window"));
    assert_eq!(wait_lines(&out, 2), [format!(r#"{{"choice":"once","n":1,"valid":true,"window":"{space_window}"}}"#), "done".to_string()]);
    environment_and_journal(&r, &[]);
}

/// #EDE-322 (the reviewer's probe): the password prompt's field reads as a
/// "password text" with no Text or EditableText interface; an AT-SPI
/// client's `set_text_contents` puts nothing into it; while the person
/// types, the tree sends no text event and no event names a character;
/// Merge hands over what the person typed alone.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed, dbus-daemon, at-spi2 and python3-gi"]
fn the_password_field_reads_to_a_screen_reader_and_gives_it_no_text() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let bus_dir = tempfile::tempdir().unwrap();
    let Some(a11y) = A11y::start(bus_dir.path()) else {
        eprintln!("skipped: no accessibility bus here (at-spi-bus-launcher, python3-gi)");
        return;
    };
    let r = rig_on(Some(&a11y.address));
    let out = r.dir.path().join("password");
    start_asker(&r.h, &Plan { mode: "password".into(), requests: vec![password_frame(1)], out: out.clone() });
    let empty = settled(&r);
    let bounds = card(&r.before, &empty);
    let tree = a11y.probe(&["dump"]);
    assert!(tree["error"].is_null(), "{tree}");
    eprintln!("the password prompt's tree: {tree}");
    let field = with_role(&tree, "password text");
    assert_eq!(field.len(), 1, "the tree reads the password field: {tree}");
    assert!(focused(field[0]), "the password field is focused, so what the person types goes there: {tree}");
    assert!(!field[0]["interfaces"].as_array().unwrap().iter().any(|i| i == "Text" || i == "EditableText"), "the password's text is exported: {tree}");
    assert!(tree.to_string().contains("Passwords.kdbx"), "the tree reads the file it is for: {tree}");
    let set = a11y.probe(&["settext", "password text", "planted"]);
    assert_ne!(set["result"], true, "set_text_contents took: {set}");
    let listening = a11y.listen(3);
    for key in [KEY_F, KEY_A, KEY_K, KEY_E, KEY_MINUS, KEY_1] {
        tap(&r.h, key);
        std::thread::sleep(Duration::from_millis(60));
    }
    let heard = listening.heard();
    eprintln!("while the person typed: {heard}");
    for event in heard["events"].as_array().unwrap() {
        let kind = event["type"].as_str().unwrap_or("");
        assert!(!kind.starts_with("object:text-") && kind != "error", "the tree sent {event}");
        let data = event["data"].as_str().unwrap_or("");
        assert!(!event.to_string().contains("fake") && !["f", "a", "k", "e", "-", "1", "\u{2022}"].contains(&data), "an event names what was typed: {event}");
    }
    let typed = settled(&r);
    click(&r.h, inside(bounds), last_button(&typed, bounds));
    assert_eq!(wait_lines(&out, 2), ["merge:fake-1", "done"]);
    environment_and_journal(&r, &["fake-1", "planted"]);
}

/// #EDE-316 re-check: at 1024×600 an app's fill with every line it has
/// (its own name and hash, a name the policy cut on a space, the window
/// and its marks) fits the output; the body scrolls above the pinned
/// footer (`secret-approve-small` shows it), and Escape still denies.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn the_approval_prompt_fits_a_small_output() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = rig_at((1024, 600));
    let out = r.dir.path().join("answers");
    let package = Consumer::from_channel("package", Some("hetzner-console"), Some("sha256-9f2c4e1a7b3d")).unwrap();
    let long = use_(package, shown_item(&"Hetzner Console ".repeat(20), "Passwords.kdbx"), Operation::UseLogin, Destination::Fill { space: 1, field: "password".into() }, None);
    start_asker(&r.h, &Plan { mode: "approve".into(), requests: vec![frame(long, 1, 1)], out: out.clone() });
    let now = settled(&r);
    picture(&r.h, "secret-approve-small");
    let bounds = card(&r.before, &now);
    assert!(bounds.0 > 0 && bounds.1 > 0 && bounds.2 < 1024 && bounds.3 < 600, "the card runs off the output: {bounds:?}");
    nothing_else_reaches(&mut r, bounds, &out, 0);
    // The person's wheel over the body scrolls it: the lines under the
    // footer come up, the footer stays.
    let (x, y) = (bounds.0 + 60, bounds.1 + 300);
    wheel(&r.h, (x, y), 400.0);
    let footer_y = bounds.3 - 40;
    wait("the body never scrolled", || {
        let after = r.h.capture(0);
        (bounds.1 + 120..footer_y - 140).any(|y| after.at(x, y) != now.at(x, y)) && (footer_y..bounds.3).all(|y| after.at(x + 300, y) == now.at(x + 300, y))
    });
    settled(&r);
    picture(&r.h, "secret-approve-small-scrolled");
    tap(&r.h, KEY_ESC);
    // A fill's answer names the window, a Deny's too.
    let space_window = r.h.with(|ede| ede.spaces.iter().flat_map(|s| s.desk.space.elements().map(|w| ede_compositor::ipc::window_id(w).to_string()).collect::<Vec<_>>()).next().expect("the space's window"));
    assert_eq!(wait_lines(&out, 2), [format!(r#"{{"choice":"deny","n":1,"valid":true,"window":"{space_window}"}}"#), "done".to_string()]);
}

/// #EXP-2791: an agent's action in an app that sends to people, confirmed
/// per call: the real card shows the policy's words (`secret-act-call`,
/// whole on a tall output: nothing to scroll); nothing but the person
/// reaches it; its last button is Allow once, and the answer names the
/// digest the policy made.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn an_action_prompt_takes_only_the_persons_allow_once() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = rig_at((1280, 1400));
    let out = r.dir.path().join("answers");
    start_asker(&r.h, &Plan { mode: "approve".into(), requests: vec![frame(agent_message(), 1, 1)], out: out.clone() });
    let now = settled(&r);
    picture(&r.h, "secret-act-call");
    let bounds = card(&r.before, &now);
    assert!(bounds.1 > 8 && bounds.3 < 1400 - 8, "the card runs off the screen: {bounds:?}");
    nothing_else_reaches(&mut r, bounds, &out, 0);
    click(&r.h, inside(bounds), last_button(&now, bounds));
    assert_eq!(wait_lines(&out, 2), [ONCE, "done"]);
}

const ONCE: &str = r#"{"choice":"once","n":1,"valid":true,"window":""}"#;

/// #EXP-2791 (#359's review): at 1280x800 the same call's body is taller
/// than the card. Allow once counts only after the person's wheel brought
/// its end into view (`secret-act-call-laptop-unarmed` shows the cue,
/// `secret-act-call-laptop-armed` the end); nobody else's input scrolls
/// it, and an output that shrinks under a prompt that fitted holds it
/// again.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn a_per_call_action_counts_only_once_its_whole_body_was_shown() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let refused = |r: &Rig, out: &Path, bounds, allow, why: &str| {
        click(&r.h, inside(bounds), allow);
        std::thread::sleep(Duration::from_millis(1000));
        assert!(lines(out).is_empty(), "{why}: {:?}", lines(out));
        assert_eq!(layers(&r.h), 1, "{why}: the prompt went");
    };
    // The card's actions: a strip through Allow once, down to its edge.
    let strip = |f: &Frame, bounds: (i32, i32, i32, i32), allow: (i32, i32)| -> Vec<u32> { (allow.1 - 30..bounds.3).map(|y| f.at(allow.0, y)).collect() };
    let (bounds, allow, body, actions);
    {
        let mut r = rig_at((1280, 800));
        let out = r.dir.path().join("answers");
        start_asker(&r.h, &Plan { mode: "approve".into(), requests: vec![frame(agent_message(), 1, 1)], out: out.clone() });
        let now = settled(&r);
        picture(&r.h, "secret-act-call-laptop-unarmed");
        bounds = card(&r.before, &now);
        assert!(bounds.1 > 8 && bounds.3 < 800 - 8, "the card runs off the screen: {bounds:?}");
        allow = last_button(&now, bounds);
        actions = strip(&now, bounds, allow);
        body = ((bounds.0 + bounds.2) / 2, (bounds.1 + bounds.3) / 2);
        nothing_else_reaches(&mut r, bounds, &out, 0);
        let after = settled(&r);
        assert!((bounds.1..bounds.3).all(|y| after.at(body.0 - 100, y) == now.at(body.0 - 100, y)), "something but the person scrolled the body");
        refused(&r, &out, bounds, allow, "allowed with the end unseen");
        wheel(&r.h, body, 60.0);
        settled(&r);
        refused(&r, &out, bounds, allow, "allowed part of the way down");
        wheel(&r.h, body, 4000.0);
        settled(&r);
        picture(&r.h, "secret-act-call-laptop-armed");
        click(&r.h, inside(bounds), allow);
        assert_eq!(wait_lines(&out, 2), [ONCE, "done"]);
    }

    // The same call on a tall output fits; the output shrinks to the
    // laptop's: #EDE-322, a press prompt whose output changes ends,
    // unanswered (its asker reads why), so nothing it showed counts on the
    // new size; the gate's own hold on a resize covers a size change that
    // is no output change.
    let r = rig_at((1280, 1400));
    let out = r.dir.path().join("answers");
    start_asker(&r.h, &Plan { mode: "approve".into(), requests: vec![frame(agent_message(), 1, 1)], out: out.clone() });
    settled(&r);
    r.h.with(|ede| {
        let output = ede.output_named("HEADLESS-1").unwrap();
        output.change_current_state(Some(smithay::output::Mode { size: (1280, 800).into(), refresh: 60_000 }), None, None, None);
        ede.output_resized(&output);
    });
    assert_eq!(wait_lines(&out, 2), [ede_protocol::prompt::DISPLAY_CHANGED, "done"]);
    wait("the ended prompt stayed", || layers(&r.h) == 0);
    let _ = (strip, actions, body);
}

/// #EXP-2791 (#403): a login an agent session was allowed for the session
/// is asked again once its tree has read outside text; the real card names
/// what it read first. Built through the policy: granted under no labels,
/// then decided under eleven (eight shown, "and 3 more"). On a small output
/// (1280x600) the body is taller than the card: `secret-use-reask-top` is
/// what shows before scrolling, `secret-use-reask-end` the end; nothing but
/// the person reaches it.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn a_use_after_outside_text_is_asked_again_and_says_what_it_read() {
    use ede_secrets::{
        adapter::{ItemId, ItemKind},
        audit::{Audit, FileHead, FileSink},
        grants::{MemoryGrants, MemorySettings},
        policy::{Answer, Approval, Catalog, Choice, Decision, ItemInfo, ItemRef, Label, Now, Policy, Request},
    };
    struct One(ItemInfo);
    impl Catalog for One {
        fn item(&self, item: &ItemRef) -> Option<ItemInfo> {
            (*item == self.0.item).then(|| self.0.clone())
        }
        fn backend_name(&self, _: &BackendId) -> Option<String> {
            Some("Passwords.kdbx".into())
        }
    }
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let state = tempfile::tempdir().unwrap();
    let log = state.path().join("log");
    let audit = Audit::open_files(FileSink::open(&log).unwrap(), FileHead::open(state.path().join("head"), &log).unwrap(), UnixTime(1_800_000_000)).unwrap();
    let item = ItemRef { backend: BackendId("vault".into()), id: ItemId("e1".into()) };
    let catalog = One(ItemInfo { item: item.clone(), name: "Hetzner".into(), kind: ItemKind::Login, folder: vec!["Work".into(), "Servers".into()] });
    let (mut policy, seat) = Policy::new(Box::new(catalog), Box::new(MemorySettings::default()), Box::new(MemoryGrants::default()), audit).unwrap();
    let now = Now::new(UnixTime(1_800_000_000), 100_000_000_000);
    let agent = Consumer::from_channel("session", Some(OWNER), None).unwrap();
    let login = || Request { item: item.clone(), operation: Operation::UseLogin, destination: Destination::Pipe, payload: Vec::new() };
    let ask = |policy: &mut Policy, labels: &std::collections::BTreeSet<Label>| match policy.decide(&agent, &Default::default(), labels, login(), now) {
        Decision::Ask { ticket } => ticket,
        other => panic!("an ask: {other:?}"),
    };
    let first = ask(&mut policy, &Default::default());
    let proof = seat.answered(&first, Answer::Use(Choice::Session));
    assert!(matches!(policy.approve(first.ticket, first.digest, Choice::Session, proof, now), Ok(Approval::Granted { .. })));
    assert!(matches!(policy.decide(&agent, &Default::default(), &Default::default(), login(), now), Decision::Allow { .. }), "the grant holds while nothing was read");
    let read = ["calendar", "chat", "docs", "forum", "issues", "mail", "notes", "sheets", "tickets", "web", "wiki"].into_iter().map(|p| Label::untrusted(&format!("{p}-wrapper"))).collect();
    let again = ask(&mut policy, &read);
    let PromptSubject::Use { facts, .. } = &again.subject else { panic!("a use") };
    assert_eq!((facts.sources.len(), facts.more), (8, 3));

    let mut r = rig_at((1280, 600));
    let out = r.dir.path().join("answers");
    let request = serde_json::from_slice(&sealed::approve_frame(&again, Some(Position { index: 1, of: 1 }))).unwrap();
    start_asker(&r.h, &Plan { mode: "approve".into(), requests: vec![request], out: out.clone() });
    let top = settled(&r);
    picture(&r.h, "secret-use-reask-top");
    let bounds = card(&r.before, &top);
    assert!(bounds.1 > 8 && bounds.3 < 600 - 8, "the card runs off the screen: {bounds:?}");
    nothing_else_reaches(&mut r, bounds, &out, 0);
    let body = ((bounds.0 + bounds.2) / 2, (bounds.1 + bounds.3) / 2);
    wheel(&r.h, body, 4000.0);
    let end = settled(&r);
    assert!((bounds.1..bounds.3).any(|y| end.at(body.0 - 100, y) != top.at(body.0 - 100, y)), "the body fits: nothing to scroll");
    picture(&r.h, "secret-use-reask-end");
    tap(&r.h, KEY_ESC);
    assert_eq!(wait_lines(&out, 2), [r#"{"choice":"deny","n":1,"valid":true,"window":""}"#, "done"]);
    drop(r);
    // #403's read: at 1280x360 the body still shows one line to scroll
    // (`secret-use-reask-360`); at 1280x350 it has no room for one and the
    // card says the screen is too small (`secret-use-reask-too-small`).
    // Both keep the card, with every button, on the screen.
    for (height, name) in [(360, "secret-use-reask-360"), (350, "secret-use-reask-too-small")] {
        let mut r = rig_at((1280, height));
        let out = r.dir.path().join("answers");
        let request = serde_json::from_slice(&sealed::approve_frame(&again, Some(Position { index: 1, of: 1 }))).unwrap();
        start_asker(&r.h, &Plan { mode: "approve".into(), requests: vec![request], out: out.clone() });
        let small = settled(&r);
        picture(&r.h, name);
        let bounds = card(&r.before, &small);
        assert!(bounds.1 >= 0 && bounds.3 <= height, "the card runs off the screen at {height}: {bounds:?}");
        nothing_else_reaches(&mut r, bounds, &out, 0);
        tap(&r.h, KEY_ESC);
        assert_eq!(wait_lines(&out, 2), [r#"{"choice":"deny","n":1,"valid":true,"window":""}"#, "done"]);
    }
    // The lead's fail-closed case: at 1280x300 header, gaps and footer no
    // longer fit (`secret-use-reask-300`): held, the too-small line, the
    // buttons below the card; Escape still answers Deny.
    let r = rig_at((1280, 300));
    let out = r.dir.path().join("answers");
    let request = serde_json::from_slice(&sealed::approve_frame(&again, Some(Position { index: 1, of: 1 }))).unwrap();
    start_asker(&r.h, &Plan { mode: "approve".into(), requests: vec![request], out: out.clone() });
    settled(&r);
    picture(&r.h, "secret-use-reask-300");
    tap(&r.h, KEY_ESC);
    assert_eq!(wait_lines(&out, 2), [r#"{"choice":"deny","n":1,"valid":true,"window":""}"#, "done"]);
}

/// The call of `packages/ede/fixtures/secrets-act.json`'s `prompt`, as the
/// policy shows it: a message to a room, with a list of people, an
/// attachment and a secret's slot, from a session that has read another
/// app's content.
fn agent_message() -> PromptSubject {
    let fixture: serde_json::Value = serde_json::from_str(include_str!("../../../../../packages/ede/fixtures/secrets-act.json")).unwrap();
    let (call, prompt) = (&fixture["request"], &fixture["prompt"]);
    let act: ShownAct = serde_json::from_value(serde_json::json!({
        "asker": call["asker"],
        "provider": call["provider"],
        "op": call["op"],
        "destination": call["destination"],
        "class": prompt["request"]["class"],
        "per_call": true,
        "facts": prompt["labels"],
        "more_facts": 0,
        "arguments": prompt["request"]["arguments"],
        "marked": false,
    }))
    .unwrap();
    PromptSubject::Act { consumer: Consumer::from_channel("session", Some(OWNER), None).unwrap(), act }
}

/// Review S1, S8: the prompt got only the allowed variables, and wrote
/// nothing of `secrets` to its stderr (the journal) though started with
/// `RUST_LOG=trace`.
fn environment_and_journal(r: &Rig, secrets: &[&str]) {
    let env = r.env();
    assert!(!env.is_empty(), "the prompt's environment was not written");
    for name in &env {
        assert!(["LANG", "LC_ALL", "LC_CTYPE", "XDG_RUNTIME_DIR", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "EDE_CONTROL_FD", "VK_LOADER_LAYERS_DISABLE", "VK_LOADER_LAYERS_ALLOW", "VK_IMPLICIT_LAYER_PATH", "DBUS_SESSION_BUS_ADDRESS", "AT_SPI_BUS_ADDRESS", "PWD", "SHLVL", "_"].contains(&name.as_str()), "the prompt got {name}");
    }
    let log = r.log();
    assert!(!log.contains("TRACE") && !log.contains("DEBUG"), "a trace or debug line in the journal");
    for secret in secrets {
        assert!(!log.contains(secret), "the journal holds a secret");
    }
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
    conn.xtest_fake_input(6, 0, 0, root, x as i16 - 20, y as i16 - 20, 0).unwrap();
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

fn password_frame(copies: u32) -> serde_json::Value {
    serde_json::json!({"ticket": TicketId([9; 32]), "file": "Passwords.kdbx", "copies": copies})
}

/// The password prompt: who asks and what for; the person types (the
/// window under it gets none of it, a virtual keyboard adds nothing),
/// Enter does not merge, a click on Merge hands the bytes to the asker and
/// nobody else, and the journal holds none of it. A second one: Escape
/// cancels and the asker gets no bytes.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn the_password_prompt_hands_the_password_to_its_requester_alone() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = rig();
    let out = r.dir.path().join("password");
    start_asker(&r.h, &Plan { mode: "password".into(), requests: vec![password_frame(2), password_frame(1)], out: out.clone() });
    // #EDE-322 (PR C): before the person's Ctrl+Alt+Delete nothing is typed.
    unarmed(&r);
    picture(&r.h, "secret-password-unarmed");
    for key in [KEY_F, KEY_A, KEY_K, KEY_E] {
        tap(&r.h, key);
    }
    // (The merge below hands over exactly what was typed after the chord.)
    // Review C1: a password is typed: a virtual keyboard's chord (a
    // remapper's is the person's only keyboard) arms it.
    assert!(!secret_armed(&r.h));
    assert_eq!(chord_from(&r.h, Some(false)), ede_protocol::prompt::arm_chord::ArmedKind::SecretPassword.virtual_line());
    assert!(secret_armed(&r.h), "a virtual keyboard's chord did not arm the password prompt");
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
    click(&r.h, inside(bounds), last_button(&typed, bounds));
    // The person's Space (from `nothing_else_reaches`) typed one; the
    // virtual keyboard's `a` is not in it.
    assert_eq!(wait_lines(&out, 1), ["merge:fake-1 "]);

    // The second: Escape cancels.
    wait("the answered prompt stayed", || layers(&r.h) == 0);
    wait("the second password prompt never showed", || layers(&r.h) == 1);
    settled(&r);
    tap(&r.h, KEY_A);
    tap(&r.h, KEY_ESC);
    assert_eq!(wait_lines(&out, 3)[1..], ["cancel", "done"]);
    wait("the prompt stayed after Escape", || layers(&r.h) == 0);
    environment_and_journal(&r, &["fake-1"]);
}

/// #EDE-322: the display changes under the armed password prompt: it stays,
/// waits for the next Ctrl+Alt+Delete and takes no key until then.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn the_password_prompt_waits_for_the_chord_again_after_a_display_change() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let r = rig();
    let out = r.dir.path().join("password");
    start_asker(&r.h, &Plan { mode: "password".into(), requests: vec![password_frame(1)], out: out.clone() });
    unarmed(&r);
    for (what, change) in [
        ("scale", ede_protocol::OutputSet { scale: Some(1.5), ..Default::default() }),
        ("rotation", ede_protocol::OutputSet { transform: Some("180".into()), ..Default::default() }),
    ] {
        chord(&r.h);
        assert!(secret_armed(&r.h), "{what}: the chord did not arm it");
        r.h.ipc().set_output_with("HEADLESS-1", &change).unwrap();
        assert!(!secret_armed(&r.h), "{what}: still armed where it is now");
        assert!(r.h.with(|ede| ede.secret_prompt_up()), "{what}: the typed prompt went");
        unarmed(&r);
        for key in [KEY_F, KEY_A] {
            tap(&r.h, key);
        }
        assert!(lines(&out).is_empty(), "{what}: a key reached it unarmed: {:?}", lines(&out));
    }
    // Upright at scale 1 again (one more change: unarmed again), then the
    // person's chord, their keys and their click on Merge.
    r.h.ipc().set_output_with("HEADLESS-1", &ede_protocol::OutputSet { scale: Some(1.0), transform: Some("normal".into()), ..Default::default() }).unwrap();
    assert!(!secret_armed(&r.h));
    let empty = settled(&r);
    let bounds = card(&r.before, &empty);
    for key in [KEY_K, KEY_E] {
        tap(&r.h, key);
    }
    let typed = unarmed(&r);
    click(&r.h, inside(bounds), last_button(&typed, bounds));
    assert_eq!(wait_lines(&out, 1)[0], "merge:ke", "exactly what was typed after the last chord");
}

/// A request whose digest is not its content's, and one with a name that
/// writes its own lines (a digest over it, but the display rule refuses
/// it), show nothing: each prompt ends and the asker reads no answer.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn a_request_that_must_not_show_shows_nothing() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let r = rig();
    let out = r.dir.path().join("answers");
    let mut swapped = frame(agent_fill(), 1, 2);
    swapped["prompt"]["subject"]["item"]["name"] = "Bank".into();
    let lines_of_its_own = use_(Consumer::from_channel("session", Some(OWNER), None).unwrap(), ShownItem { backend: "vault".into(), backend_name: "Passwords.kdbx".into(), id: "e1".into(), name: "Hetzner\u{2028}Allow always".into(), folder: vec![], marked: false }, Operation::UseLogin, Destination::Pipe, None);
    start_asker(&r.h, &Plan { mode: "approve".into(), requests: vec![swapped, frame(lines_of_its_own, 2, 2)], out: out.clone() });
    assert_eq!(wait_lines(&out, 3), ["closed", "closed", "done"]);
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

/// Review S7: the sealed binary is an absolute path next to the
/// compositor or in /usr/bin, never one `PATH` names.
#[test]
fn the_sealed_binary_is_never_looked_up_on_path() {
    use ede_compositor::sealed::sealed_binary_in;
    let dir = tempfile::tempdir().unwrap();
    let here = dir.path().join("exponential-sealed");
    let missing = dir.path().join("nowhere/exponential-sealed");
    assert_eq!(sealed_binary_in(Some(&missing), &missing), None);
    assert_eq!(sealed_binary_in(Some(Path::new("exponential-sealed")), Path::new("bin/exponential-sealed")), None, "a relative path");
    std::fs::write(&here, b"").unwrap();
    assert_eq!(sealed_binary_in(Some(&here), &missing).as_deref(), here.to_str());
    assert_eq!(sealed_binary_in(Some(&missing), &here).as_deref(), here.to_str());
    std::fs::create_dir_all(dir.path().join("path")).unwrap();
    std::fs::write(dir.path().join("path/exponential-sealed"), b"").unwrap();
    let path = format!("{}:{}", dir.path().join("path").display(), std::env::var("PATH").unwrap_or_default());
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("PATH", &path) };
    assert!(ede_compositor::sealed::sealed_binary().is_none_or(|b| Path::new(&b).is_absolute() && !b.starts_with(dir.path().to_str().unwrap())));
}

/// Review S8: a secret prompt's environment is an allow list.
#[test]
fn a_secret_prompt_gets_only_the_allowed_environment() {
    use std::ffi::OsString;
    let base: Vec<(OsString, OsString)> = ["RUST_LOG", "EXP_SENTRY_DSN", "XDG_CONFIG_HOME", "XDG_DATA_DIRS", "FONTCONFIG_FILE", "XKB_DEFAULT_LAYOUT", "XCOMPOSEFILE", "GTK_MODULES", "GIO_EXTRA_MODULES", "MESA_LOADER_DRIVER_OVERRIDE", "WGPU_BACKEND", "XCURSOR_PATH", "PATH", "LD_PRELOAD", "HOME", "LANG", "XDG_RUNTIME_DIR"]
        .into_iter()
        .map(|k| (OsString::from(k), OsString::from("fake")))
        .collect();
    let env = ede_compositor::helpers::sealed_env(base, Some(std::ffi::OsStr::new("wayland-9")));
    let names: Vec<String> = env.iter().map(|(k, _)| k.to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["LANG", "XDG_RUNTIME_DIR", "VK_LOADER_LAYERS_DISABLE", "VK_LOADER_LAYERS_ALLOW", "VK_IMPLICIT_LAYER_PATH", "WAYLAND_DISPLAY"]);
}

/// #EDE-322: the lock and the polkit agent get the same allow list, and
/// only what each needs besides: the session bus (its read-only tree),
/// the lock its pinned clock, polkit its logind session. Never a log
/// filter, crash reporting, the library path, `USER` (the lock asks the
/// system who it runs as) or the person's configuration.
#[test]
fn the_lock_and_polkit_get_only_the_allowed_environment() {
    use ede_compositor::helpers::{sealed_env_also, SEALED_A11Y, SEALED_LOCK_ALSO, SEALED_POLKIT_ALSO};
    use std::ffi::OsString;
    let base: Vec<(OsString, OsString)> = ["RUST_LOG", "EXP_SENTRY_DSN", "EXP_DIAGNOSTICS", "LD_LIBRARY_PATH", "LD_PRELOAD", "USER", "HOME", "XDG_CONFIG_HOME", "PATH", "DBUS_SESSION_BUS_ADDRESS", "DBUS_SYSTEM_BUS_ADDRESS", "XDG_SESSION_ID", "EDE_SHELL_CLOCK", "LANG", "XDG_RUNTIME_DIR"]
        .into_iter()
        .map(|k| (OsString::from(k), OsString::from("fake")))
        .collect();
    let names = |also: &[&str]| -> Vec<String> { sealed_env_also(base.clone(), None, also).iter().map(|(k, _)| k.to_string_lossy().into_owned()).filter(|k| !k.starts_with("VK_")).collect() };
    assert_eq!(names(&SEALED_A11Y), ["DBUS_SESSION_BUS_ADDRESS", "LANG", "XDG_RUNTIME_DIR"]);
    assert_eq!(names(&SEALED_LOCK_ALSO), ["DBUS_SESSION_BUS_ADDRESS", "EDE_SHELL_CLOCK", "LANG", "XDG_RUNTIME_DIR"]);
    assert_eq!(names(&SEALED_POLKIT_ALSO), ["DBUS_SESSION_BUS_ADDRESS", "XDG_SESSION_ID", "LANG", "XDG_RUNTIME_DIR"]);
}
