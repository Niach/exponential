//! #EDE-322: consent, the share chooser, the lock and the polkit prompt on
//! the secret prompts' protections (#EDE-316).
//!
//! - A surface is sealed only on a Wayland client the compositor made for a
//!   process it started itself; the installed `exponential-sealed` started
//!   by anything else (by hand, with `LD_PRELOAD`) is not.
//! - Only allowed askers raise consent (root holding the shell's grant) and
//!   the share chooser (the portal, root); the prompt takes its request on
//!   its own channel, once.
//! - While any sealed prompt is up (the lock, the polkit prompt, consent,
//!   the share chooser) the bindings path is refused.
//! - The real binary (`EDE_SEALED_BIN=<path> cargo test -p ede-compositor
//!   --test sealed_prompts -- --ignored --test-threads=1`): a copy started
//!   by hand shows nothing; the consent prompt answers Allow only to the
//!   person's own click or their own Tab, never to Enter or Space alone,
//!   the bindings path or an AT-SPI client's `GrabFocus`; the lock's and
//!   the consent's accessibility trees still read (`tests/atspi_probe.py`,
//!   on a session bus and an accessibility bus of the test's own;
//!   `EDE_PICTURES=<dir>` writes the pictures).

mod common;

use std::{
    os::unix::{fs::DirBuilderExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{mpsc, Mutex},
    time::{Duration, Instant},
};

use common::{prompt as fake, Session};
use ede_compositor::virtual_input::Prompt as VirtualPrompt;
use ede_compositor::{
    backend::headless::{Frame, Harness},
    helpers::Kind,
    Config,
};
use ede_protocol::{
    prompt::{self, Consent, SealedPrompt},
    Capability, Error, ErrorCode, InputEvent, SessionId,
};
use smithay::backend::input::{ButtonState, KeyState};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Anchor;

/// Tests that point `XDG_RUNTIME_DIR` (or the bus) at their own run one at a time.
static ENV: Mutex<()> = Mutex::new(());

// evdev codes (a client's wl_keyboard sees these; the seat takes +8).
const KEY_ESC: u32 = 1;
const KEY_TAB: u32 = 15;
const KEY_ENTER: u32 = 28;
const KEY_A: u32 = 30;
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

/// The stand-in prompt's role (the compositor runs this binary as it).
#[test]
#[ignore = "#EDE-322: the compositor runs it as a sealed prompt"]
fn role_prompt() {
    fake::role();
}

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    Harness::start(Config::default(), &[(800, 600)])
}

fn sealed_layers(h: &Harness) -> usize {
    h.with(|ede| ede.desk.space.outputs().map(|o| smithay::desktop::layer_map_for_output(o).layers().filter(|l| ede_compositor::sealed::layer_origin(l).sealed).count()).sum())
}

fn layers(h: &Harness) -> usize {
    h.with(|ede| ede.desk.space.outputs().map(|o| smithay::desktop::layer_map_for_output(o).layers().count()).sum())
}

fn ended(h: &Harness) {
    wait("the ended prompt stayed", || {
        h.with(|ede| {
            ede.sealed_prompts_tick();
            ede.prompts.open.is_empty()
        })
    });
}

/// The bindings path (a root grant's "person's own input").
fn bindings(root: &mut ede_protocol::Client) -> Result<(), Error> {
    root.input_as_person(InputEvent::Key { key: KEY_A, pressed: true })?;
    root.input_as_person(InputEvent::Key { key: KEY_A, pressed: false })
}

