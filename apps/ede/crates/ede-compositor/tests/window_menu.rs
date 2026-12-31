//! #EDE-253 headless: Cinnamon's window menu (Alt+Space, Alt+middle-click)
//! and what its entries ask of the compositor (Always on Top, Always on
//! Visible Workspace, Move Titlebar Onscreen), and the keyboard applet's
//! layouts.

mod common;

use std::time::{Duration, Instant};

use common::Session;
use ede_compositor::{backend::headless::Harness, state::window_state, Config};
use ede_protocol::{events, WindowAction, WindowMenu};
use smithay::backend::input::{ButtonState, KeyState};

const BLUE: u32 = 0xff00_00ff;
const RED: u32 = 0xffff_0000;
const KEY_LEFTALT: u32 = 56;
const KEY_SPACE: u32 = 57;
const BTN_MIDDLE: u32 = 0x112;
const BTN_RIGHT: u32 = 0x111;

fn harness(config: Config) -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    Harness::start(config, &[(800, 600)])
}

fn wait_for(client: &mut Session, mut ok: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ok(client) {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(10));
        client.roundtrip();
    }
}

fn key(h: &Harness, code: u32, pressed: bool) {
    h.with(move |ede| ede.keyboard_key((code + 8).into(), if pressed { KeyState::Pressed } else { KeyState::Released }, 0));
}

fn shell(h: &Harness) -> ede_protocol::Client {
    let mut shell = h.ipc();
    shell.subscribe().unwrap();
    shell.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    shell
}

fn next_menu(shell: &mut ede_protocol::Client) -> WindowMenu {
    loop {
        let e = shell.next_event().unwrap();
        if e.kind == events::WINDOW_MENU {
            return serde_json::from_value(e.data).unwrap();
        }
    }
}

/// Alt+Space opens the focused window's menu at its corner; Alt+middle at
/// the pointer, and the window never sees that click.
#[test]
fn alt_space_and_alt_middle_click_ask_for_the_window_menu() {
    let h = harness(Config::default());
    let mut shell = shell(&h);
    let mut app = Session::connect(h.connect());
    app.keyboard();
    app.pointer();
    let t = app.toplevel("notes");
    app.draw(&t, 300, 200, BLUE);
    wait_for(&mut app, |c| c.state.keyboard_focus.is_some());
    let (x, y) = h.with(|ede| {
        let w = ede.desk.space.elements().last().unwrap().clone();
        let g = ede.desk.space.element_geometry(&w).unwrap();
        (g.loc.x, g.loc.y)
    });

    key(&h, KEY_LEFTALT, true);
    key(&h, KEY_SPACE, true);
    key(&h, KEY_SPACE, false);
    key(&h, KEY_LEFTALT, false);
    let menu = next_menu(&mut shell);
    assert_eq!((menu.x, menu.y), (x, y), "at the window's corner");
    assert!(!menu.maximized && !menu.above && !menu.sticky && !menu.offscreen && menu.resizable);
    assert!(menu.workspaces > 1, "Cinnamon lists four");

    let at = ((x + 40) as f64, (y + 30) as f64);
    h.with(move |ede| {
        ede.person_pointer_motion_to(at.into(), 0);
    });
    app.roundtrip();
    let buttons_before = app.state.buttons.len();
    key(&h, KEY_LEFTALT, true);
    h.with(|ede| ede.person_pointer_button(BTN_MIDDLE, ButtonState::Pressed, 1));
    h.with(|ede| ede.person_pointer_button(BTN_MIDDLE, ButtonState::Released, 2));
    key(&h, KEY_LEFTALT, false);
    let menu = next_menu(&mut shell);
    assert_eq!((menu.x, menu.y), (x + 40, y + 30), "at the pointer");
    app.roundtrip();
    assert_eq!(app.state.buttons.len(), buttons_before, "the app saw neither the press nor the release");
}

