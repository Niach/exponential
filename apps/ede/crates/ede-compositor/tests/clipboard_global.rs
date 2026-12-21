//! #EDE-365: the person's own apps share ONE normal clipboard, as on any
//! desktop: Wayland apps, the IDE (gpui), Exponential's windows and the X11
//! apps on the person's Xwayland (KeePassXC, xclip, a clipboard manager
//! such as Diodon) copy and paste between each other both ways, focused or
//! not, and the primary selection (select, middle-click) crosses the same
//! way. Agent spaces stay apart (`tests/spaces_x11.rs`); a secret copy is
//! still never kept in our history (`tests/clipboard_keep.rs`).
//! Xwayland must be installed; each test is skipped otherwise.
#![cfg(feature = "xwayland")]

mod common;

use std::time::{Duration, Instant};

use common::Session;
use ede_compositor::{backend::headless::Harness, desk::DeskId, Config};
use smithay::backend::input::KeyState;
use wayland_client::protocol::wl_data_device::WlDataDevice;
use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, SelectionNotifyEvent, WindowClass, SELECTION_NOTIFY_EVENT},
        Event,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

const BLUE: u32 = 0xff00_00ff;
const UTF8: &str = "text/plain;charset=utf-8";
const KEY_C: u32 = 46;

fn harness() -> Harness {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    Harness::start(Config::default(), &[(800, 600)])
}

/// The person's Xwayland on `h`, or `None` (skipped) without the binary.
fn xwayland(h: &Harness) -> Option<RustConnection> {
    if std::process::Command::new("Xwayland").arg("-version").output().is_err() {
        eprintln!("skipped: no Xwayland binary");
        return None;
    }
    // A shared host's one-digit displays may all be taken (#EDE-341).
    h.with(|ede| {
        ede.set_person_x_display_max_for_tests(99);
        ede.start_xwayland();
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    let display = loop {
        if let Some(n) = h.with(|ede| ede.xdisplay) {
            break n;
        }
        assert!(Instant::now() < deadline, "Xwayland never became ready");
        std::thread::sleep(Duration::from_millis(20));
    };
    Some(x11(h, display))
}

/// Another X11 client of the person's Xwayland (another app).
fn x11(h: &Harness, display: u32) -> RustConnection {
    common::x11_connect(display, h.with(|ede| ede.xauthority(DeskId::PERSON)).as_deref()).expect("connect to Xwayland")
}

fn wait_for(client: &mut Session, what: &str, mut ok: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ok(client) {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(10));
        client.roundtrip();
    }
}

/// A Wayland app of the person's with a window, a data device and a
/// primary selection device, holding the keyboard.
fn app(h: &Harness, title: &'static str) -> (Session, WlDataDevice, wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1) {
    let mut app = Session::connect(h.connect());
    app.keyboard();
    let device = app.data_device();
    let primary = app.primary_device();
    let t = app.toplevel(title);
    app.draw(&t, 300, 200, BLUE);
    // The person clicks into it (a new window may not take the keyboard
    // from a focused X11 one).
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.state.keyboard_focus.is_none() {
        assert!(Instant::now() < deadline, "{title} never took the keyboard");
        if h.with(|ede| ede.desk.space.elements().count()) > 0 {
            focus_wayland(h, title);
        }
        std::thread::sleep(Duration::from_millis(20));
        app.roundtrip();
    }
    (app, device, primary)
}

/// The person clicks into the Wayland window titled `title`.
fn focus_wayland(h: &Harness, title: &'static str) {
    h.with(move |ede| {
        let window = ede.desk.space.elements().find(|w| w.toplevel().is_some_and(|t| smithay::wayland::compositor::with_states(t.wl_surface(), |s| s.data_map.get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().title.clone())).as_deref() == Some(title))).cloned();
        if window.is_some() {
            ede.focus(DeskId::PERSON, window);
        }
    });
}

/// The person clicks into the X11 window `win`.
fn focus_x11(h: &Harness, win: u32) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let focused = h.with(move |ede| {
            let window = ede.desk.space.elements().find(|w| w.x11_surface().is_some_and(|x| x.window_id() == win)).cloned();
            if window.is_some() {
                ede.focus(DeskId::PERSON, window);
            }
            ede.focused_window(DeskId::PERSON).is_some_and(|w| w.x11_surface().is_some_and(|x| x.window_id() == win))
        });
        if focused {
            return;
        }
        assert!(Instant::now() < deadline, "the X11 window never took focus");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn atom(conn: &impl Connection, name: &str) -> u32 {
    conn.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom
}

