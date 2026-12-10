//! #EXP-2653: a client rebuild (an account change, the "Send diagnostics"
//! switch, a new server config) closes the old client, which flushes its
//! queue for up to 2 s. With the tunnel stuck that was 2 s on the caller's
//! thread (the UI's on an account change) and under the state lock the UI
//! reads: a `(no span)` hang of exactly 2.0 s. The close now runs on a
//! thread of its own.

use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::time::{Duration, Instant};

fn http() -> Option<reqwest::blocking::Client> {
    exp_http::blocking().build().ok()
}

/// A tunnel that reads each request and never answers it.
fn stuck_tunnel() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            held.push(stream);
        }
    });
    server
}

#[test]
fn a_rebuild_never_waits_out_the_old_clients_flush() {
    let server = stuck_tunnel();
    let data_dir = std::env::temp_dir().join(format!("obs-client-close-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data_dir);
    // SAFETY: set before any thread of this test binary reads it.
    unsafe { std::env::set_var("EXP_SENTRY_DSN", "https://publickey@glitchtip.example/9") };
    observability::init(observability::Setup {
        product: observability::Product::Desktop,
        version: "1.2.3".into(),
        data_dir: data_dir.clone(),
        http,
        native_crashes: false,
    });
    observability::connect(&server, None);
    // Two events: the transport thread hangs in the first POST, the second
    // queues behind it, so a flush cannot finish before its deadline.
    sentry::capture_message("first", sentry::Level::Warning);
    sentry::capture_message("second", sentry::Level::Warning);
    std::thread::sleep(Duration::from_millis(300));

    let started = Instant::now();
    observability::set_diagnostics_enabled(false);
    let off = started.elapsed();
    let started = Instant::now();
    observability::set_diagnostics_enabled(true);
    let on = started.elapsed();
    assert!(off < Duration::from_millis(500), "switching off waited {off:?}");
    assert!(on < Duration::from_millis(500), "switching on waited {on:?}");
    assert!(observability::diagnostics_enabled());
    let _ = std::fs::remove_dir_all(&data_dir);
}