/// Who may raise a sealed prompt: consent root (the shell's grant) alone,
/// the chooser the portal and root; nobody but the prompt takes its
/// request, and only once; nothing opens while locked. The prompt the
/// compositor started is sealed, and the bindings path is refused while it
/// is up.
#[test]
fn only_the_shell_raises_consent_and_only_the_portal_the_chooser() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("prompt");
    let hold = fake::script(dir.path(), "hold", &out);
    h.with(move |ede| ede.prompts.binary = Some(hold));
    let mut root = h.ipc();
    assert_eq!(code(root.take_sealed_request().unwrap_err()), ErrorCode::Forbidden, "root takes no request");

    // An agent's grant, and one named like the portal asking for consent.
    let agent = root.mint(SessionId::new("agent").unwrap(), vec![Capability::Ui, Capability::Capture, Capability::InputPerson], None).unwrap();
    let mut agent = h.ipc_with(agent.token).unwrap();
    for p in [SealedPrompt::Consent, SealedPrompt::Share] {
        assert_eq!(code(agent.open_sealed_prompt(p).unwrap_err()), ErrorCode::Forbidden, "an agent's grant: {p:?}");
    }
    let portal = root.mint(SessionId::new("ede-portal").unwrap(), vec![Capability::Capture, Capability::InputPerson, Capability::Ui], None).unwrap();
    let mut portal = h.ipc_with(portal.token).unwrap();
    assert_eq!(code(portal.open_sealed_prompt(SealedPrompt::Consent).unwrap_err()), ErrorCode::Forbidden, "the portal asks no consent");
    assert!(h.with(|ede| ede.prompts.open.is_empty()));
    bindings(&mut root).expect("the bindings path with no prompt up");

    // The shell's consent: the compositor's child takes the request on its
    // own channel, once; its layer is sealed; the bindings are refused.
    let fd = root.open_sealed_prompt(SealedPrompt::Consent).unwrap();
    let mut asker = UnixStream::from(fd);
    prompt::write_json(&mut asker, &Consent::new("Change your desktop?", "The Assistant wants to write “panel”.")).unwrap();
    wait("the prompt never took its request", || fake::lines(&out).iter().any(|l| l == "drawn"));
    let said = fake::lines(&out);
    assert_eq!(said[..3], ["mode consent", "took consent", "again forbidden"], "{said:?}");
    assert!(said[3].starts_with("request {\"title\":\"Change your desktop?\""), "{said:?}");
    wait("the prompt's layer is not sealed", || sealed_layers(&h) == 1);
    assert_eq!(h.ipc().capture(ede_protocol::CaptureTarget::Output { name: "HEADLESS-1".into() }).unwrap().at(400, 10), BLACK, "a capture shows the prompt");
    assert_eq!(code(bindings(&mut root).unwrap_err()), ErrorCode::Forbidden, "the bindings path while consent is up");
    assert_eq!(h.with(|ede| ede.sealed_prompt_kind()), Some(VirtualPrompt::Press), "#EDE-323: consent is answered by a press");
    assert_eq!(code(agent.take_sealed_request().unwrap_err()), ErrorCode::Forbidden, "another connection takes no request");
    drop(asker);
    ended(&h);
    wait("the prompt's layer stayed", || layers(&h) == 0);
    bindings(&mut root).expect("the bindings path once the prompt ended");
    assert_eq!(h.with(|ede| ede.sealed_prompt_kind()), None);

    // The portal's chooser (its unit's grant while the compositor starts no helpers).
    std::fs::remove_file(&out).unwrap();
    let picks = fake::script(dir.path(), "picks", &out);
    h.with(move |ede| ede.prompts.binary = Some(picks));
    let fd = portal.open_sealed_prompt(SealedPrompt::Share).unwrap();
    let answer = prompt::ask(fd, br#"{"app_id": "org.example.Viewer", "types": ["monitor"]}"#).unwrap();
    assert_eq!(answer.as_deref(), Some(&b"output:HEADLESS-1"[..]));
    assert_eq!(fake::lines(&out)[..2], ["mode share", "took share"]);
    ended(&h);

    // Locked: nothing opens.
    let token = h.with(|ede| ede.begin_sealed_lock_as(std::process::id()));
    assert_eq!(code(root.open_sealed_prompt(SealedPrompt::Consent).unwrap_err()), ErrorCode::Unavailable, "while locked");
    h.with(move |ede| ede.sealed_unlock(&token, None, None)).unwrap();
}

