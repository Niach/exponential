//! `exponential-grants`: the service (`exponential-grants.socket` hands it
//! its listening socket; it exits after [`IDLE`] without a request).

use std::{
    io::{Read, Write},
    os::{
        fd::{AsFd, AsRawFd, FromRawFd},
        unix::net::{UnixListener, UnixStream},
    },
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use ede_grants::{service::Service, wire};

/// The service ends after this long without a request (the socket stays).
const IDLE: Duration = Duration::from_secs(600);
/// From accept to the request's newline.
const REQUEST_DEADLINE: Duration = Duration::from_secs(1);
/// Requests answered at once; more wait in the socket's backlog.
const AT_ONCE: usize = 8;

fn fail(message: &str) -> ! {
    eprintln!("exponential-grants: {message}");
    std::process::exit(127)
}

fn main() {
    if std::env::args().len() > 1 {
        fail("takes no arguments (started by exponential-grants.socket)");
    }
    let ours = std::env::var("LISTEN_PID").ok().and_then(|pid| pid.parse::<u32>().ok()) == Some(std::process::id());
    if !ours || std::env::var("LISTEN_FDS").as_deref() != Ok("1") {
        fail("no socket from systemd (start exponential-grants.socket)");
    }
    // Safety: socket activation hands descriptor 3 to us alone.
    let listener = unsafe { UnixListener::from_raw_fd(3) };
    // The holds' directory under the preserved runtime directory.
    // The holds' and the records' directories: 0700 and checked (root's
    // alone), not left to the unit's UMask.
    use std::os::unix::fs::DirBuilderExt;
    for dir in [ede_grants::HOLDS_DIR, ede_grants::TRUSTED_DIR] {
        match std::fs::DirBuilder::new().mode(0o700).create(dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => fail(&format!("{dir}: {e}")),
        }
        if let Err(e) = ede_grants::store::open_store(std::path::Path::new(dir), 0) {
            fail(&e);
        }
    }
    let service = Arc::new(Service::system());
    ede_grants::holds::sweep(&service.holds, 0, ede_grants::holds::login_alive);
    // A record goes with its login.
    ede_grants::holds::sweep(std::path::Path::new(ede_grants::TRUSTED_DIR), 0, ede_grants::holds::login_alive);
    let busy = Arc::new(AtomicUsize::new(0));
    loop {
        let mut poll = libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // Safety: one pollfd of a descriptor we hold.
        let ready = unsafe { libc::poll(&mut poll, 1, IDLE.as_millis() as i32) };
        if ready == 0 && busy.load(Ordering::SeqCst) == 0 {
            std::process::exit(0);
        }
        if ready <= 0 || busy.load(Ordering::SeqCst) >= AT_ONCE {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        let Ok((stream, _)) = listener.accept() else { continue };
        busy.fetch_add(1, Ordering::SeqCst);
        let (service, done) = (service.clone(), busy.clone());
        let spawned = std::thread::Builder::new().name("request".into()).spawn(move || {
            answer(&stream, &service);
            done.fetch_sub(1, Ordering::SeqCst);
        });
        if spawned.is_err() {
            busy.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

fn answer(stream: &UnixStream, service: &Service) {
    let result = service.answer(stream.as_fd(), || read_line(stream));
    if let Err(why) = &result {
        // Escaped: nothing a caller sends starts a line of its own.
        eprintln!("refused: {}", why.escape_default());
    }
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(REQUEST_DEADLINE));
    let _ = (&*stream).write_all(wire::Reply::line(&result).as_bytes());
}

/// The request's line, within [`REQUEST_DEADLINE`].
fn read_line(stream: &UnixStream) -> Result<String, String> {
    let deadline = Instant::now() + REQUEST_DEADLINE;
    let mut line = Vec::new();
    let mut buf = [0u8; 256];
    stream.set_nonblocking(true).map_err(|e| e.to_string())?;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("no request in time".into());
        }
        let mut poll = libc::pollfd { fd: stream.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // Safety: one pollfd of a descriptor we hold.
        if unsafe { libc::poll(&mut poll, 1, left.as_millis().max(1) as i32) } <= 0 {
            continue;
        }
        match (&*stream).read(&mut buf) {
            Ok(0) => return Err("the request ended early".into()),
            Ok(n) => {
                line.extend_from_slice(&buf[..n]);
                if let Some(end) = line.iter().position(|b| *b == b'\n') {
                    line.truncate(end + 1);
                    return String::from_utf8(line).map_err(|_| "not text".into());
                }
                if line.len() > wire::MAX_LINE {
                    return Err("the request is too long".into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}
