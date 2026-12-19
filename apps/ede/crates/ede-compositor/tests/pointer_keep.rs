//! #EDE-366 headless, two outputs side by side: a game keeps the pointer.
//! Its lock keeps the cursor still and hands it relative motion, its
//! confinement keeps it in a region, both only while its window has the
//! keyboard; a fullscreen window keeps the pointer on its output whatever it
//! asks. Alt+Tab, Super and Ctrl+Alt+Delete let go. #EDE-316: nothing of
//! this holds against a sealed prompt, the lock screen or the chord.

mod common;

use std::time::{Duration, Instant};

use common::Session;
use ede_compositor::{backend::headless::Harness, desk::DeskId, Config};
use smithay::backend::input::{InputTime, KeyState};
use wayland_client::{protocol::{wl_pointer, wl_registry, wl_surface}, Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols::{
    wp::{
        pointer_constraints::zv1::client::{zwp_confined_pointer_v1, zwp_locked_pointer_v1, zwp_pointer_constraints_v1::{self, Lifetime}},
        relative_pointer::zv1::client::{zwp_relative_pointer_manager_v1, zwp_relative_pointer_v1},
    },
    xdg::shell::client::xdg_toplevel::State as XdgState,
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::Layer,
    zwlr_layer_surface_v1::{Anchor, KeyboardInteractivity},
};

const RED: u32 = 0xffff_0000;
const BLUE: u32 = 0xff00_00ff;
const OUTPUT: (i32, i32) = (1280, 800);
// evdev codes; xkb = evdev + 8.
const KEY_TAB: u32 = 15;
const KEY_LEFTCTRL: u32 = 29;
const KEY_LEFTALT: u32 = 56;
const KEY_DELETE: u32 = 111;
const KEY_LEFTMETA: u32 = 125;

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let mut config = Config::default();
    config.windows.panel_margin = 0;
    Harness::start(config, &[OUTPUT, OUTPUT])
}

fn wait_for(client: &mut Session, mut ok: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ok(client) {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(10));
        client.roundtrip();
    }
}

/// Keys down in order, then up in reverse.
fn chord(h: &Harness, codes: &'static [u32]) {
    h.with(move |ede| {
        for c in codes {
            ede.keyboard_key((c + 8).into(), KeyState::Pressed, 0);
        }
        for c in codes.iter().rev() {
            ede.keyboard_key((c + 8).into(), KeyState::Released, 0);
        }
    });
}

/// The person's mouse moves by `(dx, dy)`; where the cursor is then.
fn nudge(h: &Harness, dx: f64, dy: f64) -> (f64, f64) {
    h.with(move |ede| {
        ede.person_pointer_relative((dx, dy).into(), (dx / 2.0, dy / 2.0).into(), InputTime::from_millis(1));
        let p = ede.desk.seat.get_pointer().unwrap().current_location();
        (p.x, p.y)
    })
}

fn pointer_at(h: &Harness) -> (f64, f64) {
    h.with(|ede| {
        let p = ede.desk.seat.get_pointer().unwrap().current_location();
        (p.x, p.y)
    })
}

/// The person's pointer jumps to `(x, y)` (an absolute device).
fn jump(h: &Harness, x: f64, y: f64) -> (f64, f64) {
    h.with(move |ede| {
        ede.person_pointer_motion_to((x, y).into(), 1);
    });
    pointer_at(h)
}

/// The constraint and relative-pointer globals, on a queue of their own.
#[derive(Default)]
struct Game {
    constraints: Option<zwp_pointer_constraints_v1::ZwpPointerConstraintsV1>,
    relative: Option<zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1>,
    /// `locked`/`unlocked`/`confined`/`unconfined`, in order.
    events: Vec<&'static str>,
    /// Every relative motion: (dx, dy, dx_unaccel, dy_unaccel).
    motions: Vec<(f64, f64, f64, f64)>,
}

struct Extra {
    queue: EventQueue<Game>,
    qh: QueueHandle<Game>,
    state: Game,
}

