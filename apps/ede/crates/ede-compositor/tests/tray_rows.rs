//! #EDE-340 (once per app, Stop per chat; #EDE-327 note 45a3babc): the
//! computer-use tray's permissions group. A chat that READS without a run
//! is a row (recorded at each allowed per-read check, by its root); a Stop
//! on any row holds that chat's whole tree for all three permissions until
//! the person allows it again; "Allow again" is drawn by the compositor
//! over the shell's tray popup and counts ONLY the person's real seat: not
//! the `input` op (the harness's or the shell's own "person" path), not an
//! agent's driving, not while locked, never an op. It is black in a capture.

mod common;

use std::time::{Duration, Instant};

use common::Session;
use ede_compositor::{backend::headless::Harness, Config};
use ede_protocol::{AllowAgainPlace, Client, HoldReason, Permission, SessionId, SPACE_TRAY_NAMESPACE};
use smithay::backend::input::{self as input, ButtonState, Device, DeviceCapability, InputBackend, InputEvent, InputTime, PointerButtonEvent, UnusedEvent};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Anchor;

const RED: u32 = 0xffff_0000;
const GREEN: u32 = 0xff00_ff00;
const BLACK: u32 = 0xff00_0000;
const BTN_LEFT: u32 = 0x110;

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    Harness::start(Config::default(), &[(1280, 800)])
}

fn s(id: &str) -> SessionId {
    SessionId::new(id).unwrap()
}

/// The app the person allowed (computer use and voice, for the harness).
fn app(h: &Harness) -> Client {
    let mut client = h.ipc();
    h.with(|ede| ede.newest_conn_as_computer_use());
    client.set_space_only(false).unwrap();
    client
}

/// A connection of the shell the compositor started.
fn shell(h: &Harness) -> Client {
    let pid = std::process::id();
    h.with(move |ede| ede.shell_stand_in = Some(pid));
    let client = h.ipc();
    h.with(|ede| ede.shell_stand_in = None);
    client
}

/// A read of chat `root` by its session `session` (`voiceScreenRead`, the
/// read the harness's app holds).
fn read(cu: &mut Client, session: &str, root: &str) -> HoldReason {
    cu.screen_run_holds(&s(session), &s(root), Permission::VoiceScreenRead).unwrap().reason
}