/// #EDE-263: a client-side title bar's right click (GTK's headerbar sends
/// xdg_toplevel.show_window_menu while the button is down) opens the same
/// menu at the point it names, as Muffin does; a request whose click is
/// over (a stale serial) opens nothing.
#[test]
fn show_window_menu_opens_the_window_menu_at_the_point() {
    let h = harness(Config::default());
    let mut shell = shell(&h);
    let mut app = Session::connect(h.connect());
    app.keyboard();
    app.pointer();
    let t = app.toplevel("headerbar");
    app.draw(&t, 300, 200, BLUE);
    wait_for(&mut app, |c| c.state.keyboard_focus.is_some());
    let (x, y) = h.with(|ede| {
        let w = ede.desk.space.elements().last().unwrap().clone();
        let g = ede.desk.space.element_geometry(&w).unwrap();
        (g.loc.x, g.loc.y)
    });
    let at = ((x + 50) as f64, (y + 10) as f64);
    h.with(move |ede| {
        ede.person_pointer_motion_to(at.into(), 0);
    });
    app.roundtrip();
    let seat = app.state.seat.clone().unwrap();

    h.with(|ede| ede.person_pointer_button(BTN_RIGHT, ButtonState::Pressed, 1));
    wait_for(&mut app, |c| c.state.press_serial.is_some());
    let serial = app.state.press_serial.unwrap();
    t.toplevel.show_window_menu(&seat, serial, 50, 10);
    app.roundtrip();
    let menu = next_menu(&mut shell);
    assert_eq!((menu.x, menu.y), (x + 50, y + 10), "at the point the client named");
    assert_eq!(menu.window, h.with(|ede| ede_compositor::ipc::window_id(ede.desk.space.elements().last().unwrap())));
    h.with(|ede| ede.person_pointer_button(BTN_RIGHT, ButtonState::Released, 2));
    app.roundtrip();

    // The click is over: the same serial asks for nothing. The next menu
    // the shell hears is Alt+Space's, at the corner.
    t.toplevel.show_window_menu(&seat, serial, 50, 10);
    app.roundtrip();
    key(&h, KEY_LEFTALT, true);
    key(&h, KEY_SPACE, true);
    key(&h, KEY_SPACE, false);
    key(&h, KEY_LEFTALT, false);
    let menu = next_menu(&mut shell);
    assert_eq!((menu.x, menu.y), (x, y), "the stale request opened no menu");
}

/// Always on Top keeps a window in front of one focused after it; Always
/// on Visible Workspace rides along on a switch.
#[test]
fn always_on_top_and_on_visible_workspace() {
    let h = harness(Config::default());
    let mut shell = shell(&h);
    let mut app = Session::connect(h.connect());
    app.keyboard();
    let a = app.toplevel("a");
    app.draw(&a, 300, 200, BLUE);
    wait_for(&mut app, |c| c.state.keyboard_focus.is_some());
    let first = h.with(|ede| ede_compositor::ipc::window_id(ede.desk.space.elements().last().unwrap()));
    shell.window_action(first.clone(), WindowAction::Above).unwrap();
    let b = app.toplevel("b");
    app.draw(&b, 300, 200, RED);
    wait_for(&mut app, |c| c.state.toplevels.len() == 2);
    let top = |h: &Harness| h.with(|ede| ede.desk.space.elements().last().map(ede_compositor::ipc::window_id));
    let deadline = Instant::now() + Duration::from_secs(5);
    while h.with(|ede| ede.desk.space.elements().count()) < 2 {
        assert!(Instant::now() < deadline, "the second window maps");
        app.roundtrip();
    }
    assert_eq!(top(&h), Some(first.clone()), "the window on top stays in front of the new one");
    shell.window_action(first.clone(), WindowAction::NotAbove).unwrap();
    assert!(!h.with(|ede| ede.desk.space.elements().any(|w| window_state(w).above)));

    shell.window_action(first.clone(), WindowAction::Stick).unwrap();
    shell.switch_workspace(2).unwrap();
    let on_screen = h.with(|ede| ede.desk.space.elements().map(ede_compositor::ipc::window_id).collect::<Vec<_>>());
    assert_eq!(on_screen, vec![first.clone()], "only the sticky window came along");
    let ws = h.with(|ede| ede.desk.space.elements().map(|w| window_state(w).workspace).next());
    assert_eq!(ws, Some(2));
}

/// Move Titlebar Onscreen: a window whose bar left every output comes back
/// with its bar on the nearest one.
#[test]
fn move_titlebar_onscreen() {
    let h = harness(Config::default());
    let mut shell = shell(&h);
    let mut app = Session::connect(h.connect());
    app.keyboard();
    let t = app.toplevel("notes");
    app.draw(&t, 300, 200, BLUE);
    wait_for(&mut app, |c| c.state.keyboard_focus.is_some());
    let id = h.with(|ede| ede_compositor::ipc::window_id(ede.desk.space.elements().last().unwrap()));
    shell.move_window(id.clone(), 100, -400).unwrap();
    let off = h.with(|ede| {
        let w = ede.desk.space.elements().last().unwrap().clone();
        ede.titlebar_offscreen(&w)
    });
    assert!(off, "the bar is above the output");
    shell.window_action(id, WindowAction::MoveTitlebarOnscreen).unwrap();
    let (off, y) = h.with(|ede| {
        let w = ede.desk.space.elements().last().unwrap().clone();
        (ede.titlebar_offscreen(&w), ede.framed_geometry(&w).unwrap().loc.y)
    });
    assert!(!off && y >= 0, "back on the output ({y})");
}