/// While any sealed prompt is up the bindings path (a root grant's keys
/// and clicks, which reach protected surfaces like a real keyboard) is
/// refused: the sealed lock, a sealed surface on an output (the polkit
/// prompt the compositor started), consent.
#[test]
fn the_bindings_path_is_refused_while_any_sealed_prompt_is_up() {
    let h = harness();
    let mut root = h.ipc();
    bindings(&mut root).expect("no prompt");
    assert_eq!(h.with(|ede| ede.sealed_prompt_kind()), None);

    // The sealed lock.
    let token = h.with(|ede| ede.begin_sealed_lock_as(std::process::id()));
    assert_eq!(code(bindings(&mut root).unwrap_err()), ErrorCode::Forbidden, "the lock");
    assert_eq!(h.with(|ede| ede.sealed_prompt_kind()), Some(VirtualPrompt::Typed), "#EDE-323: the lock takes a typed password");
    assert_eq!(code(root.input_as_person(InputEvent::PointerButton { button: BTN_LEFT, pressed: true }).unwrap_err()), ErrorCode::Forbidden, "the lock: a click");
    h.with(move |ede| ede.sealed_unlock(&token, None, None)).unwrap();
    bindings(&mut root).expect("unlocked");

    // The polkit prompt: a layer on a client the compositor made for a
    // sealed prompt (as for `exponential-sealed polkit`, its helper).
    let (_client, fd) = h.with(|ede| ede.helper_wayland_client(Kind::Sealed)).unwrap();
    let mut polkit = Session::connect(UnixStream::from(fd));
    let layer = polkit.layer("exponential-sealed", Anchor::Top | Anchor::Left | Anchor::Right, (0, 60), 0);
    polkit.draw_layer(&layer, fake::RED);
    wait("the polkit prompt's layer is not sealed", || sealed_layers(&h) == 1);
    assert_eq!(code(bindings(&mut root).unwrap_err()), ErrorCode::Forbidden, "the polkit prompt");
    assert_eq!(h.with(|ede| ede.sealed_prompt_kind()), Some(VirtualPrompt::Typed), "#EDE-323: polkit takes a typed password");
    layer.layer.destroy();
    layer.surface.destroy();
    polkit.roundtrip();
    wait("the polkit prompt's layer stayed", || layers(&h) == 0);
    bindings(&mut root).expect("the polkit prompt closed");
}

