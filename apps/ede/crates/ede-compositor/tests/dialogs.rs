//! #AOS-15 headless: a dialog and its window ([`ede_compositor::dialogs`]),
//! the dialog of another program over `xdg_foreign` 1 and 2
//! ([`ede_compositor::foreign`]), and that a handle works on its own desk
//! alone.

mod common;

use std::os::unix::net::UnixStream;

use common::{space::start_with_spaces, Session, Toplevel};
use ede_compositor::{
    backend::headless::Harness,
    desk::DeskId,
    state::{window_state, Ede},
    Config,
};
use ede_protocol::{SessionId, WindowAction};
use smithay::{desktop::Window, wayland::seat::WaylandFocus};
use wayland_protocols::xdg::foreign::{
    zv1::client::{zxdg_exported_v1::ZxdgExportedV1, zxdg_imported_v1::ZxdgImportedV1},
    zv2::client::{zxdg_exported_v2::ZxdgExportedV2, zxdg_imported_v2::ZxdgImportedV2},
};

const RED: u32 = 0xffff_0000;
const BLUE: u32 = 0xff00_00ff;
const GREEN: u32 = 0xff00_ff00;

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let mut config = Config::default();
    config.windows.panel_margin = 0;
    Harness::start(config, &[(1280, 800)])
}

enum Exported {
    V1(ZxdgExportedV1),
    V2(ZxdgExportedV2),
}

enum Imported {
    V1(ZxdgImportedV1),
    V2(ZxdgImportedV2),
}

impl Exported {
    fn destroy(&self) {
        match self {
            Exported::V1(e) => e.destroy(),
            Exported::V2(e) => e.destroy(),
        }
    }
}

impl Imported {
    fn parent_of(&self, t: &Toplevel) {
        match self {
            Imported::V1(i) => i.set_parent_of(&t.surface),
            Imported::V2(i) => i.set_parent_of(&t.surface),
        }
    }

    fn destroy(&self) {
        match self {
            Imported::V1(i) => i.destroy(),
            Imported::V2(i) => i.destroy(),
        }
    }
}

fn export(app: &mut Session, version: u32, t: &Toplevel) -> (Exported, String) {
    let exported = match version {
        1 => Exported::V1(app.state.exporter_v1.as_ref().unwrap().export(&t.surface, &app.qh, ())),
        _ => Exported::V2(app.state.exporter_v2.as_ref().unwrap().export_toplevel(&t.surface, &app.qh, ())),
    };
    app.roundtrip();
    (exported, app.state.foreign_handle.take().expect("a handle"))
}

fn import(app: &mut Session, version: u32, handle: &str) -> Imported {
    let imported = match version {
        1 => Imported::V1(app.state.importer_v1.as_ref().unwrap().import(handle.into(), &app.qh, ())),
        _ => Imported::V2(app.state.importer_v2.as_ref().unwrap().import_toplevel(handle.into(), &app.qh, ())),
    };
    app.roundtrip();
    imported
}

/// An app's window `title`, drawn.
fn window(h: &Harness, title: &str, size: (i32, i32), argb: u32) -> (Session, Toplevel) {
    let mut app = Session::connect(h.connect());
    let t = app.toplevel(title);
    app.draw(&t, size.0, size.1, argb);
    (app, t)
}

fn named(ede: &Ede, title: &str) -> Window {
    ede.all_windows().into_iter().find(|w| ede_compositor::ipc::window_title_of(w) == title).unwrap_or_else(|| panic!("no window {title}"))
}

/// The titles on screen, back to front.
fn stack(h: &Harness) -> Vec<String> {
    h.with(|ede| ede.desk.space.elements().map(|w| ede_compositor::ipc::window_title_of(w)).collect())
}

fn focused(h: &Harness) -> Option<String> {
    h.with(|ede| ede.focused_window(DeskId::PERSON).map(|w| ede_compositor::ipc::window_title_of(&w)))
}

fn focus(h: &Harness, title: &'static str) {
    h.with(move |ede| {
        let w = named(ede, title);
        ede.focus(DeskId::PERSON, Some(w));
    });
}

fn geometry(h: &Harness, title: &'static str) -> (i32, i32, i32, i32) {
    h.with(move |ede| {
        let g = ede.desk.space.element_geometry(&named(ede, title)).unwrap();
        (g.loc.x, g.loc.y, g.size.w, g.size.h)
    })
}