impl Extra {
    fn bind(s: &mut Session) -> Self {
        let queue = s.conn.new_event_queue();
        let qh = queue.handle();
        s.conn.display().get_registry(&qh, ());
        let mut e = Self { queue, qh, state: Game::default() };
        e.roundtrip();
        assert!(e.state.constraints.is_some(), "zwp_pointer_constraints_v1 advertised");
        assert!(e.state.relative.is_some(), "zwp_relative_pointer_manager_v1 advertised");
        e
    }

    fn roundtrip(&mut self) {
        self.queue.roundtrip(&mut self.state).expect("roundtrip");
    }

    fn wait(&mut self, what: &str, ok: impl Fn(&Game) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ok(&self.state) {
            assert!(Instant::now() < deadline, "timed out: {what} ({:?})", self.state.events);
            std::thread::sleep(Duration::from_millis(10));
            self.roundtrip();
        }
    }

    fn lock(&mut self, surface: &wl_surface::WlSurface, pointer: &wl_pointer::WlPointer) -> zwp_locked_pointer_v1::ZwpLockedPointerV1 {
        let l = self.state.constraints.as_ref().unwrap().lock_pointer(surface, pointer, None, Lifetime::Persistent, &self.qh, ());
        self.roundtrip();
        l
    }

    fn confine(&mut self, s: &mut Session, surface: &wl_surface::WlSurface, pointer: &wl_pointer::WlPointer, rect: Option<(i32, i32, i32, i32)>) -> zwp_confined_pointer_v1::ZwpConfinedPointerV1 {
        let region = rect.map(|(x, y, w, h)| {
            let r = s.state.compositor.as_ref().unwrap().create_region(&s.qh, ());
            r.add(x, y, w, h);
            r
        });
        let c = self.state.constraints.as_ref().unwrap().confine_pointer(surface, pointer, region.as_ref(), Lifetime::Persistent, &self.qh, ());
        self.roundtrip();
        c
    }

    fn relative(&mut self, pointer: &wl_pointer::WlPointer) -> zwp_relative_pointer_v1::ZwpRelativePointerV1 {
        let r = self.state.relative.as_ref().unwrap().get_relative_pointer(pointer, &self.qh, ());
        self.roundtrip();
        r
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for Game {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, .. } = event {
            match interface.as_str() {
                "zwp_pointer_constraints_v1" => state.constraints = Some(registry.bind(name, 1, qh, ())),
                "zwp_relative_pointer_manager_v1" => state.relative = Some(registry.bind(name, 1, qh, ())),
                _ => {}
            }
        }
    }
}

impl Dispatch<zwp_locked_pointer_v1::ZwpLockedPointerV1, ()> for Game {
    fn event(state: &mut Self, _: &zwp_locked_pointer_v1::ZwpLockedPointerV1, event: zwp_locked_pointer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        state.events.push(match event {
            zwp_locked_pointer_v1::Event::Locked => "locked",
            zwp_locked_pointer_v1::Event::Unlocked => "unlocked",
            _ => return,
        });
    }
}

impl Dispatch<zwp_confined_pointer_v1::ZwpConfinedPointerV1, ()> for Game {
    fn event(state: &mut Self, _: &zwp_confined_pointer_v1::ZwpConfinedPointerV1, event: zwp_confined_pointer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        state.events.push(match event {
            zwp_confined_pointer_v1::Event::Confined => "confined",
            zwp_confined_pointer_v1::Event::Unconfined => "unconfined",
            _ => return,
        });
    }
}

impl Dispatch<zwp_relative_pointer_v1::ZwpRelativePointerV1, ()> for Game {
    fn event(state: &mut Self, _: &zwp_relative_pointer_v1::ZwpRelativePointerV1, event: zwp_relative_pointer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion { dx, dy, dx_unaccel, dy_unaccel, .. } = event {
            state.motions.push((dx, dy, dx_unaccel, dy_unaccel));
        }
    }
}

wayland_client::delegate_noop!(Game: ignore zwp_pointer_constraints_v1::ZwpPointerConstraintsV1);
wayland_client::delegate_noop!(Game: ignore zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1);

struct Running {
    s: Session,
    t: common::Toplevel,
    pointer: wl_pointer::WlPointer,
    e: Extra,
}

