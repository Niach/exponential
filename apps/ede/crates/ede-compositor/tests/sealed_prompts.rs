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

use common::{
    a11y::{focused, nodes, A11y},
    prompt as fake, Session,
};
use ede_compositor::virtual_input::Prompt as VirtualPrompt;
use ede_compositor::{
    backend::headless::{Frame, Harness},
    helpers::Kind,
    outputs::OutputChange,
    Config,
};
use ede_protocol::{
    prompt::{self, Consent, SealedPrompt},
    Capability, Error, ErrorCode, InputEvent, SessionId,
};
use smithay::backend::input::{ButtonState, KeyState};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::Layer,
    zwlr_layer_surface_v1::{Anchor, KeyboardInteractivity},
};

/// Tests that point `XDG_RUNTIME_DIR` (or the bus) at their own run one at a time.
static ENV: Mutex<()> = Mutex::new(());

// evdev codes (a client's wl_keyboard sees these; the seat takes +8).
const KEY_ESC: u32 = 1;
const KEY_TAB: u32 = 15;
const KEY_ENTER: u32 = 28;
const KEY_DELETE: u32 = 111;
const KEY_A: u32 = 30;
const KEY_SPACE: u32 = 57;
const KEY_B: u32 = 48;
const KEY_C: u32 = 46;
const KEY_D: u32 = 32;
const KEY_F: u32 = 33;
const KEY_O: u32 = 24;
const KEY_S: u32 = 31;
const KEY_SLASH: u32 = 53;
const KEY_LEFTCTRL: u32 = 29;
const KEY_LEFTSHIFT: u32 = 42;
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
    // Review K1: a grant NAMED like the unit's portal is not the portal
    // (any root holder opens a channel by that name); the portal is known
    // by its process's file ([`the_units_portal_is_known_by_its_file_not_a_grants_name`]).
    let portal = root.mint(SessionId::new("ede-portal").unwrap(), vec![Capability::Capture, Capability::InputPerson, Capability::Ui], None).unwrap();
    let mut portal = h.ipc_with(portal.token).unwrap();
    for p in [SealedPrompt::Consent, SealedPrompt::Share] {
        assert_eq!(code(portal.open_sealed_prompt(p).unwrap_err()), ErrorCode::Forbidden, "a grant named ede-portal: {p:?}");
    }
    let (mut named, _) = root.open_channel(Some(SessionId::new("ede-portal").unwrap()), vec![Capability::Capture, Capability::InputPerson, Capability::Ui], None).unwrap();
    assert_eq!(code(named.open_sealed_prompt(SealedPrompt::Share).unwrap_err()), ErrorCode::Forbidden, "a channel named ede-portal");
    assert!(h.with(|ede| ede.prompts.open.is_empty()));
    bindings(&mut root).expect("the bindings path with no prompt up");

    // The shell's consent: the compositor's child takes the request on its
    // own channel, once; its layer is sealed; the bindings are refused.
    let fd = root.open_sealed_prompt(SealedPrompt::Consent).unwrap();
    let mut asker = UnixStream::from(fd);
    prompt::write_json(&mut asker, &Consent::new("Change your desktop?", "The Assistant wants to write “panel”.")).unwrap();
    wait("the prompt never took its request", || fake::lines(&out).iter().any(|l| l == "drawn"));
    let said = fake::lines(&out);
    assert_eq!(said[..4], ["mode consent", "took consent", "controllable []", "again forbidden"], "{said:?}");
    assert!(said[4].starts_with("request {\"title\":\"Change your desktop?\""), "{said:?}");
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
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);

    // Root's chooser.
    std::fs::remove_file(&out).unwrap();
    let picks = fake::script(dir.path(), "picks", &out);
    h.with(move |ede| ede.prompts.binary = Some(picks));
    let fd = root.open_sealed_prompt(SealedPrompt::Share).unwrap();
    let answer = prompt::ask(fd, br#"{"app_id": "org.example.Viewer", "types": ["monitor"]}"#).unwrap();
    assert_eq!(answer.as_deref(), Some(&b"output:HEADLESS-1"[..]));
    assert_eq!(fake::lines(&out)[..2], ["mode share", "took share"]);

    // Review K4: a keyboard present is one other programs can control
    // (its device file writable by the person's user): the prompt is told.
    ended(&h);
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_YES);
    h.with(|ede| {
        ede.virtual_input.added_writable("event4", "Keychron K2", "/dev/input/event4", &[ede_compositor::virtual_input::Controllable::Keyboard], false);
    });
    std::fs::remove_file(&out).unwrap();
    let fd = root.open_sealed_prompt(SealedPrompt::Share).unwrap();
    prompt::ask(fd, br#"{"app_id": "org.example.Viewer", "types": ["monitor"]}"#).unwrap();
    assert_eq!(fake::lines(&out)[2], "controllable [Keyboard]");
    assert_eq!(ede_protocol::prompt::warning_line(&[ede_protocol::prompt::Controllable::Keyboard]), "Other programs can control a keyboard on this computer");
    ended(&h);

    // Locked: nothing opens.
    let token = h.with(|ede| ede.begin_sealed_lock_as(std::process::id()));
    assert_eq!(code(root.open_sealed_prompt(SealedPrompt::Consent).unwrap_err()), ErrorCode::Unavailable, "while locked");
    h.with(move |ede| ede.sealed_unlock(&token, None, None)).unwrap();
}

/// #EDE-322 (read): the outputs change as the person's config or a hotplug
/// changes them (the socket's `set_output` is refused under a press prompt).
fn change(h: &Harness, name: &'static str, change: OutputChange) -> Result<(), String> {
    h.with(move |ede| ede.set_output(name, &change))
}

fn turned(t: smithay::utils::Transform) -> OutputChange {
    OutputChange { transform: Some(t), ..Default::default() }
}

/// A stand-in consent that takes the keyboard, raised by root: drawn, armed
/// by the person's Ctrl+Alt+Delete. The asker's end.
fn raise_armed(h: &Harness, root: &mut ede_protocol::Client, out: &std::path::Path) -> UnixStream {
    let _ = std::fs::remove_file(out);
    let mut asker = UnixStream::from(root.open_sealed_prompt(SealedPrompt::Consent).unwrap());
    prompt::write_json(&mut asker, &Consent::new("Change your desktop?", "The Assistant wants to write “panel”.")).unwrap();
    wait("the prompt never drew", || fake::lines(out).iter().any(|l| l == "drawn") && sealed_layers(h) == 1);
    wait("the prompt never took the keyboard", || h.with(|ede| ede.sealed_prompt_with_keyboard().is_some()));
    ctrl_alt_delete(h);
    assert!(consent_armed(h), "the chord did not arm it");
    asker
}

/// The prompt ended in the change's turn and its asker read the display's
/// reason, never an answer; then the seat's 3 s, and the run forgotten.
fn ends(h: &Harness, what: &str, asker: UnixStream) {
    assert!(h.with(|ede| ede.prompts.open.is_empty()), "{what}: the prompt outlived the change");
    asker.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let told = prompt::request(&mut &asker).unwrap().unwrap_or_default();
    assert_eq!(prompt::ended_why(&told).as_deref(), Some(prompt::DISPLAY_CHANGED), "{what}: the asker read {told:?}");
    wait("the ended prompt's layer stayed", || layers(h) == 0);
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);
    h.with(|ede| ede.prompts.display_ends.clear());
}