/// A browser at 100,80 with another app's window beside it, and the
/// portal's dialog over the browser: exported with `from`, imported with `to`.
fn with_dialog(from: u32, to: u32) -> (Harness, [(Session, Toplevel); 3], Exported, Imported) {
    let h = harness();
    let (other, o) = window(&h, "other", (300, 200), GREEN);
    let (mut browser, b) = window(&h, "browser", (600, 400), RED);
    h.with(|ede| {
        let w = named(ede, "browser");
        ede.move_window(&w, (100, 80).into(), false);
    });
    focus(&h, "browser");
    let (exported, handle) = export(&mut browser, from, &b);
    let mut portal = Session::connect(h.connect());
    let imported = import(&mut portal, to, &handle);
    let d = portal.toplevel("save");
    imported.parent_of(&d);
    portal.draw(&d, 200, 100, BLUE);
    (h, [(other, o), (browser, b), (portal, d)], exported, imported)
}

#[test]
fn another_programs_dialog_opens_over_its_window_in_every_version() {
    for (from, to) in [(1, 1), (2, 2), (1, 2), (2, 1)] {
        let (h, _apps, _e, _i) = with_dialog(from, to);
        assert_eq!(stack(&h), ["other", "browser", "save"], "v{from} to v{to}");
        assert_eq!(focused(&h).as_deref(), Some("save"), "the focused window's dialog takes the keyboard");
        // The middle of 600×400 at 100,80; a third of the room above it.
        assert_eq!(geometry(&h, "save"), (300, 180, 200, 100));
    }
}

#[test]
fn a_dialog_stays_in_front_of_its_window_and_comes_with_it() {
    let (h, _apps, _e, _i) = with_dialog(1, 1);
    focus(&h, "browser");
    assert_eq!((stack(&h), focused(&h).as_deref()), (vec!["other".into(), "browser".into(), "save".into()], Some("browser")), "a click on the window leaves its dialog in front");
    focus(&h, "other");
    assert_eq!(stack(&h), ["browser", "save", "other"]);
    focus(&h, "save");
    assert_eq!(stack(&h), ["other", "browser", "save"], "the window comes with its dialog");
    // Moved and kept on top, the window never covers it.
    h.with(|ede| {
        let w = named(ede, "browser");
        ede.move_window(&w, (120, 90).into(), true);
        ede.window_action(&w, WindowAction::Above);
    });
    assert_eq!(stack(&h), ["other", "browser", "save"]);
    focus(&h, "other");
    assert_eq!(stack(&h), ["other", "browser", "save"], "Always on Top counts for its dialogs");
}

#[test]
fn a_dialog_goes_to_the_taskbar_and_to_a_workspace_with_its_window() {
    let (h, _apps, _e, _i) = with_dialog(2, 2);
    h.with(|ede| ede.minimize_window(&named(ede, "browser")));
    assert_eq!((stack(&h), focused(&h).as_deref()), (vec!["other".to_string()], Some("other")));
    h.with(|ede| assert!(ede.restore_window(&named(ede, "browser"))));
    assert_eq!(stack(&h), ["other", "browser", "save"]);
    assert_eq!(geometry(&h, "save"), (300, 180, 200, 100), "back where it was");

    // The dialog's own entry in the taskbar brings its window too.
    h.with(|ede| ede.minimize_window(&named(ede, "browser")));
    h.with(|ede| assert!(ede.restore_window(&named(ede, "save"))));
    assert_eq!(stack(&h), ["other", "browser", "save"]);

    // One the person minimized itself stays there.
    h.with(|ede| {
        ede.minimize_window(&named(ede, "save"));
        ede.minimize_window(&named(ede, "browser"));
        ede.restore_window(&named(ede, "browser"));
    });
    assert_eq!(stack(&h), ["other", "browser"]);
    h.with(|ede| ede.restore_window(&named(ede, "save")));

    // Show the desktop, and back.
    h.with(|ede| ede.toggle_desktop());
    assert!(stack(&h).is_empty());
    h.with(|ede| ede.toggle_desktop());
    assert_eq!(stack(&h), ["other", "browser", "save"]);

    for moved in ["browser", "save"] {
        h.with(move |ede| ede.move_to_workspace(&named(ede, moved), 1, false));
        assert_eq!(stack(&h), ["other"], "{moved} moved");
        h.with(|ede| ede.switch_workspace(1));
        assert_eq!(stack(&h), ["browser", "save"]);
        h.with(move |ede| ede.move_to_workspace(&named(ede, moved), 0, true));
        assert_eq!(stack(&h), ["other", "browser", "save"]);
        assert_eq!(geometry(&h, "save"), (300, 180, 200, 100));
    }
    h.with(|ede| {
        let w = named(ede, "browser");
        ede.window_action(&w, WindowAction::Stick);
        ede.switch_workspace(2);
    });
    assert_eq!(stack(&h), ["browser", "save"], "always visible, both");
}