/// A game on output 0: fullscreen or a 400×300 window, with the keyboard
/// and the pointer over it.
fn game(h: &Harness, fullscreen: bool) -> Running {
    let mut s = Session::connect(h.connect());
    s.keyboard();
    let pointer = s.pointer();
    let t = s.toplevel("game");
    s.draw(&t, 400, 300, RED);
    wait_for(&mut s, |c| c.state.keyboard_focus.as_ref() == Some(&t.surface));
    if fullscreen {
        t.toplevel.set_fullscreen(None);
        s.roundtrip();
        let index = t.index;
        wait_for(&mut s, |c| c.state.toplevels[index].states.contains(&XdgState::Fullscreen));
        s.draw_configured(&t, 0, 0, RED);
        wait_for(&mut s, |_| {
            let f = h.capture(0);
            (f.at(0, 0), f.at(1279, 799)) == (RED, RED)
        });
    }
    let (x, y) = game_origin(h);
    jump(h, x + 150.0, y + 150.0);
    wait_for(&mut s, |c| c.state.pointer_at.is_some());
    let e = Extra::bind(&mut s);
    Running { s, t, pointer, e }
}

/// Where the game's surface lies (the focused window's).
fn game_origin(h: &Harness) -> (f64, f64) {
    h.with(|ede| {
        let w = ede.focused_window(DeskId::PERSON).expect("the game has the keyboard");
        let at = ede.desk.space.element_location(&w).unwrap() - w.geometry().loc;
        (at.x as f64, at.y as f64)
    })
}

/// A sealed prompt (`exponential-sealed`'s Exclusive or OnDemand overlay)
/// on output `output`; this process stands in for `exponential-sealed`.
fn sealed_prompt(h: &Harness, s: &mut Session, output: usize, keyboard: KeyboardInteractivity) -> common::Layer {
    let pid = std::process::id();
    h.with(move |ede| ede.sealed_stand_in = Some(pid));
    let surface = s.state.compositor.as_ref().unwrap().create_surface(&s.qh, ());
    let index = s.state.layers.len();
    s.state.layers.push(Default::default());
    let out = s.state.outputs[output].clone();
    let layer = s.state.layer_shell.as_ref().unwrap().get_layer_surface(&surface, Some(&out), Layer::Overlay, "polkit".into(), &s.qh, index);
    layer.set_anchor(Anchor::empty());
    layer.set_size(200, 100);
    layer.set_keyboard_interactivity(keyboard);
    surface.commit();
    s.roundtrip();
    h.with(|ede| ede.sealed_stand_in = None);
    let l = common::Layer { index, surface, layer };
    s.draw_layer(&l, BLUE);
    l
}

#[test]
fn a_fullscreen_window_keeps_the_pointer_on_its_output_until_alt_tab() {
    let h = harness();
    let _g = game(&h, true);
    let (x, _) = nudge(&h, 3000.0, 0.0);
    assert!(x <= 1279.0, "the pointer slipped onto the second output: {x}");
    let (x, _) = jump(&h, 2000.0, 400.0);
    assert!(x <= 1279.0, "an absolute jump left the fullscreen output: {x}");

    chord(&h, &[KEY_LEFTALT, KEY_TAB]);
    let (x, _) = nudge(&h, 3000.0, 0.0);
    assert!(x > 1280.0, "Alt+Tab did not let go of the pointer: {x}");
}

#[test]
fn super_lets_go_and_a_click_into_the_game_holds_again() {
    let h = harness();
    let _g = game(&h, true);
    chord(&h, &[KEY_LEFTMETA]);
    let (x, _) = nudge(&h, 3000.0, 0.0);
    assert!(x > 1280.0, "Super did not let go of the pointer: {x}");

    // Back over the game, a click: it holds again.
    jump(&h, 640.0, 400.0);
    h.with(|ede| {
        ede.person_pointer_button(0x110, smithay::backend::input::ButtonState::Pressed, 1);
        ede.person_pointer_button(0x110, smithay::backend::input::ButtonState::Released, 2);
    });
    let (x, _) = nudge(&h, 3000.0, 0.0);
    assert!(x <= 1279.0, "a click into the game did not hold the pointer again: {x}");
}