/// The reviewer's reproduction: the INSTALLED `exponential-sealed` (root's
/// file, where the compositor once trusted it by identity) started by hand
/// from an ordinary process, plainly and with `LD_PRELOAD`, gets no sealed
/// surface: it shows nothing (exit 3) or, an older build, an ordinary
/// surface a capture sees. Skipped where none is installed.
#[test]
fn the_installed_sealed_binary_started_by_hand_is_not_sealed() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let installed = PathBuf::from("/usr/bin/exponential-sealed");
    if ede_compositor::peer::Installed::of(&[("exponential-sealed".into(), installed.clone())]).paths().is_empty() {
        eprintln!("skipped: no root-owned {} here", installed.display());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("run");
    std::fs::DirBuilder::new().mode(0o700).create(&runtime).unwrap();
    // Under ENV: no other test reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_RUNTIME_DIR", &runtime) };
    let h = harness();
    let display = h.with(|ede| ede.listen()).unwrap();
    let libm = ["/lib/x86_64-linux-gnu/libm.so.6", "/usr/lib/x86_64-linux-gnu/libm.so.6", "/lib64/libm.so.6"].into_iter().find(|p| Path::new(p).exists());
    for preload in [None, libm] {
        let mut command = Command::new(&installed);
        command.args(["consent", "--title", "Install the package list?", "--body", "An agent asks."]).env("WAYLAND_DISPLAY", &display).env("XDG_RUNTIME_DIR", &runtime).env_remove("WAYLAND_SOCKET").env_remove("EDE_CONTROL_FD").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        if let Some(lib) = preload {
            command.env("LD_PRELOAD", lib);
        }
        let mut child = Kill(command.spawn().unwrap());
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut status = None;
        while Instant::now() < deadline && layers(&h) == 0 {
            if let Some(s) = child.0.try_wait().unwrap() {
                status = Some(s);
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(sealed_layers(&h), 0, "the installed binary started by hand (LD_PRELOAD {preload:?}) got a sealed surface");
        match status {
            Some(status) => assert!(!status.success(), "it exited {status} with nothing shown"),
            None if layers(&h) > 0 => {
                // An older build drew: an ordinary surface, in captures.
                std::thread::sleep(Duration::from_secs(2));
                assert_eq!(sealed_layers(&h), 0);
                let shot = h.ipc().capture(ede_protocol::CaptureTarget::Output { name: "HEADLESS-1".into() }).unwrap();
                assert!(shot.pixels.chunks(4).any(|p| p[..3].iter().any(|b| *b != 0)), "the hand-started prompt is black in a capture (LD_PRELOAD {preload:?})");
            }
            None => panic!("it neither showed nor ended"),
        }
        drop(child);
        wait("its surface stayed", || layers(&h) == 0);
    }
}

struct Kill(Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// ---- the real prompt -------------------------------------------------

/// A session bus and an accessibility bus of the test's own, the
/// accessibility tree switched on (`org.a11y.Status.IsEnabled`): what a
/// screen reader turns on. Never the person's buses or settings
/// (`GSETTINGS_BACKEND=memory`).
struct A11y {
    bus: Kill,
    launcher: Kill,
    address: String,
}

impl A11y {
    fn start(dir: &Path) -> Option<A11y> {
        let launcher = ["/usr/libexec/at-spi-bus-launcher", "/usr/lib/at-spi2-core/at-spi-bus-launcher"].into_iter().find(|p| Path::new(p).exists())?;
        if Command::new("python3").args(["-I", "-c", "import gi; gi.require_version('Atspi', '2.0')"]).status().ok()?.code() != Some(0) {
            return None;
        }
        let config = dir.join("session.conf");
        std::fs::write(&config, format!("<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n<busconfig><type>session</type><listen>unix:dir={}</listen><policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/><allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>\n", dir.display())).unwrap();
        let mut bus = Command::new("dbus-daemon").arg(format!("--config-file={}", config.display())).args(["--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().ok()?;
        let mut address = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(bus.stdout.take().unwrap()), &mut address).ok()?;
        let address = address.trim().to_string();
        let bus = Kill(bus);
        let launcher = Kill(Command::new(launcher).arg("--launch-immediately").env("DBUS_SESSION_BUS_ADDRESS", &address).env("GSETTINGS_BACKEND", "memory").stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()?);
        let set = || Command::new("dbus-send").args([&format!("--bus={address}"), "--print-reply", "--dest=org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties.Set", "string:org.a11y.Status", "string:IsEnabled", "variant:boolean:true"]).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
        let deadline = Instant::now() + Duration::from_secs(10);
        while !set() {
            if Instant::now() > deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Some(A11y { bus, launcher, address })
    }

    /// `tests/atspi_probe.py` against the app `exponential-sealed`.
    fn probe(&self, args: &[&str]) -> serde_json::Value {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/atspi_probe.py");
        let out = Command::new("python3").arg("-I").arg(&script).arg("exponential-sealed").args(args).env("DBUS_SESSION_BUS_ADDRESS", &self.address).env("GSETTINGS_BACKEND", "memory").output().unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("the probe: {e}: {} {}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }
}

impl Drop for A11y {
    fn drop(&mut self) {
        let _ = (&self.bus, &self.launcher);
    }
}

/// The nodes named `name` in a probe's answer.
fn nodes<'a>(probe: &'a serde_json::Value, name: &str) -> Vec<&'a serde_json::Value> {
    probe["nodes"].as_array().map(|n| n.iter().filter(|n| n["name"] == name).collect()).unwrap_or_default()
}

fn focused(node: &serde_json::Value) -> bool {
    node["states"].as_array().is_some_and(|s| s.iter().any(|s| s == "focused"))
}

struct Rig {
    h: Harness,
    app: Session,
    window: common::Toplevel,
    before: Frame,
    dir: tempfile::TempDir,
    bin: String,
}

fn rig(a11y_address: Option<&str>) -> Rig {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let bin = std::env::var("EDE_SEALED_BIN").expect("EDE_SEALED_BIN");
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("run");
    std::fs::DirBuilder::new().mode(0o700).create(&runtime).unwrap();
    // Under ENV: no other test reads the environment meanwhile. The
    // prompts the compositor starts get this process's environment.
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", &runtime);
        std::env::set_var("GSETTINGS_BACKEND", "memory");
        match a11y_address {
            Some(address) => std::env::set_var("DBUS_SESSION_BUS_ADDRESS", address),
            None => std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent"),
        }
    }
    let mut config = Config::default();
    config.keyboard.layout = "us".into();
    let h = Harness::start(config, &[(1280, 800)]);
    h.with(|ede| ede.listen().map(|_| ())).unwrap();
    let b = bin.clone();
    h.with(move |ede| ede.prompts.binary = Some(b));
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
fn settled(h: &Harness) -> Frame {
    wait("the prompt never drew", || {
        h.with(|ede| ede.desk.space.outputs().any(|o| smithay::desktop::layer_map_for_output(o).layers().any(|l| smithay::backend::renderer::utils::with_renderer_surface_state(l.wl_surface(), |s| s.buffer().is_some()).unwrap_or(false))))
    });
    let mut last = h.capture(0).pixels;
    wait("the prompt never settled", || {
        std::thread::sleep(Duration::from_millis(400));
        let now = h.capture(0).pixels;
        std::mem::replace(&mut last, now) == last
    });
    h.capture(0)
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

/// The card's bounds in `now` against the screen before the prompt.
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

/// The rightmost button of the card's last row (consent's Allow).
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

/// The shell asks a consent (root's grant) on a thread of its own: the answer.
fn ask_consent(h: &Harness) -> mpsc::Receiver<bool> {
    let mut root = h.ipc();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let fd = root.open_sealed_prompt(SealedPrompt::Consent).unwrap();
        let _ = tx.send(prompt::ask_consent(fd, &Consent::new("Change your desktop?", "The Assistant (Fix the panel) wants to write the shell document “panel”. It can be undone from Version history.")).unwrap());
    });
    rx
}

fn none_within(rx: &mpsc::Receiver<bool>, what: &str) {
    if let Ok(answer) = rx.recv_timeout(Duration::from_millis(1200)) {
        panic!("{what} answered {answer}");
    }
}

/// What reaches no sealed prompt: captures are black, an agent's keys and
/// pointer are refused, the bindings path is refused.
fn nothing_but_the_person(h: &Harness, (left, top, right, bottom): (i32, i32, i32, i32)) {
    let mid = ((left + right) / 2, (top + bottom) / 2);
    let mut root = h.ipc();
    let shot = root.capture(ede_protocol::CaptureTarget::Output { name: "HEADLESS-1".into() }).unwrap();
    assert_eq!(shot.at(mid.0, mid.1), BLACK, "a capture shows the prompt");
    let grant = root.mint(SessionId::new("agent").unwrap(), vec![Capability::InputPerson, Capability::Capture], None).unwrap();
    let mut agent = h.ipc_with(grant.token).unwrap();
    assert_eq!(code(agent.input(InputEvent::Key { key: KEY_ENTER, pressed: true }).unwrap_err()), ErrorCode::Forbidden, "an agent's key");
    assert_eq!(code(agent.input(InputEvent::PointerMotion { x: f64::from(mid.0), y: f64::from(mid.1) }).unwrap_err()), ErrorCode::Forbidden, "an agent's pointer");
    assert_eq!(code(root.input_as_person(InputEvent::Key { key: KEY_ENTER, pressed: true }).unwrap_err()), ErrorCode::Forbidden, "the bindings path");
    assert_eq!(code(root.input_as_person(InputEvent::PointerButton { button: BTN_LEFT, pressed: true }).unwrap_err()), ErrorCode::Forbidden, "the bindings path's click");
}

/// `exponential-sealed` modes started by anything but the compositor show
/// nothing and exit 3: consent and share by hand (no channel), with a
/// channel of the starter's own and a Wayland connection of its own,
/// polkit by hand (its unit), lock by hand.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn a_sealed_prompt_started_by_anything_else_shows_nothing() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let r = rig(None);
    let display = r.h.with(|ede| ede.socket_name.clone()).unwrap().to_string_lossy().into_owned();
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap();
    let run = |args: &[&str], channel: bool| {
        let mut command = Command::new(&r.bin);
        command.args(args).env("WAYLAND_DISPLAY", &display).env("XDG_RUNTIME_DIR", &runtime).env_remove("WAYLAND_SOCKET").env_remove("EDE_CONTROL_FD").env_remove("EDE_TOKEN_FD").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if channel {
            let mut root = r.h.ipc();
            let (fd, _) = root.open_channel_fd(Some(SessionId::new(prompt::PROMPT_SESSION).unwrap()), vec![], None).unwrap();
            ede_protocol::process::hand_over(&mut command, Some(fd), Some(r.h.connect().into())).unwrap();
        }
        let out = command.output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stderr).into_owned(), out.stdout)
    };
    for (args, channel) in [(&["consent"][..], false), (&["consent", "--title", "Allow?", "--body", "x"][..], false), (&["share"][..], false), (&["consent"][..], true), (&["share"][..], true), (&["polkit"][..], false), (&["lock"][..], false)] {
        let (status, stderr, stdout) = run(args, channel);
        let expected = if args.len() > 1 { Some(2) } else { Some(3) };
        assert_eq!(status, expected, "{args:?} (a channel of its own: {channel}): {stderr}");
        assert!(stdout.is_empty(), "{args:?} answered on stdout");
        assert_eq!(layers(&r.h), 0, "{args:?} showed a prompt nobody asked for");
    }
}

/// The real consent through the shell's path: it shows sealed; nothing but
/// the person reaches it. Keys before it is armed (#EDE-322: 700 ms after
/// its first frame) answer nothing, even Tab and Enter; nothing is focused
/// when it appears, so Enter or Space alone answer nothing; an AT-SPI
/// client of the person's user reads its tree but its `GrabFocus` on Allow
/// moves nothing and `DoAction` presses nothing. The person's own Tab
/// reaches Don't allow, then Allow (the tree says which is focused), and
/// Enter allows. A second one: a click on Allow allows. A third: Escape
/// denies.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed, dbus-daemon, at-spi2 and python3-gi"]
fn the_consent_prompt_answers_only_the_persons_own_hand() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let bus_dir = tempfile::tempdir().unwrap();
    let a11y = A11y::start(bus_dir.path());
    if a11y.is_none() {
        eprintln!("no accessibility bus here (at-spi-bus-launcher, python3-gi): the AT-SPI checks are skipped");
    }
    let mut r = rig(a11y.as_ref().map(|a| a.address.as_str()));

    let answer = ask_consent(&r.h);
    // Someone typing as it appears: Tab and Enter before it is armed.
    wait("the consent never drew", || sealed_drawn(&r.h));
    for key in [KEY_TAB, KEY_TAB, KEY_ENTER, KEY_TAB, KEY_ENTER] {
        tap(&r.h, key);
    }
    none_within(&answer, "Tab and Enter before the prompt was armed");
    let now = settled(&r.h);
    picture(&r.h, "consent");
    let bounds = card(&r.before, &now);
    nothing_but_the_person(&r.h, bounds);
    if let Some(a11y) = a11y.as_ref() {
        let tree = a11y.probe(&["dump"]);
        assert!(tree["error"].is_null(), "{tree}");
        for name in ["Allow", "Don't allow", "Change your desktop?"] {
            assert!(!nodes(&tree, name).is_empty(), "the tree reads {name}: {tree}");
        }
        for name in ["Allow", "Don't allow"] {
            assert!(nodes(&tree, name).iter().all(|n| !focused(n)), "{name} is focused before the person moved the focus: {tree}");
        }
    }
    for key in [KEY_ENTER, KEY_SPACE, KEY_ENTER] {
        tap(&r.h, key);
    }
    none_within(&answer, "Enter or Space on a focus nobody moved");
    if let Some(a11y) = a11y.as_ref() {
        let grabbed = a11y.probe(&["grab", "Allow"]);
        assert!(nodes(&grabbed, "Allow").iter().all(|n| !focused(n)), "GrabFocus moved the focus onto Allow: {grabbed}");
        tap(&r.h, KEY_ENTER);
        none_within(&answer, "the person's Enter after an AT-SPI GrabFocus on Allow");
        let pressed = a11y.probe(&["press", "Allow"]);
        eprintln!("DoAction on Allow: {}", pressed["result"]);
        none_within(&answer, "an AT-SPI DoAction on Allow");
    }
    assert!(r.h.with(|ede| ede.sealed_prompt_up()));
    // The person's own Tab: Don't allow first, then Allow.
    tap(&r.h, KEY_TAB);
    std::thread::sleep(Duration::from_millis(300));
    picture(&r.h, "consent-tab-on-deny");
    if let Some(a11y) = a11y.as_ref() {
        let tree = a11y.probe(&["dump"]);
        assert!(nodes(&tree, "Don't allow").iter().any(|n| focused(n)), "the first Tab reaches Don't allow, and the tree says so: {tree}");
    }
    tap(&r.h, KEY_TAB);
    std::thread::sleep(Duration::from_millis(300));
    picture(&r.h, "consent-tab-on-allow");
    if let Some(a11y) = a11y.as_ref() {
        let tree = a11y.probe(&["dump"]);
        assert!(nodes(&tree, "Allow").iter().any(|n| focused(n)), "the second Tab reaches Allow, and the tree says so: {tree}");
    }
    tap(&r.h, KEY_ENTER);
    assert_eq!(answer.recv_timeout(Duration::from_secs(10)).expect("the person's Tab and Enter never answered"), true);
    wait("the prompt stayed after its answer", || layers(&r.h) == 0);
    r.h.with(|ede| ede.sealed_prompts_tick());

    // A click on Allow.
    let answer = ask_consent(&r.h);
    let now = settled(&r.h);
    let bounds = card(&r.before, &now);
    click(&r.h, last_button(&now, bounds));
    assert_eq!(answer.recv_timeout(Duration::from_secs(10)).expect("the person's click never answered"), true);
    wait("the prompt stayed after its answer", || layers(&r.h) == 0);

    // Escape.
    let answer = ask_consent(&r.h);
    settled(&r.h);
    tap(&r.h, KEY_ESC);
    assert_eq!(answer.recv_timeout(Duration::from_secs(10)).expect("Escape never answered"), false);
    wait("the prompt stayed after its answer", || layers(&r.h) == 0);
    wait("the person's window never got the keyboard back", || {
        r.app.roundtrip();
        r.app.state.keyboard_focus.as_ref() == Some(&r.window.surface)
    });
    assert!(r.app.state.keys.is_empty(), "the window under the prompt got keys: {:?}", r.app.state.keys);
}

