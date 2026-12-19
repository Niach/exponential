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
use common::real_seat::{real_click, real_move, Button, Fake};
use smithay::backend::input::{ButtonState, InputEvent};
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

/// A Screen memory read of chat `root` by its session `session` (a
/// `screenMemoryRead` check is a read; a bare `voiceScreenRead` check is
/// not, see `a_spoken_turns_check_is_no_read_its_registration_is`).
fn read(cu: &mut Client, session: &str, root: &str) -> HoldReason {
    cu.screen_run_holds(&s(session), &s(root), Permission::ScreenMemoryRead).unwrap().reason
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
    assert_eq!(cu.screen_run_holds(&capturer, &capturer, Permission::ScreenMemoryRead).unwrap().reason, HoldReason::Allowed);
    let rows = tray.screen_rows().unwrap();
    assert!(rows.runs.is_empty() && rows.stopped.is_empty());
    assert_eq!(rows.reads.iter().map(|r| (r.session.as_str(), r.permission)).collect::<Vec<_>>(), [("chat", Permission::ScreenMemoryRead), ("notes", Permission::ScreenMemoryRead)], "by root, first read first; no capturer, no refused read");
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

/// Something else moves the person's pointer (an agent driving the desk,
/// the `input` op's person path).
fn point_at(h: &Harness, x: f64, y: f64) {
    h.with(move |ede| ede.pointer_motion_to((x, y).into(), 0));
}

fn steady() {
    std::thread::sleep(ede_compositor::allow_again::STEADY + Duration::from_millis(100));
}

/// "Allow again" (#EDE-341's review): drawn by the compositor over the
/// shell's tray popup, at the place the shell left, black in a capture. It
/// counts only for the person's real click after their real motion ENTERED
/// it, once it stood still and visible for half a second: a button placed
/// under a still pointer, one entered too soon, a pointer another chat (or
/// the `input` op) moved onto it, a driven motion during the press, the
/// `input` op's or an agent's click and a click while locked leave the
/// chat stopped; an oversized place or one outside the popup is none.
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

    let place = |session: &str, x: i32, y: i32, width: i32| AllowAgainPlace { session: s(session), x, y, width, height: 32 };
    let (bx, by) = (40.0 + 300.0 + 70.0, 152.0 + 100.0 + 16.0);
    let away = (bx, by + 100.0);
    // Outside the popup, too big, a chat that is not stopped: none.
    tray.place_allow_again(vec![place("chat", 400, 590, 140), place("notes", 300, 100, 140)]).unwrap();
    tray.place_allow_again(vec![place("chat", 100, 100, 400)]).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(h.capture(0).at(bx as i32 - 60, by as i32), GREEN, "no button");

    // Placed under the person's still pointer: drawn (black in a capture),
    // entered too soon, then still under it: no.
    real_move(&h, bx, by);
    tray.place_allow_again(vec![place("chat", 300, 100, 140)]).unwrap();
    wait("the button is drawn", || h.capture(0).at(bx as i32 - 60, by as i32) != GREEN);
    assert_eq!(h.capture_shared(0).at(bx as i32 - 60, by as i32), BLACK, "the button leaked into a capture");
    real_click(&h);
    real_move(&h, away.0, away.1);
    real_move(&h, bx, by);
    real_click(&h);
    steady();
    real_click(&h);
    assert_eq!(held(&h, "chat"), [true; 3], "a button that came under the pointer, or one entered before it stood still");

    // Another chat drives the pointer onto it; the person clicks without moving: no.
    point_at(&h, away.0, away.1);
    point_at(&h, bx, by);
    real_click(&h);
    assert_eq!(held(&h, "chat"), [true; 3], "a driven pointer arms nothing");
    // The person entered it, then a driven nudge: disarmed.
    real_move(&h, away.0, away.1);
    real_move(&h, bx, by);
    point_at(&h, bx + 1.0, by);
    real_click(&h);
    assert_eq!(held(&h, "chat"), [true; 3], "a driven motion after the person's disarms");
    // A driven motion between the press and the release: no.
    real_move(&h, away.0, away.1);
    real_move(&h, bx, by);
    h.with(move |ede| {
        ede.process_input_event(InputEvent::<Fake>::PointerButton { event: Button(ButtonState::Pressed) });
        ede.pointer_motion_to((bx + 1.0, by).into(), 0);
        ede.process_input_event(InputEvent::<Fake>::PointerButton { event: Button(ButtonState::Released) });
    });
    assert_eq!(held(&h, "chat"), [true; 3], "a driven motion during the press");
    // The `input` op's person path and an agent's click on an armed button: no.
    real_move(&h, away.0, away.1);
    real_move(&h, bx, by);
    h.with(|ede| {
        ede.person_pointer_button(BTN_LEFT, ButtonState::Pressed, 0);
        ede.person_pointer_button(BTN_LEFT, ButtonState::Released, 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Pressed, 0);
        ede.pointer_button(BTN_LEFT, ButtonState::Released, 0);
    });
    assert_eq!(held(&h, "chat"), [true; 3], "only the person's real seat allows again");
    assert_eq!(read(&mut cu, "child", "chat"), HoldReason::TakenBack);

    // Driven to 1 px outside it, then a hand resting on the mouse (2 px
    // in): no aim, not armed.
    point_at(&h, bx, 251.0);
    real_move(&h, bx, 253.0);
    real_click(&h);
    assert_eq!(held(&h, "chat"), [true; 3], "a 2 px real nudge after a driven move");

    // Locked: the real click is not taken.
    let mut locker = Session::connect(h.connect());
    let lock = locker.lock();
    let surfaces = locker.lock_surfaces(&lock);
    locker.draw_lock(&surfaces[0], RED);
    wait("locked", || h.with(|ede| ede.is_locked()));
    real_move(&h, away.0, away.1);
    real_move(&h, bx, by);
    real_click(&h);
    assert_eq!(held(&h, "chat"), [true; 3], "not while locked");
    lock.unlock_and_destroy();
    locker.roundtrip();
    wait("unlocked", || !h.with(|ede| ede.is_locked()));

    // Shown again after the lock: it stands anew; then the person's own
    // motion into it and their click.
    real_move(&h, away.0, away.1);
    steady();
    real_move(&h, bx, by);
    real_click(&h);
    assert_eq!(held(&h, "chat"), [false; 3]);
    assert!(tray.screen_rows().unwrap().stopped.is_empty());
    assert_eq!(read(&mut cu, "child", "chat"), HoldReason::Allowed, "the chat may read again");
    wait("the button goes", || h.capture(0).at(bx as i32 - 60, by as i32) == GREEN);
}