#[test]
fn a_window_that_leaves_fullscreen_lets_go() {
    let h = harness();
    let g = game(&h, true);
    g.t.toplevel.unset_fullscreen();
    let mut s = g.s;
    s.roundtrip();
    let index = g.t.index;
    wait_for(&mut s, |c| !c.state.toplevels[index].states.contains(&XdgState::Fullscreen));
    let (x, _) = nudge(&h, 3000.0, 0.0);
    assert!(x > 1280.0, "a window out of fullscreen still holds the pointer: {x}");
}

#[test]
fn a_confinement_clamps_the_pointer_to_its_region() {
    let h = harness();
    let mut g = game(&h, false);
    let (ox, oy) = game_origin(&h);
    let _c = g.e.confine(&mut g.s, &g.t.surface, &g.pointer, Some((100, 100, 100, 100)));
    g.e.wait("confined", |s| s.events == ["confined"]);
    let (x, y) = nudge(&h, 500.0, 500.0);
    assert!((ox + 100.0..ox + 200.0).contains(&x) && (oy + 100.0..oy + 200.0).contains(&y), "out of the region: {x},{y} (origin {ox},{oy})");
    let (x, y) = jump(&h, ox - 50.0, oy + 120.0);
    assert!((x - (ox + 100.0)).abs() < 0.01 && (y - (oy + 120.0)).abs() < 0.01, "an absolute jump left the region: {x},{y}");
    let (x, _) = nudge(&h, 3000.0, 0.0);
    assert!(x < ox + 200.0, "{x}");
}

#[test]
fn a_lock_keeps_the_cursor_still_and_hands_over_relative_motion() {
    let h = harness();
    let mut g = game(&h, false);
    let _r = g.e.relative(&g.pointer);
    let l = g.e.lock(&g.t.surface, &g.pointer);
    g.e.wait("locked", |s| s.events == ["locked"]);
    let before = pointer_at(&h);
    let motions = g.s.state.pointer_motions;
    assert_eq!(nudge(&h, 40.0, -30.0), before, "a lock let the cursor move");
    assert_eq!(jump(&h, 2000.0, 100.0), before, "a lock let an absolute jump move the cursor");
    g.e.wait("relative motion", |s| !s.motions.is_empty());
    assert_eq!(g.e.state.motions[0], (40.0, -30.0, 20.0, -15.0), "relative motion, with the unaccelerated deltas");
    g.s.roundtrip();
    assert_eq!(g.s.state.pointer_motions, motions, "a locked surface heard absolute motion");

    // Unlocked with a hint: the cursor shows where the game drew it.
    l.set_cursor_position_hint(10.0, 20.0);
    g.t.surface.commit();
    l.destroy();
    g.e.roundtrip();
    let (ox, oy) = game_origin(&h);
    let at = pointer_at(&h);
    assert_eq!(at, (ox + 10.0, oy + 20.0), "the cursor position hint was not honoured");
}

/// #EDE-316: an unlock's hint never places the cursor outside the app's own
/// surface (onto another window or a prompt's Allow).
#[test]
fn a_hint_outside_the_surface_is_ignored() {
    let h = harness();
    let mut g = game(&h, false);
    let l = g.e.lock(&g.t.surface, &g.pointer);
    g.e.wait("locked", |s| s.events == ["locked"]);
    let before = pointer_at(&h);
    l.set_cursor_position_hint(1500.0, 300.0);
    g.t.surface.commit();
    l.destroy();
    g.e.roundtrip();
    assert_eq!(pointer_at(&h), before, "a hint outside the surface moved the cursor");
}

/// #EDE-316: a sealed prompt that drops a lock does not move the cursor to
/// the lock's hint.
#[test]
fn a_sealed_prompt_drops_a_lock_without_honouring_its_hint() {
    let h = harness();
    let mut g = game(&h, true);
    let l = g.e.lock(&g.t.surface, &g.pointer);
    g.e.wait("locked", |s| s.events == ["locked"]);
    l.set_cursor_position_hint(10.0, 20.0);
    g.t.surface.commit();
    g.e.roundtrip();
    let before = pointer_at(&h);
    let mut sealed = Session::connect(h.connect());
    let _prompt = sealed_prompt(&h, &mut sealed, 0, KeyboardInteractivity::OnDemand);
    g.e.wait("unlocked by the compositor", |s| s.events == ["locked", "unlocked"]);
    assert_eq!(pointer_at(&h), before, "the dropped lock's hint moved the cursor while a prompt is up");
}

