//! #AOS-28: a GTK window hears which of its edges are free before every
//! configure, so that it takes its tiled look back.

mod common;

use common::Session;
use ede_compositor::{backend::headless::Harness, layout::Tile, Config};

const BLUE: u32 = 0xff00_00ff;

#[test]
fn the_free_edges_come_before_every_configure() {
    let h = Harness::start(Config::default(), &[(1280, 800)]);
    let mut app = Session::connect(h.connect());
    let t = app.toplevel("Calculator");
    app.draw(&t, 600, 400, BLUE);
    let gtk = app.gtk_surface(&t);
    // What GTK says there besides changes nothing and ends nobody.
    gtk.set_modal();
    gtk.present(0);
    gtk.set_dbus_properties(None, None, None, None, None, None);
    app.roundtrip();

    let mut heard = |change: fn(&mut ede_compositor::Ede, &smithay::desktop::Window)| {
        app.state.gtk_edges.clear();
        let before = app.state.toplevels[0].configures as u32;
        h.with(move |ede| {
            let w = ede.desk.space.elements().next().cloned().unwrap();
            change(ede, &w);
        });
        app.roundtrip();
        let after = app.state.toplevels[0].configures as u32;
        assert!(after > before, "it was configured");
        let edges = app.state.gtk_edges.clone();
        assert_eq!(edges.iter().map(|(_, at)| *at).collect::<Vec<_>>(), (before..after).collect::<Vec<_>>(), "once before each");
        edges.last().unwrap().0.clone()
    };
    assert_eq!(heard(|ede, w| assert!(ede.tile(w, Tile::Left))), [2], "right");
    assert_eq!(heard(|ede, w| ede.untile(w, None)), [1, 2, 3, 4], "all of them again");
    assert!(heard(|ede, w| ede.toggle_maximized(w)).is_empty());
    assert_eq!(heard(|ede, w| ede.toggle_maximized(w)), [1, 2, 3, 4]);

    // One that is gone is asked nothing.
    drop(app);
    h.with(|_| ());
}

/// Resized at its free edge a tile floats, and the app is told so.
#[test]
fn a_tile_resized_by_its_app_is_told_it_is_none() {
    use smithay::backend::input::ButtonState;
    use wayland_protocols::xdg::shell::client::xdg_toplevel::{ResizeEdge, State};
    let h = Harness::start(Config::default(), &[(1280, 800)]);
    let mut app = Session::connect(h.connect());
    let _pointer = app.pointer();
    let seat = app.state.seat.clone().unwrap();
    let t = app.toplevel("Calculator");
    app.draw(&t, 400, 300, BLUE);
    h.with(|ede| {
        let w = ede.desk.space.elements().next().cloned().unwrap();
        assert!(ede.tile(&w, Tile::Left));
    });
    app.roundtrip();
    app.draw_configured(&t, 0, 0, BLUE);
    assert!(app.state.toplevels[0].states.contains(&State::TiledLeft));
    h.with(|ede| {
        ede.pointer_motion_to((638.0, 400.0).into(), 0);
        ede.pointer_button(0x110, ButtonState::Pressed, 1);
    });
    app.roundtrip();
    t.toplevel.resize(&seat, app.state.press_serial.unwrap(), ResizeEdge::Right);
    app.roundtrip();
    h.with(|ede| ede.pointer_motion_to((700.0, 400.0).into(), 2));
    app.roundtrip();
    let states = &app.state.toplevels[0].states;
    assert!(states.contains(&State::Resizing) && !states.iter().any(|s| matches!(s, State::TiledLeft | State::TiledTop | State::TiledBottom)), "{states:?}");
    h.with(|ede| ede.pointer_button(0x110, ButtonState::Released, 3));
}