/// #EDE-341's review: a motion of the person's pointer routed over a
/// taken-over space's view (the `input` op's person path here) is no real
/// motion either: it spoils the press under way, and the person's motion
/// back onto the button does not make it count.
#[test]
fn a_motion_routed_over_a_taken_over_view_spoils_the_press() {
    let (h, _dir) = common::space::start_with_spaces(&[(1280, 800)]);
    let (mut cu, mut tray) = (app(&h), shell(&h));
    assert_eq!(read(&mut cu, "child", "chat"), HoldReason::Allowed);
    tray.take_back_screen(s("chat")).unwrap();

    // A space the person took over through the shell's view (x 880..1280,
    // y 500..800, its picture in the top 200), and the tray popup (x 40..520,
    // y 60..460) of a bar at the top.
    let grant = h.ipc().mint(s("run-1"), vec![ede_protocol::Capability::Space], None).unwrap();
    let mut agent = h.ipc_with(grant.token).unwrap();
    let space = agent.create_space(640, 480).unwrap();
    let mut desk = Session::connect(h.connect());
    let pid = std::process::id();
    h.with(move |ede| ede.shell_stand_in = Some(pid));
    let view = desk.layer(ede_protocol::SPACE_VIEW_NAMESPACE, Anchor::Bottom | Anchor::Right, (400, 300), 0);
    desk.draw_layer(&view, RED);
    let bar = desk.layer("exponential-shell:taskbar", Anchor::Top | Anchor::Left | Anchor::Right, (1280, 48), 0);
    desk.draw_layer(&bar, RED);
    let _popup = desk.named_layer_popup(&bar, (40, 60), (480, 400), false, GREEN, Some(SPACE_TRAY_NAMESPACE));
    h.with(|ede| ede.shell_stand_in = None);
    wait("the popup shows", || h.capture(0).at(280, 300) == GREEN);
    let rect = ede_protocol::SpaceViewRect { namespace: ede_protocol::SPACE_VIEW_NAMESPACE.into(), x: 0, y: 0, width: 400, height: 200 };
    h.ipc().control_space(space.id.clone(), ede_protocol::SpaceControl::Person, Some(rect)).unwrap();

    tray.place_allow_again(vec![AllowAgainPlace { session: s("chat"), x: 300, y: 100, width: 140, height: 32 }]).unwrap();
    let (bx, by) = (40.0 + 300.0 + 70.0, 60.0 + 100.0 + 16.0);
    wait("the button is drawn", || h.capture(0).at(bx as i32 - 60, by as i32) != GREEN);
    steady();
    real_move(&h, 200.0, 300.0);
    real_move(&h, bx, by);
    h.with(move |ede| {
        ede.process_input_event(InputEvent::<Fake>::PointerButton { event: Button(ButtonState::Pressed) });
        // Over the taken-over view's picture: routed to the space.
        ede.person_pointer_motion_to((1080.0, 600.0).into(), 0);
    });
    let space_at = h.with(|ede| ede.spaces.iter().next().map(|s| s.desk.seat.get_pointer().unwrap().current_location()).unwrap());
    assert_eq!((space_at.x.round(), space_at.y.round()), (320.0, 240.0), "the motion went over the view, to the space");
    real_move(&h, bx, by);
    h.with(|ede| ede.process_input_event(InputEvent::<Fake>::PointerButton { event: Button(ButtonState::Released) }));
    assert_eq!(held(&h, "chat"), [true; 3], "a routed motion during the press");
}