#[test]
fn a_dialog_of_a_hidden_window_waits_with_it() {
    for minimized in [true, false] {
        let (h, [_o, _b, (mut portal, d)], _e, imported) = with_dialog(1, 1);
        h.with(move |ede| {
            let w = named(ede, "browser");
            if minimized {
                ede.minimize_window(&w);
            } else {
                ede.move_to_workspace(&w, 1, false);
            }
        });
        let _ = d;
        let late = portal.toplevel("late");
        imported.parent_of(&late);
        portal.draw(&late, 200, 100, BLUE);
        assert_eq!((stack(&h), focused(&h).as_deref()), (vec!["other".to_string()], Some("other")));
        assert!(h.with(|ede| window_state(&named(ede, "browser")).urgent), "its window asks for attention");
        h.with(move |ede| {
            if minimized {
                ede.restore_window(&named(ede, "browser"));
            } else {
                ede.switch_workspace(1);
            }
        });
        let now = stack(&h);
        assert_eq!(now[now.len() - 3..], ["browser", "save", "late"]);
    }
}

#[test]
fn the_dialog_stands_alone_once_the_window_or_the_import_is_gone() {
    let parent = |h: &Harness| h.with(|ede| ede.parent_of(&named(ede, "save")).is_some());
    for version in [1, 2] {
        // The importer lets go.
        let (h, [_o, _b, (mut portal, _d)], _e, imported) = with_dialog(version, version);
        assert!(parent(&h));
        imported.destroy();
        portal.roundtrip();
        assert!(!parent(&h));

        // The exporter takes the handle back.
        let (h, [_o, (mut browser, _b), (mut portal, _d)], exported, _i) = with_dialog(version, version);
        exported.destroy();
        browser.roundtrip();
        portal.roundtrip();
        assert_eq!((parent(&h), portal.state.foreign_gone), (false, 1));

        // The window closes; its handle is no good any more.
        let (h, [_o, (mut browser, b), (mut portal, _d)], _e, _i) = with_dialog(version, version);
        let (_again, handle) = export(&mut browser, version, &b);
        b.toplevel.destroy();
        b.xdg_surface.destroy();
        browser.roundtrip();
        portal.roundtrip();
        assert_eq!((parent(&h), portal.state.foreign_gone, stack(&h)), (false, 1, vec!["other".to_string(), "save".to_string()]));
        import(&mut portal, version, &handle);
        assert_eq!(portal.state.foreign_gone, 2);
    }
}

#[test]
fn a_handle_nobody_made_and_a_window_that_is_its_own_parent() {
    let h = harness();
    let (mut app, t) = window(&h, "app", (300, 200), RED);
    for version in [1, 2] {
        let imported = import(&mut app, version, "0123");
        assert_eq!(app.state.foreign_gone, version as usize);
        imported.parent_of(&t);
        app.roundtrip();
    }
    let (_e, handle) = export(&mut app, 1, &t);
    let own = import(&mut app, 1, &handle);
    own.parent_of(&t);
    app.roundtrip();
    assert!(h.with(|ede| ede.parent_of(&named(ede, "app")).is_none()), "version 1 ignores it");
    let own = import(&mut app, 2, &handle);
    own.parent_of(&t);
    assert!(app.queue.roundtrip(&mut app.state).is_err(), "version 2 refuses it");
}

/// Does any window on any desk have a parent?
fn nobody_has_a_parent(h: &Harness) -> bool {
    h.with(|ede| {
        let all: Vec<_> = ede.xdg_shell_state.toplevel_surfaces().to_vec();
        assert!(all.len() >= 2);
        all.iter().all(|t| t.parent().is_none())
    })
}