fn held(h: &Harness, root: &str) -> [bool; 3] {
    let root = ede_grants::Root::new(root).unwrap();
    h.with(move |ede| [Permission::ComputerUse, Permission::ScreenMemoryRead, Permission::VoiceScreenRead].map(|p| ede.ipc.consent.grants.held(&root, p)))
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A chat that reads is a row by its root (a child's read too), a refused
/// read and the app's own capturer are none; the row goes 2 minutes after
/// the newest read; a Stop on it holds the chat's tree for all three
/// permissions, lists it as stopped, and refuses every later read of the
/// tree with no timer; another chat reads on.
#[test]
fn a_reading_chat_is_a_row_and_its_stop_holds_the_whole_tree() {
    let h = harness();
    let (mut cu, mut tray) = (app(&h), shell(&h));
    assert_eq!(tray.screen_rows().unwrap(), Default::default());
    assert_eq!(read(&mut cu, "child", "chat"), HoldReason::Allowed);
    assert_eq!(read(&mut cu, "notes", "notes"), HoldReason::Allowed);
    let capturer = s(ede_protocol::CAPTURER);
    assert_eq!(cu.screen_run_holds(&capturer, &capturer, Permission::VoiceScreenRead).unwrap().reason, HoldReason::Allowed);
    let rows = tray.screen_rows().unwrap();
    assert!(rows.runs.is_empty() && rows.stopped.is_empty());
    assert_eq!(rows.reads.iter().map(|r| (r.session.as_str(), r.permission)).collect::<Vec<_>>(), [("chat", Permission::VoiceScreenRead), ("notes", Permission::VoiceScreenRead)], "by root, first read first; no capturer, no refused read");
    assert_eq!(rows.reads[0].at % 60_000, 0, "cut to the minute");

    // The tray's Stop on the reader's row.
    tray.take_back_screen(s("chat")).unwrap();
    assert_eq!(held(&h, "chat"), [true; 3]);
    let rows = tray.screen_rows().unwrap();
    assert_eq!(rows.stopped, [s("chat")]);
    assert_eq!(rows.reads.iter().map(|r| r.session.as_str()).collect::<Vec<_>>(), ["notes"], "a stopped chat's reads are not listed");
    assert_eq!(read(&mut cu, "child", "chat"), HoldReason::TakenBack);
    assert_eq!(read(&mut cu, "sibling", "chat"), HoldReason::TakenBack, "a session of the tree it never saw");
    assert_eq!(read(&mut cu, "notes", "notes"), HoldReason::Allowed, "another chat reads on");

    // Two minutes later: the reader's row is gone; the stop is not.
    h.with(|ede| ede.screen_reads_age(ede_protocol::READ_SHOWN_SECS));
    let rows = tray.screen_rows().unwrap();
    assert!(rows.reads.is_empty());
    assert_eq!(rows.stopped, [s("chat")], "no timer brings it back");
    assert_eq!(read(&mut cu, "child", "chat"), HoldReason::TakenBack);
    // An id the compositor never saw takes nothing back.
    tray.take_back_screen(s("never")).unwrap();
    assert_eq!(held(&h, "never"), [false; 3]);
}

/// ATTACK: nobody but the shell lists the rows or places the button.
#[test]
fn only_the_shell_lists_the_rows_or_places_the_button() {
    let h = harness();
    let mut cu = app(&h);
    for (who, client) in [("the app", &mut cu), ("a root token", &mut h.ipc())] {
        assert!(client.screen_rows().is_err(), "{who} lists");
        assert!(client.place_allow_again(vec![]).is_err(), "{who} places");
    }
}

/// A backend that only presses buttons: what libinput's pointer button says.
#[derive(Debug)]
struct Fake;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FakeDevice;

impl Device for FakeDevice {
    fn id(&self) -> String {
        "fake".into()
    }
    fn name(&self) -> String {
        "fake mouse".into()
    }
    fn has_capability(&self, capability: DeviceCapability) -> bool {
        capability == DeviceCapability::Pointer
    }
    fn usb_id(&self) -> Option<(u32, u32)> {
        None
    }
    fn syspath(&self) -> Option<std::path::PathBuf> {
        None
    }
}

#[derive(Debug)]
struct Button(ButtonState);

impl input::Event<Fake> for Button {
    fn time(&self) -> InputTime {
        InputTime::from_millis(0)
    }
    fn device(&self) -> FakeDevice {
        FakeDevice
    }
}

impl PointerButtonEvent<Fake> for Button {
    fn button_code(&self) -> u32 {
        BTN_LEFT
    }
    fn state(&self) -> ButtonState {
        self.0
    }
}

impl InputBackend for Fake {
    type Device = FakeDevice;
    type KeyboardKeyEvent = UnusedEvent;
    type PointerAxisEvent = UnusedEvent;
    type PointerButtonEvent = Button;
    type PointerMotionEvent = UnusedEvent;
    type PointerMotionAbsoluteEvent = UnusedEvent;
    type GestureSwipeBeginEvent = UnusedEvent;
    type GestureSwipeUpdateEvent = UnusedEvent;
    type GestureSwipeEndEvent = UnusedEvent;
    type GesturePinchBeginEvent = UnusedEvent;
    type GesturePinchUpdateEvent = UnusedEvent;
    type GesturePinchEndEvent = UnusedEvent;
    type GestureHoldBeginEvent = UnusedEvent;
    type GestureHoldEndEvent = UnusedEvent;
    type TouchDownEvent = UnusedEvent;
    type TouchUpEvent = UnusedEvent;
    type TouchMotionEvent = UnusedEvent;
    type TouchCancelEvent = UnusedEvent;
    type TouchFrameEvent = UnusedEvent;
    type TabletToolAxisEvent = UnusedEvent;
    type TabletToolProximityEvent = UnusedEvent;
    type TabletToolTipEvent = UnusedEvent;
    type TabletToolButtonEvent = UnusedEvent;
    type SwitchToggleEvent = UnusedEvent;
    type SpecialEvent = ();
}

/// A click of the person's real mouse at the pointer.
fn real_click(h: &Harness) {
    h.with(|ede| {
        for state in [ButtonState::Pressed, ButtonState::Released] {
            ede.process_input_event(InputEvent::<Fake>::PointerButton { event: Button(state) });
        }
    });
}

fn point_at(h: &Harness, x: f64, y: f64) {
    h.with(move |ede| ede.pointer_motion_to((x, y).into(), 0));
}

/// "Allow again": drawn by the compositor over the shell's tray popup, at
/// the place the shell left, black in a capture; the `input` op's person
/// path, an agent's driving and a click while locked leave the chat
/// stopped; the person's real click allows it again (the three holds go,
/// the stopped row goes, the chat may use the screen again).
#[test]
fn allow_again_takes_the_persons_real_click_only() {
    let h = harness();
    let (mut cu, mut tray) = (app(&h), shell(&h));
    assert_eq!(read(&mut cu, "child", "chat"), HoldReason::Allowed);
    tray.take_back_screen(s("chat")).unwrap();
    assert_eq!(held(&h, "chat"), [true; 3]);

    // The shell's taskbar and its tray popup (layer y 752..800; the popup
    // at x 40..520, y 152..752).
    let mut desk = Session::connect(h.connect());
    let pid = std::process::id();
    h.with(move |ede| ede.shell_stand_in = Some(pid));
    let taskbar = desk.layer("exponential-shell:taskbar", Anchor::Bottom | Anchor::Left | Anchor::Right, (1280, 48), 48);
    desk.draw_layer(&taskbar, RED);
    let _popup = desk.named_layer_popup(&taskbar, (40, -600), (480, 600), false, GREEN, Some(SPACE_TRAY_NAMESPACE));
    h.with(|ede| ede.shell_stand_in = None);
    wait("the popup shows", || h.capture(0).at(280, 452) == GREEN);

    // A place outside the popup, and one for a chat that is not stopped: ignored.
    let place = |session: &str, x: i32, y: i32| AllowAgainPlace { session: s(session), x, y, width: 140, height: 32 };
    tray.place_allow_again(vec![place("chat", 400, 590), place("notes", 300, 100)]).unwrap();
    point_at(&h, 40.0 + 400.0 + 70.0, 152.0 + 590.0 + 16.0);
    real_click(&h);
    assert_eq!(held(&h, "chat"), [true; 3], "a place outside the popup is no button");

    // The button, inside: drawn on the person's screen, black in a capture.
    tray.place_allow_again(vec![place("chat", 300, 100)]).unwrap();
    let (bx, by) = (40.0 + 300.0 + 70.0, 152.0 + 100.0 + 16.0);
    wait("the button is drawn", || h.capture(0).at(bx as i32 - 60, by as i32) != GREEN);
    assert_eq!(h.capture_shared(0).at(bx as i32 - 60, by as i32), BLACK, "the button leaked into a capture");
    point_at(&h, bx, by);

    // The `input` op's person path (the harness's, the shell's) and an agent's driving: no.
    h.with(|ede| {
        ede.person_pointer_button(BTN_LEFT, ButtonState::Pressed, 0);
        ede.person_pointer_button(BTN_LEFT, ButtonState::Released, 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 0);
    });
    assert_eq!(held(&h, "chat"), [true; 3], "only the person's real seat allows again");
    assert_eq!(read(&mut cu, "child", "chat"), HoldReason::TakenBack);

    // Locked: the real click is not taken.
    let mut locker = Session::connect(h.connect());
    let lock = locker.lock();
    let surfaces = locker.lock_surfaces(&lock);
    locker.draw_lock(&surfaces[0], RED);
    wait("locked", || h.with(|ede| ede.is_locked()));
    point_at(&h, bx, by);
    real_click(&h);
    assert_eq!(held(&h, "chat"), [true; 3], "not while locked");
    lock.unlock_and_destroy();
    locker.roundtrip();
    wait("unlocked", || !h.with(|ede| ede.is_locked()));
    point_at(&h, bx, by);

    // The person's real click on it.
    real_click(&h);
    assert_eq!(held(&h, "chat"), [false; 3]);
    assert!(tray.screen_rows().unwrap().stopped.is_empty());
    assert_eq!(read(&mut cu, "child", "chat"), HoldReason::Allowed, "the chat may read again");
    wait("the button goes", || h.capture(0).at(bx as i32 - 60, by as i32) == GREEN);
}
