//! Manual probe of the computer-use backend, the way a host runs it:
//! `cargo run -p epilot --example serve -- [--space] [TOOL [JSON_ARGS]]...` calls
//! each tool through a granted run and prints the result (images elided;
//! `EXP_SHOT=/path.png` also writes the last screenshot there), then serves
//! the loopback MCP endpoint until Ctrl-C, printing its URL and token for a
//! hand-written MCP client. The lock engages on the first call and the
//! person's Esc aborts, as in a run: watch the log for both.
//!
//! `--space` first (#EXP-1514): the run is a space run (`grant_space`), on
//! Exponential Desktop only, through the same gate as a host's: nothing is
//! made unless the desktop says a space is ready (#EXP-2011: its user
//! manager, the space guard and polkit); one that is not answers the first
//! call with why. The release suite's live test drives a space through it
//! (`apps/desktop/crates/epilot/scripts/space-live.sh`).
//!
//! The test matrix (EXP-1273) on a machine, in this order:
//! `screenshot`, `list_windows`, `left_click '{"x":..,"y":..}'` into a
//! text field, `type '{"text":"hello"}'`, `key '{"combo":"ctrl+a"}'`,
//! `scroll`, `drag`; then one long `wait '{"seconds":10}'` while pressing
//! keys and moving the mouse (nothing lands), then Esc (the wait answers
//! the abort and the input is yours again).

use serde_json::{json, Value};

fn main() {
    env_logger_lite();
    println!("readiness: {:?}", epilot::readiness());
    println!("prepare: {:?}", epilot::prepare());
    // A terminal line stands in for the banner here (#EXP-2842).
    epilot::set_presence_observer(|banner| match banner {
        Some(banner) => {
            println!("[presence] Computer use in progress · {}{}", banner.label, if banner.holds { " · Esc to abort" } else { "" });
            banner.visible(true);
        }
        None => println!("[presence] released"),
    });
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let space = args.first().is_some_and(|first| first == "--space");
    let grant = if space {
        args.remove(0);
        // The cache answers at once (an older desktop until its first
        // refresh heard one that can answer), and a desktop that just
        // started is still asking its guard and polkit: give both a moment.
        let asked = std::time::Instant::now();
        while epilot::space_offer() != epilot::SpaceOffer::Offered && asked.elapsed() < std::time::Duration::from_secs(20) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        println!("space offer: {:?}", epilot::space_offer());
        epilot::grant_space("probe", "Probe", false).expect("grant_space")
    } else {
        epilot::grant("probe", "Probe").expect("grant")
    };
    println!("url: {}\ntoken: {}", grant.url, grant.token);
    let mut args = args.into_iter().peekable();
    while let Some(tool) = args.next() {
        let arguments = match args.peek() {
            Some(next) if next.starts_with('{') => args.next().unwrap(),
            _ => "{}".to_string(),
        };
        let started = std::time::Instant::now();
        let reply = post(&grant, &tool, &arguments);
        println!("--- {tool} {arguments} ({} ms)\n{}", started.elapsed().as_millis(), elide(reply));
    }
    println!("serving; Ctrl-C ends it");
    loop {
        std::thread::park();
    }
}

/// `RUST_LOG`-free: everything the crate logs goes to stderr.
fn env_logger_lite() {
    struct Stderr;
    impl log::Log for Stderr {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, record: &log::Record) {
            eprintln!("[{}] {}", record.level(), record.args());
        }
        fn flush(&self) {}
    }
    let _ = log::set_logger(&Stderr).map(|()| log::set_max_level(log::LevelFilter::Debug));
}

/// One `tools/call` through the endpoint, as an agent's MCP client makes it.
fn post(grant: &epilot::Grant, tool: &str, arguments: &str) -> Value {
    let upstream = emcp::Upstream {
        name: epilot::SERVER_NAME.into(),
        url: grant.url.clone(),
        headers: vec![("Authorization".into(), emcp::ecore::bearer_header(&grant.token))],
    };
    let timeout = std::time::Duration::from_secs(120);
    let arguments = serde_json::from_str::<Value>(arguments).expect("JSON args");
    match emcp::client::call_once(&upstream, "epilot-probe", tool, arguments, timeout) {
        Ok(result) => result,
        Err(err) => json!({ "error": err.to_string() }),
    }
}

fn elide(mut value: Value) -> String {
    if let Some(content) = value.pointer_mut("/content").and_then(Value::as_array_mut) {
        for item in content {
            if item["type"] == "image" {
                let data = item["data"].as_str().unwrap_or_default();
                if let Ok(path) = std::env::var("EXP_SHOT") {
                    if let Some(bytes) = decode(data) {
                        let _ = std::fs::write(&path, bytes);
                        eprintln!("wrote {path}");
                    }
                }
                item["data"] = json!(format!("<{} base64 chars>", data.len()));
            }
        }
    }
    serde_json::to_string_pretty(&value).unwrap()
}

fn decode(data: &str) -> Option<Vec<u8>> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(data.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0;
    for byte in data.bytes() {
        if byte == b'=' {
            break;
        }
        let value = TABLE.iter().position(|&t| t == byte)? as u32;
        acc = (acc << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}
