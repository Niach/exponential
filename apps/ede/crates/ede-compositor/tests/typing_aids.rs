//! #AOS-15 headless: what Settings › Accessibility does to the person's
//! keys and pointer, as the app in front sees it.

mod common;

use std::time::{Duration, Instant};

use common::{prompt::RED, Session};
use ede_compositor::{backend::headless::Harness, config::Accessibility, Config};
use ede_protocol::InputEvent;
use smithay::backend::input::KeyState;
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity};

const KEY_A: u32 = 30;
const KEY_LEFTCTRL: u32 = 29;
const KEY_KP5: u32 = 76;
const KEY_KP6: u32 = 77;
const KEY_C: u32 = 46;
const KEY_KP0: u32 = 82;
const KEY_KPDOT: u32 = 83;
const KEY_KPSLASH: u32 = 98;
const KEY_KPMINUS: u32 = 74;

fn with(accessibility: Accessibility) -> (Harness, Session) {
    let h = Harness::start(Config { accessibility, ..Config::default() }, &[(1280, 800)]);
    let mut app = Session::connect(h.connect());
    app.keyboard();
    let t = app.toplevel("notes");
    app.draw(&t, 300, 200, 0xff00_00ff);
    wait_for(&mut app, |c| c.state.keyboard_focus.is_some());
    (h, app)
}

fn wait_for(client: &mut Session, mut ok: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ok(client) {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(5));
        client.roundtrip();
    }
}

fn key(h: &Harness, code: u32, pressed: bool) {
    h.with(move |ede| ede.keyboard_key((code + 8).into(), if pressed { KeyState::Pressed } else { KeyState::Released }, 0));
}

fn tap(h: &Harness, code: u32) {
    key(h, code, true);
    key(h, code, false);
}

fn ctrl(h: &Harness) -> bool {
    h.with(|ede| ede.desk.seat.get_keyboard().unwrap().modifier_state().ctrl)
}

fn pointer(h: &Harness) -> (f64, f64) {
    h.with(|ede| {
        let p = ede.desk.seat.get_pointer().unwrap().current_location();
        (p.x, p.y)
    })
}

#[test]
fn a_tapped_ctrl_holds_for_the_next_key() {
    let (h, mut app) = with(Accessibility { sticky_keys: true, ..Default::default() });
    tap(&h, KEY_LEFTCTRL);
    assert!(ctrl(&h));
    tap(&h, KEY_A);
    assert!(!ctrl(&h));
    wait_for(&mut app, |c| c.state.keys == [KEY_LEFTCTRL, KEY_A]);

    tap(&h, KEY_LEFTCTRL);
    h.with(|ede| ede.person_pointer_button(0x110, smithay::backend::input::ButtonState::Pressed, 0));
    assert!(ctrl(&h), "a click with Ctrl");
    h.with(|ede| ede.person_pointer_button(0x110, smithay::backend::input::ButtonState::Released, 0));
    assert!(!ctrl(&h));
}

#[test]
fn a_slow_key_comes_after_its_delay_and_a_brush_never() {
    let (h, mut app) = with(Accessibility { slow_keys: true, slow_delay: 100, ..Default::default() });
    tap(&h, KEY_LEFTCTRL);
    key(&h, KEY_A, true);
    app.roundtrip();
    assert!(app.state.keys.is_empty());
    wait_for(&mut app, |c| c.state.keys == [KEY_A]);
    key(&h, KEY_A, false);
}

#[test]
fn the_number_pad_moves_the_pointer_while_num_lock_is_off() {
    let (h, mut app) = with(Accessibility { mouse_keys: true, ..Default::default() });
    h.with(|ede| ede.person_pointer_motion_to((200.0, 200.0).into(), 0));
    key(&h, KEY_KP6, true);
    let deadline = Instant::now() + Duration::from_secs(5);
    while pointer(&h).0 < 220.0 {
        assert!(Instant::now() < deadline, "it moves");
        std::thread::sleep(Duration::from_millis(5));
    }
    key(&h, KEY_KP6, false);
    std::thread::sleep(Duration::from_millis(40));
    let there = pointer(&h);
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(pointer(&h), there, "and stops");
    assert_eq!(there.1, 200.0);

    tap(&h, KEY_A);
    wait_for(&mut app, |c| c.state.keys == [KEY_A]);

    let pressed = |h: &Harness| h.with(|ede| ede.desk.seat.get_pointer().unwrap().is_grabbed());
    key(&h, KEY_KP5, true);
    assert!(pressed(&h));
    key(&h, KEY_KP5, false);
    assert!(!pressed(&h));
}

fn button_down(h: &Harness) -> bool {
    h.with(|ede| ede.desk.seat.get_pointer().unwrap().is_grabbed())
}

/// Holding `6` moves nothing and `5` clicks nothing; both come up after.
fn the_pad_rests(h: &Harness, over: &str) {
    let there = pointer(h);
    key(h, KEY_KP6, true);
    key(h, KEY_KP5, true);
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(pointer(h), there, "{over}: it moved");
    assert!(!button_down(h), "{over}: it clicked");
    key(h, KEY_KP6, false);
    key(h, KEY_KP5, false);
}