/// A window of `conn`'s; `mapped` = on screen (an app's window), else an
/// unmapped one (what a background clipboard manager or xclip uses).
fn x11_window(conn: &RustConnection, mapped: bool) -> u32 {
    let root = conn.setup().roots[0].root;
    let win = conn.generate_id().unwrap();
    conn.create_window(x11rb::COPY_DEPTH_FROM_PARENT, win, root, 0, 0, 200, 100, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE)).unwrap();
    if mapped {
        conn.map_window(win).unwrap();
    }
    conn.flush().unwrap();
    win
}

/// One ConvertSelection of `selection` as `target` into `win`: the bytes,
/// or `None` when the owner refused. `pump` runs the Wayland source meanwhile.
fn x11_convert(conn: &impl Connection, win: u32, selection: u32, target: u32, pump: &mut dyn FnMut()) -> Option<Vec<u8>> {
    let prop = atom(conn, "EDE_TEST");
    conn.convert_selection(win, selection, target, prop, x11rb::CURRENT_TIME).unwrap();
    conn.flush().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(Instant::now() < deadline, "no SelectionNotify");
        match conn.poll_for_event().unwrap() {
            Some(Event::SelectionNotify(n)) if n.target == target => {
                if n.property == x11rb::NONE {
                    return None;
                }
                return Some(conn.get_property(true, win, prop, AtomEnum::ANY, 0, u32::MAX).unwrap().reply().unwrap().value);
            }
            Some(_) => {}
            None => {
                pump();
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// A paste the way Qt's xcb clipboard does it (KeePassXC): TARGETS
/// first, then UTF8_STRING when it is offered. `None` = nothing pasted.
fn qt_paste(conn: &impl Connection, win: u32, selection: &str, pump: &mut dyn FnMut()) -> Option<Vec<u8>> {
    let (selection, targets, utf8) = (atom(conn, selection), atom(conn, "TARGETS"), atom(conn, "UTF8_STRING"));
    let offered = x11_convert(conn, win, selection, targets, pump)?;
    let offered: Vec<u32> = offered.chunks_exact(4).map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect();
    if !offered.contains(&utf8) {
        return None;
    }
    x11_convert(conn, win, selection, utf8, pump)
}

/// [`qt_paste`] retried until it pastes `want` (the selection crosses to
/// the XWM on the loop's next turn).
fn x11_pastes(conn: &impl Connection, win: u32, selection: &str, want: &[u8], pump: &mut dyn FnMut()) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let got = qt_paste(conn, win, selection, pump);
        if got.as_deref() == Some(want) {
            return;
        }
        assert!(Instant::now() < deadline, "the X11 client pasted {:?}, not {:?}", got.map(|g| String::from_utf8_lossy(&g).into_owned()), String::from_utf8_lossy(want));
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Answers the SelectionRequests waiting on `conn` (any selection):
/// TARGETS, and UTF8_STRING with `text`.
fn serve_x11(conn: &impl Connection, text: &[u8]) {
    let (targets, utf8) = (atom(conn, "TARGETS"), atom(conn, "UTF8_STRING"));
    while let Some(event) = conn.poll_for_event().unwrap() {
        let Event::SelectionRequest(r) = event else { continue };
        let property = if r.target == targets {
            conn.change_property32(PropMode::REPLACE, r.requestor, r.property, AtomEnum::ATOM, &[targets, utf8]).unwrap();
            r.property
        } else if r.target == utf8 {
            conn.change_property8(PropMode::REPLACE, r.requestor, r.property, utf8, text).unwrap();
            r.property
        } else {
            x11rb::NONE
        };
        let notify = SelectionNotifyEvent { response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time: r.time, requestor: r.requestor, selection: r.selection, target: r.target, property };
        conn.send_event(false, r.requestor, EventMask::NO_EVENT, notify).unwrap();
        conn.flush().unwrap();
    }
}

/// Done when 1: text copied in the IDE (a gpui-style Wayland client: data
/// device v3, the Ctrl+C press's serial) pastes in another Wayland app, in
/// a focused X11 app and in a background X11 one (xclip, a manager).
#[test]
fn the_ides_copy_pastes_in_every_other_app() {
    let _one = common::one_xwayland_test_at_a_time();
    let h = harness();
    let Some(conn) = xwayland(&h) else { return };
    let (mut ide, device, _primary) = app(&h, "ide");
    // Ctrl+C in the IDE: gpui sets the selection with that press's serial.
    h.with(|ede| {
        ede.keyboard_key((KEY_C + 8).into(), KeyState::Pressed, 0);
        ede.keyboard_key((KEY_C + 8).into(), KeyState::Released, 0);
    });
    wait_for(&mut ide, "the IDE's Ctrl+C press", |c| c.state.key_serial.is_some());
    let _source = ide.copy_with_key_serial(&device, &[(UTF8, b"fn main() {}"), ("text/plain", b"fn main() {}")]);

    // A background X11 client (no window on screen, nothing focused of X11).
    let background = x11_window(&conn, false);
    x11_pastes(&conn, background, "CLIPBOARD", b"fn main() {}", &mut || ide.roundtrip());

    // A focused X11 app.
    let other = x11(&h, h.with(|ede| ede.xdisplay.unwrap()));
    let win = x11_window(&other, true);
    focus_x11(&h, win);
    x11_pastes(&other, win, "CLIPBOARD", b"fn main() {}", &mut || ide.roundtrip());

    // Another Wayland app.
    let (mut editor, _d, _p) = app(&h, "editor");
    wait_for(&mut editor, "the IDE's copy offered to the editor", |c| c.selection_types().is_some_and(|t| t.iter().any(|m| m == UTF8)));
    // The editor reads while the IDE answers (two processes in real life).
    let reader = std::thread::spawn(move || editor.read_selection(UTF8));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !reader.is_finished() {
        assert!(Instant::now() < deadline, "the editor's paste never finished");
        ide.roundtrip();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(reader.join().unwrap(), b"fn main() {}");
}

/// Done when 2: a copy pastes into KeePassXC as an X11 app (Qt xcb asks
/// TARGETS, then UTF8_STRING), its window focused, and in the
/// background too.
#[test]
fn an_x11_password_manager_pastes_a_wayland_copy() {
    let _one = common::one_xwayland_test_at_a_time();
    let h = harness();
    let Some(conn) = xwayland(&h) else { return };
    let (mut browser, device, _primary) = app(&h, "browser");
    let _source = browser.set_selection(&device, &[(UTF8, Some("hunter2 ü".as_bytes()))]);
    let keepass = x11_window(&conn, true);
    focus_x11(&h, keepass);
    x11_pastes(&conn, keepass, "CLIPBOARD", "hunter2 ü".as_bytes(), &mut || browser.roundtrip());
    // Focus back on the browser: the X11 app still reads it.
    focus_wayland(&h, "browser");
    x11_pastes(&conn, keepass, "CLIPBOARD", "hunter2 ü".as_bytes(), &mut || browser.roundtrip());
}

/// Done when 3: copy and paste both ways between Wayland and X11 apps,
/// CLIPBOARD and the primary selection (select, middle-click).
#[test]
fn wayland_and_x11_copy_and_paste_both_ways() {
    let _one = common::one_xwayland_test_at_a_time();
    let h = harness();
    let Some(conn) = xwayland(&h) else { return };
    let (mut wl, device, primary) = app(&h, "wayland-app");

    // Wayland → X11: CLIPBOARD and PRIMARY.
    let _copy = wl.set_selection(&device, &[(UTF8, Some(b"wayland copy"))]);
    let _select = wl.set_primary(&primary, &[(UTF8, b"wayland selection")], 0);
    let x = x11_window(&conn, true);
    focus_x11(&h, x);
    x11_pastes(&conn, x, "CLIPBOARD", b"wayland copy", &mut || wl.roundtrip());
    x11_pastes(&conn, x, "PRIMARY", b"wayland selection", &mut || wl.roundtrip());

    // X11 → Wayland: the X11 app copies and selects, the Wayland app pastes both.
    conn.set_selection_owner(x, atom(&conn, "CLIPBOARD"), x11rb::CURRENT_TIME).unwrap();
    conn.set_selection_owner(x, atom(&conn, "PRIMARY"), x11rb::CURRENT_TIME).unwrap();
    conn.flush().unwrap();
    let (old_copy, old_select) = (wl.state.selection.clone(), wl.state.primary.clone());
    focus_wayland(&h, "wayland-app");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !(wl.state.selection != old_copy && wl.state.primary != old_select && wl.selection_types().is_some_and(|t| t.iter().any(|m| m == UTF8)) && wl.primary_types().is_some_and(|t| t.iter().any(|m| m == UTF8)) && h.with(|ede| {
        // Both selections are the X11 app's on eDE's side (the focus moving
        // to the Wayland app re-offers its own old selection first).
        let primary_x11 = matches!(smithay::wayland::selection::primary_selection::current_primary_selection_userdata(&ede.desk.seat).as_deref(), Some(ede_compositor::clipboard::Selection::X11));
        primary_x11 && matches!(ede.desk.clipboard.owner, ede_compositor::clipboard::Owner::X11(_))
    })) {
        assert!(Instant::now() < deadline, "the X11 copy and selection never reached the Wayland app");
        serve_x11(&conn, b"x11 text");
        std::thread::sleep(Duration::from_millis(10));
        wl.roundtrip();
    }
    // eDE's X11 selections are offered: one more round trip receives them.
    wl.roundtrip();
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let clipboard = wl.read_selection(UTF8);
        let primary = wl.read_primary(UTF8);
        tx.send((clipboard, primary)).unwrap();
        wl
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let (clipboard, primary) = loop {
        serve_x11(&conn, b"x11 text");
        if let Ok(got) = rx.try_recv() {
            break got;
        }
        assert!(Instant::now() < deadline, "the Wayland paste never finished");
        std::thread::sleep(Duration::from_millis(10));
    };
    let _wl = reader.join().unwrap();
    assert_eq!(clipboard, b"x11 text");
    assert_eq!(primary, b"x11 text");
}

/// The Diodon case: a background X11 clipboard manager with "synchronize
/// clipboards" on reads every new copy and takes CLIPBOARD over with what
/// it read. Refused the read (as it was before #EDE-365, only the focused
/// X11 client could read), it took CLIPBOARD back with its last item and
/// the person's copy was gone. Now it reads the copy, and what it serves
/// is the person's copy.
#[test]
fn a_copy_survives_a_background_clipboard_manager() {
    let _one = common::one_xwayland_test_at_a_time();
    let h = harness();
    let Some(manager) = xwayland(&h) else { return };
    let clipboard = atom(&manager, "CLIPBOARD");
    let mgr_win = x11_window(&manager, false);
    let display = h.with(|ede| ede.xdisplay.unwrap());

    // History so far: an X11 app's copy the manager kept.
    let mut last: Vec<u8> = b"stale history item".to_vec();
    manager.set_selection_owner(mgr_win, clipboard, x11rb::CURRENT_TIME).unwrap();
    manager.flush().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !h.with(|ede| matches!(ede.desk.clipboard.owner, ede_compositor::clipboard::Owner::X11(_)) && ede.desk.clipboard.kept().is_some()) {
        assert!(Instant::now() < deadline, "eDE never took the manager's CLIPBOARD");
        serve_x11(&manager, &last);
        std::thread::sleep(Duration::from_millis(10));
    }

    // The person copies in a Wayland app (the IDE).
    let (mut ide, device, _primary) = app(&h, "ide");
    let _source = ide.set_selection(&device, &[(UTF8, Some(b"the person's copy"))]);
    let deadline = Instant::now() + Duration::from_secs(10);
    // The manager sees CLIPBOARD change hands, reads it, takes it over.
    loop {
        serve_x11(&manager, &last);
        let owner = manager.get_selection_owner(clipboard).unwrap().reply().unwrap().owner;
        if owner != mgr_win && owner != x11rb::NONE {
            if let Some(text) = qt_paste(&manager, mgr_win, "CLIPBOARD", &mut || ide.roundtrip()) {
                last = text;
            }
            manager.set_selection_owner(mgr_win, clipboard, x11rb::CURRENT_TIME).unwrap();
            manager.flush().unwrap();
            break;
        }
        assert!(Instant::now() < deadline, "the copy never reached the person's Xwayland");
        ide.roundtrip();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(last, b"the person's copy", "the background manager could not read the person's copy");

    // Whatever owns CLIPBOARD now, every app pastes the person's copy.
    let other = x11(&h, display);
    let win = x11_window(&other, true);
    focus_x11(&h, win);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let got = qt_paste(&other, win, "CLIPBOARD", &mut || {
            serve_x11(&manager, &last);
            ide.roundtrip();
        });
        if got.as_deref() == Some(b"the person's copy".as_slice()) {
            break;
        }
        assert!(Instant::now() < deadline, "an X11 app pasted {got:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    let (mut editor, _d, _p) = app(&h, "editor");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !(editor.selection_types().is_some() && h.with(|ede| matches!(ede.desk.clipboard.owner, ede_compositor::clipboard::Owner::X11(_)))) {
        assert!(Instant::now() < deadline, "the manager's CLIPBOARD never reached the Wayland app");
        serve_x11(&manager, &last);
        editor.roundtrip();
        std::thread::sleep(Duration::from_millis(10));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        tx.send(editor.read_selection(UTF8)).unwrap();
        editor
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let pasted = loop {
        serve_x11(&manager, &last);
        if let Ok(got) = rx.try_recv() {
            break got;
        }
        assert!(Instant::now() < deadline, "the Wayland paste never finished");
        std::thread::sleep(Duration::from_millis(10));
    };
    let _editor = reader.join().unwrap();
    assert_eq!(pasted, b"the person's copy");
}

/// Waits until an X11 paste of `selection` gets nothing at all.
fn x11_gets_nothing(conn: &impl Connection, win: u32, selection: &str, pump: &mut dyn FnMut()) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let got = qt_paste(conn, win, selection, pump);
        if got.is_none() {
            return;
        }
        assert!(Instant::now() < deadline, "the X11 client still pastes {:?} from {selection}", got.map(|g| String::from_utf8_lossy(&g).into_owned()));
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A text selection marked secret, or made in a protected app (a password
/// manager), never crosses to X11: a selection is made without asking.
/// The protected app's Ctrl+C copy (CLIPBOARD) still pastes in X11.
#[test]
fn a_secret_or_protected_selection_stays_off_x11() {
    let _one = common::one_xwayland_test_at_a_time();
    let h = harness();
    let Some(conn) = xwayland(&h) else { return };
    let x = x11_window(&conn, false);

    // An ordinary selection crosses.
    let (mut editor, _device, primary) = app(&h, "editor");
    let _plain = editor.set_primary(&primary, &[(UTF8, b"plain selection")], 0);
    x11_pastes(&conn, x, "PRIMARY", b"plain selection", &mut || editor.roundtrip());
    // One marked secret does not, and the old one is gone from X11 too.
    let _secret = editor.set_primary(&primary, &[(UTF8, b"hunter2"), (ede_protocol::CLIPBOARD_SECRET_HINT, b"secret")], 0);
    x11_gets_nothing(&conn, x, "PRIMARY", &mut || editor.roundtrip());

    // Positive control: a plain selection owns X11's PRIMARY again, so the
    // vault's step below starts from a PRIMARY that has text in it.
    let _plain_again = editor.set_primary(&primary, &[(UTF8, b"before the vault")], 0);
    x11_pastes(&conn, x, "PRIMARY", b"before the vault", &mut || editor.roundtrip());

    // A protected app (KeePassXC) selects: nothing crosses; its copy does.
    let mut vault = Session::connect(h.connect());
    vault.keyboard();
    let device = vault.data_device();
    let vault_primary = vault.primary_device();
    let t = vault.toplevel("vault");
    t.toplevel.set_app_id("org.keepassxc.KeePassXC".into());
    vault.draw(&t, 300, 200, BLUE);
    let deadline = Instant::now() + Duration::from_secs(10);
    while vault.state.keyboard_focus.is_none() || !h.with(|ede| ede.keyboard_focus_protected(DeskId::PERSON)) {
        assert!(Instant::now() < deadline, "the vault never took the keyboard");
        focus_wayland(&h, "vault");
        std::thread::sleep(Duration::from_millis(20));
        vault.roundtrip();
    }
    let _selected = vault.set_primary(&vault_primary, &[(UTF8, b"correct horse")], 0);
    // The compositor has handled the vault's selection before X11 is asked.
    vault.roundtrip();
    h.with(|_| ());
    x11_gets_nothing(&conn, x, "PRIMARY", &mut || vault.roundtrip());
    let _copied = vault.set_selection(&device, &[(UTF8, Some(b"copied on purpose"))]);
    x11_pastes(&conn, x, "CLIPBOARD", b"copied on purpose", &mut || vault.roundtrip());
}

/// #FEED-411: a picture an X11 owner (Diodon, a GTK3 clipboard manager)
/// serves INCREMENTALLY, the way GTK3 does it: 256 KiB chunks, each next
/// one written the moment the requestor deletes the last. A screenshot
/// pasted into the IDE arrived cut at exactly two chunks (524288 bytes).
/// The Wayland paste gets every byte.
#[test]
fn a_large_x11_picture_pastes_whole() {
    const CHUNK: usize = 262_144;
    let _one = common::one_xwayland_test_at_a_time();
    let h = harness();
    let Some(owner) = xwayland(&h) else { return };
    let (mut wl, _device, _primary) = app(&h, "ide");
    let picture: Vec<u8> = (0..CHUNK * 4 + 12_345).map(|i| (i * 7 % 251) as u8).collect();
    let (clipboard, targets, png, incr) = (atom(&owner, "CLIPBOARD"), atom(&owner, "TARGETS"), atom(&owner, "image/png"), atom(&owner, "INCR"));
    let win = x11_window(&owner, false);
    owner.set_selection_owner(win, clipboard, x11rb::CURRENT_TIME).unwrap();
    owner.flush().unwrap();

    // The owner, on its own thread (another process in real life).
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let served = picture.clone();
    let halt = stop.clone();
    let server = std::thread::spawn(move || {
        // (requestor, property) → bytes sent so far, for each INCR transfer.
        let mut sends: Vec<(u32, u32, usize)> = Vec::new();
        while !halt.load(std::sync::atomic::Ordering::Relaxed) {
            let Some(event) = owner.poll_for_event().unwrap() else {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            };
            match event {
                Event::SelectionRequest(r) => {
                    let property = if r.target == targets {
                        owner.change_property32(PropMode::REPLACE, r.requestor, r.property, AtomEnum::ATOM, &[targets, png]).unwrap();
                        r.property
                    } else if r.target == png {
                        owner.change_window_attributes(r.requestor, &x11rb::protocol::xproto::ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE)).unwrap();
                        owner.change_property32(PropMode::REPLACE, r.requestor, r.property, incr, &[served.len() as u32]).unwrap();
                        sends.push((r.requestor, r.property, 0));
                        r.property
                    } else {
                        x11rb::NONE
                    };
                    let notify = SelectionNotifyEvent { response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time: r.time, requestor: r.requestor, selection: r.selection, target: r.target, property };
                    owner.send_event(false, r.requestor, EventMask::NO_EVENT, notify).unwrap();
                    owner.flush().unwrap();
                }
                Event::PropertyNotify(n) if n.state == x11rb::protocol::xproto::Property::DELETE => {
                    let Some(at) = sends.iter().position(|(w, p, _)| *w == n.window && *p == n.atom) else { continue };
                    let (requestor, property, sent) = sends[at];
                    let end = (sent + CHUNK).min(served.len());
                    owner.change_property8(PropMode::REPLACE, requestor, property, png, &served[sent..end]).unwrap();
                    owner.flush().unwrap();
                    if sent == end {
                        sends.remove(at);
                    } else {
                        sends[at].2 = end;
                    }
                }
                _ => {}
            }
        }
    });

    let deadline = Instant::now() + Duration::from_secs(10);
    while !(wl.selection_types().is_some_and(|t| t.iter().any(|m| m == "image/png")) && h.with(|ede| matches!(ede.desk.clipboard.owner, ede_compositor::clipboard::Owner::X11(_)))) {
        assert!(Instant::now() < deadline, "the X11 picture never reached the Wayland app");
        std::thread::sleep(Duration::from_millis(10));
        wl.roundtrip();
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        tx.send(wl.read_selection("image/png")).unwrap();
        wl
    });
    let pasted = rx.recv_timeout(Duration::from_secs(20)).expect("the Wayland paste never finished");
    let _wl = reader.join().unwrap();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    server.join().unwrap();
    assert_eq!(pasted.len(), picture.len(), "the paste was cut");
    assert!(pasted == picture, "the paste's bytes differ");
}