#[test]
fn a_constraint_ends_when_the_game_loses_the_keyboard_and_comes_back_with_it() {
    let h = harness();
    let mut g = game(&h, false);
    let _c = g.e.confine(&mut g.s, &g.t.surface, &g.pointer, None);
    g.e.wait("confined", |s| s.events == ["confined"]);

    // Another app takes the keyboard (the person switched to it).
    let mut other = Session::connect(h.connect());
    let ot = other.toplevel("other");
    other.draw(&ot, 200, 200, BLUE);
    h.with(|ede| {
        let w = ede.desk.space.elements().find(|w| w.toplevel().is_some_and(|t| smithay::wayland::compositor::with_states(t.wl_surface(), |s| s.data_map.get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().title.clone())).as_deref() == Some("other"))).cloned();
        ede.focus(DeskId::PERSON, w);
    });
    nudge(&h, 1.0, 0.0);
    g.e.wait("unconfined", |s| s.events == ["confined", "unconfined"]);

    // The game has the keyboard again, the pointer over it: confined again.
    h.with(|ede| {
        let w = ede.desk.space.elements().find(|w| w.toplevel().is_some_and(|t| smithay::wayland::compositor::with_states(t.wl_surface(), |s| s.data_map.get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().title.clone())).as_deref() == Some("game"))).cloned();
        ede.focus(DeskId::PERSON, w);
    });
    let (ox, oy) = game_origin(&h);
    jump(&h, ox + 150.0, oy + 150.0);
    g.e.wait("confined again", |s| s.events == ["confined", "unconfined", "confined"]);
}

/// #EDE-316: a sealed prompt on the other output, which leaves the game the
/// keyboard (OnDemand): the lock drops and the cursor reaches the prompt.
#[test]
fn a_sealed_prompt_drops_the_lock_and_the_fullscreen_rule() {
    let h = harness();
    let mut g = game(&h, true);
    let l = g.e.lock(&g.t.surface, &g.pointer);
    g.e.wait("locked", |s| s.events == ["locked"]);

    let mut sealed = Session::connect(h.connect());
    let prompt = sealed_prompt(&h, &mut sealed, 1, KeyboardInteractivity::OnDemand);
    g.e.wait("unlocked by the compositor", |s| s.events == ["locked", "unlocked"]);
    assert_eq!(h.with(|ede| ede.focused_window(DeskId::PERSON).is_some()), true, "the game still has the keyboard");
    let (x, y) = jump(&h, 1280.0 + 640.0, 400.0);
    assert_eq!((x, y), (1920.0, 400.0), "the cursor did not reach the prompt's output");
    // Over the game again: no lock comes back while the prompt is up.
    jump(&h, 640.0, 400.0);
    g.e.roundtrip();
    assert_eq!(g.e.state.events, ["locked", "unlocked"], "a lock held against the sealed prompt");
    drop(l);

    prompt.layer.destroy();
    prompt.surface.destroy();
    sealed.roundtrip();
    let (x, _) = nudge(&h, 3000.0, 0.0);
    assert!(x <= 1279.0, "the fullscreen rule did not come back once the prompt closed: {x}");
}

/// #EDE-316: the lock screen drops a confinement and the fullscreen rule.
#[test]
fn the_lock_screen_drops_the_constraint() {
    let h = harness();
    let mut g = game(&h, true);
    let _c = g.e.confine(&mut g.s, &g.t.surface, &g.pointer, None);
    g.e.wait("confined", |s| s.events == ["confined"]);

    let mut locker = Session::connect(h.connect());
    let _lock = locker.lock();
    g.e.wait("unconfined by the compositor", |s| s.events == ["confined", "unconfined"]);
    assert!(h.with(|ede| ede.is_locked() && ede.pointer_keep_output().is_none() && ede.pointer_held().is_none()));
    let (x, _) = nudge(&h, 3000.0, 0.0);
    assert!(x > 1280.0, "the fullscreen rule held against the lock screen: {x}");
}