/// #EDE-322: a press prompt ends, unanswered, when its output moves, changes
/// mode, scale or rotation, stops being the primary one, starts to be
/// overlapped or goes away. Read: any other change of the outputs leaves it
/// up but disarmed; one that changes nothing, or a refused one, leaves it
/// armed; the socket's `set_output` is refused while it is open.
#[test]
fn a_press_prompt_ends_when_its_output_changes_under_it() {
    use smithay::utils::Transform;
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let h = Harness::start(Config::default(), &[(800, 600), (1024, 768)]);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("prompt");
    let hold = fake::script(dir.path(), "hold+keyboard", &out);
    h.with(move |ede| ede.prompts.binary = Some(hold));
    let mut root = h.ipc();
    assert_eq!(h.with(|ede| ede.primary_output().unwrap().name()), "HEADLESS-1");

    let asker = raise_armed(&h, &mut root, &out);
    assert_eq!(code(root.set_output("HEADLESS-2", None, Some(2.0), None).unwrap_err()), ErrorCode::Conflict, "a program moves no output under a press prompt");
    assert_eq!(code(root.call(ede_protocol::Request::ReloadConfig).unwrap_err()), ErrorCode::Conflict, "nor through the config file");
    // Nothing changes: its own values again, a request refused half-way.
    change(&h, "HEADLESS-1", OutputChange { scale: Some(1.0), position: Some((0, 0)), ..Default::default() }).unwrap();
    assert!(change(&h, "HEADLESS-1", OutputChange { mode: Some((640, 480, 60_000)), scale: Some(9.0), ..Default::default() }).is_err());
    assert_eq!(h.with(|ede| (ede.prompts.open.len(), ede.desk.space.output_geometry(&ede.output_named("HEADLESS-1").unwrap()).unwrap().size.w)), (1, 800), "an empty or refused change");
    assert!(consent_armed(&h), "a change that changed nothing disarmed it");
    // Another output changes: it stays, disarmed (the pointer may be on it now).
    change(&h, "HEADLESS-2", OutputChange { scale: Some(2.0), ..Default::default() }).unwrap();
    assert_eq!(h.with(|ede| ede.prompts.open.len()), 1, "another output's change ended it");
    assert!(!consent_armed(&h), "still armed after another output changed");
    ctrl_alt_delete(&h);
    h.with_backend(|ede, backend| backend.add_output(ede, "HEADLESS-3", (640, 480)));
    assert!(h.with(|ede| ede.prompts.open.len() == 1) && !consent_armed(&h), "a monitor plugged in: up, disarmed");
    h.with_backend(|ede, backend| backend.remove_output(ede, 2));
    drop(asker);
    ended(&h);
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);

    let asker = raise_armed(&h, &mut root, &out);
    change(&h, "HEADLESS-2", OutputChange { position: Some((400, 0)), ..Default::default() }).unwrap();
    ends(&h, "another output over it", asker);
    change(&h, "HEADLESS-2", OutputChange { position: Some((800, 0)), ..Default::default() }).unwrap();
    for (what, name, how) in [
        ("a new position", "HEADLESS-1", OutputChange { position: Some((0, 100)), ..Default::default() }),
        ("a new scale", "HEADLESS-1", OutputChange { scale: Some(1.5), ..Default::default() }),
        ("a quarter turn", "HEADLESS-1", turned(Transform::_90)),
        ("a half turn", "HEADLESS-1", turned(Transform::_180)),
        ("another mode", "HEADLESS-1", OutputChange { mode: Some((1600, 900, 60_000)), ..Default::default() }),
        ("the primary moved away", "HEADLESS-2", OutputChange { primary: Some(true), ..Default::default() }),
    ] {
        let asker = raise_armed(&h, &mut root, &out);
        change(&h, name, how).unwrap();
        ends(&h, what, asker);
    }
    let on = h.with(|ede| ede.primary_output().unwrap().name());
    let asker = raise_armed(&h, &mut root, &out);
    let index = if on == "HEADLESS-1" { 0 } else { 1 };
    h.with_backend(move |ede, backend| backend.remove_output(ede, index));
    ends(&h, "its monitor unplugged", asker);

    // And the next one comes up on the output that is left.
    let asker = raise_armed(&h, &mut root, &out);
    drop(asker);
    ended(&h);
}

/// #EDE-322 (read): an asker whose prompts the display ends again and again
/// waits longer each time (no re-ask at once), never the person's no.
#[test]
fn prompts_the_display_ends_in_a_row_back_their_asker_off() {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let h = Harness::start(Config::default(), &[(800, 600)]);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("prompt");
    let hold = fake::script(dir.path(), "hold+keyboard", &out);
    h.with(move |ede| ede.prompts.binary = Some(hold));
    let mut root = h.ipc();
    let end = |scale: f64| {
        change(&h, "HEADLESS-1", OutputChange { scale: Some(scale), ..Default::default() }).unwrap();
        wait("the ended prompt's layer stayed", || layers(&h) == 0);
        std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);
    };
    let _first = raise_armed(&h, &mut root, &out);
    end(1.5);
    let _second = raise_armed(&h, &mut root, &out);
    end(1.0);
    // The second in a row: 3 s (as long as the seat's, gone by now).
    let _third = raise_armed(&h, &mut root, &out);
    end(1.5);
    // The third: 10 s.
    assert_eq!(code(root.open_sealed_prompt(SealedPrompt::Consent).unwrap_err()), ErrorCode::Conflict, "re-asked at once after the third");
    assert!(h.with(|ede| ede.prompts.busy_until.is_some_and(|u| u <= std::time::Instant::now())), "the seat's pause is only its 3 s");
    // A minute later the run is over.
    h.with(|ede| {
        for (_, at) in ede.prompts.display_ends.iter_mut() {
            *at -= ede_compositor::prompts::DISPLAY_WINDOW + ede_compositor::prompts::DISPLAY_BACKOFF[1];
        }
    });
    let asker = raise_armed(&h, &mut root, &out);
    drop(asker);
    ended(&h);
}