/// A sealed layer surface has a buffer (its first frame).
fn sealed_drawn(h: &Harness) -> bool {
    h.with(|ede| ede.desk.space.outputs().any(|o| smithay::desktop::layer_map_for_output(o).layers().any(|l| ede_compositor::sealed::layer_origin(l).sealed && smithay::backend::renderer::utils::with_renderer_surface_state(l.wl_surface(), |s| s.buffer().is_some()).unwrap_or(false))))
}

/// The lock screen for a person with a screen reader: the real lock client
/// the compositor starts exports its tree (the password field, focused,
/// and Unlock), so a screen reader reads where they type; an AT-SPI
/// client's `GrabFocus` on Unlock moves nothing; the bindings path is
/// refused while it is up. Unlock is never pressed (no real PAM here).
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed, dbus-daemon, at-spi2 and python3-gi"]
fn the_lock_screen_reads_to_a_screen_reader_and_takes_no_action_from_it() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let bus_dir = tempfile::tempdir().unwrap();
    let Some(a11y) = A11y::start(bus_dir.path()) else {
        eprintln!("skipped: no accessibility bus here (at-spi-bus-launcher, python3-gi)");
        return;
    };
    let r = rig(Some(&a11y.address));
    // The reviewer's: with every line on, the toolkit's text shaping logged
    // what was typed. The lock takes no RUST_LOG of its environment.
    // Under ENV: no other test reads the environment meanwhile.
    unsafe { std::env::set_var("RUST_LOG", "trace") };
    let log = r.dir.path().join("lock.log");
    let argv = vec!["sh".into(), "-c".into(), r#"exec "$0" lock 2>>"$1""#.into(), r.bin.clone(), log.display().to_string()];
    r.h.with(move |ede| ede.begin_sealed_lock_with(argv));
    wait("the lock never drew", || r.h.with(|ede| ede.sealed_lock_surfaces().len()) == 1);
    settled(&r.h);
    picture(&r.h, "lock");
    assert_eq!(sealed_layers(&r.h), 1, "the lock client's surface is sealed");
    let tree = a11y.probe(&["dump"]);
    assert!(tree["error"].is_null(), "{tree}");
    let password: Vec<_> = tree["nodes"].as_array().unwrap().iter().filter(|n| n["role"] == "password text").collect();
    assert_eq!(password.len(), 1, "the tree reads the password field: {tree}");
    assert!(focused(password[0]), "the password field is focused, so what the person types goes there: {tree}");
    assert!(!nodes(&tree, "Unlock").is_empty(), "the tree reads Unlock: {tree}");
    assert!(!password[0]["interfaces"].as_array().unwrap().iter().any(|i| i == "Text" || i == "EditableText"), "the password's text is not exported: {tree}");
    let grabbed = a11y.probe(&["grab", "Unlock"]);
    assert!(nodes(&grabbed, "Unlock").iter().all(|n| !focused(n)), "GrabFocus moved the lock's focus: {grabbed}");
    let password: Vec<_> = grabbed["nodes"].as_array().unwrap().iter().filter(|n| n["role"] == "password text").collect();
    assert!(focused(password[0]), "the password field lost the focus: {grabbed}");
    let mut root = r.h.ipc();
    assert_eq!(code(bindings(&mut root).unwrap_err()), ErrorCode::Forbidden, "the bindings path on the lock");
    // The person types into the password field (never Enter: no PAM here);
    // nothing of it reaches the lock's log, which has no trace lines.
    for key in [35, 22, 49, 20, 18, 19] {
        common::space::person_key(&r.h, key);
    }
    std::thread::sleep(Duration::from_secs(1));
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    unsafe { std::env::remove_var("RUST_LOG") };
    assert!(!said.contains("hunter") && !said.contains(" TRACE ") && !said.contains(" DEBUG "), "the lock logged by the environment's RUST_LOG: {said}");
    assert!(r.h.with(|ede| ede.is_locked()));
}