/// #EDE-316: Ctrl+Alt+Delete drops a lock and the fullscreen rule.
#[test]
fn the_security_chord_drops_the_constraint() {
    let h = harness();
    let mut g = game(&h, true);
    let _l = g.e.lock(&g.t.surface, &g.pointer);
    g.e.wait("locked", |s| s.events == ["locked"]);
    chord(&h, &[KEY_LEFTCTRL, KEY_LEFTALT, KEY_DELETE]);
    g.e.wait("unlocked by the compositor", |s| s.events == ["locked", "unlocked"]);
    let (x, _) = nudge(&h, 3000.0, 0.0);
    assert!(x > 1280.0, "the fullscreen rule held against the chord: {x}");
    // Moving back over the game does not lock it again: it was let go of.
    jump(&h, 640.0, 400.0);
    g.e.roundtrip();
    assert_eq!(g.e.state.events, ["locked", "unlocked"]);
}

/// An X11 game (Xwayland) that goes fullscreen keeps the pointer on its
/// output too, and Alt+Tab lets go.
#[cfg(feature = "xwayland")]
#[test]
fn an_x11_fullscreen_window_keeps_the_pointer_on_its_output() {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, PropMode, WindowClass},
        wrapper::ConnectionExt as _,
    };
    if std::process::Command::new("Xwayland").arg("-version").output().is_err() {
        eprintln!("skipped: no Xwayland binary");
        return;
    }
    let h = harness();
    h.with(|ede| ede.start_xwayland());
    let until = |what: &str, ok: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !ok() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    until("Xwayland never became ready", &|| h.with(|ede| ede.xdisplay).is_some());
    let display = h.with(|ede| ede.xdisplay).unwrap();
    let conn = common::x11_connect(display, h.with(|ede| ede.xauthority(DeskId::PERSON)).as_deref()).expect("connect to Xwayland");
    let root = conn.setup().roots[0].root;
    let atom = |name: &str| conn.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom;
    let (state, fullscreen) = (atom("_NET_WM_STATE"), atom("_NET_WM_STATE_FULLSCREEN"));
    let win = conn.generate_id().unwrap();
    conn.create_window(x11rb::COPY_DEPTH_FROM_PARENT, win, root, 0, 0, 640, 480, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new().background_pixel(0xff0000)).unwrap();
    conn.change_property32(PropMode::REPLACE, win, state, AtomEnum::ATOM, &[fullscreen]).unwrap();
    conn.map_window(win).unwrap();
    conn.flush().unwrap();
    until("the X11 window never mapped", &|| h.with(|ede| ede.desk.space.elements().any(|w| w.x11_surface().is_some())));
    // As SDL asks once mapped: _NET_WM_STATE add FULLSCREEN, to the root.
    let ask = x11rb::protocol::xproto::ClientMessageEvent::new(32, win, state, [1, fullscreen, 0, 1, 0]);
    conn.send_event(false, root, x11rb::protocol::xproto::EventMask::SUBSTRUCTURE_REDIRECT | x11rb::protocol::xproto::EventMask::SUBSTRUCTURE_NOTIFY, ask).unwrap();
    conn.flush().unwrap();
    h.with(|ede| {
        let x11 = ede.desk.space.elements().find(|w| w.x11_surface().is_some()).cloned();
        ede.focus(DeskId::PERSON, x11);
    });
    until("the X11 window never went fullscreen with the keyboard", &|| h.with(|ede| ede.pointer_keep_output().is_some()));
    jump(&h, 640.0, 400.0);
    let (x, _) = nudge(&h, 3000.0, 0.0);
    assert!(x <= 1279.0, "the pointer slipped off the X11 fullscreen window's output: {x}");
    chord(&h, &[KEY_LEFTALT, KEY_TAB]);
    let (x, _) = nudge(&h, 3000.0, 0.0);
    assert!(x > 1280.0, "Alt+Tab did not let go: {x}");
}

