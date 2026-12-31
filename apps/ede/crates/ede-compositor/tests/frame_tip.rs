//! #EDE-297 against #EDE-213: a frame button's tooltip is the frames'
//! chrome, and nothing of it is ever drawn above a sealed surface. While a
//! sealed prompt (here polkit's, a typed one that needs no pointer move) is
//! up no tooltip shows, a shown one goes and does not come back on its own
//! once the prompt closes; a fullscreen window hides it like the frame.

mod common;

use std::time::{Duration, Instant};

use common::Session;
use ede_compositor::{backend::headless::Harness, frames, Config};
use wayland_protocols::xdg::shell::client::xdg_toplevel::State as XdgState;
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::Layer,
    zwlr_layer_surface_v1::{Anchor, KeyboardInteractivity},
};

const RED: u32 = 0xffff_0000;
const BLUE: u32 = 0xff00_00ff;
const GREEN: u32 = 0xff00_ff00;
const OUTPUT: (i32, i32) = (1280, 800);

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let mut config = Config::default();
    config.windows.panel_margin = 0;
    Harness::start(config, &[OUTPUT])
}

fn wait_for(client: &mut Session, what: &str, mut ok: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ok(client) {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(10));
        client.roundtrip();
    }
}

/// A decorated red window, the pointer resting on its close button until
/// the tooltip shows. Where the tooltip's middle is.
fn tooltip_shown(h: &Harness, app: &mut Session) -> (i32, i32) {
    use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::Mode;
    let t = app.toplevel("Terminal");
    app.decorate(&t, None);
    app.draw(&t, 400, 300, RED);
    wait_for(app, "a server-side frame", |c| c.state.decoration_modes.get(&t.index) == Some(&(Mode::ServerSide as u32)));
    let geo = h.with(|ede| {
        let w = ede.desk.space.elements().next().cloned().unwrap();
        ede.desk.space.element_geometry(&w).unwrap()
    });
    // The close button's middle (the bar's last 28 px, 4 px from its end).
    let x = geo.loc.x + geo.size.w - 4 - 14;
    let y = geo.loc.y - frames::HEIGHT / 2;
    h.with(move |ede| ede.pointer_motion_to((x as f64, y as f64).into(), 0));
    // Below the bar, over the window's top: 4 px down, 26 px high.
    let tip = (x, geo.loc.y + 4 + 13);
    wait_for(app, "the tooltip never showed", |_| h.capture(0).at(tip.0, tip.1) != RED);
    tip
}

/// What `arcos-sealed polkit` maps: an Exclusive overlay over the
/// whole output. The test's process plays `arcos-sealed` while the
/// surface maps.
fn sealed_prompt(h: &Harness, s: &mut Session) -> common::Layer {
    let pid = std::process::id();
    h.with(move |ede| ede.sealed_stand_in = Some(pid));
    let surface = s.state.compositor.as_ref().unwrap().create_surface(&s.qh, ());
    let index = s.state.layers.len();
    s.state.layers.push(Default::default());
    let layer = s.state.layer_shell.as_ref().expect("layer shell advertised").get_layer_surface(&surface, None, Layer::Overlay, "polkit".into(), &s.qh, index);
    layer.set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
    layer.set_size(0, 0);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    surface.commit();
    s.roundtrip();
    h.with(|ede| ede.sealed_stand_in = None);
    common::Layer { index, surface, layer }
}

#[test]
fn a_frame_tooltip_never_shows_over_a_typed_prompt_nor_comes_back_after_it() {
    let h = harness();
    let mut app = Session::connect(h.connect());
    let tip = tooltip_shown(&h, &mut app);

    let mut sealed = Session::connect(h.connect());
    sealed.keyboard();
    let l = sealed_prompt(&h, &mut sealed);
    sealed.draw_layer(&l, BLUE);
    wait_for(&mut sealed, "the prompt never covered the tooltip", |_| h.capture(0).at(tip.0, tip.1) == BLUE);
    assert!(h.with(|ede| ede.frame_tip.key().is_none()), "the tooltip outlived the prompt's first frame");
    // The pointer stays on the button the whole time: still nothing.
    std::thread::sleep(frames::TIP_DELAY * 2);
    assert_eq!(h.capture(0).at(tip.0, tip.1), BLUE, "a tooltip drawn over the sealed prompt");
    let (x, y) = (tip.0, tip.1 - 17 - frames::HEIGHT / 2);
    h.with(move |ede| ede.pointer_motion_to((x as f64, (y + 1) as f64).into(), 0));
    std::thread::sleep(frames::TIP_DELAY * 2);
    assert_eq!(h.capture(0).at(tip.0, tip.1), BLUE, "a move under the prompt started a tooltip");

    l.layer.destroy();
    l.surface.destroy();
    sealed.roundtrip();
    wait_for(&mut app, "the prompt never went", |_| h.capture(0).at(tip.0, tip.1) == RED);
    std::thread::sleep(frames::TIP_DELAY * 2);
    assert_eq!(h.capture(0).at(tip.0, tip.1), RED, "the tooltip came back without a move");
}