/// #EDE-340 on #480: the same through the view as the shell's WINDOW
/// (#EDE-352): a motion routed over its picture is no real motion either:
/// it spoils the press under way.
#[test]
fn a_motion_routed_over_the_views_window_spoils_the_press() {
    let (h, _dir) = common::space::start_with_spaces(&[(1280, 800)]);
    let (mut cu, mut tray) = (app(&h), shell(&h));
    assert_eq!(read(&mut cu, "child", "chat"), HoldReason::Allowed);
    tray.take_back_screen(s("chat")).unwrap();

    // A space the person took over through the shell's view window (at
    // 880, 500, 400x300, its picture in the top 200), and the tray popup
    // (x 40..520, y 60..460) of a bar at the top.
    let grant = h.ipc().mint(s("run-1"), vec![ede_protocol::Capability::Space], None).unwrap();
    let mut agent = h.ipc_with(grant.token).unwrap();
    let space = agent.create_space(640, 480).unwrap();
    let mut desk = Session::connect(h.connect());
    let pid = std::process::id();
    h.with(move |ede| ede.shell_stand_in = Some(pid));
    let view = desk.toplevel("Agent space");
    view.toplevel.set_app_id(ede_protocol::SPACE_VIEW_APP_ID.into());
    desk.draw(&view, 400, 300, RED);
    common::space::wait_for(&mut desk, |_| h.with(|ede| ede.desk.space.elements().count() == 1));
    h.with(|ede| {
        let w = ede.desk.space.elements().next().unwrap().clone();
        ede.desk.space.map_element(w, (880, 500), true);
    });
    let bar = desk.layer("exponential-shell:taskbar", Anchor::Top | Anchor::Left | Anchor::Right, (1280, 48), 0);
    desk.draw_layer(&bar, RED);
    let _popup = desk.named_layer_popup(&bar, (40, 60), (480, 400), false, GREEN, Some(SPACE_TRAY_NAMESPACE));
    h.with(|ede| ede.shell_stand_in = None);
    wait("the popup shows", || h.capture(0).at(280, 300) == GREEN);
    let rect = ede_protocol::SpaceViewRect { namespace: ede_protocol::SPACE_VIEW_NAMESPACE.into(), x: 0, y: 0, width: 400, height: 200 };
    h.ipc().control_space(space.id.clone(), ede_protocol::SpaceControl::Person, Some(rect)).unwrap();

    tray.place_allow_again(vec![AllowAgainPlace { session: s("chat"), x: 300, y: 100, width: 140, height: 32 }]).unwrap();
    let (bx, by) = (40.0 + 300.0 + 70.0, 60.0 + 100.0 + 16.0);
    wait("the button is drawn", || h.capture(0).at(bx as i32 - 60, by as i32) != GREEN);
    steady();
    real_move(&h, 200.0, 300.0);
    real_move(&h, bx, by);
    h.with(move |ede| {
        ede.process_input_event(InputEvent::<Fake>::PointerButton { event: Button(ButtonState::Pressed) });
        // Over the view window's picture: routed to the space (the window
        // is the shell's while its client is: the stand-in is asked live).
        ede.shell_stand_in = Some(pid);
        ede.person_pointer_motion_to((1080.0, 600.0).into(), 0);
        ede.shell_stand_in = None;
    });
    let space_at = h.with(|ede| ede.spaces.iter().next().map(|s| s.desk.seat.get_pointer().unwrap().current_location()).unwrap());
    assert_eq!((space_at.x.round(), space_at.y.round()), (320.0, 240.0), "the motion went over the window, to the space");
    real_move(&h, bx, by);
    h.with(|ede| ede.process_input_event(InputEvent::<Fake>::PointerButton { event: Button(ButtonState::Released) }));
    assert_eq!(held(&h, "chat"), [true; 3], "a routed motion during the press");

    // The person's own steady motion and click afterwards still count.
    steady();
    real_move(&h, 200.0, 300.0);
    real_move(&h, bx, by);
    real_click(&h);
    assert_eq!(held(&h, "chat"), [false; 3]);
}