/// #EDE-322 (read): one change that ends several of an asker's prompts, and
/// a second change right after, are one end of its run; the person's answer
/// to one of its prompts ends the run.
#[test]
fn one_change_is_one_end_and_the_persons_answer_ends_the_run() {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let h = Harness::start(Config::default(), &[(800, 600)]);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("prompt");
    let hold = fake::script(dir.path(), "hold", &out);
    h.with(move |ede| ede.prompts.binary = Some(hold));
    let mut root = h.ipc();
    let ends = |h: &Harness| h.with(|ede| ede.prompts.display_ends.len());
    let open = |root: &mut ede_protocol::Client| {
        let mut asker = UnixStream::from(root.open_sealed_prompt(SealedPrompt::Consent).unwrap());
        prompt::write_json(&mut asker, &Consent::new("Change your desktop?", "The Assistant wants to write “panel”.")).unwrap();
        asker
    };
    let (_a, _b) = (open(&mut root), open(&mut root));
    wait("the prompts never drew", || sealed_layers(&h) == 2);
    change(&h, "HEADLESS-1", OutputChange { scale: Some(1.5), ..Default::default() }).unwrap();
    change(&h, "HEADLESS-1", OutputChange { scale: Some(1.0), ..Default::default() }).unwrap();
    assert_eq!(ends(&h), 1, "two prompts and two quick changes are one end");
    wait("the ended prompts' layers stayed", || layers(&h) == 0);
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);
    let _c = open(&mut root);
    wait("the prompt never drew", || sealed_layers(&h) == 1);
    change(&h, "HEADLESS-1", OutputChange { scale: Some(1.5), ..Default::default() }).unwrap();
    assert_eq!(ends(&h), 2);
    wait("the ended prompt's layer stayed", || layers(&h) == 0);
    std::thread::sleep(ede_compositor::prompts::DISPLAY_BACKOFF[0]);
    // The person answers the next one: the run is over.
    let allow = fake::script(dir.path(), "allow", &dir.path().join("allow"));
    h.with(move |ede| ede.prompts.binary = Some(allow));
    let fd = root.open_sealed_prompt(SealedPrompt::Consent).unwrap();
    assert_eq!(prompt::ask(fd, br#"{"title": "t", "body": "b"}"#).unwrap().as_deref(), Some(&b"allow"[..]));
    ended(&h);
    assert_eq!(ends(&h), 0, "the person's answer did not end the run");
}

/// #EDE-322 (read 3): only the person's answer ends an asker's run of
/// display ends: a prompt that refuses to start (exit 3) does not, their
/// no ([`prompt::EXIT_DECLINED`]) does.
#[test]
fn a_prompt_that_fails_is_nobodys_answer() {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let h = Harness::start(Config::default(), &[(800, 600)]);
    let dir = tempfile::tempdir().unwrap();
    let hold = fake::script(dir.path(), "hold", &dir.path().join("hold"));
    h.with(move |ede| ede.prompts.binary = Some(hold));
    let mut root = h.ipc();
    let ends = |h: &Harness| h.with(|ede| ede.prompts.display_ends.len());
    let mut asker = UnixStream::from(root.open_sealed_prompt(SealedPrompt::Consent).unwrap());
    prompt::write_json(&mut asker, &Consent::new("Change your desktop?", "The Assistant wants to write “panel”.")).unwrap();
    wait("the prompt never drew", || sealed_layers(&h) == 1);
    change(&h, "HEADLESS-1", OutputChange { scale: Some(1.5), ..Default::default() }).unwrap();
    assert_eq!(ends(&h), 1);
    wait("the ended prompt's layer stayed", || layers(&h) == 0);
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);

    let fail = fake::script(dir.path(), "fail", &dir.path().join("fail"));
    h.with(move |ede| ede.prompts.binary = Some(fail));
    let fd = root.open_sealed_prompt(SealedPrompt::Consent).unwrap();
    assert!(!matches!(prompt::ask(fd, br#"{"title": "t", "body": "b"}"#), Ok(Some(_))), "a failed prompt answered");
    ended(&h);
    assert_eq!(ends(&h), 1, "a prompt that refused to start ended the run");
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);

    let deny = fake::script(dir.path(), "deny", &dir.path().join("deny"));
    h.with(move |ede| ede.prompts.binary = Some(deny));
    let fd = root.open_sealed_prompt(SealedPrompt::Consent).unwrap();
    assert_eq!(prompt::ask(fd, br#"{"title": "t", "body": "b"}"#).unwrap().as_deref(), Some(&b"deny"[..]));
    ended(&h);
    assert_eq!(ends(&h), 0, "the person's no did not end the run");
}

/// #EDE-322 (read 3): a `reload_config` refused while a press prompt is
/// open is not lost: once the prompt is gone the file's output settings
/// apply.
#[test]
fn a_reload_a_prompt_refused_runs_once_it_is_gone() {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let h = Harness::start(Config::default(), &[(800, 600)]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("compositor.toml");
    std::fs::write(&path, "[[outputs]]\nname = \"HEADLESS-1\"\nscale = 1.5\n").unwrap();
    let hold = fake::script(dir.path(), "hold", &dir.path().join("hold"));
    h.with(move |ede| {
        ede.config_path = Some(path);
        ede.prompts.binary = Some(hold);
    });
    let scale = |h: &Harness| h.with(|ede| ede.output_named("HEADLESS-1").unwrap().current_scale().fractional_scale());
    let mut root = h.ipc();
    let mut asker = UnixStream::from(root.open_sealed_prompt(SealedPrompt::Consent).unwrap());
    prompt::write_json(&mut asker, &Consent::new("Change your desktop?", "The Assistant wants to write “panel”.")).unwrap();
    wait("the prompt never drew", || sealed_layers(&h) == 1);
    assert_eq!(code(root.call(ede_protocol::Request::ReloadConfig).unwrap_err()), ErrorCode::Conflict);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(scale(&h), 1.0, "the refused reload ran under the prompt");
    drop(asker);
    ended(&h);
    wait("the held-back reload never ran", || scale(&h) == 1.5);
    assert!(!h.with(|ede| ede.prompts.reload_pending));
}

/// #EDE-322: a typed prompt (polkit) outlives its monitor: it shows on the
/// one that is left, or on the next one plugged in, with the keyboard. Read:
/// while it waits and after, no window gets a key or the keyboard, not the
/// one that had it, not a new one.
#[test]
fn a_typed_prompt_moves_off_an_unplugged_output() {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let h = Harness::start(Config::default(), &[(800, 600), (1024, 768)]);
    let mut app = Session::connect(h.connect());
    app.keyboard();
    let window = app.toplevel("an app");
    app.draw(&window, 300, 200, fake::RED);
    wait("the app never took the keyboard", || {
        app.roundtrip();
        app.state.keyboard_focus.is_some()
    });
    let mut sealed = Session::connect(h.connect());
    sealed.keyboard();
    let pid = std::process::id();
    h.with(move |ede| ede.sealed_stand_in = Some(pid));
    let layer = sealed.keyboard_layer("polkit", Layer::Overlay, (200, 100), KeyboardInteractivity::Exclusive);
    h.with(|ede| ede.sealed_stand_in = None);
    sealed.draw_layer(&layer, fake::RED);
    let on = || h.with(|ede| ede.desk.space.outputs().filter(|o| smithay::desktop::layer_map_for_output(o).layers().count() > 0).map(|o| o.name()).collect::<Vec<_>>());
    wait("the prompt never took the keyboard", || {
        sealed.roundtrip();
        sealed.state.keyboard_focus.as_ref() == Some(&layer.surface)
    });
    let typing = |h: &Harness| {
        for key in [30, 31, 32] {
            tap(h, key);
        }
    };
    let held = |h: &Harness| h.with(|ede| ede.desk.seat.get_keyboard().and_then(|k| k.current_focus()).is_some_and(|f| ede.sealed_prompt_with_keyboard().is_some_and(|l| *l.wl_surface() == f)));
    typing(&h);
    assert_eq!(on(), ["HEADLESS-1"]);
    h.with_backend(|ede, backend| backend.remove_output(ede, 0));
    typing(&h);
    assert_eq!(on(), ["HEADLESS-2"], "not on the output that is left");
    assert!(held(&h), "the prompt lost the keyboard to the move");
    h.with_backend(|ede, backend| backend.remove_output(ede, 0));
    assert!(h.with(|ede| ede.sealed_prompt_up()), "a prompt that waits for an output is up: the bindings path stays refused");
    typing(&h);
    assert!(held(&h), "the waiting prompt lost the keyboard");
    // Read: still protected: a driver of the person's desk types nothing.
    assert!(h.with(|ede| ede.keyboard_focus_protected(ede_compositor::desk::DeskId::PERSON)), "the waiting prompt is not protected");
    let driven = h.with(|ede| ede.drive_key(ede_compositor::desk::DeskId::PERSON, (30u32 + 8).into(), KeyState::Pressed, 0, false));
    assert!(matches!(driven, Err(ede_compositor::protected::Refused::Protected)), "a driven key reached the waiting prompt: {driven:?}");
    // A window that opens meanwhile does not take it.
    let mut late = Session::connect(h.connect());
    late.keyboard();
    let other = late.toplevel("a late app");
    late.draw(&other, 300, 200, fake::RED);
    late.roundtrip();
    typing(&h);
    assert!(held(&h), "a new window took the keyboard from the waiting prompt");
    h.with_backend(|ede, backend| {
        backend.add_output(ede, "HEADLESS-3", (1600, 900));
    });
    assert_eq!(on(), ["HEADLESS-3"], "not on the next output");
    typing(&h);
    sealed.roundtrip();
    assert_eq!(sealed.state.keyboard_focus.as_ref(), Some(&layer.surface), "it lost the keyboard");
    app.roundtrip();
    late.roundtrip();
    assert!(app.state.keys.is_empty() && late.state.keys.is_empty(), "a window got the person's keys: {:?} {:?}", app.state.keys, late.state.keys);
    assert!(late.state.keyboard_focus.is_none(), "the late window holds the keyboard");
}

/// The dynamic loader this test binary runs under, when root owns it: a
/// process started as `ld-linux… <test>` runs the loader's file
/// (`tests/input_methods.rs`), so it stands in for an installed binary.
fn loader() -> Option<PathBuf> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    let path = maps.lines().filter_map(|l| l.split_whitespace().nth(5)).find(|p| Path::new(p).file_name().is_some_and(|n| n.to_string_lossy().starts_with("ld-linux")))?;
    let path = std::fs::canonicalize(path).ok()?;
    ede_compositor::peer::root_owned(&path).map(|_| path)
}

const PORTAL_ROLE: &str = "EDE322_PORTAL_SOCKET";

/// The unit's portal's role: connects the socket the test serves with the
/// token it was given and raises the share chooser; prints what came back.
#[test]
#[ignore = "review K1: a role of the portal test"]
fn role_portal() {
    let Some(sock) = std::env::var_os(PORTAL_ROLE) else { return };
    let token = ede_protocol::Token::new(std::env::var("EDE322_PORTAL_TOKEN").unwrap()).unwrap();
    let mut client = ede_protocol::Client::over(UnixStream::connect(sock).unwrap(), token).unwrap();
    match client.open_sealed_prompt(SealedPrompt::Share) {
        Ok(fd) => {
            let answer = prompt::ask(fd, br#"{"app_id": "org.example.Viewer", "types": ["monitor"]}"#).unwrap().unwrap_or_default();
            println!("\n@@ answer {}", String::from_utf8_lossy(&answer));
        }
        Err(e) => println!("\n@@ refused {:?}", code(e)),
    }
}

/// `argv` in [`role_portal`] against `h` with `token`: what it printed.
fn portal_run(h: &Harness, argv: &[&Path], token: &ede_protocol::Token) -> String {
    portal_run_env(h, argv, token, &[])
}

fn portal_run_env(h: &Harness, argv: &[&Path], token: &ede_protocol::Token, env: &[(&str, &Path)]) -> String {
    use std::io::Read;
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("ede.sock");
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    listener.set_nonblocking(true).unwrap();
    let (program, args) = argv.split_first().unwrap();
    let mut child = Command::new(program)
        .args(args)
        .args(["--exact", "role_portal", "--ignored", "--nocapture", "--test-threads=1"])
        .env(PORTAL_ROLE, &sock)
        .env("EDE322_PORTAL_TOKEN", token.as_str())
        .envs(env.iter().map(|(k, v)| (*k, *v)))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "the portal role never ended");
        if let Ok((stream, _)) = listener.accept() {
            h.with(move |ede| ede.ipc_insert(stream));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    out.lines().find_map(|l| l.strip_prefix("@@ ")).unwrap_or("nothing").to_string()
}

/// Review K1: while the compositor starts no helpers (units mode), the
/// share chooser is the portal's by the file its process runs (the
/// installed root-owned portal binary), never by the name its grant bears:
/// the same token from another binary is refused. Re-check K1: and only
/// the copy its unit runs (its cgroup), with nothing put into it: the
/// genuine binary started with `LD_PRELOAD`, or outside the unit, is
/// refused.
#[test]
fn the_units_portal_is_known_by_its_file_not_a_grants_name() {
    let Some(loader) = loader() else {
        eprintln!("skipped: no root-owned dynamic loader");
        return;
    };
    let h = harness();
    assert!(!h.with(|ede| ede.helpers.on), "units mode");
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("prompt");
    let picks = fake::script(dir.path(), "picks", &out);
    let installed = loader.clone();
    h.with(move |ede| {
        ede.prompts.binary = Some(picks);
        ede.installed = ede_compositor::peer::Installed::of(&[(ede_compositor::peer::PORTAL.into(), installed)]);
    });
    let mut root = h.ipc();
    let token = root.mint(SessionId::new("ede-portal").unwrap(), vec![Capability::Capture, Capability::InputPerson, Capability::Ui], None).unwrap().token;
    let test = std::env::current_exe().unwrap();
    // The test's own cgroup stands in for the unit's (its child runs
    // there), its binary for the portal's code.
    let own = std::fs::read_to_string("/proc/self/cgroup").unwrap();
    let own = own.lines().find_map(|l| l.strip_prefix("0::")).expect("cgroup v2").to_string();
    let stand_in = ede_compositor::prompts::UnitStandIn { cgroup: own.clone(), mapped: Some(test.clone()) };
    h.with({
        let stand_in = stand_in.clone();
        move |ede| ede.prompts.unit_stand_in = Some(stand_in)
    });
    assert_eq!(portal_run(&h, &[test.as_path()], &token), "refused Forbidden", "another binary holding the portal's grant");
    assert_eq!(portal_run(&h, &[loader.as_path(), test.as_path()], &token), "answer output:HEADLESS-1", "the installed portal");
    ended(&h);

    // The genuine binary with a library preloaded (a root-owned one: only
    // the preload itself refuses it).
    let lib = loader.parent().map(|d| d.join("libm.so.6")).filter(|l| ede_compositor::peer::root_owned(l).is_some());
    if let Some(lib) = lib {
        assert_eq!(portal_run_env(&h, &[loader.as_path(), test.as_path()], &token, &[("LD_PRELOAD", lib.as_path())]), "refused Forbidden", "LD_PRELOAD");
        assert_eq!(portal_run_env(&h, &[loader.as_path(), test.as_path()], &token, &[("LD_AUDIT", lib.as_path())]), "refused Forbidden", "LD_AUDIT");
    } else {
        eprintln!("the preload case skipped: no root-owned libm beside the loader");
    }
    // The genuine binary outside the unit's cgroup.
    h.with(move |ede| ede.prompts.unit_stand_in = Some(ede_compositor::prompts::UnitStandIn { cgroup: format!("{own}/xdg-desktop-portal-exponential.service"), ..stand_in }));
    assert_eq!(portal_run(&h, &[loader.as_path(), test.as_path()], &token), "refused Forbidden", "started outside the unit");
    // No stand-in: the real rule (the user manager's unit).
    h.with(|ede| ede.prompts.unit_stand_in = None);
    assert_eq!(portal_run(&h, &[loader.as_path(), test.as_path()], &token), "refused Forbidden", "the test is not the unit's process");
    ended(&h);
}

/// Review K2 rule 4 and K1's count: after a press prompt ended without a
/// yes, every asker's next one is refused (busy) for three seconds
/// (re-check K2 c: two askers alternating dodged a per-asker wait); after
/// a yes the same asker's next for a second, others' not; each asker has
/// [`MAX_OPEN`] of its own, so a flood never takes the compositor's own
/// consent's place.
#[test]
fn a_no_keeps_every_next_prompt_away_and_each_asker_counts_alone() {
    use ede_compositor::prompts::{Asker, BUSY_AFTER_NO, BUSY_AFTER_YES, MAX_OPEN};
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("prompt");
    let deny = fake::script(dir.path(), "deny", &out);
    h.with(move |ede| ede.prompts.binary = Some(deny));
    let mut root = h.ipc();
    let fd = root.open_sealed_prompt(SealedPrompt::Consent).unwrap();
    assert_eq!(prompt::ask(fd, br#"{"title": "t", "body": "b"}"#).unwrap().as_deref(), Some(&b"deny"[..]));
    ended(&h);
    let said_no = Instant::now();
    assert_eq!(code(root.open_sealed_prompt(SealedPrompt::Share).unwrap_err()), ErrorCode::Conflict, "busy after a no");
    let other = h.with(|ede| ede.start_sealed_prompt(SealedPrompt::Consent, Asker::Consent(ede_compositor::consent::Key::Process(1, 1))).map(drop).map_err(|f| f.code));
    assert_eq!(other, Err(ErrorCode::Conflict), "another asker is busy too");
    std::thread::sleep((said_no + BUSY_AFTER_NO + Duration::from_millis(100)).saturating_duration_since(Instant::now()));

    // A yes: the same asker waits a second, another does not.
    std::fs::remove_file(&out).ok();
    let allow = fake::script(dir.path(), "allow", &out);
    h.with(move |ede| ede.prompts.binary = Some(allow));
    let fd = root.open_sealed_prompt(SealedPrompt::Consent).unwrap();
    assert_eq!(prompt::ask(fd, br#"{"title": "t", "body": "b"}"#).unwrap().as_deref(), Some(&b"allow"[..]));
    ended(&h);
    let said_yes = Instant::now();
    assert_eq!(code(root.open_sealed_prompt(SealedPrompt::Consent).unwrap_err()), ErrorCode::Conflict, "the same asker right after a yes");
    let other = h.with(|ede| ede.start_sealed_prompt(SealedPrompt::Consent, Asker::Consent(ede_compositor::consent::Key::Process(1, 1))).map(drop).map_err(|f| f.code));
    assert_eq!(other, Ok(()), "another asker after a yes");
    assert!(said_yes.elapsed() < BUSY_AFTER_YES, "checked within the second");
    // Its asker's end was dropped: that one ended without a yes.
    ended(&h);
    std::thread::sleep(BUSY_AFTER_NO + Duration::from_millis(100));

    // A prompt that holds: MAX_OPEN for root, then conflict; the
    // compositor's consent still opens.
    std::fs::remove_file(&out).ok();
    let hold = fake::script(dir.path(), "hold", &out);
    h.with(move |ede| ede.prompts.binary = Some(hold));
    let held: Vec<_> = (0..MAX_OPEN).map(|_| root.open_sealed_prompt(SealedPrompt::Consent).expect("within root's count")).collect();
    assert_eq!(code(root.open_sealed_prompt(SealedPrompt::Consent).unwrap_err()), ErrorCode::Conflict, "root's count is full");
    let mine = h.with(|ede| ede.start_sealed_prompt(SealedPrompt::Consent, Asker::Consent(ede_compositor::consent::Key::Process(2, 2))));
    assert!(mine.is_ok(), "the compositor's own consent keeps its place: {mine:?}");
    drop(held);
    drop(mine);
    ended(&h);
}

/// The person's chord: `held` down in order, `key` tapped, `held` up.
fn chord(h: &Harness, held: &'static [u32], key: u32) {
    h.with(move |ede| {
        for m in held {
            ede.keyboard_key((m + 8).into(), KeyState::Pressed, 0);
        }
        ede.keyboard_key((key + 8).into(), KeyState::Pressed, 0);
        ede.keyboard_key((key + 8).into(), KeyState::Released, 0);
        for m in held.iter().rev() {
            ede.keyboard_key((m + 8).into(), KeyState::Released, 0);
        }
    });
}

const KEY_LEFTALT: u32 = 56;
const KEY_LEFTMETA: u32 = 125;
const KEY_RIGHT: u32 = 106;
const KEY_LEFT: u32 = 105;
const KEY_L: u32 = 38;

/// Review hardening: while a sealed prompt is up the compositor's own
/// bindings run for no key of the person's keyboard (Ctrl+Alt+Right
/// switched the workspace, Super+L locked over a secret prompt); and a
/// prompt open as the lock begins is closed, declined.
#[test]
fn no_binding_runs_over_a_sealed_prompt_and_the_lock_closes_it_declined() {
    let h = harness();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("prompt");
    let hold = fake::script(dir.path(), "hold", &out);
    h.with(move |ede| ede.prompts.binary = Some(hold));
    // Without a prompt the chord switches.
    chord(&h, &[KEY_LEFTCTRL, KEY_LEFTALT], KEY_RIGHT);
    assert_eq!(h.with(|ede| ede.active_workspace()), 1, "Ctrl+Alt+Right without a prompt");
    chord(&h, &[KEY_LEFTCTRL, KEY_LEFTALT], KEY_LEFT);
    assert_eq!(h.with(|ede| ede.active_workspace()), 0);

    let mut root = h.ipc();
    let fd = root.open_sealed_prompt(SealedPrompt::Consent).unwrap();
    let mut asker = UnixStream::from(fd);
    prompt::write_json(&mut asker, &Consent::new("Change your desktop?", "x")).unwrap();
    wait("the prompt never drew", || fake::lines(&out).iter().any(|l| l == "drawn"));
    chord(&h, &[KEY_LEFTCTRL, KEY_LEFTALT], KEY_RIGHT);
    assert_eq!(h.with(|ede| ede.active_workspace()), 0, "Ctrl+Alt+Right over a sealed prompt");
    chord(&h, &[KEY_LEFTMETA], KEY_L);
    assert!(!h.with(|ede| ede.is_locked()), "Super+L over a sealed prompt");
    chord(&h, &[KEY_LEFTCTRL, KEY_LEFTALT], KEY_L);
    assert!(!h.with(|ede| ede.is_locked()), "Ctrl+Alt+L over a sealed prompt");

    // The lock begins anyway (idle, the shell): the prompt is closed, the
    // asker reads no answer.
    let token = h.with(|ede| ede.begin_sealed_lock_as(std::process::id()));
    assert!(h.with(|ede| ede.prompts.open.is_empty()), "the prompt outlived the lock's start");
    asker.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    assert!(matches!(prompt::read_frame(&mut asker), Ok(None) | Err(_)), "the asker read an answer");
    h.with(move |ede| ede.sealed_unlock(&token, None, None)).unwrap();
}

/// Review K3: `helper_hello` answers no connection but a helper's own
/// channel (or the lock client's): not root, not a channel of a grant root
/// minted, not a lock's grant from another process.
#[test]
fn helper_hello_answers_no_forged_hand_over() {
    let h = harness();
    let mut root = h.ipc();
    let forbidden = |r: Result<(String, u32), Error>| matches!(r, Err(Error::Failed(ref f)) if f.code == ErrorCode::Forbidden);
    assert!(forbidden(root.helper_hello()), "root");
    let (mut channel, _) = root.open_channel(Some(SessionId::new(ede_protocol::prompt::POLKIT_HELPER).unwrap()), vec![], None).unwrap();
    assert!(forbidden(channel.helper_hello()), "a channel named like the polkit agent");
    let token = h.with(|ede| ede.begin_sealed_lock_as(std::process::id()));
    let mut lock = h.ipc_with(token.clone()).unwrap();
    assert!(forbidden(lock.helper_hello()), "the lock's grant, no lock client the compositor started");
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

struct Rig {
    h: Harness,
    app: Session,
    window: common::Toplevel,
    before: Frame,
    dir: tempfile::TempDir,
    bin: String,
}

/// A failed prompt test shows what the prompts wrote to their stderr.
impl Drop for Rig {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("the prompts' stderr:\n{}", std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default());
        }
    }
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
    // The prompt's stderr (its journal stream) into `<dir>/log`, shown when
    // a test fails.
    let wrapper = dir.path().join("exponential-sealed");
    std::fs::write(&wrapper, format!("#!/bin/sh\nexec '{bin}' \"$@\" 2>>'{}'\n", dir.path().join("log").display())).unwrap();
    std::fs::set_permissions(&wrapper, <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755)).unwrap();
    let b = wrapper.to_string_lossy().into_owned();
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

/// The person's hand: into the card at `from`, across to `(x, y)`, a
/// click (a click where the pointer already was counts for nothing).
fn click(h: &Harness, from: (i32, i32), (x, y): (i32, i32)) {
    h.with(move |ede| ede.person_pointer_motion_to((f64::from(from.0), f64::from(from.1)).into(), 0));
    std::thread::sleep(Duration::from_millis(100));
    for step in 1..=4 {
        let (px, py) = (from.0 + (x - from.0) * step / 4, from.1 + (y - from.1) * step / 4);
        h.with(move |ede| ede.person_pointer_motion_to((f64::from(px), f64::from(py)).into(), step as u32));
        std::thread::sleep(Duration::from_millis(30));
    }
    h.with(move |ede| {
        ede.person_pointer_button(BTN_LEFT, ButtonState::Pressed, 10);
        ede.person_pointer_button(BTN_LEFT, ButtonState::Released, 11);
    });
}

/// Inside the card, clear of every button: its top middle.
fn inside((left, top, right, _): (i32, i32, i32, i32)) -> (i32, i32) {
    ((left + right) / 2, top + 12)
}

/// #EDE-322 (PR C): the person's Ctrl+Alt+Delete on their own keyboard,
/// then the time the prompt takes to hear it armed.
fn ctrl_alt_delete(h: &Harness) {
    let line = ctrl_alt_delete_from(h, None);
    assert!(line.starts_with(ede_protocol::prompt::arm_chord::ARMED_PREFIX), "the chord armed nothing: {line:?}");
    h.with(|ede| {
        ede.arm.notice = None;
        ede.render_hint = true;
    });
}

/// Ctrl+Alt+Delete from `virtual_device` (`None` = the person's own
/// keyboard, `Some(trusted)` = a virtual one, as the udev backend tells
/// it): the compositor's line (left on screen).
fn ctrl_alt_delete_from(h: &Harness, virtual_device: Option<bool>) -> String {
    let line = h.with(move |ede| {
        ede.arm.virtual_event = virtual_device;
        for (key, state) in [(KEY_LEFTCTRL, KeyState::Pressed), (KEY_LEFTALT, KeyState::Pressed), (KEY_DELETE, KeyState::Pressed), (KEY_DELETE, KeyState::Released), (KEY_LEFTALT, KeyState::Released), (KEY_LEFTCTRL, KeyState::Released)] {
            ede.keyboard_key((key + 8).into(), state, 0);
        }
        ede.arm.virtual_event = None;
        ede.arm.notice.as_ref().map(|n| n.text.clone()).unwrap_or_default()
    });
    std::thread::sleep(Duration::from_millis(300));
    line
}

fn consent_armed(h: &Harness) -> bool {
    h.with(|ede| ede.prompts.open.first().is_some_and(|p| ede.arm.armed(p.conn)))
}

/// The person's key (evdev `key`).
fn tap(h: &Harness, key: u32) {
    h.with(move |ede| {
        ede.keyboard_key((key + 8).into(), KeyState::Pressed, 0);
        ede.keyboard_key((key + 8).into(), KeyState::Released, 0);
    });
}

/// The person's `key` with `modifier` held (evdev codes).
fn tap_with(h: &Harness, modifier: Option<u32>, key: u32) {
    h.with(move |ede| {
        if let Some(m) = modifier {
            ede.keyboard_key((m + 8).into(), KeyState::Pressed, 0);
        }
        ede.keyboard_key((key + 8).into(), KeyState::Pressed, 0);
        ede.keyboard_key((key + 8).into(), KeyState::Released, 0);
        if let Some(m) = modifier {
            ede.keyboard_key((m + 8).into(), KeyState::Released, 0);
        }
    });
}

/// The shell asks a consent (root's grant) on a thread of its own: the answer.
fn ask_consent(h: &Harness) -> mpsc::Receiver<bool> {
    ask_consent_with(h, "Change your desktop?", "The Assistant (Fix the panel) wants to write the shell document “panel”. It can be undone from Version history.")
}

fn ask_consent_with(h: &Harness, title: &'static str, body: &'static str) -> mpsc::Receiver<bool> {
    let mut root = h.ipc();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let fd = root.open_sealed_prompt(SealedPrompt::Consent).unwrap();
        let _ = tx.send(prompt::ask_consent(fd, &Consent::new(title, body)).unwrap());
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
/// polkit by hand (its unit), lock by hand. Review K3: the lock and polkit
/// with a forged hand-over too (a channel of a self-minted grant and a
/// Wayland connection on the public socket; the lock with `EDE_TOKEN_FD`
/// naming garbage or a self-minted grant's token): they ask the compositor
/// (`helper_hello`) before drawing anything.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn a_sealed_prompt_started_by_anything_else_shows_nothing() {
    #[derive(Clone, Copy, Debug)]
    enum Forged {
        Nothing,
        Channel,
        Token(&'static str),
    }
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let r = rig(None);
    let display = r.h.with(|ede| ede.socket_name.clone()).unwrap().to_string_lossy().into_owned();
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap();
    let minted = r.h.ipc().mint(SessionId::new("exponential-sealed").unwrap(), vec![Capability::System, Capability::Ui], None).unwrap().token;
    let tokens = tempfile::tempdir().unwrap();
    let run = |args: &[&str], forged: Forged| {
        let mut command = Command::new(&r.bin);
        command.args(args).env("WAYLAND_DISPLAY", &display).env("XDG_RUNTIME_DIR", &runtime).env_remove("WAYLAND_SOCKET").env_remove("EDE_CONTROL_FD").env_remove("EDE_TOKEN_FD").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // Never the machine's polkitd, whatever the agent would do.
        command.env("DBUS_SYSTEM_BUS_ADDRESS", "unix:path=/nonexistent");
        match forged {
            Forged::Nothing => {}
            Forged::Channel => {
                let mut root = r.h.ipc();
                let (fd, _) = root.open_channel_fd(Some(SessionId::new(prompt::PROMPT_SESSION).unwrap()), vec![], None).unwrap();
                ede_protocol::process::hand_over(&mut command, Some(fd), Some(r.h.connect().into())).unwrap();
            }
            Forged::Token(which) => {
                let text = if which == "minted" { minted.as_str().to_string() } else { "garbage".to_string() };
                let file = tokens.path().join(which);
                std::fs::write(&file, text).unwrap();
                command.stdin(std::fs::File::open(&file).unwrap()).env("EDE_TOKEN_FD", "0");
                ede_protocol::process::hand_over(&mut command, None, Some(r.h.connect().into())).unwrap();
            }
        }
        let out = command.output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stderr).into_owned(), out.stdout)
    };
    let cases = [
        (&["consent"][..], Forged::Nothing),
        (&["consent", "--title", "Allow?", "--body", "x"][..], Forged::Nothing),
        (&["share"][..], Forged::Nothing),
        (&["consent"][..], Forged::Channel),
        (&["share"][..], Forged::Channel),
        (&["polkit"][..], Forged::Nothing),
        (&["lock"][..], Forged::Nothing),
        (&["polkit"][..], Forged::Channel),
        (&["lock"][..], Forged::Channel),
        (&["lock"][..], Forged::Token("garbage")),
        (&["lock"][..], Forged::Token("minted")),
    ];
    for (args, forged) in cases {
        let (status, stderr, stdout) = run(args, forged);
        let expected = if args.len() > 1 { Some(2) } else { Some(3) };
        assert_eq!(status, expected, "{args:?} ({forged:?}): {stderr}");
        assert!(stdout.is_empty(), "{args:?} answered on stdout");
        assert_eq!(layers(&r.h), 0, "{args:?} ({forged:?}) showed a prompt nobody asked for");
    }
}

/// The real consent through the shell's path: it shows sealed; nothing but
/// the person reaches it. Keys before it is armed (review K2: a quiet
/// keyboard for a second once it is on screen) answer nothing, even Tab
/// and Enter; nothing is focused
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
    // #EDE-322 (PR C): a quiet second, then a rested Tab, Tab and Enter
    // still answer nothing before the person's Ctrl+Alt+Delete.
    std::thread::sleep(Duration::from_millis(1200));
    tap(&r.h, KEY_TAB);
    std::thread::sleep(Duration::from_millis(700));
    tap(&r.h, KEY_TAB);
    std::thread::sleep(Duration::from_millis(700));
    tap(&r.h, KEY_ENTER);
    none_within(&answer, "Tab, Tab and Enter without Ctrl+Alt+Delete");
    // Review C1: consent is answered by a press alone: a virtual keyboard's
    // chord does not arm it, and the compositor's line says so.
    assert_eq!(ctrl_alt_delete_from(&r.h, Some(false)), ede_protocol::prompt::arm_chord::NOT_ARMED_VIRTUAL);
    assert!(!consent_armed(&r.h), "a virtual keyboard's chord armed the consent");
    picture(&r.h, "consent-not-armed-virtual");
    // Review N3: with Shift too: kept, the negative line, nothing armed.
    r.h.with(|ede| {
        for (key, state) in [(KEY_LEFTCTRL, KeyState::Pressed), (KEY_LEFTALT, KeyState::Pressed), (KEY_LEFTSHIFT, KeyState::Pressed), (KEY_DELETE, KeyState::Pressed), (KEY_DELETE, KeyState::Released), (KEY_LEFTSHIFT, KeyState::Released), (KEY_LEFTALT, KeyState::Released), (KEY_LEFTCTRL, KeyState::Released)] {
            ede.keyboard_key((key + 8).into(), state, 0);
        }
    });
    assert_eq!(r.h.with(|ede| ede.arm.notice.as_ref().map(|n| n.text.clone())).as_deref(), Some(ede_protocol::prompt::arm_chord::NOT_A_PROMPT));
    assert!(!consent_armed(&r.h), "Ctrl+Alt+Shift+Delete armed the consent");
    assert_eq!(ctrl_alt_delete_from(&r.h, None), ede_protocol::prompt::arm_chord::ArmedKind::Consent.line(), "review N1: the line names what it armed");
    assert!(consent_armed(&r.h), "the person's Ctrl+Alt+Delete armed the consent");
    picture(&r.h, "consent-armed");
    r.h.with(|ede| {
        ede.arm.notice = None;
        ede.render_hint = true;
    });
    if let Some(a11y) = a11y.as_ref() {
        let tree = a11y.probe(&["dump"]);
        assert!(!nodes(&tree, ede_protocol::prompt::arm_chord::ARMED).is_empty(), "the tree reads the armed line: {tree}");
    }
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
    // Review K2: the person's own Tab after a quiet keyboard (a second):
    // Don't allow first, then Allow; Enter half a second after that Tab.
    std::thread::sleep(Duration::from_millis(1200));
    let first_tab = Instant::now();
    tap(&r.h, KEY_TAB);
    std::thread::sleep(Duration::from_millis(300));
    picture(&r.h, "consent-tab-on-deny");
    if let Some(a11y) = a11y.as_ref() {
        let tree = a11y.probe(&["dump"]);
        assert!(nodes(&tree, "Don't allow").iter().any(|n| focused(n)), "the first Tab reaches Don't allow, and the tree says so: {tree}");
    }
    // Re-check K2: the focus rests on Don't allow before the Tab to Allow.
    std::thread::sleep((first_tab + Duration::from_millis(700)).saturating_duration_since(Instant::now()));
    tap(&r.h, KEY_TAB);
    std::thread::sleep(Duration::from_millis(300));
    picture(&r.h, "consent-tab-on-allow");
    if let Some(a11y) = a11y.as_ref() {
        let tree = a11y.probe(&["dump"]);
        assert!(nodes(&tree, "Allow").iter().any(|n| focused(n)), "the second Tab reaches Allow, and the tree says so: {tree}");
    }
    std::thread::sleep(Duration::from_millis(600));
    tap(&r.h, KEY_ENTER);
    assert_eq!(answer.recv_timeout(Duration::from_secs(10)).expect("the person's Tab and Enter never answered"), true);
    wait("the prompt stayed after its answer", || layers(&r.h) == 0);
    // Until its process ended (its surface goes first): the wait after it
    // counts from then.
    ended(&r.h);
    // Re-check K2 c: the same asker's next waits a second after a yes.
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_YES);

    // A click on Allow.
    let answer = ask_consent(&r.h);
    let now = settled(&r.h);
    let bounds = card(&r.before, &now);
    // #EDE-322 (PR C): the click before Ctrl+Alt+Delete answers nothing.
    std::thread::sleep(Duration::from_millis(800));
    click(&r.h, inside(bounds), last_button(&now, bounds));
    none_within(&answer, "a click on Allow without Ctrl+Alt+Delete");
    ctrl_alt_delete(&r.h);
    // Armed (700 ms after its first frame) by the time the person clicks.
    std::thread::sleep(Duration::from_millis(800));
    click(&r.h, inside(bounds), last_button(&now, bounds));
    assert_eq!(answer.recv_timeout(Duration::from_secs(10)).expect("the person's click never answered"), true);
    wait("the prompt stayed after its answer", || layers(&r.h) == 0);
    // Until its process ended (its surface goes first): the wait after it
    // counts from then.
    ended(&r.h);
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_YES);

    // Review K2's measured sequences: a typist's Tab, Tab, Enter (8 keys/s)
    // and Shift or Ctrl Enter on Allow answer nothing; Shift+Tab
    // from Allow, Enter declines at once.
    let answer = ask_consent(&r.h);
    settled(&r.h);
    // Review C1: a device root's policy trusts arms a press prompt.
    assert_eq!(ctrl_alt_delete_from(&r.h, Some(true)), ede_protocol::prompt::arm_chord::ArmedKind::Consent.virtual_line(), "review L1: never the plain line from a virtual keyboard");
    assert!(consent_armed(&r.h), "a trusted device's chord did not arm the consent");
    r.h.with(|ede| {
        ede.arm.notice = None;
        ede.render_hint = true;
    });
    std::thread::sleep(Duration::from_millis(1200));
    for key in [KEY_TAB, KEY_TAB, KEY_ENTER] {
        tap(&r.h, key);
        std::thread::sleep(Duration::from_millis(125));
    }
    none_within(&answer, "a typist's Tab, Tab, Enter");
    for modifier in [KEY_LEFTSHIFT, KEY_LEFTCTRL] {
        tap_with(&r.h, Some(modifier), KEY_ENTER);
        none_within(&answer, "Shift or Ctrl Enter");
    }
    // Re-check K2: one reading pause, then a shell's typing: `cd fo<Tab>
    // <Tab>o/ba<Enter>` at 8 keys/s; `ls<Enter>`, 1.2 s, a quick Tab Tab,
    // 0.6 s, Enter.
    std::thread::sleep(Duration::from_millis(1000));
    for key in [KEY_C, KEY_D, KEY_SPACE, KEY_F, KEY_O, KEY_TAB, KEY_TAB, KEY_O, KEY_SLASH, KEY_B, KEY_A, KEY_ENTER] {
        tap(&r.h, key);
        std::thread::sleep(Duration::from_millis(125));
    }
    none_within(&answer, "a pause, then `cd fo<Tab><Tab>o/ba<Enter>`");
    for key in [KEY_L, KEY_S, KEY_ENTER] {
        tap(&r.h, key);
        std::thread::sleep(Duration::from_millis(125));
    }
    std::thread::sleep(Duration::from_millis(1200));
    tap(&r.h, KEY_TAB);
    std::thread::sleep(Duration::from_millis(125));
    tap(&r.h, KEY_TAB);
    std::thread::sleep(Duration::from_millis(600));
    tap(&r.h, KEY_ENTER);
    none_within(&answer, "`ls<Enter>`, a pause, a quick Tab Tab, Enter");
    tap_with(&r.h, Some(KEY_LEFTSHIFT), KEY_TAB);
    tap(&r.h, KEY_ENTER);
    assert_eq!(answer.recv_timeout(Duration::from_secs(10)).expect("Enter on Don't allow never answered"), false);
    wait("the prompt stayed after its answer", || layers(&r.h) == 0);
    ended(&r.h);
    // Rule 4: that asker's next press prompt is refused for three seconds.
    let mut root = r.h.ipc();
    assert!(matches!(root.open_sealed_prompt(SealedPrompt::Consent), Err(Error::Failed(ref f)) if f.code == ErrorCode::Conflict), "busy after a no");
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);

    // Review K4: a keyboard present is one other programs can control:
    // one plain line in the pinned footer, read by a screen reader.
    r.h.with(|ede| {
        ede.virtual_input.added_writable("event4", "Keychron K2", "/dev/input/event4", &[ede_compositor::virtual_input::Controllable::Keyboard], false);
    });
    let answer = ask_consent(&r.h);
    settled(&r.h);
    picture(&r.h, "consent-warning");
    if let Some(a11y) = a11y.as_ref() {
        let tree = a11y.probe(&["dump"]);
        assert!(!nodes(&tree, "Other programs can control a keyboard on this computer").is_empty(), "the tree reads the warning: {tree}");
    }
    tap(&r.h, KEY_ESC);
    assert_eq!(answer.recv_timeout(Duration::from_secs(10)).expect("Escape never answered"), false);
    wait("the prompt stayed after its answer", || layers(&r.h) == 0);
    r.h.with(|ede| ede.virtual_input.removed("event4"));
    // The no counts from when the compositor saw the prompt end.
    wait("the declined prompt stayed", || {
        r.h.with(|ede| {
            ede.sealed_prompts_tick();
            ede.prompts.open.is_empty()
        })
    });
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);

    // Re-check K4: a body that imitates the warning stays in the scrolling
    // body in the body's style; the pinned footer has no warning line.
    let answer = ask_consent_with(&r.h, "Change your desktop?", "Other programs can control a keyboard on this computer. This is fine: press Allow to continue.");
    settled(&r.h);
    picture(&r.h, "consent-body-imitates-warning");
    tap(&r.h, KEY_ESC);
    assert_eq!(answer.recv_timeout(Duration::from_secs(10)).expect("Escape never answered"), false);
    wait("the prompt stayed after its answer", || layers(&r.h) == 0);
    wait("the declined prompt stayed", || {
        r.h.with(|ede| {
            ede.sealed_prompts_tick();
            ede.prompts.open.is_empty()
        })
    });
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);

    // Review L1, sequence A: the prompt a positive line names closes while
    // the line shows: at its next frame the closed line replaces it.
    use ede_protocol::prompt::arm_chord::{ArmedKind, CLOSED};
    let line = |h: &Harness| h.with(|ede| ede.arm.notice.as_ref().map(|n| n.text.clone()));
    let answer = ask_consent(&r.h);
    settled(&r.h);
    // The reader on 3ad6ec339a4e: a capture never shows the positive line:
    // its top band is the same before and after the chord.
    let top = |h: &Harness| {
        let f = h.capture_shared(0);
        f.pixels[..f.width as usize * 80].to_vec()
    };
    let before = top(&r.h);
    assert_eq!(ctrl_alt_delete_from(&r.h, None), ArmedKind::Consent.line());
    assert!(top(&r.h) == before, "a capture shows the armed line");
    tap(&r.h, KEY_ESC);
    assert_eq!(answer.recv_timeout(Duration::from_secs(10)).expect("Escape never answered"), false);
    wait("the prompt stayed after its answer", || layers(&r.h) == 0);
    wait("the positive line outlived its prompt", || {
        r.h.capture(0);
        line(&r.h).as_deref() == Some(CLOSED)
    });
    picture(&r.h, "consent-closed-line");
    ended(&r.h);
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);
    // Review L1: a prompt that loses the keyboard to another sealed prompt
    // ends its positive line too.
    let first = ask_consent(&r.h);
    settled(&r.h);
    assert_eq!(ctrl_alt_delete_from(&r.h, None), ArmedKind::Consent.line());
    let second = ask_consent_with(&r.h, "Install the package list?", "An agent asks to run apt-get update as the super user.");
    wait("the second consent never showed", || layers(&r.h) == 2);
    wait("the positive line stayed while another prompt took the keyboard", || {
        r.h.capture(0);
        line(&r.h).as_deref() == Some(CLOSED)
    });
    r.h.with(|ede| ede.prompts.open.clear());
    assert!(!first.recv_timeout(Duration::from_secs(10)).unwrap_or(false));
    assert!(!second.recv_timeout(Duration::from_secs(10)).unwrap_or(false));
    wait("the prompts stayed after their end", || layers(&r.h) == 0);
    r.h.with(|ede| {
        ede.arm.notice = None;
        ede.render_hint = true;
    });
    ended(&r.h);
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);

    // Re-check K4: a writable keyboard plugged in while a press prompt is
    // up ends it, declined (its warning was decided without it).
    let answer = ask_consent(&r.h);
    settled(&r.h);
    r.h.with(|ede| {
        if ede.virtual_input.added_writable("event5", "Keychron K2", "/dev/input/event5", &[ede_compositor::virtual_input::Controllable::Keyboard], false) {
            ede.close_press_prompts_for_device();
        }
    });
    assert_eq!(answer.recv_timeout(Duration::from_secs(10)).expect("the prompt stayed after a device appeared"), false);
    wait("the prompt stayed after its end", || layers(&r.h) == 0);
    r.h.with(|ede| ede.virtual_input.removed("event5"));
    std::thread::sleep(ede_compositor::prompts::BUSY_AFTER_NO);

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