/// The keyboard applet's layouts: listed, picked, announced.
#[test]
fn keyboard_layouts_are_listed_and_set() {
    let mut config = Config::default();
    config.keyboard.layout = "us,de".into();
    config.keyboard.variant = String::new();
    let h = harness(config);
    let mut shell = shell(&h);
    let now = shell.keyboard_layouts().unwrap();
    assert_eq!((now.index, now.layouts.len()), (0, 2));
    assert_eq!(now.short, vec!["us".to_string(), "de".to_string()]);
    let set = shell.set_keyboard_layout(1).unwrap();
    assert_eq!(set.index, 1);
    loop {
        let e = shell.next_event().unwrap();
        if e.kind == events::KEYBOARD_LAYOUT {
            assert_eq!(e.data["index"], 1);
            break;
        }
    }
    assert!(shell.set_keyboard_layout(5).is_err(), "no such layout");
}

fn right_click(h: &Harness, (x, y): (i32, i32)) {
    h.with(move |ede| {
        ede.person_pointer_motion_to((x as f64, y as f64).into(), 0);
        ede.person_pointer_button(BTN_RIGHT, ButtonState::Pressed, 1);
        ede.person_pointer_button(BTN_RIGHT, ButtonState::Released, 2);
    });
}

/// The events of `kind` the shell heard until none comes for a moment.
fn heard(shell: &mut ede_protocol::Client, kind: &str) -> Vec<serde_json::Value> {
    shell.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    let mut data = Vec::new();
    while let Ok(e) = shell.next_event() {
        if e.kind == kind {
            data.push(e.data);
        }
    }
    data
}

/// #AOS-34: a right click on the bare desktop (the shell's background)
/// asks for its menu at the pointer, and the background never hears the
/// button; on a window or a desktop widget it is theirs.
#[test]
fn a_right_click_on_the_bare_desktop_asks_for_its_menu() {
    use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity};
    let h = harness(Config::default());
    let mut ipc = shell(&h);
    h.with(|ede| ede.shell_stand_in = Some(std::process::id()));
    right_click(&h, (20, 20));
    assert_eq!(heard(&mut ipc, events::DESKTOP_MENU), [serde_json::json!({"x": 20, "y": 20})], "a display without a background");

    let mut desk = Session::connect(h.connect());
    desk.pointer();
    let ground = desk.keyboard_layer("exponential-shell:ground", Layer::Background, (800, 600), KeyboardInteractivity::None);
    desk.draw_layer(&ground, BLUE);
    right_click(&h, (40, 50));
    assert_eq!(heard(&mut ipc, events::DESKTOP_MENU), [serde_json::json!({"x": 40, "y": 50})]);
    desk.roundtrip();
    assert!(desk.state.buttons.is_empty(), "the background heard no button");

    // A desktop widget (a layer on the bottom, in the middle) keeps its own.
    let widget = desk.keyboard_layer("exponential-shell:widget", Layer::Bottom, (200, 100), KeyboardInteractivity::None);
    desk.draw_layer(&widget, RED);
    right_click(&h, (400, 300));
    assert!(heard(&mut ipc, events::DESKTOP_MENU).is_empty(), "a widget's right click is the widget's");
    wait_for(&mut desk, |c| !c.state.buttons.is_empty());

    let mut app = Session::connect(h.connect());
    app.pointer();
    let t = app.toplevel("notes");
    app.draw(&t, 300, 200, RED);
    wait_for(&mut app, |c| !c.state.toplevels.is_empty());
    let deadline = Instant::now() + Duration::from_secs(5);
    while h.with(|ede| ede.desk.space.elements().count()) < 1 {
        assert!(Instant::now() < deadline, "the window maps");
        app.roundtrip();
    }
    let at = h.with(|ede| {
        let w = ede.desk.space.elements().last().unwrap().clone();
        ede.desk.space.element_geometry(&w).unwrap().loc
    });
    right_click(&h, (at.x + 20, at.y + 20));
    assert!(heard(&mut ipc, events::DESKTOP_MENU).is_empty(), "a window's right click is the window's");
    wait_for(&mut app, |c| !c.state.buttons.is_empty());
}