/// #EDE-340 (the reader on the train's dry run): a spoken turn checks
/// `voiceScreenRead` once when it is classified; that check alone is no
/// read and leaves no row. Its first look is its accepted voice
/// registration: a run row while registered (the shell's projection shows
/// a chat with a run and a read as ONE row, the run's: spaces.json "a chat
/// with a run and reads"), "Read your screen at" for 2 minutes after.
/// Screen memory's checked read keeps its reader row.
#[test]
fn a_spoken_turns_check_is_no_read_its_registration_is() {
    let h = harness();
    let (mut cu, mut tray) = (app(&h), shell(&h));
    assert_eq!(cu.screen_run_holds(&s("talk"), &s("chat"), Permission::VoiceScreenRead).unwrap().reason, HoldReason::Allowed);
    assert_eq!(tray.screen_rows().unwrap(), Default::default(), "the classification's check: no row");

    let run = ede_protocol::RunId::new("turn-1").unwrap();
    assert!(cu.confirm_screen_run_as(s("talk"), run, s("chat"), Permission::VoiceScreenRead).unwrap().allowed);
    let rows = tray.screen_rows().unwrap();
    assert_eq!(rows.runs.iter().map(|r| (r.session.as_str(), r.permission)).collect::<Vec<_>>(), [("chat", Permission::VoiceScreenRead)]);
    assert_eq!(rows.reads.iter().map(|r| (r.session.as_str(), r.permission)).collect::<Vec<_>>(), [("chat", Permission::VoiceScreenRead)], "the registration is the chat's read");
    // More checks of the registered turn add nothing.
    assert_eq!(cu.screen_run_holds(&s("talk"), &s("chat"), Permission::VoiceScreenRead).unwrap().reason, HoldReason::Allowed);
    assert_eq!(tray.screen_rows().unwrap(), rows);

    // The turn ends: its read stays 2 minutes, then goes.
    cu.end_screen_run(s("talk")).unwrap();
    let rows = tray.screen_rows().unwrap();
    assert!(rows.runs.is_empty());
    assert_eq!(rows.reads.iter().map(|r| r.session.as_str()).collect::<Vec<_>>(), ["chat"]);
    h.with(|ede| ede.screen_reads_age(ede_protocol::READ_SHOWN_SECS));
    assert_eq!(tray.screen_rows().unwrap(), Default::default());

    // Screen memory's check is a read: its row, 2 minutes.
    assert_eq!(read(&mut cu, "notes", "notes"), HoldReason::Allowed);
    assert_eq!(tray.screen_rows().unwrap().reads.iter().map(|r| (r.session.as_str(), r.permission)).collect::<Vec<_>>(), [("notes", Permission::ScreenMemoryRead)]);
    h.with(|ede| ede.screen_reads_age(ede_protocol::READ_SHOWN_SECS));
    assert!(tray.screen_rows().unwrap().reads.is_empty());
}

