//! #AOS-18: a new window bigger than the work area opens inside it, title
//! bar included, down to its own minimum size. One that means to cover the
//! screen (a borderless game) and one that opens maximized are left alone.

mod common;

use common::Session;
use ede_compositor::{backend::headless::Harness, frames, Config};
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::Mode;

const RED: u32 = 0xffff_0000;
const OUTPUT: (i32, i32) = (1280, 800);
const MARGIN: i32 = 10;

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let mut config = Config::default();
    config.windows.panel_margin = MARGIN;
    Harness::start(config, &[OUTPUT])
}

/// x, y, width and height of the only window with its frame.
fn framed(h: &Harness) -> (i32, i32, i32, i32) {
    h.with(|ede| {
        let w = ede.desk.space.elements().next().cloned().unwrap();
        let g = ede.framed_geometry(&w).unwrap();
        (g.loc.x, g.loc.y, g.size.w, g.size.h)
    })
}

#[test]
fn a_window_bigger_than_the_work_area_opens_inside_it_with_its_title_bar() {
    let h = harness();
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Home");
    app.decorate(&t, Some(Mode::ServerSide));
    app.draw(&t, 1400, 900, RED);
    app.roundtrip();
    let room = (OUTPUT.0 - 2 * MARGIN, OUTPUT.1 - 2 * MARGIN);
    assert_eq!(app.state.toplevels[t.index].size, (room.0, room.1 - frames::HEIGHT), "asked to fit");
    app.draw_configured(&t, 0, 0, RED);
    assert_eq!(framed(&h), (MARGIN, MARGIN, room.0, room.1));
}

#[test]
fn only_the_side_that_is_too_long_shrinks_and_a_minimum_size_wins() {
    let h = harness();
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Wide");
    t.toplevel.set_min_size(1300, 200);
    app.draw(&t, 1500, 300, RED);
    app.roundtrip();
    assert_eq!(app.state.toplevels[t.index].size, (1300, 300));
}

#[test]
fn a_window_that_fits_and_one_that_covers_the_screen_keep_their_size() {
    for size in [(900, 600), OUTPUT] {
        let h = harness();
        let mut app = Session::connect(h.connect());
        let t = app.toplevel("Game");
        app.draw(&t, size.0, size.1, RED);
        app.roundtrip();
        assert_eq!(app.state.toplevels[t.index].size, (0, 0), "{size:?} was asked to change");
    }
}

/// A screen that loses room (150 %, then turned on its side) keeps every
/// window's title bar and its buttons on it.
#[test]
fn a_window_shrinks_with_its_screen() {
    let h = harness();
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Assistant");
    app.decorate(&t, Some(Mode::ServerSide));
    app.draw(&t, 960, 620, RED);
    for (scale, transform) in [(Some(1.5), None), (None, Some(smithay::utils::Transform::_90))] {
        h.with(move |ede| {
            let name = ede.desk.space.outputs().next().unwrap().name();
            ede.set_output(&name, &ede_compositor::outputs::OutputChange { scale, transform, ..Default::default() }).unwrap();
        });
        app.roundtrip();
        app.draw_configured(&t, 960, 620, RED);
        let area = h.with(|ede| {
            let o = ede.desk.space.outputs().next().cloned().unwrap();
            ede.work_area(&o).unwrap()
        });
        let (x, y, w, hh) = framed(&h);
        assert!(x >= area.loc.x && y >= area.loc.y && x + w <= area.loc.x + area.size.w && y + hh <= area.loc.y + area.size.h, "{x},{y} {w}x{hh} leaves {area:?}");
    }
}