/// A handle works on its desk alone, both ways, in every version; and two
/// windows of one space do find each other.
#[test]
fn a_handle_never_crosses_desks() {
    let (h, _dir) = start_with_spaces(&[(1280, 800)]);
    let sockets = h.with(|ede| {
        ["run-1", "run-2"].map(|run| {
            let desk = ede.create_space(SessionId::new(run).unwrap(), 640, 480).expect("a space");
            ede.spaces.get(desk).unwrap().socket().to_path_buf()
        })
    });
    let in_space = |n: usize| Session::connect(UnixStream::connect(&sockets[n]).expect("the space's socket"));
    let desks: [(&str, Box<dyn Fn() -> Session>); 3] = [
        ("person", Box::new(|| Session::connect(h.connect()))),
        ("space 1", Box::new(|| in_space(0))),
        ("space 2", Box::new(|| in_space(1))),
    ];
    for (a, (from, connect_from)) in desks.iter().enumerate() {
        for (b, (to, connect_to)) in desks.iter().enumerate() {
            for (export_v, import_v) in [(1, 1), (2, 2), (1, 2), (2, 1)] {
                let what = format!("{from} v{export_v} to {to} v{import_v}");
                let mut parent = connect_from();
                let p = parent.toplevel("parent");
                parent.draw(&p, 300, 200, RED);
                let (_e, handle) = export(&mut parent, export_v, &p);
                let mut child = connect_to();
                let c = child.toplevel("child");
                let imported = import(&mut child, import_v, &handle);
                imported.parent_of(&c);
                child.roundtrip();
                child.draw(&c, 100, 80, BLUE);
                assert_eq!(child.state.foreign_gone, usize::from(a != b), "{what}: the handle");
                assert_eq!(nobody_has_a_parent(&h), a != b, "{what}: the parent");
                drop((parent, child));
                while h.with(|ede| !ede.xdg_shell_state.toplevel_surfaces().is_empty()) {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
        }
    }
}

/// An X11 dialog (`WM_TRANSIENT_FOR`) follows the same rules.
#[cfg(feature = "xwayland")]
#[test]
fn an_x11_dialog_stays_with_its_window() {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, PropMode, WindowClass},
        wrapper::ConnectionExt as _,
    };
    if std::process::Command::new("Xwayland").arg("-version").output().is_err() {
        eprintln!("skipped: no Xwayland binary");
        return;
    }
    let _one = common::one_xwayland_test_at_a_time();
    let h = harness();
    h.with(|ede| ede.start_xwayland());
    let until = |what: &str, ok: &dyn Fn() -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !ok() {
            assert!(std::time::Instant::now() < deadline, "{what}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    until("Xwayland never became ready", &|| h.with(|ede| ede.xdisplay).is_some());
    let display = h.with(|ede| ede.xdisplay).unwrap();
    let conn = common::x11_connect(display, h.with(|ede| ede.xauthority(DeskId::PERSON)).as_deref()).expect("connect to Xwayland");
    let root = conn.setup().roots[0].root;
    let open = |transient_for: Option<u32>, size: (u16, u16)| {
        let win = conn.generate_id().unwrap();
        conn.create_window(x11rb::COPY_DEPTH_FROM_PARENT, win, root, 0, 0, size.0, size.1, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new()).unwrap();
        if let Some(parent) = transient_for {
            conn.change_property32(PropMode::REPLACE, win, AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW, &[parent]).unwrap();
        }
        conn.map_window(win).unwrap();
        conn.flush().unwrap();
        win
    };
    let shown = || h.with(|ede| ede.desk.space.elements().filter_map(|w| w.x11_surface().map(|x| x.window_id())).collect::<Vec<_>>());
    let by_id = |ede: &Ede, id: u32| ede.all_windows().into_iter().find(|w| w.x11_surface().is_some_and(|x| x.window_id() == id)).unwrap();
    let app = open(None, (600, 400));
    until("the window never mapped", &|| shown() == [app]);
    let dialog = open(Some(app), (200, 100));
    until("the dialog never mapped", &|| shown() == [app, dialog]);
    h.with(move |ede| {
        let w = by_id(ede, app);
        ede.focus(DeskId::PERSON, Some(w));
    });
    assert_eq!(shown(), [app, dialog], "the window never covers it");
    h.with(move |ede| ede.minimize_window(&by_id(ede, app)));
    assert!(shown().is_empty());
    h.with(move |ede| assert!(ede.restore_window(&by_id(ede, app))));
    until("they did not come back", &|| shown() == [app, dialog] && h.with(|ede| ede.desk.space.elements().all(|w| w.wl_surface().is_some())));
}