/// #EDE-341's review: a popup shut and opened again (here somewhere else)
/// shows its buttons anew: the same places sent again do not keep the
/// half second they stood before it shut.
#[test]
fn a_reopened_popup_shows_its_buttons_anew() {
    let h = harness();
    let (mut cu, mut tray) = (app(&h), shell(&h));
    assert_eq!(read(&mut cu, "child", "chat"), HoldReason::Allowed);
    tray.take_back_screen(s("chat")).unwrap();
    let mut desk = Session::connect(h.connect());
    let pid = std::process::id();
    h.with(move |ede| ede.shell_stand_in = Some(pid));
    let taskbar = desk.layer("exponential-shell:taskbar", Anchor::Bottom | Anchor::Left | Anchor::Right, (1280, 48), 48);
    desk.draw_layer(&taskbar, RED);
    let first = desk.named_layer_popup(&taskbar, (40, -600), (480, 600), false, GREEN, Some(SPACE_TRAY_NAMESPACE));
    h.with(|ede| ede.shell_stand_in = None);
    wait("the popup shows", || h.capture(0).at(280, 452) == GREEN);
    let places = || vec![AllowAgainPlace { session: s("chat"), x: 300, y: 100, width: 140, height: 32 }];
    tray.place_allow_again(places()).unwrap();
    steady();

    // Shut, then (well after the half second) open again 200 px to the right.
    first.popup.destroy();
    first.surface.destroy();
    desk.roundtrip();
    wait("the popup is gone", || h.capture(0).at(280, 452) != GREEN);
    // The person moves meanwhile (the compositor sees no popup then).
    real_move(&h, 900.0, 400.0);
    steady();
    h.with(move |ede| ede.shell_stand_in = Some(pid));
    let _again = desk.named_layer_popup(&taskbar, (240, -600), (480, 600), false, GREEN, Some(SPACE_TRAY_NAMESPACE));
    h.with(|ede| ede.shell_stand_in = None);
    wait("the popup shows again", || h.capture(0).at(480, 452) == GREEN);
    tray.place_allow_again(places()).unwrap();
    let (bx, by) = (240.0 + 300.0 + 70.0, 152.0 + 100.0 + 16.0);
    wait("the button is drawn", || h.capture(0).at(bx as i32 - 60, by as i32) != GREEN);
    real_move(&h, bx, by + 100.0);
    real_move(&h, bx, by);
    real_click(&h);
    assert_eq!(held(&h, "chat"), [true; 3], "a button shown 0 ms ago counted");
    steady();
    real_move(&h, bx, by + 100.0);
    real_move(&h, bx, by);
    real_click(&h);
    assert_eq!(held(&h, "chat"), [false; 3], "half a second later, the person's own motion in and click");
}

/// #EDE-340 (the VM rows): after a compositor restart the stopped chats
/// come back from the grants service's `holds` answer, which arrives after
/// the shell first asked: the shell hears they changed and the stopped row
/// is there again (seen in the VM: refused, but no row until this).
#[test]
fn the_services_holds_after_a_restart_bring_the_stopped_rows_back() {
    use ede_grants::{holds::{Hold, Scope}, wire::{Reply, Request}, Root};
    let h = harness();
    let mut tray = shell(&h);
    tray.subscribe().unwrap();
    assert!(tray.screen_rows().unwrap().stopped.is_empty());
    let reply = Reply { ok: true, error: None, holds: Some(vec![Hold { scope: Scope::Root(Root::new("e340a001-restarted").unwrap()), permission: ede_grants::Permission::ComputerUse, at: 1 }]), entries: None };
    h.with(move |ede| ede.grants_answered(Request::Holds {}, Ok(reply)));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < deadline, "the shell never heard");
        if tray.next_event().is_ok_and(|e| e.kind == ede_protocol::events::SCREEN_RUNS) {
            break;
        }
    }
    assert_eq!(tray.screen_rows().unwrap().stopped, [s("e340a001-restarted")]);
}

