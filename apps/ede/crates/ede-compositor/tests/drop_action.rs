//! #AOS-28: what a drag between windows does: the window under it has its
//! preference, Ctrl copies, Shift moves.

mod common;

use common::Session;
use ede_compositor::{backend::headless::Harness, Config};
use smithay::backend::input::{ButtonState, KeyState};
use wayland_client::protocol::wl_data_device_manager::DndAction;

const KEY_LEFTCTRL: u32 = 29;
const KEY_LEFTSHIFT: u32 = 42;
const BTN_LEFT: u32 = 0x110;

fn wait_for(client: &mut Session, mut ok: impl FnMut(&mut Session) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !ok(client) {
        assert!(std::time::Instant::now() < deadline, "timed out");
        client.roundtrip();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn ctrl_copies_and_shift_moves() {
    let h = Harness::start(Config::default(), &[(1280, 800)]);
    let mut app = Session::connect(h.connect());
    app.keyboard();
    app.pointer();
    let device = app.data_device();
    let window = app.toplevel("app");
    app.draw(&window, 400, 300, 0xff00_00ff);
    wait_for(&mut app, |c| c.state.keyboard_focus.is_some());
    let at = h.with(|ede| {
        let geo = ede.desk.space.elements().next().and_then(|w| ede.desk.space.element_geometry(w)).unwrap();
        (f64::from(geo.loc.x + 100), f64::from(geo.loc.y + 100))
    });
    h.with(move |ede| {
        ede.person_pointer_motion_to(at.into(), 0);
        ede.person_pointer_button(BTN_LEFT, ButtonState::Pressed, 0);
    });
    wait_for(&mut app, |c| c.state.press_serial.is_some());
    let source = app.state.data_device_manager.as_ref().unwrap().create_data_source(&app.qh, ());
    source.offer("text/uri-list".into());
    source.set_actions(DndAction::Copy | DndAction::Move);
    device.start_drag(Some(&source), &window.surface, None, app.state.press_serial.unwrap());
    app.roundtrip();
    h.with(move |ede| ede.person_pointer_motion_to((at.0 + 5.0, at.1).into(), 0));
    wait_for(&mut app, |c| c.state.drag_enters == 1);
    let offer = app.state.offers.last().unwrap().0.clone();
    offer.accept(0, Some("text/uri-list".into()));

    let key = |code: u32, state: KeyState| h.with(move |ede| ede.keyboard_key((code + 8).into(), state, 0));
    let both = DndAction::Copy | DndAction::Move;
    let says = |app: &mut Session, preferred: DndAction, want: DndAction, when: &str| {
        offer.set_actions(both, preferred);
        app.roundtrip();
        app.roundtrip();
        assert_eq!(app.state.drop_action, Some(want), "{when}");
    };
    says(&mut app, DndAction::Move, DndAction::Move, "the window's own");
    says(&mut app, DndAction::Copy, DndAction::Copy, "the window's own");
    key(KEY_LEFTSHIFT, KeyState::Pressed);
    wait_for(&mut app, |c| c.state.source_actions == Some(DndAction::Move));
    says(&mut app, DndAction::Copy, DndAction::Move, "Shift");
    key(KEY_LEFTSHIFT, KeyState::Released);
    key(KEY_LEFTCTRL, KeyState::Pressed);
    wait_for(&mut app, |c| c.state.source_actions == Some(DndAction::Copy));
    says(&mut app, DndAction::Move, DndAction::Copy, "Ctrl");
    key(KEY_LEFTCTRL, KeyState::Released);
    wait_for(&mut app, |c| c.state.source_actions == Some(both));
    says(&mut app, DndAction::Move, DndAction::Move, "let go again");
}