#[test]
fn the_number_pad_rests_under_the_lock_and_a_typed_prompt() {
    let (h, _app) = with(Accessibility { mouse_keys: true, sticky_keys: true, ..Default::default() });
    h.with(|ede| ede.person_pointer_motion_to((200.0, 200.0).into(), 0));

    // All of it is on as the lock begins.
    tap(&h, KEY_LEFTCTRL);
    key(&h, KEY_KP0, true);
    key(&h, KEY_KP0, false);
    key(&h, KEY_KP6, true);
    assert!(ctrl(&h) && button_down(&h));
    let token = h.with(|ede| ede.begin_sealed_lock_as(std::process::id()));
    std::thread::sleep(Duration::from_millis(20));
    let there = pointer(&h);
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(pointer(&h), there, "it moves on under the lock");
    assert!(!ctrl(&h) && !button_down(&h));
    key(&h, KEY_KP6, false);
    the_pad_rests(&h, "the lock");
    tap(&h, KEY_LEFTCTRL);
    assert!(ctrl(&h), "sticky keys work there");
    h.with(move |ede| ede.sealed_unlock(&token, None, None)).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    assert!(!ctrl(&h), "and end with it");

    let mut sealed = Session::connect(h.connect());
    sealed.keyboard();
    let pid = std::process::id();
    h.with(move |ede| ede.sealed_stand_in = Some(pid));
    let layer = sealed.keyboard_layer("polkit", Layer::Overlay, (200, 100), KeyboardInteractivity::Exclusive);
    h.with(|ede| ede.sealed_stand_in = None);
    sealed.draw_layer(&layer, RED);
    wait_for(&mut sealed, |c| c.state.keyboard_focus.as_ref() == Some(&layer.surface));
    the_pad_rests(&h, "a typed prompt");
    sealed.roundtrip();
    assert!(sealed.state.keys.contains(&KEY_KP5), "the key it is: {:?}", sealed.state.keys);

    layer.layer.destroy();
    layer.surface.destroy();
    sealed.roundtrip();
    key(&h, KEY_KP5, true);
    assert!(button_down(&h), "the prompt is gone");
    key(&h, KEY_KP5, false);
}

#[test]
fn a_number_pad_key_let_go_during_a_hold_moves_nothing_after_it() {
    let (h, _app) = with(Accessibility { mouse_keys: true, ..Default::default() });
    h.with(|ede| ede.person_pointer_motion_to((200.0, 200.0).into(), 0));
    key(&h, KEY_KP6, true);
    let mut agent = h.ipc();
    agent.hold_input().unwrap();
    key(&h, KEY_KP6, false);
    let there = pointer(&h);
    agent.release_input().unwrap();
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(pointer(&h), there);

    // Let go of after the hold only.
    key(&h, KEY_KP0, true);
    agent.hold_input().unwrap();
    assert!(!button_down(&h));
    agent.release_input().unwrap();
    std::thread::sleep(Duration::from_millis(40));
    key(&h, KEY_KP0, false);
    key(&h, KEY_KP5, true);
    assert!(button_down(&h), "the number pad clicks again");
    key(&h, KEY_KP5, false);
    assert!(!button_down(&h));
}

#[test]
fn a_sticky_ctrl_ends_with_a_hold_and_the_next_ctrl_counts() {
    let (h, mut app) = with(Accessibility { sticky_keys: true, ..Default::default() });
    tap(&h, KEY_LEFTCTRL);
    let mut agent = h.ipc();
    agent.hold_input().unwrap();
    assert!(!ctrl(&h));
    agent.input(InputEvent::Key { key: KEY_A, pressed: true }).unwrap();
    agent.input(InputEvent::Key { key: KEY_A, pressed: false }).unwrap();
    agent.release_input().unwrap();
    key(&h, KEY_LEFTCTRL, true);
    assert!(ctrl(&h));
    tap(&h, KEY_C);
    assert!(ctrl(&h), "it is held");
    key(&h, KEY_LEFTCTRL, false);
    assert!(!ctrl(&h));
    wait_for(&mut app, |c| c.state.keys == [KEY_LEFTCTRL, KEY_A, KEY_LEFTCTRL, KEY_C]);
}

#[test]
fn the_button_the_number_pad_holds_is_the_one_that_comes_up() {
    let on = Accessibility { mouse_keys: true, ..Default::default() };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("compositor.toml");
    std::fs::write(&file, "").unwrap();
    let (h, _app) = with(on);
    h.with(|ede| ede.person_pointer_motion_to((200.0, 200.0).into(), 0));
    tap(&h, KEY_KPDOT);
    assert!(!button_down(&h));

    tap(&h, KEY_KP0);
    tap(&h, KEY_KPMINUS);
    tap(&h, KEY_KP5);
    assert!(button_down(&h), "a click under it is none");
    tap(&h, KEY_KPDOT);
    assert!(!button_down(&h), "the left one, whatever the next click is of");
    tap(&h, KEY_KPSLASH);

    // `0` takes over the click that is down.
    key(&h, KEY_KP5, true);
    tap(&h, KEY_KP0);
    key(&h, KEY_KP5, false);
    assert!(button_down(&h));

    // Mouse keys off.
    h.with(move |ede| {
        ede.config_path = Some(file);
        ede.reload_config()
    })
    .unwrap();
    assert!(!button_down(&h));
}

#[test]
fn a_key_that_was_down_before_the_aids_comes_up() {
    let (h, _app) = with(Accessibility::default());
    key(&h, KEY_LEFTCTRL, true);
    h.with(|ede| ede.config.accessibility.sticky_keys = true);
    key(&h, KEY_LEFTCTRL, false);
    assert!(!ctrl(&h));
}
