//! #AOS-5 headless: Email's screen for the ARC goes from the shell to who
//! presented the root token, over a connection the compositor makes.

use std::{
    io::{Read, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    time::Duration,
};

use ede_compositor::{backend::headless::Harness, Config};
use ede_protocol::{events, Capability, Error, ErrorCode, SessionId};

fn code(result: Result<OwnedFd, Error>) -> ErrorCode {
    match result {
        Err(Error::Failed(f)) => f.code,
        Ok(_) => panic!("handed over"),
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn the_shell_alone_makes_it_and_exponential_alone_gets_it() {
    let _ = tracing_subscriber::fmt().with_test_writer().with_env_filter("warn").try_init();
    let h = Harness::start(Config::default(), &[(800, 600)]);
    let pid = std::process::id();
    h.with(move |ede| ede.shell_stand_in = Some(pid));
    let (mut heard, mut shell) = (h.ipc(), h.ipc());
    h.with(|ede| ede.shell_stand_in = None);
    heard.subscribe().unwrap();
    heard.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    assert_eq!(code(shell.take_email_screen()), ErrorCode::NotFound, "nobody asked");

    let mut service = h.ipc();
    h.with(|ede| ede.newest_conn_as_computer_use());
    let mut asked = UnixStream::from(service.open_email_screen().unwrap());
    while heard.next_event().unwrap().kind != events::EMAIL_SCREEN {}
    assert_eq!(code(service.take_email_screen()), ErrorCode::Forbidden, "not the shell");
    assert_eq!(code(h.ipc().take_email_screen()), ErrorCode::Forbidden, "root, but not the shell");
    let mut made = UnixStream::from(shell.take_email_screen().unwrap());
    assert_eq!(code(shell.take_email_screen()), ErrorCode::NotFound, "once");
    made.write_all(b"screen").unwrap();
    let mut got = [0u8; 6];
    asked.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"screen");

    // A run's grant, and an agent space's.
    for capabilities in [vec![Capability::Capture, Capability::Ui], vec![Capability::Space]] {
        let grant = service.mint(SessionId::new(format!("run-{}", capabilities.len())).unwrap(), capabilities, None).unwrap();
        assert_eq!(code(h.ipc_with(grant.token).unwrap().open_email_screen()), ErrorCode::Forbidden);
    }
    assert_eq!(code(shell.take_email_screen()), ErrorCode::NotFound, "a refused ask left nothing");

    // Nobody took the last one when the next was asked for: it is closed.
    let mut first = UnixStream::from(service.open_email_screen().unwrap());
    let _second = service.open_email_screen().unwrap();
    first.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    assert_eq!(first.read(&mut got).unwrap(), 0);
}