/// #AOS-34: the menu's overlay opens on the display its point is on.
#[test]
fn the_desktop_menu_opens_on_the_display_of_the_click() {
    use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity};
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let h = Harness::start(Config::default(), &[(800, 600), (800, 600)]);
    let mut ipc = shell(&h);
    h.with(|ede| ede.shell_stand_in = Some(std::process::id()));
    for x in [900, 100] {
        right_click(&h, (x, 100));
        assert_eq!(heard(&mut ipc, events::DESKTOP_MENU).len(), 1);
        let mut desk = Session::connect(h.connect());
        let menu = desk.keyboard_layer("exponential-shell:desktop-menu", Layer::Overlay, (1, 1), KeyboardInteractivity::None);
        desk.draw_layer(&menu, RED);
        let on = h.with(|ede| {
            let outputs: Vec<_> = ede.desk.space.outputs().cloned().collect();
            outputs.iter().find(|o| smithay::desktop::layer_map_for_output(o).layers().any(|l| l.namespace() == "exponential-shell:desktop-menu")).map(|o| ede.desk.space.output_geometry(o).unwrap().loc.x)
        });
        assert_eq!(on, Some(if x > 800 { 800 } else { 0 }));
    }
}

/// #AOS-64: a menu open in a window of the shell's (System Settings) is
/// dismissed by a press on the bare desktop; a press in that window is its
/// own, and another app's menu is not the shell's.
#[test]
fn a_press_on_the_desktop_dismisses_a_menu_of_the_shells_window() {
    let h = harness(Config::default());
    let mut ipc = shell(&h);
    let mut app = Session::connect(h.connect());
    app.keyboard();
    app.pointer();
    let t = app.toplevel("settings");
    app.draw(&t, 300, 200, BLUE);
    wait_for(&mut app, |c| c.state.keyboard_focus.is_some());
    let at = h.with(|ede| {
        let w = ede.desk.space.elements().last().unwrap().clone();
        ede.desk.space.element_geometry(&w).unwrap().loc
    });
    let _menu = app.window_popup(&t, (100, 100), (60, 40), false, RED);
    let press = |x: i32, y: i32| {
        h.with(move |ede| {
            ede.person_pointer_motion_to((x as f64, y as f64).into(), 0);
            ede.person_pointer_button(0x110, ButtonState::Pressed, 1);
            ede.person_pointer_button(0x110, ButtonState::Released, 2);
        });
    };
    press(5, 5);
    assert!(heard(&mut ipc, events::HOTKEY).is_empty(), "another app's menu");
    h.with(|ede| ede.shell_stand_in = Some(std::process::id()));
    press(at.x + 10, at.y + 10);
    assert!(heard(&mut ipc, events::HOTKEY).is_empty(), "a press in the window itself");
    press(5, 5);
    assert_eq!(heard(&mut ipc, events::HOTKEY).iter().map(|d| d["name"].as_str().unwrap()).collect::<Vec<_>>(), ["popups.dismiss"]);
}

/// #AOS-26: a menu over the desktop's icons gives the keyboard back to the
/// icons as it closes, and one over a window to the window.
#[test]
fn a_menu_over_the_desktops_icons_gives_the_keyboard_back_to_them() {
    use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity};
    let h = harness(Config::default());
    let mut app = Session::connect(h.connect());
    app.keyboard();
    let t = app.toplevel("notes");
    app.draw(&t, 300, 200, RED);
    wait_for(&mut app, |c| c.state.keyboard_focus.is_some());

    let mut desk = Session::connect(h.connect());
    desk.pointer();
    desk.keyboard();
    h.with(|ede| ede.shell_stand_in = Some(std::process::id()));
    let icons = desk.keyboard_layer(ede_protocol::DESKTOP_ICONS_NAMESPACE, Layer::Bottom, (800, 600), KeyboardInteractivity::OnDemand);
    desk.draw_layer(&icons, BLUE);
    let spot = desk.keyboard_layer("exponential-shell:desktop-menu", Layer::Overlay, (1, 1), KeyboardInteractivity::None);
    desk.draw_layer(&spot, RED);
    let menu_closes = |desk: &mut Session| {
        let menu = desk.layer_popup(&spot, (60, 40), true, RED);
        wait_for(desk, |c| c.state.keyboard_focus.as_ref() == Some(&menu.surface));
        menu.popup.destroy();
        menu.xdg_surface.destroy();
        menu.surface.destroy();
    };

    menu_closes(&mut desk);
    wait_for(&mut app, |c| c.state.keyboard_focus.as_ref() == Some(&t.surface));

    right_click(&h, (5, 5));
    wait_for(&mut desk, |c| c.state.keyboard_focus.as_ref() == Some(&icons.surface));
    menu_closes(&mut desk);
    wait_for(&mut desk, |c| c.state.keyboard_focus.as_ref() == Some(&icons.surface));
}