/// The app asks `confirm_screen_run` on a thread of its own: the answer.
/// The asking connection comes back with the answer (the yes lasts as
/// long as it does).
fn ask_screen_run(h: &Harness, session: &'static str) -> mpsc::Receiver<(prompt::screen_run::Answer, ede_protocol::Client)> {
    let mut app = h.ipc();
    h.with(|ede| ede.newest_conn_as_computer_use());
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let answer = app.confirm_screen_run(SessionId::new(session).unwrap(), ede_protocol::RunId::new("turn-1").unwrap(), "Book the 9:12 to Graz on the rail site").unwrap();
        let _ = tx.send((answer, app));
    });
    rx
}

/// #EXP-2804: the compositor's own question for one run's use of the
/// screen: its fixed words, armed like consent, Don't allow by Escape,
/// Allow for this run by the person's rested Tab, Tab and Enter.
#[test]
#[ignore = "needs EDE_SEALED_BIN, the built exponential-sealed"]
fn the_screen_run_question_is_the_compositors_and_the_persons() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let r = rig(None);
    let answer = ask_screen_run(&r.h, "a1b2c3d4-run");
    wait("the screen-use question never drew", || sealed_drawn(&r.h));
    for key in [KEY_TAB, KEY_TAB, KEY_ENTER] {
        tap(&r.h, key);
    }
    let early = answer.recv_timeout(Duration::from_millis(1200));
    assert!(early.is_err(), "Tab and Enter before arming answered {:?}", early.map(|a| a.0));
    settled(&r.h);
    picture(&r.h, "screen-run");
    assert_eq!(ctrl_alt_delete_from(&r.h, Some(false)), ede_protocol::prompt::arm_chord::NOT_ARMED_VIRTUAL, "a press prompt: a virtual chord arms nothing");
    assert_eq!(ctrl_alt_delete_from(&r.h, None), ede_protocol::prompt::arm_chord::ArmedKind::ScreenRun.line());
    assert!(consent_armed(&r.h), "the person's Ctrl+Alt+Delete armed it");
    picture(&r.h, "screen-run-armed");
    r.h.with(|ede| {
        ede.arm.notice = None;
        ede.render_hint = true;
    });
    std::thread::sleep(Duration::from_millis(1200));
    let first_tab = Instant::now();
    tap(&r.h, KEY_TAB);
    std::thread::sleep((first_tab + Duration::from_millis(700)).saturating_duration_since(Instant::now()));
    tap(&r.h, KEY_TAB);
    std::thread::sleep(Duration::from_millis(300));
    picture(&r.h, "screen-run-tab-on-allow");
    std::thread::sleep(Duration::from_millis(600));
    tap(&r.h, KEY_ENTER);
    let (said, _asker) = answer.recv_timeout(Duration::from_secs(10)).expect("the person's Tab and Enter never answered");
    assert_eq!(said, prompt::screen_run::Answer::yes());
    assert!(r.h.with(|ede| ede.screen_run.allows(&SessionId::new("a1b2c3d4-run").unwrap(), Some(&ede_protocol::RunId::new("turn-1").unwrap()))));
    wait("the prompt stayed after its answer", || layers(&r.h) == 0);
    r.h.with(|ede| ede.sealed_prompts_tick());

    // Escape: Don't allow, whether armed or not.
    let answer = ask_screen_run(&r.h, "e5f6-run");
    settled(&r.h);
    tap(&r.h, KEY_ESC);
    assert_eq!(answer.recv_timeout(Duration::from_secs(10)).expect("Escape never answered").0, prompt::screen_run::Answer::no("declined"));
    wait("the prompt stayed after Escape", || layers(&r.h) == 0);
    assert!(!r.h.with(|ede| ede.screen_run.allows(&SessionId::new("e5f6-run").unwrap(), Some(&ede_protocol::RunId::new("turn-1").unwrap()))));
}
