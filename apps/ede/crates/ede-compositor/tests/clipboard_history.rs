//! #EDE-315 headless: the shell's clipboard manager reads every desk's
//! selection through `clipboard_history`, told of each change by
//! `clipboard.changed`. THE SECRET BOUNDARY: a copy whose offered types
//! carry a password manager's hint is answered from its type list alone:
//! its source is never asked for a byte.

mod common;

use std::os::unix::net::UnixStream;

use common::{
    space::{start_with_spaces, wait_for},
    Session,
};
use ede_compositor::desk::DeskId;
use ede_protocol::{ClipboardChanged, ClipboardSnapshot, SessionId, SpaceId, CLIPBOARD_SECRET_HINT};

const BLUE: u32 = 0xff00_00ff;
const RED: u32 = 0xffff_0000;
const TEXT: &str = "text/plain";

/// A focused client of the person's desk with a data device.
fn person_app(h: &ede_compositor::backend::headless::Harness) -> (Session, wayland_client::protocol::wl_data_device::WlDataDevice) {
    let mut app = Session::connect(h.connect());
    app.keyboard();
    let device = app.data_device();
    let window = app.toplevel("keepass");
    app.draw(&window, 300, 200, BLUE);
    h.with(|state| {
        let window = state.desk.space.elements().next().cloned();
        state.focus(DeskId::PERSON, window);
    });
    wait_for(&mut app, |c| c.state.keyboard_focus.is_some());
    (app, device)
}

/// The manager's read of `space`, while `client` answers its source's
/// requests (the call waits on the compositor, which waits on the client).
fn history(h: &ede_compositor::backend::headless::Harness, client: &mut Session, space: Option<SpaceId>) -> ClipboardSnapshot {
    let mut ipc = h.ipc();
    let call = std::thread::spawn(move || ipc.clipboard_history(space));
    while !call.is_finished() {
        client.roundtrip();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    call.join().unwrap().expect("clipboard_history")
}

/// The next `clipboard.changed` on `events`.
fn changed(events: &mut ede_protocol::Client) -> ClipboardChanged {
    loop {
        let event = events.next_event().expect("the shell's events");
        if event.kind == ede_protocol::events::CLIPBOARD_CHANGED {
            return serde_json::from_value(event.data).expect("clipboard.changed data");
        }
    }
}

#[test]
fn a_secret_copy_is_refused_before_a_byte_is_read() {
    let (h, _dir) = start_with_spaces(&[(800, 600)]);
    let (mut keepass, device) = person_app(&h);
    let mut events = h.ipc();
    events.subscribe().expect("subscribe");
    let _source = keepass.set_selection(&device, &[(TEXT, Some(b"hunter2")), (CLIPBOARD_SECRET_HINT, Some(b"secret"))]);
    let serial = h.with(|state| state.desk.clipboard.serial);
    // Announced (no types, no bytes), as every copy is.
    assert_eq!(changed(&mut events), ClipboardChanged { space: None, serial });

    let snapshot = history(&h, &mut keepass, None);
    assert_eq!(snapshot.serial, serial);
    assert!(snapshot.items.is_empty(), "a secret's bytes never reach the manager");
    assert_eq!(snapshot.unread, Some(vec![CLIPBOARD_SECRET_HINT.to_string()]));
    // Give a late request every chance to arrive: none does.
    for _ in 0..20 {
        keepass.roundtrip();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(keepass.state.sent.is_empty(), "the source was asked for {:?}", keepass.state.sent);

    // The nspasteboard markers count the same, without case.
    let _source = keepass.set_selection(&device, &[(TEXT, Some(b"hunter3")), ("application/org.nspasteboard.concealedtype", Some(b""))]);
    let snapshot = history(&h, &mut keepass, None);
    assert!(snapshot.items.is_empty());
    assert!(keepass.state.sent.is_empty(), "the source was asked for {:?}", keepass.state.sent);
}

#[test]
fn a_plain_copy_is_read_announced_and_cleared() {
    let (h, _dir) = start_with_spaces(&[(800, 600)]);
    let (mut app, device) = person_app(&h);
    let mut events = h.ipc();
    events.subscribe().expect("subscribe");
    let _source = app.set_selection(&device, &[("TARGETS", None), (TEXT, Some(b"hello")), ("application/x-private", Some(b"x")), ("image/png", Some(b"\x89PNG"))]);
    let serial = h.with(|state| state.desk.clipboard.serial);
    assert_eq!(changed(&mut events), ClipboardChanged { space: None, serial });

    let snapshot = history(&h, &mut app, None);
    let mimes: Vec<&str> = snapshot.items.iter().map(|i| i.mime.as_str()).collect();
    assert_eq!(mimes, [TEXT, "image/png"], "what a history shows, nothing private");
    assert_eq!(snapshot.items[0].data, b"hello");
    assert!(!app.state.sent.iter().any(|m| m == "application/x-private"));

    // Clear all: the selection is empty, and that is announced too.
    let cleared = h.ipc().clipboard_clear(None).expect("clipboard_clear");
    assert_eq!(cleared, serial + 1);
    assert!(h.with(|state| matches!(state.desk.clipboard.owner, ede_compositor::clipboard::Owner::Empty)));
    assert_eq!(changed(&mut events), ClipboardChanged { space: None, serial: cleared });
    assert!(history(&h, &mut app, None).items.is_empty());
}

#[test]
fn a_space_copy_is_announced_with_its_space() {
    let (h, _dir) = start_with_spaces(&[(800, 600)]);
    let mut events = h.ipc();
    events.subscribe().expect("subscribe");
    let (desk, socket, id) = h.with(|state| {
        let desk = state.create_space(SessionId::new("run-1").unwrap(), 640, 480).expect("a space");
        let space = state.spaces.get(desk).unwrap();
        (desk, space.socket(), space.id.clone())
    });
    let mut agent = Session::connect(UnixStream::connect(&socket).expect("the space's socket"));
    agent.keyboard();
    let window = agent.toplevel("agent");
    agent.draw(&window, 640, 480, RED);
    wait_for(&mut agent, |c| c.state.keyboard_focus.is_some());
    let device = agent.data_device();
    let _source = agent.set_selection(&device, &[(TEXT, Some(b"from the space"))]);
    let serial = h.with(move |state| state.desk(desk).clipboard.serial);
    assert_eq!(changed(&mut events), ClipboardChanged { space: Some(id.clone()), serial });

    let snapshot = history(&h, &mut agent, Some(id.clone()));
    assert_eq!(snapshot.items.len(), 1);
    assert_eq!(snapshot.items[0].data, b"from the space");

    // Clear all reaches the space's selection too.
    h.ipc().clipboard_clear(Some(id.clone())).expect("clipboard_clear");
    assert!(h.with(move |state| matches!(state.desk(desk).clipboard.owner, ede_compositor::clipboard::Owner::Empty)));
    // An unknown space is not found.
    assert!(h.ipc().clipboard_history(Some(SpaceId::new("nope").unwrap())).is_err());
}

#[test]
fn a_space_grant_neither_reads_nor_hears_the_manager() {
    let (h, _dir) = start_with_spaces(&[(800, 600)]);
    let token = h.ipc().mint(SessionId::new("run-2").unwrap(), vec![ede_protocol::Capability::Space], None).expect("a space grant").token;
    let mut space = h.ipc_with(token).expect("hello");
    assert!(space.clipboard_history(None).is_err());
    assert!(space.clipboard_clear(None).is_err());
}