/// #EDE-340 (the VM rows: Allow again came only with the next unrelated
/// change after a restart; the reader on 4dbe230a1a): a place the shell
/// told before the chat was stopped (the grants service's holds after a
/// restart) is drawn as soon as the holds come, without the shell telling
/// it again, and stands anew from then, however long it was kept: a glide
/// in and a click right after count nothing.
#[test]
fn a_place_told_before_the_holds_is_drawn_and_stands_anew_when_they_come() {
    let h = harness();
    let (mut cu, mut tray) = (app(&h), shell(&h));
    assert_eq!(read(&mut cu, "child", "chat"), HoldReason::Allowed);
    // The popup open, the chat not stopped yet (the holds still to come).
    let mut desk = Session::connect(h.connect());
    let pid = std::process::id();
    h.with(move |ede| ede.shell_stand_in = Some(pid));
    let taskbar = desk.layer("exponential-shell:taskbar", Anchor::Bottom | Anchor::Left | Anchor::Right, (1280, 48), 48);
    desk.draw_layer(&taskbar, RED);
    let _popup = desk.named_layer_popup(&taskbar, (40, -600), (480, 600), false, GREEN, Some(SPACE_TRAY_NAMESPACE));
    h.with(|ede| ede.shell_stand_in = None);
    wait("the popup shows", || h.capture(0).at(280, 452) == GREEN);
    let (bx, by) = (40.0 + 300.0 + 70.0, 152.0 + 100.0 + 16.0);
    // The person's pointer moves once, far away (the popup is seen), then
    // nothing moves while the place is kept, undrawn, well past a second.
    real_move(&h, 900.0, 400.0);
    tray.place_allow_again(vec![AllowAgainPlace { session: s("chat"), x: 300, y: 100, width: 140, height: 32 }]).unwrap();
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(h.capture(0).at(bx as i32 - 60, by as i32), GREEN, "not stopped: no button");
    // The grants service's holds come after the place (as after a
    // restart): drawn, the place not told again.
    {
        use ede_grants::{holds::{Hold, Scope}, wire::{Reply, Request}, Root};
        let holds = [ede_grants::Permission::ComputerUse, ede_grants::Permission::ScreenMemoryRead, ede_grants::Permission::VoiceScreenRead].map(|permission| Hold { scope: Scope::Root(Root::new("chat").unwrap()), permission, at: 1 }).to_vec();
        let reply = Reply { ok: true, error: None, holds: Some(holds), entries: None };
        h.with(move |ede| ede.grants_answered(Request::Holds {}, Ok(reply)));
    }
    wait("the button is drawn", || h.capture(0).at(bx as i32 - 60, by as i32) != GREEN);
    real_move(&h, bx, by + 100.0);
    real_move(&h, bx, by);
    real_click(&h);
    assert_eq!(held(&h, "chat"), [true; 3], "a kept place does not age before it is drawn: it stands anew from its first frame");
    steady();
    real_move(&h, bx, by + 100.0);
    real_move(&h, bx, by);
    real_click(&h);
    assert_eq!(held(&h, "chat"), [false; 3], "then the person's own motion in and click");
}

/// #EDE-340 (the reader on 4dbe230a1a): a drawn, steady button that the
/// lock hid stands anew from the frame that draws it again after the
/// unlock: the person's move in and click right then count nothing.
#[test]
fn after_the_lock_allow_again_stands_anew() {
    let h = harness();
    let (mut cu, mut tray) = (app(&h), shell(&h));
    assert_eq!(read(&mut cu, "child", "chat"), HoldReason::Allowed);
    tray.take_back_screen(s("chat")).unwrap();
    let mut desk = Session::connect(h.connect());
    let pid = std::process::id();
    h.with(move |ede| ede.shell_stand_in = Some(pid));
    let taskbar = desk.layer("exponential-shell:taskbar", Anchor::Bottom | Anchor::Left | Anchor::Right, (1280, 48), 48);
    desk.draw_layer(&taskbar, RED);
    let _popup = desk.named_layer_popup(&taskbar, (40, -600), (480, 600), false, GREEN, Some(SPACE_TRAY_NAMESPACE));
    h.with(|ede| ede.shell_stand_in = None);
    wait("the popup shows", || h.capture(0).at(280, 452) == GREEN);
    tray.place_allow_again(vec![AllowAgainPlace { session: s("chat"), x: 300, y: 100, width: 140, height: 32 }]).unwrap();
    let (bx, by) = (40.0 + 300.0 + 70.0, 152.0 + 100.0 + 16.0);
    wait("the button is drawn", || h.capture(0).at(bx as i32 - 60, by as i32) != GREEN);
    steady();
    // Locked well past the half second, no motion meanwhile.
    let mut locker = Session::connect(h.connect());
    let lock = locker.lock();
    wait("locked", || h.with(|ede| ede.is_locked()));
    std::thread::sleep(Duration::from_millis(700));
    lock.unlock_and_destroy();
    locker.roundtrip();
    wait("unlocked", || !h.with(|ede| ede.is_locked()));
    wait("the button is drawn again", || h.capture(0).at(bx as i32 - 60, by as i32) != GREEN);
    real_move(&h, bx, by + 100.0);
    real_move(&h, bx, by);
    real_click(&h);
    assert_eq!(held(&h, "chat"), [true; 3], "drawn again 0 ms ago: nothing counts");
    steady();
    real_move(&h, bx, by + 100.0);
    real_move(&h, bx, by);
    real_click(&h);
    assert_eq!(held(&h, "chat"), [false; 3], "half a second after it is drawn again");
}