#[test]
fn a_frame_tooltip_never_shows_over_a_fullscreen_window() {
    let h = harness();
    let mut app = Session::connect(h.connect());
    let tip = tooltip_shown(&h, &mut app);

    // Another app goes fullscreen; the pointer does not move.
    let mut other = Session::connect(h.connect());
    let t = other.toplevel("Game");
    other.draw(&t, 400, 300, GREEN);
    t.toplevel.set_fullscreen(None);
    other.roundtrip();
    let index = t.index;
    wait_for(&mut other, "never fullscreen", |c| c.state.toplevels[index].states.contains(&XdgState::Fullscreen));
    other.draw_configured(&t, 0, 0, GREEN);
    // Another app's window opens behind (#EDE-82): bring it in front, the
    // pointer still on the button of the window now under it.
    h.with(|ede| {
        let w = ede.desk.space.elements().find(|w| ede.desk.space.element_geometry(w).is_some_and(|g| g.size.w == OUTPUT.0)).cloned().expect("the fullscreen window");
        ede.desk.space.raise_element(&w, true);
    });
    wait_for(&mut other, "the fullscreen window never drew", |_| {
        let frame = h.capture(0);
        (frame.at(0, 0), frame.at(OUTPUT.0 / 2, OUTPUT.1 / 2), frame.at(OUTPUT.0 - 1, OUTPUT.1 - 1)) == (GREEN, GREEN, GREEN)
    });
    std::thread::sleep(frames::TIP_DELAY);
    assert_eq!(h.capture(0).at(tip.0, tip.1), GREEN, "the tooltip of a window under it is drawn over a fullscreen window");

    // And a sealed prompt over the fullscreen window: still none.
    let mut sealed = Session::connect(h.connect());
    sealed.keyboard();
    let l = sealed_prompt(&h, &mut sealed);
    sealed.draw_layer(&l, BLUE);
    wait_for(&mut sealed, "the prompt never drew over the fullscreen window", |_| h.capture(0).at(tip.0, tip.1) == BLUE);
    std::thread::sleep(frames::TIP_DELAY);
    assert_eq!(h.capture(0).at(tip.0, tip.1), BLUE, "a tooltip over the sealed prompt over a fullscreen window");
}

/// #AOS-8: the button under the pointer is highlighted at once, without the
/// tooltip's wait, and goes back when the pointer leaves it.
#[test]
fn a_frame_button_is_highlighted_while_the_pointer_is_on_it() {
    use ede_compositor::text::colour;
    let h = harness();
    let mut app = Session::connect(h.connect());
    let (x, y) = tooltip_shown(&h, &mut app);
    // The close button's pill, clear of its cross.
    let (px, py) = (x - 8, y - 17 - frames::HEIGHT / 2 - 7);
    let rgb = |c: colour::Rgba| u32::from_be_bytes([0xff, c[0], c[1], c[2]]);
    assert_eq!(h.capture(0).at(px, py), rgb(colour::DESTRUCTIVE_ON_CARD), "no highlight under the pointer");
    h.with(move |ede| ede.pointer_motion_to((x as f64 - 28.0, (py + 7) as f64).into(), 0));
    wait_for(&mut app, "the neighbour never lit up", |_| h.capture(0).at(px - 28, py) == rgb(colour::SECONDARY));
    assert_eq!(h.capture(0).at(px, py), rgb(colour::CARD), "close stayed lit");
    h.with(move |ede| ede.pointer_motion_to((x as f64 - 200.0, (py + 7) as f64).into(), 0));
    wait_for(&mut app, "the highlight stayed", |_| h.capture(0).at(px - 28, py) == rgb(colour::CARD));
}

/// #AOS-8: a frame button acts when the mouse button comes up on it, as
/// everywhere; sliding off it before that calls it off.
#[test]
fn a_frame_button_acts_on_release_and_only_on_it() {
    use smithay::backend::input::ButtonState;
    const LEFT: u32 = 0x110;
    let h = harness();
    let mut app = Session::connect(h.connect());
    tooltip_shown(&h, &mut app);
    let press = |state: ButtonState| h.with(move |ede| ede.pointer_button(LEFT, state, 0));
    let at = h.with(|ede| ede.desk.seat.get_pointer().unwrap().current_location());
    let to = |x: f64| h.with(move |ede| ede.pointer_motion_to((x, at.y).into(), 0));

    press(ButtonState::Pressed);
    app.roundtrip();
    assert!(!app.state.toplevels[0].closed, "still held down");
    to(at.x - 200.0);
    press(ButtonState::Released);
    app.roundtrip();
    assert!(!app.state.toplevels[0].closed, "let go beside it");

    to(at.x);
    press(ButtonState::Pressed);
    press(ButtonState::Released);
    wait_for(&mut app, "closed", |c| c.state.toplevels[0].closed);
}