/// #EDE-316 reader (MUST): while a sealed prompt is up, an app that makes
/// and drops a lock with its hint on the prompt's card (what Xwayland does
/// for every XWarpPointer), twice 700 ms apart, moves nothing: the cursor
/// stays and the prompt hears no pointer at all.
#[test]
fn a_lock_hint_never_steers_the_cursor_onto_a_sealed_prompt() {
    let h = harness();
    let mut g = game(&h, false);
    let mut sealed = Session::connect(h.connect());
    let _sp = sealed.pointer();
    let _prompt = sealed_prompt(&h, &mut sealed, 1, KeyboardInteractivity::OnDemand);
    let (ox, oy) = game_origin(&h);
    let before = pointer_at(&h);
    // The card: (1820, 350) to (2020, 450), on output 1.
    for (i, (cx, cy)) in [(1880.0, 400.0), (1881.0, 400.0)].into_iter().enumerate() {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(700));
        }
        let l = g.e.lock(&g.t.surface, &g.pointer);
        l.set_cursor_position_hint(cx - ox, cy - oy);
        g.t.surface.commit();
        l.destroy();
        g.e.roundtrip();
        g.s.roundtrip();
        assert_eq!(pointer_at(&h), before, "a lock's hint moved the cursor while a prompt is up");
    }
    assert!(!g.e.state.events.contains(&"locked"), "a lock activated against the prompt: {:?}", g.e.state.events);
    sealed.roundtrip();
    assert_eq!((sealed.state.pointer_enters, sealed.state.pointer_motions), (0, 0), "the prompt heard the pointer");
}

/// #EDE-316 reader: an agent's driven click into the game after the
/// person let go does not trap them again; only their own click does.
#[test]
fn a_driven_click_does_not_bring_a_released_constraint_back() {
    let h = harness();
    let mut g = game(&h, true);
    let _l = g.e.lock(&g.t.surface, &g.pointer);
    g.e.wait("locked", |s| s.events == ["locked"]);
    chord(&h, &[KEY_LEFTALT, KEY_TAB]);
    g.e.wait("unlocked", |s| s.events == ["locked", "unlocked"]);
    h.with(|ede| {
        let _ = ede.drive_pointer_button(DeskId::PERSON, 0x110, smithay::backend::input::ButtonState::Pressed, 1);
        let _ = ede.drive_pointer_button(DeskId::PERSON, 0x110, smithay::backend::input::ButtonState::Released, 2);
    });
    let (x, _) = nudge(&h, 3000.0, 0.0);
    assert!(x > 1280.0, "a driven click brought the fullscreen rule back: {x}");
    jump(&h, 640.0, 400.0);
    g.e.roundtrip();
    assert_eq!(g.e.state.events, ["locked", "unlocked"], "a driven click re-armed the lock");
}

/// #EDE-316 reader: the rule's own warp onto the game's output never
/// lands on a sealed prompt; it waits until the prompt is gone.
#[test]
fn the_fullscreen_rule_never_warps_onto_a_sealed_prompt() {
    let h = harness();
    let _g = game(&h, true);
    chord(&h, &[KEY_LEFTALT, KEY_TAB]);
    jump(&h, 1920.0, 400.0);
    let mut sealed = Session::connect(h.connect());
    let _sp = sealed.pointer();
    // The prompt sits at the centre of the game's output, where the rule warps to.
    let prompt = sealed_prompt(&h, &mut sealed, 0, KeyboardInteractivity::OnDemand);
    // The rule would start again (as after the person's click).
    h.with(|ede| ede.pointer_keep.released = None);
    let at = nudge(&h, 1.0, 0.0);
    assert_eq!(at, (1921.0, 400.0), "the cursor was warped while a prompt is up");
    sealed.roundtrip();
    assert_eq!((sealed.state.pointer_enters, sealed.state.pointer_motions), (0, 0), "a compositor warp reached the prompt");

    prompt.layer.destroy();
    prompt.surface.destroy();
    sealed.roundtrip();
    let (x, _) = nudge(&h, 0.0, 0.0);
    assert!(x <= 1279.0, "the rule did not hold once the prompt closed: {x}");
}

/// #EDE-316 reader (follow-up): a drop the compositor makes, a let-go by the
/// chord or Alt+Tab included, never honours the lock's hint, even one inside
/// the game's own surface; only the app ending its own lock does.
#[test]
fn a_let_go_drops_a_lock_without_honouring_its_hint() {
    for keys in [&[KEY_LEFTCTRL, KEY_LEFTALT, KEY_DELETE][..], &[KEY_LEFTALT, KEY_TAB][..]] {
        let h = harness();
        let mut g = game(&h, true);
        let l = g.e.lock(&g.t.surface, &g.pointer);
        g.e.wait("locked", |s| s.events == ["locked"]);
        l.set_cursor_position_hint(10.0, 20.0);
        g.t.surface.commit();
        g.e.roundtrip();
        let before = pointer_at(&h);
        let codes: &'static [u32] = keys;
        chord(&h, codes);
        g.e.wait("unlocked by the compositor", |s| s.events == ["locked", "unlocked"]);
        assert_eq!(pointer_at(&h), before, "a let-go ({keys:?}) moved the cursor to the lock's hint");
    }
}

/// #EDE-340 (#EDE-341's review): an unlock's hint onto the tray's "Allow
/// again" moves nothing (#EDE-316: only onto the app's own surface with
/// nothing drawn above it; any warp is no motion of the person's either),
/// so the click leaves the chat stopped; the person's own motion into the
/// button afterwards does count.
#[test]
fn an_unlock_hint_onto_allow_again_arms_nothing() {
    use common::real_seat::{real_click, real_move};
    use ede_protocol::{AllowAgainPlace, HoldReason, Permission, SessionId, SPACE_TRAY_NAMESPACE};
    let h = harness();
    let s = |id: &str| SessionId::new(id).unwrap();
    let mut cu = h.ipc();
    h.with(|ede| ede.newest_conn_as_computer_use());
    cu.set_space_only(false).unwrap();
    let pid = std::process::id();
    h.with(move |ede| ede.shell_stand_in = Some(pid));
    let mut tray = h.ipc();
    h.with(|ede| ede.shell_stand_in = None);
    assert_eq!(cu.screen_run_holds(&s("child"), &s("chat"), Permission::ScreenMemoryRead).unwrap().reason, HoldReason::Allowed);
    tray.take_back_screen(s("chat")).unwrap();
    let root = ede_grants::Root::new("chat").unwrap();
    let held = move |h: &Harness| {
        let root = root.clone();
        h.with(move |ede| ede.ipc.consent.grants.held(&root, Permission::ComputerUse))
    };
    assert!(held(&h));

    let mut g = game(&h, false);
    let l = g.e.lock(&g.t.surface, &g.pointer);
    g.e.wait("locked", |s| s.events == ["locked"]);
    let (ox, oy) = game_origin(&h);
    // The tray popup over the top of the game, not under the locked cursor
    // (its button at the game's 100..240 x 100..132).
    let mut desk = Session::connect(h.connect());
    h.with(move |ede| ede.shell_stand_in = Some(pid));
    let bar = desk.layer("exponential-shell:taskbar", Anchor::Bottom | Anchor::Left | Anchor::Right, (1280, 48), 0);
    desk.draw_layer(&bar, RED);
    let _popup = desk.named_layer_popup(&bar, (ox as i32, oy as i32 - 752), (400, 140), false, BLUE, Some(SPACE_TRAY_NAMESPACE));
    h.with(|ede| ede.shell_stand_in = None);
    wait_for(&mut desk, |_| h.capture(0).at(ox as i32 + 50, oy as i32 + 50) == BLUE);
    tray.place_allow_again(vec![AllowAgainPlace { session: s("chat"), x: 100, y: 100, width: 140, height: 32 }]).unwrap();
    std::thread::sleep(ede_compositor::allow_again::STEADY + Duration::from_millis(100));

    l.set_cursor_position_hint(170.0, 116.0);
    g.t.surface.commit();
    l.destroy();
    g.e.roundtrip();
    assert_ne!(pointer_at(&h), (ox + 170.0, oy + 116.0), "the hint put the cursor on the button");
    real_click(&h);
    assert!(held(&h), "an unlock armed the button");
    real_move(&h, ox + 170.0, oy + 216.0);
    real_move(&h, ox + 170.0, oy + 116.0);
    real_click(&h);
    assert!(!held(&h), "the person's own motion into it and their click");
}
